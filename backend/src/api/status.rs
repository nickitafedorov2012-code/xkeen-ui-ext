use axum::extract::{Query, State};
use axum::response::{IntoResponse, Json, Response};
use serde::Deserialize;
use serde_json::json;

use super::{
    api_err, api_ok, compute_whitelist_mode_active, detect_installed_zapret1_version,
    detect_installed_zapret2_version, is_nfqws1_available, is_nfqws2_available,
    normalize_engine_choice,
};
use crate::{failover, log_i, mihomo, rci, AppState, VERSION};
const STATUS_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(2500);

async fn with_probe_timeout<T, F>(fut: F) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, String>>,
{
    match tokio::time::timeout(STATUS_PROBE_TIMEOUT, fut).await {
        Ok(res) => res,
        Err(_) => Err("timeout".to_string()),
    }
}

/// Единая функция выбора эффективного движка Zapret для `/api/status`, `/api/zapret/status`
/// и `/api/system/diagnostics`, чтобы не было рассинхрона при неустановленном Zapret.
pub(crate) fn resolve_effective_zapret_engine(
    configured_engine: &str,
    v1_installed: bool,
    v2_installed: bool,
) -> &'static str {
    let normalized = normalize_engine_choice(configured_engine);
    if normalized == "v1" {
        "v1"
    } else if v2_installed {
        "v2"
    } else if v1_installed {
        "v1"
    } else {
        normalized
    }
}

/// Реальная проверка активности цепочки Zapret в iptables mangle (точка входа + NFQUEUE).
pub(crate) async fn probe_zapret_iptables_active() -> bool {
    let ipt = crate::system::iptables_cmd_str();
    let cmd = format!(
        "({ipt} -t mangle -S POSTROUTING 2>/dev/null | grep -q zapret || {ipt} -t mangle -S PREROUTING 2>/dev/null | grep -q zapret) && {ipt} -t mangle -nL zapret 2>/dev/null | grep -q NFQUEUE"
    );
    tokio::time::timeout(
        STATUS_PROBE_TIMEOUT,
        tokio::process::Command::new("sh").arg("-c").arg(&cmd).output(),
    )
    .await
    .ok()
    .and_then(|r| r.ok())
    .map(|o| o.status.success())
    .unwrap_or(false)
}

