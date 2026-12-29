use std::path::Path;
use tokio::time::{sleep, Duration};

use crate::{config, log_i, log_w, mihomo, override_sync, rci, routing, AppState};

pub static SHUTDOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SHUTDOWN_NOTIFY: std::sync::OnceLock<tokio::sync::Notify> = std::sync::OnceLock::new();
pub static SERVICE_MANUALLY_STOPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub static MIHOMO_DOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub static ADGUARD_DOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn shutdown_notify() -> &'static tokio::sync::Notify {
    SHUTDOWN_NOTIFY.get_or_init(tokio::sync::Notify::new)
}

/// Прерываемый сон с мгновенным выходом при сигнале `notify`/`flag` (BUG-075).
async fn sleep_or_notify(
    dur: Duration,
    flag: &std::sync::atomic::AtomicBool,
    notify: &tokio::sync::Notify,
) -> bool {
    if flag.load(std::sync::atomic::Ordering::Acquire) {
        return true;
    }
    let notified = notify.notified();
    tokio::pin!(notified);
    if flag.load(std::sync::atomic::Ordering::Acquire) {
        return true;
    }
    tokio::select! {
        _ = &mut notified => true,
        _ = sleep(dur) => flag.load(std::sync::atomic::Ordering::Acquire),
    }
}

/// Прерываемый сон с мгновенным выходом при сигнале `watchdog::shutdown()` (BUG-075).
async fn sleep_or_shutdown(dur: Duration) -> bool {
    sleep_or_notify(dur, &SHUTDOWN, shutdown_notify()).await
}

pub fn is_mihomo_down() -> bool {
    MIHOMO_DOWN.load(std::sync::atomic::Ordering::Acquire)
}

pub fn set_mihomo_down(down: bool) {
    MIHOMO_DOWN.store(down, std::sync::atomic::Ordering::Release);
}

pub fn is_adguard_down() -> bool {
    ADGUARD_DOWN.load(std::sync::atomic::Ordering::Acquire)
}

pub fn set_adguard_down(down: bool) {
    ADGUARD_DOWN.store(down, std::sync::atomic::Ordering::Release);
}

pub fn shutdown() {
    SHUTDOWN.store(true, std::sync::atomic::Ordering::Release);
    shutdown_notify().notify_waiters();
}

pub fn is_shutdown() -> bool {
    SHUTDOWN.load(std::sync::atomic::Ordering::Acquire)
}

static SERVICE_STOPPED_FLAG_PATH: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Путь флага «службы остановлены паникой» в постоянном хранилище рядом с config.json (A-12).
pub fn service_stopped_flag_path(config_path: &std::path::Path) -> std::path::PathBuf {
    let dir = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    dir.join("xkeen-route-service-stopped.flag")
}

/// Флаг «службы остановлены пользователем / режим паники» на диске (баг 59, A-12):
/// после рестарта панели и перезагрузки роутера failover и сторожа не должны поднимать проксирование.
pub fn init_service_stopped_flag(path: std::path::PathBuf) {
    let stopped = load_service_stopped_flag(&path);
    let _ = SERVICE_STOPPED_FLAG_PATH.set(path);
    SERVICE_MANUALLY_STOPPED.store(stopped, std::sync::atomic::Ordering::Release);
    if stopped {
        log_w!("[WATCHDOG] Службы были остановлены пользователем до перезапуска — режим DIRECT сохранён");
    }
}

pub fn load_service_stopped_flag(path: &std::path::Path) -> bool {
    path.exists()
}

pub fn persist_service_stopped_flag(path: &std::path::Path, stopped: bool) {
    if stopped {
        let _ = crate::transaction::sync_atomic_write_or_remove(path, Some("stopped\n"));
    } else {
        let _ = crate::transaction::sync_atomic_write_or_remove(path, None);
    }
}

pub fn set_service_stopped(stopped: bool) {
    SERVICE_MANUALLY_STOPPED.store(stopped, std::sync::atomic::Ordering::Release);
    if let Some(p) = SERVICE_STOPPED_FLAG_PATH.get() {
        persist_service_stopped_flag(p, stopped);
    }
}

pub fn is_service_stopped() -> bool {
    SERVICE_MANUALLY_STOPPED.load(std::sync::atomic::Ordering::Acquire)
}

#[derive(Clone, Debug)]
struct ServiceTransition {
    state: String,
    progress: u8,
    label: String,
    updated_at: std::time::Instant,
}

static SERVICE_TRANSITION: std::sync::LazyLock<std::sync::RwLock<Option<ServiceTransition>>> =
    std::sync::LazyLock::new(|| std::sync::RwLock::new(None));

/// Максимальное время жизни переходного статуса (защита от залипания при панике/таймауте).
const SERVICE_TRANSITION_TTL_SECS: u64 = 60;

pub fn set_service_transition(state: &str, progress: u8, label: &str) {
    if let Ok(mut guard) = SERVICE_TRANSITION.write() {
        *guard = Some(ServiceTransition {
            state: state.to_string(),
            progress: progress.min(100),
            label: label.to_string(),
            updated_at: std::time::Instant::now(),
        });
    }
}

pub fn clear_service_transition() {
    if let Ok(mut guard) = SERVICE_TRANSITION.write() {
        *guard = None;
    }
}

/// RAII-гард: гарантированно сбрасывает переходный статус сервиса при любом выходе из функции.
pub struct ServiceTransitionGuard;

impl ServiceTransitionGuard {
    pub fn new() -> Self {
        Self
    }
}

impl Drop for ServiceTransitionGuard {
    fn drop(&mut self) {
        clear_service_transition();
    }
}

/// Вычисляет 7-состоянный статус сервиса для GET /api/status:
/// running | starting | restarting | applying | stopping | degraded | stopped.
pub fn compute_service_status(
    service_stopped: bool,
    mihomo_available: bool,
) -> (String, u8, Option<String>) {
    if let Ok(guard) = SERVICE_TRANSITION.read() {
        if let Some(ref tr) = *guard {
            if tr.updated_at.elapsed().as_secs() < SERVICE_TRANSITION_TTL_SECS {
                return (tr.state.clone(), tr.progress, Some(tr.label.clone()));
            }
        }
    }
    if service_stopped {
        return ("stopped".to_string(), 0, None);
    }
    if !mihomo_available || is_mihomo_down() {
        return (
            "degraded".to_string(),
            0,
            Some("Сбой ядра / переподключение…".to_string()),
        );
    }
    ("running".to_string(), 100, None)
}

static LAST_OWN_YAML_HASH: std::sync::LazyLock<std::sync::RwLock<Option<String>>> =
    std::sync::LazyLock::new(|| std::sync::RwLock::new(None));

/// Фиксирует SHA-256 хеш `config.yaml`, записанного самой панелью через `ConfigTx`,
/// чтобы Watchdog не принимал плановые правки (например, `free_sub` или переключение режима) за внешний рестарт XKeen.
pub fn record_own_yaml_write(content_hash: &str) {
    if let Ok(mut guard) = LAST_OWN_YAML_HASH.write() {
        *guard = Some(content_hash.to_string());
    }
}

pub fn is_own_yaml_write(content: &str) -> bool {
    let cur = crate::transaction::compute_content_hash(content);
    LAST_OWN_YAML_HASH
        .read()
        .ok()
        .and_then(|g| g.clone())
        .is_some_and(|saved| saved == cur)
}

/// Фоновый сторожевой процесс (watchdog) для защиты конфигурации config.yaml.
/// Если служба XKeen перезапускается (S05xkeen restart или автообновление по расписанию),
/// XKeen перегенерирует config.yaml, затирая блоки AUTO-DEVICE и AUTO-FORCE.
/// Watchdog отслеживает изменения и мгновенно восстанавливает правила маршрутизации.
pub fn spawn(state: AppState) {
    spawn_schedules_monitor(state.clone());
    spawn_dhcp_device_monitor(state.clone());
    spawn_zapret_monitor(state.clone());
    spawn_community_hostlist_updater(state.clone());
    spawn_zapret_update_checker(state.clone());
    spawn_smart_gaming_monitor(state.clone());
    spawn_adguard_monitor(state.clone());
    spawn_mihomo_health_monitor(state.clone());
    tokio::spawn(async move {
        // Начальная пауза перед запуском монитора
        for _ in 0..10 {
            if SHUTDOWN.load(std::sync::atomic::Ordering::Acquire) {
                return;
            }
            sleep(Duration::from_secs(1)).await;
        }

        let mut last_mtime: Option<std::time::SystemTime> = None;
        let mut last_len: usize = 0;

        loop {
            if sleep_or_shutdown(Duration::from_secs(4)).await {
                return;
            }

            if is_service_stopped() {
                continue;
            }

            let (config_path_str, force_domains, direct_domains, device_routing, ignore_servers, device_domains, adblock_enabled, flow_server, zapret_cfg, gaming_cfg, schedules, whitelist_cfg) = {
                let cfg = state.config.read().await;
                (
                    cfg.mihomo.config_path.clone(),
                    cfg.force_domains.clone(),
                    cfg.direct_domains.clone(),
                    cfg.device_routing.clone(),
                    cfg.ignore_servers.clone(),
                    cfg.device_domain_rules.clone(),
                    cfg.adblock_enabled,
                    cfg.flow_server.clone(),
                    cfg.zapret.clone(),
                    cfg.gaming.clone(),
                    cfg.schedules.clone(),
                    cfg.whitelist.clone(),
                )
            };

            let path = Path::new(&config_path_str);
            let meta = match tokio::fs::metadata(path).await {
                Ok(m) => m,
                Err(_) => continue,
            };

            let mtime = meta.modified().ok();
            let len = meta.len() as usize;

            // Если размер или дата модификации изменились
            let file_changed = match (mtime, last_mtime) {
                (Some(curr), Some(prev)) => curr != prev || len != last_len,
                (Some(_), None) => true,
                _ => false,
            };

            if file_changed {
                let (should_restore, meta_snapshot) = {
                    let Ok(_routing_guard) = state.routing_lock.try_lock() else {
                        continue;
                    };
                    let mut restore = false;
                    // Читаем содержимое и проверяем наличие сохраненных маркер-блоков
                    if let Ok(content) = tokio::fs::read_to_string(path).await {
                        if is_own_yaml_write(&content) {
                            last_mtime = mtime;
                            last_len = len;
                            continue;
                        }
                        // BUG-16: Проверка эффективной необходимости вставок
                        let has_active_device_assignments = device_routing.values().any(|dr| {
                            dr.servers.first().is_some_and(|s| !s.trim().is_empty() && s.trim() != "default")
                        }) || schedules.iter().any(|s| s.enabled)
                           || (gaming_cfg.enabled && gaming_cfg.devices.iter().any(|d| d.enabled && d.server.as_ref().is_some_and(|s| !s.trim().is_empty())));
                        let needs_device = has_active_device_assignments;
                        let needs_dev_domains = !device_domains.is_empty() && device_domains.values().any(|v| !v.is_empty());

                        let needs_force = force_domains.iter().any(|d| {
                            let clean = crate::config::normalize_domain(d);
                            if clean.is_empty() || !clean.contains('.') {
                                return false;
                            }
                            if direct_domains.iter().any(|dir| crate::config::normalize_domain(dir) == clean) {
                                return false;
                            }
                            if zapret_cfg.enabled && routing::is_zapret_direct_domain(&clean, &zapret_cfg) {
                                return false;
                            }
                            true
                        });

                        let needs_ignore = !ignore_servers.is_empty();
                        let needs_flow = flow_server.as_ref().is_some_and(|s| !s.trim().is_empty());
                        let needs_zapret = zapret_cfg.enabled
                            && (zapret_cfg.hybrid_youtube
                                || zapret_cfg.hybrid_discord
                                || zapret_cfg.isolated_proxy
                                || zapret_cfg.smart_tv_mode
                                || zapret_cfg.bypass_github
                                || zapret_cfg.bypass_torrents
                                || zapret_cfg.bypass_adult
                                || zapret_cfg.custom_entries.iter().any(|e| e.enabled));
                        let needs_gaming = gaming_cfg.enabled;
                        let needs_whitelist = whitelist_cfg.enabled;

                        let missing_device = needs_device && !content.contains("AUTO-DEVICE");
                        let missing_dev_domains = needs_dev_domains && !content.contains("AUTO-DEVICE-DOMAINS");
                        let missing_force = needs_force && !content.contains("AUTO-FORCE");
                        let missing_ignore = needs_ignore && !content.contains("exclude-filter:");
                        let missing_adblock = adblock_enabled && !content.contains("AUTO-ADBLOCK");
                        let missing_flow = needs_flow && !content.contains("AUTO-GOOGLE-AI");
                        let missing_zapret = needs_zapret && !content.contains("AUTO-ZAPRET-HYBRID");
                        let missing_gaming = needs_gaming && !content.contains("AUTO-GAMING");
                        let missing_whitelist = needs_whitelist && !content.contains("AUTO-WHITELIST");

                        restore = missing_device || missing_dev_domains || missing_force || missing_ignore || missing_adblock || missing_flow || missing_zapret || missing_gaming || missing_whitelist;
                    }
                    (restore, (mtime, len))
                };
                last_mtime = meta_snapshot.0;
                last_len = meta_snapshot.1;

                if should_restore {
                    log_w!("[WATCHDOG] Обнаружена перезапись config.yaml (рестарт XKeen)! Восстановление маршрутизации...");

                    // BUG-15 / ConfigTx: строгий порядок блокировок (routing_lock уже отпущен до ConfigTx::begin) и авто-откат при сбое reload Mihomo
                    let mut tx = match crate::transaction::ConfigTx::begin(&state).await {
                        Ok(tx) => tx,
                        Err(e) => {
                            log_w!("[WATCHDOG] Ошибка захвата транзакции: {}", e);
                            continue;
                        }
                    };

                    let raw_yaml = match tx.read_yaml().await {
                        Ok(c) => c,
                        Err(e) => {
                            log_w!("[WATCHDOG] Ошибка чтения config.yaml: {}", e);
                            continue;
                        }
                    };

                    let (new_yaml, _applied) = match routing::apply_routing(&raw_yaml, tx.config()) {
                        Ok(res) => res,
                        Err(e) => {
                            log_w!("[WATCHDOG] Ошибка роутинга: {}", e);
                            continue;
                        }
                    };
                    if let Err(e) = tx.set_yaml(new_yaml) {
                        log_w!("[WATCHDOG] Ошибка валидации config.yaml: {}", e);
                        continue;
                    }

                    // Перезагрузка ядра Mihomo (RT-04, BUG-075) с откатом при сбое:
                    // при сбое apply_and_reload транзакция откатывает config.yaml, поэтому
                    // НЕ перегружаем старый YAML отдельно — сбрасываем last_mtime = None,
                    // чтобы на следующем тике полностью пересобрать и заново применить правила.
                    let restored_ok = if let Err(e) = tx.apply_and_reload().await {
                        log_w!("[WATCHDOG] Ошибка перезагрузки Mihomo: {}", e);
                        last_mtime = None; // Сброс для обязательной полной пересборки на следующем тике
                        false
                    } else if let Err(e) = tx.commit().await {
                        log_w!("[WATCHDOG] Ошибка фиксации транзакции восстановления: {}", e);
                        last_mtime = None;
                        false
                    } else {
                        log_i!("[WATCHDOG] ✓ Правила маршрутизации успешно восстановлены и применены в ядре");
                        true
                    };

                    let cfg_snap = tx.config().clone();
                    drop(tx);

                    // Синхронизация ipset geo_override (быстрые статические бандлы без сетевой нагрузки)
                    let _ = override_sync::sync_from_config(&cfg_snap, &[]).await;

                    // RT-04: Обновляем зафиксированные метаданные только если reload и commit успешны
                    if restored_ok {
                        if let Ok(new_meta) = tokio::fs::metadata(path).await {
                            last_mtime = new_meta.modified().ok();
                            last_len = new_meta.len() as usize;
                        }
                    }
                }
            }
        }
    });
}

