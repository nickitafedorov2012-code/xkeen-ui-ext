//! Изоляция устройств с политикой по умолчанию (`default`) в KeeneticOS.
//!
//! Если на роутере присутствует политика XKeen (`Policy0` / `xkeen`), устройства,
//! находящиеся в политике по умолчанию (`default`), не должны перехватываться
//! правилами TPROXY (`iptables` / `ipset` `xkeen_deny_mac`, `user_exclude`) и
//! общим LAN catch-all правилом `StrictXKeen` в `mihomo` (`SRC-IP-CIDR,192.168.0.0/16,...`).

use std::collections::BTreeSet;
use std::net::Ipv4Addr;
use std::sync::{OnceLock, RwLock};

use crate::config::AppConfig;
use crate::rci::{Device, Policy};

static DEFAULT_POLICY_IPS: OnceLock<RwLock<Vec<String>>> = OnceLock::new();

fn cache_lock() -> &'static RwLock<Vec<String>> {
    DEFAULT_POLICY_IPS.get_or_init(|| RwLock::new(Vec::new()))
}

/// Получить текущий кэшированный список IPv4-адресов устройств с политикой `default`.
pub fn get_cached_default_policy_ips() -> Vec<String> {
    cache_lock()
        .read()
        .map(|g| g.clone())
        .unwrap_or_default()
}

/// Обновить кэш IPv4-адресов устройств с политикой `default`.
/// Возвращает `true`, если нормализованный список изменился.
pub fn set_cached_default_policy_ips(mut ips: Vec<String>) -> bool {
    ips.sort();
    ips.dedup();
    if let Ok(mut guard) = cache_lock().write() {
        if *guard != ips {
            *guard = ips;
            return true;
        }
    }
    false
}

/// Возвращает политику XKeen (`Policy0` или не-default политику с `xkeen` в названии), если она настроена на роутере.
pub fn find_xkeen_policy(policies: &[Policy]) -> Option<&Policy> {
    policies
        .iter()
        .find(|p| p.id == "Policy0" || p.id.eq_ignore_ascii_case("xkeen"))
        .or_else(|| {
            policies.iter().find(|p| {
                !p.is_default
                    && p.id != "block"
                    && p.name.to_lowercase().contains("xkeen")
            })
        })
}

/// Проверяет, настроена ли на роутере политика XKeen (`Policy0` или не-default политика с `xkeen` в названии).
/// Если политика отсутствует (установка без разделения политик), изоляция `default` не применяется.
pub fn has_xkeen_policy(policies: &[Policy]) -> bool {
    find_xkeen_policy(policies).is_some()
}

/// Сводка по распределению активных устройств между политикой `default` и политикой `xkeen`.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct PolicySummary {
    pub has_xkeen_policy: bool,
    pub xkeen_policy_id: Option<String>,
    pub xkeen_policy_name: Option<String>,
    pub active_xkeen_count: usize,
    pub active_default_count: usize,
    pub total_active_count: usize,
    pub current_device_in_default: bool,
    pub current_device_mac: Option<String>,
    pub current_device_name: Option<String>,
    pub current_device_ip: Option<String>,
    pub default_active_macs: Vec<String>,
}

