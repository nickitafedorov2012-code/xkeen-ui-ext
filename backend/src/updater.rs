// Самообновление панели: проверка релиза на GitHub + установка бинаря.
use crate::VERSION;
use axum::extract::State;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Digest;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::api::{api_err, api_ok};
use crate::AppState;

const JSDELIVR_RESOLVED: &str =
    "https://data.jsdelivr.com/v1/packages/gh/nickitafedorov2012-code/xkeen-ui-ext/resolved";
const JSDELIVR_CDN: &str = "https://cdn.jsdelivr.net/gh/nickitafedorov2012-code/xkeen-ui-ext";
const GITHUB_RELEASES: &str =
    "https://api.github.com/repos/nickitafedorov2012-code/xkeen-ui-ext/releases?per_page=10";
const GITHUB_RELEASES_ATOM: &str =
    "https://github.com/nickitafedorov2012-code/xkeen-ui-ext/releases.atom";
const GITHUB_RELEASE: &str = "https://github.com/nickitafedorov2012-code/xkeen-ui-ext/releases/download";
const GITHUB_LATEST: &str = "https://github.com/nickitafedorov2012-code/xkeen-ui-ext/releases/latest";
const GITHUB_RAW: &str = "https://raw.githubusercontent.com/nickitafedorov2012-code/xkeen-ui-ext";
const BIN_PATH: &str = "/opt/sbin/xkeen-route";
const INIT_SCRIPT: &str = "/opt/etc/init.d/S99xkeen-route";

pub const UPDATE_GUARD_HEALTHY_SECS: u64 = 30;
pub const UPDATE_GUARD_MAX_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateGuardState {
    pub version: String,
    pub bin_path: String,
    pub bak_path: String,
    pub init_script: String,
    pub started_at: u64,
    pub attempts: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateGuardAction {
    Nothing,
    Wait,
    Rollback,
}

pub fn update_guard_marker_path(config_path: &Path) -> PathBuf {
    let dir = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    dir.join("update-guard.json")
}

pub fn is_valid_semver_tag(tag: &str) -> bool {
    let s = tag.trim();
    let s = s.strip_prefix('v').unwrap_or(s);
    if s.is_empty() {
        return false;
    }
    let (core, pre) = match s.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (s, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    if !(2..=4).contains(&parts.len()) {
        return false;
    }
    if !parts
        .iter()
        .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    if let Some(p) = pre {
        if p.is_empty()
            || !p
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        {
            return false;
        }
    }
    true
}

fn ensure_private_dir_sync(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn open_private_staging_file_sync(path: &Path) -> std::io::Result<std::fs::File> {
    let _ = std::fs::remove_file(path);
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    opts.open(path)
}

async fn open_private_staging_file(path: &Path) -> std::io::Result<tokio::fs::File> {
    let _ = tokio::fs::remove_file(path).await;
    let mut opts = tokio::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    opts.open(path).await
}

pub fn write_update_guard_marker(marker: &Path, state: &UpdateGuardState) -> std::io::Result<()> {
    use std::io::Write;
    let body = serde_json::to_vec_pretty(state)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    if let Some(parent) = marker.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = marker.with_extension("json.tmp");
    let mut f = open_private_staging_file_sync(&tmp)?;
    f.write_all(&body)?;
    f.sync_all()?;
    std::fs::rename(&tmp, marker)
}

pub fn read_update_guard_marker(marker: &Path) -> Option<UpdateGuardState> {
    let bytes = std::fs::read(marker).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn clear_update_guard_marker(marker: &Path) {
    let _ = std::fs::remove_file(marker);
}

pub fn update_guard_decision(
    state: Option<&UpdateGuardState>,
    _now: u64,
    _healthy_for: u64,
) -> UpdateGuardAction {
    let Some(st) = state else {
        return UpdateGuardAction::Nothing;
    };
    if st.attempts >= UPDATE_GUARD_MAX_ATTEMPTS {
        return UpdateGuardAction::Rollback;
    }
    // Маркер сбрасывается ТОЛЬКО таймером текущего процесса после TcpListener::bind (main.rs),
    // чтобы 5-минутный cron не удалил защиту отката до 3-й попытки.
    UpdateGuardAction::Wait
}

/// Атомарный откат бинарника через staging-файл в той же директории + sync_all + rename
/// (предотвращает ETXTBSY при перезаписи запущенного исполняемого файла на Linux).
pub fn rollback_binary_atomic(bak: &Path, bin: &Path) -> Result<(), String> {
    use std::io::Write;
    let parent = bin.parent().unwrap_or_else(|| Path::new("/tmp"));
    let file_name = bin.file_name().and_then(|n| n.to_str()).unwrap_or("xkeen-route");
    let staging = parent.join(format!(".{file_name}.rollback.{}", std::process::id()));

    let bytes = std::fs::read(bak).map_err(|e| format!("чтение бэкапа {}: {e}", bak.display()))?;
    let mut f = open_private_staging_file_sync(&staging)
        .map_err(|e| format!("создание staging {}: {e}", staging.display()))?;
    if let Err(e) = f.write_all(&bytes) {
        let _ = std::fs::remove_file(&staging);
        return Err(format!("запись staging {}: {e}", staging.display()));
    }
    if let Err(e) = f.sync_all() {
        let _ = std::fs::remove_file(&staging);
        return Err(format!("sync_all staging {}: {e}", staging.display()));
    }
    drop(f);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755)) {
            let _ = std::fs::remove_file(&staging);
            return Err(format!("chmod staging {}: {e}", staging.display()));
        }
    }

    if let Err(e) = std::fs::rename(&staging, bin) {
        let _ = std::fs::remove_file(&staging);
        return Err(format!("rename {} -> {}: {e}", staging.display(), bin.display()));
    }
    Ok(())
}

fn current_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Проверяет маркер незавершённого обновления при старте: инкрементирует attempts,
/// при достижении порога откатывает бинарник из .bak и перезапускает сервис.
pub fn handle_startup_update_guard(config_path: &Path) {
    let marker = update_guard_marker_path(config_path);
    let Some(mut guard) = read_update_guard_marker(&marker) else {
        return;
    };
    guard.attempts = guard.attempts.saturating_add(1);
    let now = current_unix_secs();
    match update_guard_decision(Some(&guard), now, UPDATE_GUARD_HEALTHY_SECS) {
        UpdateGuardAction::Rollback => {
            crate::log_e!(
                "[UPDATE] Обнаружено {} неудачных запусков после обновления до {} — выполняю откат из {}",
                guard.attempts,
                guard.version,
                guard.bak_path
            );
            let bak = Path::new(&guard.bak_path);
            let bin = Path::new(&guard.bin_path);
            if bak.exists() {
                if let Err(e) = rollback_binary_atomic(bak, bin) {
                    crate::log_e!("[UPDATE] Ошибка атомарного отката бинарника из {}: {e}", guard.bak_path);
                    let _ = write_update_guard_marker(&marker, &guard);
                    return;
                }
            } else {
                crate::log_e!("[UPDATE] Файл бэкапа {} не найден, откат невозможен", guard.bak_path);
            }
            clear_update_guard_marker(&marker);
            if crate::config::is_valid_init_script_path(&guard.init_script)
                && Path::new(&guard.init_script).exists()
            {
                #[cfg(unix)]
                {
                    let _ = std::process::Command::new("sh")
                        .arg("-c")
                        .arg("(sleep 1 && exec sh \"$1\" restart) >/dev/null 2>&1 &")
                        .arg("_")
                        .arg(&guard.init_script)
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn();
                }
                #[cfg(not(unix))]
                {
                    let _ = std::process::Command::new(&guard.init_script)
                        .arg("restart")
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn();
                }
                std::process::exit(1);
            }
        }
        UpdateGuardAction::Wait => {
            let _ = write_update_guard_marker(&marker, &guard);
        }
        UpdateGuardAction::Nothing => {}
    }
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct GhReleaseAsset {
    pub name: String,
    #[serde(default)]
    #[allow(dead_code)]
    pub size: u64,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct GhRelease {
    pub tag_name: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub assets: Vec<GhReleaseAsset>,
}

static LAST_CHECK_STABLE: tokio::sync::Mutex<Option<(std::time::Instant, GhRelease)>> =
    tokio::sync::Mutex::const_new(None);
static LAST_CHECK_BETA: tokio::sync::Mutex<Option<(std::time::Instant, GhRelease)>> =
    tokio::sync::Mutex::const_new(None);
static LAST_CHECK_STABLE_ERR: tokio::sync::Mutex<Option<(std::time::Instant, String)>> =
    tokio::sync::Mutex::const_new(None);
static LAST_CHECK_BETA_ERR: tokio::sync::Mutex<Option<(std::time::Instant, String)>> =
    tokio::sync::Mutex::const_new(None);
static CHECK_STABLE_FETCH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static CHECK_BETA_FETCH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static UPDATE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const UPDATE_CHECK_TTL_SECS: u64 = 600;
const UPDATE_CHECK_NEG_TTL_SECS: u64 = 120;

#[derive(Deserialize)]
struct JsDelivrResolved {
    version: String,
}

/// Встроенные заметки последних 3 релизов из DEVELOPMENT.md (через build.rs) для компактности бинарника.
const EMBEDDED_DEV_MD: &str = include_str!(concat!(env!("OUT_DIR"), "/embedded_changelog.md"));

/// Клиент с проксированием через Mihomo mixed-port (обход блокировок ТСПУ для локальных процессов).
pub fn proxied_client(proxy_addr: &str) -> Option<reqwest::Client> {
    let proxy = reqwest::Proxy::all(proxy_addr).ok()?;
    reqwest::Client::builder()
        .proxy(proxy)
        .connect_timeout(Duration::from_secs(4))
        .http1_only()
        .build()
        .ok()
}

/// Клиент, привязанный к локальному IP конкретного WAN-интерфейса (использует source-policy routing pref 50..57).
pub fn client_bound_to_ip(ip: std::net::IpAddr) -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .local_address(ip)
        .connect_timeout(Duration::from_secs(4))
        .no_proxy()
        .build()
        .ok()
}

#[derive(Clone, Debug)]
struct TransportCandidate {
    label: String,
    client: reqwest::Client,
}

fn build_transport_candidates(
    direct: &reqwest::Client,
    proxy_url: &str,
    wan_ips: &[String],
) -> Vec<TransportCandidate> {
    let mut out = Vec::new();
    for raw_ip in wan_ips {
        if let Ok(ip) = raw_ip.trim().parse::<std::net::IpAddr>() {
            if let Some(client) = client_bound_to_ip(ip) {
                out.push(TransportCandidate {
                    label: format!("wan:{ip}"),
                    client,
                });
            }
        }
    }
    out.push(TransportCandidate {
        label: "direct".to_string(),
        client: direct.clone(),
    });
    if let Some(p) = proxied_client(proxy_url) {
        out.push(TransportCandidate {
            label: "proxy".to_string(),
            client: p,
        });
    }
    out
}

/// Запускает операцию одновременно по всем кандидатам (живые WAN, direct, proxy),
/// возвращает первый успешный результат и немедленно отменяет остальные ветки.
async fn race_candidates<T, F, Fut>(
    candidates: Vec<TransportCandidate>,
    op: F,
) -> Result<(T, String), String>
where
    T: Send + 'static,
    F: Fn(reqwest::Client) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = Result<T, String>> + Send + 'static,
{
    if candidates.is_empty() {
        return Err("Нет доступных каналов связи".into());
    }
    let op = std::sync::Arc::new(op);
    let mut set = tokio::task::JoinSet::new();
    for cand in candidates {
        let label = cand.label;
        let client = cand.client;
        let op_c = op.clone();
        set.spawn(async move { (label, op_c(client).await) });
    }
    let mut errors = Vec::new();
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok((label, Ok(val))) => {
                set.abort_all();
                return Ok((val, label));
            }
            Ok((label, Err(e))) => errors.push(format!("{label}: {e}")),
            Err(e) => errors.push(format!("task: {e}")),
        }
    }
    Err(errors.join("; "))
}

/// Вычисляет SHA-256 хеш байтового массива в шестнадцатеричном формате (hex)
pub fn compute_sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Проверяет совпадение вычисленного SHA-256 хеша с ожидаемым (case-insensitive)
pub fn verify_sha256(actual_hex: &str, expected_hex: &str) -> bool {
    let actual = actual_hex.trim().to_lowercase();
    let expected = expected_hex.trim().to_lowercase();
    !actual.is_empty() && actual == expected
}

/// Строгая верификация контрольной суммы релиза (баг 68)
pub fn verify_release_checksum(
    calculated_sha256: &str,
    expected_sha256: Option<&str>,
) -> Result<(), String> {
    let Some(exp) = expected_sha256.filter(|s| !s.trim().is_empty()) else {
        return Err("Контрольная сумма SHA-256 не опубликована в релизе — установка отменена в целях безопасности".to_string());
    };
    if !verify_sha256(calculated_sha256, exp) {
        return Err(format!("Ошибка верификации SHA-256: ожидалось {exp}, получено {calculated_sha256}"));
    }
    Ok(())
}

/// Строгая верификация SHA-256 архива ядра Mihomo (баг 68): при отсутствии хеша установка отменяется.
pub fn verify_core_checksum(expected: Option<&str>, actual: &str) -> Result<(), String> {
    verify_release_checksum(actual, expected)
}

/// Проверяет, что строка является валидным 64-символьным SHA-256 hex.
fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Извлекает SHA-256 из поля `asset.digest` GitHub Releases API (формат `sha256:<64hex>`, регистронезависимо).
pub fn extract_sha256_from_digest(digest: Option<&str>) -> Option<String> {
    let raw = digest?.trim();
    if raw.len() < 7 {
        return None;
    }
    let (prefix, rest) = raw.split_at(7);
    if !prefix.eq_ignore_ascii_case("sha256:") {
        return None;
    }
    let hex_part = rest.trim();
    if is_valid_sha256_hex(hex_part) {
        Some(hex_part.to_ascii_lowercase())
    } else {
        None
    }
}

/// Определяет, является ли ассет GitHub Release файлом контрольных сумм SHA-256.
pub fn is_checksum_asset_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    for bad_ext in [".gz", ".tgz", ".zip", ".xz", ".bz2", ".sig", ".asc", ".deb", ".rpm", ".ipk"] {
        if lower.ends_with(bad_ext) {
            return false;
        }
    }
    lower.ends_with(".sha256")
        || lower.ends_with(".sha256sum")
        || lower.ends_with(".sha256sums")
        || lower.contains("sha256sum")
        || lower.contains("sha256sums")
        || lower.contains("checksums")
        || lower.contains("checksum")
}

/// Выбирает до 4 checksum-ассетов из релиза, приоритизируя точный `<target_filename>.sha256*`.
pub fn select_checksum_assets<'a>(
    assets: &'a [MihomoReleaseAsset],
    target_filename: &str,
) -> Vec<&'a MihomoReleaseAsset> {
    const MAX_CHECKSUM_ASSETS: usize = 4;
    let target_lower = target_filename.trim().to_ascii_lowercase();
    let mut exact: Vec<&MihomoReleaseAsset> = Vec::new();
    let mut generic: Vec<&MihomoReleaseAsset> = Vec::new();

    for asset in assets {
        if !is_checksum_asset_name(&asset.name) {
            continue;
        }
        let name_lower = asset.name.trim().to_ascii_lowercase();
        if !target_lower.is_empty() && name_lower.starts_with(&target_lower) {
            exact.push(asset);
        } else {
            generic.push(asset);
        }
    }

    exact.into_iter().chain(generic).take(MAX_CHECKSUM_ASSETS).collect()
}

fn strip_checksum_token_wrappers(token: &str) -> &str {
    token.trim_matches(|c: char| {
        matches!(
            c,
            '`' | '*' | '"' | '\'' | '(' | ')' | '[' | ']' | '|' | ',' | ';' | ':' | '<' | '>'
        )
    })
}

fn token_as_sha256_hex(token: &str) -> Option<String> {
    let cleaned = strip_checksum_token_wrappers(token);
    if is_valid_sha256_hex(cleaned) {
        return Some(cleaned.to_ascii_lowercase());
    }
    extract_sha256_from_digest(Some(cleaned))
}

fn token_matches_target_filename(token: &str, target_base: &str) -> bool {
    let cleaned = strip_checksum_token_wrappers(token)
        .trim_start_matches('*')
        .trim_start_matches("./");
    if cleaned.is_empty() {
        return false;
    }
    let base = cleaned.rsplit('/').next().unwrap_or(cleaned);
    base == target_base || base.eq_ignore_ascii_case(target_base)
}

/// Извлекает ожидаемый SHA-256 хеш из текста чексуммы:
/// GNU (`<hex>  file`, `<hex> *file`), BSD (`SHA256 (file) = <hex>`), `file: <hex>`,
/// markdown-таблиц (`| file | `<hex>` |`), списков с бэктиками и plain single-hash файлов.
pub fn extract_hash_from_checksum_text(text: &str, target_filename: &str) -> Option<String> {
    let clean_target = target_filename.trim();
    let target_base = clean_target.rsplit('/').next().unwrap_or(clean_target);

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        // Plain single-hash файл (например, `foo.tar.gz.sha256` содержит только 64 hex)
        let ws_parts: Vec<&str> = trimmed.split_whitespace().collect();
        if ws_parts.len() == 1 {
            if let Some(hex) = token_as_sha256_hex(ws_parts[0]) {
                return Some(hex);
            }
        }

        // Разбиваем строку по пробелам и разделителям markdown-таблицы `|`
        let mut tokens: Vec<&str> = Vec::new();
        for seg in trimmed.split(|c: char| c.is_whitespace() || c == '|') {
            let s = seg.trim();
            if s.is_empty() {
                continue;
            }
            tokens.push(s);
            // Поддержка склеенных пар `file:hex` и `file=hex` (но не `sha256:hex`, его разберёт token_as_sha256_hex)
            if let Some((lhs, rhs)) = s.split_once('=') {
                if !lhs.is_empty() && !rhs.is_empty() {
                    tokens.push(lhs);
                    tokens.push(rhs);
                }
            }
            if let Some((lhs, rhs)) = s.split_once(':') {
                if !lhs.eq_ignore_ascii_case("sha256") && !lhs.is_empty() && !rhs.is_empty() {
                    tokens.push(lhs);
                    tokens.push(rhs);
                }
            }
        }

        let found_hash = tokens.iter().find_map(|t| token_as_sha256_hex(t));
        let Some(hash) = found_hash else {
            continue;
        };

        if target_base.is_empty() {
            return Some(hash);
        }

        let file_matched = tokens
            .iter()
            .any(|t| token_matches_target_filename(t, target_base));
        if file_matched {
            return Some(hash);
        }
    }
    None
}

/// Лимиты скачивания. Общий таймаут на весь файл обрывал медленную, но живую загрузку:
/// 10 МБ при 150 КБ/с не успевали за 60 с ни через прокси, ни напрямую. Теперь загрузка
/// обрывается, только если данные перестали приходить (`stall`), а `total` — страховка от вечной.
#[derive(Clone, Copy, Debug)]
pub struct DownloadLimits {
    /// Ожидание ответа сервера (заголовков).
    pub response: Duration,
    /// Сколько можно ждать очередной порции данных.
    pub stall: Duration,
    /// Предел на весь файл.
    pub total: Duration,
}

impl Default for DownloadLimits {
    fn default() -> Self {
        Self {
            response: Duration::from_secs(30),
            stall: Duration::from_secs(30),
            total: Duration::from_secs(15 * 60),
        }
    }
}

/// Прогресс скачивания: (скачано байт, размер файла, если сервер его сообщил).
pub type DownloadProgress<'a> = &'a (dyn Fn(u64, Option<u64>) + Send + Sync);