/// R34: Проверка активности расписания с учётом ночного хвоста на предыдущий день недели.
pub fn is_schedule_active(s: &config::DeviceSchedule, now_hm: &str, weekday: u8) -> bool {
    if !s.enabled {
        return false;
    }
    let prev_weekday = if weekday == 1 { 7 } else { weekday - 1 };
    if s.time_start <= s.time_end {
        s.days.contains(&weekday) && now_hm >= s.time_start.as_str() && now_hm < s.time_end.as_str()
    } else {
        (s.days.contains(&weekday) && now_hm >= s.time_start.as_str())
            || (s.days.contains(&prev_weekday) && now_hm < s.time_end.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ActiveGroupSchedule {
    pub group_name: String,
    pub device_ip: String,
    pub original_node: String,
    pub applied_target: String,
}

fn schedule_target_node(s: &config::DeviceSchedule) -> Option<String> {
    match s.action.as_str() {
        "block" => Some("REJECT".to_string()),
        "direct" => Some("DIRECT".to_string()),
        "proxy" => Some(s.target_server.as_deref().unwrap_or("PROXY").to_string()),
        _ => None,
    }
}

fn schedule_action_priority(action: &str) -> u8 {
    match action {
        "block" => 3,
        "direct" => 2,
        "proxy" => 1,
        _ => 0,
    }
}

/// R36: Вычисляет единственное эффективное действие расписания на группу устройства.
pub fn compute_effective_group_targets(
    schedules: &[config::DeviceSchedule],
    groups_by_ip: &std::collections::BTreeMap<String, String>,
    now_hm: &str,
    weekday: u8,
) -> std::collections::HashMap<String, (String, String)> {
    let mut best: std::collections::HashMap<String, (u8, String, String)> = std::collections::HashMap::new();
    for s in schedules {
        if !is_schedule_active(s, now_hm, weekday) {
            continue;
        }
        let Some(target) = schedule_target_node(s) else {
            continue;
        };
        let group_name = groups_by_ip
            .get(&s.ip)
            .cloned()
            .unwrap_or_else(|| routing::group_name_for(&s.ip, ""));
        let prio = schedule_action_priority(&s.action);
        match best.get(&group_name) {
            Some((cur_prio, _, _)) if *cur_prio > prio => {}
            _ => {
                best.insert(group_name, (prio, s.ip.clone(), target));
            }
        }
    }
    best.into_iter()
        .map(|(g, (_, ip, target))| (g, (ip, target)))
        .collect()
}

pub fn active_schedules_state_path_for(config_path: &std::path::Path, flash_safe: bool) -> std::path::PathBuf {
    if flash_safe {
        let dir = crate::system::runtime_tmp_dir();
        let _ = std::fs::create_dir_all(&dir);
        dir.join("xkeen-route.active_schedules.json")
    } else {
        let parent = config_path.parent().unwrap_or_else(|| std::path::Path::new("/opt/etc"));
        parent.join("xkeen-route.active_schedules.json")
    }
}

fn active_schedules_state_path(config_path: &std::path::Path) -> std::path::PathBuf {
    let flash_safe = !cfg!(test) && crate::system::is_flash_protected_storage();
    active_schedules_state_path_for(config_path, flash_safe)
}

fn load_active_schedules_state(path: &std::path::Path) -> std::collections::HashMap<String, ActiveGroupSchedule> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_active_schedules_state(
    path: &std::path::Path,
    map: &std::collections::HashMap<String, ActiveGroupSchedule>,
) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec(map) {
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, &bytes).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

/// Фоновый монитор расписаний устройств (автоматическая блокировка / переключение).
pub fn spawn_schedules_monitor(state: AppState) {
    tokio::spawn(async move {
        for _ in 0..15 {
            if SHUTDOWN.load(std::sync::atomic::Ordering::Acquire) {
                return;
            }
            sleep(Duration::from_secs(1)).await;
        }
        let state_file = active_schedules_state_path(&state.config_path);
        let mut active_by_group: std::collections::HashMap<String, ActiveGroupSchedule> =
            load_active_schedules_state(&state_file);

        loop {
            for _ in 0..30 {
                if SHUTDOWN.load(std::sync::atomic::Ordering::Acquire) {
                    return;
                }
                sleep(Duration::from_secs(1)).await;
            }
            let cfg = state.config.read().await.clone();

            use chrono::Datelike;
            let now = chrono::Local::now();
            let now_hm = now.format("%H:%M").to_string();
            let weekday = now.weekday().number_from_monday() as u8; // 1=Пн..7=Вс

            let rules = mihomo::m_get(&state.http, &cfg, "/rules").await.unwrap_or(serde_json::Value::Null);
            let groups_by_ip = mihomo::ip_groups_from_rules(&rules);
            let proxies_opt = mihomo::get_proxies(&state.http, &cfg).await.ok();

            let desired = compute_effective_group_targets(&cfg.schedules, &groups_by_ip, &now_hm, weekday);
            let mut state_dirty = false;

            // 1. Активация новых или обновление изменившихся эффективных целей на группу (R35, R36, R37)
            for (group_name, (device_ip, target_node)) in &desired {
                if let Some(existing) = active_by_group.get_mut(group_name) {
                    let live_now = proxies_opt
                        .as_ref()
                        .and_then(|p| p.get(group_name))
                        .and_then(|v| v.get("now"))
                        .and_then(|n| n.as_str());
                    if existing.applied_target != *target_node
                        || live_now.is_some_and(|n| n != target_node.as_str())
                    {
                        log_i!(
                            "[SCHEDULE] ⏰ Обновление активного расписания для {} ({}): {} -> {}",
                            device_ip,
                            group_name,
                            existing.applied_target,
                            target_node
                        );
                        if mihomo::switch_group_scoped(&state.http, &cfg, group_name, target_node)
                            .await
                            .is_ok()
                        {
                            existing.device_ip = device_ip.clone();
                            existing.applied_target = target_node.clone();
                            state_dirty = true;
                        }
                    }
                    continue;
                }

                let live_node = proxies_opt
                    .as_ref()
                    .and_then(|p| p.get(group_name))
                    .and_then(|v| v.get("now"))
                    .and_then(|n| n.as_str())
                    .unwrap_or("DIRECT")
                    .to_string();
                // R37: если панель перезапустилась без файла состояния во время REJECT, берём базовый узел из device_routing
                let original_node = if live_node == "REJECT" {
                    cfg.device_routing
                        .get(device_ip)
                        .and_then(|d| d.servers.first().map(|s| s.as_str()))
                        .filter(|s| !s.trim().is_empty() && *s != "default" && *s != "REJECT")
                        .unwrap_or("DIRECT")
                        .to_string()
                } else {
                    live_node.clone()
                };

                let switch_ok = if live_node != *target_node {
                    log_i!(
                        "[SCHEDULE] ⏰ Активация расписания для {} ({}): {} -> {}",
                        device_ip,
                        group_name,
                        live_node,
                        target_node
                    );
                    mihomo::switch_group_scoped(&state.http, &cfg, group_name, target_node)
                        .await
                        .is_ok()
                } else {
                    true
                };

                if switch_ok {
                    active_by_group.insert(
                        group_name.clone(),
                        ActiveGroupSchedule {
                            group_name: group_name.clone(),
                            device_ip: device_ip.clone(),
                            original_node,
                            applied_target: target_node.clone(),
                        },
                    );
                    state_dirty = true;
                }
            }

            // 2. Возврат к исходному узлу для групп, у которых больше нет активного расписания
            let ended_groups: Vec<String> = active_by_group
                .keys()
                .filter(|g| !desired.contains_key(*g))
                .cloned()
                .collect();
            for group_name in ended_groups {
                if let Some(entry) = active_by_group.get(&group_name) {
                    log_i!(
                        "[SCHEDULE] ⏰ Окончание действия расписания для {} ({}): возврат к исходному узлу '{}'",
                        entry.device_ip,
                        entry.group_name,
                        entry.original_node
                    );
                    if mihomo::switch_group_scoped(&state.http, &cfg, &entry.group_name, &entry.original_node)
                        .await
                        .is_ok()
                    {
                        active_by_group.remove(&group_name);
                        state_dirty = true;
                    }
                }
            }

            if state_dirty {
                save_active_schedules_state(&state_file, &active_by_group);
            }
        }
    });
}

/// Пересборка config.yaml после смены DHCP-адреса игрового устройства.
/// Полный apply_routing, а не только apply_gaming_rules(.., &[]): раньше пустой список
/// провайдеров выбрасывал серверы подписок из группы 🎮 Gaming, а SRC-IP правило
/// выделенного сервера устройства (AUTO-DEVICE) оставалось со старым IP.
pub fn rebuild_routing_after_dhcp_change(raw_yaml: &str, cfg: &config::AppConfig) -> Result<String, String> {
    routing::apply_routing(raw_yaml, cfg).map(|(yaml, _)| yaml)
}

/// Проверяет, что строка является валидным маршрутизируемым LAN/WAN IPv4
/// (исключает `0.0.0.0`, loopback, multicast и broadcast).
pub fn is_valid_dhcp_ipv4(ip: &str) -> bool {
    let Ok(addr) = ip.trim().parse::<std::net::Ipv4Addr>() else {
        return false;
    };
    !addr.is_unspecified() && !addr.is_loopback() && !addr.is_multicast() && !addr.is_broadcast()
}

/// Фоновый монитор изменений DHCP IP-адресов устройств игрового режима по их постоянному MAC.
/// Смена IP устройств по DHCP (баг 118): пары (старый IP → новый IP) для MAC, у которых IP изменился.
pub fn detect_dhcp_ip_changes(
    prev_ip_by_mac: &std::collections::HashMap<String, String>,
    current: &[(String, String)],
) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (mac, ip) in current {
        let mac_l = mac.trim().to_lowercase();
        let ip = ip.trim();
        if !is_valid_dhcp_ipv4(ip) {
            continue;
        }
        if let Some(old) = prev_ip_by_mac.get(&mac_l) {
            let old_t = old.trim();
            if is_valid_dhcp_ipv4(old_t) && old_t != ip {
                out.push((old_t.to_string(), ip.to_string()));
            }
        }
    }
    out
}

pub fn last_ip_by_mac_path_for(config_path: &Path, flash_safe: bool) -> std::path::PathBuf {
    if flash_safe {
        let dir = crate::system::runtime_tmp_dir();
        let _ = std::fs::create_dir_all(&dir);
        dir.join("dhcp_last_ip_by_mac.json")
    } else {
        config_path.parent().unwrap_or_else(|| Path::new(".")).join("dhcp_last_ip_by_mac.json")
    }
}

/// Путь к файлу постоянного сохранения привязок MAC -> IP для DHCP-сторожа (баг 118)
pub fn default_last_ip_by_mac_path(config_path: &Path) -> std::path::PathBuf {
    last_ip_by_mac_path_for(config_path, crate::system::is_flash_protected_storage())
}

/// Загрузка сохранённой карты MAC -> IP при старте панели (с очисткой невалидных IP вроде 0.0.0.0)
pub fn load_last_ip_by_mac(path: &Path) -> std::collections::HashMap<String, String> {
    if !path.exists() {
        return std::collections::HashMap::new();
    }
    match std::fs::read(path) {
        Ok(bytes) => {
            let mut map: std::collections::HashMap<String, String> =
                serde_json::from_slice(&bytes).unwrap_or_default();
            map.retain(|mac, ip| !mac.trim().is_empty() && is_valid_dhcp_ipv4(ip));
            map
        }
        Err(e) => {
            log_w!("[DHCP-WATCHDOG] Ошибка чтения {}: {e}", path.display());
            std::collections::HashMap::new()
        }
    }
}

/// Сохранение карты MAC -> IP на диск атомарно через tmp + rename
pub fn save_last_ip_by_mac(
    path: &Path,
    map: &std::collections::HashMap<String, String>,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let json_bytes = serde_json::to_vec(map).map_err(|e| format!("JSON serialize error: {e}"))?;
    let tmp_path = path.with_extension(format!("tmp.{}", crate::auth::random_hex(4)));
    std::fs::write(&tmp_path, json_bytes).map_err(|e| format!("write error: {e}"))?;
    std::fs::rename(&tmp_path, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        format!("rename error: {e}")
    })?;
    Ok(())
}

/// Перенос всех настроек, привязанных к IP, на новый адрес устройства (баг 118).
pub fn migrate_ip_keyed_config(cfg: &mut config::AppConfig, changes: &[(String, String)]) -> bool {
    let valid_changes: Vec<(&str, &str)> = changes
        .iter()
        .map(|(o, n)| (o.trim(), n.trim()))
        .filter(|(o, n)| is_valid_dhcp_ipv4(o) && is_valid_dhcp_ipv4(n) && o != n)
        .collect();

    if valid_changes.is_empty() {
        return false;
    }

    let mut changed = false;

    // Шаг 1 (118.1): «все удалить, затем все вставить» для device_routing с осмысленным слиянием при коллизии (118.2)
    let mut moved_routing: Vec<(&str, config::DeviceRouting)> = Vec::new();
    for (old, new) in &valid_changes {
        if let Some(v) = cfg.device_routing.remove(*old) {
            moved_routing.push((*new, v));
            changed = true;
        }
    }
    for (new_ip, new_routing) in moved_routing {
        match cfg.device_routing.entry(new_ip.to_string()) {
            std::collections::btree_map::Entry::Vacant(e) => {
                e.insert(new_routing);
            }
            std::collections::btree_map::Entry::Occupied(mut e) => {
                // Коллизия: осмысленное слияние цепочек серверов без дубликатов
                let target = e.get_mut();
                for s in new_routing.servers {
                    if !target.servers.contains(&s) {
                        target.servers.push(s);
                    }
                }
                if target.ping_threshold_ms == 0 || target.ping_threshold_ms == 300 {
                    target.ping_threshold_ms = new_routing.ping_threshold_ms;
                }
                target.auto_restore |= new_routing.auto_restore;
                target.follow_whitelist &= new_routing.follow_whitelist;
            }
        }
    }

    // Шаг 2 (118.1): «все удалить, затем все вставить» для device_domain_rules со слиянием правил доменов (118.2)
    let mut moved_domain_rules: Vec<(&str, Vec<config::DeviceDomainRule>)> = Vec::new();
    for (old, new) in &valid_changes {
        if let Some(v) = cfg.device_domain_rules.remove(*old) {
            moved_domain_rules.push((*new, v));
            changed = true;
        }
    }
    for (new_ip, new_rules) in moved_domain_rules {
        match cfg.device_domain_rules.entry(new_ip.to_string()) {
            std::collections::btree_map::Entry::Vacant(e) => {
                e.insert(new_rules);
            }
            std::collections::btree_map::Entry::Occupied(mut e) => {
                let target_rules = e.get_mut();
                for r in new_rules {
                    if !target_rules.iter().any(|existing| existing.domain.eq_ignore_ascii_case(&r.domain)) {
                        target_rules.push(r);
                    }
                }
            }
        }
    }

    // Шаг 3: списки excluded_devices (Zapret, Whitelist)
    for (old, new) in &valid_changes {
        for list in [&mut cfg.zapret.excluded_devices, &mut cfg.whitelist.excluded_devices] {
            for e in list.iter_mut() {
                if e.trim() == *old {
                    *e = (*new).to_string();
                    changed = true;
                }
            }
            // Дедупликация после замены
            let mut seen = std::collections::HashSet::new();
            list.retain(|item| seen.insert(item.clone()));
        }
    }

    // Шаг 4: schedules
    for (old, new) in &valid_changes {
        for sch in &mut cfg.schedules {
            if sch.ip.trim() == *old {
                sch.ip = (*new).to_string();
                changed = true;
            }
        }
    }

    // Шаг 5: whitelist.devices (только записи без MAC; при наличии MAC IP обновляется строго по MAC)
    for (old, new) in &valid_changes {
        for d in &mut cfg.whitelist.devices {
            if d.mac.trim().is_empty() && d.ip.trim() == *old {
                d.ip = (*new).to_string();
                changed = true;
            }
        }
    }

    // Шаг 6: gaming.devices (только записи без MAC; при наличии MAC IP обновляется строго по MAC)
    for (old, new) in &valid_changes {
        for d in &mut cfg.gaming.devices {
            if d.mac.trim().is_empty() && d.ip.trim() == *old {
                d.ip = (*new).to_string();
                changed = true;
            }
        }
    }

    changed
}

/// Синхронизирует IP-адреса в `whitelist.devices` и `gaming.devices` строго по совпадению MAC
/// из актуального списка устройств `current_devs` (исключает «слипание» IP между разными MAC).
pub(crate) fn sync_mac_keyed_device_ips(
    cfg: &mut config::AppConfig,
    current_devs: &[rci::Device],
) -> bool {
    let mut changed = false;
    for d in &mut cfg.whitelist.devices {
        let mac = d.mac.trim();
        if mac.is_empty() {
            continue;
        }
        if let Some(rci_dev) = current_devs.iter().find(|r| r.mac.trim().eq_ignore_ascii_case(mac)) {
            let new_ip = rci_dev.ip.trim();
            if is_valid_dhcp_ipv4(new_ip) && d.ip.trim() != new_ip {
                log_i!(
                    "[DHCP-WATCHDOG] 🔄 Whitelist: обновление IP для MAC {} ({} -> {})",
                    mac, d.ip, new_ip
                );
                d.ip = new_ip.to_string();
                changed = true;
            }
        }
    }
    for d in &mut cfg.gaming.devices {
        let mac = d.mac.trim();
        if mac.is_empty() {
            continue;
        }
        if let Some(rci_dev) = current_devs.iter().find(|r| r.mac.trim().eq_ignore_ascii_case(mac)) {
            let new_ip = rci_dev.ip.trim();
            if is_valid_dhcp_ipv4(new_ip) && d.ip.trim() != new_ip {
                log_i!(
                    "[DHCP-WATCHDOG] 🔄 Gaming: обновление IP для MAC {} ({} -> {})",
                    mac, d.ip, new_ip
                );
                d.ip = new_ip.to_string();
                changed = true;
            }
        }
    }
    changed
}

/// Проверяет, сменился ли IP у какого-либо устройства, чьё MAC-правило есть в `zapret.excluded_devices` (баг 32).
pub(crate) fn zapret_excluded_mac_ip_changed(
    excluded_devices: &[String],
    prev_ip_by_mac: &std::collections::HashMap<String, String>,
    current_pairs: &[(String, String)],
) -> bool {
    if excluded_devices.is_empty() {
        return false;
    }
    let tracked_macs: std::collections::HashSet<String> = excluded_devices
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| s.contains(':') && s.len() >= 11)
        .collect();
    if tracked_macs.is_empty() {
        return false;
    }
    current_pairs.iter().any(|(mac, ip)| {
        let mac_l = mac.trim().to_lowercase();
        let new_ip = ip.trim();
        if !tracked_macs.contains(&mac_l) || !is_valid_dhcp_ipv4(new_ip) {
            return false;
        }
        matches!(prev_ip_by_mac.get(&mac_l), Some(old_ip) if old_ip.trim() != new_ip)
    })
}

/// Проверяет, затронула ли смена DHCP IP какое-либо устройство в `zapret.excluded_devices` (по IP или MAC) (баг 32).
pub(crate) fn zapret_excluded_device_ip_changed(
    excluded_devices: &[String],
    ip_changes: &[(String, String)],
    prev_ip_by_mac: &std::collections::HashMap<String, String>,
    current_pairs: &[(String, String)],
) -> bool {
    if excluded_devices.is_empty() {
        return false;
    }
    let ip_entry_changed = ip_changes.iter().any(|(old_ip, _)| {
        excluded_devices.iter().any(|e| e.trim() == old_ip.trim())
    });
    ip_entry_changed || zapret_excluded_mac_ip_changed(excluded_devices, prev_ip_by_mac, current_pairs)
}

/// Планирует фоновый `S51zapret reload-fw` через общий debounced runner (баги 32 и 33).
pub(crate) fn schedule_zapret_reload_fw_default() {
    crate::shared_utils::schedule_zapret_reload_fw_with_runner(150, || async {
        if let Err(e) = tokio::process::Command::new("/opt/etc/init.d/S51zapret")
            .arg("reload-fw")
            .output()
            .await
        {
            log_w!("[ZAPRET] Фоновый reload-fw не удался: {e}");
        }
    });
}

/// Синхронизирует файлы Zapret и планирует `S51zapret reload-fw` (баг 32).
pub(crate) async fn sync_zapret_and_reload_fw(
    cfg: &config::AppConfig,
    config_path: &std::path::Path,
) {
    if let Err(e) = crate::shared_utils::sync_zapret_files_with_config_path(&cfg.zapret, config_path).await {
        log_w!("[DHCP-WATCHDOG] Ошибка синхронизации файлов Zapret: {e}");
        return;
    }
    if cfg.zapret.enabled {
        schedule_zapret_reload_fw_default();
    }
}

/// Нужно ли пересобрать `S51zapret` и выполнить `reload-fw` после изменения игрового режима (баг 33):
/// при активном Zapret с `discord_voice_udp` правила RETURN для UDP 50000:65535 игровых устройств
/// генерируются в `S51zapret` из `config.json`.
pub fn should_sync_zapret_for_gaming(cfg: &config::AppConfig) -> bool {
    cfg.zapret.enabled && cfg.zapret.discord_voice_udp
}

/// Синхронизирует файлы Zapret и планирует `S51zapret reload-fw`, если активен `discord_voice_udp` (баг 33).
pub(crate) async fn sync_zapret_for_gaming_if_needed(
    cfg: &config::AppConfig,
    config_path: &std::path::Path,
) {
    if !should_sync_zapret_for_gaming(cfg) {
        return;
    }
    if let Err(e) = crate::shared_utils::sync_zapret_files_with_config_path(&cfg.zapret, config_path).await {
        log_w!("[ZAPRET] Ошибка синхронизации файлов Zapret после изменения игрового режима: {e}");
        return;
    }
    schedule_zapret_reload_fw_default();
}

pub fn spawn_dhcp_device_monitor(state: AppState) {
    tokio::spawn(async move {
        for _ in 0..12 {
            if SHUTDOWN.load(std::sync::atomic::Ordering::Acquire) {
                return;
            }
            sleep(Duration::from_secs(1)).await;
        }

        let ip_map_path = default_last_ip_by_mac_path(state.config_path.as_ref());
        let mut last_ip_by_mac: std::collections::HashMap<String, String> = load_last_ip_by_mac(&ip_map_path);
        loop {
            for _ in 0..15 {
                if SHUTDOWN.load(std::sync::atomic::Ordering::Acquire) {
                    return;
                }
                sleep(Duration::from_secs(1)).await;
            }

            let cfg = state.config.read().await.clone();
            let policies = rci::get_policies(&state.http, &cfg).await.unwrap_or_default();
            let _ = rci::auto_register_new_hosts_to_xkeen(&state.http, &cfg, &policies).await;
            let Ok(current_devs) = rci::get_devices(&state.http, &cfg, &policies, "").await else {
                continue;
            };
            crate::routing::sync_default_policy_isolation_with_data(&state, &cfg, &policies, &current_devs).await;
            let current_pairs: Vec<(String, String)> =
                current_devs.iter().map(|d| (d.mac.clone(), d.ip.clone())).collect();
            // Баг 118: общий перенос IP-привязанных настроек для ВСЕХ устройств, а не только гейминга
            let ip_changes = detect_dhcp_ip_changes(&last_ip_by_mac, &current_pairs);
            // Баг 32: отслеживаем смену IP у устройств из zapret.excluded_devices (включая MAC-only)
            let zapret_excl_changed = zapret_excluded_device_ip_changed(
                &cfg.zapret.excluded_devices,
                &ip_changes,
                &last_ip_by_mac,
                &current_pairs,
            );
            let mut map_updated = false;
            for (mac, ip) in &current_pairs {
                let mac_l = mac.trim().to_lowercase();
                let ip_t = ip.trim();
                if is_valid_dhcp_ipv4(ip_t)
                    && !mac_l.is_empty()
                    && last_ip_by_mac.get(&mac_l).map(|s| s.as_str()) != Some(ip_t)
                {
                    last_ip_by_mac.insert(mac_l, ip_t.to_string());
                    map_updated = true;
                }
            }
            if map_updated {
                if let Err(e) = save_last_ip_by_mac(&ip_map_path, &last_ip_by_mac) {
                    log_w!("[DHCP-WATCHDOG] Ошибка сохранения {}: {e}", ip_map_path.display());
                }
            }

            let has_mac_tracked = !cfg.whitelist.devices.is_empty()
                || !cfg.gaming.devices.is_empty()
                || !cfg.zapret.excluded_devices.is_empty();
            let gaming_tracked = cfg.gaming.enabled
                && (cfg.gaming.mode == config::GamingMode::Compatibility || cfg.gaming.mode == config::GamingMode::BypassRu)
                && !cfg.gaming.devices.is_empty();
            if ip_changes.is_empty() && !gaming_tracked && !has_mac_tracked && !zapret_excl_changed {
                continue;
            }

            // Предварительная проверка на снимке, чтобы не захватывать ConfigTx вхолостую при отсутствии затронутых устройств
            let arp_content = tokio::fs::read_to_string("/proc/net/arp").await.ok();
            let probe_needs_tx = {
                let mut probe = cfg.as_ref().clone();
                let mut p_changed = migrate_ip_keyed_config(&mut probe, &ip_changes);
                if !p_changed && has_mac_tracked {
                    p_changed = current_devs.iter().any(|r| {
                        let new_ip = r.ip.trim();
                        is_valid_dhcp_ipv4(new_ip)
                            && (cfg.whitelist.devices.iter().any(|d| d.mac.trim().eq_ignore_ascii_case(&r.mac) && d.ip.trim() != new_ip)
                                || cfg.gaming.devices.iter().any(|d| d.mac.trim().eq_ignore_ascii_case(&r.mac) && d.ip.trim() != new_ip))
                    });
                }
                if !p_changed && gaming_tracked {
                    p_changed = cfg.gaming.devices.iter().any(|dev| {
                        crate::config::is_gaming_device_active(dev, true)
                            && current_devs.iter().any(|rci_dev| {
                                if !rci_dev.mac.eq_ignore_ascii_case(&dev.mac) {
                                    return false;
                                }
                                let ip_changed = is_valid_dhcp_ipv4(&rci_dev.ip) && rci_dev.ip != dev.ip;
                                let filtered_v6: Vec<String> = rci_dev
                                    .ipv6
                                    .iter()
                                    .map(|v6| v6.trim().to_string())
                                    .filter(|v6| {
                                        let l = v6.to_lowercase();
                                        !l.is_empty() && !l.starts_with("fe80:") && !l.starts_with("::1")
                                    })
                                    .collect();
                                ip_changed || filtered_v6 != dev.ipv6
                            })
                    });
                }
                if !p_changed {
                    if let Some(ref arp) = arp_content {
                        p_changed = crate::routing::refresh_excluded_whitelist_last_ips(&mut probe, arp);
                    }
                }
                p_changed
            };
            if !probe_needs_tx {
                if zapret_excl_changed {
                    log_i!("[DHCP-WATCHDOG] 🔄 Изменение IP исключённого из Zapret устройства (MAC) — пересинхронизация Zapret и reload-fw");
                    sync_zapret_and_reload_fw(&cfg, state.config_path.as_ref()).await;
                }
                continue;
            }

            // Баг 96: запись только через ConfigTx (config_lock → routing_lock, откат при сбое)
            let Ok(mut tx) = crate::transaction::ConfigTx::begin(&state).await else {
                continue;
            };
            let migrated_ip = migrate_ip_keyed_config(tx.config_mut(), &ip_changes);
            let mut changed = migrated_ip;
            if migrated_ip {
                for (old, new) in &ip_changes {
                    log_i!("[DHCP-WATCHDOG] 🔄 Устройство сменило IP {old} → {new}: настройки устройства перенесены");
                }
            }
            if sync_mac_keyed_device_ips(tx.config_mut(), &current_devs) {
                changed = true;
            }

            if gaming_tracked {
                let new_cfg = tx.config_mut();
                for dev in &mut new_cfg.gaming.devices {
                    if !crate::config::is_gaming_device_active(dev, true) {
                        continue;
                    }
                    if let Some(rci_dev) = current_devs.iter().find(|d| d.mac.eq_ignore_ascii_case(&dev.mac)) {
                        let ip_diff = is_valid_dhcp_ipv4(&rci_dev.ip) && rci_dev.ip != dev.ip;
                        let filtered_v6: Vec<String> = rci_dev.ipv6.iter().filter(|v6| {
                            let l = v6.trim().to_lowercase();
                            !l.is_empty() && !l.starts_with("fe80:") && !l.starts_with("::1")
                        }).cloned().collect();
                        let v6_diff = !filtered_v6.is_empty() && filtered_v6 != dev.ipv6;
                        if ip_diff || v6_diff {
                            log_i!(
                                "[DHCP-WATCHDOG] 🔄 Изменение IP адреса по DHCP для устройства '{}' (MAC {}): IPv4: {} -> {}, IPv6: {:?} -> {:?}. Автообновление маршрута...",
                                dev.name, dev.mac, dev.ip, rci_dev.ip, dev.ipv6, filtered_v6
                            );
                            if is_valid_dhcp_ipv4(&rci_dev.ip) {
                                dev.ip = rci_dev.ip.clone();
                            }
                            dev.ipv6 = filtered_v6;
                            dev.name = rci_dev.name.clone();
                            changed = true;
                        }
                    }
                }
            }

            // Обновляем кэш последних IP для MAC-исключений БС по актуальному ARP (баг 2)
            if let Some(ref arp) = arp_content {
                if crate::routing::refresh_excluded_whitelist_last_ips(tx.config_mut(), arp) {
                    changed = true;
                }
            }

            if !changed {
                drop(tx);
                if zapret_excl_changed {
                    sync_zapret_and_reload_fw(&cfg, state.config_path.as_ref()).await;
                }
                continue;
            }
            let Ok(raw_yaml) = tx.read_yaml().await else { continue };
            let Ok(new_yaml) = rebuild_routing_after_dhcp_change(&raw_yaml, tx.config()) else { continue };
            if tx.set_yaml(new_yaml.clone()).is_err() {
                continue;
            }
            match tx.commit_and_reload().await {
                Ok(()) => {
                    log_i!("[DHCP-WATCHDOG] ✓ Маршруты устройств переприменены для новых IP");
                    let cfg_now = (**state.config.read().await).clone();
                    let ports = routing::redir_ports(&new_yaml);
                    let (redir_port, tproxy_port) = (ports.redir, ports.tproxy);
                    let dns_port = crate::shared_utils::resolve_active_dns_port(&cfg_now);
                    if let Err(e) = crate::shared_utils::sync_full_tunnel_modes(&cfg_now, redir_port, tproxy_port, dns_port).await {
                        log_w!("[DHCP-WATCHDOG] Ошибка синхронизации полного перехвата: {}", e);
                    }
                    if zapret_excl_changed || !cfg_now.zapret.excluded_devices.is_empty() {
                        sync_zapret_and_reload_fw(&cfg_now, state.config_path.as_ref()).await;
                    }
                }
                Err(e) => log_w!("[DHCP-WATCHDOG] Не удалось применить новые IP устройств: {e}"),
            }
        }
    });
}

