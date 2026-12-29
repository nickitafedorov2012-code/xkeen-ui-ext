use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::net::Ipv4Addr;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::RwLock;

static SHUTDOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn shutdown() {
    SHUTDOWN.store(true, std::sync::atomic::Ordering::Release);
}

/// Статус отдельного DNS-провайдера
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DnsProviderStatus {
    pub name: String,
    pub provider_type: String, // "udp" | "doh"
    pub is_substituting: bool, // Подменяет ли заблокированные IP
    pub last_latency_ms: Option<u64>,
    pub resolved_ips: Vec<String>,
    pub error: Option<String>,
    pub last_check: Option<String>,
}

/// Событие подсистемы Antigravity
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AntigravityEvent {
    pub time: String,
    pub message: String,
    pub level: String, // "info" | "warn" | "error" | "success"
}

/// Полный статус для REST API
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AntigravityStatus {
    pub enabled: bool,
    pub state: String, // "working" | "healing" | "disabled" | "error"
    pub current_route: String, // "direct" | "vpn" | "proxy"
    pub active_ip: Option<String>,
    pub latency_ms: Option<u64>,
    pub proxy_port: u16,
    pub proxy_enabled: bool,
    pub proxy_running: bool,
    pub health_check_interval: u64,
    pub mode: String,
    pub providers: Vec<DnsProviderStatus>,
    pub events: Vec<AntigravityEvent>,
    pub targets: Vec<String>,
    pub own_proxy: String,
    pub router_ip: Option<String>,
}

/// Проверка, является ли IP адрес внутренним, loopback, link-local, CGNAT, multicast или SSRF-уязвимым (M-15).
pub fn is_ssrf_ip(ip: std::net::IpAddr) -> bool {
    crate::safe_http::is_disallowed_ip(ip)
}

pub struct AntigravityManager {
    pub config: Arc<RwLock<Arc<crate::config::AppConfig>>>,
    pub state: Arc<RwLock<AntigravityInternalState>>,
    pub proxy_cancel_tx: Arc<tokio::sync::Mutex<Option<tokio::sync::watch::Sender<bool>>>>,
    pub proxy_task: Arc<tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>>>,
    http: reqwest::Client,
}

pub struct AntigravityInternalState {
    pub active_ip: Option<Ipv4Addr>,
    pub latency_ms: Option<u64>,
    pub consecutive_failures: u32,
    pub state_status: String,
    pub providers: Vec<DnsProviderStatus>,
    pub events: VecDeque<AntigravityEvent>,
    pub proxy_running: bool,
}

impl AntigravityInternalState {
    pub fn new() -> Self {
        Self {
            active_ip: None,
            latency_ms: None,
            consecutive_failures: 0,
            state_status: "disabled".into(),
            providers: Vec::new(),
            events: VecDeque::with_capacity(50),
            proxy_running: false,
        }
    }

    pub fn log(&mut self, msg: impl Into<String>, level: impl Into<String>) {
        let now = chrono::Local::now().format("%H:%M:%S").to_string();
        if self.events.len() >= 50 {
            self.events.pop_back();
        }
        self.events.push_front(AntigravityEvent {
            time: now,
            message: msg.into(),
            level: level.into(),
        });
    }
}

// Построение стандартного бинарного DNS-запроса (A-запись, RD=1)
pub fn build_dns_query(domain: &str, tx_id: u16) -> Vec<u8> {
    let mut buf = Vec::with_capacity(64);
    // Header
    buf.extend_from_slice(&tx_id.to_be_bytes()); // ID
    buf.extend_from_slice(&[0x01, 0x00]); // Flags: RD=1
    buf.extend_from_slice(&[0x00, 0x01]); // QDCOUNT: 1
    buf.extend_from_slice(&[0x00, 0x00]); // ANCOUNT: 0
    buf.extend_from_slice(&[0x00, 0x00]); // NSCOUNT: 0
    buf.extend_from_slice(&[0x00, 0x00]); // ARCOUNT: 0

    // Question
    for label in domain.split('.') {
        if label.is_empty() {
            continue;
        }
        buf.push(label.len() as u8);
        buf.extend_from_slice(label.as_bytes());
    }
    buf.push(0); // Terminator
    buf.extend_from_slice(&[0x00, 0x01]); // TYPE: A (1)
    buf.extend_from_slice(&[0x00, 0x01]); // CLASS: IN (1)
    buf
}

/// Пропуск доменного имени в DNS-пакете с поддержкой меток и сжатых указателей 0xC0 (RFC 1035).
/// Возвращает смещение в буфере сразу после конца имени.
pub fn skip_dns_name(buf: &[u8], mut pos: usize) -> Option<usize> {
    while pos < buf.len() {
        let b = buf[pos];
        if b == 0 {
            return Some(pos + 1);
        }
        if (b & 0xC0) == 0xC0 {
            // Сжатый указатель (2 байта). Указатель завершает имя в данном месте пакета.
            if pos + 2 <= buf.len() {
                return Some(pos + 2);
            } else {
                return None;
            }
        }
        let len = b as usize;
        if len > 63 || pos + 1 + len > buf.len() {
            return None;
        }
        pos += 1 + len;
    }
    None
}

// Разбор A-записей из ответа DNS с корректной поддержкой сжатых указателей 0xC0 (BUG-01)
pub fn parse_dns_a_records(buf: &[u8]) -> Vec<Ipv4Addr> {
    let mut ips = Vec::new();
    if buf.len() < 12 {
        return ips;
    }
    let qdcount = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;
    if ancount == 0 {
        return ips;
    }

    // Пропуск секции Question
    let mut pos = 12;
    let q_count = if qdcount == 0 { 1 } else { qdcount };
    for _ in 0..q_count {
        pos = match skip_dns_name(buf, pos) {
            Some(p) => p,
            None => return ips,
        };
        if pos + 4 > buf.len() {
            return ips;
        }
        pos += 4; // QTYPE(2) + QCLASS(2)
    }

    // Разбор Answers
    for _ in 0..ancount {
        pos = match skip_dns_name(buf, pos) {
            Some(p) => p,
            None => break,
        };
        if pos + 10 > buf.len() {
            break;
        }
        let atype = u16::from_be_bytes([buf[pos], buf[pos + 1]]);
        let rdlength = u16::from_be_bytes([buf[pos + 8], buf[pos + 9]]) as usize;
        pos += 10;
        if atype == 1 && rdlength == 4 && pos + 4 <= buf.len() {
            ips.push(Ipv4Addr::new(buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]));
        }
        if pos + rdlength > buf.len() {
            break;
        }
        pos += rdlength;
    }
    ips
}

/// Таблица официальных IPv4-подсетей Google (включая 172.253.0.0/16 и 192.178.0.0/15, Баг 22)
const GOOGLE_IPV4_CIDRS: &[([u8; 4], u8)] = &[
    ([172, 217, 0, 0], 16),
    ([172, 253, 0, 0], 16),
    ([142, 250, 0, 0], 15),
    ([192, 178, 0, 0], 15),
    ([216, 58, 0, 0], 16),
    ([216, 239, 0, 0], 16),
    ([74, 125, 0, 0], 16),
    ([173, 194, 0, 0], 16),
    ([209, 85, 0, 0], 16),
    ([108, 177, 0, 0], 16),
    ([64, 233, 0, 0], 16),
    ([66, 102, 0, 0], 16),
    ([66, 249, 0, 0], 16),
];

/// Классификация IP-адреса относительно эталонного DNS и подсетей Google (Баг 22)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpClass {
    Real,
    Substituted,
    Unknown,
}

pub fn classify_ip(ip: &Ipv4Addr, ref_ips: &[Ipv4Addr]) -> IpClass {
    if is_google_ip(ip) || ref_ips.contains(ip) {
        return IpClass::Real;
    }
    if ref_ips.is_empty() {
        return IpClass::Unknown;
    }
    IpClass::Substituted
}

/// Проверка, принадлежит ли IPv4-адрес официальным подсетям Google (Google APIs / Cloud Code)
pub fn is_google_ip(ip: &Ipv4Addr) -> bool {
    let ip_u32 = u32::from(*ip);
    GOOGLE_IPV4_CIDRS.iter().any(|&(net, prefix)| {
        let mask = if prefix == 0 { 0 } else { !0u32 << (32 - prefix) };
        (ip_u32 & mask) == (u32::from_be_bytes(net) & mask)
    })
}

async fn run_cmd(program: &str, args: &[&str]) -> Result<(), String> {
    match tokio::process::Command::new(program).args(args).output().await {
        Ok(out) => {
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                crate::log_d!("[ANTIGRAVITY] Команда {} {:?} завершилась с кодом {:?}: {}", program, args, out.status.code(), err.trim());
                Err(format!("Команда {program} {:?} статус {:?}: {}", args, out.status.code(), err.trim()))
            } else {
                Ok(())
            }
        }
        Err(e) => {
            crate::log_w!("[ANTIGRAVITY] Ошибка запуска команды {} {:?}: {}", program, args, e);
            Err(format!("Ошибка запуска {program} {:?}: {e}", args))
        }
    }
}

impl AntigravityManager {
    pub fn new(config: Arc<RwLock<Arc<crate::config::AppConfig>>>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap_or_default();

        Self {
            config,
            state: Arc::new(RwLock::new(AntigravityInternalState::new())),
            proxy_cancel_tx: Arc::new(tokio::sync::Mutex::new(None)),
            proxy_task: Arc::new(tokio::sync::Mutex::new(None)),
            http,
        }
    }

