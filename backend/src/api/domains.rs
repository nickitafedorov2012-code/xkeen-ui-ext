use axum::extract::State;
use axum::response::{Json, Response};
use serde::Deserialize;
use serde_json::json;

use super::{api_err, api_ok};
use crate::{config, log_i, mihomo, routing, transaction::ConfigTx, AppState};

pub fn calc_domains_revision(direct: &[String], force: &[String]) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    direct.hash(&mut hasher);
    force.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// GET /api/domains — списки доменов (напрямую / принудительно через прокси) + найденные CDN.
pub async fn get_domains(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    let auto_cdns = crate::cdn_discovery::expand_bundles(&cfg.force_domains);
    let auto_cdns_list: Vec<String> = auto_cdns.into_iter().collect();
    let rev = calc_domains_revision(&cfg.direct_domains, &cfg.force_domains);
    api_ok(json!({
        "direct": cfg.direct_domains,
        "force": cfg.force_domains,
        "auto_cdns": auto_cdns_list,
        "revision": rev,
    }))
}

#[derive(Deserialize)]
pub struct DomainsReq {
    #[serde(default)]
    pub direct: Vec<String>,
    #[serde(default)]
    pub force: Vec<String>,
    pub expected_revision: Option<String>,
}

/// POST /api/domains — сохранить списки, авто-обнаружить CDN, вставить DOMAIN-SUFFIX правила в rules:, reload.
pub async fn set_domains(State(state): State<AppState>, Json(req): Json<DomainsReq>) -> Response {
    let mut tx = match ConfigTx::begin(&state).await {
        Ok(tx) => tx,
        Err(e) => return api_err(e),
    };

    // UI-03: Проверка оптимистичного concurrency
    if let Some(exp) = &req.expected_revision {
        let cur_rev = calc_domains_revision(&tx.config().direct_domains, &tx.config().force_domains);
        if exp != &cur_rev {
            return api_err("Конфликт параллельного сохранения доменов: списки были изменены другим клиентом");
        }
    }

    let direct_sanitized = routing::sanitize_domains(&req.direct);
    let mut force_sanitized = routing::sanitize_domains(&req.force);
    let direct_set: std::collections::HashSet<String> = direct_sanitized.iter().cloned().collect();
    force_sanitized.retain(|d| !direct_set.contains(d));

    tx.config_mut().direct_domains = direct_sanitized;
    tx.config_mut().force_domains = force_sanitized;

    // Мгновенное добавление сопутствующих CDN из офлайн-базы связок (без блокирующего сетевого опроса)
    let auto_cdns = crate::cdn_discovery::expand_bundles(&tx.config().force_domains);
    let mut all_force = tx.config().force_domains.clone();
    for cdn in &auto_cdns {
        if !all_force.contains(cdn) {
            all_force.push(cdn.clone());
        }
    }
    if tx.config().zapret.enabled {
        all_force.retain(|d| !routing::is_zapret_direct_domain(d, &tx.config().zapret));
    }

    let yaml = match tx.read_yaml().await {
        Ok(y) => y,
        Err(e) => return api_err(e),
    };
    let strict_wl = tx.config().whitelist.enabled
        && tx.config().whitelist.strategy == config::WhitelistStrategy::StrictXKeen;
    let mut new_yaml = match routing::apply_zapret_hybrid_rules_with_force(&yaml, &tx.config().zapret, &all_force) {
        Ok(with_zapret) => with_zapret,
        Err(_) => yaml,
    };
    new_yaml = if strict_wl {
        match routing::apply_domain_rules_with_priority_for_target(
            &new_yaml,
            &tx.config().direct_domains,
            &all_force,
            &tx.config().device_domain_rules,
            true,
            Some(routing::WHITELIST_GROUP_NAME),
        ) {
            Ok(y) => y,
            Err(e) => return api_err(e),
        }
    } else {
        match routing::apply_domain_rules_for_config(&new_yaml, tx.config(), &all_force) {
            Ok(y) => y,
            Err(e) => return api_err(e),
        }
    };
    if let Err(e) = tx.set_yaml(new_yaml) {
        return api_err(e);
    }

    // Атомарное сохранение и перезагрузка Mihomo с двухфазным откатом при сбое
    if let Err(e) = tx.commit_and_reload().await {
        return api_err(e);
    }

    let (n_direct, n_force) = (tx.config().direct_domains.len(), tx.config().force_domains.len());
    let auto_cdns_list: Vec<String> = auto_cdns.into_iter().collect();
    let new_rev = calc_domains_revision(&tx.config().direct_domains, &tx.config().force_domains);
    drop(tx);

    // AUDIT-083 + Atomicity #12: сериализуем фоновый override_sync и перечитываем свежий
    // cfg_snapshot уже внутри замка, чтобы более старый спавн не затёр новые правки доменов.
    spawn_override_sync_latest(state.clone());

    api_ok(json!({
        "direct": n_direct,
        "force": n_force,
        "auto_cdns": auto_cdns_list,
        "overridden_ips": 0,
        "revision": new_rev
    }))
}

