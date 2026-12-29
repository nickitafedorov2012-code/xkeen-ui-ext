//! Фоновый агент Fleet с джиттером, защитой от параллельного запуска и обходом зеркал RU-облака.

use serde::Serialize;
use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::Mutex;

use crate::fleet::apply::{apply_manifest, ApplyReport};
use crate::fleet::manifest::{
    verify_and_parse_manifest_typed, ManifestVerifyError, VerifiedManifest, MAX_MANIFEST_BYTES,
};
use crate::fleet::{current_unix_secs, ensure_client_id, load_state, save_state_if_changed};
use crate::AppState;

/// Максимум URL манифеста, опрашиваемых за один цикл агента.
pub const MAX_URLS_PER_CYCLE: usize = 6;
/// Начальная задержка после старта панели (минимум 30 с, максимум 300 с).
pub const STARTUP_DELAY_MIN_SECS: u64 = 30;
pub const STARTUP_DELAY_MAX_SECS: u64 = 300;

static CHECK_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn check_lock() -> &'static Mutex<()> {
    CHECK_LOCK.get_or_init(|| Mutex::new(()))
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckResult {
    pub checked: bool,
    pub applied: bool,
    pub noop: bool,
    pub manifest_version: u64,
    pub ota_actions: Vec<String>,
    pub message: String,
}

/// Вычисляет случайную задержку опроса в секундах в границах `[min_minutes*60, max_minutes*60]`.
pub fn compute_jitter_secs(min_minutes: u32, max_minutes: u32, random_u64: u64) -> u64 {
    let min_s = u64::from(min_minutes.max(1)) * 60;
    let max_s = u64::from(max_minutes.max(min_minutes.max(1))) * 60;
    if max_s <= min_s {
        return min_s;
    }
    let span = max_s - min_s + 1;
    min_s + (random_u64 % span)
}

/// Вычисляет стартовую задержку в границах `30..=300` секунд.
pub fn compute_startup_delay_secs(random_u64: u64) -> u64 {
    let span = STARTUP_DELAY_MAX_SECS - STARTUP_DELAY_MIN_SECS + 1;
    STARTUP_DELAY_MIN_SECS + (random_u64 % span)
}

fn random_u64_entropy() -> u64 {
    use ring::rand::{SecureRandom, SystemRandom};
    let rng = SystemRandom::new();
    let mut b = [0u8; 8];
    if rng.fill(&mut b).is_ok() {
        u64::from_le_bytes(b)
    } else {
        current_unix_secs().wrapping_mul(6364136223846793005).wrapping_add(1)
    }
}

/// Собирает до `MAX_URLS_PER_CYCLE` уникальных URL манифеста (`mirrors` + `manifest_urls`).
pub fn collect_candidate_manifest_urls(mirrors: &[String], config_urls: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for u in mirrors.iter().chain(config_urls.iter()) {
        let trimmed = u.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
            out.push(trimmed.to_string());
            if out.len() >= MAX_URLS_PER_CYCLE {
                break;
            }
        }
    }
    out
}

enum MirrorPollOutcome {
    Updated(Box<VerifiedManifest>),
    AlreadyCurrent,
    Failed(String),
}

async fn poll_manifest_mirrors_with<F, Fut>(
    urls: &[String],
    trusted_keys: &std::collections::BTreeMap<String, String>,
    last_version: u64,
    last_issued_at: u64,
    now_epoch: u64,
    agent_version: &str,
    mut fetch_fn: F,
) -> MirrorPollOutcome
where
    F: FnMut(&str) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<u8>, String>>,
{
    let mut last_err = "Ни один URL манифеста не ответил".to_string();
    let mut saw_current = false;

    for url in urls {
        match fetch_fn(url).await {
            Ok(raw) => {
                match verify_and_parse_manifest_typed(
                    &raw,
                    trusted_keys,
                    last_version,
                    last_issued_at,
                    now_epoch,
                    agent_version,
                ) {
                    Ok(v) => return MirrorPollOutcome::Updated(Box::new(v)),
                    Err(ManifestVerifyError::AlreadyCurrent(_)) => {
                        // Не обрываем цикл: следующее зеркало может уже содержать более новую версию v > last_version (BUG-045).
                        saw_current = true;
                    }
                    Err(e) => {
                        crate::log_w!("[Fleet] Отклонён манифест из {url}: {e}");
                        last_err = e.to_string();
                    }
                }
            }
            Err(e) => {
                crate::log_w!("[Fleet] Ошибка загрузки {url}: {e}");
                last_err = e;
            }
        }
    }

    if saw_current {
        MirrorPollOutcome::AlreadyCurrent
    } else {
        MirrorPollOutcome::Failed(last_err)
    }
}

