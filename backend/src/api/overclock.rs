//! HTTP API вкладки «Разгон» (CPU Overclocking & Benchmark).

use axum::extract::State;
use axum::response::{Json, Response};
use serde::Deserialize;
use serde_json::json;

use crate::api::{api_err, api_ok};
use crate::overclock;
use crate::transaction::ConfigTx;
use crate::AppState;

/// GET /api/overclock/status
pub async fn get_overclock_status(State(state): State<AppState>) -> Response {
    let cfg = state.cfg_snapshot().await;
    let rci_sys = tokio::time::timeout(
        std::time::Duration::from_millis(1200),
        crate::rci::get_system(&state.http, &cfg),
    )
    .await
    .ok()
    .and_then(|r| r.ok());

    let cpu_load = rci_sys.as_ref().map(|s| s.cpu_percent as f64).unwrap_or(0.0);
    let fallback_temp = rci_sys.as_ref().and_then(|s| s.cpu_temp_c.map(|t| t as f64));
    let oc_cfg = cfg.overclock.clone();

    let status = tokio::task::spawn_blocking(move || {
        overclock::collect_status(&oc_cfg, cpu_load, fallback_temp)
    })
    .await
    .unwrap_or_else(|_| overclock::collect_status(&cfg.overclock, cpu_load, fallback_temp));

    api_ok(serde_json::to_value(status).unwrap_or_default())
}

#[derive(Debug, Deserialize)]
pub struct ApplyOverclockReq {
    pub freq_mhz: u32,
    pub thermal_limit_c: Option<u32>,
    pub apply_on_boot: Option<bool>,
}

/// POST /api/overclock/apply
pub async fn post_overclock_apply(
    State(state): State<AppState>,
    Json(body): Json<ApplyOverclockReq>,
) -> Response {
    let cfg = state.cfg_snapshot().await;
    let thermal_limit = body
        .thermal_limit_c
        .unwrap_or(cfg.overclock.thermal_limit_c)
        .clamp(65, 95);
    let oc_cfg_clone = cfg.overclock.clone();

    let st = tokio::task::spawn_blocking(move || overclock::collect_status(&oc_cfg_clone, 0.0, None))
        .await
        .unwrap_or_else(|_| overclock::collect_status(&cfg.overclock, 0.0, None));

    if !st.can_apply {
        return api_err(format!(
            "Применение частоты недоступно в режиме «{}». {}",
            st.method_label, st.note
        ));
    }

    if let Err(e) = overclock::validate_target_freq(
        body.freq_mhz,
        st.min_freq_mhz,
        st.max_freq_mhz,
        &st.available_freqs_mhz,
        st.cpu_temp_c,
        thermal_limit,
        st.stock_freq_mhz,
    ) {
        return api_err(e);
    }

    let method = st.method.clone();
    let target = body.freq_mhz;
    let applied_res =
        tokio::task::spawn_blocking(move || overclock::apply_hardware_freq(&method, target)).await;

    let actual_freq = match applied_res {
        Ok(Ok(f)) => f,
        Ok(Err(e)) => return api_err(e),
        Err(e) => return api_err(format!("Внутренняя ошибка применения частоты: {e}")),
    };

    let rollback_freq = st.stock_freq_mhz.max(1300);
    let confirm_secs = if target > rollback_freq {
        Some(overclock::schedule_confirm_rollback(
            st.method.clone(),
            rollback_freq,
            target,
        ))
    } else {
        overclock::cancel_pending();
        None
    };

    // Сохраняем thermal_limit_c и target_freq_mhz (apply_on_boot включается только после confirm для > стока).
    if let Ok(mut tx) = ConfigTx::begin(&state).await {
        tx.config_mut().overclock.thermal_limit_c = thermal_limit;
        tx.config_mut().overclock.target_freq_mhz = target;
        tx.config_mut().overclock.enabled = target > rollback_freq;
        if let Some(boot) = body.apply_on_boot {
            if target <= rollback_freq || !boot {
                tx.config_mut().overclock.apply_on_boot = boot && target > rollback_freq;
            }
        }
        let _ = tx.commit_without_reload().await;
    }

    crate::log_i!(
        "[OVERCLOCK] Применена частота {} МГц (фактически: {:?} МГц, метод: {})",
        target,
        actual_freq,
        st.method
    );

    api_ok(json!({
        "applied_freq_mhz": target,
        "actual_freq_mhz": actual_freq,
        "pending_confirm": confirm_secs.is_some(),
        "confirm_timeout_secs": confirm_secs,
    }))
}

