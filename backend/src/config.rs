use serde::{Deserialize, Serialize};
use std::path::Path;

/// Конфигурация XKeen Route.
/// Хранится в /opt/etc/xkeen-route/config.json (или рядом с бинарником в dev-режиме).
/// Файл может быть частичным — недостающие поля добираются из DEFAULT (deep-merge).

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct RciConfig {
    pub host: String,
    pub port: u16,
    pub login: String,
    pub password: String,
    pub use_https: bool,
    /// RCI-токен (X-Ndma-Tkn). Если пусто — берётся из /opt/etc/xkeen/xkeen.json (xkeen.rci_token),
    /// иначе используется challenge-auth с login/password.
    pub token: String,
}

impl Default for RciConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".into(),
            port: 79,
            login: "admin".into(),
            password: String::new(),
            use_https: false,
            token: String::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct ServerConfig {
    /// Разрешить привязку веб-панели ко всем интерфейсам (0.0.0.0) вместо только LAN-моста + 127.0.0.1.
    pub bind_all: bool,
}

/// Разрешённые loopback-хосты для проксирования к Mihomo API (защита от SSRF).
pub fn is_allowed_mihomo_host(host: &str) -> bool {
    let h = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    matches!(h.as_str(), "127.0.0.1" | "localhost" | "::1")
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct MihomoConfig {
    pub host: String,
    pub port: u16,
    pub mixed_port: u16,
    pub secret: String,
    /// Путь к конфигу Mihomo на роутере (для AUTO-DEVICE маршрутизации).
    pub config_path: String,
    /// Путь к файлу логов Mihomo.
    pub log_path: String,
    /// Имя процесса Mihomo в системе (mihomo / clash / clash-meta).
    pub process_name: String,
    /// Провайдеры, подключаемые к группам устройств (use:). Пусто = взять все
    /// proxy-providers из config.yaml автоматически.
    pub device_providers: Vec<String>,
    /// URL проверки доступности (health-check) для прокси и подписок.
    pub health_check_url: String,
    /// Интервал health-check для подписок (сек).
    pub health_check_interval: u32,
    /// Лимит памяти Go GC (GOMEMLIMIT, МБ). 0 = автоподбор по объёму ОЗУ роутера (96-128 МБ для 512 МБ, 64-80 МБ для 256 МБ).
    #[serde(default)]
    pub gomemlimit_mb: u32,
}

impl Default for MihomoConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".into(),
            port: 9090,
            mixed_port: 7890,
            secret: String::new(),
            config_path: "/opt/etc/mihomo/config.yaml".into(),
            log_path: "/opt/var/log/mihomo.log".into(),
            process_name: "mihomo".into(),
            device_providers: Vec::new(),
            health_check_url: "http://www.gstatic.com/generate_204".into(),
            health_check_interval: 300,
            gomemlimit_mb: 0,
        }
    }
}

fn default_proxy_mode() -> String {
    "blocked_only".into()
}

fn default_torrent_mode() -> String {
    "direct".into()
}

fn default_torrent_trackers_mode() -> String {
    "proxy".into()
}

/// Настройки базовых пресетов маршрутизации Mihomo (режим проксирования, трекеры, торренты, QUIC, игровые загрузки).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingPresetsConfig {
    /// Режим проксирования: "blocked_only" (по умолчанию, локальный шаблон zxc-rv refilter+zkeenip) | "all_except_ru".
    #[serde(default = "default_proxy_mode")]
    pub proxy_mode: String,
    /// Маршрутизация сайтов трекеров (RuTracker, Rutor, Kinozal и др.): "proxy" (по умолчанию, через VPN) | "direct".
    #[serde(default = "default_torrent_trackers_mode")]
    pub torrent_trackers_mode: String,
    /// Маршрутизация торрентов и P2P: "direct" (по умолчанию, анти-DMCA) | "proxy".
    #[serde(default = "default_torrent_mode")]
    pub torrent_mode: String,
    /// Пользовательские порты торрент-клиентов (например 1569 для qBittorrent) -> SRC-PORT/DST-PORT + TPROXY UDP bypass.
    #[serde(default)]
    pub torrent_client_ports: Vec<u16>,
    /// Направлять .ru, .su, .рф напрямую (актуально в режиме "all_except_ru").
    #[serde(default = "default_true")]
    pub ru_tlds_direct: bool,
    /// Блокировать QUIC (UDP/443 -> REJECT) для корректного перехвата SNI.
    #[serde(default = "default_true")]
    pub block_quic: bool,
    /// Направлять CDN загрузок игр (Steam/PS/Xbox/Epic) напрямую.
    #[serde(default)]
    pub game_downloads_direct: bool,
}

impl Default for RoutingPresetsConfig {
    fn default() -> Self {
        Self {
            proxy_mode: default_proxy_mode(),
            torrent_trackers_mode: default_torrent_trackers_mode(),
            torrent_mode: default_torrent_mode(),
            torrent_client_ports: Vec::new(),
            ru_tlds_direct: true,
            block_quic: true,
            game_downloads_direct: false,
        }
    }
}

fn default_update_channel() -> String {
    "stable".into()
}

/// Сервис и бэкапы (универсальные пути; на Entware — стандартные).
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct SystemConfig {
    /// Init-скрипт сервиса XKeen (start/stop/restart возвращают исходный конфиг).
    pub xkeen_init: String,
    /// Каталог бэкапов (как в XKeen-UI: /opt/backups).
    pub backup_dir: String,
    /// Путь к исполняемому файлу xkeen-route.
    pub xkeen_route_bin: String,
    /// Init-скрипт службы xkeen-route.
    pub xkeen_route_init: String,
    /// Путь к исполняемому файлу mihomo.
    pub mihomo_bin: String,
    /// Init-скрипт службы zapret.
    pub zapret_init: String,
    /// Канал обновлений ("stable" | "beta").
    #[serde(default = "default_update_channel")]
    pub update_channel: String,
}

impl Default for SystemConfig {
    fn default() -> Self {
        Self {
            xkeen_init: "/opt/etc/init.d/S05xkeen".into(),
            backup_dir: if cfg!(target_os = "linux") {
                "/opt/backups".into()
            } else {
                "backups".into()
            },
            xkeen_route_bin: "/opt/sbin/xkeen-route".into(),
            xkeen_route_init: "/opt/etc/init.d/S99xkeen-route".into(),
            mihomo_bin: "/opt/sbin/mihomo".into(),
            zapret_init: "/opt/etc/init.d/S51zapret".into(),
            update_channel: default_update_channel(),
        }
    }
}


#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct FailoverPresetSlot {
    pub id: String,
    pub name: String,
    pub chain: Vec<String>,
}

fn default_best_ping_pool_size() -> usize {
    15
}

fn default_best_ping_hysteresis_ms() -> u32 {
    40
}

fn default_canary_duration_secs() -> u64 {
    180
}

fn default_smart_failover_canary_duration_secs() -> u64 {
    60
}

pub fn default_canary_url() -> String {
    "http://speed.cloudflare.com/__down?bytes=65536".to_string()
}

fn default_detector_threshold_mode() -> String {
    "percent".to_string()
}

fn default_detector_trigger_offline_percent() -> u32 {
    80
}

fn default_detector_trigger_offline_count() -> usize {
    75
}

fn default_detector_max_acceptable_ping_ms() -> u32 {
    450
}

fn default_detector_exit_offline_percent() -> u32 {
    45
}

fn default_detector_exit_offline_count() -> usize {
    48
}

fn default_detector_check_interval_mins() -> u64 {
    10
}

fn default_detector_sample_size() -> usize {
    0
}

fn default_detector_confirm_checks() -> u32 {
    2
}

fn default_detector_manual_cooldown_mins() -> u64 {
    15
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct WhitelistDetectorConfig {
    pub enabled: bool,
    pub monitored_provider: String,
    #[serde(default = "default_true")]
    pub exclude_ru_nodes: bool,
    pub target_bs_provider: String,
    #[serde(default = "default_detector_threshold_mode")]
    pub threshold_mode: String, // "percent" | "count"
    #[serde(default = "default_detector_trigger_offline_percent")]
    pub trigger_offline_percent: u32,
    #[serde(default = "default_detector_trigger_offline_count")]
    pub trigger_offline_count: usize,
    #[serde(default = "default_detector_max_acceptable_ping_ms")]
    pub max_acceptable_ping_ms: u32,
    #[serde(default = "default_detector_exit_offline_percent")]
    pub exit_offline_percent: u32,
    #[serde(default = "default_detector_exit_offline_count")]
    pub exit_offline_count: usize,
    #[serde(default = "default_detector_check_interval_mins")]
    pub check_interval_mins: u64,
    #[serde(default = "default_true")]
    pub auto_restore_vps: bool,
    #[serde(default = "default_detector_sample_size")]
    pub sample_size: usize,
    /// Проверять ли прямую доступность РФ-маяков (DIRECT), чтобы отличать БС от потери WAN
    #[serde(default = "default_true")]
    pub check_domestic_beacons: bool,
    /// Сколько подряд подтверждений нужно для переключения (защита от качелей в LTE)
    #[serde(default = "default_detector_confirm_checks")]
    pub confirm_checks: u32,
    /// Пауза детектора (мин) после ручного переключения сервера пользователем
    #[serde(default = "default_detector_manual_cooldown_mins")]
    pub manual_cooldown_mins: u64,
    /// Профиль мобильной сети (увеличенный таймаут L7 до 3000 мс и быстрый дожим)
    #[serde(default = "default_true")]
    pub mobile_mode: bool,
}

impl Default for WhitelistDetectorConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            monitored_provider: String::new(),
            exclude_ru_nodes: true,
            target_bs_provider: String::new(),
            threshold_mode: default_detector_threshold_mode(),
            trigger_offline_percent: default_detector_trigger_offline_percent(),
            trigger_offline_count: default_detector_trigger_offline_count(),
            max_acceptable_ping_ms: default_detector_max_acceptable_ping_ms(),
            exit_offline_percent: default_detector_exit_offline_percent(),
            exit_offline_count: default_detector_exit_offline_count(),
            check_interval_mins: default_detector_check_interval_mins(),
            auto_restore_vps: true,
            sample_size: default_detector_sample_size(),
            check_domestic_beacons: true,
            confirm_checks: default_detector_confirm_checks(),
            manual_cooldown_mins: default_detector_manual_cooldown_mins(),
            mobile_mode: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct FailoverConfig {
    pub enabled: bool,
    pub ping_threshold_ms: u32,
    pub priority_server: String,
    /// Глобальная цепочка приоритетов обычных VPS (Tier 1): [основной, резерв1, ...].
    /// Миграция: если пуста, но задан priority_server — инициализируется из него.
    pub priority_chain: Vec<String>,
    /// Цепочка серверов белых списков [БС] (Tier 2).
    #[serde(default)]
    pub bs_priority_chain: Vec<String>,
    /// Детектор белых списков.
    #[serde(default)]
    pub whitelist_detector: WhitelistDetectorConfig,
    /// Последний стабильный обычный VPS для автоматического возврата после снятия белых списков.
    #[serde(default)]
    pub last_good_regular_vps: Option<String>,
    pub auto_restore_priority: bool,
    pub interval_secs: u32,
    /// Длительность теста стабильности (Canary Soak Test) перед возвратом на приоритетный сервер (сек, по умолчанию 60)
    #[serde(default = "default_canary_duration_secs")]
    pub canary_duration_secs: u64,
    /// Per-device failover: мониторинг цепочек server+резервы (device_routing).
    pub device_failover_enabled: bool,
    /// Именованные слоты настроенных пресетов для мгновенного переключения
    pub presets: Vec<FailoverPresetSlot>,
    /// Динамический выбор лучшего по пингу (Best-Ping Failover)
    #[serde(default)]
    pub best_ping_enabled: bool,
    /// Размер пула серверов для Best-Ping проверки (по умолчанию 15)
    #[serde(default = "default_best_ping_pool_size")]
    pub best_ping_pool_size: usize,
    /// Гистерезис пинга в миллисекундах (30-50 мс, по умолчанию 40)
    #[serde(default = "default_best_ping_hysteresis_ms")]
    pub best_ping_hysteresis_ms: u32,
    /// Включение механизма карантина сбойных серверов (зомби). По умолчанию true.
    #[serde(default = "default_true")]
    pub quarantine_enabled: bool,
    /// Цепочка приоритета провайдеров/подписок. По умолчанию пустая (auto).
    #[serde(default)]
    pub provider_chain: Vec<String>,
    /// Умный фейловер: субординация уровней (Tier 1: обычные VPS -> Tier 2: серверы белых списков). По умолчанию true.
    #[serde(default = "default_true")]
    pub smart_failover_enabled: bool,
    /// Укороченный Canary Soak Test для автовозврата с серверов белых списков на обычные серверы (сек, по умолчанию 60)
    #[serde(default = "default_smart_failover_canary_duration_secs")]
    pub smart_failover_canary_duration_secs: u64,
    /// URL полезной нагрузки (64 КБ) для Canary-проверки (можно переопределить при недоступности speed.cloudflare.com)
    #[serde(default = "default_canary_url")]
    pub canary_url: String,
}

impl Default for FailoverConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            ping_threshold_ms: 300,
            priority_server: String::new(),
            priority_chain: Vec::new(),
            bs_priority_chain: Vec::new(),
            whitelist_detector: WhitelistDetectorConfig::default(),
            last_good_regular_vps: None,
            auto_restore_priority: true,
            interval_secs: 60,
            canary_duration_secs: 180,
            device_failover_enabled: false,
            presets: Vec::new(),
            best_ping_enabled: false,
            best_ping_pool_size: 15,
            best_ping_hysteresis_ms: 40,
            quarantine_enabled: true,
            provider_chain: Vec::new(),
            smart_failover_enabled: true,
            smart_failover_canary_duration_secs: 60,
            canary_url: default_canary_url(),
        }
    }
}

