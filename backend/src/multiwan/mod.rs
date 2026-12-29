pub mod autotune;
pub mod discovery;
pub mod health;
pub mod routing;

#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, Notify, RwLock};

use crate::{
    config::MultiWanWeightMode,
    multiwan::{
        discovery::{WanKind, detect_gateway_collision, discover_wans},
        health::{
            ChannelHealthEntry, WanChannelState, WanProbeOutcome, WeightedChannelInput,
            compute_effective_weights, parse_proc_net_dev, probe_wan_canary_detailed,
            should_commit_auto_weights,
        },
        routing::{
            ActiveWanRoute, DEFAULT_MANAGEMENT_PORTS, RoutingPlan, apply_routing_plan,
            build_routing_plan_full, detect_main_default_iface, flush_conntrack_for_dropped_wan,
            inspect_routing_integrity, mark_hex, probe_ecmp_nexthop_supported,
            probe_ipset_available, probe_xt_statistic, repair_routing_in_place, teardown_routing,
        },
    },
    AppState,
};

const SUPERVISOR_INTERVAL: Duration = Duration::from_secs(4);
const AUTO_SCALE_MAX_WORKERS: usize = 60;
const AUTO_SCALE_MIN_WORKERS: usize = 20;
const CPU_HIGH_THRESHOLD: f64 = 90.0;
const CPU_LOW_THRESHOLD: f64 = 85.0;
const CPU_HIGH_HOLD_SECS: u64 = 30;
const CPU_STEP_INTERVAL_SECS: u64 = 12;
const CPU_SCALE_STEP: usize = 8;
const DNS_CACHE_TTL: Duration = Duration::from_secs(300);
const DNS_NEGATIVE_CACHE_TTL: Duration = Duration::from_secs(15);
const MAX_DNS_RESOLVE_HOSTS: usize = 48;
const MAX_DNS_CACHE_ENTRIES: usize = 256;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiWanChannelStatus {
    pub rci_id: String,
    pub name: String,
    pub kind: WanKind,
    pub linux_iface: String,
    pub ipv4: String,
    pub gateway: String,
    pub slot: u8,
    pub table_id: u32,
    pub fwmark_hex: String,
    pub enabled: bool,
    pub state: WanChannelState,
    pub flapping: bool,
    pub rx_mbps: f64,
    pub tx_mbps: f64,
    pub rtt_ms: Option<u32>,
    pub loss_pct: u8,
    pub manual_weight: u8,
    pub effective_weight: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vk_streams: Option<u32>,
    #[serde(default)]
    pub vk_excluded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MultiWanStatus {
    pub enabled: bool,
    pub mode: MultiWanWeightMode,
    pub single_ip_subscriptions: bool,
    pub active_count: usize,
    pub total_rx_mbps: f64,
    pub total_tx_mbps: f64,
    pub wan_marks_spec: String,
    pub gateway_collision_warning: Option<String>,
    pub last_reconcile_ts: i64,
    pub last_error: Option<String>,
    pub channels: Vec<MultiWanChannelStatus>,
}

pub fn format_wan_marks_spec(routes: &[ActiveWanRoute]) -> String {
    routes
        .iter()
        .filter(|r| r.weight > 0)
        .map(|r| {
            let hex = mark_hex(r.wan.fwmark);
            if r.wan.ipv4.is_empty() {
                format!("{hex}:{}", r.weight)
            } else {
                format!("{hex}:{}@{}", r.weight, r.wan.ipv4)
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Плавный CPU-предохранитель для авто-масштабирования потоков csqtt-client (гистерезис >90% >30с).
#[derive(Debug, Clone, Default)]
pub struct CpuAutoScaleGuard {
    pub current_workers: Option<usize>,
    pub high_cpu_since: Option<Instant>,
    pub last_step_at: Option<Instant>,
}

/// Ограничивает число потоков авто-масштабирования (AUD-25):
/// - для TCP-транспорта не превышает `TCP_AUTO_WORKERS_CAP` (10);
/// - с учётом числа активных VK-ссылок/звонков не превышает `groups * WORKERS_PER_GROUP` (10 на группу).
pub fn clamp_auto_workers_for_vkturn(desired: usize, vk_cfg: &crate::config::VkTurnConfig) -> usize {
    clamp_auto_workers_for_vkturn_with_transport(desired, vk_cfg, &vk_cfg.turn_transport)
}

pub fn clamp_auto_workers_for_vkturn_with_transport(
    desired: usize,
    vk_cfg: &crate::config::VkTurnConfig,
    active_transport: &str,
) -> usize {
    let mut out = desired.max(1);
    let manual_links = vk_cfg.links.iter().filter(|l| !l.trim().is_empty()).count();
    let is_auto_js = vk_cfg.auth_mode != "manual"
        && crate::vkturn::normalize_vk_hash_mode(&vk_cfg.vk_hash_mode) == "auto_js";
    let group_count = if manual_links > 0 && vk_cfg.auth_mode == "manual" {
        manual_links
    } else if crate::vkturn::selected_vk_token(vk_cfg).is_some()
        || (is_auto_js && !vk_cfg.vk_js_bootstrap.trim().is_empty())
    {
        let start_workers = crate::vkturn::effective_workers_for_transport(vk_cfg, active_transport);
        crate::vkturn::call_count_for_workers(start_workers)
    } else {
        manual_links
    };
    if group_count > 0 {
        let group_cap = group_count.saturating_mul(crate::vkturn::WORKERS_PER_GROUP as usize);
        out = out.min(group_cap);
    }
    if active_transport.eq_ignore_ascii_case("tcp") {
        out = out.min(crate::vkturn::TCP_AUTO_WORKERS_CAP as usize);
    }
    out
}

impl CpuAutoScaleGuard {
    pub fn target_cap(active_wans: usize, fallback_workers: usize) -> usize {
        if active_wans >= 3 {
            AUTO_SCALE_MAX_WORKERS
        } else if active_wans == 2 {
            50
        } else {
            fallback_workers.max(10)
        }
    }

    pub fn evaluate(
        &mut self,
        active_wans: usize,
        cpu_pct: f64,
        fallback_workers: usize,
        now: Instant,
    ) -> usize {
        if active_wans < 2 {
            self.high_cpu_since = None;
            self.last_step_at = None;
            self.current_workers = Some(fallback_workers);
            return fallback_workers;
        }

        let cap = Self::target_cap(active_wans, fallback_workers);
        let floor = AUTO_SCALE_MIN_WORKERS.min(cap);
        let cur = self.current_workers.unwrap_or(cap).clamp(floor, cap);

        if cpu_pct > CPU_HIGH_THRESHOLD {
            let since = *self.high_cpu_since.get_or_insert(now);
            let held_over_30s = now.saturating_duration_since(since) >= Duration::from_secs(CPU_HIGH_HOLD_SECS);
            let step_ready = self
                .last_step_at
                .map(|t| now.saturating_duration_since(t) >= Duration::from_secs(CPU_STEP_INTERVAL_SECS))
                .unwrap_or(true);
            if held_over_30s && step_ready && cur > floor {
                let next = cur.saturating_sub(CPU_SCALE_STEP).max(floor);
                self.last_step_at = Some(now);
                self.current_workers = Some(next);
                return next;
            }
            self.current_workers = Some(cur);
            return cur;
        }

        self.high_cpu_since = None;
        if cpu_pct < CPU_LOW_THRESHOLD && cur < cap {
            let step_ready = self
                .last_step_at
                .map(|t| now.saturating_duration_since(t) >= Duration::from_secs(CPU_STEP_INTERVAL_SECS))
                .unwrap_or(true);
            if step_ready {
                let next = cur.saturating_add(CPU_SCALE_STEP).min(cap);
                self.last_step_at = Some(now);
                self.current_workers = Some(next);
                return next;
            }
        }

        self.current_workers = Some(cur);
        cur
    }
}

pub const VK_ZERO_STREAM_THRESHOLD: Duration = Duration::from_secs(30);
pub const VK_EXCLUDED_COOLDOWN: Duration = Duration::from_secs(120);

/// Авто-защита VK-туннеля от каналов, где проходит TLS, но оператор режет UDP/TURN:
/// если `focsq` подключён, другой WAN держит >0 потоков, а на этом WAN 0 потоков >30с,
/// временно исключаем канал только из `wan_marks_spec` (Direct не трогаем) на 120с.
#[derive(Debug, Clone, Default)]
pub struct VkZeroStreamGuard {
    zero_since: HashMap<String, Instant>,
    excluded_until: HashMap<String, Instant>,
}

impl VkZeroStreamGuard {
    pub fn reset(&mut self) {
        self.zero_since.clear();
        self.excluded_until.clear();
    }

    pub fn evaluate(
        &mut self,
        active_wans: &[(String, u32)],
        vk_connected: bool,
        wan_streams: &BTreeMap<String, i32>,
        now: Instant,
    ) -> HashSet<String> {
        self.excluded_until.retain(|_, until| now < *until);
        if !vk_connected || active_wans.len() < 2 {
            self.zero_since.clear();
            return HashSet::new();
        }

        let active_ids: HashSet<&str> = active_wans.iter().map(|(id, _)| id.as_str()).collect();
        self.zero_since.retain(|id, _| active_ids.contains(id.as_str()));

        let stream_counts: Vec<(&str, u32)> = active_wans
            .iter()
            .map(|(id, mark)| {
                let cnt = wan_streams
                    .get(&mark_hex(*mark))
                    .copied()
                    .unwrap_or(0)
                    .max(0) as u32;
                (id.as_str(), cnt)
            })
            .collect();

        let any_healthy = stream_counts.iter().any(|(_, cnt)| *cnt > 0);
        if !any_healthy {
            self.zero_since.clear();
            return HashSet::new();
        }

        let mut newly_excluded: Vec<String> = Vec::new();
        for &(id, cnt) in &stream_counts {
            if self.excluded_until.contains_key(id) {
                continue;
            }
            if cnt > 0 {
                self.zero_since.remove(id);
            } else {
                let since = *self.zero_since.entry(id.to_string()).or_insert(now);
                if now.saturating_duration_since(since) >= VK_ZERO_STREAM_THRESHOLD {
                    self.excluded_until
                        .insert(id.to_string(), now + VK_EXCLUDED_COOLDOWN);
                    self.zero_since.remove(id);
                    newly_excluded.push(id.to_string());
                }
            }
        }

        let mut excluded: HashSet<String> = active_wans
            .iter()
            .filter(|(id, _)| self.excluded_until.contains_key(id))
            .map(|(id, _)| id.clone())
            .collect();

        // Инвариант: всегда оставляем минимум один WAN в VK-туннеле
        if excluded.len() >= active_wans.len() {
            if let Some((keep_id, _)) = stream_counts
                .iter()
                .max_by_key(|(_, cnt)| *cnt)
            {
                excluded.remove(*keep_id);
                self.excluded_until.remove(*keep_id);
            }
        }
        let _ = newly_excluded;
        excluded
    }
}

/// Перенормирует веса маршрутов до суммы 100 (для формирования `wan_marks_spec` после исключения WAN).
pub fn renormalize_routes_for_vk(
    routes: &[ActiveWanRoute],
    excluded_ids: &HashSet<String>,
) -> Vec<ActiveWanRoute> {
    let mut kept: Vec<ActiveWanRoute> = routes
        .iter()
        .filter(|r| !excluded_ids.contains(&r.wan.rci_id) && r.weight > 0)
        .cloned()
        .collect();
    if kept.is_empty() {
        return routes.to_vec();
    }
    let sum: u32 = kept.iter().map(|r| u32::from(r.weight)).sum();
    if sum == 100 || sum == 0 {
        return kept;
    }
    let mut assigned = 0u32;
    for r in &mut kept {
        let scaled = ((u32::from(r.weight) * 100) / sum).max(1);
        r.weight = scaled.min(100) as u8;
        assigned += u32::from(r.weight);
    }
    if assigned != 100 {
        if let Some(first) = kept.first_mut() {
            let diff = 100i32 - assigned as i32;
            first.weight = (i32::from(first.weight) + diff).clamp(1, 100) as u8;
        }
    }
    kept
}

#[derive(Default)]
struct SupervisorRuntime {
    health: HashMap<String, ChannelHealthEntry>,
    prev_active_wans: HashMap<String, (String, u32)>,
    pinned_wan_slots: HashMap<String, u8>,
    last_plan: Option<RoutingPlan>,
    last_wan_marks_spec: String,
    last_auto_workers: Option<usize>,
    last_vkturn_run_generation: u64,
    cpu_guard: CpuAutoScaleGuard,
    vk_zero_guard: VkZeroStreamGuard,
    last_vk_excluded: HashSet<String>,
    dns_cache: HashMap<String, (Instant, Vec<String>)>,
    xt_statistic_ok: Option<bool>,
    ipset_ok: Option<bool>,
    ecmp_ok: Option<bool>,
    committed_auto_weights: Vec<(String, u8)>,
    last_auto_weight_commit: Option<Instant>,
    #[cfg(target_os = "linux")]
    prev_cpu: Option<(u64, u64)>,
}

pub struct MultiWanManager {
    status: RwLock<MultiWanStatus>,
    runtime: Mutex<SupervisorRuntime>,
    reconcile_lock: Mutex<()>,
    reconcile_notify: Notify,
    pub autotune: Arc<autotune::AutoTuneManager>,
}

impl MultiWanManager {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            status: RwLock::new(MultiWanStatus::default()),
            runtime: Mutex::new(SupervisorRuntime::default()),
            reconcile_lock: Mutex::new(()),
            reconcile_notify: Notify::new(),
            autotune: autotune::AutoTuneManager::new(),
        })
    }

    pub async fn status(&self) -> MultiWanStatus {
        self.status.read().await.clone()
    }

    pub async fn current_wan_marks_spec(&self) -> String {
        self.status.read().await.wan_marks_spec.clone()
    }

    pub async fn live_wan_ips(&self) -> Vec<String> {
        let st = self.status.read().await;
        if !st.enabled {
            return Vec::new();
        }
        let mut ips = Vec::new();
        for ch in &st.channels {
            if !ch.ipv4.is_empty()
                && (ch.state == WanChannelState::Online || ch.effective_weight > 0)
                && !ips.contains(&ch.ipv4)
            {
                ips.push(ch.ipv4.clone());
            }
        }
        ips
    }

    pub fn trigger_reconcile(&self) {
        self.reconcile_notify.notify_one();
    }

    pub fn spawn_supervisor(state: AppState) {
        const DISABLED_RECONCILE_INTERVAL: Duration = Duration::from_secs(30);
        let cancel = crate::shutdown::global();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(SUPERVISOR_INTERVAL);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut last_disabled_reconcile: Option<Instant> = None;
            loop {
                let notified = tokio::select! {
                    _ = cancel.cancelled() => break,
                    _ = interval.tick() => false,
                    _ = state.multiwan.reconcile_notify.notified() => true,
                };
                if cancel.is_cancelled() {
                    break;
                }
                let mw_enabled = state.cfg_snapshot().await.multiwan.enabled;
                if !mw_enabled && !notified {
                    let now = Instant::now();
                    if last_disabled_reconcile
                        .is_some_and(|prev| now.saturating_duration_since(prev) < DISABLED_RECONCILE_INTERVAL)
                    {
                        continue;
                    }
                    last_disabled_reconcile = Some(now);
                } else {
                    last_disabled_reconcile = None;
                }
                let _ = state.multiwan.reconcile_inner(&state, true, false).await;
            }
        });
    }

    pub async fn reconcile_now(&self, state: &AppState) -> MultiWanStatus {
        self.reconcile_inner(state, false, false).await
    }

    pub async fn run_probe_now(&self, state: &AppState) -> MultiWanStatus {
        self.reconcile_inner(state, true, true).await
    }

    pub async fn shutdown(&self) {
        // BUG-172: сериализуемся с reconcile_inner и сбрасываем last_plan, чтобы следующий reconcile переприменил план.
        let _guard = self.reconcile_lock.lock().await;
        self.runtime.lock().await.last_plan = None;
        teardown_routing().await;
    }

    async fn reconcile_inner(
        &self,
        state: &AppState,
        run_probes: bool,
        manual_probe: bool,
    ) -> MultiWanStatus {
        let _guard = self.reconcile_lock.lock().await;
        let cfg = state.cfg_snapshot().await;
        let mw_cfg = &cfg.multiwan;

        let (mut discovered, lan_cidrs) = discover_wans(&state.http, &cfg).await;
        {
            let mut rt = self.runtime.lock().await;
            crate::multiwan::discovery::assign_stable_wan_slots(&mut discovered, &mut rt.pinned_wan_slots);
        }
        let gateway_collision_warning = detect_gateway_collision(&discovered);
        let net_dev_raw = read_proc_net_dev().await;
        let net_counters = parse_proc_net_dev(&net_dev_raw);
        let now = Instant::now();

        let panel_port = std::env::var("XKEEN_ROUTE_PORT")
            .ok()
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(1001);

        let (all_proxy_hosts, paid_proxy_hosts) = if mw_cfg.enabled {
            collect_proxy_hosts_from_files(
                std::path::Path::new(&cfg.mihomo.config_path),
                &cfg.mobile_provider_urls,
            )
            .await
        } else {
            (Vec::new(), Vec::new())
        };

        let cached_dns = {
            let rt = self.runtime.lock().await;
            rt.dns_cache.clone()
        };
        let (all_proxy_ips, updated_dns) = if mw_cfg.enabled {
            let hosts_to_resolve = prioritize_proxy_hosts_for_dns(
                &paid_proxy_hosts,
                &all_proxy_hosts,
                mw_cfg.single_ip_subscriptions,
                MAX_DNS_RESOLVE_HOSTS,
            );
            resolve_hosts_cached(&hosts_to_resolve, cached_dns, now).await
        } else {
            (HashMap::new(), HashMap::new())
        };

        // Канарейки запускаем параллельно без удержания runtime lock.
        // При ручном test-probe пробы идут даже до включения Multi-WAN (через bind(wan.ipv4) + таблицу ndm).
        let probe_results: Vec<(String, WanProbeOutcome)> = if (run_probes && mw_cfg.enabled) || manual_probe {
            let futs = discovered.iter().map(|w| {
                let id = w.rci_id.clone();
                let mark = if mw_cfg.enabled { w.fwmark } else { 0 };
                let ip = w.ipv4.clone();
                let iface = w.linux_iface.clone();
                async move {
                    let res = probe_wan_canary_detailed(
                        mark,
                        if ip.is_empty() { None } else { Some(ip.as_str()) },
                        if iface.is_empty() { None } else { Some(iface.as_str()) },
                    )
                    .await;
                    (id, res)
                }
            });
            futures_util::future::join_all(futs).await
        } else {
            Vec::new()
        };
        let probe_map: HashMap<String, WanProbeOutcome> = probe_results.into_iter().collect();

        // Снимок состояния VK-туннеля для авто-защиты от каналов с заблокированным UDP/TURN
        let (vk_connected, vk_wan_streams) = {
            let vk_rt = state.vkturn.rt.read().await;
            (
                vk_rt.phase == crate::vkturn::VkTurnPhase::Connected,
                vk_rt.wan_streams.clone(),
            )
        };

        // Запускаем системные пробы (subprocess) ВНЕ runtime lock (Atomicity #8).
        let (need_xt, need_ipset, need_ecmp) = if mw_cfg.enabled {
            let rt = self.runtime.lock().await;
            (
                rt.xt_statistic_ok.is_none(),
                rt.ipset_ok.is_none(),
                rt.ecmp_ok.is_none(),
            )
        } else {
            (false, false, false)
        };
        let probed_xt = if need_xt {
            Some(probe_xt_statistic().await)
        } else {
            None
        };
        let probed_ipset = if need_ipset {
            Some(probe_ipset_available().await)
        } else {
            None
        };
        let probed_ecmp = if need_ecmp {
            Some(probe_ecmp_nexthop_supported().await)
        } else {
            None
        };
        let main_default_iface = if mw_cfg.enabled {
            detect_main_default_iface().await
        } else {
            None
        };

        let (channels_status, active_routes, dropped_wans, plan, wan_marks_spec, prev_spec) = {
            let mut rt = self.runtime.lock().await;
            if mw_cfg.enabled {
                rt.dns_cache = updated_dns;
                // Периодическая очистка устаревших записей DNS-кэша (BUG-056)
                rt.dns_cache.retain(|_, (ts, ips)| {
                    let ttl = if ips.is_empty() { DNS_NEGATIVE_CACHE_TTL } else { DNS_CACHE_TTL };
                    now.saturating_duration_since(*ts) < ttl
                });
                if rt.dns_cache.len() > MAX_DNS_CACHE_ENTRIES {
                    rt.dns_cache.clear();
                }
            }
            if let Some(v) = probed_xt {
                rt.xt_statistic_ok = Some(v);
            }
            if let Some(v) = probed_ipset {
                rt.ipset_ok = Some(v);
            }
            if let Some(v) = probed_ecmp {
                rt.ecmp_ok = Some(v);
            }
            let use_statistic = rt.xt_statistic_ok.unwrap_or(true);
            let use_ipset = rt.ipset_ok.unwrap_or(true);
            let ecmp_supported = rt.ecmp_ok.unwrap_or(true);

            let mut snapshots = Vec::with_capacity(discovered.len());
            let discovered_ids: HashSet<&str> = discovered.iter().map(|w| w.rci_id.as_str()).collect();
            rt.health.retain(|id, _| discovered_ids.contains(id.as_str()));
            for wan in &discovered {
                let entry = rt.health.entry(wan.rci_id.clone()).or_default();
                entry.update_counters(net_counters.get(&wan.linux_iface), now);
                if let Some(outcome) = probe_map.get(&wan.rci_id) {
                    entry.record_probe_outcome_detailed(outcome, now, manual_probe);
                }
                snapshots.push(entry.snapshot());
            }

            let cfg_map: HashMap<&str, (bool, u8)> = mw_cfg
                .channels
                .iter()
                .map(|c| (c.rci_id.as_str(), (c.enabled, c.weight.min(100))))
                .collect();

            let inputs: Vec<WeightedChannelInput<'_>> = discovered
                .iter()
                .zip(snapshots.iter())
                .map(|(wan, health)| {
                    let (enabled, manual_weight) = cfg_map
                        .get(wan.rci_id.as_str())
                        .copied()
                        .unwrap_or((true, 50));
                    WeightedChannelInput {
                        wan,
                        health,
                        enabled,
                        manual_weight,
                    }
                })
                .collect();

            let mut computed = compute_effective_weights(&inputs, mw_cfg.mode);

            if mw_cfg.enabled && mw_cfg.mode == MultiWanWeightMode::Auto {
                let candidate: Vec<(String, u8)> = discovered
                    .iter()
                    .zip(computed.iter())
                    .filter(|(_, comp)| comp.effective_weight > 0)
                    .map(|(wan, comp)| (wan.rci_id.clone(), comp.effective_weight))
                    .collect();
                let elapsed = rt
                    .last_auto_weight_commit
                    .map(|t| now.saturating_duration_since(t))
                    .unwrap_or(Duration::from_secs(3600));
                if should_commit_auto_weights(
                    &rt.committed_auto_weights,
                    &candidate,
                    elapsed,
                    10,
                    Duration::from_secs(30),
                ) {
                    rt.committed_auto_weights = candidate;
                    rt.last_auto_weight_commit = Some(now);
                } else if !rt.committed_auto_weights.is_empty() {
                    for (wan, comp) in discovered.iter().zip(computed.iter_mut()) {
                        if let Some((_, committed_w)) = rt
                            .committed_auto_weights
                            .iter()
                            .find(|(id, _)| id == &wan.rci_id)
                        {
                            comp.effective_weight = *committed_w;
                        }
                    }
                }
            } else {
                rt.committed_auto_weights.clear();
                rt.last_auto_weight_commit = None;
            }

            if manual_probe || !mw_cfg.enabled {
                rt.vk_zero_guard.reset();
            }

            let mut channels_status = Vec::with_capacity(discovered.len());
            let mut active_routes = Vec::new();
            let mut current_active_map: HashMap<String, (String, u32)> = HashMap::new();

            for ((wan, _health), comp) in discovered
                .iter()
                .zip(snapshots.iter())
                .zip(computed.iter())
            {
                if mw_cfg.enabled && comp.effective_weight > 0 {
                    active_routes.push(ActiveWanRoute {
                        wan: wan.clone(),
                        weight: comp.effective_weight,
                    });
                    current_active_map.insert(wan.rci_id.clone(), (wan.ipv4.clone(), wan.fwmark));
                }
            }

            let active_wan_pairs: Vec<(String, u32)> = active_routes
                .iter()
                .map(|r| (r.wan.rci_id.clone(), r.wan.fwmark))
                .collect();
            let vk_excluded_ids = rt.vk_zero_guard.evaluate(
                &active_wan_pairs,
                mw_cfg.enabled && cfg.vkturn.enabled && vk_connected,
                &vk_wan_streams,
                now,
            );
            for newly_ex in vk_excluded_ids.difference(&rt.last_vk_excluded) {
                if let Some(w) = discovered.iter().find(|w| &w.rci_id == newly_ex) {
                    crate::log_w!(
                        "[MULTI-WAN] Канал {} ({}): 0 потоков VK-туннеля >30с (UDP/TURN недоступен) — перекидываю 100% потоков VK на живые WAN (Direct не затронут)",
                        w.name,
                        w.linux_iface
                    );
                }
            }
            rt.last_vk_excluded = vk_excluded_ids.clone();

            for ((wan, health), comp) in discovered
                .iter()
                .zip(snapshots.iter())
                .zip(computed.iter())
            {
                let (enabled, manual_weight) = cfg_map
                    .get(wan.rci_id.as_str())
                    .copied()
                    .unwrap_or((true, 50));
                let fwmark_hex = mark_hex(wan.fwmark);
                let vk_streams = if mw_cfg.enabled && cfg.vkturn.enabled && vk_connected {
                    vk_wan_streams
                        .get(&fwmark_hex)
                        .map(|&v| v.max(0) as u32)
                        .or((comp.effective_weight > 0).then_some(0))
                } else {
                    None
                };
                let vk_excluded = vk_excluded_ids.contains(&wan.rci_id);
                let probe_reason = if health.probe_reason.is_some() {
                    health.probe_reason.clone()
                } else if vk_excluded {
                    Some("vk_udp_blocked".to_string())
                } else {
                    None
                };
                channels_status.push(MultiWanChannelStatus {
                    rci_id: wan.rci_id.clone(),
                    name: wan.name.clone(),
                    kind: wan.kind,
                    linux_iface: wan.linux_iface.clone(),
                    ipv4: wan.ipv4.clone(),
                    gateway: wan.gateway.clone(),
                    slot: wan.slot,
                    table_id: wan.table_id,
                    fwmark_hex,
                    enabled,
                    state: comp.display_state,
                    flapping: health.flapping,
                    rx_mbps: health.rx_mbps,
                    tx_mbps: health.tx_mbps,
                    rtt_ms: health.rtt_ms,
                    loss_pct: health.loss_pct,
                    manual_weight,
                    effective_weight: comp.effective_weight,
                    probe_reason,
                    vk_streams,
                    vk_excluded,
                });
            }

            // BUG-054: сбрасываем conntrack не только для исчезнувших WAN, но и для rci_id со сменившимся fwmark/IP
            let dropped: Vec<(String, u32)> = rt
                .prev_active_wans
                .iter()
                .filter(|(id, prev)| current_active_map.get(*id) != Some(*prev))
                .map(|(_, v)| v.clone())
                .collect();
            rt.prev_active_wans = current_active_map;

            let vk_routes = renormalize_routes_for_vk(&active_routes, &vk_excluded_ids);
            let spec = if mw_cfg.enabled {
                format_wan_marks_spec(&vk_routes)
            } else {
                String::new()
            };

            let single_ip_targets = if mw_cfg.enabled && mw_cfg.single_ip_subscriptions {
                flatten_resolved_ips(&paid_proxy_hosts, &all_proxy_ips)
            } else {
                Vec::new()
            };
            let proxy_server_targets = if mw_cfg.enabled {
                flatten_resolved_ips(&all_proxy_hosts, &all_proxy_ips)
            } else {
                Vec::new()
            };

            let mut mgmt_ports = DEFAULT_MANAGEMENT_PORTS.to_vec();
            if !mgmt_ports.contains(&panel_port) {
                mgmt_ports.push(panel_port);
            }

            let plan = if mw_cfg.enabled {
                Some(
                    build_routing_plan_full(
                        active_routes.clone(),
                        lan_cidrs,
                        single_ip_targets,
                        proxy_server_targets,
                        use_statistic,
                        use_ipset,
                        mgmt_ports,
                    )
                    .with_ecmp_supported(ecmp_supported)
                    .with_main_default_iface(main_default_iface),
                )
            } else {
                None
            };

            let prev_spec = rt.last_wan_marks_spec.clone();
            (channels_status, active_routes, dropped, plan, spec, prev_spec)
        };

        // Сбрасываем conntrack только для упавших WAN-каналов
        for (dead_ip, dead_mark) in dropped_wans {
            flush_conntrack_for_dropped_wan(&dead_ip, dead_mark).await;
        }

        // Применяем или идемпотентно чиним Linux-маршрутизацию после сброса ndm
        let mut last_error = None;
        match plan {
            Some(ref new_plan) => {
                let need_apply = {
                    let rt = self.runtime.lock().await;
                    rt.last_plan.as_ref() != Some(new_plan)
                };
                if need_apply {
                    if let Err(e) = apply_routing_plan(new_plan, panel_port).await {
                        crate::log_e!("[MULTI-WAN] Ошибка применения маршрутизации: {e}");
                        last_error = Some(e);
                    } else {
                        self.runtime.lock().await.last_plan = Some(new_plan.clone());
                    }
                } else {
                    let integrity = inspect_routing_integrity(new_plan).await;
                    if !integrity.is_intact() {
                        crate::log_w!(
                            "[MULTI-WAN] Обнаружен сброс маршрутизации ndm ({integrity:?}) — выполняю саморемонт без сброса счётчиков"
                        );
                        if let Err(e) = repair_routing_in_place(new_plan, &integrity, panel_port).await {
                            crate::log_e!("[MULTI-WAN] Ошибка саморемонта маршрутизации: {e}");
                            last_error = Some(e);
                        }
                    }
                }
            }
            None => {
                let had_plan = self.runtime.lock().await.last_plan.take().is_some();
                if had_plan {
                    teardown_routing().await;
                }
            }
        }

        // Без перезапуска csq0 (если --wan-marks уже активен): шлём WAN_MARKS| только при изменении;
        // если csqtt-client был запущен без --wan-marks — безопасно синхронизируем/перезапустим 1 раз.
        if wan_marks_spec != prev_spec
            || (!wan_marks_spec.is_empty() && state.vkturn.needs_wan_marks_restart().await)
        {
            self.runtime.lock().await.last_wan_marks_spec = wan_marks_spec.clone();
            state.vkturn.sync_wan_marks(&wan_marks_spec, state).await;
        }

        // Плавное авто-масштабирование потоков csqtt-client (гистерезис >90% >30с)
        if mw_cfg.enabled && cfg.vkturn.enabled && cfg.vkturn.streams == 0 {
            let cpu_pct = self.sample_cpu_percent().await;
            let active_len = active_routes.len();
            let (active_transport, vk_run_gen) = {
                let vk_rt = state.vkturn.rt.read().await;
                (vk_rt.active_transport, vk_rt.run_generation)
            };
            let fallback_workers = crate::vkturn::effective_workers_for_transport(
                &cfg.vkturn,
                active_transport,
            ) as usize;
            let mut rt = self.runtime.lock().await;
            if rt.last_vkturn_run_generation != vk_run_gen {
                rt.last_vkturn_run_generation = vk_run_gen;
                rt.last_auto_workers = None;
                rt.cpu_guard.current_workers = None;
            }
            let raw_desired = rt.cpu_guard.evaluate(active_len, cpu_pct, fallback_workers, now);
            let desired_workers = clamp_auto_workers_for_vkturn_with_transport(
                raw_desired,
                &cfg.vkturn,
                active_transport,
            );
            if rt.last_auto_workers != Some(desired_workers) {
                rt.last_auto_workers = Some(desired_workers);
                drop(rt);
                state.vkturn.send_scale_workers(desired_workers).await;
            }
        }

        let total_rx_mbps =
            (channels_status.iter().map(|c| c.rx_mbps).sum::<f64>() * 100.0).round() / 100.0;
        let total_tx_mbps =
            (channels_status.iter().map(|c| c.tx_mbps).sum::<f64>() * 100.0).round() / 100.0;

        let new_status = MultiWanStatus {
            enabled: mw_cfg.enabled,
            mode: mw_cfg.mode,
            single_ip_subscriptions: mw_cfg.single_ip_subscriptions,
            active_count: active_routes.len(),
            total_rx_mbps,
            total_tx_mbps,
            wan_marks_spec,
            gateway_collision_warning,
            last_reconcile_ts: chrono::Utc::now().timestamp(),
            last_error,
            channels: channels_status,
        };
        *self.status.write().await = new_status.clone();
        new_status
    }

    async fn sample_cpu_percent(&self) -> f64 {
        #[cfg(target_os = "linux")]
        {
            if let Ok(raw) = tokio::fs::read_to_string("/proc/stat").await {
                if let Some(line) = raw.lines().next() {
                    let nums: Vec<u64> = line
                        .split_whitespace()
                        .skip(1)
                        .filter_map(|s| s.parse::<u64>().ok())
                        .collect();
                    if nums.len() >= 4 {
                        let idle = nums[3] + nums.get(4).copied().unwrap_or(0);
                        let total: u64 = nums.iter().sum();
                        let mut rt = self.runtime.lock().await;
                        let pct = if let Some((prev_idle, prev_total)) = rt.prev_cpu {
                            let d_total = total.saturating_sub(prev_total);
                            let d_idle = idle.saturating_sub(prev_idle);
                            if d_total > 0 {
                                ((d_total.saturating_sub(d_idle)) as f64 / d_total as f64) * 100.0
                            } else {
                                0.0
                            }
                        } else {
                            0.0
                        };
                        rt.prev_cpu = Some((idle, total));
                        return pct;
                    }
                }
            }
        }
        0.0
    }
}

