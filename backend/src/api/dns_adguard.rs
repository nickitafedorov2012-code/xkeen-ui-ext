use axum::extract::{Query, State};
use axum::response::{Json, Response};
use serde::Deserialize;
use serde_json::json;

use super::{api_err, api_ok, resync_full_tunnel_from_disk, ServiceReq};
use crate::{config, log_i, log_w, routing, transaction::ConfigTx, AppState};
// ==================== УПРАВЛЕНИЕ РЕЖИМАМИ DNS РОУТЕРА =============

#[derive(Deserialize)]
pub struct SetDnsModeRequest {
    pub enhanced_mode: String, // "fake-ip" | "redir-host"
}

/// Извлечение режима enhanced-mode из YAML-конфигурации Mihomo (fake-ip | redir-host | unknown)
pub fn parse_dns_enhanced_mode(yaml: &str) -> &'static str {
    static RE_REDIR: std::sync::LazyLock<regex_lite::Regex> =
        std::sync::LazyLock::new(|| regex_lite::Regex::new(r#"(?m)^\s*enhanced-mode:\s*['"]?redir-host['"]?"#).unwrap());
    static RE_FAKE_IP: std::sync::LazyLock<regex_lite::Regex> =
        std::sync::LazyLock::new(|| regex_lite::Regex::new(r#"(?m)^\s*enhanced-mode:\s*['"]?fake-ip['"]?"#).unwrap());

    if RE_REDIR.is_match(yaml) {
        "redir-host"
    } else if RE_FAKE_IP.is_match(yaml) {
        "fake-ip"
    } else {
        "unknown"
    }
}

/// Строгая замена режима enhanced-mode в YAML с валидацией допустимых значений
pub fn update_dns_enhanced_mode(yaml: &str, target_mode: &str) -> Result<String, String> {
    if target_mode != "fake-ip" && target_mode != "redir-host" {
        return Err("Недопустимый режим DNS: разрешены только 'fake-ip' или 'redir-host'".to_string());
    }

    static RE_ENHANCED_MODE: std::sync::LazyLock<regex_lite::Regex> =
        std::sync::LazyLock::new(|| regex_lite::Regex::new(r"(?m)^(\s*enhanced-mode:\s*)[^\r\n]+").unwrap());

    if RE_ENHANCED_MODE.is_match(yaml) {
        Ok(RE_ENHANCED_MODE.replace(yaml, format!("${{1}}{target_mode}")).into_owned())
    } else {
        Err("Параметр enhanced-mode не найден в конфигурационном файле Mihomo".to_string())
    }
}

/// GET /api/dns/mode
pub async fn get_dns_mode(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    let config_yaml = match tokio::fs::read_to_string(&cfg.mihomo.config_path).await {
        Ok(s) => s,
        Err(e) => {
            log_w!("[API] Не удалось прочитать конфигурацию Mihomo {}: {e}", cfg.mihomo.config_path);
            return api_err(format!("Ошибка чтения конфигурации Mihomo: {e}"));
        }
    };

    let enhanced_mode = parse_dns_enhanced_mode(&config_yaml);

    let xkeen_conf = tokio::fs::read_to_string(crate::override_sync::XKEEN_CONF_FILE).await.unwrap_or_default();
    let proxy_dns = if xkeen_conf.contains("proxy_dns=\"on\"") || xkeen_conf.contains("proxy_dns='on'") {
        "on"
    } else {
        "off"
    };

    api_ok(json!({
        "enhanced_mode": enhanced_mode,
        "proxy_dns": proxy_dns
    }))
}

/// POST /api/dns/mode
pub async fn set_dns_mode(
    State(state): State<AppState>,
    Json(body): Json<SetDnsModeRequest>,
) -> Response {
    let target_mode = body.enhanced_mode.trim();
    if target_mode != "fake-ip" && target_mode != "redir-host" {
        return api_err("Недопустимый режим DNS: разрешены только 'fake-ip' или 'redir-host'");
    }

    let mut tx = match ConfigTx::begin(&state).await {
        Ok(tx) => tx,
        Err(e) => return api_err(e),
    };

    let config_yaml = match tx.read_yaml().await {
        Ok(y) => y,
        Err(e) => return api_err(e),
    };

    let new_yaml = match update_dns_enhanced_mode(&config_yaml, target_mode) {
        Ok(y) => y,
        Err(e) => return api_err(e),
    };

    if let Err(e) = tx.set_yaml(new_yaml) {
        return api_err(e);
    }

    if let Err(e) = tx.commit_and_reload().await {
        return api_err(e);
    }

    log_i!("Режим DNS Mihomo переключен на {}", target_mode);
    api_ok(json!({ "saved": true, "applied": true, "enhanced_mode": target_mode }))
}

/// POST /api/dns/clean-servers — принудительная установка чистых DNS-серверов в KeeneticOS
pub async fn apply_clean_dns(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    match crate::rci::set_clean_dns_servers(&state.http, &cfg).await {
        Ok(_) => api_ok(json!({ "success": true, "message": "Чистые DNS-серверы (77.88.8.8, 77.88.8.1) успешно настроены в KeeneticOS" })),
        Err(e) => api_err(format!("Ошибка настройки DNS через RCI: {e}")),
    }
}

// ==================== ADBLOCK (БЛОКИРОВКА РЕКЛАМЫ) =============

/// GET /api/adblock — текущее состояние AdBlock
pub async fn get_adblock(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await;
    api_ok(json!({ "enabled": cfg.adblock_enabled }))
}

#[derive(Deserialize)]
pub struct AdBlockToggleReq {
    pub enabled: Option<bool>,
}

/// Общее ядро переключения AdBlock для API и Telegram-бота (баг 60):
/// 1) CommitConfig (транзакция + reload Mihomo),
/// 2) SetProtection в AdGuard (ошибка не глотается),
/// 3) SyncIptables (редирект DNS),
/// 4) ResyncTunnels (`resync_full_tunnel_from_disk`).
pub async fn adblock_toggle_core(state: &AppState, target: Option<bool>) -> Result<bool, String> {
    let _adguard_guard = state.adguard_lock().lock().await;
    let mut tx = ConfigTx::begin(state).await?;
    let prev_adblock = tx.config().adblock_enabled;
    let prev_adguard_enabled = tx.config().adguard.enabled;
    let target_enabled = target.unwrap_or(!prev_adblock);
    let steps = crate::adguard::plan_adblock_toggle(tx.config(), target_enabled);

    crate::adguard::apply_adblock_toggle(tx.config_mut(), target_enabled);
    let raw_yaml = tx.read_yaml().await?;
    let (new_yaml, _) = routing::apply_routing(&raw_yaml, tx.config())
        .map_err(|e| format!("Ошибка роутинга: {}", e))?;
    tx.set_yaml(new_yaml)?;
    let agh_cfg = tx.config().adguard.clone();
    let mihomo_path_orig = tx.config().mihomo.config_path.clone();

    let mut protection_applied: Option<bool> = None;
    let mut iptables_applied: Option<(bool, u16)> = None;

    // AUDIT-012: сначала применяем защиту AdGuard и iptables, и только потом коммитим ConfigTx (или откатываем при сбое)
    for step in &steps {
        match step {
            crate::adguard::AdblockStep::CommitConfig => {}
            crate::adguard::AdblockStep::SetProtection(en) => {
                if let Err(e) = crate::adguard::set_protection(&state.http, &agh_cfg, *en).await {
                    let _ = tx.rollback().await;
                    return Err(format!("Ошибка переключения защиты AdGuard: {e}"));
                }
                protection_applied = Some(*en);
            }
            crate::adguard::AdblockStep::SyncIptables { enable, port } => {
                if *enable {
                    let p = *port;
                    let mihomo_path = mihomo_path_orig.clone();
                    let ipt_res = tokio::task::spawn_blocking(move || {
                        let active_port = crate::adguard::detect_adguard_dns_port().unwrap_or(p);
                        crate::adguard::apply_adguard_iptables_for(active_port, &mihomo_path)
                    })
                    .await
                    .map_err(|e| format!("Ошибка задачи iptables: {e}"))
                    .and_then(|r| r);
                    if let Err(e) = ipt_res {
                        if protection_applied.is_some() {
                            let _ = crate::adguard::set_protection(&state.http, &agh_cfg, prev_adblock || prev_adguard_enabled).await;
                        }
                        let _ = tx.rollback().await;
                        return Err(format!("Ошибка настройки DNS-редиректа iptables: {e}"));
                    }
                    iptables_applied = Some((true, *port));
                } else {
                    let mihomo_path = mihomo_path_orig.clone();
                    let rm_res = tokio::task::spawn_blocking(move || {
                        crate::adguard::remove_adguard_iptables_for_mihomo_config(&mihomo_path)
                    })
                    .await
                    .map_err(|e| format!("Ошибка задачи iptables: {e}"))
                    .and_then(|r| r);
                    if let Err(e) = rm_res {
                        if protection_applied.is_some() {
                            let _ = crate::adguard::set_protection(&state.http, &agh_cfg, prev_adblock || prev_adguard_enabled).await;
                        }
                        let _ = tx.rollback().await;
                        return Err(format!("Ошибка снятия DNS-редиректа iptables: {e}"));
                    }
                    iptables_applied = Some((false, *port));
                }
            }
            crate::adguard::AdblockStep::ResyncTunnels => {}
        }
    }

    if let Err(e) = tx.commit_and_reload().await {
        // Компенсирующий откат защиты и iptables при сбое commit_and_reload (Atomicity #4)
        if let Some((applied_en, port)) = iptables_applied {
            let mihomo_path = mihomo_path_orig.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if applied_en {
                    let _ = crate::adguard::remove_adguard_iptables_for_mihomo_config(&mihomo_path);
                } else {
                    let active_port = crate::adguard::detect_adguard_dns_port().unwrap_or(port);
                    let _ = crate::adguard::apply_adguard_iptables_for(active_port, &mihomo_path);
                }
            })
            .await;
        }
        if protection_applied.is_some() {
            let _ = crate::adguard::set_protection(&state.http, &agh_cfg, prev_adblock || prev_adguard_enabled).await;
        }
        return Err(e);
    }
    let latest_cfg = state.config.read().await.clone();
    resync_full_tunnel_from_disk(&latest_cfg).await;

    Ok(target_enabled)
}

/// POST /api/adblock/toggle — переключение блокировки рекламы с перезагрузкой Mihomo
pub async fn toggle_adblock(
    State(state): State<AppState>,
    body: Option<axum::extract::Json<AdBlockToggleReq>>,
) -> Response {
    let target = body.and_then(|axum::extract::Json(b)| b.enabled);
    // Вся оркестрация (включая resync_full_tunnel_from_disk(&latest_cfg)) выполняется в adblock_toggle_core
    match adblock_toggle_core(&state, target).await {
        Ok(enabled) => {
            let cfg_port = state.cfg_snapshot().await.adguard.dns_port;
            let iptables_active = tokio::task::spawn_blocking(move || {
                let port = crate::adguard::detect_adguard_dns_port().unwrap_or(cfg_port);
                crate::adguard::is_adguard_iptables_active(port)
            })
            .await
            .unwrap_or(false);
            api_ok(json!({
                "enabled": enabled,
                "iptables_active": iptables_active,
                "saved": true,
                "applied": true
            }))
        }
        Err(e) => api_err(e),
    }
}


#[derive(Deserialize)]
pub struct DnsTestReq {
    pub domain: String,
}

/// Проверка, относится ли IP-адрес к внутренним/служебным диапазонам,
/// к которым запрещены исходящие HTTP-пробы из панели (SSRF, BUG-008).
pub fn is_ssrf_blocked_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let oct = v4.octets();
            let is_cgnat = oct[0] == 100 && (oct[1] & 0b1100_0000) == 64;
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || is_cgnat
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_ssrf_blocked_ip(std::net::IpAddr::V4(v4));
            }
            let seg0 = v6.segments()[0];
            let is_ula = (seg0 & 0xfe00) == 0xfc00;
            let is_link_local = (seg0 & 0xffc0) == 0xfe80;
            v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() || is_ula || is_link_local
        }
    }
}

