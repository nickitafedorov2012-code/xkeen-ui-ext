//! VK-туннель: обход белых списков через TURN-серверы ВК-звонков на ядре csqtt
//! (клиент из Afteroid/csqttr «CSQTT-Rebirth», PolyForm Noncommercial 1.0.0, © amurcanov;
//! сборка для роутера — `scripts/build-csqtt-core.sh`).
//! Панель сама скачивает клиент, создаёт для него TUN-интерфейс, запускает и стережёт процесс
//! и подключает туннель к Mihomo как сервер второго уровня (Tier 2, «БС»).
//!
//! Что проверено по исходникам csqttr (коммит CORE_UPSTREAM_COMMIT, 05.11.2026):
//! - флаги клиента: `-peer host:port -vk <хеши через запятую> -n <потоки, кратно 10> -listen 127.0.0.1:0
//!   -tun-uds <имя> -captcha-mode auto`; пароль — только в переменной окружения `CSQTT_PASSWORD`
//!   (в списке процессов его не видно);
//! - при `CSQTT_EVENTS=1` клиент печатает в stdout машинные события `__CSQTT_EVENT__|<ТИП>|<json>`:
//!   READY, STATS (active, bytes_up, bytes_down), CONFIG (`TUNCONF:<ip>:<dns>:…` — адрес туннеля от сервера),
//!   ERROR (code, message, fatal), TUN_LOST;
//! - трафик идёт через TUN: клиент слушает абстрактный unix-сокет `-tun-uds` и ждёт по нему дескриптор TUN
//!   (SCM_RIGHTS, байт 1 в ответ). На Android его создаёт VpnService, на роутере — панель (интерфейс `csq0`);
//! - Mihomo выводит в туннель трафик сервера «📞 VK-туннель [БС]» (`type: direct`, `interface-name: csq0`);
//! - ручная капча: клиент печатает `CAPTCHA_SOLVE|<mode>|<redirect_uri>|<session_token>` и ждёт
//!   `CAPTCHA_RESULT|<token>` в stdin. На роутере WebView нет — панель сразу отвечает ошибкой,
//!   и клиент продолжает встроенное автоматическое решение без ожидания таймаутов; `STOP` — мягкая остановка.

use std::collections::VecDeque;

use serde::Serialize;
use tokio::sync::RwLock;

use crate::config::VkTurnConfig;

/// Тег релиза xkeen-ui-ext, в котором опубликованы бинарники ядра (см. scripts/build-csqtt-core.sh).
pub const CORE_TAG: &str = "csqtt-core-roc-v2-3e43c8a";
/// Репозиторий и коммит, из которых собрано ядро.
pub const CORE_UPSTREAM: &str = "nickitafedorov2012-code/csqttr";
pub const CORE_UPSTREAM_COMMIT: &str = "3e43c8a498e0e3776b6128f0027f285c943eba5d";
pub const CORE_RELEASES: &str = "https://github.com/nickitafedorov2012-code/xkeen-ui-ext/releases/download";

// OAuth параметры официального приложения VK для звонков (CSQTT).
// Минимальный scope: "offline" вместо избыточного "1073737727" (стена/фото/документы/рынок/реклама),
// чтобы снизить риск антифрода VK; окончательный тест выдачи access_token без silent_token — на стенде.
pub const VK_APP_ID: &str = "7793118";
pub const VK_OAUTH_SCOPE: &str = "offline";
pub const VK_REDIRECT_URI: &str = "https://oauth.vk.ru/blank.html";
pub const VK_AUTH_URL: &str = "https://oauth.vk.ru/authorize?client_id=7793118&scope=offline&redirect_uri=https%3A%2F%2Foauth.vk.ru%2Fblank.html&display=page&response_type=token&revoke=1&v=5.199";

pub const CORE_PATH: &str = "/opt/sbin/csqtt-client";
/// Ядро прошлой версии (WDTT): удаляется при установке нового, чтобы не занимать место.
pub const LEGACY_CORE_PATH: &str = "/opt/sbin/wdtt-client";
pub const WORK_DIR: &str = "/opt/var/lib/csqtt";
pub const PID_FILE: &str = "/opt/var/run/csqtt-client.pid";

/// Рабочий каталог `csqtt-client`: в `flash_safe_mode` уводится в `/tmp/xkeen-route/csqtt` (RAM).
pub fn work_dir_for(flash_safe: bool) -> std::path::PathBuf {
    if flash_safe {
        crate::system::runtime_tmp_dir().join("csqtt")
    } else {
        std::path::PathBuf::from(WORK_DIR)
    }
}

/// PID-файл `csqtt-client`: в `flash_safe_mode` уводится в `/tmp/xkeen-route/csqtt-client.pid` (RAM).
pub fn pid_file_for(flash_safe: bool) -> std::path::PathBuf {
    if flash_safe {
        crate::system::runtime_tmp_dir().join("csqtt-client.pid")
    } else {
        std::path::PathBuf::from(PID_FILE)
    }
}

