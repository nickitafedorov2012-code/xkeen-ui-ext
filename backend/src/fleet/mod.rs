//! Подсистема Zero-Visit Fleet Control Plane для XKeen Route.

pub mod agent;
pub mod apply;
pub mod manifest;
pub mod ota;

use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::config::AppConfig;
use crate::fleet::manifest::ClientStatus;
use crate::AppState;

/// Метаданные установленного через Fleet OTA бинарника (`xkeen_route` или `csqtt_client`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppliedBinary {
    pub version: String,
    #[serde(default)]
    pub core_tag: Option<String>,
    pub sha256: String,
}

/// Персистентное состояние Fleet-агента (`fleet_state.json`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct FleetState {
    pub last_version: u64,
    pub last_payload_sha256: String,
    pub last_issued_at: u64,
    pub last_ok_at: u64,
    pub last_checked_at: u64,
    pub last_error: Option<String>,
    pub client_status: ClientStatus,
    pub client_message: Option<String>,
    pub support_phone: Option<String>,
    pub bad_versions: Vec<u64>,
    pub applied_binaries: BTreeMap<String, AppliedBinary>,
    pub mirrors: Vec<String>,
    pub poll_min_minutes: u32,
    pub poll_max_minutes: u32,
}

impl Default for FleetState {
    fn default() -> Self {
        Self {
            last_version: 0,
            last_payload_sha256: String::new(),
            last_issued_at: 0,
            last_ok_at: 0,
            last_checked_at: 0,
            last_error: None,
            client_status: ClientStatus::Active,
            client_message: None,
            support_phone: None,
            bad_versions: Vec::new(),
            applied_binaries: BTreeMap::new(),
            mirrors: Vec::new(),
            poll_min_minutes: 15,
            poll_max_minutes: 30,
        }
    }
}

/// Возвращает путь к `fleet_state.json` рядом с `config.json`.
pub fn fleet_state_path(config_path: &Path) -> PathBuf {
    let dir = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    dir.join("fleet_state.json")
}

/// Загружает `fleet_state.json` (при отсутствии возвращает `FleetState::default()`,
/// при повреждении JSON логирует ошибку и сохраняет копию `.corrupt`, BUG-189).
pub fn load_state(config_path: &Path) -> FleetState {
    let path = fleet_state_path(config_path);
    match std::fs::read_to_string(&path) {
        Ok(raw) => match serde_json::from_str::<FleetState>(&raw) {
            Ok(st) => st,
            Err(e) => {
                crate::log_e!(
                    "[Fleet] Повреждён {}: {e} — сохраняю .corrupt и использую состояние по умолчанию",
                    path.display()
                );
                let corrupt_path = path.with_extension("json.corrupt");
                let _ = std::fs::copy(&path, &corrupt_path);
                FleetState::default()
            }
        },
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                crate::log_e!("[Fleet] Ошибка чтения {}: {e}", path.display());
            }
            FleetState::default()
        }
    }
}

/// Атомарно сохраняет `fleet_state.json` (`tmp + sync_all + rename`) ТОЛЬКО если изменились
/// значимые поля (игнорирует изменение одного лишь `last_checked_at`, чтобы не изнашивать флешку).
pub fn save_state_if_changed(
    config_path: &Path,
    prev: &FleetState,
    next: &FleetState,
) -> Result<bool, String> {
    let mut prev_norm = prev.clone();
    let mut next_norm = next.clone();
    prev_norm.last_checked_at = 0;
    next_norm.last_checked_at = 0;
    if prev_norm == next_norm {
        return Ok(false);
    }
    let path = fleet_state_path(config_path);
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Не удалось создать каталог {}: {e}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(next)
        .map_err(|e| format!("Ошибка сериализации fleet_state.json: {e}"))?;
    let tmp_path = path.with_extension(format!("json.{}.tmp", std::process::id()));
    {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let mut f = opts
            .open(&tmp_path)
            .map_err(|e| format!("Не удалось создать {}: {e}", tmp_path.display()))?;
        f.write_all(json.as_bytes())
            .map_err(|e| format!("Ошибка записи {}: {e}", tmp_path.display()))?;
        f.sync_all()
            .map_err(|e| format!("Ошибка sync_all {}: {e}", tmp_path.display()))?;
    }
    if let Err(e) = std::fs::rename(&tmp_path, &path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Ошибка rename {}: {e}", path.display()));
    }
    #[cfg(unix)]
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        if let Ok(dir_f) = std::fs::File::open(parent) {
            let _ = dir_f.sync_all();
        }
    }
    Ok(true)
}

