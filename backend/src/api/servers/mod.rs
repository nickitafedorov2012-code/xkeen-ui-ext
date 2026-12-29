pub mod subscriptions;
pub use subscriptions::*;

use axum::extract::State;
use axum::response::{IntoResponse, Json, Response};
use serde::Deserialize;
use serde_json::json;

use super::{api_err, api_err_bad_request, api_ok, reapply_canary_routing};
use crate::{config, failover, log_e, log_i, log_w, mihomo, rci, transaction::ConfigTx, AppState};
/// GET /api/servers — карточки серверов.
pub async fn get_servers(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    match mihomo::get_servers(&state.http, &cfg, &cfg.failover.priority_chain).await {
        Ok(servers) => {
            let flow_server = cfg.flow_server.clone();
            let list: Vec<serde_json::Value> = servers
                .iter()
                .map(|s| {
                    let flow_status = mihomo::eval_flow_status(&s.id, &s.name);
                    let is_google_ai = flow_server
                        .as_ref()
                        .map_or(s.is_active, |fs| fs == &s.id);
                    let custom_alias = cfg.server_aliases.get(&s.id).cloned();
                    let is_whitelist = crate::failover::is_whitelist_server_full(&s.name, &s.id, s.provider.as_deref(), &cfg);
                    // PING-AUTO: живой замер из кэша панели важнее протухшей истории
                    // healthcheck-а mihomo (обновляется лишь раз в ~5 минут), но для пустых
                    // пулов (COMPATIBLE / 0 серверов) всегда оставляем -1.
                    let ping_ms = if s.host == mihomo::NO_SERVERS_HOST_LABEL {
                        -1
                    } else {
                        mihomo::cached_ping(&s.id).unwrap_or(s.ping_ms)
                    };
                    json!({
                        "id": s.id, "name": s.name, "protocol": s.protocol,
                        "host": s.host, "port": s.port,
                        "resolved_ip": s.resolved_ip,
                        "is_active": s.is_active,
                        "is_pool_selected": s.is_pool_selected,
                        "is_priority": s.is_priority,
                        "is_google_ai": is_google_ai,
                        "flow_status": flow_status,
                        "ping_ms": ping_ms,
                        "provider": s.provider,
                        "provider_name": s.provider_name,
                        "is_pool": s.is_pool,
                        "custom_alias": custom_alias,
                        "is_whitelist": is_whitelist,
                    })
                })
                .collect();
            api_ok(json!({
                "servers": list,
                "server_aliases": cfg.server_aliases,
                "whitelist_servers": cfg.whitelist_servers,
                "normal_servers": cfg.normal_servers,
                "whitelist_providers": cfg.whitelist_providers,
            }))
        }
        Err(e) => api_err(e),
    }
}

#[derive(Deserialize)]
pub struct ServerAliasReq {
    pub server_id: String,
    #[serde(default)]
    pub alias: String,
}

/// POST /api/servers/alias — задать или сбросить пользовательское имя (alias) сервера
pub async fn set_server_alias(
    State(state): State<AppState>,
    Json(req): Json<ServerAliasReq>,
) -> Response {
    let aliases = match state
        .update_config(|cfg| {
            let alias_trimmed = req.alias.trim();
            if alias_trimmed.is_empty() {
                cfg.server_aliases.remove(&req.server_id);
            } else {
                cfg.server_aliases.insert(req.server_id.clone(), alias_trimmed.to_string());
            }
            cfg.server_aliases.clone()
        })
        .await
    {
        Ok((_, aliases)) => aliases,
        Err(e) => return api_err(format!("Ошибка сохранения алиаса сервера: {e}")),
    };
    log_i!("Алиас сервера '{}' установлен в '{}'", req.server_id, req.alias.trim());
    api_ok(json!({ "server_aliases": aliases }))
}

#[derive(Deserialize)]
pub struct ServerWhitelistReq {
    #[serde(default)]
    pub server_id: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub servers: Option<Vec<String>>,
    /// Добавить серверы к существующему списку без перезаписи (баг 98)
    #[serde(default)]
    pub add_servers: Option<Vec<String>>,
    /// Явно отметить сервер обычным (баг 99)
    #[serde(default)]
    pub normal: Option<bool>,
}

/// Объединение списка серверов БС без дубликатов и потери существующих пометок (баг 98).
pub fn merge_whitelist_servers(existing: &[String], add: &[String]) -> Vec<String> {
    let mut out = existing.to_vec();
    for item in add {
        let trimmed = item.trim();
        if !trimmed.is_empty() && !out.iter().any(|s| s == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

/// Объединение списка подписок БС без дубликатов (регистронезависимо) и потери существующих (баг 98).
pub fn merge_whitelist_providers(existing: &[String], add: &[String]) -> Vec<String> {
    let mut out = existing.to_vec();
    for item in add {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_lowercase();
        if !out.iter().any(|p| p.trim().to_lowercase() == lower) {
            out.push(trimmed.to_string());
        }
    }
    out
}

/// Синхронизация режима белых списков.
/// Обновляет статус активности телеметрии (traffic::set_whitelist_active).
/// Если включен режим следования за failover (follow_failover) и Whitelist включен,
/// переключает селекторную группу '🛡️ Whitelist' в ядре Mihomo на актуальный узел без перезапуска даэмона.
/// ПОЛНОСТЬЮ ОТВЯЗАНО ОТ GAMING MODE: не мутирует cfg.gaming и не затирает игровые устройства!
/// X-01: Единый критерий активности режима белых списков.
/// Раньше GET /api/status и sync_whitelist_mode_tunnel использовали РАЗНЫЕ критерии,
/// из-за чего флаг WHITELIST_ACTIVE флаппировал и канал на графике прыгал БС↔VPS.
pub fn compute_whitelist_mode_active(
    cfg: &crate::config::AppConfig,
    active_id: &str,
    active_name: &str,
    active_provider: Option<&str>,
) -> bool {
    if cfg.whitelist.enabled {
        return true;
    }
    crate::failover::is_whitelist_server_full(active_name, active_id, active_provider, cfg)
}

pub async fn sync_whitelist_mode_tunnel(state: &AppState, target_server_id: &str) -> Result<(), String> {
    let cfg = state.config.read().await.clone();
    let mut target_name = target_server_id.to_string();
    let mut target_provider: Option<String> = None;
    if !target_server_id.is_empty() {
        if let Ok(servers) = mihomo::get_servers(&state.http, &cfg, &cfg.failover.priority_chain).await {
            if let Some(s) = servers.iter().find(|srv| srv.id == target_server_id) {
                target_name = s.name.clone();
                target_provider = s.provider.clone();
            }
        }
    }
    let prov_ref = target_provider.as_deref().filter(|p| !p.is_empty());
    let is_whitelist = compute_whitelist_mode_active(&cfg, target_server_id, &target_name, prov_ref);
    crate::traffic::set_whitelist_active(is_whitelist);

    if cfg.whitelist.enabled {
        let trimmed_id = target_server_id.trim();
        if !trimmed_id.is_empty() {
            crate::failover::sync_whitelist_on_switch(&state.http, &cfg, trimmed_id, &target_name).await;
        } else if let Some(ref target) = cfg.whitelist.target_server {
            let trimmed_target = target.trim();
            if !trimmed_target.is_empty() && trimmed_target != "follow_failover" {
                let _ = mihomo::switch_group_scoped(&state.http, &cfg, crate::routing::WHITELIST_GROUP_NAME, trimmed_target).await;
            }
        }
    }

    Ok(())
}


/// POST /api/servers/whitelist — добавить/удалить сервер из белого списка (обход белых списков)
/// Если передано `normal: Some(true)` (или `enabled: Some(false)` при наличии тега/подписки),
/// добавляет сервер в `normal_servers` (и убирает из `whitelist_servers`).
pub async fn set_server_whitelist(
    State(state): State<AppState>,
    Json(req): Json<ServerWhitelistReq>,
) -> Response {
    let (cfg, (wl, nl, wl_p)) = match state
        .update_config(|cfg| {
            if let Some(servers) = req.servers {
                cfg.whitelist_servers = servers;
            } else if let Some(add_servers) = req.add_servers {
                cfg.whitelist_servers = merge_whitelist_servers(&cfg.whitelist_servers, &add_servers);
                for s in &add_servers {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        cfg.normal_servers.retain(|n| n != trimmed);
                    }
                }
            } else if let Some(server_id) = req.server_id {
                if let Some(is_normal) = req.normal {
                    if is_normal {
                        cfg.whitelist_servers.retain(|s| s != &server_id);
                        if !cfg.normal_servers.contains(&server_id) {
                            cfg.normal_servers.push(server_id);
                        }
                    } else {
                        cfg.normal_servers.retain(|s| s != &server_id);
                    }
                } else {
                    let enable = req.enabled.unwrap_or(true);
                    if enable {
                        cfg.normal_servers.retain(|s| s != &server_id);
                        if !cfg.whitelist_servers.contains(&server_id) {
                            cfg.whitelist_servers.push(server_id);
                        }
                    } else {
                        cfg.whitelist_servers.retain(|s| s != &server_id);
                        if !cfg.normal_servers.contains(&server_id) {
                            cfg.normal_servers.push(server_id);
                        }
                    }
                }
            }
            (
                cfg.whitelist_servers.clone(),
                cfg.normal_servers.clone(),
                cfg.whitelist_providers.clone(),
            )
        })
        .await
    {
        Ok(v) => v,
        Err(e) => return api_err(format!("Ошибка сохранения белого списка серверов: {e}")),
    };
    log_i!("Обновлён список серверов белых списков (всего БС: {}, обычных: {})", wl.len(), nl.len());

    if let Ok(Some(active_srv)) = mihomo::get_active_server(&state.http, &cfg).await {
        if let Err(e) = failover::handle_whitelist_transition(
            &state,
            &active_srv.id,
            &active_srv.name,
            active_srv.provider.as_deref(),
        )
        .await
        {
            log_w!("[WL] Ошибка перехода режима БС для '{}': {e}", active_srv.id);
        }
        let _ = sync_whitelist_mode_tunnel(&state, &active_srv.id).await;
    }

    api_ok(json!({ "whitelist_servers": wl, "normal_servers": nl, "whitelist_providers": wl_p }))
}

#[derive(Deserialize)]
pub struct ProviderWhitelistReq {
    #[serde(default)]
    pub provider_id: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub providers: Option<Vec<String>>,
    /// Добавить подписки к существующему списку без перезаписи (баг 98)
    #[serde(default)]
    pub add_providers: Option<Vec<String>>,
}

/// POST /api/whitelist/providers — добавить/удалить подписку из белого списка (обход белых списков)
pub async fn set_provider_whitelist(
    State(state): State<AppState>,
    Json(req): Json<ProviderWhitelistReq>,
) -> Response {
    let (cfg, (wl_p, wl_s)) = match state
        .update_config(|cfg| {
            if let Some(providers) = req.providers {
                cfg.whitelist_providers = providers;
            } else if let Some(add_providers) = req.add_providers {
                cfg.whitelist_providers = merge_whitelist_providers(&cfg.whitelist_providers, &add_providers);
            } else if let Some(provider_id) = req.provider_id.or(req.provider) {
                let enable = req.enabled.unwrap_or(true);
                let pid_lower = provider_id.trim().to_lowercase();
                if enable {
                    if !cfg.whitelist_providers.iter().any(|p| p.trim().to_lowercase() == pid_lower) {
                        cfg.whitelist_providers.push(provider_id);
                    }
                } else {
                    cfg.whitelist_providers.retain(|p| p.trim().to_lowercase() != pid_lower);
                }
            }
            (cfg.whitelist_providers.clone(), cfg.whitelist_servers.clone())
        })
        .await
    {
        Ok(v) => v,
        Err(e) => return api_err(format!("Ошибка сохранения белого списка подписок: {e}")),
    };
    log_i!("Обновлён список подписок белых списков (всего: {})", wl_p.len());

    if let Ok(Some(active_srv)) = mihomo::get_active_server(&state.http, &cfg).await {
        if let Err(e) = failover::handle_whitelist_transition(
            &state,
            &active_srv.id,
            &active_srv.name,
            active_srv.provider.as_deref(),
        )
        .await
        {
            log_w!("[WL] Ошибка перехода режима БС для '{}': {e}", active_srv.id);
        }
        let _ = sync_whitelist_mode_tunnel(&state, &active_srv.id).await;
    }

    api_ok(json!({ "whitelist_providers": wl_p, "whitelist_servers": wl_s }))
}

#[derive(Deserialize)]
pub struct SwitchReq {
    #[serde(alias = "id")]
    pub server_id: String,
}

/// Стабилизация пинга после переключения сервера:
/// если первый замер после переключения провалился в 0 или дал холодный пик > 600 мс,
/// учитывает повторный замер и не перезаписывает прежний живой пинг ложным таймаутом.
pub fn stabilize_post_switch_ping(prev_ms: Option<i64>, attempt1_ms: i64, attempt2_ms: Option<i64>) -> Option<i64> {
    if attempt1_ms > 0 && attempt1_ms <= 600 {
        return Some(attempt1_ms);
    }
    if let Some(a2) = attempt2_ms {
        if a2 > 0 && attempt1_ms > 0 {
            return Some(attempt1_ms.min(a2));
        }
        if a2 > 0 {
            return Some(a2);
        }
        if attempt1_ms > 0 {
            return Some(attempt1_ms);
        }
    } else if attempt1_ms > 0 {
        return Some(attempt1_ms);
    }
    prev_ms.filter(|&p| p > 0)
}

/// Если сервер принадлежит активной подписке из `proxy-providers`, но её `use:`
/// отсутствует в переключаемых группах `config.yaml`, автоматически прописывает
/// провайдер в группы, перезагружает Mihomo и возвращает `true`.
async fn try_repair_missing_provider_group_wiring(state: &AppState, server_id: &str) -> bool {
    let cfg = state.cfg_snapshot().await;
    let Ok(provider_proxies) = mihomo::get_provider_proxies(&state.http, &cfg).await else {
        return false;
    };
    let Some(proxy_val) = provider_proxies.get(server_id) else {
        return false;
    };

    let mut candidate_providers: Vec<String> = Vec::new();
    if let Some(arr) = proxy_val.get("_providers").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(p) = item.as_str() {
                if !p.trim().is_empty() && !candidate_providers.iter().any(|x| x == p) {
                    candidate_providers.push(p.to_string());
                }
            }
        }
    }
    if let Some(p) = proxy_val.get("_provider").and_then(|v| v.as_str()) {
        if !p.trim().is_empty() && !candidate_providers.iter().any(|x| x == p) {
            candidate_providers.push(p.to_string());
        }
    }

    let active_candidates: Vec<String> = candidate_providers
        .into_iter()
        .filter(|p| !cfg.disabled_providers.iter().any(|dp| dp.eq_ignore_ascii_case(p)))
        .collect();
    if active_candidates.is_empty() {
        return false;
    }

    let Ok(mut tx) = crate::transaction::ConfigTx::begin(state).await else {
        return false;
    };
    let Ok(yaml) = tx.read_yaml().await else {
        return false;
    };

    let registered = crate::routing::parse_user_provider_names(&yaml);
    let mut updated = yaml.clone();
    for prov in &active_candidates {
        if registered.iter().any(|r| r.eq_ignore_ascii_case(prov)) {
            updated = crate::routing::add_provider_to_proxy_groups(&updated, prov);
        }
    }
    if let Ok((routed, _)) = crate::routing::apply_routing(&updated, tx.config()) {
        updated = routed;
    }
    if updated == yaml {
        return false;
    }

    if tx.set_yaml(updated).is_err() {
        return false;
    }
    if let Err(e) = tx.commit_and_reload().await {
        crate::log_w!("Автопочинка групп подписки для '{server_id}' не применилась: {e}");
        return false;
    }
    mihomo::invalidate_proxies_cache();
    log_i!("Автоматически привязаны подписки {active_candidates:?} к переключаемым группам для '{server_id}'");
    true
}