/// Скачивает тело ответа порциями с контролем «зависания» вместо общего таймаута.
pub async fn fetch_body(
    client: &reqwest::Client,
    url: &str,
    limits: DownloadLimits,
    progress: DownloadProgress<'_>,
) -> Result<Vec<u8>, String> {
    let started = std::time::Instant::now();
    let mut res = tokio::time::timeout(
        limits.response,
        client
            .get(url)
            .header("User-Agent", "xkeen-route")
            .timeout(limits.total)
            .send(),
    )
    .await
    .map_err(|_| format!("сервер не ответил за {} с", limits.response.as_secs()))?
    .map_err(|e| format!("сетевая ошибка: {e}"))?;
    if !res.status().is_success() {
        return Err(format!("HTTP статус {}", res.status()));
    }
    let total = res.content_length();
    let mut body: Vec<u8> = Vec::with_capacity(total.unwrap_or(0).min(64 << 20) as usize);
    let over_total = |got: usize| {
        format!(
            "загрузка не уложилась в {} с (скачано {got} из {} байт)",
            limits.total.as_secs(),
            total.map(|t| t.to_string()).unwrap_or_else(|| "?".into())
        )
    };
    progress(0, total);
    loop {
        let left = limits.total.saturating_sub(started.elapsed());
        if left.is_zero() {
            return Err(over_total(body.len()));
        }
        match tokio::time::timeout(limits.stall.min(left), res.chunk()).await {
            Err(_) if started.elapsed() >= limits.total => return Err(over_total(body.len())),
            Err(_) => {
                return Err(format!(
                    "данные перестали приходить (скачано {} байт)",
                    body.len()
                ))
            }
            Ok(Err(e)) if started.elapsed() >= limits.total || e.is_timeout() => {
                return Err(over_total(body.len()));
            }
            Ok(Err(e)) => return Err(format!("ошибка чтения данных: {e}")),
            Ok(Ok(None)) => break,
            Ok(Ok(Some(chunk))) => {
                body.extend_from_slice(&chunk);
                progress(body.len() as u64, total);
            }
        }
    }
    if let Some(t) = total {
        if body.len() as u64 != t {
            return Err(format!("файл скачан не полностью ({} из {t} байт)", body.len()));
        }
    }
    Ok(body)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TransportChannel {
    Direct,
    Proxy,
}

/// Параллельно запускает `direct` и `proxy` запросы и возвращает первый успешный результат
/// вместе с каналом-победителем. При провале одного канала немедленно дожидается второго.
async fn race_direct_and_proxy<T, F, Fut>(
    direct: &reqwest::Client,
    proxied: Option<&reqwest::Client>,
    op: F,
) -> Result<(T, TransportChannel), String>
where
    F: Fn(reqwest::Client) -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    let Some(proxy_client) = proxied else {
        let res = op(direct.clone()).await?;
        return Ok((res, TransportChannel::Direct));
    };

    let direct_fut = std::pin::pin!(op(direct.clone()));
    let proxy_fut = std::pin::pin!(op(proxy_client.clone()));
    match futures_util::future::select(direct_fut, proxy_fut).await {
        futures_util::future::Either::Left((res, second_fut)) => match res {
            Ok(v) => Ok((v, TransportChannel::Direct)),
            Err(e1) => match second_fut.await {
                Ok(v) => Ok((v, TransportChannel::Proxy)),
                Err(e2) => Err(format!("{e1}; {e2}")),
            },
        },
        futures_util::future::Either::Right((res, second_fut)) => match res {
            Ok(v) => Ok((v, TransportChannel::Proxy)),
            Err(e1) => match second_fut.await {
                Ok(v) => Ok((v, TransportChannel::Direct)),
                Err(e2) => Err(format!("{e1}; {e2}")),
            },
        },
    }
}

struct StreamedFileResult {
    total_bytes: usize,
    header: [u8; 20],
    sha256_hex: String,
}

/// Потоково скачивает файл на диск с контролем response/stall/total таймаутов и вычислением SHA-256.
async fn stream_url_to_file(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    limits: DownloadLimits,
) -> Result<StreamedFileResult, String> {
    use tokio::io::AsyncWriteExt;

    let started = std::time::Instant::now();
    let mut res = tokio::time::timeout(
        limits.response,
        client
            .get(url)
            .header("User-Agent", "xkeen-route")
            .timeout(limits.total)
            .send(),
    )
    .await
    .map_err(|_| format!("сервер не ответил за {} с", limits.response.as_secs()))?
    .map_err(|e| format!("сетевая ошибка: {e}"))?;

    if !res.status().is_success() {
        return Err(format!("HTTP статус {}", res.status()));
    }

    let expected_len = res.content_length();
    let mut file = open_private_staging_file(dest)
        .await
        .map_err(|e| format!("Создание временного файла: {e}"))?;

    let mut total_bytes = 0usize;
    let mut header = [0u8; 20];
    let mut header_len = 0usize;
    let mut hasher = sha2::Sha256::new();

    let cleanup_err = |msg: String, p: &Path| {
        let p = p.to_path_buf();
        async move {
            let _ = tokio::fs::remove_file(&p).await;
            Err::<StreamedFileResult, String>(msg)
        }
    };

    loop {
        let left = limits.total.saturating_sub(started.elapsed());
        if left.is_zero() {
            drop(file);
            return cleanup_err(
                format!(
                    "загрузка не уложилась в {} с (скачано {total_bytes} байт)",
                    limits.total.as_secs()
                ),
                dest,
            )
            .await;
        }
        match tokio::time::timeout(limits.stall.min(left), res.chunk()).await {
            Err(_) if started.elapsed() >= limits.total => {
                drop(file);
                return cleanup_err(
                    format!(
                        "загрузка не уложилась в {} с (скачано {total_bytes} байт)",
                        limits.total.as_secs()
                    ),
                    dest,
                )
                .await;
            }
            Err(_) => {
                drop(file);
                return cleanup_err(
                    format!("данные перестали приходить (скачано {total_bytes} байт)"),
                    dest,
                )
                .await;
            }
            Ok(Err(e)) if started.elapsed() >= limits.total || e.is_timeout() => {
                drop(file);
                return cleanup_err(
                    format!(
                        "загрузка не уложилась в {} с (скачано {total_bytes} байт)",
                        limits.total.as_secs()
                    ),
                    dest,
                )
                .await;
            }
            Ok(Err(e)) => {
                drop(file);
                return cleanup_err(format!("Загрузка прервана: {e}"), dest).await;
            }
            Ok(Ok(None)) => break,
            Ok(Ok(Some(chunk))) => {
                if header_len < 20 {
                    let needed = 20 - header_len;
                    let take = chunk.len().min(needed);
                    header[header_len..header_len + take].copy_from_slice(&chunk[..take]);
                    header_len += take;
                }
                total_bytes += chunk.len();
                sha2::Digest::update(&mut hasher, &chunk);
                if let Err(e) = file.write_all(&chunk).await {
                    drop(file);
                    return cleanup_err(format!("Ошибка записи: {e}"), dest).await;
                }
            }
        }
    }

    if let Err(e) = file.flush().await {
        drop(file);
        return cleanup_err(format!("Сброс буфера: {e}"), dest).await;
    }
    drop(file);

    if let Some(t) = expected_len {
        if total_bytes as u64 != t {
            let _ = tokio::fs::remove_file(dest).await;
            return Err(format!("файл скачан не полностью ({total_bytes} из {t} байт)"));
        }
    }

    Ok(StreamedFileResult {
        total_bytes,
        header,
        sha256_hex: hex::encode(sha2::Digest::finalize(hasher)),
    })
}

/// Пробует потоково скачать `url` по списку клиентов; при обрыве посреди тела или stall
/// очищает staging-файл и немедленно переключается на следующий живой канал.
async fn stream_url_with_fallback(
    clients: &[(String, reqwest::Client)],
    url: &str,
    dest: &Path,
    limits: DownloadLimits,
) -> Result<(StreamedFileResult, String), String> {
    let mut last_err = String::from("Нет доступных каналов загрузки");
    for (label, http) in clients {
        let _ = tokio::fs::remove_file(dest).await;
        crate::log_i!("[UPDATE] Попытка потоковой загрузки ({label}): {url}");
        match stream_url_to_file(http, url, dest, limits).await {
            Ok(res) => return Ok((res, label.clone())),
            Err(e) => {
                let _ = tokio::fs::remove_file(dest).await;
                crate::log_w!("[UPDATE] Ошибка загрузки ({label}): {e}");
                last_err = format!("{label}: {e}");
            }
        }
    }
    Err(last_err)
}

pub async fn download_file_verified_with_progress(
    direct: &reqwest::Client,
    url: &str,
    expected_sha256: Option<&str>,
    proxy_fallback: &str,
    limits: DownloadLimits,
    progress: DownloadProgress<'_>,
) -> Result<Vec<u8>, String> {
    let proxied = proxied_client(proxy_fallback);
    let mut clients: Vec<(&str, &reqwest::Client)> = Vec::new();
    if let Some(ref p) = proxied {
        clients.push(("proxy", p));
    }
    clients.push(("direct", direct));

    let mut downloaded_bytes: Option<Vec<u8>> = None;
    let mut last_err = String::from("Не удалось подключиться к серверу");

    for (mode_name, client) in &clients {
        crate::log_i!("[download_file_verified] Попытка загрузки ({mode_name}): {url}");
        match fetch_body(client, url, limits, progress).await {
            Ok(bytes) => {
                downloaded_bytes = Some(bytes);
                break;
            }
            Err(e) => {
                crate::log_w!("[download_file_verified] Загрузка ({mode_name}) не удалась: {e}");
                last_err = format!("Не удалось скачать ({mode_name}): {e}");
            }
        }
    }

    let bytes = downloaded_bytes.ok_or(last_err)?;

    // Верификация SHA-256 (обязательная, без молчаливого пропуска)
    let exp_clean = expected_sha256
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Отсутствует обязательный SHA-256 для проверки целостности".to_string())?
        .to_ascii_lowercase();
    let calculated_hash = compute_sha256(&bytes);
    if calculated_hash != exp_clean {
        return Err(format!(
            "Ошибка верификации SHA-256: ожидалось {exp_clean}, получено {calculated_hash}"
        ));
    }
    crate::log_i!("[download_file_verified] Хеш SHA-256 успешно верифицирован: {calculated_hash}");

    Ok(bytes)
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum PreSegment {
    Num(u64),
    Text(String),
}

pub fn version_tuple(v: &str) -> (Vec<u64>, bool, Vec<PreSegment>) {
    let clean = v.trim_start_matches('v');
    let mut split = clean.splitn(2, '-');
    let main_part = split.next().unwrap_or(clean);
    let pre_part = split.next();
    let mut parts: Vec<u64> = main_part
        .split('.')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<u64>().ok())
        .collect();
    while parts.len() > 1 && parts.last() == Some(&0) {
        parts.pop();
    }
    let mut pre_segs = Vec::new();
    if let Some(pre) = pre_part {
        let mut buf = String::new();
        let mut is_digits: Option<bool> = None;
        for ch in pre.chars() {
            if !ch.is_ascii_alphanumeric() {
                if !buf.is_empty() {
                    if is_digits == Some(true) {
                        if let Ok(n) = buf.parse::<u64>() {
                            pre_segs.push(PreSegment::Num(n));
                        }
                    } else {
                        pre_segs.push(PreSegment::Text(buf.to_ascii_lowercase()));
                    }
                    buf.clear();
                    is_digits = None;
                }
                continue;
            }
            let d = ch.is_ascii_digit();
            if let Some(prev_d) = is_digits {
                if prev_d != d && !buf.is_empty() {
                    if prev_d {
                        if let Ok(n) = buf.parse::<u64>() {
                            pre_segs.push(PreSegment::Num(n));
                        }
                    } else {
                        pre_segs.push(PreSegment::Text(buf.to_ascii_lowercase()));
                    }
                    buf.clear();
                }
            }
            is_digits = Some(d);
            buf.push(ch);
        }
        if !buf.is_empty() {
            if is_digits == Some(true) {
                if let Ok(n) = buf.parse::<u64>() {
                    pre_segs.push(PreSegment::Num(n));
                }
            } else {
                pre_segs.push(PreSegment::Text(buf.to_ascii_lowercase()));
            }
        }
    }
    (parts, pre_part.is_none(), pre_segs)
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    version_tuple(latest) > version_tuple(current)
}

/// Первые строки release notes (список изменений) для UI.
fn notes_lines(body: &str, max: usize) -> Vec<String> {
    body.lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with("<!--"))
        // Срезаем только маркер списка; markdown-выделение (**жирный**) не трогаем.
        .map(|l| {
            l.strip_prefix("- ")
                .or_else(|| l.strip_prefix("* "))
                .unwrap_or(l)
                .trim()
                .to_string()
        })
        .filter(|l| !l.is_empty())
        .take(max)
        .collect()
}

pub fn extract_notes_from_markdown(text: &str, tag: &str) -> String {
    let clean_tag = tag.trim_start_matches('v');
    let v_tag = format!("v{clean_tag}");
    let mut lines = Vec::new();
    let mut in_section = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("### ") || t.starts_with("## ") {
            if in_section {
                break;
            }
            let heading_ver = t
                .trim_start_matches('#')
                .trim()
                .split_whitespace()
                .next()
                .unwrap_or("");
            if heading_ver == v_tag || heading_ver == tag {
                in_section = true;
            }
            continue;
        }
        if in_section && (t.starts_with("- ") || t.starts_with("* ")) {
            lines.push(t[2..].trim().to_string());
        }
    }
    // Если точный тег не найден, берём самую верхнюю секцию ### v... или ## v...
    if lines.is_empty() {
        for line in text.lines() {
            let t = line.trim();
            if t.starts_with("### ") || t.starts_with("## ") {
                if in_section {
                    break;
                }
                if t.contains("v1.") || t.contains("v2.") {
                    in_section = true;
                }
                continue;
            }
            if in_section && (t.starts_with("- ") || t.starts_with("* ")) {
                lines.push(t[2..].trim().to_string());
            }
        }
    }
    lines.join("\n")
}

/// Извлекает теги релизов из GitHub Atom feed (`/releases.atom`), включая pre-release.
pub fn parse_releases_atom_tags(xml: &str) -> Vec<String> {
    let mut tags = Vec::new();
    let marker = "/releases/tag/";
    let mut rest = xml;
    while let Some(pos) = rest.find(marker) {
        let after = &rest[pos + marker.len()..];
        let end = after
            .find(|c: char| c == '"' || c == '\'' || c == '<' || c.is_whitespace())
            .unwrap_or(after.len());
        let tag = after[..end].trim().to_string();
        if !tag.is_empty() && !tags.contains(&tag) {
            tags.push(tag);
        }
        rest = &after[end..];
    }
    tags
}
/// Отсеивает draft, а для stable-канала — также prerelease.
pub fn select_best_release(list: Vec<GhRelease>, include_beta: bool) -> Option<GhRelease> {
    list.into_iter()
        .filter(|r| !r.draft && (include_beta || !r.prerelease))
        .max_by(|a, b| version_tuple(&a.tag_name).cmp(&version_tuple(&b.tag_name)))
}

/// Проверяет, загружены ли бинарник и .sha256 для целевой архитектуры в ассетах релиза.
/// Если список ассетов пуст (например, получен через редирект latest/jsDelivr), возвращает true.
pub fn is_release_asset_ready(rel: &GhRelease, arch: &str) -> bool {
    if rel.assets.is_empty() {
        return true;
    }
    let candidates = get_asset_candidates(arch);
    if candidates.is_empty() {
        return true;
    }
    candidates.iter().any(|cand| {
        let sha_name = format!("{cand}.sha256");
        let has_bin = rel.assets.iter().any(|a| a.name == *cand);
        let has_sha = rel.assets.iter().any(|a| a.name == sha_name);
        has_bin && has_sha
    })
}

async fn fetch_latest_via_client(
    http: &reqwest::Client,
    include_beta: bool,
) -> Result<GhRelease, (String, bool)> {
    let mut rate_limited = false;
    if include_beta {
        // Для beta-канала гоняем GitHub API и Atom feed параллельно — не ждём зависания одного из них
        let api_fut = async {
            let res = http
                .get(GITHUB_RELEASES)
                .header("Accept", "application/vnd.github+json")
                .header("User-Agent", "xkeen-route")
                .timeout(Duration::from_secs(5))
                .send()
                .await
                .map_err(|e| (e.to_string(), false))?;
            if res.status() == reqwest::StatusCode::FORBIDDEN
                || res.status() == reqwest::StatusCode::TOO_MANY_REQUESTS
            {
                return Err(("rate_limit".to_string(), true));
            }
            if !res.status().is_success() {
                return Err((format!("HTTP {}", res.status()), false));
            }
            let list = res
                .json::<Vec<GhRelease>>()
                .await
                .map_err(|e| (e.to_string(), false))?;
            let mut rel = select_best_release(list, true)
                .ok_or_else(|| ("empty".to_string(), false))?;
            if rel.body.trim().is_empty() && is_newer(&rel.tag_name, VERSION) {
                rel.body = fetch_notes(http, &rel.tag_name).await;
            }
            Ok::<GhRelease, (String, bool)>(rel)
        };
        let atom_fut = async {
            let res = http
                .get(GITHUB_RELEASES_ATOM)
                .header("User-Agent", "xkeen-route")
                .timeout(Duration::from_secs(5))
                .send()
                .await
                .map_err(|e| (e.to_string(), false))?;
            if !res.status().is_success() {
                return Err((format!("HTTP {}", res.status()), false));
            }
            let xml = res.text().await.map_err(|e| (e.to_string(), false))?;
            let tag = parse_releases_atom_tags(&xml)
                .into_iter()
                .max_by(|a, b| version_tuple(a).cmp(&version_tuple(b)))
                .ok_or_else(|| ("no atom tags".to_string(), false))?;
            let notes = if is_newer(&tag, VERSION) {
                fetch_notes(http, &tag).await
            } else {
                String::new()
            };
            Ok::<GhRelease, (String, bool)>(GhRelease {
                tag_name: tag,
                body: notes,
                ..Default::default()
            })
        };
        let api_p = std::pin::pin!(api_fut);
        let atom_p = std::pin::pin!(atom_fut);
        match futures_util::future::select(api_p, atom_p).await {
            futures_util::future::Either::Left((Ok(rel), _)) => return Ok(rel),
            futures_util::future::Either::Left((Err((_, rl)), second)) => {
                rate_limited |= rl;
                match second.await {
                    Ok(rel) => return Ok(rel),
                    Err((_, rl2)) => rate_limited |= rl2,
                }
            }
            futures_util::future::Either::Right((Ok(rel), _)) => return Ok(rel),
            futures_util::future::Either::Right((Err((_, rl)), first)) => {
                rate_limited |= rl;
                match first.await {
                    Ok(rel) => return Ok(rel),
                    Err((_, rl2)) => rate_limited |= rl2,
                }
            }
        }
        return Err(("GitHub API недоступен для проверки beta-релизов".into(), rate_limited));
    }

    // Для stable: параллельно гоняем быстрый редирект GitHub releases/latest и jsDelivr CDN
    let latest_fut = async {
        let res = http
            .get(GITHUB_LATEST)
            .timeout(Duration::from_secs(4))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let final_url = res.url().to_string();
        let tag = final_url
            .split("/releases/tag/")
            .nth(1)
            .map(|t| t.trim_matches('/').to_string())
            .filter(|t| !t.is_empty())
            .ok_or_else(|| "no tag".to_string())?;
        let notes = if is_newer(&tag, VERSION) {
            fetch_notes(http, &tag).await
        } else {
            String::new()
        };
        Ok::<GhRelease, String>(GhRelease {
            tag_name: tag,
            body: notes,
            ..Default::default()
        })
    };
    let jsd_fut = async {
        let res = http
            .get(JSDELIVR_RESOLVED)
            .timeout(Duration::from_secs(4))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status()));
        }
        let r = res.json::<JsDelivrResolved>().await.map_err(|e| e.to_string())?;
        let tag = format!("v{}", r.version.trim_start_matches('v'));
        let notes = if is_newer(&tag, VERSION) {
            fetch_notes(http, &tag).await
        } else {
            String::new()
        };
        Ok::<GhRelease, String>(GhRelease {
            tag_name: tag,
            body: notes,
            ..Default::default()
        })
    };
    let latest_p = std::pin::pin!(latest_fut);
    let jsd_p = std::pin::pin!(jsd_fut);
    match futures_util::future::select(latest_p, jsd_p).await {
        futures_util::future::Either::Left((Ok(rel), _)) => return Ok(rel),
        futures_util::future::Either::Left((Err(_), second)) => {
            if let Ok(rel) = second.await {
                return Ok(rel);
            }
        }
        futures_util::future::Either::Right((Ok(rel), _)) => return Ok(rel),
        futures_util::future::Either::Right((Err(_), first)) => {
            if let Ok(rel) = first.await {
                return Ok(rel);
            }
        }
    }

    // 3. GitHub REST API (список релизов — строго без draft и prerelease для stable)
    if let Ok(res) = http
        .get(GITHUB_RELEASES)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "xkeen-route")
        .timeout(Duration::from_secs(6))
        .send()
        .await
    {
        if res.status() == reqwest::StatusCode::FORBIDDEN
            || res.status() == reqwest::StatusCode::TOO_MANY_REQUESTS
        {
            rate_limited = true;
        } else if res.status().is_success() {
            if let Ok(list) = res.json::<Vec<GhRelease>>().await {
                if let Some(mut rel) = select_best_release(list, false) {
                    if rel.body.trim().is_empty() && is_newer(&rel.tag_name, VERSION) {
                        rel.body = fetch_notes(http, &rel.tag_name).await;
                    }
                    return Ok(rel);
                }
            }
        }
    }

    Err((
        "GitHub и jsDelivr недоступны (напрямую и через прокси)".into(),
        rate_limited,
    ))
}

