use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::sync::Mutex;
use std::sync::OnceLock;
#[cfg(target_os = "linux")]
use std::time::Instant;

/// Признак сборки `XKeen Route Lite` (Cargo feature `lite`).
pub const fn is_lite_edition() -> bool {
    cfg!(feature = "lite")
}

/// Имя редакции для `/api/status` и UI.
pub fn edition_name() -> &'static str {
    if is_lite_edition() {
        "lite"
    } else {
        "full"
    }
}

/// Разбирает содержимое `/proc/mounts` и определяет, находится ли `target_path`
/// на внутренней NAND-памяти (`ubifs`, `jffs2`, `yaffs`, `yaffs2`).
#[cfg(any(target_os = "linux", test))]
pub fn parse_proc_mounts_is_internal_flash(mounts: &str, target_path: &str) -> bool {
    let norm_target = target_path.trim_end_matches('/');
    let norm_target = if norm_target.is_empty() { "/" } else { norm_target };
    let mut best_len = 0usize;
    let mut best_fs: Option<&str> = None;

    for line in mounts.lines() {
        let mut parts = line.split_whitespace();
        let Some(_dev) = parts.next() else { continue };
        let Some(mp_raw) = parts.next() else { continue };
        let Some(fs_type) = parts.next() else { continue };

        let mp = mp_raw.trim_end_matches('/');
        let mp = if mp.is_empty() { "/" } else { mp };

        let matches = if mp == "/" {
            true
        } else {
            norm_target == mp
                || norm_target
                    .strip_prefix(mp)
                    .is_some_and(|rest| rest.starts_with('/'))
        };

        if matches && mp.len() >= best_len {
            best_len = mp.len();
            best_fs = Some(fs_type);
        }
    }

    best_fs.is_some_and(|fs| {
        let f = fs.to_ascii_lowercase();
        matches!(f.as_str(), "ubifs" | "jffs2" | "yaffs" | "yaffs2")
    })
}

/// Определяет по `/proc/mounts`, смонтирован ли `/opt` (или `/storage`) на внутренней NAND-памяти.
pub fn is_internal_flash_storage() -> bool {
    static FLASH_STORAGE: OnceLock<bool> = OnceLock::new();
    *FLASH_STORAGE.get_or_init(|| {
        #[cfg(target_os = "linux")]
        {
            if let Ok(mounts) = std::fs::read_to_string("/proc/mounts") {
                if parse_proc_mounts_is_internal_flash(&mounts, "/opt") {
                    return true;
                }
                if let Ok(canon) = std::fs::canonicalize("/opt") {
                    let s = canon.to_string_lossy();
                    if parse_proc_mounts_is_internal_flash(&mounts, &s) {
                        return true;
                    }
                }
            }
            false
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    })
}

/// Режим бережного отношения к NAND-памяти: включён всегда в `lite` или при размещении `/opt` на `ubifs`/`jffs2`.
pub fn is_flash_safe_mode() -> bool {
    is_lite_edition() || is_internal_flash_storage()
}

/// Разбирает `/proc/mounts` и определяет, находится ли `target_path` на USB-накопителе (`ext4`/`vfat`/`exfat`/`ntfs` на `/dev/sd*` или `/tmp/mnt/*`).
#[cfg(test)]
pub fn parse_proc_mounts_is_usb_storage(mounts: &str, target_path: &str) -> bool {
    let norm_target = target_path.trim_end_matches('/');
    let norm_target = if norm_target.is_empty() { "/" } else { norm_target };
    let mut best_len = 0usize;
    let mut best_entry: Option<(&str, &str)> = None;

    for line in mounts.lines() {
        let mut parts = line.split_whitespace();
        let Some(dev) = parts.next() else { continue };
        let Some(mp_raw) = parts.next() else { continue };
        let Some(fs_type) = parts.next() else { continue };

        let mp = mp_raw.trim_end_matches('/');
        let mp = if mp.is_empty() { "/" } else { mp };

        let matches = if mp == "/" {
            true
        } else {
            norm_target == mp
                || norm_target
                    .strip_prefix(mp)
                    .is_some_and(|rest| rest.starts_with('/'))
        };

        if matches && mp.len() >= best_len {
            best_len = mp.len();
            best_entry = Some((dev, fs_type));
        }
    }

    best_entry.is_some_and(|(dev, fs)| {
        let f = fs.to_ascii_lowercase();
        let usb_fs = matches!(f.as_str(), "ext4" | "ext3" | "ext2" | "vfat" | "exfat" | "ntfs" | "fuseblk");
        let usb_dev = dev.starts_with("/dev/sd") || dev.starts_with("/tmp/mnt/");
        usb_fs && usb_dev
    })
}

/// Каталог в RAM (`tmpfs`) для временных runtime-файлов в режиме `flash_safe_mode`.
pub fn runtime_tmp_dir() -> std::path::PathBuf {
    #[cfg(target_os = "linux")]
    {
        std::path::PathBuf::from("/tmp/xkeen-route")
    }
    #[cfg(not(target_os = "linux"))]
    {
        std::env::temp_dir().join("xkeen-route")
    }
}

// ── Contract B: единая разметка fwmark, межпроцессный netfilter lock и private runtime dir ──

/// Битовая маска fwmark для Multi-WAN (верхний полубайт, биты 28..31).
pub const FWMARK_MULTIWAN_MASK: u32 = 0xf000_0000;
/// Битовая маска fwmark, зарезервированная KeeneticOS.
pub const FWMARK_KEENETIC_MASK: u32 = 0x0fff_fa00;
/// Бит fwmark для Zapret (`nfqws` / `tpws`).
pub const FWMARK_ZAPRET: u32 = 0x0000_0400;
/// Legacy fwmark XKeen TPROXY/REDIRECT.
pub const FWMARK_XKEEN_LEGACY: u32 = 0x0000_0111;
/// Актуальный fwmark TPROXY Mihomo.
pub const FWMARK_TPROXY: u32 = 0x0000_0115;
/// Таблица маршрутизации и fwmark для VK-туннеля (`vkturn` / `csq0`).
#[cfg(test)]
pub const VKTURN_TABLE: u32 = 222;

/// Канонический реестр fwmark и таблиц маршрутизации (AUD-13).
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FwmarkRegistry {
    pub multiwan_mark_mask: u32,
    pub keenetic_mark_mask: u32,
    pub zapret_fwmark: u32,
    pub xkeen_mark: u32,
    pub tproxy_mark: u32,
    pub vkturn_table: u32,
}

#[cfg(test)]
pub const FWMARK_REGISTRY: FwmarkRegistry = FwmarkRegistry {
    multiwan_mark_mask: FWMARK_MULTIWAN_MASK,
    keenetic_mark_mask: FWMARK_KEENETIC_MASK,
    zapret_fwmark: FWMARK_ZAPRET,
    xkeen_mark: FWMARK_XKEEN_LEGACY,
    tproxy_mark: FWMARK_TPROXY,
    vkturn_table: VKTURN_TABLE,
};

const _: () = {
    assert!(FWMARK_MULTIWAN_MASK & FWMARK_KEENETIC_MASK == 0);
    assert!(FWMARK_MULTIWAN_MASK & FWMARK_ZAPRET == 0);
    assert!(FWMARK_MULTIWAN_MASK & FWMARK_XKEEN_LEGACY == 0);
    assert!(FWMARK_MULTIWAN_MASK & FWMARK_TPROXY == 0);
    assert!(FWMARK_KEENETIC_MASK & FWMARK_ZAPRET == 0);
    assert!(FWMARK_KEENETIC_MASK & FWMARK_XKEEN_LEGACY == 0);
    assert!(FWMARK_KEENETIC_MASK & FWMARK_TPROXY == 0);
    assert!(FWMARK_ZAPRET & FWMARK_XKEEN_LEGACY == 0);
    assert!(FWMARK_ZAPRET & FWMARK_TPROXY == 0);
    assert!(FWMARK_XKEEN_LEGACY != FWMARK_TPROXY);
};

static NETFILTER_ASYNC_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

/// Блок 2: Адаптивный профиль памяти Go GC для Mihomo `(gomemlimit_mb, gogc)`
/// в зависимости от объёма ОЗУ роутера (`total_ram_mb`) и ручного переопределения (`override_mb`).
/// - Для 256 МБ роутеров: 64 MiB, GOGC=40
/// - Для 512 МБ роутеров: 84 MiB, GOGC=50
/// - Для >600 МБ роутеров: 192 MiB, GOGC=75
pub fn recommended_mihomo_memory_profile(total_ram_mb: u64, override_mb: u32) -> (u32, u32) {
    if override_mb >= 32 {
        return (override_mb.clamp(32, 512), 50);
    }
    if total_ram_mb <= 280 {
        (64, 40)
    } else if total_ram_mb <= 600 {
        (84, 50)
    } else {
        (192, 75)
    }
}

/// Адаптивный профиль памяти Go GC для AdGuard Home `(gomemlimit_mb, gogc)`.
/// Порог обязан быть выше реального Live Heap 3 стандартных фильтров (~16 МБ правил -> ~80-95 МБ Live Heap),
/// иначе Go Runtime уходит в back-to-back GC Thrashing на 68-85% CPU (Косяк #11).
/// - Для 256 МБ роутеров: 64 MiB, GOGC=40
/// - Для 512 МБ роутеров: 112 MiB, GOGC=50
/// - Для >600 МБ роутеров: 160 MiB, GOGC=60
pub fn recommended_adguard_memory_profile(total_ram_mb: u64) -> (u32, u32) {
    if total_ram_mb <= 280 {
        (64, 40)
    } else if total_ram_mb <= 600 {
        (112, 50)
    } else {
        (160, 60)
    }
}

/// Адаптивный профиль памяти Go GC для TorrServer `(gomemlimit_mb, gogc)` (Косяк #11).
/// Исключает GC Thrashing (85-95% CPU на 2-ядерных ARM-роутерах) при `GOMEMLIMIT < LiveHeap`.
/// Читает `BitTorr.CacheSize` и `BitTorr.UseDisk` из JSON `/opt/var/torrserver/settings.json`.
#[cfg(any(target_os = "linux", test))]
pub fn recommended_torrserver_memory_profile(
    total_ram_mb: u64,
    settings_json: Option<&str>,
) -> (u32, u32) {
    let (use_disk, cache_size_bytes) = settings_json
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
        .map(|v| {
            let bt = v.get("BitTorr");
            let use_disk = bt
                .and_then(|b| b.get("UseDisk"))
                .and_then(|x| x.as_bool())
                .unwrap_or(false);
            let cache_bytes = bt
                .and_then(|b| b.get("CacheSize"))
                .and_then(|x| x.as_u64())
                .unwrap_or(0);
            (use_disk, cache_bytes)
        })
        .unwrap_or((false, 0));

    let effective_cache_mb: u32 = if use_disk {
        24
    } else {
        let cache_mb = (cache_size_bytes / 1_048_576).min(512) as u32;
        cache_mb.max(32)
    };

    if total_ram_mb <= 280 {
        (84u32.max(effective_cache_mb.saturating_add(52)), 40)
    } else if total_ram_mb <= 600 {
        (100u32.max(effective_cache_mb.saturating_add(68)), 50)
    } else {
        (160u32.max(effective_cache_mb.saturating_add(96)), 75)
    }
}

#[cfg(any(target_os = "linux", test))]
fn parse_mib_value(val: &str) -> Option<u32> {
    let cleaned = val.trim().trim_matches('"').trim_matches('\'');
    let low = cleaned.to_ascii_lowercase();
    if let Some(num) = low.strip_suffix("mib") {
        num.trim().parse::<u32>().ok()
    } else if let Some(num) = low.strip_suffix("mb") {
        num.trim().parse::<u32>().ok()
    } else if let Some(num) = low.strip_suffix("gib") {
        num.trim().parse::<u32>().ok().map(|g| g.saturating_mul(1024))
    } else if let Some(num) = low.strip_suffix('m') {
        num.trim().parse::<u32>().ok()
    } else {
        None
    }
}

/// Чистый идемпотентный патч `/opt/etc/init.d/S*torrserver`:
/// обновляет опасный заниженный `GOMEMLIMIT` (`< mem_mb`) или агрессивный `GOGC` (`< 35`).
/// Возвращает `None`, если скрипт уже имеет безопасные лимиты (или не содержит заниженных лимитов).
#[cfg(any(target_os = "linux", test))]
pub fn patch_torrserver_init_script_limits(
    content: &str,
    mem_mb: u32,
    gogc: u32,
) -> Option<String> {
    let mut changed = false;
    let updated_lines: Vec<String> = content
        .lines()
        .map(|line| {
            let trimmed = line.trim();
            if let Some(rest) = trimmed
                .strip_prefix("export GOMEMLIMIT=")
                .or_else(|| trimmed.strip_prefix("GOMEMLIMIT="))
            {
                let val_token = rest.split('#').next().unwrap_or(rest).trim();
                if let Some(cur_mb) = parse_mib_value(val_token) {
                    if cur_mb < mem_mb {
                        changed = true;
                        return format!("export GOMEMLIMIT={mem_mb}MiB");
                    }
                }
            } else if let Some(rest) = trimmed
                .strip_prefix("export GOGC=")
                .or_else(|| trimmed.strip_prefix("GOGC="))
            {
                let val_token = rest
                    .split('#')
                    .next()
                    .unwrap_or(rest)
                    .trim()
                    .trim_matches('"')
                    .trim_matches('\'');
                if let Ok(cur_gogc) = val_token.parse::<u32>() {
                    if cur_gogc < 35 {
                        changed = true;
                        return format!("export GOGC={gogc}");
                    }
                }
            }
            line.to_string()
        })
        .collect();

    if !changed {
        return None;
    }
    let mut out = updated_lines.join("\n");
    if content.ends_with('\n') {
        out.push('\n');
    }
    Some(out)
}

/// Атомарно патчит один init-скрипт TorrServer без создания `S*.bak` внутри `init.d`
/// (временный файл имеет ведущую точку `.xkeen-torrserver.tmp`, бэкап пишется только в `backup_dir`).
#[cfg(any(target_os = "linux", test))]
pub fn heal_torrserver_init_script_file(
    script_path: &std::path::Path,
    mem_mb: u32,
    gogc: u32,
    backup_dir: Option<&std::path::Path>,
) -> Result<bool, String> {
    let raw = std::fs::read_to_string(script_path).map_err(|e| e.to_string())?;
    let Some(updated) = patch_torrserver_init_script_limits(&raw, mem_mb, gogc) else {
        return Ok(false);
    };
    if let Some(bdir) = backup_dir {
        if let Some(fname) = script_path.file_name().and_then(|n| n.to_str()) {
            let _ = std::fs::create_dir_all(bdir);
            let bak_path = bdir.join(format!("{fname}.bak"));
            if !bak_path.exists() {
                let _ = std::fs::write(&bak_path, &raw);
            }
        }
    }
    let parent = script_path.parent().unwrap_or_else(|| std::path::Path::new("."));
    let tmp_name = format!(
        ".xkeen-torrserver-{}.tmp",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let tmp_path = parent.join(tmp_name);
    std::fs::write(&tmp_path, &updated).map_err(|e| e.to_string())?;
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o755));
    }
    if let Err(e) = std::fs::rename(&tmp_path, script_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e.to_string());
    }
    Ok(true)
}

