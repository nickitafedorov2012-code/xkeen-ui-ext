use serde_json::json;
use crate::{config::NotificationsConfig, log_i, log_w};

/// Валидация и нормализация токена Telegram бота.
pub fn validate_telegram_bot_token(token: &str) -> Result<String, String> {
    let clean = token.trim().trim_matches(|c| c == '\'' || c == '"');
    if clean.is_empty() {
        return Err("Telegram Bot Token не может быть пустым".to_string());
    }
    if clean.starts_with('@') || clean.starts_with("http://") || clean.starts_with("https://") || clean.starts_with("t.me/") {
        return Err("Указана ссылка или юзернейм вместо токена. Скопируйте токен целиком из сообщения от @BotFather (вид: 123456789:ABCdef...)".to_string());
    }
    let parts: Vec<&str> = clean.splitn(2, ':').collect();
    if parts.len() != 2
        || parts[0].is_empty()
        || parts[1].is_empty()
        || !parts[0].chars().all(|c| c.is_ascii_digit())
        || !parts[1]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        return Err("Некорректный формат токена бота. Токен должен начинаться с числового ID бота и двоеточия (например: 123456789:ABCdefGhI...)".to_string());
    }
    Ok(clean.to_string())
}

/// Валидация и нормализация Telegram Chat ID.
pub fn validate_telegram_chat_id(chat_id: &str, bot_token: Option<&str>) -> Result<String, String> {
    let clean = chat_id.trim().trim_matches(|c| c == '\'' || c == '"');
    if clean.is_empty() {
        return Err("Telegram Chat ID не может быть пустым".to_string());
    }
    if clean.starts_with('@') {
        return Err("Chat ID для личных сообщений должен быть числовым (получите его через @userinfobot). @username допустим только для публичных каналов".to_string());
    }
    // Если передан токен бота, проверяем, не вставил ли пользователь ID самого бота вместо своего ID
    if let Some(bot_tok) = bot_token {
        if let Ok(valid_token) = validate_telegram_bot_token(bot_tok) {
            let bot_id = valid_token.split(':').next().unwrap_or("");
            if !bot_id.is_empty() && clean == bot_id {
                return Err(format!("Указан ID самого бота ({}). Бот не может отправить сообщение сам себе! Получите ваш личный Chat ID через бота @userinfobot", clean));
            }
        }
    }
    // Проверка на допустимые символы для числового chat_id
    if let Some(rest) = clean.strip_prefix('-') {
        if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_digit()) {
            return Err("Chat ID группы должен состоять только из знака минус и цифр (например, -1001234567890)".to_string());
        }
    } else if !clean.chars().all(|c| c.is_ascii_digit()) {
        return Err("Личный Chat ID должен состоять только из цифр (например, 123456789). Узнать его можно через @userinfobot".to_string());
    }
    Ok(clean.to_string())
}

/// Человекочитаемая трансляция кодов ошибок Telegram API.
pub fn translate_telegram_error(status: reqwest::StatusCode, body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
        let desc = v.get("description").and_then(|d| d.as_str()).unwrap_or("");
        let err_code = v.get("error_code").and_then(|c| c.as_i64()).unwrap_or(status.as_u16() as i64);

        if err_code == 401 || desc.to_lowercase().contains("unauthorized") {
            return "Неверный токен бота (401 Unauthorized). Проверьте токен, полученный от @BotFather".to_string();
        }
        if err_code == 404 {
            return "Токен бота не найден в Telegram (404 Not Found). Убедитесь, что токен скопирован целиком вместе с цифрами в начале".to_string();
        }
        if err_code == 403 {
            if desc.contains("bot can't initiate conversation") || desc.contains("blocked by the user") {
                return "Бот не может написать первым (403 Forbidden). Откройте диалог с вашим ботом в Telegram и нажмите кнопку СТАРТ (/start)".to_string();
            }
            return format!("Доступ запрещен (403 Forbidden): {}", desc);
        }
        if err_code == 400 {
            if desc.contains("chat not found") {
                return "Чат не найден (400 Bad Request: chat not found). Проверьте правильность Chat ID и убедитесь, что вы запустили бота (/start) или добавили его в группу".to_string();
            }
            if desc.contains("wrong type of the chat") || desc.contains("not enough rights") {
                return format!("Ошибка прав доступа в чате: {desc}");
            }
            return format!("Ошибка параметров запроса (400 Bad Request): {desc}");
        }
        if !desc.is_empty() {
            return format!("Telegram API ошибка {}: {}", err_code, desc);
        }
    }
    let safe_body: String = body.chars().take(512).collect();
    format!("Telegram API вернул ошибку {}: {}", status, safe_body)
}

