use axum::extract::State;
use axum::response::{IntoResponse, Json, Response};
use serde::Deserialize;
use serde_json::json;

use super::{api_err, api_ok, ApiResult, AppError};
use crate::{config, log_e, log_i, AppState};

/// Каталог бэкапов панели: {backup_dir}/xkeen-route.
fn backup_root(cfg: &config::AppConfig) -> std::path::PathBuf {
    std::path::Path::new(&cfg.system.backup_dir).join("xkeen-route")
}

/// Валидация имени бэкапа (защита от path traversal).
fn valid_backup_name(name: &str) -> bool {
    name.len() > 3
        && name.starts_with("xr-")
        && !name.contains("..")
        && !name.contains('/')
        && !name.contains('\\')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn is_valid_provider_backup_name(prov_file: &str) -> bool {
    let Some(stem) = prov_file.strip_suffix(".yaml") else {
        return false;
    };
    !stem.is_empty()
        && !stem.starts_with('.')
        && !prov_file.contains('/')
        && !prov_file.contains('\\')
        && !prov_file.contains("..")
}

async fn is_symlink_path(path: &std::path::Path) -> bool {
    tokio::fs::symlink_metadata(path)
        .await
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

async fn read_regular_file_string(path: &std::path::Path) -> Result<String, String> {
    if is_symlink_path(path).await {
        return Err(format!("Символические ссылки запрещены: {}", path.display()));
    }
    tokio::fs::read_to_string(path)
        .await
        .map_err(|e| format!("Ошибка чтения {}: {e}", path.display()))
}

async fn set_private_dir_mode(dir: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).await;
    }
    #[cfg(not(unix))]
    let _ = dir;
}

async fn set_private_file_mode(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).await;
    }
    #[cfg(not(unix))]
    let _ = path;
}

async fn write_private_backup_file(path: &std::path::Path, content: &[u8]) -> std::io::Result<()> {
    use tokio::io::AsyncWriteExt;
    let mut opts = tokio::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        opts.mode(0o600);
    }
    let mut f = opts.open(path).await?;
    f.write_all(content).await?;
    f.sync_all().await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).await;
    }
    Ok(())
}

/// GET /api/backups — список бэкапов.
pub async fn list_backups(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    let root = backup_root(&cfg);
    let mut items: Vec<serde_json::Value> = Vec::new();
    if let Ok(mut rd) = tokio::fs::read_dir(&root).await {
        let mut names: Vec<String> = Vec::new();
        while let Ok(Some(e)) = rd.next_entry().await {
            if e.path().is_dir() {
                let name = e.file_name().to_string_lossy().to_string();
                if valid_backup_name(&name) {
                    names.push(name);
                }
            }
        }
        names.sort();
        names.reverse();
        for n in names {
            items.push(json!({ "name": n }));
        }
    }
    api_ok(json!({ "backups": items, "dir": root.display().to_string() }))
}

/// POST /api/backups — создать бэкап (config.yaml Mihomo + config.json панели + опционально zapret.conf и zapret-hosts.txt).
pub async fn create_backup(State(state): State<AppState>) -> Response {
    let _guards = state.lock_config_and_routing().await;

    let cfg = state.config.read().await.clone();
    let ts = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f");
    let name = format!("xr-{ts}");
    let root = backup_root(&cfg);
    let dir = root.join(&name);
    let tmp_dir = root.join(format!("xr-{ts}.tmp"));

    if let Err(e) = tokio::fs::create_dir_all(&tmp_dir).await {
        return api_err(format!("Не удалось создать временный каталог бэкапа {}: {e}", tmp_dir.display()));
    }
    set_private_dir_mode(&root).await;
    set_private_dir_mode(&tmp_dir).await;

    // 1. config.yaml Mihomo
    if let Err(e) = tokio::fs::copy(&cfg.mihomo.config_path, tmp_dir.join("config.yaml")).await {
        let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
        return api_err(format!("Не удалось скопировать {}: {e}", cfg.mihomo.config_path));
    }
    // 2. config.json панели
    if let Err(e) = tokio::fs::copy(state.config_path.as_path(), tmp_dir.join("config.json")).await {
        let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
        return api_err(format!("Не удалось скопировать {}: {e}", state.config_path.display()));
    }
    // 3. zapret.conf (если существует)
    let zapret_candidates = [
        "/opt/zapret/config/zapret.conf",
        "/opt/etc/zapret/zapret.conf",
    ];
    for zp in zapret_candidates {
        let p = std::path::Path::new(zp);
        if p.is_file() {
            if let Err(e) = tokio::fs::copy(p, tmp_dir.join("zapret.conf")).await {
                let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
                return api_err(format!("Не удалось скопировать {zp}: {e}"));
            }
            break;
        }
    }
    // 4. zapret-hosts.txt (если существует)
    let hosts_candidates = [
        "/opt/etc/zapret/zapret-hosts.txt",
        "/opt/zapret/config/zapret-hosts.txt",
    ];
    for hp in hosts_candidates {
        let p = std::path::Path::new(hp);
        if p.is_file() {
            if let Err(e) = tokio::fs::copy(p, tmp_dir.join("zapret-hosts.txt")).await {
                let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
                return api_err(format!("Не удалось скопировать {hp}: {e}"));
            }
            break;
        }
    }
    // 5. ru_exclude_override.lst (если существует)
    let override_path = std::path::Path::new(crate::override_sync::OVERRIDE_FILE);
    if override_path.is_file() {
        if let Err(e) = tokio::fs::copy(override_path, tmp_dir.join("ru_exclude_override.lst")).await {
            let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
            return api_err(format!("Не удалось скопировать {}: {e}", override_path.display()));
        }
    }
    // 6. AdGuardHome.yaml (если существует)
    let agh_candidates = [
        cfg.adguard.config_path.as_str(),
        "/opt/etc/AdGuardHome.yaml",
        "/opt/etc/AdGuardHome/AdGuardHome.yaml",
    ];
    for ap in agh_candidates {
        let p = std::path::Path::new(ap);
        if p.is_file() {
            if let Err(e) = tokio::fs::copy(p, tmp_dir.join("AdGuardHome.yaml")).await {
                let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
                return api_err(format!("Не удалось скопировать {ap}: {e}"));
            }
            break;
        }
    }
    // 7. Локальные файлы провайдеров (providers/*.yaml, R03)
    let prov_dir = std::path::Path::new(&cfg.mihomo.config_path)
        .parent()
        .map(|p| p.join("providers"))
        .unwrap_or_else(|| std::path::PathBuf::from("providers"));
    if prov_dir.is_dir() {
        let dst_prov_dir = tmp_dir.join("providers");
        if let Ok(mut rd) = tokio::fs::read_dir(&prov_dir).await {
            while let Ok(Some(ent)) = rd.next_entry().await {
                let p = ent.path();
                let fname = ent.file_name().to_string_lossy().to_string();
                if p.is_file()
                    && fname.ends_with(".yaml")
                    && !fname.starts_with("__free_sub_probe")
                {
                    if let Err(e) = tokio::fs::create_dir_all(&dst_prov_dir).await {
                        let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
                        return api_err(format!("Не удалось создать каталог providers бэкапа: {e}"));
                    }
                    set_private_dir_mode(&dst_prov_dir).await;
                    let dst_prov_file = dst_prov_dir.join(&fname);
                    if let Err(e) = tokio::fs::copy(&p, &dst_prov_file).await {
                        let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
                        return api_err(format!("Не удалось скопировать провайдер {}: {e}", p.display()));
                    }
                    set_private_file_mode(&dst_prov_file).await;
                }
            }
        }
    }

    // AUD-11: все файлы в бэкапе имеют права 0600, каталог бэкапа и корень бэкапов — 0700
    if let Ok(mut rd) = tokio::fs::read_dir(&tmp_dir).await {
        while let Ok(Some(ent)) = rd.next_entry().await {
            let p = ent.path();
            if p.is_file() {
                set_private_file_mode(&p).await;
            }
        }
    }

    // Атомарно активируем каталог бэкапа только после успешной записи полного комплекта
    if let Err(e) = tokio::fs::rename(&tmp_dir, &dir).await {
        let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
        return api_err(format!("Ошибка фиксации бэкапа: {e}"));
    }
    set_private_dir_mode(&dir).await;

    log_i!("Бэкап создан: {} ({})", name, dir.display());
    api_ok(json!({ "name": name, "dir": dir.display().to_string() }))
}

