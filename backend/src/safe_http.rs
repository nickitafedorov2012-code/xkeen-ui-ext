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
    let seg0 = v6.segments()[0];
    let is_link_local = (seg0 & 0xffc0) == 0xfe80; // fe80::/10
    let is_ula = (seg0 & 0xfe00) == 0xfc00; // fc00::/7
    v6.is_loopback()
        || v6.is_unspecified()
        || v6.is_multicast()
        || is_link_local
        || is_ula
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

/// Построить безопасный `reqwest::Client` с таймаутом, политикой редиректов (до 5 хопов)
/// и опциональной DNS-привязкой IP (`pinned_resolve`) против TOCTOU DNS-rebinding (M-01).
pub fn build_safe_client_with_resolve(
    timeout_secs: u64,
    allow_private: bool,
    pinned_resolve: Option<(&str, &[std::net::SocketAddr])>,
) -> Result<reqwest::Client, String> {
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error(std::io::Error::new(
                std::io::ErrorKind::Other,
                "Превышен лимит редиректов (максимум 5)",
            ));
        }
        if !allow_private {
            if let Err(msg) = validate_public_url(attempt.url().as_str()) {
                return attempt.error(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    msg,
                ));
            }
        }
        attempt.follow()
    });

    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(timeout_secs.min(5).max(1)))
        .timeout(Duration::from_secs(timeout_secs.max(1)))
        .redirect(policy);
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
    let mut pinned_dns: Option<(String, Vec<std::net::SocketAddr>)> = None;
    let parsed = if allow_private {
        let u = reqwest::Url::parse(url.trim())
            .map_err(|e| format!("Некорректный URL: {e}"))?;
        if !matches!(u.scheme(), "http" | "https") {
            return Err(format!("Запрещённая схема URL: {}", u.scheme()));
        }
        u
    } else {
        let u = validate_public_url(url)?;
        if proxy_url.is_none() {
            let host = u
                .host_str()
                .ok_or_else(|| "В URL отсутствует хост".to_string())?
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_string();
            let port = u.port_or_known_default().unwrap_or(80);
            if host.parse::<IpAddr>().is_err() {
                let dns_res = tokio::time::timeout(
                    Duration::from_secs(timeout_secs.min(5).max(1)),
                    tokio::net::lookup_host((host.as_str(), port)),
                )
                .await
                .map_err(|_| "Таймаут DNS-резолва".to_string())?;
                let addrs = dns_res.map_err(|e| format!("Ошибка DNS-резолва: {e}"))?;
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
                pinned_dns = Some((host, resolved_addrs));
            }
        }
        u
    };

    let client = if let Some(px) = proxy_url {
        let proxy = reqwest::Proxy::all(px).map_err(|e| format!("Некорректный URL прокси: {e}"))?;
        let policy = reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    "Превышен лимит редиректов (максимум 5)",
                ));
            }
            if !allow_private {
                if let Err(msg) = validate_public_url(attempt.url().as_str()) {
                    return attempt.error(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        msg,
                    ));
                }
            }
            attempt.follow()
        });
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(timeout_secs.min(8).max(1)))
            .timeout(Duration::from_secs(timeout_secs.max(1)))
            .redirect(policy)
            .proxy(proxy)
            .build()
            .map_err(|e| format!("Ошибка инициализации HTTP-клиента с прокси: {e}"))?
    } else {
        let pinned_ref = pinned_dns
            .as_ref()
            .map(|(h, a)| (h.as_str(), a.as_slice()));
        build_safe_client_with_resolve(timeout_secs, allow_private, pinned_ref)?
    };
    let mut req = client.get(parsed);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("Ошибка HTTP-запроса: {}", e.without_url()))?;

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

    Ok(resp)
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

/// Потоково скачать ответ в файл на диске без удержания тела в ОЗУ, с подсчётом SHA-256 и коллбэком прогресса.
#[allow(clippy::too_many_arguments)]
pub async fn fetch_to_file_bounded_with_proxy<F>(
    url: &str,
    dest_path: &Path,
    max_bytes: usize,
    timeout_secs: u64,
    allow_private: bool,
    headers: &[(&str, &str)],
    proxy_url: Option<&str>,
    mut on_progress: F,
) -> Result<(u64, Option<u64>, String), String>
where
    F: FnMut(u64, Option<u64>),
{
    let resp = send_safe_get_with_proxy(
        url,
        max_bytes,
        timeout_secs,
        allow_private,
        headers,
        proxy_url,
    )
    .await?;

    let total_bytes = resp.content_length();
    let file = tokio::fs::File::create(dest_path)
        .await
        .map_err(|e| format!("Не удалось создать файл {}: {e}", dest_path.display()))?;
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
        let chunk = chunk_res.map_err(|e| format!("Ошибка чтения HTTP-потока: {}", e.without_url()))?;
        if downloaded.saturating_add(chunk.len() as u64) > max_bytes as u64 {
            let _ = tokio::fs::remove_file(dest_path).await;
            return Err(format!("Размер ответа превышает лимит {max_bytes} байт"));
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

    match (host.as_str(), path) {
        ("connectivitycheck.gstatic.com" | "www.gstatic.com", "/generate_204") => true,
        ("cp.cloudflare.com", "/generate_204" | "/") => true,
        ("1.1.1.1", "/cdn-cgi/trace" | "/generate_204") => true,
        (
            "www.google.com" | "clients3.google.com" | "connectivitycheck.android.com",
            "/generate_204",
        ) => true,
        ("detectportal.firefox.com", "/success.txt" | "/canonical.html" | "/") => true,
        ("yandex.ru" | "www.yandex.ru", "/generate_204") => true,
        _ => false,
    }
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
}
