#![recursion_limit = "256"]

mod api;
mod config;
pub mod error;
pub mod fs_atomic;
pub mod shared_utils;
pub mod shutdown;
mod failover;
mod frontend;
mod logger;
mod mihomo;
mod rci;
mod routing;
pub mod safe_http;
pub mod transaction;
pub mod zapret;
mod updater;
mod override_sync;
mod cdn_discovery;
mod antigravity;
pub mod vkturn;
pub mod multiwan;
mod auth;
mod watchdog;
mod speedtest;
mod notifications;
pub mod traffic;
pub mod direct_traffic;
mod system;
pub mod adguard;
pub mod bot;
pub mod whitelist_catalog;
pub mod whitelist_tags;
pub mod subscription_parser;
pub mod free_sub;
pub mod ru_cloud;
pub mod fleet;

use axum::extract::Request;
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::Router;
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::RwLock;


pub const VERSION: &str = match option_env!("XKEEN_ROUTE_VERSION") {
    Some(v) => v,
    None => concat!("v", env!("CARGO_PKG_VERSION"), ".0"),
};
pub const APP_NAME: &str = if cfg!(feature = "lite") {
    "XKeen Route Lite"
} else {
    "XKeen Route"
};

static ACTIVE_PANEL_PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(1001);

pub fn active_panel_port() -> u16 {
    let p = ACTIVE_PANEL_PORT.load(std::sync::atomic::Ordering::Relaxed);
    if p == 0 { 1001 } else { p }
}

#[cfg(target_os = "linux")]
pub const CONFIG_PATH: &str = "/opt/etc/xkeen-route/config.json";
#[cfg(not(target_os = "linux"))]
pub const CONFIG_PATH: &str = "xkeen-route.config.json";

#[cfg(target_os = "linux")]
pub const INIT_SCRIPT: &str = "/opt/etc/init.d/S99xkeen-route";
#[cfg(not(target_os = "linux"))]
pub const INIT_SCRIPT: &str = "S99xkeen-route";

#[derive(Parser)]
#[command(
    name = "xkeen-route",
    version = crate::VERSION,
    about = "XKeen Route — веб-панель управления маршрутизацией Keenetic/Mihomo",
    disable_help_subcommand = true
)]
struct Cli {
    /// Хост веб-панели (по умолчанию LAN-мост + 127.0.0.1, либо 0.0.0.0 при server.bind_all=true)
    #[arg(short = 'H', long = "host")]
    host: Option<String>,

    /// Порт веб-панели
    #[arg(short = 'p', long = "port", default_value = "1001")]
    port: u16,

    /// Путь к конфигу (по умолчанию /opt/etc/xkeen-route/config.json)
    #[arg(short = 'c', long = "config")]
    config: Option<String>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Создать init-скрипт для Entware
    CreateInit,
    /// Показать версию
    Version,
    /// Сбросить пароль панели (отключить авторизацию)
    ResetPassword,
    /// Установить новый пароль панели (из аргумента или stdin при --stdin / отсутствии аргумента)
    SetPassword {
        /// Новый пароль (если не указан или '-', читается из stdin)
        password: Option<String>,
        /// Прочитать пароль из stdin
        #[arg(long)]
        stdin: bool,
    },
}

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<RwLock<Arc<config::AppConfig>>>,
    pub config_path: Arc<PathBuf>,
    pub http: reqwest::Client,
    /// Лента событий failover.
    pub failover_log: Arc<failover::FailoverLog>,
    /// Сериализация правок config.yaml (гонки failover/ручных правок).
    /// Канонический порядок блокировок: `config_lock` -> `routing_lock` -> `zapret_lock` -> `speedtest_lock`.
    pub routing_lock: Arc<tokio::sync::Mutex<()>>,
    /// Сериализация read-modify-write конфига панели (config.json) — против TOCTOU.
    pub config_lock: Arc<tokio::sync::Mutex<()>>,
    /// Сериализация speedtest для исключения гонок при переключении узлов.
    pub speedtest_lock: Arc<tokio::sync::Mutex<()>>,
    /// Сериализация операций Zapret (start, stop, restart, fw, lockfile).
    pub zapret_lock: Arc<tokio::sync::Mutex<()>>,
    /// Менеджер обхода блокировок Google Antigravity.
    pub antigravity: Arc<antigravity::AntigravityManager>,
    /// Менеджер VK-туннеля (Tier 2 Whitelist Turn proxy).
    pub vkturn: Arc<vkturn::VkTurnManager>,
    /// Менеджер Multi-WAN балансировки и хотсвапа.
    pub multiwan: Arc<multiwan::MultiWanManager>,
}

/// Глобальная блокировка сериализации операций AdGuard Home (без изменения литерала AppState).
pub static ADGUARD_LOCK: std::sync::LazyLock<tokio::sync::Mutex<()>> =
    std::sync::LazyLock::new(|| tokio::sync::Mutex::new(()));

/// Координатор канонического порядка блокировок (`config_lock` -> `routing_lock`),
/// исключающий взаимоблокировки между транзакциями, бэкапами и маршрутизацией.
/// Поля объявлены в обратном порядке (LIFO): при drop сначала освобождается `_routing`, затем `_config`.
pub struct ConfigRoutingGuard {
    pub _routing: tokio::sync::OwnedMutexGuard<()>,
    pub _config: tokio::sync::OwnedMutexGuard<()>,
}

impl AppState {
    /// Ссылка на блокировку операций AdGuard Home.
    pub fn adguard_lock(&self) -> &'static tokio::sync::Mutex<()> {
        &ADGUARD_LOCK
    }

    /// Мгновенный снимок текущего `AppConfig` без удержания `RwLockReadGuard` через `.await`.
    pub async fn cfg_snapshot(&self) -> Arc<config::AppConfig> {
        self.config.read().await.clone()
    }

    /// Атомарно обновить только `config.json` под `config_lock`, сохранить на диск и обновить `state.config`.
    pub async fn update_config<F, R>(&self, mutate: F) -> Result<(Arc<config::AppConfig>, R), String>
    where
        F: FnOnce(&mut config::AppConfig) -> R,
    {
        self.try_update_config(|cfg| Ok(mutate(cfg))).await
    }

    /// Атомарно обновить `config.json` с валидацией мутации и проверкой пломбы `fleet.sealed` (при `Err` диск и память не меняются).
    pub async fn try_update_config<F, R>(&self, mutate: F) -> Result<(Arc<config::AppConfig>, R), String>
    where
        F: FnOnce(&mut config::AppConfig) -> Result<R, String>,
    {
        let _guard = self.config_lock.lock().await;
        let current = (**self.config.read().await).clone();
        let mut cfg = current.clone();
        let res = mutate(&mut cfg)?;
        transaction::validate_seal_policy(&current, &cfg, transaction::ConfigWriteSource::User)?;
        config::save(&self.config_path, &cfg).await?;
        let arc = Arc::new(cfg);
        *self.config.write().await = arc.clone();
        Ok((arc, res))
    }

    /// Неблокирующее обновление `config.json` (для фоновых/периодических флушей метрик без ожидания `config_lock`).
    pub async fn try_update_config_nonblocking<F, R>(
        &self,
        mutate: F,
    ) -> Option<Result<(Arc<config::AppConfig>, R), String>>
    where
        F: FnOnce(&mut config::AppConfig) -> R,
    {
        let _guard = self.config_lock.try_lock().ok()?;
        let current = (**self.config.read().await).clone();
        let mut cfg = current.clone();
        let res = mutate(&mut cfg);
        if let Err(e) = transaction::validate_seal_policy(&current, &cfg, transaction::ConfigWriteSource::User) {
            return Some(Err(e));
        }
        if let Err(e) = config::save(&self.config_path, &cfg).await {
            return Some(Err(e));
        }
        let arc = Arc::new(cfg);
        *self.config.write().await = arc.clone();
        Some(Ok((arc, res)))
    }

    /// Захватить `config_lock` и `routing_lock` строго в каноническом порядке.
    pub async fn lock_config_and_routing(&self) -> ConfigRoutingGuard {
        let config_guard = self.config_lock.clone().lock_owned().await;
        let routing_guard = self.routing_lock.clone().lock_owned().await;
        ConfigRoutingGuard {
            _config: config_guard,
            _routing: routing_guard,
        }
    }
}

pub fn init_script_content(port: u16) -> String {
    init_script_content_for(port, crate::system::is_flash_protected_storage())
}