#[derive(Deserialize)]
pub struct BackupReq {
    pub name: String,
}

/// POST /api/backups/restore — восстановить конфиги из бэкапа через ConfigTx, reload Mihomo.
pub async fn restore_backup(State(state): State<AppState>, Json(req): Json<BackupReq>) -> Response {
    if !valid_backup_name(&req.name) {
        return api_err("Некорректное имя бэкапа");
    }
    let dir = backup_root(&*state.cfg_snapshot().await).join(&req.name);
    if !dir.is_dir() {
        return api_err(format!("Бэкап {} не найден", req.name));
    }
    let src_yaml = dir.join("config.yaml");
    let src_json = dir.join("config.json");
    if !src_yaml.exists() || !src_json.exists() {
        return api_err(format!("В бэкапе {} отсутствуют необходимые файлы (config.yaml / config.json)", req.name));
    }

    // 1. Предварительное чтение и валидация файлов бэкапа ДО захвата блокировок и изменений на диске
    let new_yaml_content = match read_regular_file_string(&src_yaml).await {
        Ok(s) if !s.trim().is_empty() => s,
        Ok(_) => return api_err("Файл config.yaml в бэкапе пуст"),
        Err(e) => return api_err(format!("Не удалось прочитать config.yaml из бэкапа: {e}")),
    };
    if let Err(e) = crate::transaction::validate_yaml_syntax(&new_yaml_content) {
        return api_err(format!("Синтаксическая ошибка в config.yaml бэкапа: {e}"));
    }

    let new_json_content = match read_regular_file_string(&src_json).await {
        Ok(s) => s,
        Err(e) => return api_err(format!("Не удалось прочитать config.json из бэкапа: {e}")),
    };
    let mut new_cfg: config::AppConfig = match serde_json::from_str(&new_json_content) {
        Ok(c) => c,
        Err(e) => return api_err(format!("Файл config.json в бэкапе поврежден: {e}")),
    };

    // 2. Старт транзакции через ConfigTx с блокировками и снапшотами ДО preserve_sealed_fields (BUG-165)
    let mut tx = match crate::transaction::ConfigTx::begin(&state).await {
        Ok(tx) => tx,
        Err(e) => return api_err(format!("Ошибка начала транзакции восстановления: {e}")),
    };

    // BK-04: Сохранение локальных путей хоста, auth, пломбы fleet и восстановление "******" секретов
    // строго от актуального tx.config() под config_lock (AUDIT-015, AUD-28, INV-5, BUG-165)
    let cfg = tx.config().clone();
    new_cfg.system = cfg.system.clone();
    new_cfg.mihomo.config_path = cfg.mihomo.config_path.clone();
    new_cfg.adguard.config_path = cfg.adguard.config_path.clone();
    crate::fleet::preserve_sealed_fields(&cfg, &mut new_cfg);
    if let Err(e) = crate::transaction::validate_and_sanitize_config(&cfg, &mut new_cfg) {
        return api_err(format!("Ошибка валидации конфигурации бэкапа: {e}"));
    }

    let final_yaml_content = if cfg.fleet.sealed {
        crate::fleet::apply::ensure_fleet_providers_in_yaml(&new_yaml_content, &new_cfg).0
    } else {
        new_yaml_content
    };
    if let Err(e) = tx.set_yaml(final_yaml_content) {
        return api_err(format!("Ошибка подготовки config.yaml: {e}"));
    }
    tx.stage_json(new_cfg);

    // Дополнительные файлы (R05: не скрываем ошибки чтения/подготовки)
    let src_zapret = dir.join("zapret.conf");
    if src_zapret.is_file() {
        let z_content = match read_regular_file_string(&src_zapret).await {
            Ok(c) => c,
            Err(e) => return api_err(format!("Ошибка чтения zapret.conf из бэкапа: {e}")),
        };
        if let Err(e) = crate::api::zapret::presets::validate_zapret_conf(&z_content) {
            return api_err(format!("Небезопасный zapret.conf в бэкапе: {e}"));
        }
        let z_candidates = [
            std::path::PathBuf::from("/opt/zapret/config/zapret.conf"),
            std::path::PathBuf::from("/opt/etc/zapret/zapret.conf"),
        ];
        for z_path in &z_candidates {
            if z_path.parent().map(|p| p.exists()).unwrap_or(false) {
                if let Err(e) = tx.set_extra_file(z_path.as_path(), z_content.clone(), false).await {
                    return api_err(format!("Ошибка подготовки zapret.conf: {e}"));
                }
                break;
            }
        }
    }

    let src_hosts = dir.join("zapret-hosts.txt");
    if src_hosts.is_file() {
        let h_content = match read_regular_file_string(&src_hosts).await {
            Ok(c) => c,
            Err(e) => return api_err(format!("Ошибка чтения zapret-hosts.txt из бэкапа: {e}")),
        };
        let h_candidates = [
            std::path::PathBuf::from("/opt/etc/zapret/zapret-hosts.txt"),
            std::path::PathBuf::from("/opt/zapret/config/zapret-hosts.txt"),
        ];
        for h_path in &h_candidates {
            if h_path.parent().map(|p| p.exists()).unwrap_or(false) {
                if let Err(e) = tx.set_extra_file(h_path.as_path(), h_content.clone(), false).await {
                    return api_err(format!("Ошибка подготовки zapret-hosts.txt: {e}"));
                }
                break;
            }
        }
    }

    let src_override = dir.join("ru_exclude_override.lst");
    if src_override.is_file() {
        let ov_content = match read_regular_file_string(&src_override).await {
            Ok(c) => c,
            Err(e) => return api_err(format!("Ошибка чтения ru_exclude_override.lst из бэкапа: {e}")),
        };
        let ov_path = std::path::Path::new(crate::override_sync::OVERRIDE_FILE);
        if ov_path.parent().map(|p| p.exists()).unwrap_or(false) {
            if let Err(e) = tx.set_extra_file(ov_path, ov_content, false).await {
                return api_err(format!("Ошибка подготовки ru_exclude_override.lst: {e}"));
            }
        }
    }

    let src_agh = dir.join("AdGuardHome.yaml");
    if src_agh.is_file() {
        let agh_content = match read_regular_file_string(&src_agh).await {
            Ok(c) => c,
            Err(e) => return api_err(format!("Ошибка чтения AdGuardHome.yaml из бэкапа: {e}")),
        };
        let agh_candidates = [
            std::path::PathBuf::from(&cfg.adguard.config_path),
            std::path::PathBuf::from("/opt/etc/AdGuardHome.yaml"),
            std::path::PathBuf::from("/opt/etc/AdGuardHome/AdGuardHome.yaml"),
        ];
        for a_path in &agh_candidates {
            if a_path.parent().map(|p| p.exists()).unwrap_or(false) {
                if let Err(e) = tx.set_extra_file(a_path.as_path(), agh_content.clone(), true).await {
                    return api_err(format!("Ошибка подготовки AdGuardHome.yaml: {e}"));
                }
                break;
            }
        }
    }

    // Локальные файлы провайдеров (providers/*.yaml, R03)
    let src_prov_dir = dir.join("providers");
    if src_prov_dir.is_dir() {
        let dst_prov_dir = std::path::Path::new(&cfg.mihomo.config_path)
            .parent()
            .map(|p| p.join("providers"))
            .unwrap_or_else(|| std::path::PathBuf::from("providers"));
        if let Err(e) = tokio::fs::create_dir_all(&dst_prov_dir).await {
            return api_err(format!("Ошибка создания каталога providers: {e}"));
        }
        if let Ok(mut rd) = tokio::fs::read_dir(&src_prov_dir).await {
            while let Ok(Some(ent)) = rd.next_entry().await {
                let p = ent.path();
                let fname = ent.file_name().to_string_lossy().to_string();
                if p.is_file() && fname.ends_with(".yaml") {
                    let prov_id = fname.strip_suffix(".yaml").unwrap_or(&fname);
                    if cfg.fleet.sealed
                        && cfg
                            .fleet
                            .managed_providers
                            .iter()
                            .any(|m| m.eq_ignore_ascii_case(prov_id))
                    {
                        continue;
                    }
                    let content = match read_regular_file_string(&p).await {
                        Ok(c) => c,
                        Err(e) => return api_err(format!("Ошибка чтения провайдера {fname}: {e}")),
                    };
                    if let Err(e) = tx.set_extra_file(&dst_prov_dir.join(&fname), content, true).await {
                        return api_err(format!("Ошибка подготовки провайдера {fname}: {e}"));
                    }
                }
            }
        }
    }

    // 3. Атомарное применение и reload с автоматическим двухфазным откатом при сбое (BK-05)
    let commit_res = tx.commit_and_reload().await;
    let recovery_required = tx.is_recovery_required();
    // R01: Освобождаем config_lock и routing_lock ДО вызова sync_vkturn_after_restore!
    drop(tx);
    match commit_res {
        Ok(_) => {
            crate::vkturn::sync_vkturn_after_restore(&state).await;
            log_i!("Конфиги атомарно восстановлены из бэкапа {}", req.name);
            api_ok(json!({ "restored": req.name }))
        }
        Err(e) => {
            let recovery_note = if recovery_required {
                " (ВНИМАНИЕ: требуется ручное восстановление файлов)"
            } else {
                ""
            };
            log_e!("Ошибка применения бэкапа {}: {e}{recovery_note}", req.name);
            api_err(format!("Ошибка применения бэкапа: {e}{recovery_note}"))
        }
    }
}

