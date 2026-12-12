//! Импорт и ручное обновление URL-подписок `focsq` (`csqtt://`, JSON, HTML, plain/base64).
//!
//! Сетевая загрузка выполняется сначала через локальный прокси Mihomo (`proxy_url`),
//! а при его недоступности или ошибке — автоматически фоллбечится на прямое подключение.
//! Никакого фонового автообновления по таймеру: только явные вызовы «Импорт» / «Обновить».

use std::collections::HashSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use serde::Serialize;

use crate::config::{
    VkTurnConfig, VkTurnProfile, VkTurnSubscription, generate_uuid_v4, normalize_vkturn_power,
    sync_vkturn_active_profile_mirror,
};

use super::auth::{
    CsqttProfile, decrypt_csqtt_link, normalize_call_link, parse_call_link, parse_csqtt_profile,
};
use super::MAX_LINKS;

/// Лимит размера тела ответа подписки — 2 МБ (защита от OOM на роутере).
pub const MAX_SUBSCRIPTION_BODY_BYTES: usize = 2 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const READ_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSubscriptionNode {
    pub name: String,
    pub peer: String,
    pub password: String,
    pub power: Option<u8>,
    pub threads_limit: Option<u8>,
    pub token: Option<String>,
    pub sub_uuid: Option<String>,
    pub hashes: Vec<String>,
    pub cert_fingerprint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSubscription {
    pub title: String,
    pub nodes: Vec<ParsedSubscriptionNode>,
    pub hashes: Vec<String>,
    pub skipped: usize,
    pub is_single: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SubscriptionMergeSummary {
    pub subscription_id: String,
    pub title: String,
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub skipped: usize,
    pub hashes_applied: bool,
    pub active_switched: bool,
    pub stopped_no_profiles: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SubscriptionDeleteSummary {
    pub removed_nodes: usize,
    pub active_switched: bool,
    pub stopped_no_profiles: bool,
}

/// Нормализует URL подписки и проверяет схему (`https://` по умолчанию; `http://` только при `allow_http`).
pub fn validate_subscription_url(raw_url: &str, allow_http: bool) -> Result<reqwest::Url, String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err("Укажите URL подписки".into());
    }
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let url = reqwest::Url::parse(&with_scheme)
        .map_err(|_| "Некорректный URL подписки".to_string())?;
    match url.scheme() {
        "https" => {}
        "http" => {
            if !allow_http {
                return Err(
                    "Незашифрованный HTTP для подписок отключён. Включите «Разрешить HTTP для подписок» в настройках или используйте HTTPS."
                        .into(),
                );
            }
        }
        other => {
            return Err(format!("Неподдерживаемая схема URL подписки: {other}"));
        }
    }
    if url.host_str().is_none_or(|h| h.trim().is_empty()) {
        return Err("В URL подписки отсутствует домен или IP".into());
    }
    Ok(url)
}

/// Определяет URL, к которому нельзя дописывать суффиксы `/json`, `/sub.json`, `/sub`
/// (RU-облако Яндекс Диск / RU S3 и presigned S3 URL с криптоподписью в query).
pub fn is_presigned_or_immutable_url(url: &reqwest::Url) -> bool {
    if crate::ru_cloud::is_ru_cloud_url(url.as_str()) {
        return true;
    }
    if let Some(q) = url.query() {
        let ql = q.to_ascii_lowercase();
        if ql.contains("x-amz-signature=")
            || ql.contains("x-amz-algorithm=")
            || ql.contains("x-amz-credential=")
            || ql.contains("awsaccesskeyid=")
            || ql.contains("signature=")
        {
            return true;
        }
    }
    false
}

/// Строит список кандидатов URL подписки по правилам `focsq` (`/json`, `/sub.json`, `/sub`, исходный).
/// Для RU-облака и presigned S3 URL возвращает исходный URL без модификации пути.
pub fn build_candidate_urls(url: &reqwest::Url, allow_http: bool) -> Vec<reqwest::Url> {
    if is_presigned_or_immutable_url(url) {
        return vec![url.clone()];
    }

    fn push_unique(out: &mut Vec<reqwest::Url>, candidate: reqwest::Url) {
        if !out.iter().any(|u| u.as_str() == candidate.as_str()) {
            out.push(candidate);
        }
    }

    let mut out: Vec<reqwest::Url> = Vec::new();
    let path = url.path().trim_end_matches('/');
    if let Some(prefix) = path.strip_suffix("/sub") {
        let mut u_json = url.clone();
        u_json.set_path(&format!("{prefix}/json"));
        push_unique(&mut out, u_json);

        let mut u_sub_json = url.clone();
        u_sub_json.set_path(&format!("{prefix}/sub.json"));
        push_unique(&mut out, u_sub_json);

        push_unique(&mut out, url.clone());
    } else if path.ends_with("/json") || path.ends_with(".json") {
        push_unique(&mut out, url.clone());
    } else {
        let mut u_json = url.clone();
        u_json.set_path(&format!("{path}/json"));
        push_unique(&mut out, u_json);

        let mut u_sub_json = url.clone();
        u_sub_json.set_path(&format!("{path}/sub.json"));
        push_unique(&mut out, u_sub_json);

        let mut u_sub = url.clone();
        u_sub.set_path(&format!("{path}/sub"));
        push_unique(&mut out, u_sub);

        push_unique(&mut out, url.clone());
    }

    if allow_http && url.scheme() == "https" {
        let https_variants = out.clone();
        for u in https_variants {
            let mut http_u = u;
            if http_u.port() == Some(443) {
                let _ = http_u.set_port(None);
            }
            if http_u.set_scheme("http").is_ok() {
                push_unique(&mut out, http_u);
            }
        }
    }

    out
}

pub(crate) fn is_ip_host(url: &reqwest::Url) -> bool {
    url.host_str()
        .is_some_and(|h| h.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok())
}

fn build_sub_http_client(
    proxy_url: Option<&str>,
    accept_invalid_certs: bool,
) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(READ_TIMEOUT)
        .user_agent("focsq-client");
    if accept_invalid_certs {
        builder = builder.danger_accept_invalid_certs(true);
    }
    if let Some(proxy) = proxy_url.filter(|p| !p.trim().is_empty()) {
        let p = reqwest::Proxy::all(proxy)
            .map_err(|e| format!("Некорректный адрес прокси Mihomo: {e}"))?;
        builder = builder.proxy(p);
    } else {
        builder = builder.no_proxy();
    }
    builder
        .build()
        .map_err(|e| format!("Ошибка инициализации HTTP-клиента подписки: {e}"))
}