#[cfg(target_os = "linux")]
fn has_active_tcp_streams_on_port(port: u16) -> bool {
    let port_hex = format!("{port:04X}");
    for proc_file in ["/proc/net/tcp", "/proc/net/tcp6"] {
        if let Ok(raw) = std::fs::read_to_string(proc_file) {
            for line in raw.lines().skip(1) {
                let cols: Vec<&str> = line.split_whitespace().collect();
                if cols.len() < 4 {
                    continue;
                }
                // cols[1] = local_address:port (hex), cols[3] = state ("01" == ESTABLISHED)
                if cols[3] == "01" {
                    if let Some((_, lport)) = cols[1].rsplit_once(':') {
                        if lport.eq_ignore_ascii_case(&port_hex) {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

#[cfg(target_os = "linux")]
fn running_torrserver_has_low_limits(min_mem_mb: u32) -> bool {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if fname.parse::<u32>().is_err() {
            continue;
        }
        let comm = std::fs::read_to_string(path.join("comm")).unwrap_or_default();
        if !comm.trim().eq_ignore_ascii_case("torrserver") {
            continue;
        }
        if let Ok(env_bytes) = std::fs::read(path.join("environ")) {
            for chunk in env_bytes.split(|&b| b == 0) {
                if let Ok(kv) = std::str::from_utf8(chunk) {
                    if let Some(v) = kv.strip_prefix("GOMEMLIMIT=") {
                        if let Some(cur) = parse_mib_value(v) {
                            if cur < min_mem_mb {
                                return true;
                            }
                        }
                    } else if let Some(v) = kv.strip_prefix("GOGC=") {
                        if let Ok(cur) = v.trim().parse::<u32>() {
                            if cur < 35 {
                                return true;
                            }
                        }
                    }
                }
            }
        }
    }
    false
}

/// Фоновое самолечение `/opt/etc/init.d/S*torrserver` при старте панели:
/// устраняет заниженный `GOMEMLIMIT` / `GOGC`, не создаёт `S*.bak` в `/opt/etc/init.d/`,
/// и мягко перезапускает `torrserver` только при отсутствии активных клиентских стримов на `:8090`.
pub fn heal_torrserver_memory_limits() {
    #[cfg(target_os = "linux")]
    {
        let init_dir = std::path::Path::new("/opt/etc/init.d");
        let Ok(entries) = std::fs::read_dir(init_dir) else {
            return;
        };
        let total_ram_mb = detect_total_ram_mb();
        let settings_raw = std::fs::read_to_string("/opt/var/torrserver/settings.json").ok();
        let (mem_mb, gogc) = recommended_torrserver_memory_profile(total_ram_mb, settings_raw.as_deref());
        let backup_dir = std::path::Path::new("/opt/var/torrserver");

        let mut patched_scripts = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let low = name.to_ascii_lowercase();
            if !name.starts_with('S')
                || !low.contains("torrserver")
                || low.ends_with(".bak")
                || low.ends_with(".tmp")
            {
                continue;
            }
            match heal_torrserver_init_script_file(&path, mem_mb, gogc, Some(backup_dir)) {
                Ok(true) => {
                    crate::log_i!(
                        "[STARTUP] ✓ Обновлены лимиты Go GC в {:?}: GOMEMLIMIT={}MiB, GOGC={} (защита от GC Thrashing)",
                        path,
                        mem_mb,
                        gogc
                    );
                    patched_scripts.push(path);
                }
                Ok(false) => {}
                Err(e) => {
                    crate::log_w!("[STARTUP] Не удалось обновить {:?}: {}", path, e);
                }
            }
        }

        if let Some(script_path) = patched_scripts.first() {
            if running_torrserver_has_low_limits(mem_mb) {
                if has_active_tcp_streams_on_port(8090) {
                    crate::log_i!(
                        "[STARTUP] TorrServer имеет активные клиентские стримы на :8090 — новые лимиты ({}MiB / GOGC={}) вступят в силу при следующем рестарте",
                        mem_mb,
                        gogc
                    );
                } else {
                    let script = script_path.to_string_lossy().to_string();
                    if crate::config::is_valid_init_script_path(&script) {
                        crate::log_i!(
                            "[STARTUP] Активных стримов TorrServer нет — мягкий перезапуск {:?} для применения GOMEMLIMIT={}MiB...",
                            script_path,
                            mem_mb
                        );
                        let _ = std::process::Command::new("sh")
                            .arg("-c")
                            .arg(format!("exec '{script}' restart </dev/null >/dev/null 2>&1"))
                            .status();
                    }
                }
            }
        }
    }
}

/// Определение общего объёма RAM в МБ из `/proc/meminfo` (на Linux, иначе 512 МБ).
pub fn detect_total_ram_mb() -> u64 {
    #[cfg(target_os = "linux")]
    {
        if let Ok(content) = std::fs::read_to_string("/proc/meminfo") {
            for line in content.lines() {
                if let Some(rest) = line.strip_prefix("MemTotal:") {
                    if let Some(kb_str) = rest.split_whitespace().next() {
                        if let Ok(kb) = kb_str.parse::<u64>() {
                            return (kb / 1024).max(128);
                        }
                    }
                }
            }
        }
    }
    512
}

/// Обновляет `xkeen.mihomo.gomemlimit_mb` и `xkeen.mihomo.gogc` в JSON-содержимом `xkeen.json`.
/// Создаёт секцию `xkeen` при её отсутствии (дефолтный файл `{ "rci_token": "" }`).
/// Возвращает `Some(updated_json)` только если значения реально изменились.
#[cfg(any(target_os = "linux", test))]
pub fn apply_mihomo_memory_profile_to_xkeen_json(raw: &str, mem_mb: u32, gogc: u32) -> Option<String> {
    let mut v: serde_json::Value = if raw.trim().is_empty() {
        serde_json::json!({})
    } else {
        serde_json::from_str(raw).ok()?
    };
    let root = v.as_object_mut()?;
    let xkeen_entry = root
        .entry("xkeen")
        .or_insert_with(|| serde_json::json!({}));
    if !xkeen_entry.is_object() {
        *xkeen_entry = serde_json::json!({});
    }
    let xkeen_obj = xkeen_entry.as_object_mut()?;
    let mihomo_entry = xkeen_obj
        .entry("mihomo")
        .or_insert_with(|| serde_json::json!({}));
    if !mihomo_entry.is_object() {
        *mihomo_entry = serde_json::json!({});
    }
    let m = mihomo_entry.as_object_mut()?;
    let cur_mem = m.get("gomemlimit_mb").and_then(|x| x.as_u64());
    let cur_gogc = m.get("gogc").and_then(|x| x.as_u64());
    if cur_mem == Some(mem_mb as u64) && cur_gogc == Some(gogc as u64) {
        return None;
    }
    m.insert("gomemlimit_mb".into(), serde_json::json!(mem_mb));
    m.insert("gogc".into(), serde_json::json!(gogc));
    serde_json::to_string_pretty(&v).ok()
}

/// Синхронизирует `xkeen.mihomo.gomemlimit_mb` в `/opt/etc/xkeen/xkeen.json` (если файл есть)
/// и возвращает рассчитанный профиль `(gomemlimit_mb, gogc)`.
pub fn sync_mihomo_memory_profile(cfg: &crate::config::AppConfig) -> (u32, u32) {
    let total_mb = detect_total_ram_mb();
    let (mem_mb, gogc) = recommended_mihomo_memory_profile(total_mb, cfg.mihomo.gomemlimit_mb);

    #[cfg(target_os = "linux")]
    {
        let xkeen_json_path = std::path::Path::new("/opt/etc/xkeen/xkeen.json");
        if xkeen_json_path.exists() {
            if let Ok(raw) = std::fs::read_to_string(xkeen_json_path) {
                if let Some(serialized) = apply_mihomo_memory_profile_to_xkeen_json(&raw, mem_mb, gogc) {
                    let _ = std::fs::write(xkeen_json_path, serialized);
                }
            }
        }
    }

    (mem_mb, gogc)
}

/// POSIX-совместимый фрагмент блокировки для NDM netfilter-хуков:
/// использует `flock -w 10`, а при отсутствии бинарника `flock` (KeeneticOS) — `mkdir /tmp/xkeen-netfilter.lock.d`.
pub const NDM_NETFILTER_LOCK_SNIPPET: &str = "\
if command -v flock >/dev/null 2>&1; then
  exec 9>/tmp/xkeen-netfilter.lock
  flock -w 10 9 || exit 0
else
  _nf_lockd=\"/tmp/xkeen-netfilter.lock.d\"
  _nf_i=0
  while ! mkdir \"$_nf_lockd\" 2>/dev/null; do
    _nf_i=$((_nf_i + 1))
    if [ \"$_nf_i\" -ge 50 ]; then
      rmdir \"$_nf_lockd\" 2>/dev/null || true
      mkdir \"$_nf_lockd\" 2>/dev/null || exit 0
      break
    fi
    sleep 0.2 2>/dev/null || sleep 1
  done
  trap 'rmdir /tmp/xkeen-netfilter.lock.d 2>/dev/null || true' EXIT
fi";

/// Гард межпроцессной (`flock` на `/tmp/xkeen-netfilter.lock`) и внутрипроцессной (`tokio::sync::Mutex`)
/// блокировки изменений netfilter (`iptables` / `ip6tables` / `ipset` / `ip rule`).
pub struct NetfilterLockGuard {
    _async_guard: tokio::sync::MutexGuard<'static, ()>,
    #[cfg(unix)]
    _lock_file: Option<std::fs::File>,
}

#[cfg(unix)]
impl Drop for NetfilterLockGuard {
    fn drop(&mut self) {
        if let Some(ref file) = self._lock_file {
            use std::os::unix::io::AsRawFd;
            unsafe {
                libc::flock(file.as_raw_fd(), libc::LOCK_UN);
            }
        }
    }
}

/// Захватывает единый lock для всех операций netfilter (внутрипроцессный `tokio::sync::Mutex` + `flock`).
pub async fn acquire_netfilter_lock() -> NetfilterLockGuard {
    let mutex = NETFILTER_ASYNC_LOCK.get_or_init(|| tokio::sync::Mutex::new(()));
    let async_guard = mutex.lock().await;

    #[cfg(unix)]
    let lock_file = tokio::task::spawn_blocking(|| {
        use std::os::unix::fs::OpenOptionsExt;
        use std::os::unix::io::AsRawFd;
        let file = match std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .mode(0o600)
            .open("/tmp/xkeen-netfilter.lock")
        {
            Ok(f) => f,
            Err(e) => {
                crate::log_w!("[netfilter-lock] WARN: не удалось открыть /tmp/xkeen-netfilter.lock: {e}");
                return None;
            }
        };
        let fd = file.as_raw_fd();
        loop {
            let rc = unsafe { libc::flock(fd, libc::LOCK_EX) };
            if rc == 0 {
                break;
            }
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            crate::log_w!("[netfilter-lock] WARN: flock(/tmp/xkeen-netfilter.lock) failed: {err}");
            return None;
        }
        Some(file)
    })
    .await
    .unwrap_or(None);

    NetfilterLockGuard {
        _async_guard: async_guard,
        #[cfg(unix)]
        _lock_file: lock_file,
    }
}

/// Синхронный вариант захвата единого netfilter-лока (для sync-функций вроде `apply_adguard_iptables`).
/// Безопасен при случайном вызове из многопоточного Tokio runtime (`block_in_place`).
#[cfg(any(target_os = "linux", test))]
pub fn acquire_netfilter_lock_blocking() -> NetfilterLockGuard {
    let mutex = NETFILTER_ASYNC_LOCK.get_or_init(|| tokio::sync::Mutex::new(()));
    let async_guard = match tokio::runtime::Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(|| mutex.blocking_lock())
        }
        _ => mutex.blocking_lock(),
    };

    #[cfg(unix)]
    let lock_file = {
        use std::os::unix::fs::OpenOptionsExt;
        use std::os::unix::io::AsRawFd;
        std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .mode(0o600)
            .open("/tmp/xkeen-netfilter.lock")
            .ok()
            .and_then(|file| {
                let fd = file.as_raw_fd();
                loop {
                    let rc = unsafe { libc::flock(fd, libc::LOCK_EX) };
                    if rc == 0 {
                        return Some(file);
                    }
                    let err = std::io::Error::last_os_error();
                    if err.raw_os_error() != Some(libc::EINTR) {
                        return None;
                    }
                }
            })
    };

    NetfilterLockGuard {
        _async_guard: async_guard,
        #[cfg(unix)]
        _lock_file: lock_file,
    }
}

#[cfg(unix)]
fn ensure_private_dir(path: &std::path::Path) -> bool {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};

    let current_uid = unsafe { libc::geteuid() };
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return false;
            }
            if meta.uid() != current_uid {
                return false;
            }
            if (meta.mode() & 0o777) != 0o700 {
                if std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).is_err() {
                    return false;
                }
            }
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() && std::fs::create_dir_all(parent).is_err() {
                    return false;
                }
            }
            if std::fs::DirBuilder::new().mode(0o700).create(path).is_err() {
                return false;
            }
            match std::fs::symlink_metadata(path) {
                Ok(meta) => {
                    !meta.file_type().is_symlink()
                        && meta.is_dir()
                        && meta.uid() == current_uid
                        && (meta.mode() & 0o777) == 0o700
                }
                Err(_) => false,
            }
        }
        Err(_) => false,
    }
}