pub fn work_dir() -> std::path::PathBuf {
    work_dir_for(crate::system::is_flash_protected_storage())
}

pub fn pid_file() -> std::path::PathBuf {
    pid_file_for(crate::system::is_flash_protected_storage())
}
pub const PROVIDER_ID: &str = "vkturn";
pub const PROXY_NAME: &str = "📞 VK-туннель [БС]";
/// PEER-порт сервера csqtt на VPS по умолчанию (deploy.sh: `CSQTT_PEER_PORT`, 46000).
pub const DEFAULT_SERVER_PORT: u16 = 46000;
/// TUN-интерфейс, через который Mihomo отправляет трафик в туннель.
pub const TUN_IFACE: &str = "csq0";
/// Имя абстрактного unix-сокета, по которому клиент ждёт дескриптор TUN.
pub const TUN_UDS_NAME: &str = "xkeen_route_csqtt_tun";
/// MTU для TUN-интерфейса поверх WebRTC/TURN/LTE: с запасом ~140 байт на заголовки csqtt + WRAP-SRTP + TURN + UDP/IP
/// внешний пакет укладывается в ~1040 байт и не дропается на мобильных LTE-каналах с пониженным Path MTU.
pub const TUN_MTU: u16 = 900;
/// Максимальный TCP MSS для соединений через csq0 (900 - 60 байт запаса на IP/TCP заголовки и опции).
pub const TUN_TCP_MSS: u16 = 840;
/// MTU и TCP MSS для режима `-turn-transport tcp`.
/// Инвариант ядра csqttr (`if packet.len() <= 1280`, коммит 0e90df23758):
/// `MSS + 52 (IPv4 + TCP с timestamps) <= 1280` (1220 + 52 = 1272 <= 1280) и `MSS + 60 <= MTU`,
/// чтобы пакеты не резались фрагментатором `wire_protocol::fragment_packet` 1 -> 2.
pub const TUN_MTU_TCP: u16 = 1280;
pub const TUN_TCP_MSS_TCP: u16 = 1220;
/// Устаревшее значение TCP MSS (1300) из прежних сборок: подчищаем в iptables mangle,
/// чтобы после обновления панели без перезагрузки роутера не оставалось висячих правил.
pub(super) const LEGACY_TUN_TCP_MSS_TCP: u16 = 1300;
/// Верхний предел потоков при авто-переключении на TCP (снижает нагрузку на CPU роутера).
pub const TCP_AUTO_WORKERS_CAP: u32 = 10;
/// Отдельная таблица маршрутизации для сокетов, привязанных к csq0 (в пределах 1..252 для Busybox).
pub const ROUTE_TABLE: u32 = 222;
/// Подсети инфраструктуры ВК (AS47541) и TURN-серверов звонков. Трафик клиента туда идёт строго напрямую.
/// Конкретные адреса TURN, которые ВК выдал клиенту, панель дополнительно берёт из его лога.
pub const VK_NETWORK_CIDRS: &[&str] = &[
    "155.212.192.0/20",
    "95.163.0.0/16",
    "91.231.132.0/22",
    "90.156.232.0/21",
    "193.203.40.0/22",
    "185.180.200.0/22",
    "87.240.128.0/18",
    "93.186.224.0/20",
    "95.142.192.0/20",
    "95.213.0.0/17",
    "185.32.248.0/22",
];
pub const VK_TURN_CIDRS: &[&str] = &[
    "155.212.192.0/20",
    "95.163.0.0/16",
    "91.231.132.0/22",
    "90.156.232.0/21",
    "193.203.40.0/22",
    "185.180.200.0/22",
];

#[derive(Debug, Clone, Copy)]
pub struct TurnSubnetSpec {
    pub id: &'static str,
    pub title: &'static str,
    pub cidr: &'static str,
    pub count: usize,
    pub ips: &'static [&'static str],
    pub aliases: &'static [&'static str],
}

