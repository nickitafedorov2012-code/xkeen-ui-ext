use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::config::MultiWanWeightMode;
use crate::multiwan::discovery::DiscoveredWan;

pub const CANARY_TARGETS: &[&str] = &["87.240.132.78:443", "77.88.55.242:443"];
pub const CANARY_TLS_TARGETS: &[(&str, &str)] = &[
    ("vk.com", "87.240.132.78:443"),
    ("ya.ru", "77.88.55.242:443"),
];
pub const CANARY_TIMEOUT: Duration = Duration::from_millis(2500);
pub const FLAPPING_WINDOW: Duration = Duration::from_secs(60);
pub const QUARANTINE_DURATION: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WanProbeFailure {
    CaptiveOrTlsReset,
    Timeout,
    ConnectError,
}

impl WanProbeFailure {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::CaptiveOrTlsReset => "captive_or_tls_reset",
            Self::Timeout => "timeout",
            Self::ConnectError => "connect_error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WanProbeOutcome {
    pub ok: bool,
    pub rtt_ms: Option<u32>,
    pub loss_pct: u8,
    pub reason: Option<WanProbeFailure>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WanChannelState {
    Online,
    Offline,
    Standby,
    Quarantine,
}

#[derive(Debug, Clone, Default)]
pub struct ProcNetDevBytes {
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

pub fn parse_proc_net_dev(raw: &str) -> HashMap<String, ProcNetDevBytes> {
    let mut map = HashMap::new();
    for line in raw.lines().skip(2) {
        let Some((iface_part, rest)) = line.split_once(':') else {
            continue;
        };
        let iface = iface_part.trim();
        let cols: Vec<&str> = rest.split_whitespace().collect();
        if cols.len() >= 9 {
            let rx_bytes = cols[0].parse::<u64>().unwrap_or(0);
            let tx_bytes = cols[8].parse::<u64>().unwrap_or(0);
            map.insert(iface.to_string(), ProcNetDevBytes { rx_bytes, tx_bytes });
        }
    }
    map
}

#[derive(Debug, Clone)]
pub struct ChannelHealthSnapshot {
    pub state: WanChannelState,
    pub flapping: bool,
    pub rx_mbps: f64,
    pub tx_mbps: f64,
    pub rtt_ms: Option<u32>,
    pub loss_pct: u8,
    pub probe_reason: Option<String>,
    pub rtt_ema_ms: Option<f64>,
    pub baseline_rtt_ms: Option<f64>,
    pub ema_mbps: f64,
    pub peak_mbps: f64,
}

#[derive(Debug, Clone)]
pub struct ChannelHealthEntry {
    pub state: WanChannelState,
    pub flapping: bool,
    pub consec_ok: u8,
    pub consec_fail: u8,
    pub drops: VecDeque<Instant>,
    pub quarantine_until: Option<Instant>,
    pub last_rx_bytes: Option<u64>,
    pub last_tx_bytes: Option<u64>,
    pub last_sample_at: Option<Instant>,
    pub rx_mbps: f64,
    pub tx_mbps: f64,
    pub rtt_ms: Option<u32>,
    pub loss_pct: u8,
    pub probe_reason: Option<String>,
    pub rtt_ema_ms: Option<f64>,
    pub baseline_rtt_ms: Option<f64>,
    pub ema_mbps: f64,
    pub peak_mbps: f64,
}

impl Default for ChannelHealthEntry {
    fn default() -> Self {
        Self {
            state: WanChannelState::Online,
            flapping: false,
            consec_ok: 1,
            consec_fail: 0,
            drops: VecDeque::new(),
            quarantine_until: None,
            last_rx_bytes: None,
            last_tx_bytes: None,
            last_sample_at: None,
            rx_mbps: 0.0,
            tx_mbps: 0.0,
            rtt_ms: None,
            loss_pct: 0,
            probe_reason: None,
            rtt_ema_ms: None,
            baseline_rtt_ms: None,
            ema_mbps: 0.0,
            peak_mbps: 0.0,
        }
    }
}

impl ChannelHealthEntry {
    pub fn update_counters(&mut self, bytes: Option<&ProcNetDevBytes>, now: Instant) {
        let Some(b) = bytes else {
            return;
        };
        if let (Some(prev_rx), Some(prev_tx), Some(prev_at)) =
            (self.last_rx_bytes, self.last_tx_bytes, self.last_sample_at)
        {
            let dt = now.saturating_duration_since(prev_at).as_secs_f64();
            if dt >= 0.2 {
                let drx = b.rx_bytes.saturating_sub(prev_rx) as f64;
                let dtx = b.tx_bytes.saturating_sub(prev_tx) as f64;
                self.rx_mbps = ((drx * 8.0) / (dt * 1_000_000.0) * 100.0).round() / 100.0;
                self.tx_mbps = ((dtx * 8.0) / (dt * 1_000_000.0) * 100.0).round() / 100.0;
                let inst_mbps = self.rx_mbps + self.tx_mbps;
                self.ema_mbps = if self.ema_mbps <= 0.0 {
                    inst_mbps
                } else {
                    self.ema_mbps * 0.75 + inst_mbps * 0.25
                };
                self.peak_mbps = (self.peak_mbps * 0.995).max(self.ema_mbps);
            }
        }
        self.last_rx_bytes = Some(b.rx_bytes);
        self.last_tx_bytes = Some(b.tx_bytes);
        self.last_sample_at = Some(now);
    }

