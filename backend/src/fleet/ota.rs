//! Потоковый OTA-стейджинг и выбор бинарников для `xkeen-route` и `csqtt-client` (INV-4).

use std::future::Future;
use std::path::{Path, PathBuf};

use crate::fleet::manifest::{BinaryComponent, BinaryEntry, MAX_BINARY_BYTES};
use crate::fleet::{load_state, save_state_if_changed, AppliedBinary, FleetState};
use crate::ru_cloud::{self, DirectWan};
use crate::AppState;

#[cfg(target_os = "linux")]
const FREE_SPACE_HEADROOM_BYTES: u64 = 4 * 1024 * 1024;
const MAX_BINARY_URLS_PER_ATTEMPT: usize = 4;

/// Подбирает запись бинарника из манифеста под текущую архитектуру и редакцию (`full`/`lite`).
pub fn select_binary_entry<'a>(
    binaries: &'a [BinaryEntry],
    component: BinaryComponent,
    arch: &str,
    variant: &str,
) -> Option<&'a BinaryEntry> {
    binaries.iter().find(|b| {
        b.component == component
            && b.arch.eq_ignore_ascii_case(arch)
            && b.variant.eq_ignore_ascii_case(variant)
    })
}

/// Проверяет, что в каталоге достаточно свободного места (`required_bytes + 4 МБ`).
pub fn check_free_space(dir: &Path, required_bytes: u64) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        use std::ffi::CString;
        let check_dir = if dir.exists() {
            dir.to_path_buf()
        } else {
            dir.parent().unwrap_or_else(|| Path::new("/tmp")).to_path_buf()
        };
        let c_path = CString::new(check_dir.to_string_lossy().as_bytes())
            .map_err(|_| "Некорректный путь каталога staging".to_string())?;
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut st) };
        if rc == 0 {
            let avail = (st.f_bavail as u64).saturating_mul(st.f_frsize as u64);
            let needed = required_bytes.saturating_add(FREE_SPACE_HEADROOM_BYTES);
            if avail < needed {
                return Err(format!(
                    "Недостаточно свободного места в {}: доступно {} МБ, требуется {} МБ",
                    check_dir.display(),
                    avail / (1024 * 1024),
                    needed / (1024 * 1024)
                ));
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (dir, required_bytes);
    }
    Ok(())
}

/// Выбирает каталог для staging: `/opt/var/xkeen-route/staging` при наличии места (и не `flash_safe`),
/// иначе `runtime_tmp_dir()/fleet-staging`.
pub fn choose_staging_dir(required_bytes: u64) -> PathBuf {
    if !crate::system::is_flash_safe_mode() {
        let opt_dir = PathBuf::from("/opt/var/xkeen-route/staging");
        if Path::new("/opt").exists() && check_free_space(&opt_dir, required_bytes).is_ok() {
            return opt_dir;
        }
    }
    crate::system::runtime_tmp_dir().join("fleet-staging")
}

/// Потоково скачивает бинарник из RU-облака в `dest_dir` с проверкой свободного места, размера и SHA-256.
pub async fn stage_binary(
    _state: &AppState,
    wan: &DirectWan,
    entry: &BinaryEntry,
    dest_dir: &Path,
) -> Result<PathBuf, String> {
    if entry.size == 0 || entry.size > MAX_BINARY_BYTES {
        return Err(format!(
            "Недопустимый размер бинарника {}: {} байт",
            entry.version, entry.size
        ));
    }
    check_free_space(dest_dir, entry.size)?;
    tokio::fs::create_dir_all(dest_dir)
        .await
        .map_err(|e| format!("Не удалось создать staging-каталог {}: {e}", dest_dir.display()))?;

    let prefix = match entry.component {
        BinaryComponent::XkeenRoute => "xkeen-route",
        BinaryComponent::CsqttClient => "csqtt-client",
    };
    let dest = dest_dir.join(format!("{prefix}-{}.staged", crate::auth::random_hex(6)));

    let mut last_err = "Не указаны URL для скачивания бинарника".to_string();
    for url in entry.urls.iter().take(MAX_BINARY_URLS_PER_ATTEMPT) {
        match ru_cloud::fetch_to_file(
            wan,
            url,
            &dest,
            MAX_BINARY_BYTES,
            &entry.sha256,
            entry.size,
        )
        .await
        {
            Ok(_) => return Ok(dest),
            Err(e) => {
                let _ = tokio::fs::remove_file(&dest).await;
                last_err = e;
            }
        }
    }

    Err(format!(
        "Не удалось скачать бинарник {prefix} {}: {last_err}",
        entry.version
    ))
}