async fn fetch_latest_with_channel(
    direct: &reqwest::Client,
    proxy_url: &str,
    wan_ips: &[String],
    include_beta: bool,
) -> Result<(GhRelease, String), String> {
    let candidates = build_transport_candidates(direct, proxy_url, wan_ips);
    let rate_limited = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let rl_flag = rate_limited.clone();

    let res = race_candidates(candidates, move |http| {
        let rl = rl_flag.clone();
        async move {
            match fetch_latest_via_client(&http, include_beta).await {
                Ok(rel) => Ok(rel),
                Err((msg, was_rl)) => {
                    if was_rl {
                        rl.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    Err(msg)
                }
            }
        }
    })
    .await;

    match res {
        Ok(ok) => Ok(ok),
        Err(_) if rate_limited.load(std::sync::atomic::Ordering::Relaxed) => {
            Err("Превышен лимит запросов GitHub API (403 Rate Limit). Попробуйте позже.".into())
        }
        Err(_) if include_beta => {
            Err("GitHub API недоступен для проверки beta-релизов".into())
        }
        Err(_) => Err("GitHub и jsDelivr недоступны (напрямую и через прокси)".into()),
    }
}

async fn fetch_latest(
    direct: &reqwest::Client,
    proxy_url: &str,
    wan_ips: &[String],
    include_beta: bool,
) -> Result<GhRelease, String> {
    fetch_latest_with_channel(direct, proxy_url, wan_ips, include_beta)
        .await
        .map(|(rel, _)| rel)
}

/// Кэшированное получение последнего релиза (раздельный кэш для stable и beta, singleflight и negative cache).
/// Возвращает `(release, stale_warning)`.
async fn get_latest_cached(
    http: &reqwest::Client,
    proxy_url: &str,
    wan_ips: &[String],
    include_beta: bool,
    force: bool,
) -> Result<(GhRelease, Option<String>), String> {
    let cache_mutex = if include_beta {
        &LAST_CHECK_BETA
    } else {
        &LAST_CHECK_STABLE
    };
    let err_mutex = if include_beta {
        &LAST_CHECK_BETA_ERR
    } else {
        &LAST_CHECK_STABLE_ERR
    };
    let fetch_lock = if include_beta {
        &CHECK_BETA_FETCH_LOCK
    } else {
        &CHECK_STABLE_FETCH_LOCK
    };
    let ttl = Duration::from_secs(UPDATE_CHECK_TTL_SECS);
    let neg_ttl = Duration::from_secs(UPDATE_CHECK_NEG_TTL_SECS);

    if !force {
        let guard = cache_mutex.lock().await;
        if let Some((time, ref rel)) = *guard {
            if time.elapsed() < ttl {
                return Ok((rel.clone(), None));
            }
        }
        drop(guard);
        let eguard = err_mutex.lock().await;
        if let Some((time, ref err_msg)) = *eguard {
            if time.elapsed() < neg_ttl {
                let guard = cache_mutex.lock().await;
                if let Some((_, ref rel)) = *guard {
                    return Ok((rel.clone(), Some(format!("Показаны кэшированные данные: {err_msg}"))));
                }
                return Err(err_msg.clone());
            }
        }
    }

    let _sf = fetch_lock.lock().await;
    if !force {
        let guard = cache_mutex.lock().await;
        if let Some((time, ref rel)) = *guard {
            if time.elapsed() < ttl {
                return Ok((rel.clone(), None));
            }
        }
        drop(guard);
        let eguard = err_mutex.lock().await;
        if let Some((time, ref err_msg)) = *eguard {
            if time.elapsed() < neg_ttl {
                let guard = cache_mutex.lock().await;
                if let Some((_, ref rel)) = *guard {
                    return Ok((rel.clone(), Some(format!("Показаны кэшированные данные: {err_msg}"))));
                }
                return Err(err_msg.clone());
            }
        }
    }

    match fetch_latest(http, proxy_url, wan_ips, include_beta).await {
        Ok(fresh) => {
            *err_mutex.lock().await = None;
            let mut guard = cache_mutex.lock().await;
            *guard = Some((std::time::Instant::now(), fresh.clone()));
            Ok((fresh, None))
        }
        Err(e) => {
            *err_mutex.lock().await = Some((std::time::Instant::now(), e.clone()));
            // При ошибке (например 403 Rate Limit) возвращаем последний закэшированный релиз с пометкой
            let guard = cache_mutex.lock().await;
            if let Some((_, ref rel)) = *guard {
                Ok((rel.clone(), Some(format!("Показаны кэшированные данные: {e}"))))
            } else {
                Err(e)
            }
        }
    }
}

/// Список изменений: секция `### {tag}` из DEVELOPMENT.md через jsDelivr CDN,
/// затем raw.githubusercontent.com, затем встроенный DEVELOPMENT.md.
async fn fetch_notes(http: &reqwest::Client, tag: &str) -> String {
    let urls = [
        format!("{JSDELIVR_CDN}@{tag}/DEVELOPMENT.md"),
        format!("{GITHUB_RAW}/{tag}/DEVELOPMENT.md"),
    ];
    for url in &urls {
        if let Ok(res) = http.get(url).timeout(Duration::from_secs(8)).send().await {
            if res.status().is_success() {
                if let Ok(text) = res.text().await {
                    let extracted = extract_notes_from_markdown(&text, tag);
                    if !extracted.is_empty() {
                        return extracted;
                    }
                }
            }
        }
    }
    extract_notes_from_markdown(EMBEDDED_DEV_MD, tag)
}

/// Кэшированная проверка обновлений (текущая версия, последняя версия, доступность, список изменений).
pub async fn check_update_info_with_channel_force(
    state: &AppState,
    include_beta: bool,
    force: bool,
) -> (String, String, bool, Vec<String>, bool, Option<String>) {
    let proxy_url = {
        let cfg = state.cfg_snapshot().await;
        cfg.mihomo_proxy_url()
    };
    let wan_ips = state.multiwan.live_wan_ips().await;
    let current_tag = format!("v{}", VERSION.trim_start_matches('v'));
    let (rel, cache_warning) =
        match get_latest_cached(&state.http, &proxy_url, &wan_ips, include_beta, force).await {
        Ok(r) => r,
        Err(err) => {
            let fallback_notes = extract_notes_from_markdown(EMBEDDED_DEV_MD, &current_tag);
            return (
                VERSION.to_string(),
                current_tag,
                false,
                notes_lines(&fallback_notes, 12),
                true,
                Some(err),
            );
        }
    };
    let latest = rel.tag_name.clone();
    let asset_ready = is_release_asset_ready(&rel, current_arch());
    let update_available = is_newer(&latest, VERSION);
    let body_to_use = if !update_available {
        let local_notes = extract_notes_from_markdown(EMBEDDED_DEV_MD, &current_tag);
        if !local_notes.is_empty() {
            local_notes
        } else if !rel.body.trim().is_empty() {
            rel.body.clone()
        } else {
            extract_notes_from_markdown(EMBEDDED_DEV_MD, &latest)
        }
    } else if !rel.body.trim().is_empty() {
        rel.body.clone()
    } else {
        extract_notes_from_markdown(EMBEDDED_DEV_MD, &latest)
    };
    (
        VERSION.to_string(),
        latest,
        update_available,
        notes_lines(&body_to_use, 12),
        asset_ready,
        cache_warning,
    )
}

pub async fn check_update_info_with_channel(
    state: &AppState,
    include_beta: bool,
) -> (String, String, bool, Vec<String>) {
    let (cur, lat, avail, notes, _, _) =
        check_update_info_with_channel_force(state, include_beta, false).await;
    (
        cur,
        if avail { lat } else { format!("v{}", VERSION.trim_start_matches('v')) },
        avail,
        notes,
    )
}

pub async fn check_update_info(state: &AppState) -> (String, String, bool, Vec<String>) {
    let cfg_channel = {
        let cfg = state.config.read().await;
        cfg.system.update_channel.clone()
    };
    let include_beta = if cfg_channel == "beta" {
        true
    } else if cfg_channel == "stable" {
        false
    } else {
        VERSION.contains('-')
    };
    check_update_info_with_channel(state, include_beta).await
}

#[derive(Debug, Deserialize, Default)]
pub struct CheckQuery {
    pub channel: Option<String>,
    pub force: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct SetChannelReq {
    pub channel: String,
}

/// POST /api/update/channel — сохранить выбранный канал обновлений ("stable" | "beta") в конфиге на роутере.
pub async fn set_channel(
    State(state): State<AppState>,
    axum::Json(req): axum::Json<SetChannelReq>,
) -> Response {
    let ch = req.channel.trim().to_lowercase();
    if ch != "stable" && ch != "beta" {
        return api_err("Недопустимый канал обновлений (ожидается stable или beta)");
    }
    if let Err(e) = state
        .update_config(|cfg| {
            cfg.system.update_channel = ch.clone();
        })
        .await
    {
        return api_err(format!("Не удалось сохранить канал в конфиге: {e}"));
    }
    api_ok(json!({ "channel": ch }))
}

/// GET /api/update/check — текущая/последняя версия + список изменений (всегда включает changelog).
pub async fn check(
    State(state): State<AppState>,
    axum::extract::Query(query): axum::extract::Query<CheckQuery>,
) -> Response {
    let cfg_channel = {
        let cfg = state.config.read().await;
        cfg.system.update_channel.clone()
    };
    let default_channel = if cfg_channel == "beta" || cfg_channel == "stable" {
        cfg_channel.as_str()
    } else if VERSION.contains('-') {
        "beta"
    } else {
        "stable"
    };
    let channel = query.channel.as_deref().unwrap_or(default_channel);
    let include_beta = channel == "beta";
    let force = query.force.unwrap_or(false);
    let (current, latest, update_available, notes, asset_ready, error) =
        check_update_info_with_channel_force(&state, include_beta, force).await;
    let mut resp = json!({
        "current": current,
        "latest": latest,
        "update_available": update_available,
        "notes": notes,
        "channel": if include_beta { "beta" } else { "stable" },
        "asset_ready": asset_ready,
    });
    if let Some(err) = error {
        resp["error"] = json!(err);
    }
    api_ok(resp)
}

/// Определяет целевую архитектуру для скачивания бинарников с точным учетом endianness для MIPS (mipsel vs mips).
pub fn current_arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else if cfg!(target_arch = "arm") {
        "arm"
    } else if cfg!(target_arch = "mips") {
        if cfg!(target_endian = "little") {
            "mipsel"
        } else {
            "mips"
        }
    } else if cfg!(target_arch = "x86_64") {
        "x86_64"
    } else if cfg!(target_arch = "x86") {
        "x86"
    } else {
        std::env::consts::ARCH
    }
}

pub fn validate_elf_header(header: &[u8], target_arch: &str) -> Result<(), String> {
    if header.len() < 20 || header[0..4] != [0x7F, b'E', b'L', b'F'] {
        let prefix = String::from_utf8_lossy(&header[..header.len().min(16)]).to_lowercase();
        if prefix.contains("<!doc") || prefix.contains("<html") || prefix.contains("{\"") || prefix.contains("error") {
            return Err("Скачанный артефакт является HTML-страницей или текстом ошибки вместо исполняемого ELF-бинарника".to_string());
        }
        return Err("Файл не является ELF-бинарём".to_string());
    }

    let ei_class = header[4]; // 1 = 32-bit, 2 = 64-bit
    let ei_data = header[5];  // 1 = LSB, 2 = MSB
    let e_machine = if ei_data == 2 {
        u16::from_be_bytes([header[18], header[19]])
    } else {
        u16::from_le_bytes([header[18], header[19]])
    };

    let valid_arch = match target_arch {
        "aarch64" => ei_class == 2 && e_machine == 183,
        "arm" | "armv7" | "armv7-v7a" => ei_class == 1 && e_machine == 40,
        "mipsel" | "mips32le" => ei_class == 1 && ei_data == 1 && e_machine == 8,
        "mips" | "mips32" => ei_class == 1 && ei_data == 2 && e_machine == 8,
        "x86_64" => ei_class == 2 && e_machine == 62,
        "x86" => ei_class == 1 && e_machine == 3,
        _ => true,
    };

    if !valid_arch {
        return Err(format!(
            "Архитектура скачанного ELF-файла (class={ei_class}, data={ei_data}, machine={e_machine:#x}) не соответствует целевой системе ({target_arch})"
        ));
    }
    Ok(())
}

/// Список кандидатов на имя ассета в релизах GitHub для заданной архитектуры и редакции.
pub fn get_asset_candidates_for_edition(arch: &str, is_lite: bool) -> Vec<&'static str> {
    if is_lite {
        return match arch {
            "aarch64" => vec!["xkeen-route-lite-arm64-v8a"],
            "mipsel" | "mips32le" => vec!["xkeen-route-lite-mipsel", "xkeen-route-lite-mips32le"],
            "arm" | "armv7" | "armv7-v7a" => vec!["xkeen-route-lite-armv7-v7a"],
            _ => vec![],
        };
    }
    match arch {
        "aarch64" => vec!["xkeen-route-arm64-v8a"],
        "mipsel" | "mips32le" => vec!["xkeen-route-mipsel", "xkeen-route-mips32le"],
        "mips" | "mips32" => vec!["xkeen-route-mips", "xkeen-route-mips32"],
        "arm" | "armv7" | "armv7-v7a" => vec!["xkeen-route-armv7-v7a", "xkeen-route-armv7"],
        _ => vec![],
    }
}

/// Список кандидатов на имя ассета в релизах GitHub для текущей сборки.
pub fn get_asset_candidates(arch: &str) -> Vec<&'static str> {
    get_asset_candidates_for_edition(arch, crate::system::is_lite_edition())
}

/// Генерирует атомарный скрипт обновления для `flash_safe_mode` (RAM + UBIFS):
/// 1) останавливает запущенный процесс (освобождает orphan inode на UBIFS),
/// 2) удаляет старый бинарник и копирует новый из `/tmp` с `chmod 755` и `sync`,
/// 3) обновляет `create-init` и запускает сервис,
/// 4) ждёт до 25с стабильной работы и при сбое откатывает бэкап из `/tmp`.
pub fn build_flash_safe_update_script(
    bin_path: &str,
    new_bin: &str,
    bak_bin: &str,
    init_script: &str,
) -> String {
    format!(
        r#"#!/bin/sh
set -u
BIN="{bin_path}"
NEW="{new_bin}"
BAK="{bak_bin}"
INIT="{init_script}"

cleanup() {{
  rm -f "$NEW" "$BAK" /tmp/xkeen-route-apply-update.sh 2>/dev/null || true
}}

sleep 1
if [ -x "$INIT" ]; then
  sh "$INIT" stop >/dev/null 2>&1 || true
fi
attempt=0
while pidof xkeen-route >/dev/null 2>&1 && [ "$attempt" -lt 15 ]; do
  attempt=$((attempt + 1))
  sleep 1
done
killall -9 xkeen-route >/dev/null 2>&1 || true
sleep 1
sync

rm -f "$BIN"
if ! cp "$NEW" "$BIN" || ! chmod 755 "$BIN"; then
  rm -f "$BIN"
  cp "$BAK" "$BIN" && chmod 755 "$BIN"
  sync
  [ -x "$INIT" ] && sh "$INIT" start >/dev/null 2>&1 || true
  cleanup
  exit 1
fi
sync

"$BIN" create-init >/dev/null 2>&1 || true
if [ -x "$INIT" ]; then
  sh "$INIT" start >/dev/null 2>&1 || true
else
  nohup "$BIN" -p 1001 >/tmp/xkeen-route/xkeen-route.log 2>&1 &
fi

healthy=0
wait_i=0
while [ "$wait_i" -lt 25 ]; do
  sleep 1
  wait_i=$((wait_i + 1))
  proc_ok=0
  if [ -x "$INIT" ] && sh "$INIT" status >/dev/null 2>&1; then
    proc_ok=1
  elif pidof xkeen-route >/dev/null 2>&1; then
    proc_ok=1
  fi
  http_ok=0
  if wget -q -O /dev/null --timeout=2 http://127.0.0.1:1001/api/health >/dev/null 2>&1; then
    http_ok=1
  elif nc -z 127.0.0.1 1001 >/dev/null 2>&1; then
    http_ok=1
  fi
  if [ "$proc_ok" -eq 1 ] && [ "$http_ok" -eq 1 ]; then
    healthy=$((healthy + 1))
    [ "$healthy" -ge 3 ] && break
  else
    healthy=0
  fi
done

if [ "$healthy" -lt 3 ]; then
  [ -x "$INIT" ] && sh "$INIT" stop >/dev/null 2>&1 || true
  killall -9 xkeen-route >/dev/null 2>&1 || true
  rm -f "$BIN"
  cp "$BAK" "$BIN" && chmod 755 "$BIN"
  sync
  [ -x "$INIT" ] && sh "$INIT" start >/dev/null 2>&1 || true
fi

cleanup
exit 0
"#
    )
}

/// Устанавливает обновление панели `xkeen-route` из уже проверенного локального staging-файла (Fleet OTA).
/// Не обращается к GitHub/jsDelivr; сохраняет `.bak` и `update-guard.json` с `sync_all` ДО `rename` (INV-4).
pub async fn install_from_staged(
    state: &AppState,
    staged_path: &Path,
    version: &str,
) -> Result<(), String> {
    let Ok(_guard) = UPDATE_LOCK.try_lock() else {
        return Err("Обновление уже выполняется".into());
    };
    if !staged_path.is_file() {
        return Err(format!("Staging-файл не найден: {}", staged_path.display()));
    }

    #[cfg(target_os = "linux")]
    {
        use tokio::io::AsyncReadExt;
        let arch = current_arch();
        let mut f = tokio::fs::File::open(staged_path)
            .await
            .map_err(|e| format!("Не удалось открыть staging-файл: {e}"))?;
        let mut hdr = [0u8; 64];
        let n = f
            .read(&mut hdr)
            .await
            .map_err(|e| format!("Ошибка чтения ELF-заголовка: {e}"))?;
        validate_elf_header(&hdr[..n], arch)
            .map_err(|e| format!("Некорректный ELF-заголовок xkeen-route: {e}"))?;
    }

    let cfg = state.cfg_snapshot().await;
    let bin_path_str = if cfg.system.xkeen_route_bin.trim().is_empty() {
        "/opt/sbin/xkeen-route".to_string()
    } else {
        cfg.system.xkeen_route_bin.clone()
    };
    let init_script_str = if cfg.system.xkeen_route_init.trim().is_empty() {
        crate::INIT_SCRIPT.to_string()
    } else {
        cfg.system.xkeen_route_init.clone()
    };
    let target_bin = Path::new(&bin_path_str);
    let flash_safe = crate::system::is_flash_safe_mode();

    if flash_safe {
        let bak_tmp = Path::new("/tmp/xkeen-route.bak");
        if target_bin.exists() {
            let _ = tokio::fs::remove_file(bak_tmp).await;
            tokio::fs::copy(target_bin, bak_tmp)
                .await
                .map_err(|e| format!("Не удалось создать бэкап /tmp/xkeen-route.bak: {e}"))?;
        }
        let apply_script_path = Path::new("/tmp/xkeen-route-apply-update.sh");
        let script_body = build_flash_safe_update_script(
            &bin_path_str,
            &staged_path.to_string_lossy(),
            &bak_tmp.to_string_lossy(),
            &init_script_str,
        );
        tokio::fs::write(apply_script_path, &script_body)
            .await
            .map_err(|e| format!("Не удалось записать скрипт обновления: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = tokio::fs::set_permissions(apply_script_path, std::fs::Permissions::from_mode(0o755)).await;
            let mut child = tokio::process::Command::new("sh")
                .arg("-c")
                .arg("nohup sh /tmp/xkeen-route-apply-update.sh >/tmp/xkeen-route-update.log 2>&1 &")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| format!("Не удалось запустить скрипт flash_safe обновления: {e}"))?;
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
        }
        crate::log_i!("[Fleet OTA] Flash-safe обновление {version} запущено");
        return Ok(());
    }

    let bak_bin = target_bin.with_extension("bak");
    if target_bin.exists() {
        let _ = tokio::fs::remove_file(&bak_bin).await;
        tokio::fs::copy(target_bin, &bak_bin)
            .await
            .map_err(|e| format!("Не удалось создать бэкап {}: {e}", bak_bin.display()))?;
    }

    let staged_dest = target_bin.with_extension("staged");
    let _ = tokio::fs::remove_file(&staged_dest).await;
    tokio::fs::copy(staged_path, &staged_dest)
        .await
        .map_err(|e| format!("Ошибка копирования в {}: {e}", staged_dest.display()))?;
    if let Ok(f) = tokio::fs::OpenOptions::new().write(true).open(&staged_dest).await {
        let _ = f.sync_all().await;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(&staged_dest, std::fs::Permissions::from_mode(0o755)).await;
    }

    let guard_marker = update_guard_marker_path(&state.config_path);
    let guard_state = UpdateGuardState {
        version: version.to_string(),
        bin_path: target_bin.to_string_lossy().to_string(),
        bak_path: bak_bin.to_string_lossy().to_string(),
        init_script: init_script_str.clone(),
        started_at: current_unix_secs(),
        attempts: 0,
    };
    write_update_guard_marker(&guard_marker, &guard_state)
        .map_err(|e| format!("Не удалось записать маркер отката: {e}"))?;

    if let Err(e) = tokio::fs::rename(&staged_dest, target_bin).await {
        if let Err(copy_err) = tokio::fs::copy(&staged_dest, target_bin).await {
            let _ = tokio::fs::remove_file(&staged_dest).await;
            clear_update_guard_marker(&guard_marker);
            return Err(format!("Ошибка установки бинарника: {copy_err} (rename: {e})"));
        }
        let _ = tokio::fs::remove_file(&staged_dest).await;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(target_bin, std::fs::Permissions::from_mode(0o755)).await;
    }

    let _ = tokio::process::Command::new(target_bin).arg("create-init").output().await;
    crate::log_i!("[Fleet OTA] Установлена {version} из staging, запуск перезапуска службы");

    if crate::config::is_valid_init_script_path(&init_script_str) && Path::new(&init_script_str).exists() {
        #[cfg(unix)]
        {
            match tokio::process::Command::new("sh")
                .arg("-c")
                .arg("(sleep 1 && exec sh \"$1\" restart) >/dev/null 2>&1 &")
                .arg("_")
                .arg(&init_script_str)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                Ok(mut child) => {
                    tokio::spawn(async move {
                        let _ = child.wait().await;
                    });
                }
                Err(e) => {
                    clear_update_guard_marker(&guard_marker);
                    if bak_bin.exists() {
                        let b = bak_bin.clone();
                        let t = target_bin.to_path_buf();
                        let _ = tokio::task::spawn_blocking(move || rollback_binary_atomic(&b, &t)).await;
                    }
                    return Err(format!("Не удалось запустить перезапуск службы: {e}"));
                }
            }
        }
    }

    Ok(())
}