impl FailoverConfig {
    /// Zero-Touch: авто-построение цепочки провайдеров (Tier 1 regular -> Tier 2 whitelist),
    /// если provider_chain не задан явно.
    pub fn auto_build_provider_chain(&self, all_providers: &[String], whitelist_providers: &[String]) -> Vec<String> {
        if !self.provider_chain.is_empty() {
            return self.provider_chain.clone();
        }
        let mut t1 = Vec::new();
        let mut t2 = Vec::new();
        for p in all_providers {
            if p.is_empty() {
                continue;
            }
            if whitelist_providers.iter().any(|wp| wp.eq_ignore_ascii_case(p)) {
                if !t2.contains(p) {
                    t2.push(p.clone());
                }
            } else if !t1.contains(p) {
                t1.push(p.clone());
            }
        }
        t1.extend(t2);
        t1
    }

    /// Обратная совместимость: пустая цепочка + заданный одиночный приоритет → цепочка из него.
    /// Также синхронизирует priority_server = первый элемент цепочки.
    pub fn migrate_priority(&mut self) {
        if self.priority_chain.is_empty() && !self.priority_server.is_empty() {
            self.priority_chain = vec![self.priority_server.clone()];
        }
        if !self.priority_chain.is_empty() {
            self.priority_server = self.priority_chain[0].clone();
        } else {
            self.priority_server.clear();
        }
    }

    /// Умная миграция: при загрузке старого конфига, если в priority_chain есть узлы БС,
    /// переносит их в bs_priority_chain и оставляет в priority_chain только обычные VPS.
    pub fn migrate_chains_with_full_whitelist(&mut self, is_bs_fn: impl Fn(&str) -> bool) {
        self.migrate_priority();
        let mut regular_vps = Vec::new();
        let mut bs_nodes = self.bs_priority_chain.clone();

        for s in &self.priority_chain {
            if is_bs_fn(s) {
                if !bs_nodes.contains(s) {
                    bs_nodes.push(s.clone());
                }
            } else {
                regular_vps.push(s.clone());
            }
        }

        self.priority_chain = regular_vps;
        self.bs_priority_chain = bs_nodes;
        self.migrate_priority();
    }
}

/// Цепочка серверов для устройства: [основной, резерв1, резерв2, ...].
/// Ключ — IP устройства. Порог 0 = наследовать глобальный failover.ping_threshold_ms.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct DeviceRouting {
    pub servers: Vec<String>,
    pub ping_threshold_ms: u32,
    pub auto_restore: bool,
    #[serde(default = "default_true")]
    pub follow_whitelist: bool,
}

impl Default for DeviceRouting {
    fn default() -> Self {
        Self {
            servers: Vec::new(),
            ping_threshold_ms: 300,
            auto_restore: true,
            follow_whitelist: true,
        }
    }
}

/// Настройки логирования.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct LogsConfig {
    /// Минимальный уровень: "info" | "warn" | "error".
    pub level: String,
    /// Удалённый syslog "host:port" (UDP, RFC 3164). Пусто = не отправлять.
    pub remote_syslog: String,
    /// Логировать HTTP-запросы к панели.
    pub log_requests: bool,
}

