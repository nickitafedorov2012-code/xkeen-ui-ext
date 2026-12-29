use std::time::Instant;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use super::*;

pub(crate) static LAST_ACTIVATED_SERVER: Mutex<Option<(String, Instant, bool)>> = Mutex::const_new(None);

pub const EARLY_FAILURE_WINDOW_SECS: u64 = 300; // 5 минут после переключения

// ============================================================================
// FO-QUR-01: Persistent Quarantine Data Structures & Paths
// ============================================================================

#[cfg(all(target_os = "linux", not(test)))]
pub const DEFAULT_QUARANTINE_FILE: &str = "/opt/etc/xkeen-route/quarantine.json";

pub const QUARANTINE_AMNESTY_SECS: u64 = 43200; // 12 часов до полной амнистии

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersistentQuarantineEntry {
    #[serde(default)]
    pub server_name: String,
    pub quarantined_at: u64,
    pub fail_count: u32,
    pub duration_secs: u64,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuarantineInfo {
    pub server_id: String,
    pub server_name: String,
    pub fail_count: u32,
    pub remaining_secs: u64,
    pub reason: String,
}

pub(crate) static SERVER_QUARANTINE: std::sync::LazyLock<Mutex<std::collections::HashMap<String, PersistentQuarantineEntry>>> =
    std::sync::LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

static QUARANTINE_SAVE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static QUARANTINE_PATH_OVERRIDE: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);

pub fn current_unix_timestamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn quarantine_path_for(config_path: &std::path::Path, flash_safe: bool) -> std::path::PathBuf {
    if flash_safe {
        let dir = crate::system::runtime_tmp_dir();
        let _ = std::fs::create_dir_all(&dir);
        dir.join("quarantine.json")
    } else {
        let dir = config_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::Path::new("."));
        dir.join("quarantine.json")
    }
}

pub fn quarantine_path(config_path: &std::path::Path) -> std::path::PathBuf {
    let flash_safe = !cfg!(test) && crate::system::is_flash_protected_storage();
    quarantine_path_for(config_path, flash_safe)
}

pub fn init_quarantine_path(config_path: &std::path::Path) {
    let mut guard = QUARANTINE_PATH_OVERRIDE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *guard = Some(quarantine_path(config_path));
}

pub fn get_quarantine_path() -> std::path::PathBuf {
    let guard = QUARANTINE_PATH_OVERRIDE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(ref p) = *guard {
        p.clone()
    } else {
        #[cfg(all(target_os = "linux", not(test)))]
        {
            std::path::PathBuf::from(DEFAULT_QUARANTINE_FILE)
        }
        #[cfg(any(not(target_os = "linux"), test))]
        {
            std::env::temp_dir().join(format!("xkeen-route-quarantine-{}.json", std::process::id()))
        }
    }
}

/// Загрузка записей карантина из файла с авто-очисткой просроченных записей старше 12 часов.
pub async fn load_quarantine_from_file(
    path: impl AsRef<std::path::Path>,
) -> Result<std::collections::HashMap<String, PersistentQuarantineEntry>, String> {
    load_quarantine_from_file_at(path, current_unix_timestamp()).await
}

/// Детерминированная загрузка карантина с диска относительно переданного момента `now` (без обращения к SystemTime::now).
pub async fn load_quarantine_from_file_at(
    path: impl AsRef<std::path::Path>,
    now: u64,
) -> Result<std::collections::HashMap<String, PersistentQuarantineEntry>, String> {
    let p = path.as_ref();
    if !p.exists() {
        return Ok(std::collections::HashMap::new());
    }

    let content = tokio::fs::read_to_string(p)
        .await
        .map_err(|e| format!("Ошибка чтения {}: {e}", p.display()))?;

    if content.trim().is_empty() {
        return Ok(std::collections::HashMap::new());
    }

    let raw_entries: std::collections::HashMap<String, PersistentQuarantineEntry> =
        serde_json::from_str(&content)
            .map_err(|e| format!("Ошибка парсинга JSON из {}: {e}", p.display()))?;

    let mut clean_map = std::collections::HashMap::new();

    for (server_id, entry) in raw_entries {
        // Если запись старше 12 часов непрерывной стабильности — полная амнистия, запись удаляется
        if now.saturating_sub(entry.quarantined_at) > QUARANTINE_AMNESTY_SECS {
            continue;
        }
        clean_map.insert(server_id, entry);
    }

    Ok(clean_map)
}

