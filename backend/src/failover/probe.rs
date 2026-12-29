use chrono::Local;
use serde::{Deserialize, Serialize};
use crate::mihomo::{self, Server};
use crate::AppState;
use super::*;

// ============================================================================
// Детектор белых списков (Whitelist Detector) и Классификатор [БС]
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WhitelistSuitability {
    pub is_suitable_bs: bool,
    pub score: u32,
    pub reasons: Vec<String>,
}

/// Классификатор серверов на пригодность в роли [БС] / Моста (Bridge Analyzer)
pub fn classify_server_whitelist_suitability(
    server: &Server,
    provider_yaml_content_opt: Option<&str>,
    _is_isolation_active: bool,
) -> WhitelistSuitability {
    let mut score = 0u32;
    let mut reasons = Vec::new();

    let name_lower = server.name.to_lowercase();
    let id_lower = server.id.to_lowercase();
    let host_lower = server.host.to_lowercase();

    // 1. Маркеры в названии или ID (используем единый has_bs_tag + маркеры мостов)
    if crate::whitelist_tags::has_bs_tag(&server.name) || crate::whitelist_tags::has_bs_tag(&server.id) {
        score += 40;
        reasons.push("Маркер БС в названии/ID".to_string());
    } else {
        let bs_bridge_markers = [
            "обход", "мост", "bridge", "cascade", "каскад", "relay", "вход рф", "вход-рф", "вход_рф",
        ];
        for marker in &bs_bridge_markers {
            if name_lower.contains(marker) || id_lower.contains(marker) {
                score += 40;
                reasons.push(format!("Маркер БС в названии/ID: '{marker}'"));
                break;
            }
        }
    }

    // 2. Российские домены хоста: .ru, .рф, .su
    if host_lower.ends_with(".ru") || host_lower.ends_with(".рф") || host_lower.ends_with(".su")
        || host_lower.contains(".ru:") || host_lower.contains(".рф:") || host_lower.contains(".su:")
    {
        score += 30;
        reasons.push("Российская доменная зона хоста (.ru/.рф/.su)".to_string());
    }

    // 3. Российские провайдеры / ASN / Хостинг-провайдеры в хосте или имени
    let ru_infra_keywords = [
        "selectel", "yandex", "ya.ru", "vk.com", "mail.ru", "rostelecom", "rt.ru",
        "mts", "beeline", "megafon", "vdsina", "timeweb", "reg.ru", "ru-center", "nic.ru",
        "sber", "tbank", "tinkoff", "spacecore", "fastvps", "aeza",
    ];
    for kw in &ru_infra_keywords {
        if host_lower.contains(kw) || name_lower.contains(kw) || id_lower.contains(kw) {
            score += 25;
            reasons.push(format!("Инфраструктура/ASN РФ: '{kw}'"));
            break;
        }
    }

    // 4. Российские диапазоны IP-адресов
    let host_ip_opt = server.host.parse::<std::net::IpAddr>().ok()
        .or_else(|| server.resolved_ip.as_deref().and_then(|ip| ip.parse::<std::net::IpAddr>().ok()));

    if let Some(std::net::IpAddr::V4(ipv4)) = host_ip_opt {
        let oct = ipv4.octets();
        // Диапазоны крупных российских провайдеров и ДЦ:
        // Selectel (188.93.16.0/20, 95.213.128.0/18, 92.53.64.0/18, 178.62.192.0/18)
        // Yandex (87.250.250.0/24, 77.88.0.0/18, 93.158.134.0/24, 213.180.193.0/24)
        // VK / Mail.ru (95.163.0.0/16, 217.69.128.0/18, 128.140.168.0/21)
        // Rostelecom (178.46.0.0/15, 188.162.0.0/16, 212.164.0.0/16, 85.26.0.0/16)
        // MTS / Beeline / Megafon (213.87.0.0/16, 217.118.64.0/19, 83.149.0.0/16)
        let is_ru_cidr = match oct[0] {
            188 => oct[1] == 93 || oct[1] == 162 || oct[1] == 225,
            95 => oct[1] == 213 || oct[1] == 163,
            92 => oct[1] == 53,
            77 => oct[1] == 88,
            87 => oct[1] == 250,
            93 => oct[1] == 158,
            213 => oct[1] == 180 || oct[1] == 87,
            217 => oct[1] == 69 || oct[1] == 118,
            178 => oct[1] == 62 || (oct[1] >= 44 && oct[1] <= 47),
            212 => oct[1] == 164,
            85 => oct[1] == 26,
            83 => oct[1] == 149,
            _ => false,
        };

        if is_ru_cidr {
            score += 35;
            reasons.push(format!("Российский диапазон IP-адресов ({}.{}.*.*)", oct[0], oct[1]));
        }
    }

    // 5. SNI из белых списков / Отечественные SNI в YAML конфигурации узла
    if let Some(content) = provider_yaml_content_opt {
        // Ищем упоминания узла в yaml
        let escaped_name = regex_lite::escape(&server.name);
        if let Ok(re) = regex_lite::Regex::new(&format!(r#"(?i)name:\s*['"]?{}['"]?"#, escaped_name)) {
            if let Some(m) = re.find(content) {
                let start = m.start();
                let raw_snippet = utf8_safe_slice(content, start, 1500);
                // BUG-033: ограничиваем окно до следующего элемента `- name:` (чтобы не захватывать SNI соседней ноды)
                let bounded_snippet = if let Some(first_nl) = raw_snippet.find('\n') {
                    let rest = &raw_snippet[first_nl + 1..];
                    if let Ok(next_re) = regex_lite::Regex::new(r"(?m)^\s*-\s+name:") {
                        if let Some(nm) = next_re.find(rest) {
                            &raw_snippet[..first_nl + 1 + nm.start()]
                        } else {
                            raw_snippet
                        }
                    } else {
                        raw_snippet
                    }
                } else {
                    raw_snippet
                };
                // BUG-033: ищем и режем строго внутри `snippet_lower` (избегаем panic на UTF-8 вроде `İ`),
                // а также поддерживаем `servername:` (VLESS/Trojan/Reality).
                let snippet_lower = bounded_snippet.to_lowercase();
                let mut matched_domestic = false;
                for sni_cand in ["servername:", "sni:", "server-name:"] {
                    if matched_domestic {
                        break;
                    }
                    if let Some(sni_pos) = snippet_lower.find(sni_cand) {
                        let line_lower = snippet_lower[sni_pos..].lines().next().unwrap_or_default();
                        for domestic in ["gosuslugi.ru", "sberbank.ru", "yandex.ru", "vk.com", "mail.ru", "ozon.ru", "wildberries.ru", "tinkoff.ru", "mos.ru"] {
                            if line_lower.contains(domestic) {
                                score += 35;
                                reasons.push(format!("Domestic Whitelist SNI ('{domestic}')"));
                                matched_domestic = true;
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    // 6. Российские маркеры локации в имени ноды (Москва, Спб, RU, Russia)
    if is_ru_node(&server.name, &server.id) {
        score += 20;
        reasons.push("Российская локация узла".to_string());
    }

    let is_suitable = score >= 35;
    WhitelistSuitability {
        is_suitable_bs: is_suitable,
        score,
        reasons,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DetectedProviderBsInfo {
    pub provider: String,
    pub bs_nodes_count: usize,
    pub total_nodes_count: usize,
    pub is_bs_provider: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DetectedBsResult {
    pub detected_bs_servers: Vec<String>,
    pub detected_bs_providers: Vec<String>,
    pub suitability_map: std::collections::BTreeMap<String, WhitelistSuitability>,
    pub provider_stats: Vec<DetectedProviderBsInfo>,
    pub suggested_monitored_provider: Option<String>,
    pub suggested_target_bs_provider: Option<String>,
}

/// Безопасная проверка имени провайдера перед чтением `<prov_dir>/<prov_name>.yaml` (BUG-198).
pub(crate) fn is_safe_provider_name(name: &str) -> bool {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
        || name.contains("..")
    {
        return false;
    }
    let mut comps = std::path::Path::new(name).components();
    matches!(comps.next(), Some(std::path::Component::Normal(_))) && comps.next().is_none()
}

/// Комплексный поиск и классификация серверов и провайдеров белых списков
pub async fn detect_whitelist_servers_and_providers(state: &AppState) -> Result<DetectedBsResult, String> {
    let cfg = state.config.read().await.clone();
    let vkturn_ready = state.vkturn.rt.read().await.tunnel_ready();
    let servers = mihomo::get_servers(&state.http, &cfg, &cfg.failover.priority_chain).await?;

    // Читаем содержимое локальных файлов провайдеров для анализа SNI
    let prov_dir = std::path::Path::new(&cfg.mihomo.config_path)
        .parent()
        .map(|p| p.join("providers"))
        .unwrap_or_else(|| std::path::PathBuf::from("/opt/etc/mihomo/providers"));

    let mut provider_yaml_cache: std::collections::HashMap<String, String> = std::collections::HashMap::new();

    let mut suitability_map = std::collections::BTreeMap::new();
    let mut detected_bs_servers = Vec::new();
    let mut provider_nodes: std::collections::HashMap<String, (usize, usize)> = std::collections::HashMap::new(); // (bs_nodes, total_nodes)

    for s in &servers {
        if s.is_pool || s.id == "Fastest" || s.id == "Fallback" || s.id == "DIRECT" || s.id == "REJECT" || s.id == "GLOBAL" || s.id.starts_with("AUTO-") {
            continue;
        }
        if !vkturn_ready
            && (s.id == crate::vkturn::PROXY_NAME
                || s.provider.as_deref() == Some(crate::vkturn::PROVIDER_ID))
        {
            continue;
        }

        let prov_name = s.provider.as_deref().unwrap_or("").to_string();
        let yaml_content = if is_safe_provider_name(&prov_name) {
            if let Some(c) = provider_yaml_cache.get(&prov_name) {
                Some(c.as_str())
            } else {
                let path = prov_dir.join(format!("{prov_name}.yaml"));
                if let Ok(c) = tokio::fs::read_to_string(&path).await {
                    provider_yaml_cache.insert(prov_name.clone(), c);
                    provider_yaml_cache.get(&prov_name).map(|s| s.as_str())
                } else {
                    None
                }
            }
        } else {
            None
        };

        let suitability = classify_server_whitelist_suitability(s, yaml_content, false);
        let is_bs = suitability.is_suitable_bs;

        if is_bs {
            detected_bs_servers.push(s.id.clone());
        }

        if !prov_name.is_empty() {
            let entry = provider_nodes.entry(prov_name.clone()).or_insert((0, 0));
            entry.1 += 1;
            if is_bs {
                entry.0 += 1;
            }
        }

        suitability_map.insert(s.id.clone(), suitability);
    }

    let mut detected_bs_providers = Vec::new();
    let mut provider_stats = Vec::new();
    let mut regular_providers = Vec::new();

    for (pname, (bs_cnt, tot_cnt)) in provider_nodes {
        let is_bs_prov = if tot_cnt > 0 {
            (bs_cnt as f64 / tot_cnt as f64) >= 0.5 || bs_cnt >= 3
        } else {
            false
        };

        if is_bs_prov {
            detected_bs_providers.push(pname.clone());
        } else {
            regular_providers.push(pname.clone());
        }

        provider_stats.push(DetectedProviderBsInfo {
            provider: pname,
            bs_nodes_count: bs_cnt,
            total_nodes_count: tot_cnt,
            is_bs_provider: is_bs_prov,
        });
    }

    provider_stats.sort_by(|a, b| a.provider.cmp(&b.provider));
    detected_bs_providers.sort();
    detected_bs_servers.sort();
    regular_providers.sort();

    let suggested_monitored_provider = regular_providers.first().cloned();
    let suggested_target_bs_provider = detected_bs_providers.first().cloned();

    Ok(DetectedBsResult {
        detected_bs_servers,
        detected_bs_providers,
        suitability_map,
        provider_stats,
        suggested_monitored_provider,
        suggested_target_bs_provider,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WhitelistDetectorState {
    Normal,
    WhitelistDetected,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WhitelistDetectorStatus {
    pub state: WhitelistDetectorState,
    pub monitored_provider: String,
    pub total_nodes: usize,
    #[serde(default)]
    pub monitored_total_nodes: usize,
    pub offline_nodes: usize,
    pub online_nodes: usize,
    pub offline_percent: u32,
    pub last_checked: Option<String>,
    pub last_event: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    #[serde(default)]
    pub domestic_ok: Option<bool>,
    #[serde(default)]
    pub wan_offline: bool,
    #[serde(default)]
    pub pending_confirmations: u32,
    #[serde(default)]
    pub confirm_required: u32,
    #[serde(default)]
    pub cooldown_remaining_secs: u64,
}

static DETECTOR_STATE: tokio::sync::Mutex<WhitelistDetectorState> = tokio::sync::Mutex::const_new(WhitelistDetectorState::Normal);
static DETECTOR_LAST_STATUS: tokio::sync::Mutex<Option<WhitelistDetectorStatus>> = tokio::sync::Mutex::const_new(None);
static DETECTOR_CONSECUTIVE_ISOLATION: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static DETECTOR_CONSECUTIVE_RECOVERY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static DETECTOR_MANUAL_COOLDOWN_UNTIL: tokio::sync::Mutex<Option<std::time::Instant>> = tokio::sync::Mutex::const_new(None);

/// WAN-06c: сброс детектора в `Normal` и обнуление счётчиков подтверждений (например, после Smart Restore с БС на обычный VPS).
pub async fn reset_detector_to_normal() {
    set_detector_state(WhitelistDetectorState::Normal).await;
    DETECTOR_CONSECUTIVE_ISOLATION.store(0, std::sync::atomic::Ordering::Relaxed);
    DETECTOR_CONSECUTIVE_RECOVERY.store(0, std::sync::atomic::Ordering::Relaxed);
}

/// Зафиксировать ручное переключение сервера пользователем (включает паузу детектора, чтобы не воевать с пользователем)
pub async fn record_manual_server_switch(cooldown_mins: u64) {
    if cooldown_mins == 0 {
        *DETECTOR_MANUAL_COOLDOWN_UNTIL.lock().await = None;
        return;
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(cooldown_mins * 60);
    *DETECTOR_MANUAL_COOLDOWN_UNTIL.lock().await = Some(until);
    DETECTOR_CONSECUTIVE_ISOLATION.store(0, std::sync::atomic::Ordering::Relaxed);
    DETECTOR_CONSECUTIVE_RECOVERY.store(0, std::sync::atomic::Ordering::Relaxed);
}

pub async fn manual_cooldown_remaining_secs() -> u64 {
    let guard = DETECTOR_MANUAL_COOLDOWN_UNTIL.lock().await;
    match *guard {
        Some(until) => {
            let now = std::time::Instant::now();
            if until > now {
                (until - now).as_secs()
            } else {
                0
            }
        }
        None => 0,
    }
}

/// Есть ли незавершённая серия подтверждений (чтобы фоновый цикл ускорился до 15 сек вместо 10 мин)
pub fn has_pending_detector_confirmation() -> bool {
    DETECTOR_CONSECUTIVE_ISOLATION.load(std::sync::atomic::Ordering::Relaxed) > 0
        || DETECTOR_CONSECUTIVE_RECOVERY.load(std::sync::atomic::Ordering::Relaxed) > 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkIsolationVerdict {
    WanOffline,
    IsolationHit,
    RecoveryHit,
    StableNormal,
    StableIsolated,
}

/// Чистая классификация сетевого состояния с учётом прямых РФ-маяков (DIRECT)
pub fn classify_network_isolation(
    current_state: WhitelistDetectorState,
    domestic_ok: Option<bool>,
    is_trigger_hit: bool,
    is_exit_hit: bool,
) -> NetworkIsolationVerdict {
    if domestic_ok == Some(false) {
        return NetworkIsolationVerdict::WanOffline;
    }
    match current_state {
        WhitelistDetectorState::Normal => {
            if is_trigger_hit {
                NetworkIsolationVerdict::IsolationHit
            } else {
                NetworkIsolationVerdict::StableNormal
            }
        }
        WhitelistDetectorState::WhitelistDetected => {
            if is_exit_hit {
                NetworkIsolationVerdict::RecoveryHit
            } else {
                NetworkIsolationVerdict::StableIsolated
            }
        }
    }
}

static DIRECT_BEACON_CLIENT: std::sync::OnceLock<Option<reqwest::Client>> = std::sync::OnceLock::new();
static DETECTOR_TMP_SEQ: portable_atomic::AtomicU64 = portable_atomic::AtomicU64::new(0);

fn direct_beacon_client() -> Option<reqwest::Client> {
    DIRECT_BEACON_CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .no_proxy()
                .timeout(std::time::Duration::from_millis(2500))
                .build()
                .ok()
        })
        .clone()
}

pub(crate) async fn check_direct_beacons_with_client(
    client: &reqwest::Client,
    beacons: &[&str],
) -> bool {
    let mut set = tokio::task::JoinSet::new();
    for &url in beacons {
        let c = client.clone();
        let url_owned = url.to_string();
        set.spawn(async move {
            match c.head(&url_owned).send().await {
                Ok(resp) => resp.status().as_u16() < 500,
                Err(_) => false,
            }
        });
    }

    while let Some(res) = set.join_next().await {
        if matches!(res, Ok(true)) {
            set.abort_all();
            return true;
        }
    }
    false
}

/// Проверка прямой доступности российских маяков (DIRECT, мимо прокси),
/// чтобы отличать режим белых списков ТСПУ от полного падения мобильного интернета (WAN offline).
pub async fn check_domestic_direct_beacons() -> bool {
    let Some(client) = direct_beacon_client() else {
        return true; // При невозможности собрать клиент не блокируем детектор
    };

    let beacons = [
        "https://ya.ru/generate_204",
        "https://vk.com/robots.txt",
        "https://www.gosuslugi.ru/",
    ];

    check_direct_beacons_with_client(&client, &beacons).await
}

pub fn detector_state_path_for(flash_safe: bool) -> std::path::PathBuf {
    if flash_safe {
        let dir = crate::system::runtime_tmp_dir();
        let _ = std::fs::create_dir_all(&dir);
        return dir.join("detector_state.json");
    }
    #[cfg(target_os = "linux")]
    {
        std::path::PathBuf::from("/opt/etc/xkeen-route/detector_state.json")
    }
    #[cfg(not(target_os = "linux"))]
    {
        std::env::temp_dir().join("xkeen-route.detector_state.json")
    }
}

/// Путь к файлу состояния детектора БС (рядом с quarantine.json, Баг 105)
pub fn detector_state_path() -> std::path::PathBuf {
    detector_state_path_for(crate::system::is_flash_protected_storage())
}

/// Атомарное сохранение состояния детектора БС на диск (Баг 105)
pub fn persist_detector_state(path: &std::path::Path, state: WhitelistDetectorState) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create_dir_all: {e}"))?;
        }
    }
    let json = serde_json::to_string(&state).map_err(|e| format!("serialize detector state: {e}"))?;
    let seq = DETECTOR_TMP_SEQ.fetch_add(1, portable_atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.tmp.{}.{}", std::process::id(), seq));
    if let Err(e) = std::fs::write(&tmp, json) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("write tmp detector state: {e}"));
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("rename detector state: {e}"));
    }
    Ok(())
}

/// Загрузка состояния детектора БС с диска; при повреждении возвращает Normal и пишет в лог (Баг 105)
pub fn load_detector_state(path: &std::path::Path) -> WhitelistDetectorState {
    match std::fs::read_to_string(path) {
        Ok(content) => match serde_json::from_str::<WhitelistDetectorState>(content.trim()) {
            Ok(state) => state,
            Err(e) => {
                crate::log_w!("[DETECTOR] Повреждён файл состояния детектора БС {}: {e}; сброс в Normal", path.display());
                WhitelistDetectorState::Normal
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => WhitelistDetectorState::Normal,
        Err(e) => {
            crate::log_w!("[DETECTOR] Ошибка чтения состояния детектора БС {}: {e}; сброс в Normal", path.display());
            WhitelistDetectorState::Normal
        }
    }
}

/// Восстановление состояния детектора БС при старте панели до первого скана (Баг 105)
pub async fn init_detector_state_from_disk() {
    let loaded = load_detector_state(&detector_state_path());
    *DETECTOR_STATE.lock().await = loaded;
}

pub async fn get_detector_state() -> WhitelistDetectorState {
    *DETECTOR_STATE.lock().await
}

pub async fn set_detector_state(state: WhitelistDetectorState) {
    let mut guard = DETECTOR_STATE.lock().await;
    *guard = state;
    let path = detector_state_path();
    let res = tokio::task::spawn_blocking(move || persist_detector_state(&path, state)).await;
    drop(guard);
    match res {
        Ok(Ok(())) => {}
        Ok(Err(e)) => crate::log_w!("[DETECTOR] Не удалось сохранить состояние детектора БС: {e}"),
        Err(e) => crate::log_w!("[DETECTOR] Сбой фоновой задачи сохранения состояния детектора БС: {e}"),
    }
}

pub async fn get_whitelist_detector_status() -> WhitelistDetectorStatus {
    let cooldown = manual_cooldown_remaining_secs().await;
    if let Some(mut status) = DETECTOR_LAST_STATUS.lock().await.clone() {
        status.cooldown_remaining_secs = cooldown;
        status
    } else {
        WhitelistDetectorStatus {
            state: get_detector_state().await,
            monitored_provider: String::new(),
            total_nodes: 0,
            monitored_total_nodes: 0,
            offline_nodes: 0,
            online_nodes: 0,
            offline_percent: 0,
            last_checked: None,
            last_event: None,
            warning: None,
            domestic_ok: None,
            wan_offline: false,
            pending_confirmations: 0,
            confirm_required: 2,
            cooldown_remaining_secs: cooldown,
        }
    }
}

/// Проверка, является ли нода российской (для отсева RU нод из контролируемой группы зарубежных узлов)
pub fn is_ru_node(node_name: &str, node_id: &str) -> bool {
    let lower_name = node_name.to_lowercase();
    let lower_id = node_id.to_lowercase();

    let check = |s: &str| -> bool {
        s.contains("росси")
            || s.contains("russia")
            || s.contains(" ru ")
            || s.contains("[ru]")
            || s.contains("(ru)")
            || s.contains(" ru-")
            || s.contains(" ru_")
            || s.contains("-ru-")
            || s.contains("-ru_")
            || s.contains("_ru-")
            || s.contains("_ru_")
            || s.starts_with("ru ")
            || s.starts_with("ru-")
            || s.starts_with("ru_")
            || s.ends_with(" ru")
            || s.ends_with("-ru")
            || s.ends_with("_ru")
            || s.contains("🇷🇺")
            || s.contains("москва")
            || s.contains("moscow")
            || s.contains("санкт-петербург")
            || s.contains("питер")
            || s.contains("спб")
            || s.contains("spb")
    };

    check(&lower_name) || check(&lower_id)
}

/// Опрос контролируемых узлов детектора белых списков
pub async fn check_whitelist_detector_nodes(
    http: &reqwest::Client,
    cfg: &crate::config::AppConfig,
    servers: &[Server],
) -> Result<(usize, usize, usize, u32, std::collections::BTreeMap<String, i64>, usize), String> {
    let det_cfg = &cfg.failover.whitelist_detector;

    // Отбираем узлы контролируемого провайдера (или все обычные VPS, если monitored_provider пуст)
    let candidate_nodes: Vec<&Server> = servers
        .iter()
        .filter(|s| {
            if s.is_pool || s.id == "Fastest" || s.id == "Fallback" || s.id == "DIRECT" || s.id == "REJECT" || s.id == "GLOBAL" || s.id.starts_with("AUTO-") {
                return false;
            }
            // Не должен быть сервером белых списков
            if is_whitelist_server_full(&s.name, &s.id, s.provider.as_deref(), cfg) {
                return false;
            }
            // Если задан конкретный провайдер подписки, фильтруем по нему
            if !det_cfg.monitored_provider.is_empty() {
                if let Some(ref p) = s.provider {
                    if !p.eq_ignore_ascii_case(&det_cfg.monitored_provider) {
                        return false;
                    }
                } else {
                    return false;
                }
            }
            // Отсев RU нод
            if det_cfg.exclude_ru_nodes && is_ru_node(&s.name, &s.id) {
                return false;
            }
            true
        })
        .collect();

    let total = candidate_nodes.len();
    if total == 0 {
        return Err("Нет подходящих зарубежных узлов для мониторинга детектора белых списков".to_string());
    }

    // Если det_cfg.sample_size == 0: проверяем все подходящие узлы без ограничений.
    // Если det_cfg.sample_size > 0 и узлов больше чем sample_size, делаем случайную выборку без смещения.
    let sample_seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x517cc1b727220a95);
    let sampled_candidates: Vec<&Server> =
        sample_candidates(&candidate_nodes, det_cfg.sample_size, sample_seed);

    let sample_total = sampled_candidates.len();
    let ids: Vec<String> = sampled_candidates.iter().map(|s| s.id.clone()).collect();
    let max_ping = det_cfg.max_acceptable_ping_ms as i64;
    // В мобильной сети (LTE) даём запас таймаута до 3000 мс, в обычном режиме 1000-1500 мс
    let ping_timeout = if det_cfg.mobile_mode {
        max_ping.clamp(2000, 3000) as u64
    } else {
        max_ping.clamp(1000, 1500) as u64
    };

    let pings = mihomo::ping_all(http, cfg, &ids, ping_timeout).await;

    let ping_results: Vec<i64> = ids
        .iter()
        .map(|id| pings.get(id).copied().unwrap_or(-1))
        .collect();
    let (offline, slow, ok) = classify_pings(&ping_results, max_ping);
    let online = slow + ok;

    let offline_pct = if sample_total > 0 {
        ((offline as f64 / sample_total as f64) * 100.0).round() as u32
    } else {
        0
    };

    Ok((sample_total, offline, online, offline_pct, pings, total))
}

pub(crate) fn classify_pings(results: &[i64], max_ping: i64) -> (usize, usize, usize) {
    let mut offline = 0;
    let mut slow = 0;
    let mut ok = 0;
    for &p in results {
        if p <= 0 {
            offline += 1;
        } else if p > max_ping {
            slow += 1;
        } else {
            ok += 1;
        }
    }
    (offline, slow, ok)
}

pub(crate) fn sample_candidates<T: Clone>(items: &[T], sample_size: usize, seed: u64) -> Vec<T> {
    if sample_size == 0 || items.len() <= sample_size {
        return items.to_vec();
    }
    let mut indices: Vec<usize> = (0..items.len()).collect();
    // Deterministic Fisher-Yates shuffle seeded by caller (SplitMix64)
    let mut state = seed.wrapping_add(0x9e3779b97f4a7c15);
    for i in (1..indices.len()).rev() {
        state = state.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^= z >> 31;
        let j = (z as usize) % (i + 1);
        indices.swap(i, j);
    }
    indices.truncate(sample_size);
    indices.into_iter().map(|i| items[i].clone()).collect()
}

/// Отложенные побочные эффекты детектора БС, которые должны выполняться
/// ПОСЛЕ освобождения `CHECK_IN_PROGRESS` и `speedtest_lock` (BUG-077),
/// чтобы соблюсти канонический порядок блокировок `config_lock -> CHECK_IN_PROGRESS -> speedtest_lock`.
#[derive(Debug, Clone)]
pub(crate) struct DetectorPostSwitchEffect {
    pub target_id: String,
    pub target_name: String,
    pub provider: Option<String>,
    pub update_bs_config: Option<Option<String>>, // Some(last_good) при переходе на БС
    pub notify_kind: Option<(&'static str, &'static str, String)>,
}

pub(crate) async fn apply_detector_post_switch_effect(
    state: &AppState,
    cfg: &crate::config::AppConfig,
    effect: DetectorPostSwitchEffect,
) {
    if let Err(e) = handle_whitelist_transition(state, &effect.target_id, &effect.target_name, effect.provider.as_deref()).await {
        crate::log_w!("[DETECTOR] Ошибка перехода режима БС: {e}");
    }
    if let Some(last_good) = effect.update_bs_config {
        let target_id = effect.target_id.clone();
        if let Err(e) = state
            .update_config(|mut_cfg| {
                mut_cfg.failover.last_good_regular_vps = last_good.clone();
                if let Some(pos) = mut_cfg.failover.bs_priority_chain.iter().position(|s| s == &target_id) {
                    mut_cfg.failover.bs_priority_chain.remove(pos);
                }
                mut_cfg.failover.bs_priority_chain.insert(0, target_id.clone());
                if mut_cfg.whitelist.enabled {
                    mut_cfg.whitelist.target_server = Some(target_id.clone());
                }
            })
            .await
        {
            crate::log_e!("[DETECTOR] Ошибка сохранения конфига: {e}");
        }
    }
    if let Some((event_key, title, body)) = effect.notify_kind {
        crate::notifications::notify_failover(
            &state.http,
            Some(&cfg.mihomo_proxy_url()),
            &cfg.notifications,
            event_key,
            title,
            &body,
        )
        .await;
    }
}

/// Выполняет единичную проверку детектора белых списков и, если порог превышен, переключает режим
#[cfg(test)]
pub async fn evaluate_and_apply_whitelist_detector(
    state: &AppState,
    cfg: &crate::config::AppConfig,
    servers: &[Server],
    trigger_reason: &str,
) -> Result<Option<String>, String> {
    let (msg_opt, effect_opt) =
        evaluate_and_apply_whitelist_detector_core(state, cfg, servers, trigger_reason).await?;
    if let Some(effect) = effect_opt {
        apply_detector_post_switch_effect(state, cfg, effect).await;
    }
    Ok(msg_opt)
}

pub(crate) async fn evaluate_and_apply_whitelist_detector_core(
    state: &AppState,
    cfg: &crate::config::AppConfig,
    servers: &[Server],
    trigger_reason: &str,
) -> Result<(Option<String>, Option<DetectorPostSwitchEffect>), String> {
    let det_cfg = &cfg.failover.whitelist_detector;
    let confirm_required = det_cfg.confirm_checks.clamp(1, 5);
    let is_manual = trigger_reason == "manual" || trigger_reason == "Ручной запуск из API";
    if is_manual {
        // При ручном запуске сбрасываем паузу ручного переключения
        *DETECTOR_MANUAL_COOLDOWN_UNTIL.lock().await = None;
    }
    let cooldown_remaining = manual_cooldown_remaining_secs().await;

    // Проверяем наличие предупреждений о провайдере
    let mut detector_warning = None;
    if !det_cfg.monitored_provider.is_empty()
        && cfg.disabled_providers.iter().any(|dp| dp.eq_ignore_ascii_case(&det_cfg.monitored_provider))
    {
        detector_warning = Some(format!("Контролируемый провайдер '{}' отключён в настройках", det_cfg.monitored_provider));
    }

    // WAN-06a: сначала проверяем РФ-маяки через DIRECT (ДО опроса зарубежных нод),
    // чтобы не устраивать шторм пингов при падении WAN и исключить гонку при флаппинге.
    let mut domestic_ok = if det_cfg.check_domestic_beacons {
        Some(check_domestic_direct_beacons().await)
    } else {
        None
    };

    if domestic_ok == Some(false) {
        set_wan_online_cached(false);
        DETECTOR_CONSECUTIVE_ISOLATION.store(0, std::sync::atomic::Ordering::Relaxed);
        DETECTOR_CONSECUTIVE_RECOVERY.store(0, std::sync::atomic::Ordering::Relaxed);
        let now_str = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let current_state = if det_cfg.enabled { get_detector_state().await } else { WhitelistDetectorState::Normal };
        let wan_warn = Some("Нет связи с интернетом (РФ-маяки DIRECT тоже недоступны) — опрос узлов и переключение на [БС] отменены".to_string());
        *DETECTOR_LAST_STATUS.lock().await = Some(WhitelistDetectorStatus {
            state: current_state,
            monitored_provider: det_cfg.monitored_provider.clone(),
            total_nodes: 0,
            monitored_total_nodes: 0,
            offline_nodes: 0,
            online_nodes: 0,
            offline_percent: 0,
            last_checked: Some(now_str),
            last_event: None,
            warning: wan_warn,
            domestic_ok,
            wan_offline: true,
            pending_confirmations: 0,
            confirm_required,
            cooldown_remaining_secs: cooldown_remaining,
        });
        return Ok((None, None));
    }

    let check_res = check_whitelist_detector_nodes(&state.http, cfg, servers).await;
    let wan_offline = false;

    let (sample_total, offline, online, offline_pct, pings, total_candidates) = match check_res {
        Ok(res) => res,
        Err(e) => {
            let now_str = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
            let warn = detector_warning.unwrap_or_else(|| e.clone());
            let current_state = if det_cfg.enabled { get_detector_state().await } else { WhitelistDetectorState::Normal };
            *DETECTOR_LAST_STATUS.lock().await = Some(WhitelistDetectorStatus {
                state: current_state,
                monitored_provider: det_cfg.monitored_provider.clone(),
                total_nodes: 0,
                monitored_total_nodes: 0,
                offline_nodes: 0,
                online_nodes: 0,
                offline_percent: 0,
                last_checked: Some(now_str),
                last_event: None,
                warning: Some(warn),
                domestic_ok,
                wan_offline,
                pending_confirmations: 0,
                confirm_required,
                cooldown_remaining_secs: cooldown_remaining,
            });
            return Ok((None, None));
        }
    };

    if sample_total == 0 && detector_warning.is_none() {
        detector_warning = Some("0 доступных узлов для мониторинга".to_string());
    }

    let now_str = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let current_state = get_detector_state().await;

    // Если детектор выключен, сохраняем метрики, поддерживаем Normal (или текущее) состояние и выходим без переключений
    if !det_cfg.enabled {
        *DETECTOR_LAST_STATUS.lock().await = Some(WhitelistDetectorStatus {
            state: current_state,
            monitored_provider: det_cfg.monitored_provider.clone(),
            total_nodes: sample_total,
            monitored_total_nodes: total_candidates,
            offline_nodes: offline,
            online_nodes: online,
            offline_percent: offline_pct,
            last_checked: Some(now_str),
            last_event: None,
            warning: detector_warning,
            domestic_ok,
            wan_offline,
            pending_confirmations: 0,
            confirm_required,
            cooldown_remaining_secs: cooldown_remaining,
        });
        return Ok((None, None));
    }

    // Если действует пауза после ручного переключения сервера — обновляем метрики, но не переключаем
    if cooldown_remaining > 0 {
        let mins = cooldown_remaining.div_ceil(60);
        let cd_warn = detector_warning.or_else(|| {
            Some(format!("Пауза после ручного переключения (осталось ~{} мин)", mins))
        });
        *DETECTOR_LAST_STATUS.lock().await = Some(WhitelistDetectorStatus {
            state: current_state,
            monitored_provider: det_cfg.monitored_provider.clone(),
            total_nodes: sample_total,
            monitored_total_nodes: total_candidates,
            offline_nodes: offline,
            online_nodes: online,
            offline_percent: offline_pct,
            last_checked: Some(now_str),
            last_event: None,
            warning: cd_warn,
            domestic_ok,
            wan_offline,
            pending_confirmations: 0,
            confirm_required,
            cooldown_remaining_secs: cooldown_remaining,
        });
        return Ok((None, None));
    }

    let is_trigger_hit = match det_cfg.threshold_mode.as_str() {
        "count" => offline >= det_cfg.trigger_offline_count,
        _ => offline_pct >= det_cfg.trigger_offline_percent,
    };

    // WAN-06a: защита от флаппинга — если зарубежные узлы упали, повторно подтверждаем РФ-маяки ПОСЛЕ опроса узлов
    if det_cfg.check_domestic_beacons && is_trigger_hit && !check_domestic_direct_beacons().await {
        domestic_ok = Some(false);
        set_wan_online_cached(false);
    }

    let is_exit_hit = match det_cfg.threshold_mode.as_str() {
        "count" => offline <= det_cfg.exit_offline_count,
        _ => offline_pct <= det_cfg.exit_offline_percent,
    };

    let verdict = classify_network_isolation(current_state, domestic_ok, is_trigger_hit, is_exit_hit);

    // Если пропал весь мобильный интернет (WAN offline: даже РФ-маяки не отвечают), не дёргаем [БС]
    if verdict == NetworkIsolationVerdict::WanOffline {
        DETECTOR_CONSECUTIVE_ISOLATION.store(0, std::sync::atomic::Ordering::Relaxed);
        DETECTOR_CONSECUTIVE_RECOVERY.store(0, std::sync::atomic::Ordering::Relaxed);
        let wan_warn = Some("Нет связи с интернетом (РФ-маяки DIRECT тоже недоступны) — переключение на [БС] отменено".to_string());
        *DETECTOR_LAST_STATUS.lock().await = Some(WhitelistDetectorStatus {
            state: current_state,
            monitored_provider: det_cfg.monitored_provider.clone(),
            total_nodes: sample_total,
            monitored_total_nodes: total_candidates,
            offline_nodes: offline,
            online_nodes: online,
            offline_percent: offline_pct,
            last_checked: Some(now_str),
            last_event: None,
            warning: wan_warn,
            domestic_ok,
            wan_offline: true,
            pending_confirmations: 0,
            confirm_required,
            cooldown_remaining_secs: 0,
        });
        return Ok((None, None));
    }

    let vkturn_ready = state.vkturn.rt.read().await.tunnel_ready();

    match current_state {
        WhitelistDetectorState::Normal => {
            DETECTOR_CONSECUTIVE_RECOVERY.store(0, std::sync::atomic::Ordering::Relaxed);
            if verdict == NetworkIsolationVerdict::IsolationHit {
                let count = DETECTOR_CONSECUTIVE_ISOLATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                if count < confirm_required {
                    let pending_warn = detector_warning.or_else(|| {
                        Some(format!(
                            "Подозрение на белые списки ТСПУ (подтверждение {}/{}). Повторная проверка через 15 сек...",
                            count, confirm_required
                        ))
                    });
                    *DETECTOR_LAST_STATUS.lock().await = Some(WhitelistDetectorStatus {
                        state: WhitelistDetectorState::Normal,
                        monitored_provider: det_cfg.monitored_provider.clone(),
                        total_nodes: sample_total,
                        monitored_total_nodes: total_candidates,
                        offline_nodes: offline,
                        online_nodes: online,
                        offline_percent: offline_pct,
                        last_checked: Some(now_str),
                        last_event: None,
                        warning: pending_warn,
                        domestic_ok,
                        wan_offline: false,
                        pending_confirmations: count,
                        confirm_required,
                        cooldown_remaining_secs: 0,
                    });
                    return Ok((None, None));
                }

                // Порог подтверждён! Сбрасываем счётчик; состояние WhitelistDetected фиксируем
                // ТОЛЬКО после успешного switch_server (BUG-098).
                DETECTOR_CONSECUTIVE_ISOLATION.store(0, std::sync::atomic::Ordering::Relaxed);

                // Сохраняем активный сервер как last_good_regular_vps, если он обычный VPS
                let active = servers.iter().find(|s| s.is_active && s.id != "Fastest" && s.id != "Fallback");
                let mut last_good = cfg.failover.last_good_regular_vps.clone();
                if let Some(act) = active {
                    if !is_whitelist_server_full(&act.name, &act.id, act.provider.as_deref(), cfg) {
                        last_good = Some(act.id.clone());
                    }
                }
                if last_good.is_none() {
                    last_good = cfg.failover.priority_chain.first().cloned();
                }

                // Защитный отбор кандидатов БС:
                // Формируем пул кандидатов (приоритет bs_priority_chain, затем target_bs_provider/whitelist)
                let known_server_ids: std::collections::HashSet<&str> =
                    servers.iter().map(|s| s.id.as_str()).collect();
                let mut bs_candidate_ids: Vec<String> = Vec::new();
                let mut seen_cand: std::collections::HashSet<String> = std::collections::HashSet::new();

                for bs_id in &cfg.failover.bs_priority_chain {
                    if bs_candidate_ids.len() >= 12 {
                        break;
                    }
                    if !known_server_ids.contains(bs_id.as_str()) {
                        continue;
                    }
                    if !vkturn_ready && bs_id == crate::vkturn::PROXY_NAME {
                        continue;
                    }
                    if !is_quarantined(bs_id).await && seen_cand.insert(bs_id.clone()) {
                        bs_candidate_ids.push(bs_id.clone());
                    }
                }

                for s in servers {
                    if bs_candidate_ids.len() >= 12 {
                        break;
                    }
                    if s.is_pool || s.id == "Fastest" || s.id == "Fallback" || s.id == "DIRECT" || s.id == "REJECT" || s.id == "GLOBAL" || s.id.starts_with("AUTO-") {
                        continue;
                    }
                    if !vkturn_ready
                        && (s.id == crate::vkturn::PROXY_NAME
                            || s.provider.as_deref() == Some(crate::vkturn::PROVIDER_ID))
                    {
                        continue;
                    }
                    if !is_whitelist_server_full(&s.name, &s.id, s.provider.as_deref(), cfg) {
                        continue;
                    }
                    if !det_cfg.target_bs_provider.is_empty() {
                        if let Some(ref p) = s.provider {
                            if !p.eq_ignore_ascii_case(&det_cfg.target_bs_provider) {
                                continue;
                            }
                        } else {
                            continue;
                        }
                    }
                    if is_quarantined(&s.id).await {
                        continue;
                    }
                    if seen_cand.insert(s.id.clone()) {
                        bs_candidate_ids.push(s.id.clone());
                    }
                }

                // Параллельный L7-пинг до 12 кандидатов БС с семафором 12 (в мобильной сети таймаут 2500-3500мс)
                let bs_ping_timeout = if det_cfg.mobile_mode {
                    (det_cfg.max_acceptable_ping_ms as u64).clamp(2500, 3500)
                } else {
                    1500
                };
                let mut bs_target_id: Option<String> = None;
                let mut bs_target_name: Option<String> = None;

                if !bs_candidate_ids.is_empty() {
                    let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(12));
                    let mut handles = Vec::new();
                    let shared_cfg = std::sync::Arc::new(cfg.clone());

                    for cand_id in &bs_candidate_ids {
                        let http = state.http.clone();
                        let cand_cfg = shared_cfg.clone();
                        let sem_clone = sem.clone();
                        let cand_id_owned = cand_id.clone();
                        handles.push(tokio::spawn(async move {
                            let _permit = sem_clone.acquire().await.ok();
                            let ping = mihomo::ping_server_url(&http, &cand_cfg, &cand_id_owned, bs_ping_timeout, None).await;
                            (cand_id_owned, ping)
                        }));
                    }

                    let mut responsive: Vec<(String, i64)> = Vec::new();
                    for h in handles {
                        if let Ok((id, ping)) = h.await {
                            if ping > 0 {
                                responsive.push((id, ping));
                            }
                        }
                    }

                    // Выбираем узел с наименьшим пингом
                    responsive.sort_by_key(|(_, ping)| *ping);
                    if let Some((best_id, _)) = responsive.first() {
                        if let Some(s) = servers.iter().find(|srv| &srv.id == best_id) {
                            bs_target_id = Some(s.id.clone());
                            bs_target_name = Some(s.name.clone());
                        }
                    }
                }

                // Fallback: если все кандидаты не ответили по пингу, сначала перепроверяем РФ-маяки (WAN-06b),
                // чтобы не переключаться вслепую на [БС] при внезапном обрыве модема/WAN.
                if bs_target_id.is_none() {
                    if det_cfg.check_domestic_beacons && !check_domestic_direct_beacons().await {
                        set_wan_online_cached(false);
                        DETECTOR_CONSECUTIVE_ISOLATION.store(0, std::sync::atomic::Ordering::Relaxed);
                        DETECTOR_CONSECUTIVE_RECOVERY.store(0, std::sync::atomic::Ordering::Relaxed);
                        let wan_warn = Some("Все кандидаты [БС] и РФ-маяки DIRECT недоступны (обрыв WAN) — переключение отменено".to_string());
                        *DETECTOR_LAST_STATUS.lock().await = Some(WhitelistDetectorStatus {
                            state: WhitelistDetectorState::Normal,
                            monitored_provider: det_cfg.monitored_provider.clone(),
                            total_nodes: sample_total,
                            monitored_total_nodes: total_candidates,
                            offline_nodes: offline,
                            online_nodes: online,
                            offline_percent: offline_pct,
                            last_checked: Some(now_str),
                            last_event: None,
                            warning: wan_warn,
                            domestic_ok: Some(false),
                            wan_offline: true,
                            pending_confirmations: 0,
                            confirm_required,
                            cooldown_remaining_secs: 0,
                        });
                        return Ok((None, None));
                    }
                    for bs_id in cfg.failover.bs_priority_chain.iter().chain(bs_candidate_ids.iter()) {
                        if !vkturn_ready && bs_id == crate::vkturn::PROXY_NAME {
                            continue;
                        }
                        if !is_quarantined(bs_id).await {
                            if let Some(s) = servers.iter().find(|srv| {
                                &srv.id == bs_id && !srv.is_pool && srv.id != "free_wl" && srv.id != "free_vpn"
                            }) {
                                bs_target_id = Some(s.id.clone());
                                bs_target_name = Some(s.name.clone());
                                break;
                            }
                        }
                    }
                }

                let mut switched_ok = false;
                let mut post_effect: Option<DetectorPostSwitchEffect> = None;
                let event_msg = if let (Some(target_id), Some(target_name)) = (bs_target_id, bs_target_name) {
                    let switch_res = mihomo::switch_server(&state.http, cfg, &target_id).await;
                    match switch_res {
                        Ok(_) => {
                            switched_ok = true;
                            set_detector_state(WhitelistDetectorState::WhitelistDetected).await;
                            record_switch(&target_id).await;
                            let s_prov = servers.iter().find(|s| s.id == target_id).and_then(|s| s.provider.clone());
                            let msg = format!(
                                "🚨 Детектор Белых Списков: обнаружена блокировка ТСПУ ({}% оффлайн: {}/{} узлов). Аварийный переход на сервер [БС] '{}'",
                                offline_pct, offline, sample_total, target_name
                            );
                            post_effect = Some(DetectorPostSwitchEffect {
                                target_id,
                                target_name,
                                provider: s_prov,
                                update_bs_config: Some(last_good.clone()),
                                notify_kind: Some((
                                    "whitelist_detected",
                                    "Детектор Белых Списков: Активация [БС]",
                                    msg.clone(),
                                )),
                            });
                            msg
                        }
                        Err(e) => {
                            format!(
                                "🚨 Детектор Белых Списков: обнаружена блокировка ({}% оффлайн), но ошибка переключения на '{}': {}",
                                offline_pct, target_name, e
                            )
                        }
                    }
                } else {
                    format!(
                        "🚨 Детектор Белых Списков: обнаружена блокировка ТСПУ ({}% оффлайн: {}/{} узлов), но подходящий сервер [БС] не найден",
                        offline_pct, offline, sample_total
                    )
                };

                state.failover_log.push(&event_msg, switched_ok).await;
                let new_state = if switched_ok {
                    WhitelistDetectorState::WhitelistDetected
                } else {
                    WhitelistDetectorState::Normal
                };

                *DETECTOR_LAST_STATUS.lock().await = Some(WhitelistDetectorStatus {
                    state: new_state,
                    monitored_provider: det_cfg.monitored_provider.clone(),
                    total_nodes: sample_total,
                    monitored_total_nodes: total_candidates,
                    offline_nodes: offline,
                    online_nodes: online,
                    offline_percent: offline_pct,
                    last_checked: Some(now_str),
                    last_event: Some(event_msg.clone()),
                    warning: detector_warning.clone(),
                    domestic_ok,
                    wan_offline: false,
                    pending_confirmations: 0,
                    confirm_required,
                    cooldown_remaining_secs: 0,
                });

                return Ok((Some(event_msg), post_effect));
            } else {
                DETECTOR_CONSECUTIVE_ISOLATION.store(0, std::sync::atomic::Ordering::Relaxed);
                *DETECTOR_LAST_STATUS.lock().await = Some(WhitelistDetectorStatus {
                    state: WhitelistDetectorState::Normal,
                    monitored_provider: det_cfg.monitored_provider.clone(),
                    total_nodes: sample_total,
                    monitored_total_nodes: total_candidates,
                    offline_nodes: offline,
                    online_nodes: online,
                    offline_percent: offline_pct,
                    last_checked: Some(now_str),
                    last_event: None,
                    warning: detector_warning.clone(),
                    domestic_ok,
                    wan_offline: false,
                    pending_confirmations: 0,
                    confirm_required,
                    cooldown_remaining_secs: 0,
                });
            }
        }
        WhitelistDetectorState::WhitelistDetected => {
            DETECTOR_CONSECUTIVE_ISOLATION.store(0, std::sync::atomic::Ordering::Relaxed);
            if verdict == NetworkIsolationVerdict::RecoveryHit {
                let rec_count = DETECTOR_CONSECUTIVE_RECOVERY.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                if rec_count < confirm_required {
                    let pending_warn = detector_warning.or_else(|| {
                        Some(format!(
                            "Зарубежные узлы ожили (подтверждение {}/{}). Повторная проверка через 15 сек...",
                            rec_count, confirm_required
                        ))
                    });
                    *DETECTOR_LAST_STATUS.lock().await = Some(WhitelistDetectorStatus {
                        state: WhitelistDetectorState::WhitelistDetected,
                        monitored_provider: det_cfg.monitored_provider.clone(),
                        total_nodes: sample_total,
                        monitored_total_nodes: total_candidates,
                        offline_nodes: offline,
                        online_nodes: online,
                        offline_percent: offline_pct,
                        last_checked: Some(now_str),
                        last_event: None,
                        warning: pending_warn,
                        domestic_ok,
                        wan_offline: false,
                        pending_confirmations: rec_count,
                        confirm_required,
                        cooldown_remaining_secs: 0,
                    });
                    return Ok((None, None));
                }

                // Блокировка снята и подтверждена! Сбрасываем счётчик; состояние Normal фиксируем
                // только при успешном возврате (или если auto_restore_vps == false) (BUG-098).
                DETECTOR_CONSECUTIVE_RECOVERY.store(0, std::sync::atomic::Ordering::Relaxed);

                let mut restored_msg: Option<String> = None;
                let mut post_effect: Option<DetectorPostSwitchEffect> = None;
                let mut transition_to_normal = !det_cfg.auto_restore_vps;
                if det_cfg.auto_restore_vps {
                    // Защитный отбор кандидата для возврата на обычный VPS:
                    // 1) Не должен быть сервером белых списков (!is_whitelist_server_full).
                    // 2) Приоритеты: last_good_regular_vps -> priority_chain -> любой зарубежный узел.
                    // 3) Выбираем строго из тех, кто ответил alive в недавнем замере (pings) или подтверждён живым быстрым канареечным тестом.
                    let mut candidate_ids: Vec<String> = Vec::new();
                    let mut seen_ids: std::collections::HashSet<String> = std::collections::HashSet::new();

                    if let Some(ref lg) = cfg.failover.last_good_regular_vps {
                        if seen_ids.insert(lg.clone()) {
                            candidate_ids.push(lg.clone());
                        }
                    }
                    for pc in &cfg.failover.priority_chain {
                        if seen_ids.insert(pc.clone()) {
                            candidate_ids.push(pc.clone());
                        }
                    }
                    for s in servers {
                        if candidate_ids.len() >= 16 {
                            break;
                        }
                        if seen_ids.insert(s.id.clone()) {
                            candidate_ids.push(s.id.clone());
                        }
                    }

                    let mut confirmed_target_id: Option<String> = None;
                    let mut confirmed_target_name: Option<String> = None;

                    for cand_id in candidate_ids {
                        let cand_server = match servers.iter().find(|s| s.id == cand_id) {
                            Some(s) => s,
                            None => continue,
                        };

                        if cand_server.is_pool || cand_server.id == "Fastest" || cand_server.id == "Fallback" || cand_server.id == "DIRECT" || cand_server.id == "REJECT" || cand_server.id == "GLOBAL" || cand_server.id.starts_with("AUTO-") {
                            continue;
                        }

                        // Кандидат НЕ должен быть сервером белых списков
                        if is_whitelist_server_full(&cand_server.name, &cand_server.id, cand_server.provider.as_deref(), cfg) {
                            continue;
                        }

                        // Отсев российских нод
                        if det_cfg.exclude_ru_nodes && is_ru_node(&cand_server.name, &cand_server.id) {
                            continue;
                        }

                        // Не должен быть в карантине
                        if is_quarantined(&cand_server.id).await {
                            continue;
                        }

                        // Проверяем доступность: либо подтверждён в pings, либо подтверждаем канареечным L7-тестом
                        let fallback_ping_timeout = if det_cfg.mobile_mode {
                            (det_cfg.max_acceptable_ping_ms as u64).clamp(2000, 3000)
                        } else {
                            1500
                        };
                        let is_alive = if let Some(&p) = pings.get(&cand_server.id) {
                            p > 0 && p <= (det_cfg.max_acceptable_ping_ms as i64)
                        } else {
                            let ms = mihomo::ping_server_url(&state.http, cfg, &cand_server.id, fallback_ping_timeout, None).await;
                            ms > 0 && ms <= (det_cfg.max_acceptable_ping_ms as i64)
                        };

                        if is_alive {
                            confirmed_target_id = Some(cand_server.id.clone());
                            confirmed_target_name = Some(cand_server.name.clone());
                            break;
                        }
                    }

                    if let (Some(vps_id), Some(vps_name)) = (confirmed_target_id, confirmed_target_name) {
                        let target_server = servers.iter().find(|s| s.id == vps_id);

                        // Мягкое переключение со сбросом сокетов при переходе с БС на обычный VPS
                        let switch_res = mihomo::switch_server(&state.http, cfg, &vps_id).await;
                        match switch_res {
                            Ok(_) => {
                                transition_to_normal = true;
                                record_switch(&vps_id).await;
                                let s_prov = target_server.and_then(|s| s.provider.clone());

                                let msg = format!(
                                    "🟢 Детектор Белых Списков: блокировка ТСПУ снята (доступно {}/{} узлов, оффлайн {}%). Мягкий возврат на обычный VPS '{}'",
                                    online, sample_total, offline_pct, vps_name
                                );
                                state.failover_log.push(&msg, true).await;
                                post_effect = Some(DetectorPostSwitchEffect {
                                    target_id: vps_id,
                                    target_name: vps_name,
                                    provider: s_prov,
                                    update_bs_config: None,
                                    notify_kind: Some((
                                        "whitelist_restored",
                                        "Детектор Белых Списков: Возврат на VPS",
                                        msg.clone(),
                                    )),
                                });
                                restored_msg = Some(msg);
                            }
                            Err(e) => {
                                let err_msg = format!(
                                    "🟢 Детектор Белых Списков: блокировка снята, но сбой возврата на '{}': {}",
                                    vps_name, e
                                );
                                state.failover_log.push(&err_msg, false).await;
                                restored_msg = Some(err_msg);
                            }
                        }
                    }
                }

                let new_state = if transition_to_normal {
                    set_detector_state(WhitelistDetectorState::Normal).await;
                    WhitelistDetectorState::Normal
                } else {
                    WhitelistDetectorState::WhitelistDetected
                };

                let final_msg = restored_msg.unwrap_or_else(|| {
                    format!(
                        "🟢 Детектор Белых Списков: блокировка снята (доступно {}/{} узлов, оффлайн {}%)",
                        online, sample_total, offline_pct
                    )
                });

                *DETECTOR_LAST_STATUS.lock().await = Some(WhitelistDetectorStatus {
                    state: new_state,
                    monitored_provider: det_cfg.monitored_provider.clone(),
                    total_nodes: sample_total,
                    monitored_total_nodes: total_candidates,
                    offline_nodes: offline,
                    online_nodes: online,
                    offline_percent: offline_pct,
                    last_checked: Some(now_str),
                    last_event: Some(final_msg.clone()),
                    warning: detector_warning.clone(),
                    domestic_ok,
                    wan_offline: false,
                    pending_confirmations: 0,
                    confirm_required,
                    cooldown_remaining_secs: 0,
                });

                return Ok((Some(final_msg), post_effect));
            } else {
                DETECTOR_CONSECUTIVE_RECOVERY.store(0, std::sync::atomic::Ordering::Relaxed);
                *DETECTOR_LAST_STATUS.lock().await = Some(WhitelistDetectorStatus {
                    state: WhitelistDetectorState::WhitelistDetected,
                    monitored_provider: det_cfg.monitored_provider.clone(),
                    total_nodes: sample_total,
                    monitored_total_nodes: total_candidates,
                    offline_nodes: offline,
                    online_nodes: online,
                    offline_percent: offline_pct,
                    last_checked: Some(now_str),
                    last_event: None,
                    warning: detector_warning,
                    domestic_ok,
                    wan_offline: false,
                    pending_confirmations: 0,
                    confirm_required,
                    cooldown_remaining_secs: 0,
                });
            }
        }
    }

    Ok((None, None))
}

/// Ручной или таймерный запуск проверки детектора белых списков
pub async fn run_whitelist_detector_check(state: &AppState, reason: &str) -> Result<String, String> {
    let cfg = state.config.read().await.clone();
    // Канонический порядок блокировок: config_lock -> CHECK_IN_PROGRESS -> speedtest_lock
    let check_res = crate::failover::CHECK_IN_PROGRESS.try_lock();
    let speedtest_res = state.speedtest_lock.try_lock();
    let flags = crate::failover::ScanGuardFlags {
        failover_enabled: cfg.failover.enabled
            || cfg.failover.whitelist_detector.enabled
            || reason == "manual"
            || reason == "Ручной запуск из API",
        service_stopped: crate::watchdog::is_service_stopped(),
        speedtest_running: speedtest_res.is_err(),
        check_in_progress: check_res.is_err(),
    };
    if let Err(skip) = crate::failover::scan_allowed(flags) {
        return Ok(skip.message("Детектор БС"));
    }
    let Ok(check_guard) = check_res else {
        return Ok(crate::failover::SkipReason::CheckInProgress.message("Детектор БС"));
    };
    let Ok(speedtest_guard) = speedtest_res else {
        return Ok(crate::failover::SkipReason::SpeedtestRunning.message("Детектор БС"));
    };

    let servers = mihomo::get_servers(&state.http, &cfg, &cfg.failover.priority_chain).await?;
    let (msg_opt, effect_opt) =
        evaluate_and_apply_whitelist_detector_core(state, &cfg, &servers, reason).await?;

    // BUG-077: освобождаем speedtest_lock и CHECK_IN_PROGRESS ДО handle_whitelist_transition / update_config / notify_failover
    drop(speedtest_guard);
    drop(check_guard);

    if let Some(effect) = effect_opt {
        apply_detector_post_switch_effect(state, &cfg, effect).await;
    }

    match msg_opt {
        Some(msg) => Ok(msg),
        None => {
            let status = get_whitelist_detector_status().await;
            Ok(format!(
                "Детектор БС ({reason}): статус {:?}, оффлайн {}% ({}/{} узлов). Переключение не требуется.",
                status.state, status.offline_percent, status.offline_nodes, status.total_nodes
            ))
        }
    }
}

pub async fn current_live_status(
    active_id: &str,
    active_name: &str,
    active_ping: i64,
    cfg: &crate::config::AppConfig,
) -> String {
    if !cfg.failover.enabled {
        return "Failover выключен".to_string();
    }
    if let Some(canary) = canary_status().await {
        return format!(
            "Тестирование кандидата '{}' (Canary Soak: {}/{} с, {} КБ загружено)",
            canary.target_name,
            canary.elapsed_secs,
            canary.duration_secs,
            canary.total_bytes / 1024
        );
    }
    let act_label = if !active_name.is_empty() { active_name } else if !active_id.is_empty() { active_id } else { "не выбран" };
    let ping_str = if active_ping > 0 { format!("{active_ping} мс") } else { "—".to_string() };

    let det_state = get_detector_state().await;
    if det_state == WhitelistDetectorState::WhitelistDetected {
        return format!("🛡️ Режим белых списков активен: '{act_label}' ({ping_str}, мониторинг снятия блокировки)");
    }

    if !cfg.failover.priority_chain.is_empty() {
        if let Some(top_id) = cfg.failover.priority_chain.first() {
            if top_id == active_id || top_id == act_label {
                return format!("Штатно: активен приоритетный узел '{act_label}' ({ping_str})");
            } else {
                return format!("Удержание узла '{act_label}' ({ping_str}, поиск доступных в приоритете)");
            }
        }
    }
    format!("Активен '{act_label}' ({ping_str})")
}

/// Безопасный срез UTF-8 строки с округлением границ по `is_char_boundary` (AUD-17).
pub fn utf8_safe_slice(s: &str, start: usize, max_bytes: usize) -> &str {
    if start >= s.len() {
        return "";
    }
    let mut safe_start = start;
    while safe_start < s.len() && !s.is_char_boundary(safe_start) {
        safe_start += 1;
    }
    let mut end = std::cmp::min(safe_start.saturating_add(max_bytes), s.len());
    while end > safe_start && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[safe_start..end]
}

#[cfg(test)]
mod wave1_probe_tests {
    use super::*;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn mk_srv(id: &str, name: &str) -> Server {
        Server {
            id: id.into(),
            name: name.into(),
            protocol: "VLESS".into(),
            host: "1.2.3.4".into(),
            port: 443,
            is_active: false,
            is_pool_selected: false,
            is_priority: false,
            ping_ms: 0,
            provider: None,
            provider_name: None,
            is_pool: false,
            resolved_ip: None,
        }
    }

    #[test]
    fn regression_bug_033_classify_sni_utf8_servername_and_node_boundary() {
        // 1. Турецкая `İ` (расширяется при to_lowercase()) до `sni:` не должна паниковать
        let srv_istanbul = mk_srv("tr1", "İstanbul Node");
        let yaml_istanbul = "proxies:\n  - name: \"İstanbul Node\"\n    type: vless\n    sni: gosuslugi.ru\n";
        let res_tr = classify_server_whitelist_suitability(&srv_istanbul, Some(yaml_istanbul), false);
        assert!(res_tr.score >= 35, "domestic sni after İ must be detected without panic");

        // 2. Стандартное поле Mihomo `servername:` должно давать +35 баллов
        let srv_reality = mk_srv("rel1", "Reality Node");
        let yaml_reality = "proxies:\n  - name: \"Reality Node\"\n    type: vless\n    servername: gosuslugi.ru\n";
        let res_rel = classify_server_whitelist_suitability(&srv_reality, Some(yaml_reality), false);
        assert!(res_rel.score >= 35, "servername: gosuslugi.ru must grant domestic SNI score");

        // 3. SNI соседней ноды не должен утекать в предыдущую ноду
        let srv_plain = mk_srv("de1", "Germany Plain");
        let yaml_two = concat!(
            "proxies:\n",
            "  - name: \"Germany Plain\"\n",
            "    type: vless\n",
            "    servername: example.com\n",
            "  - name: \"Next BS Node\"\n",
            "    type: vless\n",
            "    servername: gosuslugi.ru\n",
        );
        let res_plain = classify_server_whitelist_suitability(&srv_plain, Some(yaml_two), false);
        assert_eq!(res_plain.score, 0, "SNI of next node must not bleed into previous node");
    }

    #[tokio::test]
    async fn regression_bug_098_detector_state_unchanged_on_switch_500() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first = req.lines().next().unwrap_or("");
                    if first.starts_with("PUT /proxies/") {
                        let _ = sock.write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 4\r\n\r\nfail").await;
                    } else if first.contains("/delay") {
                        // Зарубежный узел оффлайн (503), БС узел онлайн (50мс)
                        if first.contains("bs_node") {
                            let body = r#"{"delay":50}"#;
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = sock.write_all(resp.as_bytes()).await;
                        } else {
                            let _ = sock.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n").await;
                        }
                    } else {
                        let _ = sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}").await;
                    }
                });
            }
        });

        let root = std::env::temp_dir().join(format!("xkeen-bug098-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&root).unwrap();
        let json_path = root.join("config.json");
        let mut cfg = crate::config::AppConfig::default();
        cfg.mihomo.host = "127.0.0.1".to_string();
        cfg.mihomo.port = port;
        cfg.failover.whitelist_detector.enabled = true;
        cfg.failover.whitelist_detector.confirm_checks = 1;
        cfg.failover.whitelist_detector.check_domestic_beacons = false;
        cfg.failover.whitelist_detector.trigger_offline_percent = 50;
        cfg.whitelist_servers = vec!["bs_node".to_string()];
        crate::config::save(&json_path, &cfg).await.unwrap();

        let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg.clone())));
        let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
        let state = AppState {
            config: config_arc,
            config_path: Arc::new(json_path),
            http: reqwest::Client::new(),
            failover_log: Arc::new(crate::failover::FailoverLog::default()),
            routing_lock: Arc::new(tokio::sync::Mutex::new(())),
            config_lock: Arc::new(tokio::sync::Mutex::new(())),
            speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
            zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
            antigravity: ag,
            vkturn: crate::vkturn::VkTurnManager::new(),
            multiwan: crate::multiwan::MultiWanManager::new(),
        };

        set_detector_state(WhitelistDetectorState::Normal).await;
        DETECTOR_CONSECUTIVE_ISOLATION.store(0, std::sync::atomic::Ordering::Relaxed);
        *DETECTOR_MANUAL_COOLDOWN_UNTIL.lock().await = None;

        let mut foreign = mk_srv("de_1", "Germany 1");
        foreign.is_active = true;
        let bs = mk_srv("bs_node", "RU [БС]");
        let servers = vec![foreign, bs];

        let _ = evaluate_and_apply_whitelist_detector(&state, &cfg, &servers, "manual").await;
        assert_eq!(
            get_detector_state().await,
            WhitelistDetectorState::Normal,
            "DETECTOR_STATE не должен переходить в WhitelistDetected при HTTP 500 на switch_server"
        );
        let events = state.failover_log.snapshot().await;
        assert!(
            events.first().is_some_and(|e| !e.switched),
            "при сбое switch_server в failover_log должно писаться switched == false"
        );

        srv.abort();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn regression_bug_198_is_safe_provider_name_blocks_traversal() {
        assert!(is_safe_provider_name("my_provider-1"));
        assert!(!is_safe_provider_name(""));
        assert!(!is_safe_provider_name("."));
        assert!(!is_safe_provider_name(".."));
        assert!(!is_safe_provider_name("../../etc/passwd"));
        assert!(!is_safe_provider_name("sub/prov"));
        assert!(!is_safe_provider_name("sub\\prov"));
        assert!(!is_safe_provider_name("prov\0evil"));
    }

    #[tokio::test]
    async fn regression_bug_198_beacons_fast_return_and_abort_hanging() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let slow_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let slow_addr = slow_listener.local_addr().unwrap();
        let slow_task = tokio::spawn(async move {
            if let Ok((_sock, _)) = slow_listener.accept().await {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            }
        });

        let fast_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fast_addr = fast_listener.local_addr().unwrap();
        let fast_task = tokio::spawn(async move {
            if let Ok((mut sock, _)) = fast_listener.accept().await {
                let mut req_buf = [0u8; 512];
                let _ = sock.read(&mut req_buf).await;
                let _ = sock
                    .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
                let _ = sock.shutdown().await;
            }
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_millis(2500))
            .build()
            .unwrap();
        let slow_url = format!("http://{slow_addr}/slow");
        let fast_url = format!("http://{fast_addr}/fast");
        let t0 = std::time::Instant::now();
        let ok = check_direct_beacons_with_client(&client, &[&slow_url, &fast_url]).await;
        let elapsed = t0.elapsed();

        slow_task.abort();
        fast_task.abort();
        assert!(ok, "быстрый маяк должен вернуть true");
        assert!(
            elapsed < std::time::Duration::from_millis(1200),
            "check_direct_beacons_with_client должен возвращаться сразу после первого успешного маяка, заняло {:?}",
            elapsed
        );
    }

    #[tokio::test]
    async fn regression_bug_198_concurrent_set_detector_state_no_tmp_race() {
        let mut set = tokio::task::JoinSet::new();
        for i in 0..8u32 {
            set.spawn(async move {
                let st = if i % 2 == 0 {
                    WhitelistDetectorState::Normal
                } else {
                    WhitelistDetectorState::WhitelistDetected
                };
                set_detector_state(st).await;
            });
        }
        while let Some(r) = set.join_next().await {
            r.expect("concurrent set_detector_state must not panic");
        }
        set_detector_state(WhitelistDetectorState::Normal).await;
        assert_eq!(get_detector_state().await, WhitelistDetectorState::Normal);
    }

    #[tokio::test]
    async fn regression_bug_198_canary_download_bounded_no_oom() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let hdr = "HTTP/1.1 200 OK\r\nContent-Length: 10485760\r\n\r\n";
                let _ = sock.write_all(hdr.as_bytes()).await;
                let chunk = vec![b'A'; 16384];
                for _ in 0..640 {
                    if sock.write_all(&chunk).await.is_err() {
                        break;
                    }
                }
            }
        });

        let res = super::super::perform_canary_download_detailed(
            port,
            "http://example.invalid/huge",
            4096,
            3000,
        )
        .await
        .expect("bounded canary download must succeed without reading entire 10MB body");
        srv.abort();
        assert_eq!(res.bytes_downloaded, 4096);
    }
}
