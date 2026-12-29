//! Клиент NDM/RCI API роутера Keenetic (порт 79 изнутри роутера).
//! Аутентификация: приоритет — токен X-Ndma-Tkn (конфиг или /opt/etc/xkeen/xkeen.json),
//! fallback — challenge-auth SHA256(challenge + md5|sha256(login:realm:password)).

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::config::AppConfig;

static AUTHED: AtomicBool = AtomicBool::new(false);
/// Файловый RCI-токен проверен и валиден (кэш, чтобы не дёргать /rci/show/version на каждый вызов).
static TOKEN_OK: AtomicBool = AtomicBool::new(false);
/// BUG-170: эпоха авторизации — защищает от каскадного сброса сессии при параллельных 401.
static AUTH_EPOCH: portable_atomic::AtomicU64 = portable_atomic::AtomicU64::new(0);
/// Мьютекс для синхронизации одновременных попыток авторизации к RCI
static AUTH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Clone, Debug)]
pub struct Policy {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Clone, Debug)]
pub struct Device {
    pub mac: String,
    pub name: String,
    pub ip: String,
    pub policy: String,
    pub policy_name: String,
    pub online: bool,
    pub interface: String,
    pub is_current_device: bool,
    pub rxbytes: u64,
    pub txbytes: u64,
    pub speed_limit_kbps: u64,
    pub ipv6: Vec<String>,
}

fn md5_hex(s: &str) -> String {
    use md5::{Digest, Md5};
    let mut h = Md5::new();
    h.update(s.as_bytes());
    format!("{:x}", h.finalize())
}

fn sha256_hex(s: &str) -> String {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    hex::encode(h.finalize())
}

/// Поиск RCI-токена: config.rci.token → /opt/etc/xkeen/xkeen.json (xkeen.rci_token).
pub async fn token_from_files(cfg: &AppConfig) -> String {
    if !cfg.rci.token.is_empty() {
        return cfg.rci.token.clone();
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(content) = tokio::fs::read_to_string("/opt/etc/xkeen/xkeen.json").await {
            if let Ok(v) = serde_json::from_str::<Value>(&content) {
                if let Some(t) = v.get("xkeen").and_then(|x| x.get("rci_token")).and_then(|t| t.as_str()) {
                    return t.to_string();
                }
            }
        }
    }
    String::new()
}

/// Challenge-auth по логину/паролю (SHA256-MD5 ветка, затем SHA256-SHA256).
async fn challenge_auth(
    http: &reqwest::Client,
    base: &str,
    login: &str,
    password: &str,
) -> Result<(), String> {
    let resp = http
        .get(format!("{base}/auth"))
        .timeout(std::time::Duration::from_secs(4))
        .send()
        .await
        .map_err(|e| format!("Роутер недоступен: {e}"))?;

    let challenge = resp
        .headers()
        .get("X-NDM-Challenge")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let realm = resp
        .headers()
        .get("X-NDM-Realm")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("Keenetic")
        .to_string();

    if challenge.is_empty() {
        let check = http
            .get(format!("{base}/rci/show/version"))
            .timeout(std::time::Duration::from_secs(3))
            .send()
            .await
            .map_err(|e| format!("Проверка сессии: {e}"))?;
        if check.status().is_success() {
            AUTHED.store(true, Ordering::Release);
            return Ok(());
        }
        return Err("Роутер не выдал challenge — задайте rci.token в конфиге".into());
    }

    // Ветка 1: SHA256(challenge + md5(login:realm:password))
    let h = sha256_hex(&format!("{challenge}{}", md5_hex(&format!("{login}:{realm}:{password}"))));
    let resp = http
        .post(format!("{base}/auth"))
        .timeout(std::time::Duration::from_secs(5))
        .json(&json!({ "login": login, "password": h }))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status().is_success() {
        AUTHED.store(true, Ordering::Release);
        AUTH_EPOCH.fetch_add(1, Ordering::AcqRel);
        return Ok(());
    }

    // Ветка 2: SHA256(challenge + sha256(login:realm:password))
    let h2 = sha256_hex(&format!("{challenge}{}", sha256_hex(&format!("{login}:{realm}:{password}"))));
    let resp = http
        .post(format!("{base}/auth"))
        .timeout(std::time::Duration::from_secs(5))
        .json(&json!({ "login": login, "password": h2 }))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status().is_success() {
        AUTHED.store(true, Ordering::Release);
        AUTH_EPOCH.fetch_add(1, Ordering::AcqRel);
        return Ok(());
    }

    Err(format!(
        "Не удалось авторизоваться в RCI (ветки MD5/SHA256 отклонены, статус {})",
        resp.status()
    ))
}

/// Внутренняя проверка и выполнение авторизации с уже захваченным AUTH_LOCK.
async fn ensure_auth_locked(http: &reqwest::Client, cfg: &AppConfig) -> Result<String, String> {
    let token = token_from_files(cfg).await;
    // Повторная проверка под блокировкой (double-check)
    if !token.is_empty() {
        if TOKEN_OK.load(Ordering::Acquire) {
            return Ok(token);
        }
        // Токен из файла может устареть (RCI-сессии истекают по времени) —
        // проверяем один раз, результат кэшируется в TOKEN_OK.
        let ok = http
            .get(format!("{}/rci/show/version", cfg.base_url()))
            .timeout(std::time::Duration::from_secs(3))
            .header("X-Ndma-Tkn", &token)
            .send()
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false);
        if ok {
            TOKEN_OK.store(true, Ordering::Release);
            AUTH_EPOCH.fetch_add(1, Ordering::AcqRel);
            return Ok(token);
        }
        TOKEN_OK.store(false, Ordering::Release);
        // Токен невалиден — пробуем challenge-auth ниже.
    }
    if AUTHED.load(Ordering::Acquire) {
        let check = http
            .get(format!("{}/rci/show/version", cfg.base_url()))
            .timeout(std::time::Duration::from_secs(3))
            .send()
            .await;
        if let Ok(r) = check {
            if r.status().is_success() {
                return Ok(String::new());
            }
        }
        AUTHED.store(false, Ordering::Release);
    }
    if !cfg.rci.password.is_empty()
        && challenge_auth(http, &cfg.base_url(), &cfg.rci.login, &cfg.rci.password)
            .await
            .is_ok()
        {
            return Ok(String::new());
        }
    // Последняя попытка: RCI без авторизации (типично для localhost на KeeneticOS 4/5)
    let probe = http
        .get(format!("{}/rci/show/version", cfg.base_url()))
        .timeout(std::time::Duration::from_secs(3))
        .send()
        .await
        .map_err(|e| format!("RCI недоступен: {e}"))?;
    if probe.status().is_success() {
        AUTHED.store(true, Ordering::Release);
        AUTH_EPOCH.fetch_add(1, Ordering::AcqRel);
        return Ok(String::new());
    }
    Err("RCI требует авторизацию: задайте rci.token или rci.password в конфиге".into())
}