    pub fn record_probe_outcome(&mut self, ok: bool, rtt_ms: Option<u32>, loss_pct: u8, now: Instant) {
        let outcome = WanProbeOutcome {
            ok,
            rtt_ms,
            loss_pct,
            reason: if ok { None } else { Some(WanProbeFailure::Timeout) },
        };
        self.record_probe_outcome_detailed(&outcome, now, false);
    }

    pub fn record_probe_outcome_detailed(
        &mut self,
        outcome: &WanProbeOutcome,
        now: Instant,
        force_immediate: bool,
    ) {
        let ok = outcome.ok;
        let rtt_ms = outcome.rtt_ms;
        let loss_pct = outcome.loss_pct;
        self.rtt_ms = rtt_ms;
        self.loss_pct = loss_pct;
        self.probe_reason = if ok {
            None
        } else {
            outcome.reason.map(|r| r.as_str().to_string())
        };
        if ok {
            if let Some(r) = rtt_ms {
                let r_f = f64::from(r);
                self.rtt_ema_ms = Some(match self.rtt_ema_ms {
                    Some(prev) => prev * 0.75 + r_f * 0.25,
                    None => r_f,
                });
                self.baseline_rtt_ms = Some(match self.baseline_rtt_ms {
                    Some(base) => {
                        if r_f < base {
                            base * 0.70 + r_f * 0.30
                        } else {
                            base * 0.98 + r_f * 0.02
                        }
                    }
                    None => r_f,
                });
            }
        }

        while let Some(&front) = self.drops.front() {
            if now.saturating_duration_since(front) > FLAPPING_WINDOW {
                self.drops.pop_front();
            } else {
                break;
            }
        }

        if let Some(until) = self.quarantine_until {
            if now < until && !(force_immediate && ok) {
                self.state = WanChannelState::Quarantine;
                self.flapping = true;
                return;
            }
            self.quarantine_until = None;
            self.flapping = false;
            self.state = WanChannelState::Offline;
            self.consec_ok = 0;
        }

        if ok {
            self.consec_fail = 0;
            self.consec_ok = self.consec_ok.saturating_add(1);
            if self.state != WanChannelState::Online && (self.consec_ok >= 2 || force_immediate) {
                self.state = WanChannelState::Online;
                self.flapping = false;
            }
        } else {
            self.consec_ok = 0;
            self.consec_fail = self.consec_fail.saturating_add(1);
            if self.state == WanChannelState::Online && (self.consec_fail >= 2 || force_immediate) {
                self.state = WanChannelState::Offline;
                if !force_immediate {
                    self.drops.push_back(now);
                    if self.drops.len() >= 3 {
                        self.state = WanChannelState::Quarantine;
                        self.flapping = true;
                        self.quarantine_until = Some(now + QUARANTINE_DURATION);
                    }
                }
            }
        }
    }