/// GET /api/status — сводка: панель + роутер + активный сервер Mihomo.
pub async fn status(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();

    let (router_res, system_res, mihomo_ver, router_lan_ip) = tokio::join!(
        with_probe_timeout(rci::get_version(&state.http, &cfg)),
        with_probe_timeout(rci::get_system(&state.http, &cfg)),
        tokio::time::timeout(STATUS_PROBE_TIMEOUT, mihomo::get_version(&state.http, &cfg)),
        tokio::time::timeout(STATUS_PROBE_TIMEOUT, rci::get_router_lan_ip(&state.http, &cfg))
    );
    let rci_available = router_res.is_ok() || system_res.is_ok();
    let router = router_res.ok();
    let system = system_res.ok();
    let mihomo_ver = mihomo_ver.ok().flatten();
    let mihomo_available = mihomo_ver.is_some();
    let router_lan_ip = router_lan_ip.ok().flatten();

    let (active, priority_chain_pings) = if mihomo_available {
        match with_probe_timeout(mihomo::get_servers(&state.http, &cfg, &cfg.failover.priority_chain)).await {
            Ok(servers) => {
                let act = servers
                    .iter()
                    .find(|s| s.is_pool_selected && !s.is_pool)
                    .or_else(|| servers.iter().find(|s| s.is_active && s.id != "Fastest" && s.id != "Fallback"))
                    .or_else(|| servers.iter().find(|s| s.is_active))
                    .cloned()
                    .map(|s| {
                        // PING-AUTO: живой замер из кэша панели важнее протухшей истории mihomo,
                        // но для пустых пулов (COMPATIBLE / 0 серверов) всегда оставляем -1.
                        let ping_ms = if s.host == mihomo::NO_SERVERS_HOST_LABEL {
                            -1
                        } else {
                            mihomo::cached_ping(&s.id).unwrap_or(s.ping_ms)
                        };
                        json!({
                            "id": s.id, "name": s.name, "ping_ms": ping_ms,
                            "protocol": s.protocol, "host": s.host, "port": s.port,
                            "provider": s.provider, "provider_name": s.provider_name,
                        })
                    });
                let mut pings = std::collections::HashMap::new();
                for s in &servers {
                    // PING-AUTO: и для карты пингов цепочки приоритетов тоже
                    pings.insert(s.id.clone(), mihomo::cached_ping(&s.id).unwrap_or(s.ping_ms));
                }
                // Анти-регрессия: НЕ подменять реальный пинг на -1 (Таймаут),
                // чтобы панель всегда отображала фактический живой пинг из Mihomo.
                (act, pings)
            }
            Err(_) => (None, std::collections::HashMap::new()),
        }
    } else {
        (None, std::collections::HashMap::new())
    };

    let zapret_v1 = is_nfqws1_available();
    let zapret_v2 = is_nfqws2_available();
    let zapret_engine = resolve_effective_zapret_engine(&cfg.zapret.engine, zapret_v1, zapret_v2);
    let zapret_ver = if zapret_engine == "v2" {
        detect_installed_zapret2_version().await
    } else {
        detect_installed_zapret1_version().await
    };
    let zapret_label = if zapret_engine == "v2" {
        format!("Zapret 2 {zapret_ver}")
    } else {
        format!("Zapret 1 {zapret_ver}")
    };
    let zapret_installed = std::path::Path::new("/opt/etc/init.d/S51zapret").exists()
        && (zapret_v2 || zapret_v1);
    let zapret_pid_alive = zapret_installed && crate::zapret::find_our_zapret_pid().await.is_some();
    let zapret_iptables_active = if zapret_installed {
        probe_zapret_iptables_active().await
    } else {
        false
    };
    let service_stopped = crate::watchdog::is_service_stopped();
    let service_running = !service_stopped && mihomo_ver.is_some();
    let (service_state, service_progress, service_phase_label) =
        crate::watchdog::compute_service_status(service_stopped, mihomo_available);
    let stack_memory = tokio::task::spawn_blocking(crate::system::get_stack_memory_info)
        .await
        .unwrap_or_else(|_| crate::system::get_stack_memory_info());
    let active_id = active.as_ref().and_then(|a| a.get("id")).and_then(|v| v.as_str()).unwrap_or("");
    let active_prov = active.as_ref().and_then(|a| a.get("provider")).and_then(|v| v.as_str()).unwrap_or("");
    let active_name = active.as_ref().and_then(|a| a.get("name")).and_then(|v| v.as_str()).unwrap_or("");
    // X-01: единый с sync_whitelist_mode_tunnel критерий режима БС
    let whitelist_mode_active = compute_whitelist_mode_active(
        &cfg,
        active_id,
        active_name,
        Some(active_prov).filter(|p| !p.is_empty()),
    );
    crate::traffic::set_whitelist_active(whitelist_mode_active);
    let active_ping = active.as_ref().and_then(|a| a.get("ping_ms")).and_then(|v| v.as_i64()).unwrap_or(-1);
    let current_failover_status = failover::current_live_status(active_id, active_name, active_ping, &cfg).await;

    let is_tier2 = !active_id.is_empty() && failover::is_whitelist_server_full(
        active_name,
        active_id,
        Some(active_prov).filter(|p| !p.is_empty()),
        &cfg,
    );
    let active_tier: u8 = if is_tier2 { 2 } else { 1 };
    let wl_episode_bytes = failover::get_whitelist_episode_bytes();

    let failover_json = json!({
        "enabled": cfg.failover.enabled,
        "ping_threshold_ms": cfg.failover.ping_threshold_ms,
        "priority_server": if !cfg.failover.priority_server.is_empty() {
            cfg.failover.priority_server.clone()
        } else {
            cfg.failover.priority_chain.first().cloned().unwrap_or_default()
        },
        "priority_chain": cfg.failover.priority_chain,
        "priority_chain_pings": priority_chain_pings,
        "bs_priority_chain": cfg.failover.bs_priority_chain,
        "whitelist_detector": cfg.failover.whitelist_detector,
        "whitelist_detector_status": failover::get_whitelist_detector_status().await,
        "last_good_regular_vps": cfg.failover.last_good_regular_vps,
        "auto_restore_priority": cfg.failover.auto_restore_priority,
        "interval_secs": cfg.failover.interval_secs,
        "canary_duration_secs": cfg.failover.canary_duration_secs,
        "device_failover_enabled": cfg.failover.device_failover_enabled,
        "best_ping_enabled": cfg.failover.best_ping_enabled,
        "best_ping_pool_size": cfg.failover.best_ping_pool_size,
        "best_ping_hysteresis_ms": cfg.failover.best_ping_hysteresis_ms,
        "smart_failover_enabled": cfg.failover.smart_failover_enabled,
        "smart_failover_canary_duration_secs": cfg.failover.smart_failover_canary_duration_secs,
        "provider_chain": cfg.failover.provider_chain,
        "active_tier": active_tier,
        "whitelist_episode_bytes": wl_episode_bytes,
        "canary": failover::canary_status().await,
        "last_test": failover::canary_last_result().await,
        "quarantine_enabled": cfg.failover.quarantine_enabled,
        "zombie_servers": if cfg.failover.quarantine_enabled { failover::get_zombie_servers().await } else { Vec::new() },
        "quarantine": if cfg.failover.quarantine_enabled { failover::quarantine_status().await } else { Vec::new() },
        "current_status": current_failover_status,
    });
    let zapret_json = json!({
        "engine": zapret_engine,
        "version": zapret_ver,
        "label": zapret_label,
        "installed": zapret_installed,
        "running": zapret_pid_alive,
        "iptables_active": zapret_iptables_active,
        "v1_installed": is_nfqws1_available(),
        "v2_installed": is_nfqws2_available(),
        "update_available": cfg.zapret.update_available
            && cfg.zapret.latest_version.as_deref().is_some_and(|lat| crate::updater::is_newer(lat, &zapret_ver)),
        "latest_version": cfg.zapret.latest_version,
    });
    let match_direct_without_zapret = tokio::fs::read_to_string(&cfg.mihomo.config_path)
        .await
        .ok()
        .map(|y| crate::routing::has_match_direct_catchall_without_zapret(&y, &cfg))
        .unwrap_or(false);
    let gaming_json = json!({
        "enabled": cfg.gaming.enabled,
        "mode": cfg.gaming.mode,
        "smart_mode": cfg.gaming.smart_mode,
        "smart_idle_timeout_mins": cfg.gaming.smart_idle_timeout_mins,
    });

    api_ok(json!({
        "version": VERSION,
        "edition": crate::system::edition_name(),
        "flash_safe_mode": crate::system::is_flash_safe_mode(),
        "usb_flash_protected": crate::system::is_usb_flash_storage(),
        "flash_protected": crate::system::is_flash_protected_storage(),
        "available": rci_available || mihomo_available,
        "rci_available": rci_available,
        "mihomo_available": mihomo_available,
        "config_path": state.config_path.display().to_string(),
        "router": router,
        "router_ip": router_lan_ip,
        "system": system,
        "mihomo_version": mihomo_ver,
        "service_running": service_running,
        "service_stopped": service_stopped,
        "service_state": service_state,
        "service_progress": service_progress,
        "service_phase_label": service_phase_label,
        "active_server": active,
        "stack_memory": stack_memory,
        "whitelist_mode_active": whitelist_mode_active,
        "whitelist_servers": cfg.whitelist_servers,
        "normal_servers": cfg.normal_servers,
        "whitelist_providers": cfg.whitelist_providers,
        "server_aliases": cfg.server_aliases,
        "mihomo": { "host": cfg.mihomo.host, "port": cfg.mihomo.port, "available": mihomo_available },
        "mixed_port": crate::routing::mihomo_mixed_port_from_path(&cfg.mihomo.config_path),
        "rci": { "host": cfg.rci.host, "port": cfg.rci.port, "available": rci_available },
        "failover": failover_json,
        "refresh_interval_sec": cfg.refresh_interval_sec,
        "adblock_enabled": cfg.adblock_enabled,
        "zapret": zapret_json,
        "gaming": gaming_json,
        "match_direct_without_zapret": match_direct_without_zapret,
    }))
    .into_response()
}

