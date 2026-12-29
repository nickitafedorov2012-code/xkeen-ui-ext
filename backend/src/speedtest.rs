use serde::{Deserialize, Serialize};
use std::time::Instant;
use std::collections::HashMap;
use serde_json::json;
use crate::{config::AppConfig, log_i, log_w};

#[derive(Deserialize)]
pub struct SpeedtestRequest {
    pub server_id: String,
}

#[derive(Serialize)]
pub struct SpeedtestResponse {
    pub server_id: String,
    pub latency_ms: u32,
    pub speed_mbps: f64,
    pub bytes_downloaded: u64,
    pub duration_secs: f64,
    #[serde(default)]
    pub verified: bool,
}



/// Восстановление точного снимка выбора групп Selector, сохраненного перед замером
pub async fn restore_groups_snapshot(
    http: &reqwest::Client,
    cfg: &AppConfig,
    snapshot: &HashMap<String, String>,
) {
    if snapshot.is_empty() {
        return;
    }
    log_i!("Восстановление снимка групп выбора после Speedtest ({} групп)", snapshot.len());
    for (group_name, orig_target) in snapshot {
        let _ = crate::mihomo::m_put(
            http,
            cfg,
            &format!("/proxies/{}", crate::mihomo::urlencoding_lite(group_name)),
            json!({ "name": orig_target }),
            3,
        ).await;
    }
}

/// Снимок для изолированного замера (баг 84): только группа Canary Probe с её текущим выбором.
/// Без этой группы замер не выполняется — переключать всю LAN ради теста недопустимо.
pub fn isolated_speedtest_snapshot(
    proxies: &std::collections::BTreeMap<String, serde_json::Value>,
) -> Result<HashMap<String, String>, String> {
    let group = proxies.get(crate::mihomo::CANARY_PROBE_GROUP_NAME).ok_or_else(|| {
        "Изолированный тест скорости недоступен: в ядре Mihomo нет группы Canary Probe. \
         Сохраните настройки маршрутизации (или перезапустите Mihomo) и повторите"
            .to_string()
    })?;
    let now = group.get("now").and_then(|n| n.as_str()).unwrap_or("DIRECT").to_string();
    let mut snap = HashMap::new();
    snap.insert(crate::mihomo::CANARY_PROBE_GROUP_NAME.to_string(), now);
    Ok(snap)
}

/// SPD-01: отмена привязана к «поколению» замера, а не к глобальному флагу.
/// Раньше cancel → старт нового замера (reset флага) → старый замер терял признак
/// отмены и восстанавливал snapshot групп, затирая ручной выбор пользователя.
static SPEEDTEST_GENERATION: portable_atomic::AtomicU64 = portable_atomic::AtomicU64::new(0);

/// Принудительная отмена активного замера скорости при ручном выборе сервера пользователем.
/// Аннулирует снимок отката (restore) у ВСЕХ замеров текущего и прошлых поколений.
pub fn cancel_active_speedtest() {
    SPEEDTEST_GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    log_i!("Speedtest: получен сигнал прерывания ради ручного выбора сервера пользователем");
}

/// Текущее поколение замера (фиксируется при старте нового замера).
pub fn speedtest_generation() -> u64 {
    SPEEDTEST_GENERATION.load(std::sync::atomic::Ordering::SeqCst)
}

/// Замер отменён, если после старта этого замера поколение изменилось (был cancel).
pub fn is_speedtest_aborted(gen: u64) -> bool {
    SPEEDTEST_GENERATION.load(std::sync::atomic::Ordering::SeqCst) != gen
}

/// RAII guard для гарантированного восстановления конфигурации групп Selector при любом выходе/отмене
pub struct NodeGroupGuard {
    http: reqwest::Client,
    cfg: AppConfig,
    snapshot: Option<HashMap<String, String>>,
    need_restore: bool,
    /// SPD-01: поколение замера, к которому привязан guard
    gen: u64,
}

impl NodeGroupGuard {
    pub fn new(
        http: &reqwest::Client,
        cfg: &AppConfig,
        snapshot: HashMap<String, String>,
        need_restore: bool,
        gen: u64,
    ) -> Self {
        Self {
            http: http.clone(),
            cfg: cfg.clone(),
            snapshot: Some(snapshot),
            need_restore,
            gen,
        }
    }