/// Запускает немедленную проверку и применение манифеста Fleet (защищено мьютексом от параллельного запуска).
pub async fn check_now(state: &AppState, reason: &str) -> Result<CheckResult, String> {
    let Ok(_guard) = check_lock().try_lock() else {
        return Err("Проверка обновлений парка уже выполняется".into());
    };

    let cfg = state.cfg_snapshot().await;
    if !cfg.fleet.enabled && reason != "manual" {
        return Ok(CheckResult {
            checked: false,
            applied: false,
            noop: true,
            manifest_version: load_state(&state.config_path).last_version,
            ota_actions: vec![],
            message: "Fleet-агент отключён".into(),
        });
    }

    let client_id = ensure_client_id(state).await;
    let prev_state = load_state(&state.config_path);
    let mut next_state = prev_state.clone();
    next_state.last_checked_at = current_unix_secs();

    let urls = collect_candidate_manifest_urls(&prev_state.mirrors, &cfg.fleet.manifest_urls);
    if urls.is_empty() {
        let msg = "Не заданы URL манифеста Fleet".to_string();
        next_state.last_error = Some(msg.clone());
        let _ = save_state_if_changed(&state.config_path, &prev_state, &next_state);
        return Err(msg);
    }

    let wan = match crate::ru_cloud::discover_direct_wan(state).await {
        Ok(w) => w,
        Err(e) => {
            next_state.last_error = Some(e.clone());
            let _ = save_state_if_changed(&state.config_path, &prev_state, &next_state);
            return Err(e);
        }
    };

    crate::log_i!(
        "[Fleet] Проверка ({reason}) через WAN {} ({}) DNS {:?}",
        wan.iface,
        wan.src_ip,
        wan.dns
    );

    let verified = match poll_manifest_mirrors_with(
        &urls,
        &cfg.fleet.trusted_keys,
        prev_state.last_version,
        prev_state.last_issued_at,
        current_unix_secs(),
        crate::VERSION,
        |url| {
            let wan_ref = &wan;
            let url_owned = url.to_string();
            async move { crate::ru_cloud::fetch_bytes(wan_ref, &url_owned, MAX_MANIFEST_BYTES).await }
        },
    )
    .await
    {
        MirrorPollOutcome::Updated(v) => *v,
        MirrorPollOutcome::AlreadyCurrent => {
            next_state.last_ok_at = current_unix_secs();
            next_state.last_error = None;
            let _ = save_state_if_changed(&state.config_path, &prev_state, &next_state);
            return Ok(CheckResult {
                checked: true,
                applied: false,
                noop: true,
                manifest_version: prev_state.last_version,
                ota_actions: vec![],
                message: format!("Манифест v{} уже актуален", prev_state.last_version),
            });
        }
        MirrorPollOutcome::Failed(last_err) => {
            next_state.last_error = Some(last_err.clone());
            let _ = save_state_if_changed(&state.config_path, &prev_state, &next_state);
            return Err(last_err);
        }
    };

    let report: ApplyReport = match apply_manifest(state, &verified, &client_id, &mut next_state).await {
        Ok(r) => r,
        Err(e) => {
            let mut err_state = prev_state.clone();
            err_state.last_checked_at = next_state.last_checked_at;
            err_state.last_error = Some(e.clone());
            let _ = save_state_if_changed(&state.config_path, &prev_state, &err_state);
            return Err(e);
        }
    };

    // Атомарно сохраняем fleet_state.json сразу после apply_manifest (до подписок и OTA)
    let _ = save_state_if_changed(&state.config_path, &prev_state, &next_state);

    // Обновление подписок после применения манифеста
    let _ = crate::api::servers::subscriptions::refresh_all_mobile_subs(state).await;
    let _ = crate::vkturn::subscriptions::refresh_all(state).await;

    // OTA-обновление бинарников (если указаны в манифесте); каждый шаг сам синхронизирует fleet_state.json
    let ota_actions = crate::fleet::ota::process_manifest_binaries(
        state,
        &wan,
        &verified.manifest.binaries,
        &mut next_state,
    )
    .await;

    let disk_state = load_state(&state.config_path);
    let _ = save_state_if_changed(&state.config_path, &disk_state, &next_state);

    let msg = if report.noop && ota_actions.is_empty() {
        format!("Манифест v{} проверен: изменений нет", report.manifest_version)
    } else {
        format!(
            "Применён манифест v{} (изменено: {:?}, OTA: {:?})",
            report.manifest_version, report.changed_sections, ota_actions
        )
    };
    crate::log_i!("[Fleet] {msg}");

    Ok(CheckResult {
        checked: true,
        applied: !report.noop || !ota_actions.is_empty(),
        noop: report.noop && ota_actions.is_empty(),
        manifest_version: report.manifest_version,
        ota_actions,
        message: msg,
    })
}