/// Возвращает `true`, если HTTP/HTTPS-проба к `domain` должна быть заблокирована (SSRF):
/// либо сам `domain` является запрещённым IP-литералом, либо DNS вернул loopback/private/link-local IP.
pub fn should_skip_http_probe(domain: &str, resolved_ips: &[String]) -> bool {
    if let Ok(ip) = domain.parse::<std::net::IpAddr>() {
        if is_ssrf_blocked_ip(ip) {
            return true;
        }
    }
    resolved_ips.iter().any(|ip_str| {
        if let Ok(ip) = ip_str.parse::<std::net::IpAddr>() {
            is_ssrf_blocked_ip(ip)
        } else {
            ip_str.starts_with("127.")
                || ip_str == "0.0.0.0"
                || ip_str == "::1"
                || ip_str.starts_with("10.")
                || ip_str.starts_with("192.168.")
                || ip_str.starts_with("169.254.")
                || ip_str.starts_with("172.")
        }
    })
}

/// POST /api/diagnostics/dns-test — Smart DNS диагностика домена (DIAG-03: честные наблюдения)
pub async fn test_dns_domain(
    State(state): State<AppState>,
    axum::extract::Json(body): axum::extract::Json<DnsTestReq>,
) -> Response {
    let domain = body.domain.trim().to_lowercase();
    if domain.is_empty() || domain.len() > 253 {
        return api_err("Некорректная длина доменного имени (1-253 символа)");
    }
    // Проверка допустимых символов домена (RFC 1035 / RFC 1123)
    if !domain.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        || domain.starts_with('.')
        || domain.ends_with('.')
        || domain.contains("..")
        || domain == "localhost"
        || domain.starts_with("127.")
    {
        return api_err("Недопустимый формат домена. Укажите корректное FQDN-имя, например: example.com");
    }

    let host_port = format!("{}:80", domain);
    let local_ips: Vec<String> = match tokio::time::timeout(
        std::time::Duration::from_secs(3),
        tokio::net::lookup_host(&host_port),
    )
    .await
    {
        Ok(Ok(iter)) => iter.map(|s| s.ip().to_string()).collect(),
        _ => Vec::new(),
    };

    let has_loopback = local_ips.iter().any(|ip| {
        ip.parse::<std::net::IpAddr>()
            .map(|addr| addr.is_loopback() || addr.is_unspecified())
            .unwrap_or_else(|_| ip == "127.0.0.1" || ip == "0.0.0.0" || ip == "::1")
    });
    let skip_http_probe = should_skip_http_probe(&domain, &local_ips);
    let has_private_ip = skip_http_probe && !has_loopback;

    let mut http_status: Option<u16> = None;
    let mut error_type: Option<String> = None;
    let mut http_direct_ok = false;

    // BUG-008: не выполняем исходящие HTTP-пробы к loopback/private/link-local/ULA адресам (SSRF)
    if !skip_http_probe {
        match state.http.get(format!("https://{}", domain)).timeout(std::time::Duration::from_secs(3)).send().await {
            Ok(resp) => {
                let code = resp.status().as_u16();
                http_status = Some(code);
                http_direct_ok = resp.status().is_success() || resp.status().is_redirection();
            }
            Err(e) => {
                if e.is_timeout() {
                    error_type = Some("timeout".to_string());
                } else if e.is_connect() {
                    error_type = Some("connect_error".to_string());
                } else {
                    error_type = Some("protocol_error".to_string());
                }
            }
        }
    }

    // Проверка доступности домена через активный прокси Mihomo (важно за мобильной сетью / БС, где прямой DNS/HTTPS режется)
    let mut http_proxy_ok = false;
    let mut proxy_http_status: Option<u16> = None;
    if !skip_http_probe {
        let cfg = state.cfg_snapshot().await;
        let has_live_tunnel = crate::mihomo::get_active_server(&state.http, &cfg)
            .await
            .ok()
            .flatten()
            .map(|s| !s.id.eq_ignore_ascii_case("DIRECT") && !s.id.eq_ignore_ascii_case("REJECT"))
            .unwrap_or(false);
        if has_live_tunnel {
            if let Some(p_client) = crate::updater::proxied_client(&cfg.mihomo_proxy_url()) {
                if let Ok(resp) = p_client
                    .get(format!("https://{}/generate_204", domain))
                    .timeout(std::time::Duration::from_secs(4))
                    .send()
                    .await
                {
                    let code = resp.status().as_u16();
                    proxy_http_status = Some(code);
                    http_proxy_ok = resp.status().is_success() || resp.status().is_redirection();
                } else if let Ok(resp) = p_client
                    .get(format!("https://{}", domain))
                    .timeout(std::time::Duration::from_secs(4))
                    .send()
                    .await
                {
                    let code = resp.status().as_u16();
                    proxy_http_status = Some(code);
                    http_proxy_ok = resp.status().is_success() || resp.status().is_redirection();
                }
            }
        }
    }

    // Честный диагноз без ложных категоричных утверждений о подмене провайдером при обычном таймауте
    let verdict = if local_ips.is_empty() && http_proxy_ok {
        format!(
            "Локальный системный DNS роутера не вернул IP (вероятна фильтрация/ошибка резолвера), но через прокси домен открывается (HTTP {}).",
            proxy_http_status.unwrap_or(200)
        )
    } else if local_ips.is_empty() {
        "Домен не найден локальным резолвером (NXDOMAIN или блокировка DNS на канале провайдера).".to_string()
    } else if has_loopback {
        "Домен резолвится в адрес-заглушку (127.0.0.1 / 0.0.0.0). Возможна фильтрация DNS AdBlock.".to_string()
    } else if has_private_ip {
        "Домен резолвится в частный IP-адрес локальной сети (Intranet или перенаправление).".to_string()
    } else if http_direct_ok {
        "Домен доступен напрямую без ограничений.".to_string()
    } else if error_type.as_deref() == Some("timeout") {
        if http_proxy_ok {
            format!(
                "Прямое HTTPS соединение зависло по таймауту (3 с), но через прокси домен открывается (HTTP {}).",
                proxy_http_status.unwrap_or(200)
            )
        } else {
            "Таймаут прямого HTTPS соединения (сервер не ответил за 3 сек; причина не установлена, возможна фильтрация пакетов или высокая задержка).".to_string()
        }
    } else if error_type.as_deref() == Some("connect_error") {
        if http_proxy_ok {
            format!(
                "Прямое TCP/TLS соединение сброшено (блокировка на канале), но через прокси домен открывается (HTTP {}).",
                proxy_http_status.unwrap_or(200)
            )
        } else {
            "Прямое TCP/TLS соединение сброшено (RST / connection refused / блокировка по SNI/IP).".to_string()
        }
    } else {
        "Прямое соединение не удалось; статус не установлен.".to_string()
    };

    let recommendation = if http_proxy_ok && (local_ips.is_empty() || !http_direct_ok) {
        "Домен работает через активный туннель. Для автоматического обхода добавьте его в список «Принудительно через прокси»."
    } else if has_loopback || has_private_ip || !http_direct_ok {
        "Рекомендуется добавить домен в список «Принудительно через прокси» в Настройках или проверить назначение устройства на зарубежный сервер."
    } else {
        "Дополнительных действий не требуется."
    };

    api_ok(json!({
        "domain": domain,
        "resolved_ips": local_ips,
        "has_private_ip": has_private_ip || has_loopback,
        "is_poisoned": has_loopback,
        "http_direct_ok": http_direct_ok,
        "http_proxy_ok": http_proxy_ok,
        "proxy_http_status": proxy_http_status,
        "http_status": http_status,
        "error_type": error_type,
        "measurement_point": "router_local",
        "verdict": verdict,
        "recommendation": recommendation
    }))
}


