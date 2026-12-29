use std::path::PathBuf;
use crate::config::AdGuardConfig;
use super::{agh_request, DEFAULT_ADGUARD_PORT, FALLBACK_UPSTREAMS};

/// Структурный парсер host и опционального порта из строки upstream/bootstrap DNS AdGuard Home.
/// Поддерживает форматы `ip`, `ip:port`, `[ipv6]:port`, `scheme://host:port/path`, `[/domain/]ip:port`.
fn parse_upstream_host_port(raw: &str) -> Option<(String, Option<u16>)> {
    let mut s = raw.trim().trim_matches('"').trim_matches('\'').trim();
    if s.is_empty() || s.starts_with('#') {
        return None;
    }
    // Domain-scoped AGH upstream syntax: [/example.com/]127.0.0.1:53
    if let Some(rest) = s.strip_prefix('[') {
        if let Some(end_idx) = rest.find(']') {
            let after = rest[end_idx + 1..].trim();
            // Если после `]` идёт реальный адрес (а не `:port` для IPv6), снимаем префикс
            if !after.is_empty() && !after.starts_with(':') && !after.starts_with('/') {
                s = after;
            }
        }
    }
    let low = s.to_ascii_lowercase();
    let stripped = low
        .strip_prefix("https://")
        .or_else(|| low.strip_prefix("http://"))
        .or_else(|| low.strip_prefix("tls://"))
        .or_else(|| low.strip_prefix("quic://"))
        .or_else(|| low.strip_prefix("h3://"))
        .or_else(|| low.strip_prefix("udp://"))
        .or_else(|| low.strip_prefix("tcp://"))
        .or_else(|| low.strip_prefix("sdns://"))
        .unwrap_or(&low);
    let authority = stripped.split('/').next().unwrap_or(stripped).trim();
    if authority.is_empty() {
        return None;
    }
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        let port = tail
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok());
        Some((host.to_string(), port))
    } else if let Some((host, port_str)) = authority.rsplit_once(':') {
        if let Ok(port) = port_str.parse::<u16>() {
            Some((host.to_string(), Some(port)))
        } else {
            // Bare IPv6 without brackets
            Some((authority.to_string(), None))
        }
    } else {
        Some((authority.to_string(), None))
    }
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

/// Проверка риска циклической пересылки DNS (Loop Risk)
pub fn detect_agh_loop_risk(
    upstreams: &[String],
    router_ip: Option<&str>,
    local_dns_port: u16,
) -> (bool, Option<String>) {
    let r_ip = router_ip.map(str::trim).filter(|s| !s.is_empty());

    for upstream in upstreams {
        let u = upstream.trim();
        let Some((host, port)) = parse_upstream_host_port(u) else {
            continue;
        };

        // Проверка loopback (строго по хосту и точному порту, без подстрочного матча 53 в 5335)
        if is_loopback_host(&host)
            && matches!(port, None | Some(53) | Some(7874))
                || (is_loopback_host(&host) && port == Some(local_dns_port))
        {
            return (
                true,
                Some(format!(
                    "Upstream DNS '{u}' указывает на локальный порт роутера, что вызывает критический DNS-цикл!"
                )),
            );
        }

        // Проверка IP роутера на стандартных портах (строгое совпадение host, чтобы 192.168.1.10 != 192.168.1.1)
        if let Some(rip) = r_ip {
            if host.eq_ignore_ascii_case(rip)
                && (port.is_none() || port == Some(53) || port == Some(local_dns_port))
            {
                return (
                    true,
                    Some(format!(
                        "Upstream DNS '{u}' указывает на IP роутера ({rip}), что вызывает зацикливание запросов!"
                    )),
                );
            }
        }
    }

    (false, None)
}

/// Определяет, относится ли upstream DNS к заблокированным за белыми списками публичным резолверам (Косяк #6).
pub fn is_whitelist_blocked_upstream(upstream: &str) -> bool {
    let low = upstream.trim().to_ascii_lowercase();
    if low.is_empty() || low.starts_with('#') {
        return false;
    }
    const BLOCKED_HOSTS: &[&str] = &[
        "1.1.1.1",
        "1.0.0.1",
        "8.8.8.8",
        "8.8.4.4",
        "9.9.9.9",
        "149.112.112.112",
        "dns.google",
        "cloudflare-dns.com",
        "dns.quad9.net",
        "94.140.14.14",
        "94.140.15.15",
        "dns.adguard.com",
        "dns.adguard-dns.com",
    ];
    let stripped = low
        .strip_prefix("https://")
        .or_else(|| low.strip_prefix("http://"))
        .or_else(|| low.strip_prefix("tls://"))
        .or_else(|| low.strip_prefix("quic://"))
        .or_else(|| low.strip_prefix("h3://"))
        .or_else(|| low.strip_prefix("sdns://"))
        .unwrap_or(&low);
    let host_port = stripped.split('/').next().unwrap_or(stripped);
    let host = if let Some(h) = host_port.strip_prefix('[') {
        h.split(']').next().unwrap_or(h)
    } else {
        host_port.split(':').next().unwrap_or(host_port)
    };
    BLOCKED_HOSTS.contains(&host)
}