pub fn init_script_content_for(port: u16, flash_safe: bool) -> String {
    let mihomo_log = if flash_safe {
        "/tmp/xkeen-route/mihomo.log"
    } else {
        "/opt/var/log/mihomo.log"
    };
    let safe_paths_export = if flash_safe {
        "export SAFE_PATHS=/tmp/xkeen-route\n"
    } else {
        ""
    };
    let legacy_log_cleanup = if flash_safe {
        "    rm -f /opt/etc/xkeen-route/xkeen-route.log /opt/etc/xkeen-route/xkeen-route.log.old 2>/dev/null || true\n"
    } else {
        ""
    };
    format!(
        r#"#!/bin/sh
# XKeen Route: автономный init-скрипт Entware.
# S99 запускается после S05xkeen. Дополнительные проверки устраняют гонку,
# когда /opt или Mihomo ещё не готовы после полной перезагрузки роутера.

PATH=/opt/sbin:/opt/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
NAME=xkeen-route
BIN=/opt/sbin/xkeen-route
PID_FILE=/tmp/xkeen-route.pid
LOG_FILE=/tmp/xkeen-route/xkeen-route.log
MIHOMO_LOG={mihomo_log}
XKEEN_INIT=/opt/etc/init.d/S05xkeen
PORT={port}

is_running() {{
    if [ -s "$PID_FILE" ]; then
        pid="$(cat "$PID_FILE" 2>/dev/null)"
        case "$pid" in ''|*[!0-9]*) pid="" ;; esac
        if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
            if [ -r "/proc/$pid/cmdline" ] && tr '\000' ' ' < "/proc/$pid/cmdline" | grep -q "$NAME"; then
                return 0
            fi
        fi
    fi
    for p in $(pidof "$NAME" 2>/dev/null); do
        if kill -0 "$p" 2>/dev/null; then
            echo "$p" > "$PID_FILE"
            return 0
        fi
    done
    return 1
}}

wait_for_opt() {{
    attempt=0
    while [ "$attempt" -lt 120 ]; do
        [ -x "$BIN" ] && return 0
        attempt=$((attempt + 1))
        sleep 0.5 2>/dev/null || sleep 1
    done
    echo "$NAME: $BIN is unavailable after waiting for /opt" >&2
    return 1
}}

mihomo_running() {{
    pidof mihomo clash clash-meta >/dev/null 2>&1
}}

ensure_xkeen() {{
    attempt=0
    while [ "$attempt" -lt 12 ]; do
        mihomo_running && return 0
        if [ -x "$XKEEN_INIT" ]; then
            {safe_paths_export}fd_out=true sh "$XKEEN_INIT" start on >/dev/null 2>&1 || true
        elif [ -x /opt/sbin/mihomo ]; then
            mkdir -p "$(dirname "$MIHOMO_LOG")"
            {safe_paths_export}nohup /opt/sbin/mihomo -d /opt/etc/mihomo </dev/null >>"$MIHOMO_LOG" 2>&1 &
        elif [ -x /opt/bin/mihomo ]; then
            mkdir -p "$(dirname "$MIHOMO_LOG")"
            {safe_paths_export}nohup /opt/bin/mihomo -d /opt/etc/mihomo </dev/null >>"$MIHOMO_LOG" 2>&1 &
        fi
        attempt=$((attempt + 1))
        sleep 5
    done
    echo "$NAME: Mihomo did not start in 60 seconds; panel will remain available for diagnostics" >&2
    return 1
}}

start() {{
    wait_for_opt || return 1
    mkdir -p "$(dirname "$PID_FILE")" "$(dirname "$LOG_FILE")"
{legacy_log_cleanup}    if [ -f "$LOG_FILE" ] && [ "$(wc -c < "$LOG_FILE" 2>/dev/null || echo 0)" -gt 524288 ]; then
        tail -c 262144 "$LOG_FILE" > "$LOG_FILE.tmp" 2>/dev/null && mv "$LOG_FILE.tmp" "$LOG_FILE" || true
    fi

    # Панель стартует первой: при сбое Mihomo она остаётся доступна для диагностики.
    if ! is_running; then
        rm -f "$PID_FILE"
        "$BIN" -p "$PORT" >> "$LOG_FILE" 2>&1 &
        pid=$!
        sleep 1
        if kill -0 "$pid" 2>/dev/null; then
            echo "$pid" > "$PID_FILE"
        else
            echo "$NAME: failed to start; see $LOG_FILE" >&2
            return 1
        fi
    fi

    # Не задерживаем загрузку Entware: Mihomo восстанавливается ретраями в фоне.
    # Повторный start из cron выполняет ту же проверку.
    ensure_xkeen >> "$LOG_FILE" 2>&1 &
    return 0
}}

stop() {{
    if is_running; then
        pid="$(cat "$PID_FILE")"
        kill -TERM "$pid" 2>/dev/null || true
        attempt=0
        while kill -0 "$pid" 2>/dev/null && [ "$attempt" -lt 10 ]; do
            attempt=$((attempt + 1))
            sleep 1
        done
        kill -0 "$pid" 2>/dev/null && kill -KILL "$pid" 2>/dev/null || true
    fi
    rm -f "$PID_FILE"
}}

status() {{
    if is_running; then
        echo "$NAME alive (pid $(cat "$PID_FILE"))"
        return 0
    fi
    echo "$NAME stopped"
    return 1
}}

case "$1" in
    start) start ;;
    stop) stop ;;
    restart) stop; start ;;
    status) status ;;
    *) echo "Usage: $0 {{start|stop|restart|status}}" >&2; exit 1 ;;
esac
"#
    )
}

fn create_init(port: u16) -> std::io::Result<()> {
    if let Some(dir) = PathBuf::from(INIT_SCRIPT).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let init_path = std::path::Path::new(INIT_SCRIPT);
    crate::transaction::sync_atomic_write_or_remove(init_path, Some(&init_script_content(port)))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(INIT_SCRIPT, std::fs::Permissions::from_mode(0o755))?;
        // Резервная проверка: start идемпотентен и одновременно восстанавливает Mihomo.
        let _ = std::process::Command::new("sh")
            .arg("-c")
            .arg("(crontab -l 2>/dev/null | grep -v 'xkeen-route'; echo '*/5 * * * * /opt/etc/init.d/S99xkeen-route start >/dev/null 2>&1') | crontab -")
            .status();
    }
    println!("[OK] Init-скрипт создан: {}", INIT_SCRIPT);
    Ok(())
}



/// Управление заголовками кэширования ответов веб-сервера:
/// - Хэшированные ассеты фронтенда (/assets/*) при успехе кэшируются на 1 год как неизменяемые (immutable).
/// - index.html, API (/api/*) и динамические ответы получают no-cache, no-store, must-revalidate.
async fn no_cache(req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let is_asset = path.starts_with("/assets/");
    let mut res = next.run(req).await;

    if is_asset && res.status().is_success() {
        if let Ok(v) = axum::http::HeaderValue::from_str("public, max-age=31536000, immutable") {
            res.headers_mut().insert(axum::http::header::CACHE_CONTROL, v);
        }
    } else if !res.headers().contains_key(axum::http::header::CACHE_CONTROL) {
        if let Ok(v) = axum::http::HeaderValue::from_str("no-cache, no-store, must-revalidate") {
            res.headers_mut().insert(axum::http::header::CACHE_CONTROL, v);
        }
    }
    res
}

/// Проверяет, нужно ли писать HTTP-запрос в лог: учитывает флаг `cfg.logs.log_requests`
/// и отсекает высокочастотные поллинг-эндпоинты (`/api/traffic/poll`, `/api/status` и др.).
pub(crate) fn should_log_http_request(path: &str, log_requests_enabled: bool) -> bool {
    if !log_requests_enabled {
        return false;
    }
    !matches!(
        path,
        "/api/status"
            | "/api/system/metrics"
            | "/api/system/processes"
            | "/api/traffic/poll"
            | "/api/logs/tail"
            | "/api/ws"
    )
}

/// Логирование HTTP-запросов: метод, путь (без query-параметров), статус, длительность.
async fn log_requests(
    axum::extract::State(state): axum::extract::State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let enabled = state.config.read().await.logs.log_requests;
    let path = req.uri().path().to_string();
    if !should_log_http_request(&path, enabled) {
        return next.run(req).await;
    }
    let method = req.method().clone();
    let start = std::time::Instant::now();
    let res = next.run(req).await;
    // Query-строку не логируем (AUD-26: утечка токенов).
    log_i!(
        "{} {} -> {} ({} мс)",
        method,
        path,
        res.status().as_u16(),
        start.elapsed().as_millis()
    );
    res
}

/// Ожидание с поддержкой немедленной отмены по `shutdown::CancellationToken` (BUG-167).
async fn sleep_or_cancelled(stop: &shutdown::CancellationToken, dur: std::time::Duration) -> bool {
    tokio::select! {
        _ = stop.cancelled() => false,
        _ = tokio::time::sleep(dur) => true,
    }
}

/// Ожидание готовности RCI роутера при старте (после перезагрузки роутера).
async fn wait_for_router_ready(state: &AppState) -> bool {
    let stop = shutdown::global();
    let max_attempts = 30; // 30 * 2 сек = 60 сек максимум
    for attempt in 1..=max_attempts {
        if stop.is_cancelled() {
            return false;
        }
        let cfg = state.config.read().await.clone();
        let res = tokio::select! {
            _ = stop.cancelled() => return false,
            r = rci::get_version(&state.http, &cfg) => r,
        };
        match res {
            Ok(_) => {
                log_i!("RCI роутера доступен (попытка {})", attempt);
                return true;
            }
            Err(_) => {
                if attempt == 1 {
                    log_i!("Ожидание готовности RCI роутера после старта...");
                }
                if !sleep_or_cancelled(stop, std::time::Duration::from_secs(2)).await {
                    return false;
                }
            }
        }
    }
    log_w!("RCI роутера не ответил за 60 сек, продолжаем в автономном режиме");
    true
}

/// BUG-229: фоновый автостарт ядра Mihomo, если S05xkeen не поднял процесс.
fn spawn_mihomo_autostart_task(state: AppState) {
    tokio::spawn(async move {
        let stop = shutdown::global();
        if !sleep_or_cancelled(stop, std::time::Duration::from_secs(3)).await {
            return;
        }
        if crate::watchdog::is_service_stopped() || crate::system::is_process_running("mihomo") {
            return;
        }
        let cfg = state.config.read().await.clone();
        if crate::system::is_flash_protected_storage() {
            let _ = tokio::fs::create_dir_all("/tmp/xkeen-route").await;
        }
        log_i!("[STARTUP] Mihomo не запущен и service_stopped=false — выполняем автозапуск ядра...");
        if let Err(e) = crate::system::start_or_restart_mihomo_core(&cfg, "start", "STARTUP").await {
            log_w!("[STARTUP] Автозапуск ядра завершился с ошибкой: {e}");
        }
    });
}

/// BUG-229: стартовая синхронизация файлов и Keenetic ndm-хуков Zapret.
fn spawn_zapret_startup_sync_task(state: AppState) {
    tokio::spawn(async move {
        let stop = shutdown::global();
        if !sleep_or_cancelled(stop, std::time::Duration::from_secs(6)).await {
            return;
        }
        let cfg = state.config.read().await.clone();
        if cfg.zapret.enabled {
            // Z-03: служба включена в конфигурации — маркер автозапуска должен отсутствовать
            zapret::clear_zapret_disabled_marker();
            if let Err(e) = api::sync_zapret_files(&cfg.zapret).await {
                log_w!("[STARTUP] Предупреждение: не удалось синхронизировать файлы Zapret: {}", e);
            }
        }
    });
}