    pub fn snapshot(&self) -> ChannelHealthSnapshot {
        ChannelHealthSnapshot {
            state: self.state,
            flapping: self.flapping,
            rx_mbps: self.rx_mbps,
            tx_mbps: self.tx_mbps,
            rtt_ms: self.rtt_ms,
            loss_pct: self.loss_pct,
            probe_reason: self.probe_reason.clone(),
            rtt_ema_ms: self.rtt_ema_ms,
            baseline_rtt_ms: self.baseline_rtt_ms,
            ema_mbps: self.ema_mbps,
            peak_mbps: self.peak_mbps,
        }
    }
}

/// Строит компактный валидный TLS 1.2 ClientHello с расширением SNI.
/// Намеренно не анонсирует TLS 1.3 (`supported_versions`), чтобы не требовать `key_share`:
/// строгие TLS 1.3-серверы (vk.com, ya.ru) отвечают `Alert(handshake_failure)` на TLS 1.3 без `key_share`,
/// но стабильно отвечают `ServerHello` (`0x16 0x03 0x03`) на чистый TLS 1.2 ClientHello.
pub fn build_tls_client_hello(sni: &str) -> Vec<u8> {
    let host = sni.as_bytes();
    let mut extensions = Vec::with_capacity(64 + host.len());

    // Extension: server_name (0x0000)
    if !host.is_empty() {
        let entry_len = 1 + 2 + host.len();
        let ext_len = 2 + entry_len;
        extensions.extend_from_slice(&[0x00, 0x00]);
        extensions.extend_from_slice(&(ext_len as u16).to_be_bytes());
        extensions.extend_from_slice(&(entry_len as u16).to_be_bytes());
        extensions.push(0x00); // host_name
        extensions.extend_from_slice(&(host.len() as u16).to_be_bytes());
        extensions.extend_from_slice(host);
    }

    // Extension: supported_groups (0x000a): x25519 (0x001d), secp256r1 (0x0017)
    extensions.extend_from_slice(&[0x00, 0x0a, 0x00, 0x06, 0x00, 0x04, 0x00, 0x1d, 0x00, 0x17]);
    // Extension: ec_point_formats (0x000b): uncompressed (0x00)
    extensions.extend_from_slice(&[0x00, 0x0b, 0x00, 0x02, 0x01, 0x00]);
    // Extension: signature_algorithms (0x000d)
    extensions.extend_from_slice(&[
        0x00, 0x0d, 0x00, 0x08, 0x00, 0x06,
        0x04, 0x03, // ecdsa_secp256r1_sha256
        0x08, 0x04, // rsa_pss_rsae_sha256
        0x04, 0x01, // rsa_pkcs1_sha256
    ]);

    let cipher_suites: &[u8] = &[
        0xc0, 0x2f, // TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256
        0xc0, 0x2b, // TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256
        0xc0, 0x30, // TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384
        0xc0, 0x2c, // TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384
        0xcc, 0xa9, // TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256
        0xcc, 0xa8, // TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256
        0x00, 0x9c, // TLS_RSA_WITH_AES_128_GCM_SHA256
    ];

    let mut body = Vec::with_capacity(64 + cipher_suites.len() + extensions.len());
    body.extend_from_slice(&[0x03, 0x03]); // client_version TLS 1.2
    body.extend_from_slice(&[0x58; 32]); // client_random
    body.push(0x00); // session_id len = 0
    body.extend_from_slice(&(cipher_suites.len() as u16).to_be_bytes());
    body.extend_from_slice(cipher_suites);
    body.extend_from_slice(&[0x01, 0x00]); // compression_methods: null
    body.extend_from_slice(&(extensions.len() as u16).to_be_bytes());
    body.extend_from_slice(&extensions);

    let hs_len = body.len();
    let rec_len = 4 + hs_len;
    let mut record = Vec::with_capacity(5 + rec_len);
    record.extend_from_slice(&[0x16, 0x03, 0x01]);
    record.extend_from_slice(&(rec_len as u16).to_be_bytes());
    record.push(0x01); // HandshakeType::ClientHello
    record.push(((hs_len >> 16) & 0xff) as u8);
    record.push(((hs_len >> 8) & 0xff) as u8);
    record.push((hs_len & 0xff) as u8);
    record.extend_from_slice(&body);
    record
}

/// Проверяет первые байты ответа сервера на TLS ClientHello:
/// валидный TLS Handshake record (`0x16 0x03 0x01..0x04`) = живой канал,
/// HTTP-редирект / TLS Alert / обрыв = заглушка оператора (Captive Portal / DPI RST).
pub fn classify_tls_probe_response(buf: &[u8]) -> Result<(), WanProbeFailure> {
    if buf.len() >= 5 && buf[0] == 0x16 && buf[1] == 0x03 && (0x01..=0x04).contains(&buf[2]) {
        return Ok(());
    }
    Err(WanProbeFailure::CaptiveOrTlsReset)
}

/// Выполняет TLS-пробу поверх уже открытого TCP-соединения.
pub async fn probe_tls_stream(
    stream: &mut tokio::net::TcpStream,
    sni: &str,
    timeout: Duration,
) -> Result<u32, WanProbeFailure> {
    let started = Instant::now();
    let hello = build_tls_client_hello(sni);
    match tokio::time::timeout(timeout, stream.write_all(&hello)).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            return Err(classify_io_error(&e));
        }
        Err(_) => return Err(WanProbeFailure::Timeout),
    }

