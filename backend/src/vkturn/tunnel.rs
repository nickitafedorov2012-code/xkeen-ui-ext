use std::collections::BTreeSet;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};
use crate::config::VkTurnConfig;
use super::*;

/// Лимиты размеров runtime-коллекций для защиты от раздувания RAM потоком событий (BUG-201).
pub const MAX_WAN_STREAMS: usize = 32;
pub const MAX_DTLS_TRACKED_WORKERS: usize = (MAX_WORKERS as usize) * 2;

/// Единый источник актуального `peer` с приоритетом `active_profile(cfg)` над legacy `cfg.peer` (BUG-206).
pub fn effective_peer(cfg: &VkTurnConfig) -> &str {
    active_profile(cfg)
        .map(|p| p.peer.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| cfg.peer.trim())
}

/// Единый источник актуального `password` с приоритетом `active_profile(cfg)` над legacy `cfg.password` (BUG-206).
pub fn effective_password(cfg: &VkTurnConfig) -> &str {
    active_profile(cfg)
        .map(|p| p.password.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(cfg.password.as_str())
}

/// Аргументы передаются МАССИВОМ, без shell — никакой подстановки команд. Пароля здесь нет:
/// он уходит в `CSQTT_PASSWORD` (см. client_env).
pub fn build_client_args_with_hashes(cfg: &VkTurnConfig, hashes: &[String]) -> Vec<String> {
    build_client_args_for_uds(cfg, hashes, &new_tun_uds_name())
}

pub(super) fn new_tun_uds_name() -> String {
    format!("{TUN_UDS_NAME}_{}", crate::auth::random_hex(8))
}

pub(super) fn build_client_args_for_uds(cfg: &VkTurnConfig, hashes: &[String], uds_name: &str) -> Vec<String> {
    let initial = if cfg.turn_transport.eq_ignore_ascii_case("tcp") { "tcp" } else { "udp" };
    build_client_args_for_uds_with_transport(cfg, hashes, uds_name, initial)
}

pub(super) fn build_client_args_for_uds_with_transport(
    cfg: &VkTurnConfig,
    hashes: &[String],
    uds_name: &str,
    transport: &str,
) -> Vec<String> {
    build_client_args_for_uds_with_transport_and_salt(cfg, hashes, uds_name, transport, "")
}

pub fn build_client_args_for_uds_with_transport_and_salt(
    cfg: &VkTurnConfig,
    hashes: &[String],
    uds_name: &str,
    transport: &str,
    salt: &str,
) -> Vec<String> {
    let tr = if transport.eq_ignore_ascii_case("tcp") { "tcp" } else { "udp" };
    let (auth_mode, hash_mode) = resolve_effective_auth_modes(cfg);
    let peer = effective_peer(cfg);
    let mut args = vec![
        "-peer".into(),
        peer.to_string(),
        "-n".into(),
        effective_workers_for_transport(cfg, tr).to_string(),
        "-listen".into(),
        "127.0.0.1:0".into(),
        "-tun-uds".into(),
        uds_name.into(),
        "-captcha-mode".into(),
        "auto".into(),
        "-obfs".into(),
        normalize_obfs_mode(&cfg.obfs_mode).into(),
        "-turn-transport".into(),
        tr.into(),
        "-vk-auth-mode".into(),
        auth_mode.into(),
        "-vk-hash-mode".into(),
        hash_mode.into(),
        "-srtp-mode".into(),
        normalize_srtp_mode(&cfg.srtp_mode).into(),
        "-fingerprint".into(),
        normalize_fingerprint(&cfg.fingerprint).into(),
        "-client-ids".into(),
        normalize_client_ids(&cfg.client_ids),
    ];
    if cfg.exact_workers {
        args.push("--exact-workers".into());
    }
    if cfg.extra_threads {
        args.push("--runtime-threads".into());
        args.push("4".into());
    }
    if !cfg.device_id.trim().is_empty() {
        args.push("--device-id".into());
        args.push(cfg.device_id.trim().to_string());
    }
    if cfg.allow_hash_redistribution {
        args.push("--allow-hash-redistribution".into());
    }
    let cert_fp = active_profile(cfg)
        .and_then(|p| p.cert_fingerprint.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| cfg.server_cert_fingerprint.trim());
    if let Ok(norm_fp) = validate_server_cert_fingerprint(cert_fp) {
        if !norm_fp.is_empty() {
            args.push("--server-cert-fingerprint".into());
            args.push(norm_fp);
        }
    }
    if hash_mode != "auto_js" && auth_mode != "vk_teams" {
        let mut clean_hashes: Vec<String> = Vec::new();
        for h in hashes {
            let trimmed = h.trim();
            if !trimmed.is_empty() && !clean_hashes.iter().any(|x| x == trimmed) {
                clean_hashes.push(trimmed.to_string());
            }
            if clean_hashes.len() >= MAX_LINKS {
                break;
            }
        }
        if !clean_hashes.is_empty() {
            args.push("-vk".into());
            args.push(clean_hashes.join(","));
        }
    }
    if !salt.trim().is_empty() {
        args.push("-salt".into());
        args.push(salt.trim().to_string());
    }
    let custom_ips = effective_custom_turn_ips(cfg);
    if !custom_ips.is_empty() {
        args.push("-custom-turn-ips".into());
        args.push(custom_ips);
    }
    if cfg.generation_id > 0 {
        args.push("-gen".into());
        args.push(cfg.generation_id.to_string());
    }
    // Внутренняя маршрутизация ядра focsq (передаётся ТОЛЬКО если явно включена пользователем)
    if cfg.domain_routing {
        args.push("--domain-routing".into());
        if cfg.exclude_ru_zones {
            args.push("--exclude-ru-zones".into());
        }
        if cfg.template_domains {
            args.push("--template-domains".into());
        }
        if cfg.domain_whitelist {
            args.push("--domain-whitelist".into());
        }
        if !cfg.direct_domains.trim().is_empty() {
            args.push("--direct-domains".into());
            args.push(cfg.direct_domains.trim().to_string());
        }
    }
    if cfg.ip_routing {
        args.push("--ip-routing".into());
        if cfg.ip_whitelist {
            args.push("--ip-whitelist".into());
        }
        if !cfg.direct_ips.trim().is_empty() {
            args.push("--direct-ips".into());
            args.push(cfg.direct_ips.trim().to_string());
        }
    }
    args.extend(gooby_cli_args(cfg.gooby_enabled, tr, &cfg.gooby_strategy));
    args
}

pub fn build_client_args(cfg: &VkTurnConfig) -> Vec<String> {
    build_client_args_with_hashes(cfg, &call_hashes(cfg))
}

/// Переменные окружения, реально поддерживаемые `csqtt-client@0e90df2` (`CSQTT_PASSWORD`, `CSQTT_EVENTS`, `CSQTT_TRAFFIC_DIAGNOSTICS`).
pub fn client_env_with_hashes(cfg: &VkTurnConfig, _hashes: &[String], _salt: &str) -> Vec<(&'static str, String)> {
    vec![
        ("CSQTT_EVENTS", "1".into()),
        ("CSQTT_PASSWORD", effective_password(cfg).to_string()),
        ("CSQTT_TRAFFIC_DIAGNOSTICS", "1".into()),
    ]
}

/// Переменные окружения клиента.
pub fn client_env(cfg: &VkTurnConfig) -> Vec<(&'static str, String)> {
    client_env_with_hashes(cfg, &call_hashes(cfg), "")
}

// ---------- Разбор вывода клиента и состояние ----------

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VkTurnPhase {
    Disabled,
    NotInstalled,
    Starting,
    Authorizing,
    SolvingCaptcha,
    Connected,
    /// процесс жив, но активных соединений 0
    Degraded,
    CaptchaRequired,
    LinkInvalid,
    /// сервер csqtt отклонил пароль (неверный, истёк, деактивирован)
    AuthFailed,
    /// требуется вход/переавторизация в аккаунте VK (tokenInvalid 5/28/1116 или error_code=960 в vkcalls)
    AuthRequired,
    /// рукопожатие с сервером на VPS не проходит
    ServerUnreachable,
    Crashed,
    Backoff,
}

#[derive(Debug, Clone, Serialize)]
pub struct VkTurnRuntime {
    pub phase: VkTurnPhase,
    pub pid: Option<u32>,
    pub connected_streams: u32,
    pub bytes_up: u64,
    pub bytes_down: u64,
    pub restarts: u32,
    pub last_error: Option<String>,
    pub error_source: Option<&'static str>,
    pub error_reason: Option<&'static str>,
    /// Адрес туннеля, выданный сервером (TUNCONF).
    pub tunnel_ip: Option<Ipv4Addr>,
    /// DNS, который сервер предлагает внутри туннеля.
    pub tunnel_dns: Option<String>,
    /// Дескриптор TUN передан текущему процессу клиента.
    pub tun_attached: bool,
    pub tun_configured: bool,
    /// Фактически используемый транспорт до TURN-серверов ("udp" | "tcp").
    pub active_transport: &'static str,
    /// Число потоков, успешно завершивших DTLS-SRTP рукопожатие в текущем запуске.
    pub dtls_ok_streams: u32,
    /// Число потоков, упавших в WRAP-SRTP (входящих 0) / ошибку DTLS в текущем запуске.
    pub dtls_fallback_streams: u32,
    pub wan_streams: std::collections::BTreeMap<String, i32>,
    pub target_workers: u32,
    pub startup_progress: Option<String>,
    pub network_suspect: bool,
    pub gooby_active: bool,
    pub gooby_strategy: Option<String>,
    pub traffic_tx_bps: u64,
    pub traffic_rx_bps: u64,
    pub idle_scaled_down: bool,
    pub tcp_shaping_suspect: bool,
    pub rss_kb: Option<u64>,
    pub circuit_breaker_until: Option<i64>,
    #[serde(skip)]
    pub(super) dtls_ok_workers: BTreeSet<u32>,
    #[serde(skip)]
    pub(super) dtls_fallback_workers: BTreeSet<u32>,
    #[serde(skip)]
    pub run_generation: u64,
    /// Адреса TURN, которые ВК выдал клиенту — для исключений в iptables.
    #[serde(skip)]
    pub turn_ips: BTreeSet<Ipv4Addr>,
    #[serde(skip)]
    pub started_at: Option<Instant>,
    #[serde(skip)]
    pub last_progress_at: Option<Instant>,
    #[serde(skip)]
    pub zero_streams_since: Option<Instant>,
    /// Подряд оставшиеся без ответа запросы GETCONF при живом DTLS (признак неверного пароля).
    #[serde(skip)]
    pub getconf_silent: u32,
    #[serde(skip)]
    pub fatal_protocol: bool,
    #[serde(skip)]
    pub worker_recovery: WorkerRecoveryPolicy,
    pub log_tail: VecDeque<String>,
}

impl Default for VkTurnRuntime {
    fn default() -> Self {
        Self {
            phase: VkTurnPhase::Disabled,
            pid: None,
            connected_streams: 0,
            bytes_up: 0,
            bytes_down: 0,
            restarts: 0,
            last_error: None,
            error_source: None,
            error_reason: None,
            tunnel_ip: None,
            tunnel_dns: None,
            tun_attached: false,
            tun_configured: false,
            active_transport: "udp",
            dtls_ok_streams: 0,
            dtls_fallback_streams: 0,
            wan_streams: std::collections::BTreeMap::new(),
            target_workers: 0,
            startup_progress: None,
            network_suspect: false,
            gooby_active: false,
            gooby_strategy: None,
            traffic_tx_bps: 0,
            traffic_rx_bps: 0,
            idle_scaled_down: false,
            tcp_shaping_suspect: false,
            rss_kb: None,
            circuit_breaker_until: None,
            dtls_ok_workers: BTreeSet::new(),
            dtls_fallback_workers: BTreeSet::new(),
            run_generation: 0,
            turn_ips: BTreeSet::new(),
            started_at: None,
            last_progress_at: None,
            zero_streams_since: None,
            getconf_silent: 0,
            fatal_protocol: false,
            worker_recovery: WorkerRecoveryPolicy::default(),
            log_tail: VecDeque::with_capacity(LOG_TAIL),
        }
    }
}

impl VkTurnRuntime {
    /// Туннель готов принимать трафик Mihomo: сервер выдал адрес и TUN передан клиенту.
    pub fn tunnel_ready(&self) -> bool {
        self.tunnel_ip.is_some() && self.tun_attached && self.tun_configured
    }
}

/// Источник строки вывода клиента: события `__CSQTT_EVENT__|` принимаются ТОЛЬКО из stdout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamSource {
    Stdout,
    Stderr,
}

