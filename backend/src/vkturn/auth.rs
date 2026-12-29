use std::time::Duration;
use crate::config::VkTurnConfig;
use super::*;

pub fn parse_call_link(raw: &str) -> Result<String, String> {
    static HASH_RE: std::sync::OnceLock<regex_lite::Regex> = std::sync::OnceLock::new();
    static LINK_RE: std::sync::OnceLock<regex_lite::Regex> = std::sync::OnceLock::new();
    let s = raw.trim();
    let hash_re = HASH_RE.get_or_init(|| regex_lite::Regex::new(r"^[A-Za-z0-9_\-]{8,128}$").unwrap());
    if s.to_ascii_lowercase().contains("telemost.yandex") {
        return Err("Ядро csqtt работает только со звонками ВКонтакте — ссылка Телемоста не подойдёт".into());
    }
    let link_re = LINK_RE.get_or_init(|| {
        regex_lite::Regex::new(r"(?i)^(?:https://)?(?:(?:www|m)\.)?vk\.(?:com|ru)/call/join/([^?#/\s]+)/?(?:[?#][^\s]*)?$").unwrap()
    });
    let hash = if let Some(c) = link_re.captures(s) {
        c[1].to_string()
    } else if hash_re.is_match(s) {
        s.to_string()
    } else {
        return Err("Нужна ссылка на звонок ВКонтакте вида https://vk.com/call/join/…".into());
    };
    if !hash_re.is_match(&hash) {
        return Err("Нужна ссылка на звонок ВКонтакте вида https://vk.com/call/join/…".into());
    }
    Ok(hash)
}

/// Каноничный вид ссылки для хранения: https://vk.com/call/join/<хеш>
pub fn normalize_call_link(raw: &str) -> Result<String, String> {
    parse_call_link(raw).map(|h| format!("https://vk.com/call/join/{h}"))
}

/// Новая ссылка становится основной; запасные остаются в прежнем порядке, без дублей, не больше MAX_LINKS.
/// Ссылки сравниваются по хешу звонка.
pub fn with_primary_link(links: &[String], primary: &str) -> Result<Vec<String>, String> {
    let primary = normalize_call_link(primary)?;
    let mut out = vec![primary];
    for l in links {
        if let Ok(n) = normalize_call_link(l) {
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out.truncate(MAX_LINKS);
    Ok(out)
}

/// "host:port": IPv4 или домен, порт 1..65535
pub fn validate_peer(peer: &str) -> Result<(), String> {
    static PEER_RE: std::sync::OnceLock<regex_lite::Regex> = std::sync::OnceLock::new();
    let re = PEER_RE.get_or_init(|| regex_lite::Regex::new(r"^([A-Za-z0-9\-\.]{1,253}):([0-9]{1,5})$").unwrap());
    let caps = re.captures(peer.trim()).ok_or("Адрес сервера должен быть вида host:port")?;
    let port: u32 = caps[2].parse().map_err(|_| "Неверный порт")?;
    if port == 0 || port > 65535 {
        return Err("Порт вне диапазона 1–65535".into());
    }
    Ok(())
}

/// Разбор ссылки профиля csqtt (как в focsq: csqtt://connect?v=2&host=...&peer=46000&password=... или csqtt://pass@host:port)
pub fn decrypt_csqtt_link(raw: &str) -> Option<String> {
    use base64::Engine;
    use sha2::Digest;
    let payload = raw.trim().strip_prefix("csqtt://")?;
    if payload.len() > 16384 { return None; }
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(payload))
        .or_else(|_| base64::engine::general_purpose::STANDARD.decode(payload))
        .ok()?;
    if bytes.len() < 28 { return None; }
    let nonce: [u8; 12] = bytes[..12].try_into().ok()?;
    let digest = sha2::Sha256::digest(b"csqtt-chiper-key");
    let key = ring::aead::UnboundKey::new(&ring::aead::AES_256_GCM, &digest).ok()?;
    let key = ring::aead::LessSafeKey::new(key);
    let mut encrypted = bytes[12..].to_vec();
    let plain = key.open_in_place(ring::aead::Nonce::assume_unique_for_key(nonce), ring::aead::Aad::empty(), &mut encrypted).ok()?;
    let decoded = std::str::from_utf8(plain).ok()?.trim();
    if decoded.starts_with("csqtt://") {
        Some(decoded.to_string())
    } else if decoded.starts_with("connect?") || decoded.contains('@') {
        Some(format!("csqtt://{decoded}"))
    } else if decoded.contains("host=") {
        Some(format!("csqtt://connect?{decoded}"))
    } else {
        None
    }
}

fn decode_csqtt_component(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut result = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            result.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            result.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(result).ok()
}

fn repair_glued_csqtt_query(query: &str) -> Option<String> {
    static RE: std::sync::OnceLock<regex_lite::Regex> = std::sync::OnceLock::new();
    static GLUED_KEY_RE: std::sync::OnceLock<regex_lite::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        regex_lite::Regex::new(r"(?i)^v=2host=([a-z0-9.-]+)&?peer=([0-9]+)&?password=([^&;]+)$").unwrap()
    });
    let glued_key_re = GLUED_KEY_RE.get_or_init(|| {
        regex_lite::Regex::new(r"(?i)(?:v|host|peer|password|client|hashes|token|workers|power)=").unwrap()
    });
    let caps = re.captures(query)?;
    if glued_key_re.is_match(&caps[3]) {
        return None;
    }
    Some(format!("v=2&host={}&peer={}&password={}", &caps[1], &caps[2], &caps[3]))
}