/// Определение активного DNS-порта для перехвата (AdGuard 5353 или Mihomo 1053) с учётом доступности AdGuard (баг 1)
pub fn resolve_active_dns_port(app_cfg: &config::AppConfig) -> u16 {
    let adguard_alive = !crate::watchdog::is_adguard_down() && crate::adguard::is_adguard_process_alive();
    resolve_active_dns_port_with_health(app_cfg, adguard_alive)
}

pub fn resolve_active_dns_port_with_health(app_cfg: &config::AppConfig, adguard_is_alive: bool) -> u16 {
    if (app_cfg.adguard.enabled || app_cfg.adblock_enabled) && adguard_is_alive {
        crate::adguard::detect_adguard_dns_port().unwrap_or(if app_cfg.adguard.dns_port > 0 { app_cfg.adguard.dns_port } else { crate::adguard::DEFAULT_ADGUARD_DNS_FALLBACK_PORT })
    } else {
        // Баг 45: порт DNS Mihomo — из dns.listen его config.yaml, а не зашитый 1053
        crate::routing::mihomo_dns_port(app_cfg)
    }
}


/// POST /api/adguard/sync-firewall — переприменение DNS-редиректа AdGuard (53 -> порт AdGuard)
/// и полного перехвата по фактическому состоянию службы. Используется кнопкой
/// «Восстановить DNS» в самодиагностике (раньше маршрута не существовало — кнопка всегда падала).
pub async fn adguard_sync_firewall(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    let enabled = cfg.adguard.enabled || cfg.adblock_enabled;
    let port = crate::adguard::detect_adguard_dns_port().unwrap_or(cfg.adguard.dns_port);
    let message = if !enabled {
        let mihomo_path = cfg.mihomo.config_path.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let mihomo_restore_port = crate::adguard::resolve_adguard_restore_port(None, &mihomo_path);
            crate::adguard::remove_adguard_iptables_with_restore_port(Some(mihomo_restore_port))
        })
        .await;
        "AdGuard выключен — системный DNS-редирект снят".to_string()
    } else if crate::adguard::test_agh_dns_listener(&cfg.adguard.host, port).await {
        let mihomo_path = cfg.mihomo.config_path.clone();
        let ipt_res = tokio::task::spawn_blocking(move || crate::adguard::apply_adguard_iptables_for(port, &mihomo_path))
            .await
            .map_err(|e| format!("Ошибка задачи iptables: {e}"))
            .and_then(|r| r);
        if let Err(e) = ipt_res {
            return api_err(format!("Не удалось применить DNS-редирект AdGuard: {e}"));
        }
        format!("DNS-редирект 53 -> {port} переприменён")
    } else {
        // AdGuard не отвечает: держим DNS LAN живым, редирект не ставим
        let mihomo_path = cfg.mihomo.config_path.clone();
        let _ = tokio::task::spawn_blocking(move || {
            crate::adguard::remove_adguard_iptables_for_mihomo_config(&mihomo_path)
        })
        .await;
        return api_err(format!("AdGuard Home не отвечает на порту {port} — редирект снят, чтобы сеть не осталась без DNS"));
    };
    resync_full_tunnel_from_disk(&cfg).await;
    api_ok(json!({ "message": message, "dns_port": port }))
}


