use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};
use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, watch, Mutex, RwLock};
use super::*;

// ---------- Менеджер процесса ----------

/// Запущенный надзор: канал остановки и задача, завершения которой ждём при остановке.
struct Supervisor {
    stop_tx: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

struct ClientLogTasks(Vec<tokio::task::JoinHandle<()>>);

impl ClientLogTasks {
    /// Дожидается EOF stdout/stderr (до `timeout`), чтобы не потерять финальный `FATAL_AUTH`/`FATAL_PROTOCOL`,
    /// и только затем прерывает оставшиеся задачи.
    async fn drain_or_stop(&mut self, timeout: Duration) {
        let tasks = std::mem::take(&mut self.0);
        if tasks.is_empty() {
            return;
        }
        let mut handles = Vec::with_capacity(tasks.len());
        let deadline = tokio::time::Instant::now() + timeout;
        for mut task in tasks {
            let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
            if rem.is_zero() {
                task.abort();
                let _ = task.await;
            } else if tokio::time::timeout(rem, &mut task).await.is_err() {
                task.abort();
                handles.push(task);
            }
        }
        for task in handles {
            let _ = task.await;
        }
    }

    async fn stop(&mut self) {
        for task in &self.0 { task.abort(); }
        for task in self.0.drain(..) { let _ = task.await; }
    }
}

impl Drop for ClientLogTasks {
    fn drop(&mut self) {
        for task in &self.0 { task.abort(); }
    }
}

struct FdHandoff {
    cancel: Arc<std::sync::atomic::AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum HandoffDecision { Wait, Start, Restart }

pub(super) fn handoff_decision(configured: bool, attached: bool, task_running: bool, failures: u8, retry_ready: bool) -> HandoffDecision {
    if !configured || attached || task_running { return HandoffDecision::Wait; }
    if failures >= 3 { return HandoffDecision::Restart; }
    if retry_ready { HandoffDecision::Start } else { HandoffDecision::Wait }
}

struct HandoffRecovery {
    configured: bool,
    failures: u8,
    retry_at: Instant,
}

impl HandoffRecovery {
    fn new() -> Self { Self { configured: false, failures: 0, retry_at: Instant::now() } }
    fn failed(&mut self) {
        self.failures = self.failures.saturating_add(1);
        self.retry_at = Instant::now() + Duration::from_secs(1 << self.failures.min(3));
    }
}

impl FdHandoff {
    async fn stop(mut self) {
        self.cancel.store(true, std::sync::atomic::Ordering::Release);
        let _ = tokio::time::timeout(Duration::from_secs(5), &mut self.task).await;
    }
}

impl Drop for FdHandoff {
    fn drop(&mut self) {
        self.cancel.store(true, std::sync::atomic::Ordering::Release);
    }
}


pub struct VkTurnManager {
    pub rt: RwLock<VkTurnRuntime>,
    /// Сериализует изменение VK-настроек целиком — от чтения актуального конфига до перезапуска.
    /// Без этого два сохранения могли применить конфиг в одном порядке, а запустить процессы в другом.
    pub config_update_lock: Mutex<()>,
    /// Сериализует restart/stop целиком: два одновременных перезапуска не могут оставить
    /// «осиротевший» надзор и второй клиент.
    op_lock: Mutex<Option<Supervisor>>,
    /// Путь к бинарнику клиента (в тестах подменяется).
    core_path: std::path::PathBuf,
    /// Число живых задач надзора — для диагностики и анти-регрессионного теста гонки перезапусков.
    active_supervisors: Arc<std::sync::atomic::AtomicUsize>,
    /// Фоновая установка ядра: скачивание идёт дольше таймаута запроса веб-панели (30 с).
    pub install: Arc<std::sync::Mutex<CoreInstall>>,
    /// Канал отправки горячих команд (`WAN_MARKS|...`, `SCALE_WORKERS|...`) в stdin живого csqtt-client.
    stdin_tx: Mutex<Option<mpsc::UnboundedSender<String>>>,
    /// Актуальная строка `--wan-marks` для передачи при старте/перезапуске клиента.
    wan_marks_spec: Mutex<String>,
    /// Был ли текущий процесс csqtt-client запущен с флагом `--wan-marks`.
    started_with_wan_marks: std::sync::atomic::AtomicBool,
    /// Кэш проверки SHA-256 бинарника ядра: ((размер, mtime_secs), совпал_ли_хеш).
    core_sha256_cache: std::sync::Mutex<Option<((u64, u64), bool)>>,
    /// Переопределение эталонного тега и SHA-256 ядра csqtt-client, установленного через Fleet OTA.
    fleet_core_override: std::sync::Mutex<Option<(String, String)>>,
}

/// Состояние фоновой установки ядра для статуса VK-туннеля.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct CoreInstall {
    pub running: bool,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub error: Option<String>,
}

/// Учитывает живую задачу надзора: +1 при создании, −1 при любом выходе (в том числе при abort,
/// даже если задача ни разу не успела выполниться — guard живёт внутри future и падает вместе с ним).
struct SupervisorGuard(Arc<std::sync::atomic::AtomicUsize>);
impl SupervisorGuard {
    fn new(counter: &Arc<std::sync::atomic::AtomicUsize>) -> Self {
        counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Self(counter.clone())
    }
}
impl Drop for SupervisorGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Состояния, которые объясняют паузу пользователю и не должны затираться на «Переподключаюсь».
pub fn keeps_phase_during_backoff(phase: VkTurnPhase) -> bool {
    is_sticky(phase)
}

/// Что делать после завершения клиента.
#[derive(Debug, PartialEq)]
pub struct ExitDecision {
    pub wait: Duration,
    pub notice: Option<&'static str>,
}

const LONG_PAUSE: Duration = Duration::from_secs(600);
pub const CIRCUIT_BREAKER_WINDOW_SECS: u64 = 900;
pub const CIRCUIT_BREAKER_PAUSE_SECS: u64 = 1800;
pub const CIRCUIT_BREAKER_AUTH_THRESHOLD: usize = 3;
pub const CIRCUIT_BREAKER_FLAP_THRESHOLD: usize = 5;
pub const IDLE_WORKERS: u32 = 4;
pub const IDLE_TRAFFIC_THRESHOLD_30S: u64 = 10_240;
pub const IDLE_TICKS_REQUIRED: u32 = 6;
pub const TCP_TO_UDP_RECOVERY_IDLE_SECS: u64 = 2 * 3600;
pub const TCP_TO_UDP_RECOVERY_MAX_SECS: u64 = 4 * 3600;
pub const TCP_SHAPING_THRESHOLD_BPS: u64 = 375_000; // ~3 Мбит/с
pub const CLIENT_RSS_LIMIT_KB: u64 = 128 * 1024; // 128 МБ

pub fn active_calls_file_for(flash_safe: bool) -> std::path::PathBuf {
    work_dir_for(flash_safe).join("active_calls.json")
}

pub fn active_calls_file() -> std::path::PathBuf {
    active_calls_file_for(crate::system::is_flash_protected_storage())
}

pub fn load_active_call_ids(path: &std::path::Path) -> Vec<String> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<String>>(&raw)
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn save_active_call_ids(path: &std::path::Path, call_ids: &[String]) {
    if call_ids.is_empty() {
        let _ = std::fs::remove_file(path);
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string(call_ids) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

/// Circuit-breaker защиты аккаунта VK и защиты от бесконечного флаппинга рестартов.
#[derive(Debug, Clone, Default)]
pub struct AccountSafetyBreaker {
    auth_failures: VecDeque<Instant>,
    flapping_restarts: VecDeque<Instant>,
}

impl AccountSafetyBreaker {
    fn prune(queue: &mut VecDeque<Instant>, now: Instant) {
        let window = Duration::from_secs(CIRCUIT_BREAKER_WINDOW_SECS);
        while let Some(&front) = queue.front() {
            if now.saturating_duration_since(front) > window {
                queue.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn record_auth_failure(&mut self, now: Instant) -> Option<Duration> {
        Self::prune(&mut self.auth_failures, now);
        self.auth_failures.push_back(now);
        if self.auth_failures.len() >= CIRCUIT_BREAKER_AUTH_THRESHOLD {
            self.auth_failures.clear();
            Some(Duration::from_secs(CIRCUIT_BREAKER_PAUSE_SECS))
        } else {
            None
        }
    }

    pub fn record_flapping(&mut self, now: Instant) -> Option<Duration> {
        Self::prune(&mut self.flapping_restarts, now);
        self.flapping_restarts.push_back(now);
        if self.flapping_restarts.len() >= CIRCUIT_BREAKER_FLAP_THRESHOLD {
            self.flapping_restarts.clear();
            Some(Duration::from_secs(CIRCUIT_BREAKER_PAUSE_SECS))
        } else {
            None
        }
    }

    pub fn record_stable_run(&mut self, ran_for: Duration) {
        if ran_for > Duration::from_secs(300) {
            self.auth_failures.clear();
            self.flapping_restarts.clear();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleScaleAction {
    None,
    ScaleDown(u32),
    Restore(u32),
}

#[derive(Debug, Clone, Default)]
pub struct IdleScaleTracker {
    pub low_traffic_ticks: u32,
    pub scaled_down: bool,
}

impl IdleScaleTracker {
    pub fn observe(
        &mut self,
        enabled: bool,
        configured_workers: u32,
        traffic_delta_bytes: u64,
        live_bps: u64,
    ) -> IdleScaleAction {
        if !enabled || configured_workers <= IDLE_WORKERS {
            self.low_traffic_ticks = 0;
            if self.scaled_down {
                self.scaled_down = false;
                return IdleScaleAction::Restore(configured_workers.max(1));
            }
            return IdleScaleAction::None;
        }
        if traffic_delta_bytes >= IDLE_TRAFFIC_THRESHOLD_30S || live_bps >= 4_096 {
            self.low_traffic_ticks = 0;
            if self.scaled_down {
                self.scaled_down = false;
                return IdleScaleAction::Restore(configured_workers);
            }
            return IdleScaleAction::None;
        }
        self.low_traffic_ticks = self.low_traffic_ticks.saturating_add(1);
        if !self.scaled_down && self.low_traffic_ticks >= IDLE_TICKS_REQUIRED {
            self.scaled_down = true;
            return IdleScaleAction::ScaleDown(IDLE_WORKERS);
        }
        IdleScaleAction::None
    }

    pub fn reset(&mut self) {
        self.low_traffic_ticks = 0;
        self.scaled_down = false;
    }
}

pub fn should_probe_udp_recovery(
    turn_transport: &str,
    active_transport: &str,
    switched_at: Option<Instant>,
    is_idle: bool,
    now: Instant,
) -> bool {
    if !turn_transport.trim().eq_ignore_ascii_case("auto") || active_transport != "tcp" {
        return false;
    }
    let Some(since) = switched_at else {
        return false;
    };
    let elapsed = now.saturating_duration_since(since);
    elapsed >= Duration::from_secs(TCP_TO_UDP_RECOVERY_MAX_SECS)
        || (is_idle && elapsed >= Duration::from_secs(TCP_TO_UDP_RECOVERY_IDLE_SECS))
}

pub fn parse_proc_status_vm_rss_kb(content: &str) -> Option<u64> {
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let num = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<u64>().ok());
            if num.is_some() {
                return num;
            }
        }
    }
    None
}

pub fn read_pid_vm_rss_kb(pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let raw = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        parse_proc_status_vm_rss_kb(&raw)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        None
    }
}

/// Чистая функция решения после выхода клиента (покрыта тестами).
/// Все ссылки клиент использует одновременно, поэтому переключать нечего: при окончательной
/// ошибке — длинная пауза, чтобы не долбить ВК и сервер. Уведомление — один раз на серию сбоев.
pub fn decide_after_exit(
    phase: VkTurnPhase,
    ran_for: Duration,
    backoff: &mut Duration,
    last_notice: &mut Option<VkTurnPhase>,
) -> ExitDecision {
    // Долгая успешная работа — новая серия: сбрасываем паузу и «уже предупреждали».
    if ran_for > Duration::from_secs(300) {
        *backoff = Duration::from_secs(5);
        *last_notice = None;
    }
    let mut notice_once = |p: VkTurnPhase, text: &'static str| -> Option<&'static str> {
        if *last_notice == Some(p) {
            None
        } else {
            *last_notice = Some(p);
            Some(text)
        }
    };
    match phase {
        VkTurnPhase::CaptchaRequired => ExitDecision {
            wait: LONG_PAUSE,
            notice: notice_once(phase, "📞 VK-туннель: ВК запросил капчу, автоматически пройти не удалось. Повторяю попытки раз в 10 минут."),
        },
        VkTurnPhase::LinkInvalid => ExitDecision {
            wait: LONG_PAUSE,
            notice: notice_once(phase, "📞 VK-туннель: ссылка на звонок ВК не работает. Добавьте новую ссылку в панели."),
        },
        VkTurnPhase::AuthFailed => ExitDecision {
            wait: LONG_PAUSE,
            notice: notice_once(phase, "📞 VK-туннель: сервер на VPS отклонил пароль подключения. Проверьте пароль в панели."),
        },
        VkTurnPhase::AuthRequired => ExitDecision {
            wait: LONG_PAUSE,
            notice: notice_once(phase, "📞 VK-туннель: требуется повторный вход в аккаунт VK (вкладка «Авторизация VK»). Трафик БС держится на резервном VPN."),
        },
        _ => {
            if ran_for <= Duration::from_secs(300) {
                *backoff = (*backoff * 2).min(Duration::from_secs(120));
            }
            ExitDecision { wait: *backoff, notice: None }
        }
    }
}

impl VkTurnManager {
    pub fn new() -> Arc<Self> {
        Self::with_core_path(CORE_PATH)
    }

    pub fn with_core_path(path: impl Into<std::path::PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            rt: RwLock::new(VkTurnRuntime::default()),
            config_update_lock: Mutex::new(()),
            op_lock: Mutex::new(None),
            core_path: path.into(),
            active_supervisors: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            install: Arc::new(std::sync::Mutex::new(CoreInstall::default())),
            stdin_tx: Mutex::new(None),
            wan_marks_spec: Mutex::new(String::new()),
            started_with_wan_marks: std::sync::atomic::AtomicBool::new(false),
            core_sha256_cache: std::sync::Mutex::new(None),
            fleet_core_override: std::sync::Mutex::new(None),
        })
    }

    /// Задаёт эталонный тег и SHA-256 ядра csqtt-client, установленного через Fleet OTA.
    pub fn set_fleet_core_override(&self, core_tag: String, sha256: String) {
        if let Ok(mut g) = self.fleet_core_override.lock() {
            *g = Some((core_tag, sha256.trim().to_ascii_lowercase()));
        }
        self.invalidate_core_hash_cache();
    }

    /// Сбрасывает переопределение Fleet-ядра (возврат к встроенному эталону).
    pub fn clear_fleet_core_override(&self) {
        if let Ok(mut g) = self.fleet_core_override.lock() {
            *g = None;
        }
        self.invalidate_core_hash_cache();
    }

    /// Возвращает ожидаемый SHA-256 ядра: сначала Fleet-эталон, иначе встроенный `CORE_SHA256`.
    pub fn expected_core_sha256_for(&self) -> Option<String> {
        if let Ok(g) = self.fleet_core_override.lock() {
            if let Some((_, ref sha)) = *g {
                if !sha.is_empty() {
                    return Some(sha.clone());
                }
            }
        }
        Self::expected_core_sha256().map(str::to_string)
    }

    /// Возвращает отображаемый тег активного ядра: сначала Fleet-эталон, иначе `CORE_TAG`.
    pub fn active_core_tag(&self) -> String {
        if let Ok(g) = self.fleet_core_override.lock() {
            if let Some((ref tag, _)) = *g {
                if !tag.trim().is_empty() {
                    return tag.clone();
                }
            }
        }
        CORE_TAG.to_string()
    }

    pub async fn send_wan_marks(&self, spec: &str) {
        *self.wan_marks_spec.lock().await = spec.to_string();
        if let Some(tx) = self.stdin_tx.lock().await.as_ref() {
            let _ = tx.send(format!("WAN_MARKS|{spec}\n"));
        }
    }

    pub async fn needs_wan_marks_restart(&self) -> bool {
        self.stdin_tx.lock().await.is_some()
            && !self
                .started_with_wan_marks
                .load(std::sync::atomic::Ordering::SeqCst)
            && !self.install_state().running
    }

    pub async fn sync_wan_marks(&self, spec: &str, state: &crate::AppState) {
        *self.wan_marks_spec.lock().await = spec.to_string();
        let is_running = self.stdin_tx.lock().await.is_some();
        if spec.is_empty() {
            if let Some(tx) = self.stdin_tx.lock().await.as_ref() {
                let _ = tx.send("WAN_MARKS|\n".to_string());
            }
            return;
        }
        if !is_running {
            return;
        }
        if self
            .started_with_wan_marks
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            if let Some(tx) = self.stdin_tx.lock().await.as_ref() {
                let _ = tx.send(format!("WAN_MARKS|{spec}\n"));
            }
            return;
        }

        if self.core_update_required() {
            crate::log_w!("[VK-туннель] Ядро csqtt устарело (нет поддержки Multi-WAN) — запускаем автообновление");
            if self.begin_install() {
                let st = state.clone();
                tokio::spawn(async move {
                    let result = install_core(&st).await;
                    match &result {
                        Ok(msg) => crate::log_i!("[VK-туннель] {msg}"),
                        Err(e) => crate::log_w!("[VK-туннель] Автообновление ядра не удалось: {e}"),
                    }
                    if result.is_ok() {
                        let _update_guard = st.vkturn.config_update_lock.lock().await;
                        let cfg = st.config.read().await.vkturn.clone();
                        if cfg.enabled {
                            st.vkturn.restart(cfg, st.clone()).await;
                        }
                    }
                    st.vkturn.finish_install(&result);
                });
            }
            return;
        }

        crate::log_i!("[VK-туннель] Однократный перезапуск csqtt-client для активации --wan-marks");
        let _update_guard = state.vkturn.config_update_lock.lock().await;
        let cfg = state.config.read().await.vkturn.clone();
        if cfg.enabled {
            state.vkturn.restart(cfg, state.clone()).await;
        }
    }

    pub async fn send_scale_workers(&self, workers: usize) {
        if let Some(tx) = self.stdin_tx.lock().await.as_ref() {
            let _ = tx.send(format!("SCALE_WORKERS|{workers}\n"));
        }
    }

    pub fn install_state(&self) -> CoreInstall {
        self.install.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Помечает начало установки. `false` — установка уже идёт (повторное нажатие не запускает вторую).
    pub fn begin_install(&self) -> bool {
        let Ok(mut g) = self.install.lock() else { return false };
        if g.running {
            return false;
        }
        *g = CoreInstall { running: true, ..Default::default() };
        true
    }

    pub fn finish_install(&self, result: &Result<String, String>) {
        if let Ok(mut g) = self.install.lock() {
            g.running = false;
            g.error = result.as_ref().err().cloned();
        }
    }

    pub fn active_supervisors(&self) -> usize {
        self.active_supervisors.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn core_installed() -> bool {
        let p = std::path::Path::new(CORE_PATH);
        if !p.is_file() {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            return std::fs::metadata(p).map(|m| m.permissions().mode() & 0o111 != 0).unwrap_or(false);
        }
        #[cfg(not(unix))]
        {
            true
        }
    }

    pub fn expected_core_sha256() -> Option<&'static str> {
        let asset = core_asset_for_arch(crate::updater::current_arch())?;
        CORE_SHA256
            .iter()
            .find(|(a, _)| *a == asset)
            .map(|(_, h)| *h)
    }

    pub fn verify_core_file_sha256(path: &std::path::Path, expected_hex: &str) -> bool {
        use sha2::{Digest, Sha256};
        use std::io::Read;

        let Ok(mut file) = std::fs::File::open(path) else {
            return false;
        };
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        loop {
            match file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => hasher.update(&buf[..n]),
                Err(_) => return false,
            }
        }
        let actual = format!("{:x}", hasher.finalize());
        actual == expected_hex.trim().to_ascii_lowercase()
    }

    pub fn invalidate_core_hash_cache(&self) {
        if let Ok(mut g) = self.core_sha256_cache.lock() {
            *g = None;
        }
    }

    pub fn core_sha256_matches_expected(&self) -> bool {
        if !self.core_path.is_file() {
            return false;
        }
        let meta = match std::fs::metadata(&self.core_path) {
            Ok(m) => m,
            Err(_) => return false,
        };
        let mtime_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let key = (meta.len(), mtime_secs);
        if let Ok(g) = self.core_sha256_cache.lock() {
            if let Some((cached_key, cached_ok)) = *g {
                if cached_key == key {
                    return cached_ok;
                }
            }
        }
        let ok = match self.expected_core_sha256_for() {
            Some(expected) => Self::verify_core_file_sha256(&self.core_path, &expected),
            None => true,
        };
        if let Ok(mut g) = self.core_sha256_cache.lock() {
            *g = Some((key, ok));
        }
        ok
    }

    pub async fn core_sha256_matches_expected_async(&self) -> bool {
        let Ok(meta) = tokio::fs::metadata(&self.core_path).await else {
            return false;
        };
        if !meta.is_file() {
            return false;
        }
        let mtime_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let key = (meta.len(), mtime_secs);
        if let Ok(g) = self.core_sha256_cache.lock() {
            if let Some((cached_key, cached_ok)) = *g {
                if cached_key == key {
                    return cached_ok;
                }
            }
        }
        let Some(expected) = self.expected_core_sha256_for() else {
            if let Ok(mut g) = self.core_sha256_cache.lock() {
                *g = Some((key, true));
            }
            return true;
        };
        let path = self.core_path.clone();
        let ok = tokio::task::spawn_blocking(move || Self::verify_core_file_sha256(&path, &expected))
            .await
            .unwrap_or(false);
        if let Ok(mut g) = self.core_sha256_cache.lock() {
            *g = Some((key, ok));
        }
        ok
    }

    pub fn core_update_required(&self) -> bool {
        let installed = self.core_path.is_file();
        installed && !self.core_sha256_matches_expected()
    }

    /// Идемпотентно: останавливает текущий процесс и запускает надзор с новым конфигом.
    pub async fn restart(self: &Arc<Self>, cfg: VkTurnConfig, state: crate::AppState) {
        let mut slot = self.op_lock.lock().await;
        self.stop_locked(&mut slot).await;
        // Старые исключения снимаются всегда: адрес VPS мог смениться. Надзор поставит актуальные.
        remove_exemptions().await;
        let is_vk_teams = normalize_vk_auth_mode(&cfg.vk_auth_mode) == "vk_teams";
        let is_auto_js = !is_vk_teams && normalize_vk_hash_mode(&cfg.vk_hash_mode) == "auto_js";
        let has_auth = if is_vk_teams {
            true
        } else if is_auto_js {
            !cfg.vk_js_bootstrap.trim().is_empty() || selected_vk_token(&cfg).is_some()
        } else {
            selected_vk_token(&cfg).is_some() || !call_hashes(&cfg).is_empty()
        };
        if !cfg.enabled || !has_auth || cfg.password.is_empty() || cfg.peer.is_empty() {
            self.rt.write().await.phase = VkTurnPhase::Disabled;
            return;
        }
        if !self.core_path.exists() {
            self.rt.write().await.phase = VkTurnPhase::NotInstalled;
            return;
        }
        kill_stale_from_pidfile().await;
        let (stop_tx, rx) = watch::channel(false);
        let me = self.clone();
        let alive = SupervisorGuard::new(&self.active_supervisors);
        let task = tokio::spawn(async move {
            let _alive = alive;
            me.supervise(cfg, rx, state).await
        });
        *slot = Some(Supervisor { stop_tx, task });
    }

    pub async fn stop(&self) {
        let mut slot = self.op_lock.lock().await;
        self.stop_locked(&mut slot).await;
        remove_exemptions().await;
    }

    /// Останавливает надзор и ЖДЁТ его завершения (процесс клиента убит, TUN закрыт до выхода из функции).
    async fn stop_locked(&self, slot: &mut Option<Supervisor>) {
        self.begin_run().await;
        if let Some(sup) = slot.take() {
            let _ = sup.stop_tx.send(true);
            let mut task = sup.task;
            if tokio::time::timeout(Duration::from_secs(15), &mut task).await.is_err() {
                task.abort();
                crate::log_w!("[VK-туннель] Надзор не завершился за 15 с — прерван принудительно");
            }
        }
        let owned_ip = {
            let rt = self.rt.read().await;
            if rt.tun_configured { rt.tunnel_ip } else { None }
        };
        {
            let _nf_lock = crate::system::acquire_netfilter_lock().await;
            let _ = run_sh_checked(&tun_teardown_script_for_ip(owned_ip)).await;
        }
        let _ = tokio::fs::remove_file(pid_file()).await;
        let mut rt = self.rt.write().await;
        rt.pid = None;
        rt.connected_streams = 0;
        rt.tunnel_ip = None;
        rt.tun_attached = false;
        rt.tun_configured = false;
        rt.turn_ips.clear();
        rt.phase = VkTurnPhase::Disabled;
        rt.last_error = None;
        rt.error_source = None;
        rt.error_reason = None;
    }

    async fn supervise(self: Arc<Self>, cfg: VkTurnConfig, mut stop_rx: watch::Receiver<bool>, state: crate::AppState) {
        let mut backoff = Duration::from_secs(5);
        let mut last_notice: Option<VkTurnPhase> = None;
        let mut active_transport: &'static str = if cfg.turn_transport.eq_ignore_ascii_case("tcp") { "tcp" } else { "udp" };
        let wd = work_dir();
        let pf = pid_file();
        let _ = tokio::fs::create_dir_all(&wd).await;

        // TUN живёт, пока жив надзор: перезапуски клиента получают тот же интерфейс.
        let tun = loop {
            match TunHandle::create() {
                Ok(t) => break t,
                Err(e) => {
                    self.set_error(VkTurnPhase::Crashed, e).await;
                    if !sleep_or_stop(&mut stop_rx, backoff).await {
                        return;
                    }
                    backoff = (backoff * 2).min(Duration::from_secs(120));
                }
            }
        };
        let tun = Arc::new(tun);
        let calls_file = active_calls_file();
        let mut auto_call_ids: Vec<String> = load_active_call_ids(&calls_file);
        if !auto_call_ids.is_empty() {
            if let Some(tok) = selected_vk_token(&cfg) {
                crate::log_i!(
                    "[VK-туннель] Завершаем {} осиротевших звонков от прошлого запуска",
                    auto_call_ids.len()
                );
                finish_vk_calls_batch(&state.http, tok, &auto_call_ids).await;
            }
            auto_call_ids.clear();
            save_active_call_ids(&calls_file, &[]);
        }
        let mut last_call_recovery: Option<Instant> = None;
        let mut safety_breaker = AccountSafetyBreaker::default();
        let mut auto_switched_to_tcp_at: Option<Instant> = None;

        loop {
            if *stop_rx.borrow() {
                break;
            }
            // Перед каждым запуском: XKeen/Zapret могли пересоздать свои цепочки и стереть исключения.
            let known_turn = self.rt.read().await.turn_ips.clone();
            apply_exemptions(&cfg.peer, &known_turn).await;

            let is_vk_teams = normalize_vk_auth_mode(&cfg.vk_auth_mode) == "vk_teams";
            let hash_mode = if is_vk_teams {
                "manual"
            } else if normalize_vk_auth_mode(&cfg.vk_auth_mode) == "auto_js" {
                "auto_js"
            } else {
                normalize_vk_hash_mode(&cfg.vk_hash_mode)
            };
            let is_auto_js = !is_vk_teams && hash_mode == "auto_js";

            // Завершаем прошлые авто-звонки, если были
            if let Some(tok) = selected_vk_token(&cfg) {
                if !auto_call_ids.is_empty() {
                    finish_vk_calls_batch(&state.http, tok, &auto_call_ids).await;
                    auto_call_ids.clear();
                    save_active_call_ids(&calls_file, &[]);
                }
            }

            // Получаем хеши звонков:
            // - auto_js: их создаёт само ядро через VK_JS_BOOTSTRAP;
            // - auto_api: создаём через VkAutoCallsManager (80/202 мс, защита от спама при tokenInvalid);
            // - manual: берём из cfg.links.
            let mut batch_needs_redistribution = false;
            let hashes = if is_vk_teams || is_auto_js {
                Vec::new()
            } else if hash_mode == "auto_api" {
                if let Some(tok) = selected_vk_token(&cfg) {
                    let workers = effective_workers_for_transport(&cfg, active_transport);
                    let mut mgr = VkAutoCallsManager::new();
                    match mgr.create_for_workers(&state.http, tok, workers).await {
                        Some(batch) => {
                            batch_needs_redistribution = batch.needs_worker_redistribution();
                            auto_call_ids = batch.call_ids;
                            save_active_call_ids(&calls_file, &auto_call_ids);
                            batch.hashes
                        }
                        None => {
                            let is_invalid = mgr.token_invalid_seen;
                            let err_msg = mgr.last_error.unwrap_or_else(|| "Не удалось создать звонок через VK API".into());
                            crate::log_w!("[VK-туннель] Ошибка создания авто-звонка через API: {err_msg}");
                            {
                                let mut rt = self.rt.write().await;
                                rt.phase = if is_invalid { VkTurnPhase::AuthRequired } else { VkTurnPhase::Backoff };
                                rt.last_error = Some(err_msg);
                                rt.error_source = Some(if is_invalid { "vk" } else { "network" });
                                rt.error_reason = Some(if is_invalid { "token_invalid" } else { "call_creation_temporary" });
                            }
                            if is_invalid {
                                crate::log_w!("[VK-туннель] Токен VK недействителен — мгновенная остановка ретраев (AuthRequired).");
                                break;
                            }
                            let wait_dur = if let Some(pause) = safety_breaker.record_auth_failure(Instant::now()) {
                                crate::log_w!(
                                    "[VK-туннель] Circuit-breaker: {} сбоев создания звонков подряд — пауза {} мин",
                                    CIRCUIT_BREAKER_AUTH_THRESHOLD,
                                    pause.as_secs() / 60
                                );
                                let until = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| (d.as_secs() + pause.as_secs()) as i64)
                                    .unwrap_or(0);
                                {
                                    let mut rt = self.rt.write().await;
                                    rt.phase = VkTurnPhase::Backoff;
                                    rt.error_reason = Some("circuit_breaker");
                                    rt.circuit_breaker_until = Some(until);
                                    rt.last_error = Some("Слишком много ошибок VK подряд — пауза 30 мин для защиты аккаунта".into());
                                }
                                notify_user(&state, "📞 VK-туннель: пауза 30 мин из-за серии ошибок VK API (защита аккаунта от блокировки).").await;
                                pause
                            } else {
                                let w = backoff;
                                backoff = (backoff * 2).min(Duration::from_secs(120));
                                w
                            };
                            if !sleep_or_stop(&mut stop_rx, wait_dur).await {
                                break;
                            }
                            continue;
                        }
                    }
                } else {
                    call_hashes(&cfg)
                }
            } else {
                call_hashes(&cfg)
            };

            let run_generation = self.begin_run().await;
            let uds_name = new_tun_uds_name();
            let mut transport_switched = false;
            let mut fatal_stop = false;
            let mut temp_api_error_seen = false;
            let mut blackhole_or_stall_seen = false;
            let mut last_stun486_at: Option<Instant> = None;
            let session_salt = crate::auth::random_hex(16);
            let mut cmd = tokio::process::Command::new(&self.core_path);
            let mut args = build_client_args_for_uds_with_transport_and_salt(
                &cfg,
                &hashes,
                &uds_name,
                active_transport,
                &session_salt,
            );
            if batch_needs_redistribution && !args.iter().any(|a| a == "--allow-hash-redistribution") {
                args.push("--allow-hash-redistribution".into());
            }
            let wan_spec = self.wan_marks_spec.lock().await.clone();
            let use_wan_marks = !wan_spec.is_empty() && self.core_sha256_matches_expected_async().await;
            self.started_with_wan_marks
                .store(use_wan_marks, std::sync::atomic::Ordering::SeqCst);
            if use_wan_marks {
                args.push("--wan-marks".into());
                args.push(wan_spec);
            }
            cmd.args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            for (k, v) in client_env_with_hashes(&cfg, &hashes, &session_salt) {
                cmd.env(k, v);
            }
            if wd.is_dir() {
                cmd.current_dir(&wd);
            }
            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    self.set_error(VkTurnPhase::Crashed, format!("Не удалось запустить клиент: {e}")).await;
                    if !sleep_or_stop(&mut stop_rx, backoff).await {
                        break;
                    }
                    backoff = (backoff * 2).min(Duration::from_secs(120));
                    continue;
                }
            };
            let pid = child.id();
            if let Some(p) = pid {
                if let Some(parent) = pf.parent() {
                    let _ = tokio::fs::create_dir_all(parent).await;
                }
                let _ = tokio::fs::write(&pf, p.to_string()).await;
            }
            {
                let mut rt = self.rt.write().await;
                rt.phase = VkTurnPhase::Starting;
                rt.last_error = None;
                rt.error_source = None;
                rt.error_reason = None;
                rt.pid = pid;
                rt.connected_streams = 0;
                rt.tun_attached = false;
                rt.active_transport = active_transport;
                rt.dtls_ok_streams = 0;
                rt.dtls_fallback_streams = 0;
                rt.dtls_ok_workers.clear();
                rt.dtls_fallback_workers.clear();
                rt.target_workers = 0;
                rt.wan_streams.clear();
                rt.gooby_active = false;
                rt.gooby_strategy = None;
                rt.traffic_tx_bps = 0;
                rt.traffic_rx_bps = 0;
                rt.idle_scaled_down = false;
                rt.tcp_shaping_suspect = false;
                rt.rss_kb = None;
                rt.circuit_breaker_until = None;
                rt.started_at = Some(Instant::now());
                rt.last_progress_at = None;
                rt.startup_progress = None;
                rt.network_suspect = false;
                rt.fatal_protocol = false;
                rt.worker_recovery.reset();
                rt.zero_streams_since = Some(Instant::now());
                rt.getconf_silent = 0;
            }
            crate::log_i!(
                "[VK-туннель] Клиент csqtt запущен (pid {:?}, ссылок {}, потоков {}, транспорт {})",
                pid,
                hashes.len(),
                effective_workers_for_transport(&cfg, active_transport),
                active_transport
            );

            // stdout (события, CAPTCHA_SOLVE) и stderr (лог) → разбор; действия — в канал надзора.
            let (eff_tx, mut eff_rx) = mpsc::unbounded_channel::<LineEffect>();
            let mut log_tasks = ClientLogTasks(Vec::new());
            if let Some(stderr) = child.stderr.take() {
                log_tasks.0.push(self.spawn_log_reader(Box::new(stderr), eff_tx.clone(), StreamSource::Stderr));
            }
            if let Some(stdout) = child.stdout.take() {
                log_tasks.0.push(self.spawn_log_reader(Box::new(stdout), eff_tx.clone(), StreamSource::Stdout));
            }
            drop(eff_tx);
            let mut stdin = child.stdin.take();
            if let Some(si) = stdin.as_mut() {
                if let Some(line) = format_vk_js_bootstrap_stdin_line(&cfg) {
                    let _ = si.write_all(line.as_bytes()).await;
                    let _ = si.flush().await;
                } else if is_auto_js {
                    crate::log_w!("[VK-туннель] Режим auto_js активен, но данные VK_JS_BOOTSTRAP отсутствуют или некорректны");
                }
            }
            let (ctrl_tx, mut ctrl_rx) = mpsc::unbounded_channel::<String>();
            *self.stdin_tx.lock().await = Some(ctrl_tx);
            let mut fd_handoff: Option<FdHandoff> = None;
            let mut handoff_recovery = HandoffRecovery::new();
            let (probe_tx, mut probe_rx) = mpsc::unbounded_channel::<bool>();
            let mut probe_in_flight = false;
            let mut paused_by_probe: Option<Instant> = None;

            // ждём: выход процесса / команду стоп / «висим без соединений» дольше допустимого
            let started = Instant::now();
            let mut tick = tokio::time::interval(Duration::from_secs(10));
            let mut handoff_tick = tokio::time::interval(Duration::from_secs(1));
            let mut ticks: u32 = 0;
            let configured_workers = effective_workers_for_transport(&cfg, active_transport);
            let mut idle_tracker = IdleScaleTracker::default();
            let mut tcp_shaping_ticks: u32 = 0;
            let mut last_tun_rx = 0u64;
            let mut last_tun_tx = 0u64;
            let mut blackhole_ticks: u32 = 0;
            let mut exempted_turn = known_turn;
            let exit_reason = loop {
                tokio::select! {
                    st = child.wait() => break format!("клиент завершился: {:?}", st.ok()),
                    Some(cmd_line) = ctrl_rx.recv() => {
                        if let Some(si) = stdin.as_mut() {
                            let _ = si.write_all(cmd_line.as_bytes()).await;
                            let _ = si.flush().await;
                        }
                    }
                    _ = stop_rx.changed() => {
                        *self.stdin_tx.lock().await = None;
                        eff_rx.close();
                        log_tasks.stop().await;
                        if let Some(handoff) = fd_handoff.take() { handoff.stop().await; }
                        // Завершаем звонки в VK API параллельно
                        if let Some(tok) = selected_vk_token(&cfg) {
                            finish_vk_calls_batch(&state.http, tok, &auto_call_ids).await;
                        }
                        save_active_call_ids(&calls_file, &[]);
                        // Мягкая остановка: клиент закрывает сессии, сервер сразу освобождает слоты.
                        if let Some(mut si) = stdin.take() {
                            let _ = si.write_all(b"STOP\n").await;
                            let _ = si.flush().await;
                        }
                        if tokio::time::timeout(Duration::from_secs(2), child.wait()).await.is_err() {
                            let _ = child.kill().await;
                        }
                        return;
                    }
                    Some(eff) = eff_rx.recv() => match eff {
                        LineEffect::CaptchaSolve => {
                            if let Some(si) = stdin.as_mut() {
                                let _ = si.write_all(CAPTCHA_NO_WEBVIEW_REPLY.as_bytes()).await;
                                let _ = si.flush().await;
                            }
                        }
                        LineEffect::TunConfig { ip, dns } => {
                            let apply_res = {
                                let _nf_lock = crate::system::acquire_netfilter_lock().await;
                                apply_tun_config_for_transport(&self.rt, ip, dns, active_transport, |script| async move { run_sh_checked(&script).await }).await
                            };
                            if let Err(error) = apply_res {
                                self.set_error(VkTurnPhase::Crashed, error).await;
                                graceful_stop_child(&mut child, &mut stdin).await;
                                break "не удалось настроить интерфейс или маршруты туннеля".to_string();
                            }
                            handoff_recovery.configured = true;
                            if self.drive_handoff(&tun, run_generation, &uds_name, &mut fd_handoff, &mut handoff_recovery).await {
                                graceful_stop_child(&mut child, &mut stdin).await;
                                break "не удалось передать TUN после нескольких попыток".to_string();
                            }
                        }
                        LineEffect::FatalStop => {
                            fatal_stop = true;
                            graceful_stop_child(&mut child, &mut stdin).await;
                            break "критическая ошибка авторизации или протокола".to_string();
                        }
                        LineEffect::NetworkProbe => {
                            if !probe_in_flight {
                                probe_in_flight = true;
                                let http = state.http.clone();
                                let tx = probe_tx.clone();
                                tokio::spawn(async move {
                                    let reachable = VkNetworkProbePolicy::probe_vk_reachability(&http).await;
                                    let _ = tx.send(reachable);
                                });
                            }
                        }
                        LineEffect::CallUnavailable { .. } => {
                            let cooldown_ok = last_call_recovery
                                .is_none_or(|t| t.elapsed() >= Duration::from_secs(CALL_RECOVERY_COOLDOWN_SECS));
                            if cooldown_ok && selected_vk_token(&cfg).is_some() {
                                last_call_recovery = Some(Instant::now());
                                graceful_stop_child(&mut child, &mut stdin).await;
                                break "звонок ВК недоступен — пересоздаю звонки".to_string();
                            }
                        }
                        LineEffect::ServerRestart => {
                            graceful_stop_child(&mut child, &mut stdin).await;
                            break "сервер запросил перезапуск сессии".to_string();
                        }
                        LineEffect::StunQuota486 => {
                            let cooldown_ok = last_stun486_at
                                .is_none_or(|t| t.elapsed() >= Duration::from_secs(60));
                            if cooldown_ok {
                                last_stun486_at = Some(Instant::now());
                                let cur_target = {
                                    let rt = self.rt.read().await;
                                    if rt.target_workers > 0 { rt.target_workers } else { configured_workers }
                                };
                                let reduced = (cur_target / 2).max(10);
                                if reduced < cur_target {
                                    crate::log_w!(
                                        "[VK-туннель] STUN error 486 — снижаю потоки {} -> {}",
                                        cur_target,
                                        reduced
                                    );
                                    if let Some(si) = stdin.as_mut() {
                                        let _ = si.write_all(format!("SCALE_WORKERS|{reduced}\n").as_bytes()).await;
                                        let _ = si.flush().await;
                                    }
                                    let mut rt = self.rt.write().await;
                                    rt.target_workers = reduced;
                                    rt.worker_recovery.on_scale(reduced, false);
                                }
                            }
                        }
                        LineEffect::VkApiTempError => {
                            temp_api_error_seen = true;
                        }
                        LineEffect::None => {}
                    },
                    Some(reachable) = probe_rx.recv() => {
                        probe_in_flight = false;
                        if reachable {
                            if paused_by_probe.take().is_some() {
                                let mut rt = self.rt.write().await;
                                rt.zero_streams_since = Some(Instant::now());
                                rt.network_suspect = false;
                            } else {
                                self.rt.write().await.network_suspect = false;
                            }
                            if let Some(si) = stdin.as_mut() {
                                let _ = si.write_all(b"RESUME\n").await;
                                let _ = si.flush().await;
                            }
                        } else {
                            paused_by_probe.get_or_insert_with(Instant::now);
                            if let Some(si) = stdin.as_mut() {
                                let _ = si.write_all(b"PAUSE\n").await;
                                let _ = si.flush().await;
                            }
                        }
                    }
                    _ = handoff_tick.tick() => {
                        if self.drive_handoff(&tun, run_generation, &uds_name, &mut fd_handoff, &mut handoff_recovery).await {
                            graceful_stop_child(&mut child, &mut stdin).await;
                            break "не удалось передать TUN после нескольких попыток".to_string();
                        }
                    }
                    _ = tick.tick() => {
                        ticks = ticks.wrapping_add(1);
                        if paused_by_probe.is_some() && !probe_in_flight {
                            probe_in_flight = true;
                            let http = state.http.clone();
                            let tx = probe_tx.clone();
                            tokio::spawn(async move {
                                let reachable = VkNetworkProbePolicy::probe_vk_reachability(&http).await;
                                let _ = tx.send(reachable);
                            });
                        }
                        let pause_timed_out = paused_by_probe
                            .is_some_and(|t| t.elapsed() >= Duration::from_secs(600));
                        let (turn_now, is_connected, dtls_ok, dtls_fallback, stalled, startup_stalled, recovery_action) = {
                            let mut rt = self.rt.write().await;
                            let turn_now = rt.turn_ips.clone();
                            let is_connected = rt.phase == VkTurnPhase::Connected && rt.tun_attached;
                            let dtls_ok = rt.dtls_ok_streams;
                            let dtls_fallback = rt.dtls_fallback_streams;
                            let stalled = (paused_by_probe.is_none() || pause_timed_out)
                                && rt.connected_streams == 0
                                && rt.zero_streams_since.map(|t| t.elapsed() > stall_limit(rt.phase)).unwrap_or(false);
                            let startup_stalled = rt.connected_streams == 0
                                && started.elapsed() > Duration::from_secs(STARTUP_DIAGNOSTIC_SECS)
                                && rt.last_progress_at.is_none()
                                && !is_sticky(rt.phase)
                                && ticks.is_multiple_of(3);
                            let active_now = rt.connected_streams;
                            let target_now = rt.target_workers;
                            let recovery_action = rt.worker_recovery.observe(active_now, target_now, Instant::now());
                            (turn_now, is_connected, dtls_ok, dtls_fallback, stalled, startup_stalled, recovery_action)
                        };

                        // раз в минуту (или при новых адресах TURN) восстанавливаем исключения
                        if ticks.is_multiple_of(6) || turn_now != exempted_turn {
                            apply_exemptions(&cfg.peer, &turn_now).await;
                            exempted_turn = turn_now;
                        }

                        // Мониторинг RSS-памяти дочернего csqtt-client раз в 60 с
                        if ticks.is_multiple_of(6) {
                            if let Some(p) = pid {
                                if let Some(rss_kb) = read_pid_vm_rss_kb(p) {
                                    self.rt.write().await.rss_kb = Some(rss_kb);
                                    if rss_kb > CLIENT_RSS_LIMIT_KB {
                                        crate::log_w!(
                                            "[VK-туннель] Потребление памяти csqtt-client ({} кБ) превысило порог {} кБ — мягкий перезапуск",
                                            rss_kb,
                                            CLIENT_RSS_LIMIT_KB
                                        );
                                        graceful_stop_child(&mut child, &mut stdin).await;
                                        break "превышен порог памяти RSS csqtt-client".to_string();
                                    }
                                }
                            }
                        }

                        // Zero-CPU Blackhole Detector + Idle Auto-Scaling + детекция шейпинга TCP + возврат TCP -> UDP:
                        if is_connected && ticks.is_multiple_of(3) {
                            let (cur_rx, cur_tx) = read_tun_interface_bytes(TUN_IFACE);
                            if last_tun_rx > 0 || last_tun_tx > 0 {
                                let tx_delta = cur_tx.saturating_sub(last_tun_tx);
                                let rx_delta = cur_rx.saturating_sub(last_tun_rx);
                                let total_delta = tx_delta.saturating_add(rx_delta);
                                let (live_bps, rx_bps) = {
                                    let rt = self.rt.read().await;
                                    (rt.traffic_tx_bps.saturating_add(rt.traffic_rx_bps), rt.traffic_rx_bps)
                                };

                                // 1) Blackhole detector
                                if tx_delta > 30_000 && rx_delta == 0 {
                                    blackhole_ticks += 1;
                                    if blackhole_ticks >= 2 {
                                        if should_fallback_to_tcp(&cfg.turn_transport, active_transport, started.elapsed(), dtls_ok, dtls_fallback, true) {
                                            crate::log_w!(
                                                "[VK-туннель] Blackhole Detector на UDP (TX delta {} байт, RX delta 0) — переключаюсь на TCP-транспорт",
                                                tx_delta
                                            );
                                            active_transport = "tcp";
                                            auto_switched_to_tcp_at = Some(Instant::now());
                                            transport_switched = true;
                                            graceful_stop_child(&mut child, &mut stdin).await;
                                            break "UDP заблокирован (Blackhole) — переход на TCP-транспорт".to_string();
                                        }
                                        crate::log_w!(
                                            "[VK-туннель] Blackhole Detector: TX delta {} байт, RX delta 0 байт за 60 сек — сессия сброшена, мягкий перезапуск",
                                            tx_delta
                                        );
                                        blackhole_or_stall_seen = true;
                                        graceful_stop_child(&mut child, &mut stdin).await;
                                        break "сессия TURN заблокирована (нет входящих пакетов при активном TX)".to_string();
                                    }
                                } else {
                                    blackhole_ticks = 0;
                                }

                                // 2) Idle Auto-Scaling (SCALE_WORKERS)
                                match idle_tracker.observe(cfg.idle_auto_scale, configured_workers, total_delta, live_bps) {
                                    IdleScaleAction::ScaleDown(n) => {
                                        crate::log_i!("[VK-туннель] Простой канала — снижаю потоки до {n} (SCALE_WORKERS)");
                                        if let Some(si) = stdin.as_mut() {
                                            let _ = si.write_all(format!("SCALE_WORKERS|{n}\n").as_bytes()).await;
                                            let _ = si.flush().await;
                                        }
                                        let mut rt = self.rt.write().await;
                                        rt.idle_scaled_down = true;
                                        rt.target_workers = n;
                                        rt.worker_recovery.on_scale(n, true);
                                    }
                                    IdleScaleAction::Restore(n) => {
                                        crate::log_i!("[VK-туннель] Активность канала — возвращаю потоки до {n} (SCALE_WORKERS)");
                                        if let Some(si) = stdin.as_mut() {
                                            let _ = si.write_all(format!("SCALE_WORKERS|{n}\n").as_bytes()).await;
                                            let _ = si.flush().await;
                                        }
                                        let mut rt = self.rt.write().await;
                                        rt.idle_scaled_down = false;
                                        rt.target_workers = n;
                                        rt.worker_recovery.on_scale(n, false);
                                    }
                                    IdleScaleAction::None => {}
                                }

                                // 3) Детекция хронического шейпинга TCP (< 3 Мбит/с без Gooby)
                                if active_transport == "tcp" && !cfg.gooby_enabled {
                                    if rx_delta > 60_000 && rx_bps > 0 && rx_bps < TCP_SHAPING_THRESHOLD_BPS {
                                        tcp_shaping_ticks = tcp_shaping_ticks.saturating_add(1);
                                        if tcp_shaping_ticks >= 2 {
                                            self.rt.write().await.tcp_shaping_suspect = true;
                                        }
                                    } else if rx_bps >= 500_000 {
                                        tcp_shaping_ticks = 0;
                                        self.rt.write().await.tcp_shaping_suspect = false;
                                    }
                                } else {
                                    tcp_shaping_ticks = 0;
                                    self.rt.write().await.tcp_shaping_suspect = false;
                                }

                                // 4) Бережный авто-возврат TCP -> UDP
                                let is_idle_now = total_delta < IDLE_TRAFFIC_THRESHOLD_30S;
                                if should_probe_udp_recovery(
                                    &cfg.turn_transport,
                                    active_transport,
                                    auto_switched_to_tcp_at,
                                    is_idle_now,
                                    Instant::now(),
                                ) {
                                    crate::log_i!("[VK-туннель] Авто-возврат с TCP на UDP после таймаута восстановления");
                                    active_transport = "udp";
                                    auto_switched_to_tcp_at = None;
                                    transport_switched = true;
                                    graceful_stop_child(&mut child, &mut stdin).await;
                                    break "плановый возврат с TCP на UDP".to_string();
                                }
                            }
                            last_tun_rx = cur_rx;
                            last_tun_tx = cur_tx;
                        }

                        if should_fallback_to_tcp(&cfg.turn_transport, active_transport, started.elapsed(), dtls_ok, dtls_fallback, false) {
                            crate::log_w!(
                                "[VK-туннель] Сбой DTLS/потери UDP (DTLS OK: {}, fallback: {}) — переключаюсь на TCP-транспорт",
                                dtls_ok,
                                dtls_fallback
                            );
                            active_transport = "tcp";
                            auto_switched_to_tcp_at = Some(Instant::now());
                            transport_switched = true;
                            graceful_stop_child(&mut child, &mut stdin).await;
                            break "массовый сбой DTLS на UDP — автоматический переход на TCP".to_string();
                        }

                        match recovery_action {
                            RecoveryAction::WarnPartialDegradation => {
                                crate::log_w!("[VK-туннель] Частичная деградация потоков (>90 с) — наблюдаю");
                            }
                            RecoveryAction::RestartDegraded => {
                                crate::log_w!("[VK-туннель] Деградация потоков (>120 с) — мягкий перезапуск");
                                graceful_stop_child(&mut child, &mut stdin).await;
                                break "частичная деградация потоков".to_string();
                            }
                            RecoveryAction::None => {}
                        }

                        if startup_stalled {
                            crate::log_w!("[VK-туннель] Нет прогресса запуска за {} с", STARTUP_DIAGNOSTIC_SECS);
                        }

                        if stalled {
                            blackhole_or_stall_seen = true;
                            graceful_stop_child(&mut child, &mut stdin).await;
                            break "нет ни одного соединения дольше допустимого".to_string();
                        }
                    }
                }
            };

            *self.stdin_tx.lock().await = None;
            // Сначала дожидаемся EOF stdout/stderr (до 1 с), чтобы не потерять финальный FATAL_AUTH/FATAL_PROTOCOL.
            log_tasks.drain_or_stop(Duration::from_secs(1)).await;
            while let Ok(eff) = eff_rx.try_recv() {
                match eff {
                    LineEffect::FatalStop => fatal_stop = true,
                    LineEffect::VkApiTempError => temp_api_error_seen = true,
                    _ => {}
                }
            }
            eff_rx.close();
            self.begin_run().await;
            if let Some(handoff) = fd_handoff.take() { handoff.stop().await; }

            let owned_ip = {
                let rt = self.rt.read().await;
                if rt.tun_configured { rt.tunnel_ip } else { None }
            };
            {
                let _nf_lock = crate::system::acquire_netfilter_lock().await;
                let _ = run_sh_checked(&tun_teardown_script_for_ip(owned_ip)).await;
            }

            let (phase, is_fatal_protocol) = {
                let mut rt = self.rt.write().await;
                rt.restarts += 1;
                rt.pid = None;
                rt.connected_streams = 0;
                rt.tun_attached = false;
                rt.tun_configured = false;
                rt.tunnel_ip = None;
                (rt.phase, rt.fatal_protocol)
            };
            crate::log_w!("[VK-туннель] Перезапуск: {exit_reason}, состояние {phase:?}");

            if fatal_stop
                || is_fatal_protocol
                || matches!(phase, VkTurnPhase::AuthFailed | VkTurnPhase::AuthRequired)
            {
                crate::log_w!("[VK-туннель] Неустранимая ошибка ({phase:?}) — остановка без цикла повторных попыток");
                break;
            }

            if transport_switched {
                backoff = Duration::from_secs(5);
                if !sleep_or_stop(&mut stop_rx, Duration::from_secs(1)).await {
                    break;
                }
                continue;
            }

            let ran_for = started.elapsed();
            safety_breaker.record_stable_run(ran_for);
            let breaker_pause = if temp_api_error_seen || phase == VkTurnPhase::CaptchaRequired {
                safety_breaker.record_auth_failure(Instant::now())
            } else if blackhole_or_stall_seen || ran_for <= Duration::from_secs(60) {
                safety_breaker.record_flapping(Instant::now())
            } else {
                None
            };

            let d = decide_after_exit(phase, ran_for, &mut backoff, &mut last_notice);
            let wait_dur = if let Some(pause) = breaker_pause {
                crate::log_w!(
                    "[VK-туннель] Circuit-breaker активирован ({phase:?}) — длинная пауза {} мин для защиты аккаунта",
                    pause.as_secs() / 60
                );
                let until = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| (d.as_secs() + pause.as_secs()) as i64)
                    .unwrap_or(0);
                {
                    let mut rt = self.rt.write().await;
                    rt.phase = VkTurnPhase::Backoff;
                    rt.error_reason = Some("circuit_breaker");
                    rt.circuit_breaker_until = Some(until);
                    rt.last_error = Some("Слишком много сбоев подряд — пауза 30 мин для защиты аккаунта VK".into());
                }
                notify_user(&state, "📞 VK-туннель: пауза 30 мин из-за серии сбоев/рестартов (защита аккаунта VK).").await;
                pause
            } else {
                if let Some(text) = d.notice {
                    notify_user(&state, text).await;
                }
                {
                    let mut rt = self.rt.write().await;
                    if !keeps_phase_during_backoff(rt.phase) {
                        rt.phase = VkTurnPhase::Backoff;
                    }
                }
                d.wait
            };
            if !sleep_or_stop(&mut stop_rx, wait_dur).await {
                break;
            }
        }
    }

    pub(super) fn spawn_log_reader(
        self: &Arc<Self>,
        stream: Box<dyn tokio::io::AsyncRead + Unpin + Send>,
        eff_tx: mpsc::UnboundedSender<LineEffect>,
        source: StreamSource,
    ) -> tokio::task::JoinHandle<()> {
        let me = self.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stream).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut rt = me.rt.write().await;
                if eff_tx.is_closed() { break; }
                let eff = apply_log_line_with_source(&mut rt, &line, Instant::now(), source);
                drop(rt);
                if eff != LineEffect::None { let _ = eff_tx.send(eff); }
            }
        })
    }

    async fn drive_handoff(
        self: &Arc<Self>,
        tun: &Arc<TunHandle>,
        generation: u64,
        uds_name: &str,
        task: &mut Option<FdHandoff>,
        recovery: &mut HandoffRecovery,
    ) -> bool {
        if task.as_ref().is_some_and(|handoff| handoff.task.is_finished()) {
            if let Some(finished) = task.take() { finished.stop().await; }
            if self.rt.read().await.tun_attached {
                recovery.failures = 0;
            } else {
                recovery.failed();
            }
        }
        let attached = self.rt.read().await.tun_attached;
        match handoff_decision(recovery.configured, attached, task.is_some(), recovery.failures, Instant::now() >= recovery.retry_at) {
            HandoffDecision::Wait => false,
            HandoffDecision::Restart => true,
            HandoffDecision::Start => {
                *task = self.spawn_fd_handoff(tun, generation, uds_name.to_string());
                if task.is_none() { recovery.failed(); }
                recovery.failures >= 3 && task.is_none()
            }
        }
    }

    /// Передаёт клиенту копию дескриптора TUN в фоне: надзор продолжает читать вывод клиента.
    pub(super) async fn begin_run(&self) -> u64 {
        let mut rt = self.rt.write().await;
        rt.run_generation = rt.run_generation.wrapping_add(1);
        rt.run_generation
    }

    fn spawn_fd_handoff(self: &Arc<Self>, tun: &Arc<TunHandle>, generation: u64, uds_name: String) -> Option<FdHandoff> {
        let copy = match tun.duplicate() {
            Ok(c) => c,
            Err(e) => {
                crate::log_w!("[VK-туннель] {e}");
                return None;
            }
        };
        let me = self.clone();
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let task = tokio::spawn(async move {
            let res = tokio::task::spawn_blocking(move || copy.send_to_client_blocking(&uds_name, &worker_cancel))
                .await
                .unwrap_or_else(|e| Err(format!("задача передачи TUN: {e}")));
            me.publish_handoff_result(generation, res).await;
        });
        Some(FdHandoff { cancel, task })
    }

    pub(super) async fn publish_handoff_result(&self, generation: u64, res: Result<(), String>) {
            let mut rt = self.rt.write().await;
            if rt.run_generation != generation { return; }
            match res {
                Ok(()) => {
                    rt.tun_attached = true;
                    push_log(&mut rt, format!("[ТУННЕЛЬ] Интерфейс {TUN_IFACE} передан клиенту"));
                }
                Err(e) => {
                    rt.last_error = Some(e.clone());
                    push_log(&mut rt, format!("[ОШИБКА] {e}"));
                }
            }
    }

    async fn set_error(&self, phase: VkTurnPhase, msg: String) {
        let mut rt = self.rt.write().await;
        rt.phase = phase;
        rt.last_error = Some(msg);
        rt.error_source = None;
        rt.error_reason = None;
    }
}