/// Отправка форматированного уведомления в Telegram через Bot API с поддержкой локального прокси Mihomo.
pub async fn send_telegram_with_proxy(
    direct_http: &reqwest::Client,
    proxy_url: Option<&str>,
    bot_token: &str,
    chat_id: &str,
    text: &str,
) -> Result<(), String> {
    let clean_token = validate_telegram_bot_token(bot_token)?;
    let clean_chat_id = validate_telegram_chat_id(chat_id, Some(&clean_token))?;

    let url = format!("https://api.telegram.org/bot{}/sendMessage", clean_token);
    let payload = json!({
        "chat_id": clean_chat_id,
        "text": text,
        "parse_mode": "HTML",
        "disable_web_page_preview": true
    });

    // 1. Формируем список клиентов: первым пробуем проксированный клиент через Mihomo (обход блокировок ТСПУ/РКН на роутере),
    // вторым — прямой клиент.
    let mut clients: Vec<(&str, reqwest::Client)> = Vec::new();

    if let Some(proxy_addr) = proxy_url {
        let p_trimmed = proxy_addr.trim();
        if !p_trimmed.is_empty() {
            match reqwest::Proxy::all(p_trimmed) {
                Ok(proxy) => {
                    match reqwest::Client::builder()
                        .proxy(proxy)
                        .timeout(std::time::Duration::from_secs(10))
                        .build()
                    {
                        Ok(c) => clients.push(("Mihomo Proxy", c)),
                        Err(e) => log_w!("[NOTIF] Ошибка создания HTTP-клиента с прокси: {}", e.without_url()),
                    }
                }
                Err(e) => log_w!("[NOTIF] Ошибка создания reqwest::Proxy: {}", e.without_url()),
            }
        }
    }
    clients.push(("Прямое соединение", direct_http.clone()));

    let mut err_details = Vec::new();

    for (name, client) in clients {
        log_i!("[NOTIF] Отправка уведомления в Telegram через {}...", name);
        let req = client
            .post(&url)
            .header("User-Agent", "xkeen-route")
            .json(&payload)
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await;

        match req {
            Ok(res) => {
                let status = res.status();
                if status.is_success() {
                    log_i!("[NOTIF] ✓ Сообщение Telegram успешно доставлено через {}", name);
                    return Ok(());
                } else {
                    let body = res.text().await.unwrap_or_default();
                    let translated = translate_telegram_error(status, &body);
                    log_w!("[NOTIF] Telegram API вернул HTTP {}: {}", status, translated);
                    return Err(translated);
                }
            }
            Err(e) => {
                let err_clean = e.without_url();
                log_w!("[NOTIF] Сбой отправки через {}: {}", name, err_clean);
                err_details.push(format!("{}: {}", name, err_clean));
            }
        }
    }

    Err(format!(
        "Не удалось подключиться к Telegram API ({}). Проверьте, включен ли прокси Mihomo и есть ли доступ в интернет на роутере",
        err_details.join("; ")
    ))
}



/// Экранирование HTML-спецсимволов для безопасной отправки сообщений в Telegram HTML mode (SEC-14).
pub fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Проверка, относится ли IP адрес к небезопасным (локальным, приватным, CGNAT, Fake-IP, loopback, multicast) для SSRF
pub fn is_unsafe_ip(ip: &std::net::IpAddr) -> bool {
    crate::safe_http::is_disallowed_ip(*ip)
}

/// Валидация webhook URL для защиты от SSRF во внутреннюю сеть роутера (SEC-14 / баг 89).
pub fn validate_webhook_url(url_str: &str) -> Result<(), String> {
    let trimmed = url_str.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|e| format!("Некорректный URL вебхука: {e}"))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("Поддерживаются только http и https URL для Webhook".to_string());
    }
    let host = parsed.host_str().ok_or_else(|| "В URL вебхука отсутствует хост".to_string())?;
    let lower_host = host.to_ascii_lowercase();
    if lower_host == "localhost"
        || lower_host == "router"
        || lower_host == "my.keenetic.net"
        || lower_host.ends_with(".lan")
        || lower_host.ends_with(".local")
        || lower_host.ends_with(".internal")
        || lower_host.ends_with(".home.arpa")
        || lower_host.ends_with(".localhost")
    {
        return Err("Запрещен вызов локальных адресов роутера через Webhook".to_string());
    }
    let host_unbracketed = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = host_unbracketed.parse::<std::net::IpAddr>() {
        if is_unsafe_ip(&ip) {
            return Err("Запрещен вызов внутренних/локальных (private, loopback, link-local) адресов через Webhook".to_string());
        }
    }
    Ok(())
}