#[derive(Debug, Deserialize, Default)]
pub struct InstallReq {
    pub channel: Option<String>,
    pub target_version: Option<String>,
    #[serde(default)]
    pub allow_downgrade: bool,
}

/// Проверяет, что в указанном каталоге (или его родителе) свободно не менее `min_bytes` байт.
async fn check_free_space_mb(path: &Path, min_bytes: u64) -> Result<(), String> {
    let target = if path.exists() {
        path.to_path_buf()
    } else if let Some(p) = path.parent().filter(|p| p.exists()) {
        p.to_path_buf()
    } else {
        return Ok(());
    };
    #[cfg(unix)]
    {
        if let Ok(out) = tokio::process::Command::new("df")
            .arg("-k")
            .arg(&target)
            .output()
            .await
        {
            if out.status.success() {
                let stdout = String::from_utf8_lossy(&out.stdout);
                if let Some(line) = stdout.lines().nth(1) {
                    let cols: Vec<&str> = line.split_whitespace().collect();
                    if let Some(avail_kb) = cols.get(3).and_then(|s| s.parse::<u64>().ok()) {
                        let avail_bytes = avail_kb.saturating_mul(1024);
                        if avail_bytes < min_bytes {
                            return Err(format!(
                                "Недостаточно свободного места в {} (доступно {} МБ, требуется {} МБ)",
                                target.display(),
                                avail_bytes / (1024 * 1024),
                                min_bytes / (1024 * 1024)
                            ));
                        }
                    }
                }
            }
        }
    }
    let _ = (&target, min_bytes);
    Ok(())
}

/// POST /api/update/install — скачать бинарь релиза, проверить, атомарно заменить с бэкапом и перезапустить сервис.
pub async fn install(
    State(state): State<AppState>,
    body: Option<axum::Json<InstallReq>>,
) -> Response {
    let req = body.map(|b| b.0).unwrap_or_default();
    let _update_guard = match UPDATE_LOCK.try_lock() {
        Ok(g) => g,
        Err(_) => return api_err("Операция обновления уже выполняется другим процессом"),
    };

    let (bin_path_str, init_script_str, cfg_channel) = {
        let cfg = state.config.read().await;
        let b = if cfg.system.xkeen_route_bin.is_empty() {
            BIN_PATH.to_string()
        } else {
            cfg.system.xkeen_route_bin.clone()
        };
        let i = if cfg.system.xkeen_route_init.is_empty() {
            INIT_SCRIPT.to_string()
        } else {
            cfg.system.xkeen_route_init.clone()
        };
        (b, i, cfg.system.update_channel.clone())
    };

    // Защита от инъекций и подмены путей (баг 125): проверяем ДО скачивания/записи
    if !crate::config::is_valid_xkeen_bin_path(&bin_path_str) {
        crate::log_e!("[UPDATE] Недопустимый путь к бинарнику '{bin_path_str}', установка отменена");
        return api_err(format!("Недопустимый путь к исполняемому файлу '{bin_path_str}'"));
    }
    if !crate::config::is_valid_init_script_path(&init_script_str) {
        crate::log_e!("[UPDATE] Недопустимый путь к init-скрипту '{init_script_str}', установка отменена");
        return api_err(format!("Недопустимый путь к init-скрипту '{init_script_str}'"));
    }

    let flash_safe = crate::system::is_flash_safe_mode();

    // Удаляем устаревший .bak до проверки места, чтобы он не занимал лишние ~11 МБ на флеше
    let old_bak = Path::new(&bin_path_str).with_extension("bak");
    if old_bak.exists() {
        let _ = tokio::fs::remove_file(&old_bak).await;
    }

    // Проверка свободного места:
    // В flash_safe_mode (NAND ubifs) требуется >= 25 МБ в /tmp (RAM) и >= 5 МБ в /opt/sbin,
    // т.к. старый файл удаляется после остановки процесса до записи нового.
    if flash_safe {
        const MIN_TMP_FLASH_SAFE: u64 = 25 * 1024 * 1024;
        const MIN_BIN_FLASH_SAFE: u64 = 5 * 1024 * 1024;
        if let Err(e) = check_free_space_mb(Path::new("/tmp"), MIN_TMP_FLASH_SAFE).await {
            return api_err(e);
        }
        if let Some(bin_dir) = Path::new(&bin_path_str).parent() {
            if let Err(e) = check_free_space_mb(bin_dir, MIN_BIN_FLASH_SAFE).await {
                return api_err(e);
            }
        }
    } else {
        const MIN_TMP_BYTES: u64 = 15 * 1024 * 1024;
        const MIN_BIN_BYTES: u64 = 25 * 1024 * 1024;
        if let Err(e) = check_free_space_mb(Path::new("/opt/tmp"), MIN_TMP_BYTES).await {
            return api_err(e);
        }
        if let Some(bin_dir) = Path::new(&bin_path_str).parent() {
            if let Err(e) = check_free_space_mb(bin_dir, MIN_BIN_BYTES).await {
                return api_err(e);
            }
        }
    }

    let channel = req
        .channel
        .as_deref()
        .unwrap_or(if cfg_channel == "beta" || cfg_channel == "stable" {
            cfg_channel.as_str()
        } else if VERSION.contains('-') {
            "beta"
        } else {
            "stable"
        })
        .trim()
        .to_lowercase();
    let include_beta = channel == "beta";

    // Синхронизируем выбранный канал в конфиге роутера, если он передан явно
    if req.channel.is_some() && (channel == "stable" || channel == "beta") && cfg_channel != channel {
        let _ = state
            .update_config(|cfg| {
                cfg.system.update_channel = channel.clone();
            })
            .await;
    }

    let proxy_url = {
        let cfg = state.cfg_snapshot().await;
        cfg.mihomo_proxy_url()
    };
    let wan_ips = state.multiwan.live_wan_ips().await;
    let (rel, winning_channel) =
        match fetch_latest_with_channel(&state.http, &proxy_url, &wan_ips, include_beta).await {
            Ok(r) => r,
            Err(e) => return api_err(e),
        };
    let ver = rel.tag_name.clone();
    if !is_valid_semver_tag(&ver) {
        return api_err(format!("Некорректный формат версии релиза: '{ver}'"));
    }
    if let Some(ref target) = req.target_version {
        if ver.trim_start_matches('v') != target.trim_start_matches('v') {
            return api_err(format!(
                "Версия релиза изменилась ({ver} вместо {target}). Обновите страницу и повторите установку."
            ));
        }
    }
    if !req.allow_downgrade && !is_newer(&ver, VERSION) {
        return api_err(format!("Уже установлена актуальная версия {VERSION}"));
    }

    let arch = current_arch();
    let asset_candidates = get_asset_candidates(arch);
    if asset_candidates.is_empty() {
        return api_err(format!("Архитектура {arch} не поддерживается автообновлением"));
    }

    let mut all_candidates = build_transport_candidates(&state.http, &proxy_url, &wan_ips);
    // Победивший в гонке канал ставим первым, остальные живые WAN/direct/proxy — следом
    all_candidates.sort_by_key(|c| if c.label == winning_channel { 0 } else { 1 });
    let download_clients: Vec<(String, reqwest::Client)> = all_candidates
        .into_iter()
        .map(|c| (c.label, c.client))
        .collect();

    let tmp_dir = if flash_safe {
        PathBuf::from("/tmp")
    } else {
        let priv_dir = Path::new("/opt/tmp").join("xkeen-route-staging");
        let _ = ensure_private_dir_sync(&priv_dir);
        priv_dir
    };
    let _ = tokio::fs::create_dir_all(&tmp_dir).await;
    let tmp = if flash_safe {
        tmp_dir.join("xkeen-route.new")
    } else {
        tmp_dir.join(format!("xkeen-route.{}.staging", std::process::id()))
    };

    let limits = DownloadLimits {
        response: Duration::from_secs(20),
        stall: Duration::from_secs(20),
        total: Duration::from_secs(600),
    };

    let mut streamed_res = None;
    let mut chosen_asset = "";
    for asset in &asset_candidates {
        let url = format!("{GITHUB_RELEASE}/{ver}/{asset}");
        crate::log_i!("[UPDATE] Попытка загрузки (winner={winning_channel}): {url}");
        match stream_url_with_fallback(&download_clients, &url, &tmp, limits).await {
            Ok((res, used_label)) => {
                crate::log_i!("[UPDATE] Загрузка {asset} завершена через {used_label} ({} байт)", res.total_bytes);
                streamed_res = Some(res);
                chosen_asset = asset;
                break;
            }
            Err(e) => {
                crate::log_w!("[UPDATE] Ошибка загрузки {asset}: {e}");
            }
        }
    }

    let StreamedFileResult {
        total_bytes,
        header,
        sha256_hex: calculated_sha256,
    } = match streamed_res {
        Some(r) => r,
        None => return api_err(format!("Не удалось загрузить бинарник обновления для архитектуры {arch}")),
    };

    // Верификация контрольной суммы SHA-256 ДО исполнения/замены (SEC-01 / U-01).
    // Источники ожидаемого хеша: 1) checksum-текст в описании релиза, 2) файл
    // <asset>.sha256 из релиза (публикуется workflow). Совпадение — обязательное;
    // при отсутствии обоих источников апдейт идёт с явным предупреждением в лог.
    let mut expected_sha = extract_hash_from_checksum_text(&rel.body, chosen_asset);
    if expected_sha.is_none() {
        let sums_url = format!("{GITHUB_RELEASE}/{ver}/{chosen_asset}.sha256");
        for (_chan_label, http) in &download_clients {
            match http
                .get(&sums_url)
                .header("User-Agent", "xkeen-route")
                .timeout(Duration::from_secs(10))
                .send()
                .await
            {
                Ok(r) if r.status().is_success() => {
                    if let Ok(text) = r.text().await {
                        expected_sha = extract_hash_from_checksum_text(&text, chosen_asset);
                        if expected_sha.is_some() {
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    if let Err(e) = verify_release_checksum(&calculated_sha256, expected_sha.as_deref()) {
        let _ = tokio::fs::remove_file(&tmp).await;
        crate::log_e!("[UPDATE] Ошибка верификации обновления панели: {e}");
        return api_err(format!("Ошибка верификации обновления панели: {e}"));
    }
    crate::log_i!("[UPDATE] SHA-256 бинарника обновления успешно верифицирован: {calculated_sha256}");

    // Проверка целостности: размер (не менее 1 МБ) и ELF-заголовок
    if total_bytes < 1024 * 1024 {
        let _ = tokio::fs::remove_file(&tmp).await;
        return api_err(format!("Файл слишком мал ({total_bytes} байт) — повреждённый артефакт"));
    }
    if let Err(e) = validate_elf_header(&header, arch) {
        let _ = tokio::fs::remove_file(&tmp).await;
        return api_err(format!("{e} — установка отменена"));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).await;
    }

    // Предварительная проверка синтаксиса/запускаемости бинарника до подмены рабочей версии
    #[cfg(unix)]
    {
        let mut test_run = tokio::process::Command::new(&tmp)
            .arg("--version")
            .output()
            .await;
        if test_run.as_ref().map(|o| !o.status.success()).unwrap_or(true) {
            let alt_run = tokio::process::Command::new(&tmp)
                .arg("version")
                .output()
                .await;
            if alt_run.as_ref().map(|o| o.status.success()).unwrap_or(false) {
                test_run = alt_run;
            } else {
                let help_run = tokio::process::Command::new(&tmp)
                    .arg("--help")
                    .output()
                    .await;
                if help_run.as_ref().map(|o| o.status.success()).unwrap_or(false) {
                    test_run = help_run;
                }
            }
        }
        match test_run {
            Ok(out) if out.status.success() => {
                crate::log_i!("[UPDATE] Тестовый запуск staging-бинарника успешен: {}", String::from_utf8_lossy(&out.stdout).trim());
            }
            Ok(out) => {
                let err = String::from_utf8_lossy(&out.stderr);
                let _ = tokio::fs::remove_file(&tmp).await;
                return api_err(format!("Новый бинарник не запустился (--version завершился с ошибкой: {})", err.trim()));
            }
            Err(e) => {
                let _ = tokio::fs::remove_file(&tmp).await;
                return api_err(format!("Новый бинарник не совместим с роутером (ошибка exec: {e})"));
            }
        }
    }

    // Резервное копирование и замена:
    // В flash_safe_mode (NAND ubifs) делаем бэкап в /tmp/xkeen-route.bak и запускаем атомарный скрипт,
    // который останавливает текущий процесс (освобождая orphan inode), удаляет старый бинарник и копирует новый.
    let target_bin = Path::new(&bin_path_str);
    if flash_safe {
        let bak_tmp = Path::new("/tmp/xkeen-route.bak");
        if target_bin.exists() {
            let _ = tokio::fs::remove_file(bak_tmp).await;
            if let Err(e) = tokio::fs::copy(target_bin, bak_tmp).await {
                let _ = tokio::fs::remove_file(&tmp).await;
                return api_err(format!("Не удалось создать резервную копию в /tmp/xkeen-route.bak: {e}"));
            }
        }
        let apply_script_path = Path::new("/tmp/xkeen-route-apply-update.sh");
        let script_body = build_flash_safe_update_script(
            &bin_path_str,
            &tmp.to_string_lossy(),
            &bak_tmp.to_string_lossy(),
            &init_script_str,
        );
        if let Err(e) = tokio::fs::write(apply_script_path, &script_body).await {
            let _ = tokio::fs::remove_file(&tmp).await;
            let _ = tokio::fs::remove_file(bak_tmp).await;
            return api_err(format!("Не удалось записать скрипт обновления: {e}"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = tokio::fs::set_permissions(apply_script_path, std::fs::Permissions::from_mode(0o755)).await;
        }
        crate::log_i!("[UPDATE] Flash-safe обновление {ver} ({chosen_asset}): запуск фонового скрипта замены");
        #[cfg(unix)]
        {
            let spawn_res = tokio::process::Command::new("sh")
                .arg("-c")
                .arg("nohup sh /tmp/xkeen-route-apply-update.sh >/tmp/xkeen-route-update.log 2>&1 &")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
            match spawn_res {
                Ok(mut child) => {
                    tokio::spawn(async move {
                        let _ = child.wait().await;
                    });
                }
                Err(e) => {
                    return api_err(format!("Не удалось запустить скрипт обновления: {e}"));
                }
            }
        }
        return api_ok(json!({ "installed": ver, "restarting": true, "success": true }));
    }

    let bak_bin_buf = target_bin.with_extension("bak");
    let bak_bin = bak_bin_buf.as_path();
    if target_bin.exists() {
        let _ = tokio::fs::remove_file(bak_bin).await;
        if let Err(e) = tokio::fs::copy(target_bin, bak_bin).await {
            let _ = tokio::fs::remove_file(&tmp).await;
            return api_err(format!("Не удалось создать резервную копию xkeen-route.bak: {e}"));
        }
    }

    // Атомарная замена рабочего бинарника (через staging-файл в том же каталоге во избежание cross-device rename)
    let staged_dest_buf = target_bin.with_extension("staged");
    let staged_dest = staged_dest_buf.as_path();
    let _ = tokio::fs::remove_file(staged_dest).await;
    if let Err(e) = tokio::fs::copy(&tmp, staged_dest).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return api_err(format!("Ошибка перемещения бинарника в каталог {}: {e}", target_bin.display()));
    }
    let _ = tokio::fs::remove_file(&tmp).await;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(staged_dest, std::fs::Permissions::from_mode(0o755)).await;
    }

    // AUD-29: Записываем update-guard.json + sync_all() ДО rename, чтобы при мгновенном сбое/потере питания откат был гарантирован
    let guard_marker = update_guard_marker_path(&state.config_path);
    let guard_state = UpdateGuardState {
        version: ver.clone(),
        bin_path: target_bin.to_string_lossy().to_string(),
        bak_path: bak_bin.to_string_lossy().to_string(),
        init_script: init_script_str.clone(),
        started_at: current_unix_secs(),
        attempts: 0,
    };
    if let Err(e) = write_update_guard_marker(&guard_marker, &guard_state) {
        crate::log_w!("[UPDATE] Не удалось записать маркер отката: {e}");
    }

    if let Err(e) = tokio::fs::rename(staged_dest, target_bin).await {
        // Не удаляем target_bin при ошибке rename — пробуем copy
        if let Err(copy_err) = tokio::fs::copy(staged_dest, target_bin).await {
            let _ = tokio::fs::remove_file(staged_dest).await;
            clear_update_guard_marker(&guard_marker);
            return api_err(format!("Ошибка установки бинарника: {copy_err} (rename: {e})"));
        }
        let _ = tokio::fs::remove_file(staged_dest).await;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(target_bin, std::fs::Permissions::from_mode(0o755)).await;
    }

    // Новый бинарник может содержать исправленный шаблон S99xkeen-route. Регенерируем
    // init-скрипт до перезапуска, чтобы UI-обновление исправляло автозапуск без запуска setup.sh.
    match tokio::process::Command::new(target_bin)
        .arg("create-init")
        .output()
        .await
    {
        Ok(out) if out.status.success() => {
            crate::log_i!("[UPDATE] Init-скрипт XKeen Route обновлён");
        }
        Ok(out) => {
            crate::log_w!(
                "[UPDATE] Не удалось обновить init-скрипт (код {}): {}",
                out.status.code().unwrap_or(-1),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Err(e) => {
            crate::log_w!("[UPDATE] Не удалось запустить create-init: {e}");
        }
    }

    crate::log_i!("[UPDATE] Установлена {ver} ({chosen_asset}), запуск перезапуска сервиса");

    if crate::config::is_valid_init_script_path(&init_script_str) && Path::new(&init_script_str).exists() {
        #[cfg(unix)]
        {
            let spawn_res = tokio::process::Command::new("sh")
                .arg("-c")
                .arg("(sleep 1 && exec sh \"$1\" restart) >/dev/null 2>&1 &")
                .arg("_")
                .arg(&init_script_str)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();

            match spawn_res {
                Ok(mut child) => {
                    tokio::spawn(async move {
                        let _ = child.wait().await;
                    });
                }
                Err(e) => {
                    // Если не удалось даже запустить команду перезапуска, пробуем восстановить из .bak
                    clear_update_guard_marker(&guard_marker);
                    if bak_bin.exists() {
                        let bak_c = bak_bin.to_path_buf();
                        let bin_c = target_bin.to_path_buf();
                        let _ = tokio::task::spawn_blocking(move || rollback_binary_atomic(&bak_c, &bin_c)).await;
                    }
                    return api_err(format!("Не удалось запустить перезапуск службы: {e}"));
                }
            }
        }
        #[cfg(not(unix))]
        {
            if let Ok(mut child) = tokio::process::Command::new(&init_script_str)
                .arg("restart")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                tokio::spawn(async move {
                    let _ = child.wait().await;
                });
            }
        }
        api_ok(json!({ "installed": ver, "restarting": true, "success": true }))
    } else {
        api_err(format!("{ver} установлена, но {init_script_str} не найден — перезапустите вручную"))
    }
}

// ==================== УПРАВЛЕНИЕ И ОБНОВЛЕНИЕ ЯДРА MIHOMO ====================

const MIHOMO_REPO_RELEASES: &str = "https://api.github.com/repos/MetaCubeX/mihomo/releases?per_page=8";
const MIHOMO_LATEST_REDIRECT: &str = "https://github.com/MetaCubeX/mihomo/releases/latest";
const MIHOMO_RELEASES_TTL_SECS: u64 = 900;
const MIHOMO_RELEASES_NEG_TTL_SECS: u64 = 180;

#[derive(Deserialize, serde::Serialize, Clone, Debug)]
pub struct MihomoReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Deserialize, serde::Serialize, Clone, Debug)]
pub struct MihomoRelease {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub assets: Vec<MihomoReleaseAsset>,
}

static MIHOMO_RELEASES_CACHE: tokio::sync::Mutex<Option<(std::time::Instant, Vec<MihomoRelease>)>> =
    tokio::sync::Mutex::const_new(None);
static MIHOMO_RELEASES_ERR: tokio::sync::Mutex<Option<(std::time::Instant, String)>> =
    tokio::sync::Mutex::const_new(None);
static MIHOMO_RELEASES_FETCH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

static MIHOMO_LIGHT_CACHE: tokio::sync::Mutex<Option<(std::time::Instant, String)>> =
    tokio::sync::Mutex::const_new(None);
static MIHOMO_LIGHT_ERR: tokio::sync::Mutex<Option<(std::time::Instant, String)>> =
    tokio::sync::Mutex::const_new(None);
static MIHOMO_LIGHT_FETCH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

static MIHOMO_ARCH_CACHE: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
#[cfg(unix)]
static MIHOMO_VER_CLI_CACHE: tokio::sync::Mutex<Option<(std::time::Instant, String, String)>> =
    tokio::sync::Mutex::const_new(None);

pub async fn detect_mihomo_arch() -> &'static str {
    if let Some(&cached) = MIHOMO_ARCH_CACHE.get() {
        return cached;
    }
    #[cfg(unix)]
    {
        if let Ok(out) = tokio::process::Command::new("uname").arg("-m").output().await {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_lowercase();
            let detected = if s.contains("aarch64") || s.contains("arm64") {
                Some("arm64")
            } else if s.contains("mips") {
                if s.contains("el") || s.contains("le") || cfg!(target_endian = "little") {
                    Some("mipsle-softfloat")
                } else {
                    Some("mips-softfloat")
                }
            } else if s.contains("x86_64") || s.contains("amd64") {
                Some("amd64")
            } else if s.contains("armv7") || s.contains("armv6") || s.contains("arm") {
                Some("armv7")
            } else {
                None
            };
            if let Some(a) = detected {
                let _ = MIHOMO_ARCH_CACHE.set(a);
                return a;
            }
        }
    }

    let fallback = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else if cfg!(target_arch = "mips") {
        if cfg!(target_endian = "little") {
            "mipsle-softfloat"
        } else {
            "mips-softfloat"
        }
    } else if cfg!(target_arch = "arm") {
        "armv7"
    } else if cfg!(target_arch = "x86_64") {
        "amd64"
    } else {
        "arm64"
    };
    let _ = MIHOMO_ARCH_CACHE.set(fallback);
    fallback
}

pub fn find_mihomo_asset_with_variant<'a>(
    assets: &'a [MihomoReleaseAsset],
    arch: &str,
    without_gvisor: bool,
) -> Option<&'a MihomoReleaseAsset> {
    let candidates: Vec<&MihomoReleaseAsset> = assets
        .iter()
        .filter(|a| a.name.ends_with(".gz") && a.name.contains("linux"))
        .collect();

    let arch_matches: Vec<&MihomoReleaseAsset> = match arch {
        "arm64" => candidates
            .into_iter()
            .filter(|a| a.name.contains("arm64") && !a.name.contains("armv"))
            .collect(),
        "mipsle" | "mipsle-softfloat" => {
            let soft: Vec<&MihomoReleaseAsset> = candidates
                .iter()
                .copied()
                .filter(|a| {
                    let n = a.name.to_ascii_lowercase();
                    n.contains("mipsle-softfloat") && !n.contains("hardfloat") && !n.contains("mips64")
                })
                .collect();
            if !soft.is_empty() {
                soft
            } else {
                candidates
                    .into_iter()
                    .filter(|a| {
                        let n = a.name.to_ascii_lowercase();
                        n.contains("mipsle") && !n.contains("hardfloat") && !n.contains("mips64")
                    })
                    .collect()
            }
        }
        "mipsle-hardfloat" => candidates
            .into_iter()
            .filter(|a| a.name.contains("mipsle-hardfloat") || a.name.contains("mipsle"))
            .collect(),
        "mips" | "mips-softfloat" => {
            let soft: Vec<&MihomoReleaseAsset> = candidates
                .iter()
                .copied()
                .filter(|a| {
                    let n = a.name.to_ascii_lowercase();
                    n.contains("mips-softfloat")
                        && !n.contains("hardfloat")
                        && !n.contains("mipsle")
                        && !n.contains("mips64")
                })
                .collect();
            if !soft.is_empty() {
                soft
            } else {
                candidates
                    .into_iter()
                    .filter(|a| {
                        let n = a.name.to_ascii_lowercase();
                        n.contains("linux-mips-")
                            && !n.contains("hardfloat")
                            && !n.contains("mips64")
                            && !n.contains("mipsle")
                    })
                    .collect()
            }
        }
        "mips-hardfloat" => candidates
            .into_iter()
            .filter(|a| {
                a.name.contains("mips-hardfloat")
                    || (a.name.contains("linux-mips-")
                        && !a.name.contains("mips64")
                        && !a.name.contains("mipsle"))
            })
            .collect(),
        "amd64" => candidates
            .into_iter()
            .filter(|a| {
                a.name.contains("amd64-compatible")
                    || a.name.contains("amd64-v1")
                    || a.name.contains("amd64")
            })
            .collect(),
        "armv7" => candidates
            .into_iter()
            .filter(|a| a.name.contains("armv7"))
            .collect(),
        _ => candidates,
    };

    if without_gvisor {
        if let Some(lite) = arch_matches.iter().find(|a| {
            let l = a.name.to_ascii_lowercase();
            l.contains("nogvisor") || l.contains("no-gvisor") || l.contains("without_gvisor") || l.contains("lite")
        }) {
            return Some(*lite);
        }
        // Если явного nogvisor-ассета нет, предпочитаем сборку без явного суффикса gvisor
        if let Some(no_gv) = arch_matches
            .iter()
            .find(|a| !a.name.to_ascii_lowercase().contains("gvisor"))
        {
            return Some(*no_gv);
        }
    }

    arch_matches.into_iter().next()
}

pub fn find_mihomo_asset<'a>(assets: &'a [MihomoReleaseAsset], arch: &str) -> Option<&'a MihomoReleaseAsset> {
    find_mihomo_asset_with_variant(assets, arch, false)
}

