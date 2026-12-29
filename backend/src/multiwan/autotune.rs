use portable_atomic::AtomicU64;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::RwLock;

use crate::{
    config::{MultiWanChannelConfig, MultiWanConfig, MultiWanWeightMode, VkTurnConfig},
    log_i, log_w,
    multiwan::health::WanChannelState,
    AppState,
};

/// Встроенный POSIX shell-скрипт замера скорости и CPU (совместим с BusyBox ash).
pub const WAN_BENCH_SCRIPT: &str = include_str!("scripts/wan_bench.sh");

const MAX_AUTOTUNE_TOTAL_SECS: u64 = 300;
const VK_READY_MAX_POLLS: usize = 45;
const VK_READY_POLL_INTERVAL_MS: u64 = 2000;
const VK_CPU_HEADROOM_LIMIT_PCT: f64 = 88.0;
const VK_MIN_GAIN_RATIO: f64 = 1.05;
const DEFAULT_BENCH_DURATION_SECS: u8 = 8;

const DIRECT_URLS: &str = "https://mirror.yandex.ru/ubuntu-releases/24.04.2/ubuntu-24.04.2-live-server-amd64.iso,https://mirror.yandex.ru/centos-stream/9-stream/BaseOS/x86_64/iso/CentOS-Stream-9-latest-x86_64-boot.iso,https://cachefly.cachefly.net/100mb.test";
const TUNNEL_URLS: &str = "https://cachefly.cachefly.net/100mb.test,https://mirror.yandex.ru/ubuntu-releases/24.04.2/ubuntu-24.04.2-live-server-amd64.iso";

#[derive(Debug, Clone, Deserialize)]
pub struct AutoTuneRequest {
    #[serde(default = "default_true")]
    pub auto_apply: bool,
    #[serde(default = "default_true")]
    pub allow_create_vk_links: bool,
    #[serde(default = "default_true")]
    pub test_direct: bool,
    #[serde(default = "default_true")]
    pub test_vkturn: bool,
    #[serde(default = "default_duration")]
    pub duration_secs: u8,
}