/// Возвращает приватный каталог runtime (`/opt/var/run/xkeen-route` с правами `0700`,
/// владелец root, не симлинк; при недоступности — `/tmp/xkeen-route-run` `0700`).
pub fn private_runtime_dir() -> std::path::PathBuf {
    #[cfg(unix)]
    {
        let primary = std::path::Path::new("/opt/var/run/xkeen-route");
        if ensure_private_dir(primary) {
            return primary.to_path_buf();
        }
        let fallback = std::path::Path::new("/tmp/xkeen-route-run");
        if ensure_private_dir(fallback) {
            return fallback.to_path_buf();
        }
        let tmp = std::env::temp_dir().join("xkeen-route-run");
        let _ = ensure_private_dir(&tmp);
        tmp
    }
    #[cfg(not(unix))]
    {
        let tmp = std::env::temp_dir().join("xkeen-route-run");
        let _ = std::fs::create_dir_all(&tmp);
        tmp
    }
}

/// Единый детект поддержки `-w` (без числового аргумента!) для `iptables v1.4.21` на KeeneticOS (AUDIT-013).
pub fn iptables_wait_arg() -> Option<&'static str> {
    static WAIT_ARG: OnceLock<Option<&'static str>> = OnceLock::new();
    *WAIT_ARG.get_or_init(|| {
        #[cfg(target_os = "linux")]
        {
            let ok = std::process::Command::new("iptables")
                .args(["-w", "-L", "-n"])
                .output()
                .map(|out| {
                    if out.status.success() {
                        return true;
                    }
                    let stderr = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
                    !stderr.contains("unknown")
                        && !stderr.contains("unrecognized")
                        && !stderr.contains("invalid")
                        && (stderr.contains("permission denied")
                            || stderr.contains("must be root")
                            || stderr.contains("operation not permitted"))
                })
                .unwrap_or(false);
            if ok { Some("-w") } else { None }
        }
        #[cfg(not(target_os = "linux"))]
        {
            Some("-w")
        }
    })
}

/// Возвращает префикс команды `iptables -w` или `iptables` в зависимости от поддержки ядром.
pub fn iptables_cmd_str() -> &'static str {
    if iptables_wait_arg().is_some() {
        "iptables -w"
    } else {
        "iptables"
    }
}

/// Выполняет `iptables` с единым `-w` (без числового аргумента) и возвращает ошибку при ненулевом коде возврата.
#[cfg(target_os = "linux")]
pub fn run_iptables(args: &[&str]) -> Result<std::process::Output, String> {
    let mut cmd = std::process::Command::new("iptables");
    if iptables_wait_arg().is_some() {
        cmd.arg("-w");
    }
    cmd.args(args);
    let out = cmd.output().map_err(|e| format!("Ошибка запуска iptables {}: {e}", args.join(" ")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!(
            "iptables {} завершился с кодом {}: {}",
            args.join(" "),
            out.status.code().unwrap_or(-1),
            stderr
        ));
    }
    Ok(out)
}

/// Выполняет `iptables` с единым `-w` и возвращает `true` при коде 0 (для `-C` проверок и очистки).
#[cfg(target_os = "linux")]
pub fn run_iptables_ok(args: &[&str]) -> bool {
    run_iptables(args).is_ok()
}

/// Выполняет `ip6tables` с единым `-w` (если поддерживается) и возвращает `true` при коде 0.
#[cfg(target_os = "linux")]
pub fn run_ip6tables_ok(args: &[&str]) -> bool {
    let mut cmd = std::process::Command::new("ip6tables");
    if iptables_wait_arg().is_some() {
        cmd.arg("-w");
    }
    cmd.args(args);
    cmd.output().map(|o| o.status.success()).unwrap_or(false)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub cmdline: String,
    pub user: String,
    pub state: String,
    pub cpu_percent: f64,
    pub mem_percent: f64,
    pub mem_rss_kb: u64,
    pub threads: u32,
    pub category: String, // "xkeen", "zapret", "keenetic", "system"
    pub protected: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CpuCoreUsage {
    pub core_id: usize,
    pub usage_percent: f64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SystemResources {
    pub cpu_total_percent: f64,
    pub cpu_cores: Vec<CpuCoreUsage>,
    pub memory_total_kb: u64,
    pub memory_used_kb: u64,
    pub memory_free_kb: u64,
    pub memory_buffers_kb: u64,
    pub memory_cached_kb: u64,
    pub memory_available_kb: u64,
    pub memory_percent: f64,
    pub swap_total_kb: u64,
    pub swap_used_kb: u64,
    pub load_avg_1m: f64,
    pub load_avg_5m: f64,
    pub load_avg_15m: f64,
    pub uptime_seconds: u64,
    pub tasks_total: usize,
    pub tasks_running: usize,
    pub tasks_sleeping: usize,
    pub tasks_stopped: usize,
    pub tasks_zombie: usize,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TaskManagerSnapshot {
    pub resources: SystemResources,
    pub processes: Vec<ProcessInfo>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ProcessMemoryInfo {
    pub name: String,
    pub display_name: String,
    pub pid: Option<u32>,
    pub rss_bytes: u64,
    pub rss_mb: f64,
    pub running: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct StackMemoryInfo {
    pub total_stack_rss_mb: f64,
    #[serde(default)]
    pub external_services_rss_mb: f64,
    pub keenetic_free_mb: f64,
    pub keenetic_total_mb: f64,
    pub keenetic_available_mb: f64,
    pub processes: Vec<ProcessMemoryInfo>,
}

#[derive(Debug, serde::Deserialize)]
pub struct KillRequest {
    pub pid: u32,
    #[serde(default)]
    pub signal: Option<String>,
}

#[cfg(target_os = "linux")]
struct CpuSample {
    timestamp: Instant,
    total_cpu_time: u64,
    work_cpu_time: u64,
    core_cpu_times: Vec<(u64, u64)>, // (work, total)
    proc_times: HashMap<u32, u64>,   // pid -> utime + stime
}

#[cfg(target_os = "linux")]
static TRACKER: Mutex<Option<CpuSample>> = Mutex::new(None);

#[cfg(target_os = "linux")]
pub fn detect_category(name: &str, cmdline: &str) -> &'static str {
    let name_lower = name.to_lowercase();
    let cmd_lower = cmdline.to_lowercase();
    if name_lower == "mihomo"
        || name_lower == "xkeen-route"
        || cmd_lower.contains("mihomo")
        || cmd_lower.contains("xkeen-route")
    {
        "xkeen"
    } else if name_lower == "nfqws"
        || name_lower == "nfqws2"
        || name_lower == "tpws"
        || cmd_lower.contains("nfqws")
        || cmd_lower.contains("nfqws2")
        || cmd_lower.contains("tpws")
    {
        "zapret"
    } else if name_lower == "ndm"
        || name_lower == "ndns"
        || name_lower == "dropbear"
        || name_lower == "hostapd"
        || name_lower == "wpa_supplicant"
        || name_lower == "dnsmasq"
        || name_lower.starts_with("ndm")
        || cmd_lower.contains("/opt/sbin/ndm")
        || cmd_lower.contains("/usr/sbin/ndm")
    {
        "keenetic"
    } else {
        "system"
    }
}

#[cfg(any(target_os = "linux", test))]
pub const PROTECTED_PROCESSES: &[&str] = &[
    "ndm", "ndns", "ndnproxy", "dnsmasq", "hostapd", "wpa_supplicant",
    "dropbear", "sshd", "udhcpc", "pppd", "netifd",
    "init", "systemd", "procd", "kthreadd", "xkeen-route",
    "cron", "crond", "mihomo", "transmissiond", "nfqws", "nfqws2",
];

#[cfg(any(target_os = "linux", test))]
pub fn is_protected(pid: u32, name: &str) -> bool {
    if pid <= 2 || pid == std::process::id() {
        return true;
    }
    let n = name.to_lowercase();
    PROTECTED_PROCESSES.iter().any(|&p| n == p || n.starts_with(p))
}

/// Получение полного снимка диспетчера задач (ресурсы + процессы)
pub async fn get_task_manager_snapshot() -> TaskManagerSnapshot {
    #[cfg(target_os = "linux")]
    {
        tokio::task::spawn_blocking(collect_linux_snapshot)
            .await
            .unwrap_or_else(|_| mock_snapshot())
    }
    #[cfg(not(target_os = "linux"))]
    {
        mock_snapshot()
    }
}

#[cfg(target_os = "linux")]
fn collect_linux_snapshot() -> TaskManagerSnapshot {
    let now = Instant::now();

    // 1. /proc/stat -> CPU общий и per-core
    let mut current_total_work = 0u64;
    let mut current_total_all = 0u64;
    let mut current_cores: Vec<(u64, u64)> = Vec::new();

    if let Ok(stat_content) = std::fs::read_to_string("/proc/stat") {
        for line in stat_content.lines() {
            if line.starts_with("cpu ") {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 5 {
                    let user: u64 = parts[1].parse().unwrap_or(0);
                    let nice: u64 = parts[2].parse().unwrap_or(0);
                    let system: u64 = parts[3].parse().unwrap_or(0);
                    let idle: u64 = parts[4].parse().unwrap_or(0);
                    let iowait: u64 = parts.get(5).and_then(|s| s.parse().ok()).unwrap_or(0);
                    let irq: u64 = parts.get(6).and_then(|s| s.parse().ok()).unwrap_or(0);
                    let softirq: u64 = parts.get(7).and_then(|s| s.parse().ok()).unwrap_or(0);
                    let steal: u64 = parts.get(8).and_then(|s| s.parse().ok()).unwrap_or(0);

                    let work = user + nice + system + irq + softirq + steal;
                    let total = work + idle + iowait;
                    current_total_work = work;
                    current_total_all = total;
                }
            } else if line.starts_with("cpu") {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 5 && parts[0].chars().skip(3).all(|c| c.is_ascii_digit()) {
                    let user: u64 = parts[1].parse().unwrap_or(0);
                    let nice: u64 = parts[2].parse().unwrap_or(0);
                    let system: u64 = parts[3].parse().unwrap_or(0);
                    let idle: u64 = parts[4].parse().unwrap_or(0);
                    let iowait: u64 = parts.get(5).and_then(|s| s.parse().ok()).unwrap_or(0);
                    let irq: u64 = parts.get(6).and_then(|s| s.parse().ok()).unwrap_or(0);
                    let softirq: u64 = parts.get(7).and_then(|s| s.parse().ok()).unwrap_or(0);
                    let steal: u64 = parts.get(8).and_then(|s| s.parse().ok()).unwrap_or(0);

                    let work = user + nice + system + irq + softirq + steal;
                    let total = work + idle + iowait;
                    current_cores.push((work, total));
                }
            }
        }
    }

    // 2. /proc/meminfo
    let mut mem_total_kb = 0u64;
    let mut mem_free_kb = 0u64;
    let mut mem_available_kb = 0u64;
    let mut mem_buffers_kb = 0u64;
    let mut mem_cached_kb = 0u64;
    let mut swap_total_kb = 0u64;
    let mut swap_free_kb = 0u64;

    if let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") {
        for line in meminfo.lines() {
            if let Some((k, v)) = line.split_once(':') {
                let num: u64 = v
                    .trim()
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                match k.trim() {
                    "MemTotal" => mem_total_kb = num,
                    "MemFree" => mem_free_kb = num,
                    "MemAvailable" => mem_available_kb = num,
                    "Buffers" => mem_buffers_kb = num,
                    "Cached" => mem_cached_kb = num,
                    "SwapTotal" => swap_total_kb = num,
                    "SwapFree" => swap_free_kb = num,
                    _ => {}
                }
            }
        }
    }

    let mem_used_kb = if mem_available_kb > 0 && mem_available_kb <= mem_total_kb {
        mem_total_kb - mem_available_kb
    } else if mem_total_kb >= (mem_free_kb + mem_buffers_kb + mem_cached_kb) {
        mem_total_kb - mem_free_kb - mem_buffers_kb - mem_cached_kb
    } else {
        mem_total_kb.saturating_sub(mem_free_kb)
    };
    let swap_used_kb = swap_total_kb.saturating_sub(swap_free_kb);
    let mem_percent = if mem_total_kb > 0 {
        ((mem_used_kb as f64 / mem_total_kb as f64) * 1000.0).round() / 10.0
    } else {
        0.0
    };

    // 3. /proc/loadavg
    let mut load_1m = 0.0;
    let mut load_5m = 0.0;
    let mut load_15m = 0.0;
    if let Ok(loadavg) = std::fs::read_to_string("/proc/loadavg") {
        let parts: Vec<&str> = loadavg.split_whitespace().collect();
        if parts.len() >= 3 {
            load_1m = parts[0].parse().unwrap_or(0.0);
            load_5m = parts[1].parse().unwrap_or(0.0);
            load_15m = parts[2].parse().unwrap_or(0.0);
        }
    }

    // 4. /proc/uptime
    let mut uptime_secs = 0u64;
    if let Ok(uptime) = std::fs::read_to_string("/proc/uptime") {
        if let Some(first) = uptime.split_whitespace().next() {
            uptime_secs = first.parse::<f64>().map(|v| v as u64).unwrap_or(0);
        }
    }

    // 5. Чтение /proc/[pid]
    let mut raw_procs = Vec::new();
    let mut current_proc_times: HashMap<u32, u64> = HashMap::new();
    let mut tasks_running = 0;
    let mut tasks_sleeping = 0;
    let mut tasks_stopped = 0;
    let mut tasks_zombie = 0;

    if let Ok(entries) = std::fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let file_name = match path.file_name().and_then(|n| n.to_str()) {
                Some(n) => n,
                None => continue,
            };
            let pid: u32 = match file_name.parse() {
                Ok(p) => p,
                Err(_) => continue,
            };

            // Читаем /proc/[pid]/stat
            let stat_path = path.join("stat");
            let stat_content = match std::fs::read_to_string(&stat_path) {
                Ok(c) => c,
                Err(_) => continue,
            };

            let rparen = match stat_content.rfind(')') {
                Some(p) => p,
                None => continue,
            };
            let lparen = match stat_content.find('(') {
                Some(p) => p,
                None => continue,
            };

            let comm = &stat_content[lparen + 1..rparen];
            let rest = &stat_content[rparen + 1..];
            let fields: Vec<&str> = rest.split_whitespace().collect();
            if fields.len() < 18 {
                continue;
            }

            let state_str = fields[0].to_string();
            match state_str.as_str() {
                "R" => tasks_running += 1,
                "S" | "D" | "I" => tasks_sleeping += 1,
                "T" | "t" => tasks_stopped += 1,
                "Z" => tasks_zombie += 1,
                _ => tasks_sleeping += 1,
            }

            let ppid: u32 = fields[1].parse().unwrap_or(0);
            let utime: u64 = fields[11].parse().unwrap_or(0);
            let stime: u64 = fields[12].parse().unwrap_or(0);
            let threads: u32 = fields[17].parse().unwrap_or(1);
            let proc_ticks = utime + stime;
            current_proc_times.insert(pid, proc_ticks);

            // Читаем cmdline
            let cmdline_path = path.join("cmdline");
            let cmdline = match std::fs::read(&cmdline_path) {
                Ok(bytes) => {
                    let clean = bytes
                        .into_iter()
                        .map(|b| if b == 0 { b' ' } else { b })
                        .collect::<Vec<u8>>();
                    String::from_utf8_lossy(&clean).trim().to_string()
                }
                Err(_) => String::new(),
            };
            let display_cmd = if cmdline.is_empty() {
                format!("[{}]", comm)
            } else {
                cmdline
            };

            // Читаем /proc/[pid]/status для RSS и Uid
            let mut rss_kb = 0u64;
            let mut user = "root".to_string();
            let status_path = path.join("status");
            if let Ok(status) = std::fs::read_to_string(&status_path) {
                for line in status.lines() {
                    if line.starts_with("VmRSS:") {
                        let parts: Vec<&str> = line.split_whitespace().collect();
                        if parts.len() >= 2 {
                            rss_kb = parts[1].parse().unwrap_or(0);
                        }
                    } else if line.starts_with("Uid:") {
                        let parts: Vec<&str> = line.split_whitespace().collect();
                        if parts.len() >= 2 {
                            if let Ok(uid) = parts[1].parse::<u32>() {
                                user = match uid {
                                    0 => "root".to_string(),
                                    65534 => "nobody".to_string(),
                                    _ => format!("{}", uid),
                                };
                            }
                        }
                    }
                }
            }

            let category = detect_category(comm, &display_cmd).to_string();
            let protected = is_protected(pid, comm);

            raw_procs.push((
                pid,
                ppid,
                comm.to_string(),
                display_cmd,
                user,
                state_str,
                rss_kb,
                threads,
                category,
                protected,
                proc_ticks,
            ));
        }
    }

    // 6. Вычисление дельт CPU между текущим и прошлым сэмплом
    let mut cpu_total_percent = 0.0;
    let mut core_usages: Vec<CpuCoreUsage> = Vec::new();
    let num_cores = current_cores.len().max(1) as f64;

    let mut guard = TRACKER.lock().unwrap_or_else(|e| e.into_inner());
    let mut proc_cpu_map: HashMap<u32, f64> = HashMap::new();

    if let Some(prev) = guard.as_ref() {
        let elapsed = now.duration_since(prev.timestamp).as_secs_f64();
        if elapsed >= 0.2 {
            let delta_total = current_total_all.saturating_sub(prev.total_cpu_time);
            let delta_work = current_total_work.saturating_sub(prev.work_cpu_time);

            if delta_total > 0 {
                let p = (delta_work as f64 / delta_total as f64) * 100.0;
                cpu_total_percent = (p * 10.0).round() / 10.0;
            }

            // Per-core
            for (idx, &(c_work, c_total)) in current_cores.iter().enumerate() {
                let (prev_work, prev_total) = prev
                    .core_cpu_times
                    .get(idx)
                    .copied()
                    .unwrap_or((c_work, c_total));
                let d_tot = c_total.saturating_sub(prev_total);
                let d_wrk = c_work.saturating_sub(prev_work);
                let pct = if d_tot > 0 {
                    ((d_wrk as f64 / d_tot as f64) * 1000.0).round() / 10.0
                } else {
                    0.0
                };
                core_usages.push(CpuCoreUsage {
                    core_id: idx + 1,
                    usage_percent: pct,
                });
            }

            // Per-process CPU
            if delta_total > 0 {
                for (pid, cur_ticks) in &current_proc_times {
                    let prev_ticks = prev.proc_times.get(pid).copied().unwrap_or(0);
                    let d_proc = cur_ticks.saturating_sub(prev_ticks);
                    if d_proc > 0 {
                        let pct = (d_proc as f64 / delta_total as f64) * 100.0 * num_cores;
                        let rounded = (pct * 10.0).round() / 10.0;
                        proc_cpu_map.insert(*pid, rounded);
                    }
                }
            }
        }
    }

    if core_usages.is_empty() {
        for idx in 0..current_cores.len() {
            core_usages.push(CpuCoreUsage {
                core_id: idx + 1,
                usage_percent: 0.0,
            });
        }
    }

    *guard = Some(CpuSample {
        timestamp: now,
        total_cpu_time: current_total_all,
        work_cpu_time: current_total_work,
        core_cpu_times: current_cores,
        proc_times: current_proc_times,
    });

    let mut processes: Vec<ProcessInfo> = raw_procs
        .into_iter()
        .map(|(pid, ppid, name, cmdline, user, state, rss_kb, threads, category, protected, _)| {
            let cpu_percent = proc_cpu_map.get(&pid).copied().unwrap_or(0.0);
            let mem_percent = if mem_total_kb > 0 {
                ((rss_kb as f64 / mem_total_kb as f64) * 1000.0).round() / 10.0
            } else {
                0.0
            };
            ProcessInfo {
                pid,
                ppid,
                name,
                cmdline,
                user,
                state,
                cpu_percent,
                mem_percent,
                mem_rss_kb: rss_kb,
                threads,
                category,
                protected,
            }
        })
        .collect();

    // Сортировка: сначала по CPU %, затем по RSS
    processes.sort_by(|a, b| {
        b.cpu_percent
            .partial_cmp(&a.cpu_percent)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.mem_rss_kb.cmp(&a.mem_rss_kb))
    });

    let tasks_total = processes.len();

    TaskManagerSnapshot {
        resources: SystemResources {
            cpu_total_percent,
            cpu_cores: core_usages,
            memory_total_kb: mem_total_kb,
            memory_used_kb: mem_used_kb,
            memory_free_kb: mem_free_kb,
            memory_buffers_kb: mem_buffers_kb,
            memory_cached_kb: mem_cached_kb,
            memory_available_kb: mem_available_kb,
            memory_percent: mem_percent,
            swap_total_kb: swap_total_kb,
            swap_used_kb: swap_used_kb,
            load_avg_1m: load_1m,
            load_avg_5m: load_5m,
            load_avg_15m: load_15m,
            uptime_seconds: uptime_secs,
            tasks_total,
            tasks_running,
            tasks_sleeping,
            tasks_stopped,
            tasks_zombie,
        },
        processes,
    }
}