// ==================== AdGuard Home API Handlers =============

#[derive(Deserialize)]
pub struct AdGuardQueryParams {
    pub limit: Option<usize>,
    pub older_than: Option<String>,
    pub search: Option<String>,
    pub response_status: Option<String>,
}

/// GET /api/adguard/status
pub async fn adguard_status(State(state): State<AppState>) -> Response {
    let cfg = state.cfg_snapshot().await;
    let status = crate::adguard::get_status(&state.http, &cfg.adguard).await;
    let dns_port = if status.dns_port > 0 {
        status.dns_port
    } else {
        cfg.adguard.dns_port
    };
    let iptables_active = tokio::task::spawn_blocking(move || {
        crate::adguard::is_adguard_iptables_active(dns_port)
    })
    .await
    .unwrap_or(false);
    let listener_ok = if status.running {
        crate::adguard::test_agh_dns_listener(&cfg.adguard.host, dns_port).await
    } else {
        false
    };
    let adguard_down = crate::watchdog::is_adguard_down();
    let mut val = json!(status);
    if let Some(obj) = val.as_object_mut() {
        obj.insert("iptables_active".to_string(), json!(iptables_active));
        obj.insert("dns_listener_ok".to_string(), json!(listener_ok));
        obj.insert("adguard_down".to_string(), json!(adguard_down));
        obj.insert(
            "watchdog".to_string(),
            json!({
                "enabled": cfg.adguard.enabled,
                "adblock_enabled": cfg.adblock_enabled,
                "dns_port": dns_port,
            }),
        );
    }
    api_ok(val)
}