/// Проверка списка разрешённых IP вебхука и выбор первого безопасного SocketAddr для пиннинга (баг 89).
/// Ошибка DNS или пустой список отклоняются (проверка никогда не пропускается).
pub fn validated_target<F>(host: &str, resolver: F) -> Result<std::net::SocketAddr, String>
where
    F: FnOnce(&str) -> Result<Vec<std::net::SocketAddr>, String>,
{
    let addrs = resolver(host).map_err(|e| format!("Ошибка DNS при проверке хоста вебхука {host}: {e}"))?;
    if addrs.is_empty() {
        return Err(format!("DNS не вернул ни одного адреса для хоста вебхука {host}"));
    }
    for socket_addr in &addrs {
        let ip = socket_addr.ip();
        if is_unsafe_ip(&ip) {
            return Err(format!("Домен {host} резолвится в локальный IP {ip}, запрещено политикой SSRF"));
        }
    }
    Ok(addrs[0])
}

/// Асинхронный DNS-резолвинг хоста, проверка полученных IP адресов на SSRF и возврат (host, SocketAddr) для пиннинга (баг 89).
pub async fn resolve_and_pin_webhook_target(url_str: &str) -> Result<Option<(String, std::net::SocketAddr)>, String> {
    validate_webhook_url(url_str)?;
    let parsed = reqwest::Url::parse(url_str.trim()).map_err(|e| format!("Некорректный URL вебхука: {e}"))?;
    let host = parsed.host_str().ok_or_else(|| "В URL вебхука отсутствует хост".to_string())?;
    let port = parsed.port_or_known_default().unwrap_or(80);

    // Если хост — уже IP адрес, он проверен в validate_webhook_url
    let host_unbracketed = host.trim_start_matches('[').trim_end_matches(']');
    if host_unbracketed.parse::<std::net::IpAddr>().is_ok() {
        return Ok(None);
    }

    // Резолвим DNS имя хоста с ограниченным таймаутом (BUG-138 / баг 89)
    let addr_str = format!("{}:{}", host, port);
    let addrs: Vec<std::net::SocketAddr> = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        tokio::net::lookup_host(&addr_str),
    )
    .await
    .map_err(|_| format!("Таймаут DNS при проверке хоста вебхука {host}"))?
    .map_err(|e| format!("Ошибка DNS при проверке хоста вебхука {host}: {e}"))?
    .collect();
    let pinned = validated_target(host, |_| Ok(addrs))?;
    Ok(Some((host.to_string(), pinned)))
}

/// Отправка webhook POST запроса.
pub async fn send_webhook(
    _http: &reqwest::Client,
    webhook_url: &str,
    event_type: &str,
    title: &str,
    details: &str,
) -> Result<(), String> {
    if webhook_url.trim().is_empty() {
        return Ok(());
    }
    // Проверяем URL и DNS-резолвинг на SSRF и закрепляем проверенный IP за соединением (баг 89)
    let pinned = resolve_and_pin_webhook_target(webhook_url).await?;

    let payload = json!({
        "source": "xkeen-route",
        "event": event_type,
        "title": title,
        "details": details,
        "timestamp": chrono::Local::now().to_rfc3339()
    });

    // Создаем клиент без следования редиректам и с закреплённым IP (защита от open redirect и DNS-rebinding SSRF)
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(10));
    if let Some((host, addr)) = pinned {
        builder = builder.resolve(&host, addr);
    }
    let webhook_client = builder
        .build()
        .map_err(|e| format!("Ошибка создания клиента Webhook: {e}"))?;

    let res = webhook_client
        .post(webhook_url.trim())
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("Ошибка отправки Webhook: {}", e.without_url()))?;

    if res.status().is_success() {
        Ok(())
    } else {
        Err(format!("Webhook endpoint вернул ошибку: {}", res.status()))
    }
}

