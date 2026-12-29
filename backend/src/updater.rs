// Самообновление панели: проверка релиза на GitHub + установка бинаря.
mod checksum;
mod version;

pub use checksum::*;
pub use version::*;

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

/// Максимальный размер скачиваемого бинарника обновления (40 МиБ).
pub const MAX_UPDATER_DOWNLOAD_BYTES: u64 = 40 * 1024 * 1024;
/// Максимальный размер распакованного ядра Mihomo (64 МиБ, защита от gzip-бомбы).
pub const MAX_MIHOMO_DECOMPRESSED_BYTES: u64 = 64 * 1024 * 1024;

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

/// Скачивает тело ответа порциями с контролем «зависания» и жёстким лимитом `max_bytes`.
pub async fn fetch_body_bounded(
    client: &reqwest::Client,
    url: &str,
    limits: DownloadLimits,
    max_bytes: u64,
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
    if let Some(t) = total {
        if t > max_bytes {
            return Err(format!(
                "размер файла ({t} байт) превышает допустимый лимит ({max_bytes} байт)"
            ));
        }
    }
    let mut body: Vec<u8> = Vec::with_capacity(total.unwrap_or(0).min(max_bytes).min(64 << 20) as usize);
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
                if (body.len() as u64).saturating_add(chunk.len() as u64) > max_bytes {
                    return Err(format!(
                        "размер загрузки превысил допустимый лимит ({max_bytes} байт)"
                    ));
                }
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

/// Скачивает тело ответа порциями с контролем «зависания» вместо общего таймаута (лимит `MAX_UPDATER_DOWNLOAD_BYTES`).
pub async fn fetch_body(
    client: &reqwest::Client,
    url: &str,
    limits: DownloadLimits,
    progress: DownloadProgress<'_>,
) -> Result<Vec<u8>, String> {
    fetch_body_bounded(client, url, limits, MAX_UPDATER_DOWNLOAD_BYTES, progress).await
}

#[derive(Debug)]
struct StreamedFileResult {
    total_bytes: usize,
    header: [u8; 20],
    sha256_hex: String,
}

/// Потоково скачивает файл на диск с контролем response/stall/total таймаутов, лимитом `max_bytes` и вычислением SHA-256.
async fn stream_url_to_file_bounded(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    limits: DownloadLimits,
    max_bytes: u64,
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
    if let Some(t) = expected_len {
        if t > max_bytes {
            return Err(format!(
                "размер файла ({t} байт) превышает допустимый лимит ({max_bytes} байт)"
            ));
        }
    }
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
                if (total_bytes as u64).saturating_add(chunk.len() as u64) > max_bytes {
                    drop(file);
                    return cleanup_err(
                        format!(
                            "размер загрузки превысил допустимый лимит ({max_bytes} байт)"
                        ),
                        dest,
                    )
                    .await;
                }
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

async fn stream_url_to_file(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    limits: DownloadLimits,
) -> Result<StreamedFileResult, String> {
    stream_url_to_file_bounded(client, url, dest, limits, MAX_UPDATER_DOWNLOAD_BYTES).await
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

/// Безопасное POSIX single-quote экранирование строки для вставки в shell-скрипт.
pub fn shell_single_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// Генерирует атомарный скрипт обновления для `flash_safe_mode` (RAM + UBIFS) с заданным портом healthcheck:
/// 1) проверяет наличие непустого `$NEW` ДО остановки процесса и удаления `$BIN`,
/// 2) останавливает запущенный процесс (освобождает orphan inode на UBIFS),
/// 3) удаляет старый бинарник и копирует новый из `/tmp` с `chmod 755` и `sync`,
/// 4) сохраняет `$BAK`, если откат завершился ошибкой (не затирает последний шанс восстановления),
/// 5) обновляет `create-init`, запускает сервис и ждёт здоровья на указанном `port`.
pub fn build_flash_safe_update_script_for_port(
    bin_path: &str,
    new_bin: &str,
    bak_bin: &str,
    init_script: &str,
    port: u16,
) -> String {
    let bin_q = shell_single_quote(bin_path);
    let new_q = shell_single_quote(new_bin);
    let bak_q = shell_single_quote(bak_bin);
    let init_q = shell_single_quote(init_script);
    let safe_port = if port == 0 { 1001 } else { port };
    format!(
        r#"#!/bin/sh
set -u
BIN={bin_q}
NEW={new_q}
BAK={bak_q}
INIT={init_q}
PORT={safe_port}

cleanup() {{
  rm -f "$NEW" "$BAK" "$0" 2>/dev/null || true
}}

if [ ! -s "$NEW" ]; then
  echo "[UPDATE] Abort: staging binary $NEW is missing or empty" >&2
  exit 1
fi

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
if ! cp "$NEW" "$BIN" || ! chmod 755 "$BIN" || [ ! -s "$BIN" ]; then
  rm -f "$BIN"
  if [ -s "$BAK" ] && cp "$BAK" "$BIN" && chmod 755 "$BIN" && [ -s "$BIN" ]; then
    sync
    [ -x "$INIT" ] && sh "$INIT" start >/dev/null 2>&1 || true
    cleanup
  else
    sync
    echo "[UPDATE] CRITICAL: rollback copy from $BAK failed; preserving $BAK and $NEW" >&2
  fi
  exit 1
fi
sync

"$BIN" -p "$PORT" create-init >/dev/null 2>&1 || true
if [ -x "$INIT" ]; then
  sh "$INIT" start >/dev/null 2>&1 || true
else
  nohup "$BIN" -p "$PORT" >/tmp/xkeen-route/xkeen-route.log 2>&1 &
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
  if wget -q -O /dev/null --timeout=2 "http://127.0.0.1:$PORT/api/health" >/dev/null 2>&1; then
    http_ok=1
  elif nc -z 127.0.0.1 "$PORT" >/dev/null 2>&1; then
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
  if [ -s "$BAK" ] && cp "$BAK" "$BIN" && chmod 755 "$BIN" && [ -s "$BIN" ]; then
    sync
    [ -x "$INIT" ] && sh "$INIT" start >/dev/null 2>&1 || true
  else
    sync
    echo "[UPDATE] CRITICAL: healthcheck rollback from $BAK failed; preserving $BAK and $NEW" >&2
    exit 1
  fi
fi

cleanup
exit 0
"#
    )
}

/// Возвращает приватный каталог обновления (`runtime_tmp_dir()/update`) с правами `0o700`.
fn flash_safe_update_dir() -> Result<PathBuf, String> {
    let dir = crate::system::runtime_tmp_dir().join("update");
    ensure_private_dir_sync(&dir)
        .map_err(|e| format!("Не удалось создать приватный каталог обновления {}: {e}", dir.display()))?;
    Ok(dir)
}

/// Копирует `src` в `dst` через приватный файл (`O_NOFOLLOW | create_new`), вызывает `sync_all()` и выставляет права `mode`.
async fn copy_file_private_synced(src: &Path, dst: &Path, _mode: u32) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    let mut reader = tokio::fs::File::open(src)
        .await
        .map_err(|e| format!("Открытие {}: {e}", src.display()))?;
    let mut writer = open_private_staging_file(dst)
        .await
        .map_err(|e| format!("Создание {}: {e}", dst.display()))?;
    if let Err(e) = tokio::io::copy(&mut reader, &mut writer).await {
        drop(writer);
        let _ = tokio::fs::remove_file(dst).await;
        return Err(format!("Копирование в {}: {e}", dst.display()));
    }
    if let Err(e) = writer.flush().await {
        drop(writer);
        let _ = tokio::fs::remove_file(dst).await;
        return Err(format!("Flush {}: {e}", dst.display()));
    }
    if let Err(e) = writer.sync_all().await {
        drop(writer);
        let _ = tokio::fs::remove_file(dst).await;
        return Err(format!("sync_all {}: {e}", dst.display()));
    }
    drop(writer);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(dst, std::fs::Permissions::from_mode(_mode))
            .await
            .map_err(|e| format!("chmod {}: {e}", dst.display()))?;
    }
    Ok(())
}

/// Записывает скрипт в приватный файл (`O_NOFOLLOW | create_new`), вызывает `sync_all()` и выставляет `0o700`.
async fn write_private_script_synced(dst: &Path, body: &str) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    let mut f = open_private_staging_file(dst)
        .await
        .map_err(|e| format!("Создание скрипта {}: {e}", dst.display()))?;
    if let Err(e) = f.write_all(body.as_bytes()).await {
        drop(f);
        let _ = tokio::fs::remove_file(dst).await;
        return Err(format!("Запись скрипта {}: {e}", dst.display()));
    }
    if let Err(e) = f.sync_all().await {
        drop(f);
        let _ = tokio::fs::remove_file(dst).await;
        return Err(format!("sync_all скрипта {}: {e}", dst.display()));
    }
    drop(f);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(dst, std::fs::Permissions::from_mode(0o700))
            .await
            .map_err(|e| format!("chmod скрипта {}: {e}", dst.display()))?;
    }
    Ok(())
}