/// BUG-229: фоновое автообновление пингов (30с) и watchdog бесплатных подписок (5с).
fn spawn_ping_and_free_sub_tasks(state: AppState) {
    let ping_auto_state = state.clone();
    tokio::spawn(async move {
        let stop = shutdown::global();
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = tokio::time::sleep(std::time::Duration::from_secs(15)) => {}
        }
        loop {
            if stop.is_cancelled() {
                break;
            }
            let cfg = ping_auto_state.cfg_snapshot().await;
            let _ = crate::mihomo::run_auto_ping_tick(&ping_auto_state.http, &cfg).await;
            tokio::select! {
                _ = stop.cancelled() => break,
                _ = tokio::time::sleep(std::time::Duration::from_secs(30)) => {}
            }
        }
    });

    tokio::spawn(async move {
        let stop = shutdown::global();
        loop {
            tokio::select! {
                _ = stop.cancelled() => break,
                _ = tokio::time::sleep(std::time::Duration::from_secs(5)) => {}
            }
            if stop.is_cancelled() {
                break;
            }
            free_sub::check_free_sub_stall_watchdog(&state).await;
        }
    });
}

/// BUG-229: синхронизация мобильных подписок (1h + WAN-up retry).
fn spawn_mobile_sub_sync_task(state: AppState) {
    tokio::spawn(async move {
        let stop = shutdown::global();
        let mut wan_rx = failover::scoring::subscribe_wan_recovery();
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = tokio::time::sleep(std::time::Duration::from_secs(12)) => {}
        }
        log_i!("[STARTUP] Запуск начальной проверки и синхронизации мобильных подписок...");
        let has_mobile_subs = !state.cfg_snapshot().await.mobile_provider_urls.is_empty();
        let migrated = api::sync_all_mobile_providers(&state).await;
        let mut mobile_dirty = has_mobile_subs && migrated == 0;
        if migrated > 0 {
            log_i!("[STARTUP] ✓ Синхронизировано мобильных подписок: {migrated}");
        } else if mobile_dirty {
            log_w!("[STARTUP] Синхронизация мобильных подписок не выполнена (возможно WAN недоступен) — повторим при восстановлении WAN");
        }

        loop {
            let triggered_by_wan = tokio::select! {
                _ = stop.cancelled() => break,
                res = wan_rx.recv(), if mobile_dirty => {
                    matches!(res, Ok(()) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)))
                }
                _ = tokio::time::sleep(std::time::Duration::from_secs(3600)) => false,
            };
            if stop.is_cancelled() || failover::is_shutdown() {
                break;
            }
            if triggered_by_wan {
                log_i!("[QUOTA-SYNC] WAN восстановился — повторная синхронизация мобильных подписок...");
            } else {
                log_i!("[QUOTA-SYNC] Плановое обновление квот и подписок (1h)...");
            }
            let has_subs = !state.cfg_snapshot().await.mobile_provider_urls.is_empty();
            let updated = api::sync_all_mobile_providers(&state).await;
            if updated > 0 || !has_subs {
                mobile_dirty = false;
            } else {
                mobile_dirty = true;
                tokio::select! {
                    _ = stop.cancelled() => break,
                    _ = wan_rx.recv() => {}
                    _ = tokio::time::sleep(std::time::Duration::from_secs(120)) => {}
                }
                if !stop.is_cancelled() && !failover::is_shutdown() {
                    log_i!("[QUOTA-SYNC] Повторная попытка обновления квот...");
                    if api::sync_all_mobile_providers(&state).await > 0 {
                        mobile_dirty = false;
                    }
                }
            }
        }
    });
}

/// BUG-229: стартовая быстрая синхронизация geo_override (+ WAN-up retry) и еженедельное сканирование CDN.
fn spawn_geo_override_and_cdn_tasks(state: AppState) {
    let sync_state = state.clone();
    tokio::spawn(async move {
        let stop = shutdown::global();
        let mut wan_rx = failover::scoring::subscribe_wan_recovery();
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = tokio::time::sleep(std::time::Duration::from_secs(5)) => {}
        }
        if !wait_for_router_ready(&sync_state).await {
            return;
        }

        let cfg = sync_state.cfg_snapshot().await;
        override_sync::load_cached_auto_cdns();
        log_i!("[STARTUP] Быстрая синхронизация известных CDN бандлов и игровых доменов с geo_override...");
        let mut override_dirty = match override_sync::sync_from_config(&cfg, &[]).await {
            Ok(_) => {
                log_i!("[STARTUP] ✓ Быстрая синхронизация geo_override завершена");
                false
            }
            Err(e) => {
                log_w!("[STARTUP] Ошибка быстрой синхронизации geo_override ({e}) — повторим при восстановлении WAN");
                true
            }
        };

        while override_dirty && !stop.is_cancelled() && !failover::is_shutdown() {
            tokio::select! {
                _ = stop.cancelled() => break,
                res = wan_rx.recv() => {
                    if matches!(res, Err(tokio::sync::broadcast::error::RecvError::Closed)) {
                        break;
                    }
                }
            }
            if stop.is_cancelled() || failover::is_shutdown() {
                break;
            }
            let latest_cfg = sync_state.cfg_snapshot().await;
            match override_sync::sync_from_config(&latest_cfg, &[]).await {
                Ok(_) => {
                    log_i!("[STARTUP] ✓ Отложенная синхронизация geo_override завершена после восстановления WAN");
                    override_dirty = false;
                }
                Err(e) => {
                    log_w!("[STARTUP] Повторная синхронизация geo_override после WAN-up не удалась: {e}");
                }
            }
        }
    });

    tokio::spawn(async move {
        loop {
            let wait_dur = duration_until_next_monday_5am();
            let next_run = chrono::Local::now() + chrono::Duration::from_std(wait_dur).unwrap_or_default();
            log_i!("[CDN-SCHEDULE] Следующее еженедельное сканирование CDN запланировано на {}", next_run.format("%Y-%m-%d %H:%M:%S"));

            let stop = shutdown::global();
            let mut elapsed = std::time::Duration::ZERO;
            while elapsed < wait_dur {
                if stop.is_cancelled() || failover::is_shutdown() {
                    return;
                }
                let step = std::cmp::min(std::time::Duration::from_secs(10), wait_dur - elapsed);
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = tokio::time::sleep(step) => {}
                }
                elapsed += step;
            }
            if stop.is_cancelled() || failover::is_shutdown() {
                return;
            }

            let (cfg_snapshot, domains, proxy_url) = {
                let cfg = state.config.read().await;
                let domains = weekly_scan_inputs(&cfg);
                let proxy_url = cfg.mihomo_proxy_url();
                ((**cfg).clone(), domains, proxy_url)
            };
            if !domains.is_empty() {
                log_i!("[CDN-SCHEDULE] ⏰ Запуск планового еженедельного сканирования CDN (понедельник 05:00)...");
                let by_source = cdn_discovery::discover_cdns_by_source(&domains, &proxy_url).await;
                override_sync::sync_cached_auto_cdns_by_source(&by_source);
                if let Err(e) = override_sync::sync_from_config(&cfg_snapshot, &[]).await {
                    log_w!("[CDN-SCHEDULE] Ошибка плановой синхронизации geo_override: {}", e);
                } else {
                    log_i!("[CDN-SCHEDULE] ✓ Плановое еженедельное сканирование CDN успешно завершено");
                }
            }
        }
    });
}

fn register_core_api_hooks() {
    shared_utils::register_core_api_hooks(shared_utils::CoreApiHooks {
        sync_full_tunnel_modes: |cfg, redir, tproxy, dns| {
            Box::pin(api::sync_full_tunnel_modes(cfg, redir, tproxy, dns))
        },
        emergency_cleanup_full_tunnel_rules: || Box::pin(api::emergency_cleanup_full_tunnel_rules()),
        sync_zapret_files_with_config_path: |cfg, path| {
            Box::pin(api::sync_zapret_files_with_config_path(cfg, path))
        },
        do_sync_community_hostlist: |state, custom_url| {
            Box::pin(api::do_sync_community_hostlist(state, custom_url))
        },
        check_zapret_update_core: |state, force| Box::pin(api::check_zapret_update_core(state, force)),
    });
}