/// Atomicity #7: сериализация workflow смены сервера, чтобы параллельные `POST /api/servers/switch`
/// не перемешивали селекторы Mihomo, переход XKEEN_BS и обновление `priority_chain` в `config.json`.
static SERVER_SWITCH_LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();

fn server_switch_lock() -> &'static tokio::sync::Mutex<()> {
    SERVER_SWITCH_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// Единый обработчик переключения сервера (из API веб-панели и Telegram-бота).
/// Выполняет полный рабочий процесс:
/// 1. Отмена активного замера скорости
/// 2. Переключение сервера в ядре Mihomo (с инвалидацией кэша)
/// 3. Регистрация ручного переключения для failover-иммунитета
/// 4. Обработка перехода белых списков (handle_whitelist_transition)
/// 5. Обновление и сохранение приоритета в config.json (чтобы фоновый failover не откатывал узел)
/// 6. Запуск быстрого фонового замера пингов нового сервера
pub async fn execute_server_switch_workflow(state: &AppState, server_id: &str) -> Result<String, String> {
    let _switch_guard = server_switch_lock().lock().await;
    if server_id == crate::free_sub::FREE_VPN_PROVIDER_ID
        || server_id == crate::free_sub::FREE_WL_PROVIDER_ID
    {
        crate::speedtest::cancel_active_speedtest();
        let mode = if server_id == crate::free_sub::FREE_WL_PROVIDER_ID {
            crate::free_sub::FreeSubMode::Whitelist
        } else {
            crate::free_sub::FreeSubMode::Vpn
        };
        let mode_active = crate::free_sub::is_mode_active(state, mode).await;
        let wl_needs_repair = if mode == crate::free_sub::FreeSubMode::Whitelist {
            let cfg_snap = state.cfg_snapshot().await;
            if !cfg_snap.whitelist.enabled {
                true
            } else {
                let yaml = tokio::fs::read_to_string(&cfg_snap.mihomo.config_path)
                    .await
                    .unwrap_or_default();
                !crate::free_sub::yaml_has_whitelist_routing(&yaml)
            }
        } else {
            false
        };
        if !mode_active || wl_needs_repair {
            if let Ok(node) = crate::free_sub::connect_pool_node(state, mode).await {
                return Ok(format!("Подключён узел {node}"));
            }
            let _ = crate::free_sub::spawn_one_click_connect(state.clone(), mode).await;
            return Ok("Запущен поиск и проверка рабочих узлов…".into());
        }
        if let Ok(node) = crate::free_sub::switch_pool_node(state, mode, "next").await {
            return Ok(format!("Переключён на узел {node}"));
        }
        let _ = crate::free_sub::spawn_background_refill(state.clone(), mode).await;
        return Ok("В пуле нет другого узла — запущен добор свежих узлов…".into());
    }
    let to_vkturn = server_id == crate::vkturn::PROXY_NAME;
    if to_vkturn {
        let rt = state.vkturn.rt.read().await;
        if !rt.tunnel_ready() || rt.connected_streams == 0 {
            return Err("Туннель ещё не подключился к серверу csqtt — дождитесь подключения перед выбором сервера".into());
        }
    }
    // Ручной выбор пользователя имеет абсолютный приоритет:
    // Немедленно прерываем запущенный Speedtest и отменяем возврат старого узла
    crate::speedtest::cancel_active_speedtest();
    let cfg = state.config.read().await.clone();
    // Снимок предыдущего активного узла для отката селектора Mihomo при ошибке handle_whitelist_transition
    let prev_active_id = mihomo::get_active_server(&state.http, &cfg)
        .await
        .ok()
        .flatten()
        .map(|s| s.id);
    let mut switched = mihomo::switch_server(&state.http, &cfg, server_id).await;
    if let Err(ref err_msg) = switched {
        if err_msg.contains("не входит ни в одну переключаемую группу")
            && try_repair_missing_provider_group_wiring(state, server_id).await
        {
            let refreshed_cfg = state.cfg_snapshot().await;
            switched = mihomo::switch_server(&state.http, &refreshed_cfg, server_id).await;
        }
    }
    match switched {
        Ok(msg) => {
            log_i!("Смена сервера: {} — {}", server_id, msg);
            let (srv_name, srv_prov) = if to_vkturn {
                (crate::vkturn::PROXY_NAME.to_string(), Some(crate::vkturn::PROVIDER_ID.to_string()))
            } else if let Ok(servers) = mihomo::get_servers(&state.http, &cfg, &cfg.failover.priority_chain).await {
                servers.iter().find(|s| s.id == server_id).map(|s| (s.name.clone(), s.provider.clone())).unwrap_or_else(|| (server_id.to_string(), None))
            } else {
                (server_id.to_string(), None)
            };
            if let Err(wl_err) = failover::handle_whitelist_transition(state, server_id, &srv_name, srv_prov.as_deref()).await {
                log_e!(
                    "Ошибка перехода режима белых списков при смене сервера на {}: {wl_err}. Откат селектора Mihomo.",
                    server_id
                );
                if let Some(ref prev_id) = prev_active_id {
                    if prev_id != server_id {
                        let _ = mihomo::switch_server(&state.http, &cfg, prev_id).await;
                    }
                }
                return Err(format!("Не удалось применить режим белых списков для '{}': {wl_err}", server_id));
            }
            crate::free_sub::close_active_free_session_on_external_switch(state).await;
            failover::record_manual_switch(server_id).await;
            // Если переключен конкретный сервер, обновляем его как основной в соответствующей цепочке:
            // - Ручной выбор обычного VPS: обновляет priority_chain и сохраняет last_good_regular_vps
            // - Ручной выбор сервера [БС]: обновляет только bs_priority_chain, никогда не затирая priority_chain обычных VPS
            if !server_id.is_empty() && server_id != "Fastest" && server_id != "Fallback" {
                let id = server_id.to_string();
                if let Err(e) = state
                    .update_config(|mut_cfg| {
                        let is_bs = failover::is_whitelist_server_full(&srv_name, server_id, srv_prov.as_deref(), mut_cfg);

                        if is_bs {
                            if let Some(pos) = mut_cfg.failover.bs_priority_chain.iter().position(|s| s == &id) {
                                mut_cfg.failover.bs_priority_chain.remove(pos);
                            }
                            mut_cfg.failover.bs_priority_chain.insert(0, id.clone());
                        } else {
                            if let Some(pos) = mut_cfg.failover.priority_chain.iter().position(|s| s == &id) {
                                mut_cfg.failover.priority_chain.remove(pos);
                            }
                            mut_cfg.failover.priority_chain.insert(0, id.clone());
                            mut_cfg.failover.priority_server = id.clone();
                            mut_cfg.failover.last_good_regular_vps = Some(id.clone());
                        }
                        // Синхронизируем цель 🛡️ Whitelist для любого вручную выбранного сервера (и БС, и обычного VPS),
                        // чтобы исключить рассинхрон между PROXY и 🛡️ Whitelist.
                        if mut_cfg.whitelist.enabled {
                            mut_cfg.whitelist.target_server = Some(id);
                        }
                    })
                    .await
                {
                    log_e!("Ошибка сохранения приоритета в config.json: {e}");
                }
            }
            // Баг #16: всегда синхронизируем группу 🛡️ Whitelist в рантайме с выбранным узлом,
            // чтобы трафик БС не уходил в Fallback на обычный сервер подписки.
            let _ = sync_whitelist_mode_tunnel(state, server_id).await;

            // Баг #13: стабилизированный фоновый замер пинга после переключения —
            // ждём 800 мс после смены маршрута и не перезаписываем хороший пинг холодным пиком/таймаутом.
            let cfg_now = state.config.read().await.clone();
            let http = state.http.clone();
            let selected = server_id.to_string();
            let prev_ping = mihomo::cached_ping(&selected);
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(800)).await;
                let a1 = mihomo::ping_server_url(&http, &cfg_now, &selected, 3500, None).await;
                let a2 = if a1 == 0 || a1 > 600 {
                    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                    Some(mihomo::ping_server_url(&http, &cfg_now, &selected, 3500, None).await)
                } else {
                    None
                };
                if let Some(stable) = stabilize_post_switch_ping(prev_ping, a1, a2) {
                    let mut map = std::collections::BTreeMap::new();
                    map.insert(selected, stable);
                    mihomo::store_ping_cache(&map);
                }
            });
            Ok(msg)
        }
        Err(e) => {
            log_e!("Ошибка смены сервера на {}: {}", server_id, e);
            Err(e)
        }
    }
}