/// Атомарное сохранение записей карантина на диск через временный файл и rename
#[cfg(test)]
pub async fn save_quarantine_to_file(
    path: impl AsRef<std::path::Path>,
    entries: &std::collections::HashMap<String, PersistentQuarantineEntry>,
) -> Result<(), String> {
    let _file_guard = QUARANTINE_SAVE_LOCK.lock().await;
    let json = serde_json::to_string_pretty(entries)
        .map_err(|e| format!("Ошибка сериализации карантина: {e}"))?;
    crate::api::atomic_write_file(path.as_ref(), &json).await
}

static QUARANTINE_SAVE_SEQ: portable_atomic::AtomicU64 = portable_atomic::AtomicU64::new(0);

/// BUG-169: безопасный расчёт оставшегося времени карантина.
/// При холодном старте без NTP (`now < 1_700_000_000`) или если `quarantined_at > now + 300`,
/// ограничиваем `remaining_secs <= duration_secs`, чтобы не блокировать узел на 56 лет.
fn effective_remaining_secs(entry: &PersistentQuarantineEntry, now: u64) -> Option<u64> {
    let until = entry.quarantined_at.saturating_add(entry.duration_secs);
    if now >= until {
        return None;
    }
    let raw_rem = until.saturating_sub(now);
    let capped = if now < 1_700_000_000 || entry.quarantined_at > now.saturating_add(300) {
        raw_rem.min(entry.duration_secs)
    } else {
        raw_rem
    };
    if capped == 0 { None } else { Some(capped) }
}

/// Асинхронное фоновое сохранение снимка карантина (M-09 / BUG-169: seq выделяется под SERVER_QUARANTINE.lock).
pub fn spawn_quarantine_save_with_seq(
    seq: u64,
    snapshot: std::collections::HashMap<String, PersistentQuarantineEntry>,
) {
    let path = get_quarantine_path();
    tokio::spawn(async move {
        let _file_guard = QUARANTINE_SAVE_LOCK.lock().await;
        if seq < QUARANTINE_SAVE_SEQ.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        let Ok(json) = serde_json::to_string_pretty(&snapshot) else {
            return;
        };
        if let Err(e) = crate::api::atomic_write_file(&path, &json).await {
            crate::log_w!("Failover: ошибка сохранения карантина в {}: {e}", path.display());
        }
    });
}

#[allow(dead_code)]
pub fn spawn_quarantine_save(snapshot: std::collections::HashMap<String, PersistentQuarantineEntry>) {
    let seq = QUARANTINE_SAVE_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    spawn_quarantine_save_with_seq(seq, snapshot);
}

/// Инициализация подсистемы карантина при старте сервиса
pub async fn init_quarantine_from_disk() -> Result<(), String> {
    let path = get_quarantine_path();
    match load_quarantine_from_file(&path).await {
        Ok(entries) => {
            let total = entries.len();
            let now = current_unix_timestamp();
            let active = entries.values().filter(|e| now < e.quarantined_at.saturating_add(e.duration_secs)).count();
            let mut q = SERVER_QUARANTINE.lock().await;
            *q = entries;
            crate::log_i!(
                "Failover: загружено {} записей карантина из {} (активных: {}, в амнистии: {})",
                total, path.display(), active, total.saturating_sub(active)
            );
            Ok(())
        }
        Err(e) => {
            crate::log_w!(
                "Failover: повреждённый файл карантина {} ({}), инициализация с пустым карантином",
                path.display(), e
            );
            let mut q = SERVER_QUARANTINE.lock().await;
            q.clear();
            Ok(())
        }
    }
}