async fn read_proc_net_dev() -> String {
    #[cfg(target_os = "linux")]
    {
        tokio::fs::read_to_string("/proc/net/dev")
            .await
            .unwrap_or_default()
    }
    #[cfg(not(target_os = "linux"))]
    {
        String::new()
    }
}

fn is_usable_proxy_host(raw: &str) -> bool {
    let h = raw.trim().trim_matches(|c| c == '"' || c == '\'');
    if h.is_empty() || h.eq_ignore_ascii_case("localhost") {
        return false;
    }
    if let Ok(ip) = h.parse::<std::net::Ipv4Addr>() {
        return !ip.is_loopback() && !ip.is_private() && !ip.is_unspecified() && !ip.is_link_local();
    }
    !h.contains(' ') && !h.contains(':')
}

/// Ищет ключ `server:` вне кавычек (начало строки / после `-`, `{`, `,`), возвращает смещение сразу после двоеточия (BUG-172).
fn find_server_key_value_start(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut in_quote: Option<u8> = None;
    let mut expect_key = true;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if b == b'\\' && q == b'"' {
                i += 2;
                continue;
            }
            if b == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => {
                in_quote = Some(b);
                expect_key = false;
            }
            b'-' if i == 0 || bytes[i - 1] == b' ' || bytes[i - 1] == b'\t' => expect_key = true,
            b'{' | b',' => expect_key = true,
            b' ' | b'\t' => {}
            b'#' if i == 0 || bytes[i - 1] == b' ' => return None,
            _ => {
                if expect_key && line[i..].starts_with("server:") {
                    return Some(i + "server:".len());
                }
                expect_key = false;
            }
        }
        i += 1;
    }
    None
}

