//! Атомарное применение подписанного манифеста Fleet через `ConfigTx::begin_fleet` (INV-3).
//!
//! - При совпадении желаемого и текущего состояния возвращает `noop = true` без перезапусков.
//! - Перезапускает Mihomo/vkturn только при реальном изменении их параметров.
//! - При потере рабочего канала через 3 минуты после применения выполняет откат на снимок и пишет версию в `bad_versions`.

use serde::Serialize;
use std::time::Duration;

use crate::config::{AppConfig, VkTurnSubscription};
use crate::fleet::manifest::{EffectiveClientProfile, VerifiedManifest};
use crate::fleet::{current_unix_secs, load_state, save_state_if_changed, FleetState};
use crate::transaction::ConfigTx;
use crate::AppState;

/// Отчёт о применении манифеста.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ApplyReport {
    pub manifest_version: u64,
    pub changed_sections: Vec<String>,
    pub restarted_services: Vec<String>,
    pub noop: bool,
}

/// Чистое вычисление изменений `AppConfig` по эффективному профилю клиента (для юнит-тестов и `apply_manifest`).
pub fn apply_profile_to_config(
    cfg: &mut AppConfig,
    manifest: &crate::fleet::manifest::FleetManifest,
    effective: &EffectiveClientProfile,
) -> (Vec<String>, bool, bool) {
    let mut changed = Vec::new();
    let mut routing_changed = false;
    let mut vkturn_runtime_changed = false;

    // 1. Ротация доверенных ключей (если заданы и валидны в подписанном манифесте)
    if let Some(ref new_keys) = manifest.trusted_keys {
        if crate::fleet::manifest::validate_trusted_keys_map(new_keys).is_ok()
            && cfg.fleet.trusted_keys != *new_keys
        {
            cfg.fleet.trusted_keys = new_keys.clone();
            changed.push("fleet.trusted_keys".into());
        }
    }

    // 2. Подписки Mihomo (мобильные/RU-облачные провайдеры)
    if !effective.profile.mihomo_subscriptions.is_empty() || !cfg.fleet.managed_providers.is_empty() {
        let mut sub_changed = false;
        let old_managed = cfg.fleet.managed_providers.clone();
        let mut managed_ids = Vec::new();
        for sub in &effective.profile.mihomo_subscriptions {
            let pid = sub.id.trim();
            if pid.is_empty() || !crate::config::is_valid_provider_id(pid) {
                continue;
            }
            managed_ids.push(pid.to_string());
            let mut clean_urls: Vec<String> = Vec::new();
            for raw in &sub.urls {
                let u = raw.trim();
                if !u.is_empty() && !clean_urls.iter().any(|x| x == u) {
                    clean_urls.push(u.to_string());
                    if clean_urls.len() >= 4 {
                        break;
                    }
                }
            }
            if !clean_urls.is_empty() {
                if cfg.fleet.managed_provider_mirrors.get(pid) != Some(&clean_urls) {
                    cfg.fleet
                        .managed_provider_mirrors
                        .insert(pid.to_string(), clean_urls.clone());
                    sub_changed = true;
                }
                let primary_url = &clean_urls[0];
                if cfg.mobile_provider_urls.get(pid).map(String::as_str) != Some(primary_url.as_str()) {
                    cfg.mobile_provider_urls
                        .insert(pid.to_string(), primary_url.clone());
                    sub_changed = true;
                }
            }
            if sub.send_hwid {
                if !cfg.mobile_provider_hwids.contains_key(pid) && !cfg.fleet.client_id.is_empty() {
                    cfg.mobile_provider_hwids
                        .insert(pid.to_string(), cfg.fleet.client_id.clone());
                    sub_changed = true;
                }
            } else if cfg.mobile_provider_hwids.remove(pid).is_some() {
                sub_changed = true;
            }
        }
        managed_ids.sort();
        managed_ids.dedup();
        // Удаляем снятые с управления Fleet-провайдеры из mobile_provider_urls/hwids/mirrors
        for old_pid in &old_managed {
            if !managed_ids.iter().any(|m| m == old_pid) {
                if cfg.mobile_provider_urls.remove(old_pid).is_some() {
                    sub_changed = true;
                }
                if cfg.mobile_provider_hwids.remove(old_pid).is_some() {
                    sub_changed = true;
                }
                if cfg.fleet.managed_provider_mirrors.remove(old_pid).is_some() {
                    sub_changed = true;
                }
            }
        }
        let before_mirrors_len = cfg.fleet.managed_provider_mirrors.len();
        cfg.fleet
            .managed_provider_mirrors
            .retain(|k, _| managed_ids.iter().any(|m| m == k));
        if cfg.fleet.managed_provider_mirrors.len() != before_mirrors_len {
            sub_changed = true;
        }
        if cfg.fleet.managed_providers != managed_ids {
            cfg.fleet.managed_providers = managed_ids;
            sub_changed = true;
        }
        if sub_changed {
            changed.push("mihomo_subscriptions".into());
        }
    }

    // 3. VK-туннель: подписки и параметры профиля
    if let Some(ref vk) = effective.profile.vkturn {
        let mut vk_sub_changed = false;
        let old_managed_vk = cfg.fleet.managed_vkturn_subscriptions.clone();
        let mut managed_urls = Vec::new();
        for raw_url in &vk.subscriptions {
            let url = raw_url.trim();
            if url.is_empty() {
                continue;
            }
            managed_urls.push(url.to_string());
            if !cfg.vkturn.subscriptions.iter().any(|s| s.url.trim() == url) {
                cfg.vkturn.subscriptions.push(VkTurnSubscription {
                    id: crate::config::generate_uuid_v4(),
                    url: url.to_string(),
                    title: "Fleet VK".into(),
                    last_updated: None,
                    node_count: 0,
                    auto_apply_hashes: true,
                });
                vk_sub_changed = true;
            }
        }
        managed_urls.sort();
        managed_urls.dedup();
        // Удаляем снятые с управления Fleet VK-подписки из cfg.vkturn.subscriptions
        for old_url in &old_managed_vk {
            if !managed_urls.iter().any(|u| u == old_url) {
                let before = cfg.vkturn.subscriptions.len();
                cfg.vkturn
                    .subscriptions
                    .retain(|s| s.url.trim() != old_url.trim());
                if cfg.vkturn.subscriptions.len() != before {
                    vk_sub_changed = true;
                }
            }
        }
        if cfg.fleet.managed_vkturn_subscriptions != managed_urls {
            cfg.fleet.managed_vkturn_subscriptions = managed_urls;
            vk_sub_changed = true;
        }
        if vk_sub_changed {
            changed.push("vkturn.subscriptions".into());
        }

        if let Some(ref p) = vk.profile {
            if let Some(en) = p.enabled {
                if cfg.vkturn.enabled != en {
                    cfg.vkturn.enabled = en;
                    vkturn_runtime_changed = true;
                }
            }
            if let Some(ref links) = p.links {
                if cfg.vkturn.links != *links {
                    cfg.vkturn.links = links.clone();
                    vkturn_runtime_changed = true;
                }
            }
            if let Some(streams) = p.streams {
                if cfg.vkturn.streams != streams {
                    cfg.vkturn.streams = streams;
                    vkturn_runtime_changed = true;
                }
            }
            if let Some(ref tr) = p.turn_transport {
                if cfg.vkturn.turn_transport != *tr {
                    cfg.vkturn.turn_transport = tr.clone();
                    vkturn_runtime_changed = true;
                }
            }
            if vkturn_runtime_changed {
                changed.push("vkturn.profile".into());
            }
        }
    }

    // 4. Failover (разрешённые поля)
    if let Some(ref fo) = effective.profile.failover {
        let mut fo_changed = false;
        if let Some(en) = fo.enabled {
            if cfg.failover.enabled != en {
                cfg.failover.enabled = en;
                fo_changed = true;
            }
        }
        if let Some(iv) = fo.check_interval_sec {
            let clamped = iv.clamp(10, 3600) as u32;
            if cfg.failover.interval_secs != clamped {
                cfg.failover.interval_secs = clamped;
                fo_changed = true;
            }
        }
        if let Some(wl_fb) = fo.whitelist_fallback {
            if cfg.whitelist.auto_by_failover != wl_fb {
                cfg.whitelist.auto_by_failover = wl_fb;
                fo_changed = true;
            }
        }
        if let Some(ref pref) = fo.preferred_servers {
            if cfg.failover.priority_chain != *pref {
                cfg.failover.priority_chain = pref.clone();
                fo_changed = true;
            }
        }
        if fo_changed {
            changed.push("failover".into());
        }
    }

    // 5. Маршрутизация (домены БС и пресет)
    if let Some(ref rt) = effective.profile.routing {
        for raw_d in &rt.whitelist_domains_add {
            let d = crate::config::normalize_domain(raw_d);
            if crate::config::is_valid_domain(&d)
                && !cfg
                    .whitelist
                    .custom_domains
                    .iter()
                    .any(|x| x.eq_ignore_ascii_case(&d))
            {
                cfg.whitelist.custom_domains.push(d);
                routing_changed = true;
            }
        }
        for raw_d in &rt.whitelist_domains_remove {
            let d = crate::config::normalize_domain(raw_d);
            let before = cfg.whitelist.custom_domains.len();
            cfg.whitelist
                .custom_domains
                .retain(|x| !x.eq_ignore_ascii_case(&d));
            if cfg.whitelist.custom_domains.len() != before {
                routing_changed = true;
            }
        }
        if let Some(ref preset) = rt.preset {
            let p = preset.trim();
            if matches!(p, "blocked_only" | "all_except_ru")
                && cfg.routing_presets.proxy_mode != p
            {
                cfg.routing_presets.proxy_mode = p.to_string();
                routing_changed = true;
            }
        }
        if routing_changed {
            changed.push("routing".into());
        }
    }

    (changed, routing_changed, vkturn_runtime_changed)
}