pub const TURN_SUBNETS: &[TurnSubnetSpec] = &[
    TurnSubnetSpec {
        id: "95_163_34_0_24",
        title: "95.163.34.0/24",
        cidr: "95.163.34.0/24",
        count: 64,
        ips: &[
            "95.163.34.48", "95.163.34.128", "95.163.34.129", "95.163.34.130", "95.163.34.131",
            "95.163.34.132", "95.163.34.133", "95.163.34.134", "95.163.34.135", "95.163.34.136",
            "95.163.34.137", "95.163.34.138", "95.163.34.139", "95.163.34.140", "95.163.34.141",
            "95.163.34.142", "95.163.34.143", "95.163.34.144", "95.163.34.145", "95.163.34.146",
            "95.163.34.147", "95.163.34.148", "95.163.34.149", "95.163.34.150", "95.163.34.151",
            "95.163.34.152", "95.163.34.153", "95.163.34.154", "95.163.34.155", "95.163.34.156",
            "95.163.34.157", "95.163.34.158", "95.163.34.159", "95.163.34.160", "95.163.34.161",
            "95.163.34.162", "95.163.34.163", "95.163.34.164", "95.163.34.165", "95.163.34.166",
            "95.163.34.167", "95.163.34.168", "95.163.34.169", "95.163.34.170", "95.163.34.171",
            "95.163.34.172", "95.163.34.173", "95.163.34.174", "95.163.34.175", "95.163.34.176",
            "95.163.34.177", "95.163.34.178", "95.163.34.179", "95.163.34.180", "95.163.34.181",
            "95.163.34.182", "95.163.34.183", "95.163.34.184", "95.163.34.185", "95.163.34.186",
            "95.163.34.187", "95.163.34.188", "95.163.34.189", "95.163.34.190",
        ],
        aliases: &[],
    },
    TurnSubnetSpec {
        id: "91_231_135_0_24",
        title: "91.231.135.0/24",
        cidr: "91.231.135.0/24",
        count: 64,
        ips: &[
            "91.231.135.85", "91.231.135.86", "91.231.135.87", "91.231.135.88", "91.231.135.89",
            "91.231.135.90", "91.231.135.91", "91.231.135.92", "91.231.135.93", "91.231.135.94",
            "91.231.135.95", "91.231.135.128", "91.231.135.129", "91.231.135.130", "91.231.135.131",
            "91.231.135.132", "91.231.135.133", "91.231.135.134", "91.231.135.135", "91.231.135.136",
            "91.231.135.137", "91.231.135.138", "91.231.135.139", "91.231.135.140", "91.231.135.141",
            "91.231.135.142", "91.231.135.143", "91.231.135.144", "91.231.135.145", "91.231.135.146",
            "91.231.135.147", "91.231.135.148", "91.231.135.149", "91.231.135.150", "91.231.135.151",
            "91.231.135.152", "91.231.135.153", "91.231.135.154", "91.231.135.155", "91.231.135.167",
            "91.231.135.168", "91.231.135.169", "91.231.135.170", "91.231.135.171", "91.231.135.172",
            "91.231.135.173", "91.231.135.174", "91.231.135.175", "91.231.135.176", "91.231.135.177",
            "91.231.135.178", "91.231.135.179", "91.231.135.180", "91.231.135.181", "91.231.135.182",
            "91.231.135.183", "91.231.135.184", "91.231.135.185", "91.231.135.186", "91.231.135.187",
            "91.231.135.188", "91.231.135.189", "91.231.135.190", "91.231.135.191",
        ],
        aliases: &["91_231_132_0_22"],
    },
    TurnSubnetSpec {
        id: "90_156_232_0_21",
        title: "90.156.232.0/21",
        cidr: "90.156.232.0/21",
        count: 51,
        ips: &[
            "90.156.234.253", "90.156.234.254", "90.156.234.255", "90.156.236.64", "90.156.236.65",
            "90.156.236.66", "90.156.236.67", "90.156.236.68", "90.156.236.69", "90.156.236.70",
            "90.156.236.71", "90.156.236.72", "90.156.236.73", "90.156.236.74", "90.156.236.75",
            "90.156.236.76", "90.156.236.77", "90.156.236.78", "90.156.236.79", "90.156.236.80",
            "90.156.236.81", "90.156.236.82", "90.156.236.83", "90.156.236.84", "90.156.236.85",
            "90.156.236.86", "90.156.236.87", "90.156.236.88", "90.156.236.89", "90.156.236.90",
            "90.156.236.91", "90.156.236.92", "90.156.236.93", "90.156.236.94", "90.156.236.95",
            "90.156.236.96", "90.156.236.97", "90.156.236.98", "90.156.236.99", "90.156.236.100",
            "90.156.236.101", "90.156.236.102", "90.156.236.103", "90.156.236.104", "90.156.236.105",
            "90.156.236.106", "90.156.236.107", "90.156.236.108", "90.156.236.114", "90.156.236.115",
            "90.156.236.117",
        ],
        aliases: &["90_156_236_0_24"],
    },
    TurnSubnetSpec {
        id: "193_203_43_0_24",
        title: "193.203.43.0/24",
        cidr: "193.203.43.0/24",
        count: 48,
        ips: &[
            "193.203.43.0", "193.203.43.1", "193.203.43.2", "193.203.43.3", "193.203.43.4",
            "193.203.43.6", "193.203.43.7", "193.203.43.8", "193.203.43.9", "193.203.43.10",
            "193.203.43.11", "193.203.43.12", "193.203.43.13", "193.203.43.14", "193.203.43.15",
            "193.203.43.16", "193.203.43.17", "193.203.43.18", "193.203.43.19", "193.203.43.21",
            "193.203.43.22", "193.203.43.23", "193.203.43.24", "193.203.43.25", "193.203.43.26",
            "193.203.43.27", "193.203.43.28", "193.203.43.29", "193.203.43.30", "193.203.43.31",
            "193.203.43.32", "193.203.43.33", "193.203.43.34", "193.203.43.35", "193.203.43.36",
            "193.203.43.37", "193.203.43.38", "193.203.43.39", "193.203.43.40", "193.203.43.41",
            "193.203.43.42", "193.203.43.43", "193.203.43.44", "193.203.43.45", "193.203.43.46",
            "193.203.43.47", "193.203.43.48",
        ],
        aliases: &["193_203_40_0_22"],
    },
    TurnSubnetSpec {
        id: "185_180_200_0_22",
        title: "185.180.200.0/22",
        cidr: "185.180.200.0/22",
        count: 2,
        ips: &["185.180.202.14", "185.180.202.15"],
        aliases: &[],
    },
];