/// Извлекает значения `server:` из секции `proxies:` (или файла провайдера `proxies:`), поддерживая flow и block YAML.
pub fn extract_proxy_servers_from_yaml(yaml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_proxies = false;

    for line in yaml.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 && !trimmed.starts_with('-') {
            in_proxies = trimmed.starts_with("proxies:");
            continue;
        }
        if !in_proxies {
            continue;
        }

        // Flow-формат: - { name: ..., server: example.com, port: 443 }
        if let Some(vpos) = find_server_key_value_start(trimmed) {
            let after = trimmed[vpos..].trim_start();
            let val = if let Some(q) = after.chars().next().filter(|c| *c == '"' || *c == '\'') {
                after[1..].split(q).next().unwrap_or("").trim()
            } else {
                after
                    .split([',', '}', '#'])
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_matches(['"', '\''])
            };
            if is_usable_proxy_host(val) && !out.iter().any(|x| x == val) {
                out.push(val.to_string());
            }
        }
    }
    out
}

/// Собирает хосты прокси-серверов из `config.yaml` и `providers/*.yaml`.
/// Возвращает `(all_proxy_hosts, paid_proxy_hosts)`.
pub async fn collect_proxy_hosts_from_files(
    mihomo_config_path: &std::path::Path,
    mobile_provider_urls: &HashMap<String, String>,
) -> (Vec<String>, Vec<String>) {
    let mut all_hosts: Vec<String> = Vec::new();
    let mut paid_hosts: Vec<String> = Vec::new();
    let mut push_host = |h: String, is_paid: bool| {
        if !all_hosts.contains(&h) {
            all_hosts.push(h.clone());
        }
        if is_paid && !paid_hosts.contains(&h) {
            paid_hosts.push(h);
        }
    };

    if let Ok(main_yaml) = tokio::fs::read_to_string(mihomo_config_path).await {
        for h in extract_proxy_servers_from_yaml(&main_yaml) {
            push_host(h, true);
        }
    }

    if let Some(cfg_dir) = mihomo_config_path.parent() {
        let providers_dir = cfg_dir.join("providers");
        if let Ok(mut entries) = tokio::fs::read_dir(&providers_dir).await {
            while let Ok(Some(entry)) = entries.next_entry().await {
                let path = entry.path();
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                if !ext.eq_ignore_ascii_case("yaml") && !ext.eq_ignore_ascii_case("yml") {
                    continue;
                }
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                if stem == "__free_sub_probe" {
                    continue;
                }
                let is_paid = stem != "free_wl" && stem != "free_vpn" && stem != "vkturn";
                if let Ok(content) = tokio::fs::read_to_string(&path).await {
                    for h in extract_proxy_servers_from_yaml(&content) {
                        push_host(h, is_paid);
                    }
                }
            }
        }
    }

    for (prov_id, url) in mobile_provider_urls {
        if prov_id == "free_wl" || prov_id == "free_vpn" || prov_id == "vkturn" || prov_id == "__free_sub_probe" {
            continue;
        }
        if let Ok(parsed) = reqwest::Url::parse(url) {
            if let Some(h) = parsed.host_str() {
                if is_usable_proxy_host(h) {
                    push_host(h.to_string(), true);
                }
            }
        }
    }

    (all_hosts, paid_hosts)
}