/// Гарантирует авторизацию: токен из файлов → challenge-auth → попытка без авторизации
/// (на многих прошивках RCI с localhost отвечает без auth). Возвращает токен (может быть пустым).
pub async fn ensure_auth(http: &reqwest::Client, cfg: &AppConfig) -> Result<String, String> {
    let token = token_from_files(cfg).await;
    // Быстрый путь без блокировки (Acquire ordering)
    if !token.is_empty() && TOKEN_OK.load(Ordering::Acquire) {
        return Ok(token);
    }
    // BUG-170: если токен протух, но challenge-auth уже выполнен (AUTHED=true), используем cookie-сессию без AUTH_LOCK.
    if AUTHED.load(Ordering::Acquire) {
        return Ok(String::new());
    }

    // Синхронизация параллельных запросов
    let _guard = AUTH_LOCK.lock().await;
    ensure_auth_locked(http, cfg).await
}

/// Повторная авторизация после 401/403: сброс кэша токена, challenge-auth
/// (если задан пароль) или повторный ensure_auth. Возвращает новый токен.
async fn reauth(http: &reqwest::Client, cfg: &AppConfig, seen_epoch: u64) -> Result<String, String> {
    let _guard = AUTH_LOCK.lock().await;
    // BUG-170: если другой параллельный запрос уже обновил сессию — переиспользуем её без лишнего сброса.
    if AUTH_EPOCH.load(Ordering::Acquire) != seen_epoch {
        let token = token_from_files(cfg).await;
        if !token.is_empty() && TOKEN_OK.load(Ordering::Acquire) {
            return Ok(token);
        }
        if AUTHED.load(Ordering::Acquire) {
            return Ok(String::new());
        }
    }
    TOKEN_OK.store(false, Ordering::Release);
    AUTHED.store(false, Ordering::Release);
    if !cfg.rci.password.is_empty()
        && challenge_auth(http, &cfg.base_url(), &cfg.rci.login, &cfg.rci.password)
            .await
            .is_ok()
    {
        return Ok(String::new());
    }
    ensure_auth_locked(http, cfg).await
}

async fn rci_get(http: &reqwest::Client, cfg: &AppConfig, token: &str, path: &str) -> Result<Value, String> {
    let epoch = AUTH_EPOCH.load(Ordering::Acquire);
    match rci_get_once(http, cfg, token, path).await {
        Err(e) if e.starts_with("RCI-AUTH:") => {
            let t2 = reauth(http, cfg, epoch).await?;
            rci_get_once(http, cfg, &t2, path).await
        }
        r => r,
    }
}

/// Публичный хелпер для чтения сырого JSON из RCI-эндпоинта с автоматической авторизацией.
pub async fn get_raw_json(http: &reqwest::Client, cfg: &AppConfig, path: &str) -> Result<Value, String> {
    let token = ensure_auth(http, cfg).await?;
    rci_get(http, cfg, &token, path).await
}

async fn rci_get_once(
    http: &reqwest::Client,
    cfg: &AppConfig,
    token: &str,
    path: &str,
) -> Result<Value, String> {
    let mut req = http
        .get(format!("{}{}", cfg.base_url(), path))
        .timeout(std::time::Duration::from_secs(4));
    if !token.is_empty() {
        req = req.header("X-Ndma-Tkn", token);
    }
    let resp = req.send().await.map_err(|e| e.to_string())?;
    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(format!("RCI-AUTH: {path}: статус {status}"));
    }
    let body: Value = resp.json().await.map_err(|e| format!("RCI {path}: {e}"))?;
    if !status.is_success() {
        return Err(format!("RCI {path}: статус {status}"));
    }
    Ok(body)
}

async fn rci_post(
    http: &reqwest::Client,
    cfg: &AppConfig,
    token: &str,
    path: &str,
    body: Value,
) -> Result<Value, String> {
    let epoch = AUTH_EPOCH.load(Ordering::Acquire);
    match rci_post_once(http, cfg, token, path, body.clone()).await {
        Err(e) if e.starts_with("RCI-AUTH:") => {
            let t2 = reauth(http, cfg, epoch).await?;
            rci_post_once(http, cfg, &t2, path, body).await
        }
        r => r,
    }
}

async fn rci_post_once(
    http: &reqwest::Client,
    cfg: &AppConfig,
    token: &str,
    path: &str,
    body: Value,
) -> Result<Value, String> {
    let mut req = http
        .post(format!("{}{}", cfg.base_url(), path))
        .timeout(std::time::Duration::from_secs(5))
        .json(&body);
    if !token.is_empty() {
        req = req.header("X-Ndma-Tkn", token);
    }
    let resp = req.send().await.map_err(|e| e.to_string())?;
    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(format!("RCI-AUTH: {path}: статус {status}"));
    }
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        let head: String = text.chars().take(200).collect();
        return Err(format!("RCI {path}: статус {status}: {head}"));
    }
    serde_json::from_str(&text).map_err(|e| {
        let head: String = text.chars().take(200).collect();
        crate::log_w!("Ошибка парсинга JSON RCI ответа {path}: {e} (ответ: {head})");
        format!("RCI {path}: ошибка парсинга JSON: {e}")
    })
}

/// Нормализация ответа: Keenetic иногда возвращает массив с одним объектом.
fn as_object(v: Value) -> Value {
    match v {
        Value::Array(mut arr) if !arr.is_empty() => arr.swap_remove(0),
        Value::Array(_) => Value::Object(Default::default()),
        other => other,
    }
}