/// Что надзору нужно сделать в ответ на строку вывода клиента.
#[derive(Debug, Clone, PartialEq)]
pub enum LineEffect {
    None,
    /// Клиент ждёт ответ на запрос WebView-капчи в stdin.
    CaptchaSolve,
    /// Сервер выдал адрес туннеля: настроить csq0 и передать клиенту дескриптор TUN.
    TunConfig { ip: Ipv4Addr, dns: Option<String> },
    /// Неустранимая ошибка (FATAL_AUTH / FATAL_PROTOCOL) — немедленная остановка без цикла ретраев.
    FatalStop,
    /// Проверить доступность сети VK (ACTIVE_ZERO / NETWORK_SUSPECT) и отправить PAUSE/RESUME.
    NetworkProbe,
    /// Звонок ВК недоступен (CALL_UNAVAILABLE) — пересоздать звонки.
    CallUnavailable { hash: String, code: i64 },
    /// Сервер запросил перезапуск (SERVER_RESTART).
    ServerRestart,
    /// Квота TURN-аллокаций (STUN error 486) — снизить потоки через SCALE_WORKERS.
    StunQuota486,
    /// Временная ошибка REST API VK (API 1104 / VCHAT_EXTERNAL_API_ERROR) — backoff без сброса токена.
    VkApiTempError,
}

/// Состояния, которые объясняют паузу пользователю: перебор client_id не должен прятать их за «Подключаюсь…».
pub(super) fn is_sticky(phase: VkTurnPhase) -> bool {
    matches!(
        phase,
        VkTurnPhase::CaptchaRequired
            | VkTurnPhase::LinkInvalid
            | VkTurnPhase::AuthFailed
            | VkTurnPhase::AuthRequired
            | VkTurnPhase::ServerUnreachable
    )
}

pub(super) fn push_log(rt: &mut VkTurnRuntime, line: String) {
    if rt.log_tail.len() >= LOG_TAIL {
        rt.log_tail.pop_front();
    }
    rt.log_tail.push_back(line);
}

/// Сервер промолчал на GETCONF: тайм-аут не доказывает отказ в авторизации.
pub(super) fn note_getconf_silent(rt: &mut VkTurnRuntime) {
    rt.getconf_silent = rt.getconf_silent.saturating_add(1);
    if rt.getconf_silent >= GETCONF_SILENT_THRESHOLD
        && rt.connected_streams == 0
        && !matches!(rt.phase, VkTurnPhase::CaptchaRequired | VkTurnPhase::LinkInvalid | VkTurnPhase::AuthFailed)
    {
        rt.phase = VkTurnPhase::ServerUnreachable;
        rt.last_error = Some(SERVER_SILENT_ON_PASSWORD.into());
        rt.error_source = Some("network");
        rt.error_reason = Some("server_timeout");
    }
}

/// `__CSQTT_STREAM__|{json}`: успешные этапы в журнал не пишем (это сотни строк JSON в минуту),
/// ошибки — коротко и по-человечески.
fn apply_stream_line(rt: &mut VkTurnRuntime, payload: &str) {
    let Some(diag) = StreamDiagnosticParser::parse(payload) else {
        return;
    };
    let status = diag.status.to_ascii_lowercase();
    if diag.stage == "getconf" {
        match status.as_str() {
            "ok" => rt.getconf_silent = 0,
            "timeout" => note_getconf_silent(rt),
            "error" if diag.reason.to_lowercase().contains("timeout") => note_getconf_silent(rt),
            _ => {}
        }
    }
    if diag.stage == "dtls" {
        let worker = diag.worker;
        match status.as_str() {
            "ok" => {
                rt.dtls_fallback_workers.remove(&worker);
                rt.dtls_ok_workers.insert(worker);
                rt.dtls_ok_streams = rt.dtls_ok_workers.len() as u32;
                rt.dtls_fallback_streams = rt.dtls_fallback_workers.len() as u32;
            }
            "error" | "timeout" | "fallback" if !rt.dtls_ok_workers.contains(&worker) => {
                rt.dtls_fallback_workers.insert(worker);
                rt.dtls_fallback_streams = rt.dtls_fallback_workers.len() as u32;
            }
            _ => {}
        }
    }
    if matches!(status.as_str(), "error" | "timeout" | "fallback") {
        push_log(rt, redact_line(&format!("[ПОТОК #{}] {}: {}", diag.worker, diag.stage, diag.reason)));
    }
}

fn apply_traffic_line(rt: &mut VkTurnRuntime, payload: &str, now: Instant) {
    let Some(t) = TrafficDiagnosticParser::parse(payload) else {
        return;
    };
    if let Some(up) = t.bytes_up {
        rt.bytes_up = up;
    }
    if let Some(down) = t.bytes_down {
        rt.bytes_down = down;
    }
    if let Some(tx) = t.tx_bps {
        rt.traffic_tx_bps = tx;
    }
    if let Some(rx) = t.rx_bps {
        rt.traffic_rx_bps = rx;
    }
    if let Some(active) = t.active {
        rt.connected_streams = active;
        if active > 0 {
            rt.network_suspect = false;
            set_connected(rt);
        } else {
            rt.zero_streams_since.get_or_insert(now);
            if rt.phase == VkTurnPhase::Connected {
                rt.phase = VkTurnPhase::Degraded;
            }
        }
    }
}

fn extract_worker_id(line: &str) -> Option<u32> {
    static WORKER_RE: std::sync::OnceLock<regex_lite::Regex> = std::sync::OnceLock::new();
    let re = WORKER_RE.get_or_init(|| {
        regex_lite::Regex::new(r"(?i)(?:worker[=\s#]*|поток[=\s#]*|#)(\d{1,4})").unwrap()
    });
    re.captures(line).and_then(|c| c[1].parse::<u32>().ok())
}

/// Чистая функция: решает, пора ли в режиме `auto` переключить транспорт с UDP на TCP
/// из-за массового провала DTLS-рукопожатий (резка/потери крупных UDP-пакетов на LTE/ТСПУ)
/// или при срабатывании детектора blackhole.
pub fn should_fallback_to_tcp(
    turn_transport: &str,
    current_transport: &str,
    elapsed: Duration,
    dtls_ok: u32,
    dtls_fallback: u32,
    blackhole_hit: bool,
) -> bool {
    if !turn_transport.trim().eq_ignore_ascii_case("auto") || current_transport != "udp" {
        return false;
    }
    if blackhole_hit {
        return true;
    }
    if elapsed < Duration::from_secs(25) {
        return false;
    }
    (dtls_fallback >= 2 && dtls_ok == 0) || (dtls_fallback >= 3 && dtls_ok.saturating_mul(2) < dtls_fallback)
}

fn set_connected(rt: &mut VkTurnRuntime) {
    rt.getconf_silent = 0;
    rt.phase = VkTurnPhase::Connected;
    rt.zero_streams_since = None;
    rt.last_error = None;
    rt.error_source = None;
    rt.error_reason = None;
}

/// `TUNCONF:<ip>:<dns>:<…>` → адрес и DNS туннеля (protocol.rs сервера: `TUNCONF:{ip}:{dns}:0:stream-v1`).
pub fn parse_tunconf(config: &str) -> Option<(Ipv4Addr, Option<String>)> {
    let rest = config.trim().strip_prefix("TUNCONF:")?;
    let mut fields = rest.splitn(3, ':');
    let ip: Ipv4Addr = fields.next()?.trim().parse().ok()?;
    if ip.is_unspecified() || ip.is_loopback() || ip.is_multicast() {
        return None;
    }
    let dns = fields
        .next()
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty() && d.split(',').all(|x| x.trim().parse::<Ipv4Addr>().is_ok()));
    Some((ip, dns))
}

/// Чистая функция — покрыта тестами на строках из исходников csqtt.
pub fn apply_log_line(rt: &mut VkTurnRuntime, line: &str, now: Instant) -> LineEffect {
    apply_log_line_with_source(rt, line, now, StreamSource::Stdout)
}