async fn graceful_stop_child(
    child: &mut tokio::process::Child,
    stdin: &mut Option<tokio::process::ChildStdin>,
) {
    if let Some(mut si) = stdin.take() {
        let _ = si.write_all(b"STOP\n").await;
        let _ = si.flush().await;
    }
    if tokio::time::timeout(Duration::from_secs(2), child.wait()).await.is_err() {
        let _ = child.kill().await;
    }
}

async fn sleep_or_stop(stop_rx: &mut watch::Receiver<bool>, d: Duration) -> bool {
    tokio::select! {
        _ = tokio::time::sleep(d) => !*stop_rx.borrow(),
        _ = stop_rx.changed() => false,
    }
}

async fn kill_stale_from_pidfile() {
    #[cfg(target_os = "linux")]
    {
        let _ = tokio::process::Command::new("killall").arg("csqtt-client").status().await;
    }
    let pf = pid_file();
    let Ok(s) = tokio::fs::read_to_string(&pf).await else { return };
    let Ok(pid) = s.trim().parse::<u32>() else { return };
    if let Ok(cmd) = tokio::fs::read(format!("/proc/{pid}/cmdline")).await {
        if String::from_utf8_lossy(&cmd).contains("csqtt-client") {
            let _ = tokio::process::Command::new("kill").arg("-9").arg(pid.to_string()).status().await;
        }
    }
    let _ = tokio::fs::remove_file(&pf).await;
}