pub fn mock_snapshot() -> TaskManagerSnapshot {
    let procs = vec![
        ProcessInfo {
            pid: 1,
            ppid: 0,
            name: "ndm".to_string(),
            cmdline: "/usr/sbin/ndm".to_string(),
            user: "root".to_string(),
            state: "S".to_string(),
            cpu_percent: 0.8,
            mem_percent: 4.8,
            mem_rss_kb: 24576,
            threads: 14,
            category: "keenetic".to_string(),
            protected: true,
        },
        ProcessInfo {
            pid: 245,
            ppid: 1,
            name: "xkeen-route".to_string(),
            cmdline: "/opt/sbin/xkeen-route --host 0.0.0.0 --port 1001".to_string(),
            user: "root".to_string(),
            state: "S".to_string(),
            cpu_percent: 1.2,
            mem_percent: 1.6,
            mem_rss_kb: 8192,
            threads: 6,
            category: "xkeen".to_string(),
            protected: true,
        },
        ProcessInfo {
            pid: 312,
            ppid: 1,
            name: "mihomo".to_string(),
            cmdline: "/opt/sbin/mihomo -d /opt/etc/mihomo".to_string(),
            user: "root".to_string(),
            state: "S".to_string(),
            cpu_percent: 3.4,
            mem_percent: 34.2,
            mem_rss_kb: 175104,
            threads: 22,
            category: "xkeen".to_string(),
            protected: false,
        },
        ProcessInfo {
            pid: 489,
            ppid: 1,
            name: "nfqws".to_string(),
            cmdline: "/opt/sbin/nfqws --daemon --qnum=200 --filter-tcp=80,443 --hostlist-domains=googlevideo.com,youtube.com --dpi-desync=split2 --dpi-desync-cutoff=d4".to_string(),
            user: "root".to_string(),
            state: "S".to_string(),
            cpu_percent: 0.3,
            mem_percent: 0.8,
            mem_rss_kb: 4096,
            threads: 2,
            category: "zapret".to_string(),
            protected: false,
        },
        ProcessInfo {
            pid: 520,
            ppid: 1,
            name: "dnsmasq".to_string(),
            cmdline: "/usr/sbin/dnsmasq -k --conf-file=/tmp/dnsmasq.conf".to_string(),
            user: "nobody".to_string(),
            state: "S".to_string(),
            cpu_percent: 0.1,
            mem_percent: 0.5,
            mem_rss_kb: 2560,
            threads: 1,
            category: "keenetic".to_string(),
            protected: false,
        },
        ProcessInfo {
            pid: 610,
            ppid: 1,
            name: "dropbear".to_string(),
            cmdline: "/opt/sbin/dropbear -p 222".to_string(),
            user: "root".to_string(),
            state: "S".to_string(),
            cpu_percent: 0.0,
            mem_percent: 0.3,
            mem_rss_kb: 1536,
            threads: 1,
            category: "keenetic".to_string(),
            protected: false,
        },
        ProcessInfo {
            pid: 802,
            ppid: 1,
            name: "cron".to_string(),
            cmdline: "/opt/sbin/cron".to_string(),
            user: "root".to_string(),
            state: "S".to_string(),
            cpu_percent: 0.0,
            mem_percent: 0.2,
            mem_rss_kb: 1024,
            threads: 1,
            category: "system".to_string(),
            protected: false,
        },
    ];

    TaskManagerSnapshot {
        resources: SystemResources {
            cpu_total_percent: 5.8,
            cpu_cores: vec![
                CpuCoreUsage {
                    core_id: 1,
                    usage_percent: 7.2,
                },
                CpuCoreUsage {
                    core_id: 2,
                    usage_percent: 4.4,
                },
            ],
            memory_total_kb: 512000,
            memory_used_kb: 216500,
            memory_free_kb: 45000,
            memory_buffers_kb: 35000,
            memory_cached_kb: 215500,
            memory_available_kb: 295500,
            memory_percent: 42.3,
            swap_total_kb: 0,
            swap_used_kb: 0,
            load_avg_1m: 0.28,
            load_avg_5m: 0.22,
            load_avg_15m: 0.16,
            uptime_seconds: 345600,
            tasks_total: procs.len(),
            tasks_running: 1,
            tasks_sleeping: procs.len() - 1,
            tasks_stopped: 0,
            tasks_zombie: 0,
        },
        processes: procs,
    }
}