/// Строит сводку для UI и диагностики: есть ли на роутере политика `xkeen`,
/// сколько активных устройств в `xkeen` / `default`, и находится ли текущее устройство в `default`.
pub fn summarize_xkeen_policy(policies: &[Policy], devices: &[Device]) -> PolicySummary {
    let Some(xkeen_pol) = find_xkeen_policy(policies) else {
        return PolicySummary::default();
    };

    let mut active_xkeen_count = 0usize;
    let mut active_default_count = 0usize;
    let mut total_active_count = 0usize;
    let mut current_device_in_default = false;
    let mut current_device_mac = None;
    let mut current_device_name = None;
    let mut current_device_ip = None;
    let mut default_active_macs = BTreeSet::new();

    for d in devices {
        if !(d.online || d.is_current_device) {
            continue;
        }
        let pol = d.policy.trim();
        if pol == "block" {
            continue;
        }
        total_active_count += 1;
        let is_default = pol.is_empty() || pol == "default";
        let mac = d.mac.trim().to_string();
        if is_default {
            active_default_count += 1;
            if is_valid_mac(&mac.to_lowercase()) {
                default_active_macs.insert(mac.clone());
            }
            if d.is_current_device {
                current_device_in_default = true;
                current_device_mac = if mac.is_empty() { None } else { Some(mac) };
                current_device_name = if d.name.trim().is_empty() { None } else { Some(d.name.clone()) };
                current_device_ip = if d.ip.trim().is_empty() { None } else { Some(d.ip.clone()) };
            }
        } else {
            active_xkeen_count += 1;
        }
    }

    PolicySummary {
        has_xkeen_policy: true,
        xkeen_policy_id: Some(xkeen_pol.id.clone()),
        xkeen_policy_name: Some(xkeen_pol.name.clone()),
        active_xkeen_count,
        active_default_count,
        total_active_count,
        current_device_in_default,
        current_device_mac,
        current_device_name,
        current_device_ip,
        default_active_macs: default_active_macs.into_iter().collect(),
    }
}

fn is_valid_mac(mac: &str) -> bool {
    let parts: Vec<&str> = mac.split(':').collect();
    if parts.len() != 6 {
        return false;
    }
    if mac == "00:00:00:00:00:00" || mac == "ff:ff:ff:ff:ff:ff" {
        return false;
    }
    parts
        .iter()
        .all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()))
}

fn parse_routable_lan_ipv4(ip: &str) -> Option<String> {
    let trimmed = ip.trim();
    let addr: Ipv4Addr = trimmed.parse().ok()?;
    if addr.is_unspecified() || addr.is_loopback() || addr.is_multicast() || addr.is_broadcast() {
        return None;
    }
    Some(addr.to_string())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PolicyIsolationPlan {
    pub default_macs: Vec<String>,
    pub non_default_macs: Vec<String>,
    pub default_ips: Vec<String>,
    pub non_default_ips: Vec<String>,
}

/// Формирует план изоляции для устройств с политикой `default` в KeeneticOS.
/// Возвращает `None`, если на роутере нет политики XKeen (`Policy0`).
pub fn build_policy_isolation_plan(
    policies: &[Policy],
    devices: &[Device],
) -> Option<PolicyIsolationPlan> {
    if !has_xkeen_policy(policies) {
        return None;
    }

    let mut default_macs = BTreeSet::new();
    let mut non_default_macs = BTreeSet::new();
    let mut default_ips = BTreeSet::new();
    let mut non_default_ips = BTreeSet::new();

    for d in devices {
        let pol = d.policy.trim();
        let is_default = pol.is_empty() || pol == "default";
        let mac = d.mac.trim().to_lowercase();
        let ip = parse_routable_lan_ipv4(&d.ip);

        if is_default {
            if is_valid_mac(&mac) {
                default_macs.insert(mac);
            }
            if let Some(ip_str) = ip {
                default_ips.insert(ip_str);
            }
        } else {
            if is_valid_mac(&mac) {
                non_default_macs.insert(mac);
            }
            if let Some(ip_str) = ip {
                non_default_ips.insert(ip_str);
            }
        }
    }

    // При коллизии (например, дублирующая запись в RCI) приоритет у не-default политики.
    for m in &non_default_macs {
        default_macs.remove(m);
    }
    for ip in &non_default_ips {
        default_ips.remove(ip);
    }

    Some(PolicyIsolationPlan {
        default_macs: default_macs.into_iter().collect(),
        non_default_macs: non_default_macs.into_iter().collect(),
        default_ips: default_ips.into_iter().collect(),
        non_default_ips: non_default_ips.into_iter().collect(),
    })
}

/// Генерирует идемпотентные команды `ipset` для синхронизации `xkeen_deny_mac` и `user_exclude`.
#[cfg(any(target_os = "linux", test))]
pub fn build_ipset_sync_commands(
    plan: &PolicyIsolationPlan,
    existing_sets: &[&str],
    excluded_cfg_ips: &[String],
) -> Vec<(Vec<String>, bool)> {
    // Кортеж: (аргументы ipset, ignore_error_on_exec)
    let mut cmds = Vec::new();
    let has_deny_mac = existing_sets.iter().any(|s| s.trim() == "xkeen_deny_mac");
    let has_user_exclude = existing_sets.iter().any(|s| s.trim() == "user_exclude");

    if has_deny_mac {
        for mac in &plan.default_macs {
            cmds.push((
                vec![
                    "add".to_string(),
                    "xkeen_deny_mac".to_string(),
                    mac.clone(),
                    "-exist".to_string(),
                ],
                false,
            ));
        }
        for mac in &plan.non_default_macs {
            cmds.push((
                vec![
                    "del".to_string(),
                    "xkeen_deny_mac".to_string(),
                    mac.clone(),
                ],
                true,
            ));
        }
    }

    if has_user_exclude {
        for ip in &plan.default_ips {
            cmds.push((
                vec![
                    "add".to_string(),
                    "user_exclude".to_string(),
                    ip.clone(),
                    "-exist".to_string(),
                ],
                false,
            ));
        }
        for ip in &plan.non_default_ips {
            if excluded_cfg_ips.iter().any(|ex| ex.trim() == ip) {
                continue;
            }
            cmds.push((
                vec![
                    "del".to_string(),
                    "user_exclude".to_string(),
                    ip.clone(),
                ],
                true,
            ));
        }
    }

    cmds
}

/// Формирует batch-скрипт для `ipset restore -!` (BUG-080: без N форков ipset).
#[cfg(any(target_os = "linux", test))]
pub fn build_ipset_restore_batch(
    plan: &PolicyIsolationPlan,
    existing_sets: &[&str],
    excluded_cfg_ips: &[String],
) -> String {
    let cmds = build_ipset_sync_commands(plan, existing_sets, excluded_cfg_ips);
    let mut lines = Vec::with_capacity(cmds.len());
    for (args, _) in cmds {
        lines.push(args.join(" "));
    }
    if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    }
}