/// Синхронизирует родительский каталог на Unix (`fsync` на fd директории) для устойчивости `rename` к потере питания.
fn sync_parent_dir_best_effort(path: &Path) {
    #[cfg(unix)]
    {
        if let Some(parent) = path.parent() {
            if let Ok(dir) = std::fs::File::open(parent) {
                let _ = dir.sync_all();
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

/// Потоково распаковывает `.gz` в приватный файл с жёстким лимитом `max_bytes` (защита от gzip-бомбы).
pub(crate) fn decompress_gzip_file_bounded(
    gz_path: &Path,
    out_path: &Path,
    max_bytes: u64,
) -> Result<u64, String> {
    use std::io::{Read, Write};
    let gz_file = std::fs::File::open(gz_path)
        .map_err(|e| format!("Открытие архива {}: {e}", gz_path.display()))?;
    let mut decoder = flate2::read::GzDecoder::new(gz_file);
    let mut out_file = open_private_staging_file_sync(out_path)
        .map_err(|e| format!("Создание {}: {e}", out_path.display()))?;

    let mut buf = [0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let n = match decoder.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                drop(out_file);
                let _ = std::fs::remove_file(out_path);
                return Err(format!("Ошибка распаковки gzip: {e}"));
            }
        };
        total = total.saturating_add(n as u64);
        if total > max_bytes {
            drop(out_file);
            let _ = std::fs::remove_file(out_path);
            return Err(format!(
                "Распакованный архив превысил допустимый лимит ({max_bytes} байт)"
            ));
        }
        if let Err(e) = out_file.write_all(&buf[..n]) {
            drop(out_file);
            let _ = std::fs::remove_file(out_path);
            return Err(format!("Ошибка записи распакованного файла: {e}"));
        }
    }
    if let Err(e) = out_file.sync_all() {
        drop(out_file);
        let _ = std::fs::remove_file(out_path);
        return Err(format!("sync_all распакованного файла: {e}"));
    }
    Ok(total)
}

/// Атомарная замена рабочего бинарника: бэкап `.bak` + staging в той же директории + `sync_all` + `0o755` + `rename` + `fsync(dir)`.
/// При ошибке `rename` НЕ выполняет неатомарный fallback `copy` поверх работающего бинарника (BUG-101).
pub(crate) async fn atomic_replace_binary_synced(
    source_bin: &Path,
    target_bin: &Path,
    bak_bin: &Path,
    staged_dest: &Path,
    before_rename: Option<(&Path, &UpdateGuardState)>,
) -> Result<(), String> {
    if target_bin.exists() {
        copy_file_private_synced(target_bin, bak_bin, 0o755)
            .await
            .map_err(|e| format!("Не удалось создать бэкап {}: {e}", bak_bin.display()))?;
    }

    copy_file_private_synced(source_bin, staged_dest, 0o755)
        .await
        .map_err(|e| format!("Ошибка подготовки staging {}: {e}", staged_dest.display()))?;

    if let Some((marker, state)) = before_rename {
        if let Err(e) = write_update_guard_marker(marker, state) {
            let _ = tokio::fs::remove_file(staged_dest).await;
            return Err(format!("Не удалось записать маркер отката: {e}"));
        }
    }

    if let Err(e) = tokio::fs::rename(staged_dest, target_bin).await {
        let _ = tokio::fs::remove_file(staged_dest).await;
        if let Some((marker, _)) = before_rename {
            clear_update_guard_marker(marker);
        }
        return Err(format!(
            "Ошибка атомарной замены бинарника {} -> {}: {e}",
            staged_dest.display(),
            target_bin.display()
        ));
    }

    let target_owned = target_bin.to_path_buf();
    let _ = tokio::task::spawn_blocking(move || sync_parent_dir_best_effort(&target_owned)).await;
    Ok(())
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
    if !crate::config::is_valid_xkeen_bin_path(&bin_path_str) {
        return Err(format!("Недопустимый путь к исполняемому файлу '{bin_path_str}'"));
    }
    if !crate::config::is_valid_init_script_path(&init_script_str) {
        return Err(format!("Недопустимый путь к init-скрипту '{init_script_str}'"));
    }
    let staged_path_str = staged_path.to_string_lossy();
    if staged_path_str.chars().any(|c| matches!(c, '\0' | '\n' | '\r')) {
        return Err("Недопустимый путь к staging-файлу".into());
    }
    let target_bin = Path::new(&bin_path_str);
    let flash_safe = crate::system::is_flash_safe_mode();
    let active_port = crate::active_panel_port();

    if flash_safe {
        let upd_dir = flash_safe_update_dir()?;
        let nonce = crate::auth::random_hex(8);
        let bak_tmp = upd_dir.join(format!("xkeen-route.{nonce}.bak"));
        if target_bin.exists() {
            copy_file_private_synced(target_bin, &bak_tmp, 0o700)
                .await
                .map_err(|e| format!("Не удалось создать бэкап {}: {e}", bak_tmp.display()))?;
        }
        let guard_marker = update_guard_marker_path(&state.config_path);
        let guard_state = UpdateGuardState {
            version: version.to_string(),
            bin_path: target_bin.to_string_lossy().to_string(),
            bak_path: bak_tmp.to_string_lossy().to_string(),
            init_script: init_script_str.clone(),
            started_at: current_unix_secs(),
            attempts: 0,
        };
        if let Err(e) = write_update_guard_marker(&guard_marker, &guard_state) {
            let _ = tokio::fs::remove_file(&bak_tmp).await;
            return Err(format!("Не удалось записать маркер отката: {e}"));
        }
        let apply_script_path = upd_dir.join(format!("apply-update-{nonce}.sh"));
        #[cfg(unix)]
        let log_path = upd_dir.join("update.log");
        let script_body = build_flash_safe_update_script_for_port(
            &bin_path_str,
            &staged_path_str,
            &bak_tmp.to_string_lossy(),
            &init_script_str,
            active_port,
        );
        if let Err(e) = write_private_script_synced(&apply_script_path, &script_body).await {
            let _ = tokio::fs::remove_file(&bak_tmp).await;
            clear_update_guard_marker(&guard_marker);
            return Err(format!("Не удалось записать скрипт обновления: {e}"));
        }
        #[cfg(unix)]
        {
            let mut child = tokio::process::Command::new("sh")
                .arg("-c")
                .arg("nohup sh \"$1\" >\"$2\" 2>&1 &")
                .arg("_")
                .arg(&apply_script_path)
                .arg(&log_path)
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
    let staged_dest = target_bin.with_extension("staged");
    let guard_marker = update_guard_marker_path(&state.config_path);
    let guard_state = UpdateGuardState {
        version: version.to_string(),
        bin_path: target_bin.to_string_lossy().to_string(),
        bak_path: bak_bin.to_string_lossy().to_string(),
        init_script: init_script_str.clone(),
        started_at: current_unix_secs(),
        attempts: 0,
    };
    atomic_replace_binary_synced(
        staged_path,
        target_bin,
        &bak_bin,
        &staged_dest,
        Some((&guard_marker, &guard_state)),
    )
    .await?;

    let _ = tokio::process::Command::new(target_bin)
        .arg("-p")
        .arg(active_port.to_string())
        .arg("create-init")
        .output()
        .await;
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
pub(crate) async fn check_free_space_mb(path: &Path, min_bytes: u64) -> Result<(), String> {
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

    // Проверка свободного места:
    // В flash_safe_mode (NAND ubifs) требуется >= 25 МБ в /tmp (RAM) и >= 5 МБ в /opt/sbin,
    // т.к. старый файл удаляется после остановки процесса до записи нового.
    // Существующий .bak НЕ удаляем до завершения загрузки и верификации нового артефакта (BR-04).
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

    let nonce = crate::auth::random_hex(8);
    let tmp_dir = if flash_safe {
        match flash_safe_update_dir() {
            Ok(d) => d,
            Err(e) => return api_err(e),
        }
    } else {
        let priv_dir = Path::new("/opt/tmp").join("xkeen-route-staging");
        let _ = ensure_private_dir_sync(&priv_dir);
        priv_dir
    };
    let tmp = tmp_dir.join(format!("xkeen-route.{}.{nonce}.staging", std::process::id()));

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
    let mut expected_sha = extract_hash_from_release_body(&rel.body, chosen_asset);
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
    // В flash_safe_mode (NAND ubifs) используем приватный 0700-каталог и случайные имена файлов,
    // чтобы исключить symlink-атаки в /tmp (BUG-014).
    let target_bin = Path::new(&bin_path_str);
    if flash_safe {
        let bak_tmp = tmp_dir.join(format!("xkeen-route.{nonce}.bak"));
        if target_bin.exists() {
            if let Err(e) = copy_file_private_synced(target_bin, &bak_tmp, 0o700).await {
                let _ = tokio::fs::remove_file(&tmp).await;
                return api_err(format!("Не удалось создать резервную копию {}: {e}", bak_tmp.display()));
            }
        }
        let apply_script_path = tmp_dir.join(format!("apply-update-{nonce}.sh"));
        #[cfg(unix)]
        let log_path = tmp_dir.join("update.log");
        let script_body = build_flash_safe_update_script_for_port(
            &bin_path_str,
            &tmp.to_string_lossy(),
            &bak_tmp.to_string_lossy(),
            &init_script_str,
            crate::active_panel_port(),
        );
        if let Err(e) = write_private_script_synced(&apply_script_path, &script_body).await {
            let _ = tokio::fs::remove_file(&tmp).await;
            let _ = tokio::fs::remove_file(&bak_tmp).await;
            return api_err(format!("Не удалось записать скрипт обновления: {e}"));
        }
        crate::log_i!("[UPDATE] Flash-safe обновление {ver} ({chosen_asset}): запуск фонового скрипта замены");
        #[cfg(unix)]
        {
            let spawn_res = tokio::process::Command::new("sh")
                .arg("-c")
                .arg("nohup sh \"$1\" >\"$2\" 2>&1 &")
                .arg("_")
                .arg(&apply_script_path)
                .arg(&log_path)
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
                    let _ = tokio::fs::remove_file(&apply_script_path).await;
                    return api_err(format!("Не удалось запустить скрипт обновления: {e}"));
                }
            }
        }
        return api_ok(json!({ "installed": ver, "restarting": true, "success": true }));
    }

    let bak_bin_buf = target_bin.with_extension("bak");
    let bak_bin = bak_bin_buf.as_path();
    let staged_dest_buf = target_bin.with_extension("staged");
    let staged_dest = staged_dest_buf.as_path();

    // AUD-29 / BR-03 / BUG-101: sync_all() для .bak и .staged, запись update-guard.json ДО rename, без fallback copy.
    let guard_marker = update_guard_marker_path(&state.config_path);
    let guard_state = UpdateGuardState {
        version: ver.clone(),
        bin_path: target_bin.to_string_lossy().to_string(),
        bak_path: bak_bin.to_string_lossy().to_string(),
        init_script: init_script_str.clone(),
        started_at: current_unix_secs(),
        attempts: 0,
    };
    let replace_res = atomic_replace_binary_synced(
        &tmp,
        target_bin,
        bak_bin,
        staged_dest,
        Some((&guard_marker, &guard_state)),
    )
    .await;
    let _ = tokio::fs::remove_file(&tmp).await;
    if let Err(e) = replace_res {
        crate::log_e!("[UPDATE] Ошибка установки обновления панели: {e}");
        return api_err(e);
    }

    // Новый бинарник может содержать исправленный шаблон S99xkeen-route. Регенерируем
    // init-скрипт до перезапуска, чтобы UI-обновление исправляло автозапуск без запуска setup.sh.
    match tokio::process::Command::new(target_bin)
        .arg("-p")
        .arg(crate::active_panel_port().to_string())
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

        // 3. Приоритет 3: описание релиза release.body (BR-14 / BUG-015: запрещаем bare single-hash без имени файла)
        if let Some(hash) = extract_hash_from_release_body(&r.body, target_filename) {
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
                        if (total_bytes as u64).saturating_add(chunk.len() as u64) > MAX_UPDATER_DOWNLOAD_BYTES {
                            stream_err = Some(format!(
                                "Архив ядра превысил допустимый лимит ({MAX_UPDATER_DOWNLOAD_BYTES} байт)"
                            ));
                            break;
                        }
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
                let _ = tokio::fs::remove_file(&gz_path).await;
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

    // Потоковая распаковка .gz в Rust с жёстким лимитом размера (защита от gzip-бомбы, BUG-111)
    let gz_src = gz_path.clone();
    let bin_dst = bin_path.clone();
    let decompress_res = tokio::task::spawn_blocking(move || {
        decompress_gzip_file_bounded(&gz_src, &bin_dst, MAX_MIHOMO_DECOMPRESSED_BYTES)
    })
    .await;
    let _ = tokio::fs::remove_file(&gz_path).await;

    match decompress_res {
        Ok(Ok(_)) if bin_path.exists() => {}
        Ok(Err(e)) => {
            let _ = tokio::fs::remove_file(&bin_path).await;
            return api_err(format!("Ошибка распаковки архива ядра Mihomo: {e}"));
        }
        _ => {
            let _ = tokio::fs::remove_file(&bin_path).await;
            return api_err("Ошибка распаковки архива ядра Mihomo");
        }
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

    // Бэкап и атомарная замена mihomo (через .new в той же директории с sync_all и без fallback copy, BUG-101)
    let target_bin = Path::new(target_bin_str);
    let staged_bin_buf = target_bin.with_extension("new");
    let bak_bin_buf = target_bin.with_extension("bak");
    let staged_bin = staged_bin_buf.as_path();
    let bak_bin = bak_bin_buf.as_path();

    let replace_res = atomic_replace_binary_synced(&bin_path, target_bin, bak_bin, staged_bin, None).await;
    let _ = tokio::fs::remove_file(&bin_path).await;
    if let Err(e) = replace_res {
        return api_err(e);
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
pub fn build_flash_safe_update_script(
    bin_path: &str,
    new_bin: &str,
    bak_bin: &str,
    init_script: &str,
) -> String {
    build_flash_safe_update_script_for_port(bin_path, new_bin, bak_bin, init_script, 1001)
}

#[cfg(test)]
mod tests;