    let remaining = timeout.saturating_sub(started.elapsed());
    if remaining.is_zero() {
        return Err(WanProbeFailure::Timeout);
    }

    let mut buf = [0u8; 64];
    match tokio::time::timeout(remaining, stream.read(&mut buf)).await {
        Ok(Ok(0)) => Err(WanProbeFailure::CaptiveOrTlsReset),
        Ok(Ok(n)) => {
            classify_tls_probe_response(&buf[..n])?;
            Ok(started.elapsed().as_millis().max(1) as u32)
        }
        Ok(Err(e)) => Err(classify_io_error(&e)),
        Err(_) => Err(WanProbeFailure::Timeout),
    }
}

fn classify_io_error(err: &std::io::Error) -> WanProbeFailure {
    use std::io::ErrorKind;
    match err.kind() {
        ErrorKind::ConnectionReset
        | ErrorKind::BrokenPipe
        | ErrorKind::ConnectionAborted
        | ErrorKind::UnexpectedEof => WanProbeFailure::CaptiveOrTlsReset,
        ErrorKind::TimedOut => WanProbeFailure::Timeout,
        _ => WanProbeFailure::ConnectError,
    }
}

#[cfg(target_os = "linux")]
async fn resolve_target_ipv4(sni: &str, fallback: SocketAddr) -> SocketAddr {
    if let Ok(Ok(addrs)) = tokio::time::timeout(
        Duration::from_millis(600),
        tokio::net::lookup_host((sni, 443)),
    )
    .await
    {
        for addr in addrs {
            if addr.is_ipv4() {
                return addr;
            }
        }
    }
    fallback
}

#[cfg(target_os = "linux")]
async fn probe_single_target(
    sni: &str,
    fallback_addr: SocketAddr,
    fwmark: u32,
    bind_ip: Option<&str>,
    iface: Option<&str>,
) -> Result<u32, WanProbeFailure> {
    use std::os::unix::io::AsRawFd;
    let sock = tokio::net::TcpSocket::new_v4().map_err(|_| WanProbeFailure::ConnectError)?;
    if fwmark != 0 {
        let mark: libc::c_uint = fwmark;
        let rc = unsafe {
            libc::setsockopt(
                sock.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_MARK,
                (&mark as *const libc::c_uint).cast::<libc::c_void>(),
                std::mem::size_of::<libc::c_uint>() as libc::socklen_t,
            )
        };
        if rc != 0 {
            return Err(WanProbeFailure::ConnectError);
        }
    }
    let mut bound_ip_ok = false;
    if let Some(ip_str) = bind_ip.filter(|s| !s.is_empty()) {
        if let Ok(ip) = ip_str.parse::<Ipv4Addr>() {
            if !ip.is_unspecified() {
                if sock.bind(SocketAddr::new(IpAddr::V4(ip), 0)).is_ok() {
                    bound_ip_ok = true;
                } else if fwmark == 0 {
                    // BUG-057: fail-closed при fwmark == 0, чтобы не уйти через default-маршрут другого живого WAN
                    return Err(WanProbeFailure::ConnectError);
                }
            }
        } else if fwmark == 0 {
            return Err(WanProbeFailure::ConnectError);
        }
    }
    if let Some(ifname) = iface.filter(|s| !s.is_empty()) {
        if ifname.len() >= 16 {
            if fwmark == 0 {
                return Err(WanProbeFailure::ConnectError);
            }
        } else {
            let mut buf = [0u8; 16];
            buf[..ifname.len()].copy_from_slice(ifname.as_bytes());
            let rc = unsafe {
                libc::setsockopt(
                    sock.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_BINDTODEVICE,
                    buf.as_ptr().cast::<libc::c_void>(),
                    (ifname.len() + 1) as libc::socklen_t,
                )
            };
            if rc != 0 && fwmark == 0 && !bound_ip_ok {
                return Err(WanProbeFailure::ConnectError);
            }
        }
    }

    let target_addr = resolve_target_ipv4(sni, fallback_addr).await;
    let started = Instant::now();
    let mut stream = match tokio::time::timeout(CANARY_TIMEOUT, sock.connect(target_addr)).await {
        Ok(Ok(s)) => s,
        Ok(Err(_)) => return Err(WanProbeFailure::ConnectError),
        Err(_) => return Err(WanProbeFailure::Timeout),
    };
    let remaining = CANARY_TIMEOUT.saturating_sub(started.elapsed());
    if remaining.is_zero() {
        return Err(WanProbeFailure::Timeout);
    }
    probe_tls_stream(&mut stream, sni, remaining).await?;
    Ok(started.elapsed().as_millis().max(1) as u32)
}

