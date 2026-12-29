use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// Проверка, является ли IP-адрес внутренним, зарезервированным или небезопасным для публичных HTTP-запросов.
pub fn is_disallowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_disallowed_ipv4(v4),
        IpAddr::V6(v6) => is_disallowed_ipv6(v6),
    }
}

fn is_disallowed_ipv4(v4: Ipv4Addr) -> bool {
    let octets = v4.octets();
    let is_cgnat = octets[0] == 100 && (octets[1] & 0b1100_0000) == 64; // 100.64.0.0/10
    let is_fake_ip = octets[0] == 198 && (octets[1] == 18 || octets[1] == 19); // 198.18.0.0/15 (RFC 2544 / Mihomo Fake-IP)
    let is_this_net = octets[0] == 0; // 0.0.0.0/8
    let is_reserved = octets[0] >= 240; // 240.0.0.0/4
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_multicast()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || is_cgnat
        || is_fake_ip
        || is_this_net
        || is_reserved
}

fn is_disallowed_ipv6(v6: Ipv6Addr) -> bool {
    if let Some(v4) = v6.to_ipv4_mapped() {
        return is_disallowed_ipv4(v4);
    }
    let segs = v6.segments();
    let seg0 = segs[0];
    let is_link_local = (seg0 & 0xffc0) == 0xfe80; // fe80::/10
    let is_ula = (seg0 & 0xfe00) == 0xfc00; // fc00::/7
    // Deprecated IPv4-compatible IPv6 (::a.b.c.d)
    let is_ipv4_compat = segs[0] == 0
        && segs[1] == 0
        && segs[2] == 0
        && segs[3] == 0
        && segs[4] == 0
        && segs[5] == 0;
    // NAT64 well-known prefix (64:ff9b::/96) and local-use (64:ff9b:1::/48)
    let is_nat64 = segs[0] == 0x0064
        && segs[1] == 0xff9b
        && ((segs[2] == 0 && segs[3] == 0 && segs[4] == 0 && segs[5] == 0) || segs[2] == 0x0001);
    // 6to4 (2002::/16): reject if embedded IPv4 is disallowed
    let is_disallowed_6to4 = if segs[0] == 0x2002 {
        let embedded = Ipv4Addr::new(
            (segs[1] >> 8) as u8,
            (segs[1] & 0xff) as u8,
            (segs[2] >> 8) as u8,
            (segs[2] & 0xff) as u8,
        );
        is_disallowed_ipv4(embedded)
    } else {
        false
    };
    // Documentation (2001:db8::/32), Discard-Only (100::/64), Benchmarking (2001:2::/48), Teredo (2001::/32)
    let is_documentation = segs[0] == 0x2001 && segs[1] == 0x0db8;
    let is_discard = segs[0] == 0x0100 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0;
    let is_benchmarking = segs[0] == 0x2001 && segs[1] == 0x0002 && segs[2] == 0;
    let is_teredo = segs[0] == 0x2001 && segs[1] == 0x0000;

    v6.is_loopback()
        || v6.is_unspecified()
        || v6.is_multicast()
        || is_link_local
        || is_ula
        || is_ipv4_compat
        || is_nat64
        || is_disallowed_6to4
        || is_documentation
        || is_discard
        || is_benchmarking
        || is_teredo
}

/// Валидация публичного HTTP/HTTPS URL (SSRF-защита).
/// Разрешает только `http`/`https` и отклоняет loopback, RFC1918, link-local, CGNAT, ULA,
/// multicast, unspecified, `localhost`, `.local`, `.internal`.
pub fn validate_public_url(url: &str) -> Result<reqwest::Url, String> {
    let parsed = reqwest::Url::parse(url.trim())
        .map_err(|e| format!("Некорректный URL: {e}"))?;

    match parsed.scheme() {
        "http" | "https" => {}
        other => return Err(format!("Запрещённая схема URL: {other}")),
    }

    let raw_host = parsed
        .host_str()
        .ok_or_else(|| "В URL отсутствует хост".to_string())?;
    let host_trimmed = raw_host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    if host_trimmed.is_empty() {
        return Err("Пустой хост в URL".to_string());
    }

    let host_lower = host_trimmed.to_ascii_lowercase();
    if host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".internal")
    {
        return Err(format!("Запрещённый внутренний хост: {host_trimmed}"));
    }

    if let Ok(ip) = host_trimmed.parse::<IpAddr>() {
        if is_disallowed_ip(ip) {
            return Err(format!("Запрещённый IP-адрес: {ip}"));
        }
    }

    Ok(parsed)
}

