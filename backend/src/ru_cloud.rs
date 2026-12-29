//! Прямой WAN-транспорт для RU-облака (Яндекс Диск, RU S3) без утечки в прокси и системный DNS.
//!
//! Инвариант INV-1:
//! - Запросы идут строго через физический WAN-интерфейс (`no_proxy`, `local_address`, на Linux `interface`/`SO_BINDTODEVICE`).
//! - Собственный UDP-53 DNS-резолвер через WAN; ответы из `198.18.0.0/15`, private, CGNAT, loopback отбрасываются.
//! - `redirect::Policy::none()` + ручной цикл редиректов (лимит `MAX_REDIRECTS = 3`) с проверкой allowlist и повторным WAN DNS.

use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::UdpSocket;

use crate::AppState;

/// Максимальное количество HTTP-редиректов (301/302/303/307/308).
pub const MAX_REDIRECTS: usize = 3;
/// Максимальное число DNS-серверов, опрашиваемых за один резолв.
const MAX_DNS_SERVERS: usize = 3;
/// Таймаут одного UDP DNS-запроса.
const DNS_TIMEOUT_SECS: u64 = 3;
/// Таймаут установки TCP/TLS-соединения.
const CONNECT_TIMEOUT_SECS: u64 = 5;
/// Общий таймаут HTTP-запроса.
const REQUEST_TIMEOUT_SECS: u64 = 20;
/// Максимальное число переходов по DNS compression pointers (защита от циклов).
const MAX_DNS_POINTER_JUMPS: usize = 16;

static DNS_TXID: AtomicU16 = AtomicU16::new(0x4100);

/// Параметры физического WAN-интерфейса для прямого выхода в RU-облако.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectWan {
    pub iface: String,
    pub src_ip: IpAddr,
    pub dns: Vec<Ipv4Addr>,
}

/// Проверка, входит ли хост в строгий allowlist доменов RU-облака.
pub fn is_allowed_ru_host(host: &str) -> bool {
    let h = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if h.is_empty() {
        return false;
    }

    const EXACT: &[&str] = &[
        "disk.yandex.ru",
        "disk.yandex.com",
        "yadi.sk",
        "cloud-api.yandex.net",
        "downloader.disk.yandex.ru",
        "storage.yandexcloud.net",
        "hb.ru-msk.vkcs.cloud",
    ];
    if EXACT.contains(&h.as_str()) {
        return true;
    }

    const SUFFIXES: &[&str] = &[
        ".disk.yandex.net",
        ".storage.yandex.net",
        ".vkcloud-storage.ru",
    ];
    SUFFIXES
        .iter()
        .any(|sfx| h.ends_with(sfx) && h.len() > sfx.len())
}

/// Проверка, относится ли URL к разрешённому RU-облаку.
pub fn is_ru_cloud_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url.trim()) else {
        return false;
    };
    if !matches!(parsed.scheme(), "https" | "http") {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    parsed.host_str().is_some_and(is_allowed_ru_host)
}

/// Проверка, является ли URL публичной ссылкой Яндекс Диска (файл `/i/` или папка `/d/`).
pub fn is_yandex_disk_public_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url.trim()) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    matches!(h.as_str(), "disk.yandex.ru" | "disk.yandex.com" | "yadi.sk")
        && (parsed.path().starts_with("/i/") || parsed.path().starts_with("/d/"))
}

/// Извлекает DNS-серверы IPv4 из ответов RCI (`/rci/show/interface` и `/rci/show/ip/name-server`)
/// и дополняет их резервными Яндекс DNS (`77.88.8.8`, `77.88.8.1`).
pub fn collect_wan_dns_servers(
    rci_iface: Option<&serde_json::Value>,
    rci_ns: Option<&serde_json::Value>,
) -> Vec<Ipv4Addr> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    let mut push_if_valid = |s: &str| {
        if let Ok(ip) = s.trim().parse::<Ipv4Addr>() {
            let octets = ip.octets();
            let is_fake_ip = octets[0] == 198 && (octets[1] == 18 || octets[1] == 19);
            if !ip.is_loopback()
                && !ip.is_unspecified()
                && !ip.is_multicast()
                && !ip.is_broadcast()
                && !is_fake_ip
                && seen.insert(ip)
            {
                out.push(ip);
            }
        }
    };

    if let Some(ns) = rci_ns {
        if let Some(arr) = ns.as_array() {
            for item in arr {
                if let Some(s) = item.as_str() {
                    push_if_valid(s);
                } else if let Some(s) = item.get("address").and_then(|v| v.as_str()) {
                    push_if_valid(s);
                }
            }
        } else if let Some(obj) = ns.as_object() {
            if let Some(arr) = obj.get("server").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        push_if_valid(s);
                    } else if let Some(s) = item.get("address").and_then(|v| v.as_str()) {
                        push_if_valid(s);
                    }
                }
            }
        }
    }

    if let Some(ifaces) = rci_iface.and_then(|v| v.as_object()) {
        for (_id, info) in ifaces {
            if let Some(dns_arr) = info.get("dns").and_then(|v| v.as_array()) {
                for item in dns_arr {
                    if let Some(s) = item.as_str() {
                        push_if_valid(s);
                    }
                }
            }
        }
    }

    push_if_valid("77.88.8.8");
    push_if_valid("77.88.8.1");
    out.truncate(MAX_DNS_SERVERS);
    out
}