/// Приоритизирует платные прокси-хосты перед бесплатными в пределах бюджета `limit` (BUG-056),
/// чтобы >=48 бесплатных узлов никогда не вытеснили платные серверы из `SINGLE_IP_SET`.
pub(crate) fn prioritize_proxy_hosts_for_dns(
    paid_hosts: &[String],
    all_hosts: &[String],
    single_ip_subscriptions: bool,
    limit: usize,
) -> Vec<String> {
    let mut out = Vec::with_capacity(limit.min(paid_hosts.len() + all_hosts.len()));
    let mut seen: HashSet<&str> = HashSet::new();
    if single_ip_subscriptions {
        for h in paid_hosts {
            if out.len() >= limit {
                break;
            }
            if seen.insert(h.as_str()) {
                out.push(h.clone());
            }
        }
    }
    for h in all_hosts {
        if out.len() >= limit {
            break;
        }
        if seen.insert(h.as_str()) {
            out.push(h.clone());
        }
    }
    out
}

/// Возвращает `true`, если запись DNS-кэша ещё свежа с учётом короткого негативного TTL для пустых ответов (BUG-056).
pub(crate) fn is_dns_cache_entry_fresh(ts: Instant, ips: &[String], now: Instant) -> bool {
    let ttl = if ips.is_empty() {
        DNS_NEGATIVE_CACHE_TTL
    } else {
        DNS_CACHE_TTL
    };
    now.saturating_duration_since(ts) < ttl
}