/// GET /api/system/metrics — сверхлёгкий эндпоинт для обновления метрик каждую секунду: CPU роутера, RAM роутера, RAM/CPU процесса панели.
pub async fn get_system_metrics(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    match with_probe_timeout(rci::get_system(&state.http, &cfg)).await {
        Ok(stats) => api_ok(serde_json::to_value(stats).unwrap_or_default()).into_response(),
        Err(e) => api_err(e).into_response(),
    }
}

/// GET /api/system/processes — снимок диспетчера задач (ресурсы CPU/RAM/Swap + список процессов)
pub async fn get_system_processes(State(_state): State<AppState>) -> Response {
    let snapshot = crate::system::get_task_manager_snapshot().await;
    api_ok(serde_json::to_value(snapshot).unwrap_or_default()).into_response()
}

/// GET /api/system/stack-memory — физическая память (RSS) ключевых процессов стека
pub async fn get_stack_memory(State(_state): State<AppState>) -> Response {
    let stack_info = tokio::task::spawn_blocking(crate::system::get_stack_memory_info)
        .await
        .unwrap_or_else(|_| crate::system::get_stack_memory_info());
    api_ok(serde_json::to_value(stack_info).unwrap_or_default()).into_response()
}

/// POST /api/system/processes/kill — безопасное завершение процесса роутера
pub async fn kill_process(
    State(_state): State<AppState>,
    Json(body): Json<crate::system::KillRequest>,
) -> Response {
    match crate::system::kill_process_by_pid(body.pid, body.signal.as_deref()).await {
        Ok(msg) => api_ok(json!({ "pid": body.pid, "message": msg })).into_response(),
        Err(err) => api_err(err).into_response(),
    }
}