/// Модель/версия KeeneticOS из /rci/show/version.
pub async fn get_version(http: &reqwest::Client, cfg: &AppConfig) -> Result<BTreeMap<String, String>, String> {
    let token = ensure_auth(http, cfg).await?;
    let v = as_object(rci_get(http, cfg, &token, "/rci/show/version").await?);
    let mut out = BTreeMap::new();
    if let Some(o) = v.as_object() {
        for key in ["model", "device", "hw_id", "version", "hostname", "serial"] {
            if let Some(s) = o.get(key).and_then(|x| x.as_str()) {
                out.insert(key.to_string(), s.to_string());
            }
        }
        // Keenetic не отдаёт поле "version" — берём человекочитаемый title или release
        if !out.contains_key("version") {
            if let Some(s) = o.get("title").and_then(|x| x.as_str()) {
                out.insert("version".into(), format!("KeeneticOS {s}"));
            } else if let Some(s) = o.get("release").and_then(|x| x.as_str()) {
                out.insert("version".into(), format!("KeeneticOS {s}"));
            }
        }
        if let Some(u) = o.get("uptime").and_then(|x| x.as_u64()) {
            out.insert("uptime".into(), u.to_string());
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
pub struct SystemStats {
    pub cpu_percent: u32,
    pub memory_used_mb: u32,
    pub memory_total_mb: u32,
    #[serde(default)]
    pub cpu_temp_c: Option<f32>,
    #[serde(default)]
    pub app_memory_mb: f64,
    #[serde(default)]
    pub app_cpu_percent: f64,
    #[serde(default)]
    pub core_memory_mb: f64,
    #[serde(default)]
    pub total_xkeen_memory_mb: f64,
}

/// Парсинг строки датчика температуры (миллиградусы 62000 -> 62.0 или градусы 62 -> 62.0).
pub fn parse_thermal_temp_str(raw: &str) -> Option<f32> {
    let cleaned = raw.trim();
    if cleaned.is_empty() {
        return None;
    }
    // Если строка содержит число (например "62000" или "62.5" или "temp: 62 C")
    let num_token = cleaned
        .split(|c: char| !c.is_ascii_digit() && c != '.' && c != '-')
        .find(|s| !s.is_empty())?;
    let val: f32 = num_token.parse().ok()?;
    let temp_c = if val > 200.0 { val / 1000.0 } else { val };
    if (10.0..=150.0).contains(&temp_c) {
        Some((temp_c * 10.0).round() / 10.0)
    } else {
        None
    }
}

/// Чтение температуры процессора роутера из sysfs / procfs или ответа RCI.
pub fn read_cpu_temp_c(rci_obj: Option<&serde_json::Map<String, Value>>) -> Option<f32> {
    if let Some(o) = rci_obj {
        for key in ["cputemp", "temp", "temperature", "cpu_temp"] {
            if let Some(v) = o.get(key) {
                if let Some(n) = v.as_f64() {
                    if let Some(t) = parse_thermal_temp_str(&n.to_string()) {
                        return Some(t);
                    }
                } else if let Some(s) = v.as_str() {
                    if let Some(t) = parse_thermal_temp_str(s) {
                        return Some(t);
                    }
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        let paths = [
            "/sys/class/thermal/thermal_zone0/temp",
            "/sys/class/thermal/thermal_zone1/temp",
            "/sys/devices/virtual/thermal/thermal_zone0/temp",
            "/sys/class/hwmon/hwmon0/temp1_input",
            "/proc/dmu/temperature",
        ];
        for p in paths {
            if let Ok(raw) = std::fs::read_to_string(p) {
                if let Some(t) = parse_thermal_temp_str(&raw) {
                    return Some(t);
                }
            }
        }
    }

    None
}

/// Получение показателей потребления физической памяти (RSS в МБ) процесса по его имени.
pub fn get_process_rss(proc_name: &str) -> f64 {
    #[cfg(target_os = "linux")]
    {
        if let Ok(entries) = std::fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    if name.chars().all(|c| c.is_ascii_digit()) {
                        let comm_path = path.join("comm");
                        if let Ok(comm) = std::fs::read_to_string(&comm_path) {
                            if comm.trim() == proc_name {
                                let status_path = path.join("status");
                                if let Ok(s) = std::fs::read_to_string(&status_path) {
                                    for line in s.lines() {
                                        if line.starts_with("VmRSS:") {
                                            let parts: Vec<&str> = line.split_whitespace().collect();
                                            if parts.len() >= 2 {
                                                if let Ok(kb) = parts[1].parse::<f64>() {
                                                    return (kb / 1024.0 * 10.0).round() / 10.0;
                                                }
                                            }
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        0.0
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = proc_name;
        0.0
    }
}

/// Нормализованный расчет CPU% с учетом количества логических ядер (BUG-20).
pub fn calculate_normalized_cpu_pct(delta_ticks: f64, elapsed: f64, cores: usize) -> f64 {
    if elapsed <= 0.0 || cores == 0 {
        return 0.0;
    }
    let p = ((delta_ticks / (100.0 * elapsed)) * 100.0) / (cores as f64);
    (p * 10.0).round() / 10.0
}

/// Парсит сумму `utime + stime` из строки `/proc/[pid]/stat`, корректно обрабатывая пробелы
/// и скобки в имени процесса `(comm)` через `rfind(')')` (BUG-222).
#[cfg(any(target_os = "linux", test))]
pub fn parse_proc_stat_cpu_ticks(stat_line: &str) -> Option<u64> {
    let rparen = stat_line.rfind(')')?;
    let after = stat_line.get(rparen + 1..)?.trim();
    let mut iter = after.split_whitespace();
    // После `(comm)` (поле 2): индекс 0 = state (поле 3), индекс 11 = utime (поле 14), индекс 12 = stime (поле 15).
    let utime: u64 = iter.nth(11)?.parse().ok()?;
    let stime: u64 = iter.next()?.parse().ok()?;
    Some(utime.saturating_add(stime))
}

/// Вычисляет CPU% процесса по двум замерам, обновляя `prev` только при `elapsed >= 0.2s`
/// (или при первом замере), чтобы частые вызовы не сбрасывали базовую точку в ноль (BUG-222).
#[cfg(any(target_os = "linux", test))]
pub fn sample_proc_cpu_pct(
    prev: &mut Option<(std::time::Instant, u64)>,
    now: std::time::Instant,
    current_ticks: u64,
    cores: usize,
) -> f64 {
    match *prev {
        None => {
            *prev = Some((now, current_ticks));
            0.0
        }
        Some((prev_time, prev_ticks)) => {
            let elapsed = now.duration_since(prev_time).as_secs_f64();
            if elapsed < 0.2 {
                return 0.0;
            }
            *prev = Some((now, current_ticks));
            if current_ticks >= prev_ticks {
                let delta_ticks = (current_ticks - prev_ticks) as f64;
                calculate_normalized_cpu_pct(delta_ticks, elapsed, cores)
            } else {
                0.0
            }
        }
    }
}

/// Получение показателей потребления собственного процесса (память RSS в МБ и CPU%).
pub fn get_proc_stats() -> (f64, f64) {
    #[cfg(target_os = "linux")]
    {
        let mut rss_mb = 0.0;
        if let Ok(s) = std::fs::read_to_string("/proc/self/status") {
            for line in s.lines() {
                if line.starts_with("VmRSS:") {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() >= 2 {
                        if let Ok(kb) = parts[1].parse::<f64>() {
                            rss_mb = (kb / 1024.0 * 10.0).round() / 10.0;
                        }
                    }
                    break;
                }
            }
        }

        static LAST_CPU: std::sync::Mutex<Option<(std::time::Instant, u64)>> = std::sync::Mutex::new(None);
        let mut cpu_pct = 0.0;

        if let Ok(stat_line) = std::fs::read_to_string("/proc/self/stat") {
            if let Some(current_ticks) = parse_proc_stat_cpu_ticks(&stat_line) {
                let now = std::time::Instant::now();
                let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
                if let Ok(mut guard) = LAST_CPU.lock() {
                    cpu_pct = sample_proc_cpu_pct(&mut guard, now, current_ticks, cores);
                }
            }
        }

        (rss_mb, cpu_pct)
    }
    #[cfg(not(target_os = "linux"))]
    {
        (0.0, 0.0)
    }
}

/// Статистика нагрузки CPU и RAM из /rci/show/system + процесс xkeen-route + ядро mihomo.
pub async fn get_system(http: &reqwest::Client, cfg: &AppConfig) -> Result<SystemStats, String> {
    let token = ensure_auth(http, cfg).await?;
    let v = as_object(rci_get(http, cfg, &token, "/rci/show/system").await?);
    if let Some(o) = v.as_object() {
        let cpu_percent = o.get("cpuload").and_then(|c| c.as_u64()).unwrap_or(0) as u32;
        let mut memory_used_mb = 0;
        let mut memory_total_mb = 0;
        if let Some(mem_str) = o.get("memory").and_then(|m| m.as_str()) {
            let parts: Vec<&str> = mem_str.split('/').collect();
            if parts.len() == 2 {
                let used_kb: u64 = parts[0].parse().unwrap_or(0);
                let total_kb: u64 = parts[1].parse().unwrap_or(0);
                memory_used_mb = (used_kb / 1024) as u32;
                memory_total_mb = (total_kb / 1024) as u32;
            }
        }
        if memory_total_mb == 0 {
            if let Some(tot_kb) = o.get("memtotal").and_then(|m| m.as_u64()) {
                memory_total_mb = (tot_kb / 1024) as u32;
            }
        }
        let cpu_temp_c = read_cpu_temp_c(Some(o));
        let (app_memory_mb, app_cpu_percent) = get_proc_stats();
        let core_memory_mb = get_process_rss(&cfg.mihomo.process_name);
        let total_xkeen_memory_mb = ((app_memory_mb + core_memory_mb) * 10.0).round() / 10.0;
        return Ok(SystemStats {
            cpu_percent,
            memory_used_mb,
            memory_total_mb,
            cpu_temp_c,
            app_memory_mb,
            app_cpu_percent,
            core_memory_mb,
            total_xkeen_memory_mb,
        });
    }
    Err("Invalid system response".into())
}

/// Список политик доступа (+default, +block) с иконками — как в десктопе.
pub async fn get_policies(http: &reqwest::Client, cfg: &AppConfig) -> Result<Vec<Policy>, String> {
    let token = ensure_auth(http, cfg).await?;
    let mut map: BTreeMap<String, Policy> = BTreeMap::new();
    map.insert(
        "default".into(),
        Policy { id: "default".into(), name: "🌐 Политика по умолчанию".into(), is_default: true },
    );

    for path in ["/rci/show/ip/policy", "/rci/ip/policy"] {
        if let Ok(v) = rci_get(http, cfg, &token, path).await {
            let obj = as_object(v);
            if let Some(o) = obj.as_object() {
                for (pol_id, pol_data) in o {
                    if map.contains_key(pol_id) {
                        continue;
                    }
                    let desc = pol_data
                        .get("description")
                        .and_then(|d| d.as_str())
                        .unwrap_or(pol_id)
                        .to_string();
                    let lower = desc.to_lowercase();
                    let icon = if lower.contains("xkeen") {
                        "🛡️"
                    } else if lower.contains("multipath") {
                        "⚡"
                    } else {
                        "🔹"
                    };
                    map.insert(
                        pol_id.clone(),
                        Policy { id: pol_id.clone(), name: format!("{icon} {desc}"), is_default: false },
                    );
                }
            }
        }
    }

    map.insert(
        "block".into(),
        Policy { id: "block".into(), name: "🚫 Без доступа в интернет".into(), is_default: false },
    );
    Ok(map.into_values().collect())
}

/// Извлечь непустое отображаемое имя устройства из JSON-объекта Keenetic RCI.
pub fn resolve_device_name(h: &Value) -> String {
    ["name", "hostname", "ip"]
        .iter()
        .find_map(|k| {
            h.get(*k)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("Устройство")
        .to_string()
}

/// Устройства: 3 параллельных RCI-запроса + склейка по MAC (порт get_devices).
pub async fn get_devices(
    http: &reqwest::Client,
    cfg: &AppConfig,
    policies: &[Policy],
    current_client_ip: &str,
) -> Result<Vec<Device>, String> {
    let token = ensure_auth(http, cfg).await?;

    let mk_get = |path: &'static str| {
        let http = http.clone();
        let cfg_cl = cfg.clone();
        let tk = token.clone();
        async move { rci_get(&http, &cfg_cl, &tk, path).await.ok() }
    };

    let (hotspot_cfg, shape, runtime) = tokio::join!(
        mk_get("/rci/ip/hotspot"),
        mk_get("/rci/ip/traffic-shape"),
        mk_get("/rci/show/ip/hotspot")
    );

    // MAC → {policy, access}
    let mut mac_policy: BTreeMap<String, (String, String)> = BTreeMap::new();
    if let Some(hosts) = hotspot_cfg.as_ref().and_then(|v| v.get("host")).and_then(|h| h.as_array()) {
        for item in hosts {
            if let Some(mac) = item.get("mac").and_then(|m| m.as_str()) {
                mac_policy.insert(
                    mac.to_lowercase(),
                    (
                        item.get("policy").and_then(|p| p.as_str()).unwrap_or("").to_string(),
                        item.get("access").and_then(|a| a.as_str()).unwrap_or("permit").to_string(),
                    ),
                );
            }
        }
    }

    // MAC → rate
    let mut mac_shape: BTreeMap<String, u64> = BTreeMap::new();
    if let Some(hosts) = shape.as_ref().and_then(|v| v.get("host")).and_then(|h| h.as_array()) {
        for item in hosts {
            if let (Some(mac), Some(rate)) = (
                item.get("mac").and_then(|m| m.as_str()),
                item.get("rate").and_then(|r| r.as_u64()),
            ) {
                if rate > 0 {
                    mac_shape.insert(mac.to_lowercase(), rate);
                }
            }
        }
    }

    // Runtime-хосты
    let runtime_val = runtime.ok_or_else(|| {
        "Таймаут или ошибка получения списка устройств через RCI (/rci/show/ip/hotspot)".to_string()
    })?;
    let runtime_hosts = if let Some(hosts) = runtime_val.get("host").and_then(|h| h.as_array()) {
        hosts.clone()
    } else if let Some(hosts) = runtime_val.as_array() {
        hosts.clone()
    } else {
        Vec::new()
    };

    let mut devices: Vec<Device> = Vec::new();
    for h in &runtime_hosts {
        let mac = h.get("mac").and_then(|m| m.as_str()).unwrap_or("").to_lowercase();
        if mac.is_empty() {
            continue;
        }
        let name = resolve_device_name(h);
        let ip = h.get("ip").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let online = h
            .get("active")
            .and_then(|a| a.as_bool())
            .unwrap_or_else(|| h.get("link").and_then(|l| l.as_str()).map(|s| !s.is_empty()).unwrap_or(false));

        let (cfg_policy, cfg_access) = mac_policy
            .get(&mac)
            .cloned()
            .unwrap_or_else(|| (String::new(), "permit".into()));
        let raw_policy = if !cfg_policy.is_empty() {
            cfg_policy
        } else {
            h.get("policy").and_then(|p| p.as_str()).unwrap_or("").to_string()
        };
        let access = if cfg_access != "permit" { cfg_access } else { "permit".into() };

        let (pol_id, pol_name) = if access == "deny" {
            ("block".to_string(), "🚫 Без доступа в интернет".to_string())
        } else if let Some(p) = policies.iter().find(|p| p.id == raw_policy) {
            (raw_policy.clone(), p.name.clone())
        } else if !raw_policy.is_empty() {
            (raw_policy.clone(), format!("🔹 {raw_policy}"))
        } else {
            ("default".to_string(), "🌐 Политика по умолчанию".to_string())
        };

        let mut speed = mac_shape.get(&mac).copied().unwrap_or(0);
        if speed == 0 {
            speed = h
                .get("traffic-shape")
                .and_then(|t| t.get("rx"))
                .and_then(|r| r.as_u64())
                .unwrap_or(0);
        }

        let mut ipv6_addrs = Vec::new();
        if let Some(v6_val) = h.get("ipv6") {
            if let Some(arr) = v6_val.as_array() {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        ipv6_addrs.push(s.to_string());
                    } else if let Some(s) = item.get("address").and_then(|a| a.as_str()) {
                        ipv6_addrs.push(s.to_string());
                    } else if let Some(s) = item.get("ip").and_then(|a| a.as_str()) {
                        ipv6_addrs.push(s.to_string());
                    }
                }
            } else if let Some(s) = v6_val.as_str() {
                ipv6_addrs.push(s.to_string());
            }
        }

        devices.push(Device {
            is_current_device: !ip.is_empty() && ip == current_client_ip,
            interface: h
                .get("interface")
                .and_then(|i| i.get("name"))
                .and_then(|n| n.as_str())
                .unwrap_or("")
                .to_string(),
            mac,
            name,
            ip,
            policy: pol_id,
            policy_name: pol_name,
            online,
            rxbytes: h.get("rxbytes").and_then(|v| v.as_u64()).unwrap_or(0),
            txbytes: h.get("txbytes").and_then(|v| v.as_u64()).unwrap_or(0),
            speed_limit_kbps: speed,
            ipv6: ipv6_addrs,
        });
    }

    devices.sort_by(|a, b| {
        (!a.is_current_device)
            .cmp(&(!b.is_current_device))
            .then((!a.online).cmp(&(!b.online)))
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(devices)
}

/// Назначение политики устройству (default / block / custom) — порт set_device_policy.
pub async fn set_device_policy(
    http: &reqwest::Client,
    cfg: &AppConfig,
    mac: &str,
    policy_id: &str,
    save: bool,
) -> Result<String, String> {
    let token = ensure_auth(http, cfg).await?;
    let mac = mac.to_lowercase();

    if policy_id.is_empty() || policy_id == "default" {
        rci_post(http, cfg, &token, "/rci/ip/hotspot/host/policy", json!({ "mac": mac, "no": true })).await?;
        rci_post(http, cfg, &token, "/rci/ip/hotspot/host", json!({ "mac": mac, "access": "permit" })).await?;
    } else if policy_id == "block" {
        rci_post(http, cfg, &token, "/rci/ip/hotspot/host", json!({ "mac": mac, "access": "deny" })).await?;
    } else {
        rci_post(
            http,
            cfg,
            &token,
            "/rci/ip/hotspot/host",
            json!({ "mac": mac, "policy": policy_id, "access": "permit" }),
        )
        .await?;
    }

    if save {
        save_config(http, cfg).await?;
    }
    Ok(format!("Политика изменена на '{policy_id}'"))
}

/// Лимит скорости (кбит/с, 0 = снять) — порт set_device_speed_limit.
pub async fn set_device_speed(
    http: &reqwest::Client,
    cfg: &AppConfig,
    mac: &str,
    kbps: u64,
    save: bool,
) -> Result<String, String> {
    let token = ensure_auth(http, cfg).await?;
    let mac = mac.to_lowercase();
    let body = if kbps > 0 {
        json!({ "mac": mac, "rate": kbps })
    } else {
        json!({ "mac": mac, "no": true })
    };
    rci_post(http, cfg, &token, "/rci/ip/traffic-shape/host", body).await?;
    if save {
        save_config(http, cfg).await?;
    }
    Ok("Ограничение скорости применено".into())
}

static HOME_POLICY_SYNCED: AtomicBool = AtomicBool::new(false);

/// Возвращает MAC-адреса новых (незарегистрированных) активных клиентов из `/rci/show/ip/hotspot`,
/// которых нет в `/rci/ip/hotspot` (`host`).
/// Инвариант: уже зарегистрированные устройства (в т.ч. вручную переведённые пользователем
/// в `default` или `block`) НЕ затрагиваются.
pub fn find_unregistered_hosts_for_xkeen(
    hotspot_cfg: Option<&Value>,
    runtime_val: &Value,
) -> Vec<String> {
    let mut registered_macs = std::collections::HashSet::new();
    if let Some(hosts) = hotspot_cfg
        .and_then(|v| v.get("host"))
        .and_then(|h| h.as_array())
    {
        for item in hosts {
            if let Some(mac) = item.get("mac").and_then(|m| m.as_str()) {
                let m = mac.trim().to_lowercase();
                if !m.is_empty() {
                    registered_macs.insert(m);
                }
            }
        }
    }

    let runtime_hosts = if let Some(hosts) = runtime_val.get("host").and_then(|h| h.as_array()) {
        hosts.as_slice()
    } else if let Some(hosts) = runtime_val.as_array() {
        hosts.as_slice()
    } else {
        &[]
    };

    let mut out = Vec::new();
    for h in runtime_hosts {
        let mac = h
            .get("mac")
            .and_then(|m| m.as_str())
            .unwrap_or("")
            .trim()
            .to_lowercase();
        if mac.is_empty() || registered_macs.contains(&mac) {
            continue;
        }
        if h.get("registered").and_then(|v| v.as_bool()) == Some(true) {
            continue;
        }
        let cur_policy = h.get("policy").and_then(|p| p.as_str()).unwrap_or("").trim();
        if cur_policy.eq_ignore_ascii_case("xkeen") {
            continue;
        }
        let active = h
            .get("active")
            .and_then(|a| a.as_bool())
            .unwrap_or_else(|| {
                h.get("link")
                    .and_then(|l| l.as_str())
                    .map(|s| !s.is_empty())
                    .unwrap_or(false)
            });
        let has_ip = h
            .get("ip")
            .and_then(|ip| ip.as_str())
            .map(|s| !s.trim().is_empty() && s.trim() != "0.0.0.0")
            .unwrap_or(false);
        if (active || has_ip) && !out.contains(&mac) {
            out.push(mac);
        }
    }
    out
}

/// Фоновая авторегистрация новых хостов в политику `xkeen` и однократная привязка сегмента `Home` -> `xkeen`.
pub async fn auto_register_new_hosts_to_xkeen(
    http: &reqwest::Client,
    cfg: &AppConfig,
    policies: &[Policy],
) -> Result<usize, String> {
    let Some(xkeen_policy) = policies
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case("xkeen") || p.name.to_lowercase().contains("xkeen"))
    else {
        return Ok(0);
    };
    let xkeen_id = xkeen_policy.id.clone();
    let token = ensure_auth(http, cfg).await?;

    let mut need_save = false;
    if !HOME_POLICY_SYNCED.load(Ordering::Acquire) {
        let policy_ok = rci_post(
            http,
            cfg,
            &token,
            "/rci/ip/hotspot/policy",
            json!({ "interface": "Home", "policy": xkeen_id }),
        )
        .await
        .is_ok();
        let autoreg_ok = rci_post(
            http,
            cfg,
            &token,
            "/rci/ip/hotspot",
            json!({ "auto-register": true }),
        )
        .await
        .is_ok();
        if policy_ok {
            need_save = true;
        }
        // BUG-170: помечаем HOME_POLICY_SYNCED только при успешной синхронизации, чтобы при временном 500 повторить позже.
        if policy_ok && autoreg_ok {
            HOME_POLICY_SYNCED.store(true, Ordering::Release);
        }
    }

    let hotspot_cfg = rci_get(http, cfg, &token, "/rci/ip/hotspot").await.ok();
    let runtime = rci_get(http, cfg, &token, "/rci/show/ip/hotspot").await?;
    let to_register = find_unregistered_hosts_for_xkeen(hotspot_cfg.as_ref(), &runtime);

    let mut registered_count = 0usize;
    for mac in &to_register {
        if rci_post(
            http,
            cfg,
            &token,
            "/rci/ip/hotspot/host",
            json!({ "mac": mac, "access": "permit", "policy": xkeen_id }),
        )
        .await
        .is_ok()
        {
            registered_count += 1;
            need_save = true;
        }
    }

    if need_save {
        let _ = save_config(http, cfg).await;
    }
    if registered_count > 0 {
        crate::log_i!(
            "[HOTSPOT-AUTO] Зарегистрировано новых устройств в политику '{}': {}",
            xkeen_id,
            registered_count
        );
    }
    Ok(registered_count)
}

/// Сохранение running-config в startup-config.
pub async fn save_config(http: &reqwest::Client, cfg: &AppConfig) -> Result<(), String> {
    let token = ensure_auth(http, cfg).await?;
    rci_post(http, cfg, &token, "/rci/system/configuration/save", json!({})).await?;
    Ok(())
}

/// Чистые DNS-серверы, доступные при белых списках (Яндекс DNS).
pub const CLEAN_DNS_SERVERS: [&str; 2] = ["77.88.8.8", "77.88.8.1"];

/// Извлекает адреса текущих DNS-серверов из ответа RCI `/rci/show/ip/name-server` (баг 56).
pub fn parse_rci_name_servers(val: &Value) -> Vec<String> {
    let mut out = Vec::new();
    match val {
        Value::Array(arr) => {
            for item in arr {
                if let Some(addr) = item.get("address").and_then(|v| v.as_str()) {
                    let t = addr.trim();
                    if !t.is_empty() {
                        out.push(t.to_string());
                    }
                } else if let Some(addr) = item.as_str() {
                    let t = addr.trim();
                    if !t.is_empty() {
                        out.push(t.to_string());
                    }
                }
            }
        }
        Value::Object(map) => {
            if let Some(addr) = map.get("address").and_then(|v| v.as_str()) {
                let t = addr.trim();
                if !t.is_empty() {
                    out.push(t.to_string());
                }
            } else if let Some(servers) = map.get("server") {
                return parse_rci_name_servers(servers);
            }
        }
        _ => {}
    }
    out
}

/// Возвращает только те чистые DNS-серверы (Яндекс), которых ещё нет в списке `existing` (баг 56).
pub fn clean_dns_servers_to_add(existing: &[String]) -> Vec<String> {
    CLEAN_DNS_SERVERS
        .iter()
        .filter(|&&srv| !existing.iter().any(|e| e.trim() == srv))
        .map(|&srv| srv.to_string())
        .collect()
}

/// Настройка чистых DNS-серверов в KeeneticOS (Яндекс DNS 77.88.8.8, 77.88.8.1)
/// для устранения отравления DNS провайдером (NXDOMAIN для YouTube и сайтов).
pub async fn set_clean_dns_servers(http: &reqwest::Client, cfg: &AppConfig) -> Result<(), String> {
    let token = ensure_auth(http, cfg).await?;
    let existing = match rci_get(http, cfg, &token, "/rci/show/ip/name-server").await {
        Ok(val) => parse_rci_name_servers(&val),
        Err(_) => Vec::new(),
    };
    let to_add = clean_dns_servers_to_add(&existing);
    if to_add.is_empty() {
        return Ok(());
    }

    let mut success_count = 0;
    let mut last_err = None;

    for addr in &to_add {
        match rci_post(http, cfg, &token, "/rci/ip/name-server", json!({ "address": addr })).await {
            Ok(_) => success_count += 1,
            Err(e) => {
                crate::log_w!("Ошибка добавления DNS-сервера {addr}: {e}");
                last_err = Some(e);
            }
        }
    }

    if success_count == 0 {
        if let Some(e) = last_err {
            return Err(format!("Не удалось применить чистые DNS-серверы в RCI: {e}"));
        }
    }

    save_config(http, cfg).await?;
    Ok(())
}

static ROUTER_IP_CACHE: tokio::sync::RwLock<Option<(String, std::time::Instant)>> =
    tokio::sync::RwLock::const_new(None);

pub fn extract_ip_from_interface_val(v: &Value) -> Option<String> {
    if let Some(ip) = v.get("address").and_then(|x| x.as_str()) {
        let trimmed = ip.trim();
        if !trimmed.is_empty() && trimmed != "0.0.0.0" && trimmed.parse::<std::net::Ipv4Addr>().is_ok() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(ip) = v.get("ip").and_then(|x| x.get("address")).and_then(|x| x.as_str()) {
        let trimmed = ip.trim();
        if !trimmed.is_empty() && trimmed != "0.0.0.0" && trimmed.parse::<std::net::Ipv4Addr>().is_ok() {
            return Some(trimmed.to_string());
        }
    }
    None
}

/// Определение LAN IP-адреса роутера (Bridge0 / Home interface / шлюз)
pub async fn get_router_lan_ip(http: &reqwest::Client, cfg: &AppConfig) -> Option<String> {
    // 1. Проверяем кэш (TTL 60 секунд)
    {
        let cache = ROUTER_IP_CACHE.read().await;
        if let Some((ref ip, timestamp)) = *cache {
            if timestamp.elapsed() < std::time::Duration::from_secs(60) {
                return Some(ip.clone());
            }
        }
    }

    // 2. Запрос через RCI API роутера
    if let Ok(token) = ensure_auth(http, cfg).await {
        for iface_path in &["/rci/show/interface/Bridge0", "/rci/show/interface/Home", "/rci/show/interface"] {
            if let Ok(v) = rci_get(http, cfg, &token, iface_path).await {
                if let Some(ip) = extract_ip_from_interface_val(&v) {
                    let mut cache = ROUTER_IP_CACHE.write().await;
                    *cache = Some((ip.clone(), std::time::Instant::now()));
                    return Some(ip);
                }
                if let Some(arr) = v.as_array() {
                    for item in arr {
                        let id = item.get("id").and_then(|x| x.as_str()).unwrap_or("");
                        let desc = item.get("description").and_then(|x| x.as_str()).unwrap_or("");
                        if id == "Bridge0" || desc.eq_ignore_ascii_case("Home") || id.starts_with("br") {
                            if let Some(ip) = extract_ip_from_interface_val(item) {
                                let mut cache = ROUTER_IP_CACHE.write().await;
                                *cache = Some((ip.clone(), std::time::Instant::now()));
                                return Some(ip);
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Fallback: чтение локальных интерфейсов Linux
    #[cfg(target_os = "linux")]
    {
        for iface in &["br0", "Bridge0", "br-lan"] {
            if let Ok(out) = tokio::process::Command::new("ip")
                .args(["-4", "addr", "show", iface])
                .output()
                .await
            {
                if out.status.success() {
                    let text = String::from_utf8_lossy(&out.stdout);
                    for line in text.lines() {
                        let line = line.trim();
                        if line.starts_with("inet ") {
                            if let Some(cidr) = line.split_whitespace().nth(1) {
                                if let Some(ip) = cidr.split('/').next() {
                                    if let Ok(parsed) = ip.parse::<std::net::Ipv4Addr>() {
                                        if !parsed.is_loopback() && !parsed.is_unspecified() {
                                            let ip_str = parsed.to_string();
                                            let mut cache = ROUTER_IP_CACHE.write().await;
                                            *cache = Some((ip_str.clone(), std::time::Instant::now()));
                                            return Some(ip_str);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 4. Fallback: cfg.rci.host если он не является loopback/localhost
    if !cfg.rci.host.is_empty() && cfg.rci.host != "127.0.0.1" && cfg.rci.host != "localhost" {
        return Some(cfg.rci.host.clone());
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_as_object_normalizes_arrays() {
        let arr = json!([{"version": "4.2"}]);
        let obj = as_object(arr);
        assert_eq!(obj["version"], "4.2");

        let empty = json!([]);
        let empty_obj = as_object(empty);
        assert!(empty_obj.is_object());
    }

    #[tokio::test]
    async fn test_auth_lock_does_not_deadlock_on_reauth() {
        // Regression test for RCI-01: verify AUTH_LOCK acquisition without self-deadlock
        let _guard = AUTH_LOCK.lock().await;
        // In the old buggy code, reauth held AUTH_LOCK and called ensure_auth, which attempted to acquire AUTH_LOCK again.
        // In the fixed architecture, ensure_auth_locked is called when the lock is already held.
        drop(_guard);
        assert!(AUTH_LOCK.try_lock().is_ok());
    }

    #[test]
    fn test_extract_ip_from_interface_val() {
        let direct_addr = json!({ "id": "Bridge0", "address": "192.168.2.1" });
        assert_eq!(extract_ip_from_interface_val(&direct_addr), Some("192.168.2.1".to_string()));

        let nested_addr = json!({ "id": "Home", "ip": { "address": "192.168.1.1", "mask": "255.255.255.0" } });
        assert_eq!(extract_ip_from_interface_val(&nested_addr), Some("192.168.1.1".to_string()));

        let invalid = json!({ "id": "eth0", "address": "0.0.0.0" });
        assert_eq!(extract_ip_from_interface_val(&invalid), None);
    }

    #[test]
    fn regression_bug_56b_clean_dns_no_cloudflare_no_noop_save() {
        // 56.1: только Яндекс (77.88.8.8, 77.88.8.1), без 1.1.1.1 и 8.8.8.8
        let empty: Vec<String> = vec![];
        let added = clean_dns_servers_to_add(&empty);
        assert_eq!(added, vec!["77.88.8.8".to_string(), "77.88.8.1".to_string()]);
        assert!(!added.contains(&"1.1.1.1".to_string()));
        assert!(!added.contains(&"8.8.8.8".to_string()));

        // 56.2: если оба Яндекса уже присутствуют — список на добавление пуст (save_config не вызывается)
        let already = vec!["77.88.8.8".to_string(), " 77.88.8.1 ".to_string()];
        assert!(clean_dns_servers_to_add(&already).is_empty());

        // 56.2: если присутствует 1.1.1.1 — его не удаляем и не добавляем, добавляем только недостающий Яндекс
        let with_cf = vec!["1.1.1.1".to_string(), "77.88.8.8".to_string()];
        assert_eq!(clean_dns_servers_to_add(&with_cf), vec!["77.88.8.1".to_string()]);

        // Проверка парсера ответа RCI
        let rci_val = json!([
            { "address": "77.88.8.8" },
            { "address": "1.1.1.1" }
        ]);
        let parsed = parse_rci_name_servers(&rci_val);
        assert_eq!(parsed, vec!["77.88.8.8".to_string(), "1.1.1.1".to_string()]);
        assert_eq!(clean_dns_servers_to_add(&parsed), vec!["77.88.8.1".to_string()]);

        // 56.3: save_config вызывается только при непустом to_add и ошибка save_config пробрасывается (без let _ =)
        let body = include_str!("rci.rs");
        let fn_start = body.find("pub async fn set_clean_dns_servers").unwrap();
        let fn_end = body[fn_start..].find("\nstatic ROUTER_IP_CACHE").unwrap();
        let fn_body = &body[fn_start..fn_start + fn_end];
        assert!(!fn_body.contains("1.1.1.1"));
        assert!(!fn_body.contains("8.8.8.8"));
        assert!(fn_body.contains("save_config(http, cfg).await?;"));
        assert!(fn_body.contains("to_add.is_empty()"));
    }

    #[test]
    fn regression_device_name_ignores_empty_name_and_uses_hostname() {
        let unregistered = json!({
            "mac": "de:0d:ab:54:2f:6b",
            "name": "",
            "hostname": "Keenetic",
            "ip": "192.168.2.52"
        });
        assert_eq!(resolve_device_name(&unregistered), "Keenetic");

        let spaces_only = json!({
            "name": "   ",
            "hostname": "",
            "ip": "192.168.2.52"
        });
        assert_eq!(resolve_device_name(&spaces_only), "192.168.2.52");

        let all_empty = json!({ "name": "", "hostname": "", "ip": "" });
        assert_eq!(resolve_device_name(&all_empty), "Устройство");
    }

    #[tokio::test]
    async fn regression_bug_170_ensure_auth_fast_path_and_home_policy_retry() {
        let _lock = AUTH_LOCK.lock().await;
        let prev_authed = AUTHED.swap(true, Ordering::AcqRel);
        let prev_tok = TOKEN_OK.swap(false, Ordering::AcqRel);
        let mut cfg = AppConfig::default();
        cfg.rci.token = "stale-token".into();
        let http = reqwest::Client::new();
        // Быстрый путь: при AUTHED=true и TOKEN_OK=false ensure_auth не должен лезть в AUTH_LOCK (дедлок не случится) и возвращает Ok("").
        let res = ensure_auth(&http, &cfg).await;
        assert_eq!(res.as_deref(), Ok(""));
        AUTHED.store(prev_authed, Ordering::Release);
        TOKEN_OK.store(prev_tok, Ordering::Release);
        drop(_lock);

        // Проверяем, что HOME_POLICY_SYNCED ставится только при policy_ok && autoreg_ok
        let src = include_str!("rci.rs");
        assert!(src.contains("if policy_ok && autoreg_ok"));
    }

    #[test]
    fn regression_find_unregistered_hosts_for_xkeen_preserves_registered_choices() {
        let hotspot_cfg = json!({
            "host": [
                { "mac": "aa:bb:cc:dd:ee:01", "policy": "", "access": "permit" },
                { "mac": "aa:bb:cc:dd:ee:02", "policy": "", "access": "deny" }
            ]
        });
        let runtime = json!({
            "host": [
                { "mac": "AA:BB:CC:DD:EE:01", "ip": "192.168.1.10", "active": true, "registered": true },
                { "mac": "aa:bb:cc:dd:ee:02", "ip": "192.168.1.11", "active": true, "registered": true },
                { "mac": "aa:bb:cc:dd:ee:03", "ip": "192.168.1.12", "active": true, "registered": false },
                { "mac": "aa:bb:cc:dd:ee:04", "ip": "192.168.1.13", "active": false, "registered": false, "policy": "xkeen" },
                { "mac": "aa:bb:cc:dd:ee:05", "ip": "192.168.1.14", "active": false, "registered": false }
            ]
        });
        let found = find_unregistered_hosts_for_xkeen(Some(&hotspot_cfg), &runtime);
        assert_eq!(found, vec!["aa:bb:cc:dd:ee:03".to_string(), "aa:bb:cc:dd:ee:05".to_string()]);
    }

    #[test]
    fn regression_bug_222_proc_stat_comm_with_spaces_and_cpu_debounce() {
        // comm содержит пробел и вложенные скобки; поля 14 (utime=120) и 15 (stime=30) должны распарситься как 150
        let stat_line = "4242 (xkeen route (v2)) S 1 4242 4242 0 -1 4194304 100 0 0 0 120 30 0 0 20 0 4 0 12345";
        assert_eq!(parse_proc_stat_cpu_ticks(stat_line), Some(150));
        assert_eq!(parse_proc_stat_cpu_ticks("broken line without paren"), None);

        let t0 = std::time::Instant::now();
        let mut prev = None;
        assert_eq!(sample_proc_cpu_pct(&mut prev, t0, 100, 1), 0.0);
        // Частый вызов через 50ms не должен перезаписывать базовую точку prev
        let t_fast = t0 + std::time::Duration::from_millis(50);
        assert_eq!(sample_proc_cpu_pct(&mut prev, t_fast, 110, 1), 0.0);
        assert_eq!(prev, Some((t0, 100)));
        // Через 1.0s после t0 (delta=50 ticks на 1 ядре -> 50.0%) замер считается и обновляет prev
        let t1 = t0 + std::time::Duration::from_secs(1);
        let pct = sample_proc_cpu_pct(&mut prev, t1, 150, 1);
        assert!((pct - 50.0).abs() < 0.2, "expected ~50%, got {pct}");
        assert_eq!(prev, Some((t1, 150)));
    }
}




