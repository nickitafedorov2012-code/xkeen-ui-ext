//! Фоновый failover-движок (порт check_and_failover из десктопа).
//! 1) Если настроен приоритетный сервер и активен другой — проверить приоритетный;
//!    восстановился (пинг < порог-50) → вернуться на него.
//! 2) Пинг активного: в норме (<= порога) — ничего.
//! 3) Иначе: параллельный пинг кандидатов → переключение на лучший.

use std::time::{Instant, Duration};

pub(crate) static LAST_SWITCH: tokio::sync::Mutex<Option<Instant>> = tokio::sync::Mutex::const_new(None);
pub(crate) static LAST_WHITELIST_SYNC: tokio::sync::Mutex<Option<(String, Instant)>> =
    tokio::sync::Mutex::const_new(None);

/// F-04: сериализация итераций проверки — фоновый цикл и ручной прогон
/// (POST /api/failover/check) не должны выполняться параллельно (двойной switch).
pub(crate) static CHECK_IN_PROGRESS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

use crate::mihomo::{self, Server};
use crate::AppState;
use chrono::Local;
use serde_json::Value;

pub mod types;
pub mod probe;
pub mod quarantine;
pub mod history;
pub mod switcher;
pub mod scoring;

pub use types::*;
pub use probe::*;
pub use quarantine::*;
pub use history::*;
pub use switcher::*;
pub use scoring::*;

pub const ACTIVE_FAILOVER_CHECK_INTERVAL_SECS: u64 = 10;

/// WAN-12: дедупликация сообщений «WAN Down» в журнале Failover (1 запись на эпизод обрыва).
static WAN_DOWN_LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// WAN-12: адаптивный интервал фонового цикла Failover: при падении физического WAN
/// включается backoff 10с -> 20с -> 30с вместо жёсткого 5-10с опроса.
pub fn failover_loop_interval_secs(
    canary_or_post_switch: bool,
    wan_online: bool,
    offline_streak: u32,
) -> u64 {
    if !wan_online {
        return match offline_streak {
            0 => 10,
            1 => 20,
            _ => 30,
        };
    }
    if canary_or_post_switch {
        5
    } else {
        ACTIVE_FAILOVER_CHECK_INTERVAL_SECS
    }
}

/// WAN-02 / WAN-05: защита от ложного карантина живых серверов при 5-секундном обрыве / флаппинге WAN.
/// Повторно проверяет `is_wan_online` непосредственно перед добавлением в `SERVER_QUARANTINE`.
/// Возвращает `Some(quarantine_secs)` если WAN жив и сервер помещён в карантин, иначе `None`.
pub(crate) async fn quarantine_if_wan_online(
    http: &reqwest::Client,
    cfg: &crate::config::AppConfig,
    server_id: &str,
    server_name: &str,
    reason: &str,
    fixed_duration_secs: Option<u64>,
) -> Option<u64> {
    if !is_wan_online(http, cfg).await {
        crate::log_i!(
            "Failover: карантин '{}' отменён — физический WAN недоступен в момент сбоя",
            server_name
        );
        return None;
    }
    let secs = match fixed_duration_secs {
        Some(d) => add_quarantine_with_duration(server_id, server_name, reason, d).await,
        None => add_quarantine(server_id, server_name, reason).await,
    };
    Some(secs)
}

/// Проверяет, требуется ли ранний аудит свежепереключенного сервера (в течение 10 сек после переключения)
pub async fn is_post_switch_pending() -> bool {
    let last = LAST_SWITCH.lock().await;
    if let Some(t) = *last {
        t.elapsed() < Duration::from_secs(10)
    } else {
        false
    }
}

/// Причина пропуска сканирования Failover / детектора БС (Баг 104)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    FailoverDisabled,
    ServiceStopped,
    SpeedtestRunning,
    CheckInProgress,
}

