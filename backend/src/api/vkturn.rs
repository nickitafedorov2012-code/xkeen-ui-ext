use axum::extract::{Path, State};
use axum::response::{Json, Response};
use serde::Deserialize;
use serde_json::json;

use super::{api_err, api_ok, is_secret_mask};
use crate::AppState;

// =====================================================================
// VK-туннель (ядро focsq / csqtt)
// =====================================================================

/// Ссылка для показа в панели без полного хеша звонка (по нему любой может зайти в звонок).
fn mask_call_link(link: &str) -> String {
    match crate::vkturn::parse_call_link(link) {
        Ok(h) => format!("https://vk.com/call/join/{}…", h.chars().take(4).collect::<String>()),
        Err(_) => "—".into(),
    }
}

fn masked_profile_json(p: &crate::config::VkTurnProfile) -> serde_json::Value {
    let masked_sub_url = p.subscription_url.as_deref().map(|u| {
        if u.trim().is_empty() {
            String::new()
        } else {
            "******".to_string()
        }
    });
    json!({
        "id": p.id,
        "name": p.name,
        "peer": p.peer,
        "has_password": !p.password.is_empty(),
        "power": p.power,
        "threads_limit": p.threads_limit,
        "has_token": p.token.as_deref().is_some_and(|t| !t.trim().is_empty()),
        "sub_uuid": p.sub_uuid,
        "subscription_url": masked_sub_url,
        "has_subscription_url": p.subscription_url.as_deref().is_some_and(|u| !u.trim().is_empty()),
        "cert_fingerprint": p.cert_fingerprint,
    })
}

fn masked_subscription_json(s: &crate::config::VkTurnSubscription) -> serde_json::Value {
    let masked_url = if s.url.trim().is_empty() { "" } else { "******" };
    json!({
        "id": s.id,
        "url": masked_url,
        "title": s.title,
        "last_updated": s.last_updated,
        "node_count": s.node_count,
        "auto_apply_hashes": s.auto_apply_hashes,
    })
}

fn sanitize_multiline_list(raw: &str, max_len: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.len() > max_len {
        trimmed.chars().take(max_len).collect()
    } else {
        trimmed.to_string()
    }
}

/// GET /api/vkturn/status
pub async fn get_vkturn_status(State(state): State<AppState>) -> Response {
    let cfg = state.cfg_snapshot().await;
    let rt = state.vkturn.rt.read().await;
    let installed = crate::vkturn::VkTurnManager::core_installed();
    let core_update_required = installed && state.vkturn.core_update_required();
    let arch = crate::updater::current_arch();
    let core_supported = crate::vkturn::is_core_arch_supported(arch);
    let unsupported_reason = if core_supported {
        serde_json::Value::Null
    } else {
        json!(crate::vkturn::unsupported_arch_message(arch))
    };
    let v = &cfg.vkturn;

    let status_phase = if !installed {
        crate::vkturn::VkTurnPhase::NotInstalled
    } else if !v.enabled {
        crate::vkturn::VkTurnPhase::Disabled
    } else {
        rt.phase
    };

    let turn_subnets: Vec<serde_json::Value> = crate::vkturn::TURN_SUBNETS
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "title": s.title,
                "cidr": s.cidr,
                "count": s.count,
            })
        })
        .collect();

    let active_core_tag = state.vkturn.active_core_tag();
    let mut payload = json!({
        "installed": installed,
        "core_version": if !installed {
            "".to_string()
        } else if core_update_required {
            "legacy".to_string()
        } else {
            active_core_tag
        },
        "core_update_required": core_update_required,
        "phase": status_phase,
        "pid": rt.pid,
        "connected_streams": rt.connected_streams,
        "target_streams": crate::vkturn::effective_workers(v),
        "bytes_up": rt.bytes_up,
        "bytes_down": rt.bytes_down,
        "links_count": v.links.len(),
        "links": v.links.iter().map(|l| mask_call_link(l)).collect::<Vec<_>>(),
        "max_links": crate::vkturn::MAX_LINKS,
        "restarts": rt.restarts,
        "last_error": rt.last_error,
        "error_source": rt.error_source,
        "error_reason": rt.error_reason,
        "enabled": v.enabled,
        "peer": v.peer,
        "has_password": !v.password.is_empty(),
        "tunnel_ready": installed && v.enabled && rt.tunnel_ready(),
        "tunnel_ip": rt.tunnel_ip.map(|ip| ip.to_string()),
        "tunnel_dns": rt.tunnel_dns,
        "interface": crate::vkturn::TUN_IFACE,
        "default_port": crate::vkturn::DEFAULT_SERVER_PORT,
        "install": state.vkturn.install_state(),
        "auth_mode": v.auth_mode,
        "turn_transport": v.turn_transport,
        "active_transport": rt.active_transport,
        "dtls_ok_streams": rt.dtls_ok_streams,
        "dtls_fallback_streams": rt.dtls_fallback_streams,
        "wan_streams": rt.wan_streams,
        "has_token": v.vk_token.as_ref().map(|t| !t.trim().is_empty()).unwrap_or(false),
        "vk_token_present": v.vk_token.as_ref().map(|t| !t.trim().is_empty()).unwrap_or(false),
        "has_profile_token": v.profile_token.as_ref().map(|t| !t.trim().is_empty()).unwrap_or(false),
        "vk_token": v.vk_token.as_ref().map(|t| crate::vkturn::mask_vk_token(t)),
        "vk_user_id": v.vk_user_id,
        "vk_user_name": v.vk_user_name,
        "vk_token_verified": v.vk_token_verified,
        "vk_auth_mode": v.vk_auth_mode,
        "vk_hash_mode": v.vk_hash_mode,
        "device_id": v.device_id,
        "ban_disclaimer_accepted": v.ban_disclaimer_accepted,
        "allow_hash_redistribution": v.allow_hash_redistribution,
        "exact_workers": v.exact_workers,
        "extra_threads": v.extra_threads,
        "active_profile_id": v.active_profile_id,
        "profiles": v.profiles.iter().map(masked_profile_json).collect::<Vec<_>>(),
        "subscriptions": v.subscriptions.iter().map(masked_subscription_json).collect::<Vec<_>>(),
        "allow_insecure_http_sub": v.allow_insecure_http_sub,
        "domain_routing": v.domain_routing,
        "exclude_ru_zones": v.exclude_ru_zones,
        "template_domains": v.template_domains,
        "domain_whitelist": v.domain_whitelist,
        "direct_domains": v.direct_domains,
        "ip_routing": v.ip_routing,
        "ip_whitelist": v.ip_whitelist,
        "direct_ips": v.direct_ips,
        "core_upstream": crate::vkturn::CORE_UPSTREAM,
        "core_upstream_commit": crate::vkturn::CORE_UPSTREAM_COMMIT,
        "srtp_mode": v.srtp_mode,
        "obfs_mode": v.obfs_mode,
        "fingerprint": v.fingerprint,
        "client_ids": v.client_ids,
        "gooby_enabled": v.gooby_enabled,
        "gooby_strategy": v.gooby_strategy,
        "turn_subnet": v.turn_subnet,
        "custom_turn_ips": v.custom_turn_ips,
        "server_cert_fingerprint": v.server_cert_fingerprint,
        "server_cert_fingerprint_supported": true,
        "idle_auto_scale": v.idle_auto_scale,
        "idle_scaled_down": rt.idle_scaled_down,
        "tcp_shaping_suspect": rt.tcp_shaping_suspect,
        "rss_kb": rt.rss_kb,
        "circuit_breaker_until": rt.circuit_breaker_until,
        "has_vk_js_bootstrap": !v.vk_js_bootstrap.trim().is_empty(),
        "generation_id": v.generation_id,
        "target_workers": rt.target_workers,
        "startup_progress": rt.startup_progress,
        "network_suspect": rt.network_suspect,
        "gooby_active": rt.gooby_active,
        "gooby_active_strategy": rt.gooby_strategy,
        "traffic_tx_bps": rt.traffic_tx_bps,
        "traffic_rx_bps": rt.traffic_rx_bps,
        "turn_subnets": turn_subnets,
    });
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("arch".to_string(), json!(arch));
        obj.insert("core_supported".to_string(), json!(core_supported));
        obj.insert("unsupported_reason".to_string(), unsupported_reason);
    }
    api_ok(payload)
}

/// GET /api/vkturn/logs
pub async fn get_vkturn_logs(State(state): State<AppState>) -> Response {
    let rt = state.vkturn.rt.read().await;
    let lines: Vec<String> = rt.log_tail.iter().cloned().collect();
    api_ok(json!({ "lines": lines }))
}

#[derive(Deserialize)]
pub struct DecryptCsqttProfileReq {
    pub link: String,
}

/// Расшифровка выполняется локально; ссылка и её содержимое не записываются в журнал.
pub async fn decrypt_csqtt_profile(Json(body): Json<DecryptCsqttProfileReq>) -> Response {
    match crate::vkturn::decrypt_csqtt_link(&body.link) {
        Some(link) => api_ok(json!({ "link": link })),
        None => api_err("Не удалось прочитать зашифрованный профиль CSQTTR"),
    }
}

#[derive(Deserialize, Default)]
pub struct SaveVkTurnConfigReq {
    pub enabled: Option<bool>,
    /// Адрес сервера csqtt: "host" или "host:port" (PEER-порт, по умолчанию 46000)
    pub peer: Option<String>,
    /// Пароль подключения; пустая строка или "******" — оставить прежний
    pub password: Option<String>,
    /// Ссылки на звонки ВК по приоритету (полная замена списка)
    pub links: Option<Vec<String>>,
    /// Новая основная ссылка: встаёт первой, остальные (запасные) сохраняются без дублей
    pub primary_link: Option<String>,
    /// Добавить запасную ссылку в конец списка (без дублей)
    pub append_link: Option<String>,
    /// Удалить ссылку по индексу (полезно для удаления битых/скрытых ссылок без пересылки всего списка)
    pub remove_link_index: Option<usize>,
    pub streams: Option<u8>,
    pub turn_transport: Option<String>,
    pub auth_mode: Option<String>,
    pub vk_token: Option<String>,
    pub profile_token: Option<String>,
    pub vk_user_id: Option<u64>,
    pub vk_user_name: Option<String>,
    pub vk_auth_mode: Option<String>,
    pub vk_hash_mode: Option<String>,
    pub srtp_mode: Option<String>,
    pub obfs_mode: Option<String>,
    pub fingerprint: Option<String>,
    pub client_ids: Option<Vec<String>>,
    pub gooby_enabled: Option<bool>,
    pub gooby_strategy: Option<String>,
    pub turn_subnet: Option<String>,
    pub custom_turn_ips: Option<String>,
    pub server_cert_fingerprint: Option<String>,
    pub vk_js_bootstrap: Option<String>,
    pub ban_disclaimer_accepted: Option<bool>,
    pub allow_hash_redistribution: Option<bool>,
    pub exact_workers: Option<bool>,
    pub extra_threads: Option<bool>,
    pub allow_insecure_http_sub: Option<bool>,
    pub domain_routing: Option<bool>,
    pub exclude_ru_zones: Option<bool>,
    pub template_domains: Option<bool>,
    pub domain_whitelist: Option<bool>,
    pub direct_domains: Option<String>,
    pub ip_routing: Option<bool>,
    pub ip_whitelist: Option<bool>,
    pub direct_ips: Option<String>,
    pub idle_auto_scale: Option<bool>,
}

/// Применяет патч `SaveVkTurnConfigReq` непосредственно к актуальной `VkTurnConfig`
/// внутри замыкания `commit_vkturn` (под `config_lock` + `routing_lock`), чтобы не затирать
/// параллельные изменения других писателей устаревшим снапшотом (Atomicity #11).
fn apply_save_vkturn_config_patch(
    new_cfg: &mut crate::config::VkTurnConfig,
    body: &SaveVkTurnConfigReq,
) -> Result<(), String> {
    if new_cfg.device_id.trim().is_empty() {
        new_cfg.device_id = crate::config::generate_uuid_v4();
    }

    if let Some(en) = body.enabled {
        new_cfg.enabled = en;
    }
    if let Some(ref p) = body.peer {
        let p_trim = p.trim();
        if let Some(profile) = crate::vkturn::parse_csqtt_profile(p_trim) {
            new_cfg.peer = profile.peer;
            new_cfg.password = profile.password;
            new_cfg.links = profile.links.iter().map(|h| format!("https://vk.com/call/join/{h}")).collect();
            new_cfg.auth_mode = if profile.token.is_some() { "profile_token" } else if !new_cfg.links.is_empty() { "manual" } else { "oauth" }.to_string();
            if body.vk_auth_mode.is_none() && body.vk_hash_mode.is_none() {
                if new_cfg.auth_mode == "manual" {
                    new_cfg.vk_auth_mode = "vkcalls".to_string();
                    new_cfg.vk_hash_mode = "manual".to_string();
                } else {
                    new_cfg.vk_auth_mode = "auto_js".to_string();
                    new_cfg.vk_hash_mode = "auto_js".to_string();
                }
            }
            new_cfg.profile_token = profile.token;
            new_cfg.streams = profile.power.unwrap_or(0);
        } else {
            new_cfg.peer = crate::vkturn::normalize_peer(p_trim)
                .map_err(|e| format!("Некорректный адрес сервера VPS: {e}"))?;
        }
    }
    if let Some(ref pw) = body.password {
        let pw = pw.trim();
        if !pw.is_empty() && pw != "******" {
            new_cfg.password = pw.to_string();
        }
    }
    let had_links_in_req = body.links.as_ref().is_some_and(|l| !l.is_empty());
    if let Some(ref links) = body.links {
        let mut out: Vec<String> = Vec::new();
        for (idx, l) in links.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).enumerate() {
            let n = crate::vkturn::normalize_call_link(l)
                .map_err(|e| format!("Ссылка №{} некорректна: {e}", idx + 1))?;
            if !out.contains(&n) {
                out.push(n);
            }
        }
        new_cfg.links = out;
    }
    if let Some(ref primary) = body.primary_link {
        new_cfg.links = crate::vkturn::with_primary_link(&new_cfg.links, primary)?;
    }
    if let Some(idx) = body.remove_link_index {
        if idx >= new_cfg.links.len() {
            return Err("Указанная ссылка на звонок не найдена".into());
        }
        new_cfg.links.remove(idx);
    }
    if let Some(ref extra) = body.append_link {
        let extra = extra.trim();
        if !extra.is_empty() {
            let n = crate::vkturn::normalize_call_link(extra)
                .map_err(|e| format!("Ссылка некорректна: {e}"))?;
            if !new_cfg.links.contains(&n) {
                new_cfg.links.push(n);
            }
        }
    }
    if let Some(s) = body.streams {
        if s != 0 && !(3..=100).contains(&s) {
            return Err("Число потоков должно находиться в диапазоне 3–100 (или 0 для автовыбора)".into());
        }
        crate::config::set_vkturn_streams(new_cfg, s);
    }
    if let Some(ref tr) = body.turn_transport {
        new_cfg.turn_transport = crate::vkturn::normalize_turn_transport(tr)?.to_string();
    }
    if let Some(ref am) = body.auth_mode {
        new_cfg.auth_mode = crate::vkturn::parse_auth_mode(am)?.to_string();
    } else if !new_cfg.links.is_empty()
        && crate::vkturn::selected_vk_token(new_cfg).is_none()
        && new_cfg.auth_mode == "oauth"
        && had_links_in_req
    {
        new_cfg.auth_mode = "manual".to_string();
        if body.vk_auth_mode.is_none() && body.vk_hash_mode.is_none() {
            new_cfg.vk_auth_mode = "vkcalls".to_string();
            new_cfg.vk_hash_mode = "manual".to_string();
        }
    }
    if let Some(ref tok) = body.vk_token {
        let t = tok.trim();
        if t.is_empty() {
            new_cfg.vk_token = None;
            new_cfg.vk_token_verified = false;
        } else if t != "******" && !t.contains("***") && t != "[REDACTED]" {
            new_cfg.vk_token = Some(t.to_string());
            new_cfg.vk_token_verified = false;
        }
    }
    if let Some(ref tok) = body.profile_token {
        let t = tok.trim();
        if t.is_empty() {
            new_cfg.profile_token = None;
        } else if t.len() > 4096 || t.chars().any(char::is_whitespace) || is_secret_mask(t, false) {
            return Err("Некорректный токен профиля".into());
        } else {
            new_cfg.profile_token = Some(t.to_string());
        }
    }
    if let Some(uid) = body.vk_user_id {
        new_cfg.vk_user_id = if uid == 0 { None } else { Some(uid) };
    }
    if let Some(ref name) = body.vk_user_name {
        new_cfg.vk_user_name = Some(name.trim().to_string());
    }
    let explicit_auth_mode = body.vk_auth_mode.is_some();
    let explicit_hash_mode = body.vk_hash_mode.is_some();
    if let Some(ref mode) = body.vk_auth_mode {
        new_cfg.vk_auth_mode = crate::vkturn::parse_vk_auth_mode(mode)?.to_string();
    }
    if let Some(ref hm) = body.vk_hash_mode {
        new_cfg.vk_hash_mode = crate::vkturn::parse_vk_hash_mode(hm)?.to_string();
    }
    if explicit_auth_mode && !explicit_hash_mode {
        if new_cfg.vk_auth_mode == "auto_js" {
            new_cfg.vk_hash_mode = "auto_js".to_string();
        } else if new_cfg.vk_hash_mode == "auto_js" {
            new_cfg.vk_hash_mode = "auto_api".to_string();
        }
    } else if explicit_hash_mode && !explicit_auth_mode {
        if new_cfg.vk_hash_mode == "auto_js" {
            new_cfg.vk_auth_mode = "auto_js".to_string();
        } else if new_cfg.vk_auth_mode == "auto_js" {
            new_cfg.vk_auth_mode = "vkcalls".to_string();
        }
    } else if new_cfg.vk_auth_mode == "auto_js" {
        new_cfg.vk_hash_mode = "auto_js".to_string();
    }
    if body.auth_mode.is_none()
        && (explicit_auth_mode || explicit_hash_mode)
        && new_cfg.auth_mode == "manual"
        && matches!(new_cfg.vk_hash_mode.as_str(), "auto_js" | "auto_api")
    {
        if new_cfg.vk_token.as_deref().is_some_and(|t| !t.trim().is_empty()) {
            new_cfg.auth_mode = "oauth".to_string();
        } else if new_cfg.profile_token.as_deref().is_some_and(|t| !t.trim().is_empty()) {
            new_cfg.auth_mode = "profile_token".to_string();
        }
    }
    if let Some(acc) = body.ban_disclaimer_accepted {
        new_cfg.ban_disclaimer_accepted = acc;
    }
    if let Some(red) = body.allow_hash_redistribution {
        new_cfg.allow_hash_redistribution = red;
    }
    if let Some(ew) = body.exact_workers {
        new_cfg.exact_workers = ew;
    }
    if let Some(et) = body.extra_threads {
        new_cfg.extra_threads = et;
    }
    if let Some(allow_http) = body.allow_insecure_http_sub {
        new_cfg.allow_insecure_http_sub = allow_http;
    }
    if let Some(dr) = body.domain_routing {
        new_cfg.domain_routing = dr;
    }
    if let Some(erz) = body.exclude_ru_zones {
        new_cfg.exclude_ru_zones = erz;
    }
    if let Some(td) = body.template_domains {
        new_cfg.template_domains = td;
    }
    if let Some(dw) = body.domain_whitelist {
        new_cfg.domain_whitelist = dw;
    }
    if let Some(ref dd) = body.direct_domains {
        new_cfg.direct_domains = sanitize_multiline_list(dd, 16384);
    }
    if let Some(ir) = body.ip_routing {
        new_cfg.ip_routing = ir;
    }
    if let Some(iw) = body.ip_whitelist {
        new_cfg.ip_whitelist = iw;
    }
    if let Some(ref di) = body.direct_ips {
        new_cfg.direct_ips = sanitize_multiline_list(di, 16384);
    }
    if let Some(ias) = body.idle_auto_scale {
        new_cfg.idle_auto_scale = ias;
    }
    if body.peer.is_some() || body.password.is_some() {
        if let Some(active_id) = new_cfg.active_profile_id.clone() {
            if let Some(prof) = new_cfg.profiles.iter_mut().find(|p| p.id == active_id) {
                if !new_cfg.peer.is_empty() {
                    prof.peer = new_cfg.peer.clone();
                }
                if !new_cfg.password.is_empty() {
                    prof.password = new_cfg.password.clone();
                }
                if new_cfg.profile_token.is_some() {
                    prof.token = new_cfg.profile_token.clone();
                }
                if new_cfg.streams > 0 {
                    let norm = crate::config::normalize_vkturn_power(new_cfg.streams, prof.threads_limit);
                    prof.power = norm;
                    new_cfg.streams = norm;
                }
            }
        } else if !new_cfg.peer.is_empty() {
            let id = crate::config::generate_uuid_v4();
            let power = crate::config::normalize_vkturn_power(
                if new_cfg.streams == 0 { 20 } else { new_cfg.streams },
                None,
            );
            new_cfg.profiles.push(crate::config::VkTurnProfile {
                id: id.clone(),
                name: new_cfg.peer.clone(),
                peer: new_cfg.peer.clone(),
                password: new_cfg.password.clone(),
                power,
                threads_limit: None,
                token: new_cfg.profile_token.clone(),
                sub_uuid: None,
                subscription_url: None,
                cert_fingerprint: (!new_cfg.server_cert_fingerprint.trim().is_empty())
                    .then(|| new_cfg.server_cert_fingerprint.trim().to_string()),
            });
            new_cfg.active_profile_id = Some(id);
        }
    }
    if let Some(ref sm) = body.srtp_mode {
        new_cfg.srtp_mode = crate::vkturn::parse_srtp_mode(sm)?.to_string();
    }
    if let Some(ref om) = body.obfs_mode {
        new_cfg.obfs_mode = crate::vkturn::parse_obfs_mode(om)?.to_string();
    }
    if let Some(ref fp) = body.fingerprint {
        new_cfg.fingerprint = crate::vkturn::parse_fingerprint(fp)?.to_string();
    }
    if let Some(ref cids) = body.client_ids {
        new_cfg.client_ids = crate::vkturn::validate_client_ids(cids)?;
    }
    if let Some(ge) = body.gooby_enabled {
        new_cfg.gooby_enabled = ge;
    }
    if let Some(ref gs) = body.gooby_strategy {
        new_cfg.gooby_strategy = crate::vkturn::parse_gooby_strategy(gs)?.to_string();
    }
    if let Some(ref sub) = body.turn_subnet {
        let trimmed = sub.trim();
        if trimmed.is_empty() {
            new_cfg.turn_subnet.clear();
        } else if let Some(spec) = crate::vkturn::find_turn_subnet(trimmed) {
            new_cfg.turn_subnet = spec.id.to_string();
        } else {
            return Err(format!("Неизвестная подсеть TURN: {trimmed}"));
        }
    }
    if let Some(ref ips) = body.custom_turn_ips {
        new_cfg.custom_turn_ips = crate::vkturn::validate_custom_turn_ips(ips)?;
    }
    if let Some(ref cert_fp) = body.server_cert_fingerprint {
        let norm = crate::vkturn::validate_server_cert_fingerprint(cert_fp)?;
        new_cfg.server_cert_fingerprint = norm.clone();
        if let Some(active_id) = new_cfg.active_profile_id.clone() {
            if let Some(prof) = new_cfg.profiles.iter_mut().find(|p| p.id == active_id) {
                prof.cert_fingerprint = (!norm.is_empty()).then_some(norm);
            }
        }
    }
    if let Some(ref boot) = body.vk_js_bootstrap {
        let b = boot.trim();
        if b.is_empty() {
            new_cfg.vk_js_bootstrap.clear();
        } else if !is_secret_mask(b, false) {
            if b.len() > 16384 || b.chars().any(|c| c.is_control()) {
                return Err("Некорректный формат vk_js_bootstrap".into());
            }
            new_cfg.vk_js_bootstrap = b.to_string();
            if crate::vkturn::format_vk_js_bootstrap_stdin_line(new_cfg).is_none() {
                return Err("Некорректный формат vk_js_bootstrap (ожидается VK_JS_BOOTSTRAP:..., JSON с token или токен VK)".into());
            }
        }
    }
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    new_cfg.generation_id = crate::vkturn::next_generation_id(now_secs, new_cfg.generation_id);
    if new_cfg.links.len() > crate::vkturn::MAX_LINKS {
        return Err(format!("Можно указать не больше {} ссылок на звонки", crate::vkturn::MAX_LINKS));
    }
    if !new_cfg.password.is_empty() {
        crate::vkturn::validate_password(&new_cfg.password)?;
    }
    if new_cfg.enabled {
        if new_cfg.peer.is_empty() {
            return Err("Укажите адрес сервера VPS (IP или домен)".into());
        }
        crate::vkturn::validate_password(&new_cfg.password)?;
        crate::vkturn::validate_auth_source(new_cfg)?;
    }
    Ok(())
}

/// POST /api/vkturn/config
///
/// Блокировки `config_lock`/`routing_lock` захватывает только `ConfigTx::begin` (внутри commit_vkturn).
/// Захват их здесь вручную приводил к вечной взаимной блокировке (мьютексы tokio не реентерабельны).
/// Адрес туннеля сюда не передаётся: его выдаёт сервер csqtt при подключении.
pub async fn save_vkturn_config(
    State(state): State<AppState>,
    Json(body): Json<SaveVkTurnConfigReq>,
) -> Response {
    // Держим блокировку до конца перезапуска: иначе поздно завершившийся запрос мог бы
    // остановить более новый процесс и запустить клиент с уже устаревшими настройками.
    let _update_guard = state.vkturn.config_update_lock.lock().await;

    let saved = match crate::vkturn::commit_vkturn(&state, move |v| {
        apply_save_vkturn_config_patch(v, &body)
    })
    .await
    {
        Ok(c) => c,
        Err(e) => return api_err(e),
    };

    let saved_enabled = saved.enabled;
    state.vkturn.restart(saved, state.clone()).await;
    if !saved_enabled {
        crate::vkturn::evacuate_vkturn_selectors(&state).await;
    }

    api_ok(json!({
        "success": true,
        "message": "Конфигурация VK-туннеля успешно сохранена"
    }))
}

#[derive(Deserialize)]
pub struct VkTurnActionReq {
    pub action: String,
}

/// POST /api/vkturn/action
pub async fn vkturn_action(
    State(state): State<AppState>,
    Json(body): Json<VkTurnActionReq>,
) -> Response {
    let act = body.action.trim();
    match act {
        "enable" | "disable" => {
            let req = SaveVkTurnConfigReq {
                enabled: Some(act == "enable"),
                ..Default::default()
            };
            save_vkturn_config(State(state), Json(req)).await
        }
        "start" | "restart" => {
            let arch = crate::updater::current_arch();
            if !crate::vkturn::is_core_arch_supported(arch)
                && !crate::vkturn::VkTurnManager::core_installed()
            {
                return api_err(crate::vkturn::unsupported_arch_message(arch));
            }
            if act == "start" {
                let req = SaveVkTurnConfigReq {
                    enabled: Some(true),
                    ..Default::default()
                };
                return save_vkturn_config(State(state), Json(req)).await;
            }
            let _update_guard = state.vkturn.config_update_lock.lock().await;
            let cfg = state.cfg_snapshot().await.vkturn.clone();
            state.vkturn.restart(cfg, state.clone()).await;
            api_ok(json!({
                "success": true,
                "message": "VK-туннель перезапущен"
            }))
        }
        "reset" => {
            let _update_guard = state.vkturn.config_update_lock.lock().await;
            let saved = match crate::vkturn::commit_vkturn(&state, |v| {
                v.enabled = false;
                v.peer = String::new();
                v.password = String::new();
                v.links = Vec::new();
                v.profile_token = None;
                v.auth_mode = "oauth".to_string();
                v.streams = 0;
                v.vk_js_bootstrap.clear();
                v.vk_auth_mode = "auto_js".to_string();
                v.vk_hash_mode = "auto_js".to_string();
                v.server_cert_fingerprint.clear();
                v.idle_auto_scale = false;
                v.active_profile_id = None;
                v.profiles.clear();
                v.subscriptions.clear();
                Ok(())
            })
            .await
            {
                Ok(c) => c,
                Err(e) => return api_err(e),
            };

            state.vkturn.stop().await;
            *state.vkturn.rt.write().await = crate::vkturn::VkTurnRuntime::default();
            crate::vkturn::evacuate_vkturn_selectors(&state).await;

            let mut masked_cfg = saved.clone();
            if let Some(ref t) = masked_cfg.vk_token {
                masked_cfg.vk_token = Some(crate::vkturn::mask_vk_token(t));
            }
            if !masked_cfg.vk_js_bootstrap.is_empty() {
                masked_cfg.vk_js_bootstrap = "******".into();
            }
            api_ok(json!({
                "success": true,
                "message": "Настройки сервера VK-туннеля сброшены",
                "config": masked_cfg
            }))
        }
        "install_core" => {
            let arch = crate::updater::current_arch();
            if !crate::vkturn::is_core_arch_supported(arch)
                && !crate::vkturn::VkTurnManager::core_installed()
            {
                return api_err(crate::vkturn::unsupported_arch_message(arch));
            }
            // Скачивание ядра (~11 МБ) на медленном канале идёт минутами — дольше таймаута запроса
            // веб-панели, поэтому установка идёт в фоне, а ход виден в статусе (поле install).
            if state.vkturn.begin_install() {
                let st = state.clone();
                tokio::spawn(async move {
                    let result = crate::vkturn::install_core(&st).await;
                    match &result {
                        Ok(msg) => crate::log_i!("[VK-туннель] {msg}"),
                        Err(e) => crate::log_w!("[VK-туннель] Установка ядра не удалась: {e}"),
                    }
                    if result.is_ok() {
                        // Atomicity #11: сериализуем перезапуск через config_update_lock,
                        // чтобы не гоняться с save_vkturn_config / reset.
                        let _update_guard = st.vkturn.config_update_lock.lock().await;
                        let cfg = st.cfg_snapshot().await.vkturn.clone();
                        if cfg.enabled {
                            st.vkturn.restart(cfg, st.clone()).await;
                        }
                    }
                    st.vkturn.finish_install(&result);
                });
            }
            let using_embedded = crate::vkturn::core_asset_for_arch(arch)
                .and_then(crate::vkturn::embedded_core_gz)
                .is_some();
            api_ok(json!({
                "success": true,
                "started": true,
                "message": if using_embedded {
                    "Распаковываю встроенный компонент VK-туннеля"
                } else {
                    "Скачиваю компонент VK-туннеля"
                }
            }))
        }
        "test" => {
            let cfg = state.cfg_snapshot().await;
            if !state.vkturn.rt.read().await.tunnel_ready() {
                return api_err("Туннель ещё не подключился к серверу csqtt — проверка будет доступна после подключения");
            }
            let delay = crate::mihomo::ping_server_url_expected_range(
                &state.http,
                &cfg,
                crate::vkturn::PROXY_NAME,
                5000,
                Some(cfg.health_check_url()),
                None,
            )
            .await;
            if delay > 0 {
                api_ok(json!({
                    "success": true,
                    "ok": true,
                    "delay_ms": delay,
                    "message": format!("Задержка VK-туннеля: {delay} мс")
                }))
            } else {
                api_err("Узел VK-туннеля недоступен или не отвечает на проверку")
            }
        }
        _ => api_err(format!("Неизвестное действие: {act}")),
    }
}

#[derive(Deserialize, Default)]
pub struct VkTurnAuthSaveReq {
    pub token: Option<String>,
    pub access_token: Option<String>,
    pub user_id: Option<u64>,
    pub url: Option<String>,
    pub auth_mode: Option<String>,
}

/// POST /api/vkturn/auth/save — локальный разбор и сохранение токена VK БЕЗ сетевых вызовов `users.get` / `account.getAppPermissions`.
pub async fn save_vkturn_auth(
    State(state): State<AppState>,
    Json(body): Json<VkTurnAuthSaveReq>,
) -> Response {
    let _update_guard = state.vkturn.config_update_lock.lock().await;

    let input_raw = body
        .token
        .as_deref()
        .or(body.access_token.as_deref())
        .or(body.url.as_deref())
        .unwrap_or("")
        .trim();

    if input_raw.is_empty() {
        return api_err("Токен или ссылка авторизации не переданы");
    }

    let capture = match crate::vkturn::parse_vk_auth_url(input_raw) {
        Ok(c) => c,
        Err(e) => return api_err(e),
    };

    let Some(parsed_token) = capture.access_token.clone().filter(|t| !t.trim().is_empty()) else {
        return api_err("В переданной строке не найден access_token VK");
    };

    let real_uid = body.user_id.or(capture.user_id).unwrap_or(0);
    let user_name = if real_uid > 0 {
        format!("VK ID {real_uid}")
    } else {
        "Аккаунт VK подключён".to_string()
    };

    let auth_mode = match body.auth_mode.as_deref() {
        Some(am) => match crate::vkturn::parse_auth_mode(am) {
            Ok(norm) => norm.to_string(),
            Err(e) => return api_err(e),
        },
        None => "oauth".to_string(),
    };
    let token_for_save = parsed_token.clone();
    let name_for_save = user_name.clone();

    let saved = match crate::vkturn::commit_vkturn(&state, move |v| {
        v.auth_mode = auth_mode;
        v.vk_token = Some(token_for_save);
        v.vk_token_verified = true;
        v.vk_user_id = if real_uid > 0 { Some(real_uid) } else { None };
        v.vk_user_name = Some(name_for_save);
        if v.device_id.trim().is_empty() {
            v.device_id = crate::config::generate_uuid_v4();
        }
        Ok(())
    })
    .await
    {
        Ok(c) => c,
        Err(e) => return api_err(e),
    };

    // Если туннель включён (включая ждущий статус auth_required) — автоматически запускаем без лишних кликов.
    if saved.enabled {
        state.vkturn.restart(saved, state.clone()).await;
    }

    api_ok(json!({
        "success": true,
        "user_id": real_uid,
        "user_name": user_name,
        "verified": true,
        "message": "Токен VK сохранён (без лишних запросов к API VK)"
    }))
}

/// POST /api/vkturn/auth/logout — выход из учетной записи VK и очистка токена
pub async fn logout_vkturn_auth(State(state): State<AppState>) -> Response {
    let _update_guard = state.vkturn.config_update_lock.lock().await;

    let saved = match crate::vkturn::commit_vkturn(&state, |v| {
        v.vk_token = None;
        v.vk_user_id = None;
        v.vk_user_name = None;
        v.vk_token_verified = false;
        if v.auth_mode != "manual" && v.auth_mode != "profile_token" {
            v.auth_mode = "oauth".to_string();
        }
        Ok(())
    })
    .await
    {
        Ok(c) => c,
        Err(e) => return api_err(e),
    };

    if saved.enabled && saved.auth_mode != "manual" && saved.auth_mode != "profile_token" {
        state.vkturn.restart(saved, state.clone()).await;
    }

    api_ok(json!({
        "success": true,
        "message": "Вы успешно вышли из учетной записи VK"
    }))
}

#[derive(Deserialize, Default)]
pub struct CheckVkLinksReq {
    pub links: Option<Vec<String>>,
}

pub(crate) fn parse_hash_check_stdout(
    stdout: &str,
    stderr: &str,
    invalid_syntax: Vec<String>,
) -> serde_json::Value {
    let mut valid = Vec::new();
    let mut invalid = invalid_syntax;
    let mut unavailable = Vec::new();

    for line in stdout.lines() {
        let t = line.trim();
        let Some(raw_json) = t.strip_prefix("HASH_CHECK:") else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(raw_json) else {
            continue;
        };
        let masked = v
            .get("hash")
            .and_then(|s| s.as_str())
            .map(mask_call_link)
            .unwrap_or_else(|| "—".into());
        match v.get("status").and_then(|s| s.as_str()).unwrap_or("") {
            "valid" => valid.push(masked),
            "invalid" => invalid.push(masked),
            "unavailable" => unavailable.push(masked),
            _ => {}
        }
    }

    let valid_count = valid.len();
    let invalid_count = invalid.len();
    let unavailable_count = unavailable.len();
    let total = valid_count + invalid_count + unavailable_count;
    let ok = valid_count > 0 && invalid_count == 0 && unavailable_count == 0;

    let message = if total == 0 {
        let err_hint = stderr.lines().find(|l| !l.trim().is_empty()).map(str::trim);
        match err_hint {
            Some(hint) => format!("Не удалось проверить ссылки: {hint}"),
            None => "Ядро не вернуло результатов проверки ссылок".to_string(),
        }
    } else if ok {
        format!("Все ссылки рабочие ({valid_count} из {total})")
    } else {
        let mut parts = vec![format!("Рабочих ссылок: {valid_count} из {total}")];
        if invalid_count > 0 {
            parts.push(format!("нерабочих: {invalid_count}"));
        }
        if unavailable_count > 0 {
            parts.push(format!("недоступно: {unavailable_count}"));
        }
        parts.join(", ")
    };

    json!({
        "success": true,
        "ok": ok,
        "valid_count": valid_count,
        "invalid_count": invalid_count,
        "unavailable_count": unavailable_count,
        "total": total,
        "valid": valid,
        "invalid": invalid,
        "unavailable": unavailable,
        "message": message,
    })
}

pub(crate) fn build_check_links_args(cfg: &crate::config::VkTurnConfig, hashes: &[String]) -> Vec<String> {
    vec![
        "--validate-vk-hashes".into(),
        "-vk".into(),
        hashes.join(","),
        "-fingerprint".into(),
        crate::vkturn::normalize_fingerprint(&cfg.fingerprint).into(),
        "-client-ids".into(),
        crate::vkturn::normalize_client_ids(&cfg.client_ids),
    ]
}

/// POST /api/vkturn/check-links — проверка ссылок на звонки VK через `--validate-vk-hashes`.
pub async fn check_vkturn_links(
    State(state): State<AppState>,
    Json(body): Json<CheckVkLinksReq>,
) -> Response {
    let cfg = state.cfg_snapshot().await.vkturn.clone();
    let raw_links = body.links.unwrap_or_else(|| cfg.links.clone());
    if raw_links.is_empty() {
        return api_err("Нет ссылок для проверки");
    }
    let mut hashes = Vec::new();
    let mut invalid_syntax = Vec::new();
    for l in &raw_links {
        let trimmed = l.trim();
        if trimmed.is_empty() {
            continue;
        }
        match crate::vkturn::parse_call_link(trimmed) {
            Ok(h) => {
                if !hashes.contains(&h) {
                    hashes.push(h);
                }
            }
            Err(_) => invalid_syntax.push(mask_call_link(trimmed)),
        }
    }
    if hashes.is_empty() {
        let total = invalid_syntax.len();
        return api_ok(json!({
            "success": true,
            "ok": false,
            "valid_count": 0,
            "invalid_count": total,
            "unavailable_count": 0,
            "total": total,
            "valid": [],
            "invalid": invalid_syntax,
            "unavailable": [],
            "message": "Ни одна ссылка не прошла проверку формата",
        }));
    }
    if hashes.len() > crate::vkturn::MAX_LINKS {
        return api_err(format!("Можно проверить не больше {} ссылок на звонки", crate::vkturn::MAX_LINKS));
    }
    let arch = crate::updater::current_arch();
    if !crate::vkturn::is_core_arch_supported(arch)
        && !crate::vkturn::VkTurnManager::core_installed()
    {
        return api_err(crate::vkturn::unsupported_arch_message(arch));
    }
    if !crate::vkturn::VkTurnManager::core_installed() {
        return api_err("Ядро csqtt-client не установлено");
    }

    let mut cmd = tokio::process::Command::new(crate::vkturn::CORE_PATH);
    cmd.args(build_check_links_args(&cfg, &hashes))
        .env("CSQTT_EVENTS", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    if !cfg.password.is_empty() {
        cmd.env("CSQTT_PASSWORD", &cfg.password);
    }

    let out = match tokio::time::timeout(std::time::Duration::from_secs(15), cmd.output()).await {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => return api_err(format!("Ошибка запуска проверки ссылок: {e}")),
        Err(_) => return api_err("Таймаут проверки ссылок VK (15 с)"),
    };

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    api_ok(parse_hash_check_stdout(&stdout, &stderr, invalid_syntax))
}

#[cfg(any(unix, test))]
pub(crate) fn build_probe_args(
    cfg: &crate::config::VkTurnConfig,
    hashes: &[String],
    uds_name: &str,
    salt: &str,
) -> Vec<String> {
    let mut probe_cfg = cfg.clone();
    probe_cfg.streams = 5;
    probe_cfg.exact_workers = true;
    probe_cfg.auth_mode = "manual".to_string();
    probe_cfg.vk_auth_mode = "vkcalls".to_string();
    probe_cfg.vk_hash_mode = "manual".to_string();
    let transport = if cfg.turn_transport.eq_ignore_ascii_case("tcp") { "tcp" } else { "udp" };
    crate::vkturn::build_client_args_for_uds_with_transport_and_salt(
        &probe_cfg,
        hashes,
        uds_name,
        transport,
        salt,
    )
}

/// POST /api/vkturn/probe — изолированная проба профиля через реальное ожидание `TUNCONF`/`READY`/`STATS` или ошибки.
pub async fn probe_vkturn(State(state): State<AppState>) -> Response {
    let cfg = state.cfg_snapshot().await.vkturn.clone();
    if cfg.peer.trim().is_empty() || cfg.password.is_empty() {
        return api_err("Укажите адрес сервера и пароль перед проверкой профиля");
    }
    if let Err(e) = crate::vkturn::validate_auth_source(&cfg) {
        return api_err(e);
    }
    if state.vkturn.rt.read().await.pid.is_some() {
        return api_err("Остановите основной VK-туннель перед запуском изолированной пробы (или используйте кнопку «Проверить»)");
    }
    let arch = crate::updater::current_arch();
    if !crate::vkturn::is_core_arch_supported(arch)
        && !crate::vkturn::VkTurnManager::core_installed()
    {
        return api_err(crate::vkturn::unsupported_arch_message(arch));
    }
    if !crate::vkturn::VkTurnManager::core_installed() {
        return api_err("Ядро csqtt-client не установлено");
    }

    #[cfg(unix)]
    {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let is_vk_teams = crate::vkturn::normalize_vk_auth_mode(&cfg.vk_auth_mode) == "vk_teams";
        let is_auto_js = !is_vk_teams && crate::vkturn::normalize_vk_hash_mode(&cfg.vk_hash_mode) == "auto_js";
        let mut temp_call_ids: Vec<String> = Vec::new();
        let hashes = if is_vk_teams || is_auto_js {
            Vec::new()
        } else if let Some(tok) = crate::vkturn::selected_vk_token(&cfg) {
            match crate::vkturn::start_vk_call(&state.http, tok).await {
                Ok((cid, h)) => {
                    temp_call_ids.push(cid);
                    vec![h]
                }
                Err((_, e)) => return api_err(format!("Не удалось создать пробный звонок VK: {e}")),
            }
        } else {
            crate::vkturn::call_hashes(&cfg)
        };

        let salt = crate::auth::random_hex(16);
        let uds_name = format!("xkeen_probe_{}", crate::auth::random_hex(6));
        let args = build_probe_args(&cfg, &hashes, &uds_name, &salt);

        let mut cmd = tokio::process::Command::new(crate::vkturn::CORE_PATH);
        cmd.args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        for (k, v) in crate::vkturn::client_env_with_hashes(&cfg, &hashes, &salt) {
            cmd.env(k, v);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                if let Some(tok) = crate::vkturn::selected_vk_token(&cfg) {
                    crate::vkturn::finish_vk_calls_batch(&state.http, tok, &temp_call_ids).await;
                }
                return api_err(format!("Ошибка запуска пробы профиля: {e}"));
            }
        };

        let mut stdin = child.stdin.take();
        if let Some(si) = stdin.as_mut() {
            if let Some(line) = crate::vkturn::format_vk_js_bootstrap_stdin_line(&cfg) {
                let _ = si.write_all(line.as_bytes()).await;
                let _ = si.flush().await;
            }
        }

        let mut stdout_lines = BufReader::new(child.stdout.take().expect("piped stdout")).lines();
        let mut stderr_lines = BufReader::new(child.stderr.take().expect("piped stderr")).lines();
        let mut rt = crate::vkturn::VkTurnRuntime::default();
        let mut probe_ok = false;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut stdout_done = false;
        let mut stderr_done = false;

        loop {
            if stdout_done && stderr_done {
                break;
            }
            let next_line: Option<(crate::vkturn::StreamSource, Option<String>)> = tokio::select! {
                _ = tokio::time::sleep_until(deadline) => {
                    if rt.last_error.is_none() {
                        rt.last_error = Some("Таймаут изолированной пробы (20 с)".into());
                        rt.error_reason = Some("probe_timeout");
                    }
                    break;
                }
                res = stdout_lines.next_line(), if !stdout_done => {
                    match res {
                        Ok(Some(l)) => Some((crate::vkturn::StreamSource::Stdout, Some(l))),
                        _ => { stdout_done = true; None }
                    }
                }
                res = stderr_lines.next_line(), if !stderr_done => {
                    match res {
                        Ok(Some(l)) => Some((crate::vkturn::StreamSource::Stderr, Some(l))),
                        _ => { stderr_done = true; None }
                    }
                }
            };
            if let Some((src, Some(line))) = next_line {
                let now = std::time::Instant::now();
                let eff = crate::vkturn::apply_log_line_with_source(&mut rt, &line, now, src);
                if matches!(eff, crate::vkturn::LineEffect::TunConfig { .. })
                    || rt.phase == crate::vkturn::VkTurnPhase::Connected
                    || rt.connected_streams > 0
                {
                    probe_ok = true;
                    break;
                }
                if matches!(eff, crate::vkturn::LineEffect::FatalStop)
                    || matches!(
                        rt.phase,
                        crate::vkturn::VkTurnPhase::AuthFailed
                            | crate::vkturn::VkTurnPhase::LinkInvalid
                            | crate::vkturn::VkTurnPhase::CaptchaRequired
                            | crate::vkturn::VkTurnPhase::ServerUnreachable
                            | crate::vkturn::VkTurnPhase::Crashed
                    )
                {
                    break;
                }
            }
        }

        if let Some(mut si) = stdin.take() {
            let _ = si.write_all(b"FINISH_VK_CALLS\nSTOP\n").await;
            let _ = si.flush().await;
        }
        if tokio::time::timeout(std::time::Duration::from_secs(2), child.wait()).await.is_err() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
        if let Some(tok) = crate::vkturn::selected_vk_token(&cfg) {
            crate::vkturn::finish_vk_calls_batch(&state.http, tok, &temp_call_ids).await;
        }

        api_ok(json!({
            "success": true,
            "ok": probe_ok && rt.last_error.is_none(),
            "phase": rt.phase,
            "connected_streams": rt.connected_streams,
            "dtls_ok_streams": rt.dtls_ok_streams,
            "dtls_fallback_streams": rt.dtls_fallback_streams,
            "last_error": rt.last_error,
            "error_reason": rt.error_reason,
        }))
    }
    #[cfg(not(unix))]
    {
        let _ = cfg;
        api_err("Изолированная проба поддерживается только на Unix")
    }
}