/// GET /api/adguard/capabilities
pub async fn adguard_capabilities(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    let cap = crate::adguard::get_capabilities(&cfg.adguard);
    api_ok(json!(cap))
}

/// GET /api/adguard/health
pub async fn adguard_health(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    let router_ip = cfg.rci.host.clone();
    let health = crate::adguard::get_health(&state.http, &cfg.adguard, Some(&router_ip)).await;
    api_ok(json!(health))
}

/// GET /api/adguard/overview
pub async fn adguard_overview(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    match crate::adguard::get_overview(&state.http, &cfg.adguard).await {
        Ok(ov) => api_ok(json!(ov)),
        Err(e) => api_err(e),
    }
}

/// GET /api/adguard/query-log
pub async fn adguard_query_log(
    State(state): State<AppState>,
    Query(params): Query<AdGuardQueryParams>,
) -> Response {
    let cfg = state.config.read().await.clone();
    match crate::adguard::get_query_log(
        &state.http,
        &cfg.adguard,
        params.limit.unwrap_or(50),
        params.older_than.as_deref(),
        params.search.as_deref(),
        params.response_status.as_deref(),
    )
    .await
    {
        Ok(log) => api_ok(json!(log)),
        Err(e) => api_err(e),
    }
}

#[derive(Deserialize)]
pub struct ProtectionReq {
    pub enabled: bool,
}

/// POST /api/adguard/protection
pub async fn adguard_set_protection(
    State(state): State<AppState>,
    Json(body): Json<ProtectionReq>,
) -> Response {
    let _adguard_guard = state.adguard_lock().lock().await;
    let cfg = state.cfg_snapshot().await;
    let prev_enabled = cfg.adguard.enabled || cfg.adblock_enabled;
    match crate::adguard::set_protection(&state.http, &cfg.adguard, body.enabled).await {
        Ok(now_enabled) => {
            let active_port = tokio::task::spawn_blocking(crate::adguard::detect_adguard_dns_port)
                .await
                .ok()
                .flatten()
                .unwrap_or(cfg.adguard.dns_port);

            if now_enabled {
                let mihomo_path = cfg.mihomo.config_path.clone();
                let ipt_res = tokio::task::spawn_blocking(move || {
                    crate::adguard::apply_adguard_iptables_for(active_port, &mihomo_path)
                })
                .await
                .map_err(|e| format!("Ошибка задачи iptables: {e}"))
                .and_then(|r| r);

                if let Err(e) = ipt_res {
                    let _ = crate::adguard::set_protection(&state.http, &cfg.adguard, false).await;
                    return api_err(format!("Ошибка настройки DNS-редиректа iptables для AdGuard: {e}"));
                }
                let is_wl_bs = crate::failover::is_whitelist_mode_or_bs_server(&cfg);
                let _ = crate::adguard::heal_adguard_live_config_for_mode(
                    &state.http,
                    &cfg.adguard,
                    Some(&cfg.rci.host),
                    is_wl_bs,
                )
                .await;
            } else {
                let mihomo_path = cfg.mihomo.config_path.clone();
                let rm_res = tokio::task::spawn_blocking(move || {
                    crate::adguard::remove_adguard_iptables_for_mihomo_config(&mihomo_path)
                })
                .await
                .map_err(|e| format!("Ошибка задачи снятия iptables: {e}"))
                .and_then(|r| r);
                if let Err(e) = rm_res {
                    log_w!("Ошибка снятия DNS-редиректа iptables для AdGuard: {e}");
                }
            }

            let rollback_side_effects = |mihomo_path: String, rollback_cfg: std::sync::Arc<config::AppConfig>| async move {
                let _ = tokio::task::spawn_blocking(move || {
                    if now_enabled {
                        let _ = crate::adguard::remove_adguard_iptables_for_mihomo_config(&mihomo_path);
                    } else if prev_enabled {
                        let _ = crate::adguard::apply_adguard_iptables_for(active_port, &mihomo_path);
                    }
                })
                .await;
                resync_full_tunnel_from_disk(&rollback_cfg).await;
            };

            let mut tx = match ConfigTx::begin(&state).await {
                Ok(t) => t,
                Err(e) => {
                    rollback_side_effects(cfg.mihomo.config_path.clone(), cfg.clone()).await;
                    let _ = crate::adguard::set_protection(&state.http, &cfg.adguard, prev_enabled).await;
                    return api_err(format!("Ошибка начала транзакции защиты AdGuard: {e}"));
                }
            };
            crate::adguard::apply_integration_toggle(tx.config_mut(), now_enabled);
            if now_enabled && active_port > 0 {
                tx.config_mut().adguard.dns_port = active_port;
            }
            if let Ok(raw_yaml) = tx.read_yaml().await {
                if let Ok((new_yaml, _)) = routing::apply_routing(&raw_yaml, tx.config()) {
                    if let Err(e) = tx.set_yaml(new_yaml) {
                        let _ = tx.rollback().await;
                        rollback_side_effects(cfg.mihomo.config_path.clone(), cfg.clone()).await;
                        let _ = crate::adguard::set_protection(&state.http, &cfg.adguard, prev_enabled).await;
                        return api_err(format!("Ошибка обновления config.yaml для AdGuard: {e}"));
                    }
                }
            }
            if let Err(e) = tx.commit_and_reload().await {
                rollback_side_effects(cfg.mihomo.config_path.clone(), cfg.clone()).await;
                let _ = crate::adguard::set_protection(&state.http, &cfg.adguard, prev_enabled).await;
                return api_err(format!("Ошибка сохранения транзакции защиты AdGuard: {e}"));
            }

            let latest_cfg = state.cfg_snapshot().await;
            resync_full_tunnel_from_disk(&latest_cfg).await;
            let iptables_active = tokio::task::spawn_blocking(move || {
                crate::adguard::is_adguard_iptables_active(active_port)
            })
            .await
            .unwrap_or(false);
            api_ok(json!({
                "enabled": now_enabled,
                "iptables_active": iptables_active,
                "watchdog": {
                    "enabled": latest_cfg.adguard.enabled,
                    "adblock_enabled": latest_cfg.adblock_enabled,
                    "dns_port": active_port,
                }
            }))
        }
        Err(e) => api_err(e),
    }
}