impl Default for LogsConfig {
    fn default() -> Self {
        Self {
            level: "info".into(),
            remote_syslog: String::new(),
            log_requests: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
#[derive(Default)]
pub struct AuthConfig {
    pub enabled: bool,
    pub password_hash: String,
    pub salt: String,
    pub session_secret: String,
}


#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
#[derive(Default)]
pub struct NotificationsConfig {
    pub telegram_enabled: bool,
    pub telegram_bot_token: String,
    pub telegram_chat_id: String,
    pub webhook_url: String,
}


#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct DeviceDomainRule {
    pub domain: String,
    pub target: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct AppConfig {
    pub rci: RciConfig,
    pub mihomo: MihomoConfig,
    pub failover: FailoverConfig,
    pub refresh_interval_sec: u32,
    /// Игнор-лист: серверы, исключаемые из групп Fastest/Fallback (exclude-filter).
    pub ignore_servers: Vec<String>,
    /// Original provider exclude-filters (restored when ignore list is cleared).
    pub provider_filters: std::collections::BTreeMap<String, String>,
    /// Per-device цепочки серверов (основной + резервы). Ключ — IP устройства.
    pub device_routing: std::collections::BTreeMap<String, DeviceRouting>,
    /// Кастомные привязки доменов к устройствам: IP -> [ { domain, target } ]
    pub device_domain_rules: std::collections::BTreeMap<String, Vec<DeviceDomainRule>>,
    /// Домены, которые всегда идут напрямую (мимо прокси).
    pub direct_domains: Vec<String>,
    /// Домены, которые всегда принудительно через прокси.
    pub force_domains: Vec<String>,
    /// Сервис XKeen и бэкапы.
    pub system: SystemConfig,
    /// Логирование.
    pub logs: LogsConfig,
    /// Авторизация и безопасность.
    pub auth: AuthConfig,
    /// Уведомления (Telegram / Webhook).
    pub notifications: NotificationsConfig,
    /// Пользовательские названия подписок (провайдеров): provider_id -> alias.
    pub provider_aliases: std::collections::BTreeMap<String, String>,
    /// Настройки обхода блокировки Google Antigravity (Cloud Code API).
    pub antigravity: AntigravityConfig,
    /// Выделенный сервер для Google Flow & AI сервисов (не затрагивает основной PROXY / Failover).
    pub flow_server: Option<String>,
    /// Отключенные подписки (провайдеры): их серверы не используются и скрываются из списков.
    pub disabled_providers: Vec<String>,
    /// Автоматический подбор сервера для Google AI / Flow.
    pub flow_auto_select: bool,
    /// Блокировка рекламы на роутере через Mihomo (GEOSITE,category-ads-all,REJECT).
    pub adblock_enabled: bool,
    /// Расписания работы устройств (блокировка/прокси/direct по часам).
    pub schedules: Vec<DeviceSchedule>,
    /// Умные режимы и гибридная маршрутизация Zapret DPI.
    pub zapret: ZapretConfig,
    /// Отдельный модуль игрового режима (обход игровых блокировок).
    pub gaming: GamingConfig,
    /// Полноценная интеграция AdGuard Home.
    pub adguard: AdGuardConfig,
    /// Пользовательские названия серверов (server_id -> alias).
    #[serde(default)]
    pub server_aliases: std::collections::HashMap<String, String>,
    /// Серверы, отмеченные для обхода белых списков.
    #[serde(default)]
    pub whitelist_servers: Vec<String>,
    /// Серверы, явно отмеченные как обычные (НЕ белые списки), независимо от тегов и подписок (баг 99).
    #[serde(default)]
    pub normal_servers: Vec<String>,
    /// Подписки (провайдеры), целиком отмеченные для обхода белых списков.
    #[serde(default)]
    pub whitelist_providers: Vec<String>,
    /// Настройки выделенного режима белых списков (376 domestic domains direct, proxy tunnel).
    #[serde(default)]
    pub whitelist: WhitelistConfig,
    /// URL оригинальных мобильных V2Ray / Base64 подписок для автообновления
    #[serde(default)]
    pub mobile_provider_urls: std::collections::HashMap<String, String>,
    /// HWID оригинальных мобильных подписок для передачи заголовка x-hwid
    #[serde(default)]
    pub mobile_provider_hwids: std::collections::HashMap<String, String>,
    /// Настройки VK-туннеля (обход белых списков через TURN-серверы ВК-звонков, ядро WDTT)
    #[serde(default)]
    pub vkturn: VkTurnConfig,
    /// Настройки Multi-WAN балансировки и бесшовного хотсвапа нескольких каналов/модемов.
    #[serde(default)]
    pub multiwan: MultiWanConfig,
    /// Настройки привязки HTTP-сервера веб-панели.
    #[serde(default)]
    pub server: ServerConfig,
    /// Настройки базовых пресетов маршрутизации Mihomo (режим проксирования, торренты, QUIC, игровые загрузки).
    #[serde(default)]
    pub routing_presets: RoutingPresetsConfig,
    /// Настройки централизованного управления парком роутеров (Zero-Visit Fleet Control Plane).
    #[serde(default)]
    pub fleet: FleetConfig,
}

/// Конфигурация подсистемы Zero-Visit Fleet Control Plane.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(default)]
pub struct FleetConfig {
    /// Включён ли фоновый агент Fleet.
    pub enabled: bool,
    /// Список публичных URL манифестов в RU-облаке (Яндекс Диск / RU S3).
    pub manifest_urls: Vec<String>,
    /// Доверенные публичные ключи Ed25519 (key_id -> base64 32-byte pubkey).
    pub trusted_keys: std::collections::BTreeMap<String, String>,
    /// Постоянный 128-битный идентификатор роутера в парке (генерируется один раз).
    pub client_id: String,
    /// Пломба: при true изменение fleet.* и управляемых подписок разрешено только подписанному манифесту.
    pub sealed: bool,
    /// Управляемый профиль USB-накопителя (вынос логов в RAM `/tmp/xkeen-route`).
    pub managed_usb_profile: bool,
    /// Идентификаторы провайдеров Mihomo, управляемых Fleet (защищены пломбой при sealed=true).
    pub managed_providers: Vec<String>,
    /// URL подписок VK-туннеля, управляемых Fleet (защищены пломбой при sealed=true).
    pub managed_vkturn_subscriptions: Vec<String>,
    /// Зеркала URL для управляемых провайдеров Mihomo (до 4 URL на провайдера).
    #[serde(default)]
    pub managed_provider_mirrors: std::collections::BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum MultiWanWeightMode {
    #[default]
    Auto,
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct MultiWanChannelConfig {
    pub rci_id: String,
    pub weight: u8,
    pub enabled: bool,
}

impl Default for MultiWanChannelConfig {
    fn default() -> Self {
        Self {
            rci_id: String::new(),
            weight: 50,
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct MultiWanConfig {
    pub enabled: bool,
    pub mode: MultiWanWeightMode,
    /// Закреплять платные подписки за одним живым WAN для защиты от бана за 2 IP.
    pub single_ip_subscriptions: bool,
    pub channels: Vec<MultiWanChannelConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct VkTurnProfile {
    pub id: String,
    pub name: String,
    pub peer: String,
    /// Пароль подключения к серверу csqtt. СЕКРЕТ.
    pub password: String,
    /// Индивидуальная мощность профиля (5 или кратно 10 до 100), ограничивается threads_limit.
    pub power: u8,
    /// Верхний предел потоков, заданный сервером/подпиской (threadsLimit).
    pub threads_limit: Option<u8>,
    /// Вшитый токен VK из ссылки csqtt:// (если задан провайдером). СЕКРЕТ.
    pub token: Option<String>,
    /// Идентификатор узла внутри подписки focsq (subUuid).
    pub sub_uuid: Option<String>,
    /// URL подписки, из которой импортирован профиль.
    pub subscription_url: Option<String>,
    /// Отпечаток DTLS-сертификата сервера (SHA-256 hex, опционально).
    #[serde(default)]
    pub cert_fingerprint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct VkTurnSubscription {
    pub id: String,
    pub url: String,
    pub title: String,
    pub last_updated: Option<i64>,
    pub node_count: usize,
    pub auto_apply_hashes: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VkTurnConfig {
    pub enabled: bool,
    /// Сервер csqtt на VPS: "host:port" (PEER-порт, по умолчанию 46000). Зеркало активного профиля.
    pub peer: String,
    /// Пароль подключения к серверу csqtt. СЕКРЕТ. Зеркало активного профиля.
    pub password: String,
    /// Ссылки на звонки ВК по приоритету. Клиент csqtt использует их одновременно (по группе потоков на ссылку).
    pub links: Vec<String>,
    /// Точное число потоков клиента (5..100), 0 — автоматическое значение. Зеркало power активного профиля.
    pub streams: u8,
    /// Транспорт до TURN-серверов: "auto" (UDP с автопереходом на TCP при потерях) | "udp" | "tcp".
    #[serde(default = "default_turn_transport")]
    pub turn_transport: String,
    /// Режим авторизации: "oauth" | "manual" | "profile_token". По умолчанию "oauth".
    pub auth_mode: String,
    /// Сохранённый VK access_token. СЕКРЕТ.
    pub vk_token: Option<String>,
    /// Токен из профиля отделён от личного аккаунта VK. СЕКРЕТ. Зеркало активного профиля.
    pub profile_token: Option<String>,
    /// ID пользователя VK
    pub vk_user_id: Option<u64>,
    /// Имя и фамилия пользователя VK для профиля
    pub vk_user_name: Option<String>,
    /// Результат последней проверки личного токена (legacy-поле, больше не требует users.get).
    pub vk_token_verified: bool,
    /// Постоянный UUID v4 устройства для VK JS Calls (--device-id).
    #[serde(default)]
    pub device_id: String,
    /// Подтверждение пользователем предупреждения о риске бана при работе с аккаунтом VK.
    #[serde(default)]
    pub ban_disclaimer_accepted: bool,
    /// Режим авторизации ядра VK: "auto_js" | "vk_teams" | "vkcalls" | "legacy".
    #[serde(default = "default_vk_auth_mode")]
    pub vk_auth_mode: String,
    /// Режим SRTP: "auto" | "dtls-srtp" | "wrap-srtp".
    #[serde(default = "default_srtp_mode")]
    pub srtp_mode: String,
    /// Режим обфускации: "audio" | "video" | "unified".
    #[serde(default = "default_obfs_mode")]
    pub obfs_mode: String,
    /// TLS-отпечаток браузера для VK API: "chrome" | "firefox" | "safari" | "edge" | "opera".
    #[serde(default = "default_vk_fingerprint")]
    pub fingerprint: String,
    /// Legacy-поле Gooby (не используется ядром focsq v2.5.0, сохранено для совместимости конфига).
    #[serde(default)]
    pub gooby_enabled: bool,
    /// Legacy-поле стратегии Gooby.
    #[serde(default = "default_gooby_strategy")]
    pub gooby_strategy: String,
    /// Идентификатор подсети TURN из реестра (пусто — автовыбор от VK).
    #[serde(default)]
    pub turn_subnet: String,
    /// Пользовательские TURN IP через запятую (переопределяют подсеть при наличии).
    #[serde(default)]
    pub custom_turn_ips: String,
    /// Монотонная эпоха подключений для сессий csqtt.
    #[serde(default)]
    pub generation_id: u64,
    /// Режим получения хешей VK-звонков: "auto_js" | "auto_api" | "manual".
    #[serde(default = "default_vk_hash_mode")]
    pub vk_hash_mode: String,
    /// Перераспределение воркеров при неполном батче звонков (--allow-hash-redistribution).
    #[serde(default)]
    pub allow_hash_redistribution: bool,
    /// Строгое число воркеров (--exact-workers).
    #[serde(default)]
    pub exact_workers: bool,
    /// Дополнительные потоки runtime (--runtime-threads).
    #[serde(default)]
    pub extra_threads: bool,
    /// Список client_id для VK OAuth/Web-API (пусто — встроенный DEFAULT_CLIENT_IDS).
    #[serde(default)]
    pub client_ids: Vec<String>,
    /// Закреплённый SHA-256 отпечаток сертификата сервера csqtt (hex).
    #[serde(default)]
    pub server_cert_fingerprint: String,
    /// JS bootstrap/cookies для режима auto_js. СЕКРЕТ.
    #[serde(default)]
    pub vk_js_bootstrap: String,
    /// Идентификатор активного профиля сервера.
    #[serde(default)]
    pub active_profile_id: Option<String>,
    /// Список профилей серверов VK-туннеля.
    #[serde(default)]
    pub profiles: Vec<VkTurnProfile>,
    /// Список URL-подписок focsq.
    #[serde(default)]
    pub subscriptions: Vec<VkTurnSubscription>,
    /// Разрешить незашифрованный HTTP (и редиректы на HTTP) для загрузки подписок.
    #[serde(default)]
    pub allow_insecure_http_sub: bool,
    /// Внутренняя маршрутизация ядра focsq (по умолчанию ВЫКЛ, чтобы не конфликтовать с Mihomo).
    #[serde(default)]
    pub domain_routing: bool,
    #[serde(default)]
    pub exclude_ru_zones: bool,
    #[serde(default)]
    pub template_domains: bool,
    #[serde(default)]
    pub domain_whitelist: bool,
    #[serde(default)]
    pub direct_domains: String,
    #[serde(default)]
    pub ip_routing: bool,
    #[serde(default)]
    pub ip_whitelist: bool,
    #[serde(default)]
    pub direct_ips: String,
    /// Опциональное снижение потоков до 4 в длительном простое через SCALE_WORKERS (по умолчанию выкл).
    #[serde(default)]
    pub idle_auto_scale: bool,
}

pub fn generate_uuid_v4() -> String {
    let hex = crate::auth::random_hex(16);
    let mut bytes = [0u8; 16];
    for i in 0..16 {
        bytes[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap_or(0);
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3],
        bytes[4], bytes[5],
        bytes[6], bytes[7],
        bytes[8], bytes[9],
        bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    )
}

/// Нормализация мощности профиля: 5 или кратно 10 до 100 с учётом верхнего предела `threads_limit`.
pub fn normalize_vkturn_power(requested: u8, threads_limit: Option<u8>) -> u8 {
    const ALLOWED: &[u8] = &[5, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100];
    let base = if requested == 0 { 20 } else { requested };
    let cap = threads_limit.filter(|l| *l > 0).unwrap_or(100);
    let capped = base.min(cap);
    if capped <= 5 {
        return 5;
    }
    // Если capped <= 7, выбираем 5; иначе ближайшее допустимое <= cap
    let mut best = 5u8;
    let mut best_diff = u8::MAX;
    for &step in ALLOWED {
        if step > cap {
            break;
        }
        let diff = step.abs_diff(capped);
        if diff < best_diff || (diff == best_diff && step > best) {
            best = step;
            best_diff = diff;
        }
    }
    best
}

/// Синхронизирует legacy-поля (`peer`, `password`, `streams`, `profile_token`) из активного профиля.
pub fn sync_vkturn_active_profile_mirror(cfg: &mut VkTurnConfig) {
    let active_idx = cfg
        .active_profile_id
        .as_deref()
        .and_then(|id| cfg.profiles.iter().position(|p| p.id == id));
    let Some(idx) = active_idx else {
        return;
    };
    let p = &mut cfg.profiles[idx];
    p.power = normalize_vkturn_power(p.power, p.threads_limit);
    cfg.peer = p.peer.trim().to_string();
    cfg.password = p.password.clone();
    // H-10: streams == 0 означает авто-масштабирование потоков (Multi-WAN / TCP auto-cap) и не должно перезатираться.
    if cfg.streams != 0 {
        cfg.streams = p.power;
    }
    cfg.profile_token = p.token.clone().filter(|t| !t.trim().is_empty());
    cfg.server_cert_fingerprint = p
        .cert_fingerprint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_default();
}

/// Синхронно обновляет число потоков и мощность активного профиля (`streams` ↔ `active_profile.power`).
pub fn set_vkturn_streams(cfg: &mut VkTurnConfig, streams: u8) {
    if let Some(active_id) = cfg.active_profile_id.clone() {
        if let Some(prof) = cfg.profiles.iter_mut().find(|p| p.id == active_id) {
            if streams > 0 {
                let norm = normalize_vkturn_power(streams, prof.threads_limit);
                prof.power = norm;
                cfg.streams = norm;
            } else {
                cfg.streams = 0;
            }
            return;
        }
    }
    cfg.streams = streams;
}

/// Безопасная миграция устаревшего `VkTurnConfig` к схеме `focsq` (`profiles[]`, `device_id`, `vk_auth_mode`/`vk_hash_mode`).
pub fn migrate_legacy_vkturn_config(cfg: &mut VkTurnConfig) {
    if cfg.device_id.trim().len() < 8 {
        cfg.device_id = crate::vkturn::deterministic_device_id();
    }

    if cfg.profiles.is_empty() && !cfg.peer.trim().is_empty() {
        let id = generate_uuid_v4();
        let power = normalize_vkturn_power(if cfg.streams == 0 { 20 } else { cfg.streams }, None);
        let cert_fp = (!cfg.server_cert_fingerprint.trim().is_empty())
            .then(|| cfg.server_cert_fingerprint.trim().to_string());
        cfg.profiles.push(VkTurnProfile {
            id: id.clone(),
            name: "Основной".to_string(),
            peer: cfg.peer.trim().to_string(),
            password: cfg.password.clone(),
            power,
            threads_limit: None,
            token: cfg.profile_token.clone().filter(|t| !t.trim().is_empty()),
            sub_uuid: None,
            subscription_url: None,
            cert_fingerprint: cert_fp,
        });
        cfg.active_profile_id = Some(id);
    }

    for p in &mut cfg.profiles {
        if p.id.trim().is_empty() {
            p.id = generate_uuid_v4();
        }
        p.power = normalize_vkturn_power(p.power, p.threads_limit);
    }

    if !cfg.profiles.is_empty() {
        let valid_active = cfg
            .active_profile_id
            .as_deref()
            .is_some_and(|id| cfg.profiles.iter().any(|p| p.id == id));
        if !valid_active {
            cfg.active_profile_id = Some(cfg.profiles[0].id.clone());
        }
    } else {
        cfg.active_profile_id = None;
    }

    // Самолечение рассинхрона (например, после Multi-WAN autotune до фикса):
    // effective_workers() при cfg.streams > 0 запускает ядро именно с cfg.streams,
    // поэтому при расхождении выравниваем power активного профиля под фактические потоки.
    if cfg.streams > 0 {
        set_vkturn_streams(cfg, cfg.streams);
    }

    let has_vk_token = cfg
        .vk_token
        .as_deref()
        .is_some_and(|t| !t.trim().is_empty());
    let has_profile_token = cfg
        .profile_token
        .as_deref()
        .is_some_and(|t| !t.trim().is_empty())
        || cfg
            .active_profile_id
            .as_deref()
            .and_then(|id| cfg.profiles.iter().find(|p| p.id == id))
            .and_then(|p| p.token.as_deref())
            .is_some_and(|t| !t.trim().is_empty());

    // Нормализация vk_auth_mode
    cfg.vk_auth_mode = match cfg.vk_auth_mode.trim().to_ascii_lowercase().as_str() {
        "auto_js" => "auto_js".to_string(),
        "vk_teams" => "vk_teams".to_string(),
        "legacy" => "legacy".to_string(),
        "vkcalls" => "vkcalls".to_string(),
        "" => if has_vk_token { "auto_js" } else { "vkcalls" }.to_string(),
        _ => "vkcalls".to_string(),
    };

    // Инвариант связки focsq: если vk_auth_mode == "auto_js", то vk_hash_mode принудительно "auto_js".
    if cfg.vk_auth_mode == "auto_js" {
        cfg.vk_hash_mode = "auto_js".to_string();
    } else {
        cfg.vk_hash_mode = match cfg.vk_hash_mode.trim().to_ascii_lowercase().as_str() {
            "auto_js" => "auto_js".to_string(),
            "auto_api" => "auto_api".to_string(),
            "manual" | "legacy" | "modern" => "manual".to_string(),
            "" | "auto" => {
                if cfg.auth_mode == "manual" && !cfg.links.is_empty() {
                    "manual".to_string()
                } else if has_vk_token || has_profile_token {
                    "auto_api".to_string()
                } else {
                    "manual".to_string()
                }
            }
            _ => "manual".to_string(),
        };
    }

    sync_vkturn_active_profile_mirror(cfg);
}

fn default_vk_hash_mode() -> String {
    "auto_api".to_string()
}

fn default_turn_transport() -> String {
    "auto".to_string()
}

fn default_vk_auth_mode() -> String {
    "vkcalls".to_string()
}

fn default_srtp_mode() -> String {
    "auto".to_string()
}

fn default_obfs_mode() -> String {
    "audio".to_string()
}

fn default_vk_fingerprint() -> String {
    "chrome".to_string()
}

fn default_gooby_strategy() -> String {
    "current".to_string()
}

impl Default for VkTurnConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            peer: String::new(),
            password: String::new(),
            links: Vec::new(),
            streams: 0,
            turn_transport: default_turn_transport(),
            auth_mode: "oauth".to_string(),
            vk_token: None,
            profile_token: None,
            vk_user_id: None,
            vk_user_name: None,
            vk_token_verified: false,
            device_id: String::new(),
            ban_disclaimer_accepted: false,
            // После отключения анонимных звонков (02.12.2026, error_code=960)
            // для новых конфигураций по умолчанию используется «Авто ВК» (auto_js).
            // Старые сохранённые JSON без этих полей при десериализации используют default_vk_*_mode().
            vk_auth_mode: "auto_js".to_string(),
            srtp_mode: default_srtp_mode(),
            obfs_mode: default_obfs_mode(),
            fingerprint: default_vk_fingerprint(),
            gooby_enabled: false,
            gooby_strategy: default_gooby_strategy(),
            turn_subnet: String::new(),
            custom_turn_ips: String::new(),
            generation_id: 0,
            vk_hash_mode: "auto_js".to_string(),
            allow_hash_redistribution: false,
            exact_workers: false,
            extra_threads: false,
            client_ids: Vec::new(),
            server_cert_fingerprint: String::new(),
            vk_js_bootstrap: String::new(),
            active_profile_id: None,
            profiles: Vec::new(),
            subscriptions: Vec::new(),
            allow_insecure_http_sub: false,
            domain_routing: false,
            exclude_ru_zones: false,
            template_domains: false,
            domain_whitelist: false,
            direct_domains: String::new(),
            ip_routing: false,
            ip_whitelist: false,
            direct_ips: String::new(),
            idle_auto_scale: false,
        }
    }
}

/// Платформы и сервисы для игрового режима.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct GamingPlatforms {
    pub discord: bool,
    pub steam: bool,
    pub playstation: bool,
    pub xbox: bool,
    pub battlenet: bool,
    pub epicgames: bool,
    pub ea: bool,
    pub riot: bool,
    pub supercell: bool,
    pub nintendo: bool,
    pub roblox: bool,
    pub category_games: bool,
}

impl Default for GamingPlatforms {
    fn default() -> Self {
        Self {
            discord: true,
            steam: true,
            playstation: true,
            xbox: true,
            battlenet: true,
            epicgames: true,
            ea: true,
            riot: true,
            supercell: true,
            nintendo: true,
            roblox: true,
            category_games: false,
        }
    }
}

/// Режим работы игрового маршрута. Compatibility направляет все новые
/// соединения выбранного устройства через отдельную группу Mihomo.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum GamingMode {
    #[default]
    Compatibility,
    BypassRu,
    SmartSplit,
    KnownServices,
}


/// Игровое LAN-устройство. MAC — постоянный идентификатор, IP/IPv6 — последний
/// известный адрес; перед активацией они обновляются по данным Keenetic.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(default)]
pub struct GamingDevice {
    pub mac: String,
    pub ip: String,
    pub ipv6: Vec<String>,
    pub name: String,
    pub enabled: bool,
    #[serde(default)]
    pub server: Option<String>,
}

/// Связь игрового режима с Zapret. Предыдущее состояние хранится только для
/// управляемого запуска, чтобы выключение игрового режима не меняло вручную
/// настроенный Zapret пользователя.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct GamingZapretPolicy {
    pub managed: bool,
    pub enabled: bool,
    pub preset: String,
    pub restore_previous_state: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_config: Option<ZapretConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_running: Option<bool>,
}

impl Default for GamingZapretPolicy {
    fn default() -> Self {
        Self {
            managed: true,
            enabled: false,
            preset: "gaming_compat".into(),
            restore_previous_state: true,
            previous_config: None,
            previous_running: None,
        }
    }
}

fn default_smart_idle_mins() -> u32 {
    60
}

/// Чистая проверка активности игрового устройства (Баг 17):
/// для современного формата (с признаком `enabled`) возвращает `dev.enabled`,
/// для устаревшего формата без признака явности (`has_explicit = false`) — `true`.
pub fn is_gaming_device_active(dev: &GamingDevice, has_explicit: bool) -> bool {
    if has_explicit {
        dev.enabled
    } else {
        true
    }
}

fn deserialize_gaming_devices<'de, D>(deserializer: D) -> Result<Vec<GamingDevice>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw_items: Vec<serde_json::Value> = serde::Deserialize::deserialize(deserializer)?;
    let single_legacy = raw_items.len() == 1
        && raw_items
            .first()
            .and_then(|v| v.as_object())
            .is_some_and(|obj| !obj.contains_key("enabled"));
    let mut devices = Vec::with_capacity(raw_items.len());
    for v in raw_items {
        let mut dev: GamingDevice =
            serde_json::from_value(v).map_err(serde::de::Error::custom)?;
        if single_legacy {
            dev.enabled = true;
        }
        devices.push(dev);
    }
    Ok(devices)
}

/// Настройки игрового режима (обход блокировок игр через VPS/Mihomo).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct GamingConfig {
    pub enabled: bool,
    pub mode: GamingMode,
    /// Выходной сервер: "Fastest", "PROXY", или имя конкретной ноды.
    pub target_server: String,
    /// Устройства, для которых действует игровой режим.
    #[serde(default, deserialize_with = "deserialize_gaming_devices")]
    pub devices: Vec<GamingDevice>,
    /// Флаги включения игровых платформ.
    pub platforms: GamingPlatforms,
    /// Дополнительные пользовательские домены.
    pub custom_domains: Vec<String>,
    /// Применять совместимый DNS redir-host, если конфигурация DNS поддерживает его.
    pub force_redir_host_for_devices: bool,
    /// Не использовать Fake-IP для известных игровых доменов.
    pub exclude_fake_ip_for_game_domains: bool,
    /// Автоматическое управление Zapret из Gaming Mode.
    pub zapret: GamingZapretPolicy,
    /// Устаревший флаг, сохраняется для чтения старых конфигов. Логика задаётся mode.
    pub smart_split: bool,
    /// Устаревший флаг, сохраняется для совместимости со старым config.json.
    pub fix_nat_fake_ip: bool,
    /// Умный игровой режим: авто-включение при обнаружении соединений к игровым серверам
    #[serde(default)]
    pub smart_mode: bool,
    /// Таймаут бездействия в минутах до авто-отключения (по умолчанию 60 минут)
    #[serde(default = "default_smart_idle_mins")]
    pub smart_idle_timeout_mins: u32,
    /// Список игнорируемых игровых соединений ("Не реагировать")
    #[serde(default)]
    pub ignored_game_conns: Vec<String>,
}

impl Default for GamingConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: GamingMode::Compatibility,
            target_server: "Fastest".into(),
            devices: Vec::new(),
            platforms: GamingPlatforms::default(),
            custom_domains: Vec::new(),
            force_redir_host_for_devices: false,
            exclude_fake_ip_for_game_domains: true,
            zapret: GamingZapretPolicy::default(),
            smart_split: true,
            fix_nat_fake_ip: true,
            smart_mode: false,
            smart_idle_timeout_mins: 60,
            ignored_game_conns: Vec::new(),
        }
    }
}