/// POST /api/servers/switch
pub async fn switch_server(State(state): State<AppState>, Json(req): Json<SwitchReq>) -> Response {
    match execute_server_switch_workflow(&state, &req.server_id).await {
        Ok(msg) => {
            let cooldown_mins = state.config.read().await.failover.whitelist_detector.manual_cooldown_mins;
            failover::record_manual_server_switch(cooldown_mins).await;
            api_ok(json!({ "message": msg }))
        }
        Err(e) => api_err(e),
    }
}

#[derive(Deserialize, Default)]
pub struct PingReq {
    pub server_id: Option<String>,
    #[serde(default)]
    pub server_ids: Option<Vec<String>>,
    #[serde(default)]
    pub include_pools: Option<bool>,
    pub url: Option<String>,
}

pub(crate) async fn execute_ping_servers(
    http: &reqwest::Client,
    cfg: &config::AppConfig,
    req: PingReq,
) -> Result<std::collections::BTreeMap<String, i64>, String> {
    let custom_url = match req.url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(u) => {
            if !crate::safe_http::is_allowed_probe_url(u) {
                return Err("Недопустимый URL для проверки задержки".to_string());
            }
            Some(u.to_string())
        }
        None => None,
    };
    let _manual_ping_guard = mihomo::begin_manual_ping();
    let ids: Vec<String> = if let Some(id) = req.server_id {
        if id.trim().is_empty() {
            Vec::new()
        } else {
            vec![id]
        }
    } else if let Some(list) = req.server_ids {
        list.into_iter()
            .filter(|id| !id.trim().is_empty() && !mihomo::is_service_group_or_builtin(id))
            .collect()
    } else {
        let include_pools = req.include_pools.unwrap_or(true);
        mihomo::get_servers(http, cfg, &cfg.failover.priority_chain)
            .await?
            .into_iter()
            .filter(|s| {
                if mihomo::is_service_group_or_builtin(&s.id) {
                    return false;
                }
                if cfg.ignore_servers.iter().any(|ig| ig.trim().eq_ignore_ascii_case(s.id.trim())) {
                    return false;
                }
                if !include_pools && s.is_pool {
                    return false;
                }
                true
            })
            .map(|s| s.id)
            .collect()
    };
    Ok(mihomo::ping_all_url(http, cfg, &ids, 4500, custom_url.as_deref()).await)
}

/// POST /api/servers/ping — один сервер или все (параллельно).
pub async fn ping_servers(State(state): State<AppState>, Json(req): Json<PingReq>) -> Response {
    let cfg = state.config.read().await.clone();
    match execute_ping_servers(&state.http, &cfg, req).await {
        Ok(pings) => api_ok(json!({ "pings": pings })),
        Err(e) => api_err(e),
    }
}

/// Мгновенный фоновый замер пингов после изменения маршрутизации (fire-and-forget):
/// замер через mihomo delay-тест обновляет историю нод, поэтому уже следующий
/// опрос GET /api/servers (и 3-секундный опрос UI) отдаёт свежие значения
/// без каких-либо действий пользователя в панели (анти-регрессия PING-AUTO).
pub fn spawn_ping_refresh(http: reqwest::Client, cfg: config::AppConfig) {
    let ids = mihomo::collect_auto_ping_ids(&cfg);
    if ids.is_empty() {
        return;
    }
    tokio::spawn(async move {
        let _ = mihomo::ping_all_url(&http, &cfg, &ids, 2500, None).await;
    });
}

/// POST /api/flow/ping — специализированный пинг серверов по Google Flow (https://flow.google.com).
pub async fn ping_flow_servers(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    let pings = mihomo::ping_flow_servers(&state.http, &cfg, 3500).await;

    let mut best_server: Option<String> = None;
    let mut min_ping = i64::MAX;

    for (name, &ping) in &pings {
        if ping > 0 && ping < min_ping {
            let country = crate::mihomo::detect_server_country(name);
            let is_blocked = country == "RU" || country == "BY";
            if !is_blocked {
                min_ping = ping;
                best_server = Some(name.clone());
            }
        }
    }

    api_ok(json!({
        "pings": pings,
        "best_server": best_server,
        "min_ping": if min_ping == i64::MAX { None } else { Some(min_ping) },
    }))
}

/// GET /api/servers/google-check — диагностика чистоты узла в Google Search / AI.
pub async fn check_google_geo(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    let target_name = match mihomo::get_flow_status(&state.http, &cfg).await {
        Ok(val) => val.get("flow_server").and_then(|s| s.as_str()).unwrap_or("").to_string(),
        Err(_) => String::new(),
    };
    let active_name = if !target_name.is_empty() {
        target_name
    } else if let Some(ref fs) = cfg.flow_server {
        fs.clone()
    } else {
        match mihomo::get_proxies(&state.http, &cfg).await {
            Ok(proxies) => mihomo::resolve_active_leaf(&proxies),
            Err(e) => return api_err(format!("Ошибка получения прокси: {e}")),
        }
    };
    match mihomo::check_google_geo(&state.http, &cfg, &active_name).await {
        Ok(status) => api_ok(serde_json::to_value(status).unwrap_or_default()),
        Err(e) => api_err(e),
    }
}

/// GET /api/flow/status — получить текущий сервер Google Flow & AI
pub async fn get_flow_status(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    match mihomo::get_flow_status(&state.http, &cfg).await {
        Ok(val) => api_ok(val),
        Err(e) => api_err(e),
    }
}

#[derive(Deserialize)]
pub struct FlowSwitchReq {
    #[serde(alias = "id")]
    pub server_id: String,
}

/// POST /api/flow/switch — переключить ТОЛЬКО сервер для Google Flow & AI (не затрагивая PROXY / Failover)
pub async fn switch_flow_server(
    State(state): State<AppState>,
    axum::extract::Json(body): axum::extract::Json<FlowSwitchReq>,
) -> Response {
    let srv_id = body.server_id.trim();
    if srv_id.is_empty() {
        return api_err("Не указан server_id для Google Flow");
    }
    if ["PROXY", "GLOBAL", "Fastest", "Fallback", "DIRECT", "REJECT"].contains(&srv_id) {
        return api_err(format!("'{srv_id}' является системной группой/селектором, а не конкретным выходным сервером для Google Flow"));
    }

    match mihomo::switch_flow_server(&state, srv_id).await {
        Ok(msg) => {
            log_i!("[Google Flow] {}", msg);
            // Сохраняем flow_server в config.json БЕЗ изменения failover.priority_server / priority_chain!
            if let Err(e) = state
                .update_config(|mut_cfg| {
                    mut_cfg.flow_server = Some(srv_id.to_string());
                })
                .await
            {
                log_e!("Ошибка сохранения flow_server в config.json: {e}");
            }
            api_ok(json!({ "message": msg, "flow_server": srv_id }))
        }
        Err(e) => {
            log_e!("Ошибка переключения Google Flow на {}: {}", srv_id, e);
            api_err(e)
        }
    }
}

pub(crate) fn is_excluded_for_flow(
    id: &str,
    name: &str,
    provider: Option<&str>,
    protocol: Option<&str>,
    cfg: &config::AppConfig,
) -> bool {
    if id.is_empty()
        || id == crate::vkturn::PROXY_NAME
        || provider == Some(crate::vkturn::PROVIDER_ID)
        || protocol == Some("VK-CALL")
        || id.starts_with("AUTO-")
        || name.starts_with("AUTO-")
        || [
            "PROXY",
            "GLOBAL",
            "Fastest",
            "Fallback",
            "DIRECT",
            "REJECT",
            "Google AI",
            "YouTube",
            "Discord",
            "Telegram",
            "Steam",
            "Twitch",
            "Torrent",
        ]
        .contains(&id)
    {
        return true;
    }
    crate::failover::is_whitelist_server_full(name, id, provider, cfg)
}