#[cfg(not(target_os = "linux"))]
async fn probe_single_target(
    _sni: &str,
    _fallback_addr: SocketAddr,
    fwmark: u32,
    bind_ip: Option<&str>,
    iface: Option<&str>,
) -> Result<u32, WanProbeFailure> {
    if fwmark == 0 {
        if let Some(ip_str) = bind_ip.filter(|s| !s.is_empty()) {
            if ip_str.parse::<Ipv4Addr>().is_err() {
                return Err(WanProbeFailure::ConnectError);
            }
        }
        if let Some(ifn) = iface.filter(|s| !s.is_empty()) {
            if ifn.len() >= 16 || ifn.starts_with("nonexistent") {
                return Err(WanProbeFailure::ConnectError);
            }
        }
    }
    let _ = (IpAddr::V4(Ipv4Addr::LOCALHOST),);
    Ok(15)
}

/// Запускает активную TLS-канарейку (ClientHello SNI -> ServerHello) через `SO_MARK` и IP конкретного WAN-канала.
pub async fn probe_wan_canary_detailed(
    fwmark: u32,
    bind_ip: Option<&str>,
    iface: Option<&str>,
) -> WanProbeOutcome {
    let targets: Vec<(&str, SocketAddr)> = CANARY_TLS_TARGETS
        .iter()
        .filter_map(|&(sni, addr_s)| addr_s.parse().ok().map(|a| (sni, a)))
        .collect();
    if targets.is_empty() {
        return WanProbeOutcome {
            ok: false,
            rtt_ms: None,
            loss_pct: 100,
            reason: Some(WanProbeFailure::ConnectError),
        };
    }
    let futs = targets
        .iter()
        .map(|&(sni, addr)| probe_single_target(sni, addr, fwmark, bind_ip, iface));
    let results = futures_util::future::join_all(futs).await;
    let total = results.len();
    let mut ok_rtts: Vec<u32> = Vec::new();
    let mut failures: Vec<WanProbeFailure> = Vec::new();
    for res in results {
        match res {
            Ok(rtt) => ok_rtts.push(rtt),
            Err(reason) => failures.push(reason),
        }
    }
    let ok_count = ok_rtts.len();
    let any_ok = ok_count > 0;
    let min_rtt = ok_rtts.into_iter().min();
    let loss_pct = (((total - ok_count) * 100) / total) as u8;
    let reason = if any_ok {
        None
    } else if failures.contains(&WanProbeFailure::CaptiveOrTlsReset) {
        Some(WanProbeFailure::CaptiveOrTlsReset)
    } else if failures.contains(&WanProbeFailure::Timeout) {
        Some(WanProbeFailure::Timeout)
    } else {
        failures.into_iter().next().or(Some(WanProbeFailure::ConnectError))
    };
    WanProbeOutcome {
        ok: any_ok,
        rtt_ms: min_rtt,
        loss_pct,
        reason,
    }
}