    /// Остановка HTTP CONNECT прокси с ожиданием завершения фоновой задачи (M-15, BUG-079).
    pub async fn stop_proxy(&self) {
        let old_tx = {
            let mut cancel_guard = self.proxy_cancel_tx.lock().await;
            cancel_guard.take()
        };
        if let Some(tx) = old_tx {
            let _ = tx.send(true);
        }
        let handle = {
            let mut task_guard = self.proxy_task.lock().await;
            task_guard.take()
        };
        if let Some(h) = handle {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), h).await;
        }
        let mut st = self.state.write().await;
        st.proxy_running = false;
    }

    /// Перезапуск HTTP CONNECT прокси на новом порту
    pub async fn restart_proxy(self: Arc<Self>, port: u16) {
        self.stop_proxy().await;
        self.start_proxy_async(port).await;
    }

    /// Получение эталонного DNS-сервера (из настроек AdGuard /etc/resolv.conf или 1.1.1.1:53)
    pub async fn get_reference_dns_server(&self) -> String {
        let cfg_dns = {
            let c = self.config.read().await;
            if !c.adguard.upstream_dns.is_empty() {
                c.adguard.upstream_dns.first().cloned()
            } else {
                None
            }
        };
        if let Some(dns) = cfg_dns {
            let trimmed = dns.trim();
            if let Ok(ip) = trimmed.parse::<Ipv4Addr>() {
                return format!("{ip}:53");
            }
        }

        #[cfg(target_os = "linux")]
        {
            if let Ok(resolv) = tokio::fs::read_to_string("/etc/resolv.conf").await {
                for line in resolv.lines() {
                    let line = line.trim();
                    if line.starts_with("nameserver") {
                        if let Some(ns) = line.strip_prefix("nameserver").map(str::trim) {
                            if let Ok(ip) = ns.parse::<Ipv4Addr>() {
                                if !ip.is_loopback() && !ip.is_unspecified() {
                                    return format!("{ip}:53");
                                }
                            }
                        }
                    }
                }
            }
        }

        "1.1.1.1:53".to_string()
    }

    /// Запрос по обычному UDP DNS
    async fn query_udp(&self, server: &str, domain: &str) -> Result<(Vec<Ipv4Addr>, u64), String> {
        let sock = UdpSocket::bind("0.0.0.0:0").await.map_err(|e| e.to_string())?;
        let target = if server.contains(':') {
            server.to_string()
        } else {
            format!("{server}:53")
        };
        let query = build_dns_query(domain, 0x4a11);
        let start = std::time::Instant::now();
        sock.send_to(&query, &target).await.map_err(|e| e.to_string())?;

        let mut buf = [0u8; 1024];
        let (len, _) = tokio::time::timeout(std::time::Duration::from_millis(2500), sock.recv_from(&mut buf))
            .await
            .map_err(|_| "Таймаут ожидания ответа".to_string())?
            .map_err(|e| e.to_string())?;

        let elapsed = start.elapsed().as_millis() as u64;
        let ips = parse_dns_a_records(&buf[..len]);
        Ok((ips, elapsed))
    }

    /// Запрос по DoH (RFC 8484)
    async fn query_doh(&self, url: &str, domain: &str) -> Result<(Vec<Ipv4Addr>, u64), String> {
        let query = build_dns_query(domain, 0x4a22);
        let start = std::time::Instant::now();
        let resp = self
            .http
            .post(url)
            .header("Content-Type", "application/dns-message")
            .body(query)
            .timeout(std::time::Duration::from_millis(3000))
            .send()
            .await
            .map_err(|e| e.to_string())?;

        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }

        let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
        let elapsed = start.elapsed().as_millis() as u64;
        let ips = parse_dns_a_records(&bytes);
        Ok((ips, elapsed))
    }

    /// Замер TCP-задержки до порта 443
    async fn probe_latency(&self, ip: Ipv4Addr) -> Result<u64, String> {
        let start = std::time::Instant::now();
        let target = format!("{ip}:443");
        let stream = tokio::time::timeout(
            std::time::Duration::from_millis(3000),
            TcpStream::connect(&target),
        )
        .await
        .map_err(|_| "Таймаут подключения к 443 порту".to_string())?
        .map_err(|e| e.to_string())?;
        drop(stream);
        Ok(start.elapsed().as_millis() as u64)
    }

    /// Проверка и обновление всех резолверов и маршрутов
    pub async fn check_and_update(&self) {
        let (enabled, targets) = {
            let c = self.config.read().await;
            (c.antigravity.enabled, c.antigravity.targets.clone())
        };

        if !enabled {
            let old_ip = {
                let mut st = self.state.write().await;
                if st.state_status != "disabled" {
                    st.state_status = "disabled".into();
                    st.log("Служба Antigravity отключена пользователем", "info");
                    let ip = st.active_ip.take();
                    st.latency_ms = None;
                    ip
                } else {
                    None
                }
            };
            if let Some(ip) = old_ip {
                self.clean_keenetic_rules(&Some(ip)).await;
            }
            return;
        }

        // WAN-10: при падении физического WAN не трогаем Keenetic ip host / ipset и не тратим DNS-запросы
        if !crate::failover::scoring::is_wan_online_cached() {
            return;
        }

        let main_target = targets.first().cloned().unwrap_or_else(|| "cloudcode-pa.googleapis.com".into());

        // 1. Получаем эталонные адреса Google через системный / настроенный DNS
        let ref_server = self.get_reference_dns_server().await;
        let ref_ips: Vec<Ipv4Addr> = match self.query_udp(&ref_server, &main_target).await {
            Ok((ips, _)) => ips,
            Err(_) => Vec::new(),
        };

        // 2. Список кандидатов для проверки
        let resolver_candidates = vec![
            ("comss.one", "udp", "83.220.169.155"),
            ("comss.one (alt)", "udp", "212.109.195.93"),
            ("geohide.ru", "udp", "45.155.204.190"),
            ("dns-ai.ru", "udp", "192.144.59.14"),
            ("dns-ai.ru (alt)", "udp", "94.232.43.149"),
            ("xbox-dns.ru", "udp", "111.88.96.54"),
            ("xbox-dns.ru (alt)", "udp", "111.88.96.50"),
        ];

        let mut provider_statuses = Vec::new();
        let mut valid_substituted_ips: Vec<(Ipv4Addr, u64, String)> = Vec::new();

        // Проверяем целевой домен и при необходимости aistudio.google.com
        let probe_domains = if main_target == "aistudio.google.com" || main_target == "gemini.google.com" {
            vec![main_target.clone()]
        } else {
            vec![main_target.clone(), "aistudio.google.com".into()]
        };

        for (name, kind, endpoint) in resolver_candidates {
            let now_str = chrono::Local::now().format("%H:%M:%S").to_string();
            let mut prov_ips = Vec::new();
            let mut prov_lat = None;
            let mut prov_err = None;

            for target_domain in &probe_domains {
                let res = if kind == "doh" {
                    self.query_doh(endpoint, target_domain).await
                } else {
                    self.query_udp(endpoint, target_domain).await
                };

                match res {
                    Ok((ips, lat)) => {
                        prov_lat = Some(lat);
                        let is_sub = !ips.is_empty()
                            && ips.iter().all(|ip| classify_ip(ip, &ref_ips) == IpClass::Substituted);

                        if is_sub {
                            for ip in &ips {
                                valid_substituted_ips.push((*ip, lat, name.to_string()));
                            }
                        }
                        for ip in ips {
                            if !prov_ips.contains(&ip) {
                                prov_ips.push(ip);
                            }
                        }
                        if !prov_ips.is_empty() {
                            break;
                        }
                    }
                    Err(err) => {
                        prov_err = Some(err);
                    }
                }
            }

            let has_ips = !prov_ips.is_empty();
            let is_sub = has_ips
                && prov_ips.iter().all(|ip| classify_ip(ip, &ref_ips) == IpClass::Substituted);

            provider_statuses.push(DnsProviderStatus {
                name: name.to_string(),
                provider_type: kind.to_string(),
                is_substituting: is_sub,
                last_latency_ms: prov_lat,
                resolved_ips: prov_ips.into_iter().map(|ip| ip.to_string()).collect(),
                error: if has_ips { None } else { prov_err },
                last_check: Some(now_str),
            });
        }

        // 3. Выбираем лучший подменный IP (проверяем реальную доступность по порту 443)
        let mut chosen_ip = None;
        let mut chosen_latency = None;

        for (ip, _, provider_name) in filter_valid_substituted_ips(valid_substituted_ips) {
            match self.probe_latency(ip).await {
                Ok(lat) => {
                    chosen_ip = Some((ip, provider_name));
                    chosen_latency = Some(lat);
                    break;
                }
                Err(_) => {
                    // Этот IP не отвечает по 443, пробуем следующий
                }
            }
        }

        let mut st = self.state.write().await;
        st.providers = provider_statuses;

        if let Some(((ip, prov_name), lat)) = chosen_ip.zip(chosen_latency) {
            let prev_ip = st.active_ip;
            st.active_ip = Some(ip);
            st.latency_ms = Some(lat);
            st.state_status = "working".into();
            st.consecutive_failures = 0;

            let ip_changed = prev_ip != Some(ip);
            if ip_changed {
                st.log(
                    format!("Выбран рабочий подменный IP {ip} от {prov_name} (задержка {lat} мс)"),
                    "success",
                );
            }
            drop(st);

            if ip_changed {
                // Применяем правила в Keenetic
                self.apply_keenetic_rules(ip, &targets, prev_ip).await;
            }
        } else {
            let wan_online = crate::failover::scoring::is_wan_online_cached();
            if !wan_online {
                drop(st);
                return;
            }
            st.consecutive_failures += 1;
            let fails = st.consecutive_failures;
            st.state_status = if fails >= 3 {
                "error".into()
            } else {
                "healing".into()
            };
            let prev_ip = if should_retreat_ip_host_rules_for_wan(&st.state_status, wan_online) {
                st.active_ip.take()
            } else {
                None
            };
            st.log(
                format!("Внимание: не найдено доступных подменных IP (ошибок подряд: {fails})"),
                "warn",
            );
            drop(st);
            if prev_ip.is_some() {
                self.clean_keenetic_rules(&prev_ip).await;
            }
        }
    }

    /// Применение DNS-записей в KeeneticOS и добавление маршрута мимо VPN
    async fn apply_keenetic_rules(&self, ip: Ipv4Addr, targets: &[String], prev_ip: Option<Ipv4Addr>) {
        // 1. Очистка прошлого IP из маршрутизации и ipset с дедупликацией (BUG-01)
        if let Some(old) = prev_ip {
            let old_str = old.to_string();
            let old_rule = format!("{old}/32");
            let _ = run_bounded_cleanup(MAX_IP_RULE_DEL_ATTEMPTS, || async {
                run_cmd("ip", &["rule", "del", "to", &old_rule, "table", "main", "priority", "90"])
                    .await
                    .is_ok()
            })
            .await;
            let _ = run_cmd("ipset", &["del", "user_exclude", &old_str]).await;
        }

        // 2. Дедуплицированное удаление старых правил ip rule для нового IP перед добавлением (BUG-01)
        let ip_rule = format!("{ip}/32");
        let ip_str = ip.to_string();
        let _ = run_bounded_cleanup(MAX_IP_RULE_DEL_ATTEMPTS, || async {
            run_cmd("ip", &["rule", "del", "to", &ip_rule, "table", "main", "priority", "90"])
                .await
                .is_ok()
        })
        .await;

        // 3. Исключение подменного IP из перехвата Mihomo (ipset user_exclude)
        let _ = run_cmd("ipset", &["create", "user_exclude", "hash:ip", "-exist"]).await;
        if let Err(e) = run_cmd("ipset", &["add", "user_exclude", &ip_str, "-exist"]).await {
            crate::log_w!("[ANTIGRAVITY] Не удалось добавить {ip_str} в ipset user_exclude: {e}");
        }

        // 4. Добавление правила маршрутизации напрямую через основной WAN (таблица main)
        if let Err(e) = run_cmd("ip", &["rule", "add", "to", &ip_rule, "table", "main", "priority", "90"]).await {
            crate::log_w!("[ANTIGRAVITY] Не удалось добавить ip rule для {ip_rule}: {e}");
        }

        // 5. Установка статических DNS-записей в Keenetic ndnproxy с валидацией доменов (SEC-02)
        for target in targets {
            let clean_target = target.trim();
            if !crate::config::is_valid_domain(clean_target) {
                crate::log_w!("[ANTIGRAVITY] Пропуск невалидного домена: {target}");
                continue;
            }
            let clean_cmd = format!("no ip host {clean_target}");
            let _ = run_cmd("ndmc", &["-c", &clean_cmd]).await;
            let cmd = format!("ip host {clean_target} {ip}");
            if let Err(e) = run_cmd("ndmc", &["-c", &cmd]).await {
                crate::log_w!("[ANTIGRAVITY] Не удалось установить DNS запись {clean_target} -> {ip}: {e}");
            }
        }
    }

    /// Очистка всех правил из Keenetic
    pub async fn clean_keenetic_rules(&self, active_ip: &Option<Ipv4Addr>) {
        if let Some(ip) = active_ip {
            let ip_rule = format!("{ip}/32");
            let ip_str = ip.to_string();
            let _ = run_bounded_cleanup(MAX_IP_RULE_DEL_ATTEMPTS, || async {
                run_cmd("ip", &["rule", "del", "to", &ip_rule, "table", "main", "priority", "90"])
                    .await
                    .is_ok()
            })
            .await;
            let _ = run_cmd("ipset", &["del", "user_exclude", &ip_str]).await;
        }

        let targets = {
            let c = self.config.read().await;
            c.antigravity.targets.clone()
        };

        for target in targets {
            let clean_target = target.trim();
            if !crate::config::is_valid_domain(clean_target) {
                continue;
            }
            let cmd = format!("no ip host {clean_target}");
            let _ = run_cmd("ndmc", &["-c", &cmd]).await;
        }
    }

    /// Запуск легковесного HTTP CONNECT прокси (привязка к 0.0.0.0 для доступности из LAN-клиентов).
    /// Сохраняет синхронную сигнатуру для совместимости с `main.rs`; создаёт канал отмены синхронно
    /// и регистрирует `proxy_cancel_tx`/`proxy_task` до `bind`/`iptables` (BUG-079).
    pub fn start_proxy(self: Arc<Self>, port: u16) {
        let addr = format!("0.0.0.0:{port}");
        let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
        let registered_sync = match self.proxy_cancel_tx.try_lock() {
            Ok(mut guard) => {
                if let Some(old) = guard.take() {
                    let _ = old.send(true);
                }
                *guard = Some(cancel_tx.clone());
                true
            }
            Err(_) => false,
        };
        let mgr_for_task = self.clone();
        let handle = tokio::spawn(async move {
            if !registered_sync {
                let mut guard = mgr_for_task.proxy_cancel_tx.lock().await;
                if let Some(old) = guard.take() {
                    let _ = old.send(true);
                }
                *guard = Some(cancel_tx);
            }
            if SHUTDOWN.load(std::sync::atomic::Ordering::Acquire) || *cancel_rx.borrow() {
                return;
            }
            mgr_for_task.run_proxy_loop(addr, port, cancel_rx).await;
        });
        if let Ok(mut guard) = self.proxy_task.try_lock() {
            *guard = Some(handle);
        } else {
            let task_arc = self.proxy_task.clone();
            tokio::spawn(async move {
                let mut guard = task_arc.lock().await;
                *guard = Some(handle);
            });
        }
    }

    /// Асинхронный запуск HTTP CONNECT прокси с гарантированной регистрацией `proxy_cancel_tx` и `proxy_task`
    /// до возврата управления (BUG-079).
    pub async fn start_proxy_async(self: Arc<Self>, port: u16) {
        let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
        {
            let mut guard = self.proxy_cancel_tx.lock().await;
            if let Some(old) = guard.take() {
                let _ = old.send(true);
            }
            *guard = Some(cancel_tx);
        }
        let mgr_for_task = self.clone();
        let handle = tokio::spawn(async move {
            let addr = format!("0.0.0.0:{port}");
            if SHUTDOWN.load(std::sync::atomic::Ordering::Acquire) || *cancel_rx.borrow() {
                return;
            }
            mgr_for_task.run_proxy_loop(addr, port, cancel_rx).await;
        });
        let mut task_guard = self.proxy_task.lock().await;
        *task_guard = Some(handle);
    }

    async fn run_proxy_loop(
        self: Arc<Self>,
        addr: String,
        port: u16,
        mut cancel_rx: tokio::sync::watch::Receiver<bool>,
    ) {
        let listener = match TcpListener::bind(&addr).await {
            Ok(l) => {
                if SHUTDOWN.load(std::sync::atomic::Ordering::Acquire) || *cancel_rx.borrow() {
                    return;
                }
                let mut st = self.state.write().await;
                st.proxy_running = true;
                st.log(format!("HTTP CONNECT прокси запущен на {addr}"), "info");
                l
            }
            Err(e) => {
                self.state
                    .write()
                    .await
                    .log(format!("Не удалось запустить прокси на {port}: {e}"), "error");
                return;
            }
        };

        let (input_setup, input_cleanup) = build_antigravity_input_rules(port);
        if cfg!(target_os = "linux") {
            for cmd in &input_setup {
                let _ = run_cmd("sh", &["-c", cmd]).await;
            }
        }

        let sem = Arc::new(tokio::sync::Semaphore::new(64));

        loop {
            if SHUTDOWN.load(std::sync::atomic::Ordering::Acquire) || *cancel_rx.borrow() {
                break;
            }

            tokio::select! {
                _ = cancel_rx.changed() => {
                    if *cancel_rx.borrow() {
                        break;
                    }
                }
                res = listener.accept() => {
                    let (stream, _) = match res {
                        Ok(r) => r,
                        Err(_) => continue,
                    };

                    let permit = match sem.clone().try_acquire_owned() {
                        Ok(p) => p,
                        Err(_) => {
                            crate::log_w!("[ANTIGRAVITY] Превышен лимит параллельных подключений к прокси (64)");
                            continue;
                        }
                    };

                    let mgr = self.clone();
                    tokio::spawn(async move {
                        let _permit = permit;
                        // BUG-037: НЕ оборачиваем copy_bidirectional в общий 60-секундный таймаут —
                        // handshake/connect имеют собственные таймауты внутри handle_proxy_conn,
                        // а активные HTTP/2/gRPC стримы должны жить без принудительного обрыва через 60 с.
                        let _ = handle_proxy_conn(stream, mgr).await;
                    });
                }
            }
        }

        if cfg!(target_os = "linux") {
            for cmd in &input_cleanup {
                let _ = run_cmd("sh", &["-c", cmd]).await;
            }
        }

        let mut st = self.state.write().await;
        st.proxy_running = false;
    }

    /// Запуск периодического warm-loop с поддержкой graceful shutdown
    pub fn start_warm_loop(self: Arc<Self>) {
        tokio::spawn(async move {
            // Начальная проверка через 2 секунды после старта
            for _ in 0..2 {
                if SHUTDOWN.load(std::sync::atomic::Ordering::Acquire) {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
            self.check_and_update().await;

            loop {
                let interval = {
                    let c = self.config.read().await;
                    c.antigravity.health_check_interval.max(30)
                };
                for _ in 0..interval {
                    if SHUTDOWN.load(std::sync::atomic::Ordering::Acquire) {
                        return;
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
                self.check_and_update().await;
            }
        });
    }

    /// Получение текущего снимка статуса
    pub async fn get_status(&self) -> AntigravityStatus {
        let cfg_snapshot = self.config.read().await.clone();
        let enabled = cfg_snapshot.antigravity.enabled;
        let proxy_port = cfg_snapshot.antigravity.proxy_port;
        let proxy_enabled = cfg_snapshot.antigravity.proxy_enabled;
        let health_check_interval = cfg_snapshot.antigravity.health_check_interval;
        let targets = cfg_snapshot.antigravity.targets.clone();
        let own_proxy = mask_proxy_credentials(&cfg_snapshot.antigravity.own_proxy);
        let mode = cfg_snapshot.antigravity.mode.clone();

        let router_ip = crate::rci::get_router_lan_ip(&self.http, &cfg_snapshot).await;
        let st = self.state.read().await;
        AntigravityStatus {
            enabled,
            state: st.state_status.clone(),
            current_route: if st.active_ip.is_some() {
                "direct".into()
            } else {
                "none".into()
            },
            active_ip: st.active_ip.map(|ip| ip.to_string()),
            latency_ms: st.latency_ms,
            proxy_port,
            proxy_enabled,
            proxy_running: st.proxy_running,
            health_check_interval,
            mode,
            providers: st.providers.clone(),
            events: st.events.iter().cloned().collect(),
            targets,
            own_proxy,
            router_ip,
        }
    }
}

/// Проверка допустимости цели CONNECT для прокси Antigravity (порт 443, белый список targets, защита от SSRF, Баг A-05)
pub fn is_allowed_connect_target(host: &str, port: u16, targets: &[String]) -> bool {
    if port != 443 {
        return false;
    }
    let clean_host = host.trim();
    if clean_host.is_empty() {
        return false;
    }
    if let Ok(ip) = clean_host.parse::<std::net::IpAddr>() {
        if is_ssrf_ip(ip) {
            return false;
        }
    }
    targets.iter().any(|t| t.eq_ignore_ascii_case(clean_host))
}

/// Правила iptables INPUT для прокси Antigravity: разрешаем только LAN (`br+`, `Bridge+`, `ra+`) и `lo`, остальное DROP (AUDIT-011)
pub fn build_antigravity_input_rules(port: u16) -> (Vec<String>, Vec<String>) {
    let cleanup = vec![
        format!("iptables -w -D INPUT -i lo -p tcp --dport {port} -j ACCEPT 2>/dev/null || true"),
        format!("iptables -w -D INPUT -i br+ -p tcp --dport {port} -j ACCEPT 2>/dev/null || true"),
        format!("iptables -w -D INPUT -i Bridge+ -p tcp --dport {port} -j ACCEPT 2>/dev/null || true"),
        format!("iptables -w -D INPUT -i ra+ -p tcp --dport {port} -j ACCEPT 2>/dev/null || true"),
        format!("iptables -w -D INPUT -p tcp --dport {port} -j DROP 2>/dev/null || true"),
        format!("iptables -w -D INPUT ! -i br+ -p tcp --dport {port} -j DROP 2>/dev/null || true"),
    ];
    let mut setup = cleanup.clone();
    // Вставляем в обратном порядке на позицию 1: ACCEPT (lo, br+, Bridge+, ra+) окажутся ВЫШЕ DROP
    setup.push(format!("iptables -w -I INPUT 1 -p tcp --dport {port} -j DROP"));
    setup.push(format!("iptables -w -I INPUT 1 -i ra+ -p tcp --dport {port} -j ACCEPT"));
    setup.push(format!("iptables -w -I INPUT 1 -i Bridge+ -p tcp --dport {port} -j ACCEPT"));
    setup.push(format!("iptables -w -I INPUT 1 -i br+ -p tcp --dport {port} -j ACCEPT"));
    setup.push(format!("iptables -w -I INPUT 1 -i lo -p tcp --dport {port} -j ACCEPT"));
    (setup, cleanup)
}

/// WAN-10: отступление (сброс `ip host` / `ip rule` / `ipset`) выполняется только при
/// подтверждённом `"error"` (3+ сбоя подряд), а не на единичном 5-сек провале (`"healing"`).
pub fn should_retreat_ip_host_rules(state_status: &str) -> bool {
    state_status == "error"
}

/// WAN-10: отступление запрещено, если физический WAN недоступен.
pub fn should_retreat_ip_host_rules_for_wan(state_status: &str, wan_online: bool) -> bool {
    wan_online && should_retreat_ip_host_rules(state_status)
}

/// Дефолтные домены Xbox Live для централизованной подмены на роутере Keenetic.
pub const DEFAULT_XBOX_DNS_DOMAINS: &[&str] = &[
    "auth.xboxlive.com",
    "xsts.auth.xboxlive.com",
    "title.mgt.xboxlive.com",
];

/// Дефолтный IP реверс-прокси для Xbox Live (`xbox-dns.ru` Primary).
pub const DEFAULT_XBOX_REVERSE_PROXY_IP: &str = "188.68.214.130";

/// Резервный IP реверс-прокси для Xbox Live (`xbox-dns.ru` Alt).
pub const ALT_XBOX_REVERSE_PROXY_IP: &str = "188.68.214.143";

/// Применение статических DNS-записей `ip host <domain> <ip>` на роутере Keenetic через RCI
/// и сохранение конфигурации (`system configuration save`).
pub async fn apply_keenetic_ip_host_via_rci(
    http: &reqwest::Client,
    cfg: &crate::config::AppConfig,
    entries: &[(String, Ipv4Addr)],
) -> Result<usize, String> {
    if entries.is_empty() {
        return Err("Список доменов не должен быть пустым".into());
    }
    for (domain, ip) in entries {
        let clean = domain.trim();
        if !crate::config::is_valid_domain(clean) {
            return Err(format!("Недопустимый домен: {domain}"));
        }
        if ip.is_unspecified() || ip.is_loopback() || ip.is_broadcast() || ip.is_multicast() {
            return Err(format!("Недопустимый IP-адрес реверс-прокси: {ip}"));
        }
    }

    let token = crate::rci::ensure_auth(http, cfg)
        .await
        .map_err(|e| format!("Роутер Keenetic RCI недоступен или ошибка авторизации: {e}"))?;

    let base = cfg.base_url();
    let mut applied = 0usize;
    for (domain, ip) in entries {
        let clean = domain.trim();
        let ip_str = ip.to_string();
        let mut req = http
            .post(format!("{base}/rci/ip/host"))
            .timeout(std::time::Duration::from_secs(5))
            .json(&serde_json::json!({
                "domain": clean,
                "address": ip_str,
            }));
        if !token.is_empty() {
            req = req.header("X-Ndma-Tkn", &token);
        }
        let resp = req.send().await.map_err(|e| {
            if e.is_connect() || e.is_timeout() {
                format!("Роутер Keenetic RCI недоступен ({base}): {e}")
            } else {
                format!("Ошибка запроса к Keenetic RCI (/rci/ip/host): {e}")
            }
        })?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            let head: String = body.chars().take(200).collect();
            return Err(format!("Keenetic RCI отклонил ip host {clean} -> {ip_str} ({status}): {head}"));
        }
        applied += 1;
    }

    crate::rci::save_config(http, cfg).await.map_err(|e| {
        format!("Записи ip host применены ({applied}), но ошибка сохранения конфигурации Keenetic: {e}")
    })?;

    #[cfg(target_os = "linux")]
    {
        // Исключаем применённые IP реверс-прокси из перехвата Mihomo, чтобы трафик шёл напрямую
        let mut seen = std::collections::HashSet::new();
        for (_, ip) in entries {
            if seen.insert(*ip) {
                let ip_str = ip.to_string();
                let ip_rule = format!("{ip_str}/32");
                let _ = run_cmd("ipset", &["create", "user_exclude", "hash:ip", "-exist"]).await;
                let _ = run_cmd("ipset", &["add", "user_exclude", &ip_str, "-exist"]).await;
                let _ = run_bounded_cleanup(MAX_IP_RULE_DEL_ATTEMPTS, || async {
                    run_cmd("ip", &["rule", "del", "to", &ip_rule, "table", "main", "priority", "90"])
                        .await
                        .is_ok()
                })
                .await;
                let _ = run_cmd("ip", &["rule", "add", "to", &ip_rule, "table", "main", "priority", "90"]).await;
            }
        }
    }

    Ok(applied)
}

/// Выбранный маршрут прокси Antigravity для конкретного соединения (Баг 19)
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Direct,
    ViaOwnProxy(String),
    ViaMihomo,
}

/// Выбор маршрута на основе режима Antigravity и настроенного релея
pub fn select_route(mode: &str, own_proxy: &str, _target: &str) -> Route {
    match mode.trim().to_ascii_lowercase().as_str() {
        "direct" => Route::Direct,
        "proxy" | "own_proxy" => {
            let trimmed = own_proxy.trim();
            if trimmed.is_empty() {
                Route::Direct
            } else {
                Route::ViaOwnProxy(trimmed.to_string())
            }
        }
        "mihomo" => Route::ViaMihomo,
        _ => Route::Direct,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyScheme {
    Http,
    Socks5,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxySpec {
    pub scheme: ProxyScheme,
    pub addr: String,
    pub auth: Option<String>,
}

/// Разбор и валидация собственного прокси (`[http://|socks5://][user:pass@]host:port`).
/// R45: сохраняет тип транспорта и отвергает `https://`, чтобы учётные данные не уходили открытым текстом.
pub fn parse_proxy_spec(raw: &str) -> Result<ProxySpec, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("Пустой адрес прокси".into());
    }
    if s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Адрес прокси содержит недопустимые пробелы или управляющие символы".into());
    }
    let (scheme, without_scheme) = if let Some(rest) = s.strip_prefix("http://") {
        (ProxyScheme::Http, rest)
    } else if let Some(rest) = s.strip_prefix("socks5://") {
        (ProxyScheme::Socks5, rest)
    } else if s.starts_with("https://") {
        return Err("HTTPS-прокси (TLS до прокси) не поддерживается для CONNECT-туннеля; используйте http:// или socks5://".into());
    } else if let Some((other_scheme, _)) = s.split_once("://") {
        return Err(format!("Неподдерживаемая схема прокси: {other_scheme}://"));
    } else {
        (ProxyScheme::Http, s)
    };
    if without_scheme.is_empty() {
        return Err("Отсутствует host:port прокси".into());
    }
    let (auth, host_port) = match without_scheme.rsplit_once('@') {
        Some((a, hp)) => {
            if a.is_empty() {
                return Err("Пустые учётные данные прокси".into());
            }
            (Some(a.to_string()), hp)
        }
        None => (None, without_scheme),
    };
    let host_port = host_port.trim_end_matches('/');
    let (host, port_str) = host_port
        .rsplit_once(':')
        .ok_or_else(|| "Ожидается формат host:port для own_proxy".to_string())?;
    if host.is_empty() {
        return Err("Пустой хост прокси".into());
    }
    let port: u16 = port_str
        .parse()
        .map_err(|_| format!("Некорректный порт прокси: '{port_str}'"))?;
    if port == 0 {
        return Err("Порт прокси не может быть 0".into());
    }
    Ok(ProxySpec {
        scheme,
        addr: format!("{host}:{port}"),
        auth,
    })
}

pub fn validate_own_proxy(raw: &str) -> Result<(), String> {
    if raw.trim().is_empty() {
        return Ok(());
    }
    parse_proxy_spec(raw).map(|_| ())
}

/// Буферизованное чтение HTTP-заголовков до `\r\n\r\n` с дедлайном, лимитом и сохранением хвоста (R46, R47).
async fn read_http_head(
    stream: &mut TcpStream,
    max_bytes: usize,
    timeout: std::time::Duration,
) -> Result<(String, Vec<u8>), String> {
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 1024];
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head_end = pos + 4;
            let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
            let trailing = buf[head_end..].to_vec();
            return Ok((head, trailing));
        }
        if buf.len() >= max_bytes {
            return Err("Превышен размер HTTP-заголовков".to_string());
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Err("Таймаут чтения HTTP-заголовков".to_string());
        }
        let rem = deadline - now;
        let n = tokio::time::timeout(rem, stream.read(&mut tmp))
            .await
            .map_err(|_| "Таймаут чтения HTTP-заголовков".to_string())?
            .map_err(|e| format!("Ошибка чтения из сокета: {e}"))?;
        if n == 0 {
            return Err("Соединение закрыто до завершения HTTP-заголовков".to_string());
        }
        let to_take = n.min(max_bytes.saturating_sub(buf.len()) + 4);
        buf.extend_from_slice(&tmp[..to_take]);
    }
}