/// Запускает фоновый цикл Fleet-агента с джиттером.
pub fn spawn(state: AppState) {
    tokio::spawn(async move {
        let startup_delay = compute_startup_delay_secs(random_u64_entropy());
        crate::log_i!("[Fleet] Фоновый агент запущен, первая проверка через {startup_delay} с");
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(startup_delay)) => {}
            _ = crate::shutdown::global().cancelled() => return,
        }

        loop {
            if crate::shutdown::global().is_cancelled() {
                break;
            }
            let cfg = state.cfg_snapshot().await;
            if cfg.fleet.enabled {
                if let Err(e) = check_now(&state, "scheduled").await {
                    crate::log_w!("[Fleet] Плановая проверка завершилась ошибкой: {e}");
                }
            }

            let st = load_state(&state.config_path);
            let wait_secs = compute_jitter_secs(
                st.poll_min_minutes.max(1),
                st.poll_max_minutes.max(st.poll_min_minutes.max(1)),
                random_u64_entropy(),
            );
            crate::log_i!("[Fleet] Следующая плановая проверка через {wait_secs} с");
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(wait_secs)) => {}
                _ = crate::shutdown::global().cancelled() => break,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_jitter_bounds_and_url_limit() {
        for seed in 0..50u64 {
            let s = compute_jitter_secs(15, 30, seed * 7919);
            assert!((900..=1800).contains(&s), "jitter {s} out of [900, 1800]");

            let d = compute_startup_delay_secs(seed * 104729);
            assert!(
                (STARTUP_DELAY_MIN_SECS..=STARTUP_DELAY_MAX_SECS).contains(&d),
                "startup delay {d} out of [30, 300]"
            );
        }

        let mirrors: Vec<String> = (0..5)
            .map(|i| format!("https://disk.yandex.ru/i/m{i}"))
            .collect();
        let cfg_urls: Vec<String> = (3..10)
            .map(|i| format!("https://disk.yandex.ru/i/m{i}"))
            .collect();
        let combined = collect_candidate_manifest_urls(&mirrors, &cfg_urls);
        assert_eq!(combined.len(), MAX_URLS_PER_CYCLE);
    }

    #[tokio::test]
    async fn regression_bug_045_stale_current_mirror_does_not_short_circuit_newer_mirror() {
        use base64::Engine;
        use ring::rand::SystemRandom;
        use ring::signature::{Ed25519KeyPair, KeyPair};
        use std::collections::BTreeMap;

        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let b64 = base64::engine::general_purpose::STANDARD;
        let mut keys = BTreeMap::new();
        keys.insert("k1".into(), b64.encode(kp.public_key().as_ref()));

        let make_env = |ver: u64| -> Vec<u8> {
            let payload = serde_json::to_vec(&serde_json::json!({
                "schema": 1,
                "fleet_id": "test",
                "manifest_version": ver,
                "issued_at": 1_765_000_000u64,
                "expires_at": 1_900_000_000u64,
                "min_agent_version": "1.18.1-beta.3",
                "defaults": {}
            }))
            .unwrap();
            let mut msg = Vec::with_capacity(
                crate::fleet::manifest::SIGNATURE_DOMAIN_PREFIX.len() + payload.len(),
            );
            msg.extend_from_slice(crate::fleet::manifest::SIGNATURE_DOMAIN_PREFIX);
            msg.extend_from_slice(&payload);
            let sig = kp.sign(&msg);
            serde_json::to_vec(&crate::fleet::manifest::FleetEnvelope {
                format: crate::fleet::manifest::ENVELOPE_FORMAT.into(),
                key_id: "k1".into(),
                payload: b64.encode(&payload),
                sig: b64.encode(sig.as_ref()),
            })
            .unwrap()
        };

        let env_v5 = make_env(5);
        let env_v6 = make_env(6);
        let urls = vec![
            "https://disk.yandex.ru/i/m1".to_string(),
            "https://disk.yandex.ru/i/m2".to_string(),
        ];

        // Mirror 1 returns v5 (current), Mirror 2 returns v6 (newer) -> MUST pick v6!
        let out = poll_manifest_mirrors_with(
            &urls,
            &keys,
            5,
            1_764_900_000,
            1_765_500_000,
            "v1.18.1-beta.4",
            |u| {
                let bytes = if u.ends_with("m1") {
                    env_v5.clone()
                } else {
                    env_v6.clone()
                };
                async move { Ok(bytes) }
            },
        )
        .await;

        match out {
            MirrorPollOutcome::Updated(v) => assert_eq!(v.manifest.manifest_version, 6),
            _ => panic!("expected Updated(v6) when mirror2 has newer manifest"),
        }

        // If all mirrors return v5 -> AlreadyCurrent
        let out_noop = poll_manifest_mirrors_with(
            &urls,
            &keys,
            5,
            1_764_900_000,
            1_765_500_000,
            "v1.18.1-beta.4",
            |_| {
                let bytes = env_v5.clone();
                async move { Ok(bytes) }
            },
        )
        .await;
        assert!(matches!(out_noop, MirrorPollOutcome::AlreadyCurrent));
    }
}