/// POST /api/domains/scan-cdn — ручной запуск глубокого сканирования CDN и синхронизации geo_override
pub async fn scan_cdn_manual(State(state): State<AppState>) -> Response {
    let (force_domains, proxy_url) = {
        let cfg = state.config.read().await;
        (cfg.force_domains.clone(), cfg.mihomo_proxy_url())
    };
    if force_domains.is_empty() {
        return api_ok(json!({
            "auto_cdns": [],
            "overridden_ips": 0,
            "message": "Список принудительно проксируемых доменов пуст"
        }));
    }

    crate::log_i!("[MANUAL] Ручной запуск глубокого сканирования CDN...");
    // Сетевой скан CDN выполняется без удержания config_lock/routing_lock
    let by_source = crate::cdn_discovery::discover_cdns_by_source(&force_domains, &proxy_url).await;
    crate::override_sync::sync_cached_auto_cdns_by_source(&by_source);
    let auto_cdns: std::collections::BTreeSet<String> =
        by_source.into_values().flatten().collect();
    let auto_cdns_list: Vec<String> = auto_cdns.into_iter().collect();

    let cfg = state.config.read().await.clone();
    let overridden = match crate::override_sync::sync_from_config(&cfg, &[]).await {
        Ok(count) => count,
        Err(e) => {
            crate::log_w!("[MANUAL] Ошибка синхронизации geo_override: {e}");
            0
        }
    };

    crate::log_i!("[MANUAL] ✓ Ручное сканирование CDN завершено. Найдено CDN: {}, IP: {}", auto_cdns_list.len(), overridden);
    api_ok(json!({
        "auto_cdns": auto_cdns_list,
        "overridden_ips": overridden
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DomainRuleAction {
    AddForce,
    AddDirect,
    Remove,
}

/// Чистая мутация списков `force_domains` / `direct_domains` для одного домена (Medium #13).
/// Нормализует и валидирует домен, исключает конфликты между списками, поддерживает сортировку/дедупликацию.
pub fn apply_domain_rule_mutation(
    cfg: &mut config::AppConfig,
    domain: &str,
    action: DomainRuleAction,
) -> Result<String, String> {
    let clean = config::normalize_domain(domain);
    if !config::is_valid_domain(&clean) {
        return Err(format!("Некорректный домен: {domain}"));
    }
    match action {
        DomainRuleAction::AddForce => {
            cfg.direct_domains.retain(|d| !d.eq_ignore_ascii_case(&clean));
            if !cfg.force_domains.iter().any(|d| d.eq_ignore_ascii_case(&clean)) {
                cfg.force_domains.push(clean.clone());
                cfg.force_domains.sort();
                cfg.force_domains.dedup();
            }
        }
        DomainRuleAction::AddDirect => {
            cfg.force_domains.retain(|d| !d.eq_ignore_ascii_case(&clean));
            if !cfg.direct_domains.iter().any(|d| d.eq_ignore_ascii_case(&clean)) {
                cfg.direct_domains.push(clean.clone());
                cfg.direct_domains.sort();
                cfg.direct_domains.dedup();
            }
        }
        DomainRuleAction::Remove => {
            cfg.force_domains.retain(|d| !d.eq_ignore_ascii_case(&clean));
            cfg.direct_domains.retain(|d| !d.eq_ignore_ascii_case(&clean));
        }
    }
    Ok(clean)
}

/// Каноническое изменение глобального правила домена (Force-Proxy / Direct / Remove)
/// через `ConfigTx` + `apply_routing` + неблокирующую фоновую синхронизацию `override_sync` (Medium #13).
/// Используется как HTTP API, так и Telegram-ботом.
pub async fn mutate_global_domain_rule(
    state: &AppState,
    domain: &str,
    action: DomainRuleAction,
) -> Result<String, String> {
    let clean = config::normalize_domain(domain);
    if !config::is_valid_domain(&clean) {
        return Err(format!("Некорректный домен: {domain}"));
    }

    let mut tx = ConfigTx::begin(state).await?;
    apply_domain_rule_mutation(tx.config_mut(), &clean, action)?;

    let raw_yaml = tx.read_yaml().await?;
    let (new_yaml, _) = routing::apply_routing(&raw_yaml, tx.config())
        .map_err(|e| format!("Ошибка роутинга: {e}"))?;
    tx.set_yaml(new_yaml)?;
    tx.commit_and_reload().await?;

    drop(tx);

    // Неблокирующая фоновая синхронизация geo_override по актуальному снапшоту (AUDIT-083, Atomicity #12)
    spawn_override_sync_latest(state.clone());

    Ok(clean)
}

#[derive(Deserialize)]
pub struct ForceAddDomainReq {
    pub domain: String,
    #[serde(default)]
    pub client_ip: Option<String>,
    #[serde(default)]
    pub close_connection_id: Option<String>,
}

/// POST /api/domains/force-add — быстрое добавление домена принудительно в прокси (глобально или per-device)
pub async fn force_add_domain(
    State(state): State<AppState>,
    Json(req): Json<ForceAddDomainReq>,
) -> Response {
    let clean_domain = crate::config::normalize_domain(&req.domain);
    if !crate::config::is_valid_domain(&clean_domain) {
        return api_err(format!("Некорректный домен: {}", req.domain));
    }

    let client_ip = match req.client_ip.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(ip) => {
            if !crate::config::is_valid_ip_or_cidr(ip) {
                return api_err(format!("Некорректный IP-адрес или CIDR устройства: '{ip}'"));
            }
            Some(ip.to_string())
        }
        None => None,
    };

    let mut tx = match ConfigTx::begin(&state).await {
        Ok(t) => t,
        Err(e) => return api_err(e),
    };

    let sync_override = if let Some(ref ip) = client_ip {
        let rules = tx.config_mut().device_domain_rules.entry(ip.clone()).or_default();
        if !rules.iter().any(|r| r.domain.eq_ignore_ascii_case(&clean_domain)) {
            rules.push(crate::config::DeviceDomainRule {
                domain: clean_domain.clone(),
                target: "PROXY".into(),
            });
        }
        let raw_yaml = match tx.read_yaml().await {
            Ok(y) => y,
            Err(e) => return api_err(format!("Не удалось прочитать config.yaml: {e}")),
        };
        let (new_yaml, _) = match crate::routing::apply_routing(&raw_yaml, tx.config()) {
            Ok(res) => res,
            Err(e) => return api_err(format!("Ошибка генерации правил роутинга: {e}")),
        };
        if let Err(e) = tx.set_yaml(new_yaml) {
            return api_err(e);
        }
        log_i!("Домен {} жестко направлен в прокси для устройства {}", clean_domain, ip);
        false
    } else {
        // Глобальное принудительное проксирование: исключаем конфликт с direct_domains
        if let Err(e) = apply_domain_rule_mutation(tx.config_mut(), &clean_domain, DomainRuleAction::AddForce) {
            return api_err(e);
        }

        // Мгновенное добавление сопутствующих CDN из связок
        let auto_cdns = crate::cdn_discovery::expand_bundles(&tx.config().force_domains);
        let mut force_list = tx.config().force_domains.clone();
        for cdn in &auto_cdns {
            if !force_list.contains(cdn) {
                force_list.push(cdn.clone());
            }
        }
        if tx.config().zapret.enabled {
            force_list.retain(|d| !routing::is_zapret_direct_domain(d, &tx.config().zapret));
        }

        let yaml = match tx.read_yaml().await {
            Ok(y) => y,
            Err(e) => return api_err(format!("Не удалось прочитать config.yaml: {e}")),
        };

        let mut new_yaml = match routing::apply_domain_rules_for_config(&yaml, tx.config(), &force_list) {
            Ok(y) => y,
            Err(e) => return api_err(e),
        };
        if let Ok(with_zapret) = routing::apply_zapret_hybrid_rules_with_force(&new_yaml, &tx.config().zapret, &force_list) {
            new_yaml = with_zapret;
        }
        if tx.config().whitelist.enabled
            && tx.config().whitelist.strategy == config::WhitelistStrategy::StrictXKeen
        {
            new_yaml = match routing::apply_domain_rules_for_config(&new_yaml, tx.config(), &force_list) {
                Ok(y) => y,
                Err(e) => return api_err(e),
            };
        }

        if let Err(e) = tx.set_yaml(new_yaml) {
            return api_err(e);
        }
        log_i!("Домен {} жестко направлен в прокси глобально", clean_domain);
        let _ = force_list;
        true
    };

    if let Err(e) = tx.commit_and_reload().await {
        return api_err(e);
    }

    drop(tx);

    if sync_override {
        spawn_override_sync_latest(state.clone());
    }

    // Если передан ID конкретного соединения — закрываем его немедленно
    if let Some(conn_id) = req.close_connection_id.as_deref().filter(|s| !s.is_empty()) {
        if !is_valid_connection_id(conn_id) {
            return api_err("Недопустимый идентификатор соединения");
        }
        let cfg = state.cfg_snapshot().await;
        let url = format!("{}/connections/{}", cfg.mihomo_url(), conn_id);
        let mut req_del = state.http.delete(&url);
        if !cfg.mihomo.secret.is_empty() {
            req_del = req_del.header("Authorization", format!("Bearer {}", cfg.mihomo.secret));
        }
        let _ = req_del.send().await;
    }

    api_ok(json!({
        "success": true,
        "domain": clean_domain,
        "client_ip": client_ip,
        "forced": true
    }))
}

// ==================== PER-DEVICE DOMAIN RULES =============

#[derive(Deserialize)]
pub struct SetDeviceDomainRulesRequest {
    pub ip: String,
    pub rules: Vec<crate::config::DeviceDomainRule>,
}

/// GET /api/devices/domain-rules
pub async fn get_device_domain_rules(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    api_ok(json!(cfg.device_domain_rules))
}

/// POST /api/devices/domain-rules
pub async fn set_device_domain_rules(
    State(state): State<AppState>,
    Json(body): Json<SetDeviceDomainRulesRequest>,
) -> Response {
    let clean_ip = body.ip.trim();
    if !crate::config::is_valid_ip_or_cidr(clean_ip) {
        return api_err(format!("Некорректный IP-адрес или CIDR устройства: '{clean_ip}'"));
    }

    // Валидация правил (домены и target шлюзов)
    let mut validated_rules = Vec::with_capacity(body.rules.len());
    for r in &body.rules {
        let norm_dom = crate::config::normalize_domain(&r.domain);
        if !crate::config::is_valid_domain(&norm_dom) {
            return api_err(format!("Некорректный домен в правиле: '{}'", r.domain));
        }
        let target = r.target.trim();
        if target.is_empty() || target.contains(',') || target.contains('\n') || target.contains('\r') {
            return api_err(format!("Некорректный целевой шлюз (target): '{}'", r.target));
        }
        validated_rules.push(crate::config::DeviceDomainRule {
            domain: norm_dom,
            target: target.to_string(),
        });
    }

    let mut tx = match ConfigTx::begin(&state).await {
        Ok(tx) => tx,
        Err(e) => return api_err(e),
    };

    if validated_rules.is_empty() {
        tx.config_mut().device_domain_rules.remove(clean_ip);
    } else {
        tx.config_mut().device_domain_rules.insert(clean_ip.to_string(), validated_rules);
    }

    let raw_yaml = match tx.read_yaml().await {
        Ok(y) => y,
        Err(e) => return api_err(e),
    };
    let (new_yaml, _) = match crate::routing::apply_routing(&raw_yaml, tx.config()) {
        Ok(res) => res,
        Err(e) => return api_err(format!("Ошибка формирования маршрутов: {e}")),
    };

    if let Err(e) = tx.set_yaml(new_yaml) {
        return api_err(e);
    }

    if let Err(e) = tx.commit_and_reload().await {
        return api_err(e);
    }

    log_i!("Обновлены индивидуальные доменные правила для устройства {}", clean_ip);
    api_ok(json!({ "saved": true, "applied": true, "ip": clean_ip }))
}

// ==================== GEOIP & GEOSITE БАЗЫ =============

/// GET /api/system/geo-info — информация о базах GeoIP и GeoSite
pub async fn get_geo_info(State(state): State<AppState>) -> Response {
    let cfg = state.cfg_snapshot().await;
    let base_dir = std::path::Path::new(&cfg.mihomo.config_path).parent().unwrap_or(std::path::Path::new("/opt/etc/mihomo"));
    let geoip_path = base_dir.join("geoip.dat");
    let geosite_path = base_dir.join("geosite.dat");

    let geoip_meta = tokio::fs::metadata(&geoip_path).await.ok();
    let geosite_meta = tokio::fs::metadata(&geosite_path).await.ok();

    api_ok(json!({
        "geoip": {
            "size": geoip_meta.as_ref().map(|m| m.len()).unwrap_or(0),
            "updated_at": geoip_meta.and_then(|m| m.modified().ok())
                .map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M:%S").to_string())
                .unwrap_or_else(|| "Неизвестно".into()),
        },
        "geosite": {
            "size": geosite_meta.as_ref().map(|m| m.len()).unwrap_or(0),
            "updated_at": geosite_meta.and_then(|m| m.modified().ok())
                .map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M:%S").to_string())
                .unwrap_or_else(|| "Неизвестно".into()),
        }
    }))
}

use super::is_valid_connection_id;

pub const MIN_GEO_DB_BYTES: u64 = 1_000_000;
pub const MAX_GEO_DB_BYTES: u64 = 32 * 1024 * 1024;

static GEO_UPDATE_LOCK: std::sync::LazyLock<tokio::sync::Mutex<()>> =
    std::sync::LazyLock::new(|| tokio::sync::Mutex::new(()));

fn parse_expected_sha256(sum_text: &str) -> Result<String, String> {
    let expected = sum_text
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Некорректный формат .sha256sum".to_string());
    }
    Ok(expected.to_ascii_lowercase())
}

#[cfg(test)]
pub fn verify_sha256_sum(bytes: &[u8], sum_text: &str) -> Result<(), String> {
    use sha2::Digest;
    let expected = parse_expected_sha256(sum_text)?;
    let actual = hex::encode(sha2::Sha256::digest(bytes));
    if !actual.eq_ignore_ascii_case(&expected) {
        return Err(format!(
            "Контрольная сумма SHA-256 не совпадает (ожидалось {}, получено {})",
            expected, actual
        ));
    }
    Ok(())
}

/// Потоковая загрузка geo-базы напрямую на диск с лимитом размера и проверкой SHA-256 (BUG-110).
/// Исключает буферизацию 25–30 МБ в RAM и удаляет временный файл при любой ошибке.
pub async fn stream_response_to_file_verified(
    mut resp: reqwest::Response,
    dest_tmp: &std::path::Path,
    min_bytes: u64,
    max_bytes: u64,
    sum_text: &str,
) -> Result<u64, String> {
    use sha2::Digest;
    use tokio::io::AsyncWriteExt;

    let expected = parse_expected_sha256(sum_text)?;
    if let Some(cl) = resp.content_length() {
        if cl > max_bytes {
            return Err(format!(
                "Размер файла ({} байт) превышает лимит ({} байт)",
                cl, max_bytes
            ));
        }
    }

    let file = tokio::fs::File::create(dest_tmp)
        .await
        .map_err(|e| format!("Ошибка создания {}: {}", dest_tmp.display(), e))?;
    let mut writer = tokio::io::BufWriter::with_capacity(64 * 1024, file);
    let mut hasher = sha2::Sha256::new();
    let mut total_bytes: u64 = 0;

    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                total_bytes = total_bytes.saturating_add(chunk.len() as u64);
                if total_bytes > max_bytes {
                    drop(writer);
                    let _ = tokio::fs::remove_file(dest_tmp).await;
                    return Err(format!(
                        "Превышен лимит размера geo-базы ({} байт)",
                        max_bytes
                    ));
                }
                hasher.update(&chunk);
                if let Err(e) = writer.write_all(&chunk).await {
                    drop(writer);
                    let _ = tokio::fs::remove_file(dest_tmp).await;
                    return Err(format!("Ошибка записи {}: {}", dest_tmp.display(), e));
                }
            }
            Ok(None) => break,
            Err(e) => {
                drop(writer);
                let _ = tokio::fs::remove_file(dest_tmp).await;
                return Err(format!("Ошибка потоковой загрузки: {}", e.without_url()));
            }
        }
    }

    if total_bytes < min_bytes {
        drop(writer);
        let _ = tokio::fs::remove_file(dest_tmp).await;
        return Err(format!(
            "Скачанный файл поврежден или имеет неверный размер ({} < {} байт)",
            total_bytes, min_bytes
        ));
    }

    if let Err(e) = writer.flush().await {
        drop(writer);
        let _ = tokio::fs::remove_file(dest_tmp).await;
        return Err(format!("Ошибка flush {}: {}", dest_tmp.display(), e));
    }
    let file = writer.into_inner();
    if let Err(e) = file.sync_all().await {
        drop(file);
        let _ = tokio::fs::remove_file(dest_tmp).await;
        return Err(format!("Ошибка sync_all {}: {}", dest_tmp.display(), e));
    }
    drop(file);

    let actual = hex::encode(hasher.finalize());
    if !actual.eq_ignore_ascii_case(&expected) {
        let _ = tokio::fs::remove_file(dest_tmp).await;
        return Err(format!(
            "Контрольная сумма SHA-256 не совпадает (ожидалось {}, получено {})",
            expected, actual
        ));
    }

    Ok(total_bytes)
}