pub async fn kill_process_by_pid(pid: u32, signal: Option<&str>) -> Result<String, String> {
    if pid <= 2 {
        return Err("Запрещено: системные процессы ядра/init (PID <= 2) защищены от завершения".into());
    }
    if pid == std::process::id() {
        return Err("Запрещено: нельзя завершить процесс веб-панели".into());
    }

    #[cfg(target_os = "linux")]
    {
        let pid_path = format!("/proc/{}", pid);
        if !std::path::Path::new(&pid_path).exists() {
            return Err(format!("Процесс с PID {} не найден", pid));
        }

        if let Ok(comm) = std::fs::read_to_string(format!("/proc/{}/comm", pid)) {
            let comm_trim = comm.trim().to_lowercase();
            if is_protected(pid, &comm_trim) {
                return Err(format!("Запрещено: процесс '{}' (PID {}) является критически важным компонентом KeeneticOS/сети и защищён от завершения", comm.trim(), pid));
            }
        }

        if let Ok(cmdline_raw) = std::fs::read(format!("/proc/{}/cmdline", pid)) {
            let cmdline = String::from_utf8_lossy(&cmdline_raw).replace('\0', " ").to_lowercase();
            for &p in PROTECTED_PROCESSES {
                if cmdline.contains(&format!("/{p}")) || cmdline.starts_with(p) || cmdline.contains(&format!(" {p}")) {
                    return Err(format!("Запрещено: процесс (PID {}) относится к защищённой службе '{}' и не может быть завершён", pid, p));
                }
            }
        }

        // Проверяем PPID: запрещаем завершать демоны init (PPID <= 1)
        if let Ok(stat) = std::fs::read_to_string(format!("/proc/{}/stat", pid)) {
            if let Some(close_paren) = stat.rfind(')') {
                let rest = stat[close_paren + 1..].trim();
                let fields: Vec<&str> = rest.split_whitespace().collect();
                if let Some(ppid_str) = fields.get(1) {
                    if let Ok(ppid) = ppid_str.parse::<u32>() {
                        if ppid <= 1 && pid != std::process::id() {
                            return Err(format!("Запрещено: процесс PID {} является прямым системным потомком init (PPID {})", pid, ppid));
                        }
                    }
                }
            }
        }

        // FE-04: Поддержка SIGKILL (-9) при явном запросе из UI для зависших процессов
        let sig_flag = match signal {
            Some("KILL") | Some("-9") | Some("9") => "-9",
            _ => "-15",
        };

        let output = tokio::process::Command::new("kill")
            .arg(sig_flag)
            .arg(pid.to_string())
            .output()
            .await
            .map_err(|e| format!("Ошибка вызова kill: {e}"))?;

        if output.status.success() {
            Ok(format!("Сигнал {} успешно отправлен процессу PID {}", sig_flag, pid))
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Err(format!("Команда kill завершилась с ошибкой: {}", stderr.trim()))
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        let sig = signal.unwrap_or("-15");
        Ok(format!("(Симуляция) Сигнал {sig} успешно отправлен процессу PID {pid}"))
    }
}

/// Проверяет, запущен ли процесс с указанным PID и соответствует ли имя/бинарник ожидаемому (Z-08)
#[cfg(any(target_os = "linux", test))]
pub fn is_process_running_match(pid: u32, expected_name: &str) -> bool {
    if pid <= 1 {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        let exp = expected_name.to_lowercase();
        // 1. Проверяем /proc/<pid>/comm
        if let Ok(comm) = std::fs::read_to_string(format!("/proc/{}/comm", pid)) {
            let c = comm.trim().to_lowercase();
            if c == exp || c.starts_with(&exp) {
                return true;
            }
        }
        // 2. Проверяем /proc/<pid>/exe (симлинк на бинарник)
        if let Ok(exe_link) = std::fs::read_link(format!("/proc/{}/exe", pid)) {
            let exe_str = exe_link.to_string_lossy().to_lowercase();
            if exe_str.ends_with(&exp) || exe_str.contains(&format!("/{exp}")) {
                return true;
            }
        }
        // 3. Проверяем /proc/<pid>/cmdline
        if let Ok(cmdline_raw) = std::fs::read(format!("/proc/{}/cmdline", pid)) {
            let cmdline = String::from_utf8_lossy(&cmdline_raw).replace('\0', " ").to_lowercase();
            if cmdline.contains(&exp) {
                return true;
            }
        }
        false
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (pid, expected_name);
        true
    }
}

/// Проверяет, запущен ли в системе процесс с указанным именем (comm, exe или cmdline)
pub fn is_process_running(expected_name: &str) -> bool {
    #[cfg(target_os = "linux")]
    {
        let exp = expected_name.to_lowercase();
        if let Ok(entries) = std::fs::read_dir("/proc") {
            for entry in entries.flatten() {
                if let Ok(file_type) = entry.file_type() {
                    if !file_type.is_dir() {
                        continue;
                    }
                }
                let file_name = entry.file_name();
                let pid_str = file_name.to_string_lossy();
                let pid: u32 = match pid_str.parse() {
                    Ok(p) => p,
                    Err(_) => continue,
                };
                if is_process_running_match(pid, &exp) {
                    return true;
                }
            }
        }
        false
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = expected_name;
        true
    }
}

/// Проверяет совпадение имени процесса с учетом ограничения длины TASK_COMM_LEN в Linux (15 символов)
/// и резервной проверки строки аргументов cmdline.
#[cfg(any(target_os = "linux", test))]
pub fn matches_target_needle(comm_trim: &str, pid: u32, needle: &str, cmdline: Option<&str>) -> bool {
    let comm_lower = comm_trim.to_lowercase();
    let needle_lower = needle.to_lowercase();
    if comm_lower == needle_lower {
        return true;
    }
    if needle == "xkeen-route" && (comm_lower.contains("xkeen-route") || pid == std::process::id()) {
        return true;
    }
    // Ограничение Linux TASK_COMM_LEN: в /proc/<pid>/comm помещается максимум 15 символов.
    // Например, transmission-daemon (19 символов) усекается ядром Linux до transmission-da.
    if comm_lower.len() >= 14 && needle_lower.starts_with(&comm_lower) {
        return true;
    }
    if let Some(cmd) = cmdline {
        let argv0 = cmd.split_whitespace().next().unwrap_or("");
        let argv0_base = argv0.rsplit('/').next().unwrap_or(argv0).to_ascii_lowercase();
        if argv0_base == needle_lower {
            return true;
        }
    }
    false
}

/// Замер физической оперативной памяти (RSS) ключевых процессов стека (Mihomo, XRoute, AdGuard Home, Zapret, SMB, Transmission)
/// и свободной памяти KeeneticOS.
pub fn get_stack_memory_info() -> StackMemoryInfo {
    #[cfg(target_os = "linux")]
    {
        // 1. Читаем /proc/meminfo через read_meminfo() (возвращает значения уже в МБ: ram_total_mb, ram_free_mb, swap_total_mb, swap_free_mb)
        let (ram_total_mb, ram_free_mb, _swap_total_mb, _swap_free_mb) = read_meminfo();
        let keenetic_total_mb = ram_total_mb as f64;
        let keenetic_free_mb = ram_free_mb as f64;
        let keenetic_available_mb = ram_free_mb as f64;

        // 2. Сканируем /proc на целевые процессы
        struct TargetDef {
            needle: &'static str,
            display: &'static str,
            is_optional: bool,
        }

        let targets = [
            TargetDef { needle: "mihomo", display: "Mihomo (Ядро)", is_optional: false },
            TargetDef { needle: "xkeen-route", display: "XKeen Route (Панель)", is_optional: false },
            TargetDef { needle: "AdGuardHome", display: "AdGuard Home", is_optional: false },
            TargetDef { needle: "nfqws2", display: "Zapret (nfqws2)", is_optional: false },
            TargetDef { needle: "nfqws", display: "Zapret (nfqws)", is_optional: false },
            TargetDef { needle: "smbd", display: "Samba (smbd)", is_optional: true },
            TargetDef { needle: "transmission-daemon", display: "Transmission", is_optional: true },
            TargetDef { needle: "torrserver", display: "TorrServer", is_optional: true },
        ];

        let mut found_map: HashMap<&'static str, (u32, u64)> = HashMap::new(); // needle -> (pid, rss_kb)

        if let Ok(entries) = std::fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() { continue; }
                let file_name = match path.file_name().and_then(|n| n.to_str()) {
                    Some(n) => n,
                    None => continue,
                };
                let pid: u32 = match file_name.parse() {
                    Ok(p) => p,
                    Err(_) => continue,
                };

                let comm = std::fs::read_to_string(path.join("comm")).unwrap_or_default();
                let comm_trim = comm.trim();
                let cmdline = std::fs::read(path.join("cmdline"))
                    .ok()
                    .map(|b| String::from_utf8_lossy(&b).replace('\0', " "));

                for t in &targets {
                    if matches_target_needle(comm_trim, pid, t.needle, cmdline.as_deref()) {
                        let mut rss_kb = 0u64;
                        if let Ok(status) = std::fs::read_to_string(path.join("status")) {
                            for line in status.lines() {
                                if line.starts_with("VmRSS:") {
                                    if let Some(val) = line.split_whitespace().nth(1).and_then(|s| s.parse().ok()) {
                                        rss_kb = val;
                                        break;
                                    }
                                }
                            }
                        }
                        found_map.entry(t.needle).and_modify(|(_, existing_rss)| *existing_rss += rss_kb).or_insert((pid, rss_kb));
                    }
                }
            }
        }

        let mut processes = Vec::new();
        let mut total_rss_kb = 0u64;

        // Mihomo
        let (m_pid, m_rss) = found_map.get("mihomo").copied().unwrap_or((0, 0));
        let m_running = m_pid > 0 || m_rss > 0;
        total_rss_kb += m_rss;
        processes.push(ProcessMemoryInfo {
            name: "mihomo".to_string(),
            display_name: "Mihomo (Ядро)".to_string(),
            pid: if m_pid > 0 { Some(m_pid) } else { None },
            rss_bytes: m_rss * 1024,
            rss_mb: ((m_rss as f64) / 1024.0 * 10.0).round() / 10.0,
            running: m_running,
        });

        // XKeen Route
        let (xr_pid, xr_rss) = found_map.get("xkeen-route").copied().unwrap_or((std::process::id(), 0));
        total_rss_kb += xr_rss;
        processes.push(ProcessMemoryInfo {
            name: "xkeen-route".to_string(),
            display_name: "XKeen Route (Панель)".to_string(),
            pid: Some(xr_pid),
            rss_bytes: xr_rss * 1024,
            rss_mb: ((xr_rss as f64) / 1024.0 * 10.0).round() / 10.0,
            running: true,
        });

        // AdGuard Home (в Lite не отображаем неиспользуемый выключенный демон)
        let (agh_pid, agh_rss) = found_map.get("AdGuardHome").copied().unwrap_or((0, 0));
        let agh_running = agh_pid > 0 || agh_rss > 0;
        if !is_lite_edition() || agh_running {
            total_rss_kb += agh_rss;
            processes.push(ProcessMemoryInfo {
                name: "AdGuardHome".to_string(),
                display_name: "AdGuard Home".to_string(),
                pid: if agh_pid > 0 { Some(agh_pid) } else { None },
                rss_bytes: agh_rss * 1024,
                rss_mb: ((agh_rss as f64) / 1024.0 * 10.0).round() / 10.0,
                running: agh_running,
            });
        }

        // Zapret
        let (z_pid, z_rss, z_name, z_display) = if let Some(&(pid, rss)) = found_map.get("nfqws2") {
            (pid, rss, "nfqws2", "Zapret 2 (nfqws2)")
        } else if let Some(&(pid, rss)) = found_map.get("nfqws") {
            (pid, rss, "nfqws", "Zapret (nfqws)")
        } else {
            (0, 0, "nfqws2", "Zapret (DPI)")
        };
        let z_running = z_pid > 0 || z_rss > 0;
        total_rss_kb += z_rss;
        processes.push(ProcessMemoryInfo {
            name: z_name.to_string(),
            display_name: z_display.to_string(),
            pid: if z_pid > 0 { Some(z_pid) } else { None },
            rss_bytes: z_rss * 1024,
            rss_mb: ((z_rss as f64) / 1024.0 * 10.0).round() / 10.0,
            running: z_running,
        });

        let mut external_rss_kb = 0u64;

        // smbd (если обнаружен)
        if let Some(&(smb_pid, smb_rss)) = found_map.get("smbd") {
            total_rss_kb += smb_rss;
            external_rss_kb += smb_rss;
            processes.push(ProcessMemoryInfo {
                name: "smbd".to_string(),
                display_name: "Samba (smbd)".to_string(),
                pid: Some(smb_pid),
                rss_bytes: smb_rss * 1024,
                rss_mb: ((smb_rss as f64) / 1024.0 * 10.0).round() / 10.0,
                running: true,
            });
        }

        // transmission-daemon (если обнаружен)
        if let Some(&(tr_pid, tr_rss)) = found_map.get("transmission-daemon") {
            total_rss_kb += tr_rss;
            external_rss_kb += tr_rss;
            processes.push(ProcessMemoryInfo {
                name: "transmission-daemon".to_string(),
                display_name: "Transmission".to_string(),
                pid: Some(tr_pid),
                rss_bytes: tr_rss * 1024,
                rss_mb: ((tr_rss as f64) / 1024.0 * 10.0).round() / 10.0,
                running: true,
            });
        }

        // TorrServer (если запущен или установлен /opt/bin/torrserver)
        if let Some(&(ts_pid, ts_rss)) = found_map.get("torrserver") {
            total_rss_kb += ts_rss;
            external_rss_kb += ts_rss;
            processes.push(ProcessMemoryInfo {
                name: "torrserver".to_string(),
                display_name: "TorrServer".to_string(),
                pid: Some(ts_pid),
                rss_bytes: ts_rss * 1024,
                rss_mb: ((ts_rss as f64) / 1024.0 * 10.0).round() / 10.0,
                running: true,
            });
        } else if std::path::Path::new("/opt/bin/torrserver").exists() {
            processes.push(ProcessMemoryInfo {
                name: "torrserver".to_string(),
                display_name: "TorrServer".to_string(),
                pid: None,
                rss_bytes: 0,
                rss_mb: 0.0,
                running: false,
            });
        }

        let total_stack_rss_mb = ((total_rss_kb as f64) / 1024.0 * 10.0).round() / 10.0;
        let external_services_rss_mb = ((external_rss_kb as f64) / 1024.0 * 10.0).round() / 10.0;

        StackMemoryInfo {
            total_stack_rss_mb,
            external_services_rss_mb,
            keenetic_free_mb,
            keenetic_total_mb,
            keenetic_available_mb,
            processes,
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        StackMemoryInfo {
            total_stack_rss_mb: 66.5,
            external_services_rss_mb: 0.0,
            keenetic_free_mb: 284.5,
            keenetic_total_mb: 512.0,
            keenetic_available_mb: 310.0,
            processes: vec![
                ProcessMemoryInfo {
                    name: "mihomo".to_string(),
                    display_name: "Mihomo (Ядро)".to_string(),
                    pid: Some(1042),
                    rss_bytes: 25375744,
                    rss_mb: 24.2,
                    running: true,
                },
                ProcessMemoryInfo {
                    name: "xkeen-route".to_string(),
                    display_name: "XKeen Route (Панель)".to_string(),
                    pid: Some(std::process::id()),
                    rss_bytes: 19398656,
                    rss_mb: 18.5,
                    running: true,
                },
                ProcessMemoryInfo {
                    name: "AdGuardHome".to_string(),
                    display_name: "AdGuard Home".to_string(),
                    pid: Some(2150),
                    rss_bytes: 20761804,
                    rss_mb: 19.8,
                    running: true,
                },
                ProcessMemoryInfo {
                    name: "nfqws2".to_string(),
                    display_name: "Zapret 2 (nfqws2)".to_string(),
                    pid: Some(3021),
                    rss_bytes: 4194304,
                    rss_mb: 4.0,
                    running: true,
                },
            ],
        }
    }
}


// ============================================================================
// Системная логика «Swap в 1 клик» (Keenetic / Entware)
// ============================================================================

pub const SWAP_FILE_PATH: &str = "/opt/swapfile";
#[cfg(target_os = "linux")]
pub const INIT_SCRIPT_PATH: &str = "/opt/etc/init.d/S01swap";
pub const SAFETY_MARGIN_MB: u64 = 300;
#[cfg(target_os = "linux")]
pub const TARGET_SWAPPINESS: u32 = 10;
pub const ALLOWED_SWAP_SIZES_MB: [u64; 3] = [256, 512, 1024];

#[cfg(any(target_os = "linux", test))]
pub const INIT_SCRIPT_CONTENT: &str = r#"#!/bin/sh
case "$1" in
  start)
    [ -f /opt/swapfile ] && swapon /opt/swapfile && sysctl -w vm.swappiness=10 >/dev/null 2>&1
    ;;
  stop)
    swapoff /opt/swapfile 2>/dev/null
    ;;
  *)
    echo "Usage: $0 {start|stop}"
    exit 1
    ;;
