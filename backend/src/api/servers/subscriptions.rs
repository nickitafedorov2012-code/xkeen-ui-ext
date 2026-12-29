use axum::extract::State;
use axum::response::{IntoResponse, Json, Response};
use serde::Deserialize;
use serde_json::json;

use crate::api::{api_err, api_ok};
use crate::{log_i, log_w, mihomo, transaction::ConfigTx, AppState};
#[derive(Deserialize)]
pub struct RenameProviderReq {
    #[serde(alias = "id")]
    pub provider_id: String,
    pub alias: String,
}

/// GET /api/providers — список подписок с именами и метаданными
pub async fn get_providers(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    // Актуализируем активного провайдера для фонового учета дельты
    if let Ok(Some(act_srv)) = mihomo::get_active_server(&state.http, &cfg).await {
        crate::traffic::set_active_provider_id(act_srv.provider);
    }
    match mihomo::get_providers_info(&state.http, &cfg).await {
        Ok(providers) => {
            let list: Vec<serde_json::Value> = providers
                .into_iter()
                .map(|p| {
                    let is_wl = crate::failover::is_whitelist_server_full(&p.name, &p.id, Some(&p.id), &cfg);
                    let live_delta = crate::traffic::get_provider_live_delta(&p.id);

                    // Если есть квота (total_bytes), вычисляем actual used (baseline + live_delta) и accurate remaining
                    // Строго официальный отчёт провайдера (Geodema) без двойного начисления локальной дельты
                    let official_used = p.upload_bytes.unwrap_or(0).saturating_add(p.download_bytes.unwrap_or(0));
                    let remaining_bytes = p.total_bytes.map(|tot| tot.saturating_sub(official_used));

                    let mut val = serde_json::to_value(&p).unwrap_or_default();
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert("is_whitelist".to_string(), serde_json::Value::Bool(is_wl));
                        obj.insert("live_delta_bytes".to_string(), json!(live_delta));
                        obj.insert("actual_used_bytes".to_string(), json!(official_used));
                        obj.insert("remaining_bytes".to_string(), json!(remaining_bytes));
                    }
                    val
                })
                .collect();
            api_ok(json!({
                "providers": list,
                "whitelist_providers": cfg.whitelist_providers,
            }))
        }
        Err(e) => api_err(e),
    }
}

/// POST /api/providers/rename — переименование подписки
pub async fn rename_provider(State(state): State<AppState>, Json(req): Json<RenameProviderReq>) -> Response {
    let pid = req.provider_id.trim().to_string();
    if pid.is_empty() {
        return api_err("ID подписки не может быть пустым");
    }
    let alias = req.alias.trim().to_string();
    if let Err(e) = state
        .update_config(|new_cfg| {
            if alias.is_empty() {
                new_cfg.provider_aliases.remove(&pid);
            } else {
                new_cfg.provider_aliases.insert(pid.clone(), alias.clone());
            }
        })
        .await
    {
        return api_err(format!("Ошибка сохранения: {e}"));
    }
    let label = if alias.is_empty() {
        format!("Сброшено имя подписки '{pid}'")
    } else {
        format!("Подписка '{pid}' переименована в '{alias}'")
    };
    api_ok(json!({ "saved": true, "message": label, "provider_id": pid, "alias": alias }))
}

#[derive(Deserialize)]
pub struct ToggleProviderReq {
    #[serde(alias = "id")]
    pub provider_id: String,
    pub enabled: Option<bool>,
}

/// POST /api/providers/toggle — быстрое включение/отключение подписки
pub async fn toggle_provider(State(state): State<AppState>, Json(req): Json<ToggleProviderReq>) -> Response {
    let pid = req.provider_id.trim().to_string();
    if pid.is_empty() {
        return api_err("ID подписки не может быть пустым");
    }

    let mut tx = match ConfigTx::begin(&state).await {
        Ok(t) => t,
        Err(e) => return api_err(format!("Ошибка захвата транзакции: {e}")),
    };

    let is_currently_disabled = tx.config().disabled_providers.iter().any(|p| p.eq_ignore_ascii_case(&pid));
    let target_enabled = req.enabled.unwrap_or(is_currently_disabled);

    if target_enabled {
        tx.config_mut().disabled_providers.retain(|p| !p.eq_ignore_ascii_case(&pid));
    } else if !is_currently_disabled {
        tx.config_mut().disabled_providers.push(pid.clone());
    }

    let yaml = match tx.read_yaml().await {
        Ok(y) => y,
        Err(e) => return api_err(e),
    };

    let synced_yaml = match crate::routing::sync_disabled_providers_in_yaml(&yaml, &tx.config().disabled_providers) {
        Ok(y) => y,
        Err(e) => return api_err(e),
    };

    let (routed_yaml, _) = match crate::routing::apply_routing(&synced_yaml, tx.config()) {
        Ok(r) => r,
        Err(e) => return api_err(e),
    };

    if let Err(e) = tx.set_yaml(routed_yaml) {
        return api_err(format!("Ошибка валидации YAML: {e}"));
    }

    if let Err(e) = tx.commit_and_reload().await {
        return api_err(format!("Ошибка сохранения и перезагрузки: {e}"));
    }

    let disabled_list = state.config.read().await.disabled_providers.clone();
    let label = if target_enabled {
        format!("Подписка '{pid}' включена")
    } else {
        format!("Подписка '{pid}' отключена")
    };
    api_ok(json!({
        "saved": true,
        "message": label,
        "provider_id": pid,
        "enabled": target_enabled,
        "disabled_providers": disabled_list,
    }))
}

