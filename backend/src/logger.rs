//! Простой файловый логгер с ротацией и опциональной отправкой на удалённый syslog (UDP).
//!
//! Лог: <каталог конфига>/xkeen-route.log, при превышении 2 МБ переименовывается в .old.
//! Отправка: если в конфиге задан logs.remote_syslog ("host:port"), каждая строка
//! дублируется UDP-пакетом в формате RFC 3164 (facility local0, priority по уровню).

use std::collections::VecDeque;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, RwLock};
use serde::{Deserialize, Serialize};

const MAX_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_BYTES_FLASH_SAFE: u64 = 512 * 1024;
pub const RING_BUFFER_CAP: usize = 200;

/// Возвращает путь к файлу лога: в `flash_safe_mode` пишет в `/tmp/xkeen-route/xkeen-route.log` (RAM).
pub fn resolve_log_path(config_path: &Path, flash_safe: bool) -> PathBuf {
    if flash_safe {
        crate::system::runtime_tmp_dir().join("xkeen-route.log")
    } else {
        let dir = config_path.parent().unwrap_or_else(|| Path::new("."));
        dir.join("xkeen-route.log")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LogEntry {
    pub timestamp: String,
    pub level: String,
    pub message: String,
}

static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();
static SYSLOG: OnceLock<RwLock<Option<SyslogTarget>>> = OnceLock::new();
static LOG_TX: OnceLock<tokio::sync::broadcast::Sender<String>> = OnceLock::new();
static FILE_TX: OnceLock<std::sync::mpsc::SyncSender<String>> = OnceLock::new();
static MIN_LEVEL: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1); // 0=debug 1=info 2=warn 3=error (BUG-131: по умолчанию INFO)
static RING_BUFFER: OnceLock<Mutex<VecDeque<LogEntry>>> = OnceLock::new();

fn ring_buffer() -> &'static Mutex<VecDeque<LogEntry>> {
    RING_BUFFER.get_or_init(|| Mutex::new(VecDeque::with_capacity(RING_BUFFER_CAP)))
}

/// Подписка на живой поток строк журнала (для WebSocket).
pub fn subscribe() -> Option<tokio::sync::broadcast::Receiver<String>> {
    LOG_PATH.get()?; // лог должен быть инициализирован
    let tx = LOG_TX.get_or_init(|| tokio::sync::broadcast::channel(512).0);
    Some(tx.subscribe())
}

pub fn level_num(level: &str) -> u8 {
    match level.to_ascii_uppercase().as_str() {
        "DEBUG" => 0,
        "WARN" | "WARNING" => 2,
        "ERROR" => 3,
        _ => 1,
    }
}

/// Установить минимальный уровень ("debug"|"info"|"warn"|"error").
pub fn set_level(level: &str) {
    let n = match level.to_ascii_lowercase().as_str() {
        "debug" => 0,
        "warn" | "warning" => 2,
        "error" => 3,
        _ => 1,
    };
    MIN_LEVEL.store(n, std::sync::atomic::Ordering::Relaxed);
}

struct SyslogTarget {
    socket: UdpSocket,
    #[cfg(test)]
    dest: String,
    addr: SocketAddr,
    host: String,
}

fn syslog_store() -> &'static RwLock<Option<SyslogTarget>> {
    SYSLOG.get_or_init(|| RwLock::new(None))
}

/// Разбор "host:port" без DNS (BUG-131: резолв выносится из async-потока).
fn parse_syslog_host_port(remote_syslog: &str) -> Option<(String, u16)> {
    let (host, port) = remote_syslog.trim().split_once(':')?;
    let host = host.trim();
    let port: u16 = port.trim().parse().ok()?;
    if host.is_empty() || port == 0 {
        return None;
    }
    Some((host.to_string(), port))
}

/// Счётчик ротации без залипания на `u32::MAX` (BUG-131): true, когда накоплено >= 16 строк.
fn rotation_due(since_last_rotate: &mut u32, drained: u32) -> bool {
    *since_last_rotate = since_last_rotate.saturating_add(drained);
    if *since_last_rotate >= 16 {
        *since_last_rotate = 0;
        true
    } else {
        false
    }
}