/// Запасной парсер `ip -4 addr show` + `ip -4 route show` для point-to-point WAN-интерфейсов
/// (например `ppp0` PPPoE/PPP: `inet 109.184.62.213 peer 109.184.0.1/32` и `default dev ppp0` без `via`),
/// которые не попадают в `multiwan::discovery::discover_wans`.
pub fn parse_direct_wan_from_ip_cmds(
    ip_addr_out: &str,
    ip_route_out: &str,
) -> Option<(String, Ipv4Addr)> {
    // 1. Собираем пары (iface -> ipv4) из `ip -4 addr show`
    let mut iface_ip: std::collections::HashMap<String, Ipv4Addr> = std::collections::HashMap::new();
    let mut cur_iface: Option<String> = None;
    for line in ip_addr_out.lines() {
        let trimmed = line.trim();
        if !line.starts_with(' ') && !line.starts_with('\t') {
            if let Some((_, rest)) = trimmed.split_once(':') {
                if let Some((name_raw, _)) = rest.split_once(':') {
                    let name = name_raw.trim().split('@').next().unwrap_or("").trim();
                    if !name.is_empty() && !crate::multiwan::discovery::is_excluded_linux_iface(name) {
                        cur_iface = Some(name.to_string());
                    } else {
                        cur_iface = None;
                    }
                }
            }
        } else if let Some(ref iface) = cur_iface {
            if let Some(after_inet) = trimmed.strip_prefix("inet ") {
                let first_tok = after_inet.split_whitespace().next().unwrap_or("");
                let ip_str = first_tok.split('/').next().unwrap_or("");
                if let Ok(ip) = ip_str.parse::<Ipv4Addr>() {
                    if !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local() {
                        iface_ip.entry(iface.clone()).or_insert(ip);
                    }
                }
            }
        }
    }

    // 2. Ищем `default ... dev <iface>` среди неисключённых физических WAN
    for line in ip_route_out.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("default ") {
            continue;
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        for w in tokens.windows(2) {
            if w[0] == "dev" {
                let dev = w[1];
                if !crate::multiwan::discovery::is_excluded_linux_iface(dev) {
                    if let Some(&ip) = iface_ip.get(dev) {
                        return Some((dev.to_string(), ip));
                    }
                }
            }
        }
    }
    None
}

/// Обнаруживает активный физический Linux WAN-интерфейс напрямую через OS (`ip -4 addr/route`)
/// без `AppState`, дополняя DNS резервными серверами `77.88.8.8`, `77.88.8.1`.
pub async fn discover_direct_wan_os() -> Result<DirectWan, String> {
    #[cfg(unix)]
    let fallback = {
        let (a, r) = tokio::join!(
            tokio::process::Command::new("ip").args(["-4", "addr", "show"]).output(),
            tokio::process::Command::new("ip").args(["-4", "route", "show", "table", "all"]).output(),
        );
        let addr_out = a.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        let route_out = r.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        parse_direct_wan_from_ip_cmds(&addr_out, &route_out)
    };
    #[cfg(not(unix))]
    let fallback: Option<(String, Ipv4Addr)> = None;

    let (iface, src_ip) = fallback.ok_or_else(|| {
        "Физический Linux WAN-интерфейс не обнаружен (фоллбэк в прокси запрещён)".to_string()
    })?;

    Ok(DirectWan {
        iface,
        src_ip: IpAddr::V4(src_ip),
        dns: collect_wan_dns_servers(None, None),
    })
}

/// Обнаруживает активный физический WAN-интерфейс (независимо от `multiwan.enabled`).
/// При отсутствии WAN возвращает ошибку; фоллбэк в прокси запрещён.
pub async fn discover_direct_wan(state: &AppState) -> Result<DirectWan, String> {
    let cfg = state.cfg_snapshot().await;
    let (wans, _lan_cidrs) = crate::multiwan::discovery::discover_wans(&state.http, &cfg).await;

    let selected = wans
        .iter()
        .filter(|w| !w.linux_iface.trim().is_empty() && w.ipv4.parse::<Ipv4Addr>().is_ok())
        .min_by_key(|w| match w.kind {
            crate::multiwan::discovery::WanKind::Modem => 0u8,
            crate::multiwan::discovery::WanKind::Ethernet => 1u8,
            crate::multiwan::discovery::WanKind::Wisp => 2u8,
        })
        .and_then(|w| w.ipv4.parse::<Ipv4Addr>().ok().map(|ip| (w.linux_iface.clone(), ip)));

    let (iface, src_ip) = match selected {
        Some(pair) => pair,
        None => {
            #[cfg(unix)]
            let fallback = {
                let (a, r) = tokio::join!(
                    tokio::process::Command::new("ip").args(["-4", "addr", "show"]).output(),
                    tokio::process::Command::new("ip").args(["-4", "route", "show", "table", "all"]).output(),
                );
                let addr_out = a.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
                let route_out = r.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
                parse_direct_wan_from_ip_cmds(&addr_out, &route_out)
            };
            #[cfg(not(unix))]
            let fallback: Option<(String, Ipv4Addr)> = None;

            fallback.ok_or_else(|| {
                "Физический WAN-интерфейс не обнаружен (фоллбэк в прокси запрещён)".to_string()
            })?
        }
    };

    let (rci_iface, rci_ns) = tokio::join!(
        crate::rci::get_raw_json(&state.http, &cfg, "/rci/show/interface"),
        crate::rci::get_raw_json(&state.http, &cfg, "/rci/show/ip/name-server"),
    );
    let dns = collect_wan_dns_servers(rci_iface.ok().as_ref(), rci_ns.ok().as_ref());

    Ok(DirectWan {
        iface,
        src_ip: IpAddr::V4(src_ip),
        dns,
    })
}

/// Собирает стандартный UDP DNS A-запрос (RFC 1035).
pub fn build_dns_a_query(host: &str, txid: u16) -> Result<Vec<u8>, String> {
    let clean = host.trim().trim_end_matches('.');
    if clean.is_empty() || clean.len() > 253 {
        return Err(format!("Некорректное имя хоста для DNS: {host}"));
    }
    let mut pkt = Vec::with_capacity(64);
    pkt.extend_from_slice(&txid.to_be_bytes());
    pkt.extend_from_slice(&0x0100u16.to_be_bytes()); // standard query, RD=1
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT=1
    pkt.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT
    pkt.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT
    pkt.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT

    for label in clean.split('.') {
        if label.is_empty() || label.len() > 63 || !label.is_ascii() {
            return Err(format!("Некорректная метка домена: {label}"));
        }
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0); // root terminator
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QTYPE = A
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QCLASS = IN
    Ok(pkt)
}

