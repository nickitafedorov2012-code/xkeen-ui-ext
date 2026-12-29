//! HTTP API подсистемы Zero-Visit Fleet Control Plane.

use axum::extract::State;
use axum::response::{Json, Response};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;
use portable_atomic::{AtomicU64, Ordering};

use crate::api::{api_err, api_ok};
use crate::fleet::{current_unix_secs, ensure_client_id, load_state};
use crate::transaction::ConfigTx;
use crate::AppState;

const MANUAL_CHECK_COOLDOWN_SECS: u64 = 60;
static LAST_MANUAL_CHECK_EPOCH: AtomicU64 = AtomicU64::new(0);

/// Проверяет rate-limit ручной проверки (1 раз в 60 секунд).
pub fn try_acquire_manual_check_slot(now_epoch: u64) -> Result<(), u64> {
    let mut prev = LAST_MANUAL_CHECK_EPOCH.load(Ordering::SeqCst);
    loop {
        if prev > 0 && now_epoch < prev.saturating_add(MANUAL_CHECK_COOLDOWN_SECS) {
            let wait = prev.saturating_add(MANUAL_CHECK_COOLDOWN_SECS) - now_epoch;
            return Err(wait);
        }
        match LAST_MANUAL_CHECK_EPOCH.compare_exchange(
            prev,
            now_epoch,
            Ordering::SeqCst,
            Ordering::SeqCst,
        ) {
            Ok(_) => return Ok(()),
            Err(actual) => prev = actual,
        }
    }
}

/// GET /api/fleet/status
pub async fn get_fleet_status(State(state): State<AppState>) -> Response {
    let client_id = ensure_client_id(&state).await;
    let cfg = state.cfg_snapshot().await;
    let st = load_state(&state.config_path);

    let trusted_key_ids: Vec<String> = cfg.fleet.trusted_keys.keys().cloned().collect();
    api_ok(json!({
        "enabled": cfg.fleet.enabled,
        "sealed": cfg.fleet.sealed,
        "managed_usb_profile": cfg.fleet.managed_usb_profile,
        "client_id": client_id,
        "manifest_urls": cfg.fleet.manifest_urls,
        "trusted_key_ids": trusted_key_ids,
        "managed_providers": cfg.fleet.managed_providers,
        "last_version": st.last_version,
        "last_ok_at": st.last_ok_at,
        "last_checked_at": st.last_checked_at,
        "last_error": st.last_error,
        "client_status": st.client_status,
        "client_message": st.client_message,
        "support_phone": st.support_phone,
        "applied_binaries": st.applied_binaries,
        "bad_versions": st.bad_versions,
        "poll_min_minutes": st.poll_min_minutes,
        "poll_max_minutes": st.poll_max_minutes,
    }))
}

/// POST /api/fleet/check — ручной запуск проверки обновлений маршрутов (rate-limit 1 раз в 60 с).
pub async fn post_fleet_check(State(state): State<AppState>) -> Response {
    let now = current_unix_secs();
    if let Err(wait) = try_acquire_manual_check_slot(now) {
        return api_err(format!(
            "Повторная проверка доступна через {wait} с (ограничение: 1 раз в 60 с)"
        ));
    }
    match crate::fleet::agent::check_now(&state, "manual").await {
        Ok(res) => api_ok(json!({
            "checked": res.checked,
            "applied": res.applied,
            "noop": res.noop,
            "manifest_version": res.manifest_version,
            "ota_actions": res.ota_actions,
            "message": res.message,
        })),
        Err(e) => api_err(e),
    }
}

#[derive(Debug, Deserialize)]
pub struct FleetSettingsReq {
    pub enabled: Option<bool>,
    pub manifest_urls: Option<Vec<String>>,
    pub trusted_keys: Option<BTreeMap<String, String>>,
    pub sealed: Option<bool>,
    pub managed_usb_profile: Option<bool>,
}

/// POST /api/fleet/settings — изменение настроек Fleet (отказ при `fleet.sealed = true`).
pub async fn post_fleet_settings(
    State(state): State<AppState>,
    Json(body): Json<FleetSettingsReq>,
) -> Response {
    let mut tx = match ConfigTx::begin(&state).await {
        Ok(t) => t,
        Err(e) => return api_err(e),
    };
    if tx.config().fleet.sealed {
        return api_err(
            "Настройки парка опломбированы (fleet.sealed = true) и доступны только для чтения",
        );
    }

    if let Some(urls) = body.manifest_urls {
        for u in &urls {
            if let Err(e) = crate::ru_cloud::validate_ru_cloud_https_url(u) {
                return api_err(format!("Недопустимый URL манифеста ({u}): {e}"));
            }
        }
        tx.config_mut().fleet.manifest_urls = urls;
    }
    if let Some(en) = body.enabled {
        tx.config_mut().fleet.enabled = en;
    }
    if let Some(keys) = body.trusted_keys {
        tx.config_mut().fleet.trusted_keys = keys;
    }
    if let Some(sealed) = body.sealed {
        tx.config_mut().fleet.sealed = sealed;
    }
    if let Some(usb_prof) = body.managed_usb_profile {
        tx.config_mut().fleet.managed_usb_profile = usb_prof;
    }

    if let Err(e) = tx.commit_without_reload().await {
        return api_err(e);
    }
    api_ok(json!({ "saved": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_manual_check_rate_limit() {
        LAST_MANUAL_CHECK_EPOCH.store(0, Ordering::Relaxed);
        assert!(try_acquire_manual_check_slot(1_000).is_ok());
        assert!(try_acquire_manual_check_slot(1_020).is_err());
        assert!(try_acquire_manual_check_slot(1_060).is_ok());
        LAST_MANUAL_CHECK_EPOCH.store(0, Ordering::Relaxed);
    }

    #[test]
    fn regression_bug_163_manual_check_slot_atomic_under_contention() {
        LAST_MANUAL_CHECK_EPOCH.store(0, Ordering::SeqCst);
        let barrier = std::sync::Barrier::new(8);
        let acquired = portable_atomic::AtomicU64::new(0);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    barrier.wait();
                    if try_acquire_manual_check_slot(2_000).is_ok() {
                        acquired.fetch_add(1, Ordering::SeqCst);
                    }
                });
            }
        });
        assert_eq!(acquired.load(Ordering::SeqCst), 1, "exactly one caller must acquire the slot");
        LAST_MANUAL_CHECK_EPOCH.store(0, Ordering::SeqCst);
    }
}