/// POST /api/flow/repair — комплексная починка Google Flow:
/// 1) Находит лучший узел США
/// 2) Переключает маршрут Google AI на этот узел
/// 3) Сбрасывает сокеты и соединения ядра Mihomo
pub async fn repair_flow(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    let known_servers = mihomo::get_servers(&state.http, &cfg, &cfg.failover.priority_chain)
        .await
        .unwrap_or_default();

    // 1. Поиск лучшего сервера США
    let pings = mihomo::ping_flow_servers(&state.http, &cfg, 3500).await;
    let mut best_server: Option<String> = None;
    let mut min_ping = i64::MAX;

    for (name, &ping) in &pings {
        let srv_meta = known_servers.iter().find(|s| &s.id == name);
        let excluded = srv_meta.map_or_else(
            || is_excluded_for_flow(name, name, None, None, &cfg),
            |s| is_excluded_for_flow(&s.id, &s.name, s.provider.as_deref(), Some(s.protocol.as_str()), &cfg),
        );
        if excluded {
            continue;
        }
        if ping > 0 && ping < min_ping {
            let country = crate::mihomo::detect_server_country(name);
            let is_blocked = country == "RU" || country == "BY";
            if !is_blocked {
                min_ping = ping;
                best_server = Some(name.clone());
            }
        }
    }

    // DIAG-04: Не выбирать отсутствующий узел, проверять реальное наличие в конфигурации
    let target_server = match best_server.or_else(|| {
        cfg.flow_server.as_ref().and_then(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return None;
            }
            let srv_meta = known_servers.iter().find(|srv| srv.id == trimmed);
            let excluded = srv_meta.map_or_else(
                || is_excluded_for_flow(trimmed, trimmed, None, None, &cfg),
                |srv| is_excluded_for_flow(&srv.id, &srv.name, srv.provider.as_deref(), Some(srv.protocol.as_str()), &cfg),
            );
            if excluded { None } else { Some(trimmed.to_string()) }
        })
    }) {
        Some(s) => s,
        _ => {
            // Ищем подходящий сервер не из РФ/РБ/БС из mihomo::get_servers, либо первый доступный не-БС узел
            if !known_servers.is_empty() {
                let cand = known_servers.iter().find(|s| {
                    if s.is_pool
                        || is_excluded_for_flow(&s.id, &s.name, s.provider.as_deref(), Some(s.protocol.as_str()), &cfg)
                    {
                        return false;
                    }
                    let country = crate::mihomo::detect_server_country(&s.id);
                    country != "RU" && country != "BY"
                });
                if let Some(srv) = cand {
                    srv.id.clone()
                } else if let Some(first_valid) = known_servers.into_iter().find(|s| {
                    !s.is_pool
                        && !is_excluded_for_flow(&s.id, &s.name, s.provider.as_deref(), Some(s.protocol.as_str()), &cfg)
                }) {
                    first_valid.id
                } else {
                    return api_err("В конфигурации ядра Mihomo не найдено ни одного действительного прокси-сервера для маршрута Google Flow");
                }
            } else {
                return api_err("Не удалось определить доступный прокси-сервер для маршрута Google Flow (Mihomo API недоступен)");
            }
        }
    };

    // 2. Валидация существования группы Flow ДО любой записи на диск (баг 52)
    let proxies_before = match mihomo::get_proxies(&state.http, &cfg).await {
        Ok(p) => p,
        Err(e) => return api_err(format!("Не удалось проверить группы маршрута в ядре Mihomo: {}", e)),
    };
    let group_names: Vec<String> = proxies_before.keys().cloned().collect();
    let plan = match crate::routing::plan_repair_flow(&group_names, &target_server) {
        Ok(p) => p,
        Err(e) => return api_err(e),
    };

    // 3. Обновляем YAML (правила Flow) и flow_server в единой транзакции ConfigTx (баг 52)
    {
        let mut tx = match ConfigTx::begin(&state).await {
            Ok(tx) => tx,
            Err(e) => return api_err(format!("Не удалось начать транзакцию сохранения маршрута Google Flow: {}", e)),
        };
        let yaml = match tx.read_yaml().await {
            Ok(y) => y,
            Err(e) => return api_err(format!("Не удалось прочитать config.yaml для маршрута Google Flow: {}", e)),
        };
        let new_yaml = match crate::routing::apply_flow_rules(&yaml, &plan.target_server, Some(&plan.group_name)) {
            Ok(y) => y,
            Err(e) => return api_err(format!("Не удалось подготовить правила Google Flow: {}", e)),
        };
        let yaml_changed = new_yaml != yaml;
        if yaml_changed {
            if let Err(e) = tx.set_yaml(new_yaml) {
                return api_err(format!("Некорректный YAML после применения правил Google Flow: {}", e));
            }
        }
        tx.config_mut().flow_server = Some(plan.target_server.clone());
        let commit_res = if yaml_changed {
            tx.commit_and_reload().await
        } else {
            tx.commit_without_reload().await
        };
        if let Err(e) = commit_res {
            return api_err(format!("Не удалось сохранить маршрут Google AI: {}", e));
        }
    }

    // 4. Переключение селектора группы Flow и подтверждение в runtime (DIAG-04, Atomicity #14: перечитываем актуальный cfg после ConfigTx)
    let cfg_after_tx = state.cfg_snapshot().await;
    if let Err(e) = mihomo::switch_flow_server(&state, &plan.target_server).await {
        return api_err(format!("Не удалось переключить маршрут Google AI на сервер '{}': {}", plan.target_server, e));
    }

    let proxies = match mihomo::get_proxies(&state.http, &cfg_after_tx).await {
        Ok(p) => p,
        Err(e) => return api_err(format!("Ошибка подтверждения маршрута в ядре Mihomo: {}", e)),
    };
    let is_confirmed = proxies.iter().any(|(name, obj)| {
        crate::routing::is_flow_group_name(name)
            && obj.get("now").and_then(|n| n.as_str()) == Some(plan.target_server.as_str())
    });
    if !is_confirmed {
        return api_err(format!("Маршрут Google AI в ядре Mihomo не подтвердил выбор узла '{}' в runtime", plan.target_server));
    }

    // 5. Селективный сброс соединений только для доменов Google Flow (баг 54)
    let _ = mihomo::close_flow_connections(&state.http, &cfg_after_tx).await;

    api_ok(json!({
        "success": true,
        "flow_server": plan.target_server,
        "verified": true,
        "min_ping": if min_ping == i64::MAX { None } else { Some(min_ping) },
        "message": format!("Маршрут Google Flow подтвержден и переключен на '{}', сокеты сброшены", plan.target_server),
    }))
}

#[derive(Deserialize)]
pub struct FlowAutoSelectReq {
    pub enabled: Option<bool>,
}

/// POST /api/flow/auto-select — включение/выключение автоподбора сервера Google AI и автовыбор лучшего узла
pub async fn auto_select_flow_server(
    State(state): State<AppState>,
    Json(req): Json<FlowAutoSelectReq>,
) -> Response {
    let current_cfg = state.config.read().await.clone();
    let target_enabled = req.enabled.unwrap_or(!current_cfg.flow_auto_select);

    let mut message = if target_enabled {
        "Автоматический подбор сервера Google AI включен".to_string()
    } else {
        "Автоматический подбор сервера Google AI выключен".to_string()
    };
    let mut best_server_id: Option<String> = None;
    let mut chosen_ping: Option<i64> = None;

    if target_enabled {
        let known_servers = mihomo::get_servers(&state.http, &current_cfg, &current_cfg.failover.priority_chain)
            .await
            .unwrap_or_default();
        let pings = mihomo::ping_flow_servers(&state.http, &current_cfg, 3500).await;
        let mut min_ping = i64::MAX;
        let is_excluded_node = |id: &str| -> bool {
            let meta = known_servers.iter().find(|s| s.id == id);
            meta.map_or_else(
                || is_excluded_for_flow(id, id, None, None, &current_cfg),
                |s| is_excluded_for_flow(&s.id, &s.name, s.provider.as_deref(), Some(s.protocol.as_str()), &current_cfg),
            )
        };

        for (name, &ping) in &pings {
            if is_excluded_node(name) {
                continue;
            }
            if ping > 0 && ping < min_ping {
                let country = crate::mihomo::detect_server_country(name);
                let is_blocked = country == "RU" || country == "BY";
                if !is_blocked {
                    min_ping = ping;
                    best_server_id = Some(name.clone());
                }
            }
        }

        if best_server_id.is_none() {
            for (name, &ping) in &pings {
                if is_excluded_node(name) {
                    continue;
                }
                if ping > 0 && ping < min_ping {
                    min_ping = ping;
                    best_server_id = Some(name.clone());
                }
            }
        }

        let mut switched_target: Option<String> = None;
        if let Some(ref target) = best_server_id {
            match mihomo::switch_flow_server(&state, target).await {
                Ok(_msg) => {
                    chosen_ping = Some(min_ping);
                    switched_target = Some(target.clone());
                    message = format!("Автоматически выбран лучший сервер для Google AI: '{target}' ({min_ping} мс)");
                }
                Err(e) => {
                    log_w!("[FLOW] Не удалось переключить Google AI на '{}': {e}", target);
                    return api_err(format!("Не удалось переключить маршрут Google AI на сервер '{target}': {e}"));
                }
            }
        }
        best_server_id = switched_target;
    }

    if let Err(e) = state
        .update_config(|mut_cfg| {
            mut_cfg.flow_auto_select = target_enabled;
            if let Some(ref target) = best_server_id {
                mut_cfg.flow_server = Some(target.clone());
            }
        })
        .await
    {
        return api_err(format!("Ошибка сохранения: {e}"));
    }

    api_ok(json!({
        "saved": true,
        "enabled": target_enabled,
        "best_server": best_server_id,
        "ping_ms": chosen_ping,
        "message": message,
    }))
}



/// GET /api/flow/extension.zip — отдача готового запакованного расширения для Chrome/Edge
pub async fn get_flow_extension() -> Response {
    // BUG-125 (embedded-first, AUDIT-021): встроенный ассет имеет приоритет, диск — только fallback.
    let embedded = crate::frontend::Assets::get("flow-unlock-extension.zip").map(|a| a.data.into_owned());
    let disk = if embedded.is_some() {
        None
    } else {
        tokio::fs::read("/opt/share/xkeen-route/dist/flow-unlock-extension.zip").await.ok()
    };
    match pick_flow_extension_bytes(embedded, disk) {
        Some(data) => (
            [
                ("Content-Type", "application/zip"),
                ("Content-Disposition", "attachment; filename=\"xkeen-flow-unlock.zip\""),
                ("Cache-Control", "no-cache, no-store, must-revalidate"),
            ],
            data,
        )
            .into_response(),
        None => (axum::http::StatusCode::NOT_FOUND, "flow-unlock-extension.zip not found").into_response(),
    }
}

/// Выбор источника расширения: embedded-first, диск только как fallback (BUG-125).
pub(crate) fn pick_flow_extension_bytes(embedded: Option<Vec<u8>>, disk: Option<Vec<u8>>) -> Option<Vec<u8>> {
    embedded.or(disk)
}