/// GET /api/adguard/filtering
pub async fn adguard_get_filtering(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    match crate::adguard::get_filtering(&state.http, &cfg.adguard).await {
        Ok(flt) => api_ok(json!(flt)),
        Err(e) => api_err(e),
    }
}

#[derive(Deserialize)]
pub struct RulesReq {
    pub rules: Option<Vec<String>>,
    pub rules_text: Option<String>,
}

/// POST /api/adguard/filtering/rules
pub async fn adguard_set_rules(
    State(state): State<AppState>,
    Json(body): Json<RulesReq>,
) -> Response {
    let rules = if let Some(r) = body.rules {
        r
    } else if let Some(txt) = body.rules_text {
        txt.lines().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
    } else {
        return api_err("Требуется список правил (rules или rules_text)");
    };

    let cfg = state.config.read().await.clone();
    match crate::adguard::set_user_rules(&state.http, &cfg.adguard, &rules).await {
        Ok(_) => api_ok(json!({ "saved": true, "count": rules.len() })),
        Err(e) => api_err(e),
    }
}

#[derive(Deserialize)]
pub struct ToggleFilterReq {
    pub url: String,
    pub enabled: bool,
    pub whitelist: Option<bool>,
}

/// POST /api/adguard/filtering/toggle-filter
pub async fn adguard_toggle_filter(
    State(state): State<AppState>,
    Json(body): Json<ToggleFilterReq>,
) -> Response {
    let cfg = state.config.read().await.clone();
    let whitelist = body.whitelist.unwrap_or(false);
    match crate::adguard::toggle_filter(&state.http, &cfg.adguard, &body.url, body.enabled, whitelist).await {
        Ok(_) => api_ok(json!({ "success": true })),
        Err(e) => api_err(e),
    }
}

/// GET /api/adguard/rewrites
pub async fn adguard_get_rewrites(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    match crate::adguard::get_rewrites(&state.http, &cfg.adguard).await {
        Ok(r) => api_ok(json!(r)),
        Err(e) => api_err(e),
    }
}

#[derive(Deserialize)]
pub struct RewriteReq {
    pub domain: String,
    pub answer: String,
}

/// POST /api/adguard/rewrites/add
pub async fn adguard_add_rewrite(
    State(state): State<AppState>,
    Json(body): Json<RewriteReq>,
) -> Response {
    let cfg = state.config.read().await.clone();
    match crate::adguard::add_rewrite(&state.http, &cfg.adguard, &body.domain, &body.answer).await {
        Ok(_) => api_ok(json!({ "success": true })),
        Err(e) => api_err(e),
    }
}

/// POST /api/adguard/rewrites/delete
pub async fn adguard_delete_rewrite(
    State(state): State<AppState>,
    Json(body): Json<RewriteReq>,
) -> Response {
    let cfg = state.config.read().await.clone();
    match crate::adguard::delete_rewrite(&state.http, &cfg.adguard, &body.domain, &body.answer).await {
        Ok(_) => api_ok(json!({ "success": true })),
        Err(e) => api_err(e),
    }
}

/// GET /api/adguard/clients
pub async fn adguard_get_clients(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    match crate::adguard::get_clients(&state.http, &cfg.adguard).await {
        Ok(c) => api_ok(json!(c)),
        Err(e) => api_err(e),
    }
}

/// GET /api/adguard/diagnostics
pub async fn adguard_diagnostics(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    let router_ip = cfg.rci.host.clone();
    let diag = crate::adguard::get_diagnostics(&state.http, &cfg.adguard, Some(&router_ip)).await;
    api_ok(json!(diag))
}

/// POST /api/adguard/service
pub async fn adguard_service(
    State(state): State<AppState>,
    Json(body): Json<ServiceReq>,
) -> Response {
    let _adguard_guard = state.adguard_lock().lock().await;
    let act = body.action.trim().to_lowercase();
    match crate::adguard::service_action(&act).await {
        Ok(out) => {
            if act == "stop" {
                let mihomo_path = state.cfg_snapshot().await.mihomo.config_path.clone();
                let restore_port = crate::adguard::resolve_adguard_restore_port(None, &mihomo_path);
                if let Err(e) = crate::adguard::remove_adguard_iptables_async(Some(restore_port)).await {
                    return api_err(format!("AdGuard остановлен, но не удалось снять DNS-редирект iptables: {e}"));
                }
                let mut tx = match ConfigTx::begin(&state).await {
                    Ok(t) => t,
                    Err(e) => return api_err(format!("AdGuard остановлен, но не удалось открыть транзакцию конфига: {e}")),
                };
                crate::adguard::apply_integration_toggle(tx.config_mut(), false);
                if let Ok(raw_yaml) = tx.read_yaml().await {
                    if let Ok((new_yaml, _)) = routing::apply_routing(&raw_yaml, tx.config()) {
                        if let Err(e) = tx.set_yaml(new_yaml) {
                            let _ = tx.rollback().await;
                            return api_err(format!("Ошибка обновления config.yaml после остановки AdGuard: {e}"));
                        }
                    }
                }
                if let Err(e) = tx.commit_and_reload().await {
                    return api_err(format!("Ошибка синхронизации конфига после остановки AdGuard: {e}"));
                }
                let latest_cfg = state.cfg_snapshot().await;
                resync_full_tunnel_from_disk(&latest_cfg).await;
            } else if act == "start" || act == "restart" {
                let active_port = tokio::task::spawn_blocking(crate::adguard::detect_adguard_dns_port)
                    .await
                    .ok()
                    .flatten()
                    .unwrap_or(crate::adguard::DEFAULT_ADGUARD_PORT);
                let mut tx = match ConfigTx::begin(&state).await {
                    Ok(t) => t,
                    Err(e) => return api_err(format!("AdGuard запущен, но не удалось открыть транзакцию конфига: {e}")),
                };
                crate::adguard::apply_integration_toggle(tx.config_mut(), true);
                if active_port > 0 {
                    tx.config_mut().adguard.dns_port = active_port;
                }
                if let Ok(raw_yaml) = tx.read_yaml().await {
                    if let Ok((new_yaml, _)) = routing::apply_routing(&raw_yaml, tx.config()) {
                        if let Err(e) = tx.set_yaml(new_yaml) {
                            let _ = tx.rollback().await;
                            return api_err(format!("Ошибка обновления config.yaml после запуска AdGuard: {e}"));
                        }
                    }
                }
                if let Err(e) = tx.commit_and_reload().await {
                    return api_err(format!("Ошибка синхронизации конфига после запуска AdGuard: {e}"));
                }
                let latest_cfg = state.cfg_snapshot().await;
                resync_full_tunnel_from_disk(&latest_cfg).await;
            }
            api_ok(json!({ "output": out }))
        }
        Err(e) => api_err(e),
    }
}