pub async fn is_quarantined(server_id: &str) -> bool {
    let (res, evicted_snapshot) = {
        let mut q = SERVER_QUARANTINE.lock().await;
        let now = current_unix_timestamp();
        if let Some(entry) = q.get(server_id) {
            if effective_remaining_secs(entry, now).is_some() {
                (true, None)
            } else if now.saturating_sub(entry.quarantined_at) > QUARANTINE_AMNESTY_SECS {
                q.remove(server_id);
                let seq = QUARANTINE_SAVE_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                (false, Some((seq, q.clone())))
            } else {
                (false, None)
            }
        } else {
            (false, None)
        }
    };
    if let Some((seq, snap)) = evicted_snapshot {
        spawn_quarantine_save_with_seq(seq, snap);
    }
    res
}

pub async fn get_quarantine_remaining(server_id: &str) -> Option<u64> {
    let (res, evicted_snapshot) = {
        let mut q = SERVER_QUARANTINE.lock().await;
        let now = current_unix_timestamp();
        if let Some(entry) = q.get(server_id) {
            if let Some(rem) = effective_remaining_secs(entry, now) {
                (Some(rem), None)
            } else if now.saturating_sub(entry.quarantined_at) > QUARANTINE_AMNESTY_SECS {
                q.remove(server_id);
                let seq = QUARANTINE_SAVE_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                (None, Some((seq, q.clone())))
            } else {
                (None, None)
            }
        } else {
            (None, None)
        }
    };
    if let Some((seq, snap)) = evicted_snapshot {
        spawn_quarantine_save_with_seq(seq, snap);
    }
    res
}

pub async fn add_quarantine(server_id: &str, server_name: &str, reason: &str) -> u64 {
    let now = current_unix_timestamp();
    let (duration_secs, seq, snapshot) = {
        let mut q = SERVER_QUARANTINE.lock().await;
        let prev_count = q.get(server_id)
            .filter(|e| now.saturating_sub(e.quarantined_at) <= QUARANTINE_AMNESTY_SECS)
            .map(|e| e.fail_count)
            .unwrap_or(0);
        let fail_count = prev_count.saturating_add(1);
        // Эскалация: 1-й сбой: 15 мин (900с), 2-й: 30 мин (1800с), 3-й+: максимум 1 час (3600с)
        // Строго по указанию пользователя: "больше часа не надо бана"
        let duration_secs = match fail_count {
            1 => 900,
            2 => 1800,
            _ => 3600,
        };
        q.insert(server_id.to_string(), PersistentQuarantineEntry {
            server_name: server_name.to_string(),
            quarantined_at: now,
            fail_count,
            duration_secs,
            reason: reason.to_string(),
        });
        let seq = QUARANTINE_SAVE_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        (duration_secs, seq, q.clone())
    };
    spawn_quarantine_save_with_seq(seq, snapshot);
    duration_secs
}

pub async fn add_quarantine_with_duration(
    server_id: &str,
    server_name: &str,
    reason: &str,
    duration_secs: u64,
) -> u64 {
    let now = current_unix_timestamp();
    let capped_duration = std::cmp::min(duration_secs, 3600);
    let (duration, seq, snapshot) = {
        let mut q = SERVER_QUARANTINE.lock().await;
        let prev_count = q.get(server_id)
            .filter(|e| now.saturating_sub(e.quarantined_at) <= QUARANTINE_AMNESTY_SECS)
            .map(|e| e.fail_count)
            .unwrap_or(0);
        let fail_count = prev_count.saturating_add(1);
        q.insert(server_id.to_string(), PersistentQuarantineEntry {
            server_name: server_name.to_string(),
            quarantined_at: now,
            fail_count,
            duration_secs: capped_duration,
            reason: reason.to_string(),
        });
        let seq = QUARANTINE_SAVE_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        (capped_duration, seq, q.clone())
    };
    spawn_quarantine_save_with_seq(seq, snapshot);
    duration
}