/// Неблокирующий захват speedtest_lock: повторный запуск не ставится в очередь (BUG-168).
pub(crate) fn try_acquire_speedtest(
    lock: &tokio::sync::Mutex<()>,
) -> Result<tokio::sync::MutexGuard<'_, ()>, Box<Response>> {
    lock.try_lock().map_err(|_| {
        Box::new(
            (
                axum::http::StatusCode::CONFLICT,
                Json(json!({ "success": false, "error": "Замер скорости уже выполняется" })),
            )
                .into_response(),
        )
    })
}

/// GET /api/policies — политики доступа Keenetic.
pub async fn get_policies(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    match rci::get_policies(&state.http, &cfg).await {
        Ok(list) => {
            let arr: Vec<serde_json::Value> = list
                .iter()
                .map(|p| json!({ "id": p.id, "name": p.name, "is_default": p.is_default }))
                .collect();
            api_ok(json!({ "policies": arr }))
        }
        Err(e) => api_err(e),
    }
}

/// POST /api/failover/check — ручной прогон проверки.
pub async fn failover_check(State(state): State<AppState>) -> Response {
    match failover::run_check(&state).await {
        Ok(msg) => api_ok(json!({ "message": msg })),
        Err(e) => api_err(e),
    }
}

/// POST /api/failover/whitelist-detector/check — ручной запуск проверки детектора белых списков.
pub async fn whitelist_detector_check(State(state): State<AppState>) -> Response {
    match failover::run_whitelist_detector_check(&state, "Ручной запуск из API").await {
        Ok(msg) => api_ok(json!({ "message": msg })),
        Err(e) => api_err(e),
    }
}

#[derive(Default, Deserialize)]
pub struct DetectServersReq {
    #[serde(default)]
    pub apply: Option<bool>,
}

/// POST /api/failover/whitelist-detector/detect-servers — поиск серверов и провайдеров БС с опциональным применением
pub async fn whitelist_detector_detect_servers(
    State(state): State<AppState>,
    Json(req): Json<DetectServersReq>,
) -> Response {
    let detect_res = match failover::detect_whitelist_servers_and_providers(&state).await {
        Ok(r) => r,
        Err(e) => return api_err(format!("Ошибка анализа серверов белых списков: {e}")),
    };

    if req.apply.unwrap_or(false) {
        let (cfg, _) = match state
            .update_config(|cfg| {
                // 1. Добавляем обнаруженные BS провайдеры в whitelist_providers (дедупликация)
                for wp in &detect_res.detected_bs_providers {
                    let wp_lower = wp.trim().to_lowercase();
                    if !cfg.whitelist_providers.iter().any(|p| p.trim().to_lowercase() == wp_lower) {
                        cfg.whitelist_providers.push(wp.clone());
                    }
                }

                // 2. Добавляем обнаруженные узлы БС в whitelist_servers (дедупликация)
                for ws in &detect_res.detected_bs_servers {
                    if !cfg.whitelist_servers.iter().any(|s| s == ws) {
                        cfg.whitelist_servers.push(ws.clone());
                    }
                }

                // 3. Если monitored_provider пуст, заполняем suggested_monitored_provider
                if cfg.failover.whitelist_detector.monitored_provider.trim().is_empty() {
                    if let Some(ref sug) = detect_res.suggested_monitored_provider {
                        cfg.failover.whitelist_detector.monitored_provider = sug.clone();
                    }
                }

                // 4. Если target_bs_provider пуст, заполняем suggested_target_bs_provider
                if cfg.failover.whitelist_detector.target_bs_provider.trim().is_empty() {
                    if let Some(ref sug) = detect_res.suggested_target_bs_provider {
                        cfg.failover.whitelist_detector.target_bs_provider = sug.clone();
                    }
                }
            })
            .await
        {
            Ok(v) => v,
            Err(e) => return api_err(format!("Ошибка сохранения конфигурации при автонастройке БС: {e}")),
        };
        log_i!("[DETECTOR] Автоматически применены настройки обнаруженных БС узлов и провайдеров");

        if let Ok(Some(active_srv)) = mihomo::get_active_server(&state.http, &cfg).await {
            if let Err(e) = failover::handle_whitelist_transition(
                &state,
                &active_srv.id,
                &active_srv.name,
                active_srv.provider.as_deref(),
            )
            .await
            {
                log_w!("[DETECTOR] Ошибка перехода режима БС для '{}': {e}", active_srv.id);
            }
            let _ = sync_whitelist_mode_tunnel(&state, &active_srv.id).await;
        }
    }

    api_ok(json!(detect_res))
}

/// GET /api/failover/whitelist-detector/status — статус детектора белых списков.
pub async fn whitelist_detector_status() -> Response {
    let status = failover::get_whitelist_detector_status().await;
    api_ok(json!(status))
}

/// GET /api/failover/events — лента событий.
pub async fn failover_events(State(state): State<AppState>) -> Response {
    let events = state.failover_log.snapshot().await;
    api_ok(json!({ "events": events }))
}

#[derive(Default, Deserialize)]
pub struct QuarantineClearReq {
    pub server_id: Option<String>,
}

/// GET /api/failover/quarantine — список серверов в карантине (анти-флеппинг).
pub async fn failover_quarantine_list() -> Response {
    let list = failover::quarantine_status().await;
    api_ok(json!({ "quarantine": list }))
}

/// POST /api/failover/quarantine/clear — снятие карантина для одного сервера или всех.
pub async fn failover_quarantine_clear(Json(req): Json<QuarantineClearReq>) -> Response {
    if let Some(id) = req.server_id {
        let clean = id.trim();
        if !clean.is_empty() {
            failover::clear_quarantine(clean).await;
            log_i!("Карантин сервера '{}' снят вручную", clean);
            return api_ok(json!({ "message": format!("Карантин сервера '{clean}' снят") }));
        }
    }
    failover::clear_all_quarantine().await;
    log_i!("Карантин всех серверов сброшен вручную");
    api_ok(json!({ "message": "Карантин всех серверов сброшен" }))
}

#[derive(Deserialize)]
pub struct FailoverToggleReq {
    pub enabled: bool,
}

/// POST /api/failover/toggle — быстрое включение/отключение failover.
pub async fn failover_toggle(State(state): State<AppState>, Json(req): Json<FailoverToggleReq>) -> Response {
    if let Err(e) = state
        .update_config(|cfg| {
            cfg.failover.enabled = req.enabled;
        })
        .await
    {
        return api_err(format!("Ошибка сохранения конфига: {e}"));
    }
    log_i!("Failover переключён: enabled={}", req.enabled);
    reapply_canary_routing(&state).await;
    api_ok(json!({ "enabled": req.enabled }))
}

#[derive(Deserialize)]
pub struct PriorityReq {
    /// Одиночный приоритет (обратная совместимость).
    pub server_id: Option<String>,
    /// Цепочка приоритетов: [основной, резерв1, ...]. Пустой массив = снять.
    #[serde(default)]
    pub server_ids: Vec<String>,
    /// Опционально: включить/выключить failover вместе с цепочкой
    pub enabled: Option<bool>,
}

/// POST /api/settings/priority — задать/снять глобальную цепочку приоритетов.
pub async fn set_priority(State(state): State<AppState>, Json(req): Json<PriorityReq>) -> Response {
    // Совместимость: если пришёл только server_id — цепочка из одного элемента.
    let chain: Vec<String> = if !req.server_ids.is_empty() {
        req.server_ids
    } else {
        match req.server_id {
            Some(id) => vec![id],
            None => Vec::new(),
        }
    };
    let (cfg, message) = match state
        .update_config(|cfg| {
            // id сохраняем ровно как прислал фронт (s.id из GET /api/servers) —
            // trim() ломал совпадение с id серверов (эмодзи/пробелы в именах).
            cfg.failover.priority_chain = chain;
            cfg.failover.migrate_priority();
            if let Some(en) = req.enabled {
                cfg.failover.enabled = en;
            }
            if cfg.failover.priority_chain.is_empty() {
                "Приоритет снят".to_string()
            } else {
                let names: Vec<String> = cfg
                    .failover
                    .priority_chain
                    .iter()
                    .map(|id| {
                        if id == "Fastest" || id == "Fallback" {
                            id.clone()
                        } else {
                            mihomo::display_name(id)
                        }
                    })
                    .collect();
                format!("Цепочка приоритета: {}", names.join(" → "))
            }
        })
        .await
    {
        Ok(v) => v,
        Err(e) => return api_err(format!("Ошибка сохранения: {e}")),
    };
    failover::clear_all_quarantine().await;
    // PING-AUTO: после правки цепочки приоритета пинги обновляются сразу,
    // а не при следующем ручном действии в панели
    spawn_ping_refresh(state.http.clone(), (*cfg).clone());
    api_ok(json!({ "saved": true, "message": message }))
}



// ==================== ЗАМЕР СКОРОСТИ (SPEEDTEST) =============

/// POST /api/servers/speedtest
pub async fn speedtest_server(
    State(state): State<AppState>,
    Json(body): Json<crate::speedtest::SpeedtestRequest>,
) -> Response {
    let _speedtest_guard = match try_acquire_speedtest(&state.speedtest_lock) {
        Ok(g) => g,
        Err(resp) => return *resp,
    };
    let cfg = state.config.read().await.clone();
    match crate::speedtest::run_speedtest(&state.http, &cfg, &body.server_id).await {
        Ok(res) => api_ok(serde_json::to_value(res).unwrap_or_default()),
        Err(e) => api_err(e),
    }
}

/// POST /api/servers/speedtest/{id} или GET /api/servers/speedtest/{id}
pub async fn speedtest_server_by_id(
    State(state): State<AppState>,
    axum::extract::Path(server_id): axum::extract::Path<String>,
) -> Response {
    let _speedtest_guard = match try_acquire_speedtest(&state.speedtest_lock) {
        Ok(g) => g,
        Err(resp) => return *resp,
    };
    let cfg = state.config.read().await.clone();
    match crate::speedtest::run_speedtest(&state.http, &cfg, &server_id).await {
        Ok(res) => api_ok(serde_json::to_value(res).unwrap_or_default()),
        Err(e) => api_err(e),
    }
}


// ==================== ИМПОРТ НОД (OUTBOUND GENERATOR) =============

#[derive(Deserialize)]
pub struct ImportNodeRequest {
    pub yaml_content: String,
    pub target: String, // "config" | "provider"
    pub provider_name: Option<String>,
}