/// POST /api/adguard/install
pub async fn adguard_install(State(state): State<AppState>) -> Response {
    match crate::adguard::start_adguard_install(state).await {
        Ok(status) => api_ok(json!(status)),
        Err(e) => api_err(e),
    }
}

/// GET /api/adguard/install/status
pub async fn adguard_install_status() -> Response {
    let status = crate::adguard::get_adguard_install_status().await;
    api_ok(json!(status))
}

/// GET /api/adguard/config
pub async fn adguard_get_config(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    let mut adguard = cfg.adguard.clone();
    if let Some(ref pw) = adguard.password {
        if !pw.is_empty() {
            adguard.password = Some("******".to_string());
        }
    }
    api_ok(json!(adguard))
}

/// Валидация параметров AdGuard Home (BUG-005):
/// защита от Path Traversal (`config_path`), SSRF/URL-инъекций (`host`) и некорректных портов.
pub fn validate_adguard_config(cfg: &crate::config::AdGuardConfig) -> Result<(), String> {
    let host = cfg.host.trim();
    if host.is_empty()
        || host.chars().any(|c| c.is_whitespace() || matches!(c, '@' | '/' | '?' | '#' | '\\' | ';' | '\'' | '"'))
    {
        return Err(format!("Некорректный хост AdGuard Home: '{host}'"));
    }
    let host_allowed = if host.eq_ignore_ascii_case("localhost") {
        true
    } else if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private(),
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00
            }
        }
    } else {
        false
    };
    if !host_allowed {
        return Err(format!(
            "Недопустимый хост AdGuard Home '{host}': разрешены только loopback (127.0.0.1/localhost/::1) или адреса локальной сети RFC1918"
        ));
    }

    if cfg.http_port == 0 {
        return Err("Некорректный HTTP-порт AdGuard Home: должен быть в диапазоне 1..=65535".to_string());
    }
    if cfg.dns_port == 0 {
        return Err("Некорректный DNS-порт AdGuard Home: должен быть в диапазоне 1..=65535".to_string());
    }

    let config_path = cfg.config_path.trim();
    if !config_path.is_empty() && !crate::config::is_valid_init_script_path(config_path) {
        return Err(format!(
            "Недопустимый путь config_path AdGuard Home '{config_path}': разрешены только пути в /opt/ без '..'"
        ));
    }

    let mode = cfg.integration_mode.trim();
    if !mode.is_empty() && !matches!(mode, "managed" | "external") {
        return Err(format!(
            "Недопустимый режим integration_mode AdGuard Home '{mode}': разрешены только 'managed' или 'external'"
        ));
    }

    Ok(())
}

/// POST /api/adguard/config
/// Частичное обновление настроек интеграции AdGuard (баг 133): применяются только присланные поля.
/// `enabled` и `integration_choice_locked` этой формой не меняются (для них есть переключатели),
/// маска пароля `******` сохраняет текущий пароль.
pub fn merge_adguard_config_patch(
    current: &crate::config::AdGuardConfig,
    patch: &serde_json::Value,
) -> Result<crate::config::AdGuardConfig, String> {
    let patch_obj = patch.as_object().ok_or("Ожидается JSON-объект настроек AdGuard")?;
    let mut base = serde_json::to_value(current).map_err(|e| e.to_string())?;
    let base_obj = base.as_object_mut().ok_or("internal")?;
    for (k, v) in patch_obj {
        if k == "enabled" || k == "integration_choice_locked" {
            continue;
        }
        if k == "password" && v.as_str() == Some("******") {
            continue;
        }
        base_obj.insert(k.clone(), v.clone());
    }
    let merged: crate::config::AdGuardConfig =
        serde_json::from_value(base).map_err(|e| format!("Некорректные настройки AdGuard: {e}"))?;
    validate_adguard_config(&merged)?;
    Ok(merged)
}