const MAX_REDIRECT_HOPS: usize = 5;

/// Проверяет список резолвленных адресов на отсутствие внутренних/запрещённых/Fake-IP.
fn validate_resolved_addrs(
    addrs: impl IntoIterator<Item = std::net::SocketAddr>,
) -> Result<Vec<std::net::SocketAddr>, String> {
    let mut resolved_addrs = Vec::new();
    for addr in addrs {
        if is_disallowed_ip(addr.ip()) {
            return Err(format!("DNS вернул запрещённый IP-адрес: {}", addr.ip()));
        }
        resolved_addrs.push(addr);
    }
    if resolved_addrs.is_empty() {
        return Err("DNS не вернул ни одного IP-адреса".to_string());
    }
    Ok(resolved_addrs)
}

/// Валидация URL и DNS-резолв одного хопа с защитой от SSRF и DNS-rebinding.
async fn validate_and_resolve_hop(
    url: &str,
    timeout_secs: u64,
    allow_private: bool,
    use_proxy: bool,
) -> Result<(reqwest::Url, Option<(String, Vec<std::net::SocketAddr>)>), String> {
    if allow_private {
        let u = reqwest::Url::parse(url.trim())
            .map_err(|e| format!("Некорректный URL: {e}"))?;
        if !matches!(u.scheme(), "http" | "https") {
            return Err(format!("Запрещённая схема URL: {}", u.scheme()));
        }
        return Ok((u, None));
    }

    let u = validate_public_url(url)?;
    if use_proxy {
        return Ok((u, None));
    }

    let host = u
        .host_str()
        .ok_or_else(|| "В URL отсутствует хост".to_string())?
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    let port = u.port_or_known_default().unwrap_or(80);
    if host.parse::<IpAddr>().is_err() {
        let dns_res = tokio::time::timeout(
            Duration::from_secs(timeout_secs.clamp(1, 5)),
            tokio::net::lookup_host((host.as_str(), port)),
        )
        .await
        .map_err(|_| "Таймаут DNS-резолва".to_string())?;
        let addrs = dns_res.map_err(|e| format!("Ошибка DNS-резолва: {e}"))?;
        let resolved_addrs = validate_resolved_addrs(addrs)?;
        return Ok((u, Some((host, resolved_addrs))));
    }

    Ok((u, None))
}

/// Построить безопасный `reqwest::Client` с таймаутом, отключёнными авто-редиректами (`Policy::none()`)
/// и опциональной DNS-привязкой IP (`pinned_resolve`) против TOCTOU DNS-rebinding (M-01).
pub fn build_safe_client_with_resolve(
    timeout_secs: u64,
    _allow_private: bool,
    pinned_resolve: Option<(&str, &[std::net::SocketAddr])>,
) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(timeout_secs.clamp(1, 5)))
        .timeout(Duration::from_secs(timeout_secs.max(1)))
        .redirect(reqwest::redirect::Policy::none());
    if let Some((host, addrs)) = pinned_resolve {
        if !addrs.is_empty() {
            builder = builder.resolve_to_addrs(host, addrs);
        }
    }
    builder
        .build()
        .map_err(|e| format!("Ошибка инициализации HTTP-клиента: {e}"))
}

pub fn build_safe_client(timeout_secs: u64, allow_private: bool) -> Result<reqwest::Client, String> {
    build_safe_client_with_resolve(timeout_secs, allow_private, None)
}