/// POST /api/backups/delete — удалить бэкап.
pub async fn delete_backup(State(state): State<AppState>, Json(req): Json<BackupReq>) -> ApiResult<Response> {
    if !valid_backup_name(&req.name) {
        return Err(AppError::bad_request("Некорректное имя бэкапа"));
    }
    let cfg = state.config.read().await.clone();
    let dir = backup_root(&cfg).join(&req.name);
    match tokio::fs::remove_dir_all(&dir).await {
        Ok(_) => {
            log_i!("Бэкап {} удалён", req.name);
            Ok(api_ok(json!({ "deleted": req.name })))
        }
        Err(e) => Err(AppError::internal(format!("Не удалось удалить {}: {e}", req.name))),
    }
}

// ==================== ЭКСПОРТ И ИМПОРТ БЭКАПОВ В БРАУЗЕРЕ =============

/// Маскирует секретные поля config.json перед экспортом/чтением (AUDIT-015, AUD-28).
pub fn redact_route_config_json(raw: &str) -> String {
    let Ok(mut val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return raw.to_string();
    };
    if let Some(auth) = val.get_mut("auth").and_then(|v| v.as_object_mut()) {
        auth.insert("password_hash".to_string(), json!(""));
        auth.insert("salt".to_string(), json!(""));
        auth.insert("session_secret".to_string(), json!(""));
    }
    if let Some(rci) = val.get_mut("rci").and_then(|v| v.as_object_mut()) {
        for k in ["password", "token"] {
            if rci.get(k).and_then(|v| v.as_str()).map(|s| !s.is_empty()).unwrap_or(false) {
                rci.insert(k.to_string(), json!("******"));
            }
        }
    }
    if let Some(notif) = val.get_mut("notifications").and_then(|v| v.as_object_mut()) {
        for k in ["telegram_bot_token", "webhook_url"] {
            if notif.get(k).and_then(|v| v.as_str()).map(|s| !s.is_empty()).unwrap_or(false) {
                notif.insert(k.to_string(), json!("******"));
            }
        }
    }
    if let Some(ag) = val.get_mut("adguard").and_then(|v| v.as_object_mut()) {
        if ag.get("password").and_then(|v| v.as_str()).map(|s| !s.is_empty()).unwrap_or(false) {
            ag.insert("password".to_string(), json!("******"));
        }
    }
    if let Some(anti) = val.get_mut("antigravity").and_then(|v| v.as_object_mut()) {
        if anti.get("own_proxy").and_then(|v| v.as_str()).map(|s| !s.is_empty()).unwrap_or(false) {
            anti.insert("own_proxy".to_string(), json!("******"));
        }
    }
    if let Some(vk) = val.get_mut("vkturn").and_then(|v| v.as_object_mut()) {
        for k in ["vk_token", "profile_token", "password", "vk_js_bootstrap"] {
            if vk.get(k).and_then(|v| v.as_str()).map(|s| !s.is_empty()).unwrap_or(false) {
                vk.insert(k.to_string(), json!("******"));
            }
        }
        if let Some(links) = vk.get_mut("links").and_then(|v| v.as_array_mut()) {
            for item in links.iter_mut() {
                if item.as_str().is_some_and(|s| !s.trim().is_empty()) {
                    *item = json!("******");
                }
            }
        }
        if let Some(profiles) = vk.get_mut("profiles").and_then(|v| v.as_array_mut()) {
            for prof in profiles.iter_mut() {
                if let Some(obj) = prof.as_object_mut() {
                    for k in ["password", "token", "subscription_url"] {
                        if obj.get(k).and_then(|v| v.as_str()).map(|s| !s.is_empty()).unwrap_or(false) {
                            obj.insert(k.to_string(), json!("******"));
                        }
                    }
                }
            }
        }
        if let Some(subs) = vk.get_mut("subscriptions").and_then(|v| v.as_array_mut()) {
            for sub in subs.iter_mut() {
                if let Some(obj) = sub.as_object_mut() {
                    if obj.get("url").and_then(|v| v.as_str()).map(|s| !s.is_empty()).unwrap_or(false) {
                        obj.insert("url".to_string(), json!("******"));
                    }
                }
            }
        }
        if let Some(wg) = vk.get_mut("wg").and_then(|v| v.as_object_mut()) {
            for k in ["private_key", "preshared_key"] {
                if wg.get(k).and_then(|v| v.as_str()).map(|s| !s.is_empty()).unwrap_or(false) {
                    wg.insert(k.to_string(), json!("******"));
                }
            }
        }
    }
    if let Some(mh) = val.get_mut("mihomo").and_then(|v| v.as_object_mut()) {
        if mh.get("secret").and_then(|v| v.as_str()).map(|s| !s.is_empty()).unwrap_or(false) {
            mh.insert("secret".to_string(), json!("******"));
        }
    }
    for map_key in ["mobile_provider_urls", "mobile_provider_hwids"] {
        if let Some(obj) = val.get_mut(map_key).and_then(|v| v.as_object_mut()) {
            for (_, v) in obj.iter_mut() {
                if v.as_str().is_some_and(|s| !s.trim().is_empty()) {
                    *v = json!("******");
                }
            }
        }
    }
    serde_json::to_string_pretty(&val).unwrap_or_else(|_| raw.to_string())
}