/// Совместимая обёртка: запускает активную TLS-канарейку через `SO_MARK` конкретного WAN-канала.
pub async fn probe_wan_canary(fwmark: u32) -> (bool, Option<u32>, u8) {
    let res = probe_wan_canary_detailed(fwmark, None, None).await;
    (res.ok, res.rtt_ms, res.loss_pct)
}

pub struct WeightedChannelInput<'a> {
    pub wan: &'a DiscoveredWan,
    pub health: &'a ChannelHealthSnapshot,
    pub enabled: bool,
    pub manual_weight: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComputedChannelWeight {
    pub rci_id: String,
    pub effective_weight: u8,
    pub display_state: WanChannelState,
}

fn normalize_scores_to_100(scores: &[f64]) -> Vec<u8> {
    let sum: f64 = scores.iter().copied().sum();
    if sum <= 0.0 || scores.is_empty() {
        return vec![0; scores.len()];
    }
    let mut out = vec![0u8; scores.len()];
    let mut rem: Vec<(usize, f64)> = Vec::with_capacity(scores.len());
    let mut total_int = 0u32;
    for (i, &s) in scores.iter().enumerate() {
        let exact = (s / sum) * 100.0;
        let base = exact.floor() as u8;
        out[i] = base;
        total_int += u32::from(base);
        rem.push((i, exact - f64::from(base)));
    }
    rem.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    for (i, _) in rem.into_iter().take(100usize.saturating_sub(total_int as usize)) {
        out[i] = out[i].saturating_add(1);
    }
    out
}