/// Разбор строки с учётом источника: `__CSQTT_EVENT__|` обрабатывается СТРОГО из `StreamSource::Stdout`.
pub fn apply_log_line_with_source(
    rt: &mut VkTurnRuntime,
    line: &str,
    now: Instant,
    source: StreamSource,
) -> LineEffect {
    let line = line.trim_end_matches('\r');
    let t = line.trim();
    if t.is_empty() {
        return LineEffect::None;
    }

    if let Some(rest) = t.strip_prefix(EVENT_PREFIX) {
        if source != StreamSource::Stdout {
            push_log(rt, redact_line("[WARN] Игнорировано событие __CSQTT_EVENT__ из stderr"));
            return LineEffect::None;
        }
        let (kind, payload) = rest.split_once('|').unwrap_or((rest, ""));
        let json: serde_json::Value = serde_json::from_str(payload).unwrap_or(serde_json::Value::Null);
        return apply_event(rt, kind, &json, now);
    }
    if let Some(payload) = t.strip_prefix(STREAM_PREFIX) {
        apply_stream_line(rt, payload);
        return LineEffect::None;
    }
    if let Some(payload) = t.strip_prefix(TRAFFIC_PREFIX) {
        apply_traffic_line(rt, payload, now);
        return LineEffect::None;
    }

    if t.starts_with(CAPTCHA_SOLVE_PREFIX) {
        // В строке session_token и redirect_uri капчи — в лог не пишем.
        push_log(rt, "[КАПЧА] Клиент просит окно капчи — на роутере его нет, продолжаю автоматическое решение".into());
        if rt.connected_streams == 0 && !is_sticky(rt.phase) {
            rt.phase = VkTurnPhase::SolvingCaptcha;
        }
        return LineEffect::CaptchaSolve;
    }

    push_log(rt, redact_line(line));
    learn_turn_ips(rt, line);

    if let Some(gooby) = GoobyLogParser::parse_line(line) {
        rt.gooby_active = gooby.active;
        if gooby.strategy.is_some() {
            rt.gooby_strategy = gooby.strategy;
        }
    }

    if line.contains("WRAP-SRTP") && line.contains("входящих 0") {
        let worker_id = extract_worker_id(line).unwrap_or(0);
        if !rt.dtls_ok_workers.contains(&worker_id) {
            rt.dtls_fallback_workers.insert(worker_id);
            rt.dtls_fallback_streams = rt.dtls_fallback_workers.len() as u32;
        }
    }

    let no_streams = rt.connected_streams == 0;
    if line.contains("FATAL_PROTOCOL") {
        rt.fatal_protocol = true;
        rt.phase = VkTurnPhase::Crashed;
        rt.last_error = Some("Несовместимая версия протокола сервера и клиента csqtt (FATAL_PROTOCOL)".into());
        rt.error_source = Some("csqtt");
        rt.error_reason = Some("protocol_mismatch");
        return LineEffect::FatalStop;
    } else if line.contains("DENIED:device_mismatch") || line.contains("device_mismatch") {
        rt.phase = VkTurnPhase::AuthFailed;
        rt.last_error = Some("Ключ привязан к другому устройству — создайте отдельный доступ на сервере".into());
        rt.error_source = Some("csqtt");
        rt.error_reason = Some("device_mismatch");
        return LineEffect::FatalStop;
    } else if line.contains("invalid_worker_count") {
        rt.phase = VkTurnPhase::Crashed;
        rt.last_error = Some("Сервер отклонил количество потоков (invalid_worker_count) — уменьшите число потоков в настройках ядра".into());
        rt.error_source = Some("csqtt");
        rt.error_reason = Some("invalid_worker_count");
        return LineEffect::FatalStop;
    } else if line.contains("FATAL_AUTH") {
        rt.phase = VkTurnPhase::AuthFailed;
        rt.last_error = Some(auth_error_text(line).into());
        rt.error_source = Some("csqtt");
        rt.error_reason = Some(password_error_reason(line));
        return LineEffect::FatalStop;
    } else if line.contains("User was deleted or banned")
        || line.contains("API 18:")
        || line.contains("error_code=18 ")
        || line.contains("error_code=18,")
    {
        rt.phase = VkTurnPhase::AuthRequired;
        rt.last_error = Some("Аккаунт VK заблокирован или заморожен (API 18). Не входите в аккаунт 48 часов, используйте другой прогретый аккаунт.".into());
        rt.error_source = Some("vk");
        rt.error_reason = Some("account_banned");
        return LineEffect::FatalStop;
    } else if line.contains("API 1104")
        || line.contains("error_code=1104")
        || line.contains("VCHAT_EXTERNAL_API_ERROR")
    {
        if no_streams && !is_sticky(rt.phase) {
            rt.phase = VkTurnPhase::Backoff;
        }
        rt.last_error = Some("Временный сбой REST API ВКонтакте (API 1104) — повторяю попытку с задержкой".into());
        rt.error_source = Some("vk");
        rt.error_reason = Some("api_temp_error");
        return LineEffect::VkApiTempError;
    } else if line.contains("User authorization failed")
        || line.contains("API 5:")
        || line.contains("error_code=5 ")
        || line.contains("error_code=28")
        || line.contains("error_code=1116")
        || line.contains("tokenInvalid")
    {
        rt.phase = VkTurnPhase::AuthRequired;
        rt.last_error = Some("Токен VK недействителен или отозван. Обновите вход во вкладке «Авторизация VK» — туннель запустится автоматически.".into());
        rt.error_source = Some("vk");
        rt.error_reason = Some("token_invalid");
        return LineEffect::FatalStop;
    } else if line.contains("error_code=960") {
        rt.phase = VkTurnPhase::AuthRequired;
        rt.last_error = Some("VK отклонил анонимный вход (error_code=960). Авторизуйтесь во вкладке «Авторизация VK» и выберите режим «Авто ВК».".into());
        rt.error_source = Some("vk");
        rt.error_reason = Some("vkcalls_960");
        return LineEffect::FatalStop;
    } else if line.contains("STUN error 486") || line.contains("486 Allocation Quota Reached") {
        rt.last_error = Some("Превышена квота TURN-аллокаций VK (STUN 486) — снижаю число потоков".into());
        rt.error_source = Some("vk");
        rt.error_reason = Some("stun_quota_486");
        return LineEffect::StunQuota486;
    } else if line.contains("WRAP_AUTH_TIMEOUT") {
        if no_streams && rt.phase != VkTurnPhase::AuthFailed {
            rt.phase = VkTurnPhase::ServerUnreachable;
            rt.error_source = Some("network");
            rt.error_reason = Some("server_timeout");
            rt.last_error = Some(
                "Сервер csqtt на VPS не отвечает: проверьте адрес, порт и пароль подключения (при неверном пароле сервер молчит)".into(),
            );
        }
    } else if is_getconf_timeout_line(line) {
        note_getconf_silent(rt);
    } else if is_call_unavailable_line(line) {
        if no_streams {
            rt.phase = VkTurnPhase::LinkInvalid;
        }
        rt.last_error = Some("Ссылка на звонок ВК не работает: звонок завершён или удалён".into());
        rt.error_source = Some("vk");
        rt.error_reason = Some("call_unavailable");
    } else if is_captcha_failed_line(line) {
        if no_streams {
            rt.phase = VkTurnPhase::CaptchaRequired;
        }
        rt.last_error = Some("ВК требует подтвердить «я не робот», автоматически пройти проверку не удалось".into());
        rt.error_source = Some("vk");
        rt.error_reason = Some("captcha_required");
    } else if line.contains("[КАПЧА]") || line.contains("[Captcha]") {
        if no_streams && !is_sticky(rt.phase) {
            rt.phase = VkTurnPhase::SolvingCaptcha;
        }
    } else if line.contains("[VKCalls]")
        || line.contains("[VK Auth]")
        || line.contains("Запрос кредов")
        || line.contains("[DTLS]")
        || line.contains("[HANDSHAKE]")
    {
        if no_streams && !is_sticky(rt.phase) && rt.phase != VkTurnPhase::SolvingCaptcha {
            rt.phase = VkTurnPhase::Authorizing;
        }
    } else if line.contains("[ФАТАЛ]") || line.contains("Нужен пароль") || line.contains("Нет хешей VK") {
        rt.phase = VkTurnPhase::Crashed;
        rt.last_error = Some(redact_line(line));
        rt.error_source = Some("csqtt");
        rt.error_reason = Some("client_error");
    }
    LineEffect::None
}

pub(super) fn apply_event(rt: &mut VkTurnRuntime, kind: &str, json: &serde_json::Value, now: Instant) -> LineEffect {
    match kind {
        "READY" => {
            rt.connected_streams = rt.connected_streams.max(1);
            rt.network_suspect = false;
            set_connected(rt);
        }
        "WORKERS" => {
            if let Some(w) = json.get("workers").and_then(|v| v.as_u64()) {
                rt.target_workers = w as u32;
            }
        }
        "PROGRESS" => {
            if let Some(k) = json.get("kind").and_then(|v| v.as_str()) {
                rt.startup_progress = Some(k.to_string());
            }
            rt.last_progress_at = Some(now);
        }
        "DTLS" => {
            let worker = json.get("worker").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let msg = json.get("message").and_then(|v| v.as_str()).unwrap_or("");
            let lower = msg.to_lowercase();
            let is_fail = lower.contains("не состоял")
                || lower.contains("did not finish")
                || lower.contains("fallback")
                || lower.contains("timeout")
                || lower.contains("timed out")
                || lower.contains("error")
                || lower.contains("fail")
                || lower.contains("отмен")
                || lower.contains("ошибк");
            let is_ok = lower == "ok"
                || lower.contains("успеш")
                || lower.contains("established")
                || lower.contains("success");
            if is_fail {
                if !rt.dtls_ok_workers.contains(&worker)
                    && rt.dtls_fallback_workers.len() < MAX_DTLS_TRACKED_WORKERS
                {
                    rt.dtls_fallback_workers.insert(worker);
                    rt.dtls_fallback_streams = rt.dtls_fallback_workers.len() as u32;
                }
            } else if is_ok {
                rt.dtls_fallback_workers.remove(&worker);
                if rt.dtls_ok_workers.len() < MAX_DTLS_TRACKED_WORKERS {
                    rt.dtls_ok_workers.insert(worker);
                }
                rt.dtls_ok_streams = rt.dtls_ok_workers.len() as u32;
                rt.dtls_fallback_streams = rt.dtls_fallback_workers.len() as u32;
            }
            if !msg.is_empty() {
                push_log(rt, redact_line(&format!("[DTLS #{worker}] {msg}")));
            }
        }
        "STATS" => {
            if let Some(up) = json.get("bytes_up").and_then(|v| v.as_i64()) {
                rt.bytes_up = up.max(0) as u64;
            }
            if let Some(down) = json.get("bytes_down").and_then(|v| v.as_i64()) {
                rt.bytes_down = down.max(0) as u64;
            }
            if let Some(ws) = json.get("wan_streams").and_then(|v| v.as_object()) {
                rt.wan_streams = ws
                    .iter()
                    .take(MAX_WAN_STREAMS)
                    .filter_map(|(k, v)| v.as_i64().map(|n| (k.clone(), n as i32)))
                    .collect();
            }
            // Не сбрасываем connected_streams в 0 при битом JSON (без поля active).
            // BUG-058: НЕ вызываем rt.worker_recovery.observe() здесь (иначе 1-секундные STATS
            // поглощают RestartDegraded и выставляют 300с кулдаун до 10-секундного тика supervise).
            if let Some(active_raw) = json.get("active").and_then(|v| v.as_i64()) {
                let active = active_raw.max(0) as u32;
                rt.connected_streams = active;
                if active > 0 {
                    rt.network_suspect = false;
                    set_connected(rt);
                } else {
                    rt.zero_streams_since.get_or_insert(now);
                    if rt.phase == VkTurnPhase::Connected {
                        rt.phase = VkTurnPhase::Degraded;
                    }
                }
            }
        }
        "ACTIVE_ZERO" => {
            rt.zero_streams_since.get_or_insert(now);
            if rt.phase == VkTurnPhase::Connected {
                rt.phase = VkTurnPhase::Degraded;
            }
            return LineEffect::NetworkProbe;
        }
        "NETWORK_SUSPECT" => {
            rt.network_suspect = true;
            push_log(rt, "[СЕТЬ] Обнаружены массовые таймауты — проверяю доступность VK".into());
            return LineEffect::NetworkProbe;
        }
        "SERVER_RESTART" => {
            push_log(rt, "[ТУННЕЛЬ] Сервер запросил перезапуск сессии".into());
            return LineEffect::ServerRestart;
        }
        "CALL_UNAVAILABLE" => {
            let hash = json.get("hash").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let code = json.get("code").and_then(|v| v.as_i64()).unwrap_or(0);
            push_log(rt, format!("[ЗВОНОК] Звонок недоступен (код {code}) — обновляю ссылку"));
            return LineEffect::CallUnavailable { hash, code };
        }
        "CAPTCHA_REQUEST" => {
            push_log(rt, "[КАПЧА] Клиент запросил капчу — на роутере продолжаю авто-решение".into());
            if rt.connected_streams == 0 && !is_sticky(rt.phase) {
                rt.phase = VkTurnPhase::SolvingCaptcha;
            }
            return LineEffect::CaptchaSolve;
        }
        "CONFIG" => {
            if let Some(conf) = json.get("config").and_then(|v| v.as_str()) {
                if let Some((ip, dns)) = parse_tunconf(conf) {
                    if rt.tunnel_ip != Some(ip) {
                        push_log(rt, format!("[ТУННЕЛЬ] Сервер выдал адрес {ip}"));
                    }
                    return LineEffect::TunConfig { ip, dns };
                }
            }
        }
        "TUN_LOST" => {
            rt.tun_attached = false;
            push_log(rt, "[ТУННЕЛЬ] Клиент потерял TUN-интерфейс — повторяю передачу".into());
            if let Some(ip) = rt.tunnel_ip {
                return LineEffect::TunConfig { ip, dns: rt.tunnel_dns.clone() };
            }
        }
        "ERROR" => {
            let msg = json.get("message").and_then(|v| v.as_str()).unwrap_or("ошибка клиента");
            let code = json.get("code").and_then(|v| v.as_str()).unwrap_or("");
            let fatal = json.get("fatal").and_then(|v| v.as_bool()).unwrap_or(false);
            push_log(rt, redact_line(&format!("[ОШИБКА] {msg}")));
            if code == "protocol_mismatch" || msg.contains("FATAL_PROTOCOL") {
                rt.fatal_protocol = true;
                rt.phase = VkTurnPhase::Crashed;
                rt.last_error = Some("Несовместимая версия протокола сервера и клиента csqtt (FATAL_PROTOCOL)".into());
                rt.error_source = Some("csqtt");
                rt.error_reason = Some("protocol_mismatch");
                return LineEffect::FatalStop;
            } else if code.contains("auth")
                || code == "device_mismatch"
                || msg.contains("FATAL_AUTH")
                || msg.contains("device_mismatch")
            {
                rt.phase = VkTurnPhase::AuthFailed;
                rt.last_error = Some(auth_error_text(msg).into());
                rt.error_source = Some("csqtt");
                rt.error_reason = Some(password_error_reason(msg));
                return LineEffect::FatalStop;
            } else if code == "invalid_worker_count" || msg.contains("invalid_worker_count") {
                rt.phase = VkTurnPhase::Crashed;
                rt.last_error = Some("Сервер отклонил количество потоков (invalid_worker_count) — уменьшите число потоков в настройках ядра".into());
                rt.error_source = Some("csqtt");
                rt.error_reason = Some("invalid_worker_count");
                return LineEffect::FatalStop;
            } else {
                rt.last_error = Some(redact_line(msg));
                rt.error_source = Some("csqtt");
                rt.error_reason = Some("client_error");
                if fatal {
                    rt.phase = VkTurnPhase::Crashed;
                    return LineEffect::FatalStop;
                }
            }
        }
        _ => {}
    }
    LineEffect::None
}