async fn sync_parent_dir(dir: &std::path::Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        let dir = dir.to_path_buf();
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            let f = std::fs::File::open(&dir)
                .map_err(|e| format!("Ошибка открытия каталога {}: {}", dir.display(), e))?;
            f.sync_all()
                .map_err(|e| format!("Ошибка sync_all каталога {}: {}", dir.display(), e))?;
            Ok(())
        })
        .await
        .map_err(|e| format!("Ошибка задачи sync_parent_dir: {}", e))??;
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
    Ok(())
}

/// POST /api/system/geo-update — загрузка актуальных GeoIP и GeoSite (потоково, с лимитом RAM и блокировкой)
pub async fn update_geo_databases(State(state): State<AppState>) -> Response {
    let _geo_guard = GEO_UPDATE_LOCK.lock().await;
    let cfg = state.cfg_snapshot().await;
    let base_dir = std::path::Path::new(&cfg.mihomo.config_path)
        .parent()
        .unwrap_or(std::path::Path::new("/opt/etc/mihomo"));

    let geoip_url = "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geoip.dat";
    let geoip_sha_url =
        "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geoip.dat.sha256sum";
    let geosite_url =
        "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geosite.dat";
    let geosite_sha_url =
        "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geosite.dat.sha256sum";

    let client = if let Ok(proxy) = reqwest::Proxy::all(cfg.mihomo_proxy_url()) {
        reqwest::Client::builder()
            .proxy(proxy)
            .timeout(std::time::Duration::from_secs(90))
            .build()
            .unwrap_or_else(|_| state.http.clone())
    } else {
        state.http.clone()
    };

    let nonce = format!("{}.{}", std::process::id(), crate::auth::random_hex(6));
    let tmp_geoip = base_dir.join(format!("geoip.dat.tmp.{nonce}"));
    let tmp_geosite = base_dir.join(format!("geosite.dat.tmp.{nonce}"));

    // 1. GeoIP: сначала контрольная сумма, затем потоковая запись во временный файл с проверкой SHA-256
    let geoip_sha_text = match client.get(geoip_sha_url).send().await {
        Ok(r) if r.status().is_success() => match r.text().await {
            Ok(t) => t,
            Err(e) => return api_err(format!("Ошибка чтения geoip.dat.sha256sum: {}", e.without_url())),
        },
        Err(e) => return api_err(format!("Ошибка загрузки geoip.dat.sha256sum: {}", e.without_url())),
        Ok(r) => return api_err(format!("Ошибка сервера при загрузке geoip.dat.sha256sum: {}", r.status())),
    };
    let geoip_resp = match client.get(geoip_url).send().await {
        Ok(r) if r.status().is_success() => r,
        Err(e) => return api_err(format!("Ошибка загрузки geoip.dat: {}", e.without_url())),
        Ok(r) => return api_err(format!("Ошибка сервера при загрузке geoip.dat: {}", r.status())),
    };
    let geoip_size = match stream_response_to_file_verified(
        geoip_resp,
        &tmp_geoip,
        MIN_GEO_DB_BYTES,
        MAX_GEO_DB_BYTES,
        &geoip_sha_text,
    )
    .await
    {
        Ok(sz) => sz,
        Err(e) => return api_err(format!("Проверка geoip.dat: {}", e)),
    };

    // 2. GeoSite: последовательно (без пикового удвоения RAM)
    let geosite_sha_text = match client.get(geosite_sha_url).send().await {
        Ok(r) if r.status().is_success() => match r.text().await {
            Ok(t) => t,
            Err(e) => {
                let _ = tokio::fs::remove_file(&tmp_geoip).await;
                return api_err(format!("Ошибка чтения geosite.dat.sha256sum: {}", e.without_url()));
            }
        },
        Err(e) => {
            let _ = tokio::fs::remove_file(&tmp_geoip).await;
            return api_err(format!("Ошибка загрузки geosite.dat.sha256sum: {}", e.without_url()));
        }
        Ok(r) => {
            let _ = tokio::fs::remove_file(&tmp_geoip).await;
            return api_err(format!("Ошибка сервера при загрузке geosite.dat.sha256sum: {}", r.status()));
        }
    };
    let geosite_resp = match client.get(geosite_url).send().await {
        Ok(r) if r.status().is_success() => r,
        Err(e) => {
            let _ = tokio::fs::remove_file(&tmp_geoip).await;
            return api_err(format!("Ошибка загрузки geosite.dat: {}", e.without_url()));
        }
        Ok(r) => {
            let _ = tokio::fs::remove_file(&tmp_geoip).await;
            return api_err(format!("Ошибка сервера при загрузке geosite.dat: {}", r.status()));
        }
    };
    let geosite_size = match stream_response_to_file_verified(
        geosite_resp,
        &tmp_geosite,
        MIN_GEO_DB_BYTES,
        MAX_GEO_DB_BYTES,
        &geosite_sha_text,
    )
    .await
    {
        Ok(sz) => sz,
        Err(e) => {
            let _ = tokio::fs::remove_file(&tmp_geoip).await;
            return api_err(format!("Проверка geosite.dat: {}", e));
        }
    };

    let geoip_path = base_dir.join("geoip.dat");
    let geosite_path = base_dir.join("geosite.dat");

    if let Err(e) = atomic_swap_geo_pair(&tmp_geoip, &geoip_path, &tmp_geosite, &geosite_path, &nonce).await {
        return api_err(e);
    }
    if let Err(e) = sync_parent_dir(base_dir).await {
        return api_err(e);
    }

    // Atomicity #12: сериализуем reload Mihomo под routing_lock, чтобы не гоняться с ConfigTx
    let reload_res = {
        let _routing_guard = state.routing_lock.lock().await;
        let fresh_cfg = state.cfg_snapshot().await;
        mihomo::reload_config(&state.http, &fresh_cfg).await
    };
    if let Err(e) = reload_res {
        return api_err(format!("Базы GeoIP/GeoSite обновлены, но reload Mihomo не удался: {e}"));
    }

    api_ok(json!({
        "success": true,
        "geoip_size": geoip_size,
        "geosite_size": geosite_size,
        "updated_at": chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
    }))
}