    pub async fn restore(&mut self) {
        if is_speedtest_aborted(self.gen) {
            self.defuse();
            return;
        }
        if self.need_restore {
            if let Some(snapshot) = self.snapshot.take() {
                restore_groups_snapshot(&self.http, &self.cfg, &snapshot).await;
                self.need_restore = false;
            }
        }
    }

    pub fn defuse(&mut self) {
        self.need_restore = false;
        self.snapshot = None;
    }
}

impl Drop for NodeGroupGuard {
    fn drop(&mut self) {
        if is_speedtest_aborted(self.gen) {
            self.defuse();
            return;
        }
        if self.need_restore {
            if let Some(snapshot) = self.snapshot.take() {
                let http = self.http.clone();
                let cfg = self.cfg.clone();
                tokio::spawn(async move {
                    restore_groups_snapshot(&http, &cfg, &snapshot).await;
                });
            }
        }
    }
}

/// Разрешение виртуальной карточки бесплатной подписки (`free_wl` / `free_vpn`) в имя активного (или первого) листа провайдера.
fn pick_virtual_provider_leaf(
    provider_id: &str,
    proxies: &std::collections::BTreeMap<String, serde_json::Value>,
    providers_resp: &serde_json::Value,
) -> Result<String, String> {
    let nodes: Vec<String> = providers_resp
        .get("providers")
        .and_then(|p| p.get(provider_id))
        .and_then(|p| p.get("proxies"))
        .and_then(|arr| arr.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.get("name").and_then(|v| v.as_str()).map(str::trim))
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    if nodes.is_empty() {
        return Err(format!(
            "Бесплатная подписка '{provider_id}' ещё не подключена (нет активного узла в пуле). Сначала нажмите «Подключить»."
        ));
    }

    if provider_id == crate::free_sub::FREE_WL_PROVIDER_ID {
        if let Some(wl_now) = proxies
            .get(crate::routing::WHITELIST_GROUP_NAME)
            .and_then(|g| g.get("now"))
            .and_then(|v| v.as_str())
        {
            if nodes.iter().any(|n| n == wl_now) {
                return Ok(wl_now.to_string());
            }
        }
    }

    let active_leaf = crate::mihomo::resolve_active_leaf(proxies);
    if !active_leaf.is_empty() && nodes.iter().any(|n| n == &active_leaf) {
        return Ok(active_leaf);
    }

    Ok(nodes[0].clone())
}