pub fn find_turn_subnet(id: &str) -> Option<&'static TurnSubnetSpec> {
    let norm = id.trim();
    if norm.is_empty() {
        return None;
    }
    TURN_SUBNETS
        .iter()
        .find(|s| s.id == norm || s.aliases.contains(&norm))
}

pub fn effective_custom_turn_ips(cfg: &VkTurnConfig) -> String {
    let manual = cfg.custom_turn_ips.trim();
    if !manual.is_empty() {
        return manual.to_string();
    }
    find_turn_subnet(&cfg.turn_subnet)
        .map(|s| s.ips.join(","))
        .unwrap_or_default()
}

/// Хосты VK API из focsq (schedule_vk_endpoint_excludes), которые ядро посещает напрямую
pub const VK_API_HOSTS: &[&str] = &[
    "api.vk.me",
    "api.vk.com",
    "api.vk.ru",
    "login.vk.ru",
    "login.vk.com",
    "id.vk.ru",
    "id.vk.com",
    "oauth.vk.ru",
    "oauth.vk.com",
    "calls.okcdn.ru",
    "u.myteam.vmailru.net",
    "myteam.mail.ru",
    "api.ok.ru",
];
pub const RULES_BEGIN: &str = "# BEGIN xkeen-route vkturn";
pub const RULES_END: &str = "# END xkeen-route vkturn";
const LOG_TAIL: usize = 300;
/// csqtt делит потоки на группы по 10 (`WORKERS_PER_GROUP` в worker.rs), каждая группа берёт свой хеш звонка.
pub const WORKERS_PER_GROUP: u32 = 10;
/// Автоматическое значение для роутера. Ручной выбор по-прежнему поддерживает до 100 потоков.
pub const DEFAULT_WORKERS: u32 = 20;
/// `MAX_WORKERS` в main.rs клиента.
pub const MAX_WORKERS: u32 = 100;
/// Максимум ссылок: все используются одновременно (`MAX_VK_HASHES` в main.rs клиента csqttr@0e90df2).
pub const MAX_LINKS: usize = 6;
/// Сколько адресов TURN запоминаем для исключений (защита от разрастания правил).
const MAX_TURN_IPS: usize = 32;
const EVENT_PREFIX: &str = "__CSQTT_EVENT__|";
/// Диагностика этапов каждого потока клиента csqtt (stream_diagnostics.rs).
const STREAM_PREFIX: &str = "__CSQTT_STREAM__|";
/// Детальные счётчики трафика (traffic_diagnostics.rs).
const TRAFFIC_PREFIX: &str = "__CSQTT_TRAFFIC__|";
pub const DEFAULT_FINGERPRINT: &str = "chrome";
pub const DEFAULT_CLIENT_IDS: &str = "8202606,6287487";
pub const VK_PROBE_URLS: &[&str] = &[
    "https://login.vk.ru/",
    "https://api.vk.com/",
    "https://vk.ru/",
];
pub const AUTO_CALL_PACER_MS: u64 = 380;
pub const WORKER_ZERO_CONFIRMATION_SECS: u64 = 4;
pub const PANEL_SERVER_RESTART_DELAY_SECS: u64 = 4;
pub const STARTUP_DIAGNOSTIC_SECS: u64 = 30;
pub const PARTIAL_DEGRADATION_SECS: u64 = 90;
pub const PARTIAL_DEGRADATION_RESTART_SECS: u64 = 120;
pub const PARTIAL_DEGRADATION_COOLDOWN_SECS: u64 = 300;
pub const CALL_RECOVERY_COOLDOWN_SECS: u64 = 30;
/// Сколько тайм-аутов GETCONF подряд необходимо для сообщения о недоступности сервера.
const GETCONF_SILENT_THRESHOLD: u32 = 3;
const SERVER_SILENT_ON_PASSWORD: &str =
    "Сервер csqtt не ответил на запрос конфигурации: проверьте соединение и пароль подключения";
const CAPTCHA_SOLVE_PREFIX: &str = "CAPTCHA_SOLVE|";
/// Ответ клиенту на запрос WebView-капчи: на роутере WebView нет.
pub const CAPTCHA_NO_WEBVIEW_REPLY: &str = "CAPTCHA_RESULT|error:webview unavailable on router\n";