/// Atomicity #12: сериализация фоновых задач `override_sync`, чтобы чтение актуального `cfg_snapshot()`
/// и запись `geo_override` не перетирали более свежие изменения доменов устаревшим снапшотом.
static OVERRIDE_BG_LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();

fn spawn_override_sync_latest(state: AppState) {
    tokio::spawn(async move {
        let _guard = OVERRIDE_BG_LOCK.get_or_init(|| tokio::sync::Mutex::new(())).lock().await;
        let latest_cfg = state.cfg_snapshot().await;
        let cdns_bg: Vec<String> = crate::cdn_discovery::expand_bundles(&latest_cfg.force_domains)
            .into_iter()
            .collect();
        if let Err(e) = crate::override_sync::sync_from_config(&latest_cfg, &cdns_bg).await {
            crate::log_w!("[OVERRIDE] Ошибка фоновой синхронизации geo_override: {e}");
        }
    });
}

/// Atomicity #12: парная подмена geoip.dat + geosite.dat с откатом geoip.dat из резервной копии
/// при сбое переименования geosite.dat.
async fn atomic_swap_geo_pair(
    tmp_geoip: &std::path::Path,
    geoip_path: &std::path::Path,
    tmp_geosite: &std::path::Path,
    geosite_path: &std::path::Path,
    nonce: &str,
) -> Result<(), String> {
    let geoip_bak = geoip_path.with_file_name(format!("geoip.dat.bak.{nonce}"));
    let had_prev_geoip = geoip_path.exists();
    if had_prev_geoip {
        if let Err(e) = tokio::fs::rename(geoip_path, &geoip_bak).await {
            let _ = tokio::fs::remove_file(tmp_geoip).await;
            let _ = tokio::fs::remove_file(tmp_geosite).await;
            return Err(format!("Ошибка резервного копирования geoip.dat: {e}"));
        }
    }

    if let Err(e) = tokio::fs::rename(tmp_geoip, geoip_path).await {
        if had_prev_geoip {
            let _ = tokio::fs::rename(&geoip_bak, geoip_path).await;
        }
        let _ = tokio::fs::remove_file(tmp_geoip).await;
        let _ = tokio::fs::remove_file(tmp_geosite).await;
        return Err(format!("Ошибка обновления geoip.dat: {e}"));
    }

    if let Err(e) = tokio::fs::rename(tmp_geosite, geosite_path).await {
        // Откатываем geoip.dat к прежней версии при частичном сбое
        if had_prev_geoip {
            let _ = tokio::fs::rename(&geoip_bak, geoip_path).await;
        } else {
            let _ = tokio::fs::remove_file(geoip_path).await;
        }
        let _ = tokio::fs::remove_file(tmp_geosite).await;
        return Err(format!("Ошибка обновления geosite.dat (geoip.dat откатан): {e}"));
    }

    if had_prev_geoip {
        let _ = tokio::fs::remove_file(&geoip_bak).await;
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct CheckDomainQuery {
    pub domain: String,
}

/// GET /api/diagnostics/check-domain — Быстрая диагностика («Почему не открывается?»)
pub async fn check_domain(
    State(state): State<AppState>,
    axum::extract::Query(query): axum::extract::Query<CheckDomainQuery>,
) -> Response {
    let cfg = state.config.read().await.clone();
    match crate::adguard::check_domain_adguard(&state.http, &cfg, &query.domain).await {
        Ok(res) => api_ok(serde_json::to_value(res).unwrap_or(serde_json::Value::Null)),
        Err(e) => api_err(&e),
    }
}

#[derive(Deserialize)]
pub struct UnblockDomainReq {
    pub domain: String,
}

/// POST /api/diagnostics/unblock-domain — Разблокировать в 1 клик через AdGuard Home
pub async fn unblock_domain(
    State(state): State<AppState>,
    axum::extract::Json(body): axum::extract::Json<UnblockDomainReq>,
) -> Response {
    let cfg = state.config.read().await.clone();
    match crate::adguard::unblock_domain_adguard(&state.http, &cfg.adguard, &body.domain).await {
        Ok(rule) => api_ok(json!({
            "message": format!("Правило исключения '{}' успешно добавлено в AdGuard Home", rule),
            "rule": rule,
        })),
        Err(e) => api_err(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_id_validation_rejects_traversal_and_oversized() {
        assert!(is_valid_connection_id("abc-123_def.456"));
        assert!(!is_valid_connection_id(""));
        assert!(!is_valid_connection_id("."));
        assert!(!is_valid_connection_id(".."));
        assert!(!is_valid_connection_id("../proxies"));
        assert!(!is_valid_connection_id("id/with/slash"));
        assert!(!is_valid_connection_id("id?foo=bar"));
        assert!(!is_valid_connection_id(&"a".repeat(129)));
        assert!(is_valid_connection_id(&"a".repeat(128)));
    }

    #[test]
    fn sha256_sum_verification_is_fail_closed() {
        use sha2::Digest;
        let payload = b"geoip-test-payload";
        let expected = hex::encode(sha2::Sha256::digest(payload));
        assert!(verify_sha256_sum(payload, &format!("{}  geoip.dat\n", expected)).is_ok());
        assert!(verify_sha256_sum(payload, &expected.to_uppercase()).is_ok());
        assert!(verify_sha256_sum(payload, "").is_err());
        assert!(verify_sha256_sum(payload, "not-a-hex-digest  geoip.dat").is_err());
        assert!(verify_sha256_sum(b"tampered", &format!("{}  geoip.dat", expected)).is_err());
    }

    #[test]
    fn regression_medium_13_apply_domain_rule_mutation_shared_core() {
        let mut cfg = config::AppConfig::default();

        // AddForce normalizes domain and avoids duplicates
        let d = apply_domain_rule_mutation(&mut cfg, "  HTTPS://Example.COM/path ", DomainRuleAction::AddForce)
            .expect("valid domain must succeed");
        assert_eq!(d, "example.com");
        assert_eq!(cfg.force_domains, vec!["example.com"]);
        assert!(cfg.direct_domains.is_empty());

        // Second AddForce is idempotent
        apply_domain_rule_mutation(&mut cfg, "EXAMPLE.COM", DomainRuleAction::AddForce).unwrap();
        assert_eq!(cfg.force_domains, vec!["example.com"]);

        // AddDirect moves domain out of force_domains into direct_domains
        apply_domain_rule_mutation(&mut cfg, "example.com", DomainRuleAction::AddDirect).unwrap();
        assert!(cfg.force_domains.is_empty());
        assert_eq!(cfg.direct_domains, vec!["example.com"]);

        // AddForce moves domain back from direct_domains into force_domains
        apply_domain_rule_mutation(&mut cfg, "example.com", DomainRuleAction::AddForce).unwrap();
        assert_eq!(cfg.force_domains, vec!["example.com"]);
        assert!(cfg.direct_domains.is_empty());

        // Remove clears both lists
        apply_domain_rule_mutation(&mut cfg, "example.com", DomainRuleAction::Remove).unwrap();
        assert!(cfg.force_domains.is_empty());
        assert!(cfg.direct_domains.is_empty());

        // Invalid domain is rejected
        assert!(apply_domain_rule_mutation(&mut cfg, "not a domain!!", DomainRuleAction::AddForce).is_err());
    }

    #[tokio::test]
    async fn regression_bug_110_stream_geo_db_enforces_max_bytes_and_preserves_existing() {
        use sha2::Digest;

        let dir = std::env::temp_dir().join(format!(
            "xkeen_bug110_geo_{}_{}",
            std::process::id(),
            crate::auth::random_hex(6)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let existing_dat = dir.join("geoip.dat");
        std::fs::write(&existing_dat, b"original-good-geoip").unwrap();

        let big_payload = vec![b'A'; 4096];
        let small_payload = b"valid-streamed-geoip-payload".to_vec();
        let small_sha = hex::encode(sha2::Sha256::digest(&small_payload));
        let big_sha = hex::encode(sha2::Sha256::digest(&big_payload));

        let app = axum::Router::new()
            .route(
                "/big",
                axum::routing::get({
                    let p = big_payload.clone();
                    move || {
                        let p = p.clone();
                        async move { p }
                    }
                }),
            )
            .route(
                "/ok",
                axum::routing::get({
                    let p = small_payload.clone();
                    move || {
                        let p = p.clone();
                        async move { p }
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();

        // 1. Oversized response must fail and clean up temp file without touching existing .dat
        let tmp_over = dir.join("geoip.dat.tmp.over");
        let resp_over = client.get(format!("http://127.0.0.1:{port}/big")).send().await.unwrap();
        let err = stream_response_to_file_verified(resp_over, &tmp_over, 8, 1024, &big_sha)
            .await
            .expect_err("oversized geo response must fail");
        assert!(err.contains("лимит"), "unexpected error: {err}");
        assert!(!tmp_over.exists(), "temp file must be removed on size limit failure");
        assert_eq!(std::fs::read(&existing_dat).unwrap(), b"original-good-geoip");

        // 2. Mismatched SHA-256 must fail and remove temp file
        let tmp_bad_sha = dir.join("geoip.dat.tmp.badsha");
        let resp_bad = client.get(format!("http://127.0.0.1:{port}/ok")).send().await.unwrap();
        let wrong_sha = "0".repeat(64);
        assert!(
            stream_response_to_file_verified(resp_bad, &tmp_bad_sha, 8, 1024, &wrong_sha)
                .await
                .is_err()
        );
        assert!(!tmp_bad_sha.exists(), "temp file must be removed on SHA-256 mismatch");

        // 3. Valid streamed payload with matching SHA-256 succeeds
        let tmp_ok = dir.join("geoip.dat.tmp.ok");
        let resp_ok = client.get(format!("http://127.0.0.1:{port}/ok")).send().await.unwrap();
        let written = stream_response_to_file_verified(resp_ok, &tmp_ok, 8, 1024, &small_sha)
            .await
            .expect("valid streamed geo payload must succeed");
        assert_eq!(written, small_payload.len() as u64);
        assert_eq!(std::fs::read(&tmp_ok).unwrap(), small_payload);

        srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn regression_atomicity_12_atomic_swap_geo_pair_rolls_back_geoip_on_geosite_failure() {
        let dir = std::env::temp_dir().join(format!("xkeen-geo-swap-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&dir).unwrap();
        let geoip_path = dir.join("geoip.dat");
        let geosite_path = dir.join("geosite.dat");
        let tmp_geoip = dir.join("geoip.dat.tmp.1");
        let missing_tmp_geosite = dir.join("geosite.dat.tmp.missing");

        std::fs::write(&geoip_path, b"OLD_GEOIP").unwrap();
        std::fs::write(&geosite_path, b"OLD_GEOSITE").unwrap();
        std::fs::write(&tmp_geoip, b"NEW_GEOIP").unwrap();

        let err = atomic_swap_geo_pair(&tmp_geoip, &geoip_path, &missing_tmp_geosite, &geosite_path, "1")
            .await
            .expect_err("missing tmp_geosite must fail swap and roll back geoip");
        assert!(err.contains("откатан"), "unexpected error: {err}");
        assert_eq!(std::fs::read(&geoip_path).unwrap(), b"OLD_GEOIP", "geoip.dat must be restored on geosite rename failure");
        assert_eq!(std::fs::read(&geosite_path).unwrap(), b"OLD_GEOSITE");

        // Now verify happy path cleans up backup
        std::fs::write(&tmp_geoip, b"NEW_GEOIP_2").unwrap();
        let tmp_geosite = dir.join("geosite.dat.tmp.2");
        std::fs::write(&tmp_geosite, b"NEW_GEOSITE_2").unwrap();
        atomic_swap_geo_pair(&tmp_geoip, &geoip_path, &tmp_geosite, &geosite_path, "2")
            .await
            .expect("valid geo swap must succeed");
        assert_eq!(std::fs::read(&geoip_path).unwrap(), b"NEW_GEOIP_2");
        assert_eq!(std::fs::read(&geosite_path).unwrap(), b"NEW_GEOSITE_2");
        assert!(!dir.join("geoip.dat.bak.2").exists(), "backup must be cleaned up on success");

        let _ = std::fs::remove_dir_all(&dir);
    }
}