pub fn spawn_vkturn_notification_task<F>(timeout: Duration, fut: F) -> tokio::task::JoinHandle<bool>
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    tokio::spawn(async move {
        tokio::time::timeout(timeout, fut).await.is_ok()
    })
}

async fn notify_user(state: &crate::AppState, text: &str) {
    let cfg = state.config.read().await;
    if !cfg.notifications.telegram_enabled
        || cfg.notifications.telegram_bot_token.is_empty()
        || cfg.notifications.telegram_chat_id.is_empty()
    {
        return;
    }
    let proxy_url = cfg.mihomo_proxy_url();
    let http = state.http.clone();
    let token = cfg.notifications.telegram_bot_token.clone();
    let chat_id = cfg.notifications.telegram_chat_id.clone();
    let msg = text.to_string();
    drop(cfg);

    let _ = spawn_vkturn_notification_task(Duration::from_secs(10), async move {
        let _ = crate::notifications::send_telegram_with_proxy(
            &http,
            Some(&proxy_url),
            &token,
            &chat_id,
            &msg,
        )
        .await;
    })
    .await;
}

// ---------- Установка ядра ----------

/// Целевая архитектура для validate_elf_header по строке detect_mihomo_arch().
pub fn elf_target_for_arch(arch: &str) -> &'static str {
    let a = arch.to_ascii_lowercase();
    if a.starts_with("mipsle") || a.starts_with("mipsel") {
        "mipsel"
    } else if a.starts_with("mips") {
        "mips"
    } else if a.contains("arm64") || a.contains("aarch64") {
        "aarch64"
    } else if a.starts_with("arm") {
        "arm"
    } else {
        "x86_64"
    }
}