/// Запуск системной команды с жёстким таймаутом и `kill_on_drop(true)` (AUD-32 / AUD-46).
async fn run_cmd_bounded(program: &str, args: &[&str], timeout_secs: u64) -> Result<std::process::Output, String> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args).kill_on_drop(true);
    tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), cmd.output())
        .await
        .map_err(|_| format!("Команда {program} превысила таймаут {timeout_secs}с"))?
        .map_err(|e| format!("Ошибка запуска {program}: {e}"))
}

/// Экспоненциальный backoff между перезапусками Mihomo (60с, 120с, 240с, максимум 300с).
pub fn mihomo_restart_backoff_secs(attempt: u32) -> u64 {
    let shift = attempt.min(4);
    60u64.saturating_mul(1u64 << shift).min(300)
}

/// Проверка, прошёл ли минимальный интервал ожидания перед очередным рестартом Mihomo (AUD-46).
pub fn can_attempt_mihomo_restart(
    last_restart: Option<std::time::Instant>,
    now: std::time::Instant,
    attempt: u32,
) -> bool {
    match last_restart {
        None => true,
        Some(prev) => now.saturating_duration_since(prev) >= std::time::Duration::from_secs(mihomo_restart_backoff_secs(attempt)),
    }
}

/// Фоновый сторожевой процесс (watchdog) для Zapret (DPI bypass).
/// Отслеживает активность процесса nfqws и целостность правил перехвата в Netfilter/iptables.
/// При периодических сбросах правил брандмауэра KeeneticOS (ndm, DHCP renewal, ping-check)
/// мгновенно и бесшовно восстанавливает цепочки iptables.
pub fn spawn_zapret_monitor(state: AppState) {
    tokio::spawn(async move {
        // Начальная пауза для завершения загрузки роутера и сети
        for _ in 0..15 {
            if SHUTDOWN.load(std::sync::atomic::Ordering::Acquire) {
                return;
            }
            sleep(Duration::from_secs(1)).await;
        }

        let mut restart_failures = 0;

        loop {
            // Проверка каждые 12 секунд
            for _ in 0..12 {
                if SHUTDOWN.load(std::sync::atomic::Ordering::Acquire) {
                    return;
                }
                sleep(Duration::from_secs(1)).await;
            }

            if is_service_stopped() {
                restart_failures = 0;
                continue;
            }

            let zapret_enabled = {
                let cfg = state.config.read().await;
                cfg.zapret.enabled
            };

            if !zapret_enabled {
                restart_failures = 0;
                // Z-03/Z-05 + Atomicity #13: не конфликтуем с активной операцией запуска/настройки Zapret
                if crate::zapret::get_current_operation_state() != crate::zapret::ZapretOperationState::Idle {
                    continue;
                }
                let Ok(_zapret_guard) = state.zapret_lock.try_lock() else {
                    continue;
                };
                if state.config.read().await.zapret.enabled {
                    continue;
                }
                // Служба выключена в конфигурации — гасим осиротевший процесс и остаточные правила
                let orphan_running = crate::zapret::find_our_zapret_pid().await.is_some();
                if orphan_running {
                    log_w!("[WATCHDOG] ⚠️ Zapret выключен в настройках, но nfqws ещё запущен — остановка осиротевшего процесса...");
                    let _ = run_cmd_bounded("/opt/etc/init.d/S51zapret", &["stop"], 30).await;
                } else {
                    let cfg_path = state.config.read().await.mihomo.config_path.clone();
                    let yaml_text = tokio::fs::read_to_string(&cfg_path).await.unwrap_or_default();
                    let mihomo_dns_port = crate::routing::parse_mihomo_dns_listen_port(&yaml_text)
                        .unwrap_or(crate::routing::DEFAULT_MIHOMO_DNS_PORT);
                    let left_check_cmd = crate::zapret::build_zapret_iptables_left_check_cmd(mihomo_dns_port);
                    let iptables_left = run_cmd_bounded("sh", &["-c", &left_check_cmd], 15)
                        .await
                        .map(|o| o.status.success())
                        .unwrap_or(false);
                    if iptables_left {
                        let _ = run_cmd_bounded("/opt/etc/init.d/S51zapret", &["stop-fw"], 30).await;
                    }
                }
                continue;
            }

            // Если в данный момент выполняется операция запуска/рестарта/смены пресета из UI,
            // пропускаем тик сторожа, чтобы не конфликтовать с S51zapret (Z-01)
            if crate::zapret::get_current_operation_state() != crate::zapret::ZapretOperationState::Idle {
                continue;
            }
            let Ok(_zapret_guard) = state.zapret_lock.try_lock() else {
                continue;
            };
            if !state.config.read().await.zapret.enabled {
                restart_failures = 0;
                continue;
            }

            let init_script = "/opt/etc/init.d/S51zapret";
            if !Path::new(init_script).exists()
                || (!crate::shared_utils::is_nfqws1_available() && !crate::shared_utils::is_nfqws2_available())
            {
                restart_failures = 0;
                continue;
            }

            // Проверяем, запущен ли бинарник именно нашего экземпляра nfqws / nfqws2 (баг 36)
            let is_running = crate::zapret::find_our_zapret_pid().await.is_some();

            if is_running {
                restart_failures = 0;
                // nfqws работает — проверяем, на месте ли правила iptables netfilter.
                // ВАЖНО: Требуется наличие КАК точки входа в POSTROUTING/PREROUTING,
                // ТАК И цепочки zapret с правилами NFQUEUE!
                // (Использование '||' было фатальной ошибкой: если Keenetic ndm сбрасывал POSTROUTING,
                // цепочка zapret с NFQUEUE оставалась в памяти, из-за чего watchdog ошибочно считал
                // перехват активным и никогда не восстанавливал вызов zapret из POSTROUTING).
                let ipt = crate::system::iptables_cmd_str();
                let ipt_check = format!("({ipt} -t mangle -S POSTROUTING 2>/dev/null | grep -q zapret || {ipt} -t mangle -S PREROUTING 2>/dev/null | grep -q zapret) && {ipt} -t mangle -nL zapret 2>/dev/null | grep -q NFQUEUE");
                let iptables_active = run_cmd_bounded("sh", &["-c", &ipt_check], 15)
                    .await
                    .map(|o| o.status.success())
                    .unwrap_or(false);

                if !iptables_active {
                    log_w!("[WATCHDOG] ⚠️ Обнаружено отключение перехвата Netfilter при работающем nfqws (сброс iptables в KeeneticOS ndm)! Восстановление правил...");
                    match run_cmd_bounded(init_script, &["start-fw"], 30).await {
                        Ok(o) if o.status.success() => {
                            log_i!("[WATCHDOG] ✓ Правила Netfilter (iptables) для Zapret успешно восстановлены");
                        }
                        Ok(o) => {
                            log_w!("[WATCHDOG] Ошибка вызова S51zapret start-fw: {}", String::from_utf8_lossy(&o.stderr));
                        }
                        Err(e) => {
                            log_w!("[WATCHDOG] Не удалось запустить S51zapret start-fw: {e}");
                        }
                    }
                }

                // Проверка целостности аппаратного учёта прямого трафика (цепочка XKEEN_DIRECT)
                if !crate::direct_traffic::is_direct_iptables_active() {
                    log_w!("[WATCHDOG] ⚠️ Цепочка XKEEN_DIRECT отсутствует в iptables FORWARD (сброс правил KeeneticOS ndm)! Восстановление...");
                    if crate::direct_traffic::init_direct_iptables() {
                        log_i!("[WATCHDOG] ✓ Цепочка XKEEN_DIRECT успешно восстановлена в iptables");
                    }
                }

                // NET-01 & Баг 31: Контроль здоровья и целостности DNS-редиректа на порт dns_port во избежание блэкаута LAN
                let cfg_path = state.config.read().await.mihomo.config_path.clone();
                let yaml_text = tokio::fs::read_to_string(&cfg_path).await.unwrap_or_default();
                let dns_port = crate::routing::parse_mihomo_dns_listen_port(&yaml_text)
                    .unwrap_or(crate::routing::DEFAULT_MIHOMO_DNS_PORT);

                let nat_cmd = format!("{} -t nat -S PREROUTING 2>/dev/null", crate::system::iptables_cmd_str());
                let iptables_nat_rules = run_cmd_bounded("sh", &["-c", &nat_cmd], 15)
                    .await
                    .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                    .unwrap_or_default();

                let dns_rules_missing = crate::zapret::zapret_dns_rules_missing(&iptables_nat_rules, dns_port);

                if !dns_rules_missing {
                    let resolver_ready = crate::zapret::check_dns_resolver_ready(dns_port).await;
                    if !resolver_ready {
                        log_w!("[WATCHDOG] ⚠️ DNS-редирект на {dns_port} активен в iptables, но резолвер не отвечает! Временное снятие редиректа для предотвращения DNS-блэкаута LAN...");
                        let remove_cmd = crate::zapret::build_dns_redirect_remove_cmd(dns_port);
                        let _ = run_cmd_bounded("sh", &["-c", &remove_cmd], 15).await;
                    }
                } else {
                    // Баг 31.2: Zapret включён, но его DNS-правила пропали (например сброс NDM или перезапуск Mihomo).
                    // Если резолвер отвечает и AdGuard не активен — восстанавливаем правила Zapret.
                    let adguard_active = !is_adguard_down()
                        && tokio::task::spawn_blocking(crate::adguard::is_adguard_process_alive)
                            .await
                            .unwrap_or(false);
                    if !adguard_active && crate::zapret::check_dns_resolver_ready(dns_port).await {
                        log_i!("[WATCHDOG] ℹ️ Zapret включён, но правила DNS-редиректа на {dns_port} отсутствуют, а резолвер готов. Восстановление правил...");
                        let restore_cmd = crate::zapret::build_zapret_dns_restore_cmd(dns_port);
                        let _ = run_cmd_bounded("sh", &["-c", &restore_cmd], 15).await;
                    }
                }
            } else {
                // Zapret включен в настройках, но nfqws не запущен
                if restart_failures < 5 {
                    log_w!("[WATCHDOG] ⚠️ Служба Zapret включена, но nfqws не активен! Автоматический запуск службы...");
                    let _ = run_cmd_bounded(init_script, &["start"], 30).await;
                    restart_failures += 1;
                } else if restart_failures == 5 {
                    log_w!("[WATCHDOG] ❌ Не удалось запустить службу Zapret после 5 попыток. Приостановка автозапуска.");
                    // Atomicity #1: отпускаем _zapret_guard ДО ConfigTx (порядок I3: config_lock -> routing_lock -> zapret_lock),
                    // исключая ABBA-deadlock с API-обработчиками.
                    drop(_zapret_guard);
                    // Баг 28: выключение — транзакцией с пересборкой правил Mihomo, иначе YouTube/Discord
                    // остаются в DIRECT без DPI-обхода. Баг 95: запись идёт под config_lock (через ConfigTx).
                    if let Err(e) = disable_zapret_after_failed_starts(&state).await {
                        log_w!("[WATCHDOG] Не удалось выключить Zapret и пересобрать правила: {e}");
                    }
                    // Z-03: маркер предотвращает перезапуск S51zapret (автозапуск Entware) до явного включения пользователем
                    let _z_stop_guard = state.zapret_lock.try_lock();
                    crate::zapret::set_zapret_disabled_marker();
                    let _ = run_cmd_bounded(init_script, &["stop-fw"], 30).await;
                    restart_failures += 1;
                }
            }
        }
    });
}

/// Выключение Zapret после неудачных автозапусков (баги 28, 95): zapret.enabled=false и пересборка правил
/// Mihomo в одной транзакции. Если ядро не принимает reload, файлы всё равно приводятся в согласованное
/// состояние (без DPI-правил), чтобы следующий старт Mihomo не вернул YouTube/Discord в DIRECT.
pub async fn disable_zapret_after_failed_starts(state: &AppState) -> Result<(), String> {
    crate::shared_utils::persist_zapret_enabled_with_routing(state, false).await
}

/// Фоновое автообновление списков доменов Community Hostlists (каждые 24 часа).
pub fn spawn_community_hostlist_updater(state: AppState) {
    tokio::spawn(async move {
        // Начальная пауза после старта роутера/панели
        for _ in 0..30 {
            if is_shutdown() {
                return;
            }
            sleep(Duration::from_secs(1)).await;
        }

        loop {
            // Проверка каждый час
            for _ in 0..3600 {
                if is_shutdown() {
                    return;
                }
                sleep(Duration::from_secs(1)).await;
            }

            let (enabled, auto_update, last_updated) = {
                let cfg = state.config.read().await;
                (
                    cfg.zapret.community_hostlist_enabled,
                    cfg.zapret.community_hostlist_auto_update,
                    cfg.zapret.community_hostlist_last_updated.clone(),
                )
            };

            if !enabled || !auto_update {
                continue;
            }

            let should_update = match last_updated {
                None => true,
                Some(ref s) => {
                    if let Ok(last_dt) = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S") {
                        let now = chrono::Local::now().naive_local();
                        (now - last_dt).num_hours() >= 24
                    } else {
                        true
                    }
                }
            };

            if should_update {
                log_i!("[COMMUNITY-HOSTS] Запуск планового автообновления community hostlist (24ч)...");
                match crate::shared_utils::do_sync_community_hostlist(&state, None).await {
                    Ok((count, dt)) => {
                        log_i!("[COMMUNITY-HOSTS] ✓ Автообновление успешно: {} доменов ({})", count, dt);
                    }
                    Err(e) => {
                        log_w!("[COMMUNITY-HOSTS] Ошибка автообновления: {}", e);
                    }
                }
            }
        }
    });
}

pub fn spawn_zapret_update_checker(state: AppState) {
    tokio::spawn(async move {
        for _ in 0..15 {
            if is_shutdown() {
                return;
            }
            sleep(Duration::from_secs(1)).await;
        }

        loop {
            let last_check = {
                let cfg = state.config.read().await;
                cfg.zapret.last_update_check.clone()
            };

            let now = chrono::Local::now();
            if crate::shared_utils::is_zapret_5am_due(last_check.as_deref(), now) {
                log_i!("[ZAPRET-UPDATER] Наступило 5:00 утра — плановая проверка обновлений Zapret...");
                if let Err(e) = crate::shared_utils::check_zapret_update_core(&state, false).await {
                    log_w!("[ZAPRET-UPDATER] Ошибка проверки обновлений Zapret: {}", e);
                }
            }

            for _ in 0..3600 {
                if is_shutdown() {
                    return;
                }
                sleep(Duration::from_secs(1)).await;
            }
        }
    });
}

/// Интервал backoff (в секундах) для авто-перезапуска AdGuard Home сторожем: 60 -> 120 -> 300 -> 600.
pub fn adguard_restart_backoff_secs(attempts: u32) -> u64 {
    match attempts {
        0 => 60,
        1 => 120,
        2 => 300,
        _ => 600,
    }
}

/// Проверка, можно ли предпринять попытку авто-перезапуска AdGuard Home (с учётом cooldown/backoff).
pub fn can_attempt_adguard_restart(
    last_restart_at: Option<std::time::Instant>,
    now: std::time::Instant,
    attempts: u32,
) -> bool {
    match last_restart_at {
        None => true,
        Some(prev) => now.saturating_duration_since(prev)
            >= std::time::Duration::from_secs(adguard_restart_backoff_secs(attempts)),
    }
}