#[derive(Deserialize)]
pub struct UpdateProviderReq {
    #[serde(alias = "id")]
    pub provider_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderKind {
    #[cfg(test)]
    Http,
    MobileFile,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderUpdateAction {
    #[cfg(test)]
    KeepHttp,
    SaveConvertedFile,
    Reject(String),
}

/// Решение о действии при ручном обновлении подписки (баг A-13):
/// обычный HTTP-провайдер никогда не переводится неявно в `type: file`.
pub fn provider_update_action(
    provider_kind: ProviderKind,
    body_kind: SubscriptionBodyKind,
) -> ProviderUpdateAction {
    match (provider_kind, body_kind) {
        (ProviderKind::MobileFile, SubscriptionBodyKind::Base64OrUri) => {
            ProviderUpdateAction::SaveConvertedFile
        }
        (ProviderKind::MobileFile, SubscriptionBodyKind::NativeYaml) => {
            ProviderUpdateAction::Reject(
                "Мобильная подписка вернула YAML-файл вместо списка серверов".to_string(),
            )
        }
        #[cfg(test)]
        (ProviderKind::Http, SubscriptionBodyKind::NativeYaml)
        | (ProviderKind::Http, SubscriptionBodyKind::Base64OrUri) => {
            ProviderUpdateAction::KeepHttp
        }
        (_, SubscriptionBodyKind::Unknown) => ProviderUpdateAction::Reject(
            "Подписка вернула пустой или непонятный ответ — обновление отклонено".to_string(),
        ),
    }
}

/// POST /api/providers/update — принудительное обновление подписки/подписок
pub async fn update_provider(State(state): State<AppState>, Json(req): Json<UpdateProviderReq>) -> Response {
    let cfg = state.config.read().await.clone();

    let yaml_content = tokio::fs::read_to_string(&cfg.mihomo.config_path).await.unwrap_or_default();
    let provider_hwids = crate::routing::parse_provider_hwids(&yaml_content);

    if let Some(pid) = req.provider_id.filter(|p| !p.trim().is_empty()) {
        let hwid = provider_hwids.get(&pid).map(|s| s.as_str());
        // 1. Мобильные подписки (зарегистрированные пользователем в mobile_provider_urls)
        // BUG-220: поддерживаем fallback на fleet.managed_provider_mirrors при обновлении одиночного pid
        if let Some(mobile_url) = cfg.mobile_provider_urls.get(&pid) {
            let candidate_urls =
                collect_provider_sync_urls(mobile_url, cfg.fleet.managed_provider_mirrors.get(&pid));
            match try_refresh_provider_urls(&candidate_urls, |url| {
                let st = state.clone();
                let pid_owned = pid.clone();
                let hwid_owned = hwid.map(|s| s.to_string());
                async move {
                    refresh_mobile_sub(&st, &pid_owned, &url, hwid_owned.as_deref()).await
                }
            })
            .await
            {
                Ok((_used_url, count)) => {
                    let _ = mihomo::force_update_provider(&state.http, &cfg, &pid).await;
                    return api_ok(json!({ "updated": 1, "message": format!("Мобильная подписка '{pid}' обновлена ({count} серверов)") }));
                }
                Err(e) => return api_err(format!("Ошибка обновления мобильной подписки '{pid}': {e}")),
            }
        }

        // 2. Обычный HTTP-провайдер остаётся type: http и обновляется штатно через Mihomo (баг A-13)
        match mihomo::force_update_provider(&state.http, &cfg, &pid).await {
            Ok(_) => api_ok(json!({ "updated": 1, "message": format!("Подписка '{pid}' обновлена") })),
            Err(e) => api_err(format!("Ошибка обновления подписки '{pid}': {e}")),
        }
    } else {
        let mobile_count = sync_all_mobile_providers(&state).await;
        let count = mihomo::force_update_all_providers(&state.http, &cfg).await;
        api_ok(json!({ "updated": count + mobile_count, "message": format!("Обновлено подписок: {}", count + mobile_count) }))
    }
}

/// Разделение вывода curl -i на HTTP-заголовки (включая мультиблочные заголовки CONNECT-прокси) и тело
pub fn split_curl_response(raw: &str) -> (Option<crate::mihomo::SubscriptionUserinfo>, String) {
    let mut curr = raw;
    let mut userinfo = None;

    // Цикл пропускает все блоки HTTP-заголовков (включая HTTP/1.1 200 Connection established от прокси и редиректы)
    while !curr.is_empty() {
        let trimmed_leading = curr.trim_start_matches(['\r', '\n']);
        let lower = trimmed_leading.to_ascii_lowercase();
        if !lower.starts_with("http/") {
            break;
        }

        // Ищем конец текущего блока заголовков
        let sep_info = ["\r\n\r\n", "\n\n", "\r\r"]
            .iter()
            .filter_map(|sep| trimmed_leading.find(sep).map(|pos| (pos, sep.len())))
            .min_by_key(|&(pos, _)| pos);

        if let Some((pos, sep_len)) = sep_info {
            let header_block = &trimmed_leading[..pos];
            if userinfo.is_none() {
                userinfo = header_block
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("subscription-userinfo:"))
                    .and_then(|l| l.split_once(':').map(|(_, v)| v.trim()))
                    .and_then(crate::mihomo::parse_subscription_userinfo_str);
            }
            curr = &trimmed_leading[pos + sep_len..];
        } else {
            break;
        }
    }

    // Если всё ещё остался префикс до структуры тела (например, в случае нестандартных прокси)
    let body_str = if let Some(bracket_pos) = curr.find("\n[") {
        &curr[bracket_pos + 1..]
    } else if let Some(brace_pos) = curr.find("\n{") {
        &curr[brace_pos + 1..]
    } else if let Some(proxies_pos) = curr.find("\nproxies:") {
        &curr[proxies_pos + 1..]
    } else {
        curr
    };

    if userinfo.is_none() {
        userinfo = raw.lines()
            .find(|l| l.to_ascii_lowercase().starts_with("subscription-userinfo:"))
            .and_then(|l| l.split_once(':').map(|(_, v)| v.trim()))
            .and_then(crate::mihomo::parse_subscription_userinfo_str);
    }

    (userinfo, body_str.trim().to_string())
}

fn curl_escape_value(v: &str) -> String {
    v.replace(['\r', '\n'], "")
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

/// Аргументы запуска curl для загрузки мобильной подписки без утечки URL/HWID в argv (`ps`).
/// H-13: без `-L` (редиректы на внутренние IP пресекаются, при 3xx используется `safe_http`).
pub fn build_curl_args() -> Vec<String> {
    vec![
        "-s".to_string(),
        "-i".to_string(),
        "-f".to_string(),
        "--proto".to_string(),
        "=http,https".to_string(),
        "--max-filesize".to_string(),
        "5242880".to_string(),
        "--max-time".to_string(),
        "8".to_string(),
        "-K".to_string(),
        "-".to_string(),
    ]
}

/// Конфиг для `curl -K -` (передаётся через stdin, скрывая URL, User-Agent и x-hwid от `ps`).
pub fn build_curl_stdin_config(url: &str, proxy_url: &str, ua: &str, hwid: Option<&str>) -> String {
    let mut lines = vec![
        format!("url = \"{}\"", curl_escape_value(url)),
        format!("proxy = \"{}\"", curl_escape_value(proxy_url)),
        format!("header = \"User-Agent: {}\"", curl_escape_value(ua)),
    ];
    if let Some(h) = hwid.filter(|s| !s.is_empty()) {
        lines.push(format!("header = \"x-hwid: {}\"", curl_escape_value(h)));
    }
    lines.join("\n")
}

/// Атомарная запись сконвертированного файла мобильного провайдера (tmp + rename).
/// Пропускает запись на диск, если содержимое байт-в-байт не изменилось (бережет USB/NAND).
pub async fn write_mobile_provider_yaml_atomic(
    prov_path: &std::path::Path,
    conv_yaml: &str,
) -> Result<(), String> {
    if let Ok(existing) = tokio::fs::read_to_string(prov_path).await {
        if existing == conv_yaml {
            return Ok(());
        }
    }
    crate::api::atomic_write_file(prov_path, conv_yaml)
        .await
        .map_err(|e| format!("Запись {}: {e}", prov_path.display()))
}

/// Загрузка мобильной подписки (V2Ray/JSON/Base64) и сохранение в ./providers/{id}.yaml.
/// Для RU-облака (`is_ru_cloud_url`) сразу идёт через `ru_cloud` мимо прокси Mihomo;
/// для остальных URL таймаут через прокси <= 8 с с переходом на прямой маршрут.
pub async fn refresh_mobile_sub(state: &AppState, id: &str, url: &str, hwid: Option<&str>) -> Result<usize, String> {
    crate::safe_http::validate_public_url(url)?;
    let ua = "v2rayNG/1.8.12";
    let (proxy_url, resolved_hwid) = {
        let cfg = state.config.read().await;
        let h = hwid
            .filter(|h| !h.is_empty())
            .map(|s| s.to_string())
            .or_else(|| cfg.mobile_provider_hwids.get(id).cloned());
        (cfg.mihomo_proxy_url(), h)
    };

    let (mut header_userinfo, text) = if crate::ru_cloud::is_ru_cloud_url(url) {
        let wan = crate::ru_cloud::discover_direct_wan(state).await?;
        let bytes = crate::ru_cloud::fetch_bytes(&wan, url, crate::fleet::manifest::MAX_SUBSCRIPTION_BYTES).await?;
        let s = String::from_utf8_lossy(&bytes).into_owned();
        (None, s)
    } else {
        // 1. Сначала пробуем получить подписку через системный curl роутера (/opt/bin/curl или curl) с таймаутом <= 8 с
        let curl_bin = if std::path::Path::new("/opt/bin/curl").exists() {
            "/opt/bin/curl"
        } else {
            "curl"
        };
        let mut cmd = tokio::process::Command::new(curl_bin);
        cmd.args(build_curl_args())
            .kill_on_drop(true)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let stdin_cfg = build_curl_stdin_config(url, &proxy_url, ua, resolved_hwid.as_deref());
        let curl_output = match cmd.spawn() {
            Ok(mut child) => {
                if let Some(mut stdin) = child.stdin.take() {
                    use tokio::io::AsyncWriteExt;
                    let _ = stdin.write_all(stdin_cfg.as_bytes()).await;
                    let _ = stdin.shutdown().await;
                }
                match tokio::time::timeout(std::time::Duration::from_secs(8), child.wait_with_output()).await {
                    Ok(res) => res,
                    Err(_) => Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "curl timeout")),
                }
            }
            Err(e) => Err(e),
        };

        if let Ok(out) = curl_output {
            if out.status.success() && !out.stdout.is_empty() {
                let full_str = String::from_utf8_lossy(&out.stdout).to_string();
                let is_redirect = full_str
                    .lines()
                    .next()
                    .is_some_and(|l| l.starts_with("HTTP/") && (l.contains(" 301 ") || l.contains(" 302 ") || l.contains(" 303 ") || l.contains(" 307 ") || l.contains(" 308 ")));
                if is_redirect {
                    // H-13: 3xx передаём в safe_http, который проверяет каждый хоп через validate_public_url
                    (None, String::new())
                } else {
                    split_curl_response(&full_str)
                }
            } else {
                (None, String::new())
            }
        } else {
            (None, String::new())
        }
    };