async fn connect_via_socks5_proxy(
    spec: &ProxySpec,
    destination: &str,
) -> Result<(TcpStream, Vec<u8>), String> {
    let mut stream = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        TcpStream::connect(&spec.addr),
    )
    .await
    .map_err(|_| format!("Таймаут подключения к SOCKS5-прокси {}", spec.addr))?
    .map_err(|e| format!("Ошибка подключения к SOCKS5-прокси {}: {e}", spec.addr))?;

    let (user, pass) = match &spec.auth {
        Some(a) => match a.split_once(':') {
            Some((u, p)) => (Some(u), Some(p)),
            None => (Some(a.as_str()), Some("")),
        },
        None => (None, None),
    };
    let greeting: Vec<u8> = if user.is_some() {
        vec![0x05, 0x02, 0x00, 0x02]
    } else {
        vec![0x05, 0x01, 0x00]
    };
    stream.write_all(&greeting).await.map_err(|e| format!("SOCKS5 greeting error: {e}"))?;

    let mut method_resp = [0u8; 2];
    tokio::time::timeout(std::time::Duration::from_secs(10), stream.read_exact(&mut method_resp))
        .await
        .map_err(|_| "Таймаут ответа SOCKS5".to_string())?
        .map_err(|e| format!("Ошибка чтения ответа SOCKS5: {e}"))?;
    if method_resp[0] != 0x05 {
        return Err("Некорректная версия ответа SOCKS5".to_string());
    }
    match method_resp[1] {
        0x00 => {}
        0x02 => {
            let (u, p) = (user.unwrap_or(""), pass.unwrap_or(""));
            if u.len() > 255 || p.len() > 255 {
                return Err("Слишком длинные логин/пароль SOCKS5".to_string());
            }
            let mut auth_req = Vec::with_capacity(3 + u.len() + p.len());
            auth_req.push(0x01);
            auth_req.push(u.len() as u8);
            auth_req.extend_from_slice(u.as_bytes());
            auth_req.push(p.len() as u8);
            auth_req.extend_from_slice(p.as_bytes());
            stream.write_all(&auth_req).await.map_err(|e| format!("SOCKS5 auth write error: {e}"))?;
            let mut auth_resp = [0u8; 2];
            tokio::time::timeout(std::time::Duration::from_secs(10), stream.read_exact(&mut auth_resp))
                .await
                .map_err(|_| "Таймаут SOCKS5-аутентификации".to_string())?
                .map_err(|e| format!("Ошибка чтения ответа SOCKS5-аутентификации: {e}"))?;
            if auth_resp[1] != 0x00 {
                return Err("SOCKS5-прокси отклонил логин/пароль".to_string());
            }
        }
        _ => return Err("SOCKS5-прокси не принял ни один метод аутентификации".to_string()),
    }

    let (host, port_str) = destination
        .rsplit_once(':')
        .ok_or_else(|| format!("Некорректный destination для SOCKS5: {destination}"))?;
    let port: u16 = port_str.parse().map_err(|_| format!("Некорректный порт {port_str}"))?;

    let mut req = Vec::with_capacity(7 + host.len());
    req.extend_from_slice(&[0x05, 0x01, 0x00]);
    if let Ok(ip) = host.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>() {
        match ip {
            std::net::IpAddr::V4(v4) => {
                req.push(0x01);
                req.extend_from_slice(&v4.octets());
            }
            std::net::IpAddr::V6(v6) => {
                req.push(0x04);
                req.extend_from_slice(&v6.octets());
            }
        }
    } else {
        if host.len() > 255 {
            return Err("Слишком длинное имя хоста для SOCKS5".to_string());
        }
        req.push(0x03);
        req.push(host.len() as u8);
        req.extend_from_slice(host.as_bytes());
    }
    req.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&req).await.map_err(|e| format!("SOCKS5 CONNECT write error: {e}"))?;

    let mut hdr = [0u8; 4];
    tokio::time::timeout(std::time::Duration::from_secs(10), stream.read_exact(&mut hdr))
        .await
        .map_err(|_| "Таймаут SOCKS5 CONNECT".to_string())?
        .map_err(|e| format!("Ошибка чтения ответа SOCKS5 CONNECT: {e}"))?;
    if hdr[0] != 0x05 || hdr[1] != 0x00 {
        return Err(format!("SOCKS5-прокси отклонил подключение (код {})", hdr[1]));
    }
    let addr_len = match hdr[3] {
        0x01 => 4usize,
        0x04 => 16usize,
        0x03 => {
            let mut len_b = [0u8; 1];
            tokio::time::timeout(std::time::Duration::from_secs(10), stream.read_exact(&mut len_b))
                .await
                .map_err(|_| "Таймаут чтения длины домена SOCKS5".to_string())?
                .map_err(|e| format!("SOCKS5 domain len error: {e}"))?;
            len_b[0] as usize
        }
        other => return Err(format!("Неизвестный ATYP SOCKS5: {other}")),
    };
    let mut skip = vec![0u8; addr_len + 2];
    tokio::time::timeout(std::time::Duration::from_secs(10), stream.read_exact(&mut skip))
        .await
        .map_err(|_| "Таймаут чтения bind-адреса SOCKS5".to_string())?
        .map_err(|e| format!("SOCKS5 bind addr read error: {e}"))?;
    Ok((stream, Vec::new()))
}

