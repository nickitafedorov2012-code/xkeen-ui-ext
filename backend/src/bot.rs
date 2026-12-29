//! Telegram Bot Daemon для управления роутером Keenetic через XKeen Route.
//! Поддерживает Long Polling через локальный прокси Mihomo (обход блокировок ТСПУ),
//! авторизацию по Chat ID, интерактивные инлайн-клавиатуры и полный спектр оперативных команд:
//! статус, устройства в сети, тест скорости (Speedtest), выбор узлов, пинг, Zapret-пресеты,
//! блокировка рекламы (AdBlock), кнопка экстренной паники (100% Direct), резервное копирование
//! config.json в виде файла-документа, журнал Failover и обновление панели в 1 клик.

use std::time::Duration;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::time::sleep;

use crate::{log_i, log_w, AppState};

pub fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn server_callback_key(id: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(id.as_bytes());
    let mut out = String::from("srv:");
    for b in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Кэш коротких callback-токенов для длинных доменов (> 64 байт лимит Telegram callback_data, BUG-128).
static DOMAIN_CALLBACK_CACHE: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, (String, std::time::Instant)>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

const DOMAIN_CALLBACK_TTL_SECS: u64 = 3600;
const DOMAIN_CALLBACK_MAX_ENTRIES: usize = 512;

/// Формирует `callback_data` <= 64 байт для операций с доменом (`add_force:`, `add_direct:`, `del_rule:`).
pub fn domain_callback_key(prefix: &str, domain: &str) -> String {
    let direct = format!("{prefix}:{domain}");
    if direct.len() <= 64 {
        return direct;
    }
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(domain.as_bytes());
    let mut tok = String::with_capacity(18);
    tok.push('#');
    for b in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(&mut tok, "{b:02x}");
    }
    let now = std::time::Instant::now();
    if let Ok(mut guard) = DOMAIN_CALLBACK_CACHE.lock() {
        guard.retain(|_, (_, ts)| now.duration_since(*ts).as_secs() < DOMAIN_CALLBACK_TTL_SECS);
        if guard.len() >= DOMAIN_CALLBACK_MAX_ENTRIES {
            guard.clear();
        }
        guard.insert(tok.clone(), (domain.to_string(), now));
    }
    format!("{prefix}:{tok}")
}

/// Разрешает аргумент из `add_force:`/`add_direct:`/`del_rule:` обратно в домен (или сырой домен).
pub fn resolve_domain_callback_arg(arg: &str) -> Option<String> {
    if !arg.starts_with('#') {
        return Some(arg.to_string());
    }
    let now = std::time::Instant::now();
    let guard = DOMAIN_CALLBACK_CACHE.lock().ok()?;
    guard
        .get(arg)
        .filter(|(_, ts)| now.duration_since(*ts).as_secs() < DOMAIN_CALLBACK_TTL_SECS)
        .map(|(dom, _)| dom.clone())
}

/// Построение inline-кнопок анализа домена с гарантией `callback_data.len() <= 64` (BUG-128).
pub fn build_domain_analysis_buttons(
    domain: &str,
    is_force: bool,
    is_direct: bool,
) -> Vec<Vec<InlineKeyboardButton>> {
    let mut buttons = Vec::new();
    if !is_force {
        buttons.push(vec![InlineKeyboardButton {
            text: "➕ Добавить в Force-Proxy".into(),
            callback_data: domain_callback_key("add_force", domain),
        }]);
    }
    if !is_direct {
        buttons.push(vec![InlineKeyboardButton {
            text: "🚫 Добавить в Direct".into(),
            callback_data: domain_callback_key("add_direct", domain),
        }]);
    }
    if is_force || is_direct {
        buttons.push(vec![InlineKeyboardButton {
            text: "🗑️ Удалить из правил".into(),
            callback_data: domain_callback_key("del_rule", domain),
        }]);
    }
    buttons.push(vec![InlineKeyboardButton {
        text: "◀️ В меню".into(),
        callback_data: "cb:menu".into(),
    }]);
    buttons
}