/// Очистка списка upstream_dns AdGuard Home от локальных петель (и недоступных за БС апстримов при `whitelist_mode`).
pub fn clean_adguard_upstreams(upstreams: &[String], router_ip: Option<&str>) -> (Vec<String>, bool) {
    clean_adguard_upstreams_with_mode(upstreams, router_ip, false)
}

pub fn clean_adguard_upstreams_with_mode(
    upstreams: &[String],
    router_ip: Option<&str>,
    whitelist_mode: bool,
) -> (Vec<String>, bool) {
    clean_adguard_upstreams_with_mode_and_mihomo_path(
        upstreams,
        router_ip,
        whitelist_mode,
        &crate::config::MihomoConfig::default().config_path,
    )
}

pub fn clean_adguard_upstreams_with_mode_and_mihomo_path(
    upstreams: &[String],
    router_ip: Option<&str>,
    whitelist_mode: bool,
    mihomo_config_path: &str,
) -> (Vec<String>, bool) {
    let r_ip = router_ip.map(str::trim).filter(|s| !s.is_empty());
    let mut modified = false;

    let mihomo_port = crate::routing::mihomo_dns_port_from_path(mihomo_config_path);
    let mut cleaned: Vec<String> = upstreams
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| {
            if s.is_empty() {
                return false;
            }
            if let Some((host, port)) = parse_upstream_host_port(s) {
                if is_loopback_host(&host)
                    && (port.is_none()
                        || port == Some(53)
                        || port == Some(mihomo_port)
                        || port == Some(7874))
                {
                    modified = true;
                    return false;
                }
                if let Some(rip) = r_ip {
                    if host.eq_ignore_ascii_case(rip)
                        && (port.is_none() || port == Some(53) || port == Some(mihomo_port))
                    {
                        modified = true;
                        return false;
                    }
                }
            }
            if whitelist_mode && is_whitelist_blocked_upstream(s) {
                modified = true;
                return false;
            }
            true
        })
        .collect();

    // Баг 114: публичные резолверы добавляются ТОЛЬКО если после удаления петель не осталось ни одного
    // upstream. Раньше они дописывались к рабочему списку пользователя на каждом тике watchdog.
    if cleaned.is_empty() {
        cleaned.extend(FALLBACK_UPSTREAMS.iter().map(|s| s.to_string()));
        modified = true;
    }

    (cleaned, modified)
}

/// Очистка bootstrap_dns AdGuard Home от локальных петель
pub fn clean_adguard_bootstrap_dns(bootstrap: &[String], router_ip: Option<&str>) -> (Vec<String>, bool) {
    clean_adguard_bootstrap_dns_with_mode(bootstrap, router_ip, false)
}

pub fn clean_adguard_bootstrap_dns_with_mode(
    bootstrap: &[String],
    router_ip: Option<&str>,
    whitelist_mode: bool,
) -> (Vec<String>, bool) {
    let r_ip = router_ip.map(str::trim).filter(|s| !s.is_empty());
    let mut modified = false;

    let mut cleaned: Vec<String> = bootstrap
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| {
            if s.is_empty() {
                return false;
            }
            if let Some((host, _port)) = parse_upstream_host_port(s) {
                if is_loopback_host(&host) {
                    modified = true;
                    return false;
                }
                if let Some(rip) = r_ip {
                    if host.eq_ignore_ascii_case(rip) {
                        modified = true;
                        return false;
                    }
                }
            }
            if whitelist_mode && is_whitelist_blocked_upstream(s) {
                modified = true;
                return false;
            }
            true
        })
        .collect();

    if cleaned.is_empty() {
        cleaned.extend(FALLBACK_UPSTREAMS.iter().map(|s| s.to_string()));
        modified = true;
    }

    (cleaned, modified)
}

/// Лечение всех найденных файлов AdGuardHome.yaml на диске
pub async fn heal_all_adguard_yaml_configs(dns_port: u16) {
    heal_all_adguard_yaml_configs_with_mode(dns_port, false).await;
}

pub async fn heal_all_adguard_yaml_configs_with_mode(dns_port: u16, whitelist_mode: bool) {
    heal_all_adguard_yaml_configs_with_mode_and_mihomo_path(
        dns_port,
        whitelist_mode,
        &crate::config::MihomoConfig::default().config_path,
    )
    .await;
}