async fn send_safe_get_with_proxy(
    url: &str,
    max_bytes: usize,
    timeout_secs: u64,
    allow_private: bool,
    headers: &[(&str, &str)],
    proxy_url: Option<&str>,
) -> Result<reqwest::Response, String> {
    let mut current_url = url.trim().to_string();
    let mut initial_origin: Option<String> = None;

    for hop in 0..=MAX_REDIRECT_HOPS {
        let (parsed, pinned_dns) =
            validate_and_resolve_hop(&current_url, timeout_secs, allow_private, proxy_url.is_some())
                .await?;
        let origin_now = parsed.origin().ascii_serialization();
        let same_origin = match &initial_origin {
            Some(orig) => orig == &origin_now,
            None => {
                initial_origin = Some(origin_now);
                true
            }
        };

        let client = if let Some(px) = proxy_url {
            let proxy =
                reqwest::Proxy::all(px).map_err(|e| format!("Некорректный URL прокси: {e}"))?;
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(timeout_secs.clamp(1, 8)))
                .timeout(Duration::from_secs(timeout_secs.max(1)))
                .redirect(reqwest::redirect::Policy::none())
                .proxy(proxy)
                .build()
                .map_err(|e| format!("Ошибка инициализации HTTP-клиента с прокси: {e}"))?
        } else {
            let pinned_ref = pinned_dns
                .as_ref()
                .map(|(h, a)| (h.as_str(), a.as_slice()));
            build_safe_client_with_resolve(timeout_secs, allow_private, pinned_ref)?
        };

        let mut req = client.get(parsed.clone());
        for (k, v) in headers {
            if !same_origin
                && (k.eq_ignore_ascii_case("authorization") || k.eq_ignore_ascii_case("cookie"))
            {
                continue;
            }
            req = req.header(*k, *v);
        }

        let resp = req
            .send()
            .await
            .map_err(|e| format!("Ошибка HTTP-запроса: {}", e.without_url()))?;

        if resp.status().is_redirection() {
            if hop == MAX_REDIRECT_HOPS {
                return Err(format!(
                    "Превышен лимит редиректов (максимум {MAX_REDIRECT_HOPS})"
                ));
            }
            let loc = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| format!("Редирект {} без заголовка Location", resp.status()))?;
            let next_url = parsed
                .join(loc.trim())
                .map_err(|e| format!("Некорректный URL редиректа: {e}"))?;
            current_url = next_url.to_string();
            continue;
        }

        if !resp.status().is_success() {
            return Err(format!("HTTP статус {}", resp.status()));
        }

        if let Some(len) = resp.content_length() {
            if len > max_bytes as u64 {
                return Err(format!(
                    "Размер ответа ({len} байт) превышает лимит {max_bytes} байт"
                ));
            }
        }

        return Ok(resp);
    }

    Err(format!(
        "Превышен лимит редиректов (максимум {MAX_REDIRECT_HOPS})"
    ))
}

/// Скачать тело ответа в байтах со строгим ограничением `max_bytes` и санитизацией ошибок (`without_url`).
pub async fn fetch_bytes_bounded(
    url: &str,
    max_bytes: usize,
    timeout_secs: u64,
    allow_private: bool,
    headers: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    fetch_bytes_bounded_with_proxy(url, max_bytes, timeout_secs, allow_private, headers, None).await
}

/// Скачать тело ответа в байтах с опциональным локальным HTTP-прокси (fallback при блокировках CDN).
pub async fn fetch_bytes_bounded_with_proxy(
    url: &str,
    max_bytes: usize,
    timeout_secs: u64,
    allow_private: bool,
    headers: &[(&str, &str)],
    proxy_url: Option<&str>,
) -> Result<Vec<u8>, String> {
    let resp = send_safe_get_with_proxy(
        url,
        max_bytes,
        timeout_secs,
        allow_private,
        headers,
        proxy_url,
    )
    .await?;

    let mut buf = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("Ошибка чтения HTTP-потока: {}", e.without_url()))?;
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("Размер ответа превышает лимит {max_bytes} байт"));
        }
        buf.extend_from_slice(&chunk);
    }

    Ok(buf)
}