/// Загружает тело URL с ручной проверкой редиректов (запрет `https -> http` при `!allow_http`)
/// и жёстким лимитом размера 2 МБ.
async fn fetch_url_limited(
    client: &reqwest::Client,
    start_url: &reqwest::Url,
    allow_http: bool,
) -> Result<Vec<u8>, String> {
    let mut current = start_url.clone();
    for _hop in 0..=MAX_REDIRECTS {
        match current.scheme() {
            "https" => {}
            "http" if allow_http => {}
            "http" => {
                return Err(
                    "Сервер подписки перенаправил на незашифрованный HTTP (заблокировано настройкой безопасности)."
                        .into(),
                );
            }
            other => return Err(format!("Неподдерживаемая схема при редиректе: {other}")),
        }

        let mut resp = client
            .get(current.clone())
            .header("Accept", "application/json, text/html;q=0.9, text/plain;q=0.8, */*;q=0.7")
            .send()
            .await
            .map_err(|e| format!("Сетевая ошибка загрузки подписки: {e}"))?;

        if resp.status().is_redirection() {
            let loc = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| "Редирект без заголовка Location".to_string())?;
            current = current
                .join(loc)
                .map_err(|_| "Некорректный URL редиректа подписки".to_string())?;
            continue;
        }

        if !resp.status().is_success() {
            return Err(format!("Сервер подписки вернул статус HTTP {}", resp.status().as_u16()));
        }

        if let Some(len) = resp.content_length() {
            if len as usize > MAX_SUBSCRIPTION_BODY_BYTES {
                return Err("Размер ответа подписки превышает лимит 2 МБ".into());
            }
        }

        let mut buf = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("Ошибка чтения ответа подписки: {e}"))?
        {
            if buf.len().saturating_add(chunk.len()) > MAX_SUBSCRIPTION_BODY_BYTES {
                return Err("Размер ответа подписки превышает лимит 2 МБ".into());
            }
            buf.extend_from_slice(&chunk);
        }

        if buf.is_empty() {
            return Err("Сервер подписки вернул пустой ответ".into());
        }
        return Ok(buf);
    }

    Err("Слишком много редиректов при загрузке подписки".into())
}