/// Выполнение замера скорости загрузки через выбранный прокси-сервер.
/// Сериализовано через `mihomo::canary_probe_lock()` (BUG-078), чтобы два параллельных
/// замера скорости не перезаписывали единую группу `Canary Probe` друг у друга.
pub async fn run_speedtest(
    _http: &reqwest::Client,
    _cfg: &AppConfig,
    server_id: &str,
) -> Result<SpeedtestResponse, String> {
    let raw_server = server_id.trim();
    if raw_server.is_empty() {
        return Err("Идентификатор сервера для Speedtest не может быть пустым".to_string());
    }

    let _speedtest_guard = crate::mihomo::canary_probe_lock()
        .try_lock()
        .map_err(|_| "Тест скорости уже выполняется для другого сервера — дождитесь завершения".to_string())?;

    // 1. Баг 84: замер изолирован — переключается только группа Canary Probe (слушатель 127.0.0.1:7894),
    // трафик LAN, группа БС и остальные selector-группы не трогаются.
    let proxies_now = crate::mihomo::get_proxies(_http, _cfg)
        .await
        .map_err(|e| format!("Ошибка получения списка прокси ядра Mihomo: {}", e))?;

    let resolved_target = if (raw_server == crate::free_sub::FREE_WL_PROVIDER_ID
        || raw_server == crate::free_sub::FREE_VPN_PROVIDER_ID)
        && !proxies_now.contains_key(raw_server)
    {
        let providers_resp = crate::mihomo::m_get(_http, _cfg, "/providers/proxies")
            .await
            .map_err(|e| format!("Ошибка получения провайдеров ядра Mihomo: {}", e))?;
        let leaf = pick_virtual_provider_leaf(raw_server, &proxies_now, &providers_resp)?;
        log_i!("Speedtest: виртуальная карточка '{}' разрешена в узел '{}'", raw_server, leaf);
        leaf
    } else {
        raw_server.to_string()
    };
    let target_server = resolved_target.as_str();

    log_i!("Запуск теста скорости для сервера '{}'", target_server);
    // SPD-01: фиксируем поколение замера — отмена определяется изменением поколения
    let my_gen = speedtest_generation();

    let group_snapshot = isolated_speedtest_snapshot(&proxies_now)?;
    let original_server = group_snapshot
        .get(crate::mihomo::CANARY_PROBE_GROUP_NAME)
        .cloned()
        .unwrap_or_default();

    if is_speedtest_aborted(my_gen) {
        return Err("Тест скорости прерван пользователем".to_string());
    }

    // 2. Переключение изолированной группы на запрошенный сервер (без сброса соединений LAN)
    let need_restore = if original_server != target_server {
        match crate::mihomo::switch_selector(_http, _cfg, crate::mihomo::CANARY_PROBE_GROUP_NAME, target_server).await {
            Ok(_) => true,
            Err(e) => return Err(format!("Не удалось направить тестовую группу на сервер '{}': {}", target_server, e)),
        }
    } else {
        false
    };

    let mut guard = NodeGroupGuard::new(_http, _cfg, group_snapshot, need_restore, my_gen);

    if is_speedtest_aborted(my_gen) {
        guard.defuse();
        return Err("Тест скорости прерван пользователем".to_string());
    }

    // 3. Подтверждение тестового маршрута в runtime (DIAG-01)
    let current_proxies = match crate::mihomo::get_proxies(_http, _cfg).await {
        Ok(p) => p,
        Err(e) => {
            return Err(format!("Ошибка проверки прокси ядра Mihomo: {}", e));
        }
    };
    let current_leaf = current_proxies
        .get(crate::mihomo::CANARY_PROBE_GROUP_NAME)
        .and_then(|g| g.get("now"))
        .and_then(|n| n.as_str())
        .unwrap_or("")
        .to_string();
    let is_confirmed = current_leaf == target_server;

    if !is_confirmed {
        return Err(format!(
            "Подтверждение тестового маршрута не удалось: сервер '{}' не стал активным в ядре Mihomo (текущий: '{}')",
            target_server,
            if current_leaf.is_empty() { "не определён" } else { &current_leaf }
        ));
    }

    // 4. Замер задержки выбранного узла через API ядра Mihomo
    let mut first_byte_ms = 0u32;
    let measured_ping = crate::mihomo::ping_server_url(_http, _cfg, target_server, 4000, Some("https://cp.cloudflare.com")).await;
    if measured_ping > 0 {
        first_byte_ms = measured_ping as u32;
    }

    // 5. Тестовые зеркала для скачивания чанка (5-10 МБ)
    let test_urls = [
        "https://speed.cloudflare.com/__down?bytes=5242880",
        "http://cachefly.cachefly.net/5mb.test",
        "https://proof.ovh.net/files/1Mb.dat",
    ];

    // Скачивание через изолированный слушатель Canary Probe — ровно через выбранный узел, а не по правилам
    let proxy_url = format!("http://127.0.0.1:{}", crate::routing::CANARY_PROBE_PORT);
    let proxy = match reqwest::Proxy::all(&proxy_url) {
        Ok(p) => p,
        Err(e) => {
            guard.restore().await;
            return Err(format!("Ошибка создания прокси: {}", e));
        }
    };

    let client = match reqwest::Client::builder()
        .proxy(proxy)
        .timeout(std::time::Duration::from_secs(20))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            guard.restore().await;
            return Err(format!("Ошибка инициализации HTTP клиента: {}", e));
        }
    };

    // 6. Измерение ТОЛЬКО интервала передачи данных (DIAG-01)
    let mut total_bytes = 0u64;
    let mut transfer_duration_secs = 0.0f64;
    let mut success = false;

    for url in &test_urls {
        if is_speedtest_aborted(my_gen) {
            log_i!("Speedtest: получен сигнал прерывания перед скачиванием чанка");
            guard.defuse();
            return Err("Тест скорости прерван пользователем".to_string());
        }
        let req_start = Instant::now();
        match client.get(*url).send().await {
            Ok(mut resp) => {
                if !resp.status().is_success() {
                    continue;
                }
                if first_byte_ms == 0 {
                    first_byte_ms = req_start.elapsed().as_millis() as u32;
                }

                let transfer_start = Instant::now();
                let mut chunk_bytes = 0u64;
                let mut stream_had_error = false;
                loop {
                    match resp.chunk().await {
                        Ok(Some(chunk)) => {
                            if is_speedtest_aborted(my_gen) {
                                log_i!("Speedtest: замер прерван пользователем во время потока, отменяем скачивание");
                                guard.defuse();
                                return Err("Тест скорости прерван пользователем".to_string());
                            }
                            chunk_bytes += chunk.len() as u64;
                            // Если скачали больше 5 МБ или прошло больше 8 секунд — завершаем замер
                            if chunk_bytes >= 5 * 1024 * 1024 || transfer_start.elapsed().as_secs() >= 8 {
                                break;
                            }
                        }
                        Ok(None) => break,
                        Err(e) => {
                            log_w!("Speedtest: обрыв потока скачивания с {}: {}", url, e);
                            stream_had_error = true;
                            break;
                        }
                    }
                }
                let elapsed = transfer_start.elapsed().as_secs_f64().max(0.001);
                if is_chunk_transfer_valid(chunk_bytes, stream_had_error) {
                    total_bytes = chunk_bytes;
                    transfer_duration_secs = elapsed;
                    success = true;
                    break;
                }
            }
            Err(e) => {
                log_w!("Ошибка скачивания с {}: {}", url, e);
            }
        }
    }

    if is_speedtest_aborted(my_gen) {
        log_i!("Speedtest: прерван пользователем, откат групп отменён");
        guard.defuse();
        return Err("Тест скорости прерван пользователем".to_string());
    }

    // 7. Восстанавливаем исходную структуру групп выбора сразу после замера
    guard.restore().await;

    if !success || total_bytes == 0 {
        return Err("Не удалось выполнить тест скорости: тестовые узлы недоступны".to_string());
    }

    // Время замера включает строго интервал передачи данных, без накладных расходов на переключение и откат
    let speed_mbps = calculate_speed(total_bytes, transfer_duration_secs);

    log_i!(
        "Тест скорости для '{}' завершён: {} Мбит/с ({} байт за {:.2} с, отклик {} мс)",
        target_server,
        speed_mbps,
        total_bytes,
        transfer_duration_secs,
        first_byte_ms
    );

    Ok(SpeedtestResponse {
        server_id: target_server.to_string(),
        latency_ms: first_byte_ms,
        speed_mbps,
        bytes_downloaded: total_bytes,
        duration_secs: (transfer_duration_secs * 100.0).round() / 100.0,
        verified: true,
    })
}