/// Записывает `applied_binaries["xkeen_route"]` в `fleet_state.json` (с `sync_all`) СТРОГО ДО вызова
/// `installer`, который запускает асинхронный рестарт процесса; откатывает запись только при синхронном `Err`.
pub(crate) async fn apply_xkeen_route_ota_with_installer<F, Fut>(
    config_path: &Path,
    staged_path: &Path,
    entry: &BinaryEntry,
    fleet_state: &mut FleetState,
    installer: F,
) -> Result<(), String>
where
    F: FnOnce(PathBuf, String) -> Fut,
    Fut: Future<Output = Result<(), String>>,
{
    let prev_entry = fleet_state.applied_binaries.get("xkeen_route").cloned();
    let before_pre_save = fleet_state.clone();
    fleet_state.applied_binaries.insert(
        "xkeen_route".to_string(),
        AppliedBinary {
            version: entry.version.clone(),
            core_tag: None,
            sha256: entry.sha256.to_ascii_lowercase(),
        },
    );
    save_state_if_changed(config_path, &before_pre_save, fleet_state)?;

    let res = installer(staged_path.to_path_buf(), entry.version.clone()).await;
    if res.is_err() || !crate::system::is_flash_safe_mode() {
        let _ = tokio::fs::remove_file(staged_path).await;
    }

    match res {
        Ok(()) => Ok(()),
        Err(e) => {
            match prev_entry {
                Some(old) => {
                    fleet_state
                        .applied_binaries
                        .insert("xkeen_route".to_string(), old);
                }
                None => {
                    fleet_state.applied_binaries.remove("xkeen_route");
                }
            }
            let disk_before_rb = load_state(config_path);
            let _ = save_state_if_changed(config_path, &disk_before_rb, fleet_state);
            Err(e)
        }
    }
}

/// Определяет, требуется ли установка `csqtt-client` из манифеста (BUG-189):
/// помимо записи в `fleet_state.applied_binaries` сверяет фактический файл ядра на диске.
pub(crate) async fn should_apply_csqtt_ota(
    vkturn: &crate::vkturn::VkTurnManager,
    fleet_state: &FleetState,
    entry: &BinaryEntry,
) -> bool {
    let recorded_match = fleet_state
        .applied_binaries
        .get("csqtt_client")
        .is_some_and(|a| a.sha256.eq_ignore_ascii_case(&entry.sha256));
    if !recorded_match {
        return true;
    }
    !vkturn.core_file_matches_sha256_async(&entry.sha256).await
}