/// Генерирует криптостойкий 128-битный `client_id` (32 hex-символа).
pub fn generate_client_id() -> String {
    let rng = SystemRandom::new();
    let mut buf = [0u8; 16];
    if rng.fill(&mut buf).is_err() {
        let fallback = crate::auth::random_hex(16);
        return fallback;
    }
    hex::encode(buf)
}

/// Однократно гарантирует наличие `cfg.fleet.client_id` и сохраняет его через `ConfigTx::begin_fleet`.
pub async fn ensure_client_id(state: &AppState) -> String {
    let existing = state.cfg_snapshot().await.fleet.client_id.trim().to_string();
    if !existing.is_empty() {
        return existing;
    }
    let new_id = generate_client_id();
    if let Ok(mut tx) = crate::transaction::ConfigTx::begin_fleet(state).await {
        if tx.config().fleet.client_id.trim().is_empty() {
            tx.config_mut().fleet.client_id = new_id.clone();
            let _ = tx.commit_without_reload().await;
            return new_id;
        }
        return tx.config().fleet.client_id.clone();
    }
    new_id
}

/// Сохраняет секцию `fleet` и управляемые подписки при сбросе настроек или восстановлении бэкапа (INV-5).
pub fn preserve_sealed_fields(current: &AppConfig, target: &mut AppConfig) {
    if !current.fleet.client_id.trim().is_empty() && target.fleet.client_id.trim().is_empty() {
        target.fleet.client_id = current.fleet.client_id.clone();
    }
    if !current.fleet.sealed {
        return;
    }
    target.fleet = current.fleet.clone();

    for pid in &current.fleet.managed_providers {
        if let Some(url) = current.mobile_provider_urls.get(pid) {
            target.mobile_provider_urls.insert(pid.clone(), url.clone());
        }
        if let Some(hwid) = current.mobile_provider_hwids.get(pid) {
            target.mobile_provider_hwids.insert(pid.clone(), hwid.clone());
        }
        target
            .disabled_providers
            .retain(|d| !d.eq_ignore_ascii_case(pid));
    }

    for sub_url in &current.fleet.managed_vkturn_subscriptions {
        if let Some(orig_sub) = current
            .vkturn
            .subscriptions
            .iter()
            .find(|s| s.url.trim() == sub_url.trim())
        {
            if !target
                .vkturn
                .subscriptions
                .iter()
                .any(|s| s.url.trim() == sub_url.trim())
            {
                target.vkturn.subscriptions.push(orig_sub.clone());
            }
        }
    }
}