/// Гарантирует присутствие каждого управляемого Fleet-провайдера из `cfg.fleet.managed_providers`
/// в `proxy-providers:` (`type: file`, `./providers/{pid}.yaml`) и в `proxy-groups:` YAML-конфига Mihomo.
/// Функция идемпотентна: при повторном вызове возвращает `(yaml, false)`.
pub fn ensure_fleet_providers_in_yaml(yaml: &str, cfg: &AppConfig) -> (String, bool) {
    let mut current = yaml.to_string();
    let mut changed = false;

    for raw_pid in &cfg.fleet.managed_providers {
        let pid = raw_pid.trim();
        if pid.is_empty() || !crate::config::is_valid_provider_id(pid) {
            continue;
        }
        let existing = crate::routing::parse_provider_names(&current);
        if !existing.iter().any(|p| p.eq_ignore_ascii_case(pid)) {
            let file_path = format!("./providers/{pid}.yaml");
            if let Ok(updated) = crate::routing::add_file_provider_to_yaml(
                &current,
                pid,
                &file_path,
                Some(cfg.health_check_url()),
                Some(cfg.mihomo.health_check_interval),
            ) {
                if updated != current {
                    current = updated;
                    changed = true;
                }
            }
        }
        let with_groups = crate::routing::add_provider_to_proxy_groups(&current, pid);
        if with_groups != current {
            current = with_groups;
            changed = true;
        }
    }

    if !cfg.fleet.managed_providers.is_empty() {
        let with_rules = crate::routing::ensure_default_routing_rules(&current, cfg);
        if with_rules != current {
            current = with_rules;
            changed = true;
        }
    }

    (current, changed)
}