#[derive(Deserialize, Debug, Clone)]
pub struct TelegramUser {
    pub id: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct TelegramUpdate {
    pub update_id: i64,
    pub message: Option<TelegramMessage>,
    pub callback_query: Option<TelegramCallbackQuery>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct TelegramMessage {
    pub message_id: i64,
    pub from: Option<TelegramUser>,
    pub chat: TelegramChat,
    pub text: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct TelegramChat {
    pub id: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct TelegramCallbackQuery {
    pub id: String,
    pub from: Option<TelegramUser>,
    pub message: Option<TelegramMessage>,
    pub data: Option<String>,
}

#[derive(Serialize)]
pub struct InlineKeyboardButton {
    pub text: String,
    pub callback_data: String,
}

#[derive(Serialize)]
struct InlineKeyboardMarkup {
    inline_keyboard: Vec<Vec<InlineKeyboardButton>>,
}

/// Запуск фонового демона Telegram-бота
pub fn spawn(state: AppState) {
    tokio::spawn(async move {
        // Задержка перед стартом, чтобы Mihomo и интерфейсы роутера успели подняться
        sleep(Duration::from_secs(4)).await;
        run_bot_loop(state).await;
    });
}

async fn get_bot_client(proxy_url: &str) -> Option<reqwest::Client> {
    let p_trimmed = proxy_url.trim();
    if !p_trimmed.is_empty() {
        if let Ok(proxy) = reqwest::Proxy::all(p_trimmed) {
            if let Ok(c) = reqwest::Client::builder()
                .proxy(proxy)
                .timeout(Duration::from_secs(45))
                .build()
            {
                return Some(c);
            }
        }
    }
    reqwest::Client::builder()
        .timeout(Duration::from_secs(45))
        .build()
        .ok()
}

/// Проверка, активен ли именно наш процесс Zapret (nfqws / nfqws2) (баг 36)
async fn is_zapret_running() -> bool {
    crate::zapret::find_our_zapret_pid().await.is_some()
}

/// WAN-08: экспоненциальный backoff при сетевых сбоях Telegram Bot API (4 -> 8 -> 16 -> 30 -> 60 с).
pub fn bot_error_backoff_secs(consecutive_errors: u32) -> u64 {
    match consecutive_errors {
        0 | 1 => 4,
        2 => 8,
        3 => 16,
        4 => 30,
        _ => 60,
    }
}

/// Основной цикл Long Polling
async fn run_bot_loop(state: AppState) {
    let mut offset: i64 = 0;
    let mut commands_registered = false;
    let mut cached_client: Option<(String, reqwest::Client)> = None;
    let mut consecutive_net_errors: u32 = 0;
    let mut offline_logged = false;
    let mut wan_recovery_rx = crate::failover::scoring::subscribe_wan_recovery();

    let stop = crate::shutdown::global();
    // BUG-166: ограничитель конкурентности для параллельной обработки апдейтов
    let update_sem = std::sync::Arc::new(tokio::sync::Semaphore::new(4));
    log_i!("[BOT] Демон Telegram-бота инициализирован");

    loop {
        if stop.is_cancelled() {
            log_i!("[BOT] Остановка Telegram-бота по сигналу shutdown");
            break;
        }
        let (token, target_chat_id, enabled, proxy_url) = {
            let cfg = state.config.read().await;
            (
                cfg.notifications.telegram_bot_token.trim().to_string(),
                cfg.notifications.telegram_chat_id.trim().to_string(),
                cfg.notifications.telegram_enabled,
                cfg.mihomo_proxy_url(),
            )
        };

        if !enabled || token.is_empty() || target_chat_id.is_empty() {
            // Бот не настроен или выключен в настройках — ждём перед повторной проверкой
            consecutive_net_errors = 0;
            offline_logged = false;
            tokio::select! {
                _ = stop.cancelled() => break,
                _ = sleep(Duration::from_secs(10)) => continue,
            }
        }
        if crate::notifications::validate_telegram_bot_token(&token).is_err() {
            log_w!("[BOT] Некорректный формат токена бота — ожидание исправления в настройках");
            tokio::select! {
                _ = stop.cancelled() => break,
                _ = sleep(Duration::from_secs(30)) => continue,
            }
        }

        // WAN-08: не устраиваем retry-шторм при остановленной службе или падении физического WAN
        if crate::watchdog::is_service_stopped() || !crate::failover::scoring::is_wan_online_cached() {
            consecutive_net_errors = consecutive_net_errors.saturating_add(1);
            let wait = bot_error_backoff_secs(consecutive_net_errors).max(15);
            if !offline_logged {
                log_i!("[BOT] Ожидание восстановления WAN / службы XKeen — опрос Telegram приостановлен");
                offline_logged = true;
            }
            tokio::select! {
                _ = stop.cancelled() => break,
                _ = wan_recovery_rx.recv() => {
                    consecutive_net_errors = 0;
                    offline_logged = false;
                    continue;
                }
                _ = sleep(Duration::from_secs(wait)) => continue,
            }
        }

        let http = if let Some((ref key, ref c)) = cached_client {
            if key == &proxy_url {
                c.clone()
            } else {
                match get_bot_client(&proxy_url).await {
                    Some(nc) => {
                        cached_client = Some((proxy_url.clone(), nc.clone()));
                        nc
                    }
                    None => {
                        tokio::select! {
                            _ = stop.cancelled() => break,
                            _ = sleep(Duration::from_secs(5)) => continue,
                        }
                    }
                }
            }
        } else {
            match get_bot_client(&proxy_url).await {
                Some(nc) => {
                    cached_client = Some((proxy_url.clone(), nc.clone()));
                    nc
                }
                None => {
                    tokio::select! {
                        _ = stop.cancelled() => break,
                        _ = sleep(Duration::from_secs(5)) => continue,
                    }
                }
            }
        };

        // Однократная регистрация списка команд в Telegram (кнопка «Меню»)
        if !commands_registered && register_commands(&http, &token).await.is_ok() {
            commands_registered = true;
            log_i!("[BOT] Расширенное меню команд успешно зарегистрировано в Telegram Bot API");
        }

        // Запрос обновлений методом Long Polling (getUpdates)
        let updates_url = format!(
            "https://api.telegram.org/bot{}/getUpdates?offset={}&timeout=25&allowed_updates=[\"message\",\"callback_query\"]",
            token, offset
        );

        let res = tokio::select! {
            _ = stop.cancelled() => break,
            r = http
                .get(&updates_url)
                .header("User-Agent", "xkeen-route")
                .send() => r,
        };

        match res {
            Ok(resp) => {
                if resp.status().is_success() {
                    consecutive_net_errors = 0;
                    if offline_logged {
                        log_i!("[BOT] Связь с Telegram API восстановлена");
                        offline_logged = false;
                    }
                    if let Ok(body) = resp.json::<Value>().await {
                        if let Some(list) = body.get("result").and_then(|r| r.as_array()) {
                            for item in list {
                                if let Ok(update) = serde_json::from_value::<TelegramUpdate>(item.clone()) {
                                    if update.update_id >= offset {
                                        offset = update.update_id + 1;
                                    }
                                    // BUG-166: выполняем handle_update в отдельной задаче с Semaphore(4),
                                    // чтобы долгий /speedtest или /ping не блокировал /emergency и /status.
                                    let permit = update_sem.clone().acquire_owned().await;
                                    let st = state.clone();
                                    let hc = http.clone();
                                    let tk = token.clone();
                                    let cid = target_chat_id.clone();
                                    tokio::spawn(async move {
                                        let _permit = permit;
                                        handle_update(&st, &hc, &tk, &cid, update).await;
                                    });
                                }
                            }
                        }
                    }
                } else {
                    let st = resp.status();
                    let wait = if st == reqwest::StatusCode::UNAUTHORIZED {
                        if !offline_logged {
                            log_w!("[BOT] Неверный токен бота (401 Unauthorized)");
                            offline_logged = true;
                        }
                        30
                    } else {
                        consecutive_net_errors = consecutive_net_errors.saturating_add(1);
                        bot_error_backoff_secs(consecutive_net_errors)
                    };
                    tokio::select! {
                        _ = stop.cancelled() => break,
                        _ = wan_recovery_rx.recv() => {
                            consecutive_net_errors = 0;
                        }
                        _ = sleep(Duration::from_secs(wait)) => {}
                    }
                }
            }
            Err(e) => {
                consecutive_net_errors = consecutive_net_errors.saturating_add(1);
                let wait = bot_error_backoff_secs(consecutive_net_errors);
                if !offline_logged {
                    log_w!(
                        "[BOT] Ошибка соединения с Telegram API: {}. Повтор с backoff ({} с)...",
                        e.without_url(),
                        wait
                    );
                    offline_logged = true;
                }
                tokio::select! {
                    _ = stop.cancelled() => break,
                    _ = wan_recovery_rx.recv() => {
                        consecutive_net_errors = 0;
                    }
                    _ = sleep(Duration::from_secs(wait)) => {}
                }
            }
        }
    }
}

/// Автоматическая регистрация команд в синей кнопке «Меню» Telegram
async fn register_commands(http: &reqwest::Client, token: &str) -> Result<(), String> {
    let url = format!("https://api.telegram.org/bot{}/setMyCommands", token);
    let commands = json!({
        "commands": [
            { "command": "start", "description": "📱 Главный пульт управления" },
            { "command": "status", "description": "📊 Статус системы, CPU, RAM и узлов" },
            { "command": "devices", "description": "👥 Устройства в локальной сети" },
            { "command": "speedtest", "description": "🚀 Замер скорости интернет-канала" },
            { "command": "servers", "description": "🔄 Выбор активного VPN-узла" },
            { "command": "ping", "description": "⚡ Замер пинга до серверов" },
            { "command": "zapret", "description": "🛡️ Управление и пресеты DPI Zapret" },
            { "command": "adblock", "description": "🛑 Блокировка рекламы" },
            { "command": "emergency", "description": "🚨 Режим паники (100% Direct)" },
            { "command": "history", "description": "📜 Журнал переключений Failover" },
            { "command": "backup", "description": "💾 Резервная копия config.json" },
            { "command": "update", "description": "⚡ Проверка и установка обновлений" },
            { "command": "restart", "description": "🔁 Перезапуск служб XKeen" },
            { "command": "help", "description": "ℹ️ Справка и возможности бота" }
        ]
    });

    let res = http
        .post(&url)
        .header("User-Agent", "xkeen-route")
        .json(&commands)
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;

    if res.status().is_success() {
        Ok(())
    } else {
        Err(format!("HTTP {}", res.status()))
    }
}

/// Обработка входящего обновления
async fn handle_update(
    state: &AppState,
    http: &reqwest::Client,
    token: &str,
    target_chat_id: &str,
    update: TelegramUpdate,
) {
    // 1. Обработка Callback Query (клики по кнопкам под сообщениями)
    if let Some(cb) = update.callback_query {
        let chat_id = cb
            .message
            .as_ref()
            .map(|m| m.chat.id)
            .unwrap_or(0);
        let from_id = cb.from.as_ref().map(|u| u.id);

        if !is_authorized_sender(from_id, chat_id, target_chat_id) {
            let _ = answer_callback(http, token, &cb.id, Some("⛔ Доступ запрещён")).await;
            return;
        }

        if let Some(data) = cb.data {
            handle_callback(state, http, token, cb.message, &cb.id, &data).await;
        }
        return;
    }

    // 2. Обработка входящего текстового сообщения
    if let Some(msg) = update.message {
        let chat_id = msg.chat.id;
        let from_id = msg.from.as_ref().map(|u| u.id);
        if !is_authorized_sender(from_id, chat_id, target_chat_id) {
            log_w!("[BOT] Попытка неавторизованного доступа: sender {:?} в chat {}", from_id, chat_id);
            let _ = send_msg(
                http,
                token,
                &chat_id.to_string(),
                "⛔ <b>Доступ запрещён</b>\nЭтот бот привязан к персональному роутеру Keenetic. Управление разрешено только владельцу.",
                None,
            ).await;
            return;
        }

        if let Some(text) = msg.text {
            handle_text_command(state, http, token, &chat_id.to_string(), text.trim()).await;
        }
    }
}

/// Проверка авторизации отправителя (баг 128):
/// Авторизация должна производиться по личному ID пользователя (from.id), а не по ID группы (chat.id).
pub fn is_authorized_sender(from_id: Option<i64>, _chat_id: i64, target_id_str: &str) -> bool {
    let target = target_id_str.trim();
    if target.is_empty() {
        return false;
    }
    if let Ok(target_num) = target.parse::<i64>() {
        if target_num > 0 {
            // Личный чат: авторизован только сам владелец
            return from_id == Some(target_num);
        } else {
            // Если целевой чат — группа (отрицательный ID), произвольные участники группы
            // не имеют права управлять роутером
            return false;
        }
    }
    false
}

/// Обработчик текстовых команд
async fn handle_text_command(
    state: &AppState,
    http: &reqwest::Client,
    token: &str,
    chat_id: &str,
    text: &str,
) {
    let lower = text.to_lowercase();
    let cmd = lower.split_whitespace().next().unwrap_or("");

    match cmd {
        "/start" | "/menu" | "/help" => {
            send_dashboard(state, http, token, chat_id, None).await;
        }
        "/status" => {
            let status_text = generate_status_report(state).await;
            let kb = InlineKeyboardMarkup {
                inline_keyboard: vec![
                    vec![
                        InlineKeyboardButton { text: "🔄 Обновить".into(), callback_data: "cb:status".into() },
                        InlineKeyboardButton { text: "⚡ Пинг".into(), callback_data: "cb:ping".into() },
                    ],
                    vec![
                        InlineKeyboardButton { text: "◀️ В главное меню".into(), callback_data: "cb:menu".into() },
                    ],
                ],
            };
            let _ = send_msg(http, token, chat_id, &status_text, Some(json!(kb))).await;
        }
        "/devices" => {
            let dev_text = generate_devices_report(state).await;
            let kb = InlineKeyboardMarkup {
                inline_keyboard: vec![
                    vec![
                        InlineKeyboardButton { text: "🔄 Обновить".into(), callback_data: "cb:devices".into() },
                        InlineKeyboardButton { text: "◀️ В главное меню".into(), callback_data: "cb:menu".into() },
                    ],
                ],
            };
            let _ = send_msg(http, token, chat_id, &dev_text, Some(json!(kb))).await;
        }
        "/speedtest" => {
            let _ = send_msg(http, token, chat_id, "⏳ <i>Запуск замера скорости (Speedtest)... Пожалуйста, подождите 5-10 сек.</i>", None).await;
            let speed_text = generate_speedtest_report(state).await;
            let kb = InlineKeyboardMarkup {
                inline_keyboard: vec![
                    vec![
                        InlineKeyboardButton { text: "🚀 Повторить".into(), callback_data: "cb:speedtest".into() },
                        InlineKeyboardButton { text: "◀️ В меню".into(), callback_data: "cb:menu".into() },
                    ],
                ],
            };
            let _ = send_msg(http, token, chat_id, &speed_text, Some(json!(kb))).await;
        }
        "/servers" => {
            send_servers_menu(state, http, token, chat_id, None).await;
        }
        "/ping" => {
            let ping_text = generate_ping_report(state).await;
            let kb = InlineKeyboardMarkup {
                inline_keyboard: vec![
                    vec![
                        InlineKeyboardButton { text: "⚡ Повторить замер".into(), callback_data: "cb:ping".into() },
                        InlineKeyboardButton { text: "🔄 Сменить сервер".into(), callback_data: "cb:servers".into() },
                    ],
                    vec![
                        InlineKeyboardButton { text: "◀️ В меню".into(), callback_data: "cb:menu".into() },
                    ],
                ],
            };
            let _ = send_msg(http, token, chat_id, &ping_text, Some(json!(kb))).await;
        }
        "/zapret" => {
            send_zapret_menu(state, http, token, chat_id, None).await;
        }
        "/adblock" => {
            match bot_toggle_adblock(state).await {
                Ok(new_val) => {
                    let msg = if new_val {
                        "🛑 <b>Блокировка рекламы (AdBlock) включена</b>\nФильтрация трекеров и рекламных баннеров активирована."
                    } else {
                        "⚪ <b>Блокировка рекламы (AdBlock) отключена</b>\nЗапросы передаются без фильтрации."
                    };
                    let kb = InlineKeyboardMarkup {
                        inline_keyboard: vec![
                            vec![
                                InlineKeyboardButton { text: "🔄 Переключить снова".into(), callback_data: "cb:adblock_toggle".into() },
                                InlineKeyboardButton { text: "◀️ В меню".into(), callback_data: "cb:menu".into() },
                            ],
                        ],
                    };
                    let _ = send_msg(http, token, chat_id, msg, Some(json!(kb))).await;
                }
                Err(e) => {
                    let _ = send_msg(http, token, chat_id, &format!("❌ Ошибка переключения AdBlock: {e}"), None).await;
                }
            }
        }
        "/emergency" => {
            handle_emergency_toggle(state, http, token, chat_id, None).await;
        }
        "/history" => {
            let hist_text = generate_history_report(state).await;
            let kb = InlineKeyboardMarkup {
                inline_keyboard: vec![
                    vec![
                        InlineKeyboardButton { text: "🔄 Обновить".into(), callback_data: "cb:history".into() },
                        InlineKeyboardButton { text: "◀️ В меню".into(), callback_data: "cb:menu".into() },
                    ],
                ],
            };
            let _ = send_msg(http, token, chat_id, &hist_text, Some(json!(kb))).await;
        }
        "/backup" => {
            handle_backup_request(state, http, token, chat_id).await;
        }
        "/update" => {
            send_update_menu(state, http, token, chat_id, None).await;
        }
        "/restart" => {
            let kb = InlineKeyboardMarkup {
                inline_keyboard: vec![
                    vec![
                        InlineKeyboardButton { text: "⚠️ Да, перезапустить".into(), callback_data: "cb:restart_confirm".into() },
                        InlineKeyboardButton { text: "❌ Отмена".into(), callback_data: "cb:menu".into() },
                    ],
                ],
            };
            let _ = send_msg(
                http,
                token,
                chat_id,
                "❓ <b>Подтверждение перезапуска</b>\nВы действительно хотите перезапустить службы проксирования XKeen/Mihomo?",
                Some(json!(kb)),
            ).await;
        }
        _ => {
            let clean_domain = crate::config::normalize_domain(text);
            if crate::config::is_valid_domain(&clean_domain) {
                handle_domain_analysis(state, http, token, chat_id, &clean_domain).await;
            } else {
                let _ = send_msg(
                    http,
                    token,
                    chat_id,
                    "💡 <b>Команда не распознана</b>\nИспользуйте меню или отправьте имя домена (например, <code>instagram.com</code>) для проверки маршрутизации.",
                    None,
                ).await;
            }
        }
    }
}

/// Обработчик нажатий на инлайн-кнопки
async fn handle_callback(
    state: &AppState,
    http: &reqwest::Client,
    token: &str,
    msg_opt: Option<TelegramMessage>,
    cb_id: &str,
    data: &str,
) {
    let msg = match msg_opt {
        Some(m) => m,
        None => return,
    };
    let chat_id = msg.chat.id.to_string();
    let msg_id = msg.message_id;

    if data == "cb:menu" {
        let _ = answer_callback(http, token, cb_id, None).await;
        send_dashboard(state, http, token, &chat_id, Some(msg_id)).await;
        return;
    }

    if data == "cb:status" {
        let _ = answer_callback(http, token, cb_id, Some("Обновление данных...")).await;
        let text = generate_status_report(state).await;
        let kb = InlineKeyboardMarkup {
            inline_keyboard: vec![
                vec![
                    InlineKeyboardButton { text: "🔄 Обновить".into(), callback_data: "cb:status".into() },
                    InlineKeyboardButton { text: "⚡ Пинг".into(), callback_data: "cb:ping".into() },
                ],
                vec![
                    InlineKeyboardButton { text: "◀️ В меню".into(), callback_data: "cb:menu".into() },
                ],
            ],
        };
        let _ = edit_msg(http, token, &chat_id, msg_id, &text, Some(json!(kb))).await;
        return;
    }

    if data == "cb:devices" {
        let _ = answer_callback(http, token, cb_id, Some("Опрос устройств Keenetic RCI...")).await;
        let text = generate_devices_report(state).await;
        let kb = InlineKeyboardMarkup {
            inline_keyboard: vec![
                vec![
                    InlineKeyboardButton { text: "🔄 Обновить".into(), callback_data: "cb:devices".into() },
                    InlineKeyboardButton { text: "◀️ В меню".into(), callback_data: "cb:menu".into() },
                ],
            ],
        };
        let _ = edit_msg(http, token, &chat_id, msg_id, &text, Some(json!(kb))).await;
        return;
    }

    if data == "cb:speedtest" {
        let _ = answer_callback(http, token, cb_id, Some("Запуск теста скорости...")).await;
        let _ = edit_msg(
            http,
            token,
            &chat_id,
            msg_id,
            "🚀 <b>Выполняется замер скорости через активный узел...</b>\nПожалуйста, подождите 5-10 секунд.",
            None,
        ).await;
        let text = generate_speedtest_report(state).await;
        let kb = InlineKeyboardMarkup {
            inline_keyboard: vec![
                vec![
                    InlineKeyboardButton { text: "🚀 Повторить".into(), callback_data: "cb:speedtest".into() },
                    InlineKeyboardButton { text: "◀️ В меню".into(), callback_data: "cb:menu".into() },
                ],
            ],
        };
        let _ = edit_msg(http, token, &chat_id, msg_id, &text, Some(json!(kb))).await;
        return;
    }

    if data == "cb:ping" {
        let _ = answer_callback(http, token, cb_id, Some("Замер пинга узлов...")).await;
        let text = generate_ping_report(state).await;
        let kb = InlineKeyboardMarkup {
            inline_keyboard: vec![
                vec![
                    InlineKeyboardButton { text: "⚡ Повторить".into(), callback_data: "cb:ping".into() },
                    InlineKeyboardButton { text: "🔄 Сменить сервер".into(), callback_data: "cb:servers".into() },
                ],
                vec![
                    InlineKeyboardButton { text: "◀️ В меню".into(), callback_data: "cb:menu".into() },
                ],
            ],
        };
        let _ = edit_msg(http, token, &chat_id, msg_id, &text, Some(json!(kb))).await;
        return;
    }

    if data == "cb:servers" {
        let _ = answer_callback(http, token, cb_id, None).await;
        send_servers_menu(state, http, token, &chat_id, Some(msg_id)).await;
        return;
    }

    if let Some(srv_key) = data.strip_prefix("srv:") {
        let cfg = state.cfg_snapshot().await;
        let resolved_id = match crate::mihomo::get_servers(&state.http, &cfg, &cfg.failover.priority_chain).await {
            Ok(list) => list
                .into_iter()
                .find(|s| s.id == srv_key || server_callback_key(&s.id) == data)
                .map(|s| s.id)
                .unwrap_or_else(|| srv_key.to_string()),
            Err(_) => srv_key.to_string(),
        };
        match crate::api::execute_server_switch_workflow(state, &resolved_id).await {
            Ok(_) => {
                let _ = answer_callback(http, token, cb_id, Some("✓ Сервер переключён")).await;
                send_servers_menu(state, http, token, &chat_id, Some(msg_id)).await;
            }
            Err(e) => {
                let msg = format!("Ошибка: {e}");
                let truncated: String = msg.chars().take(180).collect();
                let _ = answer_callback(http, token, cb_id, Some(&truncated)).await;
            }
        }
        return;
    }

    if data == "cb:zapret" {
        let _ = answer_callback(http, token, cb_id, None).await;
        send_zapret_menu(state, http, token, &chat_id, Some(msg_id)).await;
        return;
    }

    if data == "cb:zapret_start" || data == "cb:zapret_stop" {
        let enable = data == "cb:zapret_start";
        let _ = answer_callback(http, token, cb_id, Some("Применение настроек Zapret...")).await;
        // X-04: полное ядро переключения (конфиг + маркер автозапуска + S51zapret),
        // а не прямой вызов скрипта — иначе watchdog откатывает действие бота.
        let res = crate::api::zapret_set_enabled_core(state, enable).await;
        match res {
            Ok(_msg) => {
                send_zapret_menu(state, http, token, &chat_id, Some(msg_id)).await;
            }
            Err(e) => {
                let _ = send_msg(http, token, &chat_id, &format!("❌ Ошибка Zapret: {e}"), None).await;
            }
        }
        return;
    }

    if let Some(preset_name) = data.strip_prefix("cb:preset:") {
        let _ = answer_callback(http, token, cb_id, Some("Применение пресета DPI...")).await;
        match crate::api::apply_zapret_preset_action(state, preset_name, None).await {
            Ok(msg) => {
                let _ = send_msg(
                    http,
                    token,
                    &chat_id,
                    &format!("✅ <b>Пресет применён:</b> <code>{}</code>\n{}", preset_name, msg),
                    None,
                ).await;
                send_zapret_menu(state, http, token, &chat_id, Some(msg_id)).await;
            }
            Err(e) => {
                let _ = send_msg(http, token, &chat_id, &format!("❌ Ошибка применения пресета: {e}"), None).await;
            }
        }
        return;
    }

    if data == "cb:adblock_toggle" {
        let _ = answer_callback(http, token, cb_id, Some("Переключение AdBlock...")).await;
        match bot_toggle_adblock(state).await {
            Ok(_new_val) => {
                send_dashboard(state, http, token, &chat_id, Some(msg_id)).await;
            }
            Err(e) => {
                let _ = send_msg(http, token, &chat_id, &format!("❌ Ошибка AdBlock: {e}"), None).await;
            }
        }
        return;
    }

    if data == "cb:emergency" {
        let _ = answer_callback(http, token, cb_id, Some("🚨 Включение режима паники...")).await;
        handle_emergency_toggle(state, http, token, &chat_id, Some(msg_id)).await;
        return;
    }

    if data == "cb:emergency_resume" {
        let _ = answer_callback(http, token, cb_id, Some("Возобновление обхода...")).await;
        handle_emergency_resume(state, http, token, &chat_id, Some(msg_id)).await;
        return;
    }

    if data == "cb:history" {
        let _ = answer_callback(http, token, cb_id, None).await;
        let text = generate_history_report(state).await;
        let kb = InlineKeyboardMarkup {
            inline_keyboard: vec![
                vec![
                    InlineKeyboardButton { text: "🔄 Обновить".into(), callback_data: "cb:history".into() },
                    InlineKeyboardButton { text: "◀️ В меню".into(), callback_data: "cb:menu".into() },
                ],
            ],
        };
        let _ = edit_msg(http, token, &chat_id, msg_id, &text, Some(json!(kb))).await;
        return;
    }

    if data == "cb:backup" {
        let _ = answer_callback(http, token, cb_id, Some("Формирование бэкапа...")).await;
        handle_backup_request(state, http, token, &chat_id).await;
        return;
    }

    if data == "cb:update_check" {
        let _ = answer_callback(http, token, cb_id, Some("Проверка GitHub...")).await;
        send_update_menu(state, http, token, &chat_id, Some(msg_id)).await;
        return;
    }

    if data == "cb:update_install" {
        let _ = answer_callback(http, token, cb_id, Some("⚡ Запуск установки обновления...")).await;
        let _ = edit_msg(
            http,
            token,
            &chat_id,
            msg_id,
            "⏳ <b>Загрузка и установка обновления начата!</b>\nБинарник скачивается и проверяется. Роутер автоматически перезапустит веб-панель через 10-15 секунд.",
            None,
        ).await;

        let update_state = state.clone();
        tokio::spawn(async move {
            let _ = crate::updater::install(axum::extract::State(update_state), None).await;
        });
        return;
    }

    if data == "cb:restart_confirm" {
        let _ = answer_callback(http, token, cb_id, Some("Службы перезапускаются...")).await;
        let _ = edit_msg(
            http,
            token,
            &chat_id,
            msg_id,
            "🔄 <b>Перезапуск служб XKeen и Mihomo запущен...</b>\nПодождите 5-10 секунд для завершения рестарта.",
            None,
        ).await;

        let restart_state = state.clone();
        tokio::spawn(async move {
            let cfg = restart_state.config.read().await.clone();
            let _ = crate::mihomo::reload_config(&restart_state.http, &cfg).await;
        });
        return;
    }

    if let Some(domain_arg) = data.strip_prefix("add_force:") {
        let Some(domain_str) = resolve_domain_callback_arg(domain_arg) else {
            let _ = answer_callback(http, token, cb_id, Some("Срок действия кнопки истёк, отправьте домен снова")).await;
            return;
        };
        let _ = answer_callback(http, token, cb_id, Some("Добавление в Force-Proxy...")).await;
        match bot_add_force_domain(state, &domain_str).await {
            Ok(_) => {
                let _ = edit_msg(
                    http,
                    token,
                    &chat_id,
                    msg_id,
                    &format!("✅ Домен <code>{}</code> успешно добавлен в <b>Force-Proxy</b> и направлен в тоннель!", escape_html(&domain_str)),
                    Some(json!({
                        "inline_keyboard": [[InlineKeyboardButton { text: "◀️ В меню".into(), callback_data: "cb:menu".into() }]]
                    })),
                ).await;
            }
            Err(e) => {
                let _ = send_msg(http, token, &chat_id, &format!("❌ Ошибка добавления домена: {}", escape_html(&e)), None).await;
            }
        }
        return;
    }

    if let Some(domain_arg) = data.strip_prefix("add_direct:") {
        let Some(domain_str) = resolve_domain_callback_arg(domain_arg) else {
            let _ = answer_callback(http, token, cb_id, Some("Срок действия кнопки истёк, отправьте домен снова")).await;
            return;
        };
        let _ = answer_callback(http, token, cb_id, Some("Добавление в Direct...")).await;
        match bot_add_direct_domain(state, &domain_str).await {
            Ok(_) => {
                let _ = edit_msg(
                    http,
                    token,
                    &chat_id,
                    msg_id,
                    &format!("✅ Домен <code>{}</code> успешно добавлен в <b>Direct</b> (напрямую без VPN)!", escape_html(&domain_str)),
                    Some(json!({
                        "inline_keyboard": [[InlineKeyboardButton { text: "◀️ В меню".into(), callback_data: "cb:menu".into() }]]
                    })),
                ).await;
            }
            Err(e) => {
                let _ = send_msg(http, token, &chat_id, &format!("❌ Ошибка добавления в Direct: {}", escape_html(&e)), None).await;
            }
        }
        return;
    }

    if let Some(domain_arg) = data.strip_prefix("del_rule:") {
        let Some(domain_str) = resolve_domain_callback_arg(domain_arg) else {
            let _ = answer_callback(http, token, cb_id, Some("Срок действия кнопки истёк, отправьте домен снова")).await;
            return;
        };
        let _ = answer_callback(http, token, cb_id, Some("Удаление из правил...")).await;
        match bot_remove_domain_rules(state, &domain_str).await {
            Ok(_) => {
                let _ = edit_msg(
                    http,
                    token,
                    &chat_id,
                    msg_id,
                    &format!("🗑️ Домен <code>{}</code> удалён из пользовательских правил.", escape_html(&domain_str)),
                    Some(json!({
                        "inline_keyboard": [[InlineKeyboardButton { text: "◀️ В меню".into(), callback_data: "cb:menu".into() }]]
                    })),
                ).await;
            }
            Err(e) => {
                let _ = send_msg(http, token, &chat_id, &format!("❌ Ошибка удаления домена: {}", escape_html(&e)), None).await;
            }
        }
        return;
    }

    let _ = answer_callback(http, token, cb_id, None).await;
}

/// Отправка или обновление главного дашборда
async fn send_dashboard(
    state: &AppState,
    http: &reqwest::Client,
    token: &str,
    chat_id: &str,
    edit_id: Option<i64>,
) {
    let cfg = state.config.read().await.clone();
    let rci_ver = crate::rci::get_version(&state.http, &cfg).await.ok();
    let model = rci_ver
        .as_ref()
        .and_then(|m| m.get("device").or_else(|| m.get("model")))
        .map(|s| s.as_str())
        .unwrap_or("Keenetic");

    let servers_res = crate::mihomo::get_servers(&state.http, &cfg, &cfg.failover.priority_chain).await;
    let active_server_name = servers_res
        .ok()
        .and_then(|list| list.into_iter().find(|s| s.is_active))
        .map(|s| s.name)
        .unwrap_or_else(|| "Не выбран".into());

    let zapret_running = is_zapret_running().await;

    let text = format!(
        "⚡ <b>Панель управления XKeen Route</b>\n\n\
        📟 <b>Роутер:</b> {}\n\
        🛡️ <b>Активный VPN:</b> <code>{}</code>\n\
        🚀 <b>DPI Zapret:</b> {}\n\
        🛑 <b>AdBlock:</b> {}\n\
        ⚙️ <b>Версия:</b> <code>{}</code>\n\n\
        <i>Выберите действие кнопками ниже или отправьте домен для анализа маршрута:</i>",
        escape_html(model),
        escape_html(&active_server_name),
        if zapret_running { "🟢 Активен" } else { "🔴 Выключен" },
        if cfg.adblock_enabled { "🟢 Включен" } else { "⚪ Отключен" },
        escape_html(crate::VERSION),
    );

    let kb = InlineKeyboardMarkup {
        inline_keyboard: vec![
            vec![
                InlineKeyboardButton { text: "📊 Статус".into(), callback_data: "cb:status".into() },
                InlineKeyboardButton { text: "⚡ Пинг".into(), callback_data: "cb:ping".into() },
            ],
            vec![
                InlineKeyboardButton { text: "👥 Устройства".into(), callback_data: "cb:devices".into() },
                InlineKeyboardButton { text: "🚀 Скорость".into(), callback_data: "cb:speedtest".into() },
            ],
            vec![
                InlineKeyboardButton { text: "🔄 Сменить узел".into(), callback_data: "cb:servers".into() },
                InlineKeyboardButton { text: "🛡️ Zapret DPI".into(), callback_data: "cb:zapret".into() },
            ],
            vec![
                InlineKeyboardButton {
                    text: if cfg.adblock_enabled { "🛑 AdBlock: Вкл" } else { "⚪ AdBlock: Выкл" }.into(),
                    callback_data: "cb:adblock_toggle".into(),
                },
                InlineKeyboardButton { text: "🚨 ПАНИКА".into(), callback_data: "cb:emergency".into() },
            ],
            vec![
                InlineKeyboardButton { text: "📜 Failover".into(), callback_data: "cb:history".into() },
                InlineKeyboardButton { text: "💾 Бэкап config".into(), callback_data: "cb:backup".into() },
            ],
            vec![
                InlineKeyboardButton { text: "⚡ Обновление".into(), callback_data: "cb:update_check".into() },
                InlineKeyboardButton { text: "🔁 Перезапуск".into(), callback_data: "cb:restart_confirm".into() },
            ],
        ],
    };

    if let Some(msg_id) = edit_id {
        let _ = edit_msg(http, token, chat_id, msg_id, &text, Some(json!(kb))).await;
    } else {
        let _ = send_msg(http, token, chat_id, &text, Some(json!(kb))).await;
    }
}

/// Генерация текстового отчета о статусе роутера
async fn generate_status_report(state: &AppState) -> String {
    let cfg = state.config.read().await.clone();
    let sys = crate::rci::get_system(&state.http, &cfg).await.ok();
    let rci_ver = crate::rci::get_version(&state.http, &cfg).await.ok();
    let model = rci_ver
        .as_ref()
        .and_then(|m| m.get("device").or_else(|| m.get("model")))
        .map(|s| s.as_str())
        .unwrap_or("Keenetic");

    let cpu_pct = sys.as_ref().map(|s| s.cpu_percent).unwrap_or(0);
    let cpu_temp = sys.as_ref().and_then(|s| s.cpu_temp_c).unwrap_or(0.0);
    let mem_used = sys.as_ref().map(|s| s.memory_used_mb).unwrap_or(0);
    let mem_total = sys.as_ref().map(|s| s.memory_total_mb).unwrap_or(0);
    let core_mem = sys.as_ref().map(|s| s.core_memory_mb).unwrap_or(0.0);

    let servers = crate::mihomo::get_servers(&state.http, &cfg, &cfg.failover.priority_chain).await.ok().unwrap_or_default();
    let (act_name, ping_ms) = servers.into_iter()
        .find(|s| s.is_active)
        .map(|s| (s.name, s.ping_ms))
        .unwrap_or(("Не выбран".into(), 0));

    let zapret_running = is_zapret_running().await;

    format!(
        "📊 <b>Системный статус роутера</b>\n\n\
        📟 <b>Модель:</b> {}\n\
        🌡️ <b>Температура CPU:</b> {:.1}°C\n\
        ⚡ <b>Загрузка CPU:</b> {}%\n\
        🧠 <b>ОЗУ:</b> {} MB / {} MB\n\
        💾 <b>Mihomo Core:</b> {:.1} MB\n\n\
        🌐 <b>Активный узел:</b> <code>{}</code>\n\
        ⏱️ <b>Задержка (пинг):</b> {} мс\n\
        🛡️ <b>Zapret DPI:</b> {}\n\
        🛑 <b>AdBlock:</b> {}\n\
        🔄 <b>Failover:</b> {}",
        escape_html(model),
        cpu_temp,
        cpu_pct,
        mem_used,
        mem_total,
        core_mem,
        escape_html(&act_name),
        if ping_ms > 0 { format!("{ping_ms}") } else { "—".into() },
        if zapret_running { "🟢 Работает" } else { "🔴 Остановлен" },
        if cfg.adblock_enabled { "🟢 Включен" } else { "⚪ Отключен" },
        if cfg.failover.enabled { "🟢 Включен" } else { "⚪ Отключен" },
    )
}

/// Генерация списка устройств в локальной сети Keenetic
async fn generate_devices_report(state: &AppState) -> String {
    let cfg = state.config.read().await.clone();
    let devices = match crate::rci::get_devices(&state.http, &cfg, &Vec::new(), "").await {
        Ok(d) => d,
        Err(e) => return format!("❌ Ошибка получения списка устройств Keenetic RCI: {}", escape_html(&e)),
    };

    format_devices_report_str(&devices)
}

pub fn format_devices_report_str(devices: &[crate::rci::Device]) -> String {
    if devices.is_empty() {
        return "👥 <b>Устройства в сети:</b>\n\nВ локальной сети не обнаружено активных устройств.".into();
    }

    let online_count = devices.iter().filter(|d| d.online).count();
    let mut out = format!("👥 <b>Устройства в сети Keenetic</b> (Всего: {}, Онлайн: 🟢 {})\n\n", devices.len(), online_count);

    let mut sorted = devices.to_vec();
    sorted.sort_by_key(|d| !d.online);

    for d in sorted.into_iter().take(12) {
        let icon = if d.online { "🟢" } else { "⚪" };
        let ip_str = if d.ip.is_empty() { "—" } else { &d.ip };
        out.push_str(&format!(
            "{} <b>{}</b>\n   └ IP: <code>{}</code> | MAC: <code>{}</code>\n",
            icon,
            escape_html(&d.name),
            escape_html(ip_str),
            escape_html(&d.mac)
        ));
    }

    out
}

pub fn try_begin_speedtest<'a>(
    lock: &'a tokio::sync::Mutex<()>,
) -> Result<tokio::sync::MutexGuard<'a, ()>, &'static str> {
    lock.try_lock()
        .map_err(|_| "⏳ Замер скорости уже выполняется. Дождитесь завершения.")
}

/// Замер скорости интернета (Speedtest) через активный сервер
async fn generate_speedtest_report(state: &AppState) -> String {
    let _speedtest_guard = match try_begin_speedtest(&state.speedtest_lock) {
        Ok(g) => g,
        Err(msg) => return msg.to_string(),
    };
    let cfg = state.config.read().await.clone();
    let servers = crate::mihomo::get_servers(&state.http, &cfg, &cfg.failover.priority_chain).await.ok().unwrap_or_default();
    let active_server = servers.into_iter().find(|s| s.is_active);
    let srv = match active_server {
        Some(s) => s,
        None => return "❌ Нет активного сервера для выполнения Speedtest.".into(),
    };

    match crate::speedtest::run_speedtest(&state.http, &cfg, &srv.id).await {
        Ok(res) => format_speedtest_report_str(&srv.name, &res),
        Err(e) => format!("❌ Ошибка замера скорости: {}", escape_html(&e)),
    }
}

pub fn format_speedtest_report_str(server_name: &str, res: &crate::speedtest::SpeedtestResponse) -> String {
    let mb_downloaded = (res.bytes_downloaded as f64) / (1024.0 * 1024.0);
    format!(
        "🚀 <b>Результаты замера скорости (Speedtest)</b>\n\n\
        🌐 <b>Сервер:</b> <code>{}</code>\n\
        ⚡ <b>Скорость загрузки:</b> <b>{:.1} Мбит/с</b>\n\
        ⏱️ <b>Задержка (Ping):</b> {} мс\n\
        📦 <b>Скачано:</b> {:.1} МБ за {:.1} сек",
        escape_html(server_name),
        res.speed_mbps,
        res.latency_ms,
        mb_downloaded,
        res.duration_secs,
    )
}

/// Меню выбора серверов
async fn send_servers_menu(
    state: &AppState,
    http: &reqwest::Client,
    token: &str,
    chat_id: &str,
    edit_id: Option<i64>,
) {
    let cfg = state.config.read().await.clone();
    let servers_res = crate::mihomo::get_servers(&state.http, &cfg, &cfg.failover.priority_chain).await;
    let all_servers = match servers_res {
        Ok(res) => res,
        Err(e) => {
            let err_text = format!("❌ Не удалось получить список серверов: {}", escape_html(&e));
            if let Some(mid) = edit_id {
                let _ = edit_msg(http, token, chat_id, mid, &err_text, None).await;
            } else {
                let _ = send_msg(http, token, chat_id, &err_text, None).await;
            }
            return;
        }
    };

    let act_name = all_servers.iter().find(|s| s.is_active).map(|s| s.name.clone()).unwrap_or_default();
    let mut keyboard = Vec::new();

    // Показываем первые 8 серверов для удобства мобильного интерфейса
    for s in all_servers.iter().filter(|s| !s.is_pool).take(8) {
        let is_current = s.is_active;
        let prefix = if is_current { "★ " } else { "" };
        let btn_text = format!("{prefix}{}", s.name);
        keyboard.push(vec![InlineKeyboardButton {
            text: btn_text,
            callback_data: server_callback_key(&s.id),
        }]);
    }

    keyboard.push(vec![
        InlineKeyboardButton { text: "◀️ В меню".into(), callback_data: "cb:menu".into() },
    ]);

    let safe_name = if act_name.is_empty() {
        "Не выбран".to_string()
    } else {
        escape_html(&act_name)
    };
    let text = format!(
        "🔄 <b>Выбор активного VPN-узла</b>\n\n\
        Текущий сервер: <code>{}</code>\n\
        <i>Нажмите на кнопку с сервером для мгновенного переключения:</i>",
        safe_name
    );

    let kb = InlineKeyboardMarkup { inline_keyboard: keyboard };
    if let Some(mid) = edit_id {
        let _ = edit_msg(http, token, chat_id, mid, &text, Some(json!(kb))).await;
    } else {
        let _ = send_msg(http, token, chat_id, &text, Some(json!(kb))).await;
    }
}

/// Замер пинга серверов
async fn generate_ping_report(state: &AppState) -> String {
    let cfg = state.config.read().await.clone();
    let servers = crate::mihomo::get_servers(&state.http, &cfg, &cfg.failover.priority_chain).await.ok().unwrap_or_default();

    if servers.is_empty() {
        return "❌ Серверы не найдены в конфигурации Mihomo.".into();
    }

    let mut report = String::from("⚡ <b>Замер задержки (Ping) серверов:</b>\n\n");
    let test_ids: Vec<String> = servers.iter().filter(|s| !s.is_pool).take(6).map(|s| s.id.clone()).collect();
    let ping_map = crate::mihomo::ping_all(&state.http, &cfg, &test_ids, 2500).await;

    for s in servers.iter().filter(|s| !s.is_pool).take(6) {
        let p = ping_map.get(&s.id).copied().unwrap_or(0);
        let status_emoji = if p == 0 {
            "🔴"
        } else if p < 80 {
            "🟢"
        } else if p < 150 {
            "🟡"
        } else {
            "🟠"
        };
        let p_str = if p > 0 { format!("{p} мс") } else { "Таймаут".to_string() };
        report.push_str(&format!(
            "{status_emoji} <b>{}</b>: <code>{}</code>\n",
            escape_html(&s.name),
            p_str
        ));
    }

    report
}

/// Меню управления Zapret DPI с кнопками пресетов
async fn send_zapret_menu(
    state: &AppState,
    http: &reqwest::Client,
    token: &str,
    chat_id: &str,
    edit_id: Option<i64>,
) {
    let running = is_zapret_running().await;
    let cfg = state.config.read().await.clone();

    let text = format!(
        "🛡️ <b>Управление Zapret DPI (Обход замедлений)</b>\n\n\
        • Статус: {}\n\
        • YouTube Turbo: {}\n\
        • Discord Voice UDP: {}\n\
        • Агрессивный DPI: {}\n\n\
        <i>Zapret десинхронизирует пакеты ТСПУ на роутере. Выберите быстрый пресет:</i>",
        if running { "🟢 <b>Активен (Служба работает)</b>" } else { "🔴 <b>Остановлен</b>" },
        if cfg.zapret.youtube_turbo { "🟢 Вкл" } else { "⚪ Выкл" },
        if cfg.zapret.discord_voice_udp { "🟢 Вкл" } else { "⚪ Выкл" },
        if cfg.zapret.aggressive_dpi { "🟢 Вкл" } else { "⚪ Выкл" },
    );

    let kb = InlineKeyboardMarkup {
        inline_keyboard: vec![
            vec![
                if running {
                    InlineKeyboardButton { text: "🔴 Остановить Zapret".into(), callback_data: "cb:zapret_stop".into() }
                } else {
                    InlineKeyboardButton { text: "🟢 Запустить Zapret".into(), callback_data: "cb:zapret_start".into() }
                },
            ],
            vec![
                InlineKeyboardButton { text: "🎬 YouTube Turbo".into(), callback_data: "cb:preset:youtube".into() },
                InlineKeyboardButton { text: "🎧 Discord Voice".into(), callback_data: "cb:preset:discord".into() },
            ],
            vec![
                InlineKeyboardButton { text: "🎮 Игровой режим".into(), callback_data: "cb:preset:gamer".into() },
                InlineKeyboardButton { text: "⚡ Агрессивный DPI".into(), callback_data: "cb:preset:aggressive".into() },
            ],
            vec![
                InlineKeyboardButton { text: "◀️ В главное меню".into(), callback_data: "cb:menu".into() },
            ],
        ],
    };

    if let Some(mid) = edit_id {
        let _ = edit_msg(http, token, chat_id, mid, &text, Some(json!(kb))).await;
    } else {
        let _ = send_msg(http, token, chat_id, &text, Some(json!(kb))).await;
    }
}

/// Экстренный режим паники (Panic Button): 100% DIRECT (баг 59).
/// Использует ту же полную остановку служб, что и кнопка панели: снимаются XKEEN_BS/гейминг/DNS-редиректы,
/// failover и сторожа приостанавливаются флагом «службы остановлены» (он переживает рестарт панели).
async fn handle_emergency_toggle(
    state: &AppState,
    http: &reqwest::Client,
    token: &str,
    chat_id: &str,
    edit_id: Option<i64>,
) {
    let _ = crate::api::xkeen_service(
        axum::extract::State(state.clone()),
        axum::Json(crate::api::ServiceReq { action: "stop".to_string() }),
    )
    .await;

    let text = "🚨 <b>РЕЖИМ ПАНИКИ АКТИВИРОВАН!</b>\n\n\
        ⚠️ Службы XKeen, Mihomo и Zapret остановлены, перехват трафика снят.\n\
        Весь трафик идёт <b>напрямую через провайдера (100% DIRECT)</b>. Failover приостановлен.\n\
        Ваши настройки, подписки и списки правил сохранены.\n\n\
        <i>Нажмите кнопку ниже для немедленного возобновления обхода:</i>";

    let kb = InlineKeyboardMarkup {
        inline_keyboard: vec![
            vec![
                InlineKeyboardButton { text: "▶️ Возобновить обход блокировок".into(), callback_data: "cb:emergency_resume".into() },
            ],
            vec![
                InlineKeyboardButton { text: "◀️ В меню".into(), callback_data: "cb:menu".into() },
            ],
        ],
    };

    if let Some(mid) = edit_id {
        let _ = edit_msg(http, token, chat_id, mid, text, Some(json!(kb))).await;
    } else {
        let _ = send_msg(http, token, chat_id, text, Some(json!(kb))).await;
    }
}

/// Возобновление обхода блокировок после режима паники: штатный запуск служб (как в панели)
async fn handle_emergency_resume(
    state: &AppState,
    http: &reqwest::Client,
    token: &str,
    chat_id: &str,
    edit_id: Option<i64>,
) {
    let resp = crate::api::xkeen_service(
        axum::extract::State(state.clone()),
        axum::Json(crate::api::ServiceReq { action: "start".to_string() }),
    )
    .await;
    let ok = resp.status().is_success();

    let text = if ok {
        "✅ <b>Обход блокировок возобновлен!</b>\n\n\
        Службы запущены, правила маршрутизации и режимы (БС, гейминг, Zapret) восстановлены."
            .to_string()
    } else {
        "❌ <b>Не удалось запустить службы.</b> Проверьте журнал панели и попробуйте ещё раз.".to_string()
    };

    let kb = InlineKeyboardMarkup {
        inline_keyboard: vec![
            vec![
                InlineKeyboardButton { text: "📊 Статус".into(), callback_data: "cb:status".into() },
                InlineKeyboardButton { text: "◀️ В меню".into(), callback_data: "cb:menu".into() },
            ],
        ],
    };

    if let Some(mid) = edit_id {
        let _ = edit_msg(http, token, chat_id, mid, &text, Some(json!(kb))).await;
    } else {
        let _ = send_msg(http, token, chat_id, &text, Some(json!(kb))).await;
    }
}

/// Журнал событий Failover
async fn generate_history_report(state: &AppState) -> String {
    let events = state.failover_log.snapshot().await;
    format_history_report_str(&events)
}

pub fn format_history_report_str(events: &[crate::failover::FailoverEvent]) -> String {
    if events.is_empty() {
        return "📜 <b>Журнал событий Failover:</b>\n\nСобытий пока нет. Мониторинг доступности узлов активен.".into();
    }

    let mut out = String::from("📜 <b>Журнал переключений Failover (последние события):</b>\n\n");
    for ev in events.iter().take(8) {
        let icon = if ev.switched { "⚠️" } else { "ℹ️" };
        out.push_str(&format!(
            "{} [<code>{}</code>] {}\n",
            icon,
            escape_html(&ev.time),
            escape_html(&ev.message)
        ));
    }
    out
}

/// Меню обновлений панели в 1 клик
async fn send_update_menu(
    state: &AppState,
    http: &reqwest::Client,
    token: &str,
    chat_id: &str,
    edit_id: Option<i64>,
) {
    let (current, latest, update_available, notes) = crate::updater::check_update_info(state).await;

    let text = if update_available {
        let mut notes_text = String::new();
        for n in notes.into_iter().take(5) {
            notes_text.push_str(&format!("• {}\n", escape_html(&n)));
        }
        format!(
            "⚡ <b>Доступно обновление XKeen Route!</b> 🚀\n\n\
            📟 Текущая версия: <code>{}</code>\n\
            🆕 Новая версия: <code>{}</code>\n\n\
            <b>Что нового:</b>\n{}\n\
            <i>Нажмите кнопку ниже для автоматического обновления роутера в 1 клик:</i>",
            escape_html(&current),
            escape_html(&latest),
            if notes_text.is_empty() { "• Улучшения стабильности и новые функции\n".into() } else { notes_text }
        )
    } else {
        format!(
            "✅ <b>У вас установлена актуальная версия!</b>\n\n\
            📟 Версия: <code>{}</code>\n\
            Панель управления XKeen Route работает штатно и не требует обновлений.",
            escape_html(&current)
        )
    };

    let mut btns = Vec::new();
    if update_available {
        btns.push(vec![InlineKeyboardButton {
            text: "⚡ Обновить роутер в 1 клик".into(),
            callback_data: "cb:update_install".into(),
        }]);
    }
    btns.push(vec![
        InlineKeyboardButton { text: "🔄 Проверить снова".into(), callback_data: "cb:update_check".into() },
        InlineKeyboardButton { text: "◀️ В меню".into(), callback_data: "cb:menu".into() },
    ]);

    let kb = InlineKeyboardMarkup { inline_keyboard: btns };
    if let Some(mid) = edit_id {
        let _ = edit_msg(http, token, chat_id, mid, &text, Some(json!(kb))).await;
    } else {
        let _ = send_msg(http, token, chat_id, &text, Some(json!(kb))).await;
    }
}

/// Анализ маршрута введенного пользователем домена
async fn handle_domain_analysis(
    state: &AppState,
    http: &reqwest::Client,
    token: &str,
    chat_id: &str,
    domain: &str,
) {
    let cfg = state.config.read().await.clone();
    let is_force = cfg.force_domains.iter().any(|d| d.eq_ignore_ascii_case(domain));
    let is_direct = cfg.direct_domains.iter().any(|d| d.eq_ignore_ascii_case(domain));

    let status_str = if is_force {
        "🛡️ <b>В списке Force-Proxy (всегда через VPN)</b>"
    } else if is_direct {
        "🌐 <b>В списке Direct (напрямую без VPN)</b>"
    } else {
        "⚪ <b>Стандартный маршрут (по правилам Mihomo)</b>"
    };

    let text = format!(
        "🌐 <b>Маршрутизация домена:</b> <code>{}</code>\n\n\
        • Статус: {}\n\n\
        <i>Выберите действие для изменения маршрутизации трафика:</i>",
        escape_html(domain), status_str
    );

    let buttons = build_domain_analysis_buttons(domain, is_force, is_direct);
    let kb = InlineKeyboardMarkup { inline_keyboard: buttons };
    let _ = send_msg(http, token, chat_id, &text, Some(json!(kb))).await;
}

/// Очистка чувствительных данных и секретов из конфигурации перед отправкой бэкапа в Telegram (баг 61, H-04)
pub fn sanitize_config_for_backup(raw_json: &[u8]) -> Result<Vec<u8>, String> {
    let raw_str = std::str::from_utf8(raw_json)
        .map_err(|e| format!("Некорректный UTF-8 конфигурации: {e}"))?;
    // Проверка валидности JSON до редактирования
    let _: serde_json::Value = serde_json::from_str(raw_str)
        .map_err(|e| format!("Некорректный JSON конфигурации: {e}"))?;
    let redacted = crate::api::backups::redact_route_config_json(raw_str);
    Ok(redacted.into_bytes())
}

/// Отправка резервной копии config.json в виде файла в Telegram
async fn handle_backup_request(
    state: &AppState,
    http: &reqwest::Client,
    token: &str,
    chat_id: &str,
) {
    let _ = send_msg(http, token, chat_id, "⏳ <i>Формирование резервной копии конфигурации...</i>", None).await;

    match tokio::fs::read(&*state.config_path).await {
        Ok(bytes) => {
            let sanitized_bytes = match sanitize_config_for_backup(&bytes) {
                Ok(b) => b,
                Err(e) => {
                    let _ = send_msg(http, token, chat_id, &format!("❌ Ошибка санитизации бэкапа: {}", escape_html(&e)), None).await;
                    return;
                }
            };
            let filename = format!("xkeen-route-config-{}.json", chrono::Local::now().format("%Y%m%d-%H%M"));
            let caption = format!(
                "💾 <b>Резервная копия XKeen Route</b>\n\n\
                📁 Файл: <code>{}</code>\n\
                📦 Размер: {} байт\n\
                ⏰ Создано: {}",
                escape_html(&filename),
                sanitized_bytes.len(),
                chrono::Local::now().format("%d.%m.%Y %H:%M:%S")
            );
            if let Err(e) = send_doc(http, token, chat_id, &filename, sanitized_bytes, &caption).await {
                let _ = send_msg(http, token, chat_id, &format!("❌ Не удалось отправить документ: {}", escape_html(&e)), None).await;
            }
        }
        Err(e) => {
            let _ = send_msg(http, token, chat_id, &format!("❌ Не удалось прочитать config.json: {}", escape_html(&e.to_string())), None).await;
        }
    }
}

// ----------------- Вспомогательные функции изменения конфигурации -----------------

async fn bot_toggle_adblock(state: &AppState) -> Result<bool, String> {
    crate::api::adblock_toggle_core(state, None).await
}

async fn bot_add_force_domain(state: &AppState, domain: &str) -> Result<(), String> {
    crate::api::mutate_global_domain_rule(state, domain, crate::api::DomainRuleAction::AddForce)
        .await
        .map(|_| ())
}

async fn bot_add_direct_domain(state: &AppState, domain: &str) -> Result<(), String> {
    crate::api::mutate_global_domain_rule(state, domain, crate::api::DomainRuleAction::AddDirect)
        .await
        .map(|_| ())
}

async fn bot_remove_domain_rules(state: &AppState, domain: &str) -> Result<(), String> {
    crate::api::mutate_global_domain_rule(state, domain, crate::api::DomainRuleAction::Remove)
        .await
        .map(|_| ())
}

// ----------------- Базовые вызовы Telegram Bot API -----------------

async fn send_msg(
    http: &reqwest::Client,
    token: &str,
    chat_id: &str,
    text: &str,
    reply_markup: Option<Value>,
) -> Result<(), String> {
    let url = format!("https://api.telegram.org/bot{}/sendMessage", token);
    let mut payload = json!({
        "chat_id": chat_id,
        "text": text,
        "parse_mode": "HTML",
        "disable_web_page_preview": true
    });
    if let Some(rm) = reply_markup {
        payload["reply_markup"] = rm;
    }

    let res = http
        .post(&url)
        .header("User-Agent", "xkeen-route")
        .json(&payload)
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;

    if res.status().is_success() {
        Ok(())
    } else {
        Err(format!("HTTP {}", res.status()))
    }
}

async fn edit_msg(
    http: &reqwest::Client,
    token: &str,
    chat_id: &str,
    message_id: i64,
    text: &str,
    reply_markup: Option<Value>,
) -> Result<(), String> {
    let url = format!("https://api.telegram.org/bot{}/editMessageText", token);
    let mut payload = json!({
        "chat_id": chat_id,
        "message_id": message_id,
        "text": text,
        "parse_mode": "HTML",
        "disable_web_page_preview": true
    });
    if let Some(rm) = reply_markup {
        payload["reply_markup"] = rm;
    }

    let res = http
        .post(&url)
        .header("User-Agent", "xkeen-route")
        .json(&payload)
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;

    if res.status().is_success() {
        Ok(())
    } else {
        Err(format!("HTTP {}", res.status()))
    }
}

async fn answer_callback(
    http: &reqwest::Client,
    token: &str,
    cb_id: &str,
    text: Option<&str>,
) -> Result<(), String> {
    let url = format!("https://api.telegram.org/bot{}/answerCallbackQuery", token);
    let mut payload = json!({ "callback_query_id": cb_id });
    if let Some(t) = text {
        payload["text"] = json!(t);
    }

    let _ = http
        .post(&url)
        .header("User-Agent", "xkeen-route")
        .json(&payload)
        .send()
        .await;

    Ok(())
}

async fn send_doc(
    http: &reqwest::Client,
    token: &str,
    chat_id: &str,
    filename: &str,
    data: Vec<u8>,
    caption: &str,
) -> Result<(), String> {
    let url = format!("https://api.telegram.org/bot{}/sendDocument", token);
    let part = reqwest::multipart::Part::bytes(data)
        .file_name(filename.to_string())
        .mime_str("application/json")
        .map_err(|e| e.without_url().to_string())?;

    let form = reqwest::multipart::Form::new()
        .text("chat_id", chat_id.to_string())
        .text("caption", caption.to_string())
        .text("parse_mode", "HTML")
        .part("document", part);

    let res = http
        .post(&url)
        .header("User-Agent", "xkeen-route")
        .multipart(form)
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;

    if res.status().is_success() {
        Ok(())
    } else {
        Err(format!("HTTP {}", res.status()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_authorized_sender_basic() {
        assert!(is_authorized_sender(Some(123456789), 123456789, "123456789"));
        assert!(is_authorized_sender(Some(123456789), 123456789, " 123456789 "));
        assert!(!is_authorized_sender(Some(999999999), 999999999, "123456789"));
        assert!(!is_authorized_sender(None, 123456789, "123456789"));
        assert!(!is_authorized_sender(Some(123456789), 123456789, ""));
    }

    #[test]
    fn test_inline_keyboard_serialization() {
        let kb = InlineKeyboardMarkup {
            inline_keyboard: vec![vec![InlineKeyboardButton {
                text: "Тест".into(),
                callback_data: "cb:test".into(),
            }]],
        };
        let val = serde_json::to_value(&kb).unwrap();
        assert!(val.get("inline_keyboard").is_some());
        let first_btn = &val["inline_keyboard"][0][0];
        assert_eq!(first_btn["text"], "Тест");
        assert_eq!(first_btn["callback_data"], "cb:test");
    }

    #[test]
    fn test_telegram_update_deserialization() {
        // Тест парсинга входящего текстового сообщения
        let msg_json = r#"{
            "update_id": 100,
            "message": {
                "message_id": 42,
                "chat": { "id": 123456789 },
                "text": "instagram.com"
            }
        }"#;
        let update: TelegramUpdate = serde_json::from_str(msg_json).expect("valid message update");
        assert_eq!(update.update_id, 100);
        let msg = update.message.expect("contains message");
        assert_eq!(msg.message_id, 42);
        assert_eq!(msg.chat.id, 123456789);
        assert_eq!(msg.text.as_deref(), Some("instagram.com"));

        // Тест парсинга callback query (нажатие кнопки)
        let cb_json = r#"{
            "update_id": 101,
            "callback_query": {
                "id": "cb_query_999",
                "message": {
                    "message_id": 43,
                    "chat": { "id": 123456789 },
                    "text": "Dashboard"
                },
                "data": "cb:status"
            }
        }"#;
        let update_cb: TelegramUpdate = serde_json::from_str(cb_json).expect("valid callback update");
        assert_eq!(update_cb.update_id, 101);
        let cb = update_cb.callback_query.expect("contains callback");
        assert_eq!(cb.id, "cb_query_999");
        assert_eq!(cb.data.as_deref(), Some("cb:status"));
    }

    #[test]
    fn test_bot_domain_analysis_normalization() {
        let input = "  https://www.rutracker.org/forum/index.php  ";
        let clean = crate::config::normalize_domain(input);
        assert_eq!(clean, "rutracker.org");
        assert!(crate::config::is_valid_domain(&clean));

        let invalid = "not a domain @@";
        let clean_inv = crate::config::normalize_domain(invalid);
        assert!(!crate::config::is_valid_domain(&clean_inv));
    }

    #[test]
    fn test_format_devices_report_str() {
        let devices = vec![
            crate::rci::Device {
                mac: "aa:bb:cc:dd:ee:01".into(),
                name: "Work-PC".into(),
                ip: "192.168.2.10".into(),
                policy: "".into(),
                policy_name: "".into(),
                online: true,
                interface: "Bridge0".into(),
                is_current_device: false,
                rxbytes: 0,
                txbytes: 0,
                speed_limit_kbps: 0,
                ipv6: Vec::new(),
            },
            crate::rci::Device {
                mac: "aa:bb:cc:dd:ee:02".into(),
                name: "Old-Phone".into(),
                ip: "192.168.2.55".into(),
                policy: "".into(),
                policy_name: "".into(),
                online: false,
                interface: "Bridge0".into(),
                is_current_device: false,
                rxbytes: 0,
                txbytes: 0,
                speed_limit_kbps: 0,
                ipv6: Vec::new(),
            },
        ];

        let report = format_devices_report_str(&devices);
        assert!(report.contains("Work-PC"));
        assert!(report.contains("192.168.2.10"));
        assert!(report.contains("Old-Phone"));
        assert!(report.contains("Онлайн: 🟢 1"));
    }

    #[test]
    fn test_format_speedtest_report_str() {
        let resp = crate::speedtest::SpeedtestResponse {
            server_id: "srv1".into(),
            latency_ms: 35,
            speed_mbps: 87.5,
            bytes_downloaded: 10 * 1024 * 1024,
            duration_secs: 1.2,
            verified: true,
        };

        let report = format_speedtest_report_str("🇳🇱 Нидерланды", &resp);
        assert!(report.contains("Нидерланды"));
        assert!(report.contains("87.5 Мбит/с"));
        assert!(report.contains("35 мс"));
        assert!(report.contains("10.0 МБ"));
    }

    #[test]
    fn test_format_history_report_str() {
        let events = vec![
            crate::failover::FailoverEvent {
                time: "15:30:00".into(),
                message: "Успешная проверка узла".into(),
                switched: false,
            },
            crate::failover::FailoverEvent {
                time: "15:31:00".into(),
                message: "Переключение на Резервный".into(),
                switched: true,
            },
        ];

        let report = format_history_report_str(&events);
        assert!(report.contains("15:30:00"));
        assert!(report.contains("Успешная проверка узла"));
        assert!(report.contains("15:31:00"));
        assert!(report.contains("⚠️"));
    }

    #[test]
    fn regression_bug_61_sanitize_config_backup_for_telegram() {
        // Баг 61: Бэкап через бота отправляет секреты в Telegram в открытом виде (хеш пароля, session_secret, токен бота, URL подписок)
        let raw_config = serde_json::json!({
            "auth": {
                "password_hash": "$pbkdf2$100000$saltsalt$supersecretpasswordhash",
                "salt": "secret_salt_123",
                "session_secret": "session_secret_top_secret_xyz"
            },
            "notifications": {
                "telegram_bot_token": crate::notifications::FAKE_BOT_TOKEN,
                "webhook_url": "https://hooks.slack.com/services/T00/B00/secret_token_123"
            },
            "rci": {
                "password": "rci_router_secret_pass",
                "token": "rci_super_token"
            },
            "mihomo": {
                "secret": "mihomo_clash_secret"
            },
            "mobile_provider_urls": {
                "sub1": "https://my-proxy-provider.org/api/v1/client/subscribe?token=secret_sub_token_999"
            },
            "vkturn": {
                "password": "secret_vkturn_csqtt_password",
                "wg": {
                    "private_key": "secret_vkturn_private_key_base64",
                    "preshared_key": "secret_vkturn_preshared_key_base64"
                }
            }
        });

        let raw_bytes = serde_json::to_vec(&raw_config).expect("serialize test config");
        let sanitized_bytes = sanitize_config_for_backup(&raw_bytes).expect("sanitize backup");
        let sanitized_str = String::from_utf8(sanitized_bytes).expect("utf8");

        assert!(!sanitized_str.contains("$pbkdf2$100000$saltsalt$supersecretpasswordhash"), "хеш пароля не должен присутствовать в бэкапе");
        assert!(!sanitized_str.contains("secret_salt_123"), "соль пароля не должна присутствовать в бэкапе");
        assert!(!sanitized_str.contains("session_secret_top_secret_xyz"), "секрет сессии не должен присутствовать в бэкапе");
        assert!(!sanitized_str.contains(crate::notifications::FAKE_BOT_TOKEN), "токен бота не должен присутствовать в бэкапе");
        assert!(!sanitized_str.contains("rci_router_secret_pass"), "пароль RCI не должен присутствовать в бэкапе");
        assert!(!sanitized_str.contains("secret_sub_token_999"), "URL/токен подписок не должен присутствовать в бэкапе");
        assert!(!sanitized_str.contains("secret_vkturn_private_key_base64"), "private_key VK-туннеля не должен присутствовать в бэкапе");
        assert!(!sanitized_str.contains("secret_vkturn_preshared_key_base64"), "preshared_key VK-туннеля не должен присутствовать в бэкапе");
        assert!(!sanitized_str.contains("secret_vkturn_csqtt_password"), "пароль сервера csqtt не должен присутствовать в бэкапе");
    }

    #[test]
    fn regression_bug_128_bot_authorizes_by_from_id_not_chat_id() {
        // Баг 128: Бот авторизует по chat.id, а не from.id: если целевой чат — группа (отрицательный ID),
        // любой участник группы получает доступ к управлению роутером.
        let group_chat_id: i64 = -1001234567890;
        let owner_user_id: i64 = 555111222;
        let random_member_id: i64 = 999888777;

        // 1. Случай личного чата с владельцем:
        assert!(is_authorized_sender(Some(owner_user_id), owner_user_id, "555111222"));
        assert!(!is_authorized_sender(Some(random_member_id), random_member_id, "555111222"));

        // 2. Случай группы: целевой чат настроен на группу для уведомлений (-1001234567890).
        // Произвольный участник группы шлёт сообщение / жмёт кнопку:
        // chat.id совпадает с ID группы, но from.id — это чужой пользователь!
        let is_authed_random = is_authorized_sender(Some(random_member_id), group_chat_id, "-1001234567890");
        assert!(!is_authed_random, "Произвольный участник группы не должен авторизоваться только из-за совпадения chat.id с ID группы");
    }

    #[test]
    fn regression_bug_59a_panic_mode_uses_full_service_stop() {
        // Баг 59: «паника» лишь переключала селектор на DIRECT — failover за минуты возвращал VPS,
        // БС/гейминг/Google AI/XKEEN_BS не трогались, «Возобновить» искал сервер по имени.
        let src = include_str!("bot.rs");
        let cut = src.find("#[cfg(test)]\nmod tests").unwrap_or(src.len());
        let prod = &src[..cut];
        let body = |sig: &str| {
            let start = prod.find(sig).unwrap_or_else(|| panic!("нет {sig}"));
            let rest = &prod[start..];
            let end = rest[1..].find("\nasync fn ").map(|e| e + 1).unwrap_or(rest.len());
            rest[..end].to_string()
        };
        let toggle = body("async fn handle_emergency_toggle(");
        assert!(toggle.contains("crate::api::xkeen_service"), "паника = та же полная остановка служб, что и в панели");
        assert!(!toggle.contains("switch_server("), "переключение одного селектора не даёт 100% DIRECT");
        let resume = body("async fn handle_emergency_resume(");
        assert!(resume.contains("crate::api::xkeen_service"), "возобновление = штатный запуск служб");
        assert!(!resume.contains("PRE_EMERGENCY_SERVER"), "без поиска сервера по сохранённому имени");
    }

    #[test]
    fn regression_bug_61c_backup_has_no_secrets_from_registry() {
        let mut cfg = crate::config::AppConfig::default();
        cfg.auth.password_hash = "$pbkdf2$100000$saltsalt$fakehash61".into();
        cfg.auth.salt = "fake_salt_61".into();
        cfg.auth.session_secret = "fake_session_secret_61".into();
        cfg.notifications.telegram_bot_token = "123456789:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".into();
        cfg.notifications.webhook_url = "https://example.invalid/webhook/secret_wh_61".into();
        cfg.vkturn.vk_token = Some("vk1.a.fake_vk_token_secret_61".into());
        cfg.vkturn.password = "fake_csqtt_password_61".into();
        cfg.adguard.password = Some("fake_adguard_password_61".into());
        cfg.rci.password = "fake_rci_password_61".into();
        cfg.rci.token = "fake_rci_token_61".into();
        cfg.mihomo.secret = "fake_mihomo_secret_61".into();
        cfg.antigravity.own_proxy = "http://user_61:pass_61@10.0.0.5:8080".into();
        cfg.mobile_provider_urls.insert(
            "sub_61".into(),
            "https://example.invalid/sub?token=fake_mobile_sub_secret_61".into(),
        );

        let raw_bytes = serde_json::to_vec(&cfg).expect("serialize AppConfig");
        let sanitized_bytes = sanitize_config_for_backup(&raw_bytes).expect("sanitize backup");
        let sanitized_str = String::from_utf8(sanitized_bytes).expect("utf8");

        let secrets = [
            "$pbkdf2$100000$saltsalt$fakehash61",
            "fake_salt_61",
            "fake_session_secret_61",
            "123456789:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            "https://example.invalid/webhook/secret_wh_61",
            "vk1.a.fake_vk_token_secret_61",
            "fake_csqtt_password_61",
            "fake_adguard_password_61",
            "fake_rci_password_61",
            "fake_rci_token_61",
            "fake_mihomo_secret_61",
            "http://user_61:pass_61@10.0.0.5:8080",
            "pass_61",
            "fake_mobile_sub_secret_61",
        ];

        for s in secrets {
            assert!(
                !sanitized_str.contains(s),
                "Секрет '{s}' не должен присутствовать в бэкапе"
            );
        }
        // Проверяем, что перечень SECRET_FIELDS из api используется и доступен
        assert!(crate::api::SECRET_FIELDS.contains(&"vkturn.vk_token"));
        assert!(crate::api::SECRET_FIELDS.contains(&"antigravity.own_proxy"));
    }

    #[test]
    fn regression_bug_129b_bot_speedtest_respects_lock() {
        let lock = tokio::sync::Mutex::new(());
        let guard = try_begin_speedtest(&lock).expect("unlocked speedtest_lock must succeed");
        let err = try_begin_speedtest(&lock).expect_err("held speedtest_lock must return busy error");
        assert!(err.contains("уже выполняется"));
        drop(guard);
        assert!(try_begin_speedtest(&lock).is_ok());
    }

    #[tokio::test]
    async fn regression_bug_36_bot_is_zapret_running_checks_our_pid() {
        // Без запущенного нашего экземпляра nfqws/nfqws2 бот не должен считать сторонний процесс активным
        assert!(!is_zapret_running().await);
        assert!(!crate::zapret::is_zapret_cmdline_ours("nfqws --daemon --qnum=999"));
        assert!(crate::zapret::is_zapret_cmdline_ours("nfqws --daemon --qnum=200"));
    }

    #[test]
    fn regression_m05_escape_html_and_short_callback_keys() {
        assert_eq!(
            escape_html("<b>Node & \"1\"</b>"),
            "&lt;b&gt;Node &amp; &quot;1&quot;&lt;/b&gt;"
        );
        let long_id = "sub_provider:Очень длинное название сервера с эмодзи 🇩🇪 и суффиксом [VIP-100Gbps]";
        let key = server_callback_key(long_id);
        assert!(key.starts_with("srv:"));
        assert!(key.len() <= 64, "Telegram callback_data must be <= 64 bytes, got {}", key.len());
    }

    #[test]
    fn regression_medium_13_bot_delegates_domain_mutations_to_api_domains() {
        let src = include_str!("bot.rs");
        for fn_name in [
            "async fn bot_add_force_domain(",
            "async fn bot_add_direct_domain(",
            "async fn bot_remove_domain_rules(",
        ] {
            let body = src
                .split(fn_name)
                .nth(1)
                .and_then(|s| s.split("\n}\n").next().or_else(|| s.split("\r\n}\r\n").next()))
                .expect("bot domain helper must exist");
            assert!(
                body.contains("crate::api::mutate_global_domain_rule("),
                "{fn_name} must delegate to crate::api::mutate_global_domain_rule"
            );
            assert!(
                !body.contains("override_sync::sync_from_config"),
                "{fn_name} must not block on inline override_sync::sync_from_config"
            );
        }
    }

    #[test]
    fn regression_wan08_bot_exponential_backoff_and_wan_guard() {
        assert_eq!(bot_error_backoff_secs(0), 4);
        assert_eq!(bot_error_backoff_secs(1), 4);
        assert_eq!(bot_error_backoff_secs(2), 8);
        assert_eq!(bot_error_backoff_secs(3), 16);
        assert_eq!(bot_error_backoff_secs(4), 30);
        assert_eq!(bot_error_backoff_secs(5), 60);
        assert_eq!(bot_error_backoff_secs(50), 60);

        let src = include_str!("bot.rs");
        let body = src
            .split("async fn run_bot_loop(")
            .nth(1)
            .and_then(|s| s.split("async fn register_commands(").next())
            .expect("run_bot_loop must exist");
        assert!(body.contains("is_wan_online_cached()"), "run_bot_loop must check cached WAN state");
        assert!(body.contains("is_service_stopped()"), "run_bot_loop must check service_stopped");
        assert!(body.contains("subscribe_wan_recovery()"), "run_bot_loop must wake up on WAN recovery");
        assert!(body.contains("bot_error_backoff_secs("), "run_bot_loop must use exponential backoff");
    }

    #[test]
    fn regression_bug_118_bot_html_formatters_escape_dynamic_strings() {
        let dev = crate::rci::Device {
            mac: "aa:bb:cc:dd:ee:ff".into(),
            name: "PC <script>&\"1\"".into(),
            ip: "192.168.1.10".into(),
            policy: String::new(),
            policy_name: String::new(),
            online: true,
            interface: String::new(),
            is_current_device: false,
            rxbytes: 0,
            txbytes: 0,
            speed_limit_kbps: 0,
            ipv6: vec![],
        };
        let d_out = format_devices_report_str(&[dev]);
        assert!(d_out.contains("PC &lt;script&gt;&amp;&quot;1&quot;"));
        assert!(!d_out.contains("<script>"));

        let st = crate::speedtest::SpeedtestResponse {
            server_id: "s1".into(),
            latency_ms: 25,
            speed_mbps: 120.0,
            bytes_downloaded: 1024 * 1024,
            duration_secs: 1.0,
            verified: true,
        };
        let s_out = format_speedtest_report_str("Node <1> & Test", &st);
        assert!(s_out.contains("Node &lt;1&gt; &amp; Test"));
        assert!(!s_out.contains("Node <1>"));

        let ev = crate::failover::FailoverEvent {
            time: "12:00".into(),
            message: "Switch <A> & \"B\"".into(),
            switched: true,
        };
        let h_out = format_history_report_str(&[ev]);
        assert!(h_out.contains("Switch &lt;A&gt; &amp; &quot;B&quot;"));
    }

    #[test]
    fn regression_bug_128_domain_analysis_buttons_respect_64_byte_limit() {
        let long_domain = "a.very.long.subdomain.cloudfront.amazonaws.example-service-with-extra-labels.com";
        assert!(long_domain.len() > 64);
        let buttons = build_domain_analysis_buttons(long_domain, false, false);
        for row in &buttons {
            for btn in row {
                assert!(
                    btn.callback_data.len() <= 64,
                    "callback_data exceeds 64 bytes ({}): {}",
                    btn.callback_data.len(),
                    btn.callback_data
                );
                if let Some(arg) = btn.callback_data.strip_prefix("add_force:") {
                    assert_eq!(resolve_domain_callback_arg(arg).as_deref(), Some(long_domain));
                }
            }
        }
    }

    #[tokio::test]
    async fn regression_bug_166_bot_update_loop_spawns_updates_concurrently() {
        let src = include_str!("bot.rs");
        let loop_body = src
            .split("async fn run_bot_loop(")
            .nth(1)
            .and_then(|s| s.split("async fn register_commands(").next())
            .expect("run_bot_loop");
        assert!(loop_body.contains("Semaphore::new("), "must bound concurrent update tasks");
        assert!(loop_body.contains("tokio::spawn(async move"), "must spawn handle_update without blocking loop");

        // Verify Semaphore(4) allows a fast update to complete while a slow update is in-flight
        let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(4));
        let p1 = sem.clone().acquire_owned().await.unwrap();
        let slow = tokio::spawn(async move {
            let _p = p1;
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        });
        let t0 = std::time::Instant::now();
        let p2 = sem.clone().acquire_owned().await.unwrap();
        let fast = tokio::spawn(async move {
            let _p = p2;
        });
        fast.await.unwrap();
        assert!(t0.elapsed() < std::time::Duration::from_millis(100));
        slow.abort();
    }
}