/// Пользовательская запись сайта для обхода DPI со связанными CDN серверами (/boost).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ZapretCustomEntry {
    pub domain: String,
    pub enabled: bool,
    pub cdns: Vec<String>,
}

impl Default for ZapretCustomEntry {
    fn default() -> Self {
        Self {
            domain: String::new(),
            enabled: true,
            cdns: Vec::new(),
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_agh_host() -> String {
    "127.0.0.1".to_string()
}

fn default_agh_http_port() -> u16 {
    3000
}

fn default_agh_dns_port() -> u16 {
    5354
}

fn default_agh_mode() -> String {
    "managed".to_string()
}

fn default_agh_upstream() -> Vec<String> {
    vec![
        format!("127.0.0.1:{}", crate::routing::DEFAULT_MIHOMO_DNS_PORT),
        "77.88.8.8".to_string(),
    ]
}

fn default_agh_config_path() -> String {
    "/opt/etc/AdGuardHome.yaml".to_string()
}

/// Настройки интеграции полнофункционального AdGuard Home.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct AdGuardConfig {
    pub enabled: bool,
    #[serde(default = "default_agh_host")]
    pub host: String,
    #[serde(default = "default_agh_http_port")]
    pub http_port: u16,
    #[serde(default = "default_agh_dns_port")]
    pub dns_port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    #[serde(default = "default_agh_mode")]
    pub integration_mode: String, // "managed" | "external"
    #[serde(default = "default_agh_upstream")]
    pub upstream_dns: Vec<String>,
    /// Защитный механизм отката транзакции при потере DNS
    #[serde(default = "default_true")]
    pub failsafe_rollback: bool,
    /// Путь к файлу конфигурации AdGuardHome.yaml (для managed-режима и бэкапов)
    #[serde(default = "default_agh_config_path")]
    pub config_path: String,
    /// Пользователь явно включал/выключал интеграцию (или сторож один раз подхватил работающий AGH):
    /// после этого watchdog больше не включает интеграцию сам (баг 116).
    #[serde(default)]
    pub integration_choice_locked: bool,
}

impl Default for AdGuardConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            host: default_agh_host(),
            http_port: default_agh_http_port(),
            dns_port: default_agh_dns_port(),
            username: None,
            password: None,
            integration_mode: default_agh_mode(),
            upstream_dns: default_agh_upstream(),
            failsafe_rollback: true,
            config_path: default_agh_config_path(),
            integration_choice_locked: false,
        }
    }
}

/// Устройство в режиме белых списков (100% туннель + отечественные сервисы напрямую).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct WhitelistDevice {
    pub mac: String,
    pub ip: String,
    pub enabled: bool,
    #[serde(default)]
    pub name: Option<String>,
    /// Закреплённая выходная нода устройства (BS-PIN): трафик устройства идёт
    /// через указанную ноду и не зависит от переключений Failover сервера БС.
    /// None/пусто — следовать общему серверу режима БС.
    #[serde(default)]
    pub server: Option<String>,
}

impl Default for WhitelistDevice {
    fn default() -> Self {
        Self {
            mac: String::new(),
            ip: String::new(),
            enabled: true,
            name: None,
            server: None,
        }
    }
}

/// Стратегия маршрутизации при активном сервере белых списков
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WhitelistStrategy {
    /// Специальный режим Белых списков XKeen Route: 100% трафик устройств в туннель, 376 отечественных сайтов DIRECT
    #[default]
    #[serde(alias = "strict_xkeen")]
    StrictXKeen,
    /// Стандартная маршрутизация сервера (обычные правила и проксирование)
    Standard,
}

/// Источник активации режима белых списков (баг 107, 38).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WhitelistEnabledBy {
    /// Включено пользователем вручную через UI / API / бот для всей сети
    #[default]
    Manual,
    /// Включено автоматически модулем failover при переходе на узел [БС]
    Failover,
    /// Включено выборочно для списка устройств (баг 38)
    Devices,
}

/// Настройки выделенного режима белых списков (Белые списки: 376 отечественных доменов напрямую, прокси-туннель).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct WhitelistConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub enabled_by: WhitelistEnabledBy,
    #[serde(default = "default_true")]
    pub auto_by_failover: bool,
    #[serde(default)]
    pub strategy: WhitelistStrategy,
    #[serde(default)]
    pub target_server: Option<String>,
    #[serde(default = "default_true")]
    pub follow_failover: bool,
    #[serde(default)]
    pub excluded_devices: Vec<String>,
    /// Кэш последних известных IPv4 для MAC из excluded_devices (баг 2)
    #[serde(default)]
    pub excluded_last_ips: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub devices: Vec<WhitelistDevice>,
    #[serde(default)]
    pub gaming_suspended: bool,
    #[serde(default)]
    pub custom_domains: Vec<String>,
    /// Домены из «Базового каталога РФ», которые пользователь явно переключил «через 🛡️ БС» (по умолчанию все идут DIRECT)
    #[serde(default)]
    pub proxy_catalog_domains: Vec<String>,
}

impl Default for WhitelistConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            enabled_by: WhitelistEnabledBy::Manual,
            auto_by_failover: true,
            strategy: WhitelistStrategy::StrictXKeen,
            target_server: None,
            follow_failover: true,
            excluded_devices: Vec::new(),
            excluded_last_ips: std::collections::HashMap::new(),
            devices: Vec::new(),
            gaming_suspended: false,
            custom_domains: Vec::new(),
            proxy_catalog_domains: Vec::new(),
        }
    }
}

/// Описание несовместимой комбинации флагов для одного устройства (Баг 65).
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct DeviceConflict {
    pub device_id: String,
    pub reason: String,
}

fn device_matches_excluded(mac: &str, ip: &str, excluded: &[String], last_ips: &std::collections::HashMap<String, String>) -> bool {
    let mac_trim = mac.trim();
    let ip_trim = ip.trim();
    if excluded.iter().any(|ex| {
        let ex = ex.trim();
        (!mac_trim.is_empty() && ex.eq_ignore_ascii_case(mac_trim))
            || (!ip_trim.is_empty() && ex.eq_ignore_ascii_case(ip_trim))
    }) {
        return true;
    }
    if !mac_trim.is_empty() {
        if let Some(cached_ip) = last_ips.get(&mac_trim.to_lowercase()) {
            if !cached_ip.trim().is_empty() && excluded.iter().any(|ex| ex.trim().eq_ignore_ascii_case(cached_ip.trim())) {
                return true;
            }
        }
    }
    false
}

/// Единая чистая проверка несовместимых комбинаций флагов устройств (Баг 65).
pub fn device_conflicts(cfg: &AppConfig) -> Vec<DeviceConflict> {
    let mut conflicts = Vec::new();
    if !cfg.whitelist.enabled {
        return conflicts;
    }

    let excluded = &cfg.whitelist.excluded_devices;
    let last_ips = &cfg.whitelist.excluded_last_ips;

    if cfg.gaming.enabled {
        for dev in &cfg.gaming.devices {
            if !is_gaming_device_active(dev, true) {
                continue;
            }
            if device_matches_excluded(&dev.mac, &dev.ip, excluded, last_ips) {
                let id = if !dev.ip.trim().is_empty() { dev.ip.trim() } else { dev.mac.trim() };
                let label = if dev.name.trim().is_empty() { id } else { dev.name.trim() };
                conflicts.push(DeviceConflict {
                    device_id: id.to_string(),
                    reason: format!(
                        "Устройство «{label}» ({id}) нельзя одновременно держать в игровом режиме и исключать из режима белых списков (БС): исключение БС подавляет игровую цепочку."
                    ),
                });
            }
        }
    }

    for dev in &cfg.whitelist.devices {
        let srv = dev.server.as_deref().map(str::trim).unwrap_or("");
        if srv.is_empty() {
            continue;
        }
        if device_matches_excluded(&dev.mac, &dev.ip, excluded, last_ips) {
            let id = if !dev.ip.trim().is_empty() { dev.ip.trim() } else { dev.mac.trim() };
            let label = dev.name.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(id);
            conflicts.push(DeviceConflict {
                device_id: id.to_string(),
                reason: format!(
                    "Устройство «{label}» ({id}) не может одновременно быть исключено из БС и иметь закреплённый узел ({srv})."
                ),
            });
        }
    }

    conflicts
}

/// Форматирует список конфликтов в понятное сообщение для пользователя.
pub fn format_device_conflicts(conflicts: &[DeviceConflict]) -> String {
    conflicts
        .iter()
        .map(|c| c.reason.as_str())
        .collect::<Vec<_>>()
        .join("; ")
}

/// Нормализует введенный адрес сайта в чистый FQDN (домен без протокола, порта, пути, query, www и концевых точек).
pub fn normalize_domain(input: &str) -> String {
    let lower = input.trim().to_lowercase();
    let no_proto = if let Some(idx) = lower.find("://") {
        &lower[idx + 3..]
    } else {
        &lower
    };
    let host_part = no_proto
        .split('/')
        .next()
        .unwrap_or("")
        .split('?')
        .next()
        .unwrap_or("")
        .split('#')
        .next()
        .unwrap_or("");
    let no_user = host_part.split('@').next_back().unwrap_or(host_part);
    let no_port = no_user.split(':').next().unwrap_or(no_user);
    let clean = no_port
        .trim_start_matches("www.")
        .trim_matches(|c: char| c == '.' || c.is_whitespace());
    clean.to_string()
}

/// Проверяет корректность публичного домена для обхода цензуры (исключает локальные сети, IP-адреса и спецсимволы).
pub fn is_valid_domain(domain: &str) -> bool {
    if domain.is_empty() || domain.len() > 253 {
        return false;
    }
    if domain == "localhost"
        || domain.ends_with(".local")
        || domain.ends_with(".lan")
        || domain.ends_with(".internal")
        || domain.ends_with(".onion")
    {
        return false;
    }
    // Отклоняем IP-адреса (IPv4 / IPv6) — они не должны попадать в SNI hostlist
    if domain.parse::<std::net::IpAddr>().is_ok() {
        return false;
    }
    if !domain.contains('.') {
        return false;
    }
    for label in domain.split('.') {
        if label.is_empty() || label.len() > 63 {
            return false;
        }
        if label.starts_with('-') || label.ends_with('-') {
            return false;
        }
        if !label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return false;
        }
    }
    true
}

/// Проверяет, является ли строка корректным IPv4/IPv6 адресом или CIDR нотацией (например, 192.168.1.1, 10.0.0.0/24, 2001:db8::1/128).
pub fn is_valid_ip_or_cidr(s: &str) -> bool {
    let clean = s.trim();
    if clean.is_empty() {
        return false;
    }
    if clean.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    if let Some((addr_str, prefix_str)) = clean.split_once('/') {
        if let Ok(addr) = addr_str.trim().parse::<std::net::IpAddr>() {
            if let Ok(prefix) = prefix_str.trim().parse::<u8>() {
                if (addr.is_ipv4() && prefix <= 32) || (addr.is_ipv6() && prefix <= 128) {
                    return true;
                }
            }
        }
    }
    false
}