async fn resolve_hosts_cached(
    hosts: &[String],
    mut cache: HashMap<String, (Instant, Vec<String>)>,
    now: Instant,
) -> (HashMap<String, Vec<String>>, HashMap<String, (Instant, Vec<String>)>) {
    let mut resolved_map: HashMap<String, Vec<String>> = HashMap::new();
    let mut to_lookup: Vec<String> = Vec::new();

    for host in hosts.iter().take(MAX_DNS_RESOLVE_HOSTS) {
        if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
            resolved_map.insert(host.clone(), vec![ip.to_string()]);
            continue;
        }
        if let Some((ts, ips)) = cache.get(host) {
            if is_dns_cache_entry_fresh(*ts, ips, now) {
                resolved_map.insert(host.clone(), ips.clone());
                continue;
            }
        }
        to_lookup.push(host.clone());
    }

    let futs = to_lookup.into_iter().map(|host| async move {
        let mut ips = Vec::new();
        if let Ok(Ok(addrs)) = tokio::time::timeout(
            Duration::from_millis(800),
            tokio::net::lookup_host((host.as_str(), 443)),
        )
        .await
        {
            for addr in addrs {
                if let std::net::IpAddr::V4(v4) = addr.ip() {
                    let s = v4.to_string();
                    if !ips.contains(&s) {
                        ips.push(s);
                    }
                }
            }
        }
        (host, ips)
    });
    let results = futures_util::future::join_all(futs).await;
    for (host, ips) in results {
        cache.insert(host.clone(), (now, ips.clone()));
        resolved_map.insert(host, ips);
    }

    (resolved_map, cache)
}