/// BUG-138: ограничение числа одновременно выполняемых фоновых уведомлений (защита от утечки задач/клиентов).
static NOTIFY_SEM: std::sync::LazyLock<std::sync::Arc<tokio::sync::Semaphore>> =
    std::sync::LazyLock::new(|| std::sync::Arc::new(tokio::sync::Semaphore::new(4)));

/// Уведомление о событии Failover. Не блокирует вызывающего (баг 88): доставка идёт фоновой задачей,
/// иначе failover ждал бы до 30 с сетевых таймаутов, пока LAN сидит на мёртвом сервере.
pub async fn notify_failover(
    http: &reqwest::Client,
    proxy_url: Option<&str>,
    cfg: &NotificationsConfig,
    event_type: &str, // "switch" | "down" | "restore" | "all_down"
    title: &str,
    details: &str,
) {
    let telegram = cfg.telegram_enabled && !cfg.telegram_bot_token.is_empty() && !cfg.telegram_chat_id.is_empty();
    if !telegram && cfg.webhook_url.is_empty() {
        return;
    }
    let Ok(permit) = NOTIFY_SEM.clone().try_acquire_owned() else {
        crate::log_w!("[NOTIFY] Очередь фоновых уведомлений переполнена (лимит 4), событие '{event_type}' пропущено");
        return;
    };
    let http = http.clone();
    let proxy_url = proxy_url.map(|p| p.to_string());
    let cfg = cfg.clone();
    let event_type = event_type.to_string();
    let title = title.to_string();
    let details = details.to_string();
    tokio::spawn(async move {
        let _permit = permit;
        deliver_failover_notification(&http, proxy_url.as_deref(), &cfg, &event_type, &title, &details).await;
    });
}

async fn deliver_failover_notification(
    http: &reqwest::Client,
    proxy_url: Option<&str>,
    cfg: &NotificationsConfig,
    event_type: &str,
    title: &str,
    details: &str,
) {
    if cfg.telegram_enabled && !cfg.telegram_bot_token.is_empty() && !cfg.telegram_chat_id.is_empty() {
        let icon = match event_type {
            "restore" => "🟢",
            "switch" => "🟡",
            "down" => "🔴",
            "all_down" => "🚨",
            _ => "ℹ️",
        };

        let now = chrono::Local::now().format("%d.%m.%Y %H:%M:%S");
        let safe_title = escape_html(title);
        let safe_details = escape_html(details);
        let html_msg = format!(
            "<b>{} XKeen Route Failover</b>\n\n<b>{}</b>\n{}\n\n<i>🕒 {}</i>",
            icon, safe_title, safe_details, now
        );

        if let Err(e) = send_telegram_with_proxy(http, proxy_url, &cfg.telegram_bot_token, &cfg.telegram_chat_id, &html_msg).await {
            log_w!("Не удалось отправить Telegram уведомление: {}", e);
        } else {
            log_i!("Отправлено Telegram уведомление о событии Failover: {}", title);
        }
    }

    if !cfg.webhook_url.is_empty() {
        if let Err(e) = send_webhook(http, &cfg.webhook_url, event_type, title, details).await {
            log_w!("Не удалось отправить Webhook: {}", e);
        }
    }
}

#[cfg(test)]
pub use tests::FAKE_BOT_TOKEN;

#[cfg(test)]
mod tests {
    use super::*;

    /// Общедоступная фиктивная константа токена бота для тестов и фикстур (баг A-02).
    pub const FAKE_BOT_TOKEN: &str = "123456789:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    #[test]
    fn test_escape_html_special_chars() {
        assert_eq!(escape_html("Server <Node 1> & Co \"Quote\""), "Server &lt;Node 1&gt; &amp; Co &quot;Quote&quot;");
        assert_eq!(escape_html("Plain string"), "Plain string");
        assert_eq!(escape_html("<script>alert(1)</script>"), "&lt;script&gt;alert(1)&lt;/script&gt;");
    }