/// Проверяет, попадает ли IP-адрес в указанную CIDR-подсеть (например, "192.168.2.63" в "192.168.0.0/16").
pub fn ip_matches_cidr(ip_str: &str, cidr_str: &str) -> bool {
    let Ok(ip) = ip_str.trim().parse::<std::net::IpAddr>() else { return false; };
    let clean = cidr_str.trim();
    if let Ok(target_ip) = clean.parse::<std::net::IpAddr>() {
        return ip == target_ip;
    }
    if let Some((addr_str, prefix_str)) = clean.split_once('/') {
        let (Ok(net), Ok(prefix)) = (addr_str.trim().parse::<std::net::IpAddr>(), prefix_str.trim().parse::<u8>()) else {
            return false;
        };
        match (net, ip) {
            (std::net::IpAddr::V4(net), std::net::IpAddr::V4(ip_v4)) if prefix <= 32 => {
                let mask = if prefix == 0 { 0u32 } else { !0u32 << (32 - prefix) };
                return (u32::from(net) & mask) == (u32::from(ip_v4) & mask);
            }
            // BUG-132: IPv6 CIDR (u128-маска)
            (std::net::IpAddr::V6(net), std::net::IpAddr::V6(ip_v6)) if prefix <= 128 => {
                let mask = if prefix == 0 { 0u128 } else { !0u128 << (128 - prefix) };
                return (u128::from(net) & mask) == (u128::from(ip_v6) & mask);
            }
            _ => {}
        }
    }
    false
}

/// Проверяет, является ли строка корректным аппаратным MAC-адресом (например, "AA:BB:CC:DD:EE:FF" или "aa-bb-cc-dd-ee-ff").
pub fn is_valid_mac(s: &str) -> bool {
    let clean = s.trim();
    let parts: Vec<&str> = if clean.contains(':') {
        clean.split(':').collect()
    } else if clean.contains('-') {
        clean.split('-').collect()
    } else {
        return false;
    };
    if parts.len() != 6 {
        return false;
    }
    parts.iter().all(|part| part.len() == 2 && part.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Строгая проверка идентификатора провайдера/подписки для предотвращения Path Traversal и инъекций.
/// Разрешены только символы [a-zA-Z0-9_-], длина 1..=64, запрещены '..', '/', '\'.
pub fn is_valid_provider_id(id: &str) -> bool {
    let s = id.trim();
    if s.is_empty() || s.len() > 64 {
        return false;
    }
    if s.contains("..") || s.contains('/') || s.contains('\\') {
        return false;
    }
    s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn default_zapret_device_mode_legacy() -> String {
    "all_except_excluded".to_string()
}

/// Умные режимы и гибридная маршрутизация Zapret DPI.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ZapretConfig {
    pub enabled: bool,
    /// Гибридный режим: YouTube -> DIRECT (максимальная скорость с локальных кэшей GGC без расхода VPS)
    pub hybrid_youtube: bool,
    /// Гибридный режим: Discord -> DIRECT (минимальный пинг, прямые шлюзы)
    pub hybrid_discord: bool,
    /// Перехват голосовых каналов Discord (UDP 50000:65535) в iptables
    pub discord_voice_udp: bool,
    /// Турбо-десинхронизация YouTube (disorder2 вместо split2)
    pub youtube_turbo: bool,
    /// Универсальный обход DPI (fake,split2 на портах 80,443)
    pub general_bypass: bool,
    /// Агрессивный режим DPI для жестких ТСПУ (seqovl=1, midsld, badseq)
    pub aggressive_dpi: bool,
    /// Принудительная изоляция заблокированных ресурсов (ChatGPT, Claude, X/Twitter, Instagram) через PROXY
    pub isolated_proxy: bool,
    /// Прямой обход GitHub (github.com, raw, assets, codeload, api)
    pub bypass_github: bool,
    /// Прямой обход популярных трекеров (RuTracker, Kinozal, Rutor, Flibusta, NNMClub)
    pub bypass_torrents: bool,
    /// Прямой обход 18+ контента (Pornhub, Xvideos, XHamster, XNXX, RedTube, YouPorn)
    pub bypass_adult: bool,
    /// Пользовательские сайты с автоматическим обнаружением CDN (/boost)
    pub custom_entries: Vec<ZapretCustomEntry>,
    /// Кастомные аргументы nfqws (сохраняются при установке пресетов)
    pub custom_args: Option<String>,
    /// Специальный профиль «Smart TV / Кинотеатр» (блокировка UDP 443 + оптимизация GGC)
    pub smart_tv_mode: bool,
    /// Включено ли автообновление списков (Community Hostlists)
    pub community_hostlist_enabled: bool,
    /// URL внешнего списка (community antizapret / custom hostlist)
    pub community_hostlist_url: String,
    /// Автоматическое обновление списка
    pub community_hostlist_auto_update: bool,
    /// Дата и время последнего обновления списка
    pub community_hostlist_last_updated: Option<String>,
    /// Количество доменов в community hostlist
    pub community_hostlist_count: usize,
    /// Режим выбора устройств для Zapret: "selected" (opt-in по умолчанию) или "all_except_excluded" (legacy opt-out)
    #[serde(default = "default_zapret_device_mode_legacy")]
    pub device_mode: String,
    /// Включённые в Zapret устройства (по IP или MAC) при device_mode = "selected"
    #[serde(default)]
    pub included_devices: Vec<String>,
    /// Исключенные устройства из перехвата Zapret (по IP или MAC): для них Zapret выключен
    pub excluded_devices: Vec<String>,
    /// Выбранный движок DPI: "v2" (Modern Zapret 2.0 nfqws2 + Lua) или "v1" (Legacy Zapret 1.x nfqws)
    pub engine: String,
    /// Отметка времени последней проверки обновлений Zapret (5:00 утра раз в сутки)
    #[serde(default)]
    pub last_update_check: Option<String>,
    /// Доступно ли обновление для Zapret
    #[serde(default)]
    pub update_available: bool,
    /// Последняя доступная версия Zapret
    #[serde(default)]
    pub latest_version: Option<String>,
    /// Накопленный спасённый трафик на VPS за период (байты)
    #[serde(default)]
    pub period_saved_bytes: u64,
}

impl Default for ZapretConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hybrid_youtube: true,
            hybrid_discord: true,
            discord_voice_udp: true,
            youtube_turbo: true,
            general_bypass: true,
            aggressive_dpi: false,
            isolated_proxy: true,
            bypass_github: true,
            bypass_torrents: true,
            bypass_adult: true,
            custom_entries: Vec::new(),
            custom_args: None,
            smart_tv_mode: false,
            community_hostlist_enabled: false,
            community_hostlist_url: "https://raw.githubusercontent.com/zapret-info/z-block/master/hosts.txt".to_string(),
            community_hostlist_auto_update: false,
            community_hostlist_last_updated: None,
            community_hostlist_count: 0,
            device_mode: "selected".to_string(),
            included_devices: Vec::new(),
            excluded_devices: Vec::new(),
            engine: "v2".to_string(),
            last_update_check: None,
            update_available: false,
            latest_version: None,
            period_saved_bytes: 0,
        }
    }
}

/// Расписание работы устройства (блокировка/прокси/direct по времени).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct DeviceSchedule {
    pub id: String,
    pub ip: String,
    pub enabled: bool,
    pub time_start: String, // "23:00"
    pub time_end: String,   // "07:00"
    pub days: Vec<u8>,      // 1..=7 (1=Пн, 7=Вс)
    pub action: String,     // "block" | "direct" | "proxy"
    pub target_server: Option<String>,
}

impl Default for DeviceSchedule {
    fn default() -> Self {
        Self {
            id: String::new(),
            ip: String::new(),
            enabled: true,
            time_start: "23:00".into(),
            time_end: "07:00".into(),
            days: vec![1, 2, 3, 4, 5, 6, 7],
            action: "block".into(),
            target_server: None,
        }
    }
}

/// Настройки обхода блокировки Google Antigravity / Cloud Code API.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct AntigravityConfig {
    pub enabled: bool,
    pub mode: String, // "auto" | "direct" | "vpn" | "proxy"
    pub proxy_port: u16,
    pub proxy_enabled: bool,
    pub health_check_interval: u64,
    pub wan_interface: String,
    pub vpn_interface: String,
    pub own_proxy: String,
    pub targets: Vec<String>,
}

impl Default for AntigravityConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: "auto".into(),
            proxy_port: 53129,
            proxy_enabled: true,
            health_check_interval: 120,
            wan_interface: "apcli1".into(),
            vpn_interface: "nwg0".into(),
            own_proxy: String::new(),
            targets: vec![
                "cloudcode-pa.googleapis.com".into(),
            ],
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            rci: RciConfig::default(),
            mihomo: MihomoConfig::default(),
            failover: FailoverConfig::default(),
            refresh_interval_sec: 10,
            ignore_servers: Vec::new(),
            provider_filters: std::collections::BTreeMap::new(),
            device_routing: std::collections::BTreeMap::new(),
            device_domain_rules: std::collections::BTreeMap::new(),
            direct_domains: Vec::new(),
            force_domains: Vec::new(),
            system: SystemConfig::default(),
            logs: LogsConfig::default(),
            auth: AuthConfig::default(),
            notifications: NotificationsConfig::default(),
            provider_aliases: std::collections::BTreeMap::new(),
            antigravity: AntigravityConfig::default(),
            flow_server: None,
            disabled_providers: Vec::new(),
            flow_auto_select: false,
            adblock_enabled: false,
            schedules: Vec::new(),
            zapret: ZapretConfig::default(),
            gaming: GamingConfig::default(),
            adguard: AdGuardConfig::default(),
            server_aliases: std::collections::HashMap::new(),
            whitelist_servers: Vec::new(),
            normal_servers: Vec::new(),
            whitelist_providers: Vec::new(),
            whitelist: WhitelistConfig::default(),
            mobile_provider_urls: std::collections::HashMap::new(),
            mobile_provider_hwids: std::collections::HashMap::new(),
            vkturn: VkTurnConfig::default(),
            multiwan: MultiWanConfig::default(),
            server: ServerConfig::default(),
            routing_presets: RoutingPresetsConfig::default(),
            fleet: FleetConfig::default(),
        }
    }
}

impl AppConfig {
    pub fn adguard_url(&self) -> String {
        format!("http://{}:{}", self.adguard.host, self.adguard.http_port)
    }

    pub fn base_url(&self) -> String {
        let scheme = if self.rci.use_https { "https" } else { "http" };
        format!("{}://{}:{}", scheme, self.rci.host, self.rci.port)
    }

    pub fn mihomo_url(&self) -> String {
        format!("http://{}:{}", self.mihomo.host, self.mihomo.port)
    }

    pub fn mihomo_proxy_url(&self) -> String {
        let port = if !self.mihomo.config_path.trim().is_empty()
            && std::path::Path::new(&self.mihomo.config_path).exists()
        {
            crate::routing::mihomo_mixed_port_from_path(&self.mihomo.config_path)
        } else {
            self.mihomo.mixed_port
        };
        let effective = if port > 0 { port } else { self.mihomo.mixed_port };
        format!("http://{}:{}", self.mihomo.host, effective)
    }

    pub fn health_check_url(&self) -> &str {
        let u = self.mihomo.health_check_url.trim();
        if u.is_empty() {
            "http://www.gstatic.com/generate_204"
        } else {
            u
        }
    }

    pub fn health_check_url_encoded(&self) -> String {
        crate::mihomo::urlencoding_lite(self.health_check_url())
    }
}

/// Рекурсивный merge: значения из `over` поверх `base` (объекты мержатся, остальное заменяется).
pub fn merge_value(base: &mut serde_json::Value, over: &serde_json::Value) {
    match (base, over) {
        (serde_json::Value::Object(base_map), serde_json::Value::Object(over_map)) => {
            for (k, v) in over_map {
                // Если значение замаскировано звездочками, не перезаписываем существующий секрет
                if v.as_str() == Some("******") {
                    continue;
                }
                match base_map.get_mut(k) {
                    Some(slot) => merge_value(slot, v),
                    None => {
                        base_map.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (slot, over) => {
            if over.as_str() != Some("******") {
                *slot = over.clone();
            }
        }
    }
}

/// Строгий парсинг конфига. Возвращает Err, если JSON некорректен или структура невалидна.
pub fn parse_config_strict(content: &str) -> Result<AppConfig, String> {
    let over: serde_json::Value = serde_json::from_str(content)
        .map_err(|e| format!("Некорректный JSON конфигурации: {e}"))?;
    let mut base = serde_json::to_value(AppConfig::default()).unwrap_or_default();
    merge_value(&mut base, &over);
    let mut cfg: AppConfig = serde_json::from_value(base)
        .map_err(|e| format!("Некорректная структура конфигурации: {e}"))?;
    cfg.failover.migrate_priority();
    // Умная миграция серверов БС из priority_chain в bs_priority_chain через единый детектор (Баг 132)
    let cfg_snapshot = cfg.clone();
    cfg.failover.migrate_chains_with_full_whitelist(|s| {
        crate::whitelist_tags::is_whitelist_chain_entry(s, &cfg_snapshot)
    });
    migrate_legacy_vkturn_config(&mut cfg.vkturn);
    cfg.provider_filters.clear();
    Ok(cfg)
}

/// Проверка безопасности пути к init-скрипту (разрешены только пути в /opt/ и символы [a-zA-Z0-9_\-\./])
pub fn is_valid_init_script_path(path: &str) -> bool {
    let p = path.trim();
    if !p.starts_with("/opt/") || p.contains("..") {
        return false;
    }
    !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' || c == '/')
}

/// Проверка безопасности пути к бинарнику xkeen-route (баг 125).
/// Путь должен быть абсолютным, строго под /opt/, без '..', имя файла начинается с 'xkeen-route',
/// и это либо текущий запущенный exe, либо один из стандартных путей (/opt/sbin/xkeen-route, /opt/bin/xkeen-route).
pub fn is_valid_xkeen_bin_path(path: &str) -> bool {
    let p = path.trim();
    if !p.starts_with("/opt/") || p.contains("..") {
        return false;
    }
    if p.is_empty() || !p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' || c == '/') {
        return false;
    }
    let p_path = std::path::Path::new(p);
    let file_name = match p_path.file_name().and_then(|n| n.to_str()) {
        Some(name) => name,
        None => return false,
    };
    if !file_name.starts_with("xkeen-route") {
        return false;
    }

    // Допустимые стандартные пути
    if p == "/opt/sbin/xkeen-route" || p == "/opt/bin/xkeen-route" {
        return true;
    }

    // Либо путь совпадает с текущим запущенным исполняемым файлом
    if let Ok(current_exe) = std::env::current_exe() {
        if let Some(cur_str) = current_exe.to_str() {
            if cur_str == p {
                return true;
            }
        }
    }

    false
}

/// Извлечение строкового поля из синтаксически поврежденного JSON через поиск подстроки
pub fn extract_string_field_fallback(content: &str, field_name: &str) -> Option<String> {
    let key = format!("\"{field_name}\"");
    let mut search_from = 0usize;
    while let Some(rel) = content[search_from..].find(&key) {
        let key_pos = search_from + rel;
        search_from = key_pos + key.len();
        let after_key = content[search_from..].trim_start();
        // BUG-132: пропускаем вхождения, где после ключа нет `: "..."`.
        let Some(after_colon) = after_key.strip_prefix(':') else { continue };
        let Some(after_start_quote) = after_colon.trim_start().strip_prefix('"') else { continue };
        // Считываем до первой неэкранированной кавычки, раскрывая экранирование.
        let mut val = String::new();
        let mut chars = after_start_quote.chars();
        let mut closed = false;
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some('n') => val.push('\n'),
                    Some('t') => val.push('\t'),
                    Some('r') => val.push('\r'),
                    Some(other) => val.push(other),
                    None => break,
                },
                '"' => {
                    closed = true;
                    break;
                }
                other => val.push(other),
            }
        }
        if closed && !val.is_empty() {
            return Some(val);
        }
        if closed {
            return None;
        }
    }
    None
}