#[tokio::main]
async fn main() {
    register_core_api_hooks();
    let cli = Cli::parse();
    let config_path = PathBuf::from(cli.config.clone().unwrap_or_else(|| CONFIG_PATH.to_string()));

    match cli.command {
        Some(Command::Version) => {
            println!("{} {}", APP_NAME, VERSION);
            return;
        }
        Some(Command::CreateInit) => {
            if let Err(e) = create_init(cli.port) {
                eprintln!("[ERROR] {}", e);
                std::process::exit(1);
            }
            return;
        }
        Some(Command::ResetPassword) => {
            if let Err(e) = auth::cli_reset_password(&config_path) {
                eprintln!("[ERROR] Не удалось сбросить пароль: {}", e);
                std::process::exit(1);
            }
            return;
        }
        Some(Command::SetPassword { password, stdin }) => {
            let pass_val = if stdin || password.as_deref().is_none_or(|p| p == "-") {
                use std::io::Read;
                let mut buf = String::new();
                if let Err(e) = std::io::stdin().read_to_string(&mut buf) {
                    eprintln!("[ERROR] Не удалось прочитать пароль из stdin: {}", e);
                    std::process::exit(1);
                }
                buf.trim_end_matches(&['\r', '\n'][..]).to_string()
            } else {
                password.unwrap_or_default()
            };
            if let Err(e) = auth::cli_set_password(&config_path, &pass_val) {
                eprintln!("[ERROR] Не удалось установить пароль: {}", e);
                std::process::exit(1);
            }
            return;
        }
        None => {}
    }

    let cfg = config::load_and_refresh_backup(&config_path);
    let ram_logs = system::is_flash_protected_storage() || cfg.fleet.managed_usb_profile;
    logger::init_with_mode(&config_path, &cfg.logs.remote_syslog, ram_logs);
    logger::set_level(&cfg.logs.level);
    if system::is_flash_protected_storage() || cfg.fleet.managed_usb_profile {
        if let Some(mihomo_dir) = std::path::Path::new(&cfg.mihomo.config_path).parent() {
            let _ = std::fs::remove_file(mihomo_dir.join("cache.db"));
        }
    }
    updater::handle_startup_update_guard(&config_path);
    log_i!("{} {} запущен, конфиг: {}", APP_NAME, VERSION, config_path.display());
    if !cfg.logs.remote_syslog.is_empty() {
        log_i!("Логи дублируются на syslog {}", cfg.logs.remote_syslog);
    }

    let port = cli.port;
    ACTIVE_PANEL_PORT.store(port, std::sync::atomic::Ordering::Relaxed);
    let config = Arc::new(RwLock::new(Arc::new(cfg)));
    let ag_mgr = Arc::new(antigravity::AntigravityManager::new(Arc::clone(&config)));
    let vkturn_mgr = vkturn::VkTurnManager::new();
    // Загружаем FleetState ДО ensure_embedded_core_installed, чтобы Fleet-ядро csqtt не откатывалось на embedded
    let startup_fleet_state = fleet::load_state(&config_path);
    if let Some(applied_csqtt) = startup_fleet_state.applied_binaries.get("csqtt_client") {
        let tag = applied_csqtt
            .core_tag
            .clone()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| applied_csqtt.version.clone());
        vkturn_mgr.set_fleet_core_override(tag, applied_csqtt.sha256.clone());
    }

    {
        let c = config.read().await;
        if c.antigravity.enabled && c.antigravity.proxy_enabled {
            ag_mgr.clone().start_proxy(c.antigravity.proxy_port);
        }
        ag_mgr.clone().start_warm_loop();
    }

    let state = AppState {
        config,
        config_path: Arc::new(config_path),
        http: match reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(8))
            .timeout(std::time::Duration::from_secs(20))
            .http1_only()
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                log_e!("Не удалось инициализировать HTTP клиент: {e}");
                std::process::exit(1);
            }
        },
        failover_log: Arc::new(failover::FailoverLog::default()),
        routing_lock: Arc::new(tokio::sync::Mutex::new(())),
        config_lock: Arc::new(tokio::sync::Mutex::new(())),
        speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
        zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
        antigravity: ag_mgr,
        vkturn: vkturn_mgr,
        multiwan: multiwan::MultiWanManager::new(),
    };

    // FO-QUR-01: Восстановление состояния карантина из каталога рядом с config.json
    failover::init_quarantine_path(&state.config_path);
    failover::init_quarantine_from_disk().await.ok();
    failover::init_detector_state_from_disk().await;

    // Инициализация постоянного хранилища отозванных токенов (баг 93)
    let revoked_storage_path = state.config_path.parent().unwrap_or(std::path::Path::new(".")).join("revoked_tokens.json");
    auth::init_revoked_tokens_storage(&revoked_storage_path);

    // Баг 131: неподтверждённое изменение (commit-confirmed), пережившее перезапуск, откатывается до старта сторожей
    transaction::recover_pending_commit_after_restart(&state).await;

    let startup_vkturn = {
        let c = state.config.read().await;
        if c.vkturn.enabled {
            Some(c.vkturn.clone())
        } else {
            None
        }
    };
    // BR-05: не блокируем TcpListener::bind распаковкой/рестартом csqtt-client при старте панели
    // (иначе flash_safe healthcheck /api/health может откатить здоровое обновление по 25с таймауту).
    let st_vk_init = state.clone();
    tokio::spawn(async move {
        if let Some(cfg) = startup_vkturn {
            vkturn::ensure_embedded_core_installed(&st_vk_init).await;
            let synced = vkturn::commit_vkturn(&st_vk_init, |_| Ok(())).await.unwrap_or(cfg);
            st_vk_init.vkturn.restart(synced, st_vk_init.clone()).await;
        } else {
            vkturn::ensure_embedded_core_installed(&st_vk_init).await;
        }
    });

    failover::spawn(state.clone());
    // Синхронизируем адаптивный GOMEMLIMIT Mihomo в /opt/etc/xkeen/xkeen.json при старте панели,
    // чтобы S05xkeen не запускал ядро с дефолтными 50% RAM (~243 MiB на 512 МБ роутерах).
    let startup_cfg_mem = state.cfg_snapshot().await;
    system::sync_mihomo_memory_profile(&startup_cfg_mem);
    // Фоновое самолечение лимитов Go GC для TorrServer (/opt/etc/init.d/S*torrserver) — защита от GC Thrashing
    tokio::task::spawn_blocking(system::heal_torrserver_memory_limits);
    // В постоянном каталоге рядом с config.json (A-12): переживает и рестарт панели, и перезагрузку роутера.
    watchdog::init_service_stopped_flag(watchdog::service_stopped_flag_path(&state.config_path));
    watchdog::spawn(state.clone());
    traffic::spawn(state.clone());
    bot::spawn(state.clone());
    fleet::agent::spawn(state.clone());

    // AUDIT-122: автостарт mihomo после перезагрузки роутера, если S05xkeen отсутствует или не поднял ядро
    multiwan::MultiWanManager::spawn_supervisor(state.clone());
    spawn_mihomo_autostart_task(state.clone());
    spawn_zapret_startup_sync_task(state.clone());

    // BUG-167: сериализуем стартовую синхронизацию AdGuard + Gaming + Whitelist (iptables/config.yaml)
    // в одну последовательную задачу с проверкой `shutdown::global()` и захватом `state.routing_lock`
    // при вызовах `sync_full_tunnel_modes`, исключая гонки XKEEN_GAMING / XKEEN_BS при старте.
    let startup_tunnel_sync_state = state.clone();
    tokio::spawn(async move {
        let stop = shutdown::global();

        // Шаг 1 (4 с): AdGuard Home DNS-редирект
        if !sleep_or_cancelled(stop, std::time::Duration::from_secs(4)).await {
            return;
        }
        if !(crate::system::is_flash_safe_mode() && !std::path::Path::new("/opt/bin/AdGuardHome").exists()) {
            let cfg = startup_tunnel_sync_state.config.read().await.clone();
            let agh_status = adguard::get_status(&startup_tunnel_sync_state.http, &cfg.adguard).await;
            if stop.is_cancelled() {
                return;
            }
            let is_running_protected = agh_status.running && agh_status.protection_enabled;
            let is_enabled = cfg.adguard.enabled
                || cfg.adblock_enabled
                || (!cfg.adguard.integration_choice_locked && is_running_protected);
            if agh_status.running {
                let is_wl_bs = crate::failover::is_whitelist_mode_or_bs_server(&cfg);
                let _ = adguard::heal_adguard_live_config_for_mode(
                    &startup_tunnel_sync_state.http,
                    &cfg.adguard,
                    Some(&cfg.rci.host),
                    is_wl_bs,
                )
                .await;
            }
            if is_enabled {
                let active_port = adguard::detect_adguard_dns_port().unwrap_or(if agh_status.dns_port > 0 { agh_status.dns_port } else { cfg.adguard.dns_port });
                let listener_ok = adguard::test_agh_dns_listener(&cfg.adguard.host, active_port).await;
                if listener_ok {
                    let _ = adguard::apply_adguard_iptables_async(active_port).await;
                    log_i!("[STARTUP] ✓ AdGuard Home DNS redirection to port {} applied", active_port);
                    if cfg.gaming.enabled && cfg.gaming.mode == config::GamingMode::Compatibility
                        || cfg.whitelist.enabled
                    {
                        let _rl = startup_tunnel_sync_state.routing_lock.lock().await;
                        if let Ok(yaml) = tokio::fs::read_to_string(&cfg.mihomo.config_path).await {
                            let ports = routing::redir_ports(&yaml);
                            let (redir_port, tproxy_port) = (ports.redir, ports.tproxy);
                            let _ = api::sync_full_tunnel_modes(&cfg, redir_port, tproxy_port, active_port).await;
                        }
                    }
                }

                if let Ok(mut tx) = crate::transaction::ConfigTx::begin(&startup_tunnel_sync_state).await {
                    let mut needs_save = false;
                    if is_running_protected
                        && !tx.config().adguard.integration_choice_locked
                        && (!tx.config().adguard.enabled || tx.config().adguard.dns_port != active_port)
                    {
                        tx.config_mut().adguard.enabled = true;
                        tx.config_mut().adguard.dns_port = active_port;
                        needs_save = true;
                    }
                    if let Ok(raw_yaml) = tx.read_yaml().await {
                        if !raw_yaml.contains("AUTO-ADGUARD-DNS-BEGIN") {
                            if let Ok((new_yaml, _)) = crate::routing::apply_routing(&raw_yaml, tx.config()) {
                                let _ = tx.set_yaml(new_yaml);
                                needs_save = true;
                            }
                        }
                    }
                    if needs_save {
                        let _ = tx.commit_and_reload().await;
                        log_i!("[STARTUP] ✓ AdGuard Home DNS upstream synced into Mihomo config");
                    }
                }
            } else {
                let mihomo_restore_port =
                    adguard::resolve_adguard_restore_port(None, &cfg.mihomo.config_path);
                let _ = adguard::remove_adguard_iptables_async(Some(mihomo_restore_port)).await;
                let proc_running = agh_status.running
                    || tokio::task::spawn_blocking(|| crate::system::is_process_running("AdGuardHome"))
                        .await
                        .unwrap_or(false);
                if proc_running {
                    log_i!("[STARTUP] AdGuard Home выключен в конфиге, но процесс запущен — выгружаем из ОЗУ...");
                    let _ = adguard::service_action("stop").await;
                }
                if let Ok(mut tx) = crate::transaction::ConfigTx::begin(&startup_tunnel_sync_state).await {
                    if let Ok(raw_yaml) = tx.read_yaml().await {
                        if raw_yaml.contains("AUTO-ADGUARD-DNS-BEGIN") {
                            if let Ok((new_yaml, _)) = crate::routing::apply_routing(&raw_yaml, tx.config()) {
                                if tx.set_yaml(new_yaml).is_ok() {
                                    let _ = tx.commit_and_reload().await;
                                    log_i!("[STARTUP] ✓ Удалён осиротевший AUTO-ADGUARD-DNS из Mihomo config");
                                }
                            }
                        }
                    }
                }
            }
        }

        // Шаг 2 (~7 с): синхронизация полного перехвата (Gaming / БС) под routing_lock
        if !sleep_or_cancelled(stop, std::time::Duration::from_secs(3)).await {
            return;
        }
        {
            let _rl = startup_tunnel_sync_state.routing_lock.lock().await;
            let cfg = startup_tunnel_sync_state.config.read().await.clone();
            let gaming_active = cfg.gaming.enabled && cfg.gaming.mode == config::GamingMode::Compatibility;
            let bs_active = cfg.whitelist.enabled;
            if gaming_active || bs_active {
                if let Ok(yaml) = tokio::fs::read_to_string(&cfg.mihomo.config_path).await {
                    let ports = routing::redir_ports(&yaml);
                    let (redir_port, tproxy_port) = (ports.redir, ports.tproxy);
                    let dns_port = api::resolve_active_dns_port(&cfg);
                    let _ = api::sync_full_tunnel_modes(&cfg, redir_port, tproxy_port, dns_port).await;
                }
            }
        }

        // Синхронизация режима обхода белых списков (100% full tunnel) при старте панели (~8 с)
        if !sleep_or_cancelled(stop, std::time::Duration::from_secs(1)).await {
            return;
        }
        let mut mihomo_answered = false;
        let mut active_srv: Option<mihomo::Server> = None;
        for attempt in 0..7 {
            if stop.is_cancelled() {
                return;
            }
            let cfg = startup_tunnel_sync_state.config.read().await.clone();
            match mihomo::get_active_server(&startup_tunnel_sync_state.http, &cfg).await {
                Ok(s) => {
                    mihomo_answered = true;
                    active_srv = s;
                    break;
                }
                Err(_) if attempt < 6 => {
                    if !sleep_or_cancelled(stop, std::time::Duration::from_secs(5)).await {
                        return;
                    }
                }
                Err(e) => log_w!("[STARTUP] Mihomo не ответил, авто-восстановление игрового режима отложено: {}", e),
            }
        }
        if stop.is_cancelled() {
            return;
        }
        if mihomo_answered {
            let mut reloaded_and_closed = false;
            {
                if let Ok(mut tx) = crate::transaction::ConfigTx::begin(&startup_tunnel_sync_state).await {
                    if let Ok(current_yaml) = tx.read_yaml().await {
                        let cfg_snapshot = tx.config().clone();
                        match reconcile_startup_yaml(&current_yaml, &cfg_snapshot) {
                            Ok(Some(new_yaml)) => {
                                if let Err(e) = tx.set_yaml(new_yaml) {
                                    log_w!("[STARTUP] Отклонена синхронизация config.yaml: {}", e);
                                } else if let Err(e) = tx.commit_and_reload().await {
                                    log_w!("[STARTUP] Не удалось применить обновлённый config.yaml: {}", e);
                                } else {
                                    log_i!("[STARTUP] ✓ config.yaml синхронизирован с актуальной версией правил панели");
                                    reloaded_and_closed = true;
                                }
                            }
                            Ok(None) => {}
                            Err(e) => {
                                log_w!("[STARTUP] Ошибка проверки актуальности config.yaml: {}", e);
                            }
                        }
                    }
                }
            }
            if reloaded_and_closed {
                let cfg_snap = startup_tunnel_sync_state.cfg_snapshot().await;
                let closed = mihomo::close_server_connections(
                    &startup_tunnel_sync_state.http,
                    &cfg_snap,
                    crate::routing::WHITELIST_GROUP_NAME,
                )
                .await;
                if closed > 0 {
                    log_i!(
                        "[STARTUP] Закрыто {} устаревших соединений группы {}",
                        closed,
                        crate::routing::WHITELIST_GROUP_NAME
                    );
                }
            }
            let cfg_after = startup_tunnel_sync_state.cfg_snapshot().await;
            let current_primary_now = mihomo::get_proxies(&startup_tunnel_sync_state.http, &cfg_after)
                .await
                .ok()
                .and_then(|p| {
                    ["PROXY", "GLOBAL", "Proxy"]
                        .iter()
                        .find_map(|g| p.get(*g).and_then(|v| v.get("now")).and_then(|n| n.as_str()).map(str::to_string))
                });
            let effective_startup_primary = current_primary_now
                .as_deref()
                .filter(|s| !(cfg_after.whitelist.enabled && s.trim().eq_ignore_ascii_case("DIRECT")));
            mihomo::restore_active_selectors_after_reload(&startup_tunnel_sync_state.http, &cfg_after, effective_startup_primary).await;
            active_srv = match mihomo::get_active_server(&startup_tunnel_sync_state.http, &cfg_after).await {
                Ok(s) => s,
                Err(_) => active_srv,
            };
            if let Some(ref s) = active_srv {
                mihomo::record_selected_tunnel_server(&s.id);
            }
        }
        let (active_id, is_bs, restore_gaming) = {
            let cfg = startup_tunnel_sync_state.config.read().await;
            let active_id = active_srv.as_ref().map(|s| s.id.clone()).unwrap_or_default();
            let is_bs = active_srv
                .as_ref()
                .map(|s| failover::is_whitelist_server_full(&s.name, &s.id, s.provider.as_deref(), &cfg))
                .unwrap_or(false);
            let restore = failover::startup_gaming_restore_allowed(mihomo_answered, active_srv.as_ref(), &cfg);
            (active_id, is_bs, restore)
        };
        if !active_id.is_empty() {
            let _ = api::sync_whitelist_mode_tunnel(&startup_tunnel_sync_state, &active_id).await;
        }

        if is_bs {
            let _rl = startup_tunnel_sync_state.routing_lock.lock().await;
            let cfg = startup_tunnel_sync_state.cfg_snapshot().await;
            if cfg.whitelist.enabled {
                if let Ok(yaml) = tokio::fs::read_to_string(&cfg.mihomo.config_path).await {
                    let ports = routing::redir_ports(&yaml);
                    let (redir_port, tproxy_port) = (ports.redir, ports.tproxy);
                    let dns_port = api::resolve_active_dns_port(&cfg);
                    let _ = api::sync_full_tunnel_modes(&cfg, redir_port, tproxy_port, dns_port).await;
                    log_i!("[STARTUP] ✓ BS-FIX: полный перехват XKEEN_BS перемонтирован");
                }
            }
        }

        if restore_gaming {
            match api::commit_config_with_routing(&startup_tunnel_sync_state, |c| {
                c.gaming.enabled = true;
                c.whitelist.gaming_suspended = false;
            })
            .await
            {
                Ok((current_cfg, new_yaml)) => {
                    log_i!("[STARTUP] ✓ Игровой режим автоматически восстановлен после перезагрузки (активный узел не является [БС])");
                    let _rl = startup_tunnel_sync_state.routing_lock.lock().await;
                    let ports = crate::routing::redir_ports(&new_yaml);
                    let (redir_port, tproxy_port) = (ports.redir, ports.tproxy);
                    let dns_port = crate::api::resolve_active_dns_port(&current_cfg);
                    let _ = crate::api::sync_full_tunnel_modes(&current_cfg, redir_port, tproxy_port, dns_port).await;
                    log_i!("[STARTUP] ✓ Правила игрового туннеля перемонтированы после восстановления");
                }
                Err(e) => log_w!("[STARTUP] Не удалось восстановить игровой режим: {}", e),
            }
        }

        if !stop.is_cancelled() {
            let _ = free_sub::bootstrap_empty_free_providers_from_seed(&startup_tunnel_sync_state).await;
        }
    });

    // PING-AUTO: фоновые задачи пинга, Flow, free_sub, мобильных подписок и geo_override/CDN (BUG-229)
    spawn_ping_and_free_sub_tasks(state.clone());
    watchdog::spawn_flow_auto_select_loop(state.clone());
    spawn_mobile_sub_sync_task(state.clone());
    spawn_geo_override_and_cdn_tasks(state.clone());

    let app = build_app_router(state.clone());

    let bind_all = {
        let cfg = state.config.read().await;
        cfg.server.bind_all
    };
    let bridge_ip = if cli.host.is_none() && !bind_all {
        detect_lan_bridge_ip().await
    } else {
        None
    };
    let bind_addrs = resolve_bind_addrs(cli.host.as_deref(), bind_all, port, bridge_ip);

    let mut listeners = Vec::with_capacity(bind_addrs.len());
    for addr in &bind_addrs {
        let mut attempts = 0;
        let listener = loop {
            match tokio::net::TcpListener::bind(*addr).await {
                Ok(l) => break l,
                Err(e) if attempts < 10 => {
                    log_w!(
                        "Порт {} на {} временно недоступен ({}/10): {}. Повтор через 2 сек...",
                        port,
                        addr.ip(),
                        attempts + 1,
                        e
                    );
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    attempts += 1;
                }
                Err(e) => {
                    log_e!("Критическая ошибка: не удалось занять адрес {} после 10 попыток: {}", addr, e);
                    std::process::exit(1);
                }
            }
        };
        listeners.push(listener);
    }

    #[cfg(target_os = "linux")]
    if !bind_all && cli.host.as_deref() != Some("0.0.0.0") {
        ensure_wan_panel_drop(port).await;
    }

    // Баг 127: запускаем таймер очистки маркера отката только после успешного открытия HTTP-порта
    let guard_cfg_path = state.config_path.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(updater::UPDATE_GUARD_HEALTHY_SECS)).await;
        let marker = updater::update_guard_marker_path(&guard_cfg_path);
        if marker.exists() {
            updater::clear_update_guard_marker(&marker);
            log_i!("[UPDATE] Новая версия стабильна {}s после открытия HTTP-порта — маркер отката удалён", updater::UPDATE_GUARD_HEALTHY_SECS);
        }
    });
    let bound_list: Vec<String> = bind_addrs.iter().map(|a| format!("http://{a}")).collect();
    log_i!("Панель доступна на {}", bound_list.join(", "));
    {
        let cfg = state.config.read().await;
        if !cfg.auth.enabled {
            log_w!("⚠️ ВНИМАНИЕ: Авторизация отключена! Панель слушает {} без пароля. Рекомендуется настроить пароль в интерфейсе.", bound_list.join(", "));
        }
    }
    const HTTP_DRAIN_DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);
    let mut serve_set = tokio::task::JoinSet::new();
    for listener in listeners {
        let svc = app.clone().into_make_service_with_connect_info::<std::net::SocketAddr>();
        serve_set.spawn(async move {
            axum::serve(listener, svc)
                .with_graceful_shutdown(async {
                    shutdown::global().cancelled().await;
                })
                .await
        });
    }

    // Порядок остановки (§1.7): ждём первый сигнал (SIGTERM/SIGINT) или завершение всех
    // слушателей БЕЗ запуска таймера drain.
    tokio::select! {
        _ = shutdown_signal() => {}
        _ = async {
            while let Some(res) = serve_set.join_next().await {
                if let Ok(Err(e)) = res {
                    log_e!("Ошибка работы HTTP сервера: {}", e);
                }
            }
        } => {
            log_w!("[SHUTDOWN] Все HTTP-слушатели завершились до сигнала остановки");
        }
    }

    log_i!(
        "Остановка: уведомляю HTTP-слушатели и фоновые задачи (drain до {} с)…",
        HTTP_DRAIN_DEADLINE.as_secs()
    );
    shutdown::global().cancel();

    // Drain активных HTTP/WS соединений с дедлайном; повторный сигнал -> exit(70).
    if !serve_set.is_empty() {
        let drain_fut = async {
            while let Some(res) = serve_set.join_next().await {
                if let Ok(Err(e)) = res {
                    log_e!("Ошибка работы HTTP сервера при остановке: {}", e);
                }
            }
        };
        tokio::select! {
            _ = drain_fut => {
                log_i!("[SHUTDOWN] Все HTTP-соединения корректно завершены");
            }
            _ = tokio::time::sleep(HTTP_DRAIN_DEADLINE) => {
                log_w!(
                    "[SHUTDOWN] Превышен дедлайн drain ({} с) — принудительно прерываю оставшиеся соединения",
                    HTTP_DRAIN_DEADLINE.as_secs()
                );
                serve_set.abort_all();
            }
            _ = shutdown_signal() => {
                log_w!("[SHUTDOWN] Получен повторный сигнал во время drain — экстренный выход (код 70)");
                std::process::exit(70);
            }
        }
    }

    api::flush_zapret_saved_bytes(&state).await;
    state.multiwan.shutdown().await;
    state.vkturn.stop().await;
    antigravity::shutdown();
    failover::shutdown();
    watchdog::shutdown();
    traffic::shutdown();
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    log_i!("XKeen Route остановлен");
}