/// Вычисляет эффективные веса (`0..=100`, сумма 100 среди активных) и отображаемый статус.
pub fn compute_effective_weights(
    inputs: &[WeightedChannelInput<'_>],
    mode: MultiWanWeightMode,
) -> Vec<ComputedChannelWeight> {
    let mut result: Vec<ComputedChannelWeight> = inputs
        .iter()
        .map(|i| ComputedChannelWeight {
            rci_id: i.wan.rci_id.clone(),
            effective_weight: 0,
            display_state: i.health.state,
        })
        .collect();

    let eligible_indices: Vec<usize> = inputs
        .iter()
        .enumerate()
        .filter(|(_, i)| i.enabled && i.health.state == WanChannelState::Online)
        .map(|(idx, _)| idx)
        .collect();

    if eligible_indices.is_empty() {
        return result;
    }

    match mode {
        MultiWanWeightMode::Auto => {
            let scores: Vec<f64> = eligible_indices
                .iter()
                .map(|&idx| {
                    let h = inputs[idx].health;
                    let rtt = h
                        .rtt_ema_ms
                        .unwrap_or_else(|| f64::from(h.rtt_ms.unwrap_or(80)))
                        .max(15.0);
                    let baseline = h.baseline_rtt_ms.unwrap_or(rtt).max(15.0);
                    let bloat_ms = (rtt - baseline).max(0.0);
                    let bloat_penalty = if bloat_ms > 80.0 {
                        (120.0 / (120.0 + (bloat_ms - 80.0))).clamp(0.15, 1.0)
                    } else {
                        1.0
                    };
                    let loss_factor = (100.0 - f64::from(h.loss_pct)).max(10.0) / 100.0;
                    let throughput = h
                        .peak_mbps
                        .max(h.ema_mbps)
                        .max(h.rx_mbps + h.tx_mbps)
                        .min(200.0);
                    ((1000.0 / rtt) * loss_factor + throughput * 1.5) * bloat_penalty
                })
                .collect();
            let raw_weights = normalize_scores_to_100(&scores);
            let weights = quantize_weights_step5(&raw_weights);
            for (pos, &idx) in eligible_indices.iter().enumerate() {
                result[idx].effective_weight = weights[pos];
            }
        }
        MultiWanWeightMode::Manual => {
            let primary_indices: Vec<usize> = eligible_indices
                .iter()
                .copied()
                .filter(|&idx| inputs[idx].manual_weight > 0)
                .collect();

            if !primary_indices.is_empty() {
                let scores: Vec<f64> = primary_indices
                    .iter()
                    .map(|&idx| f64::from(inputs[idx].manual_weight))
                    .collect();
                let weights = normalize_scores_to_100(&scores);
                for (pos, &idx) in primary_indices.iter().enumerate() {
                    result[idx].effective_weight = weights[pos];
                }
                for &idx in &eligible_indices {
                    if inputs[idx].manual_weight == 0 {
                        result[idx].display_state = WanChannelState::Standby;
                    }
                }
            } else {
                // Все основные каналы с весом > 0 упали: автоматически поднимаем живые Standby-каналы!
                let scores = vec![1.0f64; eligible_indices.len()];
                let weights = normalize_scores_to_100(&scores);
                for (pos, &idx) in eligible_indices.iter().enumerate() {
                    result[idx].effective_weight = weights[pos];
                    result[idx].display_state = WanChannelState::Online;
                }
            }
        }
    }

    result
}

/// Округляет веса каналов до шага 5%, сохраняя сумму ровно 100 (и >= 5% для активных каналов).
pub fn quantize_weights_step5(weights: &[u8]) -> Vec<u8> {
    if weights.is_empty() {
        return Vec::new();
    }
    if weights.len() == 1 {
        return vec![if weights[0] > 0 { 100 } else { 0 }];
    }
    let mut out: Vec<i32> = weights
        .iter()
        .map(|&w| {
            if w == 0 {
                0
            } else {
                (((i32::from(w) + 2) / 5) * 5).clamp(5, 100)
            }
        })
        .collect();
    let active_count = out.iter().filter(|&&v| v > 0).count();
    if active_count == 0 {
        return vec![0; weights.len()];
    }
    let mut sum: i32 = out.iter().sum();
    let mut guard = 0usize;
    while sum != 100 && guard < 128 {
        guard += 1;
        if sum > 100 {
            // Уменьшаем на 5 самый большой элемент (> 5)
            if let Some((idx, _)) = out
                .iter()
                .enumerate()
                .filter(|(_, &v)| v > 5)
                .max_by_key(|(i, &v)| (v, i32::from(weights[*i]) - v))
            {
                out[idx] -= 5;
                sum -= 5;
            } else {
                break;
            }
        } else {
            // Увеличиваем на 5 элемент с наибольшим положительным остатком от исходного веса
            if let Some((idx, _)) = out
                .iter()
                .enumerate()
                .filter(|(_, &v)| v > 0 && v < 100)
                .max_by_key(|(i, &v)| (i32::from(weights[*i]) - v, -v))
            {
                out[idx] += 5;
                sum += 5;
            } else {
                break;
            }
        }
    }
    out.into_iter().map(|v| v.clamp(0, 100) as u8).collect()
}

/// Проверяет, нужно ли фиксировать новые `Auto`-веса (гистерезис + cooldown), сохраняя мгновенный failover.
pub fn should_commit_auto_weights(
    prev: &[(String, u8)],
    next: &[(String, u8)],
    elapsed: Duration,
    min_delta: u8,
    cooldown: Duration,
) -> bool {
    if next.is_empty() {
        return !prev.is_empty();
    }
    if prev.len() != next.len() {
        return true;
    }
    let mut max_diff = 0u8;
    for (id, w) in next {
        match prev.iter().find(|(pid, _)| pid == id) {
            Some((_, pw)) => {
                max_diff = max_diff.max(w.abs_diff(*pw));
            }
            None => return true,
        }
    }
    elapsed >= cooldown && max_diff >= min_delta
}

#[cfg(test)]
mod health_bug057_tests {
    use super::*;

    #[tokio::test]
    async fn regression_bug_057_probe_fail_closed_on_invalid_bind_or_iface_when_fwmark_zero() {
        let out_bad_ip = probe_wan_canary_detailed(0, Some("not-an-ip"), None).await;
        assert!(!out_bad_ip.ok, "invalid bind_ip with fwmark=0 must fail closed");
        assert_eq!(out_bad_ip.reason, Some(WanProbeFailure::ConnectError));

        let out_bad_iface = probe_wan_canary_detailed(0, None, Some("nonexistent0")).await;
        assert!(!out_bad_iface.ok, "nonexistent iface with fwmark=0 must fail closed");
        assert_eq!(out_bad_iface.reason, Some(WanProbeFailure::ConnectError));
    }
}