/// SHA-256 бинарников CORE_TAG (вывод scripts/build-csqtt-core.sh).
pub const CORE_SHA256: &[(&str, &str)] = &[
    ("csqtt-client-linux-arm64", "aa1b1331c9ad374741cd19e22eef0ce8d15a1b052e218ec058cabf15fcac3376"),
];

/// Встроенный сжатый (gzip) бинарник ядра `csqtt-client` для полной сборки на `aarch64`.
/// Для `lite`-сборки и прочих архитектур возвращает `None` (используется загрузка из релиза).
pub fn embedded_core_gz(asset: &str) -> Option<&'static [u8]> {
    #[cfg(all(not(feature = "lite"), target_arch = "aarch64"))]
    {
        if asset == "csqtt-client-linux-arm64" {
            return Some(include_bytes!("assets/csqtt-client-linux-arm64.gz"));
        }
    }
    #[cfg(not(all(not(feature = "lite"), target_arch = "aarch64")))]
    let _ = asset;
    None
}

/// Сопоставление с архитектурами от updater::detect_mihomo_arch().
/// Клиент csqtt написан на Rust; для MIPS-роутеров у Rust нет стабильной сборки с musl.
pub fn core_asset_for_arch(arch: &str) -> Option<&'static str> {
    let a = arch.to_ascii_lowercase();
    if a.contains("arm64") || a.contains("aarch64") {
        Some("csqtt-client-linux-arm64")
    } else {
        None
    }
}

/// Поддерживается ли бинарное ядро focsq / csqtt на данной архитектуре.
pub fn is_core_arch_supported(arch: &str) -> bool {
    core_asset_for_arch(arch).is_some()
}

/// Понятное сообщение о неподдерживаемой архитектуре ядра VK-туннеля.
pub fn unsupported_arch_message(arch: &str) -> String {
    format!(
        "Ядро VK-туннеля (focsq / csqtt) доступно только на роутерах с процессором ARM64 (текущая архитектура: {arch})"
    )
}

/// Нормализация настройки транспорта TURN: "auto" | "udp" | "tcp".
pub fn normalize_turn_transport(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => Ok("auto"),
        "udp" => Ok("udp"),
        "tcp" | "tcp_tls" | "tcp-tls" => Ok("tcp"),
        other => Err(format!("Некорректный транспорт TURN: {other} (ожидается auto, udp или tcp)")),
    }
}

pub fn normalize_vk_auth_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "legacy" => "legacy",
        "auto_js" => "auto_js",
        "vk_teams" => "vk_teams",
        _ => "vkcalls",
    }
}

pub fn parse_vk_auth_mode(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "vkcalls" => Ok("vkcalls"),
        "legacy" => Ok("legacy"),
        "auto_js" => Ok("auto_js"),
        "vk_teams" => Ok("vk_teams"),
        other => Err(format!("Некорректный режим vk_auth_mode: {other} (ожидается vkcalls, legacy, auto_js или vk_teams)")),
    }
}

pub fn parse_auth_mode(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "oauth" => Ok("oauth"),
        "manual" => Ok("manual"),
        "profile_token" => Ok("profile_token"),
        other => Err(format!("Некорректный режим auth_mode: {other} (ожидается oauth, manual или profile_token)")),
    }
}

pub fn normalize_srtp_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "wrap-srtp" | "wrap" => "wrap-srtp",
        "dtls-srtp" | "dtls" => "dtls-srtp",
        _ => "auto",
    }
}

pub fn parse_srtp_mode(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => Ok("auto"),
        "dtls-srtp" => Ok("dtls-srtp"),
        "wrap-srtp" => Ok("wrap-srtp"),
        other => Err(format!("Некорректный режим srtp_mode: {other} (ожидается auto, dtls-srtp или wrap-srtp)")),
    }
}

pub fn normalize_obfs_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "video" => "video",
        "unified" => "unified",
        _ => "audio",
    }
}

pub fn parse_obfs_mode(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "audio" => Ok("audio"),
        "video" => Ok("video"),
        "unified" => Ok("unified"),
        other => Err(format!("Некорректный режим obfs_mode: {other} (ожидается audio, video или unified)")),
    }
}

pub fn normalize_fingerprint(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "chrome" => "chrome",
        "firefox" => "firefox",
        "safari" => "safari",
        "edge" => "edge",
        "opera" => "opera",
        _ => DEFAULT_FINGERPRINT,
    }
}

pub fn parse_fingerprint(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" => Ok(DEFAULT_FINGERPRINT),
        "chrome" => Ok("chrome"),
        "firefox" => Ok("firefox"),
        "safari" => Ok("safari"),
        "edge" => Ok("edge"),
        "opera" => Ok("opera"),
        other => Err(format!("Некорректный fingerprint: {other} (ожидается chrome, firefox, safari, edge или opera)")),
    }
}