/// Валидирует и канонически форматирует YAML импортируемого прокси-узла без внешних YAML-крейтов (BUG-009).
/// Принимает ровно один прокси-объект (либо как YAML-маппинг `name: ...`, либо как один элемент списка
/// `- name: ...` / `  - name: ...`) с непустыми полями `name` и `type`.
/// Строго отклоняет top-level ключи с меньшим отступом (например `external-controller:`, `secret:`, `dns:`),
/// несколько элементов списка (`- ...` на базовом отступе), YAML-маркеры документа (`---`/`...`) и табуляции,
/// затем переформатирует блок строго под `  - ` (отступ 2 пробела для `- `, 4+ для полей).
pub fn sanitize_and_format_proxy_node_yaml(raw_yaml: &str) -> Result<String, String> {
    if raw_yaml.contains('\0') {
        return Err("YAML ноды содержит недопустимый NUL-байт".to_string());
    }
    let raw_lines: Vec<&str> = raw_yaml
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| {
            let t = l.trim();
            !t.is_empty() && !t.starts_with('#')
        })
        .collect();
    if raw_lines.is_empty() {
        return Err("YAML ноды не может быть пустым".to_string());
    }
    for line in &raw_lines {
        if line.contains('\t') {
            return Err("YAML ноды не должен содержать символы табуляции".to_string());
        }
        let t = line.trim();
        if t == "---" || t == "..." {
            return Err("YAML ноды не должен содержать маркеры документа ('---' / '...')".to_string());
        }
    }

    // Проверяем синтаксис YAML (баланс скобок/кавычек) штатным валидатором
    let joined_raw = raw_lines.join("\n");
    crate::transaction::validate_yaml_syntax(&joined_raw)
        .map_err(|e| format!("Синтаксическая ошибка YAML ноды: {e}"))?;

    let first_line = raw_lines[0];
    let first_indent = first_line.len() - first_line.trim_start_matches(' ').len();
    let first_trimmed = first_line.trim_start_matches(' ');

    // Нормализуем к строкам с базовым отступом 0 для ключей маппинга (после снятия `- `)
    let mut normalized_body: Vec<(usize, String)> = Vec::with_capacity(raw_lines.len());

    if let Some(after_dash) = first_trimmed.strip_prefix("- ") {
        // Формат элемента списка: `<indent>- key: val`
        let rest = after_dash.trim();
        if rest.is_empty() {
            return Err("Первая строка элемента списка YAML не может быть пустой после '-'".to_string());
        }
        if !rest.contains(':') {
            return Err("Элемент списка YAML должен быть объектом прокси (key: value)".to_string());
        }
        // Поля этого же объекта обязаны иметь отступ строго больше `first_indent` (минимум `first_indent + 2`)
        let field_base_indent = first_indent + 2;
        normalized_body.push((0, rest.to_string()));

        for line in &raw_lines[1..] {
            let indent = line.len() - line.trim_start_matches(' ').len();
            let trimmed = line.trim_start_matches(' ');
            // Любая строка с отступом <= first_indent — это либо top-level инъекция
            // (например `external-controller: 0.0.0.0:9090`), либо второй элемент списка (`- name: ...`).
            if indent <= first_indent {
                return Err(format!(
                    "Обнаружен недопустимый top-level ключ или второй элемент YAML на строке: '{trimmed}'"
                ));
            }
            if indent < field_base_indent {
                return Err(format!(
                    "Некорректный отступ поля прокси-ноды на строке: '{trimmed}'"
                ));
            }
            normalized_body.push((indent - field_base_indent, trimmed.to_string()));
        }
    } else if first_trimmed == "-" {
        return Err("Элемент списка YAML должен начинаться с '- name: ...'".to_string());
    } else {
        // Формат голого маппинга: `<indent>name: ...`
        if !first_trimmed.contains(':') {
            return Err("YAML ноды должен быть объектом прокси (mapping) или списком из одного объекта".to_string());
        }
        normalized_body.push((0, first_trimmed.to_string()));
        for line in &raw_lines[1..] {
            let indent = line.len() - line.trim_start_matches(' ').len();
            let trimmed = line.trim_start_matches(' ');
            if indent < first_indent {
                return Err(format!(
                    "Обнаружен недопустимый top-level ключ YAML на строке: '{trimmed}'"
                ));
            }
            if indent == first_indent && (trimmed.starts_with("- ") || trimmed == "-") {
                return Err("Недопустимый элемент списка внутри объекта прокси".to_string());
            }
            normalized_body.push((indent - first_indent, trimmed.to_string()));
        }
    }

    // Проверяем наличие непустых полей `name` и `type` на верхнем уровне маппинга (rel_indent == 0)
    // и запрещаем известные корневые секции Mihomo на уровне прокси-объекта.
    const FORBIDDEN_TOP_LEVEL_KEYS: &[&str] = &[
        "external-controller",
        "external-controller-tls",
        "secret",
        "proxies",
        "proxy-groups",
        "proxy-providers",
        "rules",
        "rule-providers",
        "dns",
        "listeners",
        "tun",
        "sniffer",
        "hosts",
        "profile",
        "mixed-port",
        "redir-port",
        "tproxy-port",
        "allow-lan",
        "bind-address",
        "mode",
        "log-level",
    ];

    let mut has_name = false;
    let mut has_type = false;

    for (rel_indent, content) in &normalized_body {
        if *rel_indent == 0 {
            let Some((k, v)) = content.split_once(':') else {
                return Err(format!("Некорректная строка YAML прокси-ноды: '{content}'"));
            };
            let key = k.trim().trim_matches('"').trim_matches('\'');
            let val = v.trim().trim_matches('"').trim_matches('\'');
            if key.is_empty() {
                return Err("Пустой ключ в YAML прокси-ноды".to_string());
            }
            if FORBIDDEN_TOP_LEVEL_KEYS.iter().any(|fk| fk.eq_ignore_ascii_case(key)) {
                return Err(format!("Запрещённый корневой ключ Mihomo в YAML ноды: '{key}'"));
            }
            if key == "name" && !val.is_empty() {
                has_name = true;
            }
            if key == "type" && !val.is_empty() {
                has_type = true;
            }
        }
    }

    if !has_name || !has_type {
        return Err("YAML ноды должен содержать непустые строковые поля 'name' и 'type'".to_string());
    }

    // Форматируем строго как 1 элемент последовательности под `proxies:` (`  - ` + `    ` для полей)
    let mut formatted_lines = Vec::with_capacity(normalized_body.len());
    for (idx, (rel_indent, content)) in normalized_body.into_iter().enumerate() {
        if idx == 0 {
            formatted_lines.push(format!("  - {content}"));
        } else {
            let pad = " ".repeat(4 + rel_indent);
            formatted_lines.push(format!("{pad}{content}"));
        }
    }

    let formatted = formatted_lines.join("\n");
    // Повторная проверка итогового блока в контексте `proxies:`
    crate::transaction::validate_yaml_syntax(&format!("proxies:\n{formatted}\n"))
        .map_err(|e| format!("Итоговый YAML ноды невалиден: {e}"))?;
    Ok(formatted)
}