// =====================================================================
// 1. GET /api/system/diagnostics — глубокая системная диагностика
// =====================================================================
pub async fn get_system_diagnostics(
    State(state): State<AppState>,
    peer: Option<axum::Extension<axum::extract::ConnectInfo<std::net::SocketAddr>>>,
) -> Response {
    let cfg = state.config.read().await.clone();

    // Mihomo + Zapret + AdGuard + RCI пробы выполняем параллельно с таймаутами (BUG-187)
    let mihomo_installed = std::path::Path::new("/opt/sbin/mihomo").exists()
        || (!cfg.system.mihomo_bin.is_empty() && std::path::Path::new(&cfg.system.mihomo_bin).exists());
    let service_stopped = crate::watchdog::is_service_stopped();
    let tun_active = crate::system::is_tun_active();

    let z_v1 = is_nfqws1_available();
    let z_v2 = is_nfqws2_available();
    let mut z_bins = Vec::new();
    if z_v1 { z_bins.push("nfqws1".to_string()); }
    if z_v2 { z_bins.push("nfqws2".to_string()); }
    if std::path::Path::new("/opt/sbin/tpws").exists() { z_bins.push("tpws".to_string()); }
    let zapret_installed = std::path::Path::new("/opt/etc/init.d/S51zapret").exists() && (z_v1 || z_v2);
    let zapret_engine = resolve_effective_zapret_engine(&cfg.zapret.engine, z_v1, z_v2);
    let agh_installed = std::path::Path::new("/opt/bin/AdGuardHome").exists()
        || std::path::Path::new("/opt/etc/AdGuardHome/AdGuardHome.yaml").exists()
        || std::path::Path::new("/opt/etc/AdGuardHome.yaml").exists();

    let probe_dur = std::time::Duration::from_secs(3);
    let (
        mihomo_ver,
        zapret_running,
        zapret_chain_active,
        zapret_ver,
        agh_status_opt,
        agh_health_opt,
        cpu_total_percent,
    ) = tokio::join!(
        async {
            tokio::time::timeout(probe_dur, crate::mihomo::get_version(&state.http, &cfg))
                .await
                .ok()
                .flatten()
        },
        async {
            if zapret_installed {
                tokio::time::timeout(probe_dur, crate::zapret::find_our_zapret_pid())
                    .await
                    .ok()
                    .flatten()
                    .is_some()
            } else {
                false
            }
        },
        async {
            if zapret_installed {
                tokio::time::timeout(probe_dur, async { probe_zapret_iptables_active().await })
                    .await
                    .unwrap_or(false)
            } else {
                false
            }
        },
        async {
            if zapret_engine == "v2" {
                tokio::time::timeout(probe_dur, detect_installed_zapret2_version())
                    .await
                    .unwrap_or_default()
            } else {
                tokio::time::timeout(probe_dur, detect_installed_zapret1_version())
                    .await
                    .unwrap_or_default()
            }
        },
        async {
            tokio::time::timeout(probe_dur, crate::adguard::get_status(&state.http, &cfg.adguard))
                .await
                .ok()
        },
        async {
            tokio::time::timeout(
                probe_dur,
                crate::adguard::get_health(&state.http, &cfg.adguard, Some(&cfg.rci.host)),
            )
            .await
            .ok()
        },
        async {
            with_probe_timeout(rci::get_system(&state.http, &cfg))
                .await
                .ok()
                .map(|s| s.cpu_percent as f64)
                .unwrap_or(0.0)
        }
    );

    let mihomo_running = !service_stopped && mihomo_ver.is_some();
    let agh_running = agh_status_opt.as_ref().map(|s| s.running).unwrap_or(false);
    let agh_port = agh_status_opt
        .as_ref()
        .filter(|s| s.dns_port > 0)
        .map(|s| s.dns_port)
        .unwrap_or(cfg.adguard.dns_port);
    let agh_loop = agh_health_opt.as_ref().map(|h| h.loop_risk).unwrap_or(false);

    // Порты
    let mihomo_dns_port = crate::routing::mihomo_dns_port(&cfg);
    let (ports, agh_ipt_active, storage_diag, mem_info, uptime_sec) = tokio::task::spawn_blocking({
        let mixed_port = cfg.mihomo.mixed_port;
        move || {
            let ports = crate::system::detect_listening_ports(agh_port, mixed_port, mihomo_dns_port);
            let agh_ipt_active = crate::adguard::is_adguard_iptables_active(agh_port);
            let storage_diag = crate::system::check_opt_storage();
            let (mem_total, mem_free, _, _) = crate::system::read_meminfo();
            let uptime_sec = match std::fs::read_to_string("/proc/uptime") {
                Ok(s) => s.split_whitespace().next().and_then(|u| u.parse::<f64>().ok()).map(|u| u as u64).unwrap_or(0),
                Err(_) => 0,
            };
            (ports, agh_ipt_active, storage_diag, (mem_total, mem_free), uptime_sec)
        }
    })
    .await
    .unwrap_or_else(|_| {
        (
            crate::system::detect_listening_ports(agh_port, cfg.mihomo.mixed_port, mihomo_dns_port),
            crate::adguard::is_adguard_iptables_active(agh_port),
            crate::system::check_opt_storage(),
            (0, 0),
            0,
        )
    });
    let iptables_diag = crate::system::IptablesDiagnostics {
        redirect_active: agh_ipt_active,
        adguard_chain_active: agh_ipt_active,
        zapret_chain_active,
    };
    let sys_resources = compute_diagnostics_ram_mb(mem_info.0, mem_info.1);

    let match_direct_without_zapret = tokio::fs::read_to_string(&cfg.mihomo.config_path)
        .await
        .ok()
        .map(|y| crate::routing::has_match_direct_catchall_without_zapret(&y, &cfg))
        .unwrap_or(false);

    let client_ip = peer
        .map(|axum::Extension(axum::extract::ConnectInfo(addr))| addr.ip().to_string())
        .unwrap_or_default();
    let policy_summary = match tokio::time::timeout(
        std::time::Duration::from_millis(1500),
        async {
            let policies = rci::get_policies(&state.http, &cfg).await?;
            let devices = rci::get_devices(&state.http, &cfg, &policies, &client_ip).await?;
            Ok::<_, String>(crate::routing::summarize_xkeen_policy(&policies, &devices))
        },
    )
    .await
    {
        Ok(Ok(summary)) => Some(summary),
        _ => None,
    };

    let policy_needs_attention = policy_summary.as_ref().is_some_and(|s| {
        s.has_xkeen_policy
            && ((s.active_xkeen_count == 0 && s.active_default_count > 0) || s.current_device_in_default)
    });

    let overall_status = if !storage_diag.opt_rw || agh_loop || (mihomo_installed && !mihomo_running && !service_stopped) {
        if !storage_diag.opt_rw || (mihomo_installed && !mihomo_running && !service_stopped) {
            "error"
        } else {
            "degraded"
        }
    } else if match_direct_without_zapret || policy_needs_attention {
        "degraded"
    } else {
        "healthy"
    };

    let diag = crate::system::SystemDiagnostics {
        status: overall_status.to_string(),
        timestamp: chrono::Utc::now().to_rfc3339(),
        components: crate::system::ComponentDiagnostics {
            mihomo: crate::system::MihomoComponentDiag {
                installed: mihomo_installed,
                running: mihomo_running,
                pid: None,
                version: mihomo_ver,
                tun_active,
            },
            zapret: crate::system::ZapretComponentDiag {
                installed: zapret_installed,
                running: zapret_running,
                engine: zapret_engine.to_string(),
                version: zapret_ver,
                binaries_found: z_bins,
                missing: vec![],
            },
            adguard: crate::system::AdguardComponentDiag {
                installed: agh_installed,
                running: agh_running,
                pid: None,
                dns_port: agh_port,
                loop_detected: agh_loop,
            },
        },
        listening_ports: ports,
        iptables: iptables_diag,
        storage: storage_diag,
        system_summary: crate::system::SystemSummaryDiagnostics {
            ram_total_mb: sys_resources.0,
            ram_used_mb: sys_resources.1,
            cpu_total_percent,
            uptime_seconds: uptime_sec,
        },
        match_direct_without_zapret,
        policy_summary,
    };

    api_ok(serde_json::to_value(diag).unwrap_or_default()).into_response()
}