async fn connect_via_upstream_proxy(
    proxy_raw: &str,
    destination: &str,
) -> Result<(TcpStream, Vec<u8>), String> {
    let spec = parse_proxy_spec(proxy_raw)?;
    if spec.scheme == ProxyScheme::Socks5 {
        return connect_via_socks5_proxy(&spec, destination).await;
    }
    let mut stream = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        TcpStream::connect(&spec.addr),
    )
    .await
    .map_err(|_| format!("Таймаут подключения к прокси {}", spec.addr))?
    .map_err(|e| format!("Ошибка подключения к прокси {}: {e}", spec.addr))?;

    let mut req = format!("CONNECT {destination} HTTP/1.1\r\nHost: {destination}\r\n");
    if let Some(creds) = spec.auth {
        use base64::Engine as _;
        let encoded = base64::engine::general_purpose::STANDARD.encode(creds.as_bytes());
        req.push_str(&format!("Proxy-Authorization: Basic {encoded}\r\n"));
    }
    req.push_str("\r\n");

    stream
        .write_all(req.as_bytes())
        .await
        .map_err(|e| format!("Ошибка записи CONNECT в прокси: {e}"))?;

    let (head, trailing) = read_http_head(&mut stream, 16 * 1024, std::time::Duration::from_secs(10)).await?;
    let first = head.lines().next().unwrap_or("");
    let status_ok = first
        .split_whitespace()
        .nth(1)
        .map(|code| code == "200")
        .unwrap_or(false);
    if !status_ok {
        return Err(format!("Прокси отклонил CONNECT: {first}"));
    }
    Ok((stream, trailing))
}