const MAX_EMBEDDED_CORE_BYTES: u64 = 32 * 1024 * 1024;

/// Распаковывает встроенный gzip-бинарник ядра `csqtt-client` и проверяет его SHA-256.
pub fn decompress_embedded_core(gz: &[u8], expected_sha256: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let decoder = flate2::read::GzDecoder::new(gz);
    let mut limited = decoder.take(MAX_EMBEDDED_CORE_BYTES + 1);
    let mut out = Vec::new();
    limited
        .read_to_end(&mut out)
        .map_err(|e| format!("Ошибка распаковки встроенного ядра: {e}"))?;
    if out.len() as u64 > MAX_EMBEDDED_CORE_BYTES {
        return Err("Встроенное ядро превышает допустимый размер 32 МБ".into());
    }
    let got = crate::updater::compute_sha256(&out);
    if got != expected_sha256.trim().to_ascii_lowercase() {
        return Err(format!(
            "SHA-256 встроенного ядра не совпадает: ожидалось {expected_sha256}, получено {got}"
        ));
    }
    Ok(out)
}

/// На полной `aarch64`-сборке автоматически устанавливает или обновляет вшитое ядро `csqtt-client`.
pub async fn ensure_embedded_core_installed(state: &crate::AppState) {
    if embedded_core_gz("csqtt-client-linux-arm64").is_none() {
        return;
    }
    if VkTurnManager::core_installed() && !state.vkturn.core_update_required() {
        return;
    }
    if !state.vkturn.begin_install() {
        return;
    }
    let result = install_core(state).await;
    match &result {
        Ok(msg) => crate::log_i!("[VK-туннель] Автоустановка вшитого ядра: {msg}"),
        Err(e) => crate::log_w!("[VK-туннель] Автоустановка вшитого ядра не удалась: {e}"),
    }
    state.vkturn.finish_install(&result);
}