/// Применяет подходящие OTA-бинарники из манифеста (`csqtt-client` и `xkeen-route`).
/// На MIPS/не-ARM64 компонент `csqtt-client` молча пропускается без ошибки.
pub async fn process_manifest_binaries(
    state: &AppState,
    wan: &DirectWan,
    binaries: &[BinaryEntry],
    fleet_state: &mut FleetState,
) -> Vec<String> {
    let mut actions = Vec::new();
    let arch = crate::updater::current_arch();
    let variant = crate::system::edition_name();

    // 1. Ядро csqtt-client (только ARM64; на MIPS — тихий пропуск без ошибки)
    if crate::vkturn::is_core_arch_supported(arch) {
        if let Some(entry) = select_binary_entry(binaries, BinaryComponent::CsqttClient, arch, variant) {
            if should_apply_csqtt_ota(&state.vkturn, fleet_state, entry).await {
                let tag = entry
                    .core_tag
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| entry.version.clone());
                let staging_dir = choose_staging_dir(entry.size);
                match stage_binary(state, wan, entry, &staging_dir).await {
                    Ok(staged_path) => {
                        let res = crate::vkturn::health::install_core_from_staged(
                            state,
                            &staged_path,
                            &tag,
                            &entry.sha256,
                        )
                        .await;
                        let _ = tokio::fs::remove_file(&staged_path).await;
                        match res {
                            Ok(msg) => {
                                crate::log_i!("[Fleet OTA] {msg}");
                                let before_save = fleet_state.clone();
                                fleet_state.applied_binaries.insert(
                                    "csqtt_client".to_string(),
                                    AppliedBinary {
                                        version: entry.version.clone(),
                                        core_tag: Some(tag),
                                        sha256: entry.sha256.to_ascii_lowercase(),
                                    },
                                );
                                let _ = save_state_if_changed(
                                    &state.config_path,
                                    &before_save,
                                    fleet_state,
                                );
                                actions.push(format!("csqtt-client:{}", entry.version));
                            }
                            Err(e) => {
                                crate::log_w!("[Fleet OTA] Ошибка установки csqtt-client: {e}");
                            }
                        }
                    }
                    Err(e) => {
                        crate::log_w!("[Fleet OTA] Ошибка загрузки csqtt-client: {e}");
                    }
                }
            }
        }
    }

    // 2. Бинарник самой панели xkeen-route (только если версия строго новее)
    if let Some(entry) = select_binary_entry(binaries, BinaryComponent::XkeenRoute, arch, variant) {
        let already = fleet_state
            .applied_binaries
            .get("xkeen_route")
            .is_some_and(|a| a.sha256.eq_ignore_ascii_case(&entry.sha256));
        if !already && crate::updater::is_newer(&entry.version, crate::VERSION) {
            let staging_dir = choose_staging_dir(entry.size);
            match stage_binary(state, wan, entry, &staging_dir).await {
                Ok(staged_path) => {
                    let st_ref = state;
                    match apply_xkeen_route_ota_with_installer(
                        &state.config_path,
                        &staged_path,
                        entry,
                        fleet_state,
                        |p, ver| async move {
                            crate::updater::install_from_staged(st_ref, &p, &ver).await
                        },
                    )
                    .await
                    {
                        Ok(()) => {
                            actions.push(format!("xkeen-route:{}", entry.version));
                        }
                        Err(e) => {
                            crate::log_w!("[Fleet OTA] Ошибка установки xkeen-route: {e}");
                        }
                    }
                }
                Err(e) => {
                    crate::log_w!("[Fleet OTA] Ошибка загрузки xkeen-route: {e}");
                }
            }
        }
    }

    actions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_select_binary_entry_and_mips_skip() {
        let bins = vec![
            BinaryEntry {
                component: BinaryComponent::CsqttClient,
                version: "2.0.0".into(),
                core_tag: Some("v2.0.0-fleet".into()),
                arch: "aarch64".into(),
                variant: "full".into(),
                size: 1024,
                sha256: "a".repeat(64),
                urls: vec!["https://disk.yandex.ru/i/abc".into()],
            },
            BinaryEntry {
                component: BinaryComponent::XkeenRoute,
                version: "1.18.1-beta.4".into(),
                core_tag: None,
                arch: "mipsel".into(),
                variant: "lite".into(),
                size: 2048,
                sha256: "b".repeat(64),
                urls: vec!["https://disk.yandex.ru/i/def".into()],
            },
        ];

        assert!(select_binary_entry(&bins, BinaryComponent::CsqttClient, "aarch64", "full").is_some());
        assert!(select_binary_entry(&bins, BinaryComponent::CsqttClient, "mipsel", "full").is_none());
        assert!(!crate::vkturn::is_core_arch_supported("mipsel"));
        assert!(select_binary_entry(&bins, BinaryComponent::XkeenRoute, "mipsel", "lite").is_some());
    }

    #[tokio::test]
    async fn test_xkeen_route_ota_persists_fleet_state_before_restart_and_rolls_back_on_sync_err() {
        let dir = std::env::temp_dir().join(format!("xr-ota-state-{}", crate::auth::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");
        let staged = dir.join("xkeen-route.staged");
        std::fs::write(&staged, b"dummy").unwrap();

        let entry = BinaryEntry {
            component: BinaryComponent::XkeenRoute,
            version: "1.19.0.0".into(),
            core_tag: None,
            arch: "aarch64".into(),
            variant: "full".into(),
            size: 5,
            sha256: "c".repeat(64),
            urls: vec!["https://disk.yandex.ru/i/bin".into()],
        };

        // 1. Success path: fleet_state.json already contains xkeen_route INSIDE installer closure
        let mut fs_ok = FleetState::default();
        let cfg_path_chk = cfg_path.clone();
        apply_xkeen_route_ota_with_installer(
            &cfg_path,
            &staged,
            &entry,
            &mut fs_ok,
            |_p, _ver| {
                let on_disk = load_state(&cfg_path_chk);
                async move {
                    assert_eq!(
                        on_disk.applied_binaries.get("xkeen_route").map(|b| b.version.as_str()),
                        Some("1.19.0.0"),
                        "fleet_state.json must be synced BEFORE install_from_staged spawns restart"
                    );
                    Ok(())
                }
            },
        )
        .await
        .unwrap();
        assert_eq!(
            load_state(&cfg_path).applied_binaries.get("xkeen_route").map(|b| b.version.as_str()),
            Some("1.19.0.0")
        );

        // 2. Synchronous Err path: rolls back applied_binaries["xkeen_route"] on disk and in memory
        let staged2 = dir.join("xkeen-route-2.staged");
        std::fs::write(&staged2, b"dummy2").unwrap();
        let mut entry2 = entry.clone();
        entry2.version = "1.20.0.0".into();
        entry2.sha256 = "d".repeat(64);

        let err = apply_xkeen_route_ota_with_installer(
            &cfg_path,
            &staged2,
            &entry2,
            &mut fs_ok,
            |_p, _ver| async move { Err("sync install failure".into()) },
        )
        .await;
        assert!(err.is_err());
        assert_eq!(
            load_state(&cfg_path).applied_binaries.get("xkeen_route").map(|b| b.version.as_str()),
            Some("1.19.0.0"),
            "sync Err must roll back fleet_state.json to previous applied_binaries"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn regression_bug_189_csqtt_ota_reinstalls_when_binary_missing_or_tampered() {
        use sha2::{Digest, Sha256};

        let dir = std::env::temp_dir().join(format!("xr-ota-csqtt-{}", crate::auth::random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let core_path = dir.join("csqtt-client");
        let payload = b"expected-csqtt-binary-v2";
        let sha = hex::encode(Sha256::digest(payload));

        let entry = BinaryEntry {
            component: BinaryComponent::CsqttClient,
            version: "2.1.0".into(),
            core_tag: Some("v2.1.0".into()),
            arch: "aarch64".into(),
            variant: "full".into(),
            size: payload.len() as u64,
            sha256: sha.clone(),
            urls: vec!["https://disk.yandex.ru/i/core".into()],
        };
        let mut fs = FleetState::default();
        fs.applied_binaries.insert(
            "csqtt_client".into(),
            AppliedBinary {
                version: "2.1.0".into(),
                core_tag: Some("v2.1.0".into()),
                sha256: sha.clone(),
            },
        );
        let mgr = crate::vkturn::VkTurnManager::with_core_path(&core_path);
        mgr.set_fleet_core_override("v2.1.0".into(), sha.clone());

        // 1. Бинарник удалён с диска, хотя в applied_binaries SHA совпадает -> нужно переустановить
        assert!(
            should_apply_csqtt_ota(&mgr, &fs, &entry).await,
            "missing core binary on disk must trigger Fleet OTA reinstall"
        );

        // 2. На диске чужой/подменённый файл -> нужно переустановить
        std::fs::write(&core_path, b"corrupted-binary").unwrap();
        assert!(
            should_apply_csqtt_ota(&mgr, &fs, &entry).await,
            "tampered core binary on disk must trigger Fleet OTA reinstall"
        );

        // 3. На диске правильный бинарник с совпадающим SHA -> пропуск
        std::fs::write(&core_path, payload).unwrap();
        assert!(
            !should_apply_csqtt_ota(&mgr, &fs, &entry).await,
            "matching core binary on disk must skip reinstall"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