/// Фильтрует кандидатов подменных IP, отбрасывая любые SSRF/локальные/CGNAT/Fake-IP адреса (BUG-012).
fn filter_valid_substituted_ips(
    candidates: Vec<(Ipv4Addr, u64, String)>,
) -> Vec<(Ipv4Addr, u64, String)> {
    candidates
        .into_iter()
        .filter(|(ip, _, _)| !is_ssrf_ip(std::net::IpAddr::V4(*ip)))
        .collect()
}

/// BUG-138: проверка допустимости клиентского IP (loopback/RFC1918/ULA/link-local),
/// включая IPv4-mapped IPv6 (`::ffff:192.168.1.2` и `::ffff:8.8.8.8`).
fn is_allowed_proxy_client_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(ipv4) => ipv4.is_loopback() || ipv4.is_private() || ipv4.is_link_local(),
        std::net::IpAddr::V6(ipv6) => {
            if let Some(mapped) = ipv6.to_ipv4_mapped() {
                return mapped.is_loopback() || mapped.is_private() || mapped.is_link_local();
            }
            ipv6.is_loopback()
                || ((ipv6.segments()[0] & 0xfe00) == 0xfc00)
                || ((ipv6.segments()[0] & 0xffc0) == 0xfe80)
        }
    }
}