fn build_syslog_target(remote_syslog: &str) -> Option<SyslogTarget> {
    parse_syslog_host_port(remote_syslog).and_then(|(host, port)| {
        let host = host.as_str();
        let dest = format!("{host}:{port}");
        let addr = dest.to_socket_addrs().ok()?.next()?;
        let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
        Some(SyslogTarget {
            #[cfg(test)]
            dest,
            addr,
            host: host.to_string(),
            socket,
        })
    })
}

fn redact_token_after_prefix(input: &str, prefix: &str, replacement: &str, case_insensitive: bool, stop_at_amp_quote: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let hay_lower = if case_insensitive { Some(input.to_ascii_lowercase()) } else { None };
    let pat_lower = if case_insensitive { prefix.to_ascii_lowercase() } else { prefix.to_string() };
    let mut offset = 0usize;

    while let Some(rel) = match &hay_lower {
        Some(hl) => hl[offset..].find(&pat_lower),
        None => rest.find(&pat_lower),
    } {
        let abs = offset + rel;
        out.push_str(&input[offset..abs]);
        out.push_str(replacement);
        let after = abs + prefix.len();
        let mut end = after;
        for (idx, ch) in input[after..].char_indices() {
            if ch.is_whitespace()
                || (stop_at_amp_quote && (ch == '"' || ch == '\'' || ch == '&' || ch == '/' || ch == ';'))
            {
                end = after + idx;
                break;
            }
            end = after + idx + ch.len_utf8();
        }
        offset = end;
        rest = &input[offset..];
    }
    out.push_str(&input[offset..]);
    out
}