fn skip_dns_name(buf: &[u8], mut pos: usize) -> Result<usize, String> {
    let mut jumps = 0usize;
    let mut end_pos: Option<usize> = None;
    let mut steps = 0usize;
    while pos < buf.len() && steps < 128 {
        steps += 1;
        let len = buf[pos];
        if len == 0 {
            return Ok(end_pos.unwrap_or(pos + 1));
        }
        if (len & 0xC0) == 0xC0 {
            if pos + 1 >= buf.len() {
                return Err("Усечённый DNS-указатель".into());
            }
            jumps += 1;
            if jumps > MAX_DNS_POINTER_JUMPS {
                return Err("Превышен лимит DNS compression pointers".into());
            }
            if end_pos.is_none() {
                end_pos = Some(pos + 2);
            }
            let ptr = (((len & 0x3F) as usize) << 8) | (buf[pos + 1] as usize);
            if ptr >= buf.len() {
                return Err("Некорректное смещение DNS-указателя".into());
            }
            pos = ptr;
        } else if (len & 0xC0) == 0 {
            let next = pos + 1 + (len as usize);
            if next > buf.len() {
                return Err("Усечённая DNS-метка".into());
            }
            pos = next;
        } else {
            return Err("Неизвестный тип DNS-метки".into());
        }
    }
    Err("Незавершённое имя в DNS-ответе".into())
}

/// Разбирает UDP DNS-ответ и извлекает публичные IPv4 A-записи, отбрасывая Fake-IP и локальные сети.
pub fn parse_dns_a_response(buf: &[u8], expected_txid: u16) -> Result<Vec<IpAddr>, String> {
    if buf.len() < 12 {
        return Err("DNS-ответ короче 12 байт".into());
    }
    let txid = u16::from_be_bytes([buf[0], buf[1]]);
    if txid != expected_txid {
        return Err("Несовпадение TXID в DNS-ответе".into());
    }
    let flags = u16::from_be_bytes([buf[2], buf[3]]);
    let is_response = (flags & 0x8000) != 0;
    let rcode = flags & 0x000F;
    if !is_response {
        return Err("Пакет не является DNS-ответом".into());
    }
    if rcode != 0 {
        return Err(format!("DNS вернул ошибку RCODE={rcode}"));
    }

    let qdcount = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;
    if qdcount > 8 || ancount > 64 {
        return Err("Аномальное количество записей в DNS-ответе".into());
    }

    let mut pos = 12usize;
    for _ in 0..qdcount {
        pos = skip_dns_name(buf, pos)?;
        if pos + 4 > buf.len() {
            return Err("Усечённая секция вопроса в DNS-ответе".into());
        }
        pos += 4; // QTYPE + QCLASS
    }

    let mut ips = Vec::new();
    for _ in 0..ancount {
        pos = skip_dns_name(buf, pos)?;
        if pos + 10 > buf.len() {
            return Err("Усечённый заголовок ответа DNS".into());
        }
        let rtype = u16::from_be_bytes([buf[pos], buf[pos + 1]]);
        let rclass = u16::from_be_bytes([buf[pos + 2], buf[pos + 3]]);
        let rdlen = u16::from_be_bytes([buf[pos + 8], buf[pos + 9]]) as usize;
        pos += 10;
        if pos + rdlen > buf.len() {
            return Err("Усечённые данные записи DNS".into());
        }
        if rtype == 1 && rclass == 1 && rdlen == 4 {
            let v4 = Ipv4Addr::new(buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]);
            let ip = IpAddr::V4(v4);
            if !crate::safe_http::is_disallowed_ip(ip) && !ips.contains(&ip) {
                ips.push(ip);
            }
        }
        pos += rdlen;
    }

    if ips.is_empty() {
        return Err("DNS не вернул ни одного разрешённого публичного IPv4".into());
    }
    Ok(ips)
}

#[cfg(target_os = "linux")]
fn bind_udp_socket_to_device(sock: &UdpSocket, iface: &str) {
    use std::os::unix::io::AsRawFd;
    let clean = iface.trim();
    if clean.is_empty() || clean.len() >= libc::IFNAMSIZ {
        return;
    }
    let mut name = [0u8; libc::IFNAMSIZ];
    name[..clean.len()].copy_from_slice(clean.as_bytes());
    let fd = sock.as_raw_fd();
    unsafe {
        let _ = libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_BINDTODEVICE,
            name.as_ptr() as *const libc::c_void,
            (clean.len() + 1) as libc::socklen_t,
        );
    }
}