const MAX_LINK_DECRYPT_DEPTH: usize = 3;

/// BUG-122: хост пира не должен быть loopback/unspecified (`127.0.0.0/8`, `0.0.0.0/8`) или `localhost`.
/// Принимает как голый хост, так и `host:port`.
pub(crate) fn is_disallowed_peer_host(host_or_addr: &str) -> bool {
    let s = host_or_addr.trim();
    let host = match s.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => s,
    };
    let host = host.trim().trim_end_matches('.');
    if host.eq_ignore_ascii_case("localhost") || host.to_ascii_lowercase().ends_with(".localhost") {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        return ip.is_loopback() || ip.is_unspecified() || ip.octets()[0] == 0;
    }
    false
}

pub fn parse_csqtt_link(raw: &str) -> Option<(String, String)> {
    parse_csqtt_link_depth(raw, 0)
}

fn parse_csqtt_link_depth(raw: &str, depth: usize) -> Option<(String, String)> {
    if depth >= MAX_LINK_DECRYPT_DEPTH {
        return None;
    }
    let s = raw.trim();
    if !s.starts_with("csqtt://") {
        return None;
    }
    if !s.starts_with("csqtt://connect?") && !s[8..].contains('@') {
        let decoded = decrypt_csqtt_link(s)?;
        return parse_csqtt_link_depth(&decoded, depth + 1);
    }
    if s.starts_with("csqtt://connect?") {
        let raw_query = s.trim_start_matches("csqtt://connect?");
        let repaired = repair_glued_csqtt_query(raw_query);
        let query = repaired.as_deref().unwrap_or(raw_query);
        let mut fields = std::collections::HashMap::new();
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=')?;
            let key = decode_csqtt_component(key)?;
            if !matches!(key.as_str(), "v" | "host" | "peer" | "password") || fields.contains_key(&key) {
                return None;
            }
            fields.insert(key, decode_csqtt_component(value)?);
        }
        if fields.get("v")?.as_str() != "2" { return None; }
        let host = fields.get("host")?;
        let password = fields.get("password")?;
        let port = fields.get("peer")?.parse::<u16>().ok().filter(|p| *p > 0)?;
        if is_disallowed_peer_host(host) { return None; }
        if password.chars().any(char::is_whitespace) { return None; }
        let addr = format!("{host}:{port}");
        validate_peer(&addr).ok()?;
        validate_password(password).ok()?;
        return Some((addr, password.clone()));
    }
    let rest = s.trim_start_matches("csqtt://");
    if let Some((pw, addr)) = rest.split_once('@') {
        if !pw.is_empty() && !addr.is_empty() {
            if is_disallowed_peer_host(addr) { return None; }
            validate_peer(addr).ok()?;
            let password = decode_csqtt_component(pw)?;
            if password.chars().any(char::is_whitespace) { return None; }
            validate_password(&password).ok()?;
            return Some((addr.to_string(), password));
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsqttProfile {
    pub peer: String,
    pub password: String,
    pub links: Vec<String>,
    pub token: Option<String>,
    pub power: Option<u8>,
    pub threads_limit: Option<u8>,
    pub sub_uuid: Option<String>,
    pub name: Option<String>,
    pub cert_fingerprint: Option<String>,
}

/// Полный профиль для сохранения: поля, влияющие на подключение, не отбрасываются.
pub fn parse_csqtt_profile(raw: &str) -> Option<CsqttProfile> {
    parse_csqtt_profile_depth(raw, 0)
}

fn parse_csqtt_profile_depth(raw: &str, depth: usize) -> Option<CsqttProfile> {
    if depth >= MAX_LINK_DECRYPT_DEPTH {
        return None;
    }
    let s = raw.trim();
    let payload = s.strip_prefix("csqtt://")?;
    if !payload.starts_with("connect?") {
        if payload.contains('@') {
            let (peer, password) = parse_csqtt_link_depth(s, depth)?;
            return Some(CsqttProfile {
                peer,
                password,
                links: vec![],
                token: None,
                power: None,
                threads_limit: None,
                sub_uuid: None,
                name: None,
                cert_fingerprint: None,
            });
        }
        return parse_csqtt_profile_depth(&decrypt_csqtt_link(s)?, depth + 1);
    }
    let raw_query = payload.strip_prefix("connect?")?.replace("&amp;", "&");
    let query = repair_glued_csqtt_query(&raw_query).unwrap_or(raw_query);
    let mut fields = std::collections::HashMap::new();
    for part in query.split(['&', ';']) {
        if part.is_empty() { continue; }
        let (raw_key, value) = part.split_once('=')?;
        let key = decode_csqtt_component(raw_key)?;
        if !matches!(
            key.as_str(),
            "v" | "host"
                | "peer"
                | "password"
                | "hashes"
                | "links"
                | "token"
                | "power"
                | "workers"
                | "threadsLimit"
                | "threads_limit"
                | "subUuid"
                | "sub_uuid"
                | "name"
                | "title"
                | "client"
                | "fp"
                | "cert_fp"
                | "certFingerprint"
        ) || fields.insert(key, value.to_string()).is_some()
        {
            return None;
        }
    }
    let field = |key: &str| fields.get(key).and_then(|v| decode_csqtt_component(v));
    if field("v")?.as_str() != "2" || fields.contains_key("power") && fields.contains_key("workers") { return None; }
    let host = field("host")?;
    if is_disallowed_peer_host(&host) { return None; }
    let port = field("peer")?.parse::<u16>().ok().filter(|p| *p > 0)?;
    let peer = format!("{host}:{port}");
    validate_peer(&peer).ok()?;
    let password = field("password")?;
    if password.chars().any(char::is_whitespace) { return None; }
    validate_password(&password).ok()?;
    let mut links = Vec::new();
    for key in ["hashes", "links"] {
        if let Some(raw_hashes) = fields.get(key) {
            for raw_hash in raw_hashes.split(['+', ',']) {
                let value = decode_csqtt_component(raw_hash)?;
                let hash = parse_call_link(&value).ok()?;
                if hash.len() < 16 || links.len() >= MAX_LINKS || links.iter().any(|h| h == &hash) {
                    return None;
                }
                links.push(hash);
            }
        }
    }
    let token = if fields.contains_key("token") {
        let value = field("token")?;
        if value.is_empty() || value.len() > 4096 || value.chars().any(char::is_whitespace) { return None; }
        Some(value)
    } else { None };
    if token.is_some() && !links.is_empty() { return None; }
    let threads_limit = field("threadsLimit")
        .or_else(|| field("threads_limit"))
        .and_then(|raw| raw.parse::<u32>().ok())
        .filter(|n| *n > 0)
        .map(|n| WorkerLimits::normalize_count(n.min(100) as u8, None));
    let power = if fields.contains_key("power") || fields.contains_key("workers") {
        let raw = field(if fields.contains_key("power") { "power" } else { "workers" })?;
        let value = raw.parse::<u32>().ok().filter(|n| *n > 0)?;
        Some(WorkerLimits::normalize_count(value.min(100) as u8, threads_limit))
    } else { None };
    let sub_uuid = field("subUuid")
        .or_else(|| field("sub_uuid"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let name = field("name")
        .or_else(|| field("title"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let raw_fp = if fields.contains_key("fp") {
        Some(field("fp")?)
    } else if fields.contains_key("cert_fp") {
        Some(field("cert_fp")?)
    } else if fields.contains_key("certFingerprint") {
        Some(field("certFingerprint")?)
    } else {
        None
    };
    let cert_fingerprint = match raw_fp {
        Some(raw) => {
            let norm = validate_server_cert_fingerprint(&raw).ok()?;
            (!norm.is_empty()).then_some(norm)
        }
        None => None,
    };
    Some(CsqttProfile {
        peer,
        password,
        links,
        token,
        power,
        threads_limit,
        sub_uuid,
        name,
        cert_fingerprint,
    })
}

/// Пользователь может ввести только IP/домен — PEER-порт сервера csqtt по умолчанию подставляется сам.
/// Также поддерживаются ссылки csqtt:// (извлекается хост:порт).
pub fn normalize_peer(raw: &str) -> Result<String, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Ok(String::new());
    }
    if let Some((addr, _)) = parse_csqtt_link(s) {
        validate_peer(&addr)?;
        return Ok(addr);
    }
    let with_port = if s.contains(':') { s.to_string() } else { format!("{s}:{DEFAULT_SERVER_PORT}") };
    validate_peer(&with_port)?;
    Ok(with_port)
}

/// Пароль передаётся клиенту переменной окружения, из него выводится ключ шифрования туннеля.
pub fn validate_password(pw: &str) -> Result<(), String> {
    if pw.is_empty() {
        return Err("Укажите пароль подключения к серверу csqtt".into());
    }
    if pw.chars().count() > 128 {
        return Err("Пароль подключения слишком длинный (больше 128 символов)".into());
    }
    if pw.chars().any(|c| c.is_control()) {
        return Err("Пароль подключения не должен содержать переводы строк и управляющие символы".into());
    }
    Ok(())
}

/// Чтение счетчиков (rx_bytes, tx_bytes) виртуального интерфейса туннеля (csq0).
/// Читается напрямую из системного /proc/net/dev (пассивно, 0% CPU).
pub fn read_tun_interface_bytes(iface_name: &str) -> (u64, u64) {
    #[cfg(target_os = "linux")]
    if let Ok(content) = std::fs::read_to_string("/proc/net/dev") {
        for line in content.lines().skip(2) {
            if let Some((iface_part, stats_part)) = line.split_once(':') {
                if iface_part.trim() == iface_name {
                    let mut iter = stats_part.split_whitespace();
                    let rx_val = iter.next().and_then(|s| s.parse::<u64>().ok());
                    let tx_val = iter.nth(7).and_then(|s| s.parse::<u64>().ok());
                    return (rx_val.unwrap_or(0), tx_val.unwrap_or(0));
                }
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = iface_name;
    (0, 0)
}

/// Лимиты и нормализация числа потоков (порт WorkerLimits из focsq: 5 или кратно 10 до 100).
pub struct WorkerLimits;

impl WorkerLimits {
    pub const ALLOWED_STEPS: &'static [u8] = &[5, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100];

    pub fn normalize_count(requested: u8, threads_limit: Option<u8>) -> u8 {
        crate::config::normalize_vkturn_power(requested, threads_limit)
    }
}

/// Возвращает активный профиль сервера, если он задан и существует в `cfg.profiles`.
pub fn active_profile(cfg: &VkTurnConfig) -> Option<&crate::config::VkTurnProfile> {
    let id = cfg.active_profile_id.as_deref()?;
    cfg.profiles.iter().find(|p| p.id == id)
}

/// Число потоков для `-n` с учётом активного профиля, `exact_workers` и `threads_limit`.
pub fn effective_workers(cfg: &VkTurnConfig) -> u32 {
    if let Some(prof) = active_profile(cfg) {
        let base = if cfg.streams > 0 { cfg.streams } else { prof.power };
        if cfg.exact_workers {
            let capped = prof
                .threads_limit
                .map(|lim| base.min(lim.max(3)))
                .unwrap_or(base);
            return (capped as u32).clamp(3, MAX_WORKERS);
        }
        return WorkerLimits::normalize_count(base, prof.threads_limit) as u32;
    }
    let wanted = if cfg.streams == 0 {
        let links_count = call_hashes(cfg).len().max(1) as u32;
        (links_count * WORKERS_PER_GROUP).clamp(WORKERS_PER_GROUP, DEFAULT_WORKERS)
    } else {
        cfg.streams as u32
    };
    if cfg.exact_workers {
        wanted.clamp(3, MAX_WORKERS)
    } else {
        WorkerLimits::normalize_count(wanted.min(100) as u8, None) as u32
    }
}

/// Хеши звонков для `-vk` (без дублей, в порядке приоритета).
pub fn call_hashes(cfg: &VkTurnConfig) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in &cfg.links {
        if let Ok(h) = parse_call_link(l) {
            if !out.contains(&h) {
                out.push(h);
            }
        }
    }
    out.truncate(MAX_LINKS);
    out
}

/// Возвращает активный токен VK с учётом вшитого токена активного профиля и личного `vk_token`.
pub fn selected_vk_token(cfg: &VkTurnConfig) -> Option<&str> {
    if normalize_vk_hash_mode(&cfg.vk_hash_mode) == "manual" && cfg.auth_mode == "manual" {
        return None;
    }
    let prof_token = active_profile(cfg)
        .and_then(|p| p.token.as_deref())
        .or(cfg.profile_token.as_deref())
        .filter(|value| !value.trim().is_empty());
    let personal_token = cfg
        .vk_token
        .as_deref()
        .filter(|value| !value.trim().is_empty());
    match cfg.auth_mode.as_str() {
        "manual" => None,
        "profile_token" => prof_token.or(personal_token),
        _ => prof_token.or(personal_token),
    }
}

/// Единая функция вычисления эффективных режимов `(vk_auth_mode, vk_hash_mode)` для
/// `validate_auth_source`, `restart`, `supervise` и `build_client_args_*` (BUG-059).
/// Исключает рассинхрон при `auth_mode == "manual" && vk_hash_mode == "auto_js"`.
pub fn resolve_effective_auth_modes(cfg: &VkTurnConfig) -> (&'static str, &'static str) {
    let am = normalize_vk_auth_mode(&cfg.vk_auth_mode);
    if am == "vk_teams" {
        return ("vk_teams", "manual");
    }
    let hm = normalize_vk_hash_mode(&cfg.vk_hash_mode);
    if cfg.auth_mode == "manual" {
        if hm == "auto_js" && (!cfg.vk_js_bootstrap.trim().is_empty() || selected_vk_token(cfg).is_some()) {
            return ("auto_js", "auto_js");
        }
        let eff_am = if am == "auto_js" { "vkcalls" } else { am };
        let eff_hm = if hm == "auto_js" { "manual" } else { hm };
        return (eff_am, eff_hm);
    }
    if am == "auto_js" {
        return ("auto_js", "auto_js");
    }
    (am, hm)
}

/// Строгая проверка источника звонков в зависимости от выбранного режима `vk_hash_mode` / `auth_mode`.
pub fn validate_auth_source(cfg: &VkTurnConfig) -> Result<(), String> {
    let (eff_am, eff_hm) = resolve_effective_auth_modes(cfg);
    if eff_am == "vk_teams" {
        return Ok(());
    }
    match eff_hm {
        "auto_js" => {
            if !cfg.vk_js_bootstrap.trim().is_empty() || selected_vk_token(cfg).is_some() {
                return Ok(());
            }
            Err("Выбран режим «Авто ВК», но вход в аккаунт VK не выполнен. Авторизуйтесь во вкладке «Авторизация VK».".into())
        }
        "manual" => {
            if call_hashes(cfg).is_empty() {
                return Err("Выбран ручной режим хешей, но не указано ни одной ссылки на звонок ВКонтакте".into());
            }
            Ok(())
        }
        _ => {
            // auto_api
            if selected_vk_token(cfg).is_some() {
                return Ok(());
            }
            Err("Выбран режим «Авто API», но вход в аккаунт VK не выполнен. Авторизуйтесь через VK или переключитесь на ручные ссылки.".into())
        }
    }
}

/// Маскирование хеша звонка VK для безопасного логирования.
pub fn mask_call_hash(hash: &str) -> String {
    let h = hash.trim();
    if h.is_empty() {
        return String::new();
    }
    format!("{}…", h.chars().take(4).collect::<String>())
}

/// Маскирование токена VK в логах и API.
pub fn mask_vk_token(token: &str) -> String {
    let t = token.trim();
    if t.is_empty() {
        return String::new();
    }
    if t.starts_with("vk1.a.") {
        "vk1.a.***".to_string()
    } else {
        "[REDACTED]".to_string()
    }
}

/// Результат разбора OAuth-редиректа VK (порт `auth_url.dart` из `focsq`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VkAuthCapture {
    pub host: String,
    pub path: String,
    pub keys: Vec<String>,
    pub access_token: Option<String>,
    pub code: Option<String>,
    pub error: Option<String>,
    pub error_description: Option<String>,
    pub silent_token: bool,
    pub expires_in: Option<String>,
    pub user_id: Option<u64>,
}

fn unwrap_evaluated_url(raw: &str) -> String {
    let mut v = raw.trim().to_string();
    if v.len() >= 2 {
        let bytes = v.as_bytes();
        if (bytes[0] == b'"' && bytes[v.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[v.len() - 1] == b'\'')
        {
            v = v[1..v.len() - 1].to_string();
        }
    }
    v.replace("\\\"", "\"").replace("\\/", "/")
}

pub fn is_vk_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    h == "vk.com" || h.ends_with(".vk.com") || h == "vk.ru" || h.ends_with(".vk.ru")
}

fn read_url_pairs(raw: &str, out: &mut std::collections::BTreeMap<String, String>) {
    if raw.is_empty() {
        return;
    }
    for part in raw.split('&') {
        if part.is_empty() {
            continue;
        }
        let (k, v) = part.split_once('=').unwrap_or((part, ""));
        let key = decode_csqtt_component(k).unwrap_or_else(|| k.to_string());
        if key.is_empty() {
            continue;
        }
        let val = decode_csqtt_component(v).unwrap_or_else(|| v.to_string());
        out.insert(key, val);
    }
}

fn looks_like_silent_token(value: Option<&str>) -> bool {
    let Some(v) = value else { return false };
    static SILENT_RE: std::sync::OnceLock<regex_lite::Regex> = std::sync::OnceLock::new();
    let re = SILENT_RE.get_or_init(|| {
        regex_lite::Regex::new(r#"(?i)\\?["']?type\\?["']?\s*[:=]\s*\\?["']?silent_token"#).unwrap()
    });
    re.is_match(v)
}

/// Разбор URL редиректа OAuth VK (как `parseVkAuthUrl` в `focsq/frontend/lib/service/vk/auth_url.dart`)
/// или приём чистого токена (`vk1.a.*`).
/// Поддерживает query и fragment (при совпадении ключей приоритет у fragment),
/// проверяет принадлежность хоста `vk.com` / `vk.ru` и явно детектирует `silent_token`.
pub fn parse_vk_auth_url(raw: &str) -> Result<VkAuthCapture, String> {
    let value = unwrap_evaluated_url(raw);
    if value.is_empty() {
        return Err("Вставьте итоговую ссылку из адресной строки браузера после входа в VK или чистый токен".into());
    }

    // Если передан URL (начинается со схемы http:// или https://) — строго валидируем хост VK.
    if value.contains("://") {
        let parsed = reqwest::Url::parse(&value)
            .map_err(|_| "Некорректный формат ссылки авторизации VK".to_string())?;
        let host = parsed.host_str().unwrap_or("");
        if host.is_empty() || !is_vk_host(host) {
            return Err(format!(
                "Ссылка не принадлежит ВКонтакте (получен хост «{host}»). Ожидается адрес на vk.ru или vk.com."
            ));
        }

        let (before_frag, fragment) = match value.split_once('#') {
            Some((a, b)) => (a, b),
            None => (value.as_str(), ""),
        };
        let query = before_frag.split_once('?').map(|(_, q)| q).unwrap_or("");

        let mut params = std::collections::BTreeMap::new();
        read_url_pairs(query, &mut params);
        // Фрагмент читается вторым: при совпадении имени он приоритетнее.
        read_url_pairs(fragment, &mut params);

        if params.is_empty() {
            return Err("В ссылке VK отсутствуют параметры авторизации (access_token). Дождитесь перенаправления на blank.html.".into());
        }

        let non_empty = |k: &str| {
            params
                .get(k)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let text_param = |k: &str| non_empty(k).map(|s| s.replace('+', " "));

        let silent_token = params.contains_key("silent_token")
            || looks_like_silent_token(params.get("payload").map(String::as_str))
            || looks_like_silent_token(params.get("type").map(String::as_str))
            || looks_like_silent_token(Some(fragment));

        let access_token = non_empty("access_token");
        let error = non_empty("error").or_else(|| non_empty("error_code"));
        let error_description =
            text_param("error_description").or_else(|| text_param("error_msg"));
        let user_id = non_empty("user_id").and_then(|s| s.parse::<u64>().ok());

        let capture = VkAuthCapture {
            host: host.to_string(),
            path: parsed.path().to_string(),
            keys: params.keys().cloned().collect(),
            access_token,
            code: non_empty("code"),
            error,
            error_description,
            silent_token,
            expires_in: non_empty("expires_in"),
            user_id,
        };

        if capture.silent_token && capture.access_token.is_none() {
            return Err(
                "VK вернул промежуточный silent_token вместо access_token. Повторите вход через кнопку «Войти через VK» (откройте ссылку заново и скопируйте итоговый адрес страницы blank.html)."
                    .into(),
            );
        }
        if let Some(ref err) = capture.error {
            if capture.access_token.is_none() {
                let desc = capture
                    .error_description
                    .as_deref()
                    .unwrap_or("авторизация отклонена");
                return Err(format!("VK вернул ошибку авторизации ({err}): {desc}"));
            }
        }
        if capture.access_token.is_none() {
            return Err("В ссылке VK не найден access_token. Убедитесь, что скопировали полный адрес после перенаправления на blank.html.".into());
        }
        return Ok(capture);
    }

    // Фрагмент без схемы (#access_token=...&user_id=...)
    let stripped = value.trim_start_matches('#').trim_start_matches('?');
    if stripped.contains("access_token=") || stripped.contains("silent_token") {
        let mut params = std::collections::BTreeMap::new();
        read_url_pairs(stripped, &mut params);
        let silent = params.contains_key("silent_token")
            || looks_like_silent_token(params.get("payload").map(String::as_str))
            || looks_like_silent_token(params.get("type").map(String::as_str))
            || looks_like_silent_token(Some(stripped));
        let access_token = params
            .get("access_token")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if silent && access_token.is_none() {
            return Err(
                "VK вернул промежуточный silent_token вместо access_token. Повторите вход через кнопку «Войти через VK» и скопируйте итоговый адрес страницы blank.html."
                    .into(),
            );
        }
        if let Some(tok) = access_token {
            let user_id = params.get("user_id").and_then(|s| s.trim().parse::<u64>().ok());
            return Ok(VkAuthCapture {
                host: "oauth.vk.ru".to_string(),
                path: "/blank.html".to_string(),
                keys: params.keys().cloned().collect(),
                access_token: Some(tok),
                code: None,
                error: None,
                error_description: None,
                silent_token: silent,
                expires_in: params.get("expires_in").cloned(),
                user_id,
            });
        }
    }

    // Чистый токен (vk1.a.* или длинная строка без пробелов и '=')
    if !value.chars().any(char::is_whitespace)
        && (value.starts_with("vk1.a.") || (!value.contains('=') && value.len() >= 20))
    {
        return Ok(VkAuthCapture {
            host: String::new(),
            path: String::new(),
            keys: vec!["access_token".into()],
            access_token: Some(value),
            code: None,
            error: None,
            error_description: None,
            silent_token: false,
            expires_in: None,
            user_id: None,
        });
    }

    Err("Не удалось найти access_token в предоставленной ссылке или строке".into())
}

/// Обратная совместимость: обёртка над `parse_vk_auth_url`.
pub fn parse_vk_redirect_hash(fragment_or_url: &str) -> Result<(String, Option<u64>), String> {
    let cap = parse_vk_auth_url(fragment_or_url)?;
    let tok = cap
        .access_token
        .ok_or_else(|| "Не удалось найти access_token".to_string())?;
    Ok((tok, cap.user_id))
}

/// Формирование строки инициализации csqtt-client в формате VK_JS_BOOTSTRAP:<base64-json>\n
pub fn format_vk_bootstrap_line(token: &str, user_id: u64) -> String {
    let payload = serde_json::json!({
        "token": token.trim(),
        "access_token": token.trim(),
        "user_id": user_id,
    });
    let raw = serde_json::to_string(&payload).unwrap_or_default();
    let b64 = crate::adguard::base64_encode(raw.as_bytes());
    format!("VK_JS_BOOTSTRAP:{b64}\n")
}

/// Формирует валидную строку `VK_JS_BOOTSTRAP:<base64-json>\n` для stdin csqtt-client (`vk_js_calls::Bootstrap`).
/// Принимает как сохранённый `vk_js_bootstrap` (префикс, base64, JSON или токен), так и OAuth-токен при `auto_js`.
pub fn format_vk_js_bootstrap_stdin_line(cfg: &VkTurnConfig) -> Option<String> {
    if normalize_vk_auth_mode(&cfg.vk_auth_mode) == "vk_teams" {
        return None;
    }
    use base64::Engine;
    let raw = cfg.vk_js_bootstrap.trim();
    if !raw.is_empty() {
        let candidate = raw.strip_prefix("VK_JS_BOOTSTRAP:").unwrap_or(raw).trim();
        if let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(candidate) {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&decoded) {
                if v.get("token").and_then(|t| t.as_str()).is_some_and(|t| !t.trim().is_empty()) {
                    return Some(format!("VK_JS_BOOTSTRAP:{candidate}\n"));
                }
            }
        }
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(candidate) {
            if v.get("token").and_then(|t| t.as_str()).is_some_and(|t| !t.trim().is_empty()) {
                let b64 = base64::engine::general_purpose::STANDARD.encode(candidate.as_bytes());
                return Some(format!("VK_JS_BOOTSTRAP:{b64}\n"));
            }
        }
        if let Ok((tok, uid)) = parse_vk_redirect_hash(candidate) {
            return Some(format_vk_bootstrap_line(&tok, uid.or(cfg.vk_user_id).unwrap_or(0)));
        }
        return None;
    }
    if normalize_vk_hash_mode(&cfg.vk_hash_mode) == "auto_js"
        || normalize_vk_auth_mode(&cfg.vk_auth_mode) == "auto_js"
    {
        if let Some(tok) = selected_vk_token(cfg) {
            return Some(format_vk_bootstrap_line(tok, cfg.vk_user_id.unwrap_or(0)));
        }
    }
    None
}

/// Коды ошибок VK API, означающие недействительный/отозванный токен (порт focsq + 1116).
pub const TOKEN_INVALID_CODES: &[i64] = &[4, 5, 27, 28, 1116];

pub fn is_token_invalid_code(code: i64) -> bool {
    TOKEN_INVALID_CODES.contains(&code)
}

/// Расчет необходимого числа звонков по числу воркеров: ceil(workers / WORKERS_PER_GROUP), от 1 до MAX_LINKS (6).
pub fn call_count_for_workers(workers: u32) -> usize {
    let w = workers.max(1);
    w.div_ceil(WORKERS_PER_GROUP).clamp(1, MAX_LINKS as u32) as usize
}

/// Результат создания пакета звонков `VkAutoCallsManager` (порт `auto_calls.dart` из `focsq`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VkCallsBatch {
    pub call_ids: Vec<String>,
    pub hashes: Vec<String>,
    pub requested_calls: usize,
}

impl VkCallsBatch {
    pub fn needs_worker_redistribution(&self) -> bool {
        self.hashes.len() < self.requested_calls
    }
}

/// Менеджер автозвонков через VK API `calls.start` / `calls.forceFinish` (порт `VkAutoCallsManager` из `focsq`).
/// Тайминги: 80 мс при `<= 4` звонков, 202 мс при `> 4`. Мгновенная остановка при `tokenInvalid` (коды 4/5/27/28/1116).
pub struct VkAutoCallsManager {
    pub token_invalid_seen: bool,
    pub last_error: Option<String>,
}

impl Default for VkAutoCallsManager {
    fn default() -> Self {
        Self::new()
    }
}

impl VkAutoCallsManager {
    pub const SMALL_DELAY_MS: u64 = 80;
    pub const LARGE_DELAY_MS: u64 = 202;
    pub const MAX_ATTEMPTS_PER_CALL: usize = 3;

    pub fn new() -> Self {
        Self {
            token_invalid_seen: false,
            last_error: None,
        }
    }

    pub async fn create_for_workers(
        &mut self,
        http: &reqwest::Client,
        token: &str,
        workers: u32,
    ) -> Option<VkCallsBatch> {
        let tok = token.trim();
        if tok.is_empty() {
            return None;
        }
        let count = call_count_for_workers(workers);
        let delay = Duration::from_millis(if count <= 4 {
            Self::SMALL_DELAY_MS
        } else {
            Self::LARGE_DELAY_MS
        });
        let mut call_ids = Vec::with_capacity(count);
        let mut hashes = Vec::with_capacity(count);
        self.token_invalid_seen = false;
        self.last_error = None;

        for slot in 0..count {
            if slot > 0 {
                tokio::time::sleep(delay).await;
            }
            let mut started_slot = None;
            let mut slot_token_invalid = false;
            for _attempt in 0..Self::MAX_ATTEMPTS_PER_CALL {
                match start_vk_call_single(http, tok).await {
                    VkCallResult::Started { call_id, hash } => {
                        started_slot = Some((call_id, hash));
                        break;
                    }
                    VkCallResult::TokenInvalid { code, message } => {
                        self.token_invalid_seen = true;
                        self.last_error = Some(format!(
                            "Токен ВКонтакте недействителен (код {code}: {message}). Войдите заново во вкладке «Авторизация VK»."
                        ));
                        slot_token_invalid = true;
                        break;
                    }
                    VkCallResult::RateLimited(e) => {
                        self.last_error = Some(e);
                        tokio::time::sleep(Duration::from_millis(1000)).await;
                    }
                    VkCallResult::TransientError(e) => {
                        self.last_error = Some(e);
                    }
                }
            }
            if slot_token_invalid {
                // Мгновенно прекращаем все попытки (защита от бана)
                if !call_ids.is_empty() {
                    finish_vk_calls_batch(http, tok, &call_ids).await;
                }
                return None;
            }
            if let Some((cid, h)) = started_slot {
                crate::log_i!(
                    "[VK-туннель] Авто-звонок {cid} (хеш: {}) создан через API calls.start",
                    mask_call_hash(&h)
                );
                call_ids.push(cid);
                hashes.push(h);
            }
        }

        if hashes.is_empty() {
            return None;
        }
        Some(VkCallsBatch {
            call_ids,
            hashes,
            requested_calls: count,
        })
    }
}

/// Пейсер запросов к VK API (оставлен для обратной совместимости).
pub struct VkRequestPacer {
    min_interval: Duration,
    last_request: Option<std::time::Instant>,
}

impl VkRequestPacer {
    pub fn new(min_interval_ms: u64) -> Self {
        Self {
            min_interval: Duration::from_millis(min_interval_ms),
            last_request: None,
        }
    }

    pub async fn wait(&mut self) {
        if let Some(last) = self.last_request {
            let elapsed = last.elapsed();
            if elapsed < self.min_interval {
                tokio::time::sleep(self.min_interval - elapsed).await;
            }
        }
        self.last_request = Some(std::time::Instant::now());
    }
}

#[derive(Debug, Clone)]
pub enum VkCallResult {
    Started { call_id: String, hash: String },
    TokenInvalid { code: i64, message: String },
    RateLimited(String),
    TransientError(String),
}

pub async fn start_vk_call_single(http: &reqwest::Client, token: &str) -> VkCallResult {
    let url = "https://api.vk.ru/method/calls.start";
    let resp = match http
        .post(url)
        .header("Authorization", format!("Bearer {}", token.trim()))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .form(&[("v", "5.199")])
        .timeout(Duration::from_secs(8))
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => return VkCallResult::TransientError(format!("Сетевая ошибка calls.start: {e}")),
    };

    let json: serde_json::Value = match resp.json().await {
        Ok(j) => j,
        Err(e) => return VkCallResult::TransientError(format!("Ошибка парсинга JSON calls.start: {e}")),
    };

    if let Some(err) = json.get("error") {
        let code = err.get("error_code").and_then(|c| c.as_i64()).unwrap_or(0);
        let msg = err.get("error_msg").and_then(|m| m.as_str()).unwrap_or("Ошибка VK").to_string();
        if is_token_invalid_code(code) {
            return VkCallResult::TokenInvalid { code, message: msg };
        }
        if code == 6 {
            return VkCallResult::RateLimited(format!("VK API calls.start код 6: {msg}"));
        }
        return VkCallResult::TransientError(format!("VK API calls.start код {code}: {msg}"));
    }

    let Some(response) = json.get("response") else {
        return VkCallResult::TransientError("нет response в ответе calls.start".into());
    };

    let call_id = response.get("call_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let join_link = response.get("join_link").and_then(|v| v.as_str()).unwrap_or("");
    let ok_join_link = response.get("ok_join_link").and_then(|v| v.as_str()).unwrap_or("");

    let hash = if !ok_join_link.trim().is_empty() && !ok_join_link.contains('/') {
        ok_join_link.trim().to_string()
    } else if !join_link.trim().is_empty() {
        match parse_call_link(join_link) {
            Ok(h) => h,
            Err(e) => return VkCallResult::TransientError(e),
        }
    } else {
        match parse_call_link(ok_join_link) {
            Ok(h) => h,
            Err(e) => return VkCallResult::TransientError(e),
        }
    };

    if call_id.is_empty() || hash.is_empty() {
        return VkCallResult::TransientError("Пустой call_id или hash в calls.start".into());
    }

    VkCallResult::Started { call_id, hash }
}

/// Запуск легального звонка через официальный VK API calls.start (с до 3 повторных попыток, как в focsq).
/// При коде 6 (Too many requests per second) выдерживает паузу 1000 мс.
/// Возвращает Ok((call_id, hash)) или Err((is_token_invalid, error_message))
pub async fn start_vk_call(http: &reqwest::Client, token: &str) -> Result<(String, String), (bool, String)> {
    let mut last_err = "Не удалось выполнить запрос calls.start".to_string();
    for attempt in 0..3 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(AUTO_CALL_PACER_MS)).await;
        }
        match start_vk_call_single(http, token).await {
            VkCallResult::Started { call_id, hash } => return Ok((call_id, hash)),
            VkCallResult::TokenInvalid { code, message } => {
                return Err((true, format!("Токен ВКонтакте недействителен (код {code}: {message})")));
            }
            VkCallResult::RateLimited(e) => {
                last_err = e;
                tokio::time::sleep(Duration::from_millis(1000)).await;
            }
            VkCallResult::TransientError(e) => {
                last_err = e;
            }
        }
    }
    Err((false, last_err))
}

pub async fn finish_vk_call(http: &reqwest::Client, token: &str, call_id: &str) {
    if token.trim().is_empty() || call_id.trim().is_empty() {
        return;
    }
    let url = "https://api.vk.ru/method/calls.forceFinish";
    let _ = http
        .post(url)
        .header("Authorization", format!("Bearer {}", token.trim()))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .form(&[("v", "5.199"), ("call_id", call_id)])
        .timeout(Duration::from_secs(5))
        .send()
        .await;
}

/// Параллельное завершение всех звонков (как в focsq / finishAll)
pub async fn finish_vk_calls_batch(http: &reqwest::Client, token: &str, call_ids: &[String]) {
    if token.trim().is_empty() || call_ids.is_empty() {
        return;
    }
    let mut tasks = Vec::new();
    for cid in call_ids {
        let h = http.clone();
        let tok = token.trim().to_string();
        let id = cid.clone();
        tasks.push(tokio::spawn(async move {
            finish_vk_call(&h, &tok, &id).await;
        }));
    }
    for t in tasks {
        let _ = t.await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regression_oauth_mode_requires_vk_token_even_if_manual_links_exist() {
        let mut cfg = VkTurnConfig {
            auth_mode: "oauth".to_string(),
            vk_token: None,
            links: vec!["https://vk.com/call/join/abc12345".to_string()],
            ..VkTurnConfig::default()
        };

        let err = validate_auth_source(&cfg).unwrap_err();
        assert!(err.to_lowercase().contains("аккаунт vk"), "unexpected err: {err}");

        cfg.vk_token = Some("vk1.a.test_token".to_string());
        assert!(validate_auth_source(&cfg).is_ok());

        cfg.auth_mode = "manual".to_string();
        cfg.vk_token = None;
        assert!(validate_auth_source(&cfg).is_ok());

        cfg.links.clear();
        assert!(validate_auth_source(&cfg).is_err());
    }

    #[test]
    fn regression_bug_122_csqtt_rejects_loopback_peers_and_whitespace_password() {
        for bad in [
            "csqtt://pw@127.0.0.1:46000",
            "csqtt://pw@127.0.0.2:46000",
            "csqtt://pw@0.0.0.0:46000",
            "csqtt://pw@localhost:46000",
            "csqtt://connect?v=2&host=127.0.0.2&peer=46000&password=pw",
            "csqtt://connect?v=2&host=localhost&peer=46000&password=pw",
            "csqtt://connect?v=2&host=0.1.2.3&peer=46000&password=pw",
        ] {
            assert!(parse_csqtt_link(bad).is_none(), "link must be rejected: {bad}");
            assert!(parse_csqtt_profile(bad).is_none(), "profile must be rejected: {bad}");
        }
        assert!(parse_csqtt_link("csqtt://pw%20x@95.164.10.20:46000").is_none());
        assert!(parse_csqtt_link("csqtt://connect?v=2&host=95.164.10.20&peer=46000&password=a%20b").is_none());
        assert_eq!(
            parse_csqtt_link("csqtt://pw@95.164.10.20:46000"),
            Some(("95.164.10.20:46000".to_string(), "pw".to_string()))
        );
    }
}