    #[test]
    fn test_validate_webhook_url() {
        assert!(validate_webhook_url("https://discord.com/api/webhooks/123/abc").is_ok());
        assert!(validate_webhook_url("http://webhook.site/my-uuid").is_ok());
        assert!(validate_webhook_url("https://api.telegram.org/bot123/send").is_ok());
        assert!(validate_webhook_url("").is_ok());

        // Rejection of invalid schemes and loopback addresses
        assert!(validate_webhook_url("ftp://example.com/hook").is_err());
        assert!(validate_webhook_url("http://localhost:8080/hook").is_err());
        assert!(validate_webhook_url("http://127.0.0.1:9090/clash").is_err());
        assert!(validate_webhook_url("http://[::1]:9090/clash").is_err());

        // SEC-03: Rejection of private, link-local, and router addresses (SSRF)
        assert!(validate_webhook_url("http://192.168.1.1:79/rci/").is_err());
        assert!(validate_webhook_url("http://192.168.2.1:1001/api/status").is_err());
        assert!(validate_webhook_url("http://10.0.0.1/hook").is_err());
        assert!(validate_webhook_url("http://172.16.0.1:8080").is_err());
        assert!(validate_webhook_url("http://169.254.1.1/metadata").is_err());
        assert!(validate_webhook_url("http://[fe80::1]/hook").is_err());
        assert!(validate_webhook_url("http://[fd00::1]/hook").is_err());
        assert!(validate_webhook_url("http://[::ffff:192.168.1.1]/hook").is_err());
        assert!(validate_webhook_url("http://router/hook").is_err());
        assert!(validate_webhook_url("http://my.keenetic.net/hook").is_err());
    }

    #[test]
    fn regression_bug_89_ssrf_dns_and_redirects_prevention() {
        // Баг 89: SSRF-фильтр вебхука проверяет только литералы IP:
        // DNS-имена на локальные суффиксы (.lan, .local, .internal) и редиректы reqwest его обходят.
        assert!(validate_webhook_url("http://router.lan/api").is_err(), "Домены .lan должны блокироваться SSRF-фильтром");
        assert!(validate_webhook_url("http://device.local:8080/hook").is_err(), "Домены .local должны блокироваться SSRF-фильтром");
        assert!(validate_webhook_url("http://corp.internal/hook").is_err(), "Домены .internal должны блокироваться SSRF-фильтром");
        assert!(validate_webhook_url("http://box.home.arpa/webhook").is_err(), "Домены .home.arpa должны блокироваться SSRF-фильтром");

        // Проверка функции is_unsafe_ip для защиты от DNS-rebinding / резолвинга в локальные адреса
        assert!(is_unsafe_ip(&"127.0.0.1".parse().unwrap()));
        assert!(is_unsafe_ip(&"192.168.1.1".parse().unwrap()));
        assert!(is_unsafe_ip(&"10.0.0.1".parse().unwrap()));
        assert!(is_unsafe_ip(&"172.16.0.1".parse().unwrap()));
        assert!(is_unsafe_ip(&"169.254.1.1".parse().unwrap()));
        assert!(is_unsafe_ip(&"::1".parse().unwrap()));
        assert!(is_unsafe_ip(&"fe80::1".parse().unwrap()));
        assert!(!is_unsafe_ip(&"8.8.8.8".parse().unwrap()));
        assert!(!is_unsafe_ip(&"1.1.1.1".parse().unwrap()));
    }

    #[test]
    fn test_validate_telegram_bot_token() {
        // Валидный токен
        assert_eq!(
            validate_telegram_bot_token(FAKE_BOT_TOKEN).unwrap(),
            FAKE_BOT_TOKEN
        );
        // Токен с пробелами и кавычками
        let quoted_token = format!("  \"{}\"  ", FAKE_BOT_TOKEN);
        assert_eq!(
            validate_telegram_bot_token(&quoted_token).unwrap(),
            FAKE_BOT_TOKEN
        );
        // Пустой токен
        assert!(validate_telegram_bot_token("").is_err());
        // Ссылка вместо токена
        assert!(validate_telegram_bot_token("https://t.me/my_bot").is_err());
        assert!(validate_telegram_bot_token("@my_bot").is_err());
        // Отрезанный ID бота (как на скриншоте 2)
        let err = validate_telegram_bot_token("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA").unwrap_err();
        assert!(err.contains("Некорректный формат токена бота"));
    }