fn redact_telegram_bot_tokens(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"bot") {
            let mut j = i + 3;
            let digits_start = j;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > digits_start && j < bytes.len() && bytes[j] == b':' {
                let tok_start = j + 1;
                let mut k = tok_start;
                while k < bytes.len() && (bytes[k].is_ascii_alphanumeric() || bytes[k] == b'_' || bytes[k] == b'-') {
                    k += 1;
                }
                if k > tok_start {
                    out.push_str("bot***");
                    i = k;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_uri_userinfo(input: &str, scheme_prefix: &str, mask_full_without_at: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut offset = 0usize;
    while let Some(rel) = input[offset..].find(scheme_prefix) {
        let abs = offset + rel;
        out.push_str(&input[offset..abs]);
        let after = abs + scheme_prefix.len();
        let token_end = input[after..]
            .char_indices()
            .find(|&(_, c)| c.is_whitespace() || matches!(c, '"' | '\'' | '&' | ';' | '#'))
            .map(|(i, _)| after + i)
            .unwrap_or(input.len());
        let seg = &input[after..token_end];
        if let Some(at_rel) = seg.find('@') {
            out.push_str(scheme_prefix);
            out.push_str("***@");
            offset = after + at_rel + 1;
            continue;
        }
        if mask_full_without_at && !seg.is_empty() {
            out.push_str(scheme_prefix);
            out.push_str("***");
            offset = token_end;
            continue;
        }
        out.push_str(scheme_prefix);
        offset = after;
    }
    out.push_str(&input[offset..]);
    out
}

/// Маскирует секреты (токены, пароли, ссылки звонков, UUID, прокси-URI, cookie, Bearer, webhook URL) перед записью в лог.
pub fn redact_sensitive(msg: &str) -> String {
    let mut out = redact_telegram_bot_tokens(msg);
    for (scheme, mask_full_without_at) in [
        ("vless://", false),
        ("trojan://", false),
        ("hysteria2://", false),
        ("hy2://", false),
        ("ss://", true),
        ("vmess://", true),
    ] {
        out = redact_uri_userinfo(&out, scheme, mask_full_without_at);
    }
    for (pat, rep, ci, stop_slash) in [
        ("vk1.a.", "vk1.a.***", false, true),
        ("vk.com/call/join/", "vk.com/call/join/***", false, true),
        ("vk.ru/call/join/", "vk.ru/call/join/***", false, true),
        ("x-ndma-tkn: ", "X-Ndma-Tkn: ***", true, true),
        ("x-ndma-tkn:", "X-Ndma-Tkn: ***", true, true),
        ("rci_token=", "rci_token=***", true, true),
        ("rci_token: ", "rci_token: ***", true, true),
        ("rci_token:", "rci_token:***", true, true),
        ("profile_token=", "profile_token=***", true, true),
        ("profile_token: ", "profile_token: ***", true, true),
        ("profile_token:", "profile_token:***", true, true),
        ("access_token=", "access_token=***", true, true),
        ("password=", "password=***", true, true),
        ("CSQTT_PASSWORD=", "CSQTT_PASSWORD=***", false, false),
        ("CSQTT_PASSWORD:", "CSQTT_PASSWORD=***", false, false),
        ("session_key=", "session_key=***", true, true),
        ("session_key:", "session_key=***", true, true),
        ("authorization: bearer ", "Authorization: Bearer ***", true, true),
        ("xr_session=", "xr_session=***", true, true),
        ("secret=", "secret=***", true, true),
        ("https://discord.com/api/webhooks/", "https://discord.com/api/webhooks/***", false, false),
        ("https://discordapp.com/api/webhooks/", "https://discord.com/api/webhooks/***", false, false),
        ("https://hooks.slack.com/services/", "https://hooks.slack.com/services/***", false, false),
        ("webhook_url=https://", "webhook_url=https://***", true, false),
        ("webhook_url=http://", "webhook_url=http://***", true, false),
    ] {
        out = redact_token_after_prefix(&out, pat, rep, ci, stop_slash);
    }
    out
}

/// Горячее переключение адреса удалённого syslog без перезапуска демона.
pub fn reconfigure_syslog(remote_syslog: &str) {
    let Some((host, _)) = parse_syslog_host_port(remote_syslog) else {
        if let Ok(mut guard) = syslog_store().write() {
            *guard = None;
        }
        return;
    };
    if host.parse::<std::net::IpAddr>().is_ok() {
        // IP-литерал: DNS не нужен, применяем сразу.
        let target = build_syslog_target(remote_syslog);
        if let Ok(mut guard) = syslog_store().write() {
            *guard = target;
        }
        return;
    }
    // BUG-131: DNS-резолв имени может блокировать на секунды — выносим в отдельный поток.
    if let Ok(mut guard) = syslog_store().write() {
        *guard = None;
    }
    let spec = remote_syslog.to_string();
    let _ = std::thread::Builder::new()
        .name("xr-syslog-dns".into())
        .spawn(move || {
            let target = build_syslog_target(&spec);
            if let Ok(mut guard) = syslog_store().write() {
                *guard = target;
            }
        });
}

#[cfg(test)]
pub fn init(config_path: &Path, remote_syslog: &str) {
    let ram_logs = !cfg!(test) && crate::system::is_flash_protected_storage();
    init_with_mode(config_path, remote_syslog, ram_logs);
}

pub fn init_with_mode(config_path: &Path, remote_syslog: &str, ram_logs: bool) {
    let ram_mode = !cfg!(test) && ram_logs;
    let path = resolve_log_path(config_path, ram_mode);
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if ram_mode {
        let legacy_dir = config_path.parent().unwrap_or_else(|| Path::new("/opt/etc/xkeen-route"));
        let _ = std::fs::remove_file(legacy_dir.join("xkeen-route.log"));
        let _ = std::fs::remove_file(legacy_dir.join("xkeen-route.log.old"));
    }
    let _ = LOG_PATH.set(path.clone());

    let max_bytes = if ram_mode { MAX_BYTES_FLASH_SAFE } else { MAX_BYTES };

    // Неблокирующая очередь для записи логов в отдельном потоке
    let (tx, rx) = std::sync::mpsc::sync_channel::<String>(1024);
    let _ = FILE_TX.set(tx);
    let log_path_clone = path;
    let _ = std::thread::Builder::new()
        .name("xr-logger".into())
        .spawn(move || {
            use std::io::Write;
            let mut since_rotate = 0u32;
            let mut batch = String::with_capacity(4096);
            while let Ok(first_line) = rx.recv() {
                batch.clear();
                batch.push_str(&first_line);
                batch.push('\n');
                let mut drained = 1usize;
                while drained < 64 {
                    match rx.try_recv() {
                        Ok(more) => {
                            batch.push_str(&more);
                            batch.push('\n');
                            drained += 1;
                        }
                        Err(_) => break,
                    }
                }
                if rotation_due(&mut since_rotate, drained as u32) {
                    rotate_if_needed(&log_path_clone, max_bytes);
                }
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log_path_clone) {
                    let _ = f.write_all(batch.as_bytes());
                }
            }
        });

    reconfigure_syslog(remote_syslog);
}

pub fn log(level: &str, msg: &str) {
    if level_num(level) < MIN_LEVEL.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let safe_msg = redact_sensitive(msg);
    let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    let line = format!("{ts} [{level:<5}] {safe_msg}");

    // Запись в in-memory кольцевой буфер (до 200 последних записей)
    if let Ok(mut rb) = ring_buffer().lock() {
        if rb.len() >= RING_BUFFER_CAP {
            rb.pop_front();
        }
        rb.push_back(LogEntry {
            timestamp: ts.to_string(),
            level: level.to_string(),
            message: safe_msg.clone(),
        });
    }

    // Живой поток для WebSocket-подписчиков (медленных — откидываем, не блокируем).
    if let Some(tx) = LOG_TX.get() {
        let _ = tx.send(line.clone());
    }

    // Асинхронная запись в файл без блокировки Tokio рантайма (AUDIT-085: без дубля в stderr при активном FILE_TX)
    if let Some(tx) = FILE_TX.get() {
        let _ = tx.try_send(line.clone());
    } else if level == "ERROR" || level == "WARN" {
        eprintln!("{line}");
    }

    if let Ok(guard) = syslog_store().read() {
        if let Some(t) = guard.as_ref() {
            // RFC 3164: <priority>timestamp hostname tag: msg
            // facility local0 (16): priority = 16*8 + severity
            let pr = match level {
                "ERROR" => 131, // local0.err
                "WARN" => 132,  // local0.warning
                _ => 134,       // local0.info
            };
            let packet = format!(
                "<{pr}>{} {host} xkeen-route: {safe_msg}",
                chrono::Local::now().format("%b %d %H:%M:%S"),
                host = t.host
            );
            let _ = t.socket.send_to(packet.as_bytes(), t.addr);
        }
    }
}

fn rotate_if_needed(path: &Path, max_bytes: u64) {
    if let Ok(meta) = std::fs::metadata(path) {
        if meta.len() > max_bytes {
            let old = path.with_extension("log.old");
            let _ = std::fs::remove_file(&old);
            let _ = std::fs::rename(path, &old);
        }
    }
}

/// Хвост лога: последние `lines` строк (по умолчанию 500, максимум 5000).
/// Читает с конца файла только нужный объём байт (lines * 200), не загружая
/// весь файл в память — важно для роутеров с 64 МБ RAM.
pub fn tail(lines: usize) -> Result<String, String> {
    use std::io::{Read, Seek, SeekFrom};
    let path = LOG_PATH
        .get()
        .ok_or_else(|| "лог не инициализирован".to_string())?;
    let take = lines.clamp(1, 5000);
    let want = (take * 200) as u64; // ~200 байт на строку с запасом
    let len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if len == 0 {
        return Ok(String::new());
    }
    let start = len.saturating_sub(want);

    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    f.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
    let mut bytes = Vec::with_capacity(want as usize);
    f.read_to_end(&mut bytes).map_err(|e| e.to_string())?;

    // Читаем с середины файла — отбрасываем первую (возможно обрезанную) строку.
    if start > 0 {
        if let Some(pos) = bytes.iter().position(|&b| b == b'\n') {
            bytes.drain(..=pos);
        }
    }
    // Страховка границы UTF-8 (кириллица — 2 байта/символ).
    let mut s = 0;
    while s < bytes.len() && (bytes[s] & 0xC0) == 0x80 {
        s += 1;
    }
    let content = String::from_utf8_lossy(&bytes[s..]);
    let mut iter: Vec<&str> = content.lines().collect();
    if iter.len() > take {
        iter = iter.split_off(iter.len() - take);
    }
    Ok(iter.join("\n"))
}

pub fn path() -> Option<&'static PathBuf> {
    LOG_PATH.get()
}

pub fn clear() -> Result<(), String> {
    // BUG-131: очищаем и in-memory кольцевой буфер, иначе get_recent_logs() вернёт старые записи.
    if let Ok(mut rb) = ring_buffer().lock() {
        rb.clear();
    }
    let path = LOG_PATH
        .get()
        .ok_or_else(|| "лог не инициализирован".to_string())?;
    std::fs::write(path, "").map_err(|e| e.to_string())
}

/// Полное содержимое текущего лога (для скачивания).
pub fn read_all() -> Result<String, String> {
    let path = LOG_PATH
        .get()
        .ok_or_else(|| "лог не инициализирован".to_string())?;
    // BUG-131: чтение ограничено MAX_BYTES (хвост файла), без загрузки неограниченного объёма.
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if len > MAX_BYTES {
        f.seek(SeekFrom::Start(len - MAX_BYTES)).map_err(|e| e.to_string())?;
    }
    let mut bytes = Vec::new();
    f.take(MAX_BYTES).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Фильтрация и ограничение последних логов по уровню.
pub fn filter_recent_logs<'a>(
    iter: impl DoubleEndedIterator<Item = &'a LogEntry>,
    level_filter: Option<&str>,
    limit: usize,
) -> Vec<LogEntry> {
    let limit = limit.clamp(1, RING_BUFFER_CAP);
    let min_lvl = level_filter
        .and_then(|l| {
            let trimmed = l.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
                None
            } else {
                Some(level_num(trimmed))
            }
        })
        .unwrap_or(0);

    iter.rev()
        .filter(|e| level_num(&e.level) >= min_lvl)
        .take(limit)
        .cloned()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

/// Получить последние записи логов из in-memory кольцевого буфера.
/// Опционально фильтрует по минимальному уровню (debug, info, warn, error).
/// limit ограничивается диапазоном 1..RING_BUFFER_CAP (по умолчанию 50).
pub fn get_recent_logs(level_filter: Option<&str>, limit: usize) -> Vec<LogEntry> {
    if let Ok(rb) = ring_buffer().lock() {
        filter_recent_logs(rb.iter(), level_filter, limit)
    } else {
        Vec::new()
    }
}

#[macro_export]
macro_rules! log_d {
    ($($arg:tt)*) => { $crate::logger::log("DEBUG", &format!($($arg)*)) };
}
#[macro_export]
macro_rules! log_i {
    ($($arg:tt)*) => { $crate::logger::log("INFO", &format!($($arg)*)) };
}
#[macro_export]
macro_rules! log_w {
    ($($arg:tt)*) => { $crate::logger::log("WARN", &format!($($arg)*)) };
}
#[macro_export]
macro_rules! log_e {
    ($($arg:tt)*) => { $crate::logger::log("ERROR", &format!($($arg)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_to_ring_buffer_deque(rb: &mut VecDeque<LogEntry>, entry: LogEntry) {
        if rb.len() >= RING_BUFFER_CAP {
            rb.pop_front();
        }
        rb.push_back(entry);
    }

    static LOGGER_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn tail_handles_multibyte_boundary() {
        let _guard = LOGGER_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join("xr-log-test");
        let cfg = dir.join("config.json");
        let _ = std::fs::remove_dir_all(&dir);
        init(&cfg, "");
        // Кириллица (2 байта/символ) — старый код срезал середину символа и паниковал.
        for i in 0..300 {
            log("INFO", &format!("Проверка кириллицы {i} — тестовая строка журнала"));
        }
        // Даём фоновому потоку время записать строки на диск под параллельной нагрузкой
        let mut out = String::new();
        for _ in 0..100 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            if let Ok(s) = tail(50) {
                if s.contains("Проверка кириллицы") {
                    out = s;
                    break;
                }
            }
        }
        assert!(out.contains("Проверка кириллицы"), "OUT={out}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_recent_logs_ring_buffer_capacity() {
        let mut test_rb = VecDeque::with_capacity(RING_BUFFER_CAP);

        // 1. Заполняем кольцевой буфер 250 записями (превышая RING_BUFFER_CAP = 200)
        for i in 0..250 {
            let level = if i % 10 == 0 {
                "ERROR"
            } else if i % 5 == 0 {
                "WARN"
            } else {
                "INFO"
            };
            push_to_ring_buffer_deque(&mut test_rb, LogEntry {
                timestamp: format!("2026-10-18 00:00:{:02}.000", i % 60),
                level: level.to_string(),
                message: format!("Лог сообщение #{i}"),
            });
        }

        // 2. Проверяем емкость: должно остаться ровно 200 записей
        assert_eq!(test_rb.len(), 200);

        let all_recent = filter_recent_logs(test_rb.iter(), None, 300);
        assert_eq!(all_recent.len(), 200);

        // Старые сообщения 0..49 вытеснены, самое старое в буфере должно быть #50
        assert_eq!(all_recent.first().unwrap().message, "Лог сообщение #50");
        assert_eq!(all_recent.last().unwrap().message, "Лог сообщение #249");

        // 3. Проверяем фильтрацию по уровню WARN (включает WARN и ERROR)
        let warn_logs = filter_recent_logs(test_rb.iter(), Some("WARN"), 200);
        for entry in &warn_logs {
            assert!(entry.level == "WARN" || entry.level == "ERROR");
        }
        // В диапазоне 50..250 (200 элементов):
        // Каждое 5-е сообщение — WARN или ERROR (200 / 5 = 40 сообщений)
        assert_eq!(warn_logs.len(), 40);

        // 4. Проверяем фильтрацию по уровню ERROR
        let err_logs = filter_recent_logs(test_rb.iter(), Some("ERROR"), 200);
        for entry in &err_logs {
            assert_eq!(entry.level, "ERROR");
        }
        // Каждое 10-е сообщение — ERROR (200 / 10 = 20 сообщений)
        assert_eq!(err_logs.len(), 20);

        // 5. Проверяем лимит
        let limited = filter_recent_logs(test_rb.iter(), None, 10);
        assert_eq!(limited.len(), 10);
        assert_eq!(limited.last().unwrap().message, "Лог сообщение #249");
    }

    #[test]
    fn regression_bug_131_min_level_default_is_info_and_rotation_counter_no_stick() {
        // Значение по умолчанию (до set_level) соответствует INFO.
        assert_eq!(level_num("INFO"), 1);
        let src = include_str!("logger.rs");
        assert!(src.contains("AtomicU8::new(1); // 0=debug"));
        // Ротация срабатывает даже при максимальном счётчике.
        let mut since = u32::MAX;
        assert!(rotation_due(&mut since, 1));
        assert_eq!(since, 0);
        let mut since = 0u32;
        assert!(!rotation_due(&mut since, 5));
        assert!(rotation_due(&mut since, 11));
    }

    #[test]
    fn regression_bug_131_syslog_host_port_parse_without_dns() {
        assert_eq!(parse_syslog_host_port(" host.invalid : 514 "), Some(("host.invalid".into(), 514)));
        assert_eq!(parse_syslog_host_port("host:0"), None);
        assert_eq!(parse_syslog_host_port(":514"), None);
    }

    #[test]
    fn regression_bug_131_clear_resets_ring_buffer() {
        let _guard = LOGGER_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // Сериализуем через LOGGER_TEST_LOCK, чтобы clear() не обнулял файл во время tail_handles_multibyte_boundary.
        {
            let mut rb = ring_buffer().lock().unwrap();
            rb.push_back(LogEntry {
                timestamp: "t".into(),
                level: "INFO".into(),
                message: "bug131-marker".into(),
            });
        }
        // clear() очищает ring_buffer() ДО проверки LOG_PATH (даже если логгер ещё не инициализирован)
        let _ = clear();
        let recent = get_recent_logs(None, RING_BUFFER_CAP);
        assert!(!recent.iter().any(|e| e.message == "bug131-marker"));
    }

    #[test]
    fn test_remote_syslog_hot_reconfigure() {
        reconfigure_syslog("127.0.0.1:1514");
        {
            let g = syslog_store().read().unwrap();
            let t = g.as_ref().expect("syslog target must be set");
            assert_eq!(t.dest, "127.0.0.1:1514");
        }

        reconfigure_syslog("127.0.0.1:2514");
        {
            let g = syslog_store().read().unwrap();
            let t = g.as_ref().expect("syslog target must be updated live");
            assert_eq!(t.dest, "127.0.0.1:2514");
        }

        reconfigure_syslog("");
        {
            let g = syslog_store().read().unwrap();
            assert!(g.is_none(), "empty address must disable remote_syslog");
        }
    }

    #[test]
    fn test_redact_sensitive_masks_all_secret_types() {
        let raw = "err https://api.telegram.org/bot123456:AAH_xyz123/getUpdates \
            token=vk1.a.secretToken999 link=https://vk.com/call/join/AbCdEf123 \
            access_token=tok_abc&password=MyPass!1 CSQTT_PASSWORD=supersecret \
            session_key=s3ss10n vless://550e8400-e29b-41d4-a716-446655440000@1.2.3.4:443 \
            https://discord.com/api/webhooks/12345/abcdef \
            https://hooks.slack.com/services/T00/B00/XXX";
        let red = redact_sensitive(raw);
        assert!(!red.contains("AAH_xyz123"), "tg token leaked: {red}");
        assert!(!red.contains("secretToken999"), "vk1.a leaked: {red}");
        assert!(!red.contains("AbCdEf123"), "vk call link leaked: {red}");
        assert!(!red.contains("tok_abc"), "access_token leaked: {red}");
        assert!(!red.contains("MyPass!1"), "password leaked: {red}");
        assert!(!red.contains("supersecret"), "CSQTT_PASSWORD leaked: {red}");
        assert!(!red.contains("s3ss10n"), "session_key leaked: {red}");
        assert!(!red.contains("550e8400-e29b-41d4-a716-446655440000"), "vless uuid leaked: {red}");
        assert!(!red.contains("12345/abcdef"), "discord webhook leaked: {red}");
        assert!(!red.contains("T00/B00/XXX"), "slack webhook leaked: {red}");
    }

    #[test]
    fn test_redact_sensitive_masks_proxy_uris_bearer_cookie_and_clash_secret() {
        let raw = "trojan://TrojanPass99@1.2.3.4:443?sni=example.com \
            ss://YWVzLTI1Ni1nY206cGFzc3dvcmQ=@5.6.7.8:8388#node1 \
            ss://YmFzZTY0X3NlY3JldF9wYXlsb2Fk#node2 \
            vmess://eyJ2IjoiMiIsImlkIjoiYWJjZDEyMzQifQ== \
            hysteria2://Hy2SecretAuth!@9.9.9.9:443/?insecure=1 \
            Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.secret \
            Cookie: xr_session=1700000000.deadbeefcafebabe; Path=/ \
            http://127.0.0.1:9090/logs?secret=ClashApiKey777&level=info";
        let red = redact_sensitive(raw);
        assert!(!red.contains("TrojanPass99"), "trojan pass leaked: {red}");
        assert!(red.contains("trojan://***@1.2.3.4:443"), "trojan host lost: {red}");
        assert!(!red.contains("YWVzLTI1Ni1nY206cGFzc3dvcmQ="), "ss userinfo leaked: {red}");
        assert!(red.contains("ss://***@5.6.7.8:8388#node1"), "ss host lost: {red}");
        assert!(!red.contains("YmFzZTY0X3NlY3JldF9wYXlsb2Fk"), "ss base64 leaked: {red}");
        assert!(!red.contains("eyJ2IjoiMiIsImlkIjoiYWJjZDEyMzQifQ=="), "vmess payload leaked: {red}");
        assert!(!red.contains("Hy2SecretAuth!"), "hysteria2 auth leaked: {red}");
        assert!(red.contains("hysteria2://***@9.9.9.9:443"), "hysteria2 host lost: {red}");
        assert!(!red.contains("eyJhbGciOiJIUzI1NiJ9.secret"), "bearer token leaked: {red}");
        assert!(!red.contains("1700000000.deadbeefcafebabe"), "xr_session leaked: {red}");
        assert!(red.contains("xr_session=***; Path=/"), "cookie tail lost: {red}");
        assert!(!red.contains("ClashApiKey777"), "clash secret leaked: {red}");
        assert!(red.contains("secret=***&level=info"), "clash query tail lost: {red}");
    }

    #[test]
    fn regression_br29_redact_vk_ru_call_link_and_rci_tokens() {
        let raw = "link=https://vk.ru/call/join/SECRET_HASH_12345 X-Ndma-Tkn: NdmaSecret99 rci_token=RciSec77 profile_token: ProfSec88";
        let red = redact_sensitive(raw);
        assert!(!red.contains("SECRET_HASH_12345"), "vk.ru call hash leaked: {red}");
        assert!(!red.contains("NdmaSecret99"), "X-Ndma-Tkn leaked: {red}");
        assert!(!red.contains("RciSec77"), "rci_token leaked: {red}");
        assert!(!red.contains("ProfSec88"), "profile_token leaked: {red}");
    }
}