pub async fn adguard_set_config(
    State(state): State<AppState>,
    Json(patch): Json<serde_json::Value>,
) -> Response {
    let _adguard_guard = state.adguard_lock().lock().await;
    let tx_res = crate::transaction::ConfigTx::begin(&state).await;
    let mut tx = match tx_res {
        Ok(t) => t,
        Err(e) => return api_err(format!("Ошибка начала транзакции: {e}")),
    };

    let mut current = tx.config().clone();
    let new_adguard = match merge_adguard_config_patch(&current.adguard, &patch) {
        Ok(a) => a,
        Err(e) => return api_err(e),
    };
    let port_changed = current.adguard.dns_port != new_adguard.dns_port;
    let new_enabled = new_adguard.enabled || current.adblock_enabled;
    let new_port = new_adguard.dns_port;
    let mihomo_path = current.mihomo.config_path.clone();
    current.adguard = new_adguard;
    tx.stage_json(current);

    if port_changed {
        if let Ok(raw_yaml) = tx.read_yaml().await {
            if let Ok((new_yaml, _)) = routing::apply_routing(&raw_yaml, tx.config()) {
                let _ = tx.set_yaml(new_yaml);
            }
        }
    }

    let commit_res = if port_changed {
        tx.commit_and_reload().await
    } else {
        tx.commit_without_reload().await
    };

    match commit_res {
        Ok(_) => {
            log_i!("Конфигурация AdGuard Home успешно обновлена и сохранена");
            if port_changed {
                let _ = tokio::task::spawn_blocking(move || {
                    if new_enabled {
                        let active_port = crate::adguard::detect_adguard_dns_port().unwrap_or(new_port);
                        let _ = crate::adguard::apply_adguard_iptables_for(active_port, &mihomo_path);
                    } else {
                        let _ = crate::adguard::remove_adguard_iptables_for_mihomo_config(&mihomo_path);
                    }
                })
                .await;
            }
            api_ok(json!({ "saved": true }))
        }
        Err(e) => api_err(format!("Ошибка сохранения конфигурации AdGuard Home: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_aud18_adguard_set_protection_propagates_errors_and_rolls_back() {
        let src = include_str!("dns_adguard.rs");
        let start = src.find("pub async fn adguard_set_protection").expect("adguard_set_protection");
        let end = src[start..].find("pub async fn adguard_get_filtering").map(|i| start + i).unwrap_or(src.len());
        let body = &src[start..end];
        assert!(body.contains("set_protection(&state.http, &cfg.adguard, false)"), "must rollback protection on iptables error");
        assert!(body.contains("return api_err(format!(\"Ошибка сохранения транзакции защиты AdGuard:"), "must propagate ConfigTx error");
        assert!(body.contains("iptables_active"), "must expose iptables_active");
        assert!(body.contains("watchdog"), "must expose watchdog status");
    }

    #[test]
    fn regression_bug_005_adguard_config_patch_validates_path_host_and_ports() {
        let current = crate::config::AdGuardConfig::default();

        // Path traversal / arbitrary system path rejected
        assert!(merge_adguard_config_patch(&current, &json!({ "config_path": "/etc/shadow" })).is_err());
        assert!(merge_adguard_config_patch(&current, &json!({ "config_path": "/opt/etc/../etc/passwd" })).is_err());
        assert!(merge_adguard_config_patch(&current, &json!({ "config_path": "../x" })).is_err());

        // SSRF / URL-injection hosts rejected
        assert!(merge_adguard_config_patch(&current, &json!({ "host": "169.254.169.254" })).is_err());
        assert!(merge_adguard_config_patch(&current, &json!({ "host": "evil.com/a#" })).is_err());
        assert!(merge_adguard_config_patch(&current, &json!({ "host": "8.8.8.8" })).is_err());
        assert!(merge_adguard_config_patch(&current, &json!({ "host": "127.0.0.1@evil.com" })).is_err());

        // Invalid ports rejected
        assert!(merge_adguard_config_patch(&current, &json!({ "http_port": 0 })).is_err());
        assert!(merge_adguard_config_patch(&current, &json!({ "dns_port": 0 })).is_err());

        // Valid loopback / RFC1918 / /opt/ path accepted
        let ok = merge_adguard_config_patch(
            &current,
            &json!({
                "host": "192.168.1.1",
                "http_port": 3000,
                "dns_port": 5353,
                "config_path": "/opt/etc/AdGuardHome/AdGuardHome.yaml"
            }),
        )
        .expect("valid AdGuard config patch must succeed");
        assert_eq!(ok.host, "192.168.1.1");
        assert_eq!(ok.dns_port, 5353);
    }

    #[test]
    fn regression_bug_008_test_dns_domain_blocks_ssrf_http_probe() {
        // Direct private/loopback/link-local/ULA/CGNAT IPs must be blocked
        assert!(should_skip_http_probe("127.0.0.1", &[]));
        assert!(should_skip_http_probe("192.168.1.1", &[]));
        assert!(should_skip_http_probe("10.0.0.1", &[]));
        assert!(should_skip_http_probe("169.254.169.254", &[]));
        assert!(should_skip_http_probe("100.64.0.1", &[]));
        assert!(should_skip_http_probe("::1", &[]));
        assert!(should_skip_http_probe("fe80::1", &[]));
        assert!(should_skip_http_probe("fc00::1", &[]));

        // Domain resolving to loopback/private/link-local IP must skip HTTP probe
        assert!(should_skip_http_probe("poisoned.example", &["127.0.0.1".to_string()]));
        assert!(should_skip_http_probe("intranet.example", &["192.168.1.1".to_string()]));
        assert!(should_skip_http_probe("meta.example", &["169.254.169.254".to_string()]));
        assert!(should_skip_http_probe("v6mapped.example", &["::ffff:127.0.0.1".to_string()]));

        // Public domain resolving to public IP is allowed
        assert!(!should_skip_http_probe("example.com", &["93.184.216.34".to_string()]));
    }

    #[test]
    fn regression_atomicity4_adguard_handlers_serialized_and_rollback() {
        let src = include_str!("dns_adguard.rs");
        for fn_sig in [
            "pub async fn adblock_toggle_core",
            "pub async fn adguard_set_protection",
            "pub async fn adguard_service",
            "pub async fn adguard_set_config",
        ] {
            let start = src.find(fn_sig).expect(fn_sig);
            let snippet = &src[start..(start + 450).min(src.len())];
            assert!(
                snippet.contains("state.adguard_lock().lock().await"),
                "{fn_sig} must acquire state.adguard_lock()"
            );
        }
        let status_start = src.find("pub async fn adguard_status").expect("adguard_status");
        let status_end = src[status_start..].find("pub async fn adguard_capabilities").map(|o| status_start + o).unwrap_or(src.len());
        let status_body = &src[status_start..status_end];
        assert!(status_body.contains("dns_listener_ok") && status_body.contains("adguard_down"));
    }

    #[test]
    fn regression_bug_186_adguard_set_protection_rollback_resyncs_tunnels() {
        let src = include_str!("dns_adguard.rs");
        let start = src.find("pub async fn adguard_set_protection").expect("adguard_set_protection");
        let end = src[start..].find("pub async fn adguard_get_filtering").map(|i| start + i).unwrap_or(src.len());
        let body = &src[start..end];
        let rb = body.find("let rollback_side_effects").expect("rollback closure");
        let rb_end = body[rb..].find("let mut tx = match ConfigTx::begin").expect("tx begin");
        let rb_body = &body[rb..rb + rb_end];
        assert!(rb_body.contains("resync_full_tunnel_from_disk"), "rollback must resync tunnels");
        assert!(body.matches("rollback_side_effects(cfg.mihomo.config_path.clone(), cfg.clone())").count() >= 3);
        assert!(body.matches("set_protection(&state.http, &cfg.adguard, prev_enabled)").count() >= 3);
    }
}