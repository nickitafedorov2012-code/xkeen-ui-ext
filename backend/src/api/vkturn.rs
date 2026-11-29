use axum::extract::State;
use axum::response::{Json, Response};
use serde::Deserialize;
use serde_json::json;

use super::{api_err, api_ok, is_secret_mask};
use crate::AppState;

// =====================================================================
// VK-туннель (ядро csqtt)
// =====================================================================

/// Ссылка для показа в панели без полного хеша звонка (по нему любой может зайти в звонок).
fn mask_call_link(link: &str) -> String {
    match crate::vkturn::parse_call_link(link) {
        Ok(h) => format!("https://vk.com/call/join/{}…", h.chars().take(4).collect::<String>()),
        Err(_) => "—".into(),
    }
}

/// GET /api/vkturn/status
pub async fn get_vkturn_status(State(state): State<AppState>) -> Response {
    let cfg = state.cfg_snapshot().await;
    let rt = state.vkturn.rt.read().await;
    let installed = crate::vkturn::VkTurnManager::core_installed();
    let core_update_required = installed && state.vkturn.core_update_required();
    let v = &cfg.vkturn;

    let status_phase = if !installed {
        crate::vkturn::VkTurnPhase::NotInstalled
    } else if !v.enabled {
        crate::vkturn::VkTurnPhase::Disabled
    } else {
        rt.phase
    };

    api_ok(json!({
        "installed": installed,
        "core_version": if !installed {
            ""
        } else if core_update_required {
            "legacy"
        } else {
            crate::vkturn::CORE_TAG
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
        "has_profile_token": v.profile_token.as_ref().map(|t| !t.trim().is_empty()).unwrap_or(false),
        "vk_token": v.vk_token.as_ref().map(|t| crate::vkturn::mask_vk_token(t)),
        "vk_user_id": v.vk_user_id,
        "vk_user_name": v.vk_user_name,
        "vk_token_verified": v.vk_token_verified,
        "vk_auth_mode": v.vk_auth_mode,
        "vk_hash_mode": v.vk_hash_mode,
        "srtp_mode": v.srtp_mode,
        "obfs_mode": v.obfs_mode,
        "fingerprint": v.fingerprint,
        "client_ids": v.client_ids,
        "gooby_enabled": v.gooby_enabled,
        "gooby_strategy": v.gooby_strategy,
        "turn_subnet": v.turn_subnet,
        "custom_turn_ips": v.custom_turn_ips,
        "server_cert_fingerprint": v.server_cert_fingerprint,
        "server_cert_fingerprint_supported": false,
        "has_vk_js_bootstrap": !v.vk_js_bootstrap.trim().is_empty(),
        "generation_id": v.generation_id,
        "target_workers": rt.target_workers,
        "startup_progress": rt.startup_progress,
        "network_suspect": rt.network_suspect,
        "gooby_active": rt.gooby_active,
        "gooby_active_strategy": rt.gooby_strategy,
        "traffic_tx_bps": rt.traffic_tx_bps,
        "traffic_rx_bps": rt.traffic_rx_bps,
        "turn_subnets": crate::vkturn::TURN_SUBNETS.iter().map(|s| json!({
            "id": s.id,
            "title": s.title,
            "cidr": s.cidr,
            "count": s.count,
        })).collect::<Vec<_>>(),
    }))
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
    let mut new_cfg = state.config.read().await.vkturn.clone();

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
            new_cfg.profile_token = profile.token;
            new_cfg.streams = profile.power.unwrap_or(0);
        } else {
            match crate::vkturn::normalize_peer(p_trim) {
                Ok(n) => new_cfg.peer = n,
                Err(e) => return api_err(format!("Некорректный адрес сервера VPS: {e}")),
            }
        }
    }
    if let Some(ref pw) = body.password {
        let pw = pw.trim();
        if !pw.is_empty() && pw != "******" {
            new_cfg.password = pw.to_string();
        }
    }
    let had_links_in_req = body.links.as_ref().map_or(false, |l| !l.is_empty());
    if let Some(links) = body.links {
        let mut out: Vec<String> = Vec::new();
        for (idx, l) in links.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).enumerate() {
            match crate::vkturn::normalize_call_link(l) {
                Ok(n) => {
                    if !out.contains(&n) {
                        out.push(n)
                    }
                }
                Err(e) => return api_err(format!("Ссылка №{} некорректна: {e}", idx + 1)),
            }
        }
        new_cfg.links = out;
    }
    if let Some(ref primary) = body.primary_link {
        match crate::vkturn::with_primary_link(&new_cfg.links, primary) {
            Ok(l) => new_cfg.links = l,
            Err(e) => return api_err(e),
        }
    }
    if let Some(idx) = body.remove_link_index {
        if idx >= new_cfg.links.len() {
            return api_err("Указанная ссылка на звонок не найдена");
        }
        new_cfg.links.remove(idx);
    }
    if let Some(ref extra) = body.append_link {
        let extra = extra.trim();
        if !extra.is_empty() {
            match crate::vkturn::normalize_call_link(extra) {
                Ok(n) => {
                    if !new_cfg.links.contains(&n) {
                        new_cfg.links.push(n);
                    }
                }
                Err(e) => return api_err(format!("Ссылка некорректна: {e}")),
            }
        }
    }
    if let Some(s) = body.streams {
        if s != 0 && !(3..=100).contains(&s) {
            return api_err("Число потоков должно находиться в диапазоне 3–100 (или 0 для автовыбора)");
        }
        new_cfg.streams = s;
    }
    if let Some(ref tr) = body.turn_transport {
        match crate::vkturn::normalize_turn_transport(tr) {
            Ok(norm) => new_cfg.turn_transport = norm.to_string(),
            Err(e) => return api_err(e),
        }
    }
    if let Some(ref am) = body.auth_mode {
        match crate::vkturn::parse_auth_mode(am) {
            Ok(norm) => new_cfg.auth_mode = norm.to_string(),
            Err(e) => return api_err(e),
        }
    } else if !new_cfg.links.is_empty() && crate::vkturn::selected_vk_token(&new_cfg).is_none() && new_cfg.auth_mode == "oauth" {
        // Если явно переданы ручные ссылки без токена VK и без указания auth_mode —
        // считаем режим ручным, но при явном auth_mode="oauth" требуем токен.
        if had_links_in_req {
            new_cfg.auth_mode = "manual".to_string();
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
            return api_err("Некорректный токен профиля");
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
    if let Some(ref mode) = body.vk_auth_mode {
        match crate::vkturn::parse_vk_auth_mode(mode) {
            Ok(norm) => new_cfg.vk_auth_mode = norm.to_string(),
            Err(e) => return api_err(e),
        }
    }
    if let Some(ref hm) = body.vk_hash_mode {
        match crate::vkturn::parse_vk_hash_mode(hm) {
            Ok(norm) => new_cfg.vk_hash_mode = norm.to_string(),
            Err(e) => return api_err(e),
        }
    }
    if let Some(ref sm) = body.srtp_mode {
        match crate::vkturn::parse_srtp_mode(sm) {
            Ok(norm) => new_cfg.srtp_mode = norm.to_string(),
            Err(e) => return api_err(e),
        }
    }
    if let Some(ref om) = body.obfs_mode {
        match crate::vkturn::parse_obfs_mode(om) {
            Ok(norm) => new_cfg.obfs_mode = norm.to_string(),
            Err(e) => return api_err(e),
        }
    }
    if let Some(ref fp) = body.fingerprint {
        match crate::vkturn::parse_fingerprint(fp) {
            Ok(norm) => new_cfg.fingerprint = norm.to_string(),
            Err(e) => return api_err(e),
        }
    }
    if let Some(ref cids) = body.client_ids {
        match crate::vkturn::validate_client_ids(cids) {
            Ok(valid) => new_cfg.client_ids = valid,
            Err(e) => return api_err(e),
        }
    }
    if let Some(ge) = body.gooby_enabled {
        new_cfg.gooby_enabled = ge;
    }
    if let Some(ref gs) = body.gooby_strategy {
        match crate::vkturn::parse_gooby_strategy(gs) {
            Ok(norm) => new_cfg.gooby_strategy = norm.to_string(),
            Err(e) => return api_err(e),
        }
    }
    if let Some(ref sub) = body.turn_subnet {
        let trimmed = sub.trim();
        if trimmed.is_empty() {
            new_cfg.turn_subnet.clear();
        } else if let Some(spec) = crate::vkturn::find_turn_subnet(trimmed) {
            new_cfg.turn_subnet = spec.id.to_string();
        } else {
            return api_err(format!("Неизвестная подсеть TURN: {trimmed}"));
        }
    }
    if let Some(ref ips) = body.custom_turn_ips {
        match crate::vkturn::validate_custom_turn_ips(ips) {
            Ok(norm) => new_cfg.custom_turn_ips = norm,
            Err(e) => return api_err(e),
        }
    }
    if let Some(ref cert_fp) = body.server_cert_fingerprint {
        match crate::vkturn::validate_server_cert_fingerprint(cert_fp) {
            Ok(norm) => new_cfg.server_cert_fingerprint = norm,
            Err(e) => return api_err(e),
        }
    }
    if let Some(ref boot) = body.vk_js_bootstrap {
        let b = boot.trim();
        if b.is_empty() {
            new_cfg.vk_js_bootstrap.clear();
        } else if !is_secret_mask(b, false) {
            if b.len() > 16384 || b.chars().any(|c| c.is_control()) {
                return api_err("Некорректный формат vk_js_bootstrap");
            }
            new_cfg.vk_js_bootstrap = b.to_string();
            if crate::vkturn::format_vk_js_bootstrap_stdin_line(&new_cfg).is_none() {
                return api_err("Некорректный формат vk_js_bootstrap (ожидается VK_JS_BOOTSTRAP:..., JSON с token или токен VK)");
            }
        }
    }
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    new_cfg.generation_id = crate::vkturn::next_generation_id(now_secs, new_cfg.generation_id);
    if new_cfg.links.len() > crate::vkturn::MAX_LINKS {
        return api_err(format!("Можно указать не больше {} ссылок на звонки", crate::vkturn::MAX_LINKS));
    }
    if !new_cfg.password.is_empty() {
        if let Err(e) = crate::vkturn::validate_password(&new_cfg.password) {
            return api_err(e);
        }
    }
    if new_cfg.enabled {
        if new_cfg.peer.is_empty() {
            return api_err("Укажите адрес сервера VPS (IP или домен)");
        }
        if let Err(e) = crate::vkturn::validate_password(&new_cfg.password) {
            return api_err(e);
        }
        if let Err(e) = crate::vkturn::validate_auth_source(&new_cfg) {
            return api_err(e);
        }
    }

    let cfg_for_tx = new_cfg.clone();
    let saved = match crate::vkturn::commit_vkturn(&state, move |v| {
        *v = cfg_for_tx;
        Ok(())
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
        "restart" => {
            let cfg = state.config.read().await.vkturn.clone();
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
                v.vk_hash_mode = "auto".to_string();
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
                        // Если туннель уже включён и ждал ядро — запускаем его сразу.
                        let cfg = st.config.read().await.vkturn.clone();
                        if cfg.enabled {
                            st.vkturn.restart(cfg, st.clone()).await;
                        }
                    }
                    st.vkturn.finish_install(&result);
                });
            }
            api_ok(json!({
                "success": true,
                "started": true,
                "message": "Скачиваю компонент VK-туннеля"
            }))
        }
        "test" => {
            let cfg = state.config.read().await.clone();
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

/// POST /api/vkturn/auth/save — сохранение токена VK и информации о пользователе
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

    let (parsed_token, parsed_uid) = match crate::vkturn::parse_vk_redirect_hash(input_raw) {
        Ok((t, u)) => (t, u),
        Err(e) => return api_err(format!("Ошибка разбора данных авторизации: {e}")),
    };

    let target_uid = body.user_id.or(parsed_uid);

    // Запрос профиля пользователя через VK API
    let (real_uid, user_name, verified) = match crate::vkturn::fetch_vk_user_profile(&state.http, &parsed_token, target_uid).await {
        Ok((uid, name)) => (uid, name, true),
        Err(crate::vkturn::VkProfileError::Rejected) => return api_err("VK отклонил токен. Проверьте авторизацию аккаунта."),
        Err(crate::vkturn::VkProfileError::Unavailable) => {
            if state.config.read().await.vkturn.vk_token.as_deref().is_some_and(|t| !t.trim().is_empty()) {
                return api_err("Не удалось проверить новый токен VK. Текущий аккаунт сохранён; попробуйте позже.");
            }
            let uid = target_uid.unwrap_or(0);
            (uid, if uid == 0 { "Профиль VK не проверен".to_string() } else { format!("Пользователь VK {uid}") }, false)
        }
    };

    let auth_mode = body.auth_mode.unwrap_or_else(|| "oauth".to_string());
    let token_for_save = parsed_token.clone();
    let name_for_save = user_name.clone();

    let saved = match crate::vkturn::commit_vkturn(&state, move |v| {
        if v.auth_mode != "manual" && v.auth_mode != "profile_token" {
            v.auth_mode = auth_mode;
        }
        v.vk_token = Some(token_for_save);
        v.vk_token_verified = verified;
        v.vk_user_id = if real_uid > 0 { Some(real_uid) } else { None };
        v.vk_user_name = Some(name_for_save);
        Ok(())
    })
    .await
    {
        Ok(c) => c,
        Err(e) => return api_err(e),
    };

    if saved.enabled && verified && saved.auth_mode != "manual" && saved.auth_mode != "profile_token" {
        state.vkturn.restart(saved, state.clone()).await;
    }

    api_ok(json!({
        "success": true,
        "user_id": real_uid,
        "user_name": user_name,
        "verified": verified,
        "message": if verified { "Учётная запись VK проверена и подключена" } else { "Токен сохранён, но VK недоступен: проверить аккаунт пока не удалось" }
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

pub(crate) fn build_probe_args(
    cfg: &crate::config::VkTurnConfig,
    hashes: &[String],
    uds_name: &str,
    salt: &str,
) -> Vec<String> {
    let mut probe_cfg = cfg.clone();
    probe_cfg.streams = 3;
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
    if !crate::vkturn::VkTurnManager::core_installed() {
        return api_err("Ядро csqtt-client не установлено");
    }

    #[cfg(unix)]
    {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let is_auto_js = crate::vkturn::normalize_vk_hash_mode(&cfg.vk_hash_mode) == "auto_js";
        let mut temp_call_ids: Vec<String> = Vec::new();
        let hashes = if is_auto_js {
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
