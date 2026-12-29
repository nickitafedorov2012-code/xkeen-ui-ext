use std::time::{Instant, Duration};
use crate::AppState;
use super::*;

/// Проверяет, является ли узел сервером белых списков:
/// 1) По ID из `cfg.whitelist_servers`
/// 2) По провайдеру/подписке из `cfg.whitelist_providers`
/// 3) По тегам в названии `[БС]`, `(БС)`, `[WL]`, `(WL)`, `whitelist` (case-insensitive).
#[cfg(test)]
pub fn is_whitelist_server(node_name: &str, node_id: &str, cfg: &crate::config::AppConfig) -> bool {
    is_whitelist_server_full(node_name, node_id, None, cfg)
}

pub fn provider_matches_whitelist(provider: &str, cfg: &crate::config::AppConfig) -> bool {
    crate::whitelist_tags::provider_matches_whitelist(provider, cfg)
}

pub fn is_whitelist_server_full(
    node_name: &str,
    node_id: &str,
    provider: Option<&str>,
    cfg: &crate::config::AppConfig,
) -> bool {
    crate::whitelist_tags::is_whitelist_server_full(node_name, node_id, provider, cfg)
}

/// Баг 4: можно ли после перезагрузки вернуть игровой режим, приостановленный ради БС.
/// Только если Mihomo ответил, активный узел известен и он не БС (с учётом подписок).
pub fn startup_gaming_restore_allowed(
    mihomo_answered: bool,
    active: Option<&crate::mihomo::Server>,
    cfg: &crate::config::AppConfig,
) -> bool {
    if !cfg.whitelist.gaming_suspended || !mihomo_answered {
        return false;
    }
    match active {
        Some(s) => !is_whitelist_server_full(&s.name, &s.id, s.provider.as_deref(), cfg),
        None => false,
    }
}

/// Сообщение при попытке включить игровой режим на узле БС (баг 5).
pub const GAMING_BLOCKED_BY_BS: &str =
    "Сейчас активен сервер белых списков (БС) — игровой режим работает только на обычном сервере";

/// Баг 5: включение игрового режима запрещено, пока активен режим БС или узел БС («строго два канала»).
/// Если включён режим БС (`cfg.whitelist.enabled`), блокируем безусловно (даже если активный узел
/// не удалось получить или у него нет БС-тега). Иначе при известном узле решаем по нему (с учётом
/// подписок), а при неизвестном — по флагу приостановки `gaming_suspended`.
pub fn gaming_enable_blocked_by_bs(cfg: &crate::config::AppConfig, active: Option<&crate::mihomo::Server>) -> bool {
    if cfg.whitelist.enabled {
        return true;
    }
    match active {
        Some(s) => is_whitelist_server_full(&s.name, &s.id, s.provider.as_deref(), cfg),
        None => cfg.whitelist.gaming_suspended,
    }
}

/// Возвращает `true`, если система работает в режиме белых списков, через БС-сервер или VK-туннель.
/// В таком режиме зарубежные DoH/DNS-серверы (`1.1.1.1`, `8.8.8.8`, `dns.google`) заблокированы мобильной сетью.
pub fn is_whitelist_mode_or_bs_server(cfg: &crate::config::AppConfig) -> bool {
    cfg.whitelist.enabled || cfg.whitelist.gaming_suspended || cfg.vkturn.enabled
}

/// Синхронизация селекторной группы '🛡️ Whitelist' в ядре Mihomo при переключении узла.
pub async fn sync_whitelist_on_switch(
    http: &reqwest::Client,
    cfg: &crate::config::AppConfig,
    node_id: &str,
    node_name: &str,
) {
    sync_whitelist_on_switch_with_provider(http, cfg, node_id, node_name, None).await;
}