pub(crate) fn active_quarantined_ids_at(
    q: &std::collections::HashMap<String, PersistentQuarantineEntry>,
    now: u64,
    quarantine_enabled: bool,
) -> std::collections::HashSet<String> {
    if !quarantine_enabled {
        return std::collections::HashSet::new();
    }
    q.iter()
        .filter(|(_, v)| now < v.quarantined_at.saturating_add(v.duration_secs))
        .map(|(k, _)| k.clone())
        .collect()
}

pub async fn active_quarantined_ids(quarantine_enabled: bool) -> std::collections::HashSet<String> {
    if !quarantine_enabled {
        return std::collections::HashSet::new();
    }
    let q = SERVER_QUARANTINE.lock().await;
    let now = current_unix_timestamp();
    active_quarantined_ids_at(&q, now, true)
}

pub async fn get_zombie_servers() -> Vec<String> {
    let q = SERVER_QUARANTINE.lock().await;
    let now = current_unix_timestamp();
    q.iter()
        .filter(|(_, v)| {
            if now >= v.quarantined_at.saturating_add(v.duration_secs) {
                return false;
            }
            let r = v.reason.to_lowercase();
            // Истинный зомби: подтверждённая аномалия "Чёрная дыра" (DPI drop) или явный зомби-сервер.
            // Обычный таймаут или L7-сбой отдельного проверочного URL НЕ является зомби!
            r.contains("зомби") || r.contains("zombie") || r.contains("черн") || r.contains("blackhole")
        })
        .map(|(k, _)| k.clone())
        .collect()
}

pub async fn clear_quarantine(server_id: &str) {
    let save = {
        let mut q = SERVER_QUARANTINE.lock().await;
        // BUG-169: не пишем на flash, если записи не было.
        if q.remove(server_id).is_some() {
            let seq = QUARANTINE_SAVE_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            Some((seq, q.clone()))
        } else {
            None
        }
    };
    if let Some((seq, snapshot)) = save {
        spawn_quarantine_save_with_seq(seq, snapshot);
    }
}

pub async fn clear_all_quarantine() {
    let save = {
        let mut q = SERVER_QUARANTINE.lock().await;
        // BUG-169: не пишем на flash, если карантин уже пуст.
        if !q.is_empty() {
            q.clear();
            let seq = QUARANTINE_SAVE_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            Some((seq, q.clone()))
        } else {
            None
        }
    };
    if let Some((seq, snapshot)) = save {
        spawn_quarantine_save_with_seq(seq, snapshot);
    }
}

pub async fn quarantine_status() -> Vec<QuarantineInfo> {
    let mut q = SERVER_QUARANTINE.lock().await;
    let now = current_unix_timestamp();
    q.retain(|_, v| effective_remaining_secs(v, now).is_some() || now.saturating_sub(v.quarantined_at) <= QUARANTINE_AMNESTY_SECS);
    let mut res: Vec<QuarantineInfo> = q.iter()
        .filter_map(|(id, v)| {
            let remaining_secs = effective_remaining_secs(v, now)?;
            Some(QuarantineInfo {
                server_id: id.clone(),
                server_name: if v.server_name.is_empty() { id.clone() } else { v.server_name.clone() },
                fail_count: v.fail_count,
                remaining_secs,
                reason: v.reason.clone(),
            })
        })
        .collect();
    res.sort_by_key(|a| a.remaining_secs);
    res
}

pub async fn record_switch_target(target_id: &str) {
    let now = Instant::now();
    *LAST_SWITCH.lock().await = Some(now);
    *LAST_ACTIVATED_SERVER.lock().await = Some((target_id.to_string(), now, false));
    reset_canary().await;
}

pub async fn record_manual_switch(target_id: &str) {
    let now = Instant::now();
    *LAST_SWITCH.lock().await = Some(now);
    *LAST_ACTIVATED_SERVER.lock().await = Some((target_id.to_string(), now, true));
    reset_canary().await;
    clear_quarantine(target_id).await;
}

#[cfg(test)]
pub use quarantine_test_helpers::{flush_quarantine_to_disk, set_quarantine_path_override};