/// Проверяет реальную работоспособность канала:
/// 1. Mihomo API отвечает (`get_version`).
/// 2. Если активен не-DIRECT узел — L7-пинг (`ping_server_url(..., 5000, None)`) > 0.
/// 3. Если `check_vkturn && cfg.vkturn.enabled` — `tunnel_ready()` в `vkturn`.
pub async fn check_channel_health(
    state: &AppState,
    cfg: &AppConfig,
    check_vkturn: bool,
) -> bool {
    if crate::mihomo::get_version(&state.http, cfg).await.is_none() {
        return false;
    }
    if let Ok(Some(active)) = crate::mihomo::get_active_server(&state.http, cfg).await {
        let is_direct = crate::mihomo::is_placeholder_proxy_target(&active.id)
            || active.protocol.eq_ignore_ascii_case("direct");
        if !is_direct {
            let delay = crate::mihomo::ping_server_url(
                &state.http,
                cfg,
                &active.id,
                5000,
                None,
            )
            .await;
            if delay <= 0 {
                return false;
            }
        }
    }
    if check_vkturn && cfg.vkturn.enabled && !state.vkturn.rt.read().await.tunnel_ready() {
        return false;
    }
    true
}

/// Выполняет полноценный откат после провала 3-минутной проверки здоровья:
/// - Восстанавливает `config.json` (`snapshot_before`) и `config.yaml` (`yaml_before`) через `commit_and_reload`.
/// - Возвращает `vkturn` в исходное состояние (`restart`/`stop`) при `vkturn_runtime_changed`.
/// - Обновляет мобильные подписки для возврата прежних URL.
/// - Фиксирует `bad_ver` в `fleet_state.bad_versions`.
pub(crate) async fn rollback_manifest_changes(
    state: &AppState,
    bad_ver: u64,
    snapshot_before: AppConfig,
    yaml_before: Option<String>,
    vkturn_runtime_changed: bool,
) {
    let prev_vk_cfg = snapshot_before.vkturn.clone();
    let reload_ok = if let Ok(mut rb_tx) = ConfigTx::begin_fleet(state).await {
        rb_tx.stage_json(snapshot_before.clone());
        if let Some(ref yb) = yaml_before {
            let _ = rb_tx.set_yaml(yb.clone());
        }
        rb_tx.commit_and_reload().await.is_ok()
    } else {
        false
    };
    if !reload_ok {
        if let Ok(mut rb_tx) = ConfigTx::begin_fleet(state).await {
            rb_tx.stage_json(snapshot_before);
            if let Some(yb) = yaml_before {
                let _ = rb_tx.set_yaml(yb);
            }
            let _ = rb_tx.commit_without_reload().await;
        }
    }
    if vkturn_runtime_changed {
        if prev_vk_cfg.enabled {
            state.vkturn.restart(prev_vk_cfg, state.clone()).await;
        } else {
            state.vkturn.stop().await;
        }
    }
    let _ = crate::api::servers::subscriptions::refresh_all_mobile_subs(state).await;

    let prev_fs = load_state(&state.config_path);
    let mut next_fs = prev_fs.clone();
    if !next_fs.bad_versions.contains(&bad_ver) {
        next_fs.bad_versions.push(bad_ver);
    }
    next_fs.last_error = Some(format!(
        "Автооткат после провала проверки здоровья манифеста v{bad_ver}"
    ));
    let _ = save_state_if_changed(&state.config_path, &prev_fs, &next_fs);
}