// =====================================================================
// 2. GET /api/system/logs/recent — кольцевой буфер последних логов
// =====================================================================
/// Верхний предел числа строк/записей, запрашиваемых через `/api/logs*` и `/api/system/logs/recent` (BUG-225).
pub const MAX_LOG_LINES: usize = 2000;

/// Ограничивает query-параметр `lines`/`limit` безопасным диапазоном `[1, MAX_LOG_LINES]`.
pub fn clamp_log_lines(value: Option<usize>, default: usize) -> usize {
    value.unwrap_or(default).clamp(1, MAX_LOG_LINES)
}

#[derive(Debug, Deserialize)]
pub struct RecentLogsQuery {
    pub level: Option<String>,
    pub limit: Option<usize>,
}

pub async fn get_recent_logs(Query(q): Query<RecentLogsQuery>) -> Response {
    let limit = clamp_log_lines(q.limit, 50);
    let entries = crate::logger::get_recent_logs(q.level.as_deref(), limit);
    api_ok(json!({
        "total": entries.len(),
        "entries": entries,
    })).into_response()
}

// ---------- Логи ----------

#[derive(Deserialize)]
pub struct LogsQuery {
    pub lines: Option<usize>,
}

/// GET /api/logs?lines=500 — хвост журнала.
/// Файловый I/O — в spawn_blocking, чтобы не блокировать tokio-воркеры.
pub async fn logs_tail(Query(q): Query<LogsQuery>) -> Response {
    let lines = clamp_log_lines(q.lines, 500);
    match tokio::task::spawn_blocking(move || crate::logger::tail(lines)).await {
        Ok(Ok(text)) => api_ok(json!({
            "text": text,
            "path": crate::logger::path()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
        })),
        Ok(Err(e)) => api_err(e),
        Err(e) => api_err(format!("internal: {e}")),
    }
}

/// GET /api/logs/download — скачать весь журнал (text/plain).
pub async fn logs_download() -> impl IntoResponse {
    let text = tokio::task::spawn_blocking(crate::logger::read_all)
        .await
        .unwrap_or_else(|e| Err(format!("internal: {e}")))
        .unwrap_or_default();
    (
        [
            ("Content-Type", "text/plain; charset=utf-8"),
            (
                "Content-Disposition",
                "attachment; filename=\"xkeen-route.log\"",
            ),
        ],
        text,
    )
        .into_response()
}

/// GET /api/logs/ws — живой поток журнала (WebSocket).
pub async fn logs_ws(
    headers: axum::http::HeaderMap,
    ws: axum::extract::ws::WebSocketUpgrade,
    Query(q): Query<LogsQuery>,
) -> Response {
    let host_header = headers.get("host").and_then(|v| v.to_str().ok());
    let origin_ok = headers
        .get("origin")
        .and_then(|v| v.to_str().ok())
        .map(|o| crate::auth::is_trusted_origin(o, host_header))
        .unwrap_or(false);
    if !origin_ok {
        return (
            axum::http::StatusCode::FORBIDDEN,
            Json(json!({ "success": false, "error": "Отклонено политикой безопасности: недопустимый Origin для WebSocket" })),
        )
            .into_response();
    }
    let lines = clamp_log_lines(q.lines, 200);
    ws.on_upgrade(move |socket| async move {
        ws_logs_stream(socket, lines).await
    })
}

async fn ws_logs_stream(socket: axum::extract::ws::WebSocket, history_lines: usize) {
    let history = tokio::task::spawn_blocking(move || crate::logger::tail(history_lines))
        .await
        .ok()
        .and_then(|r| r.ok());
    let rx = crate::logger::subscribe();
    ws_logs_stream_with_rx(socket, history, rx, crate::shutdown::global().clone()).await;
}