/// Ручной UDP-53 A-резолвер строго через физический WAN (без системного `/etc/resolv.conf` и Mihomo DNS).
pub async fn resolve_host(wan: &DirectWan, host: &str) -> Result<Vec<IpAddr>, String> {
    let clean = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    if let Ok(ip) = clean.parse::<IpAddr>() {
        if crate::safe_http::is_disallowed_ip(ip) {
            return Err(format!("Запрещённый IP-адрес в URL: {ip}"));
        }
        return Ok(vec![ip]);
    }

    let dns_servers: Vec<Ipv4Addr> = if wan.dns.is_empty() {
        vec![Ipv4Addr::new(77, 88, 8, 8), Ipv4Addr::new(77, 88, 8, 1)]
    } else {
        wan.dns.iter().copied().take(MAX_DNS_SERVERS).collect()
    };

    let mut last_err = "Нет доступных WAN DNS-серверов".to_string();
    for dns_ip in dns_servers {
        let txid = DNS_TXID.fetch_add(1, Ordering::Relaxed);
        let query = build_dns_a_query(clean, txid)?;
        let sock = match UdpSocket::bind(SocketAddr::new(wan.src_ip, 0)).await {
            Ok(s) => s,
            Err(e) => {
                last_err = format!("Ошибка bind UDP-сокета на {}: {e}", wan.src_ip);
                continue;
            }
        };
        #[cfg(target_os = "linux")]
        bind_udp_socket_to_device(&sock, &wan.iface);

        let target = SocketAddr::new(IpAddr::V4(dns_ip), 53);
        if let Err(e) = sock.send_to(&query, target).await {
            last_err = format!("Ошибка отправки DNS-запроса на {dns_ip}: {e}");
            continue;
        }

        let mut buf = [0u8; 1024];
        match tokio::time::timeout(Duration::from_secs(DNS_TIMEOUT_SECS), sock.recv_from(&mut buf)).await {
            Ok(Ok((n, _from))) => match parse_dns_a_response(&buf[..n], txid) {
                Ok(ips) => return Ok(ips),
                Err(e) => last_err = format!("DNS {dns_ip}: {e}"),
            },
            Ok(Err(e)) => last_err = format!("Ошибка чтения DNS от {dns_ip}: {e}"),
            Err(_) => last_err = format!("Таймаут DNS-запроса к {dns_ip} ({DNS_TIMEOUT_SECS} с)"),
        }
    }

    Err(format!("Не удалось разрешить {clean} через WAN {}: {last_err}", wan.iface))
}

/// Проверяет допустимость одного шага URL для прямого RU-облака.
pub fn validate_ru_cloud_https_url(url: &str) -> Result<(reqwest::Url, String, u16), String> {
    let parsed = reqwest::Url::parse(url.trim())
        .map_err(|e| format!("Некорректный URL RU-облака: {e}"))?;
    if parsed.scheme() != "https" {
        return Err(format!("RU-облако допускает только HTTPS, получено: {}", parsed.scheme()));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Запрещены учётные данные (userinfo) в URL RU-облака".into());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "В URL отсутствует хост".to_string())?
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if !is_allowed_ru_host(&host) {
        return Err(format!("Хост {host} не входит в allowlist RU-облака"));
    }
    let port = parsed.port_or_known_default().unwrap_or(443);
    Ok((parsed, host, port))
}

/// Строит HTTP-клиент reqwest, жёстко привязанный к WAN, без прокси и без авторедиректов.
/// При `request_timeout = None` не ставит общий лимит на время скачивания всего тела (BUG-038),
/// оставляя `connect_timeout` и per-chunk таймауты для потоковых загрузок больших файлов.
fn build_direct_wan_client_with_timeout(
    wan: &DirectWan,
    host: &str,
    addrs: &[SocketAddr],
    request_timeout: Option<Duration>,
) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .local_address(wan.src_ip)
        .resolve_to_addrs(host, addrs)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS));

    if let Some(t) = request_timeout {
        builder = builder.timeout(t);
    }

    #[cfg(target_os = "linux")]
    let builder = if !wan.iface.trim().is_empty() {
        builder.interface(&wan.iface)
    } else {
        builder
    };

    builder
        .build()
        .map_err(|e| format!("Ошибка сборки WAN HTTP-клиента: {e}"))
}

/// Проверяет следующий hop при ручной обработке HTTP-редиректов (301/302/303/307/308).
pub fn resolve_next_redirect_url(
    current: &reqwest::Url,
    location: &str,
    hop_index: usize,
) -> Result<reqwest::Url, String> {
    if hop_index >= MAX_REDIRECTS {
        return Err(format!("Превышен лимит редиректов RU-облака (максимум {MAX_REDIRECTS})"));
    }
    let next = current
        .join(location.trim())
        .map_err(|e| format!("Некорректный заголовок Location: {e}"))?;
    let _ = validate_ru_cloud_https_url(next.as_str())?;
    Ok(next)
}

/// Выполняет прямой HTTPS GET-запрос через WAN с ручным циклом редиректов (до `MAX_REDIRECTS = 3`).
pub async fn send_direct_with_redirects(
    wan: &DirectWan,
    initial_url: &str,
    headers: &[(&str, &str)],
) -> Result<reqwest::Response, String> {
    send_direct_with_redirects_inner(
        wan,
        initial_url,
        headers,
        Some(Duration::from_secs(REQUEST_TIMEOUT_SECS)),
    )
    .await
}

async fn send_direct_with_redirects_inner(
    wan: &DirectWan,
    initial_url: &str,
    headers: &[(&str, &str)],
    request_timeout: Option<Duration>,
) -> Result<reqwest::Response, String> {
    let (mut current_url, _, _) = validate_ru_cloud_https_url(initial_url)?;

    for hop in 0..=MAX_REDIRECTS {
        let (_, host, port) = validate_ru_cloud_https_url(current_url.as_str())?;
        let ips = resolve_host(wan, &host).await?;
        let sock_addrs: Vec<SocketAddr> = ips.into_iter().map(|ip| SocketAddr::new(ip, port)).collect();
        let client = build_direct_wan_client_with_timeout(wan, &host, &sock_addrs, request_timeout)?;

        let mut req = client.get(current_url.clone());
        for (k, v) in headers {
            req = req.header(*k, *v);
        }

        let resp = tokio::time::timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS), req.send())
            .await
            .map_err(|_| format!("Таймаут ожидания ответа от {host}"))?
            .map_err(|e| format!("Ошибка прямого WAN-запроса к {host}: {}", e.without_url()))?;

        let status = resp.status();
        if matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308) {
            let loc = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| format!("HTTP {status} без заголовка Location"))?;
            current_url = resolve_next_redirect_url(&current_url, loc, hop)?;
            continue;
        }

        if !status.is_success() {
            return Err(format!("RU-облако вернуло HTTP {status} для {host}"));
        }
        return Ok(resp);
    }

    Err(format!("Превышен лимит редиректов RU-облака (максимум {MAX_REDIRECTS})"))
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