pub(crate) fn parse_config_content(content: &str, path_display: &str) -> AppConfig {
    match parse_config_strict(content) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("[ERROR] {}: {err}", path_display);
            // Пытаемся восстановить секцию auth, чтобы ни при каких условиях не отключить авторизацию
            let mut fallback = AppConfig::default();
            let mut preserved_auth = false;

            if let Ok(over) = serde_json::from_str::<serde_json::Value>(content) {
                if let Some(auth_val) = over.get("auth") {
                    if let Ok(auth) = serde_json::from_value::<AuthConfig>(auth_val.clone()) {
                        fallback.auth = auth;
                        preserved_auth = true;
                    }
                }
            }

            // Если JSON был поврежден на уровне синтаксиса, но содержал следы включенной auth
            if !preserved_auth && (content.contains("\"password_hash\"") || content.contains("\"auth\"")) {
                eprintln!("[SECURITY] Обнаружены следы авторизации в поврежденном конфиге! Сохраняем защитный режим auth.");
                fallback.auth.enabled = true;
                if let Some(hash) = extract_string_field_fallback(content, "password_hash") {
                    fallback.auth.password_hash = hash;
                }
                if let Some(salt) = extract_string_field_fallback(content, "salt") {
                    fallback.auth.salt = salt;
                }
                if let Some(secret) = extract_string_field_fallback(content, "session_secret") {
                    fallback.auth.session_secret = secret;
                }
            }

            fallback
        }
    }
}

/// Путь резервной копии последнего рабочего конфига: config.json → config.json.bak (баг 130).
pub fn backup_path(path: &Path) -> std::path::PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "config.json".into());
    path.with_file_name(format!("{name}.bak"))
}

/// Путь для сохранения повреждённого файла конфига: config.json → config.json.corrupted.<ts>.bak (баг 130).
pub fn corrupted_backup_path(path: &Path, ts: u64) -> std::path::PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "config.json".into());
    path.with_file_name(format!("{name}.corrupted.{ts}.bak"))
}

fn load_backup(path: &Path) -> Option<AppConfig> {
    let content = std::fs::read_to_string(backup_path(path)).ok()?;
    match parse_config_strict(&content) {
        Ok(c) => {
            eprintln!("[WARN] Конфиг {} повреждён — восстановлена последняя рабочая копия {}", path.display(), backup_path(path).display());
            Some(c)
        }
        Err(_) => None,
    }
}

static WRITE_SYNCED_NONCE: portable_atomic::AtomicU64 = portable_atomic::AtomicU64::new(0);

fn rename_with_win_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut last_err = None;
    for attempt in 0..4u32 {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if cfg!(windows) && e.kind() == std::io::ErrorKind::PermissionDenied && attempt < 3 => {
                last_err = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(5 * (attempt as u64 + 1)));
            }
            Err(e) => return Err(e),
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("rename failed")))
}