/// Тексты отказов сервера csqtt (protocol.rs клиента: wrong_password / expired / deactivated / device_mismatch).
fn auth_error_text(line: &str) -> &'static str {
    let l = line.to_lowercase();
    if l.contains("device_mismatch") {
        "Ключ привязан к другому устройству — создайте отдельный доступ на сервере"
    } else if l.contains("неверный пароль") || l.contains("invalid password") || l.contains("wrong_password") {
        "Сервер csqtt отклонил пароль подключения: пароль неверный"
    } else if l.contains("истёк") || l.contains("expired") {
        "Срок действия пароля подключения истёк — получите новый у владельца сервера"
    } else if l.contains("деактивирован") || l.contains("deactivated") {
        "Пароль подключения отключён на сервере csqtt"
    } else {
        "Сервер csqtt отказал в доступе"
    }
}

fn password_error_reason(line: &str) -> &'static str {
    let text = line.to_lowercase();
    if text.contains("device_mismatch") { "device_mismatch" }
    else if text.contains("expired") || text.contains("истёк") { "password_expired" }
    else if text.contains("deactivated") || text.contains("деактивирован") { "password_deactivated" }
    else if text.contains("wrong_password") || text.contains("invalid password") || text.contains("неверный пароль") { "password_invalid" }
    else { "authentication_rejected" }
}

/// Текстовые строки ядра focsq о таймауте GETCONF (focsq не шлёт `__CSQTT_STREAM__|`).
fn is_getconf_timeout_line(line: &str) -> bool {
    let lower = line.to_lowercase();
    (lower.contains("getconf")
        && (lower.contains("timeout") || lower.contains("таймаут") || lower.contains("timed out")))
        || line.contains("[GETCONF][RETRY]")
}

/// Ошибки ВК «звонок недоступен».
fn is_call_unavailable_line(line: &str) -> bool {
    line.contains("VK returns error:")
        || line.contains("VK call is unavailable")
        || line.contains("non-retryable call error")
        || line.contains("хеш мёртв")
        || line.contains("Call not found")
}

/// Автоматическое решение капчи окончательно не удалось.
fn is_captcha_failed_line(line: &str) -> bool {
    line.contains("CAPTCHA_WAIT_REQUIRED")
        || line.contains("FATAL_CAPTCHA")
        || line.contains("[Captcha] Solve failed")
        || line.contains("[Captcha] Max attempts reached")
}

/// Адреса TURN из строк лога клиента: `turn_server.urls[0]=95.163.34.143:19302`, `[TURN] Подключение к …`,
/// `TURN: [95.163.34.143:19302 …]`, `Relay: 95.163.34.131:62836`.
/// Принимаются только адреса из известных подсетей TURN (исключая RFC 6890 special-use).
fn learn_turn_ips(rt: &mut VkTurnRuntime, line: &str) {
    if !line.contains("TURN") && !line.contains("turn") && !line.contains("Relay") {
        return;
    }
    static TURN_IP_RE: std::sync::OnceLock<regex_lite::Regex> = std::sync::OnceLock::new();
    let re = TURN_IP_RE.get_or_init(|| {
        regex_lite::Regex::new(r"(?:^|[^0-9.])(\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}):\d{2,5}").unwrap()
    });
    for c in re.captures_iter(line) {
        if let Ok(ip) = c[1].parse::<Ipv4Addr>() {
            if is_valid_turn_subnet_ip(ip) && rt.turn_ips.len() < MAX_TURN_IPS {
                rt.turn_ips.insert(ip);
            }
        }
    }
}