async fn ws_logs_stream_with_rx(
    mut socket: axum::extract::ws::WebSocket,
    history: Option<String>,
    rx: Option<tokio::sync::broadcast::Receiver<String>>,
    shutdown: crate::shutdown::CancellationToken,
) {
    // 1. Сначала — хвост истории.
    if let Some(text) = history {
        for line in text.lines() {
            if shutdown.is_cancelled() {
                let _ = socket.send(axum::extract::ws::Message::Close(None)).await;
                return;
            }
            if socket.send(axum::extract::ws::Message::text(line)).await.is_err() {
                return;
            }
        }
    }
    // 2. Затем — живой поток новых строк.
    let Some(mut rx) = rx else {
        let _ = socket.send(axum::extract::ws::Message::text("(лог не инициализирован)")).await;
        return;
    };
    loop {
        tokio::select! {
            _ = shutdown.cancelled() => {
                let _ = socket.send(axum::extract::ws::Message::Close(None)).await;
                break;
            }
            client_msg = socket.recv() => {
                match client_msg {
                    Some(Ok(axum::extract::ws::Message::Ping(payload))) => {
                        if socket.send(axum::extract::ws::Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(axum::extract::ws::Message::Close(_))) | None => {
                        break;
                    }
                    _ => {}
                }
            }
            log_res = rx.recv() => {
                match log_res {
                    Ok(line) => {
                        if socket.send(axum::extract::ws::Message::text(line)).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                        let _ = socket
                            .send(axum::extract::ws::Message::text(format!("…пропущено {n} строк…")))
                            .await;
                    }
                    Err(_) => break,
                }
            }
        }
    }
}

/// POST /api/logs/clear — очистить журнал.
pub async fn logs_clear() -> Response {
    let res = tokio::task::spawn_blocking(crate::logger::clear)
        .await
        .map_err(|e| format!("Ошибка задачи очистки журнала: {e}"))
        .and_then(|r| r);
    match res {
        Ok(_) => {
            log_i!("Журнал очищен");
            api_ok(json!({ "cleared": true }))
        }
        Err(e) => api_err(e),
    }
}

// ==================== СТРИМИНГ ЛОГОВ ЯДРА MIHOMO =============

/// Вычисляет `(ram_total_mb, ram_used_mb)` для `/api/system/diagnostics`.
/// `read_meminfo()` уже возвращает значения в МБ — повторное деление на 1024 приводило к нулям.
pub fn compute_diagnostics_ram_mb(mem_total_mb: u64, mem_free_mb: u64) -> (u64, u64) {
    (mem_total_mb, mem_total_mb.saturating_sub(mem_free_mb))
}

/// Выбирает фактический путь к журналу Mihomo с учётом режима защиты флеш-памяти (RAM).
pub fn effective_mihomo_log_path(configured_path: &str, flash_protected: bool) -> std::path::PathBuf {
    if flash_protected {
        let ram_path = std::path::PathBuf::from("/tmp/xkeen-route/mihomo.log");
        if ram_path.exists() {
            return ram_path;
        }
    }
    std::path::PathBuf::from(configured_path)
}

/// GET /api/logs/mihomo — получение хвоста логов ядра Mihomo
pub async fn mihomo_logs_tail(
    State(state): State<AppState>,
    Query(q): Query<LogsQuery>,
) -> Response {
    let cfg = state.config.read().await.clone();
    let lines_count = clamp_log_lines(q.lines, 200);

    let log_path_buf = effective_mihomo_log_path(
        &cfg.mihomo.log_path,
        crate::system::is_flash_protected_storage(),
    );
    let log_path = log_path_buf.as_path();
    if log_path.exists() {
        if let Ok(mut f) = tokio::fs::File::open(log_path).await {
            if let Ok(meta) = f.metadata().await {
                use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};
                let file_len = meta.len();
                let max_bytes = 256 * 1024u64;
                let seek_pos = file_len.saturating_sub(max_bytes);
                if seek_pos > 0 {
                    let _ = f.seek(SeekFrom::Start(seek_pos)).await;
                }
                let mut buf = Vec::with_capacity((file_len - seek_pos).min(max_bytes) as usize);
                // BUG-187: ограничиваем чтение через AsyncReadExt::take(max_bytes), если файл растёт после metadata()
                if f.take(max_bytes).read_to_end(&mut buf).await.is_ok() {
                    let content = String::from_utf8_lossy(&buf);
                    let mut lines: Vec<&str> = content.lines().collect();
                    if seek_pos > 0 && !lines.is_empty() {
                        lines.remove(0);
                    }
                    let start = lines.len().saturating_sub(lines_count);
                    let tail = lines[start..].join("\n");
                    return api_ok(json!({
                        "text": tail,
                        "source": "file",
                        "path": log_path.display().to_string()
                    }));
                }
            }
        }
    }

    let url = format!("{}/logs?level=info", cfg.mihomo_url());
    let text = fetch_mihomo_logs_stream_bounded(
        &state.http,
        &url,
        &cfg.mihomo.secret,
        std::time::Duration::from_millis(800),
        64 * 1024,
        lines_count,
    )
    .await;
    match text {
        Some(body) if !body.is_empty() => api_ok(json!({
            "text": body,
            "source": "api",
            "path": url
        })),
        _ => api_ok(json!({
            "text": "(Журнал ядра Mihomo пуст или пишется в системный консольный лог)",
            "source": "none",
            "path": ""
        })),
    }
}

/// Чтение потокового эндпоинта Mihomo `/logs?level=info` чанками с жёстким дедлайном и лимитом байт (BUG-187).
pub(crate) async fn fetch_mihomo_logs_stream_bounded(
    http: &reqwest::Client,
    url: &str,
    secret: &str,
    deadline_dur: std::time::Duration,
    max_bytes: usize,
    max_lines: usize,
) -> Option<String> {
    use futures_util::StreamExt;
    let mut req = http.get(url);
    if !secret.is_empty() {
        req = req.header("Authorization", format!("Bearer {}", secret));
    }
    let resp = tokio::time::timeout(deadline_dur, req.send()).await.ok()?.ok()?;
    let mut stream = resp.bytes_stream();
    let mut buf = Vec::new();
    let deadline = tokio::time::Instant::now() + deadline_dur;
    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline || buf.len() >= max_bytes {
            break;
        }
        let rem = deadline - now;
        match tokio::time::timeout(rem, stream.next()).await {
            Ok(Some(Ok(chunk))) => {
                let take = (max_bytes - buf.len()).min(chunk.len());
                buf.extend_from_slice(&chunk[..take]);
                if buf.len() >= max_bytes {
                    break;
                }
            }
            _ => break,
        }
    }
    if buf.is_empty() {
        return None;
    }
    let content = String::from_utf8_lossy(&buf);
    let lines: Vec<&str> = content.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    Some(lines[start..].join("\n"))
}

/// POST /api/logs/mihomo/clear — усечение файла журнала Mihomo
pub async fn mihomo_logs_clear(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await.clone();
    let log_path_buf = effective_mihomo_log_path(
        &cfg.mihomo.log_path,
        crate::system::is_flash_protected_storage(),
    );
    let log_path = log_path_buf.as_path();
    if log_path.exists() {
        if let Err(e) = tokio::fs::write(log_path, b"").await {
            return api_err(format!("Не удалось очистить лог Mihomo: {e}"));
        }
    }
    log_i!("Журнал Mihomo очищен пользователем");
    api_ok(json!({ "cleared": true }))
}

// ==================== ТЕСТ УВЕДОМЛЕНИЙ (TELEGRAM / WEBHOOK) =============