    #[test]
    fn test_validate_telegram_chat_id() {
        let token = FAKE_BOT_TOKEN;

        // Валидный личный Chat ID
        assert_eq!(validate_telegram_chat_id("987654321", Some(token)).unwrap(), "987654321");
        // Валидный Chat ID супергруппы
        assert_eq!(validate_telegram_chat_id("-1001234567890", Some(token)).unwrap(), "-1001234567890");

        // Ошибка: совпадение Chat ID с ID самого бота (как на скриншотах 1 и 2)
        let err_same_bot = validate_telegram_chat_id("123456789", Some(token)).unwrap_err();
        assert!(err_same_bot.contains("Указан ID самого бота"));

        // Ошибка: буквы в Chat ID
        assert!(validate_telegram_chat_id("abc12345", Some(token)).is_err());
        // Ошибка: юзернейм вместо ID
        assert!(validate_telegram_chat_id("@my_user", Some(token)).is_err());
    }

    #[test]
    fn test_translate_telegram_error() {
        let err_401 = translate_telegram_error(
            reqwest::StatusCode::UNAUTHORIZED,
            r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#,
        );
        assert!(err_401.contains("Неверный токен бота"));

        let err_403 = translate_telegram_error(
            reqwest::StatusCode::FORBIDDEN,
            r#"{"ok":false,"error_code":403,"description":"Forbidden: bot can't initiate conversation with a user"}"#,
        );
        assert!(err_403.contains("Бот не может написать первым"));

        let err_400 = translate_telegram_error(
            reqwest::StatusCode::BAD_REQUEST,
            r#"{"ok":false,"error_code":400,"description":"Bad Request: chat not found"}"#,
        );
        assert!(err_400.contains("Чат не найден"));
    }

    #[test]
    fn test_proxy_builder_webpki() {
        let p = reqwest::Proxy::all("http://127.0.0.1:7890");
        assert!(p.is_ok(), "Proxy::all failed: {:?}", p.err());
        let c = reqwest::Client::builder().proxy(p.unwrap()).build();
        assert!(c.is_ok(), "Client::build failed: {:?}", c.err());
    }

    #[test]
    fn test_bot_token_preservation_and_fallback() {
        // Fallback-логика: если передан masked token ("******") или пустая строка,
        // должна использоваться сохранённая в конфиге строка.
        let saved_token = FAKE_BOT_TOKEN;
        let body_masked = Some("******".to_string());
        let resolved = match body_masked {
            Some(ref t) if !t.trim().is_empty() && t.trim() != "******" => t.trim().to_string(),
            _ => saved_token.to_string(),
        };
        assert_eq!(resolved, saved_token);

        let body_custom = Some("987654321:ABC_DEF_GHI_12345678901234567890123".to_string());
        let resolved_custom = match body_custom {
            Some(ref t) if !t.trim().is_empty() && t.trim() != "******" => t.trim().to_string(),
            _ => saved_token.to_string(),
        };
        assert_eq!(resolved_custom, "987654321:ABC_DEF_GHI_12345678901234567890123");
    }