pub fn is_mihomo_tun_enabled_in_yaml(yaml: &str) -> bool {
    let mut in_tun = false;
    for line in yaml.lines() {
        let t = line.trim();
        if !line.starts_with(' ') && !line.starts_with('\t') && !t.is_empty() && !t.starts_with('#') {
            in_tun = t == "tun:";
            continue;
        }
        if in_tun && t == "enable: true" {
            return true;
        }
    }
    false
}

async fn fetch_mihomo_releases(
    direct: &reqwest::Client,
    proxy_url: &str,
    wan_ips: &[String],
) -> Result<Vec<MihomoRelease>, String> {
    let candidates = build_transport_candidates(direct, proxy_url, wan_ips);
    race_candidates(candidates, |http| async move {
        let res = http
            .get(MIHOMO_REPO_RELEASES)
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "xkeen-route")
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| format!("сетевая ошибка: {e}"))?;
        if !res.status().is_success() {
            return Err(format!("HTTP статус {}", res.status()));
        }
        let list = res
            .json::<Vec<MihomoRelease>>()
            .await
            .map_err(|e| format!("JSON ошибка: {e}"))?;
        if list.is_empty() {
            return Err("Пустой список релизов Mihomo".into());
        }
        Ok(list)
    })
    .await
    .map(|(list, _)| list)
    .map_err(|_| "Не удалось получить список релизов Mihomo с GitHub".into())
}

/// Точечный запрос релиза GitHub по тегу (`/repos/{repo}/releases/tags/{tag}`) с поддержкой локального прокси.
pub(crate) async fn fetch_github_release_by_tag(
    direct: &reqwest::Client,
    proxy_url: &str,
    repo: &str,
    tag: &str,
) -> Result<MihomoRelease, String> {
    let url = format!("https://api.github.com/repos/{repo}/releases/tags/{tag}");
    let candidates = build_transport_candidates(direct, proxy_url, &[]);
    race_candidates(candidates, move |http| {
        let u = url.clone();
        async move {
            let res = http
                .get(&u)
                .header("Accept", "application/vnd.github+json")
                .header("User-Agent", "xkeen-route")
                .timeout(Duration::from_secs(12))
                .send()
                .await
                .map_err(|e| format!("сетевая ошибка: {e}"))?;
            if !res.status().is_success() {
                return Err(format!("HTTP статус {}", res.status()));
            }
            res.json::<MihomoRelease>()
                .await
                .map_err(|e| format!("JSON ошибка: {e}"))
        }
    })
    .await
    .map(|(rel, _)| rel)
    .map_err(|e| format!("Не удалось получить релиз {repo}@{tag}: {e}"))
}

/// Скачивание текстового файла (манифеста контрольных сумм) через safe_http с fallback через локальный прокси.
pub(crate) async fn fetch_text_with_proxy_fallback(
    url: &str,
    proxy_url: Option<&str>,
    max_bytes: usize,
    timeout_secs: u64,
) -> Result<String, String> {
    let headers = [("User-Agent", "xkeen-route")];
    let mut last_err = String::new();

    if let Some(proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        match crate::safe_http::fetch_bytes_bounded_with_proxy(
            url,
            max_bytes,
            timeout_secs,
            false,
            &headers,
            Some(proxy),
        )
        .await
        {
            Ok(bytes) => {
                return String::from_utf8(bytes)
                    .map_err(|e| format!("Ответ не является валидным UTF-8: {e}"));
            }
            Err(e) => {
                last_err = format!("proxy: {e}");
            }
        }
    }

    match crate::safe_http::fetch_bytes_bounded_with_proxy(
        url,
        max_bytes,
        timeout_secs,
        false,
        &headers,
        None,
    )
    .await
    {
        Ok(bytes) => String::from_utf8(bytes)
            .map_err(|e| format!("Ответ не является валидным UTF-8: {e}")),
        Err(e) => {
            if last_err.is_empty() {
                Err(format!("direct: {e}"))
            } else {
                Err(format!("{last_err}; direct: {e}"))
            }
        }
    }
}

/// Единый fail-closed резолвер SHA-256 для ассета GitHub Release (для Mihomo и Zapret 2):
/// Приоритет: (1) `asset.digest` -> (2) checksum-ассеты в `release.assets` (до 4 шт.) ->
/// (3) `release.body` -> (4) `extra_checksum_urls` (до 4 шт.).
pub(crate) async fn resolve_release_asset_sha256(
    rel: Option<&MihomoRelease>,
    asset: Option<&MihomoReleaseAsset>,
    target_filename: &str,
    proxy_url: Option<&str>,
    extra_checksum_urls: &[String],
) -> Result<(String, String), String> {
    let mut checked_sources: Vec<String> = Vec::new();

    // 1. Приоритет 1: asset.digest из GitHub Releases API
    if let Some(a) = asset {
        if let Some(hash) = extract_sha256_from_digest(a.digest.as_deref()) {
            return Ok((hash, format!("asset.digest ({})", a.name)));
        }
        checked_sources.push(format!("asset.digest({})", a.name));
    }

    // 2. Приоритет 2: checksum-ассеты из release.assets (лимит <= 4)
    let mut fetched_urls: Vec<String> = Vec::new();
    if let Some(r) = rel {
        for cs_asset in select_checksum_assets(&r.assets, target_filename) {
            fetched_urls.push(cs_asset.browser_download_url.clone());
            match fetch_text_with_proxy_fallback(
                &cs_asset.browser_download_url,
                proxy_url,
                512 * 1024,
                15,
            )
            .await
            {
                Ok(text) => {
                    if let Some(hash) = extract_hash_from_checksum_text(&text, target_filename) {
                        return Ok((hash, format!("checksum-ассет {}", cs_asset.name)));
                    }
                    checked_sources.push(format!("asset:{} (хеш для '{target_filename}' не найден)", cs_asset.name));
                }
                Err(e) => {
                    checked_sources.push(format!("asset:{} ({e})", cs_asset.name));
                }
            }
        }

        // 3. Приоритет 3: описание релиза release.body
        if let Some(hash) = extract_hash_from_checksum_text(&r.body, target_filename) {
            return Ok((hash, format!("release.body ({})", r.tag_name)));
        }
        checked_sources.push(format!("release.body({})", r.tag_name));
    } else {
        checked_sources.push("release-metadata(не получены)".to_string());
    }

    // 4. Приоритет 4: дополнительные прямые URL контрольных сумм (до 4 шт., без дублей)
    for url in extra_checksum_urls.iter().take(4) {
        if fetched_urls.iter().any(|u| u == url) {
            continue;
        }
        fetched_urls.push(url.clone());
        match fetch_text_with_proxy_fallback(url, proxy_url, 512 * 1024, 15).await {
            Ok(text) => {
                if let Some(hash) = extract_hash_from_checksum_text(&text, target_filename) {
                    return Ok((hash, format!("manifest URL {url}")));
                }
                checked_sources.push(format!("url:{url} (хеш для '{target_filename}' не найден)"));
            }
            Err(e) => {
                checked_sources.push(format!("url:{url} ({e})"));
            }
        }
    }

    Err(format!(
        "проверены источники: {}",
        if checked_sources.is_empty() {
            "нет источников".to_string()
        } else {
            checked_sources.join("; ")
        }
    ))
}

async fn fetch_mihomo_releases_cached(
    direct: &reqwest::Client,
    proxy_url: &str,
    wan_ips: &[String],
) -> Result<Vec<MihomoRelease>, String> {
    let ttl = Duration::from_secs(MIHOMO_RELEASES_TTL_SECS);
    let neg_ttl = Duration::from_secs(MIHOMO_RELEASES_NEG_TTL_SECS);

    {
        let guard = MIHOMO_RELEASES_CACHE.lock().await;
        if let Some((time, ref list)) = *guard {
            if time.elapsed() < ttl {
                return Ok(list.clone());
            }
        }
    }
    {
        let eguard = MIHOMO_RELEASES_ERR.lock().await;
        if let Some((time, ref err_msg)) = *eguard {
            if time.elapsed() < neg_ttl {
                let guard = MIHOMO_RELEASES_CACHE.lock().await;
                if let Some((_, ref list)) = *guard {
                    return Ok(list.clone());
                }
                return Err(err_msg.clone());
            }
        }
    }

    let _sf = MIHOMO_RELEASES_FETCH_LOCK.lock().await;
    {
        let guard = MIHOMO_RELEASES_CACHE.lock().await;
        if let Some((time, ref list)) = *guard {
            if time.elapsed() < ttl {
                return Ok(list.clone());
            }
        }
    }

    match fetch_mihomo_releases(direct, proxy_url, wan_ips).await {
        Ok(fresh) => {
            *MIHOMO_RELEASES_ERR.lock().await = None;
            let mut guard = MIHOMO_RELEASES_CACHE.lock().await;
            *guard = Some((std::time::Instant::now(), fresh.clone()));
            Ok(fresh)
        }
        Err(e) => {
            *MIHOMO_RELEASES_ERR.lock().await = Some((std::time::Instant::now(), e.clone()));
            let guard = MIHOMO_RELEASES_CACHE.lock().await;
            if let Some((_, ref stale)) = *guard {
                Ok(stale.clone())
            } else {
                Err(e)
            }
        }
    }
}

async fn fetch_mihomo_latest_light_cached(
    direct: &reqwest::Client,
    proxy_url: &str,
    wan_ips: &[String],
) -> Result<String, String> {
    let ttl = Duration::from_secs(MIHOMO_RELEASES_TTL_SECS);
    let neg_ttl = Duration::from_secs(MIHOMO_RELEASES_NEG_TTL_SECS);

    {
        let full_guard = MIHOMO_RELEASES_CACHE.lock().await;
        if let Some((time, ref list)) = *full_guard {
            if time.elapsed() < ttl {
                if let Some(tag) = list.iter().find(|r| !r.prerelease && r.tag_name.starts_with('v')).map(|r| r.tag_name.clone()) {
                    return Ok(tag);
                }
            }
        }
    }
    {
        let guard = MIHOMO_LIGHT_CACHE.lock().await;
        if let Some((time, ref tag)) = *guard {
            if time.elapsed() < ttl {
                return Ok(tag.clone());
            }
        }
    }
    {
        let eguard = MIHOMO_LIGHT_ERR.lock().await;
        if let Some((time, ref err)) = *eguard {
            if time.elapsed() < neg_ttl {
                let guard = MIHOMO_LIGHT_CACHE.lock().await;
                if let Some((_, ref stale)) = *guard {
                    return Ok(stale.clone());
                }
                return Err(err.clone());
            }
        }
    }

    let _sf = MIHOMO_LIGHT_FETCH_LOCK.lock().await;
    {
        let guard = MIHOMO_LIGHT_CACHE.lock().await;
        if let Some((time, ref tag)) = *guard {
            if time.elapsed() < ttl {
                return Ok(tag.clone());
            }
        }
    }

    let candidates = build_transport_candidates(direct, proxy_url, wan_ips);
    if let Ok((tag, _)) = race_candidates(candidates, |http| async move {
        let res = http
            .get(MIHOMO_LATEST_REDIRECT)
            .header("User-Agent", "xkeen-route")
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .map_err(|e| format!("сетевая ошибка: {e}"))?;
        let final_url = res.url().to_string();
        if let Some(tag) = final_url.split("/releases/tag/").nth(1) {
            let tag = tag.trim_matches('/').to_string();
            if !tag.is_empty() {
                return Ok(tag);
            }
        }
        Err("Тег релиза не найден".into())
    })
    .await
    {
        *MIHOMO_LIGHT_ERR.lock().await = None;
        *MIHOMO_LIGHT_CACHE.lock().await = Some((std::time::Instant::now(), tag.clone()));
        return Ok(tag);
    }

    let err_msg = "Не удалось получить последнюю версию Mihomo".to_string();
    *MIHOMO_LIGHT_ERR.lock().await = Some((std::time::Instant::now(), err_msg.clone()));
    if let Some((_, ref stale)) = *MIHOMO_LIGHT_CACHE.lock().await {
        return Ok(stale.clone());
    }
    Err(err_msg)
}

#[derive(Deserialize, Default)]
pub struct MihomoReleasesQuery {
    pub light: Option<String>,
}

impl MihomoReleasesQuery {
    pub fn is_light(&self) -> bool {
        matches!(
            self.light.as_deref().map(str::trim),
            Some("1" | "true" | "TRUE" | "True" | "yes")
        )
    }
}

/// GET /api/mihomo/releases — список релизов ядра Mihomo (или лёгкий ?light=1 для бейджа в шапке)
pub async fn mihomo_releases(
    State(state): State<AppState>,
    axum::extract::Query(query): axum::extract::Query<MihomoReleasesQuery>,
) -> Response {
    let cfg = state.cfg_snapshot().await;
    let proxy_url = cfg.mihomo_proxy_url();
    let wan_ips = state.multiwan.live_wan_ips().await;
    // L-01: ревалидируем пути xkeen_init и mihomo_bin ДО замены бинарника на диске
    if !crate::config::is_valid_init_script_path(&cfg.system.xkeen_init) {
        return api_err(format!("Недопустимый путь к init-скрипту xkeen_init: '{}'", cfg.system.xkeen_init));
    }
    let target_bin_str = if cfg.system.mihomo_bin.is_empty() { "/opt/sbin/mihomo" } else { &cfg.system.mihomo_bin };
    if !target_bin_str.starts_with("/opt/") || target_bin_str.contains("..") {
        return api_err(format!("Недопустимый путь к бинарнику mihomo_bin: '{target_bin_str}'"));
    }

    let arch = detect_mihomo_arch().await;

    // Определяем текущую установленную версию Mihomo (не спавним бинарник, если есть свежий кэш)
    let initial_ver = crate::mihomo::get_version(&state.http, &cfg).await.unwrap_or_default();

    #[cfg(unix)]
    let (current_ver, full_ver) = {
        let mut cur_v = initial_ver.clone();
        let mut full_v = initial_ver.clone();
        if !query.is_light() || initial_ver.is_empty() {
            let cached_cli = {
                let g = MIHOMO_VER_CLI_CACHE.lock().await;
                g.as_ref().and_then(|(t, cv, fv)| {
                    if t.elapsed() < Duration::from_secs(60) {
                        Some((cv.clone(), fv.clone()))
                    } else {
                        None
                    }
                })
            };
            if let Some((cv, fv)) = cached_cli {
                if !cv.is_empty() {
                    cur_v = cv;
                    full_v = fv;
                }
            } else {
                let bin_path = if cfg.system.mihomo_bin.is_empty() { "/opt/sbin/mihomo" } else { &cfg.system.mihomo_bin };
                if let Ok(out) = tokio::process::Command::new(bin_path).arg("-v").output().await {
                    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if !s.is_empty() {
                        full_v = s.clone();
                        for part in s.split_whitespace() {
                            if part.starts_with('v') && part.chars().nth(1).map(|c| c.is_ascii_digit()).unwrap_or(false) {
                                cur_v = part.to_string();
                                break;
                            }
                        }
                        *MIHOMO_VER_CLI_CACHE.lock().await =
                            Some((std::time::Instant::now(), cur_v.clone(), full_v.clone()));
                    }
                }
            }
        }
        (cur_v, full_v)
    };
    #[cfg(not(unix))]
    let (current_ver, full_ver) = (initial_ver.clone(), initial_ver);

    if query.is_light() {
        let latest_version = fetch_mihomo_latest_light_cached(&state.http, &proxy_url, &wan_ips)
            .await
            .unwrap_or_default();
        return api_ok(json!({
            "current_version": current_ver,
            "current_full": full_ver,
            "latest_version": latest_version,
            "arch": arch,
            "releases": [],
        }));
    }

    let raw_releases = match fetch_mihomo_releases_cached(&state.http, &proxy_url, &wan_ips).await {
        Ok(r) => r,
        Err(e) => return api_err(e),
    };

    let clean_current = current_ver.trim_start_matches('v');
    let tun_enabled = tokio::fs::read_to_string(&cfg.mihomo.config_path)
        .await
        .map(|y| is_mihomo_tun_enabled_in_yaml(&y))
        .unwrap_or(false);
    let mut items = Vec::new();
    let mut latest_stable = String::new();

    for r in &raw_releases {
        let clean_tag = r.tag_name.trim_start_matches('v');
        let is_cur = !clean_current.is_empty() && (clean_tag == clean_current || r.tag_name == current_ver);
        let asset = find_mihomo_asset(&r.assets, arch);
        let lite_asset = find_mihomo_asset_with_variant(&r.assets, arch, true);

        if latest_stable.is_empty() && !r.prerelease && r.tag_name.starts_with('v') {
            latest_stable = r.tag_name.clone();
        }

        items.push(json!({
            "tag_name": r.tag_name,
            "name": r.name.as_deref().unwrap_or(&r.tag_name),
            "published_at": r.published_at,
            "prerelease": r.prerelease,
            "body": notes_lines(&r.body, 6),
            "is_current": is_cur,
            "download_url": asset.map(|a| a.browser_download_url.clone()),
            "file_size": asset.map(|a| a.size).unwrap_or(0),
            "lite_download_url": lite_asset.map(|a| a.browser_download_url.clone()),
            "lite_file_size": lite_asset.map(|a| a.size).unwrap_or(0),
        }));
    }

    api_ok(json!({
        "current_version": current_ver,
        "current_full": full_ver,
        "latest_version": latest_stable,
        "arch": arch,
        "tun_enabled": tun_enabled,
        "releases": items,
    }))
}