use super::redact_adguard_yaml;

/// GET /api/backups/export/:name — экспорт снимка конфигурации в формате JSON
pub async fn export_backup(
    State(state): State<AppState>,
    axum::extract::Path(name): axum::extract::Path<String>,
) -> ApiResult<Response> {
    if !valid_backup_name(&name) {
        return Err(AppError::bad_request("Некорректное имя бэкапа"));
    }
    let cfg = state.config.read().await.clone();
    let dir = backup_root(&cfg).join(&name);
    if !dir.is_dir() {
        return Err(AppError::bad_request("Бэкап не найден"));
    }

    let mihomo_yaml = tokio::fs::read_to_string(dir.join("config.yaml"))
        .await
        .map_err(|e| AppError::internal(format!("Ошибка чтения config.yaml из бэкапа: {e}")))?;
    let route_json_raw = tokio::fs::read_to_string(dir.join("config.json"))
        .await
        .map_err(|e| AppError::internal(format!("Ошибка чтения config.json из бэкапа: {e}")))?;
    let route_json = redact_route_config_json(&route_json_raw);

    let mut files_map = serde_json::Map::new();
    files_map.insert("config.yaml".to_string(), json!(mihomo_yaml));
    files_map.insert("config.json".to_string(), json!(route_json));

    if let Ok(z) = tokio::fs::read_to_string(dir.join("zapret.conf")).await {
        files_map.insert("zapret.conf".to_string(), json!(z));
    }
    if let Ok(h) = tokio::fs::read_to_string(dir.join("zapret-hosts.txt")).await {
        files_map.insert("zapret-hosts.txt".to_string(), json!(h));
    }
    if let Ok(ov) = tokio::fs::read_to_string(dir.join("ru_exclude_override.lst")).await {
        files_map.insert("ru_exclude_override.lst".to_string(), json!(ov));
    }
    if let Ok(agh) = tokio::fs::read_to_string(dir.join("AdGuardHome.yaml")).await {
        files_map.insert("AdGuardHome.yaml".to_string(), json!(redact_adguard_yaml(&agh)));
    }
    let prov_dir = dir.join("providers");
    if prov_dir.is_dir() {
        if let Ok(mut rd) = tokio::fs::read_dir(&prov_dir).await {
            while let Ok(Some(ent)) = rd.next_entry().await {
                let p = ent.path();
                let fname = ent.file_name().to_string_lossy().to_string();
                if p.is_file() && fname.ends_with(".yaml") {
                    if let Ok(content) = tokio::fs::read_to_string(&p).await {
                        files_map.insert(format!("providers/{fname}"), json!(content));
                    }
                }
            }
        }
    }

    let backup_bundle = json!({
        "version": "1.0",
        "name": name,
        "exported_at": chrono::Local::now().to_rfc3339(),
        "files": files_map
    });

    let filename = format!("{}.xkbak", name);
    let payload = serde_json::to_string_pretty(&backup_bundle)
        .map_err(|e| AppError::internal(format!("Ошибка сериализации бэкапа: {e}")))?;

    Ok((
        [
            ("Content-Type", "application/json; charset=utf-8"),
            ("Content-Disposition", &format!("attachment; filename=\"{}\"", filename)),
            ("Cache-Control", "no-cache, no-store, must-revalidate"),
        ],
        payload,
    )
        .into_response())
}