/// Обработка клиентского HTTP CONNECT запроса (TCP splice без MITM)
async fn handle_proxy_conn(mut client: TcpStream, mgr: Arc<AntigravityManager>) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // Безопасность (BUG-138): fail-closed при ошибке peer_addr() + поддержка to_ipv4_mapped()
    let peer_addr = match client.peer_addr() {
        Ok(addr) => addr,
        Err(e) => {
            crate::log_w!("[ANTIGRAVITY] Отклонён запрос к прокси: не удалось определить peer_addr ({e})");
            let _ = client.write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n").await;
            return Ok(());
        }
    };
    let ip = peer_addr.ip();
    if !is_allowed_proxy_client_ip(ip) {
        crate::log_w!("[ANTIGRAVITY] Отклонён внешний запрос к прокси с WAN IP: {ip}");
        let _ = client.write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n").await;
        return Ok(());
    }

    let (req_str, client_trailing) = match read_http_head(&mut client, 16 * 1024, std::time::Duration::from_secs(10)).await {
        Ok(res) => res,
        Err(_) => return Ok(()),
    };
    let first_line = req_str.lines().next().unwrap_or("");
    let parts: Vec<&str> = first_line.split_whitespace().collect();

    if parts.len() < 2 || parts[0] != "CONNECT" {
        client.write_all(b"HTTP/1.1 405 Method Not Allowed\r\n\r\n").await?;
        return Ok(());
    }

    let target_host_port = parts[1];
    let (host, port) = match target_host_port.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().unwrap_or(0)),
        None => (target_host_port, 443),
    };

    // SEC-04 + Баг A-05: Разрешаем CONNECT только на порт 443, к доменам из targets и не к SSRF IP
    let targets = {
        let c = mgr.config.read().await;
        c.antigravity.targets.clone()
    };
    if !is_allowed_connect_target(host, port, &targets) {
        crate::log_w!("[ANTIGRAVITY] Отклонён CONNECT-запрос к {host}:{port}");
        client.write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n").await?;
        return Ok(());
    }

    // Определяем режим маршрутизации и целевой узел (Баг 19)
    let (mode, own_proxy, mihomo_port) = {
        let c = mgr.config.read().await;
        let port = if c.mihomo.mixed_port > 0 { c.mihomo.mixed_port } else { 7890 };
        (c.antigravity.mode.clone(), c.antigravity.own_proxy.clone(), port)
    };
    // Atomicity #8a: снимаем копию active_ip и сразу освобождаем RwLock ДО любых .await на client socket
    let active_ip_snapshot = {
        let st = mgr.state.read().await;
        st.active_ip
    };
    let destination = if let Some(sub_ip) = active_ip_snapshot {
        if is_ssrf_ip(std::net::IpAddr::V4(sub_ip)) {
            crate::log_w!("[ANTIGRAVITY] Заблокирована попытка соединения с SSRF active_ip: {sub_ip}");
            client.write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n").await?;
            return Ok(());
        }
        format!("{sub_ip}:443")
    } else {
        format!("{host}:443")
    };

    let (mut server, server_trailing) = match select_route(&mode, &own_proxy, &destination) {
        Route::ViaOwnProxy(proxy_addr) => match connect_via_upstream_proxy(&proxy_addr, &destination).await {
            Ok(s) => s,
            Err(e) => {
                let resp = format!("HTTP/1.1 502 Bad Gateway\r\nX-Error: {}\r\n\r\n", e);
                client.write_all(resp.as_bytes()).await?;
                return Ok(());
            }
        },
        Route::ViaMihomo => {
            let mihomo_proxy = format!("127.0.0.1:{mihomo_port}");
            match connect_via_upstream_proxy(&mihomo_proxy, &destination).await {
                Ok(s) => s,
                Err(e) => {
                    let resp = format!("HTTP/1.1 502 Bad Gateway\r\nX-Error: {}\r\n\r\n", e);
                    client.write_all(resp.as_bytes()).await?;
                    return Ok(());
                }
            }
        }
        Route::Direct => {
            // SEC-04: Разрешаем и проверяем IP адреса назначения перед подключением
            let addrs = match tokio::net::lookup_host(&destination).await {
                Ok(iter) => iter.collect::<Vec<_>>(),
                Err(e) => {
                    let resp = format!("HTTP/1.1 502 Bad Gateway\r\nX-Error: {}\r\n\r\n", e);
                    client.write_all(resp.as_bytes()).await?;
                    return Ok(());
                }
            };

            if addrs.is_empty() || addrs.iter().any(|a| is_ssrf_ip(a.ip())) {
                crate::log_w!("[ANTIGRAVITY] Отклонён запрос к адресу из черного списка SSRF: {destination}");
                client.write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n").await?;
                return Ok(());
            }

            match tokio::time::timeout(std::time::Duration::from_secs(10), TcpStream::connect(&addrs[..])).await {
                Ok(Ok(s)) => (s, Vec::new()),
                Ok(Err(e)) => {
                    let resp = format!("HTTP/1.1 502 Bad Gateway\r\nX-Error: {}\r\n\r\n", e);
                    client.write_all(resp.as_bytes()).await?;
                    return Ok(());
                }
                Err(_) => {
                    let resp = "HTTP/1.1 504 Gateway Timeout\r\n\r\n";
                    client.write_all(resp.as_bytes()).await?;
                    return Ok(());
                }
            }
        }
    };

    // Отвечаем клиенту: 200 Connection Established
    client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").await?;
    if !client_trailing.is_empty() {
        server.write_all(&client_trailing).await?;
    }
    if !server_trailing.is_empty() {
        client.write_all(&server_trailing).await?;
    }

    // Прозрачный бидирекционный байтовый обмен (TCP splice)
    let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
    Ok(())
}

/// Максимальное число итераций очистки `ip rule del` (защита от бесконечного цикла, AUD-32).
pub const MAX_IP_RULE_DEL_ATTEMPTS: usize = 64;

/// Выполняет повторяющуюся очистку не более `max_iters` раз (защита от бесконечного цикла, AUD-32).
pub async fn run_bounded_cleanup<F, Fut>(max_iters: usize, mut op: F) -> usize
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let mut attempts = 0;
    for _ in 0..max_iters {
        attempts += 1;
        if !op().await {
            break;
        }
    }
    attempts
}