/// Параметры потоковой загрузки файла на диск (`fetch_to_file_bounded_with_proxy`).
pub struct FileFetchOptions<'a> {
    pub max_bytes: usize,
    pub timeout_secs: u64,
    pub allow_private: bool,
    pub headers: &'a [(&'a str, &'a str)],
    pub proxy_url: Option<&'a str>,
}

/// Потоково скачать ответ в файл на диске без удержания тела в ОЗУ, с подсчётом SHA-256 и коллбэком прогресса.
pub async fn fetch_to_file_bounded_with_proxy<F>(
    url: &str,
    dest_path: &Path,
    opts: FileFetchOptions<'_>,
    mut on_progress: F,
) -> Result<(u64, Option<u64>, String), String>
where
    F: FnMut(u64, Option<u64>),
{
    let resp = send_safe_get_with_proxy(
        url,
        opts.max_bytes,
        opts.timeout_secs,
        opts.allow_private,
        opts.headers,
        opts.proxy_url,
    )
    .await?;

    let total_bytes = resp.content_length();
    static FILE_FETCH_NONCE: portable_atomic::AtomicU64 = portable_atomic::AtomicU64::new(0);
    let nonce = FILE_FETCH_NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_path = dest_path.with_file_name(format!(
        "{}.{}.{}.part",
        dest_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "download".to_string()),
        std::process::id(),
        nonce
    ));

    let write_res: Result<(u64, String), String> = async {
        let file = tokio::fs::File::create(&tmp_path)
            .await
            .map_err(|e| format!("Не удалось создать файл {}: {e}", tmp_path.display()))?;
        let mut writer = tokio::io::BufWriter::with_capacity(64 * 1024, file);
        let mut hasher = Sha256::new();
        let mut downloaded: u64 = 0;
        on_progress(0, total_bytes);

        let mut stream = resp.bytes_stream();
        loop {
            let next = tokio::time::timeout(Duration::from_secs(20), stream.next())
                .await
                .map_err(|_| "Таймаут чтения HTTP-потока (нет данных 20 с)".to_string())?;
            let Some(chunk_res) = next else {
                break;
            };
            let chunk =
                chunk_res.map_err(|e| format!("Ошибка чтения HTTP-потока: {}", e.without_url()))?;
            if downloaded.saturating_add(chunk.len() as u64) > opts.max_bytes as u64 {
                return Err(format!("Размер ответа превышает лимит {} байт", opts.max_bytes));
            }
            hasher.update(&chunk);
            writer
                .write_all(&chunk)
                .await
                .map_err(|e| format!("Ошибка записи на диск: {e}"))?;
            downloaded = downloaded.saturating_add(chunk.len() as u64);
            on_progress(downloaded, total_bytes);
        }

        writer
            .flush()
            .await
            .map_err(|e| format!("Ошибка завершения записи файла: {e}"))?;
        let hex_digest = hex::encode(hasher.finalize());
        Ok((downloaded, hex_digest))
    }
    .await;

    let (downloaded, hex_digest) = match write_res {
        Ok(v) => v,
        Err(e) => {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(e);
        }
    };

    if let Err(e) = tokio::fs::rename(&tmp_path, dest_path).await {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(format!(
            "Не удалось атомарно сохранить файл {}: {e}",
            dest_path.display()
        ));
    }
    Ok((downloaded, total_bytes, hex_digest))
}

/// Скачать тело ответа в байтах со строгим ограничением `max_bytes` (SSRF-защита: только публичные URL + проверка каждого редиректа).
pub async fn fetch_bounded(
    url: &str,
    max_bytes: usize,
    timeout_secs: u64,
) -> Result<Vec<u8>, String> {
    fetch_bytes_bounded(url, max_bytes, timeout_secs, false, &[]).await
}