/// Фоновый сторож AdGuard Home: предотвращение DNS-блэкаутов при падении службы.
/// Если iptables-редирект XKEEN_ADGUARD активен, но AdGuard DNS listener не отвечает,
/// сторож временно снимает правила iptables и удаляет мёртвый 127.0.0.1:<port> из Mihomo DNS.
/// При включённом AdGuard и установленном бинарнике сторож пытается автоматически поднять службу (с backoff).
/// Как только AdGuard оживает, правила iptables и DNS Mihomo автоматически восстанавливаются.
pub fn spawn_adguard_monitor(state: AppState) {
    tokio::spawn(async move {
        // Начальная пауза для старта служб
        for _ in 0..12 {
            if SHUTDOWN.load(std::sync::atomic::Ordering::Acquire) {
                return;
            }
            sleep(Duration::from_secs(1)).await;
        }

        let mut iptables_temporarily_suspended = false;
        let mut last_restart_at: Option<std::time::Instant> = None;
        let mut restart_attempts: u32 = 0;
        let mut last_yaml_sync_fail_at: Option<std::time::Instant> = None;
        let mut yaml_sync_fail_attempts: u32 = 0;
        let mut was_agh_running = false;
        let mut last_agh_heal_mode: Option<bool> = None;
        let mut agh_heal_ticks_since: u32 = 0;

        loop {
            for _ in 0..6 {
                if SHUTDOWN.load(std::sync::atomic::Ordering::Acquire) {
                    return;
                }
                sleep(Duration::from_secs(1)).await;
            }

            if is_service_stopped() {
                continue;
            }

            // Atomicity #4/#13: сериализуем тик сторожа с API-переключателями AdGuard через adguard_lock
            let Ok(_adguard_guard) = state.adguard_lock().try_lock() else {
                continue;
            };

            // Защита от каскадного сбоя: пока Mihomo упал, AdGuard iptables НЕ восстанавливаются
            // (порядок восстановления: сначала Mihomo -> затем AdGuard). Но защитное СНЯТИЕ
            // редиректа при мёртвом AdGuard выполняется всегда — раньше сторож целиком
            // пропускал тик при MIHOMO_DOWN и оставлял LAN без DNS, если падали оба сервиса.
            let mihomo_down = is_mihomo_down();

            let (mut enabled, host, configured_port, adguard_cfg, router_ip, mihomo_config_path) = {
                let cfg = state.config.read().await;
                (
                    cfg.adguard.enabled || cfg.adblock_enabled,
                    cfg.adguard.host.clone(),
                    cfg.adguard.dns_port,
                    cfg.adguard.clone(),
                    cfg.rci.host.clone(),
                    cfg.mihomo.config_path.clone(),
                )
            };
            let dns_port = crate::adguard::detect_adguard_dns_port().unwrap_or(configured_port);

            // Автономный мониторинг фактического состояния службы AdGuard Home
            let agh_status = crate::adguard::get_status(&state.http, &adguard_cfg).await;
            let is_running_protected = agh_status.running && agh_status.protection_enabled;

            // Если AdGuard запущен и активен, но в конфигурации был выключен — автоматически синхронизируем
            let needs_cfg_sync =
                should_auto_integrate_adguard(is_running_protected, enabled, adguard_cfg.integration_choice_locked);
            if needs_cfg_sync {
                enabled = true;
            }
            if needs_cfg_sync && !mihomo_down {
                // Транзакция завершается reload Mihomo — при упавшем ядре она бессмысленна
                if let Ok(mut tx) = crate::transaction::ConfigTx::begin(&state).await {
                    // Автоподхват включает только интеграцию (один раз) и не трогает adblock_enabled (баг 116)
                    apply_adguard_auto_integration(tx.config_mut(), dns_port);
                    let _ = tx.commit_and_reload().await;
                    log_i!("[WATCHDOG] ✓ Автономная синхронизация: AdGuard Home активен, adguard.enabled=true зафиксирован в конфигурации");
                }
            }

            // Desync #9 (Flash Protection): запускаем heal_adguard_live_config_for_mode (читает AdGuardHome.yaml)
            // только при старте/восстановлении AdGuard, смене режима БС или редкой сверке раз в ~5 мин (50 тиков), а не каждые 6с.
            if agh_status.running {
                let is_wl_bs = crate::failover::is_whitelist_mode_or_bs_server(state.cfg_snapshot().await.as_ref());
                agh_heal_ticks_since = agh_heal_ticks_since.saturating_add(1);
                let should_heal = !was_agh_running
                    || last_agh_heal_mode != Some(is_wl_bs)
                    || agh_heal_ticks_since >= 50;
                if should_heal {
                    let _ = crate::adguard::heal_adguard_live_config_for_mode(
                        &state.http,
                        &adguard_cfg,
                        Some(&router_ip),
                        is_wl_bs,
                    )
                    .await;
                    last_agh_heal_mode = Some(is_wl_bs);
                    agh_heal_ticks_since = 0;
                }
                was_agh_running = true;
            } else {
                was_agh_running = false;
            }

            // G-02: десятки синхронных iptables-вызовов внутри is_adguard_iptables_active
            // фризили async-цикл — выносим в блокирующий пул tokio
            let iptables_active = tokio::task::spawn_blocking(move || {
                crate::adguard::is_adguard_iptables_active(dns_port)
            })
            .await
            .unwrap_or(false);

            let mihomo_restore_port = crate::adguard::resolve_adguard_restore_port(None, &mihomo_config_path);

            if !enabled && (!is_running_protected || adguard_cfg.integration_choice_locked) {
                set_adguard_down(false);
                if iptables_active {
                    let _ = crate::adguard::remove_adguard_iptables_async(Some(mihomo_restore_port)).await;
                }
                #[cfg(not(target_os = "linux"))]
                let proc_running = agh_status.running;
                #[cfg(target_os = "linux")]
                let proc_running = if !agh_status.running {
                    tokio::task::spawn_blocking(|| {
                        crate::system::is_process_running("AdGuardHome")
                    })
                    .await
                    .unwrap_or(false)
                } else {
                    true
                };
                if should_stop_idle_adguard(
                    enabled,
                    adguard_cfg.integration_choice_locked,
                    proc_running,
                    agh_status.protection_enabled,
                ) {
                    log_i!("[WATCHDOG] AdGuard Home выключен в конфиге, но процесс всё ещё занимает ОЗУ — выгружаем из памяти...");
                    let _ = crate::adguard::service_action("stop").await;
                }
                if !mihomo_down {
                    // Atomicity #13: проверяем маркер AGH_DNS_BEGIN до захвата ConfigTx/config_lock/routing_lock
                    let has_agh_block = tokio::fs::read_to_string(&mihomo_config_path)
                        .await
                        .map(|s| s.contains(crate::routing::AGH_DNS_BEGIN))
                        .unwrap_or(false);
                    if has_agh_block {
                        if let Ok(mut tx) = crate::transaction::ConfigTx::begin(&state).await {
                            if let Ok(raw_yaml) = tx.read_yaml().await {
                                if raw_yaml.contains(crate::routing::AGH_DNS_BEGIN) {
                                    if let Ok((new_yaml, _)) = crate::routing::apply_routing(&raw_yaml, tx.config()) {
                                        if tx.set_yaml(new_yaml).is_ok() {
                                            let _ = tx.commit_and_reload().await;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                iptables_temporarily_suspended = false;
                continue;
            }

            // Баг 1: флаг «AdGuard мёртв» обновляется на каждом тике сторожа через decide_adguard_down,
            // независимо от того, стоят ли сейчас правила iptables или сняты
            let mut listener_ok = crate::adguard::test_agh_dns_listener(&host, dns_port).await;
            let mut process_running = agh_status.running;
            // Защита от ложного перезапуска при таймауте HTTP API AdGuard под нагрузкой ОЗУ/CPU:
            // прежде чем считать процесс мёртвым, проверяем реальный PID в ОС.
            #[cfg(target_os = "linux")]
            if !process_running {
                process_running = tokio::task::spawn_blocking(|| {
                    crate::system::is_process_running("AdGuardHome")
                })
                .await
                .unwrap_or(false);
            }

            if listener_ok {
                restart_attempts = 0;
            } else if enabled && !process_running && !mihomo_down {
                // Zero-Touch самолечение: AdGuard включён в конфигурации и установлен, но процесс остановлен
                let has_binary = tokio::task::spawn_blocking(crate::adguard::find_adguard_binary)
                    .await
                    .ok()
                    .flatten()
                    .is_some();
                let now = std::time::Instant::now();
                if has_binary && can_attempt_adguard_restart(last_restart_at, now, restart_attempts) {
                    last_restart_at = Some(now);
                    restart_attempts = restart_attempts.saturating_add(1);
                    log_w!(
                        "[WATCHDOG] ⚠️ AdGuard Home включён, но процесс остановлен — автоматический запуск (попытка #{})...",
                        restart_attempts
                    );
                    match crate::adguard::service_action("start").await {
                        Ok(msg) => {
                            log_i!("[WATCHDOG] ✓ AdGuard Home запущен: {}", msg);
                            if crate::adguard::test_agh_dns_listener(&host, dns_port).await {
                                listener_ok = true;
                                process_running = true;
                                restart_attempts = 0;
                            }
                        }
                        Err(e) => {
                            log_w!("[WATCHDOG] Не удалось автоматически запустить AdGuard Home: {}", e);
                        }
                    }
                }
            }

            let adguard_down = decide_adguard_down(enabled || is_running_protected, process_running, listener_ok);
            set_adguard_down(adguard_down);

            // Синхронизация Mihomo config.yaml: не оставляем мёртвый 127.0.0.1:<agh_port> в dns.nameserver
            // BUG-075: при сбое commit_and_reload применяем backoff, чтобы не спамить транзакции каждые 6 сек.
            let now_sync = std::time::Instant::now();
            let yaml_sync_allowed = can_attempt_adguard_restart(
                last_yaml_sync_fail_at,
                now_sync,
                yaml_sync_fail_attempts,
            );
            if yaml_sync_allowed && adguard_down && !mihomo_down {
                if let Ok(mut tx) = crate::transaction::ConfigTx::begin(&state).await {
                    if let Ok(yaml) = tx.read_yaml().await {
                        if yaml.contains(crate::routing::AGH_DNS_BEGIN) {
                            let cleaned = crate::routing::ensure_dns_anti_poison(
                                &crate::routing::remove_adguard_dns_upstream(&yaml),
                            );
                            if cleaned != yaml && tx.set_yaml(cleaned).is_ok() {
                                log_w!(
                                    "[WATCHDOG] ⚠️ Удалён недоступный AdGuard DNS (127.0.0.1:{}) из Mihomo config.yaml, перезагружаем Mihomo...",
                                    dns_port
                                );
                                match tx.commit_and_reload().await {
                                    Ok(()) => {
                                        last_yaml_sync_fail_at = None;
                                        yaml_sync_fail_attempts = 0;
                                    }
                                    Err(e) => {
                                        last_yaml_sync_fail_at = Some(now_sync);
                                        yaml_sync_fail_attempts = yaml_sync_fail_attempts.saturating_add(1);
                                        log_w!("[WATCHDOG] Не удалось атомарно удалить AdGuard DNS из config.yaml: {}", e);
                                    }
                                }
                            }
                        }
                    }
                }
            } else if yaml_sync_allowed && !adguard_down && enabled && listener_ok && !mihomo_down {
                if let Ok(mut tx) = crate::transaction::ConfigTx::begin(&state).await {
                    if let Ok(yaml) = tx.read_yaml().await {
                        if !yaml.contains(crate::routing::AGH_DNS_BEGIN) {
                            if let Ok(with_agh) = crate::routing::apply_adguard_dns_upstream(&yaml, dns_port, true) {
                                let updated = crate::routing::ensure_dns_anti_poison(&with_agh);
                                if updated != yaml && tx.set_yaml(updated).is_ok() {
                                    log_i!(
                                        "[WATCHDOG] ✓ AdGuard DNS (127.0.0.1:{}) восстановлен в Mihomo config.yaml, перезагружаем Mihomo...",
                                        dns_port
                                    );
                                    match tx.commit_and_reload().await {
                                        Ok(()) => {
                                            last_yaml_sync_fail_at = None;
                                            yaml_sync_fail_attempts = 0;
                                        }
                                        Err(e) => {
                                            last_yaml_sync_fail_at = Some(now_sync);
                                            yaml_sync_fail_attempts = yaml_sync_fail_attempts.saturating_add(1);
                                            log_w!("[WATCHDOG] Не удалось атомарно восстановить AdGuard DNS в config.yaml: {}", e);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if iptables_active || iptables_temporarily_suspended {
                if !listener_ok && iptables_active {
                    // WAN-14: при оффлайне WAN внешний/кастомный AdGuard без локального rewrite probe.test
                    // может дать таймаут upstream, оставаясь живым — не снимаем XKEEN_ADGUARD, если процесс и HTTP API живы.
                    let wan_offline = !crate::failover::scoring::is_wan_online_cached();
                    if wan_offline && process_running && agh_status.running {
                        log_i!(
                            "[WATCHDOG] WAN оффлайн, но процесс и HTTP API AdGuard Home живы — сохраняем XKEEN_ADGUARD iptables"
                        );
                    } else {
                        // AdGuard Home упал или завис при активных правилах перенаправления!
                        log_w!(
                            "[WATCHDOG] ⚠️ AdGuard Home DNS-listener на {}:{} не отвечает! Временное отключение XKEEN_ADGUARD iptables для защиты от DNS-блэкаута...",
                            host,
                            dns_port
                        );
                        let _ = crate::adguard::remove_adguard_iptables_async(Some(mihomo_restore_port)).await;
                        iptables_temporarily_suspended = true;
                    }
                } else if iptables_temporarily_suspended && can_restore_adguard_iptables(mihomo_down, listener_ok) {
                    // AdGuard Home восстановился (и Mihomo жив — каскадная защита)
                    log_i!(
                        "[WATCHDOG] ✓ AdGuard Home DNS-listener на {}:{} восстановил работу! Повторное включение XKEEN_ADGUARD iptables.",
                        host,
                        dns_port
                    );
                    let _ = crate::adguard::apply_adguard_iptables_async(dns_port).await;
                    iptables_temporarily_suspended = false;
                }
            } else if (enabled || is_running_protected) && !iptables_active && !iptables_temporarily_suspended {
                // Если служба запущена и отвечает, но правила слетели (например, сброс KeeneticOS iptables)
                // Защита от каскадного сбоя: не восстанавливаем AdGuard iptables, если Mihomo упал!
                if !mihomo_down && can_restore_adguard_iptables(mihomo_down, listener_ok) {
                    let _ = crate::adguard::apply_adguard_iptables_async(dns_port).await;
                    log_i!("[WATCHDOG] ✓ Восстановлен системный редирект XKEEN_ADGUARD iptables (порт 53 -> {})", dns_port);
                }
            }
        }
    });
}

/// Фоновый сторож Mihomo (spawn_mihomo_health_monitor):
/// Предотвращение потери интернета при аварийном падении ядра Mihomo.
/// Если Mihomo падает при активных цепочках XKEEN_BS или XKEEN_GAMING,
/// весь TCP/UDP перенаправляется в мёртвые порты (5000/5001) -> блэкаут сети.
/// Сторож проверяет 127.0.0.1:9090/version каждые 12 секунд.
/// При 3 подряд сбоях (36 сек):
/// - Экстренно снимает iptables-цепочки XKEEN_BS и XKEEN_GAMING.
/// - Удаляет NDM-хуки (060-xkeen-gaming.sh, 061-xkeen-bs.sh).
/// - Пытается перезапустить службу (/opt/etc/init.d/S05xkeen restart или /opt/sbin/xkeen -restart).
/// - Устанавливает флаг MIHOMO_DOWN = true (блокируя также нежелательный подъем AdGuard).
///
/// При восстановлении Mihomo:
/// - Переприменяет правила перехвата через sync_full_tunnel_modes.
/// - Сбрасывает флаг MIHOMO_DOWN = false.
pub fn spawn_mihomo_health_monitor(state: AppState) {
    tokio::spawn(async move {
        // Начальная пауза для старта служб
        for _ in 0..15 {
            if SHUTDOWN.load(std::sync::atomic::Ordering::Acquire) {
                return;
            }
            sleep(Duration::from_secs(1)).await;
        }

        let mut consecutive_failures: u32 = 0;
        let mut iptables_cleaned: bool = false;
        let mut last_restart_at: Option<std::time::Instant> = None;
        let mut restart_attempts: u32 = 0;

        loop {
            for _ in 0..12 {
                if SHUTDOWN.load(std::sync::atomic::Ordering::Acquire) {
                    return;
                }
                sleep(Duration::from_secs(1)).await;
            }

            if is_service_stopped() {
                consecutive_failures = 0;
                continue;
            }

            let cfg = state.config.read().await.clone();
            let is_healthy = crate::mihomo::get_version(&state.http, &cfg).await.is_some();
            if is_healthy {
                restart_attempts = 0;
            }
            let (new_failures, should_cleanup, should_restore) =
                evaluate_mihomo_health_step(consecutive_failures, is_healthy, iptables_cleaned);
            consecutive_failures = new_failures;

            if should_cleanup {
                log_w!(
                    "[WATCHDOG] ⚠️ Mihomo ({}) не отвечает! Экстренное снятие iptables-правил перехвата трафика...",
                    cfg.mihomo_url()
                );

                // a & b) Экстренное снятие цепочек XKEEN_BS / XKEEN_GAMING
                // c) Удаление NDM-хуков
                crate::shared_utils::emergency_cleanup_full_tunnel_rules().await;

                // e) Установить флаг MIHOMO_DOWN = true
                set_mihomo_down(true);
                iptables_cleaned = true;
            }

            // WAN-03: отделяем одноразовое снятие iptables от повторяющихся попыток рестарта Mihomo
            // с экспоненциальным backoff (60/120/240/300с) — раньше при неудаче 1-й попытки рестарт больше не вызывался.
            if consecutive_failures >= 3 && !is_healthy {
                let now = std::time::Instant::now();
                if can_attempt_mihomo_restart(last_restart_at, now, restart_attempts) {
                    last_restart_at = Some(now);
                    restart_attempts = restart_attempts.saturating_add(1);
                    #[cfg(target_os = "linux")]
                    {
                        let cfg_restart = cfg.clone();
                        tokio::spawn(async move {
                            if let Err(e) = crate::system::start_or_restart_mihomo_core(
                                &cfg_restart,
                                "restart",
                                "WATCHDOG",
                            )
                            .await
                            {
                                log_w!("[WATCHDOG] Не удалось перезапустить ядро Mihomo: {e}");
                            }
                        });
                    }
                } else {
                    log_i!("[WATCHDOG] Перезапуск Mihomo отложен (активен cooldown/backoff)");
                }
            } else if should_restore || (is_healthy && is_mihomo_down()) {
                log_i!("[WATCHDOG] ✓ Mihomo восстановил работу! Повторное применение iptables-правил.");

                // Флаг снимаем ДО синка: sync_full_tunnel_modes не ставит перехват,
                // пока MIHOMO_DOWN=true, иначе восстановление было бы пустой операцией.
                set_mihomo_down(false);
                iptables_cleaned = false;

                // Восстановление iptables и NDM-хуков через sync_full_tunnel_modes
                let bs_active = cfg.whitelist.enabled;
                let gaming_active = cfg.gaming.enabled && cfg.gaming.mode == config::GamingMode::Compatibility;

                if bs_active || gaming_active {
                    let (redir_port, tproxy_port) = if let Ok(yaml) = tokio::fs::read_to_string(&cfg.mihomo.config_path).await {
                        let ports = routing::redir_ports(&yaml);
                        (ports.redir, ports.tproxy)
                    } else {
                        (5000, 5001)
                    };
                    let dns_port = crate::shared_utils::resolve_active_dns_port(&cfg);
                    if let Err(e) = crate::shared_utils::sync_full_tunnel_modes(&cfg, redir_port, tproxy_port, dns_port).await {
                        log_w!("[WATCHDOG] Ошибка восстановления полного перехвата: {}", e);
                    }
                }
            } else if is_healthy && !is_mihomo_down() {
                // Desync #2: даже если Mihomo API жив, KeeneticOS ndm может сбросить XKEEN_BS / XKEEN_GAMING в iptables.
                // Проверяем наличие активного jump в nat PREROUTING и восстанавливаем правила автоматически.
                let bs_active = cfg.whitelist.enabled;
                let gaming_active = cfg.gaming.enabled && cfg.gaming.mode == config::GamingMode::Compatibility;
                if bs_active || gaming_active {
                    let expected_chain = if bs_active { "XKEEN_BS" } else { "XKEEN_GAMING" };
                    let ipt = crate::system::iptables_cmd_str();
                    let check_cmd = format!("{ipt} -t nat -S PREROUTING 2>/dev/null | grep -q -- '-j {expected_chain}'");
                    let chain_present = run_cmd_bounded("sh", &["-c", &check_cmd], 10)
                        .await
                        .map(|o| o.status.success())
                        .unwrap_or(true);
                    if !chain_present {
                        log_w!(
                            "[WATCHDOG] ⚠️ Цепочка {} отсутствует в iptables PREROUTING при живом Mihomo — авто-восстановление...",
                            expected_chain
                        );
                        let (redir_port, tproxy_port) = if let Ok(yaml) = tokio::fs::read_to_string(&cfg.mihomo.config_path).await {
                            let ports = routing::redir_ports(&yaml);
                            (ports.redir, ports.tproxy)
                        } else {
                            (5000, 5001)
                        };
                        let dns_port = crate::shared_utils::resolve_active_dns_port(&cfg);
                        if let Err(e) = crate::shared_utils::sync_full_tunnel_modes(&cfg, redir_port, tproxy_port, dns_port).await {
                            log_w!("[WATCHDOG] Ошибка авто-восстановления {}: {}", expected_chain, e);
                        }
                    }
                }
            }
        }
    });
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct RecentGamingConn {
    pub target: String,
    #[serde(default)]
    pub host: String,
    pub destination: String,
    pub network: String,
    pub device_ip: String,
    pub last_seen: String,
    pub ignored: bool,
}

static RECENT_GAMING_CONNS: std::sync::Mutex<Vec<RecentGamingConn>> = std::sync::Mutex::new(Vec::new());

pub fn get_recent_gaming_conns(ignored_list: &[String]) -> Vec<RecentGamingConn> {
    let mut list = RECENT_GAMING_CONNS.lock().map(|g| g.clone()).unwrap_or_default();
    for item in &mut list {
        if item.host.is_empty() && !item.target.is_empty() {
            item.host = item.target.clone();
        }
        item.ignored = is_conn_target_ignored(&item.target, &item.destination, ignored_list);
    }
    list
}

/// Вспомогательная логика шага проверки состояния Mihomo для unit-тестов и основного цикла.
/// Принимает текущее число сбоев, состояние Mihomo (healthy), и флаги.
/// Возвращает (новое число сбоев, нужно ли вызвать аварийную очистку, нужно ли вызвать восстановление).
pub fn evaluate_mihomo_health_step(
    consecutive_failures: u32,
    is_healthy: bool,
    iptables_cleaned: bool,
) -> (u32, bool, bool) {
    if !is_healthy {
        let new_failures = consecutive_failures + 1;
        let should_cleanup = new_failures >= 3 && !iptables_cleaned;
        (new_failures, should_cleanup, false)
    } else {
        let should_restore = iptables_cleaned;
        (0, false, should_restore)
    }
}

/// Проверка, разрешено ли восстанавливать AdGuard Home iptables с учетом статуса Mihomo.
/// Защита от каскадного сбоя: если Mihomo упал, AdGuard iptables НЕ восстанавливаются.
pub fn can_restore_adguard_iptables(mihomo_down: bool, adguard_listener_ok: bool) -> bool {
    !mihomo_down && adguard_listener_ok
}

/// Чистая логика решения о том, считается ли AdGuard упавшим (ADGUARD_DOWN) (баг 1).
/// Если интеграция включена (enabled), но процесс не запущен или DNS-слушатель не отвечает — down = true.
/// Если интеграция выключена намеренно — down = false (флаг сбрасывается).
/// Нужно ли принудительно выгрузить процесс AdGuardHome из ОЗУ, когда интеграция выключена.
/// Возвращает `true`, если `!enabled && process_running` и либо защита выключена (`!protection_enabled`),
/// либо пользователь явно зафиксировал выключение (`integration_choice_locked`).
pub fn should_stop_idle_adguard(
    enabled: bool,
    integration_choice_locked: bool,
    process_running: bool,
    protection_enabled: bool,
) -> bool {
    !enabled && process_running && (!protection_enabled || integration_choice_locked)
}

pub fn decide_adguard_down(enabled: bool, process_running: bool, listener_ok: bool) -> bool {
    if !enabled {
        false
    } else {
        !process_running || !listener_ok
    }
}

pub fn is_conn_target_ignored(target: &str, destination: &str, ignored_list: &[String]) -> bool {
    let t_low = target.trim().to_lowercase();
    let d_low = destination.trim().to_lowercase();
    let dest_ip = d_low.split(':').next().unwrap_or("");
    ignored_list.iter().any(|ig| {
        let ig_low = ig.trim().to_lowercase();
        if ig_low.is_empty() {
            return false;
        }
        t_low == ig_low
            || d_low == ig_low
            || dest_ip == ig_low
            || t_low.ends_with(&format!(".{ig_low}"))
    })
}

/// Неигровые домены (магазин/сообщество/CDN Steam и фоновые домены Discord),
/// которые не должны запускать или продлевать умный игровой режим (Баг 11.1).
pub const NON_GAMING_TRIGGER_HOSTS: &[&str] = &[
    "store.steampowered.com",
    "steamcommunity.com",
    "steamstatic.com",
    "steamcontent.com",
    "steamcdn-a.akamaihd.net",
    "discord.com",
    "discordapp.com",
    "discordapp.net",
    "discord.gg",
    "discord.media",
    "discordcdn.com",
];

/// Диапазоны UDP-портов, исключённых из игровой эвристики (Баг 11.2):
/// VPN (OpenVPN 1194, IPsec 4500, Tailscale 41641, WireGuard 51820-51821),
/// SSDP/mDNS (1900, 5353-5354), STUN/WebRTC/VoIP (3478-3481, 5060-5061, 5349, 19302-19309),
/// Zoom (8801-8810), BitTorrent (6881-6889).
pub const NON_GAMING_UDP_PORT_RANGES: &[(u16, u16)] = &[
    (1194, 1194),
    (1900, 1900),
    (3478, 3481),
    (4500, 4500),
    (5060, 5061),
    (5349, 5349),
    (5353, 5354),
    (6881, 6889),
    (8801, 8810),
    (19302, 19309),
    (41641, 41641),
    (51820, 51821),
];

fn is_non_gaming_trigger_host(host_low: &str) -> bool {
    if host_low.is_empty() {
        return false;
    }
    NON_GAMING_TRIGGER_HOSTS.iter().any(|&ex| {
        host_low == ex || host_low.ends_with(&format!(".{ex}"))
    })
}

pub fn is_gaming_connection_match(
    host: &str,
    dest_ip: &str,
    dest_port: &str,
    network: &str,
    rule: &str,
    gaming_domains: &[String],
) -> bool {
    let host_low = host.trim().to_lowercase();
    if is_non_gaming_trigger_host(&host_low) {
        return false;
    }
    let rule_low = rule.to_lowercase();
    if rule_low.contains("category-games") || rule_low.contains("gaming") {
        return true;
    }
    if !host_low.is_empty() {
        for gd in gaming_domains {
            let gd_low = gd.trim().to_lowercase();
            if !gd_low.is_empty() && (host_low == gd_low || host_low.ends_with(&format!(".{gd_low}"))) {
                return true;
            }
        }
    }
    is_gaming_udp_heuristic(dest_ip, dest_port, network)
}

/// UDP-эвристика игрового трафика: высокие порты, кроме портов из `NON_GAMING_UDP_PORT_RANGES` (Баг 11.2).
pub fn is_gaming_udp_heuristic(dest_ip: &str, dest_port: &str, network: &str) -> bool {
    if !network.eq_ignore_ascii_case("udp") || dest_ip.is_empty() {
        return false;
    }
    let Ok(port_num) = dest_port.parse::<u16>() else {
        return false;
    };
    port_num >= 1024
        && !NON_GAMING_UDP_PORT_RANGES
            .iter()
            .any(|&(lo, hi)| port_num >= lo && port_num <= hi)
}

/// Порог P2P (баг 11a): игра держит связь с 1–3 серверами, торрент/DHT — с десятками пиров.
pub const P2P_UDP_PEER_THRESHOLD: usize = 12;

/// Источники, у которых UDP-эвристике соответствует больше P2P_UDP_PEER_THRESHOLD разных адресов —
/// это P2P (торрент), и UDP-эвристика для них не продлевает игровую активность.
pub fn p2p_udp_sources(conns: &[serde_json::Value]) -> std::collections::HashSet<String> {
    let mut peers: std::collections::HashMap<String, std::collections::HashSet<String>> = std::collections::HashMap::new();
    for c in conns {
        let Some(meta) = c.get("metadata") else { continue };
        let s = |k: &str| meta.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let port = meta
            .get("destinationPort")
            .map(|p| p.as_str().map(String::from).or_else(|| p.as_u64().map(|n| n.to_string())).unwrap_or_default())
            .unwrap_or_default();
        let (src, dst, net) = (s("sourceIP"), s("destinationIP"), s("network"));
        if !src.is_empty() && is_gaming_udp_heuristic(&dst, &port, &net) {
            peers.entry(src).or_default().insert(dst);
        }
    }
    peers.into_iter().filter(|(_, d)| d.len() > P2P_UDP_PEER_THRESHOLD).map(|(s, _)| s).collect()
}

pub fn record_recent_gaming_conn(conn: RecentGamingConn) {
    if let Ok(mut guard) = RECENT_GAMING_CONNS.lock() {
        if let Some(existing) = guard.iter_mut().find(|c| c.target.eq_ignore_ascii_case(&conn.target)) {
            existing.destination = conn.destination;
            existing.network = conn.network;
            existing.device_ip = conn.device_ip;
            existing.last_seen = conn.last_seen;
            existing.ignored = conn.ignored;
        } else {
            guard.insert(0, conn);
            if guard.len() > 25 {
                guard.truncate(25);
            }
        }
    }
}

/// Баг 10 & 17: IP устройств, за которыми следит умный режим: только включённые устройства с IP.
pub fn smart_gaming_watch_ips(gaming: &config::GamingConfig) -> Vec<String> {
    gaming
        .devices
        .iter()
        .filter(|d| d.enabled)
        .map(|d| d.ip.trim().to_string())
        .filter(|ip| !ip.is_empty())
        .collect()
}

pub fn spawn_smart_gaming_monitor(state: AppState) {
    tokio::spawn(async move {
        for _ in 0..12 {
            if is_shutdown() {
                return;
            }
            sleep(Duration::from_secs(1)).await;
        }

        let mut last_active_instant: Option<std::time::Instant> = None;

        loop {
            for _ in 0..8 {
                if is_shutdown() {
                    return;
                }
                sleep(Duration::from_secs(1)).await;
            }

            if is_service_stopped() {
                continue;
            }

            let cfg = state.config.read().await.clone();
            if !cfg.gaming.smart_mode && !cfg.gaming.enabled {
                continue;
            }

            // Собираем список всех известных игровых доменов (даже если сейчас gaming.enabled == false)
            let mut probe_gaming = cfg.gaming.clone();
            probe_gaming.enabled = true;
            let gaming_domains = routing::get_gaming_domains(&probe_gaming);

            // Баг 10: следим за всеми выбранными игровыми устройствами, а не только за первым
            let watch_ips = smart_gaming_watch_ips(&cfg.gaming);

            let Ok(val) = mihomo::m_get(&state.http, &cfg, "/connections").await else {
                continue;
            };

            let mut found_non_ignored = false;
            let mut trigger_target = String::new();
            let now_str = chrono::Local::now().format("%H:%M:%S").to_string();

            if let Some(conns) = val.get("connections").and_then(|c| c.as_array()) {
                // Баг 11a: у источника P2P-трафика (торрент) UDP-эвристика не считается игрой
                let p2p_sources = p2p_udp_sources(conns);
                for c in conns {
                    let Some(meta) = c.get("metadata") else { continue };
                    let src_ip = meta.get("sourceIP").and_then(|s| s.as_str()).unwrap_or("");
                    if !watch_ips.is_empty() && !watch_ips.iter().any(|ip| ip == src_ip) {
                        continue;
                    }
                    let host = meta.get("host").and_then(|h| h.as_str()).unwrap_or("");
                    let dest_ip = meta.get("destinationIP").and_then(|d| d.as_str()).unwrap_or("");
                    let dest_port = meta
                        .get("destinationPort")
                        .map(|p| {
                            if let Some(s) = p.as_str() {
                                s.to_string()
                            } else if let Some(n) = p.as_u64() {
                                n.to_string()
                            } else {
                                String::new()
                            }
                        })
                        .unwrap_or_default();
                    let net = meta.get("network").and_then(|n| n.as_str()).unwrap_or("tcp");
                    // Баг 11c: `rule` — тип правила (DomainSuffix, GeoSite…), категория/имя набора — в `rulePayload`
                    let rule = c.get("rulePayload").and_then(|r| r.as_str()).unwrap_or("");

                    let is_game = if p2p_sources.contains(src_ip) {
                        is_gaming_connection_match(host, "", "", "", rule, &gaming_domains)
                    } else {
                        is_gaming_connection_match(host, dest_ip, &dest_port, net, rule, &gaming_domains)
                    };
                    if is_game {
                        let destination = format!("{dest_ip}:{dest_port}");
                        let target = if !host.trim().is_empty() {
                            host.trim().to_lowercase()
                        } else {
                            destination.clone()
                        };
                        let ignored = is_conn_target_ignored(&target, &destination, &cfg.gaming.ignored_game_conns);
                        record_recent_gaming_conn(RecentGamingConn {
                            host: target.clone(),
                            target: target.clone(),
                            destination,
                            network: net.to_uppercase(),
                            device_ip: src_ip.to_string(),
                            last_seen: now_str.clone(),
                            ignored,
                        });
                        if !ignored {
                            found_non_ignored = true;
                            if trigger_target.is_empty() {
                                trigger_target = target;
                            }
                        }
                    }
                }
            }

            if !cfg.gaming.smart_mode {
                continue;
            }

            if found_non_ignored {
                last_active_instant = Some(std::time::Instant::now());
                // Баг 7: умный режим только включает игровой туннель, выбранный режим не трогает
                if !cfg.gaming.enabled {
                    // X-02: пока failover приостановил игровой режим (активен узел [БС],
                    // gaming_suspended=true) — авто-включение запрещено во избежание
                    // воспроизведения конфликта сокетов БС↔gaming.
                    if cfg.whitelist.gaming_suspended {
                        log_i!(
                            "[SMART-GAMING] ⏸️ Обнаружено игровое подключение ({}), но игровой режим приостановлен failover (активен узел [БС]) — авто-включение пропущено",
                            trigger_target
                        );
                    }
                    // Включаем игровой режим только если выбрано игровое устройство с IP
                    else if !watch_ips.is_empty() {
                        log_i!(
                            "[SMART-GAMING] 🎮 Обнаружено игровое подключение ({}) на {} — автоматическое включение игрового режима",
                            trigger_target,
                            watch_ips.join(", ")
                        );
                        if let Err(e) = apply_smart_gaming_toggle(&state, true).await {
                            log_w!("[SMART-GAMING] Не удалось включить игровой режим, настройки не изменены: {e}");
                        }
                    }
                }
            } else if cfg.gaming.enabled {
                let idle_mins = cfg.gaming.smart_idle_timeout_mins.max(1) as u64;
                let idle_dur = Duration::from_secs(idle_mins * 60);
                let ref_instant = *last_active_instant.get_or_insert_with(std::time::Instant::now);
                if ref_instant.elapsed() >= idle_dur {
                    log_i!(
                        "[SMART-GAMING] 💤 Нет активных игровых подключений более {} мин — автоматическое отключение игрового режима",
                        idle_mins
                    );
                    last_active_instant = None;
                    if let Err(e) = apply_smart_gaming_toggle(&state, false).await {
                        log_w!("[SMART-GAMING] Не удалось выключить игровой режим, настройки не изменены: {e}");
                    }
                }
            }
        }
    });
}

/// Изменения конфига при авто-переключении умным режимом: только флаг включения (баг 7 — режим
/// пользователя KnownServices/SmartSplit/BypassRu/Compatibility сохраняется).
pub fn apply_smart_gaming_flags(c: &mut config::AppConfig, enable: bool) {
    c.gaming.enabled = enable;
}

/// Включение/выключение игрового режима умным режимом (баг 9): config.json, config.yaml и reload Mihomo —
/// одна транзакция. Если ядро не приняло конфиг, ничего не сохраняется и iptables не трогаются.
pub async fn apply_smart_gaming_toggle(state: &AppState, enable: bool) -> Result<config::AppConfig, String> {
    if enable {
        // Баг 5: проверяем фактический активный узел, а не только флаг приостановки
        let cfg = state.config.read().await.clone();
        let active = mihomo::get_active_server(&state.http, &cfg).await?;
        if crate::failover::gaming_enable_blocked_by_bs(&cfg, active.as_ref()) {
            return Err(crate::failover::GAMING_BLOCKED_BY_BS.to_string());
        }
    }
    let (new_cfg, new_yaml) = crate::shared_utils::commit_config_with_routing(state, |c| apply_smart_gaming_flags(c, enable)).await?;
    if enable {
        let target_srv = if new_cfg.gaming.target_server.trim().is_empty() {
            "Fastest"
        } else {
            new_cfg.gaming.target_server.trim()
        };
        // Баг 8: сбрасываем только сокеты игровых устройств, а не всей LAN
        let _ = mihomo::switch_gaming_group(&state.http, &new_cfg, target_srv).await;
    }
    let ports = routing::redir_ports(&new_yaml);
    let (redir_port, tproxy_port) = (ports.redir, ports.tproxy);
    let dns_port = crate::shared_utils::resolve_active_dns_port(&new_cfg);
    let _ = crate::shared_utils::sync_full_tunnel_modes(&new_cfg, redir_port, tproxy_port, dns_port).await;
    // Баг 33: при активном Zapret + Discord Voice UDP обновляем RETURN-правила UDP 50000:65535
    sync_zapret_for_gaming_if_needed(&new_cfg, state.config_path.as_ref()).await;
    Ok(new_cfg)
}

/// Автоподхват активного AdGuard Home в стороже (баг 116):
/// включает только `adguard.enabled = true`, фиксирует `integration_choice_locked = true`
/// и обновляет `dns_port` (если > 0), НЕ изменяя `adblock_enabled`.
pub fn apply_adguard_auto_integration(cfg: &mut config::AppConfig, dns_port: u16) {
    cfg.adguard.enabled = true;
    cfg.adguard.integration_choice_locked = true;
    if dns_port > 0 {
        cfg.adguard.dns_port = dns_port;
    }
}

/// Можно ли сторожу самому включить интеграцию AdGuard (баг 116): только для работающего с защитой AGH,
/// пока интеграция выключена и пользователь ещё ни разу не делал выбор (Zero-Touch для внешнего AGH).
pub fn should_auto_integrate_adguard(running_protected: bool, integration_enabled: bool, choice_locked: bool) -> bool {
    running_protected && !integration_enabled && !choice_locked
}

/// Интервал фонового автоподбора лучшего узла для Google AI / Flow (Баг 53): 15 минут.
pub const FLOW_AUTO_SELECT_INTERVAL_SECS: u64 = 15 * 60;
/// Порог гистерезиса для фонового переключения Google AI (мс).
pub const FLOW_AUTO_SELECT_HYSTERESIS_MS: i64 = 40;

#[derive(Debug, Clone, Copy, Default)]
pub struct FlowAutoSelectFlags {
    pub enabled: bool,
    pub service_stopped: bool,
    pub speedtest_busy: bool,
    pub check_in_progress: bool,
}

/// Чистая проверка разрешения тика фонового автоподбора Google AI (Баг 53.2).
pub fn flow_auto_select_tick_allowed(flags: FlowAutoSelectFlags) -> bool {
    flags.enabled && !flags.service_stopped && !flags.speedtest_busy && !flags.check_in_progress
}

/// Чистое решение о переключении узла Google AI с гистерезисом (Баг 53.2).
pub fn should_switch_flow_server(
    current: Option<&str>,
    candidates: &[(String, i64)],
    hysteresis_ms: i64,
) -> Option<String> {
    let mut best: Option<(&str, i64)> = None;
    for (id, ping) in candidates {
        if *ping <= 0 || id.trim().is_empty() {
            continue;
        }
        if best.is_none_or(|(_, bp)| *ping < bp) {
            best = Some((id.as_str(), *ping));
        }
    }
    let (best_id, best_ping) = best?;
    let cur = current.map(str::trim).filter(|s| !s.is_empty());
    match cur {
        None => Some(best_id.to_string()),
        Some(c) if c == best_id => None,
        Some(c) => {
            let cur_ping = candidates
                .iter()
                .find(|(id, p)| id == c && *p > 0)
                .map(|(_, p)| *p);
            match cur_ping {
                None => Some(best_id.to_string()),
                Some(cp) if cp - best_ping >= hysteresis_ms => Some(best_id.to_string()),
                Some(_) => None,
            }
        }
    }
}

/// Один тик фонового автоподбора узла Google AI (Баг 53).
pub async fn run_flow_auto_select_tick(state: &AppState) {
    let cfg = state.config.read().await.clone();
    let flags = FlowAutoSelectFlags {
        enabled: cfg.flow_auto_select,
        service_stopped: is_service_stopped(),
        speedtest_busy: state.speedtest_lock.try_lock().is_err(),
        check_in_progress: crate::failover::CHECK_IN_PROGRESS.try_lock().is_err(),
    };
    if !flow_auto_select_tick_allowed(flags) {
        return;
    }

    let pings = crate::mihomo::ping_flow_servers(&state.http, &cfg, 3500).await;
    if pings.is_empty() {
        return;
    }
    let candidates: Vec<(String, i64)> = pings
        .into_iter()
        .filter(|(name, ping)| {
            *ping > 0
                && !matches!(name.as_str(), "DIRECT" | "REJECT" | "GLOBAL" | "COMPATIBLE" | "PASS")
                && !matches!(crate::mihomo::detect_country(name), Some("RU") | Some("BY"))
        })
        .collect();

    if let Some(target) = should_switch_flow_server(
        cfg.flow_server.as_deref(),
        &candidates,
        FLOW_AUTO_SELECT_HYSTERESIS_MS,
    ) {
        if crate::mihomo::switch_flow_server(state, &target).await.is_ok() {
            if let Ok(mut tx) = crate::transaction::ConfigTx::begin(state).await {
                tx.config_mut().flow_server = Some(target.clone());
                let _ = tx.commit_without_reload().await;
            }
            log_i!("[FLOW-AUTO] Фоновый автоподбор переключил Google AI на '{target}'");
        }
    }
}

/// Запуск фонового цикла автоподбора сервера Google AI (раз в `FLOW_AUTO_SELECT_INTERVAL_SECS`).
pub fn spawn_flow_auto_select_loop(state: AppState) {
    tokio::spawn(async move {
        if sleep_or_shutdown(Duration::from_secs(45)).await {
            return;
        }
        loop {
            if is_shutdown() {
                break;
            }
            run_flow_auto_select_tick(&state).await;
            if sleep_or_shutdown(Duration::from_secs(FLOW_AUTO_SELECT_INTERVAL_SECS)).await {
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_watchdog_shutdown_flag() {
        // BUG-215: не мутируем глобальный SHUTDOWN (иначе ломаем параллельные тесты),
        // тестируем реальный production-примитив sleep_or_notify на локальном AtomicBool.
        let local_flag = std::sync::atomic::AtomicBool::new(false);
        let local_notify = tokio::sync::Notify::new();
        assert!(!local_flag.load(std::sync::atomic::Ordering::Acquire));
        assert!(!sleep_or_notify(Duration::from_millis(5), &local_flag, &local_notify).await);
        local_flag.store(true, std::sync::atomic::Ordering::Release);
        local_notify.notify_waiters();
        assert!(sleep_or_notify(Duration::from_secs(10), &local_flag, &local_notify).await);
        assert!(!is_shutdown(), "global watchdog SHUTDOWN must remain clean during parallel tests");
    }

    #[test]
    fn test_smart_gaming_connection_match_and_ignore() {
        let domains = vec!["riotgames.com".to_string(), "blizzard.com".to_string()];
        assert!(is_gaming_connection_match("api.riotgames.com", "1.2.3.4", "443", "tcp", "MATCH", &domains));
        assert!(is_gaming_connection_match("", "155.133.248.34", "27015", "udp", "MATCH", &domains));
        assert!(!is_gaming_connection_match("google.com", "8.8.8.8", "443", "udp", "MATCH", &domains));

        let ignored = vec!["api.riotgames.com".to_string(), "155.133.248.34:27015".to_string()];
        assert!(is_conn_target_ignored("api.riotgames.com", "1.2.3.4:443", &ignored));
        assert!(is_conn_target_ignored("155.133.248.34:27015", "155.133.248.34:27015", &ignored));
        assert!(!is_conn_target_ignored("blizzard.com", "162.159.130.234:443", &ignored));
    }

    #[test]
    fn test_watchdog_effective_needs_checks_prevents_infinite_loop() {
        // BUG-16: When all force_domains are intercepted by Zapret Direct (e.g. youtube.com),
        // needs_force must be FALSE, preventing missing_force = true and 4-second reload loop.
        let zapret_cfg = crate::config::ZapretConfig {
            enabled: true,
            hybrid_youtube: true,
            ..Default::default()
        };

        let force_domains = ["youtube.com".to_string(), "googlevideo.com".to_string()];
        let direct_domains: Vec<String> = vec![];

        let needs_force = force_domains.iter().any(|d| {
            let clean = crate::config::normalize_domain(d);
            if clean.is_empty() || !clean.contains('.') {
                return false;
            }
            if direct_domains.iter().any(|dir| crate::config::normalize_domain(dir) == clean) {
                return false;
            }
            if zapret_cfg.enabled && routing::is_zapret_direct_domain(&clean, &zapret_cfg) {
                return false;
            }
            true
        });
        assert!(!needs_force, "needs_force must be false when all domains are intercepted by zapret hybrid");

        // When device_routing has entries but none have active servers
        let mut dev_routing = std::collections::BTreeMap::new();
        dev_routing.insert("192.168.1.50".to_string(), crate::config::DeviceRouting { servers: vec![], ..Default::default() });
        dev_routing.insert("192.168.1.51".to_string(), crate::config::DeviceRouting { servers: vec!["default".to_string()], ..Default::default() });
        let schedules: Vec<crate::config::DeviceSchedule> = vec![];
        let gaming_cfg = crate::config::GamingConfig::default();

        let has_active_device_assignments = dev_routing.values().any(|dr| {
            dr.servers.first().is_some_and(|s| !s.trim().is_empty() && s.trim() != "default")
        }) || schedules.iter().any(|s| s.enabled)
           || (gaming_cfg.enabled && gaming_cfg.devices.iter().any(|d| d.enabled && d.server.as_ref().is_some_and(|s| !s.trim().is_empty())));

        assert!(!has_active_device_assignments, "needs_device must be false when no device has an active non-default server");
    }

    #[test]
    fn test_gaming_watchdog_port_exclusions() {
        // BUG-23: Exclude STUN, VoIP, and WebRTC ports from gaming match
        let domains = vec!["steamcommunity.com".to_string()];
        // STUN / VoIP / WebRTC ports should return false
        assert!(!is_gaming_connection_match("", "1.2.3.4", "3478", "udp", "MATCH", &domains));
        assert!(!is_gaming_connection_match("", "1.2.3.4", "5060", "udp", "MATCH", &domains));
        assert!(!is_gaming_connection_match("", "1.2.3.4", "5061", "tcp", "MATCH", &domains));
        assert!(!is_gaming_connection_match("", "1.2.3.4", "5349", "udp", "MATCH", &domains));
        assert!(!is_gaming_connection_match("", "1.2.3.4", "19302", "udp", "MATCH", &domains));
        assert!(!is_gaming_connection_match("", "1.2.3.4", "19309", "udp", "MATCH", &domains));

        // Actual game server port should return true
        assert!(is_gaming_connection_match("", "155.133.248.34", "27015", "udp", "MATCH", &domains));
    }

    #[test]
    fn test_gaming_conn_struct_sync() {
        // BUG-24: Host and target fields in RecentGamingConn
        let conn = RecentGamingConn {
            target: "155.133.248.34:27015".into(),
            host: "155.133.248.34:27015".into(),
            destination: "155.133.248.34:27015".into(),
            network: "udp".into(),
            device_ip: "192.168.1.100".into(),
            last_seen: "12:00:00".into(),
            ignored: false,
        };
        assert_eq!(conn.host, conn.target);
    }

    #[test]
    fn test_mihomo_health_check_failure_and_recovery_lifecycle() {
        // Проверка жизненного цикла сторожа Mihomo:
        // 1-2 неудачные проверки -> счетчик растет, очистка НЕ вызывается
        let (f1, clean1, rest1) = evaluate_mihomo_health_step(0, false, false);
        assert_eq!(f1, 1);
        assert!(!clean1, "1 сбой не должен инициировать снятие правил");
        assert!(!rest1);

        let (f2, clean2, rest2) = evaluate_mihomo_health_step(1, false, false);
        assert_eq!(f2, 2);
        assert!(!clean2, "2 сбоя не должны инициировать снятие правил");
        assert!(!rest2);

        // 3-й сбой подряд (36 сек) -> экстренная очистка iptables!
        let (f3, clean3, rest3) = evaluate_mihomo_health_step(2, false, false);
        assert_eq!(f3, 3);
        assert!(clean3, "3 подряд сбоя ДОЛЖНЫ инициировать экстренное снятие iptables!");
        assert!(!rest3);

        // Последующие сбои, если очистка уже проведена -> не спамим очистку повторно
        let (f4, clean4, rest4) = evaluate_mihomo_health_step(3, false, true);
        assert_eq!(f4, 4);
        assert!(!clean4, "Не должно повторно инициировать очистку при уже снятых правилах");
        assert!(!rest4);

        // Восстановление Mihomo -> триггер восстановления sync_full_tunnel_modes
        let (f_rec, clean_rec, rest_rec) = evaluate_mihomo_health_step(4, true, true);
        assert_eq!(f_rec, 0, "Счетчик сбоев должен сброситься в 0");
        assert!(!clean_rec);
        assert!(rest_rec, "При оживлении Mihomo должно быть вызвано восстановление правил");
    }

    /// Продакшн-часть исходника (без модуля тестов) для проверок порядка вызовов.
    fn production_source() -> &'static str {
        let src = include_str!("watchdog.rs");
        let cut = src.find("#[cfg(test)]\nmod tests").or_else(|| src.find("#[cfg(test)]\r\nmod tests")).unwrap_or(src.len());
        &src[..cut]
    }

    #[test]
    fn test_mihomo_restore_clears_down_flag_before_tunnel_sync() {
        // REG: sync_full_tunnel_modes не ставит перехват при MIHOMO_DOWN=true,
        // поэтому флаг обязан сниматься ДО синка — иначе восстановление пустое.
        let src = production_source();
        let restore = src.find("Mihomo восстановил работу").expect("restore branch");
        let tail = &src[restore..];
        let clear = tail.find("set_mihomo_down(false)").expect("flag reset in restore branch");
        let sync = tail.find("sync_full_tunnel_modes(").expect("tunnel sync in restore branch");
        assert!(clear < sync, "MIHOMO_DOWN должен сниматься до sync_full_tunnel_modes");
    }

    #[test]
    fn test_schedules_do_not_drop_whole_lan_connections() {
        // REG: расписание одного устройства вызывало switch_group → DELETE /connections
        // для ВСЕХ устройств LAN. Допустим только точечный switch_group_scoped.
        let src = production_source();
        let start = src.find("pub fn spawn_schedules_monitor").expect("schedules monitor");
        let end = src[start..].find("pub fn spawn_dhcp_device_monitor").map(|e| start + e).unwrap_or(src.len());
        let body = &src[start..end];
        assert!(!body.contains("mihomo::switch_group("), "расписания не должны рвать соединения всей LAN");
        assert!(body.contains("mihomo::switch_group_scoped("));
    }

    #[test]
    fn test_dhcp_rebuild_keeps_provider_nodes_and_updates_device_ip() {
        // REG: DHCP-монитор пересобирал только игровой блок с providers = &[] —
        // группа 🎮 Gaming теряла `use:` подписки, а выделенный сервер устройства
        // оставался привязан к старому IP. Пересборка обязана быть полной.
        let yaml = "port: 7890\nproxy-providers:\n  myprov:\n    type: http\n    url: \"https://example.invalid/sub\"\n    path: ./providers/myprov.yaml\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies:\n      - Fastest\n  - name: Fastest\n    type: url-test\n    use:\n      - myprov\nrules:\n  - GEOIP,RU,DIRECT\n  - MATCH,PROXY\n";
        let mut cfg = crate::config::AppConfig::default();
        cfg.gaming.enabled = true;
        cfg.gaming.mode = crate::config::GamingMode::Compatibility;
        cfg.gaming.devices.push(crate::config::GamingDevice {
            mac: "00:11:22:33:44:55".into(),
            ip: "192.168.2.200".into(),
            ipv6: vec![],
            name: "Console".into(),
            enabled: true,
            server: Some("Fastest".into()),
        });

        let out = rebuild_routing_after_dhcp_change(yaml, &cfg).expect("rebuild must succeed");

        let begin = out.find(routing::GAMING_GROUP_BEGIN).expect("gaming group block");
        let end = out.find(routing::GAMING_GROUP_END).expect("gaming group end");
        let group_block = &out[begin..end];
        assert!(group_block.contains("use:"), "🎮 Gaming обязана сохранить серверы подписок: {group_block}");
        assert!(group_block.contains("- myprov"), "🎮 Gaming обязана ссылаться на провайдера myprov: {group_block}");
        assert!(out.contains("192.168.2.200"), "новый DHCP-адрес устройства должен попасть в правила");
    }

    #[test]
    fn test_cascade_failure_protection_adguard_and_mihomo() {
        // Проверка защиты от каскадного сбоя:
        // Если Mihomo упал (mihomo_down = true), AdGuard Home iptables НЕ должны восстанавливаться,
        // даже если сам AdGuard listener отвечает OK.
        assert!(
            !can_restore_adguard_iptables(true, true),
            "При падении Mihomo правила AdGuard НЕ должны восстанавливаться!"
        );
        assert!(
            !can_restore_adguard_iptables(true, false),
            "При падении обоих сервисов восстановление AdGuard запрещено"
        );

        // Только когда Mihomo поднялся (mihomo_down = false) и AdGuard здоров -> разрешено восстановление
        assert!(
            can_restore_adguard_iptables(false, true),
            "При здоровом Mihomo и работающем AdGuard восстановление разрешено"
        );
        assert!(
            !can_restore_adguard_iptables(false, false),
            "Если AdGuard мертв, восстанавливать нельзя"
        );
    }

    #[test]
    fn regression_bug_116_watchdog_respects_user_adguard_choice() {
        // Баг 116: сторож включал adguard.enabled и adblock_enabled на каждом тике, если AGH работает
        // с защитой, — выключить интеграцию в панели, оставив AGH, было невозможно.
        assert!(
            should_auto_integrate_adguard(true, false, false),
            "Zero-Touch: впервые найденный работающий AGH подхватывается автоматически"
        );
        assert!(
            !should_auto_integrate_adguard(true, false, true),
            "пользователь выключил интеграцию (или автоподхват уже был) — сторож не включает её снова"
        );
        assert!(!should_auto_integrate_adguard(true, true, false), "уже включено — делать нечего");
        assert!(!should_auto_integrate_adguard(false, false, false), "AGH не работает с защитой — не трогаем");
        let cfg = crate::config::AdGuardConfig::default();
        assert!(!cfg.integration_choice_locked, "по умолчанию выбор пользователя не зафиксирован");
    }

    #[test]
    fn regression_bug_10_smart_watch_ips_cover_every_enabled_device() {
        let dev = |ip: &str, enabled: bool| config::GamingDevice { mac: format!("m{ip}"), ip: ip.into(), enabled, ..Default::default() };
        let mut g = config::GamingConfig {
            devices: vec![dev("192.168.1.50", true), dev("192.168.1.60", true), dev("192.168.1.70", false), dev("", true)],
            ..Default::default()
        };
        assert_eq!(smart_gaming_watch_ips(&g), vec!["192.168.1.50", "192.168.1.60"], "все включённые с IP");
        // Баг 17: Единственное выключенное игровое устройство НЕ считается активным
        g.devices = vec![dev("192.168.1.70", false)];
        assert!(smart_gaming_watch_ips(&g).is_empty(), "единственное выключенное устройство не активно (баг 17)");
        g.devices = vec![dev("192.168.1.70", false), dev("192.168.1.80", false)];
        assert!(smart_gaming_watch_ips(&g).is_empty(), "не выбрано ни одно из нескольких — не включаем");
    }

    #[test]
    fn regression_bug_11a_non_game_udp_ports_are_not_games() {
        // Баг 11a: WireGuard, OpenVPN, IPsec NAT-T, Zoom, BitTorrent считались игрой.
        let domains: Vec<String> = Vec::new();
        for port in ["51820", "1194", "4500", "500", "8801", "8810", "6881", "6889"] {
            assert!(!is_gaming_connection_match("", "1.2.3.4", port, "udp", "", &domains), "UDP {port} — не игра");
        }
        assert!(is_gaming_connection_match("", "155.133.248.34", "27015", "udp", "", &domains), "игровой сервер Valve");
    }

    #[test]
    fn regression_bug_11a_p2p_sources_detected() {
        let conn = |src: &str, dst: &str, port: u64| serde_json::json!({ "metadata": {
            "sourceIP": src, "destinationIP": dst, "destinationPort": port, "network": "udp" } });
        let mut conns: Vec<serde_json::Value> = (0..20).map(|i| conn("192.168.1.50", &format!("5.6.7.{i}"), 40000 + i)).collect();
        conns.push(conn("192.168.1.60", "155.133.248.34", 27015));
        conns.push(conn("192.168.1.60", "155.133.248.35", 27016));
        let p2p = p2p_udp_sources(&conns);
        assert!(p2p.contains("192.168.1.50"), "20 разных пиров — P2P");
        assert!(!p2p.contains("192.168.1.60"), "два игровых сервера — игра");
    }

    #[test]
    fn regression_bug_7_smart_flags_preserve_mode() {
        for mode in [
            config::GamingMode::KnownServices,
            config::GamingMode::SmartSplit,
            config::GamingMode::BypassRu,
            config::GamingMode::Compatibility,
        ] {
            let mut c = config::AppConfig::default();
            c.gaming.mode = mode.clone();
            apply_smart_gaming_flags(&mut c, true);
            assert!(c.gaming.enabled);
            assert_eq!(c.gaming.mode, mode, "режим пользователя сохранён");
            apply_smart_gaming_flags(&mut c, false);
            assert!(!c.gaming.enabled);
            assert_eq!(c.gaming.mode, mode);
        }
    }

    #[tokio::test]
    async fn regression_bug_9_smart_gaming_failed_reload_changes_nothing() {
        // Баг 9: при отказе ядра умный режим всё равно сохранял config.json — UI показывал игровой режим,
        // а правил в ядре не было.
        let root = std::env::temp_dir().join(format!("xkeen-bug9-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&root).unwrap();
        let yaml_path = root.join("config.yaml");
        let json_path = root.join("config.json");
        let mut cfg = crate::config::AppConfig::default();
        cfg.mihomo.config_path = yaml_path.display().to_string();
        cfg.mihomo.port = 1; // ядра нет: reload гарантированно не удастся
        cfg.gaming.smart_mode = true;
        cfg.gaming.enabled = false;
        let base = "mode: rule\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - MATCH,PROXY\n";
        std::fs::write(&yaml_path, base).unwrap();
        crate::config::save(&json_path, &cfg).await.unwrap();
        let json_before = std::fs::read_to_string(&json_path).unwrap();
        let config_arc = std::sync::Arc::new(tokio::sync::RwLock::new(std::sync::Arc::new(cfg)));
        let ag = std::sync::Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
        let state = AppState {
            config: config_arc,
            config_path: std::sync::Arc::new(json_path.clone()),
            http: reqwest::Client::new(),
            failover_log: std::sync::Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            config_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            antigravity: ag,
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };

        assert!(apply_smart_gaming_toggle(&state, true).await.is_err(), "отказ ядра — ошибка, а не тихий успех");
        assert_eq!(std::fs::read_to_string(&json_path).unwrap(), json_before, "config.json не изменён");
        assert_eq!(std::fs::read_to_string(&yaml_path).unwrap(), base, "config.yaml откатан");
        assert!(!state.config.read().await.gaming.enabled, "в памяти игровой режим не включён");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn regression_bug_28_zapret_give_up_rebuilds_mihomo_rules() {
        // Баг 28: после 5 неудачных стартов сторож ставил zapret.enabled=false, но не пересобирал
        // правила Mihomo — YouTube/Discord оставались в DIRECT уже без DPI-обхода.
        let root = std::env::temp_dir().join(format!("xkeen-bug28-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&root).unwrap();
        let yaml_path = root.join("config.yaml");
        let json_path = root.join("config.json");
        let mut cfg = crate::config::AppConfig::default();
        cfg.mihomo.config_path = yaml_path.display().to_string();
        cfg.mihomo.port = 1; // ядра нет: reload гарантированно не удастся
        cfg.zapret.enabled = true;
        cfg.zapret.hybrid_youtube = true;
        let base = "mode: rule\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - MATCH,PROXY\n";
        let (with_zapret, _) = crate::routing::apply_routing(base, &cfg).unwrap();
        assert!(with_zapret.contains(crate::routing::ZAPRET_HYBRID_BEGIN), "предпосылка: блок Zapret есть");
        std::fs::write(&yaml_path, &with_zapret).unwrap();
        crate::config::save(&json_path, &cfg).await.unwrap();
        let config_arc = std::sync::Arc::new(tokio::sync::RwLock::new(std::sync::Arc::new(cfg)));
        let ag = std::sync::Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
        let state = AppState {
            config: config_arc,
            config_path: std::sync::Arc::new(json_path.clone()),
            http: reqwest::Client::new(),
            failover_log: std::sync::Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            config_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            antigravity: ag,
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };

        disable_zapret_after_failed_starts(&state).await.unwrap();

        let yaml_after = std::fs::read_to_string(&yaml_path).unwrap();
        assert!(
            !yaml_after.contains(crate::routing::ZAPRET_HYBRID_BEGIN),
            "правила Zapret-hybrid должны быть убраны из config.yaml:\n{yaml_after}"
        );
        let json_after: crate::config::AppConfig =
            serde_json::from_str(&std::fs::read_to_string(&json_path).unwrap()).unwrap();
        assert!(!json_after.zapret.enabled);
        assert!(!state.config.read().await.zapret.enabled);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn regression_bug_57_zapret_toggle_rebuilds_rules_both_ways() {
        // Баг 57: вкл/выкл Zapret из бота меняло только config.json — правила Mihomo не пересобирались.
        let root = std::env::temp_dir().join(format!("xkeen-bug57-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&root).unwrap();
        let yaml_path = root.join("config.yaml");
        let json_path = root.join("config.json");
        let mut cfg = crate::config::AppConfig::default();
        cfg.mihomo.config_path = yaml_path.display().to_string();
        cfg.mihomo.port = 1;
        cfg.zapret.enabled = false;
        cfg.zapret.hybrid_youtube = true;
        let base = "mode: rule\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - MATCH,PROXY\n";
        std::fs::write(&yaml_path, base).unwrap();
        crate::config::save(&json_path, &cfg).await.unwrap();
        let config_arc = std::sync::Arc::new(tokio::sync::RwLock::new(std::sync::Arc::new(cfg)));
        let ag = std::sync::Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
        let state = AppState {
            config: config_arc,
            config_path: std::sync::Arc::new(json_path.clone()),
            http: reqwest::Client::new(),
            failover_log: std::sync::Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            config_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            antigravity: ag,
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };

        crate::shared_utils::persist_zapret_enabled_with_routing(&state, true).await.unwrap();
        let on = std::fs::read_to_string(&yaml_path).unwrap();
        assert!(on.contains(crate::routing::ZAPRET_HYBRID_BEGIN), "включение добавляет правила Zapret:\n{on}");
        assert!(state.config.read().await.zapret.enabled);

        crate::shared_utils::persist_zapret_enabled_with_routing(&state, false).await.unwrap();
        let off = std::fs::read_to_string(&yaml_path).unwrap();
        assert!(!off.contains(crate::routing::ZAPRET_HYBRID_BEGIN), "выключение убирает правила Zapret");
        let j: crate::config::AppConfig = serde_json::from_str(&std::fs::read_to_string(&json_path).unwrap()).unwrap();
        assert!(!j.zapret.enabled);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn regression_bug_59c_service_stopped_flag_survives_panel_restart() {
        // Баг 59: состояние «службы остановлены/паника» жило только в памяти и терялось при рестарте панели.
        let path = std::env::temp_dir().join(format!("xkeen-stopped-{}.flag", crate::auth::random_hex(8)));
        assert!(!load_service_stopped_flag(&path));
        persist_service_stopped_flag(&path, true);
        assert!(load_service_stopped_flag(&path), "флаг читается после «перезапуска»");
        persist_service_stopped_flag(&path, false);
        assert!(!load_service_stopped_flag(&path));
        assert!(!path.exists());
    }

    #[test]
    fn regression_bug_36_zapret_watchdog_fixes() {
        // Баг 36:
        // 1. При выключенном Zapret любое чужое правило на 1053 запускало stop-fw каждые 12 секунд.
        // 2. Сторож держал config_lock на всё время выполнения команд S51zapret.
        let wd_src = include_str!("watchdog.rs");
        let start = wd_src.find("pub fn spawn_zapret_monitor(").expect("spawn_zapret_monitor exists");
        let end = wd_src[start + 100..]
            .find("\npub fn ")
            .map(|i| start + 100 + i)
            .unwrap_or((start + 5000).min(wd_src.len()));
        let b = &wd_src[start..end];

        // Проверка 1: при проверке iptables_left не должно быть слепого grep 'to-ports 1053' без привязки к xkeen-route-zapret
        assert!(
            !b.contains("grep -q 'to-ports 1053'"),
            "Watchdog must not blindly match any foreign 1053 rule without xkeen-route-zapret comment"
        );

        // Проверка 2: config_lock не должен удерживаться во время вызова start-fw / S51zapret
        assert!(
            !b.contains("let Ok(_cfg_guard) = state.config_lock.try_lock()"),
            "Watchdog must not hold config_lock across long shell command execution"
        );

        // Проверка 3: watchdog обязан проверять только свой PID nfqws через find_our_zapret_pid (баг 36)
        assert!(
            !b.contains("pidof nfqws"),
            "Watchdog must not treat any arbitrary pidof nfqws process as ours"
        );
        assert!(
            b.contains("find_our_zapret_pid"),
            "Watchdog must use find_our_zapret_pid to verify our nfqws instance"
        );
    }
    #[test]
    fn regression_bug_118_ip_keyed_settings_follow_device_after_dhcp_change() {
        // по IP; DHCP-слежение было только для гейминга в Compatibility — после смены IP правила доставались
        // тому, кто получил старый адрес.
        let mut prev = std::collections::HashMap::new();
        prev.insert("aa:aa:aa:aa:aa:01".to_string(), "192.168.1.10".to_string());
        prev.insert("aa:aa:aa:aa:aa:02".to_string(), "192.168.1.20".to_string());
        let now = vec![
            ("AA:AA:AA:AA:AA:01".to_string(), "192.168.1.30".to_string()),
            ("aa:aa:aa:aa:aa:02".to_string(), "192.168.1.20".to_string()),
            ("aa:aa:aa:aa:aa:03".to_string(), "192.168.1.10".to_string()),
        ];
        let changes = detect_dhcp_ip_changes(&prev, &now);
        assert_eq!(changes, vec![("192.168.1.10".to_string(), "192.168.1.30".to_string())]);

        let mut cfg = crate::config::AppConfig::default();
        cfg.device_routing.insert("192.168.1.10".to_string(), crate::config::DeviceRouting::default());
        cfg.device_domain_rules.insert("192.168.1.10".to_string(), vec![]);
        cfg.zapret.excluded_devices = vec!["192.168.1.10".to_string(), "aa:aa:aa:aa:aa:09".to_string()];
        cfg.whitelist.excluded_devices = vec!["192.168.1.10".to_string()];
        cfg.schedules.push(crate::config::DeviceSchedule { id: "s1".into(), ip: "192.168.1.10".into(), ..Default::default() });
        cfg.whitelist.devices.push(crate::config::WhitelistDevice {
            mac: "".into(), ip: "192.168.1.10".into(), enabled: true, name: None, server: None,
        });

        assert!(migrate_ip_keyed_config(&mut cfg, &changes));
        assert!(cfg.device_routing.contains_key("192.168.1.30") && !cfg.device_routing.contains_key("192.168.1.10"));
        assert!(cfg.device_domain_rules.contains_key("192.168.1.30"));
        assert_eq!(cfg.zapret.excluded_devices, vec!["192.168.1.30".to_string(), "aa:aa:aa:aa:aa:09".to_string()]);
        assert_eq!(cfg.whitelist.excluded_devices, vec!["192.168.1.30".to_string()]);
        assert_eq!(cfg.schedules[0].ip, "192.168.1.30");
        assert_eq!(cfg.whitelist.devices[0].ip, "192.168.1.30");
        assert!(!migrate_ip_keyed_config(&mut cfg, &[]), "нет изменений — нет записи");
    }

    #[test]
    fn regression_bug_118b_ip_swap_and_restart_baseline() {
        // Подпункт 118.1: обмен IP двух устройств (A->B, B->A)
        let mut cfg = crate::config::AppConfig::default();
        let dev_a = crate::config::DeviceRouting {
            servers: vec!["NodeA".to_string()],
            ..Default::default()
        };
        let dev_b = crate::config::DeviceRouting {
            servers: vec!["NodeB".to_string()],
            ..Default::default()
        };
        cfg.device_routing.insert("192.168.1.10".into(), dev_a);
        cfg.device_routing.insert("192.168.1.20".into(), dev_b);

        let swap = vec![
            ("192.168.1.10".to_string(), "192.168.1.20".to_string()),
            ("192.168.1.20".to_string(), "192.168.1.10".to_string()),
        ];
        assert!(migrate_ip_keyed_config(&mut cfg, &swap));
        assert_eq!(cfg.device_routing.get("192.168.1.20").unwrap().servers, vec!["NodeA".to_string()]);
        assert_eq!(cfg.device_routing.get("192.168.1.10").unwrap().servers, vec!["NodeB".to_string()]);

        // Подпункт 118.2: коллизия - запись уже есть по новому IP
        let mut cfg2 = crate::config::AppConfig::default();
        let dev_x = crate::config::DeviceRouting {
            servers: vec!["NodeX".into(), "BackupX".into()],
            ..Default::default()
        };
        let dev_y = crate::config::DeviceRouting {
            servers: vec!["NodeY".into()],
            ..Default::default()
        };
        cfg2.device_routing.insert("192.168.1.50".into(), dev_x);
        cfg2.device_routing.insert("192.168.1.60".into(), dev_y);
        cfg2.device_domain_rules.insert("192.168.1.50".into(), vec![
            crate::config::DeviceDomainRule { domain: "example.com".into(), target: "PROXY".into() }
        ]);
        cfg2.device_domain_rules.insert("192.168.1.60".into(), vec![
            crate::config::DeviceDomainRule { domain: "test.com".into(), target: "DIRECT".into() }
        ]);
        let change_collision = vec![("192.168.1.50".to_string(), "192.168.1.60".to_string())];
        assert!(migrate_ip_keyed_config(&mut cfg2, &change_collision));
        assert!(!cfg2.device_routing.contains_key("192.168.1.50"));
        let merged_routing = cfg2.device_routing.get("192.168.1.60").unwrap();
        // Серверы должны объединиться без потерь
        assert!(merged_routing.servers.contains(&"NodeX".to_string()));
        assert!(merged_routing.servers.contains(&"NodeY".to_string()));
        let merged_rules = cfg2.device_domain_rules.get("192.168.1.60").unwrap();
        assert_eq!(merged_rules.len(), 2);

        // Подпункт 118.3: сохранение и чтение last_ip_by_mac
        let tmp_dir = std::env::temp_dir().join(format!("xkeen-test-dhcp-{}", crate::auth::random_hex(6)));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let storage_path = tmp_dir.join("dhcp_mac_ip.json");
        let mut map = std::collections::HashMap::new();
        map.insert("00:11:22:33:44:55".to_string(), "192.168.1.100".to_string());
        save_last_ip_by_mac(&storage_path, &map).unwrap();
        let loaded = load_last_ip_by_mac(&storage_path);
        assert_eq!(loaded.get("00:11:22:33:44:55").unwrap(), "192.168.1.100");
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}

#[cfg(test)]
mod structural_regression_tests {
    /// Тело функции в исходнике (до следующей функции верхнего уровня), без тестовых модулей.
    fn body(src: &'static str, sig: &str) -> &'static str {
        let cut = src
            .find("#[cfg(test)]\nmod ")
            .or_else(|| src.find("#[cfg(test)]\r\nmod "))
            .unwrap_or(src.len());
        let prod = &src[..cut];
        let start = prod.find(sig).unwrap_or_else(|| panic!("нет {sig}"));
        let rest = &prod[start..];
        let end = rest[1..]
            .find("\npub fn ")
            .into_iter()
            .chain(rest[1..].find("\npub async fn "))
            .chain(rest[1..].find("\nfn "))
            .chain(rest[1..].find("\nasync fn "))
            .min()
            .map(|e| e + 1)
            .unwrap_or(rest.len());
        &rest[..end]
    }

    #[test]
    fn regression_bug_5_smart_gaming_checks_active_bs_not_only_flag() {
        // Баг 5: умный режим проверял только gaming_suspended — при вручную выбранном БС включал игровой.
        let b = body(include_str!("watchdog.rs"), "pub async fn apply_smart_gaming_toggle(");
        assert!(b.contains("gaming_enable_blocked_by_bs("), "проверка фактического активного узла");
    }

    #[test]
    fn regression_bug_7_smart_gaming_keeps_user_mode() {
        // Баг 7: умный режим при первом игровом соединении менял выбранный пользователем режим
        // (KnownServices, SmartSplit) на Compatibility.
        let src = include_str!("watchdog.rs");
        let toggle = body(src, "pub async fn apply_smart_gaming_toggle(");
        assert!(!toggle.contains("c.gaming.mode = config::GamingMode::Compatibility"), "режим пользователя не подменяется");
        let mon = body(src, "pub fn spawn_smart_gaming_monitor(");
        assert!(!mon.contains("cfg.gaming.mode != config::GamingMode::Compatibility"), "включённый режим любого типа не «перевключается»");
    }

    #[test]
    fn regression_bug_8_smart_gaming_does_not_drop_whole_lan() {
        // Баг 8: умный режим вызывал switch_group (close_all) — рвались звонки и загрузки всей сети.
        let b = body(include_str!("watchdog.rs"), "pub async fn apply_smart_gaming_toggle(");
        assert!(!b.contains("mihomo::switch_group("), "без полного сброса соединений LAN");
    }

    #[test]
    fn regression_bug_10_smart_gaming_watches_all_enabled_devices() {
        // Баг 10: умный режим брал только первое включённое устройство (`find`) — игра на втором
        // не продлевала активность, и по таймауту игровой режим выключался у всех.
        let b = body(include_str!("watchdog.rs"), "pub fn spawn_smart_gaming_monitor(");
        assert!(!b.contains(".find(|d| if has_explicit_enabled"), "не только первое устройство");
        assert!(b.contains("smart_gaming_watch_ips("), "список всех отслеживаемых устройств");
    }

    #[test]
    fn regression_bug_11a_torrent_like_udp_does_not_keep_gaming_alive() {
        // Баг 11a: любой UDP на порт ≥1024 считался игрой — торрент (десятки пиров) не давал наступить таймауту.
        let b = body(include_str!("watchdog.rs"), "pub fn spawn_smart_gaming_monitor(");
        assert!(b.contains("p2p_udp_sources("), "источники P2P-трафика исключаются из UDP-эвристики");
    }

    #[test]
    fn regression_bug_11c_detection_reads_rule_payload_not_rule_type() {
        // Баг 11c: в поле `rule` Mihomo — тип правила (DomainSuffix, GeoSite, Match); проверка
        // `contains("category-games")` по нему никогда не срабатывала. Категория — в `rulePayload`.
        let b = body(include_str!("watchdog.rs"), "pub fn spawn_smart_gaming_monitor(");
        assert!(b.contains("c.get(\"rulePayload\")"), "категория правила берётся из rulePayload");
        assert!(!b.contains("c.get(\"rule\")"), "тип правила не используется как категория");
    }

    #[test]
    fn regression_bug_9_smart_gaming_writes_via_configtx() {
        // Баг 9: умный режим писал config.yaml напрямую, игнорировал ошибку reload и сохранял config.json
        // в любом случае — конфиг расходился с ядром.
        let b = body(include_str!("watchdog.rs"), "pub fn spawn_smart_gaming_monitor(");
        assert!(!b.contains("atomic_write_file"), "без прямой записи config.yaml");
        assert!(!b.contains("config::save("), "без прямой записи config.json");
        assert!(b.contains("apply_smart_gaming_toggle("), "переключение через общую транзакцию");
    }

    #[test]
    fn regression_bug_95_zapret_watchdog_writes_via_configtx() {
        // Баг 95: авто-отключение Zapret писало config.json без config_lock (мимо ConfigTx).
        let b = body(include_str!("watchdog.rs"), "pub fn spawn_zapret_monitor(");
        assert!(b.contains("disable_zapret_after_failed_starts"), "выключение — через общую транзакцию");
        assert!(!b.contains("config::save("), "без прямой записи config.json");
    }

    #[test]
    fn regression_bug_96_dhcp_watchdog_writes_via_configtx() {
        // Баг 96: DHCP-сторож писал config.yaml мимо ConfigTx (без валидации и отката).
        let b = body(include_str!("watchdog.rs"), "pub fn spawn_dhcp_device_monitor(");
        assert!(b.contains("ConfigTx::begin"), "запись через ConfigTx");
        assert!(!b.contains("atomic_write_file"), "без прямой записи config.yaml");
        assert!(!b.contains("config::save("), "без прямой записи config.json");
    }

    #[test]
    fn regression_bug_83_no_commit_per_provider_in_background_sync() {
        // Баг 83: миграция провайдеров делала N коммитов и N reload Mihomo подряд.
        let b = body(include_str!("api/servers/subscriptions.rs"), "pub async fn sync_all_mobile_providers(");
        assert!(!b.contains("ConfigTx::begin"), "фоновая синхронизация не открывает транзакцию на каждый провайдер");
        assert!(!b.contains("commit_and_reload"), "и не перезагружает Mihomo в цикле");
    }

    #[test]
    fn regression_bug_85_speedtest_restores_only_its_group() {
        // Баг 85: speedtest восстанавливал ВСЕ selector-группы из снимка, откатывая чужие изменения за время теста.
        let b = body(include_str!("speedtest.rs"), "pub async fn run_speedtest(");
        assert!(!b.contains("take_groups_snapshot("), "без снимка всех групп");
        assert!(b.contains("isolated_speedtest_snapshot("), "снимок только изолированной группы");
    }

    #[test]
    fn regression_bug_86_speedtest_measures_selected_node() {
        // Баг 86: замер шёл через mixed-port по правилам (мог уйти в DIRECT/Flow), группы PROXY/GLOBAL/Proxy/auto захардкожены.
        let b = body(include_str!("speedtest.rs"), "pub async fn run_speedtest(");
        assert!(!b.contains("mihomo_proxy_url()"), "не через общий mixed-port");
        assert!(b.contains("CANARY_PROBE_PORT"), "через слушатель изолированной группы выбранного узла");
        assert!(!b.contains("\"auto\""), "без захардкоженного списка групп");
    }

    #[test]
    fn regression_bug_1b_adguard_down_flag_without_redirect() {
        use super::decide_adguard_down;
        // 1.1: флаг ADGUARD_DOWN должен вычисляться через чистую функцию decide_adguard_down(enabled, process_running, listener_ok)
        assert!(!decide_adguard_down(false, false, false), "выключенный AdGuard не выставляет флаг ADGUARD_DOWN");
        assert!(!decide_adguard_down(false, true, true));
        assert!(decide_adguard_down(true, false, false), "включённый при мёртвом процессе и без редиректа -> down");
        assert!(decide_adguard_down(true, true, false), "включённый при живом процессе, но мёртвом DNS-листенере -> down");
        assert!(!decide_adguard_down(true, true, true), "включённый и здоровый -> alive");

        // 1.3: resolve_active_dns_port_with_health при падении AdGuard берёт порт из dns.listen Mihomo, а не литерал 1053
        let dir = std::env::temp_dir().join(format!("xkeen-bug1b-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&dir).unwrap();
        let yaml_path = dir.join("config.yaml");
        std::fs::write(&yaml_path, "mixed-port: 7890\ndns:\n  enable: true\n  listen: 0.0.0.0:7853\nrules:\n  - MATCH,DIRECT\n").unwrap();

        let mut cfg = crate::config::AppConfig::default();
        cfg.mihomo.config_path = yaml_path.display().to_string();
        cfg.adguard.enabled = true;
        cfg.adguard.dns_port = 5353;

        let resolved = crate::shared_utils::resolve_active_dns_port_with_health(&cfg, false);
        let restore_resolved = crate::adguard::resolve_adguard_restore_port(None, &cfg.mihomo.config_path);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(resolved, 7853, "При падении AdGuard порт возврата должен браться из dns.listen Mihomo (7853), не 1053");
        assert_eq!(restore_resolved, 7853, "resolve_adguard_restore_port(None, ...) обязан читать порт из dns.listen Mihomo (7853), не 1053");
        assert_eq!(crate::adguard::resolve_adguard_restore_port(Some(8853), "/nonexistent"), 8853);

        // 1.3 (проверка remove_adguard_iptables / порт возврата в adguard.rs без хардкода 1053):
        let agh_src = concat!(
            include_str!("adguard/mod.rs"), "\n",
            include_str!("adguard/yaml.rs"), "\n",
            include_str!("adguard/iptables.rs"), "\n",
            include_str!("adguard/service.rs"),
        );
        let agh_prod = &agh_src[..agh_src.find("#[cfg(test)]").unwrap_or(agh_src.len())];
        assert!(
            !agh_prod.contains("build_sync_tunnel_dns_ports_script(&format!(\"{port_str}|5353|5354\"), 1053)"),
            "remove_adguard_iptables не должен хардкодить 1053 для возврата туннелей"
        );
    }

    #[test]
    fn regression_bug_11d_store_and_vpn_do_not_trigger_gaming() {
        use super::is_gaming_connection_match;
        let domains = vec![
            "steampowered.com".to_string(),
            "steamcommunity.com".to_string(),
            "steamstatic.com".to_string(),
            "discord.com".to_string(),
            "riotgames.com".to_string(),
        ];

        // 11.1: магазин Steam, сообщество, CDN Steam и фоновые домены Discord не должны триггерить игровой режим
        assert!(!is_gaming_connection_match("store.steampowered.com", "23.1.2.3", "443", "tcp", "DOMAIN-SUFFIX,steampowered.com,Gaming", &domains));
        assert!(!is_gaming_connection_match("steamcommunity.com", "23.1.2.4", "443", "tcp", "DOMAIN-SUFFIX,steamcommunity.com,Gaming", &domains));
        assert!(!is_gaming_connection_match("cdn.akamai.steamstatic.com", "23.1.2.5", "443", "tcp", "DOMAIN-SUFFIX,steamstatic.com,Gaming", &domains));
        assert!(!is_gaming_connection_match("gateway.discord.gg", "162.159.130.1", "443", "tcp", "MATCH,PROXY", &domains));
        assert!(!is_gaming_connection_match("discord.com", "162.159.135.232", "443", "tcp", "DOMAIN-SUFFIX,discord.com,Gaming", &domains));

        // 11.2: VPN / WireGuard / Tailscale / Zoom / STUN UDP-порты не должны триггерить эвристику
        assert!(!is_gaming_connection_match("", "1.2.3.4", "51820", "udp", "MATCH,DIRECT", &domains), "WireGuard 51820");
        assert!(!is_gaming_connection_match("", "1.2.3.4", "41641", "udp", "MATCH,DIRECT", &domains), "Tailscale 41641");
        assert!(!is_gaming_connection_match("", "1.2.3.4", "8801", "udp", "MATCH,DIRECT", &domains), "Zoom 8801");
        assert!(!is_gaming_connection_match("", "1.2.3.4", "3478", "udp", "MATCH,DIRECT", &domains), "STUN 3478");
        assert!(!is_gaming_connection_match("", "1.2.3.4", "19302", "udp", "MATCH,DIRECT", &domains), "WebRTC STUN 19302");

        // Реальный игровой трафик (высокий UDP-порт или игровой домен/правило) -> true
        assert!(is_gaming_connection_match("", "198.51.100.10", "27015", "udp", "MATCH,PROXY", &domains), "Valve SRCDS UDP 27015");
        assert!(is_gaming_connection_match("prod.riotgames.com", "104.18.1.1", "443", "tcp", "MATCH,PROXY", &domains), "Riot game domain");
    }

    #[test]
    fn regression_bug_53b_flow_auto_select_background_decision() {
        use super::{flow_auto_select_tick_allowed, should_switch_flow_server, FlowAutoSelectFlags};

        // 53.2: тик запрещён при выключенном флаге, остановленной службе, speedtest или check_in_progress
        assert!(flow_auto_select_tick_allowed(FlowAutoSelectFlags {
            enabled: true,
            service_stopped: false,
            speedtest_busy: false,
            check_in_progress: false,
        }));
        assert!(!flow_auto_select_tick_allowed(FlowAutoSelectFlags {
            enabled: false,
            service_stopped: false,
            speedtest_busy: false,
            check_in_progress: false,
        }));
        assert!(!flow_auto_select_tick_allowed(FlowAutoSelectFlags {
            enabled: true,
            service_stopped: true,
            speedtest_busy: false,
            check_in_progress: false,
        }));
        assert!(!flow_auto_select_tick_allowed(FlowAutoSelectFlags {
            enabled: true,
            service_stopped: false,
            speedtest_busy: true,
            check_in_progress: false,
        }));
        assert!(!flow_auto_select_tick_allowed(FlowAutoSelectFlags {
            enabled: true,
            service_stopped: false,
            speedtest_busy: false,
            check_in_progress: true,
        }));

        // 53.2: гистерезис переключения Flow-сервера
        let cands = vec![
            ("DE-1".to_string(), 80_i64),
            ("NL-1".to_string(), 65_i64),
        ];
        // Разница 15 мс < порога 40 мс -> не переключаем
        assert_eq!(should_switch_flow_server(Some("DE-1"), &cands, 40), None);
        // Разница 45 мс >= порога 40 мс -> переключаем на лучший
        let cands_faster = vec![
            ("DE-1".to_string(), 110_i64),
            ("NL-1".to_string(), 65_i64),
        ];
        assert_eq!(
            should_switch_flow_server(Some("DE-1"), &cands_faster, 40),
            Some("NL-1".to_string())
        );
        // Текущий не задан или не отвечает -> выбираем лучший
        assert_eq!(
            should_switch_flow_server(None, &cands, 40),
            Some("NL-1".to_string())
        );
    }

    #[test]
    fn regression_bug_a12_service_stopped_flag_survives_restart_dir() {
        use super::{load_service_stopped_flag, persist_service_stopped_flag, service_stopped_flag_path};
        let dir = std::env::temp_dir().join(format!("xkeen-bug-a12-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let cfg_path = dir.join("config.json");
        let flag = service_stopped_flag_path(&cfg_path);
        assert_eq!(flag.parent().unwrap(), dir);
        assert!(!flag.starts_with(std::env::temp_dir().join("xkeen-route-service-stopped.flag")));

        persist_service_stopped_flag(&flag, true);
        assert!(load_service_stopped_flag(&flag));

        persist_service_stopped_flag(&flag, false);
        assert!(!load_service_stopped_flag(&flag));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn regression_smart_gaming_watch_ips_and_p2p_udp_sources() {
        use super::{p2p_udp_sources, smart_gaming_watch_ips, P2P_UDP_PEER_THRESHOLD};

        let gaming = crate::config::GamingConfig {
            devices: vec![
            crate::config::GamingDevice {
                mac: "AA:BB:CC:DD:EE:01".into(),
                ip: " 192.168.1.50 ".into(),
                name: "PS5".into(),
                server: None,
                enabled: true,
                ..Default::default()
            },
            crate::config::GamingDevice {
                mac: "AA:BB:CC:DD:EE:02".into(),
                ip: "192.168.1.51".into(),
                name: "Disabled".into(),
                server: None,
                enabled: false,
                ..Default::default()
            },
            crate::config::GamingDevice {
                mac: "AA:BB:CC:DD:EE:03".into(),
                ip: "   ".into(),
                name: "NoIP".into(),
                server: None,
                enabled: true,
                ..Default::default()
            },
            ],
            ..Default::default()
        };
        assert_eq!(smart_gaming_watch_ips(&gaming), vec!["192.168.1.50".to_string()]);

        let mut conns = Vec::new();
        // Источник с P2P_UDP_PEER_THRESHOLD + 1 разными пирами на игровых UDP-портах -> P2P
        for i in 1..=(P2P_UDP_PEER_THRESHOLD + 1) {
            conns.push(serde_json::json!({
                "metadata": {
                    "sourceIP": "192.168.1.99",
                    "destinationIP": format!("198.51.100.{i}"),
                    "destinationPort": "27015",
                    "network": "udp"
                }
            }));
        }
        // Обычный игрок с 2 серверами -> НЕ P2P
        for i in 1..=2 {
            conns.push(serde_json::json!({
                "metadata": {
                    "sourceIP": "192.168.1.50",
                    "destinationIP": format!("203.0.113.{i}"),
                    "destinationPort": "27015",
                    "network": "udp"
                }
            }));
        }
        let p2p = p2p_udp_sources(&conns);
        assert!(p2p.contains("192.168.1.99"));
        assert!(!p2p.contains("192.168.1.50"));
    }

    #[tokio::test]
    async fn regression_apply_smart_gaming_toggle_commits_and_rolls_back() {
        let dir = std::env::temp_dir().join(format!(
            "xkeen-reg-wd-gaming-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let json_path = dir.join("config.json");
        let yaml_path = dir.join("config.yaml");
        let orig_yaml = "mode: rule\nproxies:\n  - name: Fastest\n    type: direct\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [Fastest, DIRECT]\nrules:\n  - MATCH,PROXY\n";
        std::fs::write(&yaml_path, orig_yaml).unwrap();

        // 1. При недоступном Mihomo apply_smart_gaming_toggle(false) должен откатить изменения
        let mut cfg = crate::config::AppConfig::default();
        cfg.mihomo.config_path = yaml_path.display().to_string();
        cfg.mihomo.port = 1;
        cfg.gaming.enabled = true;
        crate::config::save(&json_path, &cfg).await.unwrap();

        let config_arc = std::sync::Arc::new(tokio::sync::RwLock::new(std::sync::Arc::new(cfg)));
        let ag = std::sync::Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
        let state = crate::AppState {
            config: config_arc,
            config_path: std::sync::Arc::new(json_path.clone()),
            http: reqwest::Client::new(),
            failover_log: std::sync::Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            config_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            antigravity: ag,
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };

        assert!(super::apply_smart_gaming_toggle(&state, false).await.is_err());
        assert!(state.config.read().await.gaming.enabled);
        assert_eq!(std::fs::read_to_string(&yaml_path).unwrap(), orig_yaml);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn regression_idle_adguard_process_is_stopped_when_disabled() {
        // Выключен + защита выключена → выгружать
        assert!(super::should_stop_idle_adguard(false, false, true, false));
        // Выключен + выбор зафиксирован (choice_locked=true) + защита включена (например после бута) → выгружать!
        assert!(super::should_stop_idle_adguard(false, true, true, true));
        // Включён → не выгружать
        assert!(!super::should_stop_idle_adguard(true, true, true, false));
        // Процесс уже не запущен → не выгружать
        assert!(!super::should_stop_idle_adguard(false, true, false, false));
        // Не зафиксирован + защита активна → сценарий автоподхвата (should_auto_integrate_adguard)
        assert!(!super::should_stop_idle_adguard(false, false, true, true));
    }

    #[test]
    fn regression_dhcp_migration_does_not_glue_ips_across_different_macs() {
        let mut cfg = crate::config::AppConfig::default();
        cfg.whitelist.devices = vec![
            crate::config::WhitelistDevice {
                mac: "ea:0c:ab:1a:9f:06".into(),
                ip: "192.168.2.50".into(),
                enabled: true,
                name: Some("Xiaomi 11T Pro".into()),
                server: None,
            },
            crate::config::WhitelistDevice {
                mac: "d4:3b:04:d5:73:a7".into(),
                ip: "192.168.2.50".into(),
                enabled: true,
                name: Some("T480".into()),
                server: None,
            },
        ];
        cfg.gaming.devices = vec![
            crate::config::GamingDevice {
                mac: "ea:0c:ab:1a:9f:06".into(),
                ip: "192.168.2.50".into(),
                name: "Xiaomi 11T Pro".into(),
                ..Default::default()
            },
            crate::config::GamingDevice {
                mac: "d4:3b:04:d5:73:a7".into(),
                ip: "192.168.2.50".into(),
                name: "T480".into(),
                ..Default::default()
            },
        ];

        // DHCP-изменение 192.168.2.50 -> 192.168.2.118 НЕ должно слепо перезаписывать IP
        // у записей с MAC-адресами в whitelist.devices и gaming.devices.
        let changes = vec![("192.168.2.50".to_string(), "192.168.2.118".to_string())];
        let migrated = super::migrate_ip_keyed_config(&mut cfg, &changes);
        assert!(!migrated, "MAC-keyed whitelist/gaming devices must not be migrated blindly by old IP");
        assert_eq!(cfg.whitelist.devices[0].ip, "192.168.2.50");
        assert_eq!(cfg.whitelist.devices[1].ip, "192.168.2.50");
        assert_eq!(cfg.gaming.devices[0].ip, "192.168.2.50");
        assert_eq!(cfg.gaming.devices[1].ip, "192.168.2.50");

        // Синхронизация по актуальному списку RCI-устройств обновляет каждый MAC строго своим IP.
        let rci_devs = vec![
            crate::rci::Device {
                mac: "EA:0C:AB:1A:9F:06".into(),
                name: "Xiaomi 11T Pro".into(),
                ip: "192.168.2.118".into(),
                policy: String::new(),
                policy_name: String::new(),
                online: true,
                interface: String::new(),
                is_current_device: false,
                rxbytes: 0,
                txbytes: 0,
                speed_limit_kbps: 0,
                ipv6: vec![],
            },
            crate::rci::Device {
                mac: "d4:3b:04:d5:73:a7".into(),
                name: "T480".into(),
                ip: "192.168.2.63".into(),
                policy: String::new(),
                policy_name: String::new(),
                online: true,
                interface: String::new(),
                is_current_device: false,
                rxbytes: 0,
                txbytes: 0,
                speed_limit_kbps: 0,
                ipv6: vec![],
            },
        ];
        let synced = super::sync_mac_keyed_device_ips(&mut cfg, &rci_devs);
        assert!(synced, "MAC-based sync must report changed=true");
        assert_eq!(cfg.whitelist.devices[0].ip, "192.168.2.118");
        assert_eq!(cfg.whitelist.devices[1].ip, "192.168.2.63");
        assert_eq!(cfg.gaming.devices[0].ip, "192.168.2.118");
        assert_eq!(cfg.gaming.devices[1].ip, "192.168.2.63");
    }

    #[test]
    fn regression_r34_r36_overnight_schedules_and_overlap_priority() {
        let mon_night = crate::config::DeviceSchedule {
            id: "s1".into(),
            ip: "192.168.1.50".into(),
            action: "direct".into(),
            target_server: None,
            time_start: "23:00".into(),
            time_end: "07:00".into(),
            days: vec![1], // Понедельник
            enabled: true,
        };
        // R34: Понедельник 01:00 НЕ должен активироваться (начнётся в 23:00 понедельника)
        assert!(!super::is_schedule_active(&mon_night, "01:00", 1));
        // Понедельник 23:30 и Вторник 01:00 ДОЛЖНЫ быть активны
        assert!(super::is_schedule_active(&mon_night, "23:30", 1));
        assert!(super::is_schedule_active(&mon_night, "01:00", 2));

        // Воскресенье (7) 23:00-07:00 действует в Понедельник (1) 02:00
        let mut sun_night = mon_night.clone();
        sun_night.days = vec![7];
        assert!(super::is_schedule_active(&sun_night, "02:00", 1));

        // R36: Пересекающиеся расписания одного устройства: block (REJECT) имеет приоритет над direct
        let block_sched = crate::config::DeviceSchedule {
            id: "s2".into(),
            action: "block".into(),
            days: vec![2],
            time_start: "00:00".into(),
            time_end: "04:00".into(),
            ..mon_night.clone()
        };
        let groups = std::collections::BTreeMap::new();
        let eff = super::compute_effective_group_targets(&[mon_night, block_sched], &groups, "01:00", 2);
        let gname = crate::routing::group_name_for("192.168.1.50", "");
        assert_eq!(eff.get(&gname).map(|(_, t)| t.as_str()), Some("REJECT"));
    }

    #[test]
    fn regression_watchdog_yaml_restore_does_not_deadlock_config_tx() {
        let src = include_str!("watchdog.rs");
        let spawn_start = src.find("pub fn spawn(state: AppState)").expect("spawn fn");
        let spawn_end = src[spawn_start..]
            .find("pub fn is_schedule_active")
            .map(|o| spawn_start + o)
            .unwrap_or(src.len());
        let spawn_body = &src[spawn_start..spawn_end];
        let try_pos = spawn_body
            .find("state.routing_lock.try_lock()")
            .expect("try_lock in spawn");
        let tx_pos = spawn_body
            .find("ConfigTx::begin(&state)")
            .expect("ConfigTx::begin in spawn");
        let before_tx = &spawn_body[..tx_pos];
        let between = &spawn_body[try_pos..tx_pos];
        assert!(
            before_tx.contains("let (should_restore, meta_snapshot) = {") && between.contains("};"),
            "routing_lock guard must be dropped before ConfigTx::begin to prevent self-deadlock"
        );
    }

    #[test]
    fn regression_dhcp_watchdog_ignores_zero_ip_and_skips_noop_tx() {
        assert!(!super::is_valid_dhcp_ipv4("0.0.0.0"));
        assert!(!super::is_valid_dhcp_ipv4("127.0.0.1"));
        assert!(!super::is_valid_dhcp_ipv4("255.255.255.255"));
        assert!(!super::is_valid_dhcp_ipv4("224.0.0.1"));
        assert!(!super::is_valid_dhcp_ipv4(""));
        assert!(super::is_valid_dhcp_ipv4("192.168.1.134"));

        let tmp = std::env::temp_dir().join(format!("dhcp_map_test_{}.json", std::process::id()));
        std::fs::write(
            &tmp,
            r#"{"66:4a:01:f0:1c:73":"0.0.0.0","e8:6a:64:d5:9a:b2":"192.168.1.115"}"#,
        )
        .unwrap();
        let loaded = super::load_last_ip_by_mac(&tmp);
        let _ = std::fs::remove_file(&tmp);
        assert!(!loaded.contains_key("66:4a:01:f0:1c:73"));
        assert_eq!(loaded.get("e8:6a:64:d5:9a:b2").map(String::as_str), Some("192.168.1.115"));

        let mut prev = std::collections::HashMap::new();
        prev.insert("66:4a:01:f0:1c:73".to_string(), "0.0.0.0".to_string());
        prev.insert("aa:bb:cc:dd:ee:01".to_string(), "192.168.1.134".to_string());
        let current = vec![
            ("66:4a:01:f0:1c:73".to_string(), "192.168.1.134".to_string()),
            ("aa:bb:cc:dd:ee:01".to_string(), "0.0.0.0".to_string()),
        ];
        assert!(super::detect_dhcp_ip_changes(&prev, &current).is_empty());

        let mut cfg = crate::config::AppConfig::default();
        cfg.device_routing.insert(
            "192.168.1.134".into(),
            crate::config::DeviceRouting {
                servers: vec!["NodeA".into()],
                ..Default::default()
            },
        );
        cfg.whitelist.devices.push(crate::config::WhitelistDevice {
            mac: "aa:bb:cc:dd:ee:01".into(),
            ip: "192.168.1.134".into(),
            name: Some("Phone".into()),
            enabled: true,
            server: None,
        });
        assert!(!super::migrate_ip_keyed_config(
            &mut cfg,
            &[("192.168.1.134".into(), "0.0.0.0".into())]
        ));
        assert!(cfg.device_routing.contains_key("192.168.1.134"));

        let rci_devs = vec![crate::rci::Device {
            mac: "aa:bb:cc:dd:ee:01".into(),
            name: "Phone".into(),
            ip: "0.0.0.0".into(),
            policy: String::new(),
            policy_name: String::new(),
            online: false,
            interface: String::new(),
            is_current_device: false,
            rxbytes: 0,
            txbytes: 0,
            speed_limit_kbps: 0,
            ipv6: vec![],
        }];
        assert!(!super::sync_mac_keyed_device_ips(&mut cfg, &rci_devs));
        assert_eq!(cfg.whitelist.devices[0].ip, "192.168.1.134");
    }

    #[test]
    fn regression_aud46_mihomo_restart_cooldown_and_backoff() {
        assert_eq!(super::mihomo_restart_backoff_secs(0), 60);
        assert_eq!(super::mihomo_restart_backoff_secs(1), 120);
        assert_eq!(super::mihomo_restart_backoff_secs(2), 240);
        assert_eq!(super::mihomo_restart_backoff_secs(3), 300);
        assert_eq!(super::mihomo_restart_backoff_secs(10), 300);

        let t0 = std::time::Instant::now();
        assert!(super::can_attempt_mihomo_restart(None, t0, 0));
        assert!(!super::can_attempt_mihomo_restart(
            Some(t0),
            t0 + std::time::Duration::from_secs(30),
            0
        ));
        assert!(super::can_attempt_mihomo_restart(
            Some(t0),
            t0 + std::time::Duration::from_secs(60),
            0
        ));
        assert!(!super::can_attempt_mihomo_restart(
            Some(t0),
            t0 + std::time::Duration::from_secs(90),
            1
        ));
        assert!(super::can_attempt_mihomo_restart(
            Some(t0),
            t0 + std::time::Duration::from_secs(120),
            1
        ));
    }

    #[test]
    fn regression_adguard_restart_cooldown_and_backoff() {
        assert_eq!(super::adguard_restart_backoff_secs(0), 60);
        assert_eq!(super::adguard_restart_backoff_secs(1), 120);
        assert_eq!(super::adguard_restart_backoff_secs(2), 300);
        assert_eq!(super::adguard_restart_backoff_secs(3), 600);
        assert_eq!(super::adguard_restart_backoff_secs(10), 600);

        let t0 = std::time::Instant::now();
        assert!(super::can_attempt_adguard_restart(None, t0, 0));
        assert!(!super::can_attempt_adguard_restart(
            Some(t0),
            t0 + std::time::Duration::from_secs(30),
            0
        ));
        assert!(super::can_attempt_adguard_restart(
            Some(t0),
            t0 + std::time::Duration::from_secs(60),
            0
        ));
        assert!(!super::can_attempt_adguard_restart(
            Some(t0),
            t0 + std::time::Duration::from_secs(119),
            1
        ));
        assert!(super::can_attempt_adguard_restart(
            Some(t0),
            t0 + std::time::Duration::from_secs(120),
            1
        ));
    }

    #[test]
    fn regression_task6_service_status_7_states_and_raii_guard() {
        super::clear_service_transition();
        super::set_mihomo_down(false);

        let (st, prog, lbl) = super::compute_service_status(false, true);
        assert_eq!(st, "running");
        assert_eq!(prog, 100);
        assert!(lbl.is_none());

        let (st, prog, lbl) = super::compute_service_status(true, false);
        assert_eq!(st, "stopped");
        assert_eq!(prog, 0);
        assert!(lbl.is_none());

        let (st, prog, lbl) = super::compute_service_status(false, false);
        assert_eq!(st, "degraded");
        assert_eq!(prog, 0);
        assert!(lbl.is_some());

        {
            let _guard = super::ServiceTransitionGuard::new();
            for (name, p, text) in [
                ("starting", 20u8, "Запуск ядра…"),
                ("restarting", 35u8, "Перезапуск служб…"),
                ("applying", 65u8, "Применение маршрутов…"),
                ("stopping", 80u8, "Очистка правил iptables…"),
            ] {
                super::set_service_transition(name, p, text);
                let (s, pr, l) = super::compute_service_status(false, true);
                assert_eq!(s, name);
                assert_eq!(pr, p);
                assert_eq!(l.as_deref(), Some(text));
            }
        }
        // Guard dropped — must cleanly return to steady state
        let (st, prog, _) = super::compute_service_status(false, true);
        assert_eq!(st, "running");
        assert_eq!(prog, 100);
    }

    #[test]
    fn regression_c01_watchdog_persists_adguard_and_flow_config_on_disk() {
        let src = include_str!("watchdog.rs");
        let agh_section = src
            .split("pub fn spawn_adguard_monitor(")
            .nth(1)
            .and_then(|s| s.split("pub fn spawn_mihomo_health_monitor(").next())
            .expect("spawn_adguard_monitor must exist");
        assert!(
            !agh_section.contains("tx.commit().await"),
            "C-01: spawn_adguard_monitor must NOT use RAM-only tx.commit().await"
        );
        assert!(
            agh_section.contains("tx.commit_and_reload().await"),
            "C-01: spawn_adguard_monitor must persist config changes via commit_and_reload()"
        );

        let flow_section = src
            .split("pub async fn run_flow_auto_select_tick(")
            .nth(1)
            .and_then(|s| s.split("pub fn spawn_flow_auto_select_loop(").next())
            .expect("run_flow_auto_select_tick must exist");
        assert!(
            !flow_section.contains("tx.commit().await"),
            "C-01: run_flow_auto_select_tick must NOT use RAM-only tx.commit().await"
        );
        assert!(
            flow_section.contains("commit_without_reload()"),
            "C-01: run_flow_auto_select_tick must persist flow_server via commit_without_reload()"
        );
    }

    #[test]
    fn regression_reopened_bug_32_zapret_excluded_mac_ip_change_detection() {
        let mut prev = std::collections::HashMap::new();
        prev.insert("aa:bb:cc:dd:ee:01".to_string(), "192.168.1.50".to_string());
        prev.insert("aa:bb:cc:dd:ee:02".to_string(), "192.168.1.60".to_string());

        let excluded_mac_only = vec!["AA:BB:CC:DD:EE:01".to_string()];

        // IP unchanged -> false
        let same_pairs = vec![("aa:bb:cc:dd:ee:01".to_string(), "192.168.1.50".to_string())];
        assert!(!super::zapret_excluded_mac_ip_changed(&excluded_mac_only, &prev, &same_pairs));
        assert!(!super::zapret_excluded_device_ip_changed(&excluded_mac_only, &[], &prev, &same_pairs));

        // Unrelated device changed IP -> false
        let other_changed = vec![
            ("aa:bb:cc:dd:ee:01".to_string(), "192.168.1.50".to_string()),
            ("aa:bb:cc:dd:ee:02".to_string(), "192.168.1.61".to_string()),
        ];
        assert!(!super::zapret_excluded_mac_ip_changed(&excluded_mac_only, &prev, &other_changed));

        // Excluded MAC changed IP -> true
        let excl_changed = vec![("aa:bb:cc:dd:ee:01".to_string(), "192.168.1.99".to_string())];
        assert!(super::zapret_excluded_mac_ip_changed(&excluded_mac_only, &prev, &excl_changed));
        assert!(super::zapret_excluded_device_ip_changed(&excluded_mac_only, &[], &prev, &excl_changed));

        // Excluded IP-only entry changed via ip_changes -> true
        let excluded_ip_only = vec!["192.168.1.60".to_string()];
        let changes = vec![("192.168.1.60".to_string(), "192.168.1.61".to_string())];
        assert!(super::zapret_excluded_device_ip_changed(&excluded_ip_only, &changes, &prev, &other_changed));
    }

    #[test]
    fn regression_reopened_bug_33_should_sync_zapret_for_gaming() {
        let mut cfg = crate::config::AppConfig::default();
        cfg.zapret.enabled = false;
        cfg.zapret.discord_voice_udp = false;
        assert!(!super::should_sync_zapret_for_gaming(&cfg));

        cfg.zapret.enabled = true;
        cfg.zapret.discord_voice_udp = false;
        assert!(!super::should_sync_zapret_for_gaming(&cfg));

        cfg.zapret.enabled = false;
        cfg.zapret.discord_voice_udp = true;
        assert!(!super::should_sync_zapret_for_gaming(&cfg));

        cfg.zapret.enabled = true;
        cfg.zapret.discord_voice_udp = true;
        assert!(super::should_sync_zapret_for_gaming(&cfg));
    }

    #[test]
    fn regression_bug_116_auto_integration_preserves_adblock_enabled() {
        let mut cfg = crate::config::AppConfig::default();
        cfg.adguard.enabled = false;
        cfg.adblock_enabled = false;
        cfg.adguard.integration_choice_locked = false;
        cfg.adguard.dns_port = 53;

        super::apply_adguard_auto_integration(&mut cfg, 5353);
        assert!(cfg.adguard.enabled, "auto-integration must enable adguard.enabled");
        assert!(cfg.adguard.integration_choice_locked, "auto-integration must lock choice to run once");
        assert_eq!(cfg.adguard.dns_port, 5353, "auto-integration must update detected dns_port");
        assert!(!cfg.adblock_enabled, "Bug 116: auto-integration must NOT silently set adblock_enabled = true");
    }

    #[tokio::test]
    async fn regression_bug_075_sleep_or_shutdown_wakes_immediately_and_no_stale_reload_pending() {
        // 1. sleep_or_notify wakes immediately on notify without mutating global SHUTDOWN
        let local_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let local_notify = std::sync::Arc::new(tokio::sync::Notify::new());
        let f_clone = local_flag.clone();
        let n_clone = local_notify.clone();
        let sleeper = tokio::spawn(async move {
            super::sleep_or_notify(std::time::Duration::from_secs(900), &f_clone, &n_clone).await
        });
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        local_flag.store(true, std::sync::atomic::Ordering::Release);
        local_notify.notify_waiters();
        let woke = tokio::time::timeout(std::time::Duration::from_secs(1), sleeper)
            .await
            .expect("sleep_or_notify must wake immediately on shutdown signal")
            .expect("sleeper task must not panic");
        assert!(woke, "sleep_or_notify must return true when woken by shutdown");

        // 2. watchdog::spawn must not use stale reload_pending that reloads reverted YAML
        let src = include_str!("watchdog.rs");
        let spawn_start = src.find("pub fn spawn(state: AppState)").expect("spawn exists");
        let spawn_end = src[spawn_start..]
            .find("pub fn is_schedule_active(")
            .map(|o| spawn_start + o)
            .unwrap_or(src.len());
        let spawn_body = &src[spawn_start..spawn_end];
        assert!(
            !spawn_body.contains("reload_pending"),
            "watchdog::spawn must rely on last_mtime = None for full rebuild instead of stale reload_pending"
        );
    }

    #[test]
    fn regression_phase2_watchdog_flash_safe_deadlock_and_wan03_invariants() {
        // Desync #5: active_schedules_state_path_for respects flash_safe
        let cfg_p = std::path::Path::new("/opt/etc/xkeen-route/config.json");
        let tmp_p = super::active_schedules_state_path_for(cfg_p, true);
        let disk_p = super::active_schedules_state_path_for(cfg_p, false);
        assert_ne!(tmp_p, disk_p);
        assert!(tmp_p.to_string_lossy().contains("xkeen-route.active_schedules.json"));

        // Atomicity #1: _zapret_guard must be dropped BEFORE disable_zapret_after_failed_starts
        let src = include_str!("watchdog.rs")
            .split("#[cfg(test)]")
            .next()
            .unwrap_or("");
        let fail5 = src.find("restart_failures == 5").expect("restart_failures == 5 branch");
        let tail5 = &src[fail5..];
        let drop_pos = tail5.find("drop(_zapret_guard)").expect("drop(_zapret_guard)");
        let disable_pos = tail5.find("disable_zapret_after_failed_starts").expect("disable_zapret_after_failed_starts");
        assert!(drop_pos < disable_pos, "_zapret_guard must drop before ConfigTx (I3 lock order)");

        // WAN-03: can_attempt_mihomo_restart must be outside `if should_cleanup`
        let mh_start = src.find("pub fn spawn_mihomo_health_monitor").expect("mihomo health monitor");
        let mh_tail = &src[mh_start..];
        let retry_branch = mh_tail.find("if consecutive_failures >= 3 && !is_healthy").expect("WAN-03 decoupled retry");
        let can_restart = mh_tail[retry_branch..].find("can_attempt_mihomo_restart(").expect("backoff check");
        assert!(can_restart < 300);

        // Desync #2: healthy branch checks XKEEN_BS / XKEEN_GAMING presence
        assert!(mh_tail.contains("XKEEN_BS") && mh_tail.contains("XKEEN_GAMING"));
    }
}