/// Применяет проверенный манифест в одной транзакции `ConfigTx::begin_fleet`.
pub async fn apply_manifest(
    state: &AppState,
    verified: &VerifiedManifest,
    client_id: &str,
    fleet_state: &mut FleetState,
) -> Result<ApplyReport, String> {
    let manifest = &verified.manifest;
    if fleet_state.bad_versions.contains(&manifest.manifest_version) {
        return Err(format!(
            "Версия манифеста {} находится в bad_versions — пропуск",
            manifest.manifest_version
        ));
    }

    let effective = manifest.resolve_for_client(client_id);

    // Фиксируем baseline здоровья канала ДО применения (для отложенного автоотката)
    let pre_cfg = state.cfg_snapshot().await;
    let was_healthy = check_channel_health(state, &pre_cfg, pre_cfg.vkturn.enabled).await;

    let mut tx = ConfigTx::begin_fleet(state).await?;
    let snapshot_before = tx.initial_config.clone();
    let yaml_before = tx.read_yaml().await.ok();

    let (changed_sections, routing_changed, vkturn_runtime_changed) =
        apply_profile_to_config(tx.config_mut(), manifest, &effective);

    // Для каждого управляемого провайдера без файла providers/{pid}.yaml готовим заглушку
    let mut stub_added = false;
    let prov_dir = std::path::Path::new(&tx.config().mihomo.config_path)
        .parent()
        .map(|p| p.join("providers"))
        .unwrap_or_else(|| std::path::PathBuf::from("/opt/etc/mihomo/providers"));
    for pid in tx.config().fleet.managed_providers.clone() {
        let prov_file = prov_dir.join(format!("{pid}.yaml"));
        if !prov_file.exists() {
            tx.set_extra_file(&prov_file, "proxies: []\n", true).await?;
            stub_added = true;
        }
    }

    let (ensured_yaml_opt, yaml_changed) = if let Some(ref yb) = yaml_before {
        let (mut ensured, mut chg) = ensure_fleet_providers_in_yaml(yb, tx.config());
        for old_pid in &snapshot_before.fleet.managed_providers {
            if !tx.config().fleet.managed_providers.iter().any(|m| m == old_pid) {
                if let Ok(cleaned) = crate::routing::delete_provider_from_yaml(&ensured, old_pid) {
                    if cleaned != ensured {
                        ensured = cleaned;
                        chg = true;
                    }
                }
            }
        }
        (Some(ensured), chg)
    } else {
        (None, false)
    };

    let update_fleet_state_success = |fs: &mut FleetState| {
        fs.last_version = manifest.manifest_version;
        fs.last_payload_sha256 = verified.payload_sha256.clone();
        fs.last_issued_at = manifest.issued_at;
        fs.last_ok_at = current_unix_secs();
        fs.last_error = None;
        fs.client_status = effective.status;
        fs.client_message = effective.message.clone();
        fs.support_phone = effective.profile.support_phone.clone();
        fs.mirrors = manifest.mirrors.clone();
        fs.poll_min_minutes = manifest.poll.min_minutes;
        fs.poll_max_minutes = manifest.poll.max_minutes;
    };

    if changed_sections.is_empty() && !yaml_changed && !stub_added {
        drop(tx);
        update_fleet_state_success(fleet_state);
        return Ok(ApplyReport {
            manifest_version: manifest.manifest_version,
            changed_sections: Vec::new(),
            restarted_services: Vec::new(),
            noop: true,
        });
    }

    let mut restarted_services = Vec::new();
    let vk_cfg_after = tx.config().vkturn.clone();

    if routing_changed || yaml_changed {
        if let Some(base_yaml) = ensured_yaml_opt {
            let final_yaml = match crate::routing::apply_routing(&base_yaml, tx.config()) {
                Ok((routed_yaml, _)) => routed_yaml,
                Err(_) => base_yaml,
            };
            tx.set_yaml(final_yaml)?;
            tx.commit_and_reload().await?;
            restarted_services.push("mihomo_reload".into());
        } else {
            tx.commit_without_reload().await?;
        }
    } else {
        tx.commit_without_reload().await?;
    }

    // Мутируем fleet_state строго ПОСЛЕ успешного tx.commit_* (BUG-102).
    update_fleet_state_success(fleet_state);

    if vkturn_runtime_changed {
        if vk_cfg_after.enabled {
            state.vkturn.restart(vk_cfg_after.clone(), state.clone()).await;
        } else {
            state.vkturn.stop().await;
        }
        restarted_services.push("vkturn".into());
    }

    // Отложенная проверка здоровья через 3 минуты (INV-3): если канал работал до, а после лёг — откат и bad_versions.
    let subs_changed = changed_sections
        .iter()
        .any(|s| s == "mihomo_subscriptions" || s == "vkturn.subscriptions");
    if was_healthy && (routing_changed || yaml_changed || vkturn_runtime_changed || subs_changed) {
        let st_clone = state.clone();
        let bad_ver = manifest.manifest_version;
        let check_vk_after = vk_cfg_after.enabled;
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(180)).await;
            if crate::shutdown::global().is_cancelled() {
                return;
            }
            let cur_cfg = st_clone.cfg_snapshot().await;
            let now_healthy = check_channel_health(&st_clone, &cur_cfg, check_vk_after).await;
            if !now_healthy {
                crate::log_w!(
                    "[Fleet] Канал недоступен через 3 мин после манифеста v{bad_ver} — автооткат и запись в bad_versions"
                );
                rollback_manifest_changes(
                    &st_clone,
                    bad_ver,
                    snapshot_before,
                    yaml_before,
                    vkturn_runtime_changed,
                )
                .await;
            }
        });
    }

    Ok(ApplyReport {
        manifest_version: manifest.manifest_version,
        changed_sections,
        restarted_services,
        noop: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fleet::manifest::*;
    use std::collections::BTreeMap;

    fn sample_manifest() -> FleetManifest {
        FleetManifest {
            schema: 1,
            fleet_id: "test".into(),
            manifest_version: 5,
            issued_at: 1_765_000_000,
            expires_at: 1_900_000_000,
            min_agent_version: "1.18.1-beta.3".into(),
            poll: PollPolicy::default(),
            mirrors: vec![],
            trusted_keys: None,
            defaults: FleetProfile {
                mihomo_subscriptions: vec![FleetMihomoSub {
                    id: "sub_a".into(),
                    urls: vec!["https://disk.yandex.ru/i/abc".into()],
                    send_hwid: false,
                }],
                vkturn: Some(FleetVkTurnProfile {
                    subscriptions: vec!["https://disk.yandex.ru/i/vksub".into()],
                    profile: None,
                }),
                failover: None,
                routing: None,
                support_phone: Some("+7 (901) 800-52-90".into()),
                support_message: None,
            },
            clients: {
                let mut m = BTreeMap::new();
                m.insert(
                    "cid-override".into(),
                    ClientOverride {
                        status: ClientStatus::PausedUnpaid,
                        message: Some("Оплатите доступ".into()),
                        overrides: Some(FleetProfile {
                            support_phone: Some("+7 (999) 111-22-33".into()),
                            ..Default::default()
                        }),
                    },
                );
                m
            },
            binaries: vec![],
        }
    }

    #[test]
    fn test_apply_profile_noop_and_subscription_only_does_not_restart_vkturn() {
        let m = sample_manifest();
        let eff = m.resolve_for_client("unknown-client");
        assert_eq!(eff.status, ClientStatus::Active);

        let mut cfg = AppConfig::default();
        let (changed1, routing1, vk_rt1) = apply_profile_to_config(&mut cfg, &m, &eff);
        assert!(!changed1.is_empty());
        assert!(!routing1);
        assert!(!vk_rt1, "changing only subscription URL must NOT restart vkturn");

        // Second apply with identical manifest -> pure noop!
        let (changed2, routing2, vk_rt2) = apply_profile_to_config(&mut cfg, &m, &eff);
        assert!(changed2.is_empty());
        assert!(!routing2);
        assert!(!vk_rt2);
    }

    #[test]
    fn test_client_override_overrides_defaults() {
        let m = sample_manifest();
        let eff = m.resolve_for_client("cid-override");
        assert_eq!(eff.status, ClientStatus::PausedUnpaid);
        assert_eq!(eff.message.as_deref(), Some("Оплатите доступ"));
        assert_eq!(eff.profile.support_phone.as_deref(), Some("+7 (999) 111-22-33"));
        // Inherited from defaults
        assert_eq!(eff.profile.mihomo_subscriptions.len(), 1);
    }

    #[test]
    fn test_ensure_fleet_providers_in_yaml_adds_and_is_idempotent() {
        let bare_yaml = "mixed-port: 7892\n\nproxy-providers:\n\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies:\n      - DIRECT\n\nrules:\n  - MATCH,DIRECT\n";
        let mut cfg = AppConfig::default();
        cfg.fleet.managed_providers = vec!["fleet_main".into()];

        let (yaml1, changed1) = ensure_fleet_providers_in_yaml(bare_yaml, &cfg);
        assert!(changed1, "first ensure_fleet_providers_in_yaml must modify yaml");
        assert!(
            crate::routing::parse_provider_names(&yaml1)
                .iter()
                .any(|p| p == "fleet_main"),
            "fleet_main must be added to proxy-providers: {yaml1}"
        );
        assert!(
            yaml1.contains("./providers/fleet_main.yaml"),
            "provider path must point to ./providers/fleet_main.yaml: {yaml1}"
        );
        assert!(
            yaml1.contains("use:\n      - fleet_main") || yaml1.contains("- fleet_main"),
            "fleet_main must be added to proxy-groups: {yaml1}"
        );
        assert!(
            yaml1.contains("MATCH,PROXY"),
            "default routing rules should target PROXY: {yaml1}"
        );

        let (yaml2, changed2) = ensure_fleet_providers_in_yaml(&yaml1, &cfg);
        assert!(!changed2, "second ensure_fleet_providers_in_yaml must be idempotent");
        assert_eq!(yaml1, yaml2);
    }

    #[test]
    fn test_apply_profile_saves_up_to_4_provider_mirrors() {
        let mut m = sample_manifest();
        m.defaults.mihomo_subscriptions = vec![FleetMihomoSub {
            id: "sub_m".into(),
            urls: vec![
                " https://disk.yandex.ru/i/u1 ".into(),
                "https://disk.yandex.ru/i/u2".into(),
                "https://disk.yandex.ru/i/u1".into(), // duplicate
                "https://disk.yandex.ru/i/u3".into(),
                "https://disk.yandex.ru/i/u4".into(),
                "https://disk.yandex.ru/i/u5".into(), // 5th distinct -> truncated
            ],
            send_hwid: false,
        }];
        let eff = m.resolve_for_client("cid-1");
        let mut cfg = AppConfig::default();
        let (changed, _, _) = apply_profile_to_config(&mut cfg, &m, &eff);
        assert!(changed.contains(&"mihomo_subscriptions".to_string()));
        assert_eq!(
            cfg.mobile_provider_urls.get("sub_m").map(String::as_str),
            Some("https://disk.yandex.ru/i/u1")
        );
        assert_eq!(
            cfg.fleet.managed_provider_mirrors.get("sub_m").cloned(),
            Some(vec![
                "https://disk.yandex.ru/i/u1".to_string(),
                "https://disk.yandex.ru/i/u2".to_string(),
                "https://disk.yandex.ru/i/u3".to_string(),
                "https://disk.yandex.ru/i/u4".to_string(),
            ])
        );
    }

    #[tokio::test]
    async fn test_rollback_manifest_changes_restores_json_yaml_and_records_bad_version() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        // Mock Mihomo HTTP controller so commit_and_reload() succeeds and is verified
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mihomo_port = listener.local_addr().unwrap().port();
        let reloaded = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reloaded_flag = reloaded.clone();
        let mock_srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.contains("/configs") {
                    reloaded_flag.store(true, std::sync::atomic::Ordering::SeqCst);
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

        let dir = std::env::temp_dir().join(format!("xr-fleet-rb-{}", crate::auth::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");
        let yaml_path = dir.join("config.yaml");

        let mut before_cfg = AppConfig::default();
        before_cfg.mihomo.config_path = yaml_path.display().to_string();
        before_cfg.mihomo.host = "127.0.0.1".into();
        before_cfg.mihomo.port = mihomo_port;
        before_cfg.fleet.enabled = true;
        before_cfg.fleet.sealed = true;
        before_cfg.fleet.managed_providers = vec!["old_sub".into()];
        before_cfg
            .mobile_provider_urls
            .insert("old_sub".into(), "https://disk.yandex.ru/i/old".into());
        let before_yaml = "mixed-port: 7892\nproxy-providers:\n  old_sub:\n    type: file\n    path: ./providers/old_sub.yaml\nrules:\n  - MATCH,DIRECT\n".to_string();

        // Write "broken" post-manifest state to disk and AppState
        let mut after_cfg = before_cfg.clone();
        after_cfg.fleet.managed_providers = vec!["bad_sub".into()];
        after_cfg
            .mobile_provider_urls
            .insert("bad_sub".into(), "https://disk.yandex.ru/i/bad".into());
        let after_yaml = "mixed-port: 7892\nproxy-providers:\n  bad_sub:\n    type: file\n    path: ./providers/bad_sub.yaml\nrules:\n  - MATCH,DIRECT\n";

        std::fs::write(&cfg_path, serde_json::to_string_pretty(&after_cfg).unwrap()).unwrap();
        std::fs::write(&yaml_path, after_yaml).unwrap();

        let config_arc = std::sync::Arc::new(tokio::sync::RwLock::new(std::sync::Arc::new(after_cfg)));
        let state = AppState {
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

        rollback_manifest_changes(&state, 42, before_cfg.clone(), Some(before_yaml.clone()), false).await;

        assert!(reloaded.load(std::sync::atomic::Ordering::SeqCst), "rollback must call commit_and_reload");
        let restored_cfg = state.cfg_snapshot().await;
        assert_eq!(restored_cfg.fleet.managed_providers, vec!["old_sub".to_string()]);
        assert_eq!(
            restored_cfg.mobile_provider_urls.get("old_sub").map(String::as_str),
            Some("https://disk.yandex.ru/i/old")
        );
        let disk_yaml = std::fs::read_to_string(&yaml_path).unwrap();
        assert_eq!(disk_yaml, before_yaml);
        let fs_state = load_state(&cfg_path);
        assert!(fs_state.bad_versions.contains(&42));
        assert!(fs_state.last_error.as_deref().unwrap_or("").contains("v42"));

        mock_srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn regression_bug_046_apply_profile_removes_revoked_managed_subscriptions() {
        let m1 = sample_manifest();
        let eff1 = m1.resolve_for_client("cid-1");
        let mut cfg = AppConfig::default();
        let (chg1, _, _) = apply_profile_to_config(&mut cfg, &m1, &eff1);
        assert!(chg1.contains(&"mihomo_subscriptions".to_string()));
        assert!(chg1.contains(&"vkturn.subscriptions".to_string()));
        assert!(cfg.mobile_provider_urls.contains_key("sub_a"));
        assert!(cfg.vkturn.subscriptions.iter().any(|s| s.url == "https://disk.yandex.ru/i/vksub"));

        // v2 replaces sub_a with sub_b and removes vksub
        let mut m2 = sample_manifest();
        m2.manifest_version = 6;
        m2.defaults.mihomo_subscriptions = vec![FleetMihomoSub {
            id: "sub_b".into(),
            urls: vec!["https://disk.yandex.ru/i/def".into()],
            send_hwid: false,
        }];
        m2.defaults.vkturn = Some(FleetVkTurnProfile {
            subscriptions: vec![],
            profile: None,
        });
        let eff2 = m2.resolve_for_client("cid-1");
        let (chg2, _, _) = apply_profile_to_config(&mut cfg, &m2, &eff2);
        assert!(chg2.contains(&"mihomo_subscriptions".to_string()));
        assert!(chg2.contains(&"vkturn.subscriptions".to_string()));
        assert!(!cfg.mobile_provider_urls.contains_key("sub_a"), "revoked sub_a must be removed");
        assert!(cfg.mobile_provider_urls.contains_key("sub_b"));
        assert!(cfg.vkturn.subscriptions.is_empty(), "revoked vksub must be removed");

        // v3 revokes all mihomo_subscriptions (empty list)
        let mut m3 = m2.clone();
        m3.manifest_version = 7;
        m3.defaults.mihomo_subscriptions.clear();
        let eff3 = m3.resolve_for_client("cid-1");
        let (chg3, _, _) = apply_profile_to_config(&mut cfg, &m3, &eff3);
        assert!(chg3.contains(&"mihomo_subscriptions".to_string()));
        assert!(!cfg.mobile_provider_urls.contains_key("sub_b"), "all managed subs must be removed");
        assert!(cfg.fleet.managed_providers.is_empty());
    }

    #[tokio::test]
    async fn regression_bug_102_failed_commit_does_not_advance_fleet_state_last_version() {
        let dir = std::env::temp_dir().join(format!("xr-fleet-bug102-{}", crate::auth::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");
        let yaml_path = dir.join("config.yaml");

        let mut cfg = AppConfig::default();
        cfg.mihomo.config_path = yaml_path.display().to_string();
        cfg.mihomo.host = "127.0.0.1".into();
        // Closed port so commit_and_reload fails
        cfg.mihomo.port = 1;
        std::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
        std::fs::write(&yaml_path, "mixed-port: 7892\nproxy-providers:\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies:\n      - DIRECT\nrules:\n  - MATCH,DIRECT\n").unwrap();

        let config_arc = std::sync::Arc::new(tokio::sync::RwLock::new(std::sync::Arc::new(cfg)));
        let state = AppState {
            config: config_arc.clone(),
            config_path: std::sync::Arc::new(cfg_path.clone()),
            http: reqwest::Client::builder().timeout(Duration::from_millis(300)).build().unwrap(),
            failover_log: std::sync::Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            config_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            antigravity: std::sync::Arc::new(crate::antigravity::AntigravityManager::new(config_arc)),
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };

        let mut fs_state = FleetState {
            last_version: 4,
            ..Default::default()
        };
        let verified = VerifiedManifest {
            key_id: "k1".into(),
            payload_sha256: "a".repeat(64),
            manifest: sample_manifest(), // manifest_version = 5
        };

        let res = apply_manifest(&state, &verified, "cid-1", &mut fs_state).await;
        assert!(res.is_err(), "commit_and_reload must fail against closed Mihomo port");
        assert_eq!(fs_state.last_version, 4, "last_version must NOT advance on failed commit");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