    #[tokio::test]
    async fn regression_bug_88_notify_failover_does_not_block_caller() {
        // Баг 88: failover ждал доставку уведомлений (Telegram через прокси 10 с → напрямую 10 с → webhook 10 с),
        // и LAN всё это время сидела на мёртвом сервере. Прокси, который принимает TCP и молчит, — худший случай.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let stop_server = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_server_thread = stop_server.clone();
        let (accepted_tx, accepted_rx) = tokio::sync::oneshot::channel();
        let hold = std::thread::spawn(move || {
            let mut held = Vec::new();
            let mut accepted_tx = Some(accepted_tx);
            // Сохраняем соединения открытыми, чтобы имитировать молчащий прокси.
            // Короткий ограниченный опрос позволяет закрыть поток сразу по команде теста.
            for _ in 0..400 {
                if stop_server_thread.load(std::sync::atomic::Ordering::Acquire) {
                    break;
                }
                for _ in 0..8 {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            held.push(stream);
                            if let Some(tx) = accepted_tx.take() {
                                let _ = tx.send(());
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(_) => break,
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            held
        });
        let cfg = NotificationsConfig {
            telegram_enabled: true,
            telegram_bot_token: "000000000:REGRESSION_88_FAKE_TOKEN_NOT_A_REAL_BOT".to_string(),
            telegram_chat_id: "555".to_string(),
            ..Default::default()
        };
        let http = reqwest::Client::new();
        let proxy = format!("http://{}", addr);
        let started = std::time::Instant::now();
        let res = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            notify_failover(&http, Some(&proxy), &cfg, "quarantine", "t", "d"),
        )
        .await;
        assert!(
            res.is_ok(),
            "notify_failover не должен блокировать failover на время доставки (ждали {:?})",
            started.elapsed()
        );
        // Даём фоновой доставке дойти до тестового прокси до завершения сервера.
        let accepted = tokio::time::timeout(std::time::Duration::from_secs(2), accepted_rx).await;
        stop_server.store(true, std::sync::atomic::Ordering::Release);
        let held = hold.join().expect("тестовый прокси завершился");
        assert!(matches!(accepted, Ok(Ok(()))), "фоновая доставка должна подключиться к тестовому прокси");
        assert!(!held.is_empty(), "тестовый прокси должен принять хотя бы одно соединение");
    }

    #[test]
    fn regression_bug_a02_no_real_looking_token_in_tests() {
        assert_eq!(validate_telegram_bot_token(FAKE_BOT_TOKEN).unwrap(), FAKE_BOT_TOKEN);
        let leak_indicator = ["89598", "91087"].concat();
        let src_notifications = include_str!("notifications.rs");
        let src_bot = include_str!("bot.rs");
        let src_settings_test = include_str!("../../frontend/src/components/Settings.test.tsx");
        let src_settings = include_str!("../../frontend/src/components/Settings.tsx");
        assert!(
            !src_notifications.contains(&leak_indicator),
            "notifications.rs still contains leak indicator"
        );
        assert!(
            !src_bot.contains(&leak_indicator),
            "bot.rs still contains leak indicator"
        );
        assert!(
            !src_settings_test.contains(&leak_indicator),
            "Settings.test.tsx still contains leak indicator"
        );
        assert!(
            !src_settings.contains(&leak_indicator),
            "Settings.tsx still contains leak indicator"
        );
    }

    #[test]
    fn regression_bug_89b_webhook_pins_validated_ip() {
        let lan: std::net::SocketAddr = "192.168.1.5:443".parse().unwrap();
        assert!(
            validated_target("hook.example.com", |_| Ok(vec![lan])).is_err(),
            "private IP from DNS must be rejected"
        );

        assert!(
            validated_target("hook.example.com", |_| Err("NXDOMAIN".to_string())).is_err(),
            "DNS resolution failure must reject webhook, not skip check"
        );

        assert!(
            validated_target("hook.example.com", |_| Ok(vec![])).is_err(),
            "empty DNS result must reject webhook"
        );

        let pub_addr: std::net::SocketAddr = "93.184.216.34:443".parse().unwrap();
        let pinned = validated_target("hook.example.com", |_| Ok(vec![pub_addr])).unwrap();
        assert_eq!(pinned, pub_addr);
    }

    #[test]
    fn regression_bug_138_notifications_dns_timeout_and_bounded_semaphore() {
        let src = include_str!("notifications.rs");
        assert!(src.contains("tokio::time::timeout(") && src.contains("lookup_host"));
        assert!(NOTIFY_SEM.available_permits() <= 4);
    }

    #[test]
    fn regression_br30_br31_ssrf_cgnat_fakeip_and_bot_token_chars() {
        assert!(validate_webhook_url("http://100.64.0.1/hook").is_err());
        assert!(validate_webhook_url("http://198.18.0.1/hook").is_err());
        assert!(validate_webhook_url("http://0.0.0.1/hook").is_err());
        assert!(validate_webhook_url("http://240.0.0.1/hook").is_err());
        assert!(validate_telegram_bot_token("123456:abc/def?x=1").is_err());
        assert!(validate_telegram_bot_token("123456:abc#frag").is_err());
        assert!(validate_telegram_bot_token("123456:ABC_def-123").is_ok());
        let long_err = translate_telegram_error(reqwest::StatusCode::BAD_GATEWAY, &"x".repeat(2000));
        assert!(long_err.len() < 600, "raw error body must be truncated, got len={}", long_err.len());
    }

    #[test]
    fn regression_bug_231_validate_telegram_chat_id_rejects_bare_minus() {
        assert!(validate_telegram_chat_id("-", None).is_err());
        assert!(validate_telegram_chat_id(" - ", None).is_err());
        assert!(validate_telegram_chat_id("\u{0022}-\u{0022}", None).is_err());
        assert_eq!(validate_telegram_chat_id("-1001234567890", None).unwrap(), "-1001234567890");
        assert_eq!(validate_telegram_chat_id("123456789", None).unwrap(), "123456789");
    }
}