/// Маскировка логина/пароля в URL прокси для безопасной отдачи в `GET /api/antigravity/status` (AUD-33).
pub fn mask_proxy_credentials(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(mut parsed) = reqwest::Url::parse(trimmed) {
        if !parsed.username().is_empty() || parsed.password().is_some() {
            let _ = parsed.set_username("***");
            if parsed.password().is_some() {
                let _ = parsed.set_password(Some("***"));
            }
        }
        return parsed.to_string();
    }
    if let (Some(scheme_end), Some(at_pos)) = (trimmed.find("://"), trimmed.rfind('@')) {
        if at_pos > scheme_end + 3 {
            return format!("{}***:***@{}", &trimmed[..scheme_end + 3], &trimmed[at_pos + 1..]);
        }
    }
    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Вычисляет разницу между текущими и желаемыми `ip host` правилами Keenetic (Баг 21)
    fn diff_ip_host_rules(
        current: &[(String, Ipv4Addr)],
        desired: &[(String, Ipv4Addr)],
    ) -> (Vec<(String, Ipv4Addr)>, Vec<String>) {
        let mut to_remove = Vec::new();
        for (host, cur_ip) in current {
            match desired.iter().find(|(d_host, _)| d_host.eq_ignore_ascii_case(host)) {
                Some((_, d_ip)) if d_ip == cur_ip => {}
                _ => {
                    if !to_remove.iter().any(|h: &String| h.eq_ignore_ascii_case(host)) {
                        to_remove.push(host.clone());
                    }
                }
            }
        }

        let mut to_add = Vec::new();
        for (host, d_ip) in desired {
            let already_same = current
                .iter()
                .any(|(c_host, c_ip)| c_host.eq_ignore_ascii_case(host) && c_ip == d_ip);
            if !already_same {
                to_add.push((host.clone(), *d_ip));
            }
        }

        (to_add, to_remove)
    }

    #[tokio::test]
    async fn regression_bug_18_antigravity_proxy_binds_to_all_interfaces_for_lan_access() {
        // Баг 18: Прокси Antigravity был привязан к 127.0.0.1, из-за чего клиенты с LAN (ПК)
        // получая команду AG_LS_PROXY=http://<IP роутера>:53129, не могли подключиться к прокси.
        // Прокси должен слушать на 0.0.0.0 (или LAN-интерфейсе), чтобы быть доступным для устройств в сети роутера.
        let ag_src = include_str!("antigravity.rs");
        let start = ag_src.find("pub fn start_proxy(").expect("start_proxy exists");
        let end = ag_src[start..]
            .find("async fn run_proxy_loop(")
            .map(|o| start + o)
            .unwrap_or(ag_src.len());
        let body = &ag_src[start..end];

        assert!(
            !body.contains("127.0.0.1:{port}"),
            "Antigravity proxy must NOT bind exclusively to localhost (127.0.0.1), preventing LAN PC access"
        );
        assert!(
            body.contains("0.0.0.0:{port}"),
            "Antigravity proxy must bind to 0.0.0.0 to allow LAN PCs to connect"
        );
    }

    #[test]
    fn test_is_google_ip() {
        assert!(is_google_ip(&Ipv4Addr::new(172, 217, 16, 206)));
        assert!(is_google_ip(&Ipv4Addr::new(142, 250, 185, 206)));
        assert!(is_google_ip(&Ipv4Addr::new(142, 251, 36, 14)));
        assert!(is_google_ip(&Ipv4Addr::new(216, 239, 38, 120)));
        assert!(is_google_ip(&Ipv4Addr::new(216, 58, 214, 206)));
        assert!(is_google_ip(&Ipv4Addr::new(74, 125, 200, 100)));
        assert!(is_google_ip(&Ipv4Addr::new(173, 194, 76, 138)));
        assert!(is_google_ip(&Ipv4Addr::new(209, 85, 233, 101)));
        assert!(is_google_ip(&Ipv4Addr::new(108, 177, 14, 100)));
        assert!(is_google_ip(&Ipv4Addr::new(64, 233, 165, 100)));
        assert!(is_google_ip(&Ipv4Addr::new(66, 102, 1, 1)));
        assert!(is_google_ip(&Ipv4Addr::new(66, 249, 80, 1)));

        // Non-Google IPs (e.g. SmartDNS / GeoHide proxy IP)
        assert!(!is_google_ip(&Ipv4Addr::new(83, 220, 169, 155)));
        assert!(!is_google_ip(&Ipv4Addr::new(45, 155, 204, 190)));
        assert!(!is_google_ip(&Ipv4Addr::new(192, 168, 1, 1)));
        assert!(!is_google_ip(&Ipv4Addr::new(1, 1, 1, 1)));

        // Xbox-DNS resolvers & Selectel SNI reverse-proxies
        assert!(!is_google_ip(&Ipv4Addr::new(111, 88, 96, 54)));
        assert!(!is_google_ip(&Ipv4Addr::new(111, 88, 96, 50)));
        assert!(!is_google_ip(&Ipv4Addr::new(188, 68, 214, 130)));
        assert!(!is_google_ip(&Ipv4Addr::new(188, 68, 214, 143)));
    }

    #[test]
    fn test_xbox_dns_ip_validity() {
        let primary_dns = Ipv4Addr::new(111, 88, 96, 54);
        let alt_dns = Ipv4Addr::new(111, 88, 96, 50);
        let proxy_node = Ipv4Addr::new(188, 68, 214, 130);

        assert!(!primary_dns.is_loopback());
        assert!(!primary_dns.is_unspecified());
        assert!(!alt_dns.is_loopback());
        assert!(!proxy_node.is_loopback());
        assert!(!is_google_ip(&proxy_node));
    }

    #[test]
    fn test_skip_dns_name_and_compressed_pointers() {
        // Standard uncompressed name: \x03www\x06google\x03com\x00
        let uncompressed = b"\x03www\x06google\x03com\x00extra";
        assert_eq!(skip_dns_name(uncompressed, 0), Some(16));

        // RFC 1035 compressed pointer 0xC0 0x0C (2 bytes)
        let ptr_only = b"\xC0\x0C";
        assert_eq!(skip_dns_name(ptr_only, 0), Some(2));

        // Label prefix with compressed pointer: \x04mail\xC0\x0C
        let label_and_ptr = b"\x04mail\xC0\x0Crest";
        assert_eq!(skip_dns_name(label_and_ptr, 0), Some(7));

        // Malformed / truncated cases
        assert_eq!(skip_dns_name(b"\xC0", 0), None); // pointer truncated
        assert_eq!(skip_dns_name(b"\x05abc", 0), None); // label exceeds buffer
        assert_eq!(skip_dns_name(b"", 0), None);
    }

    #[test]
    fn test_parse_dns_a_records_with_compressed_pointers_0xc0() {
        let mut packet = Vec::new();
        // DNS Header (12 bytes)
        packet.extend_from_slice(&[0x12, 0x34]); // ID
        packet.extend_from_slice(&[0x81, 0x80]); // Flags (QR, RD, RA)
        packet.extend_from_slice(&[0x00, 0x01]); // QDCOUNT: 1
        packet.extend_from_slice(&[0x00, 0x02]); // ANCOUNT: 2
        packet.extend_from_slice(&[0x00, 0x00]); // NSCOUNT: 0
        packet.extend_from_slice(&[0x00, 0x00]); // ARCOUNT: 0

        // Question: example.com, QTYPE=A, QCLASS=IN
        // Offset 12:
        packet.extend_from_slice(b"\x07example\x03com\x00");
        packet.extend_from_slice(&[0x00, 0x01]); // QTYPE: A
        packet.extend_from_slice(&[0x00, 0x01]); // QCLASS: IN

        // Answer 1: name points to question name via 0xC00C
        packet.extend_from_slice(&[0xC0, 0x0C]); // Name pointer
        packet.extend_from_slice(&[0x00, 0x01]); // TYPE: A (1)
        packet.extend_from_slice(&[0x00, 0x01]); // CLASS: IN (1)
        packet.extend_from_slice(&[0x00, 0x00, 0x00, 0x3C]); // TTL: 60s
        packet.extend_from_slice(&[0x00, 0x04]); // RDLENGTH: 4
        packet.extend_from_slice(&[93, 184, 216, 34]); // RDATA IP: 93.184.216.34

        // Answer 2: name with label prefix + pointer (0x03sub 0xC00C)
        packet.extend_from_slice(b"\x03sub");
        packet.extend_from_slice(&[0xC0, 0x0C]);
        packet.extend_from_slice(&[0x00, 0x01]); // TYPE: A (1)
        packet.extend_from_slice(&[0x00, 0x01]); // CLASS: IN (1)
        packet.extend_from_slice(&[0x00, 0x00, 0x00, 0x3C]); // TTL: 60s
        packet.extend_from_slice(&[0x00, 0x04]); // RDLENGTH: 4
        packet.extend_from_slice(&[8, 8, 8, 8]); // RDATA IP: 8.8.8.8

        let ips = parse_dns_a_records(&packet);
        assert_eq!(ips.len(), 2);
        assert_eq!(ips[0], Ipv4Addr::new(93, 184, 216, 34));
        assert_eq!(ips[1], Ipv4Addr::new(8, 8, 8, 8));
    }

    #[test]
    fn test_antigravity_ssrf_and_port_restriction() {
        // SEC-04: Test SSRF IP detection
        use std::net::IpAddr;
        assert!(is_ssrf_ip("127.0.0.1".parse::<IpAddr>().unwrap()));
        assert!(is_ssrf_ip("10.0.0.1".parse::<IpAddr>().unwrap()));
        assert!(is_ssrf_ip("172.16.0.1".parse::<IpAddr>().unwrap()));
        assert!(is_ssrf_ip("192.168.1.1".parse::<IpAddr>().unwrap()));
        assert!(is_ssrf_ip("169.254.1.1".parse::<IpAddr>().unwrap()));
        assert!(is_ssrf_ip("0.0.0.0".parse::<IpAddr>().unwrap()));
        assert!(is_ssrf_ip("255.255.255.255".parse::<IpAddr>().unwrap()));
        assert!(is_ssrf_ip("::1".parse::<IpAddr>().unwrap()));
        assert!(is_ssrf_ip("fc00::1".parse::<IpAddr>().unwrap()));
        assert!(is_ssrf_ip("fe80::1".parse::<IpAddr>().unwrap()));

        // Public IPs are not SSRF
        assert!(!is_ssrf_ip("142.250.185.206".parse::<IpAddr>().unwrap()));
        assert!(!is_ssrf_ip("1.1.1.1".parse::<IpAddr>().unwrap()));
    }

    #[tokio::test]
    async fn test_antigravity_proxy_restart_channel() {
        // BUG-02: Test proxy cancellation and restart
        let cfg = Arc::new(tokio::sync::RwLock::new(Arc::new(crate::config::AppConfig::default())));
        let mgr = Arc::new(AntigravityManager::new(cfg));
        mgr.stop_proxy().await;
        let st = mgr.get_status().await;
        assert!(!st.proxy_running);

        mgr.clone().restart_proxy(18888).await;
        let mut running = false;
        for _ in 0..15 {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            if mgr.get_status().await.proxy_running {
                running = true;
                break;
            }
        }
        assert!(running, "Proxy should be running after restart");
        mgr.stop_proxy().await;
        let st3 = mgr.get_status().await;
        assert!(!st3.proxy_running);
    }

    #[tokio::test]
    async fn test_antigravity_dns_fallback_no_hardcoded_8888() {
        // HC-01: Test reference DNS does not default to 8.8.8.8
        let cfg = Arc::new(tokio::sync::RwLock::new(Arc::new(crate::config::AppConfig::default())));
        let mgr = AntigravityManager::new(cfg);
        let dns = mgr.get_reference_dns_server().await;
        assert!(!dns.is_empty());
        // Fallback should be 1.1.1.1:53 if no AdGuard DNS configured, never 8.8.8.8:53
        assert_ne!(dns, "8.8.8.8:53");
    }

    #[test]
    fn regression_bug_19b_antigravity_mode_selects_route() {
        assert_eq!(select_route("direct", "http://10.0.0.2:8080", "cloudcode-pa.googleapis.com:443"), Route::Direct);
        assert_eq!(
            select_route("proxy", "http://10.0.0.2:8080", "cloudcode-pa.googleapis.com:443"),
            Route::ViaOwnProxy("http://10.0.0.2:8080".to_string())
        );
        assert_eq!(
            select_route("own_proxy", "10.0.0.2:8080", "cloudcode-pa.googleapis.com:443"),
            Route::ViaOwnProxy("10.0.0.2:8080".to_string())
        );
        assert_eq!(
            select_route("mihomo", "http://10.0.0.2:8080", "cloudcode-pa.googleapis.com:443"),
            Route::ViaMihomo
        );
        assert_eq!(select_route("proxy", "", "cloudcode-pa.googleapis.com:443"), Route::Direct);

        assert!(validate_own_proxy("").is_ok());
        assert!(validate_own_proxy("http://user:pass@10.0.0.5:8080").is_ok());
        assert!(validate_own_proxy("10.0.0.5:3128").is_ok());
        assert!(validate_own_proxy("not-a-proxy").is_err());
        assert!(validate_own_proxy("http://:8080").is_err());
        assert!(validate_own_proxy("10.0.0.5:99999").is_err());
    }

    #[test]
    fn regression_bug_21b_ip_host_rules_diff_and_retreat() {
        let ip1 = Ipv4Addr::new(1, 2, 3, 4);
        let ip2 = Ipv4Addr::new(5, 6, 7, 8);
        let current = vec![
            ("a.example.com".to_string(), ip1),
            ("old.example.com".to_string(), ip1),
        ];
        let desired = vec![
            ("a.example.com".to_string(), ip1),
            ("b.example.com".to_string(), ip2),
        ];
        let (to_add, to_remove) = diff_ip_host_rules(&current, &desired);
        assert_eq!(to_remove, vec!["old.example.com".to_string()]);
        assert_eq!(to_add, vec![("b.example.com".to_string(), ip2)]);

        // При смене IP для того же домена: старый удаляется, новый добавляется
        let desired_changed = vec![("a.example.com".to_string(), ip2)];
        let (to_add2, to_remove2) = diff_ip_host_rules(&current, &desired_changed);
        assert!(to_remove2.contains(&"a.example.com".to_string()));
        assert!(to_remove2.contains(&"old.example.com".to_string()));
        assert_eq!(to_add2, vec![("a.example.com".to_string(), ip2)]);

        // Отступление (только error при онлайн WAN — WAN-10): desired пустой -> все текущие правила удаляются
        let (to_add_empty, to_remove_all) = diff_ip_host_rules(&current, &[]);
        assert!(to_add_empty.is_empty());
        assert_eq!(to_remove_all.len(), 2);
        assert!(!should_retreat_ip_host_rules("healing"));
        assert!(should_retreat_ip_host_rules("error"));
        assert!(!should_retreat_ip_host_rules("working"));
        assert!(!should_retreat_ip_host_rules_for_wan("error", false));
        assert!(should_retreat_ip_host_rules_for_wan("error", true));
    }

    #[test]
    fn regression_bug_22b_google_subnets_and_unknown_when_ref_dns_down() {
        // Новые подсети Google: 172.253.0.0/16 и 192.178.0.0/15 (192.178.* и 192.179.*)
        assert!(is_google_ip(&Ipv4Addr::new(172, 253, 62, 100)));
        assert!(is_google_ip(&Ipv4Addr::new(192, 178, 10, 5)));
        assert!(is_google_ip(&Ipv4Addr::new(192, 179, 255, 1)));
        // Существующие подсети сохраняются
        assert!(is_google_ip(&Ipv4Addr::new(142, 250, 185, 206)));
        assert!(!is_google_ip(&Ipv4Addr::new(93, 184, 216, 34)));

        let google_ip = Ipv4Addr::new(172, 253, 62, 100);
        let proxy_ip = Ipv4Addr::new(185, 10, 20, 30);
        let ref_ips = vec![Ipv4Addr::new(142, 250, 1, 1)];

        assert_eq!(classify_ip(&google_ip, &ref_ips), IpClass::Real);
        assert_eq!(classify_ip(&google_ip, &[]), IpClass::Real);
        assert_eq!(classify_ip(&proxy_ip, &ref_ips), IpClass::Substituted);
        // Когда эталонный DNS недоступен (ref_ips пуст), не-Google IP должен быть Unknown, а не Substituted
        assert_eq!(classify_ip(&proxy_ip, &[]), IpClass::Unknown);
    }

    #[test]
    fn regression_bug_a05_antigravity_proxy_is_not_open() {
        let targets = vec![
            "cloudcode-pa.googleapis.com".to_string(),
            "generativelanguage.googleapis.com".to_string(),
        ];
        assert!(is_allowed_connect_target("cloudcode-pa.googleapis.com", 443, &targets));
        assert!(!is_allowed_connect_target("cloudcode-pa.googleapis.com", 80, &targets));
        assert!(!is_allowed_connect_target("cloudcode-pa.googleapis.com", 22, &targets));
        assert!(!is_allowed_connect_target("evil.example.com", 443, &targets));
        assert!(!is_allowed_connect_target("127.0.0.1", 443, &targets));
        assert!(!is_allowed_connect_target("192.168.1.1", 443, &targets));

        let (setup, cleanup) = build_antigravity_input_rules(53129);
        let setup_joined = setup.join("\n");
        let cleanup_joined = cleanup.join("\n");
        assert!(
            setup_joined.contains("! -i br+") && setup_joined.contains("--dport 53129") && setup_joined.contains("-j DROP"),
            "Antigravity INPUT rules must drop non-LAN connections:\n{setup_joined}"
        );
        assert!(
            cleanup_joined.contains("-D INPUT") && cleanup_joined.contains("--dport 53129"),
            "Antigravity INPUT cleanup must remove rules:\n{cleanup_joined}"
        );
    }

    #[tokio::test]
    async fn regression_r45_r46_r47_proxy_schemes_and_fragmented_http_head() {
        // R45: https:// отвергается, socks5:// и http:// сохраняют схему
        assert!(validate_own_proxy("https://user:pass@10.0.0.5:443").is_err());
        let socks_spec = parse_proxy_spec("socks5://u:p@10.0.0.5:1080").unwrap();
        assert_eq!(socks_spec.scheme, ProxyScheme::Socks5);
        assert_eq!(socks_spec.addr, "10.0.0.5:1080");

        // R46: фрагментированный ответ upstream CONNECT > 512 байт с trailing-байтами
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let (_req, _) = read_http_head(&mut sock, 4096, std::time::Duration::from_secs(2))
                .await
                .unwrap();
            let big_hdr = format!(
                "HTTP/1.1 200 Connection Established\r\nX-Pad: {}\r\n\r\nHELLO",
                "A".repeat(600)
            );
            for chunk in big_hdr.as_bytes().chunks(17) {
                sock.write_all(chunk).await.unwrap();
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            }
        });
        let (_up, trailing) = connect_via_upstream_proxy(&format!("http://{addr}"), "example.com:443")
            .await
            .unwrap();
        assert_eq!(trailing, b"HELLO");
        srv.await.unwrap();

        // R47: побайтово фрагментированный входящий запрос read_http_head сохраняет trailing-байты
        let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr2 = listener2.local_addr().unwrap();
        let cli = tokio::spawn(async move {
            let mut s = TcpStream::connect(addr2).await.unwrap();
            for b in b"CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\nTAIL" {
                s.write_all(&[*b]).await.unwrap();
            }
        });
        let (mut srv_sock, _) = listener2.accept().await.unwrap();
        let (head, tail) = read_http_head(&mut srv_sock, 4096, std::time::Duration::from_secs(2))
            .await
            .unwrap();
        assert!(head.starts_with("CONNECT example.com:443 HTTP/1.1"));
        assert_eq!(tail, b"TAIL");
        cli.await.unwrap();
    }

    #[tokio::test]
    async fn regression_aud32_bounded_ip_rule_cleanup() {
        let count = super::run_bounded_cleanup(super::MAX_IP_RULE_DEL_ATTEMPTS, || async { true }).await;
        assert_eq!(count, 64, "cleanup loop must stop at 64 iterations even if op always succeeds");

        let mut n = 0usize;
        let early = super::run_bounded_cleanup(64, || {
            n += 1;
            let keep = n < 3;
            async move { keep }
        })
        .await;
        assert_eq!(early, 3);
    }

    #[test]
    fn regression_aud33_own_proxy_credentials_masked() {
        assert_eq!(
            super::mask_proxy_credentials("http://alice:supersecret@1.2.3.4:8080"),
            "http://***:***@1.2.3.4:8080/"
        );
        assert_eq!(
            super::mask_proxy_credentials("socks5://user:pass@10.0.0.1:1080/"),
            "socks5://***:***@10.0.0.1:1080/"
        );
        assert_eq!(
            super::mask_proxy_credentials("http://1.2.3.4:8080"),
            "http://1.2.3.4:8080/"
        );
    }

    #[test]
    fn regression_m15_ssrf_blocks_ipv4_mapped_and_cgnat() {
        use std::net::IpAddr;
        assert!(super::is_ssrf_ip("::ffff:127.0.0.1".parse::<IpAddr>().unwrap()));
        assert!(super::is_ssrf_ip("::ffff:192.168.1.1".parse::<IpAddr>().unwrap()));
        assert!(super::is_ssrf_ip("100.64.0.1".parse::<IpAddr>().unwrap()));
        assert!(super::is_ssrf_ip("127.0.0.1".parse::<IpAddr>().unwrap()));
        assert!(!super::is_ssrf_ip("1.1.1.1".parse::<IpAddr>().unwrap()));
    }

    #[test]
    fn regression_bug_012_filter_valid_substituted_ips_rejects_ssrf() {
        let candidates = vec![
            (Ipv4Addr::new(192, 168, 1, 1), 5, "lan".to_string()),
            (Ipv4Addr::new(10, 0, 0, 1), 5, "rfc1918".to_string()),
            (Ipv4Addr::new(100, 64, 0, 1), 5, "cgnat".to_string()),
            (Ipv4Addr::new(198, 18, 0, 5), 5, "fakeip".to_string()),
            (Ipv4Addr::new(127, 0, 0, 1), 5, "loopback".to_string()),
            (Ipv4Addr::new(188, 68, 214, 130), 25, "public".to_string()),
        ];
        let filtered = filter_valid_substituted_ips(candidates);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].0, Ipv4Addr::new(188, 68, 214, 130));
    }

    #[test]
    fn regression_bug_037_proxy_tunnel_not_wrapped_in_60s_total_timeout() {
        let ag_src = include_str!("antigravity.rs");
        let start = ag_src
            .find("async fn run_proxy_loop(")
            .expect("run_proxy_loop must exist");
        let end = ag_src[start..]
            .find("pub fn start_warm_loop(")
            .map(|o| start + o)
            .unwrap_or(ag_src.len());
        let body = &ag_src[start..end];
        assert!(
            body.contains("handle_proxy_conn(stream, mgr).await"),
            "run_proxy_loop must await handle_proxy_conn directly"
        );
        assert!(
            !body.contains("from_secs(60)"),
            "run_proxy_loop must NOT wrap handle_proxy_conn/copy_bidirectional in a 60s total timeout"
        );
    }

    #[tokio::test]
    async fn regression_bug_079_immediate_stop_proxy_cancels_without_race() {
        let cfg = Arc::new(tokio::sync::RwLock::new(Arc::new(
            crate::config::AppConfig::default(),
        )));
        let mgr = Arc::new(AntigravityManager::new(cfg));

        // Pick an ephemeral free port and release it right before start_proxy
        let probe_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = probe_listener.local_addr().unwrap().port();
        drop(probe_listener);

        mgr.clone().start_proxy(port);
        // Immediate stop_proxy with zero sleep must cancel cleanly and release port
        mgr.stop_proxy().await;
        assert!(!mgr.get_status().await.proxy_running);

        // Port must be free again (no leaked accept loop)
        let rebind = TcpListener::bind(format!("0.0.0.0:{port}")).await;
        assert!(rebind.is_ok(), "port {port} must be released after immediate stop_proxy");
    }

    #[test]
    fn regression_bug_138_antigravity_client_ip_ipv4_mapped_and_fail_closed() {
        assert!(is_allowed_proxy_client_ip("127.0.0.1".parse().unwrap()));
        assert!(is_allowed_proxy_client_ip("192.168.1.5".parse().unwrap()));
        assert!(is_allowed_proxy_client_ip("::ffff:192.168.1.5".parse().unwrap()));
        assert!(!is_allowed_proxy_client_ip("8.8.8.8".parse().unwrap()));
        assert!(!is_allowed_proxy_client_ip("::ffff:8.8.8.8".parse().unwrap()));
        let src = include_str!("antigravity.rs");
        assert!(src.contains("Таймаут чтения bind-адреса SOCKS5"));
        assert!(src.contains("не удалось определить peer_addr"));
    }

    #[test]
    fn regression_wan10_and_atomicity8a_antigravity_no_blip_retreat_and_no_rwlock_across_await() {
        assert!(!should_retreat_ip_host_rules("healing"), "single blip (healing) must NOT retreat rules");
        assert!(should_retreat_ip_host_rules("error"), "3+ failures (error) may retreat when WAN is online");
        assert!(!should_retreat_ip_host_rules_for_wan("error", false), "WAN offline must never retreat rules");
        assert!(should_retreat_ip_host_rules_for_wan("error", true));

        let ag_src = include_str!("antigravity.rs");
        let conn_body = ag_src
            .split("async fn handle_proxy_conn(")
            .nth(1)
            .and_then(|s| s.split("pub const MAX_IP_RULE_DEL_ATTEMPTS").next())
            .expect("handle_proxy_conn must exist");
        let read_pos = conn_body.find("mgr.state.read().await").expect("state.read exists");
        let close_pos = conn_body[read_pos..].find('}').expect("closing brace for read scope");
        let read_scope = &conn_body[read_pos..read_pos + close_pos];
        assert!(
            !read_scope.contains("write_all"),
            "RwLockReadGuard on mgr.state must be dropped BEFORE client.write_all(...).await"
        );
    }
}