    let text = if text.is_empty() {
        let mut hdrs: Vec<(&str, &str)> = vec![("User-Agent", ua)];
        if let Some(ref h) = resolved_hwid {
            hdrs.push(("x-hwid", h.as_str()));
        }
        crate::safe_http::fetch_text_bounded(url, 5 * 1024 * 1024, 15, false, &hdrs).await?
    } else {
        text
    };

    // BUG-220: классифицируем реальное тело подписки перед конвертацией (ветки NativeYaml/Unknown достижимы)
    let body_kind = detect_subscription_body_kind(&text);
    match provider_update_action(ProviderKind::MobileFile, body_kind) {
        ProviderUpdateAction::SaveConvertedFile => {}
        ProviderUpdateAction::Reject(reason) => return Err(reason),
        #[cfg(test)]
        ProviderUpdateAction::KeepHttp => {}
    }

    // Если основной запрос (например, с UA v2rayNG) не вернул заголовок Subscription-Userinfo,
    // делаем лёгкий запрос (GET с Range: bytes=0-0) с ClashMeta UA через активный прокси Mihomo (BUG-220:
    // на мобильном модеме с белыми списками прямой непроксированный запрос висел 6 секунд).
    if header_userinfo.is_none() && !crate::ru_cloud::is_ru_cloud_url(url) {
        let meta_client = if !proxy_url.is_empty() {
            reqwest::Proxy::all(&proxy_url).ok().and_then(|p| {
                reqwest::Client::builder()
                    .proxy(p)
                    .connect_timeout(std::time::Duration::from_secs(3))
                    .timeout(std::time::Duration::from_secs(4))
                    .redirect(reqwest::redirect::Policy::none())
                    .build()
                    .ok()
            })
        } else {
            crate::safe_http::build_safe_client(3, false).ok()
        };
        if let Some(client) = meta_client {
            let clash_ua = "ClashMeta/1.19.24";
            let mut meta_builder = client
                .get(url)
                .header("User-Agent", clash_ua)
                .header("Range", "bytes=0-0");
            if let Some(ref h) = resolved_hwid {
                meta_builder = meta_builder.header("x-hwid", h.as_str());
            }
            if let Ok(meta_resp) = meta_builder.send().await {
                let u = meta_resp
                    .headers()
                    .iter()
                    .find(|(k, _)| k.as_str().eq_ignore_ascii_case("subscription-userinfo"))
                    .and_then(|(_, v)| v.to_str().ok())
                    .and_then(crate::mihomo::parse_subscription_userinfo_str);
                if u.is_some() {
                    header_userinfo = u;
                }
            }
        }
    }
    let (mut conv_yaml, count) = crate::subscription_parser::convert_subscription_to_mihomo_yaml(&text)?;
    let prov_dir = std::path::Path::new(&state.config.read().await.mihomo.config_path)
        .parent()
        .map(|p| p.join("providers"))
        .unwrap_or_else(|| std::path::PathBuf::from("/opt/etc/mihomo/providers"));
    let prov_path = prov_dir.join(format!("{id}.yaml"));
    if let Some(parent) = prov_path.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }

    // Preservation and injection of Subscription-Userinfo
    let final_userinfo = if let Some(u) = header_userinfo {
        crate::traffic::reset_provider_live_delta(id);
        Some(u)
    } else if let Some(u) = crate::mihomo::extract_subscription_userinfo_from_body(&text) {
        crate::traffic::reset_provider_live_delta(id);
        Some(u)
    } else if let Ok(existing_yaml) = tokio::fs::read_to_string(&prov_path).await {
        crate::mihomo::extract_subscription_userinfo_from_body(&existing_yaml)
    } else {
        None
    };

    if let Some(ref u) = final_userinfo {
        conv_yaml = crate::mihomo::inject_or_replace_userinfo_in_yaml(&conv_yaml, u);
    }

    write_mobile_provider_yaml_atomic(&prov_path, &conv_yaml).await?;
    Ok(count)
}