pub async fn install_core(state: &crate::AppState) -> Result<String, String> {
    let arch = crate::updater::detect_mihomo_arch().await;
    let asset = core_asset_for_arch(arch).ok_or(format!(
        "VK-туннель на ядре csqtt пока работает только на роутерах с процессором ARM64 (у этого роутера: {arch})"
    ))?;
    let expected = CORE_SHA256
        .iter()
        .find(|(a, _)| *a == asset)
        .map(|(_, h)| *h)
        .ok_or("Для этой архитектуры нет проверенного хеша ядра")?;
    let flash_safe = crate::system::is_flash_safe_mode();
    let url = format!("{CORE_RELEASES}/{CORE_TAG}/{asset}");
    let staging_dir = if flash_safe {
        std::path::PathBuf::from(WORK_DIR).join("staging")
    } else {
        std::path::Path::new(CORE_PATH)
            .parent()
            .unwrap_or_else(|| std::path::Path::new("/opt/sbin"))
            .join(".vkturn-staging")
    };
    let tmp_path = staging_dir.join(format!("csqtt-client.{}.tmp", crate::auth::random_hex(6)));
    let tmp = tmp_path.to_string_lossy().to_string();

    let install = state.vkturn.install.clone();
    let mut used_embedded = false;
    let bytes = if let Some(embedded_gz) = embedded_core_gz(asset) {
        used_embedded = true;
        crate::log_i!("[VK-туннель] Распаковка вшитого ядра {asset}...");
        let exp = expected.to_string();
        let unpacked = tokio::task::spawn_blocking(move || decompress_embedded_core(embedded_gz, &exp))
            .await
            .map_err(|e| format!("Ошибка задачи распаковки ядра: {e}"))??;
        if let Ok(mut g) = install.lock() {
            let sz = unpacked.len() as u64;
            g.downloaded = sz;
            g.total = Some(sz);
        }
        unpacked
    } else {
        let cfg = state.config.read().await.clone();
        let proxy_url = cfg.mihomo_proxy_url();
        let install_progress = install.clone();
        let progress = move |done: u64, total: Option<u64>| {
            if let Ok(mut g) = install_progress.lock() {
                g.downloaded = done;
                g.total = total;
            }
        };
        crate::updater::download_file_verified_with_progress(
            &state.http,
            &url,
            Some(expected),
            &proxy_url,
            crate::updater::DownloadLimits::default(),
            &progress,
        )
        .await?
    };

    if let Some(parent) = std::path::Path::new(CORE_PATH).parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }

    let mut elf_header = [0u8; 64];
    let hdr_len = bytes.len().min(64);
    elf_header[..hdr_len].copy_from_slice(&bytes[..hdr_len]);
    if let Err(e) = crate::updater::validate_elf_header(&elf_header[..hdr_len], elf_target_for_arch(arch)) {
        return Err(format!("Некорректный ELF-заголовок ядра: {e}"));
    }

    let tmp_write = tmp_path.clone();
    let dir_write = staging_dir.clone();
    let write_res = tokio::task::spawn_blocking(move || -> Result<(), String> {
        use std::io::Write;
        std::fs::create_dir_all(&dir_write)
            .map_err(|e| format!("Ошибка создания каталога staging: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir_write, std::fs::Permissions::from_mode(0o700));
        }
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o700).custom_flags(libc::O_NOFOLLOW);
        }
        let mut file = opts
            .open(&tmp_write)
            .map_err(|e| format!("Ошибка создания временного файла: {e}"))?;
        file.write_all(&bytes)
            .map_err(|e| format!("Ошибка записи временного файла: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("Ошибка sync_all временного файла: {e}"))?;
        Ok(())
    })
    .await
    .map_err(|e| format!("Ошибка задачи записи staging: {e}"))?;

    if let Err(e) = write_res {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(e);
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = tokio::fs::metadata(&tmp).await {
            let mut perms = meta.permissions();
            perms.set_mode(0o755);
            let _ = tokio::fs::set_permissions(&tmp, perms).await;
        }

        // Пробный запуск без пароля: клиент сразу выходит с ошибкой «нужен пароль». Важно лишь,
        // что процесс запустился на этом процессоре (не убит сигналом).
        let mut smoke_cmd = tokio::process::Command::new(&tmp);
        smoke_cmd
            .env_remove("CSQTT_PASSWORD")
            .stdin(Stdio::null())
            .kill_on_drop(true);
        let test_run = tokio::time::timeout(
            Duration::from_secs(5),
            smoke_cmd.output(),
        )
        .await;

        match test_run {
            Ok(Ok(out)) => {
                if out.status.code().is_none() {
                    let _ = tokio::fs::remove_file(&tmp).await;
                    return Err("Ядро не запускается на этом процессоре (завершено сигналом)".into());
                }
            }
            Ok(Err(e)) => {
                let _ = tokio::fs::remove_file(&tmp).await;
                return Err(format!("Ядро не запускается на этом процессоре ({e})"));
            }
            Err(_) => {
                let _ = tokio::fs::remove_file(&tmp).await;
                return Err("Таймаут при пробном запуске ядра".into());
            }
        }
    }

    if flash_safe {
        let prev_cfg = state.config.read().await.vkturn.clone();
        state.vkturn.stop().await;
        kill_stale_from_pidfile().await;
        let dest_tmp = format!("{CORE_PATH}.new");
        if let Err(e) = tokio::fs::copy(&tmp, &dest_tmp).await {
            let _ = tokio::fs::remove_file(&dest_tmp).await;
            let _ = tokio::fs::remove_file(&tmp).await;
            if prev_cfg.enabled && std::path::Path::new(CORE_PATH).is_file() {
                state.vkturn.restart(prev_cfg, state.clone()).await;
            }
            return Err(format!("Ошибка копирования бинарника в {dest_tmp}: {e}"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = tokio::fs::set_permissions(&dest_tmp, std::fs::Permissions::from_mode(0o755)).await;
        }
        if let Err(e) = tokio::fs::rename(&dest_tmp, CORE_PATH).await {
            let _ = tokio::fs::remove_file(&dest_tmp).await;
            let _ = tokio::fs::remove_file(&tmp).await;
            if prev_cfg.enabled && std::path::Path::new(CORE_PATH).is_file() {
                state.vkturn.restart(prev_cfg, state.clone()).await;
            }
            return Err(format!("Ошибка атомарной замены бинарника {CORE_PATH}: {e}"));
        }
        let _ = tokio::fs::remove_file(&tmp).await;
    } else if let Err(e) = tokio::fs::rename(&tmp, CORE_PATH).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(format!("Ошибка перемещения бинарника в {CORE_PATH}: {e}"));
    }
    // Ядро прошлой версии панели больше не используется.
    let _ = tokio::fs::remove_file(LEGACY_CORE_PATH).await;
    let _ = tokio::fs::remove_dir_all("/opt/var/lib/wdtt").await;
    state.vkturn.invalidate_core_hash_cache();

    if used_embedded {
        Ok(format!("Ядро VK-туннеля csqtt ({asset}) успешно распаковано из встроенного пакета"))
    } else {
        Ok(format!("Ядро VK-туннеля csqtt ({asset}) успешно установлено"))
    }
}

/// Политика оценки тика здоровья при OTA-перезапуске ядра `csqtt-client`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HealthPollDecision {
    Healthy,
    Failed,
    Continue,
}