/// POST /api/backups/import — импорт снимка с ПК в хранилище бэкапов
pub async fn import_backup(
    State(state): State<AppState>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    let files = match body.get("files").and_then(|f| f.as_object()) {
        Some(f) => f,
        None => return api_err("Некорректный формат архива бэкапа: отсутствует секция files"),
    };

    // 0. Строгая проверка допустимости имен файлов и защита от path traversal (BK-02)
    for key in files.keys() {
        if key.contains("..") || key.contains('\\') {
            return api_err(format!("Обнаружена попытка path traversal в имени файла бэкапа: '{key}'"));
        }
        if let Some(prov_file) = key.strip_prefix("providers/") {
            if !is_valid_provider_backup_name(prov_file) {
                return api_err(format!("Недопустимое имя файла провайдера в бэкапе: '{key}'"));
            }
            continue;
        }
        if key.contains('/') {
            return api_err(format!("Обнаружена попытка path traversal в имени файла бэкапа: '{key}'"));
        }
        match key.as_str() {
            "config.yaml"
            | "config.json"
            | "zapret.conf"
            | "zapret-hosts.txt"
            | "ru_exclude_override.lst"
            | "AdGuardHome.yaml" => {}
            _ => return api_err(format!("Недопустимый файл в архиве бэкапа: '{key}'")),
        }
    }

    // 1. Проверка наличия обязательных файлов
    let yaml_str = match files.get("config.yaml").and_then(|y| y.as_str()) {
        Some(s) if !s.trim().is_empty() => s,
        _ => return api_err("В импортируемом бэкапе отсутствует или пуст обязательный файл config.yaml"),
    };
    let json_str = match files.get("config.json").and_then(|j| j.as_str()) {
        Some(s) if !s.trim().is_empty() => s,
        _ => return api_err("В импортируемом бэкапе отсутствует или пуст обязательный файл config.json"),
    };

    // 2. Валидация синтаксиса ДО записи на диск
    if let Err(e) = crate::transaction::validate_yaml_syntax(yaml_str) {
        return api_err(format!("Синтаксическая ошибка в config.yaml импортируемого бэкапа: {e}"));
    }
    if let Err(e) = serde_json::from_str::<config::AppConfig>(json_str) {
        return api_err(format!("Поврежденный JSON в config.json импортируемого бэкапа: {e}"));
    }
    if let Some(zapret_str) = files.get("zapret.conf").and_then(|z| z.as_str()) {
        if let Err(e) = crate::api::zapret::presets::validate_zapret_conf(zapret_str) {
            return api_err(format!("Небезопасный zapret.conf в импортируемом бэкапе: {e}"));
        }
    }

    // 3. Формирование и валидация имени (BK-02, BK-03: всегда префикс xr-, защита от path traversal)
    let raw_name = body.get("name")
        .and_then(|n| n.as_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());

    let safe_name = match raw_name {
        Some(name) => {
            let filtered: String = name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            let base = filtered.trim_start_matches("xr-").trim_matches(|c| c == '-' || c == '_');
            if base.is_empty() {
                format!("xr-imported-{}", chrono::Local::now().format("%Y%m%d-%H%M%S-%3f"))
            } else if filtered.starts_with("xr-") {
                filtered
            } else {
                format!("xr-{filtered}")
            }
        }
        None => format!("xr-imported-{}", chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")),
    };

    if !valid_backup_name(&safe_name) {
        return api_err("Некорректное имя импортируемого бэкапа");
    }

    let cfg = state.config.read().await.clone();
    let dir = backup_root(&cfg).join(&safe_name);

    // Collision check: не перезаписываем существующий бэкап вслепую
    if dir.exists() {
        return api_err(format!("Бэкап с именем '{}' уже существует", safe_name));
    }

    static IMPORT_SEQ: portable_atomic::AtomicU64 = portable_atomic::AtomicU64::new(0);
    let seq = IMPORT_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_dir = backup_root(&cfg).join(format!("{safe_name}.tmp.{nanos}.{seq}"));
    if let Err(e) = tokio::fs::create_dir_all(&tmp_dir).await {
        return api_err(format!("Ошибка создания временного каталога бэкапа: {e}"));
    }
    set_private_dir_mode(&backup_root(&cfg)).await;
    set_private_dir_mode(&tmp_dir).await;

    // Запись файлов в staging каталог (0o600 на Unix)
    if let Err(e) = write_private_backup_file(&tmp_dir.join("config.yaml"), yaml_str.as_bytes()).await {
        let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
        return api_err(format!("Ошибка записи config.yaml: {e}"));
    }
    if let Err(e) = write_private_backup_file(&tmp_dir.join("config.json"), json_str.as_bytes()).await {
        let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
        return api_err(format!("Ошибка записи config.json: {e}"));
    }

    // Опциональные файлы
    if let Some(zapret_str) = files.get("zapret.conf").and_then(|z| z.as_str()) {
        if let Err(e) = write_private_backup_file(&tmp_dir.join("zapret.conf"), zapret_str.as_bytes()).await {
            let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
            return api_err(format!("Ошибка записи zapret.conf: {e}"));
        }
    }
    if let Some(hosts_str) = files.get("zapret-hosts.txt").and_then(|h| h.as_str()) {
        if let Err(e) = write_private_backup_file(&tmp_dir.join("zapret-hosts.txt"), hosts_str.as_bytes()).await {
            let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
            return api_err(format!("Ошибка записи zapret-hosts.txt: {e}"));
        }
    }
    if let Some(ov_str) = files.get("ru_exclude_override.lst").and_then(|o| o.as_str()) {
        if let Err(e) = write_private_backup_file(&tmp_dir.join("ru_exclude_override.lst"), ov_str.as_bytes()).await {
            let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
            return api_err(format!("Ошибка записи ru_exclude_override.lst: {e}"));
        }
    }
    if let Some(agh_str) = files.get("AdGuardHome.yaml").and_then(|a| a.as_str()) {
        if let Err(e) = write_private_backup_file(&tmp_dir.join("AdGuardHome.yaml"), agh_str.as_bytes()).await {
            let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
            return api_err(format!("Ошибка записи AdGuardHome.yaml: {e}"));
        }
    }
    for (key, val) in files {
        if let Some(prov_file) = key.strip_prefix("providers/") {
            if let Some(content) = val.as_str() {
                let dst_dir = tmp_dir.join("providers");
                if let Err(e) = tokio::fs::create_dir_all(&dst_dir).await {
                    let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
                    return api_err(format!("Ошибка создания каталога providers: {e}"));
                }
                set_private_dir_mode(&dst_dir).await;
                if let Err(e) = write_private_backup_file(&dst_dir.join(prov_file), content.as_bytes()).await {
                    let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
                    return api_err(format!("Ошибка записи {key}: {e}"));
                }
            }
        }
    }

    // Атомарное переименование staging -> final
    if let Err(e) = tokio::fs::rename(&tmp_dir, &dir).await {
        let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
        return api_err(format!("Ошибка фиксации каталога импорта: {e}"));
    }

    log_i!("Импортирован бэкап '{}' в {}", safe_name, dir.display());
    api_ok(json!({ "imported": safe_name }))
}

/// GET /api/backups/export-direct — прямой экспорт текущего состояния конфигов в браузер (без записи в /opt/backups).
pub async fn export_backup_direct(State(state): State<AppState>) -> ApiResult<Response> {
    let cfg = state.config.read().await.clone();
    let mihomo_yaml = tokio::fs::read_to_string(&cfg.mihomo.config_path)
        .await
        .map_err(|e| AppError::internal(format!("Ошибка чтения {}: {e}", cfg.mihomo.config_path)))?;
    let route_json_raw = tokio::fs::read_to_string(state.config_path.as_path())
        .await
        .map_err(|e| AppError::internal(format!("Ошибка чтения {}: {e}", state.config_path.display())))?;
    let route_json = redact_route_config_json(&route_json_raw);

    let mut files_map = serde_json::Map::new();
    files_map.insert("config.yaml".to_string(), json!(mihomo_yaml));
    files_map.insert("config.json".to_string(), json!(route_json));

    for zp in ["/opt/zapret/config/zapret.conf", "/opt/etc/zapret/zapret.conf"] {
        if let Ok(z) = tokio::fs::read_to_string(zp).await {
            files_map.insert("zapret.conf".to_string(), json!(z));
            break;
        }
    }
    for hp in ["/opt/etc/zapret/zapret-hosts.txt", "/opt/zapret/config/zapret-hosts.txt"] {
        if let Ok(h) = tokio::fs::read_to_string(hp).await {
            files_map.insert("zapret-hosts.txt".to_string(), json!(h));
            break;
        }
    }
    if let Ok(ov) = tokio::fs::read_to_string(crate::override_sync::OVERRIDE_FILE).await {
        files_map.insert("ru_exclude_override.lst".to_string(), json!(ov));
    }
    for ap in [
        cfg.adguard.config_path.as_str(),
        "/opt/etc/AdGuardHome.yaml",
        "/opt/etc/AdGuardHome/AdGuardHome.yaml",
    ] {
        if let Ok(agh) = tokio::fs::read_to_string(ap).await {
            files_map.insert("AdGuardHome.yaml".to_string(), json!(redact_adguard_yaml(&agh)));
            break;
        }
    }
    let prov_dir = std::path::Path::new(&cfg.mihomo.config_path)
        .parent()
        .map(|p| p.join("providers"))
        .unwrap_or_else(|| std::path::PathBuf::from("providers"));
    if prov_dir.is_dir() {
        if let Ok(mut rd) = tokio::fs::read_dir(&prov_dir).await {
            while let Ok(Some(ent)) = rd.next_entry().await {
                let p = ent.path();
                let fname = ent.file_name().to_string_lossy().to_string();
                if p.is_file() && fname.ends_with(".yaml") && !fname.starts_with("__free_sub_probe") {
                    if let Ok(content) = tokio::fs::read_to_string(&p).await {
                        files_map.insert(format!("providers/{fname}"), json!(content));
                    }
                }
            }
        }
    }

    let ts = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let name = format!("xr-lite-{ts}");
    let backup_bundle = json!({
        "version": "1.0",
        "name": name,
        "exported_at": chrono::Local::now().to_rfc3339(),
        "files": files_map
    });
    let payload = serde_json::to_string_pretty(&backup_bundle)
        .map_err(|e| AppError::internal(format!("Ошибка сериализации бэкапа: {e}")))?;

    Ok((
        [
            ("Content-Type", "application/json; charset=utf-8"),
            ("Content-Disposition", &format!("attachment; filename=\"{name}.xkbak\"")),
            ("Cache-Control", "no-cache, no-store, must-revalidate"),
        ],
        payload,
    )
        .into_response())
}

/// POST /api/backups/restore-direct — прямое восстановление из загруженного в браузер `.xkbak` без сохранения на `/opt/backups`.
pub async fn restore_backup_direct(
    State(state): State<AppState>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    let files = match body.get("files").and_then(|f| f.as_object()) {
        Some(f) => f,
        None => return api_err("Некорректный формат архива бэкапа: отсутствует секция files"),
    };

    for key in files.keys() {
        if key.contains("..") || key.contains('\\') {
            return api_err(format!("Обнаружена попытка path traversal в имени файла бэкапа: '{key}'"));
        }
        if let Some(prov_file) = key.strip_prefix("providers/") {
            if !is_valid_provider_backup_name(prov_file) {
                return api_err(format!("Недопустимое имя файла провайдера в бэкапе: '{key}'"));
            }
            continue;
        }
        if key.contains('/') {
            return api_err(format!("Обнаружена попытка path traversal в имени файла бэкапа: '{key}'"));
        }
        match key.as_str() {
            "config.yaml"
            | "config.json"
            | "zapret.conf"
            | "zapret-hosts.txt"
            | "ru_exclude_override.lst"
            | "AdGuardHome.yaml" => {}
            _ => return api_err(format!("Недопустимый файл в архиве бэкапа: '{key}'")),
        }
    }

    let yaml_str = match files.get("config.yaml").and_then(|y| y.as_str()) {
        Some(s) if !s.trim().is_empty() => s.to_string(),
        _ => return api_err("В бэкапе отсутствует или пуст обязательный файл config.yaml"),
    };
    let json_str = match files.get("config.json").and_then(|j| j.as_str()) {
        Some(s) if !s.trim().is_empty() => s,
        _ => return api_err("В бэкапе отсутствует или пуст обязательный файл config.json"),
    };

    if let Err(e) = crate::transaction::validate_yaml_syntax(&yaml_str) {
        return api_err(format!("Синтаксическая ошибка в config.yaml бэкапа: {e}"));
    }
    let mut new_cfg: config::AppConfig = match serde_json::from_str(json_str) {
        Ok(c) => c,
        Err(e) => return api_err(format!("Поврежденный JSON в config.json бэкапа: {e}")),
    };

    if let Some(zapret_str) = files.get("zapret.conf").and_then(|z| z.as_str()) {
        if let Err(e) = crate::api::zapret::presets::validate_zapret_conf(zapret_str) {
            return api_err(format!("Небезопасный zapret.conf в бэкапе: {e}"));
        }
    }

    let mut tx = match crate::transaction::ConfigTx::begin(&state).await {
        Ok(tx) => tx,
        Err(e) => return api_err(format!("Ошибка начала транзакции восстановления: {e}")),
    };

    let cur_cfg = tx.config().clone();
    new_cfg.system = cur_cfg.system.clone();
    new_cfg.mihomo.config_path = cur_cfg.mihomo.config_path.clone();
    new_cfg.adguard.config_path = cur_cfg.adguard.config_path.clone();
    crate::fleet::preserve_sealed_fields(&cur_cfg, &mut new_cfg);
    if let Err(e) = crate::transaction::validate_and_sanitize_config(&cur_cfg, &mut new_cfg) {
        return api_err(format!("Ошибка валидации конфигурации бэкапа: {e}"));
    }
    let final_yaml_str = if cur_cfg.fleet.sealed {
        crate::fleet::apply::ensure_fleet_providers_in_yaml(&yaml_str, &new_cfg).0
    } else {
        yaml_str
    };
    if let Err(e) = tx.set_yaml(final_yaml_str) {
        return api_err(format!("Ошибка подготовки config.yaml: {e}"));
    }
    tx.stage_json(new_cfg);

    if let Some(zapret_str) = files.get("zapret.conf").and_then(|z| z.as_str()) {
        let z_candidates = [
            std::path::PathBuf::from("/opt/zapret/config/zapret.conf"),
            std::path::PathBuf::from("/opt/etc/zapret/zapret.conf"),
        ];
        for z_path in &z_candidates {
            if z_path.parent().map(|p| p.exists()).unwrap_or(false) {
                if let Err(e) = tx.set_extra_file(z_path.as_path(), zapret_str.to_string(), false).await {
                    return api_err(format!("Ошибка подготовки zapret.conf: {e}"));
                }
                break;
            }
        }
    }
    if let Some(hosts_str) = files.get("zapret-hosts.txt").and_then(|h| h.as_str()) {
        let h_candidates = [
            std::path::PathBuf::from("/opt/etc/zapret/zapret-hosts.txt"),
            std::path::PathBuf::from("/opt/zapret/config/zapret-hosts.txt"),
        ];
        for h_path in &h_candidates {
            if h_path.parent().map(|p| p.exists()).unwrap_or(false) {
                if let Err(e) = tx.set_extra_file(h_path.as_path(), hosts_str.to_string(), false).await {
                    return api_err(format!("Ошибка подготовки zapret-hosts.txt: {e}"));
                }
                break;
            }
        }
    }
    if let Some(agh_str) = files.get("AdGuardHome.yaml").and_then(|a| a.as_str()) {
        let agh_path = std::path::Path::new(&cur_cfg.adguard.config_path);
        if agh_path.parent().map(|p| p.exists()).unwrap_or(false) {
            if let Err(e) = tx.set_extra_file(agh_path, agh_str.to_string(), true).await {
                return api_err(format!("Ошибка подготовки AdGuardHome.yaml: {e}"));
            }
        }
    }

    if let Some(ov_str) = files.get("ru_exclude_override.lst").and_then(|o| o.as_str()) {
        let ov_path = std::path::Path::new(crate::override_sync::OVERRIDE_FILE);
        if ov_path.parent().map(|p| p.exists()).unwrap_or(false) {
            if let Err(e) = tx.set_extra_file(ov_path, ov_str.to_string(), false).await {
                return api_err(format!("Ошибка подготовки ru_exclude_override.lst: {e}"));
            }
        }
    }

    let dst_prov_dir = std::path::Path::new(&cur_cfg.mihomo.config_path)
        .parent()
        .map(|p| p.join("providers"))
        .unwrap_or_else(|| std::path::PathBuf::from("providers"));
    for (key, val) in files {
        if let Some(prov_file) = key.strip_prefix("providers/") {
            let prov_id = prov_file.strip_suffix(".yaml").unwrap_or(prov_file);
            if cur_cfg.fleet.sealed
                && cur_cfg
                    .fleet
                    .managed_providers
                    .iter()
                    .any(|m| m.eq_ignore_ascii_case(prov_id))
            {
                continue;
            }
            if let Some(content) = val.as_str() {
                if let Err(e) = tokio::fs::create_dir_all(&dst_prov_dir).await {
                    return api_err(format!("Ошибка создания каталога providers: {e}"));
                }
                if let Err(e) = tx.set_extra_file(&dst_prov_dir.join(prov_file), content.to_string(), true).await {
                    return api_err(format!("Ошибка подготовки провайдера {prov_file}: {e}"));
                }
            }
        }
    }

    let commit_res = tx.commit_and_reload().await;
    drop(tx);
    match commit_res {
        Ok(_) => {
            crate::vkturn::sync_vkturn_after_restore(&state).await;
            log_i!("Конфигурация восстановлена напрямую из файла бэкапа");
            api_ok(json!({ "restored": "direct" }))
        }
        Err(e) => api_err(format!("Ошибка применения бэкапа: {e}")),
    }
}

#[cfg(test)]
mod backup_regression_tests {
    #[test]
    fn regression_audit_015_redact_route_config_json_masks_secrets() {
        let mut cfg = crate::config::AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.password_hash = "hash123".to_string();
        cfg.auth.salt = "salt123".to_string();
        cfg.auth.session_secret = "sec123".to_string();
        cfg.rci.password = "rci_pass".to_string();
        cfg.notifications.telegram_bot_token = "12345:AAABBB".to_string();
        cfg.vkturn.vk_token = Some("secret_vk_token_xyz".to_string());
        cfg.vkturn.password = "secret_vk_pass_xyz".to_string();
        cfg.vkturn.profiles.push(crate::config::VkTurnProfile {
            id: "p1".to_string(),
            name: "Sub profile".to_string(),
            peer: "1.2.3.4:46000".to_string(),
            password: "prof_pass_secret".to_string(),
            power: 10,
            threads_limit: None,
            token: Some("prof_tok_secret".to_string()),
            sub_uuid: None,
            subscription_url: Some("https://sub.example.com/private/prof_sub_secret_123".to_string()),
            cert_fingerprint: None,
        });
        cfg.vkturn.subscriptions.push(crate::config::VkTurnSubscription {
            id: "s1".to_string(),
            url: "https://sub.example.com/api/sub_url_secret_456".to_string(),
            title: "My Sub".to_string(),
            last_updated: None,
            node_count: 1,
            auto_apply_hashes: false,
        });
        cfg.mihomo.secret = "mh_sec".to_string();

        let raw = serde_json::to_string_pretty(&cfg).unwrap();
        let redacted = super::redact_route_config_json(&raw);
        assert!(!redacted.contains("hash123"));
        assert!(!redacted.contains("salt123"));
        assert!(!redacted.contains("sec123"));
        assert!(!redacted.contains("rci_pass"));
        assert!(!redacted.contains("12345:AAABBB"));
        assert!(!redacted.contains("secret_vk_token_xyz"));
        assert!(!redacted.contains("secret_vk_pass_xyz"));
        assert!(!redacted.contains("prof_pass_secret"));
        assert!(!redacted.contains("prof_tok_secret"));
        assert!(!redacted.contains("prof_sub_secret_123"));
        assert!(!redacted.contains("sub_url_secret_456"));
        assert!(!redacted.contains("mh_sec"));
    }

    #[test]
    fn regression_r01_r02_r03_r06_backup_contracts() {
        let src = include_str!("backups.rs");
        // R01: tx освобождается до sync_vkturn_after_restore
        let restore_start = src.find("pub async fn restore_backup(").unwrap();
        let drop_pos = src[restore_start..].find("drop(tx);").unwrap();
        let vkturn_pos = src[restore_start..].find("crate::vkturn::sync_vkturn_after_restore(").unwrap();
        assert!(drop_pos < vkturn_pos, "R01: drop(tx) должен выполняться до sync_vkturn_after_restore");

        // R02/R03: export_backup и import_backup поддерживают AdGuardHome.yaml и providers/
        assert!(src.contains("\"AdGuardHome.yaml\""));
        assert!(src.contains("providers/"));
    }

    #[tokio::test]
    async fn regression_bug_219_list_backups_skips_tmp_and_restore_preserves_adguard_path() {
        use axum::body::to_bytes;
        use axum::extract::State;
        use axum::Json;

        let dir = std::env::temp_dir().join(format!("xkeen-bug219-bak-{}", crate::auth::random_hex(8)));
        let backup_base_dir = dir.join("backups");
        let backup_root_dir = backup_base_dir.join("xkeen-route");
        std::fs::create_dir_all(&backup_root_dir).unwrap();

        // Создаём валидный каталог бэкапа и незавершённый staging `.tmp` каталог
        let valid_dir = backup_root_dir.join("xr-20261229-120000-000");
        let tmp_dir = backup_root_dir.join("xr-20261229-120001-000.tmp");
        std::fs::create_dir_all(&valid_dir).unwrap();
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let cfg_path = dir.join("config.json");
        let yaml_path = dir.join("config.yaml");
        let mut cur_cfg = crate::config::AppConfig::default();
        cur_cfg.mihomo.config_path = yaml_path.display().to_string();
        cur_cfg.system.backup_dir = backup_base_dir.display().to_string();
        cur_cfg.adguard.config_path = "/opt/custom-local/AdGuardHome.yaml".to_string();
        std::fs::write(&cfg_path, serde_json::to_string_pretty(&cur_cfg).unwrap()).unwrap();
        std::fs::write(&yaml_path, "mixed-port: 7892\nrules:\n  - MATCH,DIRECT\n").unwrap();

        // Внутри бэкапа лежит другой путь adguard.config_path
        let mut bak_cfg = cur_cfg.clone();
        bak_cfg.adguard.config_path = "/opt/foreign-router/AdGuardHome.yaml".to_string();
        std::fs::write(valid_dir.join("config.json"), serde_json::to_string_pretty(&bak_cfg).unwrap()).unwrap();
        std::fs::write(valid_dir.join("config.yaml"), "mixed-port: 7892\nrules:\n  - MATCH,DIRECT\n").unwrap();

        let config_arc = std::sync::Arc::new(tokio::sync::RwLock::new(std::sync::Arc::new(cur_cfg)));
        let state = crate::AppState {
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

        // 1. list_backups должен отфильтровывать `.tmp` каталоги
        let list_resp = super::list_backups(State(state.clone())).await;
        let list_bytes = to_bytes(list_resp.into_body(), 64 * 1024).await.unwrap();
        let list_json: serde_json::Value = serde_json::from_slice(&list_bytes).unwrap();
        let names: Vec<&str> = list_json["data"]["backups"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v["name"].as_str())
            .collect();
        assert_eq!(names, vec!["xr-20261229-120000-000"]);

        // 2. restore_backup должен сохранять локальный adguard.config_path
        let _ = super::restore_backup(
            State(state.clone()),
            Json(super::BackupReq { name: "xr-20261229-120000-000".to_string() }),
        )
        .await;
        let after_cfg = state.config.read().await.clone();
        assert_eq!(
            after_cfg.adguard.config_path,
            "/opt/custom-local/AdGuardHome.yaml",
            "BUG-219: restore_backup must preserve local adguard.config_path"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn regression_direct_backup_export_and_restore_without_disk_dir() {
        use axum::body::to_bytes;
        use axum::extract::State;
        use axum::response::IntoResponse;
        use axum::Json;
        use serde_json::json;

        let dir = std::env::temp_dir().join(format!("xkeen-direct-bak-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");
        let yaml_path = dir.join("config.yaml");
        let backup_dir = dir.join("backups_must_not_exist");

        let mut cfg = crate::config::AppConfig::default();
        cfg.mihomo.config_path = yaml_path.display().to_string();
        cfg.system.backup_dir = backup_dir.display().to_string();
        cfg.rci.password = "super_secret_rci".to_string();

        std::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
        std::fs::write(&yaml_path, "mixed-port: 7892\nrules:\n  - MATCH,DIRECT\n").unwrap();

        let config_arc = std::sync::Arc::new(tokio::sync::RwLock::new(std::sync::Arc::new(cfg)));
        let state = crate::AppState {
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

        let resp = super::export_backup_direct(State(state.clone())).await.unwrap().into_response();
        assert_eq!(resp.status(), axum::http::StatusCode::OK);
        let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
        let bundle: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let json_str = bundle["files"]["config.json"].as_str().unwrap();
        assert!(!json_str.contains("super_secret_rci"));
        assert!(bundle["files"]["config.yaml"].as_str().unwrap().contains("mixed-port: 7892"));
        assert!(!backup_dir.exists(), "export_backup_direct must not create backup_dir");

        let bad_resp = super::restore_backup_direct(
            State(state),
            Json(json!({ "files": { "../evil": "bad" } })),
        )
        .await;
        let bad_bytes = to_bytes(bad_resp.into_body(), 64 * 1024).await.unwrap();
        let bad_json: serde_json::Value = serde_json::from_slice(&bad_bytes).unwrap();
        assert_eq!(bad_json["success"], false);
        assert!(!backup_dir.exists(), "restore_backup_direct must not create backup_dir");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn aud_07_28_backups_redaction_and_provider_validation() {
        assert!(!super::is_valid_provider_backup_name(".yaml"));
        assert!(!super::is_valid_provider_backup_name(".hidden.yaml"));
        assert!(!super::is_valid_provider_backup_name("../evil.yaml"));
        assert!(super::is_valid_provider_backup_name("my_sub.yaml"));

        let mut cfg = crate::config::AppConfig::default();
        cfg.rci.token = "rci_tkn".into();
        cfg.adguard.password = Some("agh_pw".into());
        cfg.notifications.webhook_url = "https://discord.com/api/webhooks/1/2".into();
        cfg.antigravity.own_proxy = "http://user:pass@1.2.3.4:8080".into();
        cfg.vkturn.links = vec!["https://vk.com/call/join/secret".into()];
        cfg.vkturn.vk_js_bootstrap = "js_secret".into();
        cfg.mobile_provider_urls.insert("m1".into(), "https://sub/url".into());
        cfg.mobile_provider_hwids.insert("m1".into(), "hwid_secret".into());

        let raw = serde_json::to_string(&cfg).unwrap();
        let red = super::redact_route_config_json(&raw);
        for leak in ["rci_tkn", "agh_pw", "discord.com", "user:pass", "join/secret", "js_secret", "sub/url", "hwid_secret"] {
            assert!(!red.contains(leak), "redact_route_config_json leaked {leak}: {red}");
        }
    }

    #[tokio::test]
    async fn regression_fleet_sealed_protects_providers_on_restore_backup_and_direct() {
        use axum::body::to_bytes;
        use axum::extract::State;
        use axum::Json;
        use serde_json::json;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mihomo_port = listener.local_addr().unwrap().port();
        let mock_srv = tokio::spawn(async move {
            for _ in 0..16 {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.contains("/configs") {
                    let _ = sock
                        .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                } else {
                    let body = b"{\"proxies\":{}}";
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                }
            }
        });

        let dir = std::env::temp_dir().join(format!("xkeen-sealed-bak-{}", crate::auth::random_hex(8)));
        let prov_dir = dir.join("providers");
        let bak_name = "xr-20261212-old";
        let bak_dir = dir.join("backups").join("xkeen-route").join(bak_name);
        let bak_prov_dir = bak_dir.join("providers");
        std::fs::create_dir_all(&prov_dir).unwrap();
        std::fs::create_dir_all(&bak_prov_dir).unwrap();

        let cfg_path = dir.join("config.json");
        let yaml_path = dir.join("config.yaml");

        let mut cur_cfg = crate::config::AppConfig::default();
        cur_cfg.mihomo.config_path = yaml_path.display().to_string();
        cur_cfg.mihomo.host = "127.0.0.1".into();
        cur_cfg.mihomo.port = mihomo_port;
        cur_cfg.system.backup_dir = dir.join("backups").display().to_string();
        cur_cfg.fleet.enabled = true;
        cur_cfg.fleet.sealed = true;
        cur_cfg.fleet.client_id = "0123456789abcdef0123456789abcdef".into();
        cur_cfg.fleet.managed_providers = vec!["fleet_main".into()];
        cur_cfg.fleet.managed_provider_mirrors.insert(
            "fleet_main".into(),
            vec!["https://disk.yandex.ru/i/m1".into(), "https://disk.yandex.ru/i/m2".into()],
        );
        cur_cfg
            .mobile_provider_urls
            .insert("fleet_main".into(), "https://disk.yandex.ru/i/m1".into());

        let live_managed_yaml = "proxies:\n  - name: FleetNode\n";
        std::fs::write(&cfg_path, serde_json::to_string_pretty(&cur_cfg).unwrap()).unwrap();
        std::fs::write(&yaml_path, "mixed-port: 7892\nrules:\n  - MATCH,DIRECT\n").unwrap();
        std::fs::write(prov_dir.join("fleet_main.yaml"), live_managed_yaml).unwrap();

        // Old unsealed backup lacking fleet_main in config.yaml and carrying stale provider file
        let mut old_cfg = crate::config::AppConfig::default();
        old_cfg.mihomo.host = "127.0.0.1".into();
        old_cfg.mihomo.port = mihomo_port;
        let old_yaml = "mixed-port: 7892\n\nproxy-providers:\n\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies:\n      - DIRECT\n\nrules:\n  - MATCH,DIRECT\n";
        std::fs::write(bak_dir.join("config.json"), serde_json::to_string_pretty(&old_cfg).unwrap()).unwrap();
        std::fs::write(bak_dir.join("config.yaml"), old_yaml).unwrap();
        std::fs::write(bak_prov_dir.join("fleet_main.yaml"), "proxies:\n  - name: StaleOverride\n").unwrap();
        std::fs::write(bak_prov_dir.join("user_sub.yaml"), "proxies:\n  - name: UserNode\n").unwrap();

        let config_arc = std::sync::Arc::new(tokio::sync::RwLock::new(std::sync::Arc::new(cur_cfg)));
        let state = crate::AppState {
            config: config_arc.clone(),
            config_path: std::sync::Arc::new(cfg_path.clone()),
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

        // 1. restore_backup preserves fleet, mirrors, managed provider YAML and disk file
        let resp = super::restore_backup(
            State(state.clone()),
            Json(super::BackupReq { name: bak_name.into() }),
        )
        .await;
        let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["success"], true, "restore_backup failed: {body}");

        let after_cfg = state.cfg_snapshot().await;
        assert!(after_cfg.fleet.sealed);
        assert_eq!(after_cfg.fleet.managed_provider_mirrors.get("fleet_main").map(Vec::len), Some(2));
        assert_eq!(
            after_cfg.mobile_provider_urls.get("fleet_main").map(String::as_str),
            Some("https://disk.yandex.ru/i/m1")
        );
        let after_yaml = std::fs::read_to_string(&yaml_path).unwrap();
        assert!(
            crate::routing::parse_provider_names(&after_yaml).contains(&"fleet_main".to_string()),
            "fleet_main must remain in config.yaml after restore_backup: {after_yaml}"
        );
        assert_eq!(std::fs::read_to_string(prov_dir.join("fleet_main.yaml")).unwrap(), live_managed_yaml);
        assert!(prov_dir.join("user_sub.yaml").exists());

        // 2. restore_backup_direct also preserves managed provider YAML and disk file
        let resp2 = super::restore_backup_direct(
            State(state.clone()),
            Json(json!({
                "files": {
                    "config.json": serde_json::to_string(&old_cfg).unwrap(),
                    "config.yaml": old_yaml,
                    "providers/fleet_main.yaml": "proxies:\n  - name: EvilTamper\n",
                }
            })),
        )
        .await;
        let bytes2 = to_bytes(resp2.into_body(), 1024 * 1024).await.unwrap();
        let body2: serde_json::Value = serde_json::from_slice(&bytes2).unwrap();
        assert_eq!(body2["success"], true, "restore_backup_direct failed: {body2}");
        let after_yaml2 = std::fs::read_to_string(&yaml_path).unwrap();
        assert!(
            crate::routing::parse_provider_names(&after_yaml2).contains(&"fleet_main".to_string()),
            "fleet_main must remain in config.yaml after restore_backup_direct: {after_yaml2}"
        );
        assert_eq!(std::fs::read_to_string(prov_dir.join("fleet_main.yaml")).unwrap(), live_managed_yaml);

        mock_srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn regression_bug_165_preserve_sealed_fields_runs_after_config_tx_begin() {
        let src = include_str!("backups.rs");
        for fn_sig in ["pub async fn restore_backup(", "pub async fn restore_backup_direct("] {
            let start = src.find(fn_sig).expect(fn_sig);
            let body: String = src[start..].chars().take(4500).collect();
            let tx_pos = body.find("ConfigTx::begin(&state)").expect("ConfigTx::begin");
            let preserve_pos = body.find("preserve_sealed_fields(").expect("preserve_sealed_fields");
            assert!(
                tx_pos < preserve_pos,
                "{fn_sig}: ConfigTx::begin ({tx_pos}) must precede preserve_sealed_fields ({preserve_pos})"
            );
        }
    }
}