#[derive(Deserialize)]
pub struct MihomoInstallReq {
    pub tag: String,
    pub custom_url: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub without_gvisor: bool,
}

/// Строгая валидация URL загрузки ядра Mihomo (запрещает path traversal, query, fragment, userinfo и сторонние хосты).
pub fn validate_mihomo_download_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| "Некорректный URL загрузки ядра".to_string())?;
    if parsed.scheme() != "https" {
        return Err("URL загрузки ядра должен использовать HTTPS".into());
    }
    if parsed.host_str() != Some("github.com") || parsed.port().is_some() {
        return Err("Разрешены только официальные релизы github.com".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("URL загрузки ядра не должен содержать учётные данные".into());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("URL загрузки ядра не должен содержать query-параметры или фрагменты".into());
    }
    let path = parsed.path();
    let rest = path
        .strip_prefix("/MetaCubeX/mihomo/releases/download/")
        .ok_or_else(|| "Разрешены только релизы MetaCubeX/mihomo".to_string())?;
    let segments: Vec<&str> = rest.split('/').collect();
    if segments.len() < 2 || segments.iter().any(|s| s.is_empty()) {
        return Err("Некорректный путь релиза Mihomo".into());
    }
    for seg in &segments {
        let lower = seg.to_ascii_lowercase();
        if *seg == "." || *seg == ".." || seg.contains("..") || seg.contains('\\') || lower.contains("%2e") || lower.contains("%2f") || lower.contains("%5c") {
            return Err("Недопустимый сегмент пути в URL загрузки ядра".into());
        }
    }
    Ok(parsed.to_string())
}

/// POST /api/mihomo/install — загрузка и установка выбранной версии ядра Mihomo
pub async fn mihomo_install(
    State(state): State<AppState>,
    axum::extract::Json(req): axum::extract::Json<MihomoInstallReq>,
) -> Response {
    let _update_guard = match UPDATE_LOCK.try_lock() {
        Ok(g) => g,
        Err(_) => return api_err("Операция обновления уже выполняется"),
    };

    let tag = req.tag.trim();
    if tag.is_empty() {
        return api_err("Не указана версия ядра Mihomo для установки");
    }
    if !is_valid_semver_tag(tag) {
        return api_err(format!("Некорректный формат версии ядра Mihomo: '{tag}'"));
    }

    let validated_custom_url = if let Some(ref cu) = req.custom_url {
        match validate_mihomo_download_url(cu) {
            Ok(u) => Some(u),
            Err(e) => return api_err(format!("Недопустимый URL загрузки ядра: {e}")),
        }
    } else {
        None
    };

    let cfg = state.config.read().await.clone();
    let proxy_url = cfg.mihomo_proxy_url();
    // L-01: ревалидируем пути xkeen_init и mihomo_bin ДО замены бинарника на диске
    if !crate::config::is_valid_init_script_path(&cfg.system.xkeen_init) {
        return api_err(format!("Недопустимый путь к init-скрипту xkeen_init: '{}'", cfg.system.xkeen_init));
    }
    let target_bin_str = if cfg.system.mihomo_bin.is_empty() { "/opt/sbin/mihomo" } else { &cfg.system.mihomo_bin };
    if !target_bin_str.starts_with("/opt/") || target_bin_str.contains("..") {
        return api_err(format!("Недопустимый путь к бинарнику mihomo_bin: '{target_bin_str}'"));
    }

    let arch = detect_mihomo_arch().await;

    // Безопасность (AUDIT-001): не принимаем клиентский req.sha256 — берём хэш только из официального релиза
    if req.sha256.as_deref().is_some_and(|s| !s.trim().is_empty()) {
        crate::log_w!("[Mihomo Update] Клиентский req.sha256 проигнорирован политикой безопасности (AUDIT-001)");
    }
    let rels = fetch_mihomo_releases_cached(&state.http, &proxy_url, &[])
        .await
        .unwrap_or_default();
    let mut matched_rel: Option<MihomoRelease> = rels
        .iter()
        .find(|r| {
            r.tag_name.eq_ignore_ascii_case(tag)
                || r.tag_name.trim_start_matches('v') == tag.trim_start_matches('v')
        })
        .cloned();

    // Если нужный тег не попал в кэш первых 8 релизов (или кэш не загрузился) — точечно запрашиваем релиз по тегу
    if matched_rel.is_none() {
        let mut tag_candidates = vec![tag.to_string()];
        if !tag.starts_with('v') && !tag.eq_ignore_ascii_case("Prerelease-Alpha") {
            tag_candidates.push(format!("v{tag}"));
        } else if let Some(stripped) = tag.strip_prefix('v') {
            if !stripped.is_empty() {
                tag_candidates.push(stripped.to_string());
            }
        }
        for candidate_tag in tag_candidates.into_iter().take(2) {
            if let Ok(rel) = fetch_github_release_by_tag(&state.http, &proxy_url, "MetaCubeX/mihomo", &candidate_tag).await {
                matched_rel = Some(rel);
                break;
            }
        }
    }

    let (download_url, matched_asset, target_asset_name): (String, Option<MihomoReleaseAsset>, String) =
        if let Some(validated) = validated_custom_url {
            let asset_name = validated.rsplit('/').next().unwrap_or("").to_string();
            let found_asset = matched_rel.as_ref().and_then(|r| {
                r.assets
                    .iter()
                    .find(|a| a.name == asset_name || a.browser_download_url == validated)
                    .cloned()
            });
            (validated, found_asset, asset_name)
        } else {
            let matched = matched_rel
                .as_ref()
                .and_then(|r| find_mihomo_asset_with_variant(&r.assets, arch, req.without_gvisor))
                .cloned();
            if let Some(asset) = matched {
                let url = asset.browser_download_url.clone();
                let name = asset.name.clone();
                (url, Some(asset), name)
            } else {
                let clean_tag = if tag.starts_with('v') || tag == "Prerelease-Alpha" {
                    tag.to_string()
                } else {
                    format!("v{tag}")
                };
                let url = format!(
                    "https://github.com/MetaCubeX/mihomo/releases/download/{clean_tag}/mihomo-linux-{arch}-{clean_tag}.gz"
                );
                let name = format!("mihomo-linux-{arch}-{clean_tag}.gz");
                (url, None, name)
            }
        };

    // Fail-fast + fail-closed: разрешаем ожидаемый SHA-256 ДО скачивания многомегабайтного архива
    let expected_sha256 = match resolve_release_asset_sha256(
        matched_rel.as_ref(),
        matched_asset.as_ref(),
        &target_asset_name,
        Some(&proxy_url),
        &[],
    )
    .await
    {
        Ok((hash, source)) => {
            crate::log_i!(
                "[Mihomo Update] Ожидаемый SHA-256 для '{}' получен из {}: {hash}",
                target_asset_name,
                source
            );
            Some(hash)
        }
        Err(details) => {
            crate::log_e!(
                "[Mihomo Update] Ожидаемый SHA-256 для '{}' не найден до скачивания ({details})",
                target_asset_name
            );
            return api_err(
                "Ошибка верификации SHA-256 ядра Mihomo: Контрольная сумма SHA-256 не опубликована в релизе — установка отменена в целях безопасности",
            );
        }
    };

    crate::log_i!("[Mihomo Update] Начало загрузки ядра {} ({arch}) из {download_url}", tag);

    let tmp_dir = Path::new("/opt/tmp");
    let _ = tokio::fs::create_dir_all(tmp_dir).await;
    let gz_path = tmp_dir.join("mihomo_update.gz");
    let bin_path = tmp_dir.join("mihomo_update.bin");
    let _ = tokio::fs::remove_file(&gz_path).await;
    let _ = tokio::fs::remove_file(&bin_path).await;

    let proxied = proxied_client(&proxy_url);
    let mut clients: Vec<(&str, &reqwest::Client)> = Vec::new();
    if let Some(ref p) = proxied {
        clients.push(("proxy", p));
    }
    clients.push(("direct", &state.http));

    let urls = vec![
        download_url.clone(),
    ];

    use tokio::io::AsyncWriteExt;
    let mut downloaded_ok = false;
    let mut last_err = String::from("Не удалось подключиться к серверам загрузки");

    'dl_loop: for url in &urls {
        for (mode_name, http) in &clients {
            let _ = tokio::fs::remove_file(&gz_path).await;
            crate::log_i!("[Mihomo Update] Попытка загрузки ({mode_name}): {url}");

            let send_fut = http
                .get(url)
                .header("User-Agent", "xkeen-route")
                .timeout(Duration::from_secs(600))
                .send();

            let mut res = match tokio::time::timeout(Duration::from_secs(12), send_fut).await {
                Ok(Ok(r)) if r.status().is_success() => r,
                Ok(Ok(r)) => {
                    last_err = format!("HTTP {} ({mode_name})", r.status());
                    continue;
                }
                Ok(Err(e)) => {
                    last_err = format!("Ошибка сети ({mode_name}): {e}");
                    continue;
                }
                Err(_) => {
                    last_err = format!("Таймаут соединения ({mode_name})");
                    continue;
                }
            };

            let mut file = match open_private_staging_file(&gz_path).await {
                Ok(f) => f,
                Err(e) => return api_err(format!("Ошибка создания приватного временного файла: {e}")),
            };

            let mut hasher = sha2::Sha256::new();
            let mut total_bytes = 0usize;
            let mut stream_err = None;
            loop {
                match tokio::time::timeout(Duration::from_secs(15), res.chunk()).await {
                    Ok(Ok(Some(chunk))) => {
                        total_bytes += chunk.len();
                        sha2::Digest::update(&mut hasher, &chunk);
                        if let Err(e) = file.write_all(&chunk).await {
                            let _ = tokio::fs::remove_file(&gz_path).await;
                            return api_err(format!("Ошибка записи архива: {e}"));
                        }
                    }
                    Ok(Ok(None)) => break,
                    Ok(Err(e)) => {
                        stream_err = Some(format!("Обрыв потока ({mode_name}): {e}"));
                        break;
                    }
                    Err(_) => {
                        stream_err = Some(format!("Таймаут чтения потока ({mode_name})"));
                        break;
                    }
                }
            }
            let _ = file.flush().await;
            drop(file);

            if let Some(err_msg) = stream_err {
                crate::log_w!("[Mihomo Update] {err_msg}");
                last_err = err_msg;
                continue;
            }

            if total_bytes < 1024 * 1024 {
                last_err = format!("Загруженный архив слишком мал ({total_bytes} байт)");
                continue;
            }

            // Проверка контрольной суммы SHA-256 ДО распаковки архива (SEC-01, баг 68)
            let actual_sha256 = hex::encode(sha2::Digest::finalize(hasher));
            if let Err(err) = verify_core_checksum(expected_sha256.as_deref(), &actual_sha256) {
                let _ = tokio::fs::remove_file(&gz_path).await;
                crate::log_e!("[Mihomo Update] {err}");
                return api_err(format!("Ошибка верификации SHA-256 ядра Mihomo: {err}"));
            }
            crate::log_i!("[Mihomo Update] SHA-256 архива успешно верифицирован: {actual_sha256}");

            crate::log_i!("[Mihomo Update] Загружено {} байт через {mode_name}", total_bytes);
            downloaded_ok = true;
            break 'dl_loop;
        }
    }

    if !downloaded_ok {
        let _ = tokio::fs::remove_file(&gz_path).await;
        return api_err(format!("Не удалось загрузить ядро Mihomo: {last_err}"));
    }

    // Распаковка .gz
    let decompress_status = tokio::process::Command::new("sh")
        .arg("-c")
        .arg(format!("gunzip -c '{}' > '{}' || gzip -dc '{}' > '{}'", gz_path.display(), bin_path.display(), gz_path.display(), bin_path.display()))
        .status()
        .await;

    let _ = tokio::fs::remove_file(&gz_path).await;

    let decompress_ok = matches!(decompress_status, Ok(ref s) if s.success());
    if !decompress_ok || !bin_path.exists() {
        let _ = tokio::fs::remove_file(&bin_path).await;
        return api_err("Ошибка распаковки архива ядра Mihomo (gunzip)");
    }

    let meta = match tokio::fs::metadata(&bin_path).await {
        Ok(m) => m,
        Err(e) => return api_err(format!("Ошибка чтения файла ядра: {e}")),
    };

    if meta.len() < 3 * 1024 * 1024 {
        let _ = tokio::fs::remove_file(&bin_path).await;
        return api_err("Распакованный бинарник слишком мал");
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(&bin_path, std::fs::Permissions::from_mode(0o755)).await;
    }

    // Проверка ELF-заголовка распакованного бинарника ДО запуска (строгий fail-closed)
    let mut f = match tokio::fs::File::open(&bin_path).await {
        Ok(f) => f,
        Err(e) => {
            let _ = tokio::fs::remove_file(&bin_path).await;
            return api_err(format!("Ошибка открытия файла ядра для валидации: {e}"));
        }
    };
    use tokio::io::AsyncReadExt;
    let mut elf_hdr = [0u8; 20];
    if let Err(e) = f.read_exact(&mut elf_hdr).await {
        let _ = tokio::fs::remove_file(&bin_path).await;
        return api_err(format!("Не удалось прочитать ELF-заголовок ядра: {e}"));
    }
    drop(f);

    let target_arch = detect_mihomo_arch().await;
    let arch_check = if target_arch.starts_with("mipsle") {
        "mipsel"
    } else if target_arch.starts_with("mips") {
        "mips"
    } else if target_arch.starts_with("arm64") {
        "aarch64"
    } else if target_arch.starts_with("amd64") {
        "x86_64"
    } else {
        "arm"
    };
    if let Err(e) = validate_elf_header(&elf_hdr, arch_check) {
        let _ = tokio::fs::remove_file(&bin_path).await;
        return api_err(format!("Ошибка проверки архитектуры ядра: {e}"));
    }

    // Проверка исполнения бинарника
    let test_run = tokio::process::Command::new(&bin_path)
        .arg("-v")
        .output()
        .await;

    let mut new_ver_str = tag.to_string();
    match test_run {
        Ok(out) if out.status.success() => {
            let out_str = String::from_utf8_lossy(&out.stdout);
            crate::log_i!("[Mihomo Update] Проверка бинарника успешна: {}", out_str.trim());
            if let Some(v_line) = out_str.lines().next() {
                new_ver_str = v_line.trim().to_string();
            }
        }
        Ok(out) => {
            let err_str = String::from_utf8_lossy(&out.stderr);
            let _ = tokio::fs::remove_file(&bin_path).await;
            return api_err(format!("Бинарник не совместим с роутером: {err_str}"));
        }
        Err(e) => {
            let _ = tokio::fs::remove_file(&bin_path).await;
            return api_err(format!("Не удалось запустить новый бинарник: {e}"));
        }
    }

    // Бэкап и атомарная замена mihomo (через .new в той же директории во избежание ETXTBSY)
    let target_bin = Path::new(target_bin_str);
    let staged_bin_buf = target_bin.with_extension("new");
    let bak_bin_buf = target_bin.with_extension("bak");
    let staged_bin = staged_bin_buf.as_path();
    let bak_bin = bak_bin_buf.as_path();

    if target_bin.exists() {
        let _ = tokio::fs::remove_file(bak_bin).await;
        if let Err(e) = tokio::fs::copy(target_bin, bak_bin).await {
            let _ = tokio::fs::remove_file(&bin_path).await;
            return api_err(format!("Не удалось создать резервную копию {}: {e}", target_bin.display()));
        }
    }

    let _ = tokio::fs::remove_file(staged_bin).await;
    if tokio::fs::rename(&bin_path, staged_bin).await.is_err() {
        if let Err(copy_err) = tokio::fs::copy(&bin_path, staged_bin).await {
            let _ = tokio::fs::remove_file(&bin_path).await;
            return api_err(format!("Ошибка копирования бинарника в {}: {copy_err}", staged_bin.display()));
        }
        let _ = tokio::fs::remove_file(&bin_path).await;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(staged_bin, std::fs::Permissions::from_mode(0o755)).await;
    }

    if let Err(e) = tokio::fs::rename(staged_bin, target_bin).await {
        // Не удаляем target_bin при ошибке rename — безопасно копируем поверх
        if let Err(copy_err) = tokio::fs::copy(staged_bin, target_bin).await {
            let _ = tokio::fs::remove_file(staged_bin).await;
            return api_err(format!("Ошибка установки бинарника в {}: {copy_err} (rename: {e})", target_bin.display()));
        }
        let _ = tokio::fs::remove_file(staged_bin).await;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(target_bin, std::fs::Permissions::from_mode(0o755)).await;
    }

    let restart_status = tokio::process::Command::new("sh")
        .arg(&cfg.system.xkeen_init)
        .arg("restart")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await;

    let restart_ok = matches!(restart_status, Ok(ref s) if s.success());
    if restart_ok {
        crate::log_i!("[Mihomo Update] Служба XKeen перезапущена с новым ядром");
    } else {
        crate::log_w!("[Mihomo Update] Команда перезапуска XKeen завершилась с ошибкой: {:?}", restart_status);
    }

    tokio::time::sleep(Duration::from_millis(2500)).await;

    let mut live_ver = crate::mihomo::get_version(&state.http, &cfg).await;
    if live_ver.is_none() {
        tokio::time::sleep(Duration::from_millis(2000)).await;
        live_ver = crate::mihomo::get_version(&state.http, &cfg).await;
    }
    let check_ok = restart_ok
        && live_ver
            .as_deref()
            .map(|v| mihomo_version_matches_target(v, tag))
            .unwrap_or(false);

    if !check_ok {
        crate::log_w!(
            "[Mihomo Update] Ядро не обновилось до '{}' (live={:?}, restart_ok={}). Выполняется автоматический откат...",
            tag,
            live_ver,
            restart_ok
        );
        let mut rollback_ok = false;
        if bak_bin.exists() {
            let bak_c = bak_bin.to_path_buf();
            let bin_c = target_bin.to_path_buf();
            let rb_res = tokio::task::spawn_blocking(move || rollback_binary_atomic(&bak_c, &bin_c)).await;
            if matches!(rb_res, Ok(Ok(()))) && crate::config::is_valid_init_script_path(&cfg.system.xkeen_init) {
                let _ = tokio::process::Command::new("sh")
                    .arg(&cfg.system.xkeen_init)
                    .arg("restart")
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                    .await;
                tokio::time::sleep(Duration::from_millis(2000)).await;
                if crate::mihomo::get_version(&state.http, &cfg).await.is_some() {
                    rollback_ok = true;
                }
            }
        }
        if rollback_ok {
            return api_err("Ядро Mihomo не запустилось после обновления. Выполнен автоматический откат на предыдущую версию.");
        } else {
            return api_err(format!("Ядро Mihomo не запустилось после обновления, и автоматический откат не удался. Требуется ручное восстановление {}.", bak_bin.display()));
        }
    }

    api_ok(json!({
        "success": true,
        "version": tag,
        "full_version": new_ver_str,
        "message": format!("Ядро Mihomo успешно обновлено до {tag}")
    }))
}