/// Фоновое автообновление и автомиграция всех мобильных подписок:
/// Проверяет зарегистрированные mobile_provider_urls, а также автоматически мигрирует
/// любые HTTP-провайдеры, отдающие V2Ray/JSON подписки, в локальный type: file.
/// Фоновое обновление мобильных подписок (баг 80): только те, что пользователь сам перевёл в мобильный
/// формат (mobile_provider_urls). Обычные http-провайдеры Mihomo обновляет сам, их тип не меняется.
/// Канонический алиас для фонового обновления всех мобильных подписок (используется Fleet-агентом).
pub async fn refresh_all_mobile_subs(state: &AppState) -> usize {
    sync_all_mobile_providers(state).await
}

const MAX_PROVIDER_MIRROR_URLS: usize = 4;

/// Собирает до `MAX_PROVIDER_MIRROR_URLS` (4) уникальных URL для обновления мобильного провайдера:
/// основной `mobile_url` + запасные зеркала из `fleet.managed_provider_mirrors`.
pub fn collect_provider_sync_urls(primary_url: &str, mirrors: Option<&Vec<String>>) -> Vec<String> {
    let mut out = Vec::new();
    let p = primary_url.trim();
    if !p.is_empty() {
        out.push(p.to_string());
    }
    if let Some(list) = mirrors {
        for raw in list {
            if out.len() >= MAX_PROVIDER_MIRROR_URLS {
                break;
            }
            let u = raw.trim();
            if !u.is_empty() && !out.iter().any(|x| x == u) {
                out.push(u.to_string());
            }
        }
    }
    out
}