/// Текущее время UNIX в секундах.
pub fn current_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::VkTurnSubscription;
    use crate::transaction::{validate_and_sanitize_config, validate_seal_policy, ConfigWriteSource};

    #[test]
    fn test_seal_policy_blocks_user_and_allows_fleet_and_preserve() {
        let mut cur = AppConfig::default();
        cur.fleet.enabled = true;
        cur.fleet.sealed = true;
        cur.fleet.client_id = "deadbeef01234567deadbeef01234567".into();
        cur.fleet.managed_providers = vec!["fleet_sub".into()];
        cur.fleet.managed_provider_mirrors.insert(
            "fleet_sub".into(),
            vec![
                "https://disk.yandex.ru/i/m1".into(),
                "https://disk.yandex.ru/i/m2".into(),
            ],
        );
        cur.fleet.managed_vkturn_subscriptions = vec!["https://disk.yandex.ru/i/vk1".into()];
        cur.mobile_provider_urls
            .insert("fleet_sub".into(), "https://disk.yandex.ru/i/m1".into());
        cur.vkturn.subscriptions.push(VkTurnSubscription {
            id: "s1".into(),
            url: "https://disk.yandex.ru/i/vk1".into(),
            title: "Fleet VK".into(),
            last_updated: None,
            node_count: 1,
            auto_apply_hashes: true,
        });

        // 1. User tries to unseal -> rejected
        let mut cand = cur.clone();
        cand.fleet.sealed = false;
        assert!(validate_seal_policy(&cur, &cand, ConfigWriteSource::User).is_err());
        assert!(validate_and_sanitize_config(&cur, &mut cand).is_err());

        // 2. FleetManifest allowed to modify fleet
        assert!(validate_seal_policy(&cur, &cand, ConfigWriteSource::FleetManifest).is_ok());

        // 3. User tries to change managed mobile provider URL -> rejected
        let mut cand2 = cur.clone();
        cand2
            .mobile_provider_urls
            .insert("fleet_sub".into(), "https://evil.example/sub".into());
        assert!(validate_seal_policy(&cur, &cand2, ConfigWriteSource::User).is_err());

        // 4. User tries to remove managed vkturn subscription -> rejected
        let mut cand3 = cur.clone();
        cand3.vkturn.subscriptions.clear();
        assert!(validate_seal_policy(&cur, &cand3, ConfigWriteSource::User).is_err());

        // 4b. User tries to tamper with managed_provider_mirrors -> rejected; FleetManifest allowed
        let mut cand_mirrors = cur.clone();
        cand_mirrors.fleet.managed_provider_mirrors.insert(
            "fleet_sub".into(),
            vec!["https://evil.example/mirror".into()],
        );
        assert!(validate_seal_policy(&cur, &cand_mirrors, ConfigWriteSource::User).is_err());
        assert!(validate_seal_policy(&cur, &cand_mirrors, ConfigWriteSource::FleetManifest).is_ok());

        // 5. preserve_sealed_fields keeps fleet (including mirrors) & managed subs during reset / restore
        let mut reset_cfg = AppConfig::default();
        preserve_sealed_fields(&cur, &mut reset_cfg);
        assert!(validate_and_sanitize_config(&cur, &mut reset_cfg).is_ok());
        assert!(reset_cfg.fleet.sealed);
        assert_eq!(
            reset_cfg.fleet.managed_provider_mirrors.get("fleet_sub").cloned(),
            Some(vec![
                "https://disk.yandex.ru/i/m1".to_string(),
                "https://disk.yandex.ru/i/m2".to_string(),
            ])
        );
        assert_eq!(
            reset_cfg.mobile_provider_urls.get("fleet_sub").map(String::as_str),
            Some("https://disk.yandex.ru/i/m1")
        );
        assert_eq!(reset_cfg.vkturn.subscriptions.len(), 1);

        // 6. Legacy config.json without managed_provider_mirrors deserializes cleanly
        let legacy_json = r#"{"enabled":true,"sealed":true,"managed_providers":["p1"]}"#;
        let parsed_legacy: crate::config::FleetConfig = serde_json::from_str(legacy_json).unwrap();
        assert!(parsed_legacy.managed_provider_mirrors.is_empty());
    }

    #[test]
    fn test_vkturn_subscriptions_do_not_corrupt_ru_and_presigned_s3_urls() {
        let yd = reqwest::Url::parse("https://disk.yandex.ru/d/AbCdEf/sub.txt").unwrap();
        let c1 = crate::vkturn::subscriptions::build_candidate_urls(&yd, false);
        assert_eq!(c1.len(), 1);
        assert_eq!(c1[0].as_str(), yd.as_str());

        let s3 = reqwest::Url::parse(
            "https://storage.yandexcloud.net/bucket/vk.json?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Signature=deadbeef",
        )
        .unwrap();
        let c2 = crate::vkturn::subscriptions::build_candidate_urls(&s3, false);
        assert_eq!(c2.len(), 1);
        assert_eq!(c2[0].as_str(), s3.as_str());

        let args = crate::api::servers::subscriptions::build_curl_args();
        let pos = args.iter().position(|a| a == "--max-time").unwrap();
        let max_time: u64 = args[pos + 1].parse().unwrap();
        assert!(max_time <= 8, "curl proxy timeout must be <= 8s, got {max_time}");
    }

    #[test]
    fn test_updater_flash_safe_script_and_versions_and_usb_detection() {
        let script = crate::updater::build_flash_safe_update_script(
            "/opt/sbin/xkeen-route",
            "/tmp/xkeen-route.new",
            "/tmp/xkeen-route.bak",
            "/opt/etc/init.d/S99xkeen-route",
        );
        let sync_pos = script.find("sync\n\nrm -f \"$BIN\"").or_else(|| script.find("sync\r\n\r\nrm -f \"$BIN\""));
        assert!(sync_pos.is_some(), "flash_safe script must sync before rm -f $BIN");
        assert!(
            script.contains("PORT=1001")
                && script.contains("127.0.0.1:$PORT/api/health")
                && script.contains("nc -z 127.0.0.1 \"$PORT\""),
            "flash_safe script must verify HTTP port via PORT=1001"
        );

        assert!(crate::updater::is_newer("1.18.1-beta.4", "1.18.1-beta.3"));
        assert!(crate::updater::is_newer("1.19.0.0", "1.18.1-beta.3"));

        let mounts = "/dev/sda1 /opt ext4 rw,relatime 0 0\n";
        assert!(!crate::system::parse_proc_mounts_is_internal_flash(mounts, "/opt"));
        assert!(crate::system::parse_proc_mounts_is_usb_storage(mounts, "/opt"));

        let log_ram = crate::logger::resolve_log_path(std::path::Path::new("/opt/etc/xkeen-route/config.json"), true);
        assert!(log_ram.to_string_lossy().contains("xkeen-route"));
        assert_eq!(log_ram, crate::system::runtime_tmp_dir().join("xkeen-route.log"));
    }

    #[test]
    fn test_vkturn_fleet_core_override_prevents_embedded_downgrade() {
        use sha2::{Digest, Sha256};

        let dir = std::env::temp_dir().join(format!("xr-fleet-core-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let core_file = dir.join("csqtt-client");
        let fake_bin = b"fleet-newer-csqtt-binary";
        std::fs::write(&core_file, fake_bin).unwrap();
        let sha = hex::encode(Sha256::digest(fake_bin));

        let mgr = crate::vkturn::VkTurnManager::with_core_path(&core_file);
        mgr.set_fleet_core_override("fleet-core-v2".into(), sha.clone());

        assert_eq!(mgr.active_core_tag(), "fleet-core-v2");
        assert_eq!(mgr.expected_core_sha256_for().as_deref(), Some(sha.as_str()));
        assert!(!mgr.core_update_required(), "Fleet-installed core must NOT trigger downgrade");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_fleet_state_save_if_changed_and_client_id() {
        let dir = std::env::temp_dir().join(format!("xr-fleet-state-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let cfg_path = dir.join("config.json");

        let s1 = FleetState::default();
        assert!(!save_state_if_changed(&cfg_path, &s1, &s1).unwrap());
        assert!(!fleet_state_path(&cfg_path).exists());

        let mut s2 = s1.clone();
        s2.last_version = 3;
        assert!(save_state_if_changed(&cfg_path, &s1, &s2).unwrap());
        let loaded = load_state(&cfg_path);
        assert_eq!(loaded.last_version, 3);

        let cid = generate_client_id();
        assert_eq!(cid.len(), 32);

        // Changing ONLY last_checked_at must NOT trigger a flash write
        let mut s2_checked = s2.clone();
        s2_checked.last_checked_at = 1_700_000_999;
        assert!(
            !save_state_if_changed(&cfg_path, &s2, &s2_checked).unwrap(),
            "last_checked_at-only change must not rewrite fleet_state.json"
        );
        assert!(cid.chars().all(|c| c.is_ascii_hexdigit()));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn regression_bug_189_load_state_corrupt_json_preserves_backup() {
        let dir = std::env::temp_dir().join(format!("xr-fleet-corrupt-{}", crate::auth::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");
        let state_path = fleet_state_path(&cfg_path);
        std::fs::write(&state_path, "{broken-json").unwrap();

        let loaded = load_state(&cfg_path);
        assert_eq!(loaded, FleetState::default());
        let corrupt = state_path.with_extension("json.corrupt");
        assert!(corrupt.is_file(), "corrupt fleet_state.json must be backed up to .corrupt");
        assert_eq!(std::fs::read_to_string(&corrupt).unwrap(), "{broken-json");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