#[derive(Debug, Deserialize, Default)]
pub struct ConfirmOverclockReq {
    pub apply_on_boot: Option<bool>,
}

/// POST /api/overclock/confirm
pub async fn post_overclock_confirm(
    State(state): State<AppState>,
    body: Option<Json<ConfirmOverclockReq>>,
) -> Response {
    let confirmed_freq = overclock::confirm_pending();
    if let Ok(mut tx) = ConfigTx::begin(&state).await {
        if let Some(f) = confirmed_freq {
            tx.config_mut().overclock.target_freq_mhz = f;
            tx.config_mut().overclock.enabled = true;
        }
        if let Some(Json(req)) = body {
            if let Some(boot) = req.apply_on_boot {
                tx.config_mut().overclock.apply_on_boot = boot;
            }
        }
        let _ = tx.commit_without_reload().await;
    }
    crate::log_i!("[OVERCLOCK] Стабильность частоты подтверждена пользователем ({:?} МГц)", confirmed_freq);
    api_ok(json!({
        "confirmed": true,
        "freq_mhz": confirmed_freq,
    }))
}

/// POST /api/overclock/reset
pub async fn post_overclock_reset(State(state): State<AppState>) -> Response {
    let cfg = state.cfg_snapshot().await;
    let oc_cfg_clone = cfg.overclock.clone();
    let st = tokio::task::spawn_blocking(move || overclock::collect_status(&oc_cfg_clone, 0.0, None))
        .await
        .unwrap_or_else(|_| overclock::collect_status(&cfg.overclock, 0.0, None));

    let rollback = overclock::cancel_pending().unwrap_or(st.stock_freq_mhz.max(1300));
    let mut actual_freq = st.current_freq_mhz;
    if st.can_apply {
        let method = st.method.clone();
        if let Ok(Ok(f)) =
            tokio::task::spawn_blocking(move || overclock::apply_hardware_freq(&method, rollback)).await
        {
            actual_freq = f;
        }
    }

    if let Ok(mut tx) = ConfigTx::begin(&state).await {
        tx.config_mut().overclock.enabled = false;
        tx.config_mut().overclock.target_freq_mhz = rollback;
        tx.config_mut().overclock.apply_on_boot = false;
        let _ = tx.commit_without_reload().await;
    }

    crate::log_i!("[OVERCLOCK] Частота сброшена на сток ({} МГц)", rollback);
    api_ok(json!({
        "reset": true,
        "stock_freq_mhz": rollback,
        "actual_freq_mhz": actual_freq,
    }))
}

#[derive(Debug, Deserialize, Default)]
pub struct BenchmarkReq {
    pub duration_secs: Option<u64>,
}

/// POST /api/overclock/benchmark
pub async fn post_overclock_benchmark(
    State(state): State<AppState>,
    body: Option<Json<BenchmarkReq>>,
) -> Response {
    let cfg = state.cfg_snapshot().await;
    let dur = body.and_then(|Json(b)| b.duration_secs).unwrap_or(5).clamp(1, 15);
    let thermal_limit = cfg.overclock.thermal_limit_c.clamp(65, 95);

    let res = tokio::task::spawn_blocking(move || overclock::run_cpu_benchmark(dur, thermal_limit))
        .await;

    match res {
        Ok(Ok(report)) => {
            if report.overheated {
                crate::log_w!(
                    "[OVERCLOCK] ⚠️ Перегрев во время бенчмарка ({:?}°C >= {}°C) — инициируем сброс на сток!",
                    report.temp_peak_c,
                    thermal_limit
                );
                let oc_cfg_clone = cfg.overclock.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let st = overclock::collect_status(&oc_cfg_clone, 0.0, None);
                    if st.can_apply {
                        let _ = overclock::apply_hardware_freq(&st.method, st.stock_freq_mhz.max(1300));
                    }
                })
                .await;
            }
            api_ok(serde_json::to_value(report).unwrap_or_default())
        }
        Ok(Err(e)) => api_err(e),
        Err(e) => api_err(format!("Ошибка выполнения бенчмарка CPU: {e}")),
    }
}