/// POST /api/servers/import-node
pub async fn import_node(
    State(state): State<AppState>,
    Json(body): Json<ImportNodeRequest>,
) -> Response {
    let yaml_item = match sanitize_and_format_proxy_node_yaml(&body.yaml_content) {
        Ok(formatted) => formatted,
        Err(e) => return api_err_bad_request(e),
    };

    let mut tx = match ConfigTx::begin(&state).await {
        Ok(tx) => tx,
        Err(e) => return api_err(e),
    };

    if body.target == "provider" {
        let prov_name = body.provider_name.unwrap_or_else(|| "custom".to_string());
        let prov_name = prov_name.trim();
        if !crate::config::is_valid_provider_id(prov_name) {
            return api_err("Некорректное имя провайдера: разрешены только символы [a-zA-Z0-9_-], длина до 64 символов");
        }
        let providers_dir = std::path::Path::new(&tx.config().mihomo.config_path)
            .parent()
            .map(|p| p.join("providers"))
            .unwrap_or_else(|| std::path::PathBuf::from("/opt/etc/mihomo/providers"));
        let path = providers_dir.join(format!("{}.yaml", prov_name));
        let prov_file = path.display().to_string();

        if let Some(parent) = path.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }

        let mut current_content = tokio::fs::read_to_string(&path).await.unwrap_or_else(|_| "proxies:\n".to_string());
        if current_content.contains("proxies: []") {
            current_content = current_content.replace("proxies: []", "proxies:");
        } else if !current_content.contains("proxies:") {
            current_content = format!("proxies:\n{}", current_content);
        }
        current_content.push('\n');
        current_content.push_str(&yaml_item);
        current_content.push('\n');
        if let Err(e) = crate::transaction::validate_yaml_syntax(&current_content) {
            return api_err(format!("Итоговый файл провайдера невалиден по YAML: {e}"));
        }

        if let Err(e) = tx.set_extra_file(&path, current_content, true).await {
            return api_err(e);
        }

        let config_yaml = match tx.read_yaml().await {
            Ok(y) => y,
            Err(e) => return api_err(e),
        };
        let existing_provs = crate::routing::parse_provider_names(&config_yaml);
        let mut updated_yaml = config_yaml.clone();
        if !existing_provs.iter().any(|p| p.eq_ignore_ascii_case(prov_name)) {
            let health_url = tx.config().health_check_url();
            let interval = tx.config().mihomo.health_check_interval;
            if let Ok(new_yaml) = crate::routing::add_file_provider_to_yaml(
                &updated_yaml,
                prov_name,
                &format!("./providers/{}.yaml", prov_name),
                Some(health_url),
                Some(interval),
            ) {
                updated_yaml = new_yaml;
            }
        }
        updated_yaml = crate::routing::add_provider_to_proxy_groups(&updated_yaml, prov_name);
        updated_yaml = crate::routing::ensure_default_routing_rules(&updated_yaml, tx.config());
        if let Ok((routed, _)) = crate::routing::apply_routing(&updated_yaml, tx.config()) {
            updated_yaml = routed;
        }
        if updated_yaml != config_yaml {
            if let Err(e) = tx.set_yaml(updated_yaml) {
                return api_err(e);
            }
        }

        if let Err(e) = tx.commit_and_reload().await {
            return api_err(e);
        }

        log_i!("Импортирована нода в провайдер {}", prov_name);
        return api_ok(json!({ "imported": true, "target": "provider", "file": prov_file }));
    }

    let config_yaml = match tx.read_yaml().await {
        Ok(y) => y,
        Err(e) => return api_err(e),
    };

    let mut lines: Vec<String> = config_yaml.lines().map(|s| s.to_string()).collect();
    let proxies_idx = if let Some(idx) = lines.iter().position(|l| l.trim_end() == "proxies:") {
        idx
    } else if let Some(idx) = lines.iter().position(|l| l.trim() == "proxies: []") {
        lines[idx] = "proxies:".to_string();
        idx
    } else {
        lines.insert(0, "proxies:".to_string());
        0
    };

    lines.insert(proxies_idx + 1, yaml_item);
    let new_yaml = crate::routing::ensure_default_routing_rules(&lines.join("\n"), tx.config());

    if let Err(e) = tx.set_yaml(new_yaml) {
        return api_err(e);
    }

    if let Err(e) = tx.commit_and_reload().await {
        return api_err(e);
    }

    log_i!("Нода успешно импортирована в proxies config.yaml");
    api_ok(json!({ "imported": true, "target": "config" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn regression_bug_82b_refresh_mobile_sub_curl_args_and_atomic_write() {
        let args = build_curl_args();
        assert!(args.iter().any(|a| a == "-f"), "curl must fail on HTTP errors (-f)");
        assert!(!args.iter().any(|a| a == "-L"), "H-13: curl must NOT blindly follow redirects (-L) to prevent SSRF");
        assert!(args.windows(2).any(|w| w == ["--proto", "=http,https"]), "curl must restrict protocols");
        assert!(args.windows(2).any(|w| w == ["--max-filesize", "5242880"]), "curl must cap max-filesize to 5 MiB");
        assert!(args.windows(2).any(|w| w == ["--max-time", "8"]), "curl must set max-time <= 8s");
        assert!(args.windows(2).any(|w| w == ["-K", "-"]), "curl must read config from stdin (-K -)");
        let joined = args.join(" ");
        assert!(!joined.contains("x-hwid"), "x-hwid must not appear in argv");
        assert!(!joined.contains("https://"), "URL must not appear in argv");

        let cfg = build_curl_stdin_config(
            "https://sub.example.com/get?token=abc",
            "http://127.0.0.1:7890",
            "v2rayNG/1.8.12",
            Some("SECRET-HWID-123"),
        );
        assert!(cfg.contains("url = \"https://sub.example.com/get?token=abc\""));
        assert!(cfg.contains("proxy = \"http://127.0.0.1:7890\""));
        assert!(cfg.contains("header = \"User-Agent: v2rayNG/1.8.12\""));
        assert!(cfg.contains("header = \"x-hwid: SECRET-HWID-123\""));

        // Атомарная запись провайдера не оставляет .tmp и пишет итоговый YAML
        let dir = std::env::temp_dir().join(format!("xkeen_bug82_{}", std::process::id()));
        let _ = tokio::fs::create_dir_all(&dir).await;
        let target = dir.join("sub1.yaml");
        write_mobile_provider_yaml_atomic(&target, "proxies: []\n").await.unwrap();
        let read_back = tokio::fs::read_to_string(&target).await.unwrap();
        assert_eq!(read_back, "proxies: []\n");
        let _ = tokio::fs::remove_dir_all(&dir).await;
    }

    #[test]
    fn regression_bug_98b_add_servers_merges_not_replaces() {
        let existing = vec!["srv-a".to_string()];
        let add = vec!["srv-b".to_string(), "srv-a".to_string(), "  ".to_string()];
        let merged = merge_whitelist_servers(&existing, &add);
        assert_eq!(merged, vec!["srv-a".to_string(), "srv-b".to_string()]);

        let prov_existing = vec!["Sub1".to_string()];
        let prov_add = vec!["sub1".to_string(), "Sub2".to_string()];
        let prov_merged = merge_whitelist_providers(&prov_existing, &prov_add);
        assert_eq!(prov_merged, vec!["Sub1".to_string(), "Sub2".to_string()]);

        let s_req: ServerWhitelistReq =
            serde_json::from_str(r#"{"add_servers":["s1","s2"]}"#).unwrap();
        assert_eq!(s_req.add_servers, Some(vec!["s1".to_string(), "s2".to_string()]));

        let p_req: ProviderWhitelistReq =
            serde_json::from_str(r#"{"add_providers":["p1"]}"#).unwrap();
        assert_eq!(p_req.add_providers, Some(vec!["p1".to_string()]));
    }

    #[test]
    fn regression_bug_81b_provider_path_by_body_kind() {
        // 81.2: UA по умолчанию нейтральный, v2rayNG только по явному выбору
        let default_ua = default_provider_user_agent(None);
        assert!(
            default_ua.to_lowercase().contains("mihomo") || default_ua.to_lowercase().contains("clash"),
            "default UA must be neutral clash/mihomo, got: {default_ua}"
        );
        assert!(!default_ua.to_lowercase().contains("v2ray"));
        assert_eq!(default_provider_user_agent(Some("v2rayNG/1.8.12")), "v2rayNG/1.8.12");

        // 81.1 & 81.3: выбор пути по явному признаку и типу тела
        assert_eq!(
            choose_provider_path(false, SubscriptionBodyKind::NativeYaml),
            ProviderPath::NativeHttp
        );
        assert_eq!(
            choose_provider_path(true, SubscriptionBodyKind::NativeYaml),
            ProviderPath::NativeHttp
        );
        assert_eq!(
            choose_provider_path(false, SubscriptionBodyKind::Base64OrUri),
            ProviderPath::MobileFile
        );
        assert_eq!(
            choose_provider_path(false, SubscriptionBodyKind::Unknown),
            ProviderPath::NativeHttp
        );
        assert_eq!(
            choose_provider_path(true, SubscriptionBodyKind::Unknown),
            ProviderPath::MobileFile
        );

        // Определение типа тела
        assert_eq!(
            detect_subscription_body_kind("proxies:\n  - name: Node1\n    type: vless\n"),
            SubscriptionBodyKind::NativeYaml
        );
        assert_eq!(
            detect_subscription_body_kind("vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443#N1"),
            SubscriptionBodyKind::Base64OrUri
        );
    }

    #[test]
    fn regression_bug_a13_manual_update_does_not_convert_http_provider() {
        // [http + base64] -> не SaveConvertedFile (тип http-провайдера не меняется неявно)
        assert_eq!(
            provider_update_action(ProviderKind::Http, SubscriptionBodyKind::Base64OrUri),
            ProviderUpdateAction::KeepHttp
        );
        // [http + native yaml] -> KeepHttp
        assert_eq!(
            provider_update_action(ProviderKind::Http, SubscriptionBodyKind::NativeYaml),
            ProviderUpdateAction::KeepHttp
        );
        // [мобильная + base64] -> SaveConvertedFile
        assert_eq!(
            provider_update_action(ProviderKind::MobileFile, SubscriptionBodyKind::Base64OrUri),
            ProviderUpdateAction::SaveConvertedFile
        );
        // [http + мусор] -> Reject с понятным текстом
        match provider_update_action(ProviderKind::Http, SubscriptionBodyKind::Unknown) {
            ProviderUpdateAction::Reject(msg) => assert!(!msg.is_empty()),
            other => panic!("expected Reject for unknown body, got {other:?}"),
        }
    }

    #[test]
    fn regression_bug_13_stabilize_post_switch_ping_prevents_false_timeout() {
        // Нормальный быстрый пинг принимается сразу
        assert_eq!(stabilize_post_switch_ping(Some(180), 175, None), Some(175));
        // Холодный скачок 2900 мс, второй замер 185 мс -> берём 185 мс
        assert_eq!(stabilize_post_switch_ping(Some(180), 2900, Some(185)), Some(185));
        // Первый таймаут (0), второй успешный (190) -> 190
        assert_eq!(stabilize_post_switch_ping(Some(180), 0, Some(190)), Some(190));
        // Оба таймаута сразу после переключения при наличии живого прежнего пинга -> сохраняем прежний пинг
        assert_eq!(stabilize_post_switch_ping(Some(180), 0, Some(0)), Some(180));
        // Если прежнего пинга не было и оба таймаут -> None
        assert_eq!(stabilize_post_switch_ping(None, 0, Some(0)), None);
    }

    #[test]
    fn regression_ping_servers_skips_ignored_canary_and_pools_network() {
        let _guard = crate::mihomo::PROXIES_CACHE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio test runtime");
        rt.block_on(async {
        use std::collections::BTreeMap;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let ok_hits = Arc::new(AtomicUsize::new(0));
        let ignored_hits = Arc::new(AtomicUsize::new(0));
        let canary_hits = Arc::new(AtomicUsize::new(0));
        let group_delay_hits = Arc::new(AtomicUsize::new(0));

        let ok_h = ok_hits.clone();
        let ig_h = ignored_hits.clone();
        let ca_h = canary_hits.clone();
        let gd_h = group_delay_hits.clone();

        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { return };
                let ok_h = ok_h.clone();
                let ig_h = ig_h.clone();
                let ca_h = ca_h.clone();
                let gd_h = gd_h.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let (status, body) = if first_line.starts_with("GET /proxies ") {
                        let mock_proxies = serde_json::json!({
                            "proxies": {
                                "PROXY": { "type": "Selector", "now": "node-ok", "all": ["node-ok", "node-ignored"] },
                                "Fastest": { "type": "URLTest", "now": "node-ok", "all": ["node-ok"] },
                                crate::mihomo::CANARY_PROBE_GROUP_NAME: { "type": "Selector", "now": "DIRECT", "all": ["DIRECT", "node-ok"] },
                                "node-ok": { "type": "Vless", "server": "1.2.3.4", "port": 443 },
                                "node-ignored": { "type": "Vless", "server": "5.6.7.8", "port": 443 }
                            }
                        });
                        ("200 OK", mock_proxies.to_string())
                    } else if first_line.starts_with("GET /providers/proxies") {
                        ("200 OK", r#"{"providers":{}}"#.to_string())
                    } else if first_line.contains("/proxies/node-ok/delay") {
                        ok_h.fetch_add(1, Ordering::SeqCst);
                        ("200 OK", r#"{"delay":85}"#.to_string())
                    } else if first_line.contains("/proxies/node-ignored/delay") {
                        ig_h.fetch_add(1, Ordering::SeqCst);
                        ("504 Gateway Timeout", String::new())
                    } else if first_line.contains("Canary") {
                        ca_h.fetch_add(1, Ordering::SeqCst);
                        ("504 Gateway Timeout", String::new())
                    } else if first_line.contains("/group/") && first_line.contains("/delay") {
                        gd_h.fetch_add(1, Ordering::SeqCst);
                        ("200 OK", r#"{"node-ok":85}"#.to_string())
                    } else {
                        ("404 Not Found", String::new())
                    };
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.shutdown().await;
                });
            }
        });

        crate::mihomo::set_proxies_cache_for_test(
            BTreeMap::from([
                (
                    "PROXY".into(),
                    serde_json::json!({ "type": "Selector", "now": "node-ok", "all": ["node-ok", "node-ignored"] }),
                ),
                (
                    "Fastest".into(),
                    serde_json::json!({ "type": "URLTest", "now": "node-ok", "all": ["node-ok"] }),
                ),
                (
                    crate::mihomo::CANARY_PROBE_GROUP_NAME.into(),
                    serde_json::json!({ "type": "Selector", "now": "DIRECT", "all": ["DIRECT", "node-ok"] }),
                ),
                (
                    "node-ok".into(),
                    serde_json::json!({ "type": "Vless", "server": "1.2.3.4", "port": 443 }),
                ),
                (
                    "node-ignored".into(),
                    serde_json::json!({ "type": "Vless", "server": "5.6.7.8", "port": 443 }),
                ),
            ]),
            std::time::Instant::now(),
        );
        crate::mihomo::set_provider_proxies_cache_for_test(BTreeMap::new(), std::time::Instant::now());

        let mut cfg = crate::config::AppConfig::default();
        cfg.mihomo.host = "127.0.0.1".into();
        cfg.mihomo.port = port;
        cfg.ignore_servers = vec!["node-ignored".into()];

        let pings = execute_ping_servers(&reqwest::Client::new(), &cfg, PingReq::default())
            .await
            .expect("execute_ping_servers must succeed");
        crate::mihomo::clear_proxies_cache_for_test();

        assert_eq!(pings.get("node-ok").copied(), Some(85));
        assert!(!pings.contains_key("node-ignored"), "ignored node must not be pinged: {pings:?}");
        assert!(
            !pings.contains_key(crate::mihomo::CANARY_PROBE_GROUP_NAME),
            "Canary Probe must not be pinged: {pings:?}"
        );
        assert_eq!(pings.get("PROXY").copied(), Some(85), "pool PROXY must inherit active leaf delay without network storm");
        assert_eq!(pings.get("Fastest").copied(), Some(85), "pool Fastest must inherit active leaf delay without network storm");
        assert_eq!(ignored_hits.load(Ordering::SeqCst), 0, "must make 0 network requests for ignored node");
        assert_eq!(canary_hits.load(Ordering::SeqCst), 0, "must make 0 network requests for Canary Probe");
        assert_eq!(group_delay_hits.load(Ordering::SeqCst), 0, "must make 0 /group/.../delay requests for pools");
        assert_eq!(ok_hits.load(Ordering::SeqCst), 1, "leaf node-ok must be pinged once");
        });
    }

    #[tokio::test]
    async fn regression_aud10_ping_servers_rejects_arbitrary_url_and_safe_http_blocks_ssrf() {
        let cfg = crate::config::AppConfig::default();
        for bad_url in [
            "http://127.0.0.1/admin",
            "http://192.168.1.1/rci/",
            "https://evil.example.com/generate_204",
            "file:///etc/passwd",
        ] {
            let req = PingReq {
                url: Some(bad_url.to_string()),
                ..Default::default()
            };
            let err = execute_ping_servers(&reqwest::Client::new(), &cfg, req)
                .await
                .expect_err("arbitrary ping url must be rejected");
            assert!(err.contains("Недопустимый URL"), "unexpected error for {bad_url}: {err}");
        }

        // safe_http rejects private IP and file://
        assert!(crate::safe_http::fetch_text_bounded("http://127.0.0.1:1001/", 1024, 2, false, &[]).await.is_err());
        assert!(crate::safe_http::fetch_text_bounded("file:///etc/passwd", 1024, 2, false, &[]).await.is_err());

        // safe_http rejects redirect to 127.0.0.1 when allow_private=false
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = axum::Router::new()
            .route(
                "/redir",
                axum::routing::get(|| async { axum::response::Redirect::temporary("http://127.0.0.1/secret") }),
            )
            .route(
                "/big",
                axum::routing::get(|| async { "A".repeat(4096) }),
            );
        let srv = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let redir_url = format!("http://127.0.0.1:{port}/redir");
        assert!(crate::safe_http::fetch_text_bounded(&redir_url, 1024, 2, false, &[]).await.is_err());

        // safe_http rejects oversized body even when allow_private=true
        let big_url = format!("http://127.0.0.1:{port}/big");
        let err = crate::safe_http::fetch_text_bounded(&big_url, 1024, 2, true, &[])
            .await
            .expect_err("oversized body must be rejected");
        assert!(err.contains("лимит") || err.contains("1024"), "unexpected error: {err}");
        srv.abort();
    }

    #[tokio::test]
    async fn regression_bug_009_import_node_rejects_top_level_yaml_injection() {
        // 1. Top-level YAML key injection payload must be rejected
        let injection = "  - name: ok\n    type: direct\nexternal-controller: 0.0.0.0:9090\nsecret: \"\"";
        assert!(
            sanitize_and_format_proxy_node_yaml(injection).is_err(),
            "top-level YAML key injection must be rejected"
        );
        assert!(
            sanitize_and_format_proxy_node_yaml("external-controller: 0.0.0.0:9090\nsecret: \"\"").is_err(),
            "mapping without name/type must be rejected"
        );
        assert!(
            sanitize_and_format_proxy_node_yaml("- name: a\n  type: vless\n- name: b\n  type: vless").is_err(),
            "multiple proxies in single import must be rejected"
        );

        // 2. Valid single node (mapping or 1-element sequence) is formatted cleanly under `  - `
        let formatted = sanitize_and_format_proxy_node_yaml("- name: test-node\n  type: vless\n  server: 1.2.3.4\n  port: 443")
            .expect("valid node YAML must succeed");
        assert!(formatted.starts_with("  - "), "formatted node must be indented sequence item: {formatted}");
        assert!(formatted.contains("test-node"));

        // 3. Full handler returns HTTP 400 Bad Request on top-level injection
        let cfg_arc = std::sync::Arc::new(tokio::sync::RwLock::new(std::sync::Arc::new(
            crate::config::AppConfig::default(),
        )));
        let state = AppState {
            config: cfg_arc.clone(),
            config_path: std::sync::Arc::new(std::env::temp_dir().join("xkeen_bug009_cfg.json")),
            http: reqwest::Client::new(),
            failover_log: std::sync::Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            config_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            antigravity: std::sync::Arc::new(crate::antigravity::AntigravityManager::new(cfg_arc)),
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };
        let resp = import_node(
            State(state),
            Json(ImportNodeRequest {
                yaml_content: injection.to_string(),
                target: "config".to_string(),
                provider_name: None,
            }),
        )
        .await;
        assert_eq!(resp.status(), axum::http::StatusCode::BAD_REQUEST);
    }

    #[test]
    fn regression_atomicity_07_execute_server_switch_reverts_on_whitelist_transition_failure() {
        let _cache_guard = crate::mihomo::PROXIES_CACHE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio test runtime");
        rt.block_on(async {
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let switched_log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let active_now: Arc<Mutex<String>> = Arc::new(Mutex::new("vps-1".to_string()));
        let log_srv = switched_log.clone();
        let active_srv = active_now.clone();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { break };
                let log_c = log_srv.clone();
                let act_c = active_srv.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let body_str = req.split("\r\n\r\n").nth(1).unwrap_or("");
                    let (status, body) = if first_line.starts_with("GET /proxies") {
                        let cur = act_c.lock().unwrap().clone();
                        let j = serde_json::json!({
                            "proxies": {
                                "PROXY": { "type": "Selector", "now": cur, "all": ["vps-1", "ru-bs [БС]"] },
                                "🛡️ Whitelist": { "type": "Selector", "now": "ru-bs [БС]", "all": ["vps-1", "ru-bs [БС]"] },
                                "vps-1": { "type": "Vless", "server": "1.1.1.1" },
                                "ru-bs [БС]": { "type": "Vless", "server": "2.2.2.2" }
                            }
                        })
                        .to_string();
                        ("200 OK", j)
                    } else if first_line.starts_with("GET /providers/proxies") {
                        ("200 OK", "{\"providers\":{}}".to_string())
                    } else if first_line.starts_with("PUT /proxies/") {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(body_str) {
                            if let Some(name) = v.get("name").and_then(|x| x.as_str()) {
                                log_c.lock().unwrap().push(name.to_string());
                                *act_c.lock().unwrap() = name.to_string();
                            }
                        }
                        ("204 No Content", String::new())
                    } else if first_line.starts_with("PUT /configs") {
                        // Симулируем отказ Mihomo reload при переходе в БС -> handle_whitelist_transition вернёт Err
                        ("500 Internal Server Error", "{\"message\":\"reload failed\"}".to_string())
                    } else {
                        ("204 No Content", String::new())
                    };
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.shutdown().await;
                });
            }
        });

        let root = std::env::temp_dir().join(format!("xkeen-atomicity07-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&root).unwrap();
        let yaml_path = root.join("config.yaml");
        let json_path = root.join("config.json");
        std::fs::write(
            &yaml_path,
            "mode: rule\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [vps-1, 'ru-bs [БС]']\nrules:\n  - MATCH,PROXY\n",
        )
        .unwrap();

        let mut cfg = crate::config::AppConfig::default();
        cfg.mihomo.host = "127.0.0.1".into();
        cfg.mihomo.port = port;
        cfg.mihomo.config_path = yaml_path.display().to_string();
        cfg.whitelist.enabled = false;
        crate::config::save(&json_path, &cfg).await.unwrap();

        let cfg_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg)));
        let state = AppState {
            config: cfg_arc.clone(),
            config_path: Arc::new(json_path),
            http: reqwest::Client::new(),
            failover_log: Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: Arc::new(tokio::sync::Mutex::new(())),
            config_lock: Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
            antigravity: Arc::new(crate::antigravity::AntigravityManager::new(cfg_arc)),
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };

        mihomo::invalidate_proxies_cache();
        let err = execute_server_switch_workflow(&state, "ru-bs [БС]")
            .await
            .expect_err("failed whitelist transition must fail server switch workflow");
        assert!(err.contains("белых списков"), "unexpected error: {err}");
        assert_eq!(
            active_now.lock().unwrap().as_str(),
            "vps-1",
            "Mihomo selector must be reverted to previous server on handle_whitelist_transition error"
        );
        let history = switched_log.lock().unwrap().clone();
        assert!(
            history.iter().any(|s| s == "ru-bs [БС]") && history.last().map(String::as_str) == Some("vps-1"),
            "expected switch to ru-bs [БС] followed by revert to vps-1, got {history:?}"
        );
        assert!(
            !state.cfg_snapshot().await.whitelist.enabled,
            "config.json must stay rolled back when whitelist transition fails"
        );

        srv.abort();
        let _ = std::fs::remove_dir_all(&root);
        });
    }

    #[test]
    fn regression_bug_125_flow_extension_embedded_has_priority_over_disk() {
        let picked = pick_flow_extension_bytes(Some(b"new".to_vec()), Some(b"stale".to_vec()));
        assert_eq!(picked.as_deref(), Some(&b"new"[..]));
        let fallback = pick_flow_extension_bytes(None, Some(b"disk".to_vec()));
        assert_eq!(fallback.as_deref(), Some(&b"disk"[..]));
        assert!(pick_flow_extension_bytes(None, None).is_none());
    }

    #[test]
    fn regression_bug_168_speedtest_second_call_fails_fast() {
        let lock = tokio::sync::Mutex::new(());
        let first = try_acquire_speedtest(&lock);
        assert!(first.is_ok());
        let t0 = std::time::Instant::now();
        assert!(try_acquire_speedtest(&lock).is_err(), "second speedtest must be rejected immediately");
        assert!(t0.elapsed() < std::time::Duration::from_millis(100));
        drop(first);
        assert!(try_acquire_speedtest(&lock).is_ok());
    }
}