/// Ссылки на звонок, токены, секреты и публичные IP не пишем в лог панели целиком.
pub fn redact_line(line: &str) -> String {
    use std::sync::OnceLock;
    static RE_LINKS: OnceLock<regex_lite::Regex> = OnceLock::new();
    static RE_VK1A: OnceLock<regex_lite::Regex> = OnceLock::new();
    static RE_BOOTSTRAP: OnceLock<regex_lite::Regex> = OnceLock::new();
    static RE_JSON_SEC: OnceLock<regex_lite::Regex> = OnceLock::new();
    static RE_KV_SEC: OnceLock<regex_lite::Regex> = OnceLock::new();
    static RE_HASHES: OnceLock<regex_lite::Regex> = OnceLock::new();
    static RE_IPV4: OnceLock<regex_lite::Regex> = OnceLock::new();
    static RE_CSQTT: OnceLock<regex_lite::Regex> = OnceLock::new();
    static RE_BEARER: OnceLock<regex_lite::Regex> = OnceLock::new();

    let links = RE_LINKS.get_or_init(|| regex_lite::Regex::new(r"(call/join/)([A-Za-z0-9_\-]{4})[A-Za-z0-9_\-]*").unwrap());
    let vk1a = RE_VK1A.get_or_init(|| regex_lite::Regex::new(r"vk1\.a\.[A-Za-z0-9_\-\.]+").unwrap());
    let bootstrap = RE_BOOTSTRAP.get_or_init(|| regex_lite::Regex::new(r"VK_JS_BOOTSTRAP:[^\s]+").unwrap());
    let json_sec = RE_JSON_SEC.get_or_init(|| {
        regex_lite::Regex::new(r#"(?i)("(?:token|access_token|session_token|success_token|session_key|password|credential|secret|salt)"\s*:\s*")([^"]+)(")"#).unwrap()
    });
    let kv_sec = RE_KV_SEC.get_or_init(|| {
        regex_lite::Regex::new(r#"(?i)((?:session_token|access_token|success_token|session_key|token|password|credential|secret|salt)=)[^&\s\]"']+"#).unwrap()
    });
    let hashes = RE_HASHES.get_or_init(|| regex_lite::Regex::new(r"((?:хеш|hash)[^:\n]{0,12}:\s*)([A-Za-z0-9_\-]{4})[A-Za-z0-9_\-]{4,}").unwrap());
    let ipv4 = RE_IPV4.get_or_init(|| regex_lite::Regex::new(r"\b(\d{1,3}\.\d{1,3})\.(\d{1,3}\.\d{1,3})\b").unwrap());

    let out = links.replace_all(line, "$1$2…");
    let csqtt = RE_CSQTT.get_or_init(|| regex_lite::Regex::new(r#"(?i)csqtt://[^\s\]\)"']+"#).unwrap());
    let bearer = RE_BEARER.get_or_init(|| regex_lite::Regex::new(r"(?i)(\bBearer\s+)[A-Za-z0-9_\-\.~\+/=]+").unwrap());
    let out = csqtt.replace_all(&out, "csqtt://<скрыто>");
    let out = bearer.replace_all(&out, "${1}[REDACTED]");
    let out = vk1a.replace_all(&out, "vk1.a.***");
    let out = bootstrap.replace_all(&out, "VK_JS_BOOTSTRAP:<скрыто>");
    let out = json_sec.replace_all(&out, "${1}[REDACTED]${3}");
    let out = kv_sec.replace_all(&out, "${1}[REDACTED]");
    let out = hashes.replace_all(&out, "$1$2…");
    ipv4.replace_all(&out, |caps: &regex_lite::Captures| {
        let full = &caps[0];
        if let Ok(ip) = full.parse::<Ipv4Addr>() {
            if !is_rfc6890_special_ipv4(ip) {
                return format!("{}.*.*", &caps[1]);
            }
        }
        full.to_string()
    })
    .to_string()
}

/// Сколько ждать без единого активного соединения, прежде чем перезапустить клиент.
pub fn stall_limit(phase: VkTurnPhase) -> Duration {
    match phase {
        VkTurnPhase::AuthFailed => Duration::from_secs(15),
        VkTurnPhase::LinkInvalid => Duration::from_secs(20),
        VkTurnPhase::CaptchaRequired => Duration::from_secs(45),
        VkTurnPhase::SolvingCaptcha => Duration::from_secs(300),
        _ => Duration::from_secs(120),
    }
}

// ---------- YAML для Mihomo ----------

fn is_ipv4(s: &str) -> bool {
    s.parse::<Ipv4Addr>().is_ok()
}

/// Содержимое file-провайдера `vkturn`: трафик узла уходит в TUN-интерфейс клиента csqtt.
/// Значений пользователя в нём нет — YAML-инъекция невозможна.
pub fn render_provider_yaml() -> String {
    format!("proxies:\n  - name: \"{PROXY_NAME}\"\n    type: direct\n    interface-name: {TUN_IFACE}\n    routing-mark: {ROUTE_TABLE}\n    ip-version: ipv4\n    udp: false\n    tfo: false\n")
}

/// Отключает принудительный `tfo: true` внутри секции `proxy-providers -> vkturn` существующего `config.yaml`,
/// не затрагивая остальные провайдеры и оставляя YAML без изменений, если правок не требуется.
pub fn normalize_vkturn_provider_in_yaml(yaml: &str) -> String {
    let eol = if yaml.contains("\r\n") { "\r\n" } else { "\n" };
    let had_trailing_eol = yaml.ends_with('\n');
    let mut in_providers = false;
    let mut vkturn_indent: Option<usize> = None;
    let mut changed = false;
    let mut out: Vec<String> = Vec::new();

    for line in yaml.lines() {
        let trimmed = line.trim();
        let indent = line.len() - line.trim_start_matches(' ').len();

        if indent == 0 && !trimmed.is_empty() && !trimmed.starts_with('#') {
            in_providers = trimmed == "proxy-providers:";
            vkturn_indent = None;
            out.push(line.to_string());
            continue;
        }

        if in_providers && !trimmed.is_empty() && !trimmed.starts_with('#') {
            if let Some(vi) = vkturn_indent {
                if indent <= vi {
                    vkturn_indent = None;
                }
            }
            if vkturn_indent.is_none() && trimmed == format!("{PROVIDER_ID}:") {
                vkturn_indent = Some(indent);
                out.push(line.to_string());
                continue;
            }
            if vkturn_indent.is_some() {
                let (before_comment, comment_part) = match line.find('#') {
                    Some(idx) => (&line[..idx], &line[idx..]),
                    None => (line, ""),
                };
                if before_comment.trim() == "tfo: true" {
                    let prefix = &before_comment[..before_comment.len() - before_comment.trim_start().len()];
                    let suffix_ws = &before_comment[before_comment.trim_end().len()..];
                    out.push(format!("{prefix}tfo: false{suffix_ws}{comment_part}"));
                    changed = true;
                    continue;
                }
            }
        }

        out.push(line.to_string());
    }

    if !changed {
        return yaml.to_string();
    }
    let mut joined = out.join(eol);
    if had_trailing_eol && !joined.ends_with(eol) {
        joined.push_str(eol);
    }
    joined
}

fn is_valid_rule_host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    if host.contains(['\n', '\r', ',', ':', ' ', '\t']) || host.chars().any(|c| c.is_control()) {
        return false;
    }
    is_ipv4(host)
        || host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

/// Извлекает `(host, port)` из `cfg.peer` с поддержкой схем (`csqtt://host:port/path`), IPv4, доменов и `[IPv6]:port`.
pub fn parse_peer_host_port(raw: &str) -> Option<(String, u16)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_scheme = match trimmed.split_once("://") {
        Some((_, rest)) => rest,
        None => trimmed,
    };
    let authority = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim();
    let authority = match authority.rsplit_once('@') {
        Some((_, hostport)) => hostport,
        None => authority,
    };
    let (host, port_str) = if let Some(rest) = authority.strip_prefix('[') {
        let (ipv6, after) = rest.split_once(']')?;
        let port_str = after.strip_prefix(':')?;
        (ipv6, port_str)
    } else {
        authority.rsplit_once(':')?
    };
    let port: u16 = port_str.trim().parse().ok()?;
    if port == 0 {
        return None;
    }
    let clean_host = host.trim();
    if clean_host.is_empty() {
        return None;
    }
    Some((clean_host.to_string(), port))
}

pub const VPS_UDP_GROUP_NAME: &str = "🛡️ VK-VPS UDP";
pub const VPS_UDP_GROUP_BEGIN: &str = "# --- AUTO-VKTURN-UDP-BEGIN ---";
pub const VPS_UDP_GROUP_END: &str = "# --- AUTO-VKTURN-UDP-END ---";

fn non_vkturn_udp_providers(yaml: &str) -> Vec<String> {
    crate::routing::parse_provider_names(yaml)
        .into_iter()
        .filter(|p| {
            !p.eq_ignore_ascii_case(PROVIDER_ID)
                && !p.eq_ignore_ascii_case("__free_sub_probe")
        })
        .collect()
}

fn remove_vps_udp_group(yaml: &str) -> String {
    let eol = if yaml.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = Vec::new();
    let mut skip = false;
    for line in yaml.lines() {
        let t = line.trim();
        if t == VPS_UDP_GROUP_BEGIN {
            skip = true;
            continue;
        }
        if t == VPS_UDP_GROUP_END {
            skip = false;
            continue;
        }
        if !skip {
            out.push(line);
        }
    }
    let mut joined = out.join(eol);
    if yaml.ends_with('\n') && !joined.ends_with(eol) {
        joined.push_str(eol);
    }
    joined
}

fn apply_vps_udp_group(yaml: &str, providers: &[String]) -> Result<String, String> {
    crate::routing::validate_marker_pair(yaml, VPS_UDP_GROUP_BEGIN, VPS_UDP_GROUP_END)?;
    let cleaned = remove_vps_udp_group(yaml);
    if providers.is_empty() {
        return Ok(cleaned);
    }
    let eol = if cleaned.contains("\r\n") { "\r\n" } else { "\n" };
    let mut block_lines = vec![
        format!("  {VPS_UDP_GROUP_BEGIN}"),
        format!("  - name: \"{VPS_UDP_GROUP_NAME}\""),
        "    type: url-test".to_string(),
        "    url: https://www.gstatic.com/generate_204".to_string(),
        "    interval: 180".to_string(),
        "    tolerance: 100".to_string(),
        "    use:".to_string(),
    ];
    for p in providers {
        block_lines.push(format!("      - {p}"));
    }
    block_lines.push(format!("  {VPS_UDP_GROUP_END}"));
    let block = block_lines.join(eol);

    let mut out = Vec::new();
    let mut inserted = false;
    for line in cleaned.lines() {
        out.push(line.to_string());
        if !inserted && line.trim_end() == "proxy-groups:" {
            out.push(block.clone());
            inserted = true;
        }
    }
    if !inserted {
        return Ok(cleaned);
    }
    let mut joined = out.join(eol);
    if cleaned.ends_with('\n') && !joined.ends_with(eol) {
        joined.push_str(eol);
    }
    Ok(joined)
}

/// Правила DIRECT в начало `rules:`, чтобы трафик к TURN, VK API и к порту VPS никогда не ушёл в туннель или петлю,
/// а UDP-сервисы на IP самого VPS (при наличии `udp_target`) шли через резервный UDP-провайдер вместо `vkturn` (`udp: false`).
pub fn rules_block_with_udp_target(cfg: &VkTurnConfig, udp_target: Option<&str>) -> String {
    let mut lines = vec![format!("  {RULES_BEGIN}")];
    for c in VK_TURN_CIDRS {
        lines.push(format!("  - IP-CIDR,{c},DIRECT,no-resolve"));
    }
    for host in VK_API_HOSTS {
        lines.push(format!("  - DOMAIN,{host},DIRECT"));
    }
    if let Some((clean_host, port)) = parse_peer_host_port(&cfg.peer) {
        if is_ipv4(&clean_host) {
            lines.push(format!(
                "  - AND,((IP-CIDR,{clean_host}/32,no-resolve),(DST-PORT,{port})),DIRECT"
            ));
            if let Some(target) = udp_target {
                lines.push(format!(
                    "  - AND,((IP-CIDR,{clean_host}/32,no-resolve),(NETWORK,UDP)),{target}"
                ));
            }
        } else if clean_host.parse::<std::net::Ipv6Addr>().is_ok() {
            lines.push(format!(
                "  - AND,((IP-CIDR6,{clean_host}/128,no-resolve),(DST-PORT,{port})),DIRECT"
            ));
            if let Some(target) = udp_target {
                lines.push(format!(
                    "  - AND,((IP-CIDR6,{clean_host}/128,no-resolve),(NETWORK,UDP)),{target}"
                ));
            }
        } else if is_valid_rule_host(&clean_host) {
            lines.push(format!(
                "  - AND,((DOMAIN,{clean_host}),(DST-PORT,{port})),DIRECT"
            ));
            if let Some(target) = udp_target {
                lines.push(format!(
                    "  - AND,((DOMAIN,{clean_host}),(NETWORK,UDP)),{target}"
                ));
            }
        }
    }
    lines.push(format!("  {RULES_END}"));
    lines.join("\n")
}

/// Правила DIRECT в начало `rules:`, чтобы трафик к TURN, VK API и к порту VPS никогда не ушёл в туннель или петлю.
pub fn rules_block(cfg: &VkTurnConfig) -> String {
    rules_block_with_udp_target(cfg, None)
}

/// Сделано по образцу apply_rules в routing.rs:
/// идемпотентно, с validate_marker_pair, с сохранением CRLF, блок вставляется сразу после строки `rules:`.
pub fn apply_rules(yaml: &str, cfg: &VkTurnConfig) -> Result<String, String> {
    crate::routing::validate_marker_pair(yaml, RULES_BEGIN, RULES_END)?;
    let mut cleaned = remove_rules(yaml);
    if !cfg.enabled {
        return Ok(cleaned);
    }
    let fallback_providers = non_vkturn_udp_providers(&cleaned);
    let has_groups_section = cleaned.lines().any(|l| l.trim_end() == "proxy-groups:");
    let udp_target = if !fallback_providers.is_empty() && has_groups_section {
        cleaned = apply_vps_udp_group(&cleaned, &fallback_providers)?;
        Some(VPS_UDP_GROUP_NAME)
    } else {
        None
    };
    let eol = if cleaned.contains("\r\n") { "\r\n" } else { "\n" };
    let block = rules_block_with_udp_target(cfg, udp_target).replace('\n', eol);
    let mut out = Vec::new();
    let mut inserted = false;
    for line in cleaned.lines() {
        out.push(line.to_string());
        if !inserted && line.trim_end() == "rules:" {
            out.push(block.clone());
            inserted = true;
        }
    }
    if !inserted {
        return Err("В config.yaml нет секции rules:".into());
    }
    Ok(out.join(eol))
}

pub fn remove_rules(yaml: &str) -> String {
    let without_group = remove_vps_udp_group(yaml);
    let eol = if without_group.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = Vec::new();
    let mut skip = false;
    for line in without_group.lines() {
        let t = line.trim();
        if t == RULES_BEGIN {
            skip = true;
            continue;
        }
        if t == RULES_END {
            skip = false;
            continue;
        }
        if !skip {
            out.push(line);
        }
    }
    out.join(eol)
}

// ---------- Исключения в iptables ----------
//
// XKeen вешает цепочку `xkeen_mask` на OUTPUT (собственный трафик роутера), Zapret — `zapret`
// на OUTPUT для TCP 80/443. Соединения самого клиента к TURN и к VPS не должны попадать ни в прокси
// (петля), ни под десинхронизацию nfqws. Правило RETURN в начале этих цепочек выводит их из обработки.

pub const IPT_COMMENT: &str = "xkeen-route-vkturn";

/// Адреса, к которым клиент подключается сам. Только константы и разобранные Ipv4Addr — без инъекций.
pub fn exempt_destinations(peer_ipv4: Option<Ipv4Addr>, turn_ips: &BTreeSet<Ipv4Addr>) -> Vec<String> {
    let mut v: Vec<String> = VK_NETWORK_CIDRS.iter().map(|c| c.to_string()).collect();
    let in_vk_subnet = |ip: &Ipv4Addr| VK_NETWORK_CIDRS.iter().any(|cidr| super::ipv4_in_cidr(*ip, cidr));
    for ip in turn_ips.iter().filter(|ip| !in_vk_subnet(ip)) {
        v.push(format!("{ip}/32"));
    }
    if let Some(ip) = peer_ipv4 {
        let s = format!("{ip}/32");
        if !v.contains(&s) {
            v.push(s);
        }
    }
    v
}

pub const VKTURN_CHAIN: &str = "XKEEN_VKTURN";

/// Идемпотентно: вставляет inline-правила `-j RETURN` с комментарием `{IPT_COMMENT}` в начало
/// `xkeen`, `xkeen_mask`, `XKEEN_BS`, `zapret` (чтобы пакет реально покидал вызывающую цепочку,
/// не попадая в TPROXY/NFQUEUE; `-j RETURN` из подцепочки лишь возвращал бы к правилу №2).
/// Одновременно зачищает legacy-подцепочку `XKEEN_VKTURN` при обновлении.
pub fn iptables_apply_script(dsts: &[String]) -> String {
    let list = dsts.join(" ");
    format!(
        r#"for tbl in mangle nat; do
  for ch in xkeen xkeen_mask XKEEN_BS zapret; do
    while iptables -w -t "$tbl" -D "$ch" -j {VKTURN_CHAIN} 2>/dev/null; do :; done
    iptables -w -t "$tbl" -nL "$ch" >/dev/null 2>&1 || continue
    iptables -w -t "$tbl" -C "$ch" -m mark --mark {ROUTE_TABLE} -m comment --comment {IPT_COMMENT} -j RETURN 2>/dev/null \
      || iptables -w -t "$tbl" -I "$ch" 1 -m mark --mark {ROUTE_TABLE} -m comment --comment {IPT_COMMENT} -j RETURN 2>/dev/null || true
    iptables -w -t "$tbl" -C "$ch" -o {TUN_IFACE} -m comment --comment {IPT_COMMENT} -j RETURN 2>/dev/null \
      || iptables -w -t "$tbl" -I "$ch" 1 -o {TUN_IFACE} -m comment --comment {IPT_COMMENT} -j RETURN 2>/dev/null || true
    iptables -w -t "$tbl" -C "$ch" -i {TUN_IFACE} -m comment --comment {IPT_COMMENT} -j RETURN 2>/dev/null \
      || iptables -w -t "$tbl" -I "$ch" 1 -i {TUN_IFACE} -m comment --comment {IPT_COMMENT} -j RETURN 2>/dev/null || true
    for dst in {list}; do
      case "$ch" in
        xkeen_mask|zapret)
          iptables -w -t "$tbl" -C "$ch" -d "$dst" -m comment --comment {IPT_COMMENT} -j RETURN 2>/dev/null \
            || iptables -w -t "$tbl" -I "$ch" 1 -d "$dst" -m comment --comment {IPT_COMMENT} -j RETURN 2>/dev/null || true
          ;;
      esac
    done
  done
  iptables -w -t "$tbl" -F {VKTURN_CHAIN} 2>/dev/null || true
  iptables -w -t "$tbl" -X {VKTURN_CHAIN} 2>/dev/null || true
done
for ch in OUTPUT FORWARD; do
  iptables -w -t filter -C "$ch" -o {TUN_IFACE} -p udp --dport 443 -m comment --comment {IPT_COMMENT} -j REJECT --reject-with icmp-port-unreachable 2>/dev/null \
    || iptables -w -t filter -I "$ch" 1 -o {TUN_IFACE} -p udp --dport 443 -m comment --comment {IPT_COMMENT} -j REJECT --reject-with icmp-port-unreachable 2>/dev/null || true
done"#
    )
}

/// Снимает все наши правила без `eval`: и inline-правила `--comment {IPT_COMMENT}`,
/// и legacy-подцепочку `XKEEN_VKTURN`.
pub fn iptables_remove_script() -> String {
    format!(
        r#"for tbl in mangle nat; do
  for ch in xkeen xkeen_mask XKEEN_BS zapret; do
    while iptables -w -t "$tbl" -D "$ch" -j {VKTURN_CHAIN} 2>/dev/null; do :; done
    iptables -w -t "$tbl" -S "$ch" 2>/dev/null | sed -n '/--comment {IPT_COMMENT}/s/^-A /-D /p' | (
      set -f
      while IFS= read -r rule; do
        [ -n "$rule" ] || continue
        set -- $rule
        iptables -w -t "$tbl" "$@" 2>/dev/null || true
      done
    )
  done
  iptables -w -t "$tbl" -F {VKTURN_CHAIN} 2>/dev/null || true
  iptables -w -t "$tbl" -X {VKTURN_CHAIN} 2>/dev/null || true
done
for ch in OUTPUT FORWARD; do
  while iptables -w -t filter -D "$ch" -o {TUN_IFACE} -p udp --dport 443 -m comment --comment {IPT_COMMENT} -j REJECT --reject-with icmp-port-unreachable 2>/dev/null; do :; done
  while iptables -w -t filter -D "$ch" -o {TUN_IFACE} -p udp --dport 443 -m comment --comment {IPT_COMMENT} -j REJECT 2>/dev/null; do :; done
done"#
    )
}

#[cfg(all(target_os = "linux", not(test)))]
async fn run_sh(script: &str) {
    #[cfg(target_os = "linux")]
    {
        // BUG-085: kill_on_drop(true) + 10s timeout, чтобы зависший iptables -w не вешал stop()/restart()
        let mut cmd = tokio::process::Command::new("sh");
        cmd.arg("-c").arg(script).kill_on_drop(true);
        let _ = tokio::time::timeout(Duration::from_secs(10), cmd.output()).await;
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = script;
    }
}

pub(super) async fn run_sh_checked(script: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let mut command = tokio::process::Command::new("sh");
        command.arg("-c").arg(script).kill_on_drop(true);
        let output = tokio::time::timeout(Duration::from_secs(5), command.output()).await
            .map_err(|_| "Превышено время настройки сетевых правил".to_string())?
            .map_err(|e| format!("Не удалось запустить настройку сетевых правил: {e}"))?;
        if !output.status.success() {
            return Err(format!("Не удалось настроить сетевые правила (код {:?})", output.status.code()));
        }
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = script;
        Ok(())
    }
}

/// IPv4 сервера на VPS: либо сам адрес из peer, либо результат DNS-запроса (таймаут 3 с).
pub async fn resolve_peer_ipv4(peer: &str) -> Option<Ipv4Addr> {
    let (host, port) = peer.trim().rsplit_once(':')?;
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return Some(ip);
    }
    let port: u16 = port.parse().ok()?;
    let addrs = tokio::time::timeout(Duration::from_secs(3), tokio::net::lookup_host((host, port)))
        .await
        .ok()?
        .ok()?;
    addrs
        .filter_map(|a| match a.ip() {
            std::net::IpAddr::V4(v4) => Some(v4),
            _ => None,
        })
        .next()
}