// =====================================================================
// Профили, подписки focsq и device_id
// =====================================================================

#[derive(Deserialize, Default)]
pub struct SaveVkTurnProfileReq {
    pub id: Option<String>,
    pub name: Option<String>,
    pub csqtt_link: Option<String>,
    pub peer: Option<String>,
    pub password: Option<String>,
    pub power: Option<u8>,
    pub threads_limit: Option<u8>,
    pub token: Option<String>,
    pub select: Option<bool>,
    pub apply_hashes: Option<bool>,
    pub auto_connect: Option<bool>,
    pub cert_fingerprint: Option<String>,
}

/// Проверяет, можно ли автоматически запустить VK-туннель после сохранения профиля / импорта подписки.
/// Возвращает `(true, None)` при готовности, либо `(false, Some(подсказка))`.
pub(crate) fn evaluate_vkturn_auto_connect(
    cfg: &crate::config::VkTurnConfig,
    core_installed: bool,
) -> (bool, Option<String>) {
    if !core_installed {
        return (
            false,
            Some("Ядро csqtt-client не установлено — установите его во вкладке «Обзор» для запуска туннеля".into()),
        );
    }
    if cfg.peer.trim().is_empty() || crate::vkturn::validate_password(&cfg.password).is_err() {
        return (
            false,
            Some("Для автозапуска не хватает адреса сервера или пароля в активном профиле".into()),
        );
    }
    if crate::vkturn::validate_auth_source(cfg).is_err() {
        return (
            false,
            Some("Для запуска VK-туннеля авторизуйтесь в VK (вкладка «Авторизация VK») или добавьте ссылку на звонок".into()),
        );
    }
    (true, None)
}

/// POST /api/vkturn/profiles — создать или обновить профиль сервера (ручной или из `csqtt://`).
pub async fn save_vkturn_profile(
    State(state): State<AppState>,
    Json(body): Json<SaveVkTurnProfileReq>,
) -> Response {
    let _update_guard = state.vkturn.config_update_lock.lock().await;
    let mut cfg = state.cfg_snapshot().await.vkturn.clone();

    let parsed_link = if let Some(ref raw) = body.csqtt_link {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            None
        } else {
            match crate::vkturn::parse_csqtt_profile(trimmed) {
                Some(p) => Some(p),
                None => return api_err("Не удалось разобрать ссылку csqtt:// — проверьте формат"),
            }
        }
    } else {
        None
    };

    let target_id = body
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let existing_idx = target_id
        .as_deref()
        .and_then(|id| cfg.profiles.iter().position(|p| p.id == id));

    let parsed_link_present = parsed_link.is_some();
    let (peer, password, threads_limit, power, token, sub_uuid, parsed_name, parsed_hashes, cert_fingerprint) =
        if let Some(pl) = parsed_link {
            let tl = body.threads_limit.or(pl.threads_limit);
            let pwr = crate::config::normalize_vkturn_power(
                body.power.or(pl.power).unwrap_or(20),
                tl,
            );
            let fp = match body.cert_fingerprint.as_deref() {
                Some(raw) => match crate::vkturn::validate_server_cert_fingerprint(raw) {
                    Ok(norm) => (!norm.is_empty()).then_some(norm),
                    Err(e) => return api_err(e),
                },
                None => pl.cert_fingerprint,
            };
            (
                pl.peer,
                pl.password,
                tl,
                pwr,
                pl.token,
                pl.sub_uuid,
                pl.name,
                pl.links,
                fp,
            )
        } else {
            let existing = existing_idx.map(|i| &cfg.profiles[i]);
            let raw_peer = body
                .peer
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| existing.map(|p| p.peer.clone()))
                .unwrap_or_default();
            let norm_peer = match crate::vkturn::normalize_peer(&raw_peer) {
                Ok(n) => n,
                Err(e) => return api_err(format!("Некорректный адрес сервера: {e}")),
            };
            let pw = match body.password.as_deref().map(str::trim) {
                Some(s) if !s.is_empty() && s != "******" => s.to_string(),
                _ => existing.map(|p| p.password.clone()).unwrap_or_default(),
            };
            if let Err(e) = crate::vkturn::validate_password(&pw) {
                return api_err(e);
            }
            let tl = body
                .threads_limit
                .or_else(|| existing.and_then(|p| p.threads_limit));
            let base_power = body
                .power
                .or_else(|| existing.map(|p| p.power))
                .unwrap_or(20);
            let pwr = crate::config::normalize_vkturn_power(base_power, tl);
            let tok = match body.token.as_deref().map(str::trim) {
                Some("") => None,
                Some(t) if t == "******" || t.contains("***") || t == "[REDACTED]" => {
                    existing.and_then(|p| p.token.clone())
                }
                Some(t) => Some(t.to_string()),
                None => existing.and_then(|p| p.token.clone()),
            };
            let fp = match body.cert_fingerprint.as_deref() {
                Some(raw) => match crate::vkturn::validate_server_cert_fingerprint(raw) {
                    Ok(norm) => (!norm.is_empty()).then_some(norm),
                    Err(e) => return api_err(e),
                },
                None => existing.and_then(|p| p.cert_fingerprint.clone()),
            };
            (norm_peer, pw, tl, pwr, tok, existing.and_then(|p| p.sub_uuid.clone()), None, Vec::new(), fp)
        };

    let final_name = body
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or(parsed_name)
        .or_else(|| existing_idx.map(|i| cfg.profiles[i].name.clone()))
        .unwrap_or_else(|| peer.clone());

    let profile_id = if let Some(idx) = existing_idx {
        let p = &mut cfg.profiles[idx];
        p.name = final_name;
        p.peer = peer;
        p.password = password;
        p.power = power;
        p.threads_limit = threads_limit;
        p.token = token;
        p.cert_fingerprint = cert_fingerprint;
        if sub_uuid.is_some() {
            p.sub_uuid = sub_uuid;
        }
        p.id.clone()
    } else {
        let id = crate::config::generate_uuid_v4();
        cfg.profiles.push(crate::config::VkTurnProfile {
            id: id.clone(),
            name: final_name,
            peer,
            password,
            power,
            threads_limit,
            token,
            sub_uuid,
            subscription_url: None,
            cert_fingerprint,
        });
        id
    };

    if !parsed_hashes.is_empty() && (body.apply_hashes.unwrap_or(false) || cfg.links.is_empty()) {
        let mut new_links = Vec::new();
        for h in &parsed_hashes {
            if let Ok(norm) = crate::vkturn::normalize_call_link(h) {
                if !new_links.contains(&norm) && new_links.len() < crate::vkturn::MAX_LINKS {
                    new_links.push(norm);
                }
            }
        }
        if !new_links.is_empty() {
            cfg.links = new_links;
            if crate::vkturn::selected_vk_token(&cfg).is_none() && cfg.auth_mode == "oauth" {
                cfg.auth_mode = "manual".to_string();
            }
        }
    }

    let should_select = body.select.unwrap_or(true) || cfg.active_profile_id.is_none();
    if should_select {
        cfg.active_profile_id = Some(profile_id.clone());
    }
    crate::config::sync_vkturn_active_profile_mirror(&mut cfg);

    let want_auto_connect = body
        .auto_connect
        .unwrap_or(parsed_link_present && existing_idx.is_none());
    let mut auto_started = false;
    let mut auto_start_hint: Option<String> = None;
    if want_auto_connect {
        let core_installed = crate::vkturn::VkTurnManager::core_installed();
        let (can_start, hint) = evaluate_vkturn_auto_connect(&cfg, core_installed);
        if can_start {
            cfg.enabled = true;
            auto_started = true;
        } else {
            auto_start_hint = hint;
        }
    }

    let is_active_changed = cfg.active_profile_id.as_deref() == Some(profile_id.as_str());
    let saved_profile = cfg
        .profiles
        .iter()
        .find(|p| p.id == profile_id)
        .map(masked_profile_json);

    let cfg_for_tx = cfg.clone();
    let saved = match crate::vkturn::commit_vkturn(&state, move |v| {
        *v = cfg_for_tx;
        Ok(())
    })
    .await
    {
        Ok(c) => c,
        Err(e) => return api_err(e),
    };

    if saved.enabled && (is_active_changed || auto_started) {
        state.vkturn.restart(saved.clone(), state.clone()).await;
    }

    let message = if auto_started {
        "Профиль VK-туннеля сохранён, подключение запущено".to_string()
    } else if let Some(ref hint) = auto_start_hint {
        format!("Профиль сохранён. {hint}")
    } else {
        "Профиль VK-туннеля сохранён".to_string()
    };

    api_ok(json!({
        "success": true,
        "profile": saved_profile,
        "active_profile_id": saved.active_profile_id,
        "auto_started": auto_started,
        "auto_start_hint": auto_start_hint,
        "message": message
    }))
}