pub async fn heal_all_adguard_yaml_configs_with_mode_and_mihomo_path(
    dns_port: u16,
    whitelist_mode: bool,
    mihomo_config_path: &str,
) {
    let standard = [
        "/opt/etc/AdGuardHome/AdGuardHome.yaml",
        "/opt/etc/AdGuardHome.yaml",
        "/opt/AdGuardHome/AdGuardHome.yaml",
        "/opt/root/AdGuardHome/AdGuardHome.yaml",
    ];
    let mixed_port = crate::routing::mihomo_mixed_port_from_path(mihomo_config_path);
    for path_str in &standard {
        let p = std::path::Path::new(path_str);
        if p.is_file() {
            if let Ok(content) = tokio::fs::read_to_string(p).await {
                let (healed, changed) = sanitize_and_heal_adguard_yaml_with_mode_and_mihomo_path(
                    &content,
                    dns_port,
                    mixed_port,
                    whitelist_mode,
                    mihomo_config_path,
                );
                if changed {
                    // Баг 115a: атомарная замена — без обрезанного конфига при обрыве
                    let _ = crate::api::atomic_write_file(p, &healed).await;
                    crate::log_i!("[ADGUARD] ✓ Конфигурационный файл {} очищен и обновлен на диске", path_str);
                }
            }
        }
    }
}

/// Автономное живое устранение DNS-петель и залипаний в AdGuard Home через REST API и дисковые конфиги
pub async fn heal_adguard_live_config(
    http: &reqwest::Client,
    cfg: &AdGuardConfig,
    router_ip: Option<&str>,
) -> Result<bool, String> {
    heal_adguard_live_config_for_mode(http, cfg, router_ip, false).await
}

pub async fn heal_adguard_live_config_for_mode(
    http: &reqwest::Client,
    cfg: &AdGuardConfig,
    router_ip: Option<&str>,
    whitelist_mode: bool,
) -> Result<bool, String> {
    let dns_info = match agh_request(http, cfg, reqwest::Method::GET, "/control/dns_info", None, 3).await {
        Ok(v) => v,
        Err(e) => return Err(e),
    };

    let mut current_upstreams: Vec<String> = Vec::new();
    if let Some(arr) = dns_info.get("upstream_dns").and_then(|a| a.as_array()) {
        for item in arr {
            if let Some(s) = item.as_str() {
                current_upstreams.push(s.to_string());
            }
        }
    }

    let mut current_bootstrap: Vec<String> = Vec::new();
    if let Some(arr) = dns_info.get("bootstrap_dns").and_then(|a| a.as_array()) {
        for item in arr {
            if let Some(s) = item.as_str() {
                current_bootstrap.push(s.to_string());
            }
        }
    }

    let (cleaned_upstreams, upstreams_modified) =
        clean_adguard_upstreams_with_mode(&current_upstreams, router_ip, whitelist_mode);
    let (cleaned_bootstrap, bootstrap_modified) =
        clean_adguard_bootstrap_dns_with_mode(&current_bootstrap, router_ip, whitelist_mode);
    let cur_mode = dns_info
        .get("upstream_mode")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let mode_needs_parallel = cur_mode.is_empty() || cur_mode.eq_ignore_ascii_case("load_balance");

    if upstreams_modified || bootstrap_modified || mode_needs_parallel {
        let mut new_config = dns_info.clone();
        if let Some(obj) = new_config.as_object_mut() {
            if upstreams_modified {
                obj.insert(
                    "upstream_dns".to_string(),
                    serde_json::to_value(&cleaned_upstreams).unwrap_or_default(),
                );
            }
            if bootstrap_modified {
                obj.insert(
                    "bootstrap_dns".to_string(),
                    serde_json::to_value(&cleaned_bootstrap).unwrap_or_default(),
                );
            }
            if mode_needs_parallel {
                obj.insert(
                    "upstream_mode".to_string(),
                    serde_json::Value::String("parallel".to_string()),
                );
            }
        }
        let _ = agh_request(
            http,
            cfg,
            reqwest::Method::POST,
            "/control/dns_config",
            Some(new_config),
            5,
        )
        .await?;
        crate::log_i!(
            "[ADGUARD] ✓ Автономное лечение DNS (режим БС={}): параметры upstream и parallel обновлены через Live API",
            whitelist_mode
        );
    }

    heal_all_adguard_yaml_configs_with_mode(cfg.dns_port, whitelist_mode).await;

    Ok(upstreams_modified || bootstrap_modified || mode_needs_parallel)
}

/// Чтение DNS-порта AdGuard Home из YAML с безопасным стандартным значением DEFAULT_ADGUARD_PORT (5353).
pub fn get_adguard_port_from_yaml(yaml: &str) -> u16 {
    parse_adguard_dns_port_from_yaml(yaml).unwrap_or(DEFAULT_ADGUARD_PORT)
}