pub async fn apply_exemptions(peer: &str, turn_ips: &BTreeSet<Ipv4Addr>) {
    #[cfg(all(target_os = "linux", not(test)))]
    {
        let ip = resolve_peer_ipv4(peer).await;
        let _nf_lock = crate::system::acquire_netfilter_lock().await;
        run_sh(&iptables_apply_script(&exempt_destinations(ip, turn_ips))).await;
    }
    #[cfg(any(not(target_os = "linux"), test))]
    let _ = (peer, turn_ips);
}

pub async fn remove_exemptions() {
    #[cfg(all(target_os = "linux", not(test)))]
    {
        let _nf_lock = crate::system::acquire_netfilter_lock().await;
        run_sh(&iptables_remove_script()).await;
    }
}

// ---------- TUN-интерфейс csq0 ----------

/// Адрес туннеля на csq0 и маршрутизация сокетов, привязанных к интерфейсу (Mihomo `interface-name`).
/// В скрипт попадают только константы и разобранный Ipv4Addr.
/// Совместимо с Busybox на KeeneticOS: таблица < 255 и селектор dev вместо oif.
pub fn tun_configure_script(ip: Ipv4Addr) -> String {
    tun_configure_script_for_transport(ip, "udp")
}

pub fn tun_configure_script_for_transport(ip: Ipv4Addr, transport: &str) -> String {
    let (mtu, mss, other_mss) = if transport.eq_ignore_ascii_case("tcp") {
        (TUN_MTU_TCP, TUN_TCP_MSS_TCP, TUN_TCP_MSS)
    } else {
        (TUN_MTU, TUN_TCP_MSS, TUN_TCP_MSS_TCP)
    };
    format!(
        r#"set -e
ip rule show | sed -n 's/^40:.*from \([0-9.]*\) .*lookup {ROUTE_TABLE}.*/\1/p' | while read -r old_ip; do ip rule del pref 40 from "$old_ip" table {ROUTE_TABLE} 2>/dev/null || true; done
ip rule del pref {ROUTE_TABLE} dev {TUN_IFACE} table {ROUTE_TABLE} 2>/dev/null || true
ip rule del pref 45 fwmark {ROUTE_TABLE} table {ROUTE_TABLE} 2>/dev/null || true
ip route del default dev {TUN_IFACE} table {ROUTE_TABLE} 2>/dev/null || true
ip addr flush dev {TUN_IFACE} 2>/dev/null || true
existing_rules="$(ip rule show)"
if printf '%s\n' "$existing_rules" | grep -Eq '^(40|45|{ROUTE_TABLE}):'; then exit 1; fi
existing_routes="$(ip route show table {ROUTE_TABLE} 2>/dev/null || true)"
if [ -n "$existing_routes" ]; then exit 1; fi
addr_added=0; route_added=0; rule_dev=0; rule_src=0; rule_mark=0
cleanup() {{
  [ "$rule_mark" = 0 ] || ip rule del pref 45 fwmark {ROUTE_TABLE} table {ROUTE_TABLE} 2>/dev/null || true
  [ "$rule_src" = 0 ] || ip rule del pref 40 from {ip} table {ROUTE_TABLE} 2>/dev/null || true
  [ "$rule_dev" = 0 ] || ip rule del pref {ROUTE_TABLE} dev {TUN_IFACE} table {ROUTE_TABLE} 2>/dev/null || true
  [ "$route_added" = 0 ] || ip route del default dev {TUN_IFACE} table {ROUTE_TABLE} 2>/dev/null || true
  [ "$addr_added" = 0 ] || ip addr del {ip}/32 dev {TUN_IFACE} 2>/dev/null || true
}}
trap cleanup EXIT
ip addr add {ip}/32 dev {TUN_IFACE}; addr_added=1
ip link set dev {TUN_IFACE} mtu {mtu} up
ip route add default dev {TUN_IFACE} table {ROUTE_TABLE}; route_added=1
ip rule add dev {TUN_IFACE} table {ROUTE_TABLE} pref {ROUTE_TABLE}; rule_dev=1
ip rule add from {ip} table {ROUTE_TABLE} pref 40; rule_src=1
ip rule add fwmark {ROUTE_TABLE} table {ROUTE_TABLE} pref 45; rule_mark=1
echo 2 > /proc/sys/net/ipv4/conf/{TUN_IFACE}/rp_filter 2>/dev/null || true
echo 1 > /proc/sys/net/ipv4/tcp_mtu_probing 2>/dev/null || true
for ch in POSTROUTING OUTPUT; do
  while iptables -w -t mangle -D "$ch" -o {TUN_IFACE} -p tcp --tcp-flags SYN,RST SYN -m comment --comment {IPT_COMMENT} -j TCPMSS --set-mss {other_mss} 2>/dev/null; do :; done
  while iptables -w -t mangle -D "$ch" -o {TUN_IFACE} -p tcp --tcp-flags SYN,RST SYN -m comment --comment {IPT_COMMENT} -j TCPMSS --set-mss {LEGACY_TUN_TCP_MSS_TCP} 2>/dev/null; do :; done
  iptables -w -t mangle -C "$ch" -o {TUN_IFACE} -p tcp --tcp-flags SYN,RST SYN -m comment --comment {IPT_COMMENT} -j TCPMSS --set-mss {mss} 2>/dev/null \
    || iptables -w -t mangle -I "$ch" 1 -o {TUN_IFACE} -p tcp --tcp-flags SYN,RST SYN -m comment --comment {IPT_COMMENT} -j TCPMSS --set-mss {mss} 2>/dev/null || true
done
for ch in PREROUTING INPUT FORWARD; do
  while iptables -w -t mangle -D "$ch" -i {TUN_IFACE} -p tcp --tcp-flags SYN,RST SYN -m comment --comment {IPT_COMMENT} -j TCPMSS --set-mss {other_mss} 2>/dev/null; do :; done
  while iptables -w -t mangle -D "$ch" -i {TUN_IFACE} -p tcp --tcp-flags SYN,RST SYN -m comment --comment {IPT_COMMENT} -j TCPMSS --set-mss {LEGACY_TUN_TCP_MSS_TCP} 2>/dev/null; do :; done
  iptables -w -t mangle -C "$ch" -i {TUN_IFACE} -p tcp --tcp-flags SYN,RST SYN -m comment --comment {IPT_COMMENT} -j TCPMSS --set-mss {mss} 2>/dev/null \
    || iptables -w -t mangle -I "$ch" 1 -i {TUN_IFACE} -p tcp --tcp-flags SYN,RST SYN -m comment --comment {IPT_COMMENT} -j TCPMSS --set-mss {mss} 2>/dev/null || true
done
for ch in OUTPUT FORWARD; do
  iptables -w -t filter -C "$ch" -o {TUN_IFACE} -p udp --dport 443 -m comment --comment {IPT_COMMENT} -j REJECT --reject-with icmp-port-unreachable 2>/dev/null \
    || iptables -w -t filter -I "$ch" 1 -o {TUN_IFACE} -p udp --dport 443 -m comment --comment {IPT_COMMENT} -j REJECT --reject-with icmp-port-unreachable 2>/dev/null || true
done
trap - EXIT"#
    )
}

/// Снимает маршрутизацию туннеля (сам интерфейс исчезает, когда панель закрывает дескриптор TUN).
pub fn tun_teardown_script() -> String {
    tun_teardown_script_for_ip(None)
}

pub(super) fn tun_teardown_script_for_ip(ip: Option<Ipv4Addr>) -> String {
    let source_rule = ip.map(|ip| format!("ip rule del pref 40 from {ip} table {ROUTE_TABLE} 2>/dev/null || true\nip addr del {ip}/32 dev {TUN_IFACE} 2>/dev/null || true\n"))
        .unwrap_or_default();
    format!(
        "for ch in POSTROUTING OUTPUT; do
  while iptables -w -t mangle -D \"$ch\" -o {TUN_IFACE} -p tcp --tcp-flags SYN,RST SYN -m comment --comment {IPT_COMMENT} -j TCPMSS --set-mss {TUN_TCP_MSS} 2>/dev/null; do :; done
  while iptables -w -t mangle -D \"$ch\" -o {TUN_IFACE} -p tcp --tcp-flags SYN,RST SYN -m comment --comment {IPT_COMMENT} -j TCPMSS --set-mss {TUN_TCP_MSS_TCP} 2>/dev/null; do :; done
  while iptables -w -t mangle -D \"$ch\" -o {TUN_IFACE} -p tcp --tcp-flags SYN,RST SYN -m comment --comment {IPT_COMMENT} -j TCPMSS --set-mss {LEGACY_TUN_TCP_MSS_TCP} 2>/dev/null; do :; done
done
for ch in PREROUTING INPUT FORWARD; do
  while iptables -w -t mangle -D \"$ch\" -i {TUN_IFACE} -p tcp --tcp-flags SYN,RST SYN -m comment --comment {IPT_COMMENT} -j TCPMSS --set-mss {TUN_TCP_MSS} 2>/dev/null; do :; done
  while iptables -w -t mangle -D \"$ch\" -i {TUN_IFACE} -p tcp --tcp-flags SYN,RST SYN -m comment --comment {IPT_COMMENT} -j TCPMSS --set-mss {TUN_TCP_MSS_TCP} 2>/dev/null; do :; done
  while iptables -w -t mangle -D \"$ch\" -i {TUN_IFACE} -p tcp --tcp-flags SYN,RST SYN -m comment --comment {IPT_COMMENT} -j TCPMSS --set-mss {LEGACY_TUN_TCP_MSS_TCP} 2>/dev/null; do :; done
done
for ch in OUTPUT FORWARD; do
  while iptables -w -t filter -D \"$ch\" -o {TUN_IFACE} -p udp --dport 443 -m comment --comment {IPT_COMMENT} -j REJECT --reject-with icmp-port-unreachable 2>/dev/null; do :; done
  while iptables -w -t filter -D \"$ch\" -o {TUN_IFACE} -p udp --dport 443 -m comment --comment {IPT_COMMENT} -j REJECT 2>/dev/null; do :; done
done
ip rule del pref {ROUTE_TABLE} dev {TUN_IFACE} table {ROUTE_TABLE} 2>/dev/null || true
{source_rule}ip rule del pref 45 fwmark {ROUTE_TABLE} table {ROUTE_TABLE} 2>/dev/null || true
ip route del default dev {TUN_IFACE} table {ROUTE_TABLE} 2>/dev/null || true"
    )
}

#[cfg(test)]
pub(super) async fn apply_tun_config<F, Fut>(
    rt: &RwLock<VkTurnRuntime>, ip: Ipv4Addr, dns: Option<String>, apply: F,
) -> Result<(), String>
where
    F: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    apply_tun_config_for_transport(rt, ip, dns, "udp", apply).await
}

pub(super) async fn apply_tun_config_for_transport<F, Fut>(
    rt: &RwLock<VkTurnRuntime>, ip: Ipv4Addr, dns: Option<String>, transport: &str, apply: F,
) -> Result<(), String>
where
    F: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    let previous_ip = {
        let mut state = rt.write().await;
        if state.tun_configured && state.tunnel_ip == Some(ip) {
            state.tunnel_dns = dns;
            return Ok(());
        }
        let previous = if state.tun_configured { state.tunnel_ip } else { None };
        state.tun_configured = false;
        state.tun_attached = false;
        state.tunnel_ip = None;
        previous
    };
    let script = match previous_ip {
        Some(previous) => format!("{}\n{}", tun_teardown_script_for_ip(Some(previous)), tun_configure_script_for_transport(ip, transport)),
        None => tun_configure_script_for_transport(ip, transport),
    };
    apply(script).await?;
    let mut state = rt.write().await;
    state.tunnel_ip = Some(ip);
    state.tunnel_dns = dns;
    state.tun_configured = true;
    Ok(())
}

#[cfg(target_os = "linux")]
mod tun_sys {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

    #[cfg(any(target_arch = "mips", target_arch = "mips64", target_arch = "powerpc", target_arch = "powerpc64"))]
    const TUNSETIFF: u64 = 0x800454ca;
    #[cfg(not(any(target_arch = "mips", target_arch = "mips64", target_arch = "powerpc", target_arch = "powerpc64")))]
    const TUNSETIFF: u64 = 0x400454ca;
    const IFF_TUN: i16 = 0x0001;
    const IFF_NO_PI: i16 = 0x1000;

    #[repr(C)]
    struct IfReq {
        name: [u8; 16],
        flags: i16,
        _pad: [u8; 22],
    }

    /// Создаёт TUN-интерфейс (без заголовка PI — как VpnService на Android).
    pub fn create(name: &str) -> std::io::Result<OwnedFd> {
        let path = c"/dev/net/tun";
        let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let mut req = IfReq { name: [0; 16], flags: IFF_TUN | IFF_NO_PI, _pad: [0; 22] };
        let bytes = name.as_bytes();
        if bytes.len() >= req.name.len() {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "слишком длинное имя интерфейса"));
        }
        req.name[..bytes.len()].copy_from_slice(bytes);
        let rc = unsafe { libc::ioctl(fd.as_raw_fd(), TUNSETIFF as _, &mut req as *mut IfReq) };
        if rc < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(fd)
    }

    /// Передаёт дескриптор TUN клиенту csqtt по абстрактному unix-сокету (SCM_RIGHTS) и ждёт подтверждения «1».
    pub fn send_fd(uds_name: &str, tun: RawFd) -> std::io::Result<()> {
        use std::io::Read;
        use std::os::linux::net::SocketAddrExt;
        let addr = std::os::unix::net::SocketAddr::from_abstract_name(uds_name.as_bytes())?;
        let mut stream = std::os::unix::net::UnixStream::connect_addr(&addr)?;
        stream.set_read_timeout(Some(std::time::Duration::from_secs(3)))?;

        let mut payload = [1u8];
        let mut iov = libc::iovec { iov_base: payload.as_mut_ptr().cast(), iov_len: 1 };
        let space = unsafe { libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) } as usize;
        // Выровненный по libc::cmsghdr буфер (защита от UB на aarch64/mips — BUG-207).
        #[repr(C)]
        union CmsgBuf {
            _align: libc::cmsghdr,
            buf: [u8; 64],
        }
        if space > std::mem::size_of::<CmsgBuf>() {
            return Err(std::io::Error::other(format!(
                "CMSG_SPACE ({space}) превышает размер CmsgBuf"
            )));
        }
        let mut control = CmsgBuf { buf: [0u8; 64] };
        let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = unsafe { control.buf.as_mut_ptr().cast() };
        msg.msg_controllen = space as _;
        unsafe {
            let cmsg = libc::CMSG_FIRSTHDR(&msg);
            if cmsg.is_null() {
                return Err(std::io::Error::other("CMSG_FIRSTHDR вернул null"));
            }
            (*cmsg).cmsg_level = libc::SOL_SOCKET;
            (*cmsg).cmsg_type = libc::SCM_RIGHTS;
            (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<RawFd>() as u32) as _;
            std::ptr::copy_nonoverlapping(
                &tun as *const RawFd as *const u8,
                libc::CMSG_DATA(cmsg),
                std::mem::size_of::<RawFd>(),
            );
        }
        let sent = unsafe { libc::sendmsg(stream.as_raw_fd(), &msg, libc::MSG_NOSIGNAL) };
        if sent < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut ack = [0u8; 1];
        stream.read_exact(&mut ack)?;
        if ack[0] != 1 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "клиент не подтвердил TUN"));
        }
        Ok(())
    }
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn retry_fd_send<F>(
    cancel: &std::sync::atomic::AtomicBool,
    attempts: usize,
    delay: Duration,
    mut send: F,
) -> Result<(), String>
where
    F: FnMut() -> Result<(), String>,
{
    let mut last = String::new();
    for _ in 0..attempts {
        if cancel.load(std::sync::atomic::Ordering::Acquire) { return Err("Передача TUN отменена".into()); }
        match send() {
            Ok(()) => return Ok(()),
            Err(e) => last = e,
        }
        let until = Instant::now() + delay;
        while Instant::now() < until {
            if cancel.load(std::sync::atomic::Ordering::Acquire) { return Err("Передача TUN отменена".into()); }
            std::thread::sleep(until.saturating_duration_since(Instant::now()).min(Duration::from_millis(50)));
        }
    }
    Err(format!("Клиент не принял TUN-интерфейс: {last}"))
}