#[derive(Deserialize)]
pub struct SelectVkTurnProfileReq {
    pub id: String,
}

/// POST /api/vkturn/profiles/select — переключить активный профиль.
pub async fn select_vkturn_profile(
    State(state): State<AppState>,
    Json(body): Json<SelectVkTurnProfileReq>,
) -> Response {
    let _update_guard = state.vkturn.config_update_lock.lock().await;
    let id = body.id.trim().to_string();
    if id.is_empty() {
        return api_err("Не указан идентификатор профиля");
    }

    let id_for_tx = id.clone();
    let saved = match crate::vkturn::commit_vkturn(&state, move |v| {
        if !v.profiles.iter().any(|p| p.id == id_for_tx) {
            return Err("Профиль не найден".into());
        }
        v.active_profile_id = Some(id_for_tx);
        crate::config::sync_vkturn_active_profile_mirror(v);
        Ok(())
    })
    .await
    {
        Ok(c) => c,
        Err(e) => return api_err(e),
    };

    if saved.enabled {
        state.vkturn.restart(saved, state.clone()).await;
    }

    api_ok(json!({
        "success": true,
        "active_profile_id": id,
        "message": "Активный профиль VK-туннеля переключён"
    }))
}

/// DELETE /api/vkturn/profiles/{id} — удалить профиль; при необходимости переключить активный или остановить туннель.
pub async fn delete_vkturn_profile(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let _update_guard = state.vkturn.config_update_lock.lock().await;
    let id = id.trim().to_string();
    let mut active_switched = false;
    let mut stopped_no_profiles = false;

    let saved = match crate::vkturn::commit_vkturn(&state, |v| {
        let Some(pos) = v.profiles.iter().position(|p| p.id == id) else {
            return Err("Профиль не найден".into());
        };
        v.profiles.remove(pos);
        let (switched, stopped) = crate::vkturn::reconcile_active_profile_after_removal(v);
        active_switched = switched;
        stopped_no_profiles = stopped;
        Ok(())
    })
    .await
    {
        Ok(c) => c,
        Err(e) => return api_err(e),
    };

    if stopped_no_profiles {
        state.vkturn.stop().await;
        crate::vkturn::evacuate_vkturn_selectors(&state).await;
    } else if active_switched && saved.enabled {
        state.vkturn.restart(saved, state.clone()).await;
    }

    api_ok(json!({
        "success": true,
        "active_switched": active_switched,
        "stopped_no_profiles": stopped_no_profiles,
        "message": if stopped_no_profiles {
            "Последний профиль удалён, VK-туннель остановлен"
        } else if active_switched {
            "Профиль удалён, активный профиль переключён на следующий"
        } else {
            "Профиль удалён"
        }
    }))
}

#[derive(Deserialize)]
pub struct ImportVkTurnSubscriptionReq {
    pub url: String,
    pub auto_apply_hashes: Option<bool>,
    pub auto_connect: Option<bool>,
}

/// POST /api/vkturn/subscriptions/import — ручной импорт подписки `focsq` (через Mihomo -> direct fallback).
pub async fn import_vkturn_subscription(
    State(state): State<AppState>,
    Json(body): Json<ImportVkTurnSubscriptionReq>,
) -> Response {
    let snap = state.cfg_snapshot().await;
    let allow_http = snap.vkturn.allow_insecure_http_sub;
    let proxy_url = snap.mihomo_proxy_url();
    let auto_apply_hashes = body.auto_apply_hashes.unwrap_or(false);
    let want_auto_connect = body.auto_connect.unwrap_or(true);

    // M-10: сетевую загрузку выполняем БЕЗ удержания config_update_lock
    let parsed = match crate::vkturn::fetch_subscription_with_fallback(
        &body.url,
        Some(&proxy_url),
        allow_http,
    )
    .await
    {
        Ok(p) => p,
        Err(e) => return api_err(e),
    };

    let _update_guard = state.vkturn.config_update_lock.lock().await;
    let url_for_tx = body.url.clone();
    let core_installed = crate::vkturn::VkTurnManager::core_installed();
    let mut summary_opt = None;
    let mut auto_started = false;
    let mut auto_start_hint: Option<String> = None;
    let saved = match crate::vkturn::commit_vkturn(&state, |v| {
        let s = crate::vkturn::merge_subscription_into_config(
            v,
            &url_for_tx,
            &parsed,
            auto_apply_hashes,
        );
        if !v.links.is_empty() && crate::vkturn::selected_vk_token(v).is_none() && v.auth_mode == "oauth" {
            v.auth_mode = "manual".to_string();
        }
        if want_auto_connect && !s.stopped_no_profiles {
            let (can_start, hint) = evaluate_vkturn_auto_connect(v, core_installed);
            if can_start {
                v.enabled = true;
                auto_started = true;
            } else {
                auto_start_hint = hint;
            }
        }
        summary_opt = Some(s);
        Ok(())
    })
    .await
    {
        Ok(c) => c,
        Err(e) => return api_err(e),
    };

    let summary = summary_opt.expect("summary set in commit_vkturn");
    if summary.stopped_no_profiles {
        state.vkturn.stop().await;
        crate::vkturn::evacuate_vkturn_selectors(&state).await;
    } else if saved.enabled && (auto_started || summary.active_switched || summary.updated > 0 || summary.hashes_applied) {
        state.vkturn.restart(saved, state.clone()).await;
    }

    let base_msg = format!(
        "Подписка «{}»: добавлено {}, обновлено {}, удалено {}",
        summary.title, summary.added, summary.updated, summary.removed
    );
    let message = if auto_started {
        format!("{base_msg} · VK-туннель запущен")
    } else if let Some(ref hint) = auto_start_hint {
        format!("{base_msg}. {hint}")
    } else {
        base_msg
    };

    api_ok(json!({
        "success": true,
        "summary": summary,
        "auto_started": auto_started,
        "auto_start_hint": auto_start_hint,
        "message": message
    }))
}

/// POST /api/vkturn/subscriptions/{id}/refresh — ручное обновление одной подписки или всех (`id == "all"`).
pub async fn refresh_vkturn_subscription(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let snap = state.cfg_snapshot().await;
    let allow_http = snap.vkturn.allow_insecure_http_sub;
    let proxy_url = snap.mihomo_proxy_url();

    let targets: Vec<crate::config::VkTurnSubscription> = if id.trim().eq_ignore_ascii_case("all") {
        snap.vkturn.subscriptions.clone()
    } else {
        match snap.vkturn.subscriptions.iter().find(|s| s.id == id.trim()) {
            Some(s) => vec![s.clone()],
            None => return api_err("Подписка не найдена"),
        }
    };

    if targets.is_empty() {
        return api_err("Список подписок пуст");
    }

    let mut fetched: Vec<(String, bool, crate::vkturn::ParsedSubscription)> = Vec::new();
    let mut errors: Vec<serde_json::Value> = Vec::new();

    // M-10: сетевые запросы выполняем ДО захвата config_update_lock
    for sub in &targets {
        match crate::vkturn::fetch_subscription_with_fallback(
            &sub.url,
            Some(&proxy_url),
            allow_http,
        )
        .await
        {
            Ok(parsed) => fetched.push((sub.url.clone(), sub.auto_apply_hashes, parsed)),
            Err(e) => errors.push(json!({
                "id": sub.id,
                "title": sub.title,
                "error": e,
            })),
        }
    }

    if fetched.is_empty() {
        let first_err = errors
            .first()
            .and_then(|e| e.get("error"))
            .and_then(|v| v.as_str())
            .unwrap_or("Не удалось обновить подписки");
        return api_err(first_err);
    }

    let _update_guard = state.vkturn.config_update_lock.lock().await;
    let mut summaries: Vec<crate::vkturn::SubscriptionMergeSummary> = Vec::new();
    let saved = match crate::vkturn::commit_vkturn(&state, |v| {
        for (url, auto_apply, parsed) in &fetched {
            let s = crate::vkturn::merge_subscription_into_config(v, url, parsed, *auto_apply);
            summaries.push(s);
        }
        Ok(())
    })
    .await
    {
        Ok(c) => c,
        Err(e) => return api_err(e),
    };

    let stopped_any = summaries.iter().any(|s| s.stopped_no_profiles);
    let needs_restart = summaries
        .iter()
        .any(|s| s.active_switched || s.updated > 0 || s.hashes_applied);
    if stopped_any {
        state.vkturn.stop().await;
        crate::vkturn::evacuate_vkturn_selectors(&state).await;
    } else if saved.enabled && needs_restart {
        state.vkturn.restart(saved, state.clone()).await;
    }

    let total_added: usize = summaries.iter().map(|s| s.added).sum();
    let total_updated: usize = summaries.iter().map(|s| s.updated).sum();
    let total_removed: usize = summaries.iter().map(|s| s.removed).sum();

    api_ok(json!({
        "success": true,
        "summaries": summaries,
        "errors": errors,
        "message": format!(
            "Обновлено подписок: {} (добавлено {}, обновлено {}, удалено {})",
            summaries.len(), total_added, total_updated, total_removed
        )
    }))
}