/// Поиск конфигурационного файла AdGuardHome.yaml
pub fn find_adguard_config() -> Option<PathBuf> {
    let standard = [
        "/opt/etc/AdGuardHome/AdGuardHome.yaml",
        "/opt/etc/AdGuardHome.yaml",
        "/opt/AdGuardHome/AdGuardHome.yaml",
        "/opt/root/AdGuardHome/AdGuardHome.yaml",
        "AdGuardHome.yaml",
    ];
    for p in &standard {
        let path = PathBuf::from(p);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

/// Определение активного DNS-порта AdGuard Home из конфигурационного файла (AdGuardHome.yaml)
pub fn detect_adguard_dns_port() -> Option<u16> {
    let conf_path = find_adguard_config()?;
    let content = std::fs::read_to_string(&conf_path).ok()?;
    parse_adguard_dns_port_from_yaml(&content)
}

/// Извлечение порта DNS из содержимого YAML AdGuard Home
pub fn parse_adguard_dns_port_from_yaml(yaml: &str) -> Option<u16> {
    let mut in_dns = false;
    for line in yaml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            continue;
        }
        if trimmed == "dns:" {
            in_dns = true;
            continue;
        }
        if in_dns {
            if !line.starts_with(' ') && !line.starts_with('\t') && line.contains(':') {
                break;
            }
            if trimmed.starts_with("port:") {
                if let Some((_, rhs)) = trimmed.split_once(':') {
                    let val = rhs
                        .split('#')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .trim_matches('"')
                        .trim_matches('\'');
                    if let Ok(port) = val.parse::<u16>() {
                        if port > 0 {
                            return Some(port);
                        }
                    }
                }
            }
        }
    }
    None
}

/// Генерация готовой стандартной конфигурации AdGuardHome.yaml
/// Задает schema_version: 29 для полного пропуска мастера первичной настройки (setup wizard)
pub fn generate_default_adguard_yaml(dns_port: u16, http_port: u16) -> String {
    format!(
r#"bind_host: 0.0.0.0
bind_port: {http_port}
auth_attempts: 5
block_auth_min: 15
http_proxy: "http://127.0.0.1:7890"
language: ru
rlimit_nofile: 0
dns:
  bind_hosts:
    - 0.0.0.0
  port: {dns_port}
  statistics_interval: 1
  querylog_enabled: true
  querylog_file_enabled: false
  querylog_interval: 24h
  querylog_size_memory: 1000
  anonymize_client_ip: false
  protection_enabled: true
  blocking_mode: default
  blocking_ipv4: ""
  blocking_ipv6: ""
  blocked_response_ttl: 10
  parental_block_host: ""
  safebrowsing_block_host: ""
  ratelimit: 0
  ratelimit_whitelist: []
  refuse_any: true
  upstream_dns:
    - 77.88.8.8
    - 77.88.8.1
  upstream_dns_file: ""
  bootstrap_dns:
    - 77.88.8.8
    - 77.88.8.1
  fallback_dns:
    - 77.88.8.8
  all_servers: false
  upstream_mode: parallel
  fastest_addr: true
  fastest_timeout: 1s
  use_http3_upstreams: false
  use_dns64: false
  dns64_prefixes: []
  edns_client_subnet:
    custom_ip: ""
    enabled: false
    use_custom: false
  max_goroutines: 300
  handle_ddr: true
  ipset: []
  ipset_file: ""
  filtering_enabled: true
  filters_update_interval: 24
  parental_enabled: false
  safesearch_enabled: false
  safebrowsing_enabled: false
  safebrowsing_cache_size: 1048576
  safesearch_cache_size: 1048576
  parental_cache_size: 1048576
  cache_size: 4194304
  cache_time: 30
  rewrites:
    - domain: probe.test
      answer: 127.0.0.1
  blocked_services: []
  upstream_timeout: 10s
  private_networks: []
  use_private_ptr_resolvers: true
  local_ptr_upstreams: []
tls:
  enabled: false
filters:
  - enabled: true
    url: https://adguardteam.github.io/HostlistsRegistry/assets/filter_1.txt
    name: AdGuard Base Filter
    id: 1
  - enabled: true
    url: https://filters.adtidy.org/extension/chromium/filters/2.txt
    name: AdGuard Russian Filter
    id: 1792272695
  - enabled: true
    url: https://adguardteam.github.io/HostlistsRegistry/assets/filter_48.txt
    name: HaGeZi Multi Pro
    id: 1792272696
whitelist_filters: []
user_rules:
  - "||chrome.cloudflare-dns.com^"
  - "||mozilla.cloudflare-dns.com^"
  - "||cloudflare-dns.com^"
  - "||dns.google^"
  - "||yabs.yandex.ru^"
  - "||ads.vk.com^"
dhcp:
  enabled: false
clients:
  runtime_sources:
    whois: true
    arp: true
    rdns: true
    dhcp: true
    hosts: true
  persistent: []
log_compress: false
log_localtime: false
log_max_backups: 0
log_max_size: 2
log_max_age: 3
log_file: /opt/var/log/adguardhome.log
verbose: false
os:
  group: ""
  user: ""
  rlimit_nofile: 0
schema_version: 29
"#
    )
}

/// Автоматическое исправление/миграция конфигурации AdGuard Home:
/// 1. Переключение с конфликтующего порта 5353 (занят avahi-daemon на KeeneticOS) на 5354.
/// 2. Исключение дублирования 127.0.0.1 в bind_hosts (оставляем только 0.0.0.0 для dual-stack).
/// 3. Настройка http_proxy ("http://127.0.0.1:7890") для мгновенного обновления фильтров через локальный прокси.
/// 4. Удаление 127.0.0.1:1053 из upstream_dns для устранения бесконечного зацикливания с Mihomo и добавление быстрых апстримов (77.88.8.8, 77.88.8.1) при пустом списке.
/// 5. Добавление rewrite для probe.test -> 127.0.0.1 для мгновенного ответа на healthcheck.
/// 6. Защита от DoH-обхода в браузерах (chrome.cloudflare-dns.com, mozilla.cloudflare-dns.com) и блокировка рекламы в user_rules.
/// 7. Внедрение AdGuard Russian Filter и HaGeZi Multi Pro в список подписок filters.
pub fn sanitize_and_heal_adguard_yaml(content: &str, target_port: u16) -> (String, bool) {
    sanitize_and_heal_adguard_yaml_for_mihomo_path(
        content,
        target_port,
        &crate::config::MihomoConfig::default().config_path,
    )
}

pub fn sanitize_and_heal_adguard_yaml_for_mihomo_path(
    content: &str,
    target_port: u16,
    mihomo_config_path: &str,
) -> (String, bool) {
    let mixed_port = crate::routing::mihomo_mixed_port_from_path(mihomo_config_path);
    sanitize_and_heal_adguard_yaml_with_mode_and_mihomo_path(
        content,
        target_port,
        mixed_port,
        false,
        mihomo_config_path,
    )
}

pub fn sanitize_and_heal_adguard_yaml_with_proxy_port(
    content: &str,
    target_port: u16,
    mixed_port: u16,
) -> (String, bool) {
    sanitize_and_heal_adguard_yaml_with_mode(content, target_port, mixed_port, false)
}

pub fn sanitize_and_heal_adguard_yaml_with_mode(
    content: &str,
    target_port: u16,
    mixed_port: u16,
    whitelist_mode: bool,
) -> (String, bool) {
    sanitize_and_heal_adguard_yaml_with_mode_and_mihomo_path(
        content,
        target_port,
        mixed_port,
        whitelist_mode,
        &crate::config::MihomoConfig::default().config_path,
    )
}

pub fn sanitize_and_heal_adguard_yaml_with_mode_and_mihomo_path(
    content: &str,
    target_port: u16,
    mixed_port: u16,
    whitelist_mode: bool,
    mihomo_config_path: &str,
) -> (String, bool) {
    let mut changed = false;
    let mut lines: Vec<String> = content.lines().map(|s| s.to_string()).collect();

    // 1. Проверяем и правим порт если он 5353 или 53 (когда 53 занят) — СТРОГО внутри секции `dns:` (BUG-051)
    let mut in_dns_port_sec = false;
    for line in &mut lines {
        let trimmed = line.trim();
        if trimmed == "dns:" {
            in_dns_port_sec = true;
            continue;
        }
        if in_dns_port_sec
            && !line.starts_with(' ')
            && !line.starts_with('\t')
            && !trimmed.is_empty()
            && !trimmed.starts_with('#')
        {
            in_dns_port_sec = false;
        }
        if in_dns_port_sec
            && (trimmed == "port: 5353" || (target_port != 53 && trimmed == "port: 53"))
        {
            *line = format!("  port: {}", target_port);
            changed = true;
        }
    }

    // 2. Убираем дублирование "- 127.0.0.1" из секции bind_hosts, если есть "- 0.0.0.0"
    let mut in_dns = false;
    let mut in_bind_hosts = false;
    let mut has_zero_bind = false;
    let mut has_loopback_bind = false;

    for line in &lines {
        let trimmed = line.trim();
        if trimmed == "dns:" {
            in_dns = true;
            continue;
        }
        if in_dns && (trimmed == "bind_hosts:" || trimmed == "bind_hosts: []") {
            in_bind_hosts = true;
            continue;
        }
        if in_bind_hosts {
            if !line.starts_with("    -") && !line.starts_with("\t\t-") {
                if !trimmed.starts_with('-') {
                    in_bind_hosts = false;
                }
            } else {
                if trimmed == "- 0.0.0.0" {
                    has_zero_bind = true;
                } else if trimmed == "- 127.0.0.1" {
                    has_loopback_bind = true;
                }
            }
        }
        if in_dns && !line.starts_with(' ') && !line.starts_with('\t') && line.contains(':') {
            in_dns = false;
        }
    }

    if has_zero_bind && has_loopback_bind {
        let mut in_dns_sec = false;
        let mut in_bind_hosts_sec = false;
        let mut filtered = Vec::with_capacity(lines.len());
        for l in lines {
            let t = l.trim();
            if t == "dns:" {
                in_dns_sec = true;
                in_bind_hosts_sec = false;
            } else if in_dns_sec && !l.starts_with(' ') && !t.is_empty() && !t.starts_with('#') {
                in_dns_sec = false;
                in_bind_hosts_sec = false;
            } else if in_dns_sec && t == "bind_hosts:" {
                in_bind_hosts_sec = true;
            } else if in_bind_hosts_sec && !t.is_empty() && !t.starts_with('-') && !t.starts_with('#') {
                in_bind_hosts_sec = false;
            }
            if in_bind_hosts_sec && t == "- 127.0.0.1" {
                changed = true;
                continue;
            }
            filtered.push(l);
        }
        lines = filtered;
    }

    // 3. Настройка http_proxy для скачивания фильтров через Mihomo (обход блокировок GitHub/CDN)
    let proxy_port = if mixed_port > 0 { mixed_port } else { 7890 };
    let proxy_line = format!("http_proxy: \"http://127.0.0.1:{proxy_port}\"");
    let mut has_http_proxy = false;
    for line in &mut lines {
        let trimmed = line.trim();
        if trimmed.starts_with("http_proxy:") {
            has_http_proxy = true;
            if trimmed == "http_proxy: \"\"" || trimmed == "http_proxy:" || trimmed == "http_proxy: ''" {
                *line = proxy_line.clone();
                changed = true;
            }
        }
    }
    if !has_http_proxy {
        // Не ломаем YAML document start marker `---` в начале файла (BUG-051)
        let insert_idx = if lines.first().map(|l| l.trim() == "---").unwrap_or(false) {
            1
        } else {
            0
        };
        lines.insert(insert_idx, proxy_line);
        changed = true;
    }

    // 4. Устранение циклического DNS-лупа (Mihomo nameserver <-> AdGuard upstream)
    // и вычищение недоступных за БС апстримов (1.1.1.1 / 8.8.8.8 / dns.google) при whitelist_mode.
    let mihomo_port = crate::routing::mihomo_dns_port_from_path(mihomo_config_path);
    let mut in_dns_block = false;
    let mut current_subkey = "";
    lines.retain(|l| {
        let t = l.trim();
        if t == "dns:" {
            in_dns_block = true;
            current_subkey = "";
            return true;
        }
        if in_dns_block && !l.starts_with(' ') && !l.starts_with('\t') && !t.is_empty() && !t.starts_with('#') {
            in_dns_block = false;
            current_subkey = "";
        }
        if in_dns_block {
            if t == "upstream_dns:" || t == "upstream_dns: []" {
                current_subkey = "upstream_dns";
            } else if t == "bootstrap_dns:" || t == "bootstrap_dns: []" {
                current_subkey = "bootstrap_dns";
            } else if t == "fallback_dns:" || t == "fallback_dns: []" {
                current_subkey = "fallback_dns";
            } else if !t.starts_with('-') && !t.is_empty() && !t.starts_with('#') && t.contains(':') {
                current_subkey = "";
            }
        }
        if in_dns_block && matches!(current_subkey, "upstream_dns" | "bootstrap_dns" | "fallback_dns") {
            if let Some(raw_entry) = t.strip_prefix("- ") {
                let unquoted = raw_entry.trim().trim_matches('"').trim_matches('\'');
                if let Some((host, port)) = parse_upstream_host_port(unquoted) {
                    if is_loopback_host(&host)
                        && (port.is_none()
                            || port == Some(53)
                            || port == Some(mihomo_port)
                            || port == Some(7874))
                    {
                        changed = true;
                        return false;
                    }
                }
                if whitelist_mode && is_whitelist_blocked_upstream(unquoted) {
                    changed = true;
                    return false;
                }
            }
        }
        true
    });

    // Баг 114 + BUG-051: запасные резолверы вставляются, если блок upstream_dns / bootstrap_dns пуст (включая inline `[]`).
    for section_key in ["upstream_dns", "bootstrap_dns"] {
        let section_colon = format!("{section_key}:");
        let section_empty = format!("{section_key}: []");
        if let Some(pos) = lines.iter().position(|l| {
            let t = l.trim();
            t == section_colon || t == section_empty
        }) {
            let was_inline_empty = lines[pos].trim() == section_empty;
            if was_inline_empty {
                let indent: String = lines[pos].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
                lines[pos] = format!("{indent}{section_colon}");
            }
            let has_entries = !was_inline_empty
                && lines[pos + 1..]
                    .iter()
                    .take_while(|l| l.trim().is_empty() || l.trim().starts_with("- ") || l.trim().starts_with('#'))
                    .any(|l| l.trim().starts_with("- "));
            if !has_entries {
                for (i, up) in FALLBACK_UPSTREAMS.iter().enumerate() {
                    lines.insert(pos + 1 + i, format!("    - {up}"));
                }
                changed = true;
            }
        }
    }

    // 4.1 Миграция режима апстримов (Косяк #6): Load Balancing ("" / load_balance) вешает DNS на 8-16с при БС.
    // Гарантируем upstream_mode: parallel в секции dns:.
    let mut has_dns_section = false;
    let mut has_upstream_mode = false;
    let mut dns_header_idx: Option<usize> = None;
    let mut in_dns_for_mode = false;
    for (idx, line) in lines.iter_mut().enumerate() {
        let trimmed = line.trim();
        if trimmed == "dns:" {
            has_dns_section = true;
            in_dns_for_mode = true;
            dns_header_idx = Some(idx);
            continue;
        }
        if in_dns_for_mode && !line.starts_with(' ') && !line.starts_with('\t') && !trimmed.is_empty() && !trimmed.starts_with('#') {
            in_dns_for_mode = false;
        }
        if in_dns_for_mode && trimmed.starts_with("upstream_mode:") {
            has_upstream_mode = true;
            let val = trimmed.strip_prefix("upstream_mode:").unwrap_or("").trim().trim_matches('"').trim_matches('\'');
            if val.is_empty() || val.eq_ignore_ascii_case("load_balance") {
                *line = "  upstream_mode: parallel".to_string();
                changed = true;
            }
        }
    }
    if has_dns_section && !has_upstream_mode {
        if let Some(idx) = dns_header_idx {
            lines.insert(idx + 1, "  upstream_mode: parallel".to_string());
            changed = true;
        }
    }

    // 5. Добавляем probe.test в rewrites если его нет
    let content_with_upstreams = lines.join("\n");
    if !content_with_upstreams.contains("probe.test") {
        let mut new_lines = Vec::with_capacity(lines.len() + 4);
        let mut added_rewrite = false;
        for line in lines {
            let trimmed = line.trim();
            if (trimmed == "rewrites: []" || trimmed == "rewrites:") && !added_rewrite {
                new_lines.push("  rewrites:".to_string());
                new_lines.push("    - domain: probe.test".to_string());
                new_lines.push("      answer: 127.0.0.1".to_string());
                added_rewrite = true;
                changed = true;
            } else {
                new_lines.push(line);
            }
        }
        lines = new_lines;
    }

    // 6. Защита от DoH-обхода браузеров (Chrome, Firefox, Edge) и явная блокировка рекламы в user_rules
    let content_rules = lines.join("\n");
    if !content_rules.contains("chrome.cloudflare-dns.com") {
        let mut new_lines = Vec::with_capacity(lines.len() + 8);
        let mut added_rules = false;
        for line in lines {
            let trimmed = line.trim();
            if (trimmed == "user_rules: []" || trimmed == "user_rules:") && !added_rules {
                new_lines.push("user_rules:".to_string());
                new_lines.push("  - \"||chrome.cloudflare-dns.com^\"".to_string());
                new_lines.push("  - \"||mozilla.cloudflare-dns.com^\"".to_string());
                new_lines.push("  - \"||cloudflare-dns.com^\"".to_string());
                new_lines.push("  - \"||dns.google^\"".to_string());
                new_lines.push("  - \"||yabs.yandex.ru^\"".to_string());
                new_lines.push("  - \"||ads.vk.com^\"".to_string());
                added_rules = true;
                changed = true;
            } else {
                new_lines.push(line);
            }
        }
        lines = new_lines;
    }

    // 7. Автоматическое добавление русской подписки и HaGeZi Multi Pro в filters
    let content_filters = lines.join("\n");
    let needs_russian = !content_filters.contains("filters/2.txt") && !content_filters.contains("AdGuard Russian Filter");
    let needs_hagezi = !content_filters.contains("filter_48.txt") && !content_filters.contains("HaGeZi Multi Pro");

    if needs_russian || needs_hagezi {
        let mut new_lines = Vec::with_capacity(lines.len() + 16);
        let mut injected_filters = false;
        for line in lines {
            let trimmed = line.trim();
            if (trimmed == "filters:" || trimmed == "filters: []") && !injected_filters {
                new_lines.push("filters:".to_string());
                if needs_russian {
                    new_lines.push("  - enabled: true".to_string());
                    new_lines.push("    url: https://filters.adtidy.org/extension/chromium/filters/2.txt".to_string());
                    new_lines.push("    name: AdGuard Russian Filter".to_string());
                    new_lines.push("    id: 1792272695".to_string());
                    changed = true;
                }
                if needs_hagezi {
                    new_lines.push("  - enabled: true".to_string());
                    new_lines.push("    url: https://adguardteam.github.io/HostlistsRegistry/assets/filter_48.txt".to_string());
                    new_lines.push("    name: HaGeZi Multi Pro".to_string());
                    new_lines.push("    id: 1792272696".to_string());
                    changed = true;
                }
                injected_filters = true;
            } else {
                new_lines.push(line);
            }
        }
        if !injected_filters {
            new_lines.push("filters:".to_string());
            if needs_russian {
                new_lines.push("  - enabled: true".to_string());
                new_lines.push("    url: https://filters.adtidy.org/extension/chromium/filters/2.txt".to_string());
                new_lines.push("    name: AdGuard Russian Filter".to_string());
                new_lines.push("    id: 1792272695".to_string());
                changed = true;
            }
            if needs_hagezi {
                new_lines.push("  - enabled: true".to_string());
                new_lines.push("    url: https://adguardteam.github.io/HostlistsRegistry/assets/filter_48.txt".to_string());
                new_lines.push("    name: HaGeZi Multi Pro".to_string());
                new_lines.push("    id: 1792272696".to_string());
                changed = true;
            }
        }
        lines = new_lines;
    }

    let mut result = lines.join("\n");
    if content.ends_with('\n') && !result.ends_with('\n') {
        result.push('\n');
    }
    let actually_changed = changed && result != content;
    (result, actually_changed)
}