/// Синхронизация селекторной группы '🛡️ Whitelist' с учётом провайдера узла (BUG-231).
pub async fn sync_whitelist_on_switch_with_provider(
    http: &reqwest::Client,
    cfg: &crate::config::AppConfig,
    node_id: &str,
    node_name: &str,
    provider: Option<&str>,
) {
    if !cfg.whitelist.enabled {
        return;
    }

    let is_auto = is_whitelist_server_full(node_name, node_id, provider, cfg);
    let target_trimmed = cfg.whitelist.target_server.as_deref().map(str::trim).unwrap_or("");
    let should_follow = cfg.whitelist.follow_failover
        || target_trimmed == "follow_failover"
        || target_trimmed.is_empty();
    let matches_target = !node_id.is_empty() && target_trimmed == node_id;

    let resolved_id = if crate::mihomo::is_virtual_free_sub_pool(node_id) {
        crate::mihomo::resolve_virtual_pool_target(http, cfg, node_id)
            .await
            .unwrap_or_else(|_| node_id.to_string())
    } else {
        node_id.to_string()
    };

    let prev_wl_now = match crate::mihomo::get_proxies(http, cfg).await {
        Ok(proxies) => proxies
            .get(crate::routing::WHITELIST_GROUP_NAME)
            .and_then(|v| v.get("now"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        Err(_) => String::new(),
    };

    // Дедупликация: пропускаем только если тот же узел, прошло < 2 сек И селектор 🛡️ Whitelist в рантайме уже на нём
    {
        let mut last_sync = LAST_WHITELIST_SYNC.lock().await;
        if let Some((ref last_id, ref last_time)) = *last_sync {
            if last_id == &resolved_id
                && last_time.elapsed() < Duration::from_secs(2)
                && !resolved_id.is_empty()
                && prev_wl_now == resolved_id
            {
                return;
            }
        }
        *last_sync = Some((resolved_id.clone(), Instant::now()));
    }

    if !resolved_id.is_empty() && (should_follow || matches_target) {
        // Только селектор: никогда не вызываем здесь полный switch_group, чтобы не рвать LAN-сессии,
        // а после переключения точечно закрываем только прокси-сокеты прежней цели группы 🛡️ Whitelist.
        let mut switched_ok = false;
        match crate::mihomo::switch_selector(http, cfg, crate::routing::WHITELIST_GROUP_NAME, &resolved_id).await {
            Ok(_) => switched_ok = true,
            Err(e) => {
                crate::log_w!(
                    "[FAILOVER] Первая попытка синхронизации '{}' -> '{}' не удалась: {} — повторяем...",
                    crate::routing::WHITELIST_GROUP_NAME,
                    resolved_id,
                    e
                );
                tokio::time::sleep(Duration::from_millis(150)).await;
                match crate::mihomo::switch_selector(http, cfg, crate::routing::WHITELIST_GROUP_NAME, &resolved_id).await {
                    Ok(_) => switched_ok = true,
                    Err(e2) => {
                        crate::log_e!(
                            "[FAILOVER] Не удалось переключить '{}' на '{}': {}",
                            crate::routing::WHITELIST_GROUP_NAME,
                            resolved_id,
                            e2
                        );
                    }
                }
            }
        }
        if switched_ok && !prev_wl_now.is_empty() && prev_wl_now != resolved_id {
            crate::mihomo::close_server_connections(http, cfg, crate::routing::WHITELIST_GROUP_NAME).await;
            if !prev_wl_now.eq_ignore_ascii_case("direct") {
                crate::mihomo::close_server_connections(http, cfg, &prev_wl_now).await;
            }
        }
    }

    crate::log_i!(
        "[FAILOVER] Whitelist mode active server switched to: {} (auto-detected: {})",
        node_name,
        is_auto
    );
}

/// Переход режима БС после отметки/снятия отметки подписки или сервера (Баг A-11).
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhitelistTransition {
    Enable,
    Disable,
}

/// Чистая функция расчёта автоматического перехода БС после отметки активного узла/подписки (Баг A-11).
#[cfg(test)]
pub fn whitelist_transition_after_marking(
    cfg: &crate::config::AppConfig,
    active_server: Option<(&str, &str, Option<&str>)>,
) -> Option<WhitelistTransition> {
    if !cfg.whitelist.auto_by_failover {
        return None;
    }
    let (node_id, node_name, provider) = active_server?;
    let is_bs = is_whitelist_server_full(node_name, node_id, provider, cfg);
    if is_bs && !cfg.whitelist.enabled {
        return Some(WhitelistTransition::Enable);
    }
    if !is_bs
        && cfg.whitelist.enabled
        && cfg.whitelist.enabled_by == crate::config::WhitelistEnabledBy::Failover
    {
        return Some(WhitelistTransition::Disable);
    }
    None
}

/// Изменение флагов при переходе failover на узел [БС] или обратно (Zero-Touch, баг 108).
/// Возвращает (что-то изменилось, пояснение для журнала).
pub fn apply_whitelist_transition_flags(cfg: &mut crate::config::AppConfig, is_bs: bool) -> (bool, String) {
    let mut changed = false;
    let mut gaming_log = String::new();
    if is_bs {
        if !cfg.whitelist.enabled {
            cfg.whitelist.enabled = true;
            cfg.whitelist.enabled_by = crate::config::WhitelistEnabledBy::Failover;
            changed = true;
        }
        if cfg.gaming.enabled {
            cfg.gaming.enabled = false;
            cfg.whitelist.gaming_suspended = true;
            changed = true;
            gaming_log = " (Игровой режим приостановлен во избежание конфликтов сокетов)".to_string();
        }
    } else {
        // Баг 107: failover выключает БС только если он был включён самим failover (Failover).
        // Если пользователь включил БС вручную (Manual), failover не должен сбрасывать режим.
        if cfg.whitelist.enabled && cfg.whitelist.enabled_by == crate::config::WhitelistEnabledBy::Failover {
            cfg.whitelist.enabled = false;
            changed = true;
        }
        if cfg.whitelist.gaming_suspended {
            cfg.gaming.enabled = true;
            cfg.whitelist.gaming_suspended = false;
            changed = true;
            gaming_log = " (Игровой режим автоматически восстановлен)".to_string();
        }
    }
    (changed, gaming_log)
}

/// Комплексная обработка перехода на сервер с учетом режима Белых списков (Zero-Touch):
/// 1. Если включен auto_by_failover:
///    - Если узел помечен как [БС]: автоматически активирует whitelist.enabled,
///      отключает gaming.enabled (выставляя gaming_suspended = true),
///      синхронизирует селекторную группу 🛡️ Whitelist на новый узел.
///    - Если узел обычный: деактивирует whitelist.enabled,
///      восстанавливает gaming.enabled (если gaming_suspended == true).
/// 2. Применяет правила маршрутизации и сохраняет состояние.
pub async fn handle_whitelist_transition(
    state: &AppState,
    node_id: &str,
    node_name: &str,
    provider: Option<&str>,
) -> Result<(), String> {
    let cfg = state.config.read().await.clone();
    let is_bs = is_whitelist_server_full(node_name, node_id, provider, &cfg);

    if is_bs {
        // Сброс счетчика эпизода белых списков при переходе на сервер БС (Tier 2)
        reset_whitelist_episode_bytes();
    }

    if cfg.whitelist.auto_by_failover {
        // Баг 108: флаги БС/гейминга, config.yaml и reload — одна транзакция. Если ядро не приняло конфиг,
        // ничего не сохраняется и iptables не трогаются: config.json, правила и фаервол не расходятся.
        let mut probe = (**state.config.read().await).clone();
        let (cfg_changed, gaming_log) = apply_whitelist_transition_flags(&mut probe, is_bs);
        if cfg_changed {
            match crate::api::commit_config_with_routing(state, |c| {
                let _ = apply_whitelist_transition_flags(c, is_bs);
            })
            .await
            {
                Ok((cur, applied_yaml)) => {
                    if is_bs {
                        crate::log_i!(
                            "[FAILOVER] 🛡️ Авто-активация режима Белых списков (узел '{}' помечен как [БС]){}",
                            node_name,
                            gaming_log
                        );
                    } else {
                        crate::log_i!(
                            "[FAILOVER] ⚪ Деактивация режима Белых списков (переход на обычный узел '{}'){}",
                            node_name,
                            gaming_log
                        );
                    }
                    // Синхронизируем режимы фаервола и цепочку XKEEN_BS в iptables
                    let ports = crate::routing::redir_ports(&applied_yaml);
                    let (redir_port, tproxy_port) = (ports.redir, ports.tproxy);
                    let dns_port = crate::api::resolve_active_dns_port(&cur);
                    if let Err(e) = crate::api::sync_full_tunnel_modes(&cur, redir_port, tproxy_port, dns_port).await {
                        crate::log_w!("[FAILOVER] Ошибка синхронизации iptables: {}", e);
                    }
                }
                Err(e) => {
                    crate::log_e!("[FAILOVER] Режим Белых списков не переключён — ядро не приняло конфигурацию: {e}");
                    let current_cfg_now = state.config.read().await.clone();
                    let is_wl_now = crate::api::compute_whitelist_mode_active(&current_cfg_now, node_id, node_name, provider);
                    crate::traffic::set_whitelist_active(is_wl_now);
                    return Err(e);
                }
            }
        }

        if is_bs {
            let cur_cfg = state.config.read().await.clone();
            sync_whitelist_on_switch_with_provider(&state.http, &cur_cfg, node_id, node_name, provider).await;
        }
    } else if cfg.whitelist.enabled {
        // BUG-115: делегируем в sync_whitelist_on_switch, чтобы уважать follow_failover и закреплённый target_server
        let cur_cfg = state.config.read().await.clone();
        sync_whitelist_on_switch_with_provider(&state.http, &cur_cfg, node_id, node_name, provider).await;
    }

    // FO-WL-03: Instant telemetry channel sync: актуализируем статус телеметрии сразу,
    // чтобы график мгновенно переключил второй канал между фиолетовым БС и синим VPS без ожидания 15-секундного тика
    let current_cfg_now = state.config.read().await.clone();
    let is_wl_now = crate::api::compute_whitelist_mode_active(&current_cfg_now, node_id, node_name, provider);
    crate::traffic::set_whitelist_active(is_wl_now);
    Ok(())
}

#[cfg(test)]
mod wave1_switcher_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn regression_bug_115_handle_whitelist_transition_respects_pinned_target_server() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let wl_put_hits = Arc::new(AtomicUsize::new(0));
        let wl_put_hits_srv = wl_put_hits.clone();

        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let hits = wl_put_hits_srv.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    if first_line.starts_with("PUT /proxies/") && first_line.contains("Whitelist") {
                        hits.fetch_add(1, Ordering::SeqCst);
                        let _ = sock.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n").await;
                    } else if first_line.starts_with("GET /proxies") {
                        let body = r#"{"proxies":{"🛡️ Whitelist":{"now":"pinned_bs"}}}"#;
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                    } else {
                        let _ = sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}").await;
                    }
                });
            }
        });

        let root = std::env::temp_dir().join(format!("xkeen-bug115-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&root).unwrap();
        let json_path = root.join("config.json");
        let mut cfg = crate::config::AppConfig::default();
        cfg.mihomo.host = "127.0.0.1".to_string();
        cfg.mihomo.port = port;
        cfg.whitelist.enabled = true;
        cfg.whitelist.auto_by_failover = false;
        cfg.whitelist.follow_failover = false;
        cfg.whitelist.target_server = Some("pinned_bs".to_string());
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

        // Переключение обычного VPS при закреплённом target_server не должно трогать группу 🛡️ Whitelist
        handle_whitelist_transition(&state, "de_vps", "DE VPS", None).await.unwrap();
        assert_eq!(wl_put_hits.load(Ordering::SeqCst), 0, "PUT /proxies/🛡️ Whitelist не должен вызываться при follow_failover=false и target_server=Some(pinned_bs)");

        srv.abort();
        let _ = std::fs::remove_dir_all(&root);
    }
}
