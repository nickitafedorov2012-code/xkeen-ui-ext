//! Фоновый агент Fleet с джиттером, защитой от параллельного запуска и обходом зеркал RU-облака.

use serde::Serialize;
use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::Mutex;

use crate::fleet::apply::{apply_manifest, ApplyReport};
use crate::fleet::manifest::{verify_and_parse_manifest, MAX_MANIFEST_BYTES};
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

    let mut last_err = "Ни один URL манифеста не ответил".to_string();
    let mut verified_opt = None;

    for url in &urls {
        match crate::ru_cloud::fetch_bytes(&wan, url, MAX_MANIFEST_BYTES).await {
            Ok(raw) => {
                match verify_and_parse_manifest(
                    &raw,
                    &cfg.fleet.trusted_keys,
                    prev_state.last_version,
                    prev_state.last_issued_at,
                    current_unix_secs(),
                    crate::VERSION,
                ) {
                    Ok(v) => {
                        verified_opt = Some(v);
                        break;
                    }
                    Err(e) => {
                        // Если версия совпадает с уже применённой и подпись валидна — это не ошибка, а актуальное состояние
                        if e.contains("Replay-защита") && prev_state.last_version > 0 {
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
                        crate::log_w!("[Fleet] Отклонён манифест из {url}: {e}");
                        last_err = e;
                    }
                }
            }
            Err(e) => {
                crate::log_w!("[Fleet] Ошибка загрузки {url} через WAN {}: {e}", wan.iface);
                last_err = e;
            }
        }
    }

    let Some(verified) = verified_opt else {
        next_state.last_error = Some(last_err.clone());
        let _ = save_state_if_changed(&state.config_path, &prev_state, &next_state);
        return Err(last_err);
    };

    let report: ApplyReport = match apply_manifest(state, &verified, &client_id, &mut next_state).await {
        Ok(r) => r,
        Err(e) => {
            next_state.last_error = Some(e.clone());
            let _ = save_state_if_changed(&state.config_path, &prev_state, &next_state);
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
}