/// Оценивает один тик проверки здоровья ядра `csqtt-client` после рестарта:
/// - Досрочный `Healthy` ТОЛЬКО при `tunnel_ready == true`.
/// - Досрочный `Failed` при `Crashed | AuthFailed | NotInstalled`.
/// - При `has_pid == true` требует выживания процесса на всех `max_polls` итерациях без падения.
pub(crate) fn evaluate_core_health_poll(
    phase: VkTurnPhase,
    tunnel_ready: bool,
    has_pid: bool,
    poll_index: usize,
    max_polls: usize,
) -> HealthPollDecision {
    if tunnel_ready {
        return HealthPollDecision::Healthy;
    }
    if matches!(
        phase,
        VkTurnPhase::Crashed | VkTurnPhase::AuthFailed | VkTurnPhase::NotInstalled
    ) {
        return HealthPollDecision::Failed;
    }
    if poll_index + 1 >= max_polls {
        if has_pid {
            HealthPollDecision::Healthy
        } else {
            HealthPollDecision::Failed
        }
    } else {
        HealthPollDecision::Continue
    }
}

/// Устанавливает ядро `csqtt-client` из предварительно скачанного и проверенного staging-файла (Fleet OTA).
/// Выполняет: проверку SHA-256 и ELF -> stop -> `.bak` -> fsync + chmod 755 + 5s smoke-тест `&new_path`
/// -> atomic rename -> restart -> проверку здоровья (жёсткий лимит `MAX_HEALTH_POLLS = 8`) -> откат `.bak` при сбое.
pub async fn install_core_from_staged(
    state: &crate::AppState,
    staged_path: &std::path::Path,
    core_tag: &str,
    expected_sha256: &str,
) -> Result<String, String> {
    let arch = crate::updater::current_arch();
    if !is_core_arch_supported(arch) {
        return Ok(format!(
            "Компонент csqtt-client пропущен на неподдерживаемой архитектуре {arch}"
        ));
    }
    if !staged_path.is_file() {
        return Err(format!("Staging-файл ядра не найден: {}", staged_path.display()));
    }

    let sha_expected = expected_sha256.trim().to_ascii_lowercase();
    let check_path = staged_path.to_path_buf();
    let sha_check = sha_expected.clone();
    let verified = tokio::task::spawn_blocking(move || {
        VkTurnManager::verify_core_file_sha256(&check_path, &sha_check)
    })
    .await
    .unwrap_or(false);
    if !verified {
        return Err("SHA-256 staging-файла csqtt-client не совпадает с манифестом".into());
    }

    // Проверка ELF-заголовка (первые 64 байта без загрузки всего файла в ОЗУ)
    #[cfg(target_os = "linux")]
    {
        use tokio::io::AsyncReadExt;
        let mut f = tokio::fs::File::open(staged_path)
            .await
            .map_err(|e| format!("Не удалось открыть staging ядра: {e}"))?;
        let mut hdr = [0u8; 64];
        let n = f
            .read(&mut hdr)
            .await
            .map_err(|e| format!("Ошибка чтения ELF-заголовка ядра: {e}"))?;
        crate::updater::validate_elf_header(&hdr[..n], elf_target_for_arch(arch))
            .map_err(|e| format!("Некорректный ELF-заголовок ядра csqtt-client: {e}"))?;
    }

    let target_path = state.vkturn.core_path.clone();
    if let Some(parent) = target_path.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }

    let prev_cfg = state.config.read().await.vkturn.clone();
    let prev_override = state
        .vkturn
        .fleet_core_override
        .lock()
        .ok()
        .and_then(|g| g.clone());

    // 1. Останавливаем текущий csqtt-client
    state.vkturn.stop().await;
    kill_stale_from_pidfile().await;

    // 2. Бэкап предыдущего бинарника (.bak)
    let bak_path = target_path.with_extension("bak");
    let had_bak = if target_path.is_file() {
        let _ = tokio::fs::remove_file(&bak_path).await;
        tokio::fs::copy(&target_path, &bak_path)
            .await
            .map_err(|e| format!("Не удалось создать бэкап {}: {e}", bak_path.display()))?;
        true
    } else {
        false
    };

    // 3. Копируем во временный файл рядом с target + sync_all + chmod 755 + atomic rename
    let new_path = target_path.with_extension("new");
    let _ = tokio::fs::remove_file(&new_path).await;
    if let Err(e) = tokio::fs::copy(staged_path, &new_path).await {
        if prev_cfg.enabled && target_path.is_file() {
            state.vkturn.restart(prev_cfg, state.clone()).await;
        }
        return Err(format!("Ошибка копирования ядра в {}: {e}", new_path.display()));
    }
    if let Ok(f) = tokio::fs::OpenOptions::new().write(true).open(&new_path).await {
        let _ = f.sync_all().await;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(&new_path, std::fs::Permissions::from_mode(0o755)).await;

        // До rename выполняем ограниченный по времени (5 с) smoke-запуск скачанного бинарника,
        // вне зависимости от prev_cfg.enabled.
        let mut smoke_cmd = tokio::process::Command::new(&new_path);
        smoke_cmd
            .env_remove("CSQTT_PASSWORD")
            .stdin(Stdio::null())
            .kill_on_drop(true);
        let test_run = tokio::time::timeout(Duration::from_secs(5), smoke_cmd.output()).await;
        let smoke_err = match test_run {
            Ok(Ok(out)) => {
                if out.status.code().is_none() {
                    Some("Ядро csqtt-client не запускается на этом процессоре (завершено сигналом)".to_string())
                } else {
                    None
                }
            }
            Ok(Err(e)) => Some(format!(
                "Ядро csqtt-client не запускается на этом процессоре ({e})"
            )),
            Err(_) => Some("Таймаут (5 с) при пробном smoke-запуске ядра csqtt-client".to_string()),
        };
        if let Some(err_msg) = smoke_err {
            let _ = tokio::fs::remove_file(&new_path).await;
            if prev_cfg.enabled && target_path.is_file() {
                state.vkturn.restart(prev_cfg, state.clone()).await;
            }
            return Err(err_msg);
        }
    }
    if let Err(e) = tokio::fs::rename(&new_path, &target_path).await {
        let _ = tokio::fs::remove_file(&new_path).await;
        if had_bak {
            let _ = tokio::fs::copy(&bak_path, &target_path).await;
        }
        if prev_cfg.enabled && target_path.is_file() {
            state.vkturn.restart(prev_cfg, state.clone()).await;
        }
        return Err(format!("Ошибка атомарной замены {}: {e}", target_path.display()));
    }

    // 4. Фиксируем новый Fleet-эталон до рестарта, чтобы apply_wan_marks не откатил ядро
    state
        .vkturn
        .set_fleet_core_override(core_tag.to_string(), sha_expected.clone());

    // 5. Если VK-туннель был включён — перезапускаем и проверяем здоровье с жёстким лимитом итераций
    if prev_cfg.enabled {
        state.vkturn.restart(prev_cfg.clone(), state.clone()).await;
        let mut healthy = false;
        const MAX_HEALTH_POLLS: usize = 8;
        for poll_idx in 0..MAX_HEALTH_POLLS {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let rt = state.vkturn.rt.read().await;
            match evaluate_core_health_poll(
                rt.phase,
                rt.tunnel_ready(),
                rt.pid.is_some(),
                poll_idx,
                MAX_HEALTH_POLLS,
            ) {
                HealthPollDecision::Healthy => {
                    healthy = true;
                    break;
                }
                HealthPollDecision::Failed => {
                    healthy = false;
                    break;
                }
                HealthPollDecision::Continue => {}
            }
        }
        if !healthy {
            crate::log_w!("[Fleet OTA] Новое ядро csqtt-client ({core_tag}) не прошло проверку здоровья — откат на .bak");
            state.vkturn.stop().await;
            kill_stale_from_pidfile().await;
            if had_bak && bak_path.is_file() {
                let _ = tokio::fs::rename(&bak_path, &target_path).await;
            } else {
                let _ = tokio::fs::remove_file(&target_path).await;
            }
            match prev_override {
                Some((t, s)) => state.vkturn.set_fleet_core_override(t, s),
                None => state.vkturn.clear_fleet_core_override(),
            }
            state.vkturn.restart(prev_cfg, state.clone()).await;
            return Err(format!(
                "Новое ядро csqtt-client ({core_tag}) не прошло проверку здоровья; выполнен откат на .bak"
            ));
        }
    }

    Ok(format!("Ядро csqtt-client ({core_tag}) установлено через Fleet OTA"))
}

// ---------- Тесты ----------