/// Скачать текстовый ответ со строгим ограничением `max_bytes`.
pub async fn fetch_text_bounded(
    url: &str,
    max_bytes: usize,
    timeout_secs: u64,
    allow_private: bool,
    headers: &[(&str, &str)],
) -> Result<String, String> {
    let bytes = fetch_bytes_bounded(url, max_bytes, timeout_secs, allow_private, headers).await?;
    String::from_utf8(bytes).map_err(|e| format!("Ответ не является валидным UTF-8: {e}"))
}

/// Белый список стандартных URL для проверки связности (connectivity probes).
pub fn is_allowed_probe_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url.trim()) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let path = parsed.path();

    matches!(
        (host.as_str(), path),
        ("connectivitycheck.gstatic.com" | "www.gstatic.com", "/generate_204")
            | ("cp.cloudflare.com", "/generate_204" | "/")
            | ("1.1.1.1", "/cdn-cgi/trace" | "/generate_204")
            | (
                "www.google.com" | "clients3.google.com" | "connectivitycheck.android.com",
                "/generate_204",
            )
            | ("detectportal.firefox.com", "/success.txt" | "/canonical.html" | "/")
            | ("yandex.ru" | "www.yandex.ru", "/generate_204")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_public_url_rejects_private_and_local_targets() {
        let bad = [
            "http://127.0.0.1/admin",
            "http://[::1]:1001/",
            "http://localhost:8080/test",
            "https://router.local/api",
            "https://metadata.internal/latest",
            "http://10.0.0.1/",
            "http://172.16.5.4/",
            "http://192.168.1.1/",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.64.0.1/",
            "http://198.18.0.5/",
            "http://198.19.255.254/",
            "http://[fc00::1]/",
            "http://[fe80::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://224.0.0.1/",
            "http://0.0.0.0/",
            "file:///etc/passwd",
            "ftp://example.com/file",
        ];
        for u in bad {
            assert!(validate_public_url(u).is_err(), "expected rejection for {u}");
        }

        assert!(validate_public_url("https://api.github.com/repos/owner/repo").is_ok());
        assert!(validate_public_url("http://1.1.1.1/cdn-cgi/trace").is_ok());
    }

    #[test]
    fn allowed_probe_url_matches_only_standard_probes() {
        assert!(is_allowed_probe_url("http://connectivitycheck.gstatic.com/generate_204"));
        assert!(is_allowed_probe_url("https://cp.cloudflare.com/generate_204"));
        assert!(is_allowed_probe_url("https://www.google.com/generate_204"));
        assert!(is_allowed_probe_url("http://detectportal.firefox.com/success.txt"));
        assert!(is_allowed_probe_url("https://yandex.ru/generate_204"));

        assert!(!is_allowed_probe_url("http://192.168.1.1/generate_204"));
        assert!(!is_allowed_probe_url("https://evil.example.com/generate_204"));
        assert!(!is_allowed_probe_url("file:///etc/passwd"));
    }

    #[test]
    fn build_safe_client_succeeds() {
        assert!(build_safe_client(10, false).is_ok());
        assert!(build_safe_client(10, true).is_ok());
    }

    #[tokio::test]
    async fn fetch_bounded_rejects_private_and_non_http_urls() {
        assert!(fetch_bounded("http://127.0.0.1:8080/secret", 1024, 5).await.is_err());
        assert!(fetch_bounded("http://192.168.1.1/rci", 1024, 5).await.is_err());
        assert!(fetch_bounded("file:///etc/passwd", 1024, 5).await.is_err());
    }

    #[test]
    fn validate_resolved_addrs_rejects_dns_rebinding_and_fake_ip() {
        use std::net::SocketAddr;
        assert!(validate_resolved_addrs([SocketAddr::from(([127, 0, 0, 1], 80))]).is_err());
        assert!(validate_resolved_addrs([SocketAddr::from(([192, 168, 1, 1], 80))]).is_err());
        assert!(validate_resolved_addrs([SocketAddr::from(([198, 18, 0, 1], 443))]).is_err());
        assert!(validate_resolved_addrs([
            SocketAddr::from(([1, 1, 1, 1], 443)),
            SocketAddr::from(([10, 0, 0, 1], 443)),
        ])
        .is_err());
        assert!(validate_resolved_addrs(std::iter::empty()).is_err());

        let ok = validate_resolved_addrs([SocketAddr::from(([1, 1, 1, 1], 443))]).unwrap();
        assert_eq!(ok.len(), 1);
    }

    #[tokio::test]
    async fn manual_redirect_loop_follows_valid_hops_and_enforces_limit() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let resp = if first_line.starts_with("GET /start ") {
                        "HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    } else if first_line.starts_with("GET /final ") {
                        "HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nhop-ok!"
                    } else if first_line.starts_with("GET /loop ") {
                        "HTTP/1.1 302 Found\r\nLocation: /loop\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    } else {
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        let body = fetch_bytes_bounded(&format!("http://{addr}/start"), 1024, 5, true, &[])
            .await
            .unwrap();
        assert_eq!(body, b"hop-ok!");

        let err = fetch_bytes_bounded(&format!("http://{addr}/loop"), 1024, 5, true, &[])
            .await
            .unwrap_err();
        assert!(
            err.contains("лимит редиректов"),
            "expected redirect limit error, got: {err}"
        );

        // Проверяем, что валидация хопа редиректа в публичном режиме отклоняет private/Fake-IP/localhost
        assert!(validate_and_resolve_hop("http://127.0.0.1/admin", 2, false, false)
            .await
            .is_err());
        assert!(validate_and_resolve_hop("http://198.18.0.5/fake", 2, false, false)
            .await
            .is_err());
        assert!(validate_and_resolve_hop("http://localhost/secret", 2, false, false)
            .await
            .is_err());

        server.abort();
    }

    #[tokio::test]
    async fn regression_bug_011_ipv6_ssrf_and_partial_file_cleanup() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        // 1. Extended IPv6 SSRF checks: NAT64, 6to4 private, documentation, discard, IPv4-compatible
        for ip_str in [
            "64:ff9b::192.168.1.1",
            "64:ff9b:1::1",
            "2002:7f00:0001::1",
            "2002:c0a8:0101::1",
            "2001:db8::1",
            "100::1",
            "2001:2::1",
            "2001::1",
            "::127.0.0.1",
        ] {
            let ip: IpAddr = ip_str.parse().unwrap();
            assert!(is_disallowed_ip(ip), "IPv6 {ip_str} must be disallowed");
        }
        // Public 6to4 (1.1.1.1 = 0101:0101) and public global IPv6 remain allowed
        assert!(!is_disallowed_ip("2606:4700:4700::1111".parse().unwrap()));
        assert!(!is_disallowed_ip("2002:0101:0101::1".parse().unwrap()));

        // 2. Truncated stream mid-download must NOT leave partial dest_path or corrupt existing file
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 512];
                let _ = sock.read(&mut buf).await;
                let _ = sock
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4096\r\nConnection: close\r\n\r\npartial")
                    .await;
                let _ = sock.shutdown().await;
            }
        });

        let dir = std::env::temp_dir().join(format!("xkeen_bug011_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let dest = dir.join("target.bin");
        std::fs::write(&dest, b"original-good-content").unwrap();

        let res = fetch_to_file_bounded_with_proxy(
            &format!("http://{addr}/truncated"),
            &dest,
            FileFetchOptions {
                max_bytes: 1024 * 1024,
                timeout_secs: 5,
                allow_private: true,
                headers: &[],
                proxy_url: None,
            },
            |_, _| {},
        )
        .await;
        assert!(res.is_err(), "truncated response must fail");
        assert_eq!(
            std::fs::read(&dest).unwrap(),
            b"original-good-content",
            "existing dest_path must remain intact after failed download"
        );

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