#[cfg(target_os = "linux")]
async fn sync_ipsets_linux(plan: &PolicyIsolationPlan, excluded_cfg_ips: &[String]) {
    use tokio::io::AsyncWriteExt;
    const IPSET_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

    let _nf_guard = crate::system::acquire_netfilter_lock().await;
    let mut list_cmd = tokio::process::Command::new("ipset");
    list_cmd.args(["list", "-n"]).kill_on_drop(true);
    let out = match tokio::time::timeout(IPSET_TIMEOUT, list_cmd.output()).await {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => {
            crate::log_w!("[POLICY-ISOLATION] ipset list -n ошибка запуска: {}", e);
            return;
        }
        Err(_) => {
            crate::log_w!("[POLICY-ISOLATION] ipset list -n таймаут ({:?})", IPSET_TIMEOUT);
            return;
        }
    };
    if !out.status.success() {
        crate::log_w!(
            "[POLICY-ISOLATION] ipset list -n завершился с ошибкой: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        return;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let existing_sets: Vec<&str> = stdout.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let batch = build_ipset_restore_batch(plan, &existing_sets, excluded_cfg_ips);
    if batch.is_empty() {
        return;
    }

    let mut restore_cmd = tokio::process::Command::new("ipset");
    restore_cmd
        .args(["restore", "-!"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let Ok(mut child) = restore_cmd.spawn() else {
        crate::log_w!("[POLICY-ISOLATION] не удалось запустить ipset restore -!");
        return;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(batch.as_bytes()).await;
    }
    match tokio::time::timeout(IPSET_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(o)) if !o.status.success() => {
            crate::log_w!(
                "[POLICY-ISOLATION] ipset restore -! ошибка: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            );
        }
        Ok(Err(e)) => {
            crate::log_w!("[POLICY-ISOLATION] ipset restore -! ошибка ожидания: {}", e);
        }
        Err(_) => {
            crate::log_w!("[POLICY-ISOLATION] ipset restore -! таймаут ({:?})", IPSET_TIMEOUT);
        }
        _ => {}
    }
}

#[cfg(not(target_os = "linux"))]
async fn sync_ipsets_linux(_plan: &PolicyIsolationPlan, _excluded_cfg_ips: &[String]) {}

/// Синхронизировать изоляцию `default`-устройств с готовыми списками политик и устройств.
pub async fn sync_default_policy_isolation_with_data(
    state: &crate::AppState,
    cfg: &AppConfig,
    policies: &[Policy],
    devices: &[Device],
) {
    let Some(plan) = build_policy_isolation_plan(policies, devices) else {
        let prev = get_cached_default_policy_ips();
        if !prev.is_empty() {
            if cfg.whitelist.enabled
                && cfg.whitelist.strategy == crate::config::WhitelistStrategy::StrictXKeen
            {
                // BUG-100: обновляем DEFAULT_POLICY_IPS только при успешном rebuild_and_reload_mihomo
                if rebuild_and_reload_mihomo_with_ips(state, cfg, &[]).await.is_ok() {
                    let _ = set_cached_default_policy_ips(Vec::new());
                }
            } else {
                let _ = set_cached_default_policy_ips(Vec::new());
            }
        }
        return;
    };

    let excluded_cfg_ips = crate::routing::resolve_excluded_whitelist_ips(cfg);
    sync_ipsets_linux(&plan, &excluded_cfg_ips).await;

    let mut normalized = plan.default_ips.clone();
    normalized.sort();
    normalized.dedup();
    let prev = get_cached_default_policy_ips();
    let ips_changed = prev != normalized;
    if ips_changed {
        if cfg.whitelist.enabled
            && cfg.whitelist.strategy == crate::config::WhitelistStrategy::StrictXKeen
        {
            // BUG-100: фиксируем кэш только после Ok(()) от rebuild_and_reload_mihomo
            if rebuild_and_reload_mihomo_with_ips(state, cfg, &normalized).await.is_ok() {
                let _ = set_cached_default_policy_ips(normalized);
            }
        } else {
            let _ = set_cached_default_policy_ips(normalized);
        }
    }
}

/// Получить политики/устройства из RCI и синхронизировать изоляцию `default`-устройств.
pub async fn sync_default_policy_isolation(state: &crate::AppState) {
    let cfg = state.config.read().await.clone();
    let Ok(policies) = crate::rci::get_policies(&state.http, &cfg).await else {
        return;
    };
    let Ok(devices) = crate::rci::get_devices(&state.http, &cfg, &policies, "").await else {
        return;
    };
    sync_default_policy_isolation_with_data(state, &cfg, &policies, &devices).await;
}

#[cfg(test)]
async fn rebuild_and_reload_mihomo(state: &crate::AppState, cfg: &AppConfig) {
    let cur = get_cached_default_policy_ips();
    let _ = rebuild_and_reload_mihomo_with_ips(state, cfg, &cur).await;
}

async fn rebuild_and_reload_mihomo_with_ips(
    state: &crate::AppState,
    _cfg: &AppConfig,
    default_ips: &[String],
) -> Result<(), String> {
    let mut tx = crate::transaction::ConfigTx::begin(state)
        .await
        .map_err(|e| e.to_string())?;
    if !(tx.config().whitelist.enabled
        && tx.config().whitelist.strategy == crate::config::WhitelistStrategy::StrictXKeen)
    {
        return Ok(());
    }
    let raw_yaml = tx.read_yaml().await.map_err(|e| e.to_string())?;
    let mut filters = tx.config().provider_filters.clone();
    let (new_yaml, _) = crate::routing::apply_routing_with_filters_and_default_ips(
        &raw_yaml,
        tx.config(),
        &mut filters,
        default_ips,
    )?;
    if new_yaml == raw_yaml {
        return Ok(());
    }
    if let Err(e) = tx.set_yaml(new_yaml) {
        crate::log_w!("[POLICY-ISOLATION] Сгенерированный YAML не прошёл валидацию, пропуск: {e}");
        return Err(e);
    }
    if let Err(e) = tx.commit_and_reload().await {
        crate::log_w!("[POLICY-ISOLATION] Ошибка commit_and_reload Mihomo: {e}");
        return Err(e);
    }
    crate::log_i!("[POLICY-ISOLATION] Правила изоляции default-политики обновлены в Mihomo");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_policy(id: &str, name: &str, is_default: bool) -> Policy {
        Policy {
            id: id.into(),
            name: name.into(),
            is_default,
        }
    }

    fn mk_device(mac: &str, ip: &str, policy: &str) -> Device {
        Device {
            mac: mac.into(),
            name: "Dev".into(),
            ip: ip.into(),
            policy: policy.into(),
            policy_name: String::new(),
            online: true,
            interface: "Home".into(),
            is_current_device: false,
            rxbytes: 0,
            txbytes: 0,
            speed_limit_kbps: 0,
            ipv6: vec![],
        }
    }

    #[test]
    fn test_no_xkeen_policy_skips_isolation() {
        let policies = vec![mk_policy("default", "🌐 Политика по умолчанию", true)];
        let devs = vec![mk_device("de:0d:ab:54:2f:6b", "192.168.2.52", "default")];
        assert!(build_policy_isolation_plan(&policies, &devs).is_none());
    }

    #[test]
    fn test_default_policy_device_isolated_while_policy0_preserved() {
        let policies = vec![
            mk_policy("default", "🌐 Политика по умолчанию", true),
            mk_policy("Policy0", "🛡️ XKeen", false),
        ];
        let devs = vec![
            mk_device("DE:0D:AB:54:2F:6B", "192.168.2.52", "default"),
            mk_device("D2:0D:AB:54:2F:6B", "0.0.0.0", "Policy0"),
            mk_device("AA:BB:CC:DD:EE:01", "192.168.2.10", "Policy0"),
        ];

        let plan = build_policy_isolation_plan(&policies, &devs).expect("plan must exist");
        assert_eq!(plan.default_macs, vec!["de:0d:ab:54:2f:6b"]);
        assert_eq!(plan.default_ips, vec!["192.168.2.52"]);
        assert_eq!(
            plan.non_default_macs,
            vec!["aa:bb:cc:dd:ee:01", "d2:0d:ab:54:2f:6b"]
        );
        assert_eq!(plan.non_default_ips, vec!["192.168.2.10"]);
    }

    #[test]
    fn test_ipset_commands_preserve_manual_exclusions() {
        let plan = PolicyIsolationPlan {
            default_macs: vec!["de:0d:ab:54:2f:6b".into()],
            non_default_macs: vec!["aa:bb:cc:dd:ee:01".into()],
            default_ips: vec!["192.168.2.52".into()],
            non_default_ips: vec!["192.168.2.10".into(), "192.168.2.99".into()],
        };
        let cmds = build_ipset_sync_commands(
            &plan,
            &["xkeen_deny_mac", "user_exclude"],
            &["192.168.2.99".into()],
        );
        assert!(cmds.iter().any(|(a, _)| a == &["add", "xkeen_deny_mac", "de:0d:ab:54:2f:6b", "-exist"]));
        assert!(cmds.iter().any(|(a, _)| a == &["del", "xkeen_deny_mac", "aa:bb:cc:dd:ee:01"]));
        assert!(cmds.iter().any(|(a, _)| a == &["add", "user_exclude", "192.168.2.52", "-exist"]));
        assert!(cmds.iter().any(|(a, _)| a == &["del", "user_exclude", "192.168.2.10"]));
        assert!(
            !cmds.iter().any(|(a, _)| a.iter().any(|x| x == "192.168.2.99")),
            "manual excluded IP must NOT be removed from user_exclude"
        );
    }

    #[test]
    fn test_strict_xkeen_places_default_policy_ip_direct_above_lan_catchall() {
        let mut cfg = AppConfig::default();
        cfg.whitelist.enabled = true;
        cfg.whitelist.strategy = crate::config::WhitelistStrategy::StrictXKeen;
        cfg.whitelist.enabled_by = crate::config::WhitelistEnabledBy::Manual;

        let base_yaml = "port: 7890\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies:\n      - DIRECT\nrules:\n  - MATCH,PROXY\n";
        let with_default = crate::routing::apply_whitelist_rules_with_default_ips(
            base_yaml,
            &cfg,
            Some("PROXY"),
            &["192.168.2.52".to_string()],
        );
        let direct_pos = with_default
            .find("- SRC-IP-CIDR,192.168.2.52/32,DIRECT")
            .expect("default-policy IP must get DIRECT rule");
        let catchall_pos = with_default
            .find("- SRC-IP-CIDR,192.168.0.0/16,🛡️ Whitelist")
            .expect("StrictXKeen LAN catch-all must exist");
        assert!(
            direct_pos < catchall_pos,
            "default-policy DIRECT rule must appear above LAN catch-all"
        );

        let after_move_to_policy0 = crate::routing::apply_whitelist_rules_with_default_ips(
            &with_default,
            &cfg,
            Some("PROXY"),
            &[],
        );
        assert!(
            !after_move_to_policy0.contains("192.168.2.52/32,DIRECT"),
            "moving device out of default must remove its DIRECT isolation rule"
        );
    }

    #[tokio::test]
    async fn regression_policy_isolation_uses_config_tx_and_skips_when_whitelist_disabled() {
        let dir = std::env::temp_dir().join(format!("policy_iso_tx_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let yaml_path = dir.join("config.yaml");
        let json_path = dir.join("config.json");
        let original_yaml = "port: 7890\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies:\n      - DIRECT\nrules:\n  - MATCH,PROXY\n";
        std::fs::write(&yaml_path, original_yaml).unwrap();

        let mut cfg = AppConfig::default();
        cfg.mihomo.config_path = yaml_path.to_string_lossy().to_string();
        cfg.whitelist.enabled = false;
        cfg.whitelist.strategy = crate::config::WhitelistStrategy::StrictXKeen;
        crate::config::save(&json_path, &cfg).await.unwrap();

        let config_arc = std::sync::Arc::new(tokio::sync::RwLock::new(std::sync::Arc::new(cfg.clone())));
        let ag = std::sync::Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
        let state = crate::AppState {
            config: config_arc,
            config_path: std::sync::Arc::new(json_path),
            http: reqwest::Client::new(),
            failover_log: std::sync::Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            config_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            antigravity: ag,
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };

        let mut stale_cfg = cfg;
        stale_cfg.whitelist.enabled = true;
        rebuild_and_reload_mihomo(&state, &stale_cfg).await;

        assert_eq!(std::fs::read_to_string(&yaml_path).unwrap(), original_yaml);
        assert!(state.config_lock.try_lock().is_ok());
        assert!(state.routing_lock.try_lock().is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn regression_summarize_xkeen_policy_detects_default_devices_and_current_device() {
        let policies_no_xkeen = vec![Policy {
            id: "default".into(),
            name: "По умолчанию".into(),
            is_default: true,
        }];
        let devs = vec![Device {
            mac: "aa:bb:cc:dd:ee:01".into(),
            name: "Laptop".into(),
            ip: "192.168.1.48".into(),
            ipv6: vec![],
            policy: "default".into(),
            policy_name: "По умолчанию".into(),
            online: true,
            interface: "Home".into(),
            is_current_device: true,
            rxbytes: 0,
            txbytes: 0,
            speed_limit_kbps: 0,
        }];
        assert!(!summarize_xkeen_policy(&policies_no_xkeen, &devs).has_xkeen_policy);

        let policies_with_xkeen = vec![
            Policy {
                id: "default".into(),
                name: "По умолчанию".into(),
                is_default: true,
            },
            Policy {
                id: "xkeen".into(),
                name: "🛡️ xkeen".into(),
                is_default: false,
            },
        ];
        let summary_all_default = summarize_xkeen_policy(&policies_with_xkeen, &devs);
        assert!(summary_all_default.has_xkeen_policy);
        assert_eq!(summary_all_default.xkeen_policy_id.as_deref(), Some("xkeen"));
        assert_eq!(summary_all_default.active_xkeen_count, 0);
        assert_eq!(summary_all_default.active_default_count, 1);
        assert!(summary_all_default.current_device_in_default);
        assert_eq!(summary_all_default.default_active_macs, vec!["aa:bb:cc:dd:ee:01".to_string()]);

        let mut devs_moved = devs.clone();
        devs_moved[0].policy = "xkeen".into();
        let summary_ok = summarize_xkeen_policy(&policies_with_xkeen, &devs_moved);
        assert_eq!(summary_ok.active_xkeen_count, 1);
        assert_eq!(summary_ok.active_default_count, 0);
        assert!(!summary_ok.current_device_in_default);
        assert!(summary_ok.default_active_macs.is_empty());
    }

    #[test]
    fn regression_bug_080_build_ipset_restore_batch_generates_single_stream() {
        let policies = vec![
            mk_policy("default", "Default", true),
            mk_policy("xkeen", "xkeen", false),
        ];
        let devices = vec![
            mk_device("aa:bb:cc:dd:ee:01", "192.168.1.10", "default"),
            mk_device("aa:bb:cc:dd:ee:02", "192.168.1.20", "xkeen"),
        ];
        let plan = build_policy_isolation_plan(&policies, &devices).expect("plan");
        let batch = build_ipset_restore_batch(&plan, &["user_exclude"], &[]);
        assert!(batch.contains("add user_exclude 192.168.1.10 -exist\n"));
        assert!(batch.contains("del user_exclude 192.168.1.20\n"));
    }

    #[tokio::test]
    async fn regression_bug_100_default_policy_cache_not_updated_when_mihomo_reload_fails() {
        use std::sync::Arc;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let _ = set_cached_default_policy_ips(Vec::new());
        let dir = std::env::temp_dir().join(format!("xkeen-bug100-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&dir).unwrap();
        let yaml_path = dir.join("config.yaml");
        let json_path = dir.join("config.json");
        let base_yaml = "mode: rule\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - MATCH,PROXY\n";
        std::fs::write(&yaml_path, base_yaml).unwrap();

        // Первый запуск: порт 1 (Mihomo недоступен) -> commit_and_reload падает -> кэш не обновляется
        let mut cfg = AppConfig::default();
        cfg.mihomo.host = "127.0.0.1".to_string();
        cfg.mihomo.port = 1;
        cfg.mihomo.config_path = yaml_path.display().to_string();
        cfg.whitelist.enabled = true;
        cfg.whitelist.strategy = crate::config::WhitelistStrategy::StrictXKeen;
        crate::config::save(&json_path, &cfg).await.unwrap();

        let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg.clone())));
        let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
        let state = crate::AppState {
            config: config_arc.clone(),
            config_path: Arc::new(json_path.clone()),
            http: reqwest::Client::new(),
            failover_log: Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: Arc::new(tokio::sync::Mutex::new(())),
            config_lock: Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
            antigravity: ag,
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };

        let policies = vec![
            mk_policy("default", "Default", true),
            mk_policy("xkeen", "xkeen", false),
        ];
        let devices = vec![mk_device("aa:bb:cc:dd:ee:01", "192.168.1.55", "default")];

        sync_default_policy_isolation_with_data(&state, &cfg, &policies, &devices).await;
        assert!(
            get_cached_default_policy_ips().is_empty(),
            "кэш DEFAULT_POLICY_IPS не должен обновляться при сбое reload Mihomo"
        );

        // Второй запуск: поднимаем mock Mihomo (204 No Content) -> повторная синхронизация должна пройти и обновить кэш
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let _ = sock.read(&mut buf).await;
                    let _ = sock.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n").await;
                });
            }
        });
        cfg.mihomo.port = port;
        crate::config::save(&json_path, &cfg).await.unwrap();
        *config_arc.write().await = Arc::new(cfg.clone());

        sync_default_policy_isolation_with_data(&state, &cfg, &policies, &devices).await;
        assert_eq!(
            get_cached_default_policy_ips(),
            vec!["192.168.1.55".to_string()],
            "после успешного reload кэш DEFAULT_POLICY_IPS обязан обновиться"
        );

        srv.abort();
        let _ = set_cached_default_policy_ips(Vec::new());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