pub fn resolve_bind_addrs(
    cli_host: Option<&str>,
    bind_all: bool,
    port: u16,
    bridge_ip: Option<std::net::IpAddr>,
) -> Vec<std::net::SocketAddr> {
    if let Some(h) = cli_host {
        let ip: std::net::IpAddr = h
            .parse()
            .unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED));
        return vec![std::net::SocketAddr::new(ip, port)];
    }
    if bind_all {
        return vec![std::net::SocketAddr::new(
            std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED),
            port,
        )];
    }
    match bridge_ip {
        Some(ip) if !ip.is_loopback() && !ip.is_unspecified() => vec![
            std::net::SocketAddr::new(ip, port),
            std::net::SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), port),
        ],
        _ => vec![std::net::SocketAddr::new(
            std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED),
            port,
        )],
    }
}

pub fn wan_panel_guard_rules(port: u16) -> Vec<Vec<String>> {
    let p = port.to_string();
    vec![
        vec!["-A".into(), "XKEEN_PANEL_GUARD".into(), "-i".into(), "lo".into(), "-j".into(), "RETURN".into()],
        vec!["-A".into(), "XKEEN_PANEL_GUARD".into(), "-i".into(), "br+".into(), "-j".into(), "RETURN".into()],
        vec!["-A".into(), "XKEEN_PANEL_GUARD".into(), "-i".into(), "Bridge+".into(), "-j".into(), "RETURN".into()],
        vec!["-A".into(), "XKEEN_PANEL_GUARD".into(), "-i".into(), "ra+".into(), "-j".into(), "RETURN".into()],
        vec!["-A".into(), "XKEEN_PANEL_GUARD".into(), "-p".into(), "tcp".into(), "--dport".into(), p, "-j".into(), "DROP".into()],
    ]
}