/// Формирует URL запроса к API скачивания Яндекс Диска для одиночного файла (`/i/...`)
/// или файла внутри публичной папки (`/d/<key>/<path...>` или `/d/<key>?path=/...`).
pub fn build_yandex_download_api_url(public_url: &str) -> Result<String, String> {
    let parsed = reqwest::Url::parse(public_url.trim())
        .map_err(|e| format!("Некорректный URL Яндекс Диска: {e}"))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "В URL Яндекс Диска отсутствует хост".to_string())?
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if !matches!(host.as_str(), "disk.yandex.ru" | "disk.yandex.com" | "yadi.sk") {
        return Err(format!("Хост {host} не является публичной ссылкой Яндекс Диска"));
    }

    let segments: Vec<&str> = parsed.path().split('/').filter(|s| !s.is_empty()).collect();
    if segments.len() < 2 {
        return Err("Неполный путь публичной ссылки Яндекс Диска".into());
    }

    let query_path = parsed
        .query_pairs()
        .find(|(k, _)| k == "path")
        .map(|(_, v)| v.into_owned());

    let (public_key, path_param) = match segments[0] {
        "i" => {
            let key = format!("https://{host}/i/{}", segments[1]);
            (key, None)
        }
        "d" => {
            let key = format!("https://{host}/d/{}", segments[1]);
            let sub = if segments.len() > 2 {
                Some(format!("/{}", segments[2..].join("/")))
            } else {
                query_path.map(|p| if p.starts_with('/') { p } else { format!("/{p}") })
            };
            (key, sub)
        }
        other => {
            return Err(format!("Неподдерживаемый тип ссылки Яндекс Диска: /{other}/"));
        }
    };

    let mut api_url = format!(
        "https://cloud-api.yandex.net/v1/disk/public/resources/download?public_key={}",
        percent_encode_query(&public_key)
    );
    if let Some(p) = path_param {
        api_url.push_str("&path=");
        api_url.push_str(&percent_encode_query(&p));
    }
    Ok(api_url)
}

/// Разрешает публичную ссылку Яндекс Диска (файл или файл в папке) в прямую HTTPS-ссылку скачивания.
pub async fn resolve_yandex_public(wan: &DirectWan, url: &str) -> Result<String, String> {
    let api_url = build_yandex_download_api_url(url)?;
    let resp = send_direct_with_redirects(wan, &api_url, &[("Accept", "application/json")]).await?;
    let body = read_response_bounded(resp, 64 * 1024).await?;
    let json: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|e| format!("Некорректный JSON от cloud-api.yandex.net: {e}"))?;
    let href = json
        .get("href")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "cloud-api.yandex.net не вернул поле href".to_string())?;
    let _ = validate_ru_cloud_https_url(href)?;
    Ok(href.to_string())
}

async fn read_response_bounded(resp: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>, String> {
    if let Some(len) = resp.content_length() {
        if len > max_bytes as u64 {
            return Err(format!(
                "Размер ответа ({len} байт) превышает лимит {max_bytes} байт"
            ));
        }
    }
    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    let mut chunk_count = 0usize;
    const MAX_CHUNKS: usize = 65_536;
    while chunk_count < MAX_CHUNKS {
        chunk_count += 1;
        let next = tokio::time::timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS), stream.next())
            .await
            .map_err(|_| "Таймаут чтения потока RU-облака".to_string())?;
        let Some(item) = next else {
            return Ok(out);
        };
        let chunk = item.map_err(|e| format!("Ошибка чтения потока RU-облака: {}", e.without_url()))?;
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("Размер ответа превышает лимит {max_bytes} байт"));
        }
        out.extend_from_slice(&chunk);
    }
    Err("Превышен лимит итераций чтения потока RU-облака".into())
}

/// Скачивает ресурс из RU-облака в память со строгим контролем `max_bytes`.
pub async fn fetch_bytes(wan: &DirectWan, url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let target = if is_yandex_disk_public_url(url) {
        resolve_yandex_public(wan, url).await?
    } else {
        url.trim().to_string()
    };
    // BUG-038: для потокового скачивания файла не ставим общий reqwest `.timeout(20s)`,
    // чтобы медленная загрузка бинарника на мобильном модеме не обрывалась; защита обеспечивается
    // `connect_timeout`, таймаутом заголовков в `send_direct_with_redirects_inner` и per-chunk таймаутом.
    let resp = send_direct_with_redirects_inner(wan, &target, &[], None).await?;
    read_response_bounded(resp, max_bytes).await
}

/// Потоково скачивает файл из RU-облака на диск с подсчётом SHA-256 на лету, `sync_all`
/// и автоматическим удалением файла при любом несовпадении `size`/`sha256` или превышении `max_bytes`.
pub async fn fetch_to_file(
    wan: &DirectWan,
    url: &str,
    dest: &Path,
    max_bytes: u64,
    expected_sha256: &str,
    expected_size: u64,
) -> Result<u64, String> {
    if expected_size > max_bytes {
        return Err(format!(
            "Ожидаемый размер файла ({expected_size} байт) превышает лимит {max_bytes} байт"
        ));
    }
    let expected_hex = expected_sha256.trim().to_ascii_lowercase();
    if expected_hex.len() != 64 || !expected_hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Некорректный формат expected_sha256 (требуется 64 hex-символа)".into());
    }

    let target = if is_yandex_disk_public_url(url) {
        resolve_yandex_public(wan, url).await?
    } else {
        url.trim().to_string()
    };

    // BUG-038: для потокового скачивания файла не ставим общий reqwest `.timeout(20s)`,
    // чтобы медленная загрузка бинарника на мобильном модеме не обрывалась; защита обеспечивается
    // `connect_timeout`, таймаутом заголовков в `send_direct_with_redirects_inner` и per-chunk таймаутом.
    let resp = send_direct_with_redirects_inner(wan, &target, &[], None).await?;
    if let Some(len) = resp.content_length() {
        if len > max_bytes {
            return Err(format!(
                "Content-Length ({len} байт) превышает лимит {max_bytes} байт"
            ));
        }
        if expected_size > 0 && len != expected_size {
            return Err(format!(
                "Content-Length ({len}) не совпадает с ожидаемым размером ({expected_size})"
            ));
        }
    }

    // BUG-188: пишем во временный `.tmp`; рабочий `dest` заменяется только после проверки size/SHA-256.
    let tmp = tmp_download_path(dest);
    let res = stream_response_to_file(resp, &tmp, max_bytes, &expected_hex, expected_size).await;
    match res {
        Ok(n) => {
            if let Err(e) = tokio::fs::rename(&tmp, dest).await {
                let _ = tokio::fs::remove_file(&tmp).await;
                return Err(format!("Не удалось заменить {}: {e}", dest.display()));
            }
            Ok(n)
        }
        Err(e) => {
            let _ = tokio::fs::remove_file(&tmp).await;
            Err(e)
        }
    }
}