/// Загружает и разбирает подписку `focsq`: сначала через прокси Mihomo, при неудаче — напрямую.
pub async fn fetch_subscription_with_fallback(
    raw_url: &str,
    proxy_url: Option<&str>,
    allow_http: bool,
) -> Result<ParsedSubscription, String> {
    let parsed_url = validate_subscription_url(raw_url, allow_http)?;
    let candidates = build_candidate_urls(&parsed_url, allow_http);

    let mut last_err = "Не удалось загрузить подписку".to_string();

    let accept_invalid_certs = is_ip_host(&parsed_url);
    let mut clients: Vec<(&'static str, reqwest::Client)> = Vec::new();
    let is_ru = crate::ru_cloud::is_ru_cloud_url(parsed_url.as_str());
    if !is_ru {
        if let Some(p) = proxy_url.filter(|s| !s.trim().is_empty()) {
            if let Ok(c) = build_sub_http_client(Some(p), accept_invalid_certs) {
                clients.push(("mihomo-proxy", c));
            }
        }
    }
    if let Ok(c) = build_sub_http_client(None, accept_invalid_certs) {
        clients.push(("direct", c));
    }

    for (route_label, client) in &clients {
        let mut route_err: Option<String> = None;
        for candidate in &candidates {
            match fetch_url_limited(client, candidate, allow_http).await {
                Ok(bytes) => {
                    let body = String::from_utf8_lossy(&bytes);
                    match parse_subscription_body(&body, parsed_url.host_str().unwrap_or("Подписка")) {
                        Ok(parsed) => {
                            crate::log_i!(
                                "[VK-туннель] Подписка '{}' загружена через {} (узлов: {})",
                                parsed.title,
                                route_label,
                                parsed.nodes.len()
                            );
                            return Ok(parsed);
                        }
                        Err(e) => {
                            route_err = Some(e);
                        }
                    }
                }
                Err(e) => {
                    // Блокировку незашифрованного HTTP не маскируем сетевым фоллбеком
                    if e.contains("незашифрованный HTTP") || e.contains("лимит 2 МБ") {
                        return Err(e);
                    }
                    route_err = Some(e);
                }
            }
        }
        if let Some(err) = route_err {
            last_err = err;
        }
    }

    Err(last_err)
}

/// Загружает подписку VK-туннеля: для RU-облака — строго через физический WAN (`ru_cloud`),
/// для прочих URL — через `fetch_subscription_with_fallback`.
pub async fn fetch_subscription_for_state(
    state: &crate::AppState,
    raw_url: &str,
    allow_http: bool,
) -> Result<ParsedSubscription, String> {
    let parsed_url = validate_subscription_url(raw_url, allow_http)?;
    if crate::ru_cloud::is_ru_cloud_url(parsed_url.as_str()) {
        let wan = crate::ru_cloud::discover_direct_wan(state).await?;
        let bytes = crate::ru_cloud::fetch_bytes(&wan, parsed_url.as_str(), MAX_SUBSCRIPTION_BODY_BYTES).await?;
        let body = String::from_utf8_lossy(&bytes);
        let parsed = parse_subscription_body(&body, parsed_url.host_str().unwrap_or("Подписка"))?;
        crate::log_i!(
            "[VK-туннель] Подписка '{}' загружена через ru_cloud WAN {} (узлов: {})",
            parsed.title,
            wan.iface,
            parsed.nodes.len()
        );
        return Ok(parsed);
    }
    let proxy_url = state.cfg_snapshot().await.mihomo_proxy_url();
    fetch_subscription_with_fallback(raw_url, Some(&proxy_url), allow_http).await
}

/// Обновляет все зарегистрированные подписки VK-туннеля (используется Fleet-агентом).
pub async fn refresh_all(state: &crate::AppState) -> usize {
    let cfg = state.cfg_snapshot().await;
    if cfg.vkturn.subscriptions.is_empty() {
        return 0;
    }
    let subs = cfg.vkturn.subscriptions.clone();
    let allow_http = cfg.vkturn.allow_insecure_http_sub;
    let mut updated_count = 0usize;

    for sub in subs {
        let parsed = match fetch_subscription_for_state(state, &sub.url, allow_http).await {
            Ok(p) => p,
            Err(e) => {
                crate::log_w!("[VK-туннель] Не удалось обновить подписку '{}': {e}", sub.title);
                continue;
            }
        };
        if let Ok(mut tx) = crate::transaction::ConfigTx::begin_fleet(state).await {
            let prev_peer = tx.config().vkturn.peer.clone();
            let prev_pass = tx.config().vkturn.password.clone();
            let prev_links = tx.config().vkturn.links.clone();
            let _summary = merge_subscription_into_config(
                &mut tx.config_mut().vkturn,
                &sub.url,
                &parsed,
                sub.auto_apply_hashes,
            );
            let changed_runtime = tx.config().vkturn.peer != prev_peer
                || tx.config().vkturn.password != prev_pass
                || tx.config().vkturn.links != prev_links;
            let vk_cfg = tx.config().vkturn.clone();
            if tx.commit_without_reload().await.is_ok() {
                updated_count += 1;
                if changed_runtime && vk_cfg.enabled {
                    state.vkturn.restart(vk_cfg, state.clone()).await;
                }
            }
        }
    }

    updated_count
}

fn node_from_csqtt_profile(
    profile: CsqttProfile,
    fallback_name: &str,
    override_sub_uuid: Option<String>,
    override_power: Option<u8>,
    override_threads_limit: Option<u8>,
) -> ParsedSubscriptionNode {
    let threads_limit = override_threads_limit.or(profile.threads_limit);
    let power = override_power
        .or(profile.power)
        .map(|p| normalize_vkturn_power(p, threads_limit));
    let name = profile
        .name
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| fallback_name.to_string());
    let sub_uuid = override_sub_uuid
        .filter(|s| !s.trim().is_empty())
        .or(profile.sub_uuid);
    ParsedSubscriptionNode {
        name,
        peer: profile.peer,
        password: profile.password,
        power,
        threads_limit,
        token: profile.token,
        sub_uuid,
        hashes: profile.links,
        cert_fingerprint: profile.cert_fingerprint,
    }
}