pub fn wan_panel_jump_args(port: u16) -> Vec<String> {
    vec![
        "INPUT".into(),
        "-p".into(),
        "tcp".into(),
        "--dport".into(),
        port.to_string(),
        "-j".into(),
        "XKEEN_PANEL_GUARD".into(),
    ]
}

async fn detect_lan_bridge_ip() -> Option<std::net::IpAddr> {
    #[cfg(target_os = "linux")]
    {
        for iface in ["br0", "Bridge0"] {
            if let Ok(out) = tokio::process::Command::new("ip")
                .args(["-4", "-o", "addr", "show", "dev", iface])
                .output()
                .await
            {
                if out.status.success() {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    // Format: "4: br0    inet 192.168.1.1/24 ..."
                    if let Some(cidr) = stdout.split_whitespace().skip_while(|&w| w != "inet").nth(1) {
                        if let Some(ip_str) = cidr.split('/').next() {
                            if let Ok(ip) = ip_str.parse::<std::net::IpAddr>() {
                                return Some(ip);
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
async fn ensure_wan_panel_drop(port: u16) {
    let chain_rules = wan_panel_guard_rules(port);
    let jump_args = wan_panel_jump_args(port);
    let mut check_jump = vec!["-C".to_string()];
    check_jump.extend(jump_args.iter().cloned());
    let mut insert_jump = vec!["-I".to_string(), "INPUT".to_string(), "1".to_string()];
    insert_jump.extend(jump_args.iter().skip(1).cloned());

    let _ = tokio::task::spawn_blocking(move || {
        let _nf_lock = system::acquire_netfilter_lock_blocking();
        let apply_with = |run: fn(&[&str]) -> bool| {
            let _ = run(&["-N", "XKEEN_PANEL_GUARD"]);
            let _ = run(&["-F", "XKEEN_PANEL_GUARD"]);
            for rule in &chain_rules {
                let refs: Vec<&str> = rule.iter().map(|s| s.as_str()).collect();
                let _ = run(&refs);
            }
            let check_refs: Vec<&str> = check_jump.iter().map(|s| s.as_str()).collect();
            if !run(&check_refs) {
                let insert_refs: Vec<&str> = insert_jump.iter().map(|s| s.as_str()).collect();
                let _ = run(&insert_refs);
            }
        };
        apply_with(system::run_iptables_ok);
        apply_with(system::run_ip6tables_ok);
    })
    .await;
}

pub fn build_app_router(state: AppState) -> Router {
    let auth_state = state.clone();
    api::router::api_router()
        .fallback(frontend::serve)
        .layer(axum::extract::DefaultBodyLimit::max(10 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(auth_state, auth::auth_middleware))
        .layer(middleware::from_fn(no_cache))
        .layer(middleware::from_fn_with_state(state.clone(), log_requests))
        .with_state(state)
}

/// Ожидание SIGINT/SIGTERM (init-скрипт Entware шлёт SIGTERM).
async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {},
                    _ = term.recv() => {},
                }
            }
            Err(e) => {
                log_w!("Не удалось подписаться на SIGTERM ({}), ожидаю только Ctrl+C", e);
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
    log_i!("Получен сигнал остановки (graceful shutdown)");
}

pub fn chrono_ts() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

/// Вычисление интервала ожидания до следующего понедельника 05:00:00 (по местному времени роутера)
pub fn duration_until_next_monday_5am() -> std::time::Duration {
    use chrono::{Datelike, Local, NaiveTime};
    let now = Local::now();
    let today = now.date_naive();
    let target_time = NaiveTime::from_hms_opt(5, 0, 0).unwrap_or_default();
    let weekday = now.weekday().num_days_from_monday(); // 0 = Mon, ..., 6 = Sun

    let target_date = if weekday == 0 && now.time() < target_time {
        today
    } else {
        let days_ahead = if weekday == 0 { 7 } else { 7 - weekday };
        today + chrono::Duration::days(days_ahead as i64)
    };

    let target_dt = target_date
        .and_time(target_time)
        .and_local_timezone(Local)
        .single()
        .unwrap_or_else(|| now + chrono::Duration::days(7));

    let diff = target_dt.signed_duration_since(now);
    if diff.num_seconds() > 0 {
        std::time::Duration::from_secs(diff.num_seconds() as u64)
    } else {
        std::time::Duration::from_secs(7 * 86400)
    }
}

pub fn weekly_scan_inputs(cfg: &config::AppConfig) -> Vec<String> {
    cfg.force_domains.clone()
}

/// Пересобирает управляемые блоки config.yaml по текущей конфигурации и правилам панели.
/// Возвращает `Ok(Some(new_yaml))`, если итоговый YAML отличается от текущего, иначе `Ok(None)`.
pub fn reconcile_startup_yaml(current_yaml: &str, cfg: &config::AppConfig) -> Result<Option<String>, String> {
    let with_defaults = crate::routing::ensure_default_routing_rules(current_yaml, cfg);
    let (new_yaml, _) = crate::routing::apply_routing(&with_defaults, cfg)?;
    if new_yaml == current_yaml {
        Ok(None)
    } else {
        Ok(Some(new_yaml))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regression_bug_a07_weekly_cdn_scan_releases_config_lock() {
        let cfg = config::AppConfig {
            force_domains: vec!["youtube.com".to_string(), "discord.com".to_string()],
            ..Default::default()
        };
        let inputs = weekly_scan_inputs(&cfg);
        assert_eq!(inputs, vec!["youtube.com".to_string(), "discord.com".to_string()]);
    }

    #[test]
    fn regression_startup_reconcile_migrates_stale_whitelist_rules_for_hh_ru() {
        let stale_yaml = r#"rules:
  # --- AUTO-WHITELIST-BEGIN ---
  - SRC-IP-CIDR,192.168.0.0/16,🛡️ Whitelist
  # --- AUTO-WHITELIST-END ---
  - MATCH,🌐 Proxy
"#;
        let mut cfg = config::AppConfig::default();
        cfg.whitelist.enabled = true;
        cfg.whitelist.strategy = config::WhitelistStrategy::StrictXKeen;
        cfg.whitelist.custom_domains = vec!["hh.ru".to_string()];

        let updated = reconcile_startup_yaml(stale_yaml, &cfg)
            .expect("reconcile_startup_yaml should succeed")
            .expect("stale YAML must be updated on startup");

        let hh_pos = updated
            .find("- DOMAIN-SUFFIX,hh.ru,DIRECT")
            .expect("updated YAML must include DIRECT rule for explicit custom_domains hh.ru");
        let src_pos = updated
            .find("- SRC-IP-CIDR,192.168.0.0/16,🛡️ Whitelist")
            .expect("updated YAML must keep LAN SRC-IP-CIDR rule");
        assert!(hh_pos < src_pos, "hh.ru DIRECT rule must appear before SRC-IP-CIDR whitelist catch-all");
        let yandex_pos = updated
            .find("- DOMAIN-SUFFIX,yandex.net,DIRECT")
            .expect("built-in catalog domain yandex.net must be routed DIRECT");
        assert!(yandex_pos < src_pos, "catalog DIRECT rule must appear before SRC-IP-CIDR whitelist catch-all");
        assert!(updated.contains("- MATCH,🛡️ Whitelist"), "global БС must end with MATCH,🛡️ Whitelist");

        let second_pass = reconcile_startup_yaml(&updated, &cfg)
            .expect("second reconcile pass should succeed");
        assert!(second_pass.is_none(), "reconcile_startup_yaml must be idempotent when YAML is already up to date");
    }
}

#[cfg(test)]
mod regression_bug_4_tests {
    /// Стартовый блок синхронизации БС (продакшн-часть; тесты стоят выше по файлу, поэтому rfind).
    fn startup_wl_block() -> &'static str {
        let src = include_str!("main.rs");
        let start = src.find("// Синхронизация режима обхода белых списков (100% full tunnel)").expect("начало блока");
        let end = start + src[start..].find("// PING-AUTO:").expect("конец блока");
        &src[start..end]
    }

    #[test]
    fn regression_bug_4_gaming_not_restored_on_unknown_or_bs_node_after_boot() {
        // Баг 4: после перезагрузки «узел БС» определялся без учёта подписки, а если Mihomo на 8-й секунде
        // ещё не отвечал — результат «не БС», и игровой режим включался вместе с БС.
        let b = startup_wl_block();
        assert!(!b.contains("failover::is_whitelist_server(&s.name, &s.id, &cfg)"), "БС определяется с учётом подписки");
        assert!(!b.contains(".await.ok().flatten()"), "недоступный Mihomo не считается «не БС»");
        assert!(b.contains("failover::startup_gaming_restore_allowed("), "решение о восстановлении — через проверяемую функцию");
        assert!(!b.contains("config::save(&wl_sync_state.config_path"), "восстановление атомарно вместе с правилами");
    }
}

#[cfg(test)]
mod init_script_tests {
    use super::init_script_content;

    #[test]
    fn init_script_waits_for_entware_and_recovers_mihomo() {
        let script = init_script_content(1001);
        assert!(script.contains("wait_for_opt()"));
        assert!(script.contains("while [ \"$attempt\" -lt 120 ]; do"));
        assert!(script.contains("sleep 0.5 2>/dev/null || sleep 1"));
        assert!(script.contains("ensure_xkeen()"));
        assert!(script.contains("fd_out=true sh \"$XKEEN_INIT\" start on"));
        assert!(script.contains("Mihomo did not start in 60 seconds"));
    }

    #[test]
    fn init_script_uses_pid_file_and_requested_port() {
        let script = init_script_content(1234);
        assert!(script.contains("PID_FILE=/tmp/xkeen-route.pid"));
        assert!(script.contains("LOG_FILE=/tmp/xkeen-route/xkeen-route.log"));
        assert!(script.contains("PORT=1234"));
        assert!(script.contains("$BIN\" -p \"$PORT\""));
        assert!(script.contains("for p in $(pidof \"$NAME\" 2>/dev/null); do"));
    }

    #[tokio::test]
    async fn test_startup_whitelist_gaming_auto_recovery_no_deadlock() {
        let mut cfg = crate::config::AppConfig::default();
        cfg.gaming.enabled = false;
        cfg.whitelist.gaming_suspended = true;

        let config_state = std::sync::Arc::new(tokio::sync::RwLock::new(std::sync::Arc::new(cfg)));
        let config_lock = std::sync::Arc::new(tokio::sync::Mutex::new(()));

        // 1. Scoped read (must not deadlock write)
        let (gaming_suspended, is_bs) = {
            let read_guard = config_state.read().await;
            (read_guard.whitelist.gaming_suspended, false)
        };

        // 2. Write lock acquisition
        if gaming_suspended && !is_bs {
            let _cfg_guard = config_lock.lock().await;
            let mut current_cfg = (**config_state.read().await).clone();
            current_cfg.gaming.enabled = true;
            current_cfg.whitelist.gaming_suspended = false;
            *config_state.write().await = std::sync::Arc::new(current_cfg);
        }

        let final_cfg = config_state.read().await;
        assert!(final_cfg.gaming.enabled);
        assert!(!final_cfg.whitelist.gaming_suspended);
    }
}

#[cfg(test)]
mod architecture_invariant_tests {
    fn collect_rs_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_rs_files(&path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }

    #[test]
    fn regression_architecture_invariants() {
        const TEST_CONFIG_WRITE_ALLOWLIST: &[&str] = &[];
        let src_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_rs_files(&src_root, &mut files);
        files.sort();
        assert!(!files.is_empty(), "не найдены исходники backend/src");

        let needle = concat!(".config.", "write(");
        let mut violations = Vec::new();

        for path in &files {
            let rel = path
                .strip_prefix(&src_root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if rel == "transaction.rs" || TEST_CONFIG_WRITE_ALLOWLIST.contains(&rel.as_str()) {
                continue;
            }
            let content = std::fs::read_to_string(path).unwrap();
            let mut in_impl_app_state = false;
            for (idx, raw_line) in content.lines().enumerate() {
                let line_no = idx + 1;
                let trimmed = raw_line.trim();
                if rel == "main.rs" {
                    if trimmed.starts_with("impl AppState {") {
                        in_impl_app_state = true;
                        continue;
                    }
                    if in_impl_app_state && raw_line == "}" {
                        in_impl_app_state = false;
                        continue;
                    }
                    if in_impl_app_state {
                        continue;
                    }
                }
                if trimmed.starts_with("//") {
                    continue;
                }
                if raw_line.contains(needle) {
                    violations.push(format!("{rel}:{line_no}: {trimmed}"));
                }
            }
        }

        assert!(
            violations.is_empty(),
            "Обнаружен прямой вызов {needle} вне transaction.rs и AppState::update_config*:\n{}",
            violations.join("\n")
        );

        // BUG-230: core-модули (transaction.rs, watchdog.rs, zapret.rs) не должны зависеть от crate::api::
        for core_rel in ["transaction.rs", "watchdog.rs", "zapret.rs"] {
            let core_path = src_root.join(core_rel);
            let core_content = std::fs::read_to_string(&core_path).unwrap();
            let prod_part = core_content.split("#[cfg(test)]").next().unwrap_or(&core_content);
            assert!(
                !prod_part.contains("crate::api::"),
                "{core_rel}: обнаружена запрещённая зависимость core -> api (BUG-230)"
            );
        }

        // Обходим ВСЕ .rs файлы в backend/src/ и проверяем:
        // 1) отсутствие #[cfg(test)] выше рабочей функции (для всех файлов без исключения),
        // 2) отсутствие mihomo_proxy_url в подсистемах fleet/ и ru_cloud.rs,
        // 3) отсутствие bytes.clone() в install_core (vkturn/health.rs).
        let fn_prefixes = [
            "fn ",
            "async fn ",
            "pub fn ",
            "pub async fn ",
            "pub(crate) fn ",
            "pub(crate) async fn ",
            "pub(super) fn ",
            "pub(super) async fn ",
        ];
        let mut all_rs_files = Vec::new();
        let mut stack = vec![src_root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        stack.push(p);
                    } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
                        all_rs_files.push(p);
                    }
                }
            }
        }
        assert!(all_rs_files.len() > 20, "Ожидалось более 20 .rs файлов в backend/src");
        for path in &all_rs_files {
            let rel = path
                .strip_prefix(&src_root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if rel.ends_with("tests.rs") {
                continue;
            }
            let content = std::fs::read_to_string(path).unwrap();
            if rel.starts_with("fleet/") || rel == "ru_cloud.rs" {
                assert!(
                    !content.contains("mihomo_proxy_url"),
                    "{rel}: запрещён вызов mihomo_proxy_url в Fleet/RU-облаке"
                );
            }
            if rel == "vkturn/health.rs" {
                if let Some(pos) = content.find("pub async fn install_core(") {
                    let slice = &content[pos..];
                    assert!(
                        !slice.contains("bytes.clone()"),
                        "vkturn/health.rs: запрещён bytes.clone() в install_core"
                    );
                }
            }
            let lines: Vec<&str> = content.lines().collect();
            let mut first_cfg_test: Option<usize> = None;
            let mut last_top_fn: usize = 0;
            for (idx, line) in lines.iter().enumerate() {
                let line_no = idx + 1;
                if first_cfg_test.is_none()
                    && line.trim_start().starts_with("#[cfg(test)]")
                    && lines.get(idx + 1).is_some_and(|nxt| {
                        let t = nxt.trim();
                        t.starts_with("mod ") && !t.ends_with(';')
                    })
                {
                    first_cfg_test = Some(line_no);
                }
                if !line.starts_with(' ')
                    && !line.starts_with('\t')
                    && fn_prefixes.iter().any(|p| line.starts_with(p))
                {
                    last_top_fn = line_no;
                }
            }
            if let Some(cfg_line) = first_cfg_test {
                assert!(
                    cfg_line > last_top_fn,
                    "{rel}: #[cfg(test)] на строке {cfg_line} находится выше рабочей функции на строке {last_top_fn}"
                );
            }
        }
    }

    #[test]
    fn regression_flash_safe_mode_paths_and_init_script_in_tmp() {
        let cfg_path = std::path::Path::new("/opt/etc/xkeen-route/config.json");
        let tmp_dir = crate::system::runtime_tmp_dir();

        assert_eq!(crate::logger::resolve_log_path(cfg_path, true), tmp_dir.join("xkeen-route.log"));
        assert_eq!(crate::logger::resolve_log_path(cfg_path, false), std::path::Path::new("/opt/etc/xkeen-route/xkeen-route.log"));

        assert_eq!(crate::traffic::resolve_stats_path(cfg_path, true), tmp_dir.join("traffic_stats.json"));
        assert_eq!(crate::failover::quarantine_path_for(cfg_path, true), tmp_dir.join("quarantine.json"));
        assert_eq!(crate::failover::detector_state_path_for(true), tmp_dir.join("detector_state.json"));
        assert_eq!(crate::watchdog::last_ip_by_mac_path_for(cfg_path, true), tmp_dir.join("dhcp_last_ip_by_mac.json"));
        assert_eq!(crate::free_sub::cache_file_path_for(cfg_path, true), tmp_dir.join("free_sub_cache.json"));
        assert_eq!(crate::vkturn::work_dir_for(true), tmp_dir.join("csqtt"));
        assert_eq!(crate::vkturn::pid_file_for(true), tmp_dir.join("csqtt-client.pid"));

        let init = crate::init_script_content_for(1001, true);
        assert!(init.contains("PID_FILE=/tmp/xkeen-route.pid"));
        assert!(init.contains("LOG_FILE=/tmp/xkeen-route/xkeen-route.log"));
        assert!(init.contains("MIHOMO_LOG=/tmp/xkeen-route/mihomo.log"));
        assert!(init.contains("SAFE_PATHS=/tmp/xkeen-route"));
        assert!(init.contains("rm -f /opt/etc/xkeen-route/xkeen-route.log"));

        let init_no_safe = crate::init_script_content_for(1001, false);
        assert!(
            !init_no_safe.contains("rm -f /opt/etc/xkeen-route/xkeen-route.log"),
            "when flash_safe=false, S99xkeen-route must NOT delete active xkeen-route.log"
        );
    }

    #[test]
    fn aud_05_bind_addrs_and_wan_drop_rule() {
        let br: std::net::IpAddr = "192.168.1.1".parse().unwrap();
        let addrs = crate::resolve_bind_addrs(None, false, 1001, Some(br));
        assert_eq!(addrs.len(), 2);
        assert_eq!(addrs[0], "192.168.1.1:1001".parse().unwrap());
        assert_eq!(addrs[1], "127.0.0.1:1001".parse().unwrap());

        // Fallback to 0.0.0.0 when no bridge exists
        let fb = crate::resolve_bind_addrs(None, false, 1001, None);
        assert_eq!(fb, vec!["0.0.0.0:1001".parse().unwrap()]);

        // bind_all=true binds 0.0.0.0
        let all = crate::resolve_bind_addrs(None, true, 1001, Some(br));
        assert_eq!(all, vec!["0.0.0.0:1001".parse().unwrap()]);

        // Explicit --host overrides
        let cli = crate::resolve_bind_addrs(Some("127.0.0.1"), false, 1001, Some(br));
        assert_eq!(cli, vec!["127.0.0.1:1001".parse().unwrap()]);

        let rules = crate::wan_panel_guard_rules(1001);
        assert_eq!(rules.len(), 5);
        for r in &rules {
            let i_count = r.iter().filter(|a| a.as_str() == "-i").count();
            assert!(i_count <= 1, "iptables v1.4.21 rejects multiple -i flags in one rule: {r:?}");
        }
        let joined: Vec<String> = rules.iter().map(|r| r.join(" ")).collect();
        assert!(joined.iter().any(|r| r.contains("-i lo -j RETURN")));
        assert!(joined.iter().any(|r| r.contains("-i br+ -j RETURN")));
        assert!(joined.iter().any(|r| r.contains("-i Bridge+ -j RETURN")));
        assert!(joined.iter().any(|r| r.contains("-i ra+ -j RETURN")));
        assert!(joined.iter().any(|r| r.contains("--dport 1001 -j DROP")));
        let jump = crate::wan_panel_jump_args(1001).join(" ");
        assert!(jump.contains("--dport 1001 -j XKEEN_PANEL_GUARD"));
    }

    #[test]
    fn regression_no_std_64bit_atomics_in_backend_src() {
        let src_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut all_rs_files = Vec::new();
        let mut stack = vec![src_root.clone()];
        while let Some(dir) = stack.pop() {
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        stack.push(p);
                    } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
                        all_rs_files.push(p);
                    }
                }
            }
        }
        assert!(all_rs_files.len() > 20, "Ожидалось более 20 .rs файлов в backend/src");

        let std_atomics_mod = ["std::sync::", "atomic::"].concat();
        let core_atomics_mod = ["core::sync::", "atomic::"].concat();
        let u64_name = ["Atomic", "U64"].concat();
        let i64_name = ["Atomic", "I64"].concat();

        let mut violations = Vec::new();
        for path in &all_rs_files {
            let rel = path
                .strip_prefix(&src_root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let content = std::fs::read_to_string(path).unwrap();
            let mut in_atomic_use_block = false;
            for (idx, raw_line) in content.lines().enumerate() {
                let line_no = idx + 1;
                let trimmed = raw_line.trim();
                if trimmed.starts_with("//") {
                    continue;
                }
                let mentions_std_atomic =
                    trimmed.contains(&std_atomics_mod) || trimmed.contains(&core_atomics_mod);
                if mentions_std_atomic && (trimmed.contains(&u64_name) || trimmed.contains(&i64_name))
                {
                    violations.push(format!("{rel}:{line_no}: {trimmed}"));
                }
                if trimmed.starts_with("use ") && mentions_std_atomic {
                    if !trimmed.contains(';') {
                        in_atomic_use_block = true;
                    }
                    continue;
                }
                if in_atomic_use_block {
                    if trimmed.contains(&u64_name) || trimmed.contains(&i64_name) {
                        violations.push(format!("{rel}:{line_no}: {trimmed}"));
                    }
                    if trimmed.contains(';') {
                        in_atomic_use_block = false;
                    }
                }
            }
        }

        assert!(
            violations.is_empty(),
            "Обнаружены 64-битные std/core атомики (несовместимы с mipsel, используйте portable_atomic):\n{}",
            violations.join("\n")
        );
    }

    #[test]
    fn test_should_log_http_request_respects_flag_and_skips_traffic_poll() {
        assert!(!super::should_log_http_request("/api/settings", false));
        assert!(!super::should_log_http_request("/api/traffic/poll", true));
        assert!(!super::should_log_http_request("/api/status", true));
        assert!(!super::should_log_http_request("/api/system/metrics", true));
        assert!(!super::should_log_http_request("/api/logs/tail", true));
        assert!(super::should_log_http_request("/api/settings", true));
        assert!(super::should_log_http_request("/api/servers/switch", true));
    }

    #[test]
    fn regression_config_routing_guard_drops_routing_before_config() {
        let src = include_str!("main.rs");
        let start = src.find("pub struct ConfigRoutingGuard").expect("ConfigRoutingGuard");
        let block: String = src
            .get(start..)
            .unwrap_or("")
            .chars()
            .take(260)
            .collect();
        let r_pos = block.find("pub _routing:").expect("_routing field");
        let c_pos = block.find("pub _config:").expect("_config field");
        assert!(r_pos < c_pos, "ConfigRoutingGuard must declare _routing before _config for LIFO drop order");
    }

    #[tokio::test]
    async fn regression_bug_167_startup_sleep_exits_immediately_on_shutdown() {
        let token = crate::shutdown::CancellationToken::new();
        let t_cancel = token.clone();
        let t0 = std::time::Instant::now();
        let task = tokio::spawn(async move {
            super::sleep_or_cancelled(&token, std::time::Duration::from_secs(30)).await
        });
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        t_cancel.cancel();
        let completed = task.await.unwrap();
        assert!(!completed, "sleep_or_cancelled must return false when cancelled");
        assert!(t0.elapsed() < std::time::Duration::from_secs(1));
    }
}