fn tmp_download_path(dest: &Path) -> std::path::PathBuf {
    let mut name = dest.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".tmp");
    dest.with_file_name(name)
}

async fn stream_response_to_file(
    resp: reqwest::Response,
    dest: &Path,
    max_bytes: u64,
    expected_hex: &str,
    expected_size: u64,
) -> Result<u64, String> {
    let stream = resp
        .bytes_stream()
        .map(|item| item.map_err(|e| format!("Ошибка чтения потока: {}", e.without_url())));
    stream_chunks_to_file(stream, dest, max_bytes, expected_hex, expected_size).await
}

async fn stream_chunks_to_file<T, S>(
    mut stream: S,
    dest: &Path,
    max_bytes: u64,
    expected_hex: &str,
    expected_size: u64,
) -> Result<u64, String>
where
    T: AsRef<[u8]>,
    S: futures_util::Stream<Item = Result<T, String>> + Unpin,
{
    if let Some(parent) = dest.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    let res: Result<u64, String> = async {
        let file = tokio::fs::File::create(dest)
            .await
            .map_err(|e| format!("Не удалось создать файл {}: {e}", dest.display()))?;
        let mut writer = tokio::io::BufWriter::with_capacity(64 * 1024, file);
        let mut hasher = Sha256::new();
        let mut downloaded = 0u64;

        const MAX_CHUNKS: usize = 262_144;
        for _ in 0..MAX_CHUNKS {
            let next = tokio::time::timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS), stream.next())
                .await
                .map_err(|_| "Таймаут чтения потока RU-облака".to_string())?;
            let Some(item) = next else {
                writer
                    .flush()
                    .await
                    .map_err(|e| format!("Ошибка flush файла {}: {e}", dest.display()))?;
                let inner = writer.into_inner();
                inner
                    .sync_all()
                    .await
                    .map_err(|e| format!("Ошибка sync_all файла {}: {e}", dest.display()))?;

                if expected_size > 0 && downloaded != expected_size {
                    return Err(format!(
                        "Размер скачанного файла ({downloaded}) не совпадает с ожидаемым ({expected_size})"
                    ));
                }
                let actual_hex = hex::encode(hasher.finalize());
                if !actual_hex.eq_ignore_ascii_case(expected_hex) {
                    return Err(format!(
                        "Несовпадение SHA-256: получено {actual_hex}, ожидалось {expected_hex}"
                    ));
                }
                return Ok(downloaded);
            };
            let chunk = item?;
            let bytes = chunk.as_ref();
            downloaded = downloaded.saturating_add(bytes.len() as u64);
            if downloaded > max_bytes {
                return Err(format!("Размер файла превысил лимит {max_bytes} байт"));
            }
            hasher.update(bytes);
            writer
                .write_all(bytes)
                .await
                .map_err(|e| format!("Ошибка записи на диск: {e}"))?;
        }
        Err("Превышен лимит чанков при потоковой загрузке файла".into())
    }
    .await;

    if res.is_err() {
        let _ = tokio::fs::remove_file(dest).await;
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_fake_dns_response(txid: u16, ips: &[Ipv4Addr]) -> Vec<u8> {
        let mut pkt = Vec::new();
        pkt.extend_from_slice(&txid.to_be_bytes());
        pkt.extend_from_slice(&0x8180u16.to_be_bytes()); // standard response, no error
        pkt.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT = 1
        pkt.extend_from_slice(&(ips.len() as u16).to_be_bytes()); // ANCOUNT
        pkt.extend_from_slice(&0u16.to_be_bytes());
        pkt.extend_from_slice(&0u16.to_be_bytes());
        // Question: disk.yandex.ru
        for lbl in ["disk", "yandex", "ru"] {
            pkt.push(lbl.len() as u8);
            pkt.extend_from_slice(lbl.as_bytes());
        }
        pkt.push(0);
        pkt.extend_from_slice(&1u16.to_be_bytes()); // A
        pkt.extend_from_slice(&1u16.to_be_bytes()); // IN
        // Answers with compression pointer to offset 12 (0xC00C)
        for ip in ips {
            pkt.extend_from_slice(&[0xC0, 0x0C]);
            pkt.extend_from_slice(&1u16.to_be_bytes()); // A
            pkt.extend_from_slice(&1u16.to_be_bytes()); // IN
            pkt.extend_from_slice(&60u32.to_be_bytes()); // TTL
            pkt.extend_from_slice(&4u16.to_be_bytes()); // RDLEN
            pkt.extend_from_slice(&ip.octets());
        }
        pkt
    }

    #[test]
    fn test_dns_parser_rejects_fake_ip_private_cgnat_loopback() {
        let bad_resp = build_fake_dns_response(
            0x1234,
            &[
                Ipv4Addr::new(198, 18, 0, 5),
                Ipv4Addr::new(10, 0, 0, 1),
                Ipv4Addr::new(192, 168, 1, 1),
                Ipv4Addr::new(100, 64, 0, 1),
                Ipv4Addr::new(127, 0, 0, 1),
            ],
        );
        assert!(parse_dns_a_response(&bad_resp, 0x1234).is_err());

        let mixed_resp = build_fake_dns_response(
            0x1235,
            &[
                Ipv4Addr::new(198, 18, 0, 5),
                Ipv4Addr::new(77, 88, 55, 66),
                Ipv4Addr::new(127, 0, 0, 1),
            ],
        );
        let parsed = parse_dns_a_response(&mixed_resp, 0x1235).unwrap();
        assert_eq!(parsed, vec![IpAddr::V4(Ipv4Addr::new(77, 88, 55, 66))]);
    }

    #[test]
    fn test_dns_parser_handles_truncated_and_garbage() {
        assert!(parse_dns_a_response(&[], 1).is_err());
        assert!(parse_dns_a_response(&[0u8; 6], 1).is_err());
        // Self-referencing compression pointer loop
        let loop_pkt = [
            0x00, 0x01, 0x81, 0x80, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x0C,
        ];
        assert!(parse_dns_a_response(&loop_pkt, 1).is_err());
        // Wrong TXID
        let ok = build_fake_dns_response(0x0042, &[Ipv4Addr::new(77, 88, 55, 66)]);
        assert!(parse_dns_a_response(&ok, 0x0043).is_err());
    }

    #[test]
    fn test_allowlist_and_redirect_validation() {
        assert!(is_allowed_ru_host("disk.yandex.ru"));
        assert!(is_allowed_ru_host("downloader.disk.yandex.ru"));
        assert!(is_allowed_ru_host("s123vla.storage.yandex.net"));
        assert!(is_allowed_ru_host("a.b.disk.yandex.net"));
        assert!(is_allowed_ru_host("storage.yandexcloud.net"));
        assert!(is_allowed_ru_host("hb.ru-msk.vkcs.cloud"));
        assert!(is_allowed_ru_host("bucket.vkcloud-storage.ru"));

        assert!(!is_allowed_ru_host("evil.example.com"));
        assert!(!is_allowed_ru_host("storage.yandex.net.evil.com"));
        assert!(!is_allowed_ru_host("storage.yandex.net")); // requires subdomain

        // Valid 302 hop: downloader.disk.yandex.ru -> s123vla.storage.yandex.net
        let cur = reqwest::Url::parse("https://downloader.disk.yandex.ru/disk/abc").unwrap();
        let next = resolve_next_redirect_url(
            &cur,
            "https://s123vla.storage.yandex.net/rdisk/xyz",
            0,
        )
        .unwrap();
        assert_eq!(next.host_str(), Some("s123vla.storage.yandex.net"));

        // 302 to disallowed host rejected
        assert!(resolve_next_redirect_url(&cur, "https://evil.example.com/payload", 0).is_err());

        // > MAX_REDIRECTS (3) rejected
        assert!(resolve_next_redirect_url(
            &cur,
            "https://s123vla.storage.yandex.net/rdisk/xyz",
            MAX_REDIRECTS,
        )
        .is_err());
    }

    #[test]
    fn test_yandex_disk_file_and_folder_api_url() {
        let file_api = build_yandex_download_api_url("https://disk.yandex.ru/i/xXnBLHAuIfFpSA").unwrap();
        assert!(file_api.contains("cloud-api.yandex.net/v1/disk/public/resources/download?public_key="));
        assert!(!file_api.contains("&path="));

        let folder_api =
            build_yandex_download_api_url("https://disk.yandex.ru/d/AbCdEf123/manifest.json").unwrap();
        assert!(folder_api.contains("public_key=https%3A%2F%2Fdisk.yandex.ru%2Fd%2FAbCdEf123"));
        assert!(folder_api.contains("&path=%2Fmanifest.json"));

        let query_folder_api =
            build_yandex_download_api_url("https://yadi.sk/d/AbCdEf123?path=/sub/v1.json").unwrap();
        assert!(query_folder_api.contains("public_key=https%3A%2F%2Fyadi.sk%2Fd%2FAbCdEf123"));
        assert!(query_folder_api.contains("&path=%2Fsub%2Fv1.json"));
    }

    #[tokio::test]
    async fn test_fetch_to_file_deletes_on_bad_sha256_or_size_or_max_bytes() {
        let dir = std::env::temp_dir().join(format!("xr-rucloud-test-{}", std::process::id()));
        let _ = tokio::fs::create_dir_all(&dir).await;
        let dest = dir.join("artifact.bin");
        let payload = b"hello-fleet-binary";
        let good_sha = hex::encode(Sha256::digest(payload));

        // Bad sha256 -> error and file removed (tests real production stream_chunks_to_file)
        let bad_sha = "0".repeat(64);
        let s1 = futures_util::stream::iter([Ok(payload.to_vec())]);
        assert!(stream_chunks_to_file(s1, &dest, 1024, &bad_sha, payload.len() as u64)
            .await
            .is_err());
        assert!(!dest.exists(), "file must be deleted on sha256 mismatch");

        // Bad size -> error and file removed
        let s2 = futures_util::stream::iter([Ok(payload.to_vec())]);
        assert!(stream_chunks_to_file(s2, &dest, 1024, &good_sha, 999)
            .await
            .is_err());
        assert!(!dest.exists(), "file must be deleted on size mismatch");

        // Exceeds max_bytes -> error and file removed
        let s3 = futures_util::stream::iter([Ok(payload.to_vec())]);
        assert!(stream_chunks_to_file(s3, &dest, 4, &good_sha, payload.len() as u64)
            .await
            .is_err());
        assert!(!dest.exists(), "file must be deleted on max_bytes overflow");

        // Valid -> succeeds and file exists
        let s4 = futures_util::stream::iter([Ok(payload.to_vec())]);
        let n = stream_chunks_to_file(s4, &dest, 1024, &good_sha, payload.len() as u64)
            .await
            .unwrap();
        assert_eq!(n, payload.len() as u64);
        assert!(dest.exists());

        let _ = tokio::fs::remove_dir_all(&dir).await;
    }

    #[test]
    fn test_parse_direct_wan_from_ip_cmds_supports_pppoe_peer() {
        let addr = "\
1: lo: <LOOPBACK,UP,LOWER_UP> mtu 65536
    inet 127.0.0.1/8 scope host lo
34: br0: <BROADCAST,MULTICAST,UP,LOWER_UP> mtu 1500
    inet 192.168.1.1/24 brd 192.168.1.255 scope global br0
35: ppp0: <POINTOPOINT,MULTICAST,NOARP,UP,LOWER_UP> mtu 1492
    inet 109.184.62.213 peer 109.184.0.1/32 scope global ppp0
";
        let route = "\
default dev ppp0  scope link  metric 1000
192.168.1.0/24 dev br0  proto kernel  scope link  src 192.168.1.1
";
        let found = parse_direct_wan_from_ip_cmds(addr, route).unwrap();
        assert_eq!(found, ("ppp0".to_string(), Ipv4Addr::new(109, 184, 62, 213)));
    }

    #[tokio::test]
    async fn test_resolve_host_rejects_disallowed_ip_literal() {
        let wan = DirectWan {
            iface: "eth0".into(),
            src_ip: IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
            dns: vec![Ipv4Addr::new(77, 88, 8, 8)],
        };
        assert!(resolve_host(&wan, "198.18.0.5").await.is_err());
        assert!(resolve_host(&wan, "127.0.0.1").await.is_err());
        assert!(resolve_host(&wan, "10.0.0.1").await.is_err());
        assert_eq!(
            resolve_host(&wan, "77.88.55.66").await.unwrap(),
            vec![IpAddr::V4(Ipv4Addr::new(77, 88, 55, 66))]
        );
    }

    #[tokio::test]
    async fn test_discover_direct_wan_os_and_backup_dns_without_appstate() {
        let dns = collect_wan_dns_servers(None, None);
        assert_eq!(
            dns,
            vec![Ipv4Addr::new(77, 88, 8, 8), Ipv4Addr::new(77, 88, 8, 1)]
        );
        #[cfg(not(unix))]
        assert!(discover_direct_wan_os().await.is_err());
    }

    #[test]
    fn regression_bug_188_tmp_download_path_is_sibling_with_tmp_suffix() {
        let p = tmp_download_path(Path::new("/opt/sbin/xkeen-route"));
        assert_eq!(p, Path::new("/opt/sbin/xkeen-route.tmp"));
        assert_ne!(p, Path::new("/opt/sbin/xkeen-route"));
    }

    #[tokio::test]
    async fn regression_bug_188_failed_download_keeps_existing_dest() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 512];
                let _ = sock.read(&mut buf).await;
                let _ = sock
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello")
                    .await;
                let _ = sock.shutdown().await;
            }
        });
        let wan = DirectWan { iface: String::new(), src_ip: IpAddr::V4(Ipv4Addr::LOCALHOST), dns: vec![] };
        let client = build_direct_wan_client_with_timeout(&wan, "test.local", &[addr], None).unwrap();
        let resp = client.get(format!("http://test.local:{}/f.bin", addr.port())).send().await.unwrap();

        let dir = std::env::temp_dir().join(format!("xkeen_bug188_{}", std::process::id()));
        let _ = tokio::fs::create_dir_all(&dir).await;
        let dest = dir.join("work.bin");
        tokio::fs::write(&dest, b"GOOD").await.unwrap();
        let tmp = tmp_download_path(&dest);
        let bad_sha = "0".repeat(64);
        let res = stream_response_to_file(resp, &tmp, 1024, &bad_sha, 5).await;
        assert!(res.is_err());
        let _ = tokio::fs::remove_file(&tmp).await;
        assert_eq!(tokio::fs::read(&dest).await.unwrap(), b"GOOD");
        server.abort();
        let _ = tokio::fs::remove_dir_all(&dir).await;
    }

    #[tokio::test]
    async fn regression_bug_038_streaming_client_has_no_total_request_timeout() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 512];
                    let _ = sock.read(&mut buf).await;
                    let _ = sock
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 15\r\nConnection: close\r\n\r\n")
                        .await;
                    for chunk in [b"chunk", b"12345", b"abcde"] {
                        tokio::time::sleep(Duration::from_millis(120)).await;
                        if sock.write_all(chunk).await.is_err() {
                            return;
                        }
                    }
                    let _ = sock.shutdown().await;
                });
            }
        });

        let wan = DirectWan {
            iface: String::new(),
            src_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            dns: vec![],
        };
        let url = format!("http://test.local:{}/slow.bin", addr.port());

        // 1. Bounded total timeout (200ms) aborts a 360ms slow stream
        let bounded = build_direct_wan_client_with_timeout(
            &wan,
            "test.local",
            &[addr],
            Some(Duration::from_millis(200)),
        )
        .unwrap();
        let resp_bounded = bounded.get(&url).send().await.unwrap();
        assert!(
            resp_bounded.bytes().await.is_err(),
            "client with short total timeout must abort slow stream"
        );

        // 2. Streaming client (request_timeout = None) completes slow stream to disk with valid SHA-256
        let streaming = build_direct_wan_client_with_timeout(&wan, "test.local", &[addr], None).unwrap();
        let resp_stream = streaming.get(&url).send().await.unwrap();
        let dir = std::env::temp_dir().join(format!("xkeen_bug038_{}", std::process::id()));
        let _ = tokio::fs::create_dir_all(&dir).await;
        let dest = dir.join("slow.bin");
        let expected_sha = hex::encode(Sha256::digest(b"chunk12345abcde"));
        let n = stream_response_to_file(resp_stream, &dest, 1024, &expected_sha, 15)
            .await
            .expect("streaming client must complete slow download");
        assert_eq!(n, 15);

        server.abort();
        let _ = tokio::fs::remove_dir_all(&dir).await;
    }
}