fn write_file_synced(path: &Path, content: &str) -> std::io::Result<()> {
    use std::io::Write;
    let nonce = WRITE_SYNCED_NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_file_name(format!(
        "{}.{}.{}.tmp",
        path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        std::process::id(),
        nonce
    ));
    let write_res: std::io::Result<()> = (|| {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(content.as_bytes())?;
        f.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = rename_with_win_retry(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// Загрузка при старте панели (баг 130): если config.json разобрался без ошибок — обновляем резервную
/// копию config.json.bak, чтобы при следующем повреждении было что восстановить.
pub fn load_and_refresh_backup(path: &Path) -> AppConfig {
    if let Ok(content) = std::fs::read_to_string(path) {
        if parse_config_strict(&content).is_ok() {
            if let Err(e) = write_file_synced(&backup_path(path), &content) {
                eprintln!("[WARN] Не удалось обновить резервную копию конфига: {e}");
            }
        }
    }
    load(path)
}

/// Синхронная загрузка конфига с deep-merge поверх дефолтов (для инициализации CLI/main).
pub fn load(path: &Path) -> AppConfig {
    if !path.exists() {
        return AppConfig::default();
    }
    match std::fs::read_to_string(path) {
        Ok(content) => {
            match parse_config_strict(&content) {
                Ok(c) => c,
                Err(err) => {
                    eprintln!("[ERROR] Поврежденный файл конфигурации {}: {err}", path.display());
                    let ts = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let corr_path = corrupted_backup_path(path, ts);
                    let _ = std::fs::copy(path, &corr_path);
                    eprintln!("[INFO] Создан бэкап поврежденного конфига: {}", corr_path.display());
                    // AUDIT-023: сначала пробуем .bak; без .bak и при пустом password_hash не включаем auth.enabled=true (иначе вечный lockout)
                    load_backup(path).unwrap_or_else(|| {
                        let mut fallback = parse_config_content(&content, &path.display().to_string());
                        if fallback.auth.enabled && fallback.auth.password_hash.trim().is_empty() {
                            eprintln!("[SECURITY] Повреждённый конфиг без password_hash: отключаем auth.enabled во избежание lockout.");
                            fallback.auth.enabled = false;
                        }
                        fallback
                    })
                }
            }
        }
        Err(e) => {
            eprintln!("[ERROR] Не удалось прочитать существующий конфиг {}: {e}", path.display());
            load_backup(path).unwrap_or_default()
        }
    }
}

/// Сохранение конфига атомарно (tmp + rename).
pub async fn save(path: &Path, cfg: &AppConfig) -> Result<(), String> {
    // BUG-11: Блокировка стирания пароля при включенной авторизации
    if cfg.auth.enabled && cfg.auth.password_hash.trim().is_empty() {
        return Err("Отказ сохранения: попытка сохранить включенную авторизацию с пустым хэшем пароля".to_string());
    }

    let mut cfg_to_save = cfg.clone();
    cfg_to_save.provider_filters.clear();
    let serialized = serde_json::to_string_pretty(&cfg_to_save).map_err(|e| e.to_string())?;
    // Flash Wear Protection: не пишем на флеш-память роутера при идентичном содержимом.
    if let Ok(existing) = tokio::fs::read_to_string(path).await {
        if existing == serialized {
            return Ok(());
        }
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let _ = tokio::fs::create_dir_all(parent).await;

    let ts_nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq_nonce = WRITE_SYNCED_NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_name = format!("config.{}.{}.{}.tmp", std::process::id(), ts_nonce, seq_nonce);
    let tmp = parent.join(tmp_name);

    // Баг 94: данные сбрасываются на диск (fsync) до rename, затем fsync каталога —
    // иначе при потере питания на роутере оставался пустой config.json.
    let write_res: Result<(), String> = async {
        use tokio::io::AsyncWriteExt;
        let mut opts = tokio::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp).await.map_err(|e| e.to_string())?;
        f.write_all(serialized.as_bytes()).await.map_err(|e| e.to_string())?;
        f.flush().await.map_err(|e| e.to_string())?;
        f.sync_all().await.map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = tokio::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)).await;
        }
        Ok(())
    }
    .await;
    if let Err(e) = write_res {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(e);
    }
    // Баг 130 + BUG-073: перед заменой сохраняем предыдущую ХОРОШУЮ версию в .bak в spawn_blocking
    // с уникальным nonce tmp-файла, не блокируя Tokio worker thread на fsync.
    if let Ok(prev_content) = tokio::fs::read_to_string(path).await {
        if parse_config_strict(&prev_content).is_ok() {
            let bak_path = backup_path(path);
            let bak_res = tokio::task::spawn_blocking(move || write_file_synced(&bak_path, &prev_content)).await;
            match bak_res {
                Ok(Ok(())) => {}
                Ok(Err(e)) => eprintln!("[WARN] Не удалось обновить .bak перед сохранением конфига: {e}"),
                Err(e) => eprintln!("[WARN] Сбой задачи обновления .bak: {e}"),
            }
        }
    }
    #[cfg(windows)]
    let rename_res = {
        let mut res = tokio::fs::rename(&tmp, path).await;
        for attempt in 0..3u64 {
            match &res {
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                    tokio::time::sleep(std::time::Duration::from_millis(5 * (attempt + 1))).await;
                    res = tokio::fs::rename(&tmp, path).await;
                }
                _ => break,
            }
        }
        res
    };
    #[cfg(not(windows))]
    let rename_res = tokio::fs::rename(&tmp, path).await;
    if let Err(e) = rename_res {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(e.to_string());
    }
    #[cfg(unix)]
    {
        let parent_owned = parent.to_path_buf();
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(dir) = std::fs::File::open(&parent_owned) {
                let _ = dir.sync_all();
            }
        })
        .await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Асинхронная загрузка конфига (используется в юнит-тестах).
    async fn load_async(path: &Path) -> AppConfig {
        match tokio::fs::read_to_string(path).await {
            Ok(content) => match parse_config_strict(&content) {
                Ok(c) => c,
                Err(err) => {
                    eprintln!("[ERROR] Поврежденный файл конфигурации {}: {err}", path.display());
                    let ts = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let backup_path = path.with_extension(format!("corrupted.{ts}.bak"));
                    let _ = tokio::fs::copy(path, &backup_path).await;
                    parse_config_content(&content, &path.display().to_string())
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => AppConfig::default(),
            Err(e) => {
                eprintln!("[ERROR] Не удалось прочитать существующий конфиг {}: {e}", path.display());
                AppConfig::default()
            }
        }
    }

    #[test]
    fn deep_merge_overrides_only_given_fields() {
        let mut base = serde_json::json!({
            "failover": { "enabled": false, "ping_threshold_ms": 300 },
            "refresh_interval_sec": 10
        });
        merge_value(&mut base, &serde_json::json!({ "failover": { "enabled": true } }));
        assert_eq!(base["failover"]["enabled"], serde_json::json!(true));
        assert_eq!(base["failover"]["ping_threshold_ms"], serde_json::json!(300));
        assert_eq!(base["refresh_interval_sec"], serde_json::json!(10));
    }

    #[test]
    fn partial_config_fills_defaults() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("xr-test-config-{}-{}.json", std::process::id(), nonce));
        std::fs::write(&path, r#"{"failover": {"enabled": true}}"#).unwrap();
        let cfg = load(&path);
        assert!(cfg.failover.enabled);
        assert_eq!(cfg.failover.ping_threshold_ms, 300);
        assert_eq!(cfg.rci.port, 79);
        assert_eq!(cfg.mihomo.port, 9090);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn save_and_load_roundtrip() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("xr-test-config2-{}-{}.json", std::process::id(), nonce));
        let mut cfg = AppConfig::default();
        cfg.failover.ping_threshold_ms = 250;
        cfg.mihomo.secret = "s3cret".into();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(save(&path, &cfg)).unwrap();
        let loaded = load(&path);
        assert_eq!(loaded.failover.ping_threshold_ms, 250);
        assert_eq!(loaded.mihomo.secret, "s3cret");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn load_broken_json_returns_default() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("xr-test-broken-{}-{}.json", std::process::id(), nonce));
        std::fs::write(&path, "{ invalid json structure ...").unwrap();
        let cfg = load(&path);
        assert_eq!(cfg.refresh_interval_sec, 10);
        assert_eq!(cfg.rci.port, 79);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn load_async_roundtrip() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("xr-test-async-cfg-{}-{}.json", std::process::id(), nonce));
        let cfg = AppConfig {
            refresh_interval_sec: 42,
            ..Default::default()
        };
        save(&path, &cfg).await.unwrap();
        let loaded = load_async(&path).await;
        assert_eq!(loaded.refresh_interval_sec, 42);
        let _ = tokio::fs::remove_file(&path).await;
    }

    #[test]
    fn test_normalize_domain() {
        assert_eq!(normalize_domain("https://habr.com/"), "habr.com");
        assert_eq!(normalize_domain("HTTPS://MYSKU.CLUB:443"), "mysku.club");
        assert_eq!(
            normalize_domain("https://sub.domain.co.uk:8080/path?query=1#hash"),
            "sub.domain.co.uk"
        );
        assert_eq!(normalize_domain("WWW.EXAMPLE.COM."), "example.com");
        assert_eq!(normalize_domain("user:pass@example.com"), "example.com");
        assert_eq!(normalize_domain("  twitch.tv  "), "twitch.tv");
    }

    #[test]
    fn test_is_valid_domain() {
        assert!(is_valid_domain("mysku.club"));
        assert!(is_valid_domain("habr.com"));
        assert!(is_valid_domain("sub.domain.co.uk"));
        assert!(!is_valid_domain("localhost"));
        assert!(!is_valid_domain("192.168.1.1"));
        assert!(!is_valid_domain("127.0.0.1"));
        assert!(!is_valid_domain("bad;domain"));
        assert!(!is_valid_domain(""));
        assert!(!is_valid_domain("domain_without_dot"));
    }

    #[test]
    fn test_corrupted_config_preserves_auth() {
        let path = std::env::temp_dir().join("xr-test-corrupted-auth.json");
        std::fs::write(&path, r#"{"auth": {"enabled": true, "password_hash": "$pbkdf2$hash", "salt": "saltsalt"}, "mihomo": { corrupted"#).unwrap();
        let cfg = load(&path);
        assert!(cfg.auth.enabled, "Auth must remain enabled even if config JSON is corrupted");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn test_invalid_structure_preserves_auth_object() {
        let path = std::env::temp_dir().join("xr-test-invalid-struct.json");
        std::fs::write(&path, r#"{"auth": {"enabled": true, "password_hash": "myhash", "salt": "mysalt", "session_secret": "sec"}, "rci": {"port": "not-a-number"}}"#).unwrap();
        let cfg = load(&path);
        assert!(cfg.auth.enabled);
        assert_eq!(cfg.auth.password_hash, "myhash");
        assert_eq!(cfg.auth.salt, "mysalt");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn test_strict_config_parsing_fails_on_corrupt_json() {
        assert!(parse_config_strict("not json at all").is_err());
        assert!(parse_config_strict(r#"{"failover": {"enabled": true}}"#).is_ok());
    }

    #[test]
    fn test_legacy_overclock_field_in_config_json_ignored_cleanly() {
        let json = r#"{
            "overclock": {
                "enabled": false,
                "target_freq_mhz": 1600,
                "thermal_limit_c": 85,
                "apply_on_boot": false
            },
            "failover": {"enabled": true}
        }"#;
        let parsed = parse_config_strict(json).expect("legacy overclock key must not break config load");
        assert!(parsed.failover.enabled);
    }

    #[test]
    fn test_is_valid_ip_or_cidr() {
        assert!(is_valid_ip_or_cidr("192.168.1.1"));
        assert!(is_valid_ip_or_cidr("10.0.0.1/24"));
        assert!(is_valid_ip_or_cidr("192.168.1.50/32"));
        assert!(is_valid_ip_or_cidr("::1"));
        assert!(is_valid_ip_or_cidr("2001:db8::1/128"));
        assert!(is_valid_ip_or_cidr("2001:db8::/64"));
        assert!(!is_valid_ip_or_cidr(""));
        assert!(!is_valid_ip_or_cidr("not-an-ip"));
        assert!(!is_valid_ip_or_cidr("192.168.1.50/33"));
        assert!(!is_valid_ip_or_cidr("2001:db8::1/129"));
        assert!(!is_valid_ip_or_cidr("192.168.1.50/32/32"));
    }

    #[test]
    fn test_is_valid_mac() {
        assert!(is_valid_mac("AA:BB:CC:DD:EE:FF"));
        assert!(is_valid_mac("aa:bb:cc:dd:ee:ff"));
        assert!(is_valid_mac("00:11:22:33:44:55"));
        assert!(is_valid_mac("00-11-22-33-44-55"));
        assert!(!is_valid_mac(""));
        assert!(!is_valid_mac("00:11:22:33:44"));
        assert!(!is_valid_mac("00:11:22:33:44:55:66"));
        assert!(!is_valid_mac("00:11:22:33:44:ZZ"));
        assert!(!is_valid_mac("00:11:22:33:44:55; rm -rf /"));
        assert!(!is_valid_mac("192.168.1.1"));
    }

    #[test]
    fn regression_audit_023_corrupted_config_does_not_lockout() {
        let dir = std::env::temp_dir().join(format!("xkeen_audit023_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");
        std::fs::write(&cfg_path, "{broken json").unwrap();

        let loaded = load(&cfg_path);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            !loaded.auth.enabled || !loaded.auth.password_hash.is_empty(),
            "AUDIT-023: битый конфиг без password_hash не должен включать auth.enabled=true (вечный lockout)"
        );
    }

    #[test]
    fn test_is_valid_provider_id() {
        assert!(is_valid_provider_id("provider_1"));
        assert!(is_valid_provider_id("custom-sub"));
        assert!(is_valid_provider_id("subscription123"));
        assert!(is_valid_provider_id("ABC_xyz-09"));
        assert!(!is_valid_provider_id(""));
        assert!(!is_valid_provider_id("../etc/passwd"));
        assert!(!is_valid_provider_id("..\\etc\\passwd"));
        assert!(!is_valid_provider_id("prov/sub"));
        assert!(!is_valid_provider_id("prov\\sub"));
        assert!(!is_valid_provider_id("prov sub"));
        assert!(!is_valid_provider_id("prov;rm"));
        assert!(!is_valid_provider_id(&"a".repeat(65)));
    }

    #[test]
    fn test_is_valid_init_script_path() {
        // SEC-05: Path traversal and prefix validation
        assert!(is_valid_init_script_path("/opt/etc/init.d/S51zapret"));
        assert!(is_valid_init_script_path("/opt/bin/xkeen"));
        assert!(is_valid_init_script_path("/opt/sbin/service-run"));

        // Reject non-/opt/, path traversal, and malicious characters
        assert!(!is_valid_init_script_path("/etc/init.d/S51zapret"));
        assert!(!is_valid_init_script_path("/opt/etc/init.d/../../etc/passwd"));
        assert!(!is_valid_init_script_path("/opt/etc/init.d/..\\..\\windows\\system32"));
        assert!(!is_valid_init_script_path("/opt/bin/script.sh; rm -rf /"));
        assert!(!is_valid_init_script_path("/opt/bin/script.sh | sh"));
        assert!(!is_valid_init_script_path(""));
    }

    #[test]
    fn regression_bug_125b_bin_path_is_strict_and_checked_first() {
        assert!(is_valid_xkeen_bin_path("/opt/sbin/xkeen-route"));
        assert!(is_valid_xkeen_bin_path("/opt/bin/xkeen-route"));
        assert!(!is_valid_xkeen_bin_path("/opt/etc/passwd"));
        assert!(!is_valid_xkeen_bin_path("/opt/../etc/x"));
        assert!(!is_valid_xkeen_bin_path("/opt/bin/sh"));
        assert!(!is_valid_xkeen_bin_path("/tmp/xkeen-route"));
        assert!(!is_valid_xkeen_bin_path(""));
    }

    #[test]
    fn test_corrupted_auth_recovery_from_json() {
        // BUG-11: Fallback regex recovery of auth credentials from corrupted JSON
        let corrupted_json = r#"{
            "auth": {
                "enabled": true,
                "password_hash": "a1b2c3d4e5f67890",
                "salt": "supersalt123",
                "session_secret": "secret999"
            },
            "broken_trailing_comma":,
        }"#;

        let parsed = parse_config_content(corrupted_json, "test_config.json");
        assert!(parsed.auth.enabled, "Auth should be kept enabled when credentials exist");
        assert_eq!(parsed.auth.password_hash, "a1b2c3d4e5f67890");
        assert_eq!(parsed.auth.salt, "supersalt123");
        assert_eq!(parsed.auth.session_secret, "secret999");
    }

    #[tokio::test]
    async fn test_save_blank_password_prevention() {
        // BUG-11: Prevent wiping password hash when auth is enabled
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.password_hash = "   ".to_string();

        let tmp_file = std::env::temp_dir().join("xkeen_test_save_blank_pw.json");
        let res = save(&tmp_file, &cfg).await;
        assert!(res.is_err(), "Saving config with enabled auth but blank password hash must be rejected");
    }

    #[test]
    fn test_whitelist_providers_serialization_and_default() {
        let json_empty = r#"{}"#;
        let parsed = parse_config_content(json_empty, "test_empty.json");
        assert!(parsed.whitelist_providers.is_empty());

        let json_with_providers = r#"{
            "whitelist_providers": ["sub_alpha", "sub_beta"]
        }"#;
        let parsed2 = parse_config_content(json_with_providers, "test_prov.json");
        assert_eq!(parsed2.whitelist_providers, vec!["sub_alpha", "sub_beta"]);
    }

    #[test]
    fn test_ip_matches_cidr() {
        assert!(ip_matches_cidr("192.168.2.63", "192.168.0.0/16"));
        assert!(ip_matches_cidr("192.168.2.1", "192.168.2.0/24"));
        assert!(!ip_matches_cidr("192.168.3.1", "192.168.2.0/24"));
        assert!(ip_matches_cidr("10.5.0.1", "10.0.0.0/8"));
        assert!(!ip_matches_cidr("172.15.0.1", "172.16.0.0/12"));
        assert!(ip_matches_cidr("172.20.1.1", "172.16.0.0/12"));
        assert!(ip_matches_cidr("192.168.2.63", "192.168.2.63"));
        assert!(ip_matches_cidr("192.168.2.63", "192.168.2.63/32"));
        assert!(!ip_matches_cidr("invalid-ip", "192.168.0.0/16"));
    }

    #[test]
    fn test_failover_provider_chain_auto_build() {
        let mut cfg = FailoverConfig::default();
        let all_provs = vec!["vps_nl".to_string(), "wl_backup".to_string(), "vps_de".to_string(), "wl_ru".to_string()];
        let wl_provs = vec!["wl_backup".to_string(), "wl_ru".to_string()];

        // When provider_chain is empty -> auto build: Tier 1 regular -> Tier 2 whitelist
        let chain = cfg.auto_build_provider_chain(&all_provs, &wl_provs);
        assert_eq!(chain, vec!["vps_nl", "vps_de", "wl_backup", "wl_ru"]);

        // When provider_chain is explicitly configured -> returns explicit chain
        cfg.provider_chain = vec!["custom_p1".to_string(), "custom_p2".to_string()];
        let chain2 = cfg.auto_build_provider_chain(&all_provs, &wl_provs);
        assert_eq!(chain2, vec!["custom_p1", "custom_p2"]);
    }

    #[test]
    fn test_smart_failover_config_deserialization_defaults() {
        let json_raw = r#"{
            "failover": {
                "enabled": true,
                "ping_threshold_ms": 300
            }
        }"#;
        let cfg: crate::config::AppConfig = serde_json::from_str(json_raw).expect("Must deserialize valid json");
        assert!(cfg.failover.smart_failover_enabled, "smart_failover_enabled must default to true");
        assert_eq!(cfg.failover.smart_failover_canary_duration_secs, 60, "smart_failover_canary_duration_secs must default to 60");
    }

    #[test]
    fn test_put_settings_smart_failover_toggle_persistence() {
        let mut base = serde_json::to_value(crate::config::AppConfig::default()).unwrap();
        assert_eq!(base["failover"]["smart_failover_enabled"], serde_json::json!(true));

        let patch = serde_json::json!({
            "failover": {
                "smart_failover_enabled": false
            }
        });
        crate::config::merge_value(&mut base, &patch);
        let updated: crate::config::AppConfig = serde_json::from_value(base).unwrap();
        assert!(!updated.failover.smart_failover_enabled, "Must be updated to false");
    }

    #[test]
    fn test_failover_whitelist_migration_and_split_chains() {
        let json_raw = r#"{
            "failover": {
                "priority_chain": [
                    "nl_vps_1",
                    "Russia [БС] Fast",
                    "de_vps_2",
                    "Special (WL) Node",
                    "fi_vps_3"
                ]
            }
        }"#;

        let parsed: crate::config::AppConfig = parse_config_strict(json_raw).expect("Must parse");
        // Обычные VPS остаются в priority_chain (Tier 1)
        assert_eq!(parsed.failover.priority_chain, vec!["nl_vps_1", "de_vps_2", "fi_vps_3"]);
        assert_eq!(parsed.failover.priority_server, "nl_vps_1");
        // Серверы с [БС] и (WL) перенесены в bs_priority_chain (Tier 2)
        assert_eq!(parsed.failover.bs_priority_chain, vec!["Russia [БС] Fast", "Special (WL) Node"]);
        // Дефолты детектора белых списков
        assert!(!parsed.failover.whitelist_detector.enabled);
        assert_eq!(parsed.failover.whitelist_detector.trigger_offline_percent, 80);
        assert_eq!(parsed.failover.whitelist_detector.trigger_offline_count, 75);
        assert_eq!(parsed.failover.whitelist_detector.max_acceptable_ping_ms, 450);
        assert_eq!(parsed.failover.whitelist_detector.exit_offline_percent, 45);
        assert_eq!(parsed.failover.whitelist_detector.exit_offline_count, 48);
        assert_eq!(parsed.failover.whitelist_detector.check_interval_mins, 10);
        assert!(parsed.failover.whitelist_detector.auto_restore_vps);
    }

    #[test]
    fn regression_bug_130a_corrupted_config_restores_last_good_backup() {
        // Баг 130: повреждённый/пустой config.json → ВСЕ настройки заменялись дефолтами
        // (а пустой файл после потери питания терял и auth).
        let dir = std::env::temp_dir().join(format!("xkeen-bug130-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let good = AppConfig {
            refresh_interval_sec: 7,
            force_domains: vec!["example.org".to_string()],
            ..Default::default()
        };
        let good_json = serde_json::to_string_pretty(&good).unwrap();
        std::fs::write(dir.join("config.json.bak"), &good_json).unwrap();
        std::fs::write(&path, "").unwrap(); // потеря питания во время записи
        let loaded = load(&path);
        assert_eq!(loaded.refresh_interval_sec, 7, "из последней рабочей копии, а не дефолты");
        assert_eq!(loaded.force_domains, vec!["example.org".to_string()]);
        std::fs::write(&path, "{\"refresh_interval_sec\": 7, \"force_domains\": [").unwrap();
        assert_eq!(load(&path).force_domains, vec!["example.org".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn regression_bug_94_config_save_fsyncs_before_rename() {
        // Баг 94: config::save писал через tokio::fs::write + rename без fsync — при потере питания
        // оставался пустой config.json.
        let src = include_str!("config.rs");
        let start = src.find("pub async fn save(").expect("save");
        let end = src[start..].find("\n}\n").or_else(|| src[start..].find("\r\n}\r\n")).unwrap();
        let body = &src[start..start + end];
        assert!(body.contains("sync_all"), "данные файла должны быть сброшены на диск до rename");
        assert!(!body.contains("tokio::fs::write(&tmp"), "без записи без fsync");
    }

    #[test]
    fn regression_bug_130b_startup_refreshes_backup_of_good_config() {
        // Баг 130: без резервной копии последнего рабочего конфига восстанавливать было не из чего.
        let dir = std::env::temp_dir().join(format!("xkeen-bug130b-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let good = AppConfig {
            refresh_interval_sec: 9,
            ..Default::default()
        };
        std::fs::write(&path, serde_json::to_string_pretty(&good).unwrap()).unwrap();
        let loaded = load_and_refresh_backup(&path);
        assert_eq!(loaded.refresh_interval_sec, 9);
        let bak = std::fs::read_to_string(dir.join("config.json.bak")).expect("резервная копия создана");
        assert_eq!(parse_config_strict(&bak).unwrap().refresh_interval_sec, 9);
        // Повреждённый файл не затирает хорошую копию
        std::fs::write(&path, "{broken").unwrap();
        let again = load_and_refresh_backup(&path);
        assert_eq!(again.refresh_interval_sec, 9);
        assert_eq!(parse_config_strict(&std::fs::read_to_string(dir.join("config.json.bak")).unwrap()).unwrap().refresh_interval_sec, 9);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_vkturn_config_deserialization_defaults() {
        let old_json = r#"{
            "refresh_interval_sec": 15,
            "failover": { "enabled": true }
        }"#;
        let cfg: crate::config::AppConfig = serde_json::from_str(old_json).expect("Old config must deserialize cleanly");
        assert!(!cfg.vkturn.enabled);
        assert_eq!(cfg.vkturn.streams, 0);
        assert!(cfg.vkturn.links.is_empty());
        assert!(cfg.vkturn.peer.is_empty());
        assert!(cfg.vkturn.password.is_empty());
    }

    /// Переход на ядро csqtt: config.json от прежних ядер (vk-turn-proxy: use_udp, Телемост;
    /// WDTT: listen_port, device_id, wg) читается без ошибок, лишние поля молча отбрасываются.
    #[test]
    fn vkturn_config_from_previous_core_still_loads() {
        let old_json = r#"{ "vkturn": { "enabled": true, "peer": "1.2.3.4:56000", "use_udp": true, "streams": 10,
            "links": ["https://telemost.yandex.ru/j/12345678"], "listen_port": 9001 } }"#;
        let cfg: crate::config::AppConfig = serde_json::from_str(old_json).expect("old vkturn config must load");
        assert!(cfg.vkturn.enabled);
        assert_eq!(cfg.vkturn.streams, 10);
        assert!(cfg.vkturn.password.is_empty(), "без пароля надзор клиент не запустит");

        let wdtt_json = r#"{ "vkturn": { "enabled": true, "peer": "1.2.3.4:56000", "password": "pw", "streams": 18,
            "links": ["https://vk.com/call/join/abcdEFGH1234"], "listen_port": 9000, "device_id": "xkeen-route-0011",
            "wg": { "private_key": "SECRET_WG_KEY", "public_key": "x", "address": "10.66.66.2", "mtu": 1280, "dns": [] } } }"#;
        let cfg: crate::config::AppConfig = serde_json::from_str(wdtt_json).expect("WDTT vkturn config must load");
        assert_eq!(cfg.vkturn.password, "pw");
        assert_eq!(cfg.vkturn.links, vec!["https://vk.com/call/join/abcdEFGH1234"]);
        let back = serde_json::to_string(&cfg.vkturn).unwrap();
        assert!(!back.contains("SECRET_WG_KEY"), "ключ WireGuard от WDTT не переносится в новый конфиг");
    }

    #[test]
    fn regression_vkturn_set_streams_syncs_active_profile_power_and_respects_limit() {
        let mut vk = crate::config::VkTurnConfig::default();
        vk.profiles.push(crate::config::VkTurnProfile {
            id: "p1".to_string(),
            name: "144.31.78.99:46000".to_string(),
            peer: "144.31.78.99:46000".to_string(),
            password: "secret".to_string(),
            power: 20,
            threads_limit: None,
            token: None,
            sub_uuid: None,
            subscription_url: None,
            cert_fingerprint: None,
        });
        vk.active_profile_id = Some("p1".to_string());

        crate::config::set_vkturn_streams(&mut vk, 80);
        assert_eq!(vk.streams, 80);
        assert_eq!(vk.profiles[0].power, 80);

        vk.profiles[0].threads_limit = Some(50);
        crate::config::set_vkturn_streams(&mut vk, 80);
        assert_eq!(vk.streams, 50);
        assert_eq!(vk.profiles[0].power, 50);
    }

    #[test]
    fn regression_vkturn_migration_heals_streams_and_profile_power_desync() {
        let mut vk = crate::config::VkTurnConfig {
            streams: 80,
            profiles: vec![crate::config::VkTurnProfile {
                id: "p1".to_string(),
                name: "144.31.78.99:46000".to_string(),
                peer: "144.31.78.99:46000".to_string(),
                password: "secret".to_string(),
                power: 20,
                threads_limit: None,
                token: None,
                sub_uuid: None,
                subscription_url: None,
                cert_fingerprint: None,
            }],
            active_profile_id: Some("p1".to_string()),
            ..Default::default()
        };

        crate::config::migrate_legacy_vkturn_config(&mut vk);
        assert_eq!(vk.streams, 80);
        assert_eq!(vk.profiles[0].power, 80);
    }

    #[test]
    fn regression_bug_132b_migration_uses_shared_bs_detector() {
        let json = r#"{
            "whitelist_providers": ["sub_bs"],
            "normal_servers": ["sub_bs:normal_override", "tag_override [BS]"],
            "failover": {
                "priority_chain": [
                    "sub_bs:node1",
                    "sub_bs:normal_override",
                    "tag_override [BS]",
                    "mywhitelistnode",
                    "Node [БС]"
                ]
            }
        }"#;
        let cfg = parse_config_strict(json).expect("config must parse");
        assert!(
            cfg.failover.bs_priority_chain.contains(&"sub_bs:node1".to_string()),
            "node from whitelist_providers must migrate to bs_priority_chain: {:?}",
            cfg.failover.bs_priority_chain
        );
        assert!(
            cfg.failover.bs_priority_chain.contains(&"Node [БС]".to_string()),
            "node with [БС] tag must migrate to bs_priority_chain"
        );
        assert!(
            cfg.failover.priority_chain.contains(&"sub_bs:normal_override".to_string()),
            "normal_servers override must stay in priority_chain: {:?}",
            cfg.failover.priority_chain
        );
        assert!(
            cfg.failover.priority_chain.contains(&"tag_override [BS]".to_string()),
            "normal_servers tag override must stay in priority_chain"
        );
        assert!(
            cfg.failover.priority_chain.contains(&"mywhitelistnode".to_string()),
            "substring 'whitelist' without word boundaries must NOT be treated as BS tag"
        );
    }

    #[tokio::test]
    async fn regression_bug_130b_save_rotates_bak_and_corruption_keeps_auth() {
        let dir = std::env::temp_dir().join(format!("xkeen-bug130-rot-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");

        // 130.1: save(A), затем save(B) -> config.json.bak содержит A
        let cfg_a = AppConfig {
            refresh_interval_sec: 11,
            ..Default::default()
        };
        save(&path, &cfg_a).await.unwrap();

        let cfg_b = AppConfig {
            refresh_interval_sec: 22,
            ..Default::default()
        };
        save(&path, &cfg_b).await.unwrap();

        let bak_content = std::fs::read_to_string(backup_path(&path)).expect("save() must rotate previous valid config to .bak");
        let bak_cfg = parse_config_strict(&bak_content).unwrap();
        assert_eq!(bak_cfg.refresh_interval_sec, 11, ".bak must contain version A");

        // AUDIT-023: пустой/битый config.json БЕЗ .bak -> auth.enabled == false (без вечного lockout) и создаётся config.json.corrupted.<ts>.bak
        let dir2 = std::env::temp_dir().join(format!("xkeen-bug130-no-bak-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&dir2).unwrap();
        let empty_path = dir2.join("config.json");
        std::fs::write(&empty_path, "").unwrap();
        let loaded_empty = load(&empty_path);
        assert!(!loaded_empty.auth.enabled, "AUDIT-023: corrupted/empty config without .bak/hash must NOT enable auth.enabled (lockout)");
        let has_corrupted = std::fs::read_dir(&dir2)
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().starts_with("config.json.corrupted."));
        assert!(has_corrupted, "corrupted config must be preserved as config.json.corrupted.<ts>.bak");

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn aud_04_05_08_39_config_defaults_and_validators() {
        let cfg = AppConfig::default();
        assert!(!cfg.server.bind_all, "server.bind_all must default to false");
        assert!(cfg.mobile_provider_hwids.is_empty(), "AUD-39: no hardcoded geodema2 HWID");
        assert_eq!(cfg.vkturn.vk_auth_mode, "auto_js");
        assert_eq!(cfg.vkturn.vk_hash_mode, "auto_js");
        assert!(!cfg.vkturn.idle_auto_scale);
        assert!(cfg.vkturn.client_ids.is_empty());
        assert!(cfg.vkturn.server_cert_fingerprint.is_empty());
        assert!(cfg.vkturn.vk_js_bootstrap.is_empty());

        assert!(is_allowed_mihomo_host("127.0.0.1"));
        assert!(is_allowed_mihomo_host("localhost"));
        assert!(is_allowed_mihomo_host("::1"));
        assert!(is_allowed_mihomo_host("[::1]"));
        assert!(!is_allowed_mihomo_host("192.168.1.1"));
        assert!(!is_allowed_mihomo_host("0.0.0.0"));
        assert!(!is_allowed_mihomo_host("evil.example.com"));
    }

    #[test]
    fn test_zapret_defaults_disabled_and_opt_in_devices() {
        let z = ZapretConfig::default();
        assert!(!z.enabled, "Zapret must be disabled by default on clean installs");
        assert_eq!(z.device_mode, "selected", "Devices must not be enabled in Zapret by default");
        assert!(z.included_devices.is_empty());

        let legacy: ZapretConfig = serde_json::from_str(r#"{"enabled": true}"#).unwrap();
        assert!(legacy.enabled);
        assert_eq!(legacy.device_mode, "all_except_excluded");
    }

    #[test]
    fn test_vkturn_vk_teams_mode_migration_and_serialization() {
        let mut cfg: VkTurnConfig = serde_json::from_str(r#"{
            "enabled": true,
            "peer": "144.31.78.99:46100",
            "password": "secret-password",
            "vk_auth_mode": "vk_teams"
        }"#).unwrap();
        migrate_legacy_vkturn_config(&mut cfg);
        assert_eq!(cfg.vk_auth_mode, "vk_teams");
        let serialized = serde_json::to_string(&cfg).unwrap();
        let reloaded: VkTurnConfig = serde_json::from_str(&serialized).unwrap();
        assert_eq!(reloaded.vk_auth_mode, "vk_teams");

        // Существующие конфиги auto_js и vkcalls не должны сбрасываться
        let mut old_auto: VkTurnConfig = serde_json::from_str(r#"{
            "vk_auth_mode": "auto_js",
            "vk_token": "tok_123"
        }"#).unwrap();
        migrate_legacy_vkturn_config(&mut old_auto);
        assert_eq!(old_auto.vk_auth_mode, "auto_js");
        assert_eq!(old_auto.vk_hash_mode, "auto_js");
    }

    #[test]
    fn regression_bug_132_ip_matches_cidr_ipv6() {
        assert!(ip_matches_cidr("2001:db8::1", "2001:db8::/32"));
        assert!(!ip_matches_cidr("2001:db9::1", "2001:db8::/32"));
        assert!(ip_matches_cidr("2001:db8:0:1::5", "2001:db8:0:1::/64"));
        assert!(!ip_matches_cidr("2001:db8:0:2::5", "2001:db8:0:1::/64"));
        assert!(ip_matches_cidr("2001:db8::1", "2001:db8::1/128"));
        assert!(!ip_matches_cidr("2001:db8::2", "2001:db8::1/128"));
        assert!(ip_matches_cidr("::1", "::/0"));
        assert!(!ip_matches_cidr("2001:db8::1", "2001:db8::/129"));
        assert!(!ip_matches_cidr("192.168.1.1", "2001:db8::/32"));
    }

    #[test]
    fn regression_bug_132_extract_string_field_fallback_handles_escapes_and_non_string_keys() {
        let c = r#"{"notes": ["salt"], "salt": "ab\"cd", "x": 1"#;
        assert_eq!(extract_string_field_fallback(c, "salt").as_deref(), Some("ab\"cd"));
        assert_eq!(extract_string_field_fallback(c, "missing"), None);
    }

    #[tokio::test]
    async fn regression_bug_073_concurrent_config_save_no_enoent_and_valid_bak() {
        let dir = std::env::temp_dir().join(format!(
            "xkeen_bug073_save_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");

        // Seed initial valid config so concurrent saves also race on .bak
        let init_cfg = AppConfig::default();
        save(&cfg_path, &init_cfg).await.expect("initial save must succeed");

        let mut handles = Vec::new();
        for i in 0..16u16 {
            let p = cfg_path.clone();
            handles.push(tokio::spawn(async move {
                let mut c = AppConfig::default();
                c.mihomo.port = 9000 + i;
                save(&p, &c).await
            }));
        }

        for h in handles {
            let r = h.await.expect("task must not panic");
            assert!(r.is_ok(), "concurrent config::save failed: {:?}", r);
        }

        let main_raw = std::fs::read_to_string(&cfg_path).expect("config.json must exist");
        assert!(parse_config_strict(&main_raw).is_ok(), "config.json must remain valid JSON");
        let bak_raw = std::fs::read_to_string(backup_path(&cfg_path)).expect("config.json.bak must exist");
        assert!(parse_config_strict(&bak_raw).is_ok(), "config.json.bak must remain valid JSON");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
