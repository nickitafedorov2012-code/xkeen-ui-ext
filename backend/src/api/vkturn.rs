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
    let cfg = state.config.read().await.clone();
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
    if let Some(am) = body.auth_mode {
        new_cfg.auth_mode = am;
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
        new_cfg.vk_auth_mode = crate::vkturn::normalize_vk_auth_mode(mode).to_string();
    }
    if let Some(ref hm) = body.vk_hash_mode {
        new_cfg.vk_hash_mode = crate::vkturn::normalize_vk_hash_mode(hm).to_string();
    }
    if let Some(ref sm) = body.srtp_mode {
        new_cfg.srtp_mode = crate::vkturn::normalize_srtp_mode(sm).to_string();
    }
    if let Some(ref om) = body.obfs_mode {
        new_cfg.obfs_mode = crate::vkturn::normalize_obfs_mode(om).to_string();
    }
    if let Some(ref fp) = body.fingerprint {
        new_cfg.fingerprint = crate::vkturn::normalize_fingerprint(fp).to_string();
    }
    if let Some(ref cids) = body.client_ids {
        let valid: Vec<String> = cids
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .collect();
        new_cfg.client_ids = valid;
    }
    if let Some(ge) = body.gooby_enabled {
        new_cfg.gooby_enabled = ge;
    }
    if let Some(ref gs) = body.gooby_strategy {
        new_cfg.gooby_strategy = crate::vkturn::normalize_gooby_strategy(gs).to_string();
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

/// POST /api/vkturn/check-links — проверка ссылок на звонки VK через `--validate-vk-hashes`.
pub async fn check_vkturn_links(
    State(state): State<AppState>,
    Json(body): Json<CheckVkLinksReq>,
) -> Response {
    let cfg = state.config.read().await.vkturn.clone();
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
        return api_ok(json!({
            "success": true,
            "ok": false,
            "valid": [],
            "invalid": invalid_syntax,
            "message": "Ни одна ссылка не прошла проверку формата",
        }));
    }
    if !crate::vkturn::VkTurnManager::core_installed() {
        return api_err("Ядро csqtt-client не установлено");
    }

    let mut cmd = tokio::process::Command::new(crate::vkturn::CORE_PATH);
    cmd.arg("--validate-vk-hashes")
        .arg("-fingerprint")
        .arg(crate::vkturn::normalize_fingerprint(&cfg.fingerprint))
        .arg("-client-ids")
        .arg(crate::vkturn::normalize_client_ids(&cfg.client_ids))
        .env("CSQTT_EVENTS", "1")
        .env("CSQTT_VK_HASHES", hashes.join(","))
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
    let mut valid = Vec::new();
    let mut invalid = invalid_syntax;
    for line in stdout.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("VALID|") {
            valid.push(mask_call_link(rest));
        } else if let Some(rest) = t.strip_prefix("INVALID|") {
            invalid.push(mask_call_link(rest));
        }
    }
    if valid.is_empty() && invalid.is_empty() && out.status.success() {
        valid = hashes.iter().map(|h| mask_call_link(h)).collect();
    }

    api_ok(json!({
        "success": true,
        "ok": !valid.is_empty() && invalid.is_empty(),
        "valid_count": valid.len(),
        "invalid_count": invalid.len(),
        "valid": valid,
        "invalid": invalid,
    }))
}

/// POST /api/vkturn/probe — изолированная проба профиля через socketpair + `FINISH_VK_CALLS\nSTOP\n`.
pub async fn probe_vkturn(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.vkturn.clone();
    if cfg.peer.trim().is_empty() || cfg.password.is_empty() {
        return api_err("Укажите адрес сервера и пароль перед проверкой профиля");
    }
    if !crate::vkturn::VkTurnManager::core_installed() {
        return api_err("Ядро csqtt-client не установлено");
    }

    #[cfg(unix)]
    {
        use tokio::io::AsyncWriteExt;
        let Ok((_probe_sock, _peer_sock)) = tokio::net::UnixStream::pair() else {
            return api_err("Не удалось создать socketpair для изолированной пробы");
        };
        let hashes = crate::vkturn::call_hashes(&cfg);
        let salt = crate::auth::random_hex(16);
        let uds_name = format!("xkeen_probe_{}", crate::auth::random_hex(6));
        let mut args = crate::vkturn::build_client_args(&cfg);
        if let Some(pos) = args.iter().position(|a| a == "-tun-uds") {
            if pos + 1 < args.len() {
                args[pos + 1] = uds_name;
            }
        }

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
            Err(e) => return api_err(format!("Ошибка запуска пробы профиля: {e}")),
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(b"FINISH_VK_CALLS\nSTOP\n").await;
            let _ = stdin.flush().await;
        }
        let output = match tokio::time::timeout(std::time::Duration::from_secs(20), child.wait_with_output()).await {
            Ok(Ok(o)) => o,
            Ok(Err(e)) => return api_err(format!("Ошибка выполнения пробы: {e}")),
            Err(_) => return api_err("Таймаут изолированной пробы (20 с)"),
        };

        let mut rt = crate::vkturn::VkTurnRuntime::default();
        let now = std::time::Instant::now();
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            crate::vkturn::apply_log_line_with_source(&mut rt, line, now, crate::vkturn::StreamSource::Stdout);
        }
        for line in String::from_utf8_lossy(&output.stderr).lines() {
            crate::vkturn::apply_log_line_with_source(&mut rt, line, now, crate::vkturn::StreamSource::Stderr);
        }

        api_ok(json!({
            "success": true,
            "ok": output.status.success() && rt.last_error.is_none(),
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
        api_err("Изолированная проба с socketpair поддерживается только на Unix")
    }
}