/// Расчет скорости в Мбит/с с защитой от деления на ноль.
pub fn calculate_speed(total_bytes: u64, duration_secs: f64) -> f64 {
    let dur = duration_secs.max(0.001);
    ((total_bytes as f64 * 8.0) / (dur * 1_000_000.0) * 100.0).round() / 100.0
}

/// Валидация результата потоковой загрузки чанков в speedtest (BUG-222):
/// обрыв потока (`stream_had_error = true`) не должен засчитываться как успешный замер даже при >100 КБ.
pub(crate) fn is_chunk_transfer_valid(chunk_bytes: u64, stream_had_error: bool) -> bool {
    !stream_had_error && chunk_bytes > 100_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_calculate_speed_normal() {
        let speed = calculate_speed(5242880, 2.0);
        assert_eq!(speed, 20.97);
    }

    #[test]
    fn test_calculate_speed_zero_duration_safe() {
        let speed = calculate_speed(1_000_000, 0.0);
        assert!(!speed.is_nan());
        assert!(!speed.is_infinite());
        assert!(speed > 0.0);
    }

    #[test]
    fn test_calculate_speed_zero_bytes() {
        let speed = calculate_speed(0, 1.0);
        assert_eq!(speed, 0.0);
    }

    #[tokio::test]
    async fn test_node_group_guard_raii_drop() {
        let http = reqwest::Client::new();
        let cfg = AppConfig::default();
        let mut snapshot = HashMap::new();
        snapshot.insert("PROXY".to_string(), "ServerA".to_string());

        let mut guard = NodeGroupGuard::new(&http, &cfg, snapshot, true, speedtest_generation());
        assert!(guard.need_restore);
        assert!(guard.snapshot.is_some());
        guard.defuse();
        assert!(!guard.need_restore);
        assert!(guard.snapshot.is_none());
    }

    #[tokio::test]
    async fn test_cancel_active_speedtest_defuses_guard() {
        let http = reqwest::Client::new();
        let cfg = AppConfig::default();
        let mut snapshot = HashMap::new();
        snapshot.insert("PROXY".to_string(), "ServerOld".to_string());

        // SPD-01 anti-regression: отмена привязана к поколению — новый старт замера
        // больше не «оживляет» старый отменённый замер (глобальный флаг убран)
        let gen = speedtest_generation();
        assert!(!is_speedtest_aborted(gen));

        let mut guard = NodeGroupGuard::new(&http, &cfg, snapshot, true, gen);
        assert!(guard.need_restore);

        // Пользователь переключает сервер вручную:
        cancel_active_speedtest();
        assert!(is_speedtest_aborted(gen));

        // Проверяем, что restore() при активном аборте сбрасывает флаг и не трогает группы
        guard.restore().await;
        assert!(!guard.need_restore);
        assert!(guard.snapshot.is_none());

        // Новый замер получает новое поколение и НЕ считается отменённым
        let new_gen = speedtest_generation();
        assert_ne!(new_gen, gen, "cancel must bump the generation");
        assert!(!is_speedtest_aborted(new_gen));
    }

    #[test]
    fn regression_bug_84_speedtest_switches_only_isolated_probe_group() {
        // Баг 84: speedtest вызывал switch_server — вся LAN (включая 🛡️ Whitelist в режиме БС) уходила
        // на тестовый сервер. Теперь переключается только изолированная группа Canary Probe.
        let mut proxies = std::collections::BTreeMap::new();
        proxies.insert("PROXY".to_string(), serde_json::json!({"type": "Selector", "now": "node-a"}));
        proxies.insert("🛡️ Whitelist".to_string(), serde_json::json!({"type": "Selector", "now": "bs-1"}));
        proxies.insert(
            crate::mihomo::CANARY_PROBE_GROUP_NAME.to_string(),
            serde_json::json!({"type": "Selector", "now": "node-a", "all": ["node-a", "node-b"]}),
        );
        let snap = isolated_speedtest_snapshot(&proxies).unwrap();
        assert_eq!(snap.len(), 1, "в снимке/откате только группа Canary Probe, остальные группы не трогаются");
        assert_eq!(snap.get(crate::mihomo::CANARY_PROBE_GROUP_NAME).map(String::as_str), Some("node-a"));

        proxies.remove(crate::mihomo::CANARY_PROBE_GROUP_NAME);
        let err = isolated_speedtest_snapshot(&proxies).unwrap_err();
        assert!(err.contains("Canary"), "без изолированной группы — отказ, а не переключение всей LAN: {err}");
    }

    #[test]
    fn regression_speedtest_resolves_virtual_free_sub_cards() {
        let mut proxies = std::collections::BTreeMap::new();
        proxies.insert(
            "PROXY".to_string(),
            serde_json::json!({"type": "Selector", "now": "DIRECT"}),
        );
        proxies.insert(
            crate::routing::WHITELIST_GROUP_NAME.to_string(),
            serde_json::json!({"type": "Selector", "now": "wl-node-2"}),
        );

        let providers = serde_json::json!({
            "providers": {
                "free_wl": {
                    "proxies": [
                        {"name": "wl-node-1"},
                        {"name": "wl-node-2"}
                    ]
                },
                "free_vpn": {
                    "proxies": []
                }
            }
        });

        let resolved_wl = pick_virtual_provider_leaf(crate::free_sub::FREE_WL_PROVIDER_ID, &proxies, &providers).unwrap();
        assert_eq!(resolved_wl, "wl-node-2", "должен выбираться активный узел из группы Whitelist");

        let err_vpn = pick_virtual_provider_leaf(crate::free_sub::FREE_VPN_PROVIDER_ID, &proxies, &providers).unwrap_err();
        assert!(err_vpn.contains("не подключена"), "пустой пул должен давать понятную ошибку: {err_vpn}");
    }

    #[tokio::test]
    async fn regression_bug_078_concurrent_run_speedtest_rejected_while_busy() {
        let _guard = crate::mihomo::canary_probe_lock().lock().await;
        let http = reqwest::Client::new();
        let cfg = AppConfig::default();
        let Err(err) = run_speedtest(&http, &cfg, "NodeA").await else {
            panic!("second concurrent run_speedtest must fail fast while Canary Probe lock is held");
        };
        assert!(
            err.contains("уже выполняется"),
            "expected busy speedtest error, got: {err}"
        );
    }

    #[test]
    fn regression_bug_222_speedtest_rejects_errored_chunk_stream() {
        assert!(is_chunk_transfer_valid(150_000, false));
        assert!(!is_chunk_transfer_valid(150_000, true));
        assert!(!is_chunk_transfer_valid(50_000, false));
    }
}