pub fn normalize_gooby_strategy(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "gentle" => "gentle",
        "extended" => "extended",
        _ => "current",
    }
}

pub fn parse_gooby_strategy(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "current" => Ok("current"),
        "gentle" => Ok("gentle"),
        "extended" => Ok("extended"),
        other => Err(format!("Некорректная стратегия gooby_strategy: {other} (ожидается current, gentle или extended)")),
    }
}

pub fn normalize_vk_hash_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "auto_js" => "auto_js",
        "auto_api" | "auto" => "auto_api",
        "manual" | "legacy" | "modern" => "manual",
        _ => "auto_api",
    }
}

pub fn parse_vk_hash_mode(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "auto_api" | "auto" => Ok("auto_api"),
        "auto_js" => Ok("auto_js"),
        "manual" => Ok("manual"),
        other => Err(format!(
            "Некорректный режим vk_hash_mode: {other} (ожидается auto_js, auto_api или manual)"
        )),
    }
}

pub fn validate_client_ids(ids: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for raw in ids {
        let s = raw.trim();
        if s.is_empty() {
            continue;
        }
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("Некорректный client_id '{s}': допускаются только цифры"));
        }
        if !out.iter().any(|x| x == s) {
            out.push(s.to_string());
        }
    }
    Ok(out)
}

pub fn normalize_client_ids(ids: &[String]) -> String {
    let cleaned: Vec<String> = ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_string)
        .collect();
    if cleaned.is_empty() {
        DEFAULT_CLIENT_IDS.to_string()
    } else {
        cleaned.join(",")
    }
}

pub fn validate_server_cert_fingerprint(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let without_prefix = trimmed
        .strip_prefix("sha256:")
        .or_else(|| trimmed.strip_prefix("SHA256:"))
        .unwrap_or(trimmed);
    let stripped: String = without_prefix
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != ':')
        .collect::<String>()
        .to_ascii_lowercase();
    if stripped.is_empty() {
        return Ok(String::new());
    }
    if stripped.len() != 64 || !stripped.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Отпечаток сертификата сервера должен содержать 64 hex-символа (SHA-256)".into());
    }
    Ok(stripped)
}

/// Формирует детерминированный UUID v4 из аппаратного seed (MAC / machine-id роутера).
pub fn deterministic_device_id_from_seed(seed: &str) -> String {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(format!("xkeen-route-vkturn-device:{seed}").as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&hash[..16]);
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

fn read_hardware_device_seed() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let mut candidates = vec!["/sys/class/net/br0/address".to_string()];
        if let Ok(entries) = std::fs::read_dir("/sys/class/net") {
            let mut names: Vec<String> = entries
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| n != "lo" && n != "br0" && !n.starts_with("csq") && !n.starts_with("tun"))
                .collect();
            names.sort();
            for name in names {
                candidates.push(format!("/sys/class/net/{name}/address"));
            }
        }
        for path in candidates {
            if let Ok(raw) = std::fs::read_to_string(&path) {
                let mac = raw.trim().to_ascii_lowercase();
                if crate::config::is_valid_mac(&mac) && mac != "00:00:00:00:00:00" {
                    return Some(mac);
                }
            }
        }
        if let Ok(mid) = std::fs::read_to_string("/etc/machine-id") {
            let trimmed = mid.trim();
            if trimmed.len() >= 16 {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// Детерминированный device_id на основе MAC/идентификатора роутера с fallback на случайный UUID v4.
pub fn deterministic_device_id() -> String {
    match read_hardware_device_seed() {
        Some(seed) => deterministic_device_id_from_seed(&seed),
        None => crate::config::generate_uuid_v4(),
    }
}

/// Проверка на зарезервированные адреса RFC 6890 (исключаем из learned TURN IPs).
pub fn is_rfc6890_special_ipv4(ip: std::net::Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_documentation()
        || o[0] == 0
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // CGNAT 100.64.0.0/10
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // IETF Protocol Assignments 192.0.0.0/24
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19)) // Benchmarking 198.18.0.0/15
        || o[0] >= 240 // Reserved / Broadcast 240.0.0.0/4
}

pub fn ipv4_in_cidr(ip: std::net::Ipv4Addr, cidr: &str) -> bool {
    let Some((net_str, prefix_str)) = cidr.split_once('/') else {
        return false;
    };
    let (Ok(net), Ok(prefix)) = (net_str.parse::<std::net::Ipv4Addr>(), prefix_str.parse::<u32>()) else {
        return false;
    };
    if prefix == 0 {
        return true;
    }
    if prefix > 32 {
        return false;
    }
    let mask = !0u32 << (32 - prefix);
    (u32::from(ip) & mask) == (u32::from(net) & mask)
}