fn extract_u8_field(obj: &serde_json::Map<String, serde_json::Value>, keys: &[&str]) -> Option<u8> {
    for key in keys {
        if let Some(n) = obj.get(*key).and_then(|v| v.as_u64()) {
            if n > 0 {
                return Some(n.min(100) as u8);
            }
        }
    }
    None
}

fn extract_hashes_from_json(obj: &serde_json::Map<String, serde_json::Value>) -> Vec<String> {
    let mut out = Vec::new();
    for key in ["hashes", "links"] {
        if let Some(arr) = obj.get(key).and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(s) = item.as_str() {
                    if let Ok(h) = parse_call_link(s) {
                        if !out.contains(&h) && out.len() < MAX_LINKS {
                            out.push(h);
                        }
                    }
                }
            }
        } else if let Some(s) = obj.get(key).and_then(|v| v.as_str()) {
            for part in s.split([',', '+', '\n', ' ']) {
                if let Ok(h) = parse_call_link(part) {
                    if !out.contains(&h) && out.len() < MAX_LINKS {
                        out.push(h);
                    }
                }
            }
        }
    }
    out
}

fn parse_subscription_json(
    json: &serde_json::Value,
    default_title: &str,
) -> Option<Result<ParsedSubscription, String>> {
    let obj = json.as_object()?;
    if obj.get("ok").and_then(|v| v.as_bool()) == Some(false) {
        let msg = obj
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("Сервер подписки отклонил запрос");
        return Some(Err(msg.to_string()));
    }

    let mut top_hashes = extract_hashes_from_json(obj);

    // Вариант 1: групповая подписка { ok: true, group: { name, items: [...] } }
    if let Some(group) = obj.get("group").and_then(|v| v.as_object()) {
        let title = group
            .get("name")
            .or_else(|| group.get("title"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(default_title)
            .to_string();
        for h in extract_hashes_from_json(group) {
            if !top_hashes.contains(&h) && top_hashes.len() < MAX_LINKS {
                top_hashes.push(h);
            }
        }
        let raw_items = group.get("items").and_then(|v| v.as_array());
        let Some(raw_items) = raw_items else {
            return Some(Err(format!("В группе подписки «{title}» нет узлов")));
        };
        let mut nodes = Vec::new();
        let mut skipped = 0usize;
        for (idx, item) in raw_items.iter().enumerate() {
            let Some(item_obj) = item.as_object() else {
                skipped += 1;
                continue;
            };
            let raw_link = item_obj
                .get("link")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("");
            if raw_link.is_empty() {
                skipped += 1;
                continue;
            }
            let Some(profile) = parse_csqtt_profile(raw_link) else {
                skipped += 1;
                continue;
            };
            let name = item_obj
                .get("name")
                .or_else(|| item_obj.get("title"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("{title} #{}", idx + 1));
            let sub_uuid = item_obj
                .get("sub_uuid")
                .or_else(|| item_obj.get("subUuid"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let power = extract_u8_field(item_obj, &["power", "workers"]);
            let threads_limit = extract_u8_field(item_obj, &["threadsLimit", "threads_limit"]);
            let node = node_from_csqtt_profile(profile, &name, sub_uuid, power, threads_limit);
            for h in &node.hashes {
                if !top_hashes.contains(h) && top_hashes.len() < MAX_LINKS {
                    top_hashes.push(h.clone());
                }
            }
            nodes.push(node);
        }
        if nodes.is_empty() {
            return Some(Err(format!("В подписке «{title}» не найдено ни одного корректного узла")));
        }
        return Some(Ok(ParsedSubscription {
            title,
            nodes,
            hashes: top_hashes,
            skipped,
            is_single: false,
        }));
    }

    // Вариант 2: одиночная подписка { ok: true, name, link, sub_uuid, ... }
    if let Some(raw_link) = obj.get("link").and_then(|v| v.as_str()).map(str::trim) {
        if !raw_link.is_empty() {
            let title = obj
                .get("name")
                .or_else(|| obj.get("title"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(default_title)
                .to_string();
            let Some(profile) = parse_csqtt_profile(raw_link) else {
                return Some(Err("Не удалось расшифровать ссылку csqtt:// из подписки".into()));
            };
            let sub_uuid = obj
                .get("sub_uuid")
                .or_else(|| obj.get("subUuid"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let power = extract_u8_field(obj, &["power", "workers"]);
            let threads_limit = extract_u8_field(obj, &["threadsLimit", "threads_limit"]);
            let node = node_from_csqtt_profile(profile, &title, sub_uuid, power, threads_limit);
            for h in &node.hashes {
                if !top_hashes.contains(h) && top_hashes.len() < MAX_LINKS {
                    top_hashes.push(h.clone());
                }
            }
            return Some(Ok(ParsedSubscription {
                title,
                nodes: vec![node],
                hashes: top_hashes,
                skipped: 0,
                is_single: true,
            }));
        }
    }

    None
}

fn extract_html_title(html: &str) -> Option<String> {
    let re = regex_lite::Regex::new(r"(?is)<(?:title|h2)[^>]*>([^<]{1,120})</(?:title|h2)>").ok()?;
    let caps = re.captures(html)?;
    let t = caps[1].trim();
    if t.is_empty() { None } else { Some(t.to_string()) }
}

/// Разбирает тело подписки: JSON, HTML со встроенными `csqtt://`, plain-text или base64 список `csqtt://`.
pub fn parse_subscription_body(body: &str, default_title: &str) -> Result<ParsedSubscription, String> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Err("Пустое тело подписки".into());
    }

    // 1. JSON
    if trimmed.starts_with('{') {
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if let Some(res) = parse_subscription_json(&json, default_title) {
                return res;
            }
        }
    }

    // 2. HTML или plain text со ссылками csqtt://
    let link_re = regex_lite::Regex::new(r#"(?i)csqtt://[^\s"'<>]+"#).unwrap();
    let mut raw_links: Vec<String> = link_re
        .find_iter(trimmed)
        .map(|m| m.as_str().replace("&amp;", "&"))
        .collect();

    // 3. Base64-кодированный список ссылок (если в открытом тексте csqtt:// не найдено)
    if raw_links.is_empty() {
        let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
        if let Ok(decoded_bytes) = base64::engine::general_purpose::STANDARD
            .decode(&compact)
            .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(&compact))
        {
            if let Ok(decoded_str) = String::from_utf8(decoded_bytes) {
                if decoded_str.trim_start().starts_with('{') {
                    if let Ok(json) = serde_json::from_str::<serde_json::Value>(&decoded_str) {
                        if let Some(res) = parse_subscription_json(&json, default_title) {
                            return res;
                        }
                    }
                }
                raw_links = link_re
                    .find_iter(&decoded_str)
                    .map(|m| m.as_str().replace("&amp;", "&"))
                    .collect();
            }
        }
    }

    if raw_links.is_empty() {
        return Err("В ответе подписки не найдено ссылок csqtt://".into());
    }

    let title = extract_html_title(trimmed).unwrap_or_else(|| default_title.to_string());
    let mut nodes = Vec::new();
    let mut hashes = Vec::new();
    let mut skipped = 0usize;
    let mut seen_raw = HashSet::new();

    for raw in raw_links {
        if !seen_raw.insert(raw.clone()) {
            continue;
        }
        let candidate = decrypt_csqtt_link(&raw).unwrap_or(raw);
        let Some(profile) = parse_csqtt_profile(&candidate) else {
            skipped += 1;
            continue;
        };
        let fallback_name = if nodes.is_empty() && seen_raw.len() == 1 {
            title.clone()
        } else {
            format!("{title} #{}", nodes.len() + 1)
        };
        let node = node_from_csqtt_profile(profile, &fallback_name, None, None, None);
        for h in &node.hashes {
            if !hashes.contains(h) && hashes.len() < MAX_LINKS {
                hashes.push(h.clone());
            }
        }
        nodes.push(node);
    }

    if nodes.is_empty() {
        return Err("Не удалось разобрать ни один узел из подписки".into());
    }

    let is_single = nodes.len() == 1;
    Ok(ParsedSubscription {
        title,
        nodes,
        hashes,
        skipped,
        is_single,
    })
}

/// Идемпотентное слияние узлов подписки в `VkTurnConfig`.
/// Сохраняет пользовательские имена и ручной `power <= threads_limit`, удаляет осиротевшие узлы этой подписки
/// и корректно переключает `active_profile_id` при исчезновении активного узла.
pub fn merge_subscription_into_config(
    cfg: &mut VkTurnConfig,
    sub_url: &str,
    parsed: &ParsedSubscription,
    auto_apply_hashes: bool,
) -> SubscriptionMergeSummary {
    let norm_url = sub_url.trim().to_string();
    let now_ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let sub_id = if let Some(existing) = cfg.subscriptions.iter_mut().find(|s| s.url == norm_url) {
        existing.title = parsed.title.clone();
        existing.last_updated = Some(now_ts);
        existing.node_count = parsed.nodes.len();
        existing.auto_apply_hashes = auto_apply_hashes;
        existing.id.clone()
    } else {
        let id = generate_uuid_v4();
        cfg.subscriptions.push(VkTurnSubscription {
            id: id.clone(),
            url: norm_url.clone(),
            title: parsed.title.clone(),
            last_updated: Some(now_ts),
            node_count: parsed.nodes.len(),
            auto_apply_hashes,
        });
        id
    };

    let mut added = 0usize;
    let mut updated = 0usize;
    let mut kept_profile_ids: HashSet<String> = HashSet::new();

    for node in &parsed.nodes {
        let existing_idx = cfg.profiles.iter().position(|p| {
            if p.subscription_url.as_deref() != Some(norm_url.as_str()) {
                return false;
            }
            if let (Some(a), Some(b)) = (p.sub_uuid.as_deref(), node.sub_uuid.as_deref()) {
                if !a.is_empty() && a == b {
                    return true;
                }
            }
            p.peer.eq_ignore_ascii_case(&node.peer) && !kept_profile_ids.contains(&p.id)
        });

        if let Some(idx) = existing_idx {
            let p = &mut cfg.profiles[idx];
            p.peer = node.peer.clone();
            p.password = node.password.clone();
            p.threads_limit = node.threads_limit;
            // Сохраняем ручной power пользователя, зажимая его сверху новым threads_limit
            p.power = normalize_vkturn_power(p.power, p.threads_limit);
            p.token = node.token.clone();
            if node.cert_fingerprint.is_some() {
                p.cert_fingerprint = node.cert_fingerprint.clone();
            }
            if node.sub_uuid.is_some() {
                p.sub_uuid = node.sub_uuid.clone();
            }
            if p.name.trim().is_empty() {
                p.name = node.name.clone();
            }
            kept_profile_ids.insert(p.id.clone());
            updated += 1;
        } else {
            let id = generate_uuid_v4();
            let power = normalize_vkturn_power(node.power.unwrap_or(20), node.threads_limit);
            cfg.profiles.push(VkTurnProfile {
                id: id.clone(),
                name: node.name.clone(),
                peer: node.peer.clone(),
                password: node.password.clone(),
                power,
                threads_limit: node.threads_limit,
                token: node.token.clone(),
                sub_uuid: node.sub_uuid.clone(),
                subscription_url: Some(norm_url.clone()),
                cert_fingerprint: node.cert_fingerprint.clone(),
            });
            kept_profile_ids.insert(id);
            added += 1;
        }
    }

    // Удаление «осиротевших» узлов этой подписки
    let before_len = cfg.profiles.len();
    cfg.profiles.retain(|p| {
        if p.subscription_url.as_deref() == Some(norm_url.as_str()) {
            kept_profile_ids.contains(&p.id)
        } else {
            true
        }
    });
    let removed = before_len.saturating_sub(cfg.profiles.len());

    // Автоприменение хешей из подписки (если включено)
    let mut hashes_applied = false;
    if auto_apply_hashes && !parsed.hashes.is_empty() {
        let mut new_links = Vec::new();
        for h in &parsed.hashes {
            if let Ok(norm) = normalize_call_link(h) {
                if !new_links.contains(&norm) && new_links.len() < MAX_LINKS {
                    new_links.push(norm);
                }
            }
        }
        if !new_links.is_empty() {
            cfg.links = new_links;
            hashes_applied = true;
        }
    }

    let (active_switched, stopped_no_profiles) = reconcile_active_profile_after_removal(cfg);

    SubscriptionMergeSummary {
        subscription_id: sub_id,
        title: parsed.title.clone(),
        added,
        updated,
        removed,
        skipped: parsed.skipped,
        hashes_applied,
        active_switched,
        stopped_no_profiles,
    }
}

/// Удаляет подписку и все принадлежащие ей узлы по согласованному правилу №5.
pub fn delete_subscription_from_config(
    cfg: &mut VkTurnConfig,
    sub_id: &str,
) -> Result<SubscriptionDeleteSummary, String> {
    let Some(pos) = cfg.subscriptions.iter().position(|s| s.id == sub_id) else {
        return Err("Подписка не найдена".into());
    };
    let sub = cfg.subscriptions.remove(pos);
    let before = cfg.profiles.len();
    cfg.profiles
        .retain(|p| p.subscription_url.as_deref() != Some(sub.url.as_str()));
    let removed_nodes = before.saturating_sub(cfg.profiles.len());

    let (active_switched, stopped_no_profiles) = reconcile_active_profile_after_removal(cfg);
    Ok(SubscriptionDeleteSummary {
        removed_nodes,
        active_switched,
        stopped_no_profiles,
    })
}

/// Проверяет `active_profile_id` после удаления профилей/подписки:
/// - если активный профиль исчез, но остались другие -> переключает на первый оставшийся;
/// - если профилей больше нет -> очищает `active_profile_id`, выставляет `enabled = false` и очищает legacy-поля.
pub fn reconcile_active_profile_after_removal(cfg: &mut VkTurnConfig) -> (bool, bool) {
    let active_exists = cfg
        .active_profile_id
        .as_deref()
        .is_some_and(|id| cfg.profiles.iter().any(|p| p.id == id));

    if active_exists {
        sync_vkturn_active_profile_mirror(cfg);
        return (false, false);
    }

    if let Some(first) = cfg.profiles.first() {
        cfg.active_profile_id = Some(first.id.clone());
        sync_vkturn_active_profile_mirror(cfg);
        (true, false)
    } else {
        cfg.active_profile_id = None;
        cfg.enabled = false;
        cfg.peer.clear();
        cfg.password.clear();
        cfg.profile_token = None;
        (false, true)
    }
}