#[derive(Deserialize)]
pub struct TestNotificationRequest {
    pub telegram_bot_token: Option<String>,
    pub telegram_chat_id: Option<String>,
    pub webhook_url: Option<String>,
}

pub fn resolve_test_webhook_url(req_val: Option<&str>, stored: &str) -> String {
    match req_val {
        Some(w) if !w.trim().is_empty() && w.trim() != "******" => w.trim().to_string(),
        _ => stored.to_string(),
    }
}

/// POST /api/notifications/test
pub async fn test_notification(
    State(state): State<AppState>,
    Json(body): Json<TestNotificationRequest>,
) -> Response {
    let cfg = state.config.read().await.clone();
    let bot_token = match body.telegram_bot_token {
        Some(ref t) if !t.trim().is_empty() && t.trim() != "******" => t.trim().to_string(),
        _ => cfg.notifications.telegram_bot_token.clone(),
    };
    let chat_id = match body.telegram_chat_id {
        Some(ref c) if !c.trim().is_empty() => c.trim().to_string(),
        _ => cfg.notifications.telegram_chat_id.clone(),
    };
    let webhook = resolve_test_webhook_url(body.webhook_url.as_deref(), &cfg.notifications.webhook_url);
    let proxy_url = cfg.mihomo_proxy_url();

    let mut results = Vec::new();

    if !bot_token.trim().is_empty() || !chat_id.trim().is_empty() {
        if bot_token.trim().is_empty() {
            results.push("Telegram: ❌ Не указан Bot Token".to_string());
        } else if chat_id.trim().is_empty() {
            results.push("Telegram: ❌ Не указан Chat ID".to_string());
        } else {
            let test_msg = "<b>🔔 Тестовое уведомление XKeen Route</b>\n\nСвязь с Telegram Bot API успешно установлена!\nВы будете получать оповещения при сбоях и переключениях серверов Failover.";
            match crate::notifications::send_telegram_with_proxy(
                &state.http,
                Some(&proxy_url),
                &bot_token,
                &chat_id,
                test_msg,
            ).await {
                Ok(_) => results.push("Telegram: ✓ Сообщение успешно отправлено".to_string()),
                Err(e) => results.push(format!("Telegram: ❌ {}", e)),
            }
        }
    }

    if !webhook.is_empty() {
        match crate::notifications::send_webhook(
            &state.http,
            &webhook,
            "test",
            "Тестовое уведомление",
            "Тестовая проверка Webhook из веб-панели XKeen Route",
        ).await {
            Ok(_) => results.push("Webhook: ✓ Запрос успешно доставлен".to_string()),
            Err(e) => results.push(format!("Webhook: ❌ {}", e)),
        }
    }

    if results.is_empty() {
        return api_err("Укажите Telegram Bot Token и Chat ID или Webhook URL для теста");
    }

    let has_error = results.iter().any(|r| r.contains('❌'));
    let msg = results.join("\n");
    if has_error {
        api_err(msg)
    } else {
        api_ok(json!({ "results": results, "message": msg }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn status_gracefully_degrades_on_stalled_backends() {
        // Имитируем зависшие Mihomo и RCI (принимают TCP, но не отвечают)
        let stalled_mihomo = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mihomo_port = stalled_mihomo.local_addr().unwrap().port();
        let _h1 = tokio::spawn(async move {
            loop {
                if let Ok((sock, _)) = stalled_mihomo.accept().await {
                    tokio::spawn(async move {
                        let _keep = sock;
                        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                    });
                }
            }
        });

        let stalled_rci = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let rci_port = stalled_rci.local_addr().unwrap().port();
        let _h2 = tokio::spawn(async move {
            loop {
                if let Ok((sock, _)) = stalled_rci.accept().await {
                    tokio::spawn(async move {
                        let _keep = sock;
                        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                    });
                }
            }
        });

        let dir = std::env::temp_dir().join(format!("xkeen-status-deg-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");
        let mut cfg = crate::config::AppConfig::default();
        cfg.mihomo.host = "127.0.0.1".to_string();
        cfg.mihomo.port = mihomo_port;
        cfg.rci.host = "127.0.0.1".to_string();
        cfg.rci.port = rci_port;
        cfg.mihomo.config_path = dir.join("config.yaml").display().to_string();

        let config_arc = std::sync::Arc::new(tokio::sync::RwLock::new(std::sync::Arc::new(cfg)));
        let state = crate::AppState {
            config: config_arc.clone(),
            config_path: std::sync::Arc::new(cfg_path),
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .unwrap(),
            failover_log: std::sync::Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            config_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            antigravity: std::sync::Arc::new(crate::antigravity::AntigravityManager::new(config_arc)),
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };

        let start = std::time::Instant::now();
        let resp = status(State(state)).await;
        let elapsed = start.elapsed();
        assert!(
            elapsed < std::time::Duration::from_secs(4),
            "status must degrade quickly instead of hanging: {elapsed:?}"
        );

        let bytes = to_bytes(resp.into_body(), 256 * 1024).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["success"], true);
        assert_eq!(body["data"]["available"], false);
        assert_eq!(body["data"]["rci_available"], false);
        assert_eq!(body["data"]["mihomo_available"], false);
        assert_eq!(body["data"]["mihomo"]["available"], false);
        assert_eq!(body["data"]["rci"]["available"], false);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn aud_33_test_notification_substitutes_masked_webhook() {
        let stored = "https://discord.com/api/webhooks/123/abc";
        assert_eq!(resolve_test_webhook_url(Some("******"), stored), stored);
        assert_eq!(resolve_test_webhook_url(Some("  ******  "), stored), stored);
        assert_eq!(resolve_test_webhook_url(Some(""), stored), stored);
        assert_eq!(resolve_test_webhook_url(None, stored), stored);
        assert_eq!(
            resolve_test_webhook_url(Some("https://hooks.slack.com/services/A/B/C"), stored),
            "https://hooks.slack.com/services/A/B/C"
        );
    }

    #[tokio::test]
    async fn ws_logs_stream_closes_cleanly_on_shutdown_cancellation() {
        use axum::routing::get;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let (log_tx, _keep_rx) = tokio::sync::broadcast::channel::<String>(16);
        let token = crate::shutdown::CancellationToken::new();
        let token_for_route = token.clone();
        let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
        let done_tx = std::sync::Arc::new(tokio::sync::Mutex::new(Some(done_tx)));

        let app = axum::Router::new().route(
            "/ws",
            get(move |ws: axum::extract::ws::WebSocketUpgrade| {
                let tok = token_for_route.clone();
                let tx = done_tx.clone();
                let rx = log_tx.subscribe();
                async move {
                    ws.on_upgrade(move |socket| async move {
                        ws_logs_stream_with_rx(socket, Some("history line".to_string()), Some(rx), tok).await;
                        if let Some(sender) = tx.lock().await.take() {
                            let _ = sender.send(());
                        }
                    })
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_token = token.clone();
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    server_token.cancelled().await;
                })
                .await;
        });

        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let req = format!(
            "GET /ws HTTP/1.1\r\n\
             Host: {addr}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).await.unwrap();

        let mut hdr_buf = [0u8; 512];
        let n = tokio::time::timeout(std::time::Duration::from_secs(2), stream.read(&mut hdr_buf))
            .await
            .expect("WS handshake timed out")
            .unwrap();
        let resp_str = String::from_utf8_lossy(&hdr_buf[..n]);
        assert!(resp_str.contains("101 Switching Protocols"), "unexpected WS handshake: {resp_str}");

        // Отменяем токен остановки — WS-хендлер и axum::serve должны завершиться без дедлока.
        token.cancel();

        tokio::time::timeout(std::time::Duration::from_secs(2), done_rx)
            .await
            .expect("ws_logs_stream must exit promptly on shutdown cancellation")
            .unwrap();
        drop(stream);

        tokio::time::timeout(std::time::Duration::from_secs(2), server_handle)
            .await
            .expect("axum::serve must drain promptly after WS closes")
            .unwrap();
    }

    #[test]
    fn test_anti_regression_diagnostics_ram_not_double_divided() {
        // read_meminfo() уже возвращает значения в МБ (например, 512 МБ всего, 317 МБ свободно).
        let (total, used) = compute_diagnostics_ram_mb(512, 317);
        assert_eq!(total, 512);
        assert_eq!(used, 195);

        // Защита от underflow, если free > total.
        let (total2, used2) = compute_diagnostics_ram_mb(256, 300);
        assert_eq!(total2, 256);
        assert_eq!(used2, 0);
    }

    #[test]
    fn test_effective_mihomo_log_path_fallback() {
        let p = effective_mihomo_log_path("/opt/var/log/mihomo.log", false);
        assert_eq!(p, std::path::PathBuf::from("/opt/var/log/mihomo.log"));
    }

    #[test]
    fn regression_desync_diagnostics_uses_real_zapret_iptables_probe() {
        let src = include_str!("status.rs");
        let diag_start = src.find("pub async fn get_system_diagnostics").expect("get_system_diagnostics");
        let diag_end = src[diag_start..]
            .find("pub async fn get_recent_logs")
            .map(|o| diag_start + o)
            .unwrap_or(src.len());
        let body = &src[diag_start..diag_end];
        assert!(body.contains("probe_zapret_iptables_active().await"));
        assert!(!body.contains("zapret_chain_active: zapret_running"));
    }

    #[tokio::test]
    async fn regression_bug_187_mihomo_logs_stream_returns_collected_chunks_from_open_stream() {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut req_buf = [0u8; 512];
                let _ = tokio::io::AsyncReadExt::read(&mut sock, &mut req_buf).await;
                let chunk1 = "{\"type\":\"info\",\"payload\":\"line-1\"}\n";
                let chunk2 = "{\"type\":\"info\",\"payload\":\"line-2\"}\n";
                let hdr = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\n\r\n";
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock
                    .write_all(format!("{:x}\r\n{}\r\n", chunk1.len(), chunk1).as_bytes())
                    .await;
                let _ = sock
                    .write_all(format!("{:x}\r\n{}\r\n", chunk2.len(), chunk2).as_bytes())
                    .await;
                let _ = sock.flush().await;
                // Keep stream open indefinitely (simulates Mihomo /logs)
                tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            }
        });

        let client = reqwest::Client::new();
        let url = format!("http://{addr}/logs?level=info");
        let text = fetch_mihomo_logs_stream_bounded(
            &client,
            &url,
            "",
            std::time::Duration::from_millis(300),
            64 * 1024,
            50,
        )
        .await
        .expect("must return collected log lines even when stream stays open");
        assert!(text.contains("line-1"));
        assert!(text.contains("line-2"));
        srv.abort();
    }

    #[test]
    fn regression_bug_225_log_lines_clamped_to_max_2000() {
        assert_eq!(clamp_log_lines(None, 50), 50);
        assert_eq!(clamp_log_lines(Some(0), 500), 1);
        assert_eq!(clamp_log_lines(Some(250), 500), 250);
        assert_eq!(clamp_log_lines(Some(999_999), 500), MAX_LOG_LINES);
        assert_eq!(clamp_log_lines(Some(10_000_000), 200), 2000);
    }
}