/// DELETE /api/vkturn/subscriptions/{id} — удалить подписку и все её узлы по правилу №5.
pub async fn delete_vkturn_subscription(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let _update_guard = state.vkturn.config_update_lock.lock().await;
    let id = id.trim().to_string();
    let mut summary_opt = None;

    let saved = match crate::vkturn::commit_vkturn(&state, |v| {
        let s = crate::vkturn::delete_subscription_from_config(v, &id)?;
        summary_opt = Some(s);
        Ok(())
    })
    .await
    {
        Ok(c) => c,
        Err(e) => return api_err(e),
    };

    let summary = summary_opt.expect("summary set in commit_vkturn");
    if summary.stopped_no_profiles {
        state.vkturn.stop().await;
        crate::vkturn::evacuate_vkturn_selectors(&state).await;
    } else if summary.active_switched && saved.enabled {
        state.vkturn.restart(saved, state.clone()).await;
    }

    api_ok(json!({
        "success": true,
        "summary": summary,
        "message": if summary.stopped_no_profiles {
            format!("Подписка и {} узлов удалены, VK-туннель остановлен", summary.removed_nodes)
        } else if summary.active_switched {
            format!("Подписка и {} узлов удалены, активный профиль переключён", summary.removed_nodes)
        } else {
            format!("Подписка и {} узлов удалены", summary.removed_nodes)
        }
    }))
}

/// POST /api/vkturn/device-id/reset — сгенерировать новый UUID v4 `device_id`.
pub async fn reset_vkturn_device_id(State(state): State<AppState>) -> Response {
    let _update_guard = state.vkturn.config_update_lock.lock().await;
    let new_id = crate::config::generate_uuid_v4();
    let id_for_tx = new_id.clone();

    let saved = match crate::vkturn::commit_vkturn(&state, move |v| {
        v.device_id = id_for_tx;
        Ok(())
    })
    .await
    {
        Ok(c) => c,
        Err(e) => return api_err(e),
    };

    if saved.enabled && crate::vkturn::normalize_vk_auth_mode(&saved.vk_auth_mode) == "auto_js" {
        state.vkturn.restart(saved, state.clone()).await;
    }

    api_ok(json!({
        "success": true,
        "device_id": new_id,
        "message": "Идентификатор устройства (device_id) обновлён"
    }))
}

async fn probe_turn_ip_rtt(ip: &str) -> Option<u64> {
    use std::net::SocketAddr;
    use std::time::{Duration, Instant};

    let Ok(ip_addr) = ip.parse::<std::net::IpAddr>() else {
        return None;
    };
    let target = SocketAddr::new(ip_addr, 19302);
    if let Ok(sock) = tokio::net::UdpSocket::bind("0.0.0.0:0").await {
        // RFC 5389 STUN Binding Request (20 bytes)
        let mut stun_req = [0u8; 20];
        stun_req[0] = 0x00;
        stun_req[1] = 0x01;
        stun_req[4..8].copy_from_slice(&[0x21, 0x12, 0xa4, 0x42]);
        let mut txid = [0u8; 12];
        let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut txid);
        stun_req[8..20].copy_from_slice(&txid);
        let started = Instant::now();
        if sock.send_to(&stun_req, target).await.is_ok() {
            let mut buf = [0u8; 256];
            if let Ok(Ok((n, src))) =
                tokio::time::timeout(Duration::from_millis(900), sock.recv_from(&mut buf)).await
            {
                if src == target && n >= 20 && buf[8..20] == txid {
                    return Some(started.elapsed().as_millis().max(1) as u64);
                }
            }
        }
    }
    let started = Instant::now();
    if let Ok(Ok(_)) =
        tokio::time::timeout(Duration::from_millis(800), tokio::net::TcpStream::connect(target))
            .await
    {
        return Some(started.elapsed().as_millis().max(1) as u64);
    }
    None
}

/// POST /api/vkturn/test-subnets — быстрый замер RTT по 1–2 IP из каждой подсети TURN_SUBNETS.
pub async fn test_vkturn_subnets(State(_state): State<AppState>) -> Response {
    let mut handles = Vec::with_capacity(crate::vkturn::TURN_SUBNETS.len());
    for spec in crate::vkturn::TURN_SUBNETS {
        handles.push(tokio::spawn(async move {
            let mut best_rtt: Option<u64> = None;
            let mut tested_ip = spec.ips.first().copied().unwrap_or("").to_string();
            for &ip in spec.ips.iter().take(2) {
                if let Some(rtt) = probe_turn_ip_rtt(ip).await {
                    if best_rtt.is_none_or(|b| rtt < b) {
                        best_rtt = Some(rtt);
                        tested_ip = ip.to_string();
                    }
                }
            }
            (spec.id, spec.title, spec.cidr, tested_ip, best_rtt)
        }));
    }

    let mut results = Vec::new();
    let mut best_subnet_id: Option<&'static str> = None;
    let mut best_overall_rtt = u64::MAX;

    for h in handles {
        if let Ok((id, title, cidr, tested_ip, rtt_ms)) = h.await {
            if let Some(rtt) = rtt_ms {
                if rtt < best_overall_rtt {
                    best_overall_rtt = rtt;
                    best_subnet_id = Some(id);
                }
            }
            results.push(json!({
                "id": id,
                "title": title,
                "cidr": cidr,
                "tested_ip": tested_ip,
                "ok": rtt_ms.is_some(),
                "rtt_ms": rtt_ms,
            }));
        }
    }

    api_ok(json!({
        "success": true,
        "best_subnet_id": best_subnet_id,
        "results": results,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regression_task7_evaluate_vkturn_auto_connect_checks_core_and_auth() {
        let mut cfg = crate::config::VkTurnConfig {
            peer: "185.10.20.30:46000".into(),
            password: "secret123456".into(),
            auth_mode: "manual".into(),
            links: vec!["https://vk.com/call/join/ABCDEF123456".into()],
            ..Default::default()
        };

        let (ok, hint) = evaluate_vkturn_auto_connect(&cfg, false);
        assert!(!ok);
        assert!(hint.unwrap_or_default().contains("Ядро"));

        let (ok, hint) = evaluate_vkturn_auto_connect(&cfg, true);
        assert!(ok, "valid peer+password+links with core installed must auto-start");
        assert!(hint.is_none());

        // Without links and without VK token -> cannot auto-start, returns hint
        cfg.links.clear();
        cfg.auth_mode = "oauth".into();
        cfg.vk_token = None;
        cfg.vk_auth_mode = "vkcalls".into();
        let (ok, hint) = evaluate_vkturn_auto_connect(&cfg, true);
        assert!(!ok);
        assert!(hint.unwrap_or_default().contains("VK"));

        // With VK token -> can auto-start
        cfg.vk_token = Some("vk1.a.test_token_1234567890".into());
        let (ok, hint) = evaluate_vkturn_auto_connect(&cfg, true);
        assert!(ok);
        assert!(hint.is_none());

        // With auto_js without bootstrap/token -> cannot auto-start
        cfg.vk_token = None;
        cfg.vk_auth_mode = "auto_js".into();
        cfg.vk_hash_mode = "auto_js".into();
        let (ok, hint) = evaluate_vkturn_auto_connect(&cfg, true);
        assert!(!ok);
        assert!(hint.is_some());

        // With auto_js + vk_js_bootstrap -> can auto-start
        cfg.vk_js_bootstrap = "VK_JS_BOOTSTRAP:test".into();
        let (ok, hint) = evaluate_vkturn_auto_connect(&cfg, true);
        assert!(ok);
        assert!(hint.is_none());
    }

    #[test]
    fn regression_atomicity_11_save_vkturn_patch_preserves_unrelated_fields() {
        let mut cfg = crate::config::VkTurnConfig {
            peer: "185.10.20.30:46000".into(),
            password: "secret123456".into(),
            turn_subnet: "vk_main".into(),
            idle_auto_scale: false,
            ..Default::default()
        };
        let req = SaveVkTurnConfigReq {
            idle_auto_scale: Some(true),
            ..Default::default()
        };
        apply_save_vkturn_config_patch(&mut cfg, &req).expect("patch must succeed");
        assert!(cfg.idle_auto_scale);
        assert_eq!(cfg.peer, "185.10.20.30:46000");
        assert_eq!(cfg.turn_subnet, "vk_main");
    }

    #[test]
    fn regression_bug_120_vkturn_status_masks_subscription_urls() {
        let prof = crate::config::VkTurnProfile {
            id: "p1".into(),
            name: "Main".into(),
            peer: "1.2.3.4:46000".into(),
            password: "pw".into(),
            power: 10,
            threads_limit: None,
            token: Some("tok".into()),
            sub_uuid: None,
            subscription_url: Some("https://sub.example.com/secret-token-123".into()),
            cert_fingerprint: None,
        };
        let pj = masked_profile_json(&prof);
        assert_eq!(pj["subscription_url"], "******");
        assert!(!pj.to_string().contains("secret-token-123"));

        let sub = crate::config::VkTurnSubscription {
            id: "s1".into(),
            url: "https://sub.example.com/another-secret".into(),
            title: "Sub".into(),
            last_updated: None,
            node_count: 3,
            auto_apply_hashes: false,
        };
        let sj = masked_subscription_json(&sub);
        assert_eq!(sj["url"], "******");
        assert!(!sj.to_string().contains("another-secret"));
    }
}