/// Гарантированное создание стандартного файла конфигурации, если он еще не существует
pub fn ensure_default_adguard_config(dns_port: u16, http_port: u16) -> PathBuf {
    let conf_path = find_adguard_config().unwrap_or_else(|| PathBuf::from("/opt/etc/AdGuardHome/AdGuardHome.yaml"));
    if let Some(parent) = conf_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if !conf_path.is_file() {
        let content = generate_default_adguard_yaml(dns_port, http_port);
        let _ = crate::transaction::sync_atomic_write_or_remove(&conf_path, Some(&content));
        crate::log_i!("Создана стандартная конфигурация AdGuard Home: {:?}", conf_path);
    } else if let Ok(existing) = std::fs::read_to_string(&conf_path) {
        let (healed, changed) = sanitize_and_heal_adguard_yaml(&existing, dns_port);
        if changed {
            let _ = crate::transaction::sync_atomic_write_or_remove(&conf_path, Some(&healed));
            crate::log_i!("Конфигурация AdGuard Home автоматически оптимизирована и самоисцелена: {:?}", conf_path);
        }
    }
    conf_path
}

#[cfg(test)]
mod flash_safety_tests {
    use super::*;

    #[test]
    fn test_default_adguard_config_disables_disk_querylog_file() {
        let yaml = generate_default_adguard_yaml(5353, 8080);
        assert!(yaml.contains("querylog_enabled: true"));
        assert!(yaml.contains("querylog_file_enabled: false"));
        assert!(yaml.contains("log_max_size: 2"), "log_max_size must be bounded to <= 5 MB for flash safety (BUG-112)");
        assert!(!yaml.contains("log_max_size: 100"));
    }

    #[test]
    fn regression_bug_051_sanitize_yaml_doc_marker_section_port_quoted_loop_and_empty_array() {
        let input = "\
---
http:
  port: 5353
dns:
  port: 5353
  upstream_dns: []
  bootstrap_dns:
    - \"127.0.0.1:1053\"
    - '127.0.0.1:7874'
";
        let (healed, changed) = sanitize_and_heal_adguard_yaml(input, 5354);
        assert!(changed);
        // --- must remain on line 0
        assert_eq!(healed.lines().next(), Some("---"), "http_proxy must not be inserted before ---: {healed}");
        // http.port must NOT be modified, dns.port MUST be modified
        assert!(healed.contains("http:\n  port: 5353"), "non-dns port: 5353 must remain untouched:\n{healed}");
        assert!(healed.contains("dns:\n  upstream_mode: parallel\n  port: 5354") || healed.contains("dns:\n  port: 5354"), "dns.port must be updated to 5354:\n{healed}");
        // Quoted loopback upstreams must be removed
        assert!(!healed.contains("127.0.0.1:1053"), "quoted 127.0.0.1:1053 must be removed:\n{healed}");
        assert!(!healed.contains("127.0.0.1:7874"), "quoted 127.0.0.1:7874 must be removed:\n{healed}");
        // upstream_dns: [] must be expanded with fallback upstreams
        assert!(!healed.contains("upstream_dns: []"), "inline empty upstream_dns: [] must be replaced:\n{healed}");
        assert!(healed.contains("upstream_dns:\n    - 77.88.8.8"), "fallback upstreams must populate empty upstream_dns:\n{healed}");
    }

    #[test]
    fn regression_bug_052_structural_upstream_and_bootstrap_matching() {
        let upstreams = vec![
            "192.168.1.10".to_string(),
            "127.0.0.1:5335".to_string(),
        ];
        let (risk, _) = detect_agh_loop_risk(&upstreams, Some("192.168.1.1"), 1053);
        assert!(!risk, "192.168.1.10 and 127.0.0.1:5335 must NOT trigger false loop risk");

        let (cleaned, modified) = clean_adguard_upstreams(&upstreams, Some("192.168.1.1"));
        assert!(!modified, "valid LAN/local upstreams must not be stripped");
        assert_eq!(cleaned, upstreams);

        let (boot, bmod) = clean_adguard_bootstrap_dns(&["192.168.1.10".to_string()], Some("192.168.1.1"));
        assert!(!bmod, "192.168.1.10 must not match router_ip 192.168.1.1");
        assert_eq!(boot, vec!["192.168.1.10".to_string()]);
    }
}