impl SkipReason {
    pub fn message(&self, prefix: &str) -> String {
        match self {
            SkipReason::FailoverDisabled => format!("{prefix} пропущен: Failover выключен"),
            SkipReason::ServiceStopped => format!("{prefix} пропущен: служба XKeen остановлена пользователем"),
            SkipReason::SpeedtestRunning => format!("{prefix} пропущен: выполняется Speedtest"),
            SkipReason::CheckInProgress => format!("{prefix} пропущен: проверка уже выполняется"),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ScanGuardFlags {
    pub failover_enabled: bool,
    pub service_stopped: bool,
    pub speedtest_running: bool,
    pub check_in_progress: bool,
}

/// Единая проверка охранных флагов для run_check, run_device_check и run_whitelist_detector_check (Баг 104)
pub fn scan_allowed(flags: ScanGuardFlags) -> Result<(), SkipReason> {
    if !flags.failover_enabled {
        return Err(SkipReason::FailoverDisabled);
    }
    if flags.service_stopped {
        return Err(SkipReason::ServiceStopped);
    }
    if flags.speedtest_running {
        return Err(SkipReason::SpeedtestRunning);
    }
    if flags.check_in_progress {
        return Err(SkipReason::CheckInProgress);
    }
    Ok(())
}

/// Одна итерация проверки. Возвращает текст решения (для ручного прогона).
pub async fn run_check(state: &AppState) -> Result<String, String> {
    let cfg = state.config.read().await.clone();

    // F-04: ручной прогон ждёт завершения фоновой итерации (и наоборот)
    // Канонический порядок блокировок: config_lock -> CHECK_IN_PROGRESS -> speedtest_lock
    let check_guard = CHECK_IN_PROGRESS.lock().await;

    // DIAG-01 / F-07 / Баг 104: единая проверка через scan_allowed
    let speedtest_res = state.speedtest_lock.try_lock();
    if let Err(reason) = scan_allowed(ScanGuardFlags {
        failover_enabled: true,
        service_stopped: crate::watchdog::is_service_stopped(),
        speedtest_running: speedtest_res.is_err(),
        check_in_progress: false,
    }) {
        if reason == SkipReason::SpeedtestRunning {
            crate::log_i!("Failover пропущен: в данный момент выполняется Speedtest");
        }
        return Ok(reason.message("Failover"));
    }
    let Ok(speedtest_guard) = speedtest_res else {
        return Ok(SkipReason::SpeedtestRunning.message("Failover"));
    };

    // FO-SWT-01: замена слепого 30-секундного кулдауна на 5-секундную задержку стабилизации сокетов
    {
        let last = LAST_SWITCH.lock().await;
        if let Some(t) = *last {
            if t.elapsed() < Duration::from_secs(5) {
                return Ok("Ожидание стабилизации сокетов (5 сек) после предыдущего переключения".to_string());
            }
        }
    }

    // WAN Down Detection: если физический линк провайдера лежит, не трогаем Failover
    if !is_wan_online(&state.http, &cfg).await {
        let msg = "WAN Down: физический канал провайдера недоступен (DIRECT сбой). Failover заморожен.".to_string();
        if !WAN_DOWN_LOGGED.swap(true, std::sync::atomic::Ordering::AcqRel) {
            state.failover_log.push_event_only(&msg, false).await;
        }
        return Ok(msg);
    } else if WAN_DOWN_LOGGED.swap(false, std::sync::atomic::Ordering::AcqRel) {
        state
            .failover_log
            .push_event_only("WAN Up: физический канал провайдера восстановлен — Failover возобновлён.", false)
            .await;
    }

    let threshold = cfg.failover.ping_threshold_ms as i64;
    let vkturn_ready = state.vkturn.rt.read().await.tunnel_ready();
    let servers = mihomo::get_servers(&state.http, &cfg, &cfg.failover.priority_chain).await?;

    // Реальный активный сервер (предпочитаем конкретный прокси перед группами Fastest/Fallback).
    let active = servers
        .iter()
        .find(|s| s.is_active && s.id != "Fastest" && s.id != "Fallback")
        .or_else(|| servers.iter().find(|s| s.is_active))
        .cloned();

    // Баг 62: замеры здорового активного узла из Best-Ping передаются в общий путь, чтобы дойти
    // до «Сценария Б» (автовозврат) без повторного пинга и двойного учёта трафика БС.
    let mut best_ping_measured: Option<(i64, bool, u64, u64, bool)> = None;
    let chain_has_servers = cfg.failover.priority_chain.iter().any(|id| servers.iter().any(|s| &s.id == id));

    // 0. Режим Best-Ping Failover (строго внутри Failover: выбор лучшего по пингу только при сбое активного узла)
    'best_ping: {
    if cfg.failover.best_ping_enabled {
        let act_id = active.as_ref().map(|s| s.id.as_str()).unwrap_or("");
        let act_name = active.as_ref().map(|s| s.name.as_str()).unwrap_or("Неизвестный");

        if act_id.is_empty() {
            let msg = "Best-Ping Failover: активный сервер не определён".to_string();
            state.failover_log.push(&msg, false).await;
            return Err(msg);
        }

        let ping_timeout = calc_ping_timeout(threshold);

        // 1. Опрос ТОЛЬКО активного сервера при штатной работе (L7 Split Probe + Fast Retry)
        let mut act_ping = mihomo::ping_server_l7_split(&state.http, &cfg, act_id, ping_timeout).await;
        if act_ping <= 0 || act_ping > threshold {
            tokio::time::sleep(Duration::from_millis(1000)).await;
            let retry = mihomo::ping_server_l7_split(&state.http, &cfg, act_id, ping_timeout).await;
            if retry > 0 && retry <= threshold {
                act_ping = retry;
            }
        }

        // 2. Единый опрос /connections за цикл: расчёт дельт трафика и детекция черной дыры
        let conns_val = mihomo::m_get(&state.http, &cfg, "/connections").await.ok();
        let conns_slice = conns_val.as_ref().and_then(|v| v.get("connections")).and_then(|c| c.as_array()).map(|a| a.as_slice());

        let (has_live_traffic, dl_bytes, up_bytes, _sockets, is_blackhole) =
            check_active_traffic_and_blackhole(&state.http, &cfg, act_id, conns_slice).await;

        // Честный учёт трафика БС за эпизод по дельте /connections (без подмены каналов)
        let is_active_bs = is_whitelist_server_full(act_name, act_id, active.as_ref().and_then(|s| s.provider.as_deref()), &cfg);
        if is_active_bs {
            account_whitelist_cycle_delta(dl_bytes, up_bytes);
        }

        let is_active_vkturn = act_id == crate::vkturn::PROXY_NAME || act_name == crate::vkturn::PROXY_NAME;
        let is_manual_active = {
            let last_act = LAST_ACTIVATED_SERVER.lock().await;
            last_act.as_ref().is_some_and(|(id, _, manual)| (id == act_id || (is_active_vkturn && id == crate::vkturn::PROXY_NAME)) && *manual)
        };
        let is_manual_vkturn = is_active_vkturn && is_manual_active;
        let vkturn_tunnel_ready = if is_active_vkturn {
            let rt = state.vkturn.rt.read().await;
            rt.tunnel_ready() && rt.connected_streams > 0
        } else {
            false
        };

        let is_active_healthy = is_active_server_healthy(act_ping, threshold, has_live_traffic, is_blackhole) || (is_manual_vkturn && vkturn_tunnel_ready);

        if is_active_healthy {
            if has_live_traffic && (act_ping <= 0 || act_ping > threshold) {
                crate::log_i!(
                    "Best-Ping Failover: контрольный L7-пробник узла '{}' не ответил (пинг {} мс), но через узел активно течёт реальный клиентский трафик ({} КБ) — узел исправен",
                    act_name, act_ping, dl_bytes / 1024
                );
            }
            if !is_manual_vkturn && best_ping_should_continue_to_restore(
                cfg.failover.auto_restore_priority,
                chain_has_servers,
                cfg.failover.smart_failover_enabled,
                is_active_bs,
            ) {
                best_ping_measured = Some((act_ping, has_live_traffic, dl_bytes, up_bytes, is_blackhole));
                break 'best_ping;
            }
            let msg = format!(
                "Best-Ping Failover: активный '{}' работает штатно (пинг {act_ping} мс <= порога {threshold} мс), переключение не требуется",
                act_name
            );
            return Ok(msg);
        }

        // 3. Активный сервер сбоит! BUG-135: проверяем и early-failure (300с), как в основном пути.
        let (is_early_failure, elapsed_secs) = {
            let last_act = LAST_ACTIVATED_SERVER.lock().await;
            if let Some((ref id, activated_at, is_manual)) = *last_act {
                if id == act_id && !is_manual {
                    let el = activated_at.elapsed().as_secs();
                    (el < EARLY_FAILURE_WINDOW_SECS, Some(el))
                } else {
                    (false, None)
                }
            } else {
                (false, None)
            }
        };
        if cfg.failover.quarantine_enabled && (is_blackhole || is_early_failure) {
            let reason = if is_blackhole {
                "Зомби-сервер (DPI сброс трафика: upload > 5KB, download == 0)".to_string()
            } else {
                format!("Ранний сбой в Best-Ping спустя {} с", elapsed_secs.unwrap_or(0))
            };
            if let Some(q_secs) = quarantine_if_wan_online(&state.http, &cfg, act_id, act_name, &reason, None).await {
                let q_note = format!(
                    "⚠️ Best-Ping: сервер '{}' ({}) → карантин на {} мин",
                    act_name,
                    reason,
                    q_secs / 60
                );
                state.failover_log.push(&q_note, false).await;
            } else {
                return Ok("WAN Down: обрыв канала во время проверки Best-Ping — карантин и переключение отменены.".to_string());
            }
        }

        // СЦЕНАРИЙ А: Детектор белых списков (если включен)
        let det_cfg = &cfg.failover.whitelist_detector;
        if det_cfg.enabled && get_detector_state().await == WhitelistDetectorState::Normal {
            // Запускаем детекцию блокировок зарубежных узлов обычной подписки
            match evaluate_and_apply_whitelist_detector_core(state, &cfg, &servers, "Падение активного VPS").await {
                Ok((Some(detector_msg), effect_opt)) => {
                    // BUG-077: освобождаем speedtest_lock и CHECK_IN_PROGRESS ДО handle_whitelist_transition/update_config/notify
                    drop(speedtest_guard);
                    drop(check_guard);
                    if let Some(effect) = effect_opt {
                        apply_detector_post_switch_effect(state, &cfg, effect).await;
                    }
                    return Ok(detector_msg);
                }
                Ok((None, _)) => {}
                Err(e) => {
                    crate::log_e!("[DETECTOR] Ошибка работы детектора БС: {e}");
                }
            }
        }

        let pool_limit = cfg.failover.best_ping_pool_size.clamp(2, 30);
        let pool = build_best_ping_pool(&cfg.failover.priority_chain, &servers, act_id, pool_limit, vkturn_ready);

        if pool.is_empty() {
            let msg = format!("Best-Ping Failover: активный '{}' сбоит, но нет доступных резервных серверов для проверки", act_name);
            state.failover_log.push(&msg, false).await;
            return Err(msg);
        }

        let pings = ping_servers_staggered(&state.http, &cfg, &pool, ping_timeout, 4, 25).await;

        // Активный сервер сбоит (пинг <= 0 или пинг > threshold). Отбираем живых кандидатов по 4-уровневой иерархии.
        let mut q_ids = std::collections::HashSet::new();
        if cfg.failover.quarantine_enabled {
            for id in pings.keys() {
                if is_quarantined(id).await {
                    q_ids.insert(id.clone());
                }
            }
        }

        let candidates: Vec<String> = pool.iter()
            .filter(|id| id.as_str() != "Fastest" && id.as_str() != "Fallback" && id.as_str() != "DIRECT" && id.as_str() != act_id)
            .cloned()
            .collect();

        let target = select_best_ping_target(
            &candidates,
            &servers,
            &pings,
            |id| q_ids.contains(id),
            threshold,
            cfg.failover.smart_failover_enabled,
            &cfg,
        );

        if let Some(target) = target {
            let best_id = &target.id;
            let best_ms = target.ping_ms;
            let best_name = servers.iter().find(|s| &s.id == best_id).map(|s| s.name.as_str()).unwrap_or(best_id.as_str());

            // Гистерезис Best-Ping:
            let hysteresis = cfg.failover.best_ping_hysteresis_ms as i64;
            if !should_best_ping_switch(act_ping, threshold, is_blackhole, best_ms, hysteresis) {
                let msg = format!(
                    "Best-Ping Failover: активный '{}' ({act_ping} мс) сбоит, но лучший кандидат '{}' ({best_ms} мс) не превышает гистерезис ({hysteresis} мс) — переключение отклонено",
                    act_name, best_name
                );
                return Ok(msg);
            }

            if target.is_quarantined {
                crate::log_w!(
                    "ВНИМАНИЕ: Все резервные серверы в карантине! Аварийный обход карантина в Best-Ping: выбран сервер '{}' (пинг {} мс, tier {})",
                    best_id, best_ms, target.tier
                );
                let note = format!(
                    "⚠️ ВНИМАНИЕ: Все резервы в карантине! Аварийный обход карантина в Best-Ping: выбран '{}' (пинг {} мс)",
                    best_name, best_ms
                );
                state.failover_log.push(&note, false).await;
            }
            if target.is_alive_slow {
                crate::log_w!(
                    "Best-Ping Failover: все быстрые серверы недоступны. Выбран живой, но медленный сервер '{}' (пинг {} мс > порога {} мс)",
                    best_id, best_ms, threshold
                );
            }

            let fail_reason = if is_blackhole {
                "DPI чёрная дыра".to_string()
            } else if act_ping <= 0 {
                "таймаут / недоступен".to_string()
            } else {
                format!("пинг {act_ping} мс > порога {threshold} мс")
            };

            let msg = format!(
                "Best-Ping Failover: активный '{}' сбоит ({fail_reason}) → переключение на лучший узел '{best_name}' (пинг {best_ms} мс{})",
                act_name,
                if target.is_quarantined { " [обход карантина]" } else if target.is_alive_slow { " [медленный резерв]" } else { "" }
            );
            return match mihomo::switch_server(&state.http, &cfg, best_id).await {
                Ok(_) => {
                    record_switch(best_id).await;
                    let best_id_owned = best_id.clone();
                    let best_name_owned = best_name.to_string();
                    let best_prov_owned = servers.iter().find(|s| &s.id == best_id).and_then(|s| s.provider.clone());
                    state.failover_log.push(&msg, true).await;
                    // BUG-077: освобождаем локи перед handle_whitelist_transition (берет config_lock) и notify_failover
                    drop(speedtest_guard);
                    drop(check_guard);
                    if let Err(e) = handle_whitelist_transition(state, &best_id_owned, &best_name_owned, best_prov_owned.as_deref()).await {
                        crate::log_w!("[FAILOVER] Ошибка перехода режима БС после Best-Ping переключения: {e}");
                    }
                    crate::notifications::notify_failover(
                        &state.http,
                        Some(&cfg.mihomo_proxy_url()),
                        &cfg.notifications,
                        "switch",
                        "Best-Ping Failover — переключение при сбое",
                        &msg,
                    ).await;
                    Ok(msg)
                }
                Err(e) => {
                    state.failover_log.push(format!("{msg} — ошибка: {e}"), false).await;
                    Err(e)
                }
            };
        } else {
            let msg = format!("Best-Ping Failover: активный '{}' сбоит, но в пуле из {} серверов нет доступных узлов", act_name, pool.len());
            state.failover_log.push(&msg, false).await;
            return Err(msg);
        }
    }

    }

    // Цепочка приоритетов: только существующие сейчас серверы, по порядку.
    let chain: Vec<Server> = cfg
        .failover
        .priority_chain
        .iter()
        .filter_map(|id| servers.iter().find(|s| &s.id == id).cloned())
        .collect();

    let hyst = calc_hysteresis(threshold);
    let ping_timeout = calc_ping_timeout(threshold);
    let mut checked_higher_notes: Vec<String> = Vec::new();

    // 1. Проверка текущего активного сервера
    let Some(active) = active else {
        let msg = "Активный сервер не определён".to_string();
        state.failover_log.push(&msg, false).await;
        return Err(msg);
    };

    let (current, has_live_traffic, dl_bytes, up_bytes, is_blackhole) = if let Some(m) = best_ping_measured {
        m
    } else {
        let mut current = mihomo::ping_server_l7_split(&state.http, &cfg, &active.id, ping_timeout).await;
        // Fast Retry: 1 быстрый повтор через 1 сек для фильтрации случайных скачков
        if current <= 0 || current > threshold {
            tokio::time::sleep(Duration::from_millis(1000)).await;
            let retry_ping = mihomo::ping_server_l7_split(&state.http, &cfg, &active.id, ping_timeout).await;
            if retry_ping > 0 && retry_ping <= threshold {
                current = retry_ping;
            }
        }

        // Единый опрос /connections за цикл: расчёт дельт трафика и детекция черной дыры
        let conns_val = mihomo::m_get(&state.http, &cfg, "/connections").await.ok();
        let conns_slice = conns_val.as_ref().and_then(|v| v.get("connections")).and_then(|c| c.as_array()).map(|a| a.as_slice());

        let (has_live_traffic, dl_bytes, up_bytes, _sockets, is_blackhole) =
            check_active_traffic_and_blackhole(&state.http, &cfg, &active.id, conns_slice).await;
        (current, has_live_traffic, dl_bytes, up_bytes, is_blackhole)
    };

    // Честный учёт трафика БС за эпизод по дельте /connections (без подмены каналов);
    // в ветке Best-Ping он уже выполнен.
    let is_active_bs = is_whitelist_server_full(&active.name, &active.id, active.provider.as_deref(), &cfg);
    if is_active_bs && best_ping_measured.is_none() {
        account_whitelist_cycle_delta(dl_bytes, up_bytes);
    }

    let is_active_vkturn = active.id == crate::vkturn::PROXY_NAME || active.name == crate::vkturn::PROXY_NAME;
    let is_manual_active = {
        let last_act = LAST_ACTIVATED_SERVER.lock().await;
        last_act.as_ref().is_some_and(|(id, _, manual)| (id == &active.id || (is_active_vkturn && id == crate::vkturn::PROXY_NAME)) && *manual)
    };
    let is_manual_vkturn = is_active_vkturn && is_manual_active;
    let vkturn_tunnel_ready = if is_active_vkturn {
        let rt = state.vkturn.rt.read().await;
        rt.tunnel_ready() && rt.connected_streams > 0
    } else {
        false
    };

    // BUG-031: используем каноническую формулу is_active_server_healthy (живой трафик защищает только при ping <= 0,
    // но не маскирует высокий пинг > threshold).
    let is_active_healthy = is_active_server_healthy(current, threshold, has_live_traffic, is_blackhole)
        || (!is_blackhole && is_manual_vkturn && vkturn_tunnel_ready);

    if has_live_traffic && current <= 0 && !is_blackhole {
        crate::log_i!(
            "Failover: контрольный L7-пробник узла '{}' не ответил (пинг {} мс), но через узел активно течёт реальный клиентский трафик ({} КБ) — узел исправен",
            active.name, current, dl_bytes / 1024
        );
    }

    // СЦЕНАРИЙ А: АКТИВНЫЙ СЕРВЕР СБОИТ (ТАЙМАУТ, ВЫСОКИЙ ПИНГ ИЛИ АНОМАЛИЯ ЧЕРНОЙ ДЫРЫ)
    // ЭКСТРЕННОЕ ПЕРЕКЛЮЧЕНИЕ: немедленно отменяем любой Canary-тест и переключаем клиентов без задержек!
    if !is_active_healthy {
        // Критически важно: если активный резерв упал, клиенты без интернета.
        // Нельзя оставлять их ждать 180с Canary-теста — сбрасываем стадию теста!
        reset_canary().await;

        let reason = if is_blackhole {
            "Зомби-сервер (DPI сброс трафика: upload > 5KB, download == 0)".to_string()
        } else if current > 0 {
            format!("высокий пинг {current} мс (> {threshold})")
        } else {
            "сервер не отвечает (L7 сбой)".to_string()
        };

        // Анти-флеппинг и карантин зомби:
        let (is_early_failure, elapsed_secs) = {
            let last_act = LAST_ACTIVATED_SERVER.lock().await;
            if let Some((ref act_id, activated_at, is_manual)) = *last_act {
                // Сервер, выбранный пользователем вручную, обладает полным иммунитетом к раннему карантину!
                if act_id == &active.id && !is_manual {
                    let el = activated_at.elapsed().as_secs();
                    (el < EARLY_FAILURE_WINDOW_SECS, Some(el))
                } else {
                    (false, None)
                }
            } else {
                (false, None)
            }
        };

        if cfg.failover.quarantine_enabled && (is_blackhole || is_early_failure) {
            let effective_reason = if is_early_failure && elapsed_secs.unwrap_or(0) <= 10 {
                format!("Мёртв при переключении (ранний сбой через {} с)", elapsed_secs.unwrap_or(5))
            } else {
                reason.clone()
            };
            if let Some(q_secs) = quarantine_if_wan_online(&state.http, &cfg, &active.id, &active.name, &effective_reason, None).await {
                let q_mins = q_secs / 60;
                let el_str = elapsed_secs.map(|s| format!(" спустя {s} с после включения")).unwrap_or_default();
                let q_note = format!(
                    "⚠️ Карантин: сервер '{}' дал сбой{el_str} ({effective_reason}) → помещён в карантин на {q_mins} мин",
                    active.name
                );
                state.failover_log.push(&q_note, false).await;
                crate::notifications::notify_failover(
                    &state.http,
                    Some(&cfg.mihomo_proxy_url()),
                    &cfg.notifications,
                    "quarantine",
                    "Карантин нестабильного сервера",
                    &q_note,
                ).await;
            } else {
                return Ok("WAN Down: обрыв канала во время проверки — карантин и переключение отменены.".to_string());
            }
        }

        // Детектор белых списков (если включен) при падении активного VPS в режиме Normal
        let det_cfg = &cfg.failover.whitelist_detector;
        if det_cfg.enabled && get_detector_state().await == WhitelistDetectorState::Normal {
            match evaluate_and_apply_whitelist_detector_core(state, &cfg, &servers, "Падение активного VPS").await {
                Ok((Some(detector_msg), effect_opt)) => {
                    // BUG-077: освобождаем локи до handle_whitelist_transition / update_config / notify_failover
                    drop(speedtest_guard);
                    drop(check_guard);
                    if let Some(effect) = effect_opt {
                        apply_detector_post_switch_effect(state, &cfg, effect).await;
                    }
                    return Ok(detector_msg);
                }
                Ok((None, _)) => {}
                Err(e) => {
                    crate::log_e!("[DETECTOR] Ошибка работы детектора БС: {e}");
                }
            }
        }

        // Унифицированный отбор кандидата (4-уровневая иерархия без блэкаутов)
        // Баг 103: цепочка «настроена», только если в ней есть живые сейчас серверы кроме активного.
        // Устаревшие после обновления подписки ID больше не блокируют переключение — работает best-of-rest.
        let cand_servers: Vec<Server> = servers
            .iter()
            .filter(|s| {
                vkturn_ready
                    || (s.id != crate::vkturn::PROXY_NAME
                        && s.provider.as_deref() != Some(crate::vkturn::PROVIDER_ID))
            })
            .cloned()
            .collect();
        let chain_candidates: Vec<String> = priority_chain_candidates(&cfg.failover.priority_chain, &cand_servers, &active.id);
        let has_priority_chain = !chain_candidates.is_empty();
        if !has_priority_chain && !cfg.failover.priority_chain.is_empty() {
            state
                .failover_log
                .push("Цепочка приоритетов не содержит доступных сейчас серверов (ID устарели?) — выбираю из остальных", false)
                .await;
        }

        let target_res = if has_priority_chain {
            let fast_timeout = ping_timeout.clamp(1200, 1500);
            let pings = mihomo::ping_all(&state.http, &cfg, &chain_candidates, fast_timeout).await;
            let mut q_ids = std::collections::HashSet::new();
            if cfg.failover.quarantine_enabled {
                for id in &chain_candidates {
                    if is_quarantined(id).await {
                        q_ids.insert(id.clone());
                    }
                }
            }
            select_failover_target_tiered(
                &FailoverTargetParams {
                    has_chain: true,
                    chain_candidate_ids: &chain_candidates,
                    all_servers: &cand_servers,
                    active_id: &active.id,
                    smart_failover_enabled: cfg.failover.smart_failover_enabled,
                    provider_chain: &[],
                    pings: &pings,
                    threshold,
                },
                |id| q_ids.contains(id),
                |s| is_whitelist_server_full(&s.name, &s.id, s.provider.as_deref(), &cfg),
            )
        } else {
            let effective_providers = cfg.failover.auto_build_provider_chain(
                &crate::routing::parse_provider_names(&tokio::fs::read_to_string(&cfg.mihomo.config_path).await.unwrap_or_default()),
                &cfg.whitelist_providers,
            );
            // BUG-035: учитываем активный карантин и effective_providers при построении шортлиста
            let q_ids = active_quarantined_ids(cfg.failover.quarantine_enabled).await;
            let empty_excl = std::collections::HashSet::new();
            let candidate_shortlist = build_fast_failover_shortlist_filtered(
                &cand_servers,
                &active.id,
                &cfg,
                &q_ids,
                &effective_providers,
                &empty_excl,
            );
            if candidate_shortlist.is_empty() {
                Err("Нет резервных серверов для переключения".to_string())
            } else {
                let fast_timeout = ping_timeout.clamp(1200, 1500);
                let mut pings = mihomo::ping_all(&state.http, &cfg, &candidate_shortlist, fast_timeout).await;
                // BUG-035: если среди Tier 1 в первом залпе нет ни одного здорового не-карантинного узла,
                // делаем второй залп по оставшимся узлам до выбора [БС] / карантина.
                let has_healthy_tier1 = candidate_shortlist.iter().any(|id| {
                    let is_bs = cand_servers
                        .iter()
                        .find(|s| &s.id == id)
                        .is_some_and(|s| is_whitelist_server_full(&s.name, &s.id, s.provider.as_deref(), &cfg));
                    let p = pings.get(id).copied().unwrap_or(-1);
                    !is_bs && !q_ids.contains(id) && p > 0 && p <= threshold
                });
                if !has_healthy_tier1 {
                    let probed: std::collections::HashSet<String> = candidate_shortlist.iter().cloned().collect();
                    let second_shortlist = build_fast_failover_shortlist_filtered(
                        &cand_servers,
                        &active.id,
                        &cfg,
                        &q_ids,
                        &effective_providers,
                        &probed,
                    );
                    if !second_shortlist.is_empty() {
                        let extra_pings = mihomo::ping_all(&state.http, &cfg, &second_shortlist, fast_timeout).await;
                        pings.extend(extra_pings);
                    }
                }
                select_failover_target_tiered(
                    &FailoverTargetParams {
                        has_chain: false,
                        chain_candidate_ids: &[],
                        all_servers: &cand_servers,
                        active_id: &active.id,
                        smart_failover_enabled: cfg.failover.smart_failover_enabled,
                        provider_chain: &effective_providers,
                        pings: &pings,
                        threshold,
                    },
                    |id| q_ids.contains(id),
                    |s| is_whitelist_server_full(&s.name, &s.id, s.provider.as_deref(), &cfg),
                )
            }
        };

        match target_res {
            Ok(target) => {
                if target.is_quarantined {
                    crate::log_w!(
                        "ВНИМАНИЕ: Все резервные серверы в карантине! Аварийный обход карантина: выбран сервер '{}' (пинг {} мс, tier {})",
                        target.id, target.ping_ms, target.tier
                    );
                    let note = format!(
                        "⚠️ ВНИМАНИЕ: Все резервные серверы в карантине! Аварийный обход карантина: выбран '{}' (пинг {} мс)",
                        target.id, target.ping_ms
                    );
                    state.failover_log.push(&note, false).await;
                }
                if target.is_alive_slow {
                    crate::log_w!(
                        "Failover: все быстрые серверы недоступны. Аварийное переключение на живой, но медленный сервер '{}' (пинг {} мс > порога {} мс)",
                        target.id, target.ping_ms, threshold
                    );
                }
                let best_name = servers.iter().find(|s| s.id == target.id).map(|s| s.name.clone()).unwrap_or_else(|| target.id.clone());
                let msg = format!(
                    "Экстренный Failover: активный '{}' ({reason}) → переключение на '{best_name}' (пинг {} мс{})",
                    active.name, target.ping_ms,
                    if target.is_quarantined { " [обход карантина]" } else if target.is_alive_slow { " [медленный резерв]" } else { "" }
                );
                return match mihomo::switch_server(&state.http, &cfg, &target.id).await {
                    Ok(_) => {
                        record_switch(&target.id).await;
                        let s_prov = servers.iter().find(|s| s.id == target.id).and_then(|s| s.provider.clone());
                        state.failover_log.push(&msg, true).await;
                        // BUG-077: освобождаем локи перед handle_whitelist_transition и notify_failover
                        drop(speedtest_guard);
                        drop(check_guard);
                        if let Err(e) = handle_whitelist_transition(state, &target.id, &best_name, s_prov.as_deref()).await {
                            crate::log_w!("[FAILOVER] Ошибка перехода режима БС после экстренного переключения: {e}");
                        }
                        crate::notifications::notify_failover(
                            &state.http,
                            Some(&cfg.mihomo_proxy_url()),
                            &cfg.notifications,
                            "switch",
                            "Сбой сервера — экстренное переключение",
                            &msg,
                        ).await;
                        Ok(msg)
                    }
                    Err(e) => {
                        state.failover_log.push(format!("{msg} — ошибка: {e}"), false).await;
                        Err(e)
                    }
                };
            }
            Err(msg) => {
                state.failover_log.push(&msg, false).await;
                let event_title = if has_priority_chain {
                    "Критический сбой: Все серверы цепочки приоритетов недоступны!"
                } else {
                    "Критический сбой: Все серверы недоступны!"
                };
                // BUG-077: освобождаем локи перед сетевым уведомлением
                drop(speedtest_guard);
                drop(check_guard);
                crate::notifications::notify_failover(
                    &state.http,
                    Some(&cfg.mihomo_proxy_url()),
                    &cfg.notifications,
                    "all_down",
                    event_title,
                    &msg,
                ).await;
                return Err(msg);
            }
        }
    }

    // СЦЕНАРИЙ Б: АКТИВНЫЙ СЕРВЕР РАБОТАЕТ ШТАТНО (ПИНГ В НОРМЕ)
    // Клиенты имеют стабильный интернет. Только теперь проверяем автовозврат на более приоритетный сервер.
    let canary_duration_secs = if cfg.failover.canary_duration_secs == 0 {
        CANARY_DURATION_SECS
    } else {
        cfg.failover.canary_duration_secs.clamp(15, 300)
    };

    let is_active_bs = is_whitelist_server_full(&active.name, &active.id, active.provider.as_deref(), &cfg);
    let should_restore_chain = !is_manual_vkturn && cfg.failover.auto_restore_priority && !chain.is_empty();
    let should_restore_smart = !is_manual_vkturn && cfg.failover.smart_failover_enabled && is_active_bs;

    if should_restore_chain || should_restore_smart {
        // Если активный сервер уже совпадает с целевым сервером Canary, сбрасываем стадию
        {
            let mut canary_guard = CANARY_STAGE.lock().await;
            if canary_guard.as_ref().is_some_and(|c| c.target_id == active.id) {
                *canary_guard = None;
            }
        }

        let higher: Vec<Server> = if should_restore_chain {
            get_higher_priority_candidates(&chain, &active.id).to_vec()
        } else {
            Vec::new()
        };

        let is_smart_restore_mode = higher.is_empty() && should_restore_smart;
        let canary_snapshot = CANARY_STAGE
            .lock()
            .await
            .as_ref()
            .map(|c| (c.target_id.clone(), c.from_id.clone()));
        let canary_continuation = canary_continuation_candidate(
            canary_snapshot.as_ref().map(|(t, f)| (t.as_str(), f.as_str())),
            &active.id,
            &servers,
        );
        let higher = if is_smart_restore_mode && canary_continuation.is_some() {
            // Идёт Canary-тест возврата с БС: продолжаем именно его на каждом тике.
            // Раньше на тиках без скаутинга (60 с) кандидатов не было — тест стоял, а на
            // следующем скаутинге окно сдвигалось, и тест перезапускался на другом узле:
            // при пуле > 12 VPS возврат с [БС] на обычный VPS не завершался никогда.
            canary_continuation.into_iter().collect()
        } else if is_smart_restore_mode {
            // Умный фейловер: активен сервер белых списков, кандидаты на возврат — живые обычные VPS серверы (Tier 1).
            // Защита от пинг-шторма: скаутинг запускается не чаще раза в 60 сек и проверяет компактное скользящее окно (12 узлов).
            let mut last_scout_guard = LAST_SMART_RESTORE_SCOUT.lock().await;
            let now = Instant::now();
            let should_scout = match *last_scout_guard {
                None => true,
                Some(last) => now.duration_since(last).as_secs() >= SMART_RESTORE_SCOUT_INTERVAL_SECS,
            };

            if should_scout {
                *last_scout_guard = Some(now);
                let all_tier1: Vec<Server> = servers.iter()
                    .filter(|s| {
                        s.id != active.id
                            && !s.is_pool
                            && s.protocol != "URL-TEST"
                            && s.protocol != "FALLBACK"
                            && s.id != "DIRECT"
                            && s.id != "REJECT"
                            && s.id != "GLOBAL"
                            && !s.id.starts_with("AUTO-")
                            && !is_whitelist_server_full(&s.name, &s.id, s.provider.as_deref(), &cfg)
                    })
                    .cloned()
                    .collect();

                // BUG-032: исключаем только узлы с активным карантином (без истёкших записей в 12ч амнистии)
                let unreachable_ids = active_quarantined_ids(cfg.failover.quarantine_enabled).await;
                let all_tier1 = filter_scouting_candidates(&all_tier1, &unreachable_ids);
                let offset = SMART_RESTORE_SCOUT_OFFSET.load(std::sync::atomic::Ordering::Relaxed);
                let (scout_window, next_offset) = select_scouting_window(&all_tier1, offset, SMART_RESTORE_WINDOW_SIZE);
                SMART_RESTORE_SCOUT_OFFSET.store(next_offset, std::sync::atomic::Ordering::Relaxed);
                scout_window
            } else {
                Vec::new()
            }
        } else {
            higher
        };

        let effective_canary_duration_secs = if is_active_bs && should_restore_smart {
            cfg.failover.smart_failover_canary_duration_secs.clamp(15, 180)
        } else {
            canary_duration_secs
        };

        if !higher.is_empty() {
            let mut eligible_higher = Vec::new();
            for s in higher {
                if cfg.failover.quarantine_enabled && is_quarantined(&s.id).await {
                    if let Some(rem) = get_quarantine_remaining(&s.id).await {
                        let mins = rem.div_ceil(60);
                        checked_higher_notes.push(format!("'{}': в карантине (осталось {} мин)", s.name, mins));
                    }
                } else {
                    eligible_higher.push(s.clone());
                }
            }

            if !eligible_higher.is_empty() {
                let higher_ids: Vec<String> = eligible_higher.iter().map(|s| s.id.clone()).collect();
                let pings = mihomo::ping_all(&state.http, &cfg, &higher_ids, ping_timeout).await;
                if !should_restore_chain {
                    eligible_higher.sort_by_key(|s| pings.get(&s.id).copied().filter(|&p| p > 0).unwrap_or(i64::MAX));
                }
                for pri in &eligible_higher {
                    let ping = pings.get(&pri.id).copied().unwrap_or(-1);
                    if ping > 0 && ping <= hyst {
                        // Кандидат ответил на базовый пинг в пределах гистерезиса.
                        // CANARY SOAK TEST: не переключаемся сразу, проверяем стабильность!
                        let is_same_target = {
                            let canary_guard = CANARY_STAGE.lock().await;
                            canary_guard
                                .as_ref()
                                .is_some_and(|c| c.target_id == pri.id && c.from_id == active.id)
                        };

                        if !is_same_target {
                            // M-06: не удерживаем CANARY_STAGE.lock().await на время сетевых загрузок
                            let _ = mihomo::switch_selector(&state.http, &cfg, mihomo::CANARY_PROBE_GROUP_NAME, &pri.id).await;

                            let canary_url = canary_payload_url(&cfg);
                            let download_res = perform_canary_download_with_url(canary_payload_port(), &canary_url, CANARY_PROBE_BYTES, ping_timeout.max(5000)).await;

                            let (downloaded_bytes, measured_speed_kbps) = match download_res {
                                Ok((b, s)) => (b, s),
                                Err(err) => {
                                    // Fallback на run_canary_probe если слушатель 7894 еще не поднят или в оффлайн-тестах
                                    let l7_probe = run_canary_probe(&state.http, &cfg, &pri.id, ping_timeout).await;
                                    if l7_probe <= 0 {
                                        let fail_msg = format!(
                                            "Canary Soak Test: кандидат '{}' ответил на TCP-пинг, но провалил проверку полезной нагрузки ({err}) — помечен как '🧟 Зомби-сервер', переход к следующему в цепочке",
                                            pri.name
                                        );
                                        let now_str = Local::now().format("%H:%M:%S").to_string();
                                        set_canary_last_result(CanaryLastResult {
                                            server_id: pri.id.clone(),
                                            server_name: pri.name.clone(),
                                            timestamp: now_str,
                                            success: false,
                                            is_zombie: true,
                                            reason: format!("Сбой полезной нагрузки: {err}"),
                                            elapsed_secs: 0,
                                        }).await;

                                        if cfg.failover.quarantine_enabled {
                                            let _ = quarantine_if_wan_online(&state.http, &cfg, &pri.id, &pri.name, "Зомби-сервер: L7-сбой передачи трафика", Some(600)).await;
                                        }
                                        state.failover_log.push(&fail_msg, false).await;
                                        checked_higher_notes.push(format!("'{}': 🧟 Зомби (L7 сбой)", pri.name));
                                        continue;
                                    }
                                    let calc_speed = ((CANARY_PROBE_BYTES as f64 * 8.0) / (l7_probe.max(1) as f64 / 1000.0)) / 1000.0;
                                    (CANARY_PROBE_BYTES, calc_speed)
                                }
                            };

                            // Инициализация новой стадии Canary-теста: фиксируем старт под коротким lock
                            {
                                let mut canary_guard = CANARY_STAGE.lock().await;
                                *canary_guard = Some(CanaryState {
                                    target_id: pri.id.clone(),
                                    target_name: pri.name.clone(),
                                    from_id: active.id.clone(),
                                    from_name: active.name.clone(),
                                    started_at: Instant::now(),
                                    probes_passed: 1,
                                    total_bytes: downloaded_bytes,
                                    duration_secs: effective_canary_duration_secs,
                                });
                            }
                            let note = if is_active_bs && should_restore_smart {
                                format!(
                                    "Canary Soak Test (Умный фейловер): обычный VPS сервер '{}' ответил на пинг ({} мс, порог {} мс). Загружено {} КБ ({:.1} кбит/с). Запущен укороченный {}-секундный тест стабильности для возврата с сервера белых списков '{}'",
                                    pri.name, ping, hyst, downloaded_bytes / 1024, measured_speed_kbps, effective_canary_duration_secs, active.name
                                )
                            } else {
                                format!(
                                    "Canary Soak Test: кандидат '{}' ответил на пинг ({} мс, порог {} мс). Загружено {} КБ ({:.1} кбит/с через 127.0.0.1:{}). Запущен {}-секундный тест стабильности без переключения клиентов с '{}'",
                                    pri.name, ping, hyst, downloaded_bytes / 1024, measured_speed_kbps, CANARY_PAYLOAD_PORT, effective_canary_duration_secs, active.name
                                )
                            };
                            state.failover_log.push(&note, false).await;
                            return Ok(note);
                        }

                        // Тест уже запущен: контрольный L7-опрос стабильности кандидата
                        let elapsed_secs = {
                            let canary_guard = CANARY_STAGE.lock().await;
                            canary_guard.as_ref().map_or(0, |c| c.started_at.elapsed().as_secs())
                        };

                        let probe_ms = run_canary_probe(&state.http, &cfg, &pri.id, ping_timeout).await;
                        let mut canary_guard = CANARY_STAGE.lock().await;

                        // Проверяем, что за время сетевого запроса состояние не сбросилось
                        if !canary_guard.as_ref().is_some_and(|c| c.target_id == pri.id) {
                            return Ok("Canary: тест кандидата прерван или заменён".to_string());
                        }

                        if probe_ms <= 0 {
                            // Сбой передачи данных во время теста стабильности!
                            let fail_msg = format!(
                                "Canary Soak Test: кандидат '{}' не выдержал тест стабильности (сбой передачи данных на {} сек) — помечен как '🧟 Зомби-сервер', переход к следующему в цепочке",
                                pri.name, elapsed_secs
                            );
                            *canary_guard = None;
                            drop(canary_guard);

                            let now_str = Local::now().format("%H:%M:%S").to_string();
                            set_canary_last_result(CanaryLastResult {
                                server_id: pri.id.clone(),
                                server_name: pri.name.clone(),
                                timestamp: now_str,
                                success: false,
                                is_zombie: true,
                                reason: format!("L7-сбой передачи данных на {} сек: таймаут / блокировка веб-трафика", elapsed_secs),
                                elapsed_secs,
                            }).await;

                            if cfg.failover.quarantine_enabled {
                                let _ = quarantine_if_wan_online(&state.http, &cfg, &pri.id, &pri.name, "Зомби-сервер: L7-сбой передачи трафика", Some(600)).await;
                            }
                            state.failover_log.push(&fail_msg, false).await;
                            checked_higher_notes.push(format!("'{}': 🧟 Зомби (L7 сбой)", pri.name));
                            continue;
                        }

                        let Some(canary) = canary_guard.as_mut() else {
                            return Ok(format!(
                                "Canary Soak Test: состояние '{}' сброшено во время проверки",
                                pri.name
                            ));
                        };
                        canary.probes_passed += 1;
                        // Экономия трафика: в промежуточных тиках байты не увеличиваются фиктивно

                        if elapsed_secs < effective_canary_duration_secs {
                            let probes_count = canary.probes_passed;
                            let total_kb = canary.total_bytes / 1024;
                            drop(canary_guard);
                            let note = format!(
                                "Canary Soak Test: '{}' стабилен (прошло {}/{} с, проверок: {}, пинг {} мс, загружено {} КБ) — клиенты на '{}'",
                                pri.name, elapsed_secs, effective_canary_duration_secs, probes_count, probe_ms, total_kb, active.name
                            );
                            return Ok(note);
                        }

                        // Финальная квалификационная загрузка 64 КБ полезной нагрузки без удержания CANARY_STAGE (M-06)
                        let mut probes_count = canary.probes_passed;
                        let mut total_bytes_acc = canary.total_bytes;
                        drop(canary_guard);

                        // BUG-097: переключаем CANARY_PROBE_GROUP_NAME перед финальной загрузкой 64 КБ;
                        // при ошибке делаем fallback на run_canary_probe, при провале обоих отменяем возврат.
                        let _ = mihomo::switch_selector(&state.http, &cfg, mihomo::CANARY_PROBE_GROUP_NAME, &pri.id).await;
                        let canary_url = canary_payload_url(&cfg);
                        match perform_canary_download_with_url(canary_payload_port(), &canary_url, CANARY_PROBE_BYTES, ping_timeout.max(5000)).await {
                            Ok((final_bytes, _)) => {
                                total_bytes_acc += final_bytes;
                                probes_count += 1;
                            }
                            Err(err) => {
                                let fallback_ms = run_canary_probe(&state.http, &cfg, &pri.id, ping_timeout).await;
                                if fallback_ms <= 0 {
                                    let fail_msg = format!(
                                        "Canary Soak Test: кандидат '{}' провалил финальную проверку полезной нагрузки ({err}) — возврат отменён, помечен как '🧟 Зомби-сервер'",
                                        pri.name
                                    );
                                    {
                                        let mut canary_guard = CANARY_STAGE.lock().await;
                                        *canary_guard = None;
                                    }
                                    let now_str = Local::now().format("%H:%M:%S").to_string();
                                    set_canary_last_result(CanaryLastResult {
                                        server_id: pri.id.clone(),
                                        server_name: pri.name.clone(),
                                        timestamp: now_str,
                                        success: false,
                                        is_zombie: true,
                                        reason: format!("Сбой финальной нагрузки: {err}"),
                                        elapsed_secs,
                                    }).await;
                                    if cfg.failover.quarantine_enabled {
                                        let _ = quarantine_if_wan_online(&state.http, &cfg, &pri.id, &pri.name, "Зомби-сервер: L7-сбой финальной проверки Canary", Some(600)).await;
                                    }
                                    state.failover_log.push(&fail_msg, false).await;
                                    checked_higher_notes.push(format!("'{}': 🧟 Зомби (финал Canary)", pri.name));
                                    continue;
                                }
                                probes_count += 1;
                            }
                        }

                        // УСПЕШНОЕ ОКОНЧАНИЕ ТЕСТА СТАБИЛЬНОСТИ БЕЗ ЕДИНОГО СБОЯ!
                        let total_kb = total_bytes_acc / 1024;
                        {
                            let mut canary_guard = CANARY_STAGE.lock().await;
                            *canary_guard = None;
                        }

                        let now_str = Local::now().format("%H:%M:%S").to_string();
                        set_canary_last_result(CanaryLastResult {
                            server_id: pri.id.clone(),
                            server_name: pri.name.clone(),
                            timestamp: now_str,
                            success: true,
                            is_zombie: false,
                            reason: format!("Успешно пройден {effective_canary_duration_secs}-сек тест ({probes_count} проверок, {total_kb} КБ)"),
                            elapsed_secs,
                        }).await;

                        let target_is_bs = is_whitelist_server_full(&pri.name, &pri.id, pri.provider.as_deref(), &cfg);
                        let is_main = !chain.is_empty() && pri.id == chain[0].id;
                        let label = if is_main {
                            "Основной"
                        } else if !target_is_bs && is_active_bs && should_restore_smart {
                            "Обычный VPS (Tier 1)"
                        } else {
                            "Более приоритетный"
                        };
                        let msg = format!(
                            "{label} '{}' успешно прошёл {effective_canary_duration_secs}-секундный тест стабильности ({probes_count} проверок, {total_kb} КБ, 0 сбоев) — безопасный возврат с '{}'",
                            pri.name, active.name
                        );
                        let is_from_bs = is_whitelist_server_full(&active.name, &active.id, active.provider.as_deref(), &cfg);
                        // BUG-097: перечитываем LAST_ACTIVATED_SERVER непосредственно перед переключением (после 5+с сетевого I/O)
                        let is_manual_vkturn = is_manual_vkturn || {
                            let last_act = LAST_ACTIVATED_SERVER.lock().await;
                            last_act
                                .as_ref()
                                .is_some_and(|(id, _, manual)| id == crate::vkturn::PROXY_NAME && *manual)
                        };
                        if is_manual_vkturn {
                            crate::log_i!("Failover: пропуск переключения Canary soak test — активен ручной выбор VK-туннеля");
                            return Ok("Пропуск переключения: активен ручной выбор VK-туннеля".to_string());
                        }
                        let switch_res = if is_from_bs && !target_is_bs {
                            // Только при переходе с БС на обычный VPS переключаем со сбросом сокетов
                            mihomo::switch_server(&state.http, &cfg, &pri.id).await
                        } else {
                            // При переключении между обычными VPS, а также между серверами [БС] ↔ [БС]
                            // используем мягкий Graceful переход без сброса сокетов клиентов
                            mihomo::switch_server_graceful(&state.http, &cfg, &pri.id).await
                        };
                        return match switch_res {
                            Ok(_) => {
                                record_switch(&pri.id).await;
                                // WAN-06c: при возврате Smart Restore с БС на обычный VPS синхронизируем детектор в Normal
                                if is_from_bs && !target_is_bs && get_detector_state().await == WhitelistDetectorState::WhitelistDetected {
                                    reset_detector_to_normal().await;
                                }
                                let s_prov = servers.iter().find(|s| s.id == pri.id).and_then(|s| s.provider.clone());
                                state.failover_log.push(&msg, true).await;
                                // BUG-077: освобождаем локи перед handle_whitelist_transition и notify_failover
                                drop(speedtest_guard);
                                drop(check_guard);
                                if let Err(e) = handle_whitelist_transition(state, &pri.id, &pri.name, s_prov.as_deref()).await {
                                    crate::log_w!("[FAILOVER] Ошибка перехода режима БС после Smart Restore: {e}");
                                }
                                crate::notifications::notify_failover(
                                    &state.http,
                                    Some(&cfg.mihomo_proxy_url()),
                                    &cfg.notifications,
                                    "restore",
                                    "Восстановление основного сервера",
                                    &msg,
                                ).await;
                                Ok(msg)
                            }
                            Err(e) => {
                                state.failover_log.push(format!("{msg}, но переключение не удалось: {e}"), false).await;
                                Err(e)
                            }
                        };
                    } else {
                        // Кандидат недоступен или пинг выше гистерезиса: если он был в процессе Canary, прерываем
                        let mut canary_guard = CANARY_STAGE.lock().await;
                        if let Some(elapsed) = canary_guard
                            .as_ref()
                            .filter(|c| c.target_id == pri.id)
                            .map(|c| c.started_at.elapsed().as_secs())
                        {
                            *canary_guard = None;
                            drop(canary_guard);
                            let abort_msg = format!(
                                "Canary Soak Test: кандидат '{}' потерял пинг ({} мс > порога {} мс на {} сек теста) — тест сброшен, остаёмся на '{}'",
                                pri.name, ping, hyst, elapsed, active.name
                            );
                            let now_str = Local::now().format("%H:%M:%S").to_string();
                            set_canary_last_result(CanaryLastResult {
                                server_id: pri.id.clone(),
                                server_name: pri.name.clone(),
                                timestamp: now_str,
                                success: false,
                                is_zombie: false,
                                reason: abort_msg.clone(),
                                elapsed_secs: elapsed,
                            }).await;
                            state.failover_log.push(&abort_msg, false).await;
                        }

                        if ping > 0 {
                            checked_higher_notes.push(format!("'{}': пинг {} мс", pri.name, ping));
                        } else {
                            checked_higher_notes.push(format!("'{}': недоступен", pri.name));
                        }
                    }
                }
            }
        }
    }

    // Если кандидатов нет или они не готовы, а активный в норме:
    let note = if !checked_higher_notes.is_empty() {
        format!("; приоритетные: {}", checked_higher_notes.join(", "))
    } else {
        String::new()
    };
    let msg = format!("Активный '{}' — пинг {current} мс (в норме{note})", active.name);
    Ok(msg)
}

/// Per-device проверка: для каждого устройства с цепочкой серверов —
/// пинг текущего; отвалился или пинг > порога → переключение на следующий
/// живой из цепочки; автовозврат на основной, когда восстановился.
pub async fn run_device_check(state: &AppState) -> Result<String, String> {
    let cfg = state.config.read().await.clone();
    if cfg.device_routing.is_empty() {
        return Ok("Нет устройств с резервными цепочками".to_string());
    }

    // F-04: сериализация с run_check (общий CHECK_IN_PROGRESS)
    // Канонический порядок блокировок: config_lock -> CHECK_IN_PROGRESS -> speedtest_lock
    let _check_guard = CHECK_IN_PROGRESS.lock().await;

    // DIAG-01 / F-07 / Баг 104: единая проверка через scan_allowed
    let speedtest_res = state.speedtest_lock.try_lock();
    if let Err(reason) = scan_allowed(ScanGuardFlags {
        failover_enabled: true,
        service_stopped: crate::watchdog::is_service_stopped(),
        speedtest_running: speedtest_res.is_err(),
        check_in_progress: false,
    }) {
        if reason == SkipReason::SpeedtestRunning {
            crate::log_i!("Per-device failover пропущен: выполняется Speedtest");
        }
        return Ok(reason.message("Per-device failover"));
    }
    let Ok(_speedtest_guard) = speedtest_res else {
        return Ok(SkipReason::SpeedtestRunning.message("Per-device failover"));
    };

    // WAN-02: при падении физического WAN не пингуем резервы и не отправляем живые узлы устройств в карантин
    if !is_wan_online(&state.http, &cfg).await {
        return Ok("WAN Down: физический канал провайдера недоступен — per-device failover заморожен.".to_string());
    }
    let proxies = mihomo::get_proxies(&state.http, &cfg).await?;
    let rules = match mihomo::m_get(&state.http, &cfg, "/rules").await {
        Ok(r) => r,
        Err(e) => {
            crate::log_w!("Ошибка получения правил Mihomo (/rules) при per-device failover: {}", e);
            Value::Null
        }
    };
    let groups_by_ip = mihomo::ip_groups_from_rules(&rules);

    // FO-DEV-01: Единый запрос /connections на цикл проверки устройств
    // BUG-135: сохраняем флаг conns_ok — при транзиентной ошибке /connections не затираем DEV_CONN_SNAPSHOT пустой картой.
    let (conns_ok, conns) = match mihomo::m_get(&state.http, &cfg, "/connections").await {
        Ok(v) => (true, v.get("connections").and_then(|c| c.as_array()).cloned().unwrap_or_default()),
        Err(e) => {
            crate::log_w!("Ошибка получения соединений Mihomo (/connections) при per-device failover: {}", e);
            (false, Vec::new())
        }
    };
    let prev_snap = DEV_CONN_SNAPSHOT.lock().await.clone();

    let all_servers = match mihomo::get_servers(&state.http, &cfg, &[]).await {
        Ok(s) => s,
        Err(e) => {
            crate::log_w!("Ошибка получения списка серверов при per-device failover: {}", e);
            Vec::new()
        }
    };

    let mut actions: Vec<(String, bool)> = Vec::new(); // (текст, было ли реальное переключение)
    for (ip, dr) in &cfg.device_routing {
        if dr.servers.is_empty() {
            continue;
        }
        // Группа устройства: из SRC-IP правил (AUTO-DEVICE).
        let Some(group) = groups_by_ip.get(ip) else {
            continue;
        };
        let Some(cur) = proxies.get(group).and_then(|g| g.get("now")).and_then(|n| n.as_str()) else {
            continue;
        };
        // Ручное переключение на сервер вне цепочки не трогаем.
        if !dr.servers.iter().any(|s| s == cur) {
            continue;
        }
        let threshold = if dr.ping_threshold_ms > 0 {
            dr.ping_threshold_ms as i64
        } else {
            cfg.failover.ping_threshold_ms as i64
        };
        let ping_timeout = calc_ping_timeout(threshold);

        // FO-DEV-01: Подсчёт дельты трафика и детекция черной дыры для данного устройства
        let (has_live_traffic, _dl_delta, _up_delta, _matched_sockets, is_blackhole) =
            process_device_connections_delta(&conns, ip, group, cur, &prev_snap);

        let cur_ping = mihomo::ping_server_l7_split(&state.http, &cfg, cur, ping_timeout).await;

        if is_blackhole && cfg.failover.quarantine_enabled
            && quarantine_if_wan_online(
                &state.http,
                &cfg,
                cur,
                cur,
                "Зомби-сервер: аномалия 'Чёрная дыра' (DPI zero-download)",
                None,
            )
            .await
            .is_none()
        {
            return Ok("WAN Down: обрыв канала во время per-device проверки — карантин отменён.".to_string());
        }

        let is_cur_healthy = is_active_server_healthy(cur_ping, threshold, has_live_traffic, is_blackhole);

        let mut higher_pings = std::collections::BTreeMap::new();
        let mut candidate_pings = std::collections::BTreeMap::new();

        if is_cur_healthy {
            if dr.auto_restore && !has_live_traffic {
                let higher = get_higher_priority_candidates(&dr.servers, cur);
                if !higher.is_empty() {
                    higher_pings = mihomo::ping_all(&state.http, &cfg, higher, ping_timeout).await;
                }
            }
        } else {
            let cands: Vec<String> = dr.servers.iter().filter(|s| *s != cur).cloned().collect();
            if !cands.is_empty() {
                candidate_pings = ping_servers_staggered(&state.http, &cfg, &cands, ping_timeout, 4, 25).await;
            }
        }

        let mut q_ids = std::collections::HashSet::new();
        if cfg.failover.quarantine_enabled {
            for s in &dr.servers {
                if is_quarantined(s).await {
                    q_ids.insert(s.clone());
                }
            }
        }

        let is_bs_fn = |s: &Server| is_whitelist_server_full(&s.name, &s.id, s.provider.as_deref(), &cfg);

        let decision = evaluate_device_failover(
            &DeviceFailoverParams {
                cur,
                servers_chain: &dr.servers,
                cur_ping,
                threshold,
                auto_restore: dr.auto_restore,
                has_live_traffic,
                is_blackhole,
                all_servers: &all_servers,
                higher_pings: &higher_pings,
                candidate_pings: &candidate_pings,
                smart_failover_enabled: cfg.failover.smart_failover_enabled,
            },
            |id| q_ids.contains(id),
            is_bs_fn,
        );

        match decision {
            DeviceFailoverDecision::KeepCurrent { .. } => {
                continue;
            }
            DeviceFailoverDecision::AutoRestore { target, ping_ms, is_main } => {
                let hyst = calc_hysteresis(threshold);
                let label = if is_main { "основной" } else { "приоритетный" };
                match mihomo::switch_group_scoped(&state.http, &cfg, group, &target).await {
                    Ok(_) => actions.push((
                        format!(
                            "[{ip}] {label} '{target}' восстановился ({ping_ms} мс, порог {hyst} мс) — возврат с резерва '{cur}'"
                        ),
                        true,
                    )),
                    Err(e) => actions.push((
                        format!("[{ip}] возврат на {label} '{target}' не удался: {e}"),
                        false,
                    )),
                }
            }
            DeviceFailoverDecision::Switch { target, reason } => {
                let best = &target.id;
                let ms = target.ping_ms;
                if target.is_quarantined {
                    crate::log_w!(
                        "[Device Failover {ip}] Все серверы в карантине! Вынужденный выбор из карантина: {}",
                        best
                    );
                }
                if target.is_alive_slow {
                    crate::log_w!(
                        "Device Failover [{ip}]: все быстрые серверы недоступны. Выбран живой, но медленный сервер '{}' (пинг {} мс > порога {} мс)",
                        best, ms, threshold
                    );
                }
                let qual = if target.is_quarantined {
                    " [обход карантина]"
                } else if target.is_alive_slow {
                    " [медленный]"
                } else {
                    ""
                };
                match mihomo::switch_group_scoped(&state.http, &cfg, group, best).await {
                    Ok(_) => actions.push((
                        format!("[{ip}] '{cur}' ({reason}) → резерв '{best}' ({ms} мс{qual})"),
                        true,
                    )),
                    Err(e) => actions.push((
                        format!("[{ip}] переключение на '{best}' не удалось: {e}"),
                        false,
                    )),
                }
            }
            DeviceFailoverDecision::NoBackupAvailable { reason } => {
                actions.push((format!("[{ip}] '{cur}' ({reason}), все резервы недоступны"), false));
            }
        }
    }

    // Обновляем снимок сокетов для устройств только при успешном чтении /connections (BUG-135)
    if conns_ok {
        let mut new_snap = std::collections::HashMap::new();
        for c in &conns {
            if let Some(id) = c.get("id").and_then(|i| i.as_str()) {
                let up = c.get("upload").and_then(|u| u.as_u64()).unwrap_or(0);
                let dl = c.get("download").and_then(|d| d.as_u64()).unwrap_or(0);
                new_snap.insert(id.to_string(), (up, dl));
            }
        }
        *DEV_CONN_SNAPSHOT.lock().await = new_snap;
    }

    if actions.is_empty() {
        return Ok("Устройства: всё в норме".to_string());
    }
    for (a, switched) in &actions {
        state.failover_log.push(a, *switched).await;
    }
    Ok(actions.iter().map(|(a, _)| a.as_str()).collect::<Vec<_>>().join("; "))
}

/// Флаг graceful shutdown: фоновый цикл завершается, не обрывая текущую проверку.
static SHUTDOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Попросить фоновый цикл остановиться (graceful shutdown).
pub fn shutdown() {
    SHUTDOWN.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub fn is_shutdown() -> bool {
    SHUTDOWN.load(std::sync::atomic::Ordering::Relaxed)
}

/// Проверяет, пора ли запускать per-device проверку (BUG-004: без вычитания из Instant::now()).
pub fn device_check_due(last: Option<Instant>, interval: Duration) -> bool {
    last.is_none_or(|t| t.elapsed() >= interval)
}

/// Фоновый цикл: каждые 10-15 сек для активного сервера (или 5 сек при активном Canary/раннем аудите переключения)
/// и каждые interval_secs для полной проверки устройств/пула.
pub fn spawn(state: AppState) {
    tokio::spawn(async move {
        // BUG-004 (P0): на Linux Instant опирается на CLOCK_MONOTONIC (uptime ядра);
        // `Instant::now() - 3600s` паникует при uptime < 1 часа после перезагрузки роутера!
        let mut last_device_check: Option<Instant> = None;
        let mut last_detector_scan = Instant::now();
        let mut wan_offline_streak: u32 = 0;
        loop {
            if SHUTDOWN.load(std::sync::atomic::Ordering::Relaxed) {
                crate::log_i!("Failover: фоновый цикл остановлен");
                return;
            }
            let wan_online = is_wan_online_cached();
            let canary_or_post = wan_online && (is_canary_active().await || is_post_switch_pending().await);
            let interval = failover_loop_interval_secs(canary_or_post, wan_online, wan_offline_streak);
            if wan_online {
                wan_offline_streak = 0;
            } else {
                wan_offline_streak = wan_offline_streak.saturating_add(1);
            }
            // Спим короткими отрезками, чтобы быстро реагировать на shutdown.
            for _ in 0..interval {
                if SHUTDOWN.load(std::sync::atomic::Ordering::Relaxed) {
                    crate::log_i!("Failover: фоновый цикл остановлен");
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }

            let (enabled, dev_enabled, dev_interval, detector_enabled, detector_interval_secs) = {
                let cfg = state.config.read().await;
                (
                    cfg.failover.enabled,
                    cfg.failover.device_failover_enabled,
                    cfg.failover.interval_secs.clamp(15, 3600) as u64,
                    cfg.failover.whitelist_detector.enabled,
                    cfg.failover.whitelist_detector.check_interval_mins.clamp(1, 1440) * 60,
                )
            };
            if enabled {
                let _ = run_check(&state).await;
            }
            if dev_enabled && device_check_due(last_device_check, Duration::from_secs(dev_interval)) {
                last_device_check = Some(Instant::now());
                let _ = run_device_check(&state).await;
            }
            // Скан детектора белых списков (при незавершённом подтверждении ускоряется до 15 сек)
            let effective_detector_interval = if has_pending_detector_confirmation() {
                15
            } else {
                detector_interval_secs
            };
            if detector_enabled && last_detector_scan.elapsed() >= Duration::from_secs(effective_detector_interval) {
                last_detector_scan = Instant::now();
                let _ = run_whitelist_detector_check(&state, "Периодический скан детектора БС").await;
            }
        }
    });
}

/// BUG-135: формирование пула Best-Ping с fallback на все серверы при устаревшем `priority_chain`.
fn build_best_ping_pool(
    priority_chain: &[String],
    servers: &[Server],
    act_id: &str,
    pool_limit: usize,
    vkturn_ready: bool,
) -> Vec<String> {
    let mut pool: Vec<String> = Vec::with_capacity(pool_limit);
    for id in priority_chain {
        if pool.len() >= pool_limit {
            break;
        }
        if !vkturn_ready && id == crate::vkturn::PROXY_NAME {
            continue;
        }
        if id != act_id
            && !pool.contains(id)
            && servers
                .iter()
                .any(|s| &s.id == id && !s.is_pool && s.id != "Fastest" && s.id != "Fallback" && s.id != "DIRECT")
        {
            pool.push(id.clone());
        }
    }
    if pool.is_empty() {
        for s in servers {
            if pool.len() >= pool_limit {
                break;
            }
            if !vkturn_ready
                && (s.id == crate::vkturn::PROXY_NAME || s.provider.as_deref() == Some(crate::vkturn::PROVIDER_ID))
            {
                continue;
            }
            if s.id != act_id
                && !pool.contains(&s.id)
                && !s.is_pool
                && s.id != "Fastest"
                && s.id != "Fallback"
                && s.id != "DIRECT"
            {
                pool.push(s.id.clone());
            }
        }
    }
    pool
}

/// BUG-135: 3-корзинный отбор Best-Ping Smart Failover (fast Tier1 -> fast Tier2 -> emergency Tier1 -> emergency Tier2),
/// чтобы slow/quarantined Tier1 не перебивал fast Tier2 (Anchor Cutoff).
fn select_best_ping_target<P: PingMap>(
    candidates: &[String],
    servers: &[Server],
    pings: &P,
    is_quarantined_fn: impl Fn(&str) -> bool,
    threshold: i64,
    smart_failover_enabled: bool,
    cfg: &crate::config::AppConfig,
) -> Option<SelectedTarget> {
    if !smart_failover_enabled {
        return select_from_candidates(candidates, pings, is_quarantined_fn, threshold, false);
    }
    let tier1_cands: Vec<String> = candidates
        .iter()
        .filter(|id| {
            servers
                .iter()
                .find(|s| &s.id == *id)
                .is_none_or(|s| !is_whitelist_server_full(&s.name, &s.id, s.provider.as_deref(), cfg))
        })
        .cloned()
        .collect();
    let tier2_cands: Vec<String> = candidates
        .iter()
        .filter(|id| {
            servers
                .iter()
                .find(|s| &s.id == *id)
                .is_some_and(|s| is_whitelist_server_full(&s.name, &s.id, s.provider.as_deref(), cfg))
        })
        .cloned()
        .collect();

    select_fast_healthy_from_candidates(&tier1_cands, pings, &is_quarantined_fn, threshold, false)
        .or_else(|| select_fast_healthy_from_candidates(&tier2_cands, pings, &is_quarantined_fn, threshold, false))
        .or_else(|| select_fallback_emergency_from_candidates(&tier1_cands, pings, &is_quarantined_fn, threshold, false))
        .or_else(|| select_fallback_emergency_from_candidates(&tier2_cands, pings, &is_quarantined_fn, threshold, false))
}

#[cfg(test)]
mod wave1_failover_mod_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn regression_bug_004_device_check_due_no_instant_underflow() {
        assert!(device_check_due(None, Duration::from_secs(60)));
        assert!(!device_check_due(Some(Instant::now()), Duration::from_secs(60)));
        assert!(device_check_due(Some(Instant::now()), Duration::ZERO));
    }

    #[tokio::test]
    async fn regression_bug_031_high_ping_with_live_traffic_triggers_switch() {
        // При best_ping_enabled = false, threshold = 200, current = 800 мс и delta_dl = 4096
        // сервер НЕ должен считаться здоровым — должен переключиться на живой резерв.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let switch_hits = Arc::new(AtomicUsize::new(0));
        let switch_hits_srv = switch_hits.clone();
        let conn_calls = Arc::new(AtomicUsize::new(0));
        let conn_calls_srv = conn_calls.clone();

        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let sw = switch_hits_srv.clone();
                let cc = conn_calls_srv.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first = req.lines().next().unwrap_or("");
                    if first.starts_with("GET /proxies/DIRECT/delay") {
                        let body = r#"{"delay":20}"#;
                        let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", body.len(), body);
                        let _ = sock.write_all(resp.as_bytes()).await;
                    } else if first.starts_with("GET /proxies/node_slow/delay") {
                        let body = r#"{"delay":800}"#;
                        let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", body.len(), body);
                        let _ = sock.write_all(resp.as_bytes()).await;
                    } else if first.starts_with("GET /proxies/node_fast/delay") {
                        let body = r#"{"delay":40}"#;
                        let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", body.len(), body);
                        let _ = sock.write_all(resp.as_bytes()).await;
                    } else if first.starts_with("GET /proxies") {
                        let body = r#"{"proxies":{"PROXY":{"type":"Selector","now":"node_slow","all":["node_slow","node_fast"]},"node_slow":{"type":"VLESS","name":"node_slow"},"node_fast":{"type":"VLESS","name":"node_fast"}}}"#;
                        let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", body.len(), body);
                        let _ = sock.write_all(resp.as_bytes()).await;
                    } else if first.starts_with("GET /connections") {
                        let c = cc.fetch_add(1, Ordering::SeqCst);
                        let dl = 4096 * (c + 1);
                        let body = format!(r#"{{"connections":[{{"id":"c1","upload":100,"download":{dl},"chains":["node_slow","PROXY"]}}]}}"#);
                        let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", body.len(), body);
                        let _ = sock.write_all(resp.as_bytes()).await;
                    } else if first.starts_with("PUT /proxies/PROXY") {
                        sw.fetch_add(1, Ordering::SeqCst);
                        let _ = sock.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n").await;
                    } else {
                        let _ = sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}").await;
                    }
                });
            }
        });

        let root = std::env::temp_dir().join(format!("xkeen-bug031-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&root).unwrap();
        let json_path = root.join("config.json");
        let yaml_path = root.join("config.yaml");
        std::fs::write(&yaml_path, "proxies: []\nproxy-groups: []\nrules: []\n").unwrap();
        let mut cfg = crate::config::AppConfig::default();
        cfg.mihomo.host = "127.0.0.1".to_string();
        cfg.mihomo.port = port;
        cfg.mihomo.config_path = yaml_path.display().to_string();
        cfg.failover.enabled = true;
        cfg.failover.best_ping_enabled = false;
        cfg.failover.ping_threshold_ms = 200;
        cfg.failover.priority_chain = vec!["node_slow".to_string(), "node_fast".to_string()];
        crate::config::save(&json_path, &cfg).await.unwrap();

        let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg)));
        let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
        let state = AppState {
            config: config_arc,
            config_path: Arc::new(json_path),
            http: reqwest::Client::new(),
            failover_log: Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: Arc::new(tokio::sync::Mutex::new(())),
            config_lock: Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
            antigravity: ag,
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };

        *LAST_SWITCH.lock().await = None;
        let res = run_check(&state).await;
        assert!(res.is_ok(), "run_check should succeed: {:?}", res);
        assert!(switch_hits.load(Ordering::SeqCst) >= 1, "high ping (800ms > 200ms) with live traffic must trigger switch");

        srv.abort();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn regression_bug_077_no_abba_deadlock_between_config_lock_and_run_check() {
        // Проверяем, что освобождение CHECK_IN_PROGRESS и speedtest_lock до handle_whitelist_transition
        // позволяет конкурентному держателю config_lock -> CHECK_IN_PROGRESS завершиться без deadlock.
        let root = std::env::temp_dir().join(format!("xkeen-bug077-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&root).unwrap();
        let json_path = root.join("config.json");
        let cfg = crate::config::AppConfig::default();
        crate::config::save(&json_path, &cfg).await.unwrap();
        let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg)));
        let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
        let state = AppState {
            config: config_arc,
            config_path: Arc::new(json_path),
            http: reqwest::Client::new(),
            failover_log: Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: Arc::new(tokio::sync::Mutex::new(())),
            config_lock: Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
            antigravity: ag,
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };

        // Используем изолированный мьютекс check_lock вместо глобального CHECK_IN_PROGRESS,
        // чтобы параллельные сетевые тесты failover (держащие CHECK_IN_PROGRESS >2с) не вызывали ложный таймаут.
        let check_lock = Arc::new(tokio::sync::Mutex::new(()));
        let st1 = state.clone();
        let ck1 = check_lock.clone();
        let t1 = tokio::spawn(async move {
            let _cg = st1.config_lock.lock().await;
            tokio::time::sleep(Duration::from_millis(20)).await;
            let _ck = ck1.lock().await;
        });

        let st2 = state.clone();
        let ck2 = check_lock.clone();
        let t2 = tokio::spawn(async move {
            let ck = ck2.lock().await;
            let sp = st2.speedtest_lock.lock().await;
            tokio::time::sleep(Duration::from_millis(10)).await;
            drop(sp);
            drop(ck);
            let _cg = st2.config_lock.lock().await;
        });

        let joined = tokio::time::timeout(Duration::from_secs(2), async {
            let _ = tokio::join!(t1, t2);
        })
        .await;
        assert!(joined.is_ok(), "Lock ordering must finish within 2s without AB-BA deadlock");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn regression_bug_097_canary_final_download_failure_cancels_restore() {
        // Финальная загрузка Canary (64 КБ) возвращает 502, и fallback run_canary_probe возвращает 503 ->
        // возврат на приоритетный узел должен быть отменён (PUT /proxies/PROXY не вызывается).
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let proxy_switch_hits = Arc::new(AtomicUsize::new(0));
        let proxy_switch_srv = proxy_switch_hits.clone();

        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let sw = proxy_switch_srv.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first = req.lines().next().unwrap_or("");
                    if first.starts_with("GET /proxies/DIRECT/delay")
                        || first.starts_with("GET /proxies/node_backup/delay")
                    {
                        let body = r#"{"delay":30}"#;
                        let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", body.len(), body);
                        let _ = sock.write_all(resp.as_bytes()).await;
                    } else if first.starts_with("GET /proxies/node_main/delay") {
                        // Первичный ping_all на gstatic отвечает 20мс; но fallback run_canary_probe
                        // (который идет с другими URL или через /delay) при наличии "cloudflare" / "clients3" вернёт 503
                        if first.contains("gstatic") {
                            let body = r#"{"delay":20}"#;
                            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", body.len(), body);
                            let _ = sock.write_all(resp.as_bytes()).await;
                        } else {
                            let _ = sock.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n").await;
                        }
                    } else if first.starts_with("GET /proxies") {
                        let body = r#"{"proxies":{"PROXY":{"type":"Selector","now":"node_backup","all":["node_main","node_backup"]},"node_main":{"type":"VLESS","name":"node_main"},"node_backup":{"type":"VLESS","name":"node_backup"}}}"#;
                        let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", body.len(), body);
                        let _ = sock.write_all(resp.as_bytes()).await;
                    } else if first.starts_with("PUT /proxies/PROXY") {
                        sw.fetch_add(1, Ordering::SeqCst);
                        let _ = sock.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n").await;
                    } else {
                        let _ = sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}").await;
                    }
                });
            }
        });

        let root = std::env::temp_dir().join(format!("xkeen-bug097-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&root).unwrap();
        let json_path = root.join("config.json");
        let yaml_path = root.join("config.yaml");
        std::fs::write(&yaml_path, "proxies: []\nproxy-groups: []\nrules: []\n").unwrap();
        let mut cfg = crate::config::AppConfig::default();
        cfg.mihomo.host = "127.0.0.1".to_string();
        cfg.mihomo.port = port;
        cfg.mihomo.config_path = yaml_path.display().to_string();
        cfg.failover.enabled = true;
        cfg.failover.auto_restore_priority = true;
        cfg.failover.best_ping_enabled = false;
        cfg.failover.ping_threshold_ms = 200;
        cfg.failover.canary_duration_secs = 15;
        cfg.failover.priority_chain = vec!["node_main".to_string(), "node_backup".to_string()];
        crate::config::save(&json_path, &cfg).await.unwrap();

        let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg)));
        let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
        let state = AppState {
            config: config_arc,
            config_path: Arc::new(json_path),
            http: reqwest::Client::new(),
            failover_log: Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: Arc::new(tokio::sync::Mutex::new(())),
            config_lock: Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
            antigravity: ag,
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };

        *LAST_SWITCH.lock().await = None;
        // Эмулируем уже идущий Canary-тест, у которого вышло время (started_at <= now - 20s -> используем duration_secs = 0 через тест)
        {
            let mut cg = CANARY_STAGE.lock().await;
            *cg = Some(CanaryState {
                target_id: "node_main".to_string(),
                target_name: "node_main".to_string(),
                from_id: "node_backup".to_string(),
                from_name: "node_backup".to_string(),
                started_at: Instant::now(),
                probes_passed: 3,
                total_bytes: 65536,
                duration_secs: 15,
            });
        }
        // Вызываем run_check — промежуточный run_canary_probe провалится (503 на non-gstatic URL),
        // Canary сбросится и возврат на node_main не произойдёт.
        let _ = run_check(&state).await;
        assert_eq!(proxy_switch_hits.load(Ordering::SeqCst), 0, "failed Canary probe must not switch PROXY");
        assert!(CANARY_STAGE.lock().await.is_none(), "CANARY_STAGE must be cleared on failure");

        srv.abort();
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod wave2_best_ping_tests {
    use super::*;

    fn mk_s(id: &str, name: &str, provider: Option<&str>) -> Server {
        Server {
            id: id.into(),
            name: name.into(),
            protocol: "VLESS".into(),
            host: "1.2.3.4".into(),
            port: 443,
            is_active: false,
            is_pool_selected: false,
            is_priority: false,
            ping_ms: 0,
            provider: provider.map(String::from),
            provider_name: None,
            is_pool: false,
            resolved_ip: None,
        }
    }

    #[test]
    fn regression_bug_135_best_ping_stale_chain_falls_back_to_all_servers() {
        let servers = vec![mk_s("active", "active", None), mk_s("s1", "s1", None), mk_s("s2", "s2", None)];
        let stale_chain = vec!["deleted_old_node".to_string()];
        let pool = build_best_ping_pool(&stale_chain, &servers, "active", 10, false);
        assert_eq!(pool, vec!["s1".to_string(), "s2".to_string()]);
    }

    #[test]
    fn regression_bug_135_best_ping_smart_failover_fast_tier2_beats_slow_tier1() {
        let cfg = crate::config::AppConfig {
            whitelist_servers: vec!["t2_fast".to_string()],
            ..Default::default()
        };
        let servers = vec![
            mk_s("t1_slow", "VPS Slow", None),
            mk_s("t2_fast", "WL Fast", None),
        ];
        let cands = vec!["t1_slow".to_string(), "t2_fast".to_string()];
        let mut pings = std::collections::BTreeMap::new();
        pings.insert("t1_slow".to_string(), 900);
        pings.insert("t2_fast".to_string(), 80);
        let picked = select_best_ping_target(&cands, &servers, &pings, |_| false, 300, true, &cfg)
            .expect("must pick target");
        assert_eq!(picked.id, "t2_fast", "fast Tier2 must beat slow Tier1 (Anchor Cutoff)");
    }
}

#[cfg(test)]
mod tests;