fn flatten_resolved_ips(hosts: &[String], map: &HashMap<String, Vec<String>>) -> Vec<String> {
    let mut out = Vec::new();
    for h in hosts {
        if let Some(ips) = map.get(h) {
            for ip in ips {
                if !out.contains(ip) {
                    out.push(ip.clone());
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod multiwan_bug172_tests {
    use super::*;

    #[test]
    fn regression_bug_172_extract_servers_ignores_server_substring_in_name() {
        let yaml = "proxies:\n  - { name: \"My server: DE\", server: 95.164.10.20, port: 443 }\n  - name: \"x server: FR\"\n    server: 8.8.4.4\n  - { name: 'a', server: \"9.9.9.9\" }\n";
        let got = extract_proxy_servers_from_yaml(yaml);
        assert_eq!(got, vec!["95.164.10.20", "8.8.4.4", "9.9.9.9"]);
        assert!(!got.iter().any(|h| h == "DE" || h == "FR"));
    }

    #[test]
    fn regression_bug_172_shutdown_takes_reconcile_lock_and_clears_plan() {
        let src = include_str!("mod.rs");
        let prod = &src[..src.find("mod multiwan_bug172_tests").unwrap_or(src.len())];
        let start = prod.find("pub async fn shutdown(&self)").expect("shutdown");
        let end = prod[start..].find("async fn reconcile_inner").map(|o| start + o).expect("reconcile_inner");
        let body = &prod[start..end];
        assert!(body.contains("reconcile_lock.lock()"));
        assert!(body.contains("last_plan = None"));
    }
}

#[cfg(test)]
mod multiwan_bug056_tests {
    use super::*;

    #[test]
    fn regression_bug_056_paid_hosts_prioritized_over_60_free_and_negative_dns_ttl() {
        let free_hosts: Vec<String> = (0..60).map(|i| format!("free-{i}.example.com")).collect();
        let paid_hosts = vec!["paid-1.example.com".to_string(), "paid-2.example.com".to_string()];
        let selected = prioritize_proxy_hosts_for_dns(&paid_hosts, &free_hosts, true, 48);
        assert_eq!(selected.len(), 48);
        assert_eq!(selected[0], "paid-1.example.com");
        assert_eq!(selected[1], "paid-2.example.com");

        let t0 = Instant::now();
        let t_20s = t0 + Duration::from_secs(20);
        assert!(
            !is_dns_cache_entry_fresh(t0, &[], t_20s),
            "empty DNS failure result must expire after <=15s, not 300s"
        );
        assert!(
            is_dns_cache_entry_fresh(t0, &["1.2.3.4".to_string()], t_20s),
            "positive DNS entry must remain cached for 300s"
        );
    }
}