/// R51: Проверка соответствия версии запущенного ядра целевому тегу.
pub fn mihomo_version_matches_target(live_version: &str, requested_tag: &str) -> bool {
    let live_clean = live_version.trim().to_ascii_lowercase();
    let tag_clean = requested_tag.trim().to_ascii_lowercase();
    if live_clean.is_empty() || tag_clean.is_empty() {
        return false;
    }
    if tag_clean == "prerelease-alpha" || tag_clean == "alpha" {
        return live_clean.contains("alpha");
    }
    let norm_tag = tag_clean.trim_start_matches('v');
    let norm_live = live_clean.trim_start_matches('v');
    norm_live == norm_tag || live_clean.contains(norm_tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_beta_version_comparison() {
        assert!(is_newer("v1.3.0-beta.2", "1.3.0-beta.1"));
        assert!(is_newer("v1.3.0-beta.10", "1.3.0-beta.2"));
        assert!(is_newer("v1.3.0", "1.3.0-beta.2"));
        assert!(!is_newer("v1.3.0-beta.2", "1.3.0"));
        assert!(is_newer("v1.3.0-beta.1", "1.2.9"));
    }

    /// HTTP-сервер, отдающий `chunks` порций по `chunk_len` байт с паузой `gap` между ними;
    /// после `stall_after` порций замолкает на `stall` (имитация оборвавшейся связи).
    async fn slow_server(
        chunks: usize,
        chunk_len: usize,
        gap: Duration,
        stall_after: Option<(usize, Duration)>,
    ) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let mut req = Vec::new();
            while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = sock.read(&mut buf).await.unwrap();
                if n == 0 {
                    return;
                }
                req.extend_from_slice(&buf[..n]);
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                chunks * chunk_len
            );
            if sock.write_all(head.as_bytes()).await.is_err() {
                return;
            }
            for i in 0..chunks {
                if let Some((after, pause)) = stall_after {
                    if i == after {
                        tokio::time::sleep(pause).await;
                    }
                }
                if sock.write_all(&vec![b'x'; chunk_len]).await.is_err() {
                    return;
                }
                let _ = sock.flush().await;
                tokio::time::sleep(gap).await;
            }
        });
        format!("http://{addr}/core")
    }

    fn plain_client() -> reqwest::Client {
        reqwest::Client::builder().no_proxy().build().unwrap()
    }

    // Регрессия: ядро VK-туннеля (10 МБ) на медленном канале не успевало скачаться за общий
    // таймаут 60 с. Медленная, но живая загрузка дольше `stall` должна завершаться целиком.
    #[tokio::test]
    async fn slow_but_alive_download_completes_with_progress() {
        let url = slow_server(15, 1024, Duration::from_millis(100), None).await;
        let limits = DownloadLimits {
            response: Duration::from_secs(5),
            stall: Duration::from_millis(700),
            total: Duration::from_secs(30),
        };
        let seen = std::sync::Mutex::new(Vec::new());
        let started = std::time::Instant::now();
        let body = fetch_body(&plain_client(), &url, limits, &|done, total| {
            seen.lock().unwrap().push((done, total));
        })
        .await
        .expect("медленная живая загрузка должна завершиться");
        assert!(started.elapsed() > limits.stall, "загрузка шла дольше stall-таймаута");
        assert_eq!(body.len(), 15 * 1024);
        let seen = seen.into_inner().unwrap();
        assert_eq!(seen.first(), Some(&(0, Some(15 * 1024))));
        assert_eq!(seen.last(), Some(&(15 * 1024, Some(15 * 1024))));
    }

    #[tokio::test]
    async fn stalled_download_is_aborted() {
        let url = slow_server(6, 1024, Duration::from_millis(20), Some((3, Duration::from_secs(5)))).await;
        let limits = DownloadLimits {
            response: Duration::from_secs(5),
            stall: Duration::from_millis(400),
            total: Duration::from_secs(30),
        };
        let started = std::time::Instant::now();
        let err = fetch_body(&plain_client(), &url, limits, &|_, _| {}).await.unwrap_err();
        assert!(err.contains("перестали приходить"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[tokio::test]
    async fn download_respects_total_limit() {
        let url = slow_server(40, 512, Duration::from_millis(100), None).await;
        let limits = DownloadLimits {
            response: Duration::from_secs(5),
            stall: Duration::from_secs(2),
            total: Duration::from_millis(600),
        };
        let err = fetch_body(&plain_client(), &url, limits, &|_, _| {}).await.unwrap_err();
        assert!(err.contains("не уложилась"), "{err}");
    }

    #[test]
    fn test_is_newer_versions() {
        assert!(is_newer("v1.2.6", "v1.2.5"));
        assert!(!is_newer("v1.2.5", "v1.2.6"));
        assert!(!is_newer("v1.2.5", "v1.2.5"));
        assert!(is_newer("1.3.0", "1.2.9"));
        assert!(is_newer("v2.0.0", "v1.99.99"));
        assert!(!is_newer("v1.2.4", "v1.2.5"));
        assert!(is_newer("v1.12.2.0", "v1.12.1.9"), "patch releases must outrank prior patch hotfixes");
        assert!(is_newer("v1.12.1.2", "v1.12.1.1"), "hotfix versions must be compared as a fourth component");
        assert!(!is_newer("v1.12.2.0", "v1.12.2.1"), "an older hotfix must not be offered as an update");
    }

    #[test]
    fn test_prerelease_comparison() {
        // Стабильный релиз всегда новее пререлиза с тем же номером
        assert!(is_newer("v1.2.5", "v1.2.5-beta.1"));
        assert!(!is_newer("v1.2.5-beta.1", "v1.2.5"));
        // Более старшая версия даже в виде pre-release новее старого релиза
        assert!(is_newer("v1.2.6-rc1", "v1.2.5"));
    }

    #[test]
    fn test_notes_lines_formatting() {
        let body = "<!-- Comment -->\n- **Первое**: изменение\n* Второе: исправление\nОбычная строка\n\n- Еще пункт";
        let lines = notes_lines(body, 3);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "**Первое**: изменение");
        assert_eq!(lines[1], "Второе: исправление");
        assert_eq!(lines[2], "Обычная строка");
    }

    #[test]
    fn test_find_mihomo_asset() {
        let assets = vec![
            MihomoReleaseAsset {
                name: "mihomo-linux-amd64-v1.19.31.gz".into(),
                browser_download_url: "https://example.com/amd64".into(),
                size: 10000000,
                digest: None,
            },
            MihomoReleaseAsset {
                name: "mihomo-linux-arm64-v1.19.31.gz".into(),
                browser_download_url: "https://example.com/arm64".into(),
                size: 10000000,
                digest: None,
            },
            MihomoReleaseAsset {
                name: "mihomo-linux-mipsle-softfloat-v1.19.31.gz".into(),
                browser_download_url: "https://example.com/mipsle".into(),
                size: 10000000,
                digest: None,
            },
        ];

        let arm = find_mihomo_asset(&assets, "arm64");
        assert!(arm.is_some());
        assert_eq!(arm.unwrap().name, "mihomo-linux-arm64-v1.19.31.gz");

        let mips = find_mihomo_asset(&assets, "mipsle");
        assert!(mips.is_some());
        assert_eq!(mips.unwrap().name, "mihomo-linux-mipsle-softfloat-v1.19.31.gz");
    }

    #[test]
    fn test_validate_elf_header_architectures() {
        // Valid AARCH64 (class=2, data=1, machine=183 / 0x00B7)
        let mut arm64_hdr = [0u8; 20];
        arm64_hdr[0..4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
        arm64_hdr[4] = 2; // 64-bit
        arm64_hdr[5] = 1; // little endian
        arm64_hdr[18] = 0xB7; // 183 LE
        arm64_hdr[19] = 0x00;
        assert!(validate_elf_header(&arm64_hdr, "aarch64").is_ok());

        // Alien test: arm64 header on arm32 (target "arm") -> MUST fail
        assert!(validate_elf_header(&arm64_hdr, "arm").is_err());

        // Valid ARM32 (class=1, data=1, machine=40 / 0x0028)
        let mut arm32_hdr = [0u8; 20];
        arm32_hdr[0..4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
        arm32_hdr[4] = 1; // 32-bit
        arm32_hdr[5] = 1; // little endian
        arm32_hdr[18] = 40;
        arm32_hdr[19] = 0;
        assert!(validate_elf_header(&arm32_hdr, "arm").is_ok());
        // Alien test: arm32 on aarch64 -> MUST fail
        assert!(validate_elf_header(&arm32_hdr, "aarch64").is_err());

        // Valid MIPSEL (class=1, data=1, machine=8)
        let mut mipsel_hdr = [0u8; 20];
        mipsel_hdr[0..4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
        mipsel_hdr[4] = 1;
        mipsel_hdr[5] = 1; // LSB
        mipsel_hdr[18] = 8;
        assert!(validate_elf_header(&mipsel_hdr, "mipsel").is_ok());
        assert!(validate_elf_header(&mipsel_hdr, "mips32le").is_ok());
        // Alien test: mipsel on mips (MSB) -> MUST fail
        assert!(validate_elf_header(&mipsel_hdr, "mips").is_err());
        assert!(validate_elf_header(&mipsel_hdr, "mips32").is_err());

        // Valid MIPS (MSB, class=1, data=2, machine=8)
        let mut mips_hdr = [0u8; 20];
        mips_hdr[0..4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
        mips_hdr[4] = 1;
        mips_hdr[5] = 2; // MSB
        mips_hdr[18] = 0;
        mips_hdr[19] = 8;
        assert!(validate_elf_header(&mips_hdr, "mips").is_ok());
        assert!(validate_elf_header(&mips_hdr, "mips32").is_ok());
        assert!(validate_elf_header(&mips_hdr, "mipsel").is_err());
        assert!(validate_elf_header(&mips_hdr, "mips32le").is_err());

        // Corrupted / non-ELF header
        let text_hdr = b"<!DOCTYPE html><html>";
        assert!(validate_elf_header(text_hdr, "aarch64").is_err());
    }

    #[test]
    fn test_get_asset_candidates_mips_and_archs() {
        assert_eq!(get_asset_candidates_for_edition("mipsel", false), vec!["xkeen-route-mipsel", "xkeen-route-mips32le"]);
        assert_eq!(get_asset_candidates_for_edition("mips32le", false), vec!["xkeen-route-mipsel", "xkeen-route-mips32le"]);
        assert_eq!(get_asset_candidates_for_edition("mips", false), vec!["xkeen-route-mips", "xkeen-route-mips32"]);
        assert_eq!(get_asset_candidates_for_edition("mips32", false), vec!["xkeen-route-mips", "xkeen-route-mips32"]);
        assert_eq!(get_asset_candidates_for_edition("aarch64", false), vec!["xkeen-route-arm64-v8a"]);
        assert_eq!(get_asset_candidates_for_edition("arm", false), vec!["xkeen-route-armv7-v7a", "xkeen-route-armv7"]);

        assert_eq!(get_asset_candidates_for_edition("aarch64", true), vec!["xkeen-route-lite-arm64-v8a"]);
        assert_eq!(get_asset_candidates_for_edition("mipsel", true), vec!["xkeen-route-lite-mipsel", "xkeen-route-lite-mips32le"]);
        assert_eq!(get_asset_candidates_for_edition("armv7-v7a", true), vec!["xkeen-route-lite-armv7-v7a"]);
        assert!(get_asset_candidates_for_edition("mips", true).is_empty());

        if crate::system::is_lite_edition() {
            assert_eq!(get_asset_candidates("aarch64"), vec!["xkeen-route-lite-arm64-v8a"]);
        } else {
            assert_eq!(get_asset_candidates("aarch64"), vec!["xkeen-route-arm64-v8a"]);
        }
    }

    #[test]
    fn regression_flash_safe_update_script_stops_replaces_and_rolls_back() {
        let s = build_flash_safe_update_script(
            "/opt/sbin/xkeen-route",
            "/tmp/xkeen-route.new",
            "/tmp/xkeen-route.bak",
            "/opt/etc/init.d/S99xkeen-route",
        );
        assert!(s.contains("sh \"$INIT\" stop"));
        assert!(s.contains("rm -f \"$BIN\""));
        assert!(s.contains("cp \"$NEW\" \"$BIN\""));
        assert!(s.contains("\"$BIN\" create-init"));
        assert!(s.contains("sh \"$INIT\" start"));
        assert!(s.contains("cp \"$BAK\" \"$BIN\""));
    }

    #[test]
    fn test_extract_notes_from_markdown_h2_and_h3() {
        let md = r#"
# Changelog

## v1.5.25 (Restore Zapret button, Gaming Switch & DPI Audit)
- Restored Zapret button with active glowing state
- Added per-device gaming toggle
- Fast parallel DPI test

## v1.5.24 (Previous release)
- Old feature
"#;
        let notes_exact = extract_notes_from_markdown(md, "v1.5.25");
        assert!(notes_exact.contains("Restored Zapret button with active glowing state"));
        assert!(notes_exact.contains("Added per-device gaming toggle"));
        assert!(!notes_exact.contains("Old feature"));

        let notes_fallback = extract_notes_from_markdown(md, "v9.9.9");
        assert!(notes_fallback.contains("Restored Zapret button with active glowing state"));
    }

    #[test]
    fn test_mihomo_custom_url_whitelist() {
        // AUDIT-001: реальный валидатор URL вместо локальной лямбды
        assert!(validate_mihomo_download_url(
            "https://github.com/MetaCubeX/mihomo/releases/download/v1.19.31/mihomo-linux-amd64-v1.19.31.gz"
        ).is_ok());
        assert!(validate_mihomo_download_url("https://evil-mirror.com/mihomo.gz").is_err());
        assert!(validate_mihomo_download_url("http://github.com/MetaCubeX/mihomo/releases/download/v1.19.31/mihomo-linux-amd64.gz").is_err());
        assert!(validate_mihomo_download_url("https://github.com/attacker/mihomo/releases/download/v1.0/mihomo.gz").is_err());
        assert!(validate_mihomo_download_url("https://github.com/MetaCubeX/mihomo/releases/download/../../../../attacker/evil/mihomo.gz").is_err());
        assert!(validate_mihomo_download_url("https://github.com/MetaCubeX/mihomo/releases/download/v1.19.31/mihomo.gz?token=evil").is_err());
        assert!(validate_mihomo_download_url("https://github.com/MetaCubeX/mihomo/releases/download/v1.19.31/mihomo.gz#frag").is_err());
        assert!(validate_mihomo_download_url("https://user@github.com/MetaCubeX/mihomo/releases/download/v1.19.31/mihomo.gz").is_err());
    }

    #[test]
    fn test_sec01_sha256_verification_and_checksum_parsing() {
        let sample_bytes = b"Hello XKeen Route Secure Updater!";
        let hash = compute_sha256(sample_bytes);
        assert_eq!(hash.len(), 64);
        assert!(verify_sha256(&hash, &hash));
        assert!(verify_sha256(&hash, &hash.to_uppercase()));
        assert!(!verify_sha256(&hash, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"));

        // GNU format: <hash>  <filename>
        let gnu_checksum = format!("{hash}  xkeen-route-arm64-v8a\n1111111111111111111111111111111111111111111111111111111111111111  other-file");
        assert_eq!(extract_hash_from_checksum_text(&gnu_checksum, "xkeen-route-arm64-v8a"), Some(hash.clone()));

        // BSD format: SHA256 (filename) = <hash>
        let bsd_checksum = format!("SHA256 (xkeen-route-arm64-v8a) = {hash}");
        assert_eq!(extract_hash_from_checksum_text(&bsd_checksum, "xkeen-route-arm64-v8a"), Some(hash.clone()));

        // Plain hash format
        let plain_checksum = hash.clone();
        assert_eq!(extract_hash_from_checksum_text(&plain_checksum, "anything"), Some(hash));
    }

    #[test]
    fn regression_bug_68_mandatory_sha256_verification() {
        // Баг 68: Проверка SHA-256 подписана как обязательная, но пропускается, если контрольная сумма не опубликована
        let fake_calc_hash = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";

        // 1. При отсутствии опубликованной контрольной суммы (None) установка ДОЛЖНА отклоняться
        let res_none = verify_release_checksum(fake_calc_hash, None);
        assert!(res_none.is_err(), "Отсутствие опубликованной контрольной суммы должно прерывать установку бинарника");

        // 2. При несовпадении контрольной суммы установка должна отклоняться
        let res_mismatch = verify_release_checksum(fake_calc_hash, Some("1111111111111111111111111111111111111111111111111111111111111111"));
        assert!(res_mismatch.is_err());

        // 3. При совпадении установка разрешается
        let res_ok = verify_release_checksum(fake_calc_hash, Some(fake_calc_hash));
        assert!(res_ok.is_ok());
    }

    #[test]
    fn release_1_10_1_notes_and_version_order() {
        // Релиз 1.10.1: «Что нового» находится в встроенном DEVELOPMENT.md, а 1.10.x новее 1.9.x (числовое сравнение)
        let notes = extract_notes_from_markdown(EMBEDDED_DEV_MD, &format!("v{VERSION}"));
        assert!(!notes.trim().is_empty(), "для текущей версии {VERSION} должна быть секция в DEVELOPMENT.md");
        assert!(is_newer("v1.10.1", "1.9.63"));
        assert!(!is_newer("v1.9.63", "1.10.1"));
    }

    #[test]
    fn regression_bug_68b_core_update_requires_checksum() {
        let actual = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
        assert!(verify_core_checksum(None, actual).is_err(), "missing checksum must reject core update");
        assert!(verify_core_checksum(Some("   "), actual).is_err(), "blank checksum must reject core update");
        assert!(
            verify_core_checksum(
                Some("0000000000000000000000000000000000000000000000000000000000000000"),
                actual
            )
            .is_err(),
            "mismatched checksum must reject"
        );
        assert!(
            verify_core_checksum(Some(&actual.to_uppercase()), actual).is_ok(),
            "matching checksum (case-insensitive) must succeed"
        );
    }

    #[test]
    fn regression_bug_127b_failed_update_rolls_back() {
        assert_eq!(update_guard_decision(None, 1000, 30), UpdateGuardAction::Nothing);

        let guard = UpdateGuardState {
            version: "1.17.0".to_string(),
            bin_path: "/opt/sbin/xkeen-route".to_string(),
            bak_path: "/opt/sbin/xkeen-route.bak".to_string(),
            init_script: "/opt/etc/init.d/S99xkeen-route".to_string(),
            started_at: 1000,
            attempts: 1,
        };
        assert_eq!(update_guard_decision(Some(&guard), 1010, 30), UpdateGuardAction::Wait);
        // AUDIT-002: даже если с момента started_at прошло >= 30с (например, перезапуск через 5-мин cron),
        // на старте маркер не должен очищаться — иначе откат не сработает на 3-й попытке.
        assert_eq!(update_guard_decision(Some(&guard), 1300, 30), UpdateGuardAction::Wait);

        let crashed = UpdateGuardState { attempts: 3, ..guard.clone() };
        assert_eq!(update_guard_decision(Some(&crashed), 1005, 30), UpdateGuardAction::Rollback);

        // Запись, чтение и удаление маркера + атомарный откат во временной папке
        let dir = std::env::temp_dir().join(format!("xkeen-bug127-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let cfg_path = dir.join("config.json");
        let marker = update_guard_marker_path(&cfg_path);
        write_update_guard_marker(&marker, &guard).unwrap();
        let read_back = read_update_guard_marker(&marker).expect("marker must be readable");
        assert_eq!(read_back, guard);
        clear_update_guard_marker(&marker);
        assert!(read_update_guard_marker(&marker).is_none());

        let bak_file = dir.join("xkeen-route.bak");
        let bin_file = dir.join("xkeen-route");
        std::fs::write(&bak_file, b"old-working-binary").unwrap();
        std::fs::write(&bin_file, b"broken-new-binary").unwrap();
        rollback_binary_atomic(&bak_file, &bin_file).expect("atomic rollback must succeed");
        assert_eq!(std::fs::read(&bin_file).unwrap(), b"old-working-binary");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_dual_channel_version_padding_and_prerelease() {
        assert_eq!(version_tuple("1.16.18"), version_tuple("1.16.18.0"));
        assert!(!is_newer("1.16.18.0", "1.16.18"));
        assert!(!is_newer("1.16.18", "1.16.18.0"));
        assert!(is_newer("1.17.0-beta.1", "1.17.0-alpha.1"));
        assert!(is_newer("1.17.0-beta.10", "1.17.0-beta.2"));
        assert!(!is_newer("1.17.0-beta.2", "1.17.0-beta.10"));
        assert!(is_newer("1.17.0-rc1", "1.17.0-beta.10"));
        assert!(is_newer("1.17.0-rc10", "1.17.0-rc2"));
        assert!(is_newer("1.17.0", "1.17.0-beta.10"));
        assert!(!is_newer("1.17.0-beta.10", "1.17.0"));
    }

    #[test]
    fn test_select_best_release_filters_draft_and_prerelease() {
        let releases = vec![
            GhRelease { tag_name: "v1.18.0-beta.1".into(), draft: true, prerelease: true, ..Default::default() },
            GhRelease { tag_name: "v1.17.0-beta.2".into(), draft: false, prerelease: true, ..Default::default() },
            GhRelease { tag_name: "v1.16.18".into(), draft: false, prerelease: false, ..Default::default() },
            GhRelease { tag_name: "v1.16.19".into(), draft: false, prerelease: false, ..Default::default() },
            GhRelease { tag_name: "v1.15.9".into(), draft: false, prerelease: false, ..Default::default() },
        ];
        let best_stable = select_best_release(releases.clone(), false).unwrap();
        assert_eq!(best_stable.tag_name, "v1.16.19");

        let best_beta = select_best_release(releases, true).unwrap();
        assert_eq!(best_beta.tag_name, "v1.17.0-beta.2");
    }

    #[test]
    fn test_is_release_asset_ready() {
        let bin_name = if crate::system::is_lite_edition() {
            "xkeen-route-lite-arm64-v8a"
        } else {
            "xkeen-route-arm64-v8a"
        };
        let incomplete = GhRelease {
            tag_name: "v1.17.0-beta.1".into(),
            assets: vec![GhReleaseAsset { name: bin_name.into(), size: 1000 }],
            ..Default::default()
        };
        assert!(!is_release_asset_ready(&incomplete, "aarch64"));

        let complete = GhRelease {
            tag_name: "v1.17.0-beta.1".into(),
            assets: vec![
                GhReleaseAsset { name: bin_name.into(), size: 1000 },
                GhReleaseAsset { name: format!("{bin_name}.sha256"), size: 64 },
            ],
            ..Default::default()
        };
        assert!(is_release_asset_ready(&complete, "aarch64"));
    }

    #[test]
    fn test_system_config_update_channel_default_and_compat() {
        let cfg: crate::config::SystemConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(cfg.update_channel, "stable");
        let cfg_unknown: crate::config::SystemConfig =
            serde_json::from_str(r#"{"update_channel":"beta","future_field":123}"#).unwrap();
        assert_eq!(cfg_unknown.update_channel, "beta");
    }

    #[test]
    fn test_parse_releases_atom_tags() {
        let xml = r#"
            <entry><link rel="alternate" href="https://github.com/u/r/releases/tag/v1.17.0-beta.2"/></entry>
            <entry><link rel="alternate" href="https://github.com/u/r/releases/tag/v1.16.19"/></entry>
        "#;
        let tags = parse_releases_atom_tags(xml);
        assert_eq!(tags, vec!["v1.17.0-beta.2", "v1.16.19"]);
    }

    #[test]
    fn regression_r49_r50_r51_mihomo_core_update_safety() {
        // R49: extract_hash_from_checksum_text находит sha256 по имени ассета из custom_url
        let body = "SHA256:\n0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  mihomo-linux-arm64-v1.19.2.gz";
        let asset_name = "https://github.com/MetaCubeX/mihomo/releases/download/v1.19.2/mihomo-linux-arm64-v1.19.2.gz"
            .rsplit('/')
            .next()
            .unwrap();
        assert_eq!(
            extract_hash_from_checksum_text(body, asset_name).as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );

        // R50: ненулевой exit code команды должен считаться ошибкой
        #[cfg(windows)]
        let status = std::process::Command::new("cmd").args(["/C", "exit 1"]).status();
        #[cfg(not(windows))]
        let status = std::process::Command::new("sh").args(["-c", "exit 1"]).status();
        assert!(!matches!(status, Ok(ref s) if s.success()));

        // R51: старая версия процесса не должна засчитываться как успешное обновление
        assert!(!mihomo_version_matches_target("v1.18.0", "v1.19.2"));
        assert!(mihomo_version_matches_target("v1.19.2", "v1.19.2"));
        assert!(mihomo_version_matches_target("Mihomo Meta v1.19.2", "1.19.2"));
        assert!(mihomo_version_matches_target("alpha-12345", "Prerelease-Alpha"));
    }

    #[test]
    fn regression_updater_singleflight_negative_cache_and_light_mihomo_releases() {
        assert!(UPDATE_CHECK_TTL_SECS >= 600);
        assert!(UPDATE_CHECK_NEG_TTL_SECS >= 120);
        assert!(MIHOMO_RELEASES_TTL_SECS >= 900);
        assert!(MIHOMO_RELEASES_NEG_TTL_SECS >= 180);
        assert!(MIHOMO_REPO_RELEASES.contains("per_page=8"));
        let src = include_str!("updater.rs");
        assert!(src.contains("CHECK_STABLE_FETCH_LOCK") && src.contains("MIHOMO_RELEASES_FETCH_LOCK"));
        assert!(src.contains("query.is_light()") && src.contains("MIHOMO_LATEST_REDIRECT"));
        assert!(MihomoReleasesQuery { light: Some("1".into()) }.is_light());
        assert!(MihomoReleasesQuery { light: Some("true".into()) }.is_light());
        assert!(!MihomoReleasesQuery { light: Some("0".into()) }.is_light());
        assert!(!MihomoReleasesQuery { light: None }.is_light());
        let q1: axum::extract::Query<MihomoReleasesQuery> =
            axum::extract::Query::try_from_uri(&"http://localhost/api/mihomo/releases?light=1".parse::<axum::http::Uri>().unwrap()).unwrap();
        assert!(q1.0.is_light());
        let q2: axum::extract::Query<MihomoReleasesQuery> =
            axum::extract::Query::try_from_uri(&"http://localhost/api/mihomo/releases?light=true".parse::<axum::http::Uri>().unwrap()).unwrap();
        assert!(q2.0.is_light());
    }

    #[tokio::test]
    async fn regression_race_direct_and_proxy_returns_fastest_healthy_channel() {
        use axum::{routing::get, Router};

        let slow_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let slow_addr = slow_listener.local_addr().unwrap();
        let slow_app = Router::new().route(
            "/ping",
            get(|| async {
                tokio::time::sleep(Duration::from_millis(800)).await;
                "slow"
            }),
        );
        let slow_srv = tokio::spawn(async move {
            axum::serve(slow_listener, slow_app).await.ok();
        });

        let fast_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fast_addr = fast_listener.local_addr().unwrap();
        let fast_app = Router::new().route("/ping", get(|| async { "fast" }));
        let fast_srv = tokio::spawn(async move {
            axum::serve(fast_listener, fast_app).await.ok();
        });

        let client = reqwest::Client::new();
        let started = std::time::Instant::now();
        let slow_url = format!("http://{slow_addr}/ping");
        let fast_url = format!("http://{fast_addr}/ping");

        // Симулируем direct=slow, proxy=fast (через параметр клиента не требуется прокси для теста гонки)
        let (val, chan) = race_direct_and_proxy(&client, Some(&client), |http| {
            let su = slow_url.clone();
            let fu = fast_url.clone();
            // Первый вызов в race_direct_and_proxy — direct, второй — proxy
            static CALL_IDX: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let idx = CALL_IDX.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            async move {
                let url = if idx % 2 == 0 { su } else { fu };
                let txt = http
                    .get(&url)
                    .timeout(Duration::from_secs(3))
                    .send()
                    .await
                    .map_err(|e| e.to_string())?
                    .text()
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(txt)
            }
        })
        .await
        .unwrap();

        assert_eq!(val, "fast");
        assert_eq!(chan, TransportChannel::Proxy);
        assert!(started.elapsed() < Duration::from_millis(500), "Гонка не должна ждать медленный канал");

        slow_srv.abort();
        fast_srv.abort();
    }

    #[tokio::test]
    async fn regression_stream_url_to_file_succeeds_past_client_20s_timeout_and_detects_stall() {
        use axum::{routing::get, Router};
        use futures_util::stream;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = Router::new()
            .route(
                "/slow-ok",
                get(|| async {
                    let s = stream::unfold(0u8, |step| async move {
                        if step >= 4 {
                            return None;
                        }
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        Some((Ok::<_, std::io::Error>(axum::body::Bytes::from_static(b"chunk")), step + 1))
                    });
                    axum::body::Body::from_stream(s)
                }),
            )
            .route(
                "/stalled",
                get(|| async {
                    let s = stream::unfold(0u8, |step| async move {
                        if step == 0 {
                            Some((Ok::<_, std::io::Error>(axum::body::Bytes::from_static(b"head")), 1))
                        } else {
                            tokio::time::sleep(Duration::from_secs(5)).await;
                            None
                        }
                    });
                    axum::body::Body::from_stream(s)
                }),
            );
        let srv = tokio::spawn(async move {
            axum::serve(listener, app).await.ok();
        });

        // Клиент с коротким общим timeout(400ms), но stream_url_to_file переопределяет .timeout(limits.total)
        let short_client = reqwest::Client::builder()
            .timeout(Duration::from_millis(400))
            .build()
            .unwrap();

        let dir = std::env::temp_dir().join(format!("xkeen_updater_stream_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let ok_path = dir.join("ok.bin");
        let stall_path = dir.join("stall.bin");

        let res = stream_url_to_file(
            &short_client,
            &format!("http://{addr}/slow-ok"),
            &ok_path,
            DownloadLimits {
                response: Duration::from_secs(2),
                stall: Duration::from_secs(2),
                total: Duration::from_secs(5),
            },
        )
        .await
        .expect("stream_url_to_file должен перекрывать клиентский timeout(400ms) через limits.total");
        assert_eq!(res.total_bytes, 20);
        assert!(ok_path.exists());

        let err = stream_url_to_file(
            &short_client,
            &format!("http://{addr}/stalled"),
            &stall_path,
            DownloadLimits {
                response: Duration::from_secs(2),
                stall: Duration::from_millis(300),
                total: Duration::from_secs(5),
            },
        )
        .await
        .err()
        .expect("зависший поток должен отвалиться по stall-таймауту");
        assert!(err.contains("данные перестали приходить"), "unexpected err: {err}");
        assert!(!stall_path.exists(), "при stall временный файл должен удаляться");

        srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn regression_updater_uses_stream_download_and_parallel_race() {
        let src = include_str!("updater.rs");
        let prod = &src[..src.find("#[cfg(test)]").unwrap_or(src.len())];
        assert!(prod.contains("race_candidates("), "updater.rs должен гонять кандидатов параллельно");
        assert!(prod.contains("stream_url_with_fallback("), "install() должен качать бинарник через stream_url_with_fallback");
        assert!(prod.contains(".timeout(limits.total)"), "stream/fetch_body должны перекрывать 20s таймаут state.http");
    }

    #[tokio::test]
    async fn regression_updater_mid_body_drop_fails_over_to_second_channel_and_verifies_sha256() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let payload = vec![b'A'; 4096];
        let expected_sha = compute_sha256(&payload);

        // Сервер 1: отдаёт 200 OK + Content-Length: 4096 + первые 512 байт, затем рвёт TCP-соединение посреди тела
        let drop_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let drop_addr = drop_listener.local_addr().unwrap();
        let drop_srv = tokio::spawn(async move {
            let (mut sock, _) = drop_listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", 4096);
            let _ = sock.write_all(head.as_bytes()).await;
            let _ = sock.write_all(&vec![b'A'; 512]).await;
            let _ = sock.shutdown().await;
            drop(sock);
        });

        // Сервер 2: отдаёт полный файл 4096 байт
        let ok_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ok_addr = ok_listener.local_addr().unwrap();
        let payload_c = payload.clone();
        let ok_srv = tokio::spawn(async move {
            let (mut sock, _) = ok_listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", payload_c.len());
            let _ = sock.write_all(head.as_bytes()).await;
            let _ = sock.write_all(&payload_c).await;
            let _ = sock.shutdown().await;
        });

        // Используем локальный реверс-прокси? Проще: проверяем stream_url_with_fallback с двумя URL через
        // двух локальных клиентов нельзя подменить URL, поэтому тестируем через HTTP-прокси на drop_addr/ok_addr
        // или через два последовательных URL: первый падает, второй качает целиком в тот же staging-файл.
        let dir = std::env::temp_dir().join(format!("xkeen_mid_drop_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let staging = dir.join("xkeen-route.staging");
        let client = plain_client();

        let err = stream_url_to_file(
            &client,
            &format!("http://{drop_addr}/bin"),
            &staging,
            DownloadLimits {
                response: Duration::from_secs(2),
                stall: Duration::from_secs(2),
                total: Duration::from_secs(5),
            },
        )
        .await
        .err()
        .expect("обрыв посреди тела должен возвращать ошибку");
        assert!(
            err.contains("не полностью") || err.contains("Загрузка прервана"),
            "unexpected err: {err}"
        );
        assert!(!staging.exists(), "при обрыве посреди тела staging-файл должен удаляться");

        // Фоллбэк через stream_url_with_fallback (первый клиент с нерабочим портом, второй живой)
        let dead_client = reqwest::Client::builder()
            .proxy(reqwest::Proxy::http("http://127.0.0.1:1").unwrap())
            .connect_timeout(Duration::from_millis(200))
            .build()
            .unwrap();
        let clients = vec![
            ("wan:192.168.10.22".to_string(), dead_client),
            ("wan:192.168.2.52".to_string(), client),
        ];
        let (res, winner) = stream_url_with_fallback(
            &clients,
            &format!("http://{ok_addr}/bin"),
            &staging,
            DownloadLimits {
                response: Duration::from_secs(2),
                stall: Duration::from_secs(2),
                total: Duration::from_secs(5),
            },
        )
        .await
        .expect("второй канал должен докачать файл");
        assert_eq!(winner, "wan:192.168.2.52");
        assert_eq!(res.total_bytes, 4096);
        assert!(verify_release_checksum(&res.sha256_hex, Some(&expected_sha)).is_ok());
        assert!(staging.exists());

        drop_srv.abort();
        ok_srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn regression_race_candidates_cancels_slow_wan_and_returns_fastest() {
        use axum::{routing::get, Router};

        let slow_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let slow_addr = slow_listener.local_addr().unwrap();
        let slow_srv = tokio::spawn(async move {
            let app = Router::new().route(
                "/check",
                get(|| async {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    "slow"
                }),
            );
            axum::serve(slow_listener, app).await.ok();
        });

        let fast_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fast_addr = fast_listener.local_addr().unwrap();
        let fast_srv = tokio::spawn(async move {
            let app = Router::new().route("/check", get(|| async { "fast" }));
            axum::serve(fast_listener, app).await.ok();
        });

        let c = plain_client();
        let candidates = vec![
            TransportCandidate { label: "wan:apcli0".into(), client: c.clone() },
            TransportCandidate { label: "wan:apcli1".into(), client: c.clone() },
            TransportCandidate { label: "direct".into(), client: c },
        ];
        let idx = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let slow_url = format!("http://{slow_addr}/check");
        let fast_url = format!("http://{fast_addr}/check");

        let started = std::time::Instant::now();
        let (val, winner) = race_candidates(candidates, move |http| {
            let i = idx.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let su = slow_url.clone();
            let fu = fast_url.clone();
            async move {
                if i == 0 {
                    return Err("wan0 timeout".to_string());
                }
                let url = if i == 1 { fu } else { su };
                http.get(url)
                    .timeout(Duration::from_secs(4))
                    .send()
                    .await
                    .map_err(|e| e.to_string())?
                    .text()
                    .await
                    .map_err(|e| e.to_string())
            }
        })
        .await
        .unwrap();

        assert_eq!(val, "fast");
        assert_eq!(winner, "wan:apcli1");
        assert!(started.elapsed() < Duration::from_millis(600), "Гонка должна завершаться мгновенно по самому быстрому WAN");

        slow_srv.abort();
        fast_srv.abort();
    }

    #[test]
    fn aud_11_29_semver_and_private_staging_file() {
        assert!(is_valid_semver_tag("v1.17.2-beta.1"));
        assert!(is_valid_semver_tag("1.19.0"));
        assert!(!is_valid_semver_tag("v1.0;rm -rf /"));
        assert!(!is_valid_semver_tag("../evil"));
        assert!(!is_valid_semver_tag(""));

        let dir = std::env::temp_dir().join(format!("xr-aud11-staging-{}", std::process::id()));
        ensure_private_dir_sync(&dir).unwrap();
        let file = dir.join("test.staging");
        {
            use std::io::Write;
            let mut f = open_private_staging_file_sync(&file).unwrap();
            f.write_all(b"ok").unwrap();
        }
        assert!(file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_find_mihomo_asset_mipsle_rejects_hardfloat_alphabetical_trap() {
        let make_asset = |name: &str| MihomoReleaseAsset {
            name: name.to_string(),
            browser_download_url: format!("https://example.com/{name}"),
            size: 1024,
            digest: None,
        };
        // В реальном GitHub API ассеты отсортированы по алфавиту: hardfloat идёт ПЕРЕД softfloat!
        let assets = vec![
            make_asset("mihomo-linux-mipsle-hardfloat-v1.19.31.gz"),
            make_asset("mihomo-linux-mipsle-softfloat-v1.19.31.gz"),
            make_asset("mihomo-linux-mips-hardfloat-v1.19.31.gz"),
            make_asset("mihomo-linux-mips-softfloat-v1.19.31.gz"),
        ];

        let picked_default = find_mihomo_asset_with_variant(&assets, "mipsle-softfloat", false)
            .expect("must pick softfloat asset");
        assert_eq!(picked_default.name, "mihomo-linux-mipsle-softfloat-v1.19.31.gz");

        let picked_alias = find_mihomo_asset_with_variant(&assets, "mipsle", false)
            .expect("mipsle alias must also pick softfloat");
        assert_eq!(picked_alias.name, "mihomo-linux-mipsle-softfloat-v1.19.31.gz");

        let picked_no_gvisor = find_mihomo_asset_with_variant(&assets, "mipsle-softfloat", true)
            .expect("without_gvisor must still pick softfloat");
        assert_eq!(picked_no_gvisor.name, "mihomo-linux-mipsle-softfloat-v1.19.31.gz");

        let picked_be = find_mihomo_asset_with_variant(&assets, "mips", false)
            .expect("mips big-endian must pick softfloat");
        assert_eq!(picked_be.name, "mihomo-linux-mips-softfloat-v1.19.31.gz");

        // Если в релизе только hardfloat — возвращаем None, а не несовместимый бинарник
        let only_hardfloat = vec![make_asset("mihomo-linux-mipsle-hardfloat-v1.19.31.gz")];
        assert!(find_mihomo_asset_with_variant(&only_hardfloat, "mipsle-softfloat", false).is_none());
        assert!(find_mihomo_asset_with_variant(&only_hardfloat, "mipsle", true).is_none());
    }

    #[test]
    fn regression_12_extract_sha256_from_digest_and_markdown_checksum_variants() {
        let h_upper = "A".repeat(64);
        let h_lower = "a".repeat(64);
        let h_other = "b".repeat(64);

        // 1. asset.digest (sha256:<64hex>, регистронезависимо)
        assert_eq!(
            extract_sha256_from_digest(Some(&format!("SHA256:{h_upper}"))).as_deref(),
            Some(h_lower.as_str())
        );
        assert_eq!(
            extract_sha256_from_digest(Some(&format!("  sha256:{h_lower}  "))).as_deref(),
            Some(h_lower.as_str())
        );
        assert!(extract_sha256_from_digest(Some("md5:1234")).is_none());
        assert!(extract_sha256_from_digest(Some("sha256:short")).is_none());
        assert!(extract_sha256_from_digest(None).is_none());

        // 2. Markdown-таблица с бэктиками
        let md_table = format!(
            "| File | SHA256 |\n|---|---|\n| `mihomo-linux-amd64-v1.19.0.gz` | `{h_other}` |\n| `mihomo-linux-arm64-v1.19.0.gz` | `{h_upper}` |\n"
        );
        assert_eq!(
            extract_hash_from_checksum_text(&md_table, "mihomo-linux-arm64-v1.19.0.gz").as_deref(),
            Some(h_lower.as_str())
        );

        // 3. Формат `name: hex` и бэктики
        let colon_fmt = format!("- `mihomo-linux-arm64-v1.19.0.gz`: `{h_upper}`\n");
        assert_eq!(
            extract_hash_from_checksum_text(&colon_fmt, "mihomo-linux-arm64-v1.19.0.gz").as_deref(),
            Some(h_lower.as_str())
        );

        // 4. Не путаем `file.gz` с `file.gz.sha256`
        let similar_names = format!("{h_other}  mihomo-linux-arm64-v1.19.0.gz.sha256\n");
        assert!(extract_hash_from_checksum_text(&similar_names, "mihomo-linux-arm64-v1.19.0.gz").is_none());

        // 5. Отбор checksum-ассетов (лимит 4 и приоритет точного имени)
        let mk = |name: &str| MihomoReleaseAsset {
            name: name.into(),
            browser_download_url: format!("https://github.com/MetaCubeX/mihomo/releases/download/v1/{name}"),
            size: 100,
            digest: None,
        };
        let assets = vec![
            mk("mihomo-linux-arm64-v1.gz"),
            mk("SHA256SUMS"),
            mk("checksums.txt"),
            mk("extra1.sha256"),
            mk("extra2.sha256"),
            mk("mihomo-linux-arm64-v1.gz.sha256"),
        ];
        let picked = select_checksum_assets(&assets, "mihomo-linux-arm64-v1.gz");
        assert_eq!(picked.len(), 4);
        assert_eq!(picked[0].name, "mihomo-linux-arm64-v1.gz.sha256");
    }

    #[tokio::test]
    async fn regression_12_resolve_release_asset_sha256_priority_and_fail_closed() {
        let digest_hash = "1".repeat(64);
        let body_hash = "2".repeat(64);
        let target = "mihomo-linux-arm64-v1.19.10.gz";

        // 1. Приоритет asset.digest выше release.body
        let asset_with_digest = MihomoReleaseAsset {
            name: target.into(),
            browser_download_url: format!("https://github.com/MetaCubeX/mihomo/releases/download/v1.19.10/{target}"),
            size: 1024,
            digest: Some(format!("sha256:{digest_hash}")),
        };
        let rel = MihomoRelease {
            tag_name: "v1.19.10".into(),
            name: None,
            published_at: None,
            prerelease: false,
            body: format!("| `{target}` | `{body_hash}` |"),
            assets: vec![asset_with_digest.clone()],
        };
        let (resolved, src) = resolve_release_asset_sha256(Some(&rel), Some(&asset_with_digest), target, None, &[])
            .await
            .expect("digest must resolve");
        assert_eq!(resolved, digest_hash);
        assert!(src.contains("asset.digest"));

        // 2. Fallback на release.body (markdown-таблица) при отсутствии digest
        let asset_no_digest = MihomoReleaseAsset { digest: None, ..asset_with_digest.clone() };
        let rel_body_only = MihomoRelease {
            assets: vec![asset_no_digest.clone()],
            ..rel.clone()
        };
        let (resolved_body, src_body) =
            resolve_release_asset_sha256(Some(&rel_body_only), Some(&asset_no_digest), target, None, &[])
                .await
                .expect("body markdown must resolve");
        assert_eq!(resolved_body, body_hash);
        assert!(src_body.contains("release.body"));

        // 3. Fail-closed при отсутствии хеша во всех источниках (с перечислением проверенных источников)
        let rel_empty = MihomoRelease {
            body: "No checksums here".into(),
            assets: vec![asset_no_digest.clone()],
            ..rel
        };
        let err = resolve_release_asset_sha256(Some(&rel_empty), Some(&asset_no_digest), target, None, &[])
            .await
            .expect_err("missing sha256 must fail closed");
        assert!(err.contains("asset.digest"));
        assert!(err.contains("release.body"));

        // 4. Несовпадение хеша отклоняется verify_core_checksum
        assert!(verify_core_checksum(Some(&digest_hash), &body_hash).is_err());
        assert!(verify_core_checksum(None, &body_hash).is_err());
    }
}