/// Строгая проверка TURN IP: не RFC 6890 special-use и входит в известные подсети VK TURN.
pub fn is_valid_turn_subnet_ip(ip: std::net::Ipv4Addr) -> bool {
    if is_rfc6890_special_ipv4(ip) {
        return false;
    }
    VK_TURN_CIDRS.iter().any(|c| ipv4_in_cidr(ip, c))
        || TURN_SUBNETS.iter().any(|s| ipv4_in_cidr(ip, s.cidr))
}

pub fn validate_custom_turn_ips(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let mut out = Vec::new();
    for part in trimmed.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let ip: std::net::Ipv4Addr = p
            .parse()
            .map_err(|_| format!("Некорректный IPv4-адрес TURN: {p}"))?;
        if is_rfc6890_special_ipv4(ip) {
            return Err(format!("Запрещённый спец-адрес в списке TURN IP: {ip}"));
        }
        out.push(ip.to_string());
    }
    Ok(out.join(","))
}

/// Политика восстановления воркеров (порт WorkerRecoveryPolicy из csqttr).
#[derive(Debug, Clone, Default)]
pub struct WorkerRecoveryPolicy {
    pub peak_active: u32,
    pub armed_target: u32,
    pub degraded_since: Option<std::time::Instant>,
    pub last_recovery_at: Option<std::time::Instant>,
    pub idle_scaled_target: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryAction {
    None,
    WarnPartialDegradation,
    RestartDegraded,
}

impl WorkerRecoveryPolicy {
    /// Фиксирует явное изменение целевого числа потоков через `SCALE_WORKERS`
    /// (в простое `idle_scaled == true` снижает планку, чтобы 4 потока не вызывали ложный `RestartDegraded`).
    pub fn on_scale(&mut self, scaled_workers: u32, idle_scaled: bool) {
        self.degraded_since = None;
        if idle_scaled {
            self.idle_scaled_target = Some(scaled_workers);
            self.peak_active = self.peak_active.min(scaled_workers);
            self.armed_target = scaled_workers;
        } else {
            self.idle_scaled_target = None;
            self.armed_target = scaled_workers;
            self.peak_active = self.peak_active.min(scaled_workers);
        }
    }

    pub fn observe(&mut self, active: u32, target: u32, now: std::time::Instant) -> RecoveryAction {
        let effective_target = self.idle_scaled_target.unwrap_or(target);
        if self.idle_scaled_target.is_none() {
            if active > self.peak_active {
                self.peak_active = active;
            }
            if effective_target > self.armed_target {
                self.armed_target = effective_target;
            }
        } else {
            self.armed_target = effective_target;
            self.peak_active = active.min(effective_target);
        }
        let floor = self.armed_target.max(self.peak_active);
        if floor == 0 || active >= floor || active == 0 {
            self.degraded_since = None;
            return RecoveryAction::None;
        }
        // Частичная деградация: активных потоков меньше половины целевого/пикового уровня.
        if active.saturating_mul(2) < floor {
            let since = *self.degraded_since.get_or_insert(now);
            let elapsed = now.saturating_duration_since(since);
            if elapsed >= std::time::Duration::from_secs(PARTIAL_DEGRADATION_RESTART_SECS) {
                let cooldown_ok = self
                    .last_recovery_at
                    .is_none_or(|t| now.saturating_duration_since(t) >= std::time::Duration::from_secs(PARTIAL_DEGRADATION_COOLDOWN_SECS));
                if cooldown_ok {
                    self.last_recovery_at = Some(now);
                    self.degraded_since = None;
                    return RecoveryAction::RestartDegraded;
                }
            } else if elapsed >= std::time::Duration::from_secs(PARTIAL_DEGRADATION_SECS) {
                return RecoveryAction::WarnPartialDegradation;
            }
        } else {
            self.degraded_since = None;
        }
        RecoveryAction::None
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Текст лицензии ядра CSQTT (PolyForm Noncommercial 1.0.0) и обязательные уведомления (BUG-227).
#[allow(dead_code)]
pub const CSQTTR_LICENSE_TEXT: &str = include_str!("assets/LICENSE-csqttr.md");
#[allow(dead_code)]
pub const CSQTTR_REQUIRED_NOTICE: &str = "Required Notice: Copyright 2026 amurcanov.\nRequired Notice: Commercial use of CSQTT requires a separate written license from the licensor.\nRequired Notice: Redistributions and derivative works must retain attribution to the original CSQTT project and these notices.";

/// Политика проверки сети VK при ACTIVE_ZERO / NETWORK_SUSPECT.
pub struct VkNetworkProbePolicy;

impl VkNetworkProbePolicy {
    pub async fn probe_vk_reachability(http: &reqwest::Client) -> bool {
        for url in VK_PROBE_URLS {
            if let Ok(resp) = http
                .head(*url)
                .timeout(std::time::Duration::from_secs(4))
                .send()
                .await
            {
                if resp.status().as_u16() < 500 {
                    return true;
                }
            }
        }
        false
    }
}

/// Парсер диагностики Gooby из лога csqtt-client.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GoobyLogStatus {
    pub active: bool,
    pub strategy: Option<String>,
    pub detail: Option<String>,
}

pub struct GoobyLogParser;

impl GoobyLogParser {
    pub fn parse_line(line: &str) -> Option<GoobyLogStatus> {
        let lower = line.to_lowercase();
        if !lower.contains("gooby") {
            return None;
        }
        let strategy = if lower.contains("gentle") {
            Some("gentle".to_string())
        } else if lower.contains("extended") {
            Some("extended".to_string())
        } else if lower.contains("current") {
            Some("current".to_string())
        } else {
            None
        };
        let is_err = lower.contains("disabled")
            || lower.contains("failed")
            || lower.contains("error")
            || lower.contains("[фатал]")
            || lower.contains("ошибк")
            || lower.contains("требует")
            || lower.contains("недоступн");
        Some(GoobyLogStatus {
            active: !is_err,
            strategy,
            detail: Some(line.trim().to_string()),
        })
    }
}

/// Парсер `__CSQTT_STREAM__|{json}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamDiagnostic {
    pub worker: u32,
    pub stage: String,
    pub status: String,
    pub reason: String,
}

pub struct StreamDiagnosticParser;

impl StreamDiagnosticParser {
    pub fn parse(payload: &str) -> Option<StreamDiagnostic> {
        let json: serde_json::Value = serde_json::from_str(payload).ok()?;
        let stage = json.get("stage").and_then(|v| v.as_str())?.to_string();
        let status = json.get("status").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let reason = json.get("reason").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let worker = json.get("worker").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        Some(StreamDiagnostic { worker, stage, status, reason })
    }
}

/// Парсер `__CSQTT_TRAFFIC__|{json}` (`traffic_diagnostics.rs`: `app_up_bytes`, `app_down_bytes`, `elapsed_ms`, `active`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrafficDiagnostic {
    pub bytes_up: Option<u64>,
    pub bytes_down: Option<u64>,
    pub tx_bps: Option<u64>,
    pub rx_bps: Option<u64>,
    pub active: Option<u32>,
}