#[cfg(test)]
mod quarantine_test_helpers {
    use super::*;

    pub fn set_quarantine_path_override(path: Option<std::path::PathBuf>) {
        let mut guard = QUARANTINE_PATH_OVERRIDE.lock().unwrap();
        *guard = path;
    }

    pub async fn flush_quarantine_to_disk() -> Result<(), String> {
        let path = get_quarantine_path();
        let snapshot = {
            let q = SERVER_QUARANTINE.lock().await;
            q.clone()
        };
        save_quarantine_to_file(&path, &snapshot).await
    }
}

#[cfg(test)]
mod wave1_quarantine_tests {
    use super::*;

    #[test]
    fn regression_bug_032_active_quarantined_ids_excludes_amnesty_and_disabled() {
        let mut map = std::collections::HashMap::new();
        let now = 10_000u64;
        // Активный карантин
        map.insert(
            "active_node".to_string(),
            PersistentQuarantineEntry {
                server_name: "Active".to_string(),
                quarantined_at: now - 100,
                fail_count: 1,
                duration_secs: 900,
                reason: "timeout".to_string(),
            },
        );
        // Истёкший карантин, находящийся в 12-часовой амнистии
        map.insert(
            "amnesty_node".to_string(),
            PersistentQuarantineEntry {
                server_name: "Amnesty".to_string(),
                quarantined_at: now - 1000,
                fail_count: 1,
                duration_secs: 900,
                reason: "timeout".to_string(),
            },
        );

        let enabled = active_quarantined_ids_at(&map, now, true);
        assert!(enabled.contains("active_node"));
        assert!(!enabled.contains("amnesty_node"));

        let disabled = active_quarantined_ids_at(&map, now, false);
        assert!(disabled.is_empty());
    }

    #[test]
    fn regression_bug_169_clock_skew_caps_remaining_to_duration() {
        let e = PersistentQuarantineEntry {
            server_name: "S1".into(),
            quarantined_at: 1_780_000_000,
            fail_count: 1,
            duration_secs: 900,
            reason: "timeout".into(),
        };
        // Холодный старт роутера без NTP (1970 год) — не 56 лет, а <= duration_secs.
        assert_eq!(effective_remaining_secs(&e, 120), Some(900));
        // Часы отстали на час относительно quarantined_at.
        assert_eq!(effective_remaining_secs(&e, 1_780_000_000 - 3600), Some(900));
        // Нормальный ход времени.
        assert_eq!(effective_remaining_secs(&e, 1_780_000_100), Some(800));
        assert_eq!(effective_remaining_secs(&e, 1_780_000_900), None);
    }

    #[tokio::test]
    async fn regression_bug_169_noop_clear_does_not_bump_save_seq() {
        let before = QUARANTINE_SAVE_SEQ.load(std::sync::atomic::Ordering::Acquire);
        clear_quarantine("__bug_169_nonexistent_server__").await;
        let after = QUARANTINE_SAVE_SEQ.load(std::sync::atomic::Ordering::Acquire);
        assert_eq!(before, after, "no-op clear_quarantine must not bump QUARANTINE_SAVE_SEQ");
    }

    #[tokio::test]
    async fn regression_bug_034_quarantine_saturating_add_no_overflow() {
        let key = "__bug_034_overflow_test_node__";
        {
            let mut q = SERVER_QUARANTINE.lock().await;
            q.insert(
                key.to_string(),
                PersistentQuarantineEntry {
                    server_name: "OverflowNode".to_string(),
                    quarantined_at: u64::MAX - 10,
                    fail_count: u32::MAX,
                    duration_secs: 900,
                    reason: "zombie blackhole".to_string(),
                },
            );
        }

        let zombies = get_zombie_servers().await;
        assert!(zombies.iter().any(|id| id == key));

        let status = quarantine_status().await;
        let info = status.iter().find(|i| i.server_id == key).expect("entry must be present");
        assert!(info.remaining_secs > 0);

        {
            let mut q = SERVER_QUARANTINE.lock().await;
            q.remove(key);
        }
    }
}