esac
exit 0
"#;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct SwapStatus {
    pub swap_supported: bool,
    pub swap_active: bool,
    pub swap_total_mb: u64,
    pub swap_used_mb: u64,
    pub swap_free_mb: u64,
    pub swap_file_exists: bool,
    pub swap_file_path: String,
    pub swappiness: u32,
    pub opt_disk_free_mb: u64,
    pub opt_disk_total_mb: u64,
    pub ram_total_mb: u64,
    pub ram_free_mb: u64,
    pub recommend_swap: bool,
}

/// Читает `/proc/meminfo` и возвращает:
/// `(ram_total_mb, ram_free_mb, swap_total_mb, swap_free_mb)`
pub fn read_meminfo() -> (u64, u64, u64, u64) {
    #[cfg(target_os = "linux")]
    {
        parse_meminfo_str(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default())
    }
    #[cfg(not(target_os = "linux"))]
    {
        (256, 64, 0, 0)
    }
}

#[cfg(any(target_os = "linux", test))]
pub fn parse_meminfo_str(content: &str) -> (u64, u64, u64, u64) {
    let mut mem_total_kb = 0u64;
    let mut mem_free_kb = 0u64;
    let mut mem_available_kb = None;
    let mut swap_total_kb = 0u64;
    let mut swap_free_kb = 0u64;

    for line in content.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        let val = parts[1].parse::<u64>().unwrap_or(0);
        match parts[0] {
            "MemTotal:" => mem_total_kb = val,
            "MemFree:" => mem_free_kb = val,
            "MemAvailable:" => mem_available_kb = Some(val),
            "SwapTotal:" => swap_total_kb = val,
            "SwapFree:" => swap_free_kb = val,
            _ => {}
        }
    }

    let effective_free_kb = mem_available_kb.unwrap_or(mem_free_kb);
    (
        mem_total_kb / 1024,
        effective_free_kb / 1024,
        swap_total_kb / 1024,
        swap_free_kb / 1024,
    )
}

/// Проверяет, активен ли `/opt/swapfile` (или иной swap) через `/proc/swaps`
pub fn is_swap_active(swap_total_mb: u64) -> bool {
    #[cfg(target_os = "linux")]
    {
        if let Ok(swaps) = std::fs::read_to_string("/proc/swaps") {
            if swaps.lines().skip(1).any(|line| !line.trim().is_empty()) {
                return true;
            }
        }
        swap_total_mb > 0
    }
    #[cfg(not(target_os = "linux"))]
    {
        swap_total_mb > 0
    }
}

/// Проверяет поддержку swap ядром Linux и наличие примонтированного `/opt`
pub fn is_swap_supported() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::path::Path::new("/proc/swaps").exists() && std::path::Path::new("/opt").is_dir()
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// Читает текущее значение `vm.swappiness`
pub fn read_swappiness() -> u32 {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/sys/vm/swappiness")
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(60)
    }
    #[cfg(not(target_os = "linux"))]
    {
        10
    }
}

/// Парсер строки вывода df -k /opt
#[cfg(any(target_os = "linux", test))]
pub fn parse_df_output(stdout: &str) -> Result<(u64, u64), String> {
    let data_line = stdout
        .lines()
        .skip(1)
        .last()
        .ok_or_else(|| "Не удалось разобрать вывод df -k /opt".to_string())?;

    let cols: Vec<&str> = data_line.split_whitespace().collect();
    if cols.len() >= 5 {
        let total = cols[cols.len() - 5].parse::<u64>().unwrap_or(0);
        let avail = cols[cols.len() - 3].parse::<u64>().unwrap_or(0);
        Ok((avail / 1024, total / 1024))
    } else {
        Err("Некорректный формат вывода df -k /opt".to_string())
    }
}