impl Default for AutoTuneRequest {
    fn default() -> Self {
        Self {
            auto_apply: true,
            allow_create_vk_links: true,
            test_direct: true,
            test_vkturn: true,
            duration_secs: DEFAULT_BENCH_DURATION_SECS,
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_duration() -> u8 {
    DEFAULT_BENCH_DURATION_SECS
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchSample {
    pub duration_s: u64,
    pub iface: String,
    #[serde(default)]
    pub url: String,
    pub target_mbps: f64,
    pub wan_sum_mbps: f64,
    #[serde(default)]
    pub wan_mbps: BTreeMap<String, f64>,
    pub cpu_avg_pct: f64,
    pub cpu_max_core_pct: f64,
    pub rx_drops: u64,
    pub tx_drops: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WanBenchResult {
    pub rci_id: String,
    pub name: String,
    pub linux_iface: String,
    pub max_mbps: f64,
    pub cpu_max_core_pct: f64,
    pub recommended_weight: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectBenchResult {
    pub total_mbps: f64,
    pub per_wan_mbps: BTreeMap<String, f64>,
    pub sum_of_singles_mbps: f64,
    pub efficiency_pct: f64,
    pub cpu_avg_pct: f64,
    pub cpu_max_core_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VkStepBenchResult {
    pub label: String,
    pub links_count: usize,
    pub streams: u8,
    pub extra_threads: bool,
    pub allow_hash_redistribution: bool,
    pub connected_streams: u32,
    pub csq0_mbps: f64,
    pub wan_sum_mbps: f64,
    pub per_wan_mbps: BTreeMap<String, f64>,
    pub cpu_avg_pct: f64,
    pub cpu_max_core_pct: f64,
    pub rx_drops: u64,
    pub tx_drops: u64,
    pub is_baseline: bool,
    pub is_best: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoTuneRecommendation {
    pub weights: Vec<MultiWanChannelConfig>,
    pub vk_links_count: Option<usize>,
    pub vk_streams: Option<u8>,
    pub vk_extra_threads: Option<bool>,
    pub vk_allow_hash_redistribution: Option<bool>,
    pub vk_baseline_mbps: Option<f64>,
    pub vk_best_mbps: Option<f64>,
    pub direct_total_mbps: Option<f64>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AutoTuneStatus {
    pub running: bool,
    pub generation: u64,
    pub stage: String,
    pub progress_pct: u8,
    pub current_step_label: String,
    pub started_ts: i64,
    pub finished_ts: Option<i64>,
    pub elapsed_secs: u64,
    pub auto_apply: bool,
    pub applied: bool,
    pub log_lines: Vec<String>,
    pub per_wan: Vec<WanBenchResult>,
    pub direct_result: Option<DirectBenchResult>,
    pub vk_steps: Vec<VkStepBenchResult>,
    pub recommendation: Option<AutoTuneRecommendation>,
    pub error: Option<String>,
}

/// Внутренние данные для ручного применения (`POST /api/multiwan/autotune/apply`)
/// без утечки полных ссылок звонков VK в публичный JSON-статус.
#[derive(Debug, Clone, Default)]
struct PendingApplyPayload {
    weights: Vec<MultiWanChannelConfig>,
    vk_links: Option<Vec<String>>,
    /// Желаемое число ссылок при ручном apply (BUG-053): при `auto_apply == false` временные звонки закрываются,
    /// а свежие создаются при ручном `apply_last_recommendation`, чтобы не записывать мёртвые ссылки.
    vk_target_links_count: Option<usize>,
    vk_streams: Option<u8>,
    vk_extra_threads: Option<bool>,
    vk_allow_hash_redistribution: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VkLadderCandidate {
    pub links: usize,
    pub streams: u8,
    pub extra_threads: bool,
    pub allow_hash_redistribution: bool,
}

/// Базовая лестница разгона VK-туннеля (до MAX_LINKS=6, MAX_WORKERS=100).
pub const VK_LADDER_STEPS: &[VkLadderCandidate] = &[
    VkLadderCandidate {
        links: 2,
        streams: 40,
        extra_threads: false,
        allow_hash_redistribution: false,
    },
    VkLadderCandidate {
        links: 3,
        streams: 60,
        extra_threads: false,
        allow_hash_redistribution: false,
    },
    VkLadderCandidate {
        links: 4,
        streams: 80,
        extra_threads: true,
        allow_hash_redistribution: false,
    },
    VkLadderCandidate {
        links: 5,
        streams: 100,
        extra_threads: true,
        allow_hash_redistribution: false,
    },
    VkLadderCandidate {
        links: 6,
        streams: 100,
        extra_threads: true,
        allow_hash_redistribution: true,
    },
];

struct BenchScriptParams<'a> {
    script_path: &'a std::path::Path,
    iface: Option<&'a str>,
    ifaces_csv: &'a str,
    conc: u8,
    dur: u8,
    urls: &'a str,
    gen: u64,
}

pub struct AutoTuneManager {
    status: RwLock<AutoTuneStatus>,
    pending_apply: RwLock<Option<PendingApplyPayload>>,
    running: AtomicBool,
    generation: AtomicU64,
}

impl AutoTuneManager {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            status: RwLock::new(AutoTuneStatus {
                stage: "idle".to_string(),
                ..Default::default()
            }),
            pending_apply: RwLock::new(None),
            running: AtomicBool::new(false),
            generation: AtomicU64::new(0),
        })
    }

    pub async fn status(&self) -> AutoTuneStatus {
        let mut st = self.status.read().await.clone();
        if st.started_ts > 0 {
            let end = st.finished_ts.unwrap_or_else(now_ts);
            st.elapsed_secs = (end - st.started_ts).max(0) as u64;
        }
        st
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn is_cancelled(&self, gen: u64) -> bool {
        self.generation.load(Ordering::SeqCst) != gen
    }

    pub async fn cancel(&self) -> AutoTuneStatus {
        self.generation.fetch_add(1, Ordering::SeqCst);
        {
            let mut st = self.status.write().await;
            if st.running {
                st.current_step_label = "Остановка и откат настроек…".to_string();
                push_log(&mut st.log_lines, "Получена команда остановки теста");
            }
        }
        self.status().await
    }

    pub async fn start(
        self: &Arc<Self>,
        state: AppState,
        req: AutoTuneRequest,
    ) -> Result<AutoTuneStatus, String> {
        if self
            .running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("Авто-тест скорости уже выполняется".to_string());
        }

        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let started = now_ts();
        {
            let mut st = self.status.write().await;
            *st = AutoTuneStatus {
                running: true,
                generation: gen,
                stage: "per_wan".to_string(),
                progress_pct: 3,
                current_step_label: "Подготовка скрипта и каналов…".to_string(),
                started_ts: started,
                finished_ts: None,
                elapsed_secs: 0,
                auto_apply: req.auto_apply,
                applied: false,
                log_lines: vec!["Запуск внутреннего авто-разгона Multi-WAN".to_string()],
                per_wan: Vec::new(),
                direct_result: None,
                vk_steps: Vec::new(),
                recommendation: None,
                error: None,
            };
        }
        *self.pending_apply.write().await = None;

        let mgr = Arc::clone(self);
        tokio::spawn(async move {
            let orig_cfg = state.cfg_snapshot().await;
            let orig_mw = orig_cfg.multiwan.clone();
            let orig_vk = orig_cfg.vkturn.clone();
            // BUG-083: разделяем список созданных звонков VK через Arc<Mutex<...>>, чтобы закрыть их при общем таймауте
            let shared_created_calls: Arc<tokio::sync::Mutex<Vec<(String, String)>>> =
                Arc::new(tokio::sync::Mutex::new(Vec::new()));
            let vk_token = crate::vkturn::selected_vk_token(&orig_vk).map(|s| s.to_string());
            let fut = mgr.run_pipeline(state.clone(), req, gen, Arc::clone(&shared_created_calls));
            let timed_out = tokio::time::timeout(Duration::from_secs(MAX_AUTOTUNE_TOTAL_SECS), fut)
                .await
                .is_err();
            if timed_out {
                log_w!("[MULTIWAN-AUTOTUNE] Превышен общий лимит времени авто-теста, откатываем конфигурации...");
                if let Some(ref tok) = vk_token {
                    let leaked: Vec<String> = {
                        let mut guard = shared_created_calls.lock().await;
                        guard.drain(..).map(|(_, id)| id).collect()
                    };
                    if !leaked.is_empty() {
                        crate::vkturn::finish_vk_calls_batch(&state.http, tok, &leaked).await;
                    }
                }
                rollback_configs(&state, &orig_mw, &orig_vk).await;
            }
            // Гарантированно снимаем флаг running даже при таймауте
            if mgr.running.swap(false, Ordering::SeqCst) {
                let mut st = mgr.status.write().await;
                if st.running {
                    st.running = false;
                    st.finished_ts = Some(now_ts());
                    if st.stage != "done" && st.stage != "cancelled" {
                        st.stage = "error".to_string();
                        if st.error.is_none() {
                            st.error = Some("Превышен общий лимит времени авто-теста".to_string());
                        }
                    }
                }
            }
        });

        Ok(self.status().await)
    }

    pub async fn apply_last_recommendation(&self, state: &AppState) -> Result<AutoTuneStatus, String> {
        if self.is_running() {
            return Err("Дождитесь завершения активного теста".to_string());
        }
        let pending = self
            .pending_apply
            .read()
            .await
            .clone()
            .ok_or_else(|| "Нет сохранённых результатов авто-теста для применения".to_string())?;

        apply_payload_to_router(state, &pending).await?;
        {
            let mut st = self.status.write().await;
            st.applied = true;
            push_log(&mut st.log_lines, "Оптимальные настройки применены");
        }
        Ok(self.status().await)
    }

    async fn update_progress(&self, stage: &str, pct: u8, label: impl Into<String>, log: Option<String>) {
        let mut st = self.status.write().await;
        st.stage = stage.to_string();
        st.progress_pct = pct.min(100);
        st.current_step_label = label.into();
        if let Some(line) = log {
            push_log(&mut st.log_lines, line);
        }
    }

    async fn run_pipeline(
        &self,
        state: AppState,
        req: AutoTuneRequest,
        gen: u64,
        shared_created_calls: Arc<tokio::sync::Mutex<Vec<(String, String)>>>,
    ) {
        let dur = req.duration_secs.clamp(4, 15);
        let orig_cfg = state.cfg_snapshot().await;
        let orig_mw: MultiWanConfig = orig_cfg.multiwan.clone();
        let orig_vk: VkTurnConfig = orig_cfg.vkturn.clone();

        let outcome = self
            .run_pipeline_inner(
                &state,
                PipelineRunCtx {
                    req: &req,
                    gen,
                    dur,
                    orig_mw: &orig_mw,
                    orig_vk: &orig_vk,
                    shared_created_calls: &shared_created_calls,
                },
            )
            .await;

        let cancelled = self.is_cancelled(gen);
        match outcome {
            Ok((rec, payload)) if !cancelled => {
                *self.pending_apply.write().await = Some(payload.clone());
                let mut applied_ok = false;
                let mut apply_err: Option<String> = None;

                if req.auto_apply {
                    self.update_progress(
                        "applying",
                        95,
                        "Применение оптимальной конфигурации…",
                        Some("Автоприменение лучшего профиля…".to_string()),
                    )
                    .await;
                    match apply_payload_to_router(&state, &payload).await {
                        Ok(()) => {
                            applied_ok = true;
                        }
                        Err(e) => {
                            apply_err = Some(e);
                            rollback_configs(&state, &orig_mw, &orig_vk).await;
                        }
                    }
                } else {
                    self.update_progress(
                        "applying",
                        95,
                        "Возврат исходных настроек (режим без автоприменения)…",
                        Some("Откат к исходным настройкам (результат готов к применению)".to_string()),
                    )
                    .await;
                    rollback_configs(&state, &orig_mw, &orig_vk).await;
                }

                let mut st = self.status.write().await;
                st.running = false;
                st.finished_ts = Some(now_ts());
                st.recommendation = Some(rec);
                st.applied = applied_ok;
                if let Some(e) = apply_err {
                    st.stage = "error".to_string();
                    st.error = Some(format!("Ошибка применения: {e}"));
                    push_log(&mut st.log_lines, format!("Ошибка применения, выполнен откат: {e}"));
                } else {
                    st.stage = "done".to_string();
                    st.progress_pct = 100;
                    st.current_step_label = if applied_ok {
                        "Готово: оптимальные настройки применены".to_string()
                    } else {
                        "Готово: нажмите «Применить оптимум»".to_string()
                    };
                    let done_label = st.current_step_label.clone();
                    push_log(&mut st.log_lines, done_label);
                }
            }
            Err(e) if !cancelled => {
                log_w!("Multi-WAN autotune error: {}", e);
                rollback_configs(&state, &orig_mw, &orig_vk).await;
                let mut st = self.status.write().await;
                st.running = false;
                st.finished_ts = Some(now_ts());
                st.stage = "error".to_string();
                st.error = Some(e.clone());
                st.current_step_label = "Ошибка — выполнен откат".to_string();
                push_log(&mut st.log_lines, format!("Ошибка: {e}. Настройки откачены."));
            }
            _ => {
                rollback_configs(&state, &orig_mw, &orig_vk).await;
                let mut st = self.status.write().await;
                st.running = false;
                st.finished_ts = Some(now_ts());
                st.stage = "cancelled".to_string();
                st.current_step_label = "Остановлено пользователем — настройки откачены".to_string();
                push_log(&mut st.log_lines, "Тест отменён, исходные настройки восстановлены");
            }
        }

        self.running.store(false, Ordering::SeqCst);
    }

    async fn run_pipeline_inner(
        &self,
        state: &AppState,
        ctx: PipelineRunCtx<'_>,
    ) -> Result<(AutoTuneRecommendation, PendingApplyPayload), String> {
        let PipelineRunCtx {
            req,
            gen,
            dur,
            orig_mw,
            orig_vk,
            shared_created_calls,
        } = ctx;
        let script_path = deploy_bench_script().await?;
        let mw_status = state.multiwan.reconcile_now(state).await;
        let active_wans: Vec<_> = mw_status
            .channels
            .iter()
            .filter(|c| c.enabled && c.state == WanChannelState::Online && !c.linux_iface.is_empty())
            .cloned()
            .collect();

        if active_wans.is_empty() {
            return Err("Нет активных онлайн-каналов WAN для тестирования".to_string());
        }

        let all_ifaces_csv = active_wans
            .iter()
            .map(|c| c.linux_iface.as_str())
            .collect::<Vec<_>>()
            .join(",");

        // --- ЭТАП 1: Замер каждого модема / WAN по отдельности ---
        let mut per_wan_results: Vec<WanBenchResult> = Vec::new();
        let wan_count = active_wans.len();
        for (idx, ch) in active_wans.iter().enumerate() {
            if self.is_cancelled(gen) {
                return Err("cancelled".to_string());
            }
            let pct = 5 + ((idx as u8) * 30 / (wan_count.max(1) as u8));
            self.update_progress(
                "per_wan",
                pct,
                format!(
                    "Замер канала {}/{}: {} ({})…",
                    idx + 1,
                    wan_count,
                    ch.name,
                    ch.linux_iface
                ),
                Some(format!(
                    "Этап 1: тест канала {} ({}) — {} с",
                    ch.name, ch.linux_iface, dur
                )),
            )
            .await;

            let sample = self
                .run_bench_script(BenchScriptParams {
                    script_path: &script_path,
                    iface: Some(&ch.linux_iface),
                    ifaces_csv: &all_ifaces_csv,
                    conc: 6,
                    dur,
                    urls: DIRECT_URLS,
                    gen,
                })
                .await?;

            let res = WanBenchResult {
                rci_id: ch.rci_id.clone(),
                name: ch.name.clone(),
                linux_iface: ch.linux_iface.clone(),
                max_mbps: sample.target_mbps,
                cpu_max_core_pct: sample.cpu_max_core_pct,
                recommended_weight: 0,
            };
            {
                let mut st = self.status.write().await;
                st.per_wan.push(res.clone());
                push_log(
                    &mut st.log_lines,
                    format!(
                        "  {} ({}): {:.2} Мбит/с (CPU {:.0}%)",
                        ch.name, ch.linux_iface, sample.target_mbps, sample.cpu_max_core_pct
                    ),
                );
            }
            per_wan_results.push(res);
        }

        // Расчёт оптимальных весов пропорционально реальной скорости модемов
        let opt_weights = compute_optimal_weights(&per_wan_results);
        for item in &mut per_wan_results {
            if let Some((_, w)) = opt_weights.iter().find(|(id, _)| id == &item.rci_id) {
                item.recommended_weight = *w;
            }
        }
        {
            let mut st = self.status.write().await;
            st.per_wan = per_wan_results.clone();
        }

        let mut next_channels: Vec<MultiWanChannelConfig> = mw_status
            .channels
            .iter()
            .map(|c| {
                let weight = opt_weights
                    .iter()
                    .find(|(id, _)| id == &c.rci_id)
                    .map(|(_, w)| *w)
                    .unwrap_or(c.manual_weight);
                MultiWanChannelConfig {
                    rci_id: c.rci_id.clone(),
                    weight,
                    enabled: c.enabled,
                }
            })
            .collect();
        if next_channels.is_empty() {
            next_channels = orig_mw.channels.clone();
        }

        // Применяем оптимальные веса временно для проверки Direct и VK-туннеля
        apply_multiwan_weights(state, &next_channels).await?;

        // --- ЭТАП 2: Замер суммарного Direct ---
        let mut direct_result: Option<DirectBenchResult> = None;
        if req.test_direct && !active_wans.is_empty() {
            if self.is_cancelled(gen) {
                return Err("cancelled".to_string());
            }
            self.update_progress(
                "direct",
                40,
                "Замер суммарного Direct (12 потоков по всем каналам)…",
                Some("Этап 2: проверка суммирования Direct (12 потоков)".to_string()),
            )
            .await;

            let sample = self
                .run_bench_script(BenchScriptParams {
                    script_path: &script_path,
                    iface: None,
                    ifaces_csv: &all_ifaces_csv,
                    conc: 12,
                    dur,
                    urls: DIRECT_URLS,
                    gen,
                })
                .await?;
            let sum_singles: f64 = per_wan_results.iter().map(|w| w.max_mbps).sum();
            let eff = if sum_singles > 0.1 {
                (sample.wan_sum_mbps / sum_singles * 100.0).min(150.0)
            } else {
                0.0
            };
            let dr = DirectBenchResult {
                total_mbps: sample.wan_sum_mbps,
                per_wan_mbps: sample.wan_mbps,
                sum_of_singles_mbps: (sum_singles * 100.0).round() / 100.0,
                efficiency_pct: (eff * 10.0).round() / 10.0,
                cpu_avg_pct: sample.cpu_avg_pct,
                cpu_max_core_pct: sample.cpu_max_core_pct,
            };
            {
                let mut st = self.status.write().await;
                st.direct_result = Some(dr.clone());
                push_log(
                    &mut st.log_lines,
                    format!(
                        "  Direct сумма: {:.2} Мбит/с (эффективность {:.0}%, CPU {:.0}%)",
                        dr.total_mbps, dr.efficiency_pct, dr.cpu_max_core_pct
                    ),
                );
            }
            direct_result = Some(dr);
        }

        // --- ЭТАП 3: Адаптивный разгон VK-туннеля (csq0) ---
        let mut vk_steps: Vec<VkStepBenchResult> = Vec::new();
        let mut best_vk_links: Option<Vec<String>> = None;
        let mut best_vk_streams: Option<u8> = None;
        let mut best_vk_extra_threads: Option<bool> = None;
        let mut best_vk_redist: Option<bool> = None;

        if req.test_vkturn && orig_vk.enabled && crate::vkturn::VkTurnManager::core_installed() {
            if self.is_cancelled(gen) {
                return Err("cancelled".to_string());
            }
            self.update_progress(
                "vk_ladder",
                50,
                "VK-туннель: замер текущей базовой скорости…",
                Some("Этап 3: адаптивный разгон VK-туннеля (csq0)".to_string()),
            )
            .await;

            // Ждём готовность текущего csq0 и снимаем базу
            let threads_limit = crate::vkturn::active_profile(orig_vk).and_then(|p| p.threads_limit);
            let base_streams = effective_autotune_vk_streams(
                (crate::vkturn::effective_workers(orig_vk) as u8).max(10),
                threads_limit,
            );
            let base_connected = self.wait_vk_ready(state, base_streams, gen).await;
            let base_sample = self
                .run_bench_script(BenchScriptParams {
                    script_path: &script_path,
                    iface: Some(crate::vkturn::TUN_IFACE),
                    ifaces_csv: &all_ifaces_csv,
                    conc: 8,
                    dur,
                    urls: TUNNEL_URLS,
                    gen,
                })
                .await?;

            let base_step = VkStepBenchResult {
                label: format!(
                    "База ({} ссыл. / {} пот.)",
                    orig_vk.links.len().max(1),
                    base_streams
                ),
                links_count: orig_vk.links.len().max(1),
                streams: base_streams,
                extra_threads: orig_vk.extra_threads,
                allow_hash_redistribution: orig_vk.allow_hash_redistribution,
                connected_streams: base_connected,
                csq0_mbps: base_sample.target_mbps,
                wan_sum_mbps: base_sample.wan_sum_mbps,
                per_wan_mbps: base_sample.wan_mbps,
                cpu_avg_pct: base_sample.cpu_avg_pct,
                cpu_max_core_pct: base_sample.cpu_max_core_pct,
                rx_drops: base_sample.rx_drops,
                tx_drops: base_sample.tx_drops,
                is_baseline: true,
                is_best: false,
            };
            {
                let mut st = self.status.write().await;
                st.vk_steps.push(base_step.clone());
                push_log(
                    &mut st.log_lines,
                    format!(
                        "  VK база ({} ссыл./{} пот.): {:.2} Мбит/с (WAN {:.2}, CPU {:.0}%)",
                        base_step.links_count,
                        base_step.streams,
                        base_step.csq0_mbps,
                        base_step.wan_sum_mbps,
                        base_step.cpu_max_core_pct
                    ),
                );
            }
            vk_steps.push(base_step.clone());

            let mut working_links = orig_vk.links.clone();
            let vk_token = crate::vkturn::selected_vk_token(orig_vk).map(|s| s.to_string());
            let mut prev_best_mbps = base_step.csq0_mbps;
            let mut prev_cpu = base_step.cpu_max_core_pct;
            let mut step_links_map: Vec<Vec<String>> = vec![working_links.clone()];
            let mut tested_pairs: Vec<(usize, u8)> = vec![(base_step.links_count, base_step.streams)];

            // Идём по динамической лестнице пока остаются ресурсы CPU и скорость растёт
            for (s_idx, cand) in VK_LADDER_STEPS.iter().enumerate() {
                if self.is_cancelled(gen) {
                    if let Some(ref tok) = vk_token {
                        let cids: Vec<String> = {
                            let mut guard = shared_created_calls.lock().await;
                            guard.drain(..).map(|(_, id)| id).collect()
                        };
                        crate::vkturn::finish_vk_calls_batch(&state.http, tok, &cids).await;
                    }
                    return Err("cancelled".to_string());
                }
                let cand_streams = effective_autotune_vk_streams(cand.streams, threads_limit);
                // Пропускаем ступени, которые не превосходят текущую базу или уже замерены после ограничения threads_limit
                if (cand.links <= base_step.links_count && cand_streams <= base_step.streams)
                    || tested_pairs.contains(&(cand.links, cand_streams))
                {
                    continue;
                }
                // Если уже упёрлись в CPU на предыдущем шаге — останавливаемся
                if s_idx > 0 && prev_cpu >= VK_CPU_HEADROOM_LIMIT_PCT {
                    let mut st = self.status.write().await;
                    push_log(
                        &mut st.log_lines,
                        format!(
                            "  Стоп лестницы: CPU уже {:.0}% (порог {:.0}%), дальнейший рост неэффективен",
                            prev_cpu, VK_CPU_HEADROOM_LIMIT_PCT
                        ),
                    );
                    break;
                }

                // Создаём недостающие ссылки звонков VK при наличии токена и разрешения
                while working_links.len() < cand.links && working_links.len() < crate::vkturn::MAX_LINKS {
                    if !req.allow_create_vk_links {
                        break;
                    }
                    let Some(ref tok) = vk_token else {
                        break;
                    };
                    self.update_progress(
                        "vk_links",
                        55 + ((s_idx as u8) * 7),
                        format!(
                            "Создание ссылки звонка VK ({}/{})…",
                            working_links.len() + 1,
                            cand.links
                        ),
                        None,
                    )
                    .await;
                    match crate::vkturn::start_vk_call(&state.http, tok).await {
                        Ok((link, call_id)) => {
                            if !call_id.trim().is_empty() {
                                shared_created_calls.lock().await.push((link.clone(), call_id));
                            }
                            working_links.push(link);
                            {
                                let mut st = self.status.write().await;
                                push_log(
                                    &mut st.log_lines,
                                    format!("  Создана новая ссылка звонка VK (всего {})", working_links.len()),
                                );
                            }
                            tokio::time::sleep(Duration::from_millis(600)).await;
                        }
                        Err((_, e)) => {
                            let mut st = self.status.write().await;
                            push_log(&mut st.log_lines, format!("  Не удалось создать ссылку VK: {e}"));
                            break;
                        }
                    }
                }

                if working_links.len() < cand.links {
                    let mut st = self.status.write().await;
                    push_log(
                        &mut st.log_lines,
                        format!(
                            "  Пропуск шага {} ссыл.: доступно только {} ссыл.",
                            cand.links,
                            working_links.len()
                        ),
                    );
                    break;
                }

                tested_pairs.push((cand.links, cand_streams));
                let step_links = working_links[..cand.links].to_vec();
                let pct = (58 + (s_idx as u8) * 7).min(90);
                self.update_progress(
                    "vk_ladder",
                    pct,
                    format!(
                        "VK-туннель: запуск {} ссыл. / {} потоков…",
                        cand.links, cand_streams
                    ),
                    Some(format!(
                        "  Шаг VK: {} ссыл. / {} пот. (extra_threads={})",
                        cand.links, cand_streams, cand.extra_threads
                    )),
                )
                .await;

                apply_vkturn_step(
                    state,
                    &step_links,
                    cand_streams,
                    cand.extra_threads,
                    cand.allow_hash_redistribution,
                )
                .await?;

                let connected = self.wait_vk_ready(state, cand_streams, gen).await;
                if self.is_cancelled(gen) {
                    if let Some(ref tok) = vk_token {
                        let cids: Vec<String> = {
                            let mut guard = shared_created_calls.lock().await;
                            guard.drain(..).map(|(_, id)| id).collect()
                        };
                        crate::vkturn::finish_vk_calls_batch(&state.http, tok, &cids).await;
                    }
                    return Err("cancelled".to_string());
                }

                self.update_progress(
                    "vk_ladder",
                    (pct + 3).min(92),
                    format!(
                        "VK-туннель: замер {} ссыл. / {} потоков ({} с)…",
                        cand.links, cand_streams, dur
                    ),
                    None,
                )
                .await;

                let sample = match self
                    .run_bench_script(BenchScriptParams {
                        script_path: &script_path,
                        iface: Some(crate::vkturn::TUN_IFACE),
                        ifaces_csv: &all_ifaces_csv,
                        conc: 8,
                        dur,
                        urls: TUNNEL_URLS,
                        gen,
                    })
                    .await
                {
                    Ok(s) => s,
                    Err(e) => {
                        if let Some(ref tok) = vk_token {
                            let cids: Vec<String> = {
                                let mut guard = shared_created_calls.lock().await;
                                guard.drain(..).map(|(_, id)| id).collect()
                            };
                            crate::vkturn::finish_vk_calls_batch(&state.http, tok, &cids).await;
                        }
                        return Err(e);
                    }
                };

                let step_res = VkStepBenchResult {
                    label: format!("{} ссыл. / {} пот.", cand.links, cand_streams),
                    links_count: cand.links,
                    streams: cand_streams,
                    extra_threads: cand.extra_threads,
                    allow_hash_redistribution: cand.allow_hash_redistribution,
                    connected_streams: connected,
                    csq0_mbps: sample.target_mbps,
                    wan_sum_mbps: sample.wan_sum_mbps,
                    per_wan_mbps: sample.wan_mbps,
                    cpu_avg_pct: sample.cpu_avg_pct,
                    cpu_max_core_pct: sample.cpu_max_core_pct,
                    rx_drops: sample.rx_drops,
                    tx_drops: sample.tx_drops,
                    is_baseline: false,
                    is_best: false,
                };
                {
                    let mut st = self.status.write().await;
                    st.vk_steps.push(step_res.clone());
                    push_log(
                        &mut st.log_lines,
                        format!(
                            "  Результат {} ссыл./{} пот.: {:.2} Мбит/с (WAN {:.2}, CPU {:.0}%)",
                            step_res.links_count,
                            step_res.streams,
                            step_res.csq0_mbps,
                            step_res.wan_sum_mbps,
                            step_res.cpu_max_core_pct
                        ),
                    );
                }
                vk_steps.push(step_res.clone());
                step_links_map.push(step_links);

                let should_continue = should_continue_vk_ladder(prev_best_mbps, &step_res);
                if step_res.csq0_mbps > prev_best_mbps {
                    prev_best_mbps = step_res.csq0_mbps;
                }
                prev_cpu = step_res.cpu_max_core_pct;

                if !should_continue {
                    let mut st = self.status.write().await;
                    push_log(
                        &mut st.log_lines,
                        format!(
                            "  Достигнут оптимум VK-туннеля (CPU {:.0}%, прирост исчерпан)",
                            step_res.cpu_max_core_pct
                        ),
                    );
                    break;
                }
            }

            if let Some(best_idx) = select_best_vk_step_index(&vk_steps) {
                for (i, s) in vk_steps.iter_mut().enumerate() {
                    s.is_best = i == best_idx;
                }
                let best = &vk_steps[best_idx];
                best_vk_links = step_links_map.get(best_idx).cloned();
                best_vk_streams = Some(best.streams);
                best_vk_extra_threads = Some(best.extra_threads);
                best_vk_redist = Some(best.allow_hash_redistribution);
                let mut st = self.status.write().await;
                st.vk_steps = vk_steps.clone();
            }

            // H-12 + BUG-053: закрываем временные звонки VK, которые не вошли в финальный применяемый профиль
            let mut closed_links: std::collections::HashSet<String> = std::collections::HashSet::new();
            if let Some(ref tok) = vk_token {
                let kept_links: Vec<String> = if req.auto_apply {
                    best_vk_links.clone().unwrap_or_default()
                } else {
                    Vec::new()
                };
                let drained: Vec<(String, String)> = {
                    let mut guard = shared_created_calls.lock().await;
                    guard.drain(..).collect()
                };
                let mut to_close: Vec<String> = Vec::new();
                for (lnk, id) in drained {
                    if !kept_links.iter().any(|k| k == &lnk) {
                        closed_links.insert(lnk);
                        to_close.push(id);
                    }
                }
                if !to_close.is_empty() {
                    crate::vkturn::finish_vk_calls_batch(&state.http, tok, &to_close).await;
                }
            }
            // BUG-053: если auto_apply == false и временные звонки закрыты — не сохраняем мёртвые ссылки в PendingApplyPayload
            if !req.auto_apply && !closed_links.is_empty() {
                if let Some(ref mut links) = best_vk_links {
                    links.retain(|l| !closed_links.contains(l));
                }
            }
        }

        let vk_base_mbps = vk_steps.first().map(|s| s.csq0_mbps);
        let vk_best_mbps = vk_steps.iter().find(|s| s.is_best).map(|s| s.csq0_mbps);
        let best_vk_target_links = vk_steps.iter().find(|s| s.is_best).map(|s| s.links_count);
        let weights_str = per_wan_results
            .iter()
            .map(|w| format!("{} {}%", w.name, w.recommended_weight))
            .collect::<Vec<_>>()
            .join(" / ");

        let summary = match (vk_base_mbps, vk_best_mbps, best_vk_streams) {
            (Some(base), Some(best), Some(strms)) => {
                let links_n = best_vk_target_links
                    .or_else(|| best_vk_links.as_ref().map(|l| l.len()))
                    .unwrap_or(1);
                format!(
                    "Веса: {weights_str}. VK-туннель: {:.1} → {:.1} Мбит/с ({links_n} ссыл. / {strms} пот.)",
                    base, best
                )
            }
            _ => match &direct_result {
                Some(dr) => format!(
                    "Веса: {weights_str}. Суммарный Direct: {:.1} Мбит/с (эффективность {:.0}%)",
                    dr.total_mbps, dr.efficiency_pct
                ),
                None => format!("Оптимальные веса модемов: {weights_str}"),
            },
        };

        let rec = AutoTuneRecommendation {
            weights: next_channels.clone(),
            vk_links_count: best_vk_target_links.or_else(|| best_vk_links.as_ref().map(|v| v.len())),
            vk_streams: best_vk_streams,
            vk_extra_threads: best_vk_extra_threads,
            vk_allow_hash_redistribution: best_vk_redist,
            vk_baseline_mbps: vk_base_mbps,
            vk_best_mbps,
            direct_total_mbps: direct_result.as_ref().map(|d| d.total_mbps),
            summary,
        };

        let payload = PendingApplyPayload {
            weights: next_channels,
            vk_links: best_vk_links,
            vk_target_links_count: best_vk_target_links,
            vk_streams: best_vk_streams,
            vk_extra_threads: best_vk_extra_threads,
            vk_allow_hash_redistribution: best_vk_redist,
        };

        Ok((rec, payload))
    }

    async fn wait_vk_ready(&self, state: &AppState, target_streams: u8, gen: u64) -> u32 {
        let min_ok = ((target_streams as f64) * 0.80).floor().max(1.0) as u32;
        let mut last_connected = 0u32;
        for _ in 0..VK_READY_MAX_POLLS {
            if self.is_cancelled(gen) {
                return last_connected;
            }
            {
                let rt = state.vkturn.rt.read().await;
                last_connected = rt.connected_streams;
                if rt.phase == crate::vkturn::VkTurnPhase::Connected && rt.connected_streams >= min_ok {
                    return rt.connected_streams;
                }
            }
            tokio::time::sleep(Duration::from_millis(VK_READY_POLL_INTERVAL_MS)).await;
        }
        last_connected
    }

    async fn run_bench_script(
        &self,
        params: BenchScriptParams<'_>,
    ) -> Result<BenchSample, String> {
        let BenchScriptParams {
            script_path,
            iface,
            ifaces_csv,
            conc,
            dur,
            urls,
            gen,
        } = params;
        let mut cmd = tokio::process::Command::new("sh");
        cmd.arg(script_path)
            .arg("--ifaces")
            .arg(ifaces_csv)
            .arg("--conc")
            .arg(conc.to_string())
            .arg("--duration")
            .arg(dur.to_string())
            .arg("--urls")
            .arg(urls)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        if let Some(ifn) = iface {
            cmd.arg("--iface").arg(ifn);
        }
        // BUG-083: запускаем sh в отдельной процессной группе (setpgid(0, 0)), чтобы при отмене/таймауте
        // убивать всю группу (`-pgid`) вместе с дочерними curl/wget без процессов-сирот.
        #[cfg(unix)]
        unsafe {
            cmd.pre_exec(|| {
                let _ = libc::setpgid(0, 0);
                Ok(())
            });
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Не удалось запустить скрипт замера: {e}"))?;
        let child_pid = child.id();
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Не удалось перехватить stdout скрипта замера".to_string())?;

        let read_fut = async {
            use tokio::io::AsyncReadExt;
            let mut buf = String::new();
            let _ = stdout.read_to_string(&mut buf).await;
            buf
        };

        let deadline = tokio::time::sleep(Duration::from_secs((dur as u64) + 25));
        tokio::pin!(read_fut);
        tokio::pin!(deadline);

        loop {
            tokio::select! {
                buf = &mut read_fut => {
                    match child.wait().await {
                        Ok(st) if st.success() => return parse_wan_bench_json(&buf),
                        Ok(st) => {
                            if let Ok(parsed) = parse_wan_bench_json(&buf) {
                                return Ok(parsed);
                            }
                            return Err(format!("Скрипт замера завершился с кодом {:?}", st.code()));
                        }
                        Err(e) => return Err(format!("Ошибка ожидания скрипта замера: {e}")),
                    }
                }
                _ = &mut deadline => {
                    kill_process_group(child_pid).await;
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    return Err("Таймаут скрипта замера скорости".to_string());
                }
                _ = tokio::time::sleep(Duration::from_millis(250)) => {
                    if self.is_cancelled(gen) {
                        kill_process_group(child_pid).await;
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                        return Err("cancelled".to_string());
                    }
                }
            }
        }
    }
}

struct PipelineRunCtx<'a> {
    req: &'a AutoTuneRequest,
    gen: u64,
    dur: u8,
    orig_mw: &'a MultiWanConfig,
    orig_vk: &'a VkTurnConfig,
    shared_created_calls: &'a Arc<tokio::sync::Mutex<Vec<(String, String)>>>,
}

/// Чистый парсер JSON-вывода `wan_bench.sh` (берёт последнюю непустую JSON-строку).
pub fn parse_wan_bench_json(stdout: &str) -> Result<BenchSample, String> {
    let line = stdout
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| l.starts_with('{') && l.ends_with('}'))
        .ok_or_else(|| "Скрипт замера не вернул JSON-метрику".to_string())?;
    serde_json::from_str::<BenchSample>(line)
        .map_err(|e| format!("Ошибка разбора JSON метрики замера: {e}"))
}

/// Вычисляет оптимальные веса Multi-WAN (сумма строго = 100) пропорционально реальной скорости.
pub fn compute_optimal_weights(samples: &[WanBenchResult]) -> Vec<(String, u8)> {
    if samples.is_empty() {
        return Vec::new();
    }
    if samples.len() == 1 {
        return vec![(samples[0].rci_id.clone(), 100)];
    }

    let total: f64 = samples.iter().map(|s| s.max_mbps.max(0.0)).sum();
    if total <= 0.1 {
        // Если все каналы показали 0 — распределяем поровну
        let base = (100 / samples.len()) as u8;
        let mut out: Vec<(String, u8)> = samples
            .iter()
            .map(|s| (s.rci_id.clone(), base))
            .collect();
        let rem = 100u8.saturating_sub(base * (samples.len() as u8));
        if let Some(first) = out.first_mut() {
            first.1 = first.1.saturating_add(rem);
        }
        return out;
    }

    // Округляем с защитой от 0 для живых каналов (минимум 5% если > 0.5 Мбит/с)
    let mut raw: Vec<(String, u8)> = samples
        .iter()
        .map(|s| {
            let speed = s.max_mbps.max(0.0);
            if speed < 0.2 {
                (s.rci_id.clone(), 0)
            } else {
                let pct = ((speed / total) * 100.0).round() as u8;
                (s.rci_id.clone(), pct.clamp(5, 95))
            }
        })
        .collect();

    // Нормализуем сумму ровно к 100 за счёт самого быстрого канала
    let sum: i32 = raw.iter().map(|(_, w)| *w as i32).sum();
    if sum != 100 {
        if let Some((best_idx, _)) = samples
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.max_mbps.total_cmp(&b.1.max_mbps))
        {
            let diff = 100 - sum;
            let adjusted = (raw[best_idx].1 as i32 + diff).clamp(1, 100) as u8;
            raw[best_idx].1 = adjusted;
        }
    }
    raw
}

/// Условие перехода на следующую ступень лестницы VK-туннеля:
/// продолжаем увеличивать звонки и потоки только если есть запас CPU (< 88%) И прирост >= +5%.
pub fn should_continue_vk_ladder(prev_best_mbps: f64, curr: &VkStepBenchResult) -> bool {
    if curr.cpu_max_core_pct >= VK_CPU_HEADROOM_LIMIT_PCT {
        return false;
    }
    if prev_best_mbps <= 0.1 {
        return curr.csq0_mbps > 0.5;
    }
    curr.csq0_mbps >= prev_best_mbps * VK_MIN_GAIN_RATIO
}

/// Выбирает лучшую ступень VK-туннеля (макс. скорость csq0; при разнице <= 3% — меньший CPU).
pub fn select_best_vk_step_index(steps: &[VkStepBenchResult]) -> Option<usize> {
    if steps.is_empty() {
        return None;
    }
    let max_mbps = steps
        .iter()
        .map(|s| s.csq0_mbps)
        .fold(0.0f64, f64::max);
    let threshold = max_mbps * 0.97;
    steps
        .iter()
        .enumerate()
        .filter(|(_, s)| s.csq0_mbps >= threshold)
        .min_by(|a, b| {
            a.1.cpu_max_core_pct
                .total_cmp(&b.1.cpu_max_core_pct)
                .then_with(|| b.1.csq0_mbps.total_cmp(&a.1.csq0_mbps))
        })
        .map(|(i, _)| i)
}

/// Ограничение числа потоков шага автотюна с учётом `threads_limit` активного профиля (H-12).
pub fn effective_autotune_vk_streams(requested: u8, threads_limit: Option<u8>) -> u8 {
    match threads_limit {
        Some(lim) if lim > 0 => requested.min(lim.max(5)).max(5),
        _ => requested.max(5),
    }
}

/// Создаёт новую ссылку звонка VK через официальный метод calls.start (без логирования токена).
pub async fn create_vk_call_link(http: &reqwest::Client, vk_token: &str) -> Result<String, String> {
    crate::vkturn::start_vk_call(http, vk_token)
        .await
        .map(|(link, _)| link)
        .map_err(|(_, e)| e)
}

async fn write_script_if_changed_atomic(path: &std::path::Path, content: &str) -> Result<bool, String> {
    if let Ok(existing) = tokio::fs::read(path).await {
        if existing == content.as_bytes() {
            return Ok(false);
        }
    }
    let tmp_name = format!(
        ".{}.tmp.{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("wan_bench.sh"),
        std::process::id()
    );
    let tmp_path = path.with_file_name(tmp_name);
    tokio::fs::write(&tmp_path, content)
        .await
        .map_err(|e| format!("Не удалось записать временный скрипт замера: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o755));
    }
    tokio::fs::rename(&tmp_path, path)
        .await
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp_path);
            format!("Не удалось атомарно установить скрипт замера: {e}")
        })?;
    Ok(true)
}

async fn deploy_bench_script() -> Result<std::path::PathBuf, String> {
    let dir = crate::system::runtime_tmp_dir();
    let _ = tokio::fs::create_dir_all(&dir).await;
    let path = dir.join("wan_bench.sh");
    let lf_content = WAN_BENCH_SCRIPT.replace("\r\n", "\n");
    write_script_if_changed_atomic(&path, &lf_content).await?;
    // Дополнительно дублируем в /opt/share/xkeen-route/scripts/ если каталог доступен (без лишнего износа флеша)
    let persistent_dir = std::path::Path::new("/opt/share/xkeen-route/scripts");
    if tokio::fs::create_dir_all(persistent_dir).await.is_ok() {
        let p = persistent_dir.join("wan_bench.sh");
        let _ = write_script_if_changed_atomic(&p, &lf_content).await;
    }
    Ok(path)
}

async fn apply_multiwan_weights(
    state: &AppState,
    channels: &[MultiWanChannelConfig],
) -> Result<(), String> {
    let ch = channels.to_vec();
    let (_, inner) = state
        .update_config(|cfg| {
            cfg.multiwan.enabled = true;
            cfg.multiwan.mode = MultiWanWeightMode::Manual;
            cfg.multiwan.channels = ch;
            Ok::<(), String>(())
        })
        .await?;
    inner?;
    let _ = state.multiwan.reconcile_now(state).await;
    Ok(())
}

/// Чистое применение шага VK-туннеля к `VkTurnConfig` без затирания `oauth`/`auto_js` (BUG-053).
pub(crate) fn apply_vkturn_step_to_config(
    v: &mut VkTurnConfig,
    links: &[String],
    streams: u8,
    extra_threads: bool,
    allow_hash_redistribution: bool,
) {
    if !links.is_empty() {
        v.links = links.to_vec();
        // Сохраняем oauth/auto_js, выставляя manual только если режим был пустым
        if v.vk_hash_mode.trim().is_empty() {
            v.vk_hash_mode = "manual".to_string();
        }
        if v.auth_mode.trim().is_empty() {
            v.auth_mode = "manual".to_string();
        }
    }
    crate::config::set_vkturn_streams(v, streams);
    v.extra_threads = extra_threads;
    v.allow_hash_redistribution = allow_hash_redistribution;
}

async fn apply_vkturn_step(
    state: &AppState,
    links: &[String],
    streams: u8,
    extra_threads: bool,
    allow_hash_redistribution: bool,
) -> Result<(), String> {
    let _guard = state.vkturn.config_update_lock.lock().await;
    let l = links.to_vec();
    let saved = crate::vkturn::commit_vkturn(state, move |v| {
        apply_vkturn_step_to_config(v, &l, streams, extra_threads, allow_hash_redistribution);
        Ok(())
    })
    .await?;
    state.vkturn.restart(saved, state.clone()).await;
    Ok(())
}

async fn apply_payload_to_router(
    state: &AppState,
    payload: &PendingApplyPayload,
) -> Result<(), String> {
    if !payload.weights.is_empty() {
        apply_multiwan_weights(state, &payload.weights).await?;
    }
    if let Some(streams) = payload.vk_streams {
        let mut links = payload.vk_links.clone().unwrap_or_default();
        // BUG-053: если при `auto_apply == false` временные ссылки были закрыты, досоздаём свежие до target count
        if let Some(target_n) = payload.vk_target_links_count {
            if links.len() < target_n {
                let cfg_snap = state.cfg_snapshot().await;
                if let Some(tok) = crate::vkturn::selected_vk_token(&cfg_snap.vkturn) {
                    while links.len() < target_n && links.len() < crate::vkturn::MAX_LINKS {
                        match crate::vkturn::start_vk_call(&state.http, tok).await {
                            Ok((lnk, _)) => links.push(lnk),
                            Err(_) => break,
                        }
                    }
                }
            }
        }
        apply_vkturn_step(
            state,
            &links,
            streams,
            payload.vk_extra_threads.unwrap_or(false),
            payload.vk_allow_hash_redistribution.unwrap_or(false),
        )
        .await?;
    }
    log_i!("Multi-WAN autotune: оптимальные настройки применены");
    Ok(())
}

async fn rollback_configs(state: &AppState, orig_mw: &MultiWanConfig, orig_vk: &VkTurnConfig) {
    let mw = orig_mw.clone();
    let _ = state
        .update_config(|cfg| {
            cfg.multiwan = mw;
            Ok::<(), String>(())
        })
        .await;
    let _ = state.multiwan.reconcile_now(state).await;

    let vk = orig_vk.clone();
    let _guard = state.vkturn.config_update_lock.lock().await;
    if let Ok(saved) = crate::vkturn::commit_vkturn(state, move |v| {
        *v = vk;
        Ok(())
    })
    .await
    {
        if saved.enabled {
            state.vkturn.restart(saved, state.clone()).await;
        }
    }
}

fn push_log(logs: &mut Vec<String>, line: impl Into<String>) {
    logs.push(line.into());
    if logs.len() > 24 {
        let excess = logs.len() - 24;
        logs.drain(0..excess);
    }
}

/// Завершает всю процессную группу (`-pgid`) при отмене/таймауте бенчмарка: SIGTERM -> 200ms -> SIGKILL (BUG-083).
#[cfg(unix)]
async fn kill_process_group(pid: Option<u32>) {
    if let Some(p) = pid {
        let pgid = -(p as libc::pid_t);
        unsafe {
            let _ = libc::kill(pgid, libc::SIGTERM);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        unsafe {
            let _ = libc::kill(pgid, libc::SIGKILL);
        }
    }
}

#[cfg(not(unix))]
async fn kill_process_group(_pid: Option<u32>) {}

fn now_ts() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod autotune_wave1_tests {
    use super::*;

    #[test]
    fn regression_bug_022_wan_bench_script_hardening_invariants() {
        let script = include_str!("scripts/wan_bench.sh");
        assert!(script.contains("[ $# -ge 2 ]"), "wan_bench.sh must guard shift 2 with $# -ge 2");
        assert!(script.contains("is_valid_iface"), "wan_bench.sh must validate iface names");
        assert!(script.contains("curl -sSL"), "wan_bench.sh must pass -L to follow 302 redirects");
        assert!(script.contains(" -- \"$PICKED_URL\""), "wan_bench.sh must separate URL with --");
        assert!(script.contains("json_escape"), "wan_bench.sh must escape JSON fields");
        assert!(script.contains("3758096384.0"), "wan_bench.sh must guard 32-bit wrap threshold");
        assert!(script.contains("USE_CURL"), "wan_bench.sh must check curl SIGILL and fallback to wget");
    }

    #[test]
    fn regression_bug_053_apply_vkturn_step_preserves_oauth_and_auto_js_modes() {
        let mut cfg = VkTurnConfig {
            auth_mode: "oauth".to_string(),
            vk_hash_mode: "auto_js".to_string(),
            ..Default::default()
        };
        let links = vec!["https://vk.com/call/join/fresh".to_string()];
        apply_vkturn_step_to_config(&mut cfg, &links, 40, true, true);
        assert_eq!(cfg.auth_mode, "oauth", "apply_vkturn_step must NOT overwrite oauth with manual");
        assert_eq!(cfg.vk_hash_mode, "auto_js", "apply_vkturn_step must NOT overwrite auto_js with manual");
        assert_eq!(cfg.links, links);
    }

    #[test]
    fn regression_bug_083_autotune_uses_process_group_kill_and_shared_created_calls() {
        let src = include_str!("autotune.rs");
        let prod = &src[..src.find("#[cfg(test)]").unwrap_or(src.len())];
        assert!(prod.contains("setpgid(0, 0)"), "run_bench_script must spawn sh in its own process group");
        assert!(prod.contains("kill_process_group("), "timeout/cancel must terminate entire process group");
        assert!(prod.contains("shared_created_calls"), "created VK calls must be tracked in shared Arc<Mutex> for timeout cleanup");
    }

    #[tokio::test]
    async fn regression_bug_216_deploy_bench_script_atomic_and_skips_unchanged() {
        let dir = std::env::temp_dir().join(format!(
            "xkeen_bug216_bench_{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let target = dir.join("wan_bench.sh");
        let content = "#!/bin/sh\necho ok\n";

        let wrote_first = write_script_if_changed_atomic(&target, content)
            .await
            .expect("first atomic write must succeed");
        assert!(wrote_first, "first write must report changed=true");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), content);

        let wrote_second = write_script_if_changed_atomic(&target, content)
            .await
            .expect("second check must succeed");
        assert!(!wrote_second, "identical content must skip flash write");

        let updated = "#!/bin/sh\necho v2\n";
        let wrote_third = write_script_if_changed_atomic(&target, updated)
            .await
            .expect("updated atomic write must succeed");
        assert!(wrote_third, "changed content must rewrite atomically");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), updated);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
