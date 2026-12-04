use axum::{extract::State, response::Response, Json};
use serde::Deserialize;

use crate::{
    api::{api_err, api_ok},
    config::{MultiWanChannelConfig, MultiWanWeightMode},
    AppState,
};

#[derive(Debug, Deserialize)]
pub struct MultiWanConfigReq {
    pub enabled: Option<bool>,
    pub mode: Option<MultiWanWeightMode>,
    pub single_ip_subscriptions: Option<bool>,
    pub channels: Option<Vec<MultiWanChannelConfig>>,
}

/// GET /api/multiwan/status
pub async fn get_multiwan_status(State(state): State<AppState>) -> Response {
    let mut st = state.multiwan.status().await;
    if st.last_reconcile_ts == 0 {
        st = state.multiwan.reconcile_now(&state).await;
    }
    api_ok(serde_json::json!(st))
}

/// POST /api/multiwan/config
pub async fn post_multiwan_config(
    State(state): State<AppState>,
    Json(req): Json<MultiWanConfigReq>,
) -> Response {
    let res = state
        .update_config(|cfg| {
            if let Some(enabled) = req.enabled {
                cfg.multiwan.enabled = enabled;
            }
            if let Some(mode) = req.mode {
                cfg.multiwan.mode = mode;
            }
            if let Some(single_ip) = req.single_ip_subscriptions {
                cfg.multiwan.single_ip_subscriptions = single_ip;
            }
            if let Some(channels) = req.channels {
                cfg.multiwan.channels = channels
                    .into_iter()
                    .map(|mut c| {
                        c.weight = c.weight.min(100);
                        c
                    })
                    .collect();
            }
            Ok::<(), String>(())
        })
        .await;

    if let Err(e) = res {
        return api_err(e);
    }
    let st = state.multiwan.reconcile_now(&state).await;
    api_ok(serde_json::json!(st))
}

/// POST /api/multiwan/reconcile
pub async fn post_multiwan_reconcile(State(state): State<AppState>) -> Response {
    let st = state.multiwan.reconcile_now(&state).await;
    api_ok(serde_json::json!(st))
}

/// POST /api/multiwan/test-probe
pub async fn post_multiwan_test_probe(State(state): State<AppState>) -> Response {
    let st = state.multiwan.run_probe_now(&state).await;
    api_ok(serde_json::json!(st))
}

/// GET /api/multiwan/autotune/status
pub async fn get_multiwan_autotune_status(State(state): State<AppState>) -> Response {
    let st = state.multiwan.autotune.status().await;
    api_ok(serde_json::json!(st))
}

/// POST /api/multiwan/autotune/start
pub async fn post_multiwan_autotune_start(
    State(state): State<AppState>,
    body: Option<Json<crate::multiwan::autotune::AutoTuneRequest>>,
) -> Response {
    let req = body.map(|b| b.0).unwrap_or_default();
    match state.multiwan.autotune.start(state.clone(), req).await {
        Ok(st) => api_ok(serde_json::json!(st)),
        Err(e) => api_err(e),
    }
}

/// POST /api/multiwan/autotune/cancel
pub async fn post_multiwan_autotune_cancel(State(state): State<AppState>) -> Response {
    let st = state.multiwan.autotune.cancel().await;
    api_ok(serde_json::json!(st))
}

/// POST /api/multiwan/autotune/apply
pub async fn post_multiwan_autotune_apply(State(state): State<AppState>) -> Response {
    match state
        .multiwan
        .autotune
        .apply_last_recommendation(&state)
        .await
    {
        Ok(st) => api_ok(serde_json::json!(st)),
        Err(e) => api_err(e),
    }
}