/// Возвращает `(opt_disk_free_mb, opt_disk_total_mb)` для раздела `/opt` через `df -k /opt`
pub fn get_opt_disk_space_mb() -> Result<(u64, u64), String> {
    #[cfg(target_os = "linux")]
    {
        if !std::path::Path::new("/opt").exists() {
            return Err("Раздел /opt не найден на устройстве".to_string());
        }

        let output = std::process::Command::new("df")
            .args(["-k", "/opt"])
            .output()
            .map_err(|e| format!("Ошибка вызова df -k /opt: {}", e))?;

        if !output.status.success() {
            return Err(format!(
                "Команда df завершилась с ошибкой: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        parse_df_output(&stdout)
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok((2048, 4096))
    }
}

/// Собирает полный статус Swap для `GET /api/system/swap/status`
pub fn get_swap_status() -> SwapStatus {
    let (ram_total_mb, ram_free_mb, swap_total_mb, swap_free_mb) = read_meminfo();
    let swap_used_mb = swap_total_mb.saturating_sub(swap_free_mb);
    let swap_active = is_swap_active(swap_total_mb);
    let swap_file_exists = std::path::Path::new(SWAP_FILE_PATH).exists();
    let flash_safe = is_flash_safe_mode();
    let swap_supported = !flash_safe && is_swap_supported();
    let swappiness = read_swappiness();
    let (opt_disk_free_mb, opt_disk_total_mb) = get_opt_disk_space_mb().unwrap_or((0, 0));

    // Рекомендуем включить Swap на роутерах с ОЗУ <= 256 МБ (или при свободной ОЗУ < 32 МБ), если Swap не активен
    let recommend_swap =
        !flash_safe && swap_supported && !swap_active && (ram_total_mb <= 256 || ram_free_mb < 32);

    SwapStatus {
        swap_supported,
        swap_active,
        swap_total_mb,
        swap_used_mb,
        swap_free_mb,
        swap_file_exists,
        swap_file_path: SWAP_FILE_PATH.to_string(),
        swappiness,
        opt_disk_free_mb,
        opt_disk_total_mb,
        ram_total_mb,
        ram_free_mb,
        recommend_swap,
    }
}

/// Создаёт и мгновенно активирует файл подкачки `/opt/swapfile` заданного размера (256, 512 или 1024 МБ)
pub async fn create_and_enable_swap(size_mb: u64) -> Result<SwapStatus, String> {
    if !ALLOWED_SWAP_SIZES_MB.contains(&size_mb) {
        return Err(format!(
            "Недопустимый размер Swap: {} МБ (допустимые значения: 256, 512, 1024 МБ)",
            size_mb
        ));
    }
    if is_flash_safe_mode() {
        return Err("Файл подкачки (Swap) отключён во внутренней NAND-памяти для защиты накопителя от износа".into());
    }

    // 1. Проверка свободного места на `/opt` (требуется Размер_Swap + 300 МБ)
    let (free_mb, _total_mb) = get_opt_disk_space_mb()?;
    let existing_swap_mb = std::fs::metadata(SWAP_FILE_PATH)
        .map(|m| m.len() / (1024 * 1024))
        .unwrap_or(0);
    let effective_free_mb = free_mb.saturating_add(existing_swap_mb);
    let required_mb = size_mb.saturating_add(SAFETY_MARGIN_MB);

    if effective_free_mb < required_mb {
        return Err(format!(
            "Недостаточно места на накопителе: свободно {} МБ, требуется {} МБ",
            effective_free_mb, required_mb
        ));
    }

    #[cfg(target_os = "linux")]
    {
        // Если прежний swapfile был активен, отключаем его перед пересозданием
        let _ = tokio::process::Command::new("swapoff").arg(SWAP_FILE_PATH).output().await;

        // 2. Безопасное выделение файла без фрагментации («No Holes») через асинхронный `dd` (SYS-01)
        let dd_out = tokio::process::Command::new("dd")
            .args([
                "if=/dev/zero",
                &format!("of={}", SWAP_FILE_PATH),
                "bs=1M",
                &format!("count={}", size_mb),
            ])
            .output()
            .await
            .map_err(|e| format!("Не удалось запустить dd: {}", e))?;

        if !dd_out.status.success() {
            let _ = tokio::fs::remove_file(SWAP_FILE_PATH).await;
            return Err(format!(
                "Ошибка при создании файла подкачки (dd): {}",
                String::from_utf8_lossy(&dd_out.stderr).trim()
            ));
        }

        // 3. Строгие права `chmod 600 /opt/swapfile`
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Err(e) = std::fs::set_permissions(SWAP_FILE_PATH, std::fs::Permissions::from_mode(0o600)) {
                let _ = tokio::fs::remove_file(SWAP_FILE_PATH).await;
                return Err(format!(
                    "Не удалось установить права 600 на {}: {}",
                    SWAP_FILE_PATH, e
                ));
            }
        }

        // 4. Форматирование `mkswap /opt/swapfile`
        let mkswap_out = tokio::process::Command::new("mkswap")
            .arg(SWAP_FILE_PATH)
            .output()
            .await
            .map_err(|e| format!("Не удалось запустить mkswap: {}", e))?;

        if !mkswap_out.status.success() {
            let _ = tokio::fs::remove_file(SWAP_FILE_PATH).await;
            return Err(format!(
                "Ошибка mkswap: {}",
                String::from_utf8_lossy(&mkswap_out.stderr).trim()
            ));
        }

        // 5. Мгновенная активация `swapon /opt/swapfile`
        let swapon_out = tokio::process::Command::new("swapon")
            .arg(SWAP_FILE_PATH)
            .output()
            .await
            .map_err(|e| format!("Не удалось запустить swapon: {}", e))?;

        if !swapon_out.status.success() {
            let _ = tokio::fs::remove_file(SWAP_FILE_PATH).await;
            return Err(format!(
                "Ошибка активации swapon: {}",
                String::from_utf8_lossy(&swapon_out.stderr).trim()
            ));
        }

        // 6. Защита от износа флеш-памяти: `sysctl -w vm.swappiness=10`
        let sysctl_out = tokio::process::Command::new("sysctl")
            .args(["-w", &format!("vm.swappiness={}", TARGET_SWAPPINESS)])
            .output()
            .await
            .map_err(|e| format!("Не удалось запустить sysctl: {}", e))?;

        if !sysctl_out.status.success() {
            let _ = tokio::fs::write("/proc/sys/vm/swappiness", format!("{}\n", TARGET_SWAPPINESS)).await;
        }

        // 7. Создание автозагрузочного скрипта `/opt/etc/init.d/S01swap` с правами `chmod +x`
        if let Some(parent) = std::path::Path::new(INIT_SCRIPT_PATH).parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        tokio::fs::write(INIT_SCRIPT_PATH, INIT_SCRIPT_CONTENT)
            .await
            .map_err(|e| format!("Не удалось записать {}: {}", INIT_SCRIPT_PATH, e))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Err(e) = std::fs::set_permissions(INIT_SCRIPT_PATH, std::fs::Permissions::from_mode(0o755)) {
                return Err(format!(
                    "Не удалось установить права +x на {}: {}",
                    INIT_SCRIPT_PATH, e
                ));
            }
        }
    }

    Ok(get_swap_status())
}

/// Отключает и полностью удаляет `/opt/swapfile` и `/opt/etc/init.d/S01swap`
pub fn disable_and_remove_swap() -> Result<SwapStatus, String> {
    #[cfg(target_os = "linux")]
    {
        if std::path::Path::new(SWAP_FILE_PATH).exists() {
            let swapoff_out = std::process::Command::new("swapoff")
                .arg(SWAP_FILE_PATH)
                .output()
                .map_err(|e| format!("Не удалось запустить swapoff: {}", e))?;

            if !swapoff_out.status.success() {
                let swaps = std::fs::read_to_string("/proc/swaps").unwrap_or_default();
                if swaps.contains(SWAP_FILE_PATH) {
                    return Err(format!(
                        "Не удалось отключить Swap (возможно, недостаточно свободной ОЗУ для выгрузки страниц): {}",
                        String::from_utf8_lossy(&swapoff_out.stderr).trim()
                    ));
                }
            }

            std::fs::remove_file(SWAP_FILE_PATH)
                .map_err(|e| format!("Не удалось удалить {}: {}", SWAP_FILE_PATH, e))?;
        }

        if std::path::Path::new(INIT_SCRIPT_PATH).exists() {
            std::fs::remove_file(INIT_SCRIPT_PATH)
                .map_err(|e| format!("Не удалось удалить {}: {}", INIT_SCRIPT_PATH, e))?;
        }
    }

    Ok(get_swap_status())
}

// ============================================================================
// Глубокая системная диагностика (v1.9.13)
// ============================================================================

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MihomoComponentDiag {
    pub installed: bool,
    pub running: bool,
    pub pid: Option<u32>,
    pub version: Option<String>,
    pub tun_active: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ZapretComponentDiag {
    pub installed: bool,
    pub running: bool,
    pub engine: String,
    pub version: String,
    pub binaries_found: Vec<String>,
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AdguardComponentDiag {
    pub installed: bool,
    pub running: bool,
    pub pid: Option<u32>,
    pub dns_port: u16,
    pub loop_detected: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ComponentDiagnostics {
    pub mihomo: MihomoComponentDiag,
    pub zapret: ZapretComponentDiag,
    pub adguard: AdguardComponentDiag,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct IptablesDiagnostics {
    pub redirect_active: bool,
    pub adguard_chain_active: bool,
    pub zapret_chain_active: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct StorageDiagnostics {
    pub opt_mounted: bool,
    pub opt_rw: bool,
    pub free_space_mb: u64,
    pub total_space_mb: u64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SystemSummaryDiagnostics {
    pub ram_used_mb: u64,
    pub ram_total_mb: u64,
    pub cpu_total_percent: f64,
    pub uptime_seconds: u64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SystemDiagnostics {
    pub status: String,
    pub timestamp: String,
    pub components: ComponentDiagnostics,
    pub listening_ports: HashMap<u16, String>,
    pub iptables: IptablesDiagnostics,
    pub storage: StorageDiagnostics,
    pub system_summary: SystemSummaryDiagnostics,
    #[serde(default)]
    pub match_direct_without_zapret: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_summary: Option<crate::routing::PolicySummary>,
}

/// Быстрый парсер открытых слушающих портов из /proc/net/tcp и /proc/net/udp
pub fn parse_listening_ports_from_proc_net(content: &str, is_udp: bool) -> Vec<u16> {
    let mut ports = Vec::new();
    for line in content.lines().skip(1) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 4 {
            continue;
        }
        let state = parts[3];
        // 0A = TCP_LISTEN (10), для UDP все связанные сокеты слушающие
        if (!is_udp && state == "0A") || is_udp {
            if let Some((_ip_hex, port_hex)) = parts[1].split_once(':') {
                if let Ok(port) = u16::from_str_radix(port_hex, 16) {
                    if !ports.contains(&port) {
                        ports.push(port);
                    }
                }
            }
        }
    }
    ports
}

/// Сопоставление порта со стандартным именем службы
pub fn resolve_port_service(
    port: u16,
    agh_port: u16,
    mihomo_mixed: u16,
    mihomo_dns: u16,
) -> &'static str {
    match port {
        53 => "dnsmasq (KeeneticOS)",
        p if p == agh_port => "AdGuardHome",
        p if p == mihomo_dns => "mihomo-dns",
        p if p == mihomo_mixed => "mihomo-mixed",
        1001 => "xkeen-route",
        22 => "keenetic-ssh",
        222 => "entware-dropbear",
        80 => "keenetic-web",
        443 => "keenetic-web-ssl",
        445 => "keenetic-cifs",
        5353 => "mDNS (Avahi)",
        9090 => "mihomo-controller",
        _ => "listening-service",
    }
}

/// Сбор открытых портов из /proc/net (или мок при отсутствии на Windows)
pub fn detect_listening_ports(agh_port: u16, mihomo_mixed: u16, mihomo_dns: u16) -> HashMap<u16, String> {
    let mut map = HashMap::new();

    let mut found_any = false;
    for (path, is_udp) in [
        ("/proc/net/tcp", false),
        ("/proc/net/tcp6", false),
        ("/proc/net/udp", true),
        ("/proc/net/udp6", true),
    ] {
        if let Ok(content) = std::fs::read_to_string(path) {
            found_any = true;
            for p in parse_listening_ports_from_proc_net(&content, is_udp) {
                let service = resolve_port_service(p, agh_port, mihomo_mixed, mihomo_dns);
                map.insert(p, service.to_string());
            }
        }
    }

    if !found_any {
        // Fallback для сред тестирования / Windows
        for p in [53, agh_port, 1001, mihomo_dns, mihomo_mixed, 222] {
            let service = resolve_port_service(p, agh_port, mihomo_mixed, mihomo_dns);
            map.insert(p, service.to_string());
        }
    }

    map
}

/// Проверка состояния хранилища /opt
pub fn check_opt_storage() -> StorageDiagnostics {
    let (free_mb, total_mb) = get_opt_disk_space_mb().unwrap_or((0, 0));
    let opt_mounted = std::path::Path::new("/opt").is_dir();
    let opt_rw = match std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open("/opt/.xkeen_write_test")
    {
        Ok(_) => {
            let _ = std::fs::remove_file("/opt/.xkeen_write_test");
            true
        }
        Err(_) => false,
    };
    StorageDiagnostics {
        opt_mounted,
        opt_rw,
        free_space_mb: free_mb,
        total_space_mb: total_mb,
    }
}

/// Проверка активности виртуального tun интерфейса
pub fn is_tun_active() -> bool {
    std::path::Path::new("/sys/class/net/xkeen-tun").exists()
        || std::path::Path::new("/sys/class/net/tun").exists()
        || std::path::Path::new("/sys/class/net/tun0").exists()
}

/// Форматирует диагностическое сообщение о сбое запуска/перезапуска ядра с кодом возврата и stderr.
pub fn format_core_cmd_failure(
    context: &str,
    cmd_label: &str,
    code: i32,
    stdout: &[u8],
    stderr: &[u8],
) -> String {
    let err_txt = String::from_utf8_lossy(stderr).trim().to_string();
    let out_txt = String::from_utf8_lossy(stdout).trim().to_string();
    let detail = if !err_txt.is_empty() {
        err_txt
    } else if !out_txt.is_empty() {
        out_txt
    } else {
        "без вывода stderr/stdout".to_string()
    };
    let truncated: String = detail.chars().take(400).collect();
    format!("[CORE] ({context}) Сбой '{cmd_label}' (код {code}): {truncated}")
}

/// Генерирует shell-скрипт прямого запуска Mihomo (fallback при отсутствии `/opt/etc/init.d/S05xkeen`).
/// Не использует `/opt/sbin/xkeen -start/-restart`, т.к. тот вызывает отсутствующий S05xkeen.
pub fn build_direct_mihomo_fallback_script(
    cfg: &crate::config::AppConfig,
    mem_mb: u32,
    gogc: u32,
    flash_safe: bool,
    kill_existing: bool,
) -> String {
    let mihomo_log_path = if flash_safe {
        "/tmp/xkeen-route/mihomo.log"
    } else {
        "/opt/var/log/mihomo.log"
    };
    let config_path = cfg.mihomo.config_path.trim();
    let config_path = if config_path.is_empty() {
        "/opt/etc/mihomo/config.yaml"
    } else {
        config_path
    };
    let config_dir = std::path::Path::new(config_path)
        .parent()
        .and_then(|p| p.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("/opt/etc/mihomo");
    let custom_bin = cfg.system.mihomo_bin.trim();
    let custom_bin_check = if !custom_bin.is_empty()
        && !custom_bin.contains('\'')
        && !custom_bin.contains('"')
        && !custom_bin.contains(';')
    {
        format!("if [ -x '{custom_bin}' ]; then MIHOMO_BIN='{custom_bin}'; ")
    } else {
        "if false; then :; ".to_string()
    };
    let kill_block = if kill_existing {
        "killall -15 mihomo 2>/dev/null || true\nsleep 1\n"
    } else {
        ""
    };
    let safe_env = if flash_safe {
        "export SAFE_PATHS=/tmp/xkeen-route\n"
    } else {
        ""
    };
    format!(
        "mkdir -p /tmp/xkeen-route /opt/var/log 2>/dev/null || true\n\
        if [ ! -f '{config_path}' ]; then\n\
          echo \"Конфиг Mihomo '{config_path}' не найден\" >&2\n\
          exit 1\n\
        fi\n\
        {kill_block}\
        export GOMEMLIMIT={mem_mb}MiB\n\
        export GOGC={gogc}\n\
        {safe_env}\
        MIHOMO_BIN=\"\"\n\
        {custom_bin_check}elif [ -x /opt/sbin/mihomo ]; then MIHOMO_BIN=/opt/sbin/mihomo; \
        elif [ -x /opt/bin/mihomo ]; then MIHOMO_BIN=/opt/bin/mihomo; \
        elif command -v mihomo >/dev/null 2>&1; then MIHOMO_BIN=$(command -v mihomo); fi\n\
        if [ -z \"$MIHOMO_BIN\" ]; then\n\
          echo \"Ни S05xkeen, ни бинарник mihomo не найдены\" >&2\n\
          exit 1\n\
        fi\n\
        nohup \"$MIHOMO_BIN\" -d '{config_dir}' </dev/null >'{mihomo_log_path}' 2>&1 &\n"
    )
}

/// Единый запуск/перезапуск ядра Mihomo с логированием exit code + stderr и fallback без S05xkeen.
pub async fn start_or_restart_mihomo_core(
    cfg: &crate::config::AppConfig,
    action: &str,
    context: &str,
) -> Result<i32, String> {
    let init_script = cfg.system.xkeen_init.trim();
    let has_init = !init_script.is_empty()
        && crate::config::is_valid_init_script_path(init_script)
        && std::path::Path::new(init_script).exists();
    let flash_safe = is_flash_safe_mode();
    let (mem_mb, gogc) = sync_mihomo_memory_profile(cfg);
    let mem_limit_val = format!("{mem_mb}MiB");
    let gogc_val = gogc.to_string();

    if has_init {
        let mut cmd = tokio::process::Command::new("sh");
        cmd.kill_on_drop(true)
            .env("fd_out", "true")
            .env("GOMEMLIMIT", &mem_limit_val)
            .env("GOGC", &gogc_val)
            .arg(init_script)
            .arg(action)
            .arg("on");
        if flash_safe {
            cmd.env("SAFE_PATHS", "/tmp/xkeen-route");
        }
        match tokio::time::timeout(std::time::Duration::from_secs(15), cmd.output()).await {
            Ok(Ok(out)) if out.status.success() => return Ok(out.status.code().unwrap_or(0)),
            Ok(Ok(out)) => {
                let code = out.status.code().unwrap_or(-1);
                let msg = format_core_cmd_failure(context, init_script, code, &out.stdout, &out.stderr);
                crate::log_w!("{msg}");
                // Если init-скрипт упал, но бинарник mihomo и конфиг на месте — пробуем прямой fallback
            }
            Ok(Err(e)) => {
                crate::log_w!("[CORE] ({context}) Ошибка запуска '{}': {}", init_script, e);
            }
            Err(_) => {
                crate::log_w!("[CORE] ({context}) Таймаут (15 с) выполнения '{} {}'", init_script, action);
            }
        }
    } else {
        crate::log_w!(
            "[CORE] ({context}) Init-скрипт '{}' отсутствует — запускаю mihomo напрямую (конфиг: {})",
            init_script,
            cfg.mihomo.config_path
        );
    }

    let kill_existing = action == "restart";
    let script = build_direct_mihomo_fallback_script(cfg, mem_mb, gogc, flash_safe, kill_existing);
    let mut fallback = tokio::process::Command::new("sh");
    fallback.kill_on_drop(true).arg("-c").arg(&script);
    match tokio::time::timeout(std::time::Duration::from_secs(15), fallback.output()).await {
        Ok(Ok(out)) => {
            let code = out.status.code().unwrap_or(-1);
            if out.status.success() {
                crate::log_i!(
                    "[CORE] ({context}) Прямой запуск mihomo выполнен (код {code}, GOMEMLIMIT={mem_limit_val})"
                );
                Ok(code)
            } else {
                let msg = format_core_cmd_failure(context, "mihomo-direct-fallback", code, &out.stdout, &out.stderr);
                crate::log_e!("{msg}");
                Err(msg)
            }
        }
        Ok(Err(e)) => {
            let msg = format!("[CORE] ({context}) Ошибка прямого запуска mihomo: {e}");
            crate::log_e!("{msg}");
            Err(msg)
        }
        Err(_) => {
            let msg = format!("[CORE] ({context}) Таймаут (15 с) прямого запуска mihomo");
            crate::log_e!("{msg}");
            Err(msg)
        }
    }
}

#[cfg(test)]
mod diagnostics_tests {
    use super::*;

    #[test]
    fn test_parse_proc_net_tcp() {
        let sample_tcp = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 00000000:03E9 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 12345 1 0000000000000000 100 0 0 10 0\n   1: 0100007F:041D 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 12346 1 0000000000000000 100 0 0 10 0\n   2: 00000000:1ED2 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 12347 1 0000000000000000 100 0 0 10 0\n   3: 00000000:0050 00000000:0000 01 00000000:00000000 00:00000000 00000000     0        0 12348 1 0000000000000000 100 0 0 10 0\n";
        let ports = parse_listening_ports_from_proc_net(sample_tcp, false);
        assert_eq!(ports, vec![1001, 1053, 7890]); // 0x03E9 = 1001, 0x041D = 1053, 0x1ED2 = 7890
    }

    #[test]
    fn test_diagnostics_json_serialization() {
        let mut ports = HashMap::new();
        ports.insert(1001, "xkeen-route".to_string());
        ports.insert(5354, "AdGuardHome".to_string());

        let diag = SystemDiagnostics {
            status: "healthy".to_string(),
            timestamp: "2026-10-18T00:00:00Z".to_string(),
            components: ComponentDiagnostics {
                mihomo: MihomoComponentDiag {
                    installed: true,
                    running: true,
                    pid: Some(1234),
                    version: Some("1.19.32".to_string()),
                    tun_active: true,
                },
                zapret: ZapretComponentDiag {
                    installed: true,
                    running: false,
                    engine: "v2".to_string(),
                    version: "2.0".to_string(),
                    binaries_found: vec!["nfqws2".to_string()],
                    missing: vec![],
                },
                adguard: AdguardComponentDiag {
                    installed: true,
                    running: true,
                    pid: Some(5678),
                    dns_port: 5354,
                    loop_detected: false,
                },
            },
            listening_ports: ports,
            iptables: IptablesDiagnostics {
                redirect_active: true,
                adguard_chain_active: true,
                zapret_chain_active: false,
            },
            storage: StorageDiagnostics {
                opt_mounted: true,
                opt_rw: true,
                free_space_mb: 4096,
                total_space_mb: 8192,
            },
            system_summary: SystemSummaryDiagnostics {
                ram_used_mb: 128,
                ram_total_mb: 512,
                cpu_total_percent: 2.5,
                uptime_seconds: 86400,
            },
            match_direct_without_zapret: false,
            policy_summary: None,
        };

        let json = serde_json::to_string(&diag).expect("Serialization failed");
        assert!(json.contains("\"status\":\"healthy\""));
        assert!(json.contains("\"tun_active\":true"));
        assert!(json.contains("\"dns_port\":5354"));
        assert!(json.contains("\"opt_rw\":true"));
    }

    #[test]
    fn test_fwmark_contract_b_disjointness() {
        assert_eq!(FWMARK_MULTIWAN_MASK, 0xf000_0000);
        assert_eq!(FWMARK_KEENETIC_MASK, 0x0fff_fa00);
        assert_eq!(FWMARK_ZAPRET, 0x0000_0400);
        assert_eq!(FWMARK_XKEEN_LEGACY, 0x0000_0111);
        assert_eq!(FWMARK_TPROXY, 0x0000_0115);

        assert_eq!(FWMARK_MULTIWAN_MASK & FWMARK_KEENETIC_MASK, 0);
        assert_eq!(FWMARK_MULTIWAN_MASK & FWMARK_ZAPRET, 0);
        assert_eq!(FWMARK_MULTIWAN_MASK & FWMARK_XKEEN_LEGACY, 0);
        assert_eq!(FWMARK_MULTIWAN_MASK & FWMARK_TPROXY, 0);
        assert_eq!(FWMARK_KEENETIC_MASK & FWMARK_ZAPRET, 0);
        assert_eq!(FWMARK_KEENETIC_MASK & FWMARK_XKEEN_LEGACY, 0);
        assert_eq!(FWMARK_KEENETIC_MASK & FWMARK_TPROXY, 0);
        assert_eq!(FWMARK_ZAPRET & FWMARK_XKEEN_LEGACY, 0);
        assert_eq!(FWMARK_ZAPRET & FWMARK_TPROXY, 0);
        assert_ne!(FWMARK_XKEEN_LEGACY, FWMARK_TPROXY);
        assert_eq!(FWMARK_REGISTRY.multiwan_mark_mask, FWMARK_MULTIWAN_MASK);
        assert_eq!(FWMARK_REGISTRY.zapret_fwmark, FWMARK_ZAPRET);
        assert_eq!(FWMARK_REGISTRY.xkeen_mark, FWMARK_XKEEN_LEGACY);
        assert_eq!(FWMARK_REGISTRY.tproxy_mark, FWMARK_TPROXY);
        assert_eq!(FWMARK_REGISTRY.vkturn_table, 222);
    }

    #[tokio::test]
    async fn test_acquire_netfilter_lock_reacquires_after_drop() {
        {
            let _g = acquire_netfilter_lock().await;
        }
        let _g2 = acquire_netfilter_lock().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_acquire_netfilter_lock_blocking_does_not_panic_in_tokio_runtime() {
        // Регрессия (2026-11-30): вызов acquire_netfilter_lock_blocking внутри tokio-rt-worker
        // при запуске AdGuard Home вызывал панику "Cannot block the current thread from within a runtime".
        let g = acquire_netfilter_lock_blocking();
        drop(g);
        let res = tokio::task::spawn_blocking(|| {
            let g2 = acquire_netfilter_lock_blocking();
            drop(g2);
        })
        .await;
        assert!(res.is_ok());
    }

    #[test]
    fn test_private_runtime_dir_exists() {
        let dir = private_runtime_dir();
        assert!(dir.is_dir(), "private_runtime_dir {:?} should exist", dir);
    }

    #[test]
    fn regression_ip6tables_ok_captures_output_no_log_noise() {
        let src = include_str!("system.rs");
        let start = src.find("pub fn run_ip6tables_ok(").expect("run_ip6tables_ok");
        let end = src[start..].find("pub struct ProcessInfo").map(|i| start + i).unwrap_or(src.len());
        let body = &src[start..end];
        assert!(
            body.contains(".output()"),
            "run_ip6tables_ok must capture stderr via .output() so missing chains/rules do not spam logs"
        );
    }

    #[test]
    fn test_recommended_torrserver_memory_profile_matrix() {
        // 1. RAM-режим, CacheSize = 16 MiB -> effective_cache_mb = 32
        let cfg_16m = r#"{"BitTorr":{"CacheSize":16777216,"UseDisk":false}}"#;
        assert_eq!(recommended_torrserver_memory_profile(256, Some(cfg_16m)), (84, 40));
        assert_eq!(recommended_torrserver_memory_profile(512, Some(cfg_16m)), (100, 50));
        assert_eq!(recommended_torrserver_memory_profile(1024, Some(cfg_16m)), (160, 75));

        // 2. RAM-режим, CacheSize = 64 MiB -> effective_cache_mb = 64
        let cfg_64m = r#"{"BitTorr":{"CacheSize":67108864,"UseDisk":false}}"#;
        assert_eq!(recommended_torrserver_memory_profile(256, Some(cfg_64m)), (116, 40));
        assert_eq!(recommended_torrserver_memory_profile(512, Some(cfg_64m)), (132, 50));
        assert_eq!(recommended_torrserver_memory_profile(1024, Some(cfg_64m)), (160, 75));

        // 3. Disk-режим (UseDisk: true) -> effective_cache_mb = 24
        let cfg_disk = r#"{"BitTorr":{"CacheSize":67108864,"UseDisk":true}}"#;
        assert_eq!(recommended_torrserver_memory_profile(256, Some(cfg_disk)), (84, 40));
        assert_eq!(recommended_torrserver_memory_profile(512, Some(cfg_disk)), (100, 50));
        assert_eq!(recommended_torrserver_memory_profile(1024, Some(cfg_disk)), (160, 75));

        // 4. Битый или отсутствующий settings.json -> безопасный дефолт
        assert_eq!(recommended_torrserver_memory_profile(512, None), (100, 50));
        assert_eq!(recommended_torrserver_memory_profile(512, Some("{broken")), (100, 50));
    }

    #[test]
    fn test_patch_torrserver_init_script_limits_and_no_bak_in_init_d() {
        let orig = "#!/bin/sh\nexport GOMEMLIMIT=45MiB\nexport GOGC=20\n/opt/bin/torrserver &\n";
        let patched = patch_torrserver_init_script_limits(orig, 100, 50)
            .expect("low 45MiB/GOGC=20 limits must be patched");
        assert!(patched.contains("export GOMEMLIMIT=100MiB"));
        assert!(patched.contains("export GOGC=50"));
        // Повторный вызов идемпотентен
        assert_eq!(patch_torrserver_init_script_limits(&patched, 100, 50), None);
        // Более высокие ручные лимиты пользователя не перезатираются
        let custom_high = "#!/bin/sh\nexport GOMEMLIMIT=150MiB\nexport GOGC=75\n";
        assert_eq!(patch_torrserver_init_script_limits(custom_high, 100, 50), None);

        // Проверка файлового самолечения: никаких S*.bak в init.d, бэкап только в backup_dir
        let base = std::env::temp_dir().join(format!(
            "xkeen-ts-heal-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let init_d = base.join("init.d");
        let bak_dir = base.join("var_torrserver");
        std::fs::create_dir_all(&init_d).unwrap();
        let script = init_d.join("S98torrserver");
        std::fs::write(&script, orig).unwrap();

        assert!(heal_torrserver_init_script_file(&script, 100, 50, Some(&bak_dir)).unwrap());
        assert!(!heal_torrserver_init_script_file(&script, 100, 50, Some(&bak_dir)).unwrap());

        let init_files: Vec<String> = std::fs::read_dir(&init_d)
            .unwrap()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        assert_eq!(init_files, vec!["S98torrserver".to_string()], "must not leave S*.bak or tmp in init.d");
        assert!(bak_dir.join("S98torrserver.bak").exists(), "backup must be stored outside init.d");

        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_protected_system_daemons() {
        assert!(is_protected(1, "init"));
        assert!(is_protected(2, "kthreadd"));
        assert!(is_protected(100, "ndm"));
        assert!(is_protected(101, "dnsmasq"));
        assert!(!is_protected(999, "my_custom_script"));
    }

    #[test]
    fn test_is_process_running_match_pid_bounds() {
        assert!(!is_process_running_match(0, "nfqws"));
        assert!(!is_process_running_match(1, "nfqws"));
    }

    #[test]
    fn test_is_process_running_regression() {
        // Гарантирует наличие и работоспособность функции проверки процесса по имени (предотвращает регрессию сборки в Linux CI)
        assert!(is_process_running("AdGuardHome"));
    }

    #[test]
    fn test_stack_memory_info_structure() {
        let mem = get_stack_memory_info();
        assert!(mem.keenetic_total_mb >= 16.0, "Keenetic total RAM must be >= 16 MB, not double-divided (was {})", mem.keenetic_total_mb);
        assert!(mem.keenetic_free_mb >= 1.0, "Keenetic free RAM must be >= 1 MB (was {})", mem.keenetic_free_mb);
        assert!(!mem.processes.is_empty());
        assert!(mem.processes.iter().any(|p| p.name == "mihomo"));
        assert!(mem.processes.iter().any(|p| p.name == "xkeen-route"));
        if !is_lite_edition() {
            assert!(mem.processes.iter().any(|p| p.name == "AdGuardHome"));
        }
    }

    #[test]
    fn test_parse_proc_mounts_is_internal_flash() {
        let mounts_ubifs = "\
rootfs / rootfs rw 0 0
/dev/ubi0_0 /storage ubifs rw,relatime,compr=zlib 0 0
/dev/ubi0_0 /opt ubifs rw,relatime,compr=zlib 0 0
tmpfs /tmp tmpfs rw,nosuid,nodev,relatime 0 0
";
        assert!(parse_proc_mounts_is_internal_flash(mounts_ubifs, "/opt"));
        assert!(parse_proc_mounts_is_internal_flash(mounts_ubifs, "/storage/entware"));
        assert!(!parse_proc_mounts_is_internal_flash(mounts_ubifs, "/tmp/xkeen-route"));

        let mounts_jffs2 = "/dev/mtdblock5 /opt jffs2 rw 0 0\n";
        assert!(parse_proc_mounts_is_internal_flash(mounts_jffs2, "/opt"));

        let mounts_usb = "\
/dev/ubi0_0 /storage ubifs rw,compr=zlib 0 0
/dev/sda1 /opt ext4 rw,noatime 0 0
";
        assert!(!parse_proc_mounts_is_internal_flash(mounts_usb, "/opt"));
    }

    #[test]
    fn test_anti_regression_keenetic_ram_not_double_divided() {
        // Защита от багов "0 МБ свободно из 1 МБ":
        // Проверяем, что meminfo для роутера 512 МБ корректно парсится в 512 МБ (а не в 0.5 МБ)
        let sample_512mb = "\
MemTotal:         524288 kB
MemFree:          131072 kB
MemAvailable:     262144 kB
";
        let (total_ram, free_ram, _, _) = parse_meminfo_str(sample_512mb);
        assert_eq!(total_ram, 512, "524288 kB must equal 512 MB");
        assert_eq!(free_ram, 256, "262144 kB must equal 256 MB");
    }

    #[test]
    fn test_matches_target_needle_handles_linux_comm_truncation() {
        // Проверка усечения длинного имени transmission-daemon (19 символов) ядром Linux до 15 символов
        assert!(matches_target_needle("transmission-da", 1234, "transmission-daemon", None));
        assert!(matches_target_needle("mihomo", 100, "mihomo", None));
        assert!(matches_target_needle("AdGuardHome", 200, "AdGuardHome", None));
        assert!(matches_target_needle("nfqws2", 300, "nfqws2", None));
        assert!(matches_target_needle("nfqws", 400, "nfqws", None));
        assert!(matches_target_needle("smbd", 500, "smbd", None));
        assert!(!matches_target_needle("other", 600, "transmission-daemon", None));
        // Проверка через аргументы cmdline
        assert!(matches_target_needle("sh", 700, "transmission-daemon", Some("/usr/bin/transmission-daemon --config-dir /opt/etc")));
    }

    #[tokio::test]
    async fn test_swap_size_presets_validation() {
        assert!(ALLOWED_SWAP_SIZES_MB.contains(&256));
        assert!(ALLOWED_SWAP_SIZES_MB.contains(&512));
        assert!(ALLOWED_SWAP_SIZES_MB.contains(&1024));
        assert_eq!(ALLOWED_SWAP_SIZES_MB.len(), 3);

        // Invalid sizes must be rejected
        let res_invalid = create_and_enable_swap(128).await;
        assert!(res_invalid.is_err());
        assert!(res_invalid.err().unwrap().contains("Недопустимый размер Swap: 128 МБ"));

        let res_too_large = create_and_enable_swap(2048).await;
        assert!(res_too_large.is_err());
    }

    #[test]
    fn test_parse_meminfo_str() {
        let sample = "\
MemTotal:         256000 kB
MemFree:           16000 kB
MemAvailable:      24000 kB
Buffers:            4000 kB
Cached:            12000 kB
SwapTotal:        524288 kB
SwapFree:         500000 kB
";
        let (total_ram, free_ram, total_swap, free_swap) = parse_meminfo_str(sample);
        assert_eq!(total_ram, 250); // 256000 / 1024
        assert_eq!(free_ram, 23);   // 24000 / 1024
        assert_eq!(total_swap, 512); // 524288 / 1024
        assert_eq!(free_swap, 488);  // 500000 / 1024
    }

    #[test]
    fn test_parse_df_output() {
        let df_sample = "\
Filesystem           1K-blocks      Used Available Use% Mounted on
/dev/sda1              3840000    500000   3140000  14% /opt
";
        let (avail_mb, total_mb) = parse_df_output(df_sample).expect("df parse must succeed");
        assert_eq!(avail_mb, 3066); // 3140000 / 1024
        assert_eq!(total_mb, 3750); // 3840000 / 1024
    }

    #[test]
    fn test_swap_init_script_content_sanity() {
        assert!(INIT_SCRIPT_CONTENT.contains("swapon /opt/swapfile"));
        assert!(INIT_SCRIPT_CONTENT.contains("swapoff /opt/swapfile"));
        assert!(INIT_SCRIPT_CONTENT.contains("sysctl -w vm.swappiness=10"));
    }

    #[test]
    fn test_swap_status_serialization_roundtrip() {
        let status = SwapStatus {
            swap_supported: true,
            swap_active: true,
            swap_total_mb: 512,
            swap_used_mb: 12,
            swap_free_mb: 500,
            swap_file_exists: true,
            swap_file_path: SWAP_FILE_PATH.to_string(),
            swappiness: 10,
            opt_disk_free_mb: 2048,
            opt_disk_total_mb: 4096,
            ram_total_mb: 256,
            ram_free_mb: 30,
            recommend_swap: false,
        };
        let json_val = serde_json::to_value(&status).expect("Serialization must succeed");
        assert_eq!(json_val["swap_total_mb"], 512);
        assert_eq!(json_val["swap_file_path"], "/opt/swapfile");
        assert_eq!(json_val["swappiness"], 10);
    }

    #[test]
    fn regression_bug4_core_fallback_and_stderr_logging() {
        let cfg = crate::config::AppConfig::default();
        let script = build_direct_mihomo_fallback_script(&cfg, 96, 20, false, true);
        assert!(
            !script.contains("/opt/sbin/xkeen -start") && !script.contains("/opt/sbin/xkeen -restart"),
            "direct fallback must not invoke /opt/sbin/xkeen when S05xkeen is absent"
        );
        assert!(script.contains("GOMEMLIMIT=96MiB"));
        assert!(script.contains("GOGC=20"));
        assert!(script.contains("-d '/opt/etc/mihomo'"));
        assert!(script.contains("/opt/etc/mihomo/config.yaml"));
        assert!(script.contains("/opt/var/log/mihomo.log"));

        let diag = format_core_cmd_failure(
            "STARTUP",
            "/opt/etc/init.d/S05xkeen",
            127,
            b"",
            b"sh: /opt/etc/init.d/S05xkeen: not found\n",
        );
        assert!(diag.contains("код 127"), "must include exit code: {diag}");
        assert!(diag.contains("not found"), "must include stderr: {diag}");
    }
}