/// Дескриптор TUN, которым владеет надзор. На других ОС (тесты на Windows) — пустышка.
pub(super) struct TunHandle {
    #[cfg(target_os = "linux")]
    fd: std::os::fd::OwnedFd,
}

impl TunHandle {
    pub(super) fn create() -> Result<Self, String> {
        #[cfg(target_os = "linux")]
        {
            tun_sys::create(TUN_IFACE)
                .map(|fd| Self { fd })
                .map_err(|e| format!("Не удалось создать TUN-интерфейс {TUN_IFACE}: {e}"))
        }
        #[cfg(not(target_os = "linux"))]
        {
            Ok(Self {})
        }
    }

    /// Копия дескриптора для фоновой передачи клиенту (надзор может закрыть свой раньше).
    pub(super) fn duplicate(&self) -> Result<TunHandle, String> {
        #[cfg(target_os = "linux")]
        {
            self.fd.try_clone().map(|fd| TunHandle { fd }).map_err(|e| format!("dup TUN: {e}"))
        }
        #[cfg(not(target_os = "linux"))]
        {
            Ok(TunHandle {})
        }
    }

    /// Блокирующая передача: клиент поднимает сокет не сразу после старта — до 60 попыток раз в 0,5 с.
    pub(super) fn send_to_client_blocking(&self, uds_name: &str, cancel: &std::sync::atomic::AtomicBool) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            retry_fd_send(cancel, 60, Duration::from_millis(500), || {
                tun_sys::send_fd(uds_name, self.fd.as_raw_fd()).map_err(|e| e.to_string())
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (uds_name, cancel);
            Err("TUN поддерживается только на Linux".into())
        }
    }
}

// ---------- Запись в config.json / config.yaml (одна транзакция) ----------

/// Сохраняет настройки VK-туннеля. Mihomo перечитывает конфигурацию только при изменении
/// правил или файла провайдера. Всё в одной транзакции ConfigTx.
pub async fn commit_vkturn<F>(state: &crate::AppState, mutate: F) -> Result<VkTurnConfig, String>
where
    F: FnOnce(&mut VkTurnConfig) -> Result<(), String>,
{
    let mut tx = crate::transaction::ConfigTx::begin(state)
        .await
        .map_err(|e| format!("Ошибка начала транзакции: {e}"))?;

    let mut new_cfg = tx.config().vkturn.clone();
    mutate(&mut new_cfg)?;
    tx.config_mut().vkturn = new_cfg.clone();
    if new_cfg.enabled {
        if !tx.config().whitelist_providers.iter().any(|p| p == PROVIDER_ID) {
            tx.config_mut().whitelist_providers.push(PROVIDER_ID.to_string());
        }
    } else {
        tx.config_mut().whitelist_providers.retain(|p| p != PROVIDER_ID);
    }

    let yaml = tx.read_yaml().await.map_err(|e| format!("Ошибка чтения config.yaml: {e}"))?;
    let has_prov = crate::routing::parse_provider_names(&yaml).iter().any(|p| p == PROVIDER_ID);
    let mut provider_changed = false;
    if new_cfg.enabled {
        let providers_dir = std::path::Path::new(&tx.config().mihomo.config_path)
            .parent()
            .map(|p| p.join("providers"))
            .unwrap_or_else(|| std::path::PathBuf::from("/opt/etc/mihomo/providers"));
        let prov_file = providers_dir.join(format!("{PROVIDER_ID}.yaml"));
        let provider_yaml = render_provider_yaml();
        provider_changed = match tokio::fs::read_to_string(&prov_file).await {
            Ok(current) => current != provider_yaml,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
            Err(e) => return Err(format!("Ошибка чтения файла провайдера VK-туннеля: {e}")),
        };
        if provider_changed {
            tx.set_extra_file(&prov_file, provider_yaml, true)
                .await
                .map_err(|e| format!("Ошибка записи файла провайдера VK-туннеля: {e}"))?;
        }
    }
    let yaml_with_prov = if new_cfg.enabled && !has_prov {
        crate::routing::add_file_provider_to_yaml(
            &yaml,
            PROVIDER_ID,
            &format!("./providers/{PROVIDER_ID}.yaml"),
            Some(tx.config().health_check_url()),
            Some(tx.config().mihomo.health_check_interval),
        )
        .map_err(|e| format!("Ошибка добавления провайдера в YAML: {e}"))?
    } else if !new_cfg.enabled && has_prov {
        crate::routing::delete_provider_from_yaml(&yaml, PROVIDER_ID).unwrap_or_else(|_| yaml.clone())
    } else {
        yaml.clone()
    };
    let yaml_with_prov = if new_cfg.enabled {
        let with_groups = crate::routing::add_provider_to_proxy_groups(&yaml_with_prov, PROVIDER_ID);
        normalize_vkturn_provider_in_yaml(&with_groups)
    } else {
        yaml_with_prov
    };

    let new_yaml = apply_rules(&yaml_with_prov, &new_cfg)
        .map_err(|e| format!("Ошибка применения правил маршрутизации VK-туннеля: {e}"))?;
    // Преобразование правил может убрать перевод строки в конце файла.
    let yaml_changed = new_yaml.trim_end_matches(['\r', '\n']) != yaml.trim_end_matches(['\r', '\n']);
    if yaml_changed {
        tx.set_yaml(new_yaml).map_err(|e| format!("Ошибка сохранения нового YAML: {e}"))?;
    }
    let result = if yaml_changed || provider_changed {
        tx.commit_and_reload().await
    } else {
        tx.commit_without_reload().await
    };
    result.map_err(|e| format!("Ошибка транзакции сохранения: {e}"))?;
    Ok(new_cfg)
}

/// Убирает узел VK-туннеля из активных селекторов Mihomo (`PROXY`, `🛡️ Whitelist`, `GLOBAL`),
/// если туннель выключен или сброшен, чтобы маршрутизация не зависла на мёртвом прокси.
pub async fn evacuate_vkturn_selectors(state: &crate::AppState) {
    let cfg = state.config.read().await.clone();
    let Ok(proxies) = crate::mihomo::get_proxies(&state.http, &cfg).await else { return };
    for group_name in ["PROXY", "🛡️ Whitelist", "GLOBAL"] {
        let Some(group) = proxies.get(group_name) else { continue };
        let typ = group.get("type").and_then(|t| t.as_str()).unwrap_or("");
        if !typ.eq_ignore_ascii_case("selector") {
            continue;
        }
        if group.get("now").and_then(|n| n.as_str()) != Some(PROXY_NAME) {
            continue;
        }
        let target = group
            .get("all")
            .and_then(|a| a.as_array())
            .and_then(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .find(|id| *id != PROXY_NAME && *id != "REJECT" && *id != "DIRECT")
                    .or_else(|| {
                        arr.iter()
                            .filter_map(|v| v.as_str())
                            .find(|id| *id != PROXY_NAME && *id != "REJECT")
                    })
                    .map(|s| s.to_string())
            });
        if let Some(target_node) = target {
            if let Err(e) = crate::mihomo::switch_selector(&state.http, &cfg, group_name, &target_node).await {
                crate::log_w!("[VK-туннель] Не удалось перевести селектор {group_name} с выключенного туннеля: {e}");
            } else {
                crate::log_i!("[VK-туннель] Селектор {group_name} автоматически переведён на '{target_node}'");
            }
        }
    }
}

/// Синхронизирует файл провайдера/YAML и фоновый супервизор VK-туннеля после восстановления бэкапа.
pub async fn sync_vkturn_after_restore(state: &crate::AppState) {
    let _update_guard = state.vkturn.config_update_lock.lock().await;
    let synced = match commit_vkturn(state, |_| Ok(())).await {
        Ok(c) => c,
        Err(e) => {
            crate::log_w!("[VK-туннель] Не удалось синхронизировать конфигурацию после восстановления бэкапа: {e}");
            state.config.read().await.vkturn.clone()
        }
    };
    if synced.enabled {
        state.vkturn.restart(synced, state.clone()).await;
    } else {
        state.vkturn.stop().await;
        evacuate_vkturn_selectors(state).await;
    }
}

#[cfg(test)]
mod vk_teams_tests {
    use super::*;

    #[test]
    fn regression_bug_122_redact_line_masks_csqtt_link_and_bearer() {
        let a = redact_line("profile csqtt://SecretPw@95.164.10.20:46000 applied");
        assert!(!a.contains("SecretPw") && !a.contains("95.164"), "{a}");
        assert!(a.contains("csqtt://<скрыто>"), "{a}");
        let b = redact_line("Authorization: Bearer abc.DEF-123_xyz");
        assert!(!b.contains("abc.DEF-123_xyz") && b.contains("Bearer [REDACTED]"), "{b}");
    }

    #[test]
    fn vk_teams_validation_and_client_args_do_not_require_token_or_links() {
        let cfg = VkTurnConfig {
            vk_auth_mode: "vk_teams".to_string(),
            vk_hash_mode: "auto_js".to_string(),
            vk_token: None,
            vk_js_bootstrap: String::new(),
            links: Vec::new(),
            peer: "144.31.78.99:46100".to_string(),
            ..VkTurnConfig::default()
        };

        assert!(validate_auth_source(&cfg).is_ok());
        assert!(format_vk_js_bootstrap_stdin_line(&cfg).is_none());
        assert!(VK_API_HOSTS.contains(&"u.myteam.vmailru.net"));
        assert!(VK_API_HOSTS.contains(&"myteam.mail.ru"));
        assert!(VK_API_HOSTS.contains(&"calls.okcdn.ru"));

        let args = build_client_args_for_uds_with_transport_and_salt(
            &cfg,
            &["unused_hash".to_string()],
            "xkeen_test_uds",
            "tcp",
            "salt123",
        );
        let auth_idx = args.iter().position(|a| a == "-vk-auth-mode").expect("-vk-auth-mode missing");
        assert_eq!(args.get(auth_idx + 1).map(String::as_str), Some("vk_teams"));
        assert!(!args.iter().any(|a| a == "-vk"), "vk_teams must not pass -vk hashes");
    }

    #[test]
    fn regression_bug_212_tunnel_reuses_single_ipv4_in_cidr() {
        let src = include_str!("tunnel.rs");
        let prod = &src[..src.find("#[cfg(test)]").unwrap_or(src.len())];
        assert!(
            !prod.contains("fn ipv4_in_cidr("),
            "tunnel.rs must reuse super::ipv4_in_cidr instead of duplicating it"
        );
        let mut turn_ips = BTreeSet::new();
        turn_ips.insert(Ipv4Addr::new(87, 240, 128, 10)); // inside VK CIDR
        turn_ips.insert(Ipv4Addr::new(1, 2, 3, 4)); // outside VK CIDR
        let exempt = exempt_destinations(Some(Ipv4Addr::new(9, 8, 7, 6)), &turn_ips);
        assert!(!exempt.iter().any(|e| e == "87.240.128.10/32"));
        assert!(exempt.iter().any(|e| e == "1.2.3.4/32"));
        assert!(exempt.iter().any(|e| e == "9.8.7.6/32"));
    }
}