pub struct TrafficDiagnosticParser;

impl TrafficDiagnosticParser {
    pub fn parse(payload: &str) -> Option<TrafficDiagnostic> {
        let json: serde_json::Value = serde_json::from_str(payload).ok()?;
        if !json.is_object() {
            return None;
        }
        let elapsed_ms = json.get("elapsed_ms").and_then(|v| v.as_u64()).filter(|ms| *ms > 0);
        let app_up = json.get("app_up_bytes").and_then(|v| v.as_u64());
        let app_down = json.get("app_down_bytes").and_then(|v| v.as_u64());
        let tx_bps = json.get("tx_bps").and_then(|v| v.as_u64()).or_else(|| {
            app_up.zip(elapsed_ms).map(|(b, ms)| b.saturating_mul(1000) / ms)
        });
        let rx_bps = json.get("rx_bps").and_then(|v| v.as_u64()).or_else(|| {
            app_down.zip(elapsed_ms).map(|(b, ms)| b.saturating_mul(1000) / ms)
        });
        Some(TrafficDiagnostic {
            bytes_up: json.get("bytes_up").and_then(|v| v.as_u64()),
            bytes_down: json.get("bytes_down").and_then(|v| v.as_u64()),
            tx_bps,
            rx_bps,
            active: json.get("active").and_then(|v| v.as_u64()).map(|n| n as u32),
        })
    }
}

/// Аргументы Gooby (порт `GoobyPolicy.arguments` из `GoobyPolicy.kt`):
/// никогда не добавляется при UDP!
pub fn gooby_cli_args(enabled: bool, transport: &str, strategy: &str) -> Vec<String> {
    if !enabled || !transport.eq_ignore_ascii_case("tcp") {
        return Vec::new();
    }
    let selected = normalize_gooby_strategy(strategy);
    if selected == "current" {
        vec!["--gooby".to_string()]
    } else {
        vec![
            "--gooby".to_string(),
            "--gooby-strategy".to_string(),
            selected.to_string(),
        ]
    }
}

/// Монотонная эпоха подключений (порт `nextTunnelGenerationId` из `TunnelLifecycleState.kt`).
pub fn next_generation_id(now_seconds: u64, current: u64) -> u64 {
    now_seconds.max(current.saturating_add(1))
}

/// Число потоков с учётом транспорта: для TCP не нужно 30 потоков, ограничиваем до TCP_AUTO_WORKERS_CAP при автовыборе.
pub fn effective_workers_for_transport(cfg: &VkTurnConfig, transport: &str) -> u32 {
    let base = effective_workers(cfg);
    if transport == "tcp" && cfg.streams == 0 {
        base.min(TCP_AUTO_WORKERS_CAP)
    } else {
        base
    }
}

pub mod auth;
pub mod health;
pub mod subscriptions;
pub mod tunnel;

pub use auth::*;
pub use health::*;
pub use subscriptions::*;
pub use tunnel::*;

#[cfg(test)]
mod tests;