/// Пытается обновить провайдер по списку URL (не более `MAX_PROVIDER_MIRROR_URLS` = 4).
/// Возвращает `(успешный_url, число_серверов)` при первом успешном ответе, иначе последнюю ошибку.
pub(crate) async fn try_refresh_provider_urls<F, Fut>(
    urls: &[String],
    mut refresh_fn: F,
) -> Result<(String, usize), String>
where
    F: FnMut(String) -> Fut,
    Fut: std::future::Future<Output = Result<usize, String>>,
{
    let mut last_err = "Список URL подписки пуст".to_string();
    for url in urls.iter().take(MAX_PROVIDER_MIRROR_URLS) {
        match refresh_fn(url.clone()).await {
            Ok(count) => return Ok((url.clone(), count)),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

pub async fn sync_all_mobile_providers(state: &AppState) -> usize {
    let cfg = state.config.read().await.clone();
    let yaml_content = tokio::fs::read_to_string(&cfg.mihomo.config_path).await.unwrap_or_default();
    let provider_hwids = crate::routing::parse_provider_hwids(&yaml_content);

    let mut mobile_count = 0;
    for (pid, mobile_url) in &cfg.mobile_provider_urls {
        let hwid = provider_hwids
            .get(pid)
            .map(|s| s.as_str())
            .or_else(|| cfg.mobile_provider_hwids.get(pid).map(|s| s.as_str()));
        let candidate_urls =
            collect_provider_sync_urls(mobile_url, cfg.fleet.managed_provider_mirrors.get(pid));
        if let Ok((_used_url, count)) = try_refresh_provider_urls(&candidate_urls, |url| async move {
            let res = refresh_mobile_sub(state, pid, &url, hwid).await;
            if let Err(ref e) = res {
                log_w!("[MOBILE-SUB] Ошибка обновления '{pid}' по {url}: {e}");
            }
            res
        })
        .await
        {
            let _ = mihomo::force_update_provider(&state.http, &cfg, pid).await;
            log_i!("[MOBILE-SUB] ✓ Мобильная подписка '{pid}' обновлена ({count} серверов)");
            mobile_count += 1;
        }
    }
    mobile_count
}

#[derive(Deserialize)]
pub struct AddProviderReq {
    pub id: String,
    pub url: String,
    pub name: Option<String>,
    pub hwid: Option<String>,
    pub user_agent: Option<String>,
    pub append_hwid_to_url: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubscriptionBodyKind {
    NativeYaml,
    Base64OrUri,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderPath {
    NativeHttp,
    MobileFile,
}

/// Нейтральный User-Agent по умолчанию для обычных подписок (`clash.meta`/`mihomo`),
/// `v2rayNG` используется только при явном выборе пользователя (баг 81).
pub fn default_provider_user_agent(explicit_ua: Option<&str>) -> &str {
    explicit_ua
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("clash.meta/mihomo")
}

/// Определение формата тела подписки (нативный Clash/Mihomo YAML vs Base64/URI-список).
pub fn detect_subscription_body_kind(body: &str) -> SubscriptionBodyKind {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return SubscriptionBodyKind::Unknown;
    }
    if crate::subscription_parser::is_v2ray_or_base64_subscription(trimmed) {
        return SubscriptionBodyKind::Base64OrUri;
    }
    if trimmed.lines().any(|l| {
        let lt = l.trim_start();
        lt.starts_with("proxies:") || lt.starts_with("proxy-groups:")
    }) {
        return SubscriptionBodyKind::NativeYaml;
    }
    SubscriptionBodyKind::Unknown
}

/// Выбор пути добавления провайдера по явному мобильному UA и типу тела подписки (баг 81).
pub fn choose_provider_path(explicit_mobile_ua: bool, body_kind: SubscriptionBodyKind) -> ProviderPath {
    match body_kind {
        SubscriptionBodyKind::NativeYaml => ProviderPath::NativeHttp,
        SubscriptionBodyKind::Base64OrUri => ProviderPath::MobileFile,
        SubscriptionBodyKind::Unknown => {
            if explicit_mobile_ua {
                ProviderPath::MobileFile
            } else {
                ProviderPath::NativeHttp
            }
        }
    }
}

/// POST /api/providers/add — добавление новой подписки в config.yaml
pub async fn add_provider(State(state): State<AppState>, Json(req): Json<AddProviderReq>) -> Response {
    let id = req.id.trim();
    let raw_url = req.url.trim();
    if id.is_empty() || raw_url.is_empty() {
        return api_err("ID и URL подписки не могут быть пустыми");
    }
    if !crate::config::is_valid_provider_id(id) {
        return api_err("Некорректный ID подписки: разрешены только символы [a-zA-Z0-9_-], длина до 64 символов");
    }

    let hwid_trimmed = req.hwid.as_deref().map(str::trim).filter(|h| !h.is_empty());
    let mut final_url = raw_url.to_string();
    if req.append_hwid_to_url.unwrap_or(false) {
        if let Some(h) = hwid_trimmed {
            if !final_url.contains("hwid=") {
                let sep = if final_url.contains('?') { '&' } else { '?' };
                final_url.push(sep);
                final_url.push_str(&format!("hwid={h}"));
            }
        }
    }

    if let Err(e) = crate::safe_http::validate_public_url(&final_url) {
        return api_err(format!("Недопустимый URL подписки: {e}"));
    }

    // Проверяем, является ли подписка мобильной V2Ray/Base64: только по явному мобильному UA или по факту формата тела (баг 81)
    let mut mobile_yaml_opt: Option<(String, usize)> = None;
    let is_explicit_mobile_ua = req.user_agent.as_deref().is_some_and(|u| {
        let l = u.to_lowercase();
        l.contains("v2ray") || l.contains("happ") || l.contains("singbox") || l.contains("sing-box")
    });

    {
        let ua = default_provider_user_agent(req.user_agent.as_deref());
        let mut hdrs: Vec<(&str, &str)> = vec![("User-Agent", ua)];
        if let Some(h) = hwid_trimmed {
            hdrs.push(("x-hwid", h));
        }
        if let Ok(text) = crate::safe_http::fetch_text_bounded(&final_url, 5 * 1024 * 1024, 15, false, &hdrs).await {
            let body_kind = detect_subscription_body_kind(&text);
            if choose_provider_path(is_explicit_mobile_ua, body_kind) == ProviderPath::MobileFile
                && body_kind == SubscriptionBodyKind::Base64OrUri
            {
                if let Ok((mut conv_yaml, count)) = crate::subscription_parser::convert_subscription_to_mihomo_yaml(&text) {
                    if let Some(ref u) = crate::mihomo::extract_subscription_userinfo_from_body(&text) {
                        conv_yaml = crate::mihomo::inject_or_replace_userinfo_in_yaml(&conv_yaml, u);
                    }
                    mobile_yaml_opt = Some((conv_yaml, count));
                }
            }
        }
    }

    let mut tx = match ConfigTx::begin(&state).await {
        Ok(t) => t,
        Err(e) => return api_err(format!("Ошибка захвата транзакции: {e}")),
    };

    let yaml = match tx.read_yaml().await {
        Ok(y) => y,
        Err(e) => return api_err(e),
    };

    let (mut new_yaml, parsed_mobile_count) = if let Some((conv_yaml, count)) = mobile_yaml_opt {
        let providers_dir = std::path::Path::new(&tx.config().mihomo.config_path)
            .parent()
            .map(|p| p.join("providers"))
            .unwrap_or_else(|| std::path::PathBuf::from("/opt/etc/mihomo/providers"));
        let prov_file = providers_dir.join(format!("{id}.yaml"));
        if let Err(e) = tx.set_extra_file(&prov_file, conv_yaml, true).await {
            return api_err(format!("Ошибка подготовки файла провайдера: {e}"));
        }
        let ny = match crate::routing::add_file_provider_to_yaml(
            &yaml,
            id,
            &format!("./providers/{id}.yaml"),
            Some(tx.config().health_check_url()),
            Some(tx.config().mihomo.health_check_interval),
        ) {
            Ok(y) => y,
            Err(e) => return api_err(e),
        };
        tx.config_mut().mobile_provider_urls.insert(id.to_string(), final_url.clone());
        if let Some(h) = hwid_trimmed {
            tx.config_mut().mobile_provider_hwids.insert(id.to_string(), h.to_string());
        }
        (ny, Some(count))
    } else {
        let ny = match crate::routing::add_provider_to_yaml_full(
            &yaml,
            id,
            &final_url,
            Some(tx.config().health_check_url()),
            Some(tx.config().mihomo.health_check_interval),
            hwid_trimmed,
            req.user_agent.as_deref(),
        ) {
            Ok(y) => y,
            Err(e) => return api_err(e),
        };
        (ny, None)
    };

    tx.config_mut().disabled_providers.retain(|p| !p.eq_ignore_ascii_case(id));
    new_yaml = crate::routing::add_provider_to_proxy_groups(&new_yaml, id);
    new_yaml = crate::routing::ensure_default_routing_rules(&new_yaml, tx.config());
    if let Ok((routed_yaml, _)) = crate::routing::apply_routing(&new_yaml, tx.config()) {
        new_yaml = routed_yaml;
    }

    if let Err(e) = tx.set_yaml(new_yaml) {
        return api_err(format!("Ошибка валидации YAML: {e}"));
    }

    // Если указано пользовательское имя — сохраняем псевдоним
    if let Some(alias) = req.name.filter(|n| !n.trim().is_empty()) {
        tx.config_mut().provider_aliases.insert(id.to_string(), alias.trim().to_string());
    }

    if let Err(e) = tx.commit_and_reload().await {
        return api_err(format!("Ошибка сохранения и применения подписки: {e}"));
    }

    let cfg = state.config.read().await.clone();
    let _ = mihomo::force_update_provider(&state.http, &cfg, id).await;

    let msg = if let Some(count) = parsed_mobile_count {
        format!("Мобильная подписка '{id}' (V2Ray / Base64) успешно добавлена ({count} серверов с именами как на телефоне)")
    } else {
        format!("Подписка '{id}' успешно добавлена")
    };

    api_ok(json!({ "added": true, "message": msg }))
}

#[derive(Deserialize)]
pub struct DeleteProviderReq {
    #[serde(alias = "provider_id")]
    pub id: String,
}

/// POST /api/providers/delete — удаление подписки из config.yaml
pub async fn delete_provider(State(state): State<AppState>, Json(req): Json<DeleteProviderReq>) -> Response {
    let id = req.id.trim();
    if !crate::config::is_valid_provider_id(id) {
        return crate::api::api_err_bad_request(
            "Некорректный ID подписки: допустимы только латиница, цифры, '_' и '-'",
        );
    }
    if !crate::config::is_valid_provider_id(id) {
        return api_err("Некорректный ID подписки: разрешены только символы [a-zA-Z0-9_-], длина до 64 символов");
    }

    let mut tx = match ConfigTx::begin(&state).await {
        Ok(t) => t,
        Err(e) => return api_err(format!("Ошибка захвата транзакции: {e}")),
    };

    if tx.config().fleet.sealed
        && tx
            .config()
            .fleet
            .managed_providers
            .iter()
            .any(|m| m.eq_ignore_ascii_case(id))
    {
        return (
            axum::http::StatusCode::FORBIDDEN,
            Json(json!({
                "success": false,
                "error": format!("Конфигурация опломбирована (fleet.sealed = true): удаление управляемой подписки '{id}' запрещено")
            })),
        )
            .into_response();
    }

    let yaml = match tx.read_yaml().await {
        Ok(y) => y,
        Err(e) => return api_err(e),
    };

    let new_yaml = match crate::routing::delete_provider_from_yaml(&yaml, id) {
        Ok(y) => y,
        Err(e) => return api_err(e),
    };

    if let Err(e) = tx.set_yaml(new_yaml) {
        return api_err(format!("Ошибка валидации YAML: {e}"));
    }

    // Удаляем псевдоним, фильтры и все ссылки на подписку из AppConfig (BUG-126)
    tx.config_mut().provider_aliases.remove(id);
    tx.config_mut().provider_filters.remove(id);
    tx.config_mut().mobile_provider_urls.remove(id);
    tx.config_mut().mobile_provider_hwids.remove(id);
    tx.config_mut().disabled_providers.retain(|p| !p.eq_ignore_ascii_case(id));
    tx.config_mut().whitelist_providers.retain(|p| !p.eq_ignore_ascii_case(id));
    tx.config_mut().fleet.managed_provider_mirrors.remove(id);

    // Atomicity #14: вычисляем каталог провайдеров из cfg.mihomo.config_path (а не хардкод /opt/etc/mihomo)
    // и удаляем кэш-файлы строго ДО освобождения ConfigTx (config_lock + routing_lock), чтобы исключить гонку с add_provider.
    let prov_dir = std::path::Path::new(&tx.config().mihomo.config_path)
        .parent()
        .map(|p| p.join("providers"))
        .unwrap_or_else(|| std::path::PathBuf::from("/opt/etc/mihomo/providers"));

    if let Err(e) = tx.commit_and_reload().await {
        return api_err(format!("Ошибка сохранения config.yaml: {e}"));
    }

    let prov_cache_yaml = prov_dir.join(format!("{id}.yaml"));
    let prov_cache_json = prov_dir.join(format!("{id}.json"));
    let _ = tokio::fs::remove_file(&prov_cache_yaml).await;
    let _ = tokio::fs::remove_file(&prov_cache_json).await;
    drop(tx);

    api_ok(json!({ "deleted": true, "message": format!("Подписка '{id}' успешно удалена") }))
}

#[derive(Deserialize)]
pub struct UpdateProviderHwidReq {
    pub id: String,
    pub hwid: Option<String>,
}

/// POST /api/providers/hwid — обновление или удаление HWID подписки в config.yaml
pub async fn update_provider_hwid(
    State(state): State<AppState>,
    Json(req): Json<UpdateProviderHwidReq>,
) -> Response {
    let id = req.id.trim();
    if !crate::config::is_valid_provider_id(id) {
        return crate::api::api_err_bad_request(
            "Некорректный ID подписки: допустимы только латиница, цифры, '_' и '-'",
        );
    }

    let mut tx = match ConfigTx::begin(&state).await {
        Ok(t) => t,
        Err(e) => return api_err(format!("Ошибка захвата транзакции: {e}")),
    };

    if tx.config().fleet.sealed
        && tx
            .config()
            .fleet
            .managed_providers
            .iter()
            .any(|m| m.eq_ignore_ascii_case(id))
    {
        return (
            axum::http::StatusCode::FORBIDDEN,
            Json(json!({
                "success": false,
                "error": format!("Конфигурация опломбирована (fleet.sealed = true): изменение HWID управляемой подписки '{id}' запрещено")
            })),
        )
            .into_response();
    }

    let yaml = match tx.read_yaml().await {
        Ok(y) => y,
        Err(e) => return api_err(e),
    };

    let new_yaml = match crate::routing::update_provider_hwid_in_yaml(&yaml, id, req.hwid.as_deref()) {
        Ok(y) => y,
        Err(e) => return api_err(e),
    };

    if let Err(e) = tx.set_yaml(new_yaml) {
        return api_err(format!("Ошибка валидации YAML: {e}"));
    }

    // BUG-127: синхронно обновляем mobile_provider_hwids для мобильных (type: file) провайдеров
    let cleaned_hwid = req.hwid.as_deref().map(str::trim).filter(|h| !h.is_empty());
    match cleaned_hwid {
        Some(h) => {
            tx.config_mut().mobile_provider_hwids.insert(id.to_string(), h.to_string());
        }
        None => {
            tx.config_mut().mobile_provider_hwids.remove(id);
        }
    }

    if let Err(e) = tx.commit_and_reload().await {
        return api_err(format!("Ошибка сохранения и применения HWID: {e}"));
    }
    let cfg = tx.config().clone();
    drop(tx);

    let _ = mihomo::force_update_provider(&state.http, &cfg, id).await;

    let msg = match req.hwid.as_deref().map(str::trim).filter(|h| !h.is_empty()) {
        Some(h) => format!("HWID для подписки '{id}' успешно обновлён на '{h}'"),
        None => format!("HWID для подписки '{id}' успешно удалён"),
    };

    api_ok(json!({ "updated": true, "message": msg, "id": id, "hwid": req.hwid }))
}

#[derive(Deserialize)]
pub struct FreeSubConnectReq {
    #[serde(default)]
    pub mode: crate::free_sub::FreeSubMode,
}

/// POST /api/providers/free-sub/connect — запуск подключения бесплатной мульти-подписки в 1 клик.
pub async fn connect_free_sub(
    State(state): State<AppState>,
    Json(req): Json<FreeSubConnectReq>,
) -> Response {
    match crate::free_sub::spawn_one_click_connect(state, req.mode).await {
        Ok(st) => api_ok(json!({
            "started": true,
            "mode": req.mode,
            "status": st,
        })),
        Err(_) => {
            let cur = crate::free_sub::get_status_for(req.mode).await;
            api_ok(json!({
                "started": false,
                "already_running": true,
                "status": cur,
            }))
        }
    }
}

#[derive(Deserialize, Default)]
pub struct FreeSubStatusQuery {
    #[serde(default)]
    pub mode: Option<crate::free_sub::FreeSubMode>,
}

/// GET /api/providers/free-sub/status — текущий статус и диагностика конвейера бесплатной подписки.
pub async fn get_free_sub_status(
    axum::extract::Query(q): axum::extract::Query<FreeSubStatusQuery>,
) -> Response {
    let (vpn, whitelist) = crate::free_sub::get_all_statuses().await;
    let st = match q.mode {
        Some(crate::free_sub::FreeSubMode::Vpn) => vpn.clone(),
        Some(crate::free_sub::FreeSubMode::Whitelist) => whitelist.clone(),
        None => crate::free_sub::pick_primary_status(&vpn, &whitelist),
    };
    api_ok(json!({
        "status": st,
        "statuses": {
            "vpn": vpn,
            "whitelist": whitelist,
        }
    }))
}

#[derive(Deserialize)]
pub struct FreeSubModeReq {
    #[serde(default)]
    pub mode: crate::free_sub::FreeSubMode,
}

#[derive(Deserialize)]
pub struct FreeSubSwitchNodeReq {
    #[serde(default)]
    pub mode: crate::free_sub::FreeSubMode,
    #[serde(default)]
    pub direction: Option<String>,
    #[serde(default)]
    pub node_name: Option<String>,
}

#[derive(Deserialize)]
pub struct FreeSubBlacklistReq {
    #[serde(default)]
    pub mode: crate::free_sub::FreeSubMode,
    #[serde(default)]
    pub node_name: Option<String>,
}

#[derive(Deserialize)]
pub struct FreeSubPoolQuery {
    #[serde(default)]
    pub mode: crate::free_sub::FreeSubMode,
}

/// POST /api/providers/free-sub/enable — добавить обе виртуальные карточки (`free_vpn` и `free_wl`) в 1 клик.
pub async fn enable_free_sub(State(state): State<AppState>) -> Response {
    match crate::free_sub::enable_both_free_subs(&state).await {
        Ok(()) => api_ok(json!({ "enabled": true })),
        Err(e) => api_err(e),
    }
}

/// POST /api/providers/free-sub/disconnect — отключить активную бесплатную подписку с возвратом прежнего сервера.
pub async fn disconnect_free_sub(
    State(state): State<AppState>,
    Json(req): Json<FreeSubModeReq>,
) -> Response {
    match crate::free_sub::disconnect_free_sub(&state, req.mode).await {
        Ok(restored) => api_ok(json!({ "disconnected": true, "restored_server": restored })),
        Err(e) => api_err(e),
    }
}

/// POST /api/providers/free-sub/remove — удалить/выключить бесплатную подписку и её карточку.
pub async fn remove_free_sub(
    State(state): State<AppState>,
    Json(req): Json<FreeSubModeReq>,
) -> Response {
    match crate::free_sub::remove_free_sub(&state, req.mode).await {
        Ok(()) => api_ok(json!({ "removed": true, "mode": req.mode })),
        Err(e) => api_err(e),
    }
}

/// POST /api/providers/free-sub/switch-node — переключение узла в пуле (`next` / `prev` / `node_name`).
pub async fn switch_free_sub_node(
    State(state): State<AppState>,
    Json(req): Json<FreeSubSwitchNodeReq>,
) -> Response {
    let target = req
        .node_name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or(req.direction.as_deref())
        .unwrap_or("next");
    match crate::free_sub::switch_pool_node(&state, req.mode, target).await {
        Ok(node) => api_ok(json!({ "active_node": node, "mode": req.mode })),
        Err(e) => api_err(e),
    }
}

/// POST /api/providers/free-sub/blacklist-node — заблокировать плохой узел на 24ч и переключиться на следующий.
pub async fn blacklist_free_sub_node(
    State(state): State<AppState>,
    Json(req): Json<FreeSubBlacklistReq>,
) -> Response {
    match crate::free_sub::blacklist_and_next(&state, req.mode, req.node_name.as_deref()).await {
        Ok(res) => api_ok(json!({
            "active_node": res.active_node,
            "refill_started": res.refill_started,
            "message": res.message,
            "mode": req.mode,
        })),
        Err(e) => api_err(e),
    }
}

/// POST /api/providers/free-sub/refill — фоновый добор свежих узлов без обрыва текущей сессии.
pub async fn refill_free_sub(
    State(state): State<AppState>,
    Json(req): Json<FreeSubModeReq>,
) -> Response {
    match crate::free_sub::spawn_background_refill(state, req.mode).await {
        Ok(st) => api_ok(json!({ "started": true, "mode": req.mode, "status": st })),
        Err(_) => {
            let cur = crate::free_sub::get_status_for(req.mode).await;
            api_ok(json!({ "started": false, "already_running": true, "status": cur }))
        }
    }
}

/// GET /api/providers/free-sub/pool — список узлов пула, счётчик и история сессий.
pub async fn get_free_sub_pool(
    State(state): State<AppState>,
    axum::extract::Query(q): axum::extract::Query<FreeSubPoolQuery>,
) -> Response {
    let data = crate::free_sub::get_pool_and_history(&state, q.mode).await;
    api_ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_collect_provider_sync_urls_caps_at_4_and_dedups() {
        let mirrors = vec![
            "https://disk.yandex.ru/i/primary".to_string(),
            "https://disk.yandex.ru/i/m1".to_string(),
            " https://disk.yandex.ru/i/m2 ".to_string(),
            "https://disk.yandex.ru/i/m3".to_string(),
            "https://disk.yandex.ru/i/m4".to_string(),
        ];
        let urls = collect_provider_sync_urls("https://disk.yandex.ru/i/primary", Some(&mirrors));
        assert_eq!(
            urls,
            vec![
                "https://disk.yandex.ru/i/primary".to_string(),
                "https://disk.yandex.ru/i/m1".to_string(),
                "https://disk.yandex.ru/i/m2".to_string(),
                "https://disk.yandex.ru/i/m3".to_string(),
            ]
        );
    }

    #[tokio::test]
    async fn test_try_refresh_provider_urls_falls_back_to_mirror_and_caps_at_4() {
        let urls = vec![
            "https://disk.yandex.ru/i/u1".to_string(),
            "https://disk.yandex.ru/i/u2".to_string(),
            "https://disk.yandex.ru/i/u3".to_string(),
            "https://disk.yandex.ru/i/u4".to_string(),
            "https://disk.yandex.ru/i/u5".to_string(),
        ];
        let mut attempts = Vec::new();
        let res = try_refresh_provider_urls(&urls, |u| {
            attempts.push(u.clone());
            async move {
                if u.ends_with("u1") {
                    Err("primary failed".into())
                } else {
                    Ok(12)
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(res, ("https://disk.yandex.ru/i/u2".to_string(), 12));
        assert_eq!(attempts, vec![urls[0].clone(), urls[1].clone()]);

        // When all fail, caps strictly at 4 iterations
        let mut attempts2 = Vec::new();
        let err = try_refresh_provider_urls(&urls, |u| {
            attempts2.push(u);
            async move { Err("down".into()) }
        })
        .await;
        assert!(err.is_err());
        assert_eq!(attempts2.len(), 4);
    }

    #[tokio::test]
    async fn regression_fleet_sealed_blocks_delete_and_hwid_update_for_managed_provider() {
        let dir = std::env::temp_dir().join(format!("xr-sealed-sub-{}", crate::auth::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");
        let yaml_path = dir.join("config.yaml");

        let mut cfg = crate::config::AppConfig::default();
        cfg.mihomo.config_path = yaml_path.display().to_string();
        cfg.fleet.sealed = true;
        cfg.fleet.managed_providers = vec!["fleet_main".into()];
        let orig_yaml = "mixed-port: 7892\nproxy-providers:\n  fleet_main:\n    type: file\n    path: ./providers/fleet_main.yaml\nrules:\n  - MATCH,DIRECT\n";
        std::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
        std::fs::write(&yaml_path, orig_yaml).unwrap();

        let config_arc = std::sync::Arc::new(tokio::sync::RwLock::new(std::sync::Arc::new(cfg)));
        let state = AppState {
            config: config_arc.clone(),
            config_path: std::sync::Arc::new(cfg_path),
            http: reqwest::Client::new(),
            failover_log: std::sync::Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            config_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            antigravity: std::sync::Arc::new(crate::antigravity::AntigravityManager::new(config_arc)),
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };

        let del_resp = delete_provider(
            State(state.clone()),
            Json(DeleteProviderReq { id: "fleet_main".into() }),
        )
        .await;
        assert_eq!(del_resp.status(), axum::http::StatusCode::FORBIDDEN);
        let del_bytes = axum::body::to_bytes(del_resp.into_body(), 64 * 1024).await.unwrap();
        let del_body: serde_json::Value = serde_json::from_slice(&del_bytes).unwrap();
        assert_eq!(del_body["success"], false);

        let hwid_resp = update_provider_hwid(
            State(state.clone()),
            Json(UpdateProviderHwidReq {
                id: "fleet_main".into(),
                hwid: Some("tamper".into()),
            }),
        )
        .await;
        assert_eq!(hwid_resp.status(), axum::http::StatusCode::FORBIDDEN);
        let hwid_bytes = axum::body::to_bytes(hwid_resp.into_body(), 64 * 1024).await.unwrap();
        let hwid_body: serde_json::Value = serde_json::from_slice(&hwid_bytes).unwrap();
        assert_eq!(hwid_body["success"], false);

        assert_eq!(std::fs::read_to_string(&yaml_path).unwrap(), orig_yaml);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn regression_h13_build_curl_args_disables_unvalidated_redirects() {
        let args = super::build_curl_args();
        assert!(!args.iter().any(|a| a == "-L"), "curl must NOT follow unvalidated redirects");
        assert!(!args.iter().any(|a| a == "--max-redirs"), "curl must hand 3xx to safe_http");
    }

    #[tokio::test]
    async fn test_write_mobile_provider_yaml_atomic_skips_unchanged_content() {
        let dir = std::env::temp_dir().join(format!("xr-sub-nodiff-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("prov.yaml");
        let yaml = "proxies:\n  - name: test\n";

        super::write_mobile_provider_yaml_atomic(&path, yaml).await.unwrap();
        let mtime1 = std::fs::metadata(&path).unwrap().modified().unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        // Identical content must be skipped without rewriting the file
        super::write_mobile_provider_yaml_atomic(&path, yaml).await.unwrap();
        let mtime2 = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(mtime1, mtime2, "Unchanged provider YAML must not rewrite file on flash");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn regression_bug_126_and_127_delete_cleans_refs_and_hwid_validates_id_and_updates_mobile() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mock_mihomo = axum::Router::new().fallback(|| async { axum::http::StatusCode::NO_CONTENT });
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, mock_mihomo).await;
        });

        let dir = std::env::temp_dir().join(format!("xr-bug126-127-{}", crate::auth::random_hex(6)));
        let prov_dir = dir.join("providers");
        std::fs::create_dir_all(&prov_dir).unwrap();
        let cfg_path = dir.join("config.json");
        let yaml_path = dir.join("config.yaml");
        let cache_file = prov_dir.join("mob_sub.yaml");
        std::fs::write(&cache_file, "proxies: []\n").unwrap();

        let mut cfg = crate::config::AppConfig::default();
        cfg.mihomo.host = "127.0.0.1".into();
        cfg.mihomo.port = port;
        cfg.mihomo.config_path = yaml_path.display().to_string();
        cfg.disabled_providers.push("mob_sub".into());
        cfg.whitelist_providers.push("mob_sub".into());
        cfg.fleet.managed_provider_mirrors.insert("mob_sub".into(), vec!["https://example.com/m".into()]);
        cfg.mobile_provider_urls.insert("mob_sub".into(), "https://example.com/sub".into());
        let orig_yaml = "mixed-port: 7892\nproxy-providers:\n  mob_sub:\n    type: file\n    path: ./providers/mob_sub.yaml\nproxy-groups:\n  - name: PROXY\n    type: select\n    use:\n      - mob_sub\n    proxies: [DIRECT]\nrules:\n  - MATCH,PROXY\n";
        std::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
        std::fs::write(&yaml_path, orig_yaml).unwrap();

        let config_arc = std::sync::Arc::new(tokio::sync::RwLock::new(std::sync::Arc::new(cfg)));
        let state = AppState {
            config: config_arc.clone(),
            config_path: std::sync::Arc::new(cfg_path),
            http: reqwest::Client::new(),
            failover_log: std::sync::Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            config_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            antigravity: std::sync::Arc::new(crate::antigravity::AntigravityManager::new(config_arc)),
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };

        // BUG-127: invalid id -> 400
        let bad = update_provider_hwid(
            State(state.clone()),
            Json(UpdateProviderHwidReq { id: "../evil".into(), hwid: Some("h1".into()) }),
        )
        .await;
        assert_eq!(bad.status(), axum::http::StatusCode::BAD_REQUEST);

        // BUG-127: valid id updates mobile_provider_hwids
        let ok_hwid = update_provider_hwid(
            State(state.clone()),
            Json(UpdateProviderHwidReq { id: "mob_sub".into(), hwid: Some("NEW-HWID-1".into()) }),
        )
        .await;
        assert_eq!(ok_hwid.status(), axum::http::StatusCode::OK);
        assert_eq!(
            state.cfg_snapshot().await.mobile_provider_hwids.get("mob_sub").map(String::as_str),
            Some("NEW-HWID-1")
        );

        // BUG-126: delete removes file in custom providers_dir and clears all 3 lists
        let del = delete_provider(
            State(state.clone()),
            Json(DeleteProviderReq { id: "mob_sub".into() }),
        )
        .await;
        assert_eq!(del.status(), axum::http::StatusCode::OK);
        assert!(!cache_file.exists(), "provider cache file must be removed");
        let after = state.cfg_snapshot().await;
        assert!(!after.disabled_providers.contains(&"mob_sub".to_string()));
        assert!(!after.whitelist_providers.contains(&"mob_sub".to_string()));
        assert!(!after.fleet.managed_provider_mirrors.contains_key("mob_sub"));

        srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn regression_bug_220_provider_update_action_and_mirror_fallback() {
        assert_eq!(
            provider_update_action(
                ProviderKind::MobileFile,
                detect_subscription_body_kind("vless://uuid@example.com:443#Node1")
            ),
            ProviderUpdateAction::SaveConvertedFile
        );
        assert!(matches!(
            provider_update_action(
                ProviderKind::MobileFile,
                detect_subscription_body_kind("proxies:\n  - name: A\n")
            ),
            ProviderUpdateAction::Reject(_)
        ));
        assert!(matches!(
            provider_update_action(ProviderKind::MobileFile, detect_subscription_body_kind("   ")),
            ProviderUpdateAction::Reject(_)
        ));

        let mirrors = vec![
            "https://mirror1.example/sub".to_string(),
            "https://mirror2.example/sub".to_string(),
        ];
        let urls = collect_provider_sync_urls("https://primary.example/sub", Some(&mirrors));
        assert_eq!(urls.len(), 3);
        let (used, cnt) = try_refresh_provider_urls(&urls, |u| async move {
            if u.contains("primary") {
                Err("primary timeout".to_string())
            } else {
                Ok(7)
            }
        })
        .await
        .expect("mirror fallback must succeed when primary fails");
        assert_eq!(used, "https://mirror1.example/sub");
        assert_eq!(cnt, 7);
    }
}
