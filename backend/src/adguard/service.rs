use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::LazyLock;
use std::time::Duration;
use tokio::sync::RwLock;
use crate::config::AdGuardConfig;
use super::{agh_request, get_status};
use super::iptables::is_adguard_iptables_active;
use super::yaml::{detect_agh_loop_risk, ensure_default_adguard_config, find_adguard_config};
#[cfg(target_os = "linux")]
use super::{
    apply_adguard_iptables_async, detect_adguard_dns_port, get_adguard_port_from_yaml,
    remove_adguard_iptables_async, sanitize_and_heal_adguard_yaml,
};

/// Тестирование локального UDP DNS слушателя AdGuard Home
pub async fn test_agh_dns_listener(host: &str, port: u16) -> bool {
    let addr = match format!("{}:{}", host, port).parse::<SocketAddr>() {
        Ok(a) => a,
        Err(_) => return false,
    };

    let bind_addr = if addr.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" };
    let sock = match tokio::net::UdpSocket::bind(bind_addr).await {
        Ok(s) => s,
        Err(_) => return false,
    };

    if sock.connect(addr).await.is_err() {
        return false;
    }

    // DNS-запрос для probe.test (IN A)
    let query: [u8; 28] = [
        0xAD, 0x64, // TxID
        0x01, 0x00, // Flags: standard query, RD=1
        0x00, 0x01, // QDCOUNT: 1
        0x00, 0x00, // ANCOUNT: 0
        0x00, 0x00, // NSCOUNT: 0
        0x00, 0x00, // ARCOUNT: 0
        0x05, b'p', b'r', b'o', b'b', b'e',
        0x04, b't', b'e', b's', b't',
        0x00,       // null label
        0x00, 0x01, // QTYPE: A
        0x00, 0x01, // QCLASS: IN
    ];

    if sock.send(&query).await.is_err() {
        return false;
    }

    let mut buf = [0u8; 512];
    match tokio::time::timeout(Duration::from_millis(2500), sock.recv(&mut buf)).await {
        Ok(Ok(n)) => crate::zapret::validate_dns_response((0xAD, 0x64), &buf[..n]),
        _ => false,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AghDiagnostics {
    pub port_53_status: String,
    pub port_3000_status: String,
    pub dnsmasq_redirect_active: bool,
    pub iptables_redirect_active: bool,
    pub detected_service_path: Option<String>,
    pub detected_config_path: Option<String>,
    pub loop_risk: bool,
    pub recommendations: Vec<String>,
}

pub const AGH_IPTABLES_CHAIN: &str = "XKEEN_ADGUARD";
pub const AGH_LAN_INTERFACES: &[&str] = &["br+", "Bridge+", "ra+"];
pub const DEFAULT_ADGUARD_PORT: u16 = 5353;
pub const DEFAULT_ADGUARD_DNS_FALLBACK_PORT: u16 = 5354;

/// Проверка активности процесса AdGuardHome на роутере (на не-Linux платформах возвращает true для dev/test).
pub fn is_adguard_process_alive() -> bool {
    #[cfg(target_os = "linux")]
    {
        crate::system::is_process_running("AdGuardHome")
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// Запуск комплексной диагностики интеграции AdGuard Home
pub async fn get_diagnostics(
    http: &reqwest::Client,
    cfg: &AdGuardConfig,
    router_ip: Option<&str>,
) -> AghDiagnostics {
    let mut recommendations = Vec::new();

    // 1. Проверка доступности портов
    let port_53_active = test_agh_dns_listener(&cfg.host, cfg.dns_port).await;
    let port_53_status = if port_53_active {
        "active".to_string()
    } else {
        "inactive".to_string()
    };

    let status = get_status(http, cfg).await;
    let port_3000_status = if status.running {
        "active".to_string()
    } else {
        "inactive".to_string()
    };

    // 2. Обнаружение файлов конфигурации и службы
    let detected_service_path = find_adguard_init_script().map(|p| p.to_string_lossy().to_string());
    let detected_config_path = find_adguard_config().map(|p| p.to_string_lossy().to_string());
    let detected_binary_path = find_adguard_binary().map(|p| p.to_string_lossy().to_string());

    // 3. Проверка iptables NAT редиректов (Linux) с точным поиском порта AdGuard / XKEEN_ADGUARD
    let iptables_redirect_active = is_adguard_iptables_active(cfg.dns_port);
    let dnsmasq_redirect_active = iptables_redirect_active;

    // 4. Проверка риска циклов
    let mut loop_risk = false;
    if status.running {
        if let Ok(dns_info) = agh_request(http, cfg, reqwest::Method::GET, "/control/dns_info", None, 3).await {
            let mut upstreams = Vec::new();
            if let Some(arr) = dns_info.get("upstream_dns").and_then(|a| a.as_array()) {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        upstreams.push(s.to_string());
                    }
                }
            }
            let check_port = if cfg.dns_port > 0 { cfg.dns_port } else { DEFAULT_ADGUARD_PORT };
            let (lr, lw) = detect_agh_loop_risk(&upstreams, router_ip, check_port);
            loop_risk = lr;
            if let Some(w) = lw {
                recommendations.push(w);
            }
        }
    }

    // Рекомендации
    if !status.running {
        if detected_service_path.is_none() && detected_binary_path.is_none() {
            recommendations.push("AdGuard Home не установлен в системе Entware. Нажмите «Установить и запустить AdGuard Home» или выполните 'opkg install adguardhome'.".to_string());
        } else if detected_service_path.is_none() && detected_binary_path.is_some() {
            recommendations.push("Бинарный файл AdGuard Home обнаружен. Init-скрипт будет автоматически создан при первом запуске службы.".to_string());
        } else {
            recommendations.push("Служба AdGuard Home остановлена или веб-интерфейс недоступен на порту 3000.".to_string());
        }
    } else if !port_53_active && cfg.dns_port == 53 {
        recommendations.push("AdGuard Home запущен, но UDP-порт DNS 53 не отвечает на запросы.".to_string());
    }

    if status.running && cfg.dns_port != 53 && !iptables_redirect_active {
        recommendations.push(format!(
            "Причина 0 заблокированной рекламы: AdGuard Home слушает порт {} (порт 53 занят Keenetic ndnproxy). Запросы устройств идут на 53 порт и не попадают в фильтр AdGuard. Настройте upstream в Keenetic ndnproxy на 127.0.0.1:{} или включите перенаправление DNS в iptables.",
            cfg.dns_port, cfg.dns_port
        ));
    }

    if status.running && !status.protection_enabled {
        recommendations.push("Защита AdGuard Home временно выключена — блокировка рекламы и трекеров не выполняется.".to_string());
    }

    AghDiagnostics {
        port_53_status,
        port_3000_status,
        dnsmasq_redirect_active,
        iptables_redirect_active,
        detected_service_path,
        detected_config_path,
        loop_risk,
        recommendations,
    }
}

/// Поиск существующего init-скрипта AdGuard Home в Entware
pub fn find_adguard_init_script() -> Option<PathBuf> {
    let standard = [
        "/opt/etc/init.d/S99adguardhome",
        "/opt/etc/init.d/S99AdGuardHome",
        "/opt/etc/init.d/S99adguard",
        "/opt/etc/init.d/S99AdguardHome",
        "/opt/etc/init.d/adguardhome",
    ];
    for p in &standard {
        let path = PathBuf::from(p);
        if path.is_file() {
            return Some(path);
        }
    }

    if let Ok(entries) = std::fs::read_dir("/opt/etc/init.d") {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
                if name.contains("adguard") {
                    return Some(path);
                }
            }
        }
    }
    None
}

/// Поиск исполняемого файла AdGuardHome в стандартных путях Keenetic/Entware и PATH
pub fn find_adguard_binary() -> Option<PathBuf> {
    let standard = [
        "/opt/bin/AdGuardHome",
        "/opt/bin/adguardhome",
        "/opt/sbin/AdGuardHome",
        "/opt/sbin/adguardhome",
        "/opt/etc/AdGuardHome/AdGuardHome",
        "/opt/AdGuardHome/AdGuardHome",
        "/opt/root/AdGuardHome/AdGuardHome",
        "/opt/home/AdGuardHome/AdGuardHome",
        "/opt/var/AdGuardHome/AdGuardHome",
    ];
    for p in &standard {
        let path = PathBuf::from(p);
        if path.is_file() {
            return Some(path);
        }
    }

    #[cfg(target_os = "linux")]
    {
        for cmd in &["AdGuardHome", "adguardhome"] {
            if let Ok(out) = std::process::Command::new("which").arg(cmd).output() {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if !s.is_empty() && std::path::Path::new(&s).is_file() {
                        return Some(PathBuf::from(s));
                    }
                }
            }
        }
    }

    None
}

/// Поиск конфигурационного файла AdGuardHome.yaml

/// Генерация автономного скрипта инициализации /opt/etc/init.d/S99adguardhome
pub fn generate_adguard_init_script_content(bin_path: &str, conf_path: &str, work_dir: &str) -> String {
    let total_mb = crate::system::detect_total_ram_mb();
    let (mem_mb, gogc) = crate::system::recommended_adguard_memory_profile(total_mb);
    generate_adguard_init_script_content_with_mem(bin_path, conf_path, work_dir, mem_mb, gogc)
}

/// Генерация init-скрипта AdGuard Home с явными лимитами Go GC (`GOMEMLIMIT` / `GOGC`).
pub fn generate_adguard_init_script_content_with_mem(
    bin_path: &str,
    conf_path: &str,
    work_dir: &str,
    mem_mb: u32,
    gogc: u32,
) -> String {
    format!(
r#"#!/bin/sh

export PATH="/opt/sbin:/opt/bin:/usr/sbin:/usr/bin:/sbin:/bin"
export GOMEMLIMIT="{mem_mb}MiB"
export GOGC="{gogc}"
ENABLED=yes

NAME="AdGuardHome"
BIN="{bin_path}"
WORK_DIR="{work_dir}"
CONF="{conf_path}"
PID_FILE="/opt/var/run/AdGuardHome.pid"
LOG_FILE="/opt/var/log/adguardhome.log"

mkdir -p /opt/var/run /opt/var/log "$WORK_DIR" 2>/dev/null

is_running() {{
    if [ -f "$PID_FILE" ]; then
        pid=$(cat "$PID_FILE" 2>/dev/null)
        if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
            return 0
        fi
    fi
    pid=$(pidof AdGuardHome 2>/dev/null || pgrep -f "$BIN" 2>/dev/null)
    if [ -n "$pid" ]; then
        echo "$pid" | awk '{{print $1}}' > "$PID_FILE"
        return 0
    fi
    return 1
}}

start() {{
    if [ "$ENABLED" != "yes" ] && [ "${{XKEEN_AGH_FORCE:-0}}" != "1" ]; then
        echo "$NAME is disabled (ENABLED=$ENABLED), skipping start"
        return 0
    fi
    if is_running; then
        echo "$NAME is already running"
        return 0
    fi
    echo "Starting $NAME..."
    if [ ! -f "$CONF" ]; then
        mkdir -p "$(dirname "$CONF")" 2>/dev/null
    fi
    "$BIN" -c "$CONF" -w "$WORK_DIR" --no-check-update >> "$LOG_FILE" 2>&1 &
    pid=$!
    echo "$pid" > "$PID_FILE"
    sleep 1
    if kill -0 "$pid" 2>/dev/null; then
        echo "$NAME started (pid $pid)"
        return 0
    else
        echo "Failed to start $NAME, check $LOG_FILE" >&2
        return 1
    fi
}}

stop() {{
    echo "Stopping $NAME..."
    if is_running; then
        pid=$(cat "$PID_FILE" 2>/dev/null)
        [ -n "$pid" ] && kill "$pid" 2>/dev/null
        sleep 1
        killall -15 AdGuardHome 2>/dev/null || true
        sleep 1
        killall -9 AdGuardHome 2>/dev/null || true
        rm -f "$PID_FILE"
    else
        killall -9 AdGuardHome 2>/dev/null || true
    fi
    echo "$NAME stopped"
    return 0
}}

restart() {{
    stop
    sleep 1
    start
}}

status() {{
    if is_running; then
        echo "$NAME is running (pid $(cat "$PID_FILE"))"
        return 0
    else
        echo "$NAME is stopped"
        return 1
    fi
}}

case "$1" in
    start) start ;;
    stop) stop ;;
    restart) restart ;;
    status) status ;;
    *) echo "Usage: $0 {{start|stop|restart|status}}" >&2; exit 1 ;;
esac
"#
    )
}

/// Определение архитектуры AdGuard Home по строке архитектуры и endianness
pub fn detect_adguard_arch_with_endian(arch_str: &str, is_little_endian: bool) -> &'static str {
    let m = arch_str.trim().to_lowercase();
    if m.contains("aarch64") || m.contains("arm64") || m.contains("armv8") {
        "arm64"
    } else if m.contains("armv7") || m.contains("armhf") {
        "armv7"
    } else if m.contains("armv6") {
        "armv6"
    } else if m.contains("armv5") {
        "armv5"
    } else if m.contains("mipsle") || m.contains("mipsel") {
        "mipsle_softfloat"
    } else if m.contains("mipsbe") || m.contains("mipseb") {
        "mips_softfloat"
    } else if m.contains("mips") {
        if is_little_endian {
            "mipsle_softfloat"
        } else {
            "mips_softfloat"
        }
    } else if m.contains("x86_64") || m.contains("amd64") {
        "amd64"
    } else if m.contains("i386") || m.contains("i686") || m.contains("386") {
        "386"
    } else if m.contains("arm") {
        "armv7"
    } else {
        "arm64"
    }
}

/// Определение архитектуры AdGuard Home по строке архитектуры (из uname или cfg)
pub fn detect_adguard_arch_from_str(arch_str: &str) -> &'static str {
    detect_adguard_arch_with_endian(arch_str, false)
}

/// Определение архитектуры для официальных архивов AdGuard Home
pub fn detect_adguard_arch() -> &'static str {
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = std::process::Command::new("uname").arg("-m").output() {
            let m = String::from_utf8_lossy(&out.stdout);
            if !m.trim().is_empty() {
                return detect_adguard_arch_with_endian(&m, cfg!(target_endian = "little"));
            }
        }
    }

    detect_adguard_arch_with_endian(crate::updater::current_arch(), cfg!(target_endian = "little"))
}

/// Генерация готовой стандартной конфигурации AdGuardHome.yaml
/// Задает schema_version: 29 для полного пропуска мастера первичной настройки (setup wizard)

/// Проверка наличия или автоматическое создание init-скрипта службы
pub fn ensure_adguard_init_script() -> Result<PathBuf, String> {
    if let Some(script) = find_adguard_init_script() {
        return Ok(script);
    }

    let bin = find_adguard_binary().ok_or_else(|| {
        "Бинарный файл AdGuardHome не найден в системе (проверены /opt/AdGuardHome, /opt/bin, /opt/sbin и PATH)".to_string()
    })?;

    let conf = find_adguard_config().unwrap_or_else(|| {
        let is_53_free = std::net::UdpSocket::bind("0.0.0.0:53").is_ok();
        let port = if is_53_free { 53 } else { DEFAULT_ADGUARD_DNS_FALLBACK_PORT };
        ensure_default_adguard_config(port, 3000)
    });
    let work_dir = conf
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| "/opt/etc/AdGuardHome".to_string());

    let target_script = PathBuf::from("/opt/etc/init.d/S99adguardhome");
    if let Some(parent) = target_script.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let content = generate_adguard_init_script_content(
        &bin.to_string_lossy(),
        &conf.to_string_lossy(),
        &work_dir,
    );

    std::fs::write(&target_script, content)
        .map_err(|e| format!("Не удалось создать init-скрипт {:?}: {e}", target_script))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&target_script, std::fs::Permissions::from_mode(0o755));
    }

    crate::log_i!("Автоматически создан init-скрипт службы AdGuard Home: {:?}", target_script);
    Ok(target_script)
}

/// Путь к логу службы AdGuard Home в приватном runtime-каталоге (`0700`, AUD-44).
pub fn agh_service_log_path() -> PathBuf {
    crate::system::private_runtime_dir().join("agh_service.log")
}

/// Fail-closed проверка SHA-256 архива AdGuardHome по официальному `checksums.txt` (AUD-11).
pub fn verify_adguard_checksums_txt(
    archive_bytes: &[u8],
    filename: &str,
    checksums_txt: &str,
) -> Result<String, String> {
    crate::api::zapret::diagnostics::verify_sha256_manifest(archive_bytes, filename, checksums_txt)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AdGuardInstallStatus {
    pub running: bool,
    pub stage: String,
    pub stage_label: String,
    pub percent: u8,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_bps: u64,
    pub source_label: Option<String>,
    pub route: Option<String>,
    pub output: Option<String>,
    pub error: Option<String>,
    pub updated_at: Option<i64>,
}

static ADGUARD_INSTALL_STATUS: LazyLock<RwLock<AdGuardInstallStatus>> =
    LazyLock::new(|| RwLock::new(AdGuardInstallStatus::default()));
static ADGUARD_INSTALL_RUNNING: AtomicBool = AtomicBool::new(false);

pub async fn get_adguard_install_status() -> AdGuardInstallStatus {
    ADGUARD_INSTALL_STATUS.read().await.clone()
}

async fn update_install_status(f: impl FnOnce(&mut AdGuardInstallStatus)) {
    let mut guard = ADGUARD_INSTALL_STATUS.write().await;
    f(&mut guard);
    guard.updated_at = Some(chrono::Utc::now().timestamp());
}

/// Запустить фоновую установку AdGuard Home (single-flight) без блокировки HTTP-запроса.
pub async fn start_adguard_install(state: crate::AppState) -> Result<AdGuardInstallStatus, String> {
    if ADGUARD_INSTALL_RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Ok(get_adguard_install_status().await);
    }

    update_install_status(|st| {
        *st = AdGuardInstallStatus {
            running: true,
            stage: "downloading".to_string(),
            stage_label: "Подготовка загрузки AdGuard Home…".to_string(),
            percent: 2,
            downloaded_bytes: 0,
            total_bytes: None,
            speed_bps: 0,
            source_label: None,
            route: None,
            output: None,
            error: None,
            updated_at: Some(chrono::Utc::now().timestamp()),
        };
    })
    .await;

    let initial = get_adguard_install_status().await;
    tokio::spawn(async move {
        let proxy_url = {
            let cfg = state.cfg_snapshot().await;
            let live = crate::mihomo::get_active_server(&state.http, &cfg)
                .await
                .ok()
                .flatten()
                .map(|s| !s.id.eq_ignore_ascii_case("DIRECT") && !s.id.eq_ignore_ascii_case("REJECT"))
                .unwrap_or(false);
            if live {
                Some(cfg.mihomo_proxy_url())
            } else {
                None
            }
        };
        let res = install_adguard_package_with_proxy(proxy_url.as_deref()).await;
        match res {
            Ok(out) => {
                update_install_status(|st| {
                    st.running = false;
                    st.stage = "done".to_string();
                    st.stage_label = "AdGuard Home успешно установлен".to_string();
                    st.percent = 100;
                    st.speed_bps = 0;
                    st.output = Some(out);
                    st.error = None;
                })
                .await;
            }
            Err(err) => {
                crate::log_e!("Ошибка установки AdGuard Home: {err}");
                update_install_status(|st| {
                    st.running = false;
                    st.stage = "error".to_string();
                    st.stage_label = format!("Ошибка установки: {err}");
                    st.speed_bps = 0;
                    st.error = Some(err);
                })
                .await;
            }
        }
        ADGUARD_INSTALL_RUNNING.store(false, Ordering::Release);
    });

    Ok(initial)
}

#[cfg(target_os = "linux")]
fn build_adguard_download_plan<'a>(
    urls: &'a [String],
    preferred_proxy: Option<&'a str>,
) -> Vec<(&'static str, Option<&'a str>, &'a str)> {
    // Собираем уникальные локальные прокси (настроенный Mihomo + стандартные 7890/7892).
    let mut proxies: Vec<&'a str> = Vec::new();
    if let Some(px) = preferred_proxy.map(str::trim).filter(|s| !s.is_empty()) {
        proxies.push(px);
    }
    for def_px in ["http://127.0.0.1:7890", "http://127.0.0.1:7892"] {
        if !proxies.contains(&def_px) {
            proxies.push(def_px);
        }
    }

    let mut plan: Vec<(&'static str, Option<&'a str>, &'a str)> = Vec::new();
    // 1. Сначала пробуем только основной прямой CDN (static.adguard.com, быстрый connect_timeout 5с),
    //    не сжигая 2×90с на заведомо заблокированные прямые попытки (особенно GitHub).
    if let Some(first) = urls.first() {
        plan.push(("Прямой канал", None, first.as_str()));
    }
    // 2. Если прямой не прошёл (БС/блокировка), идём через локальный прокси в прямом порядке: static.adguard.com -> github.
    for px in proxies {
        let route_label = if px.ends_with(":7890") {
            "Прокси :7890"
        } else if px.ends_with(":7892") {
            "Прокси :7892"
        } else {
            "Прокси Mihomo"
        };
        for url in urls {
            plan.push((route_label, Some(px), url.as_str()));
        }
    }
    // 3. Резерв: прямой GitHub на случай отсутствия прокси
    for url in urls.iter().skip(1) {
        plan.push(("Прямой канал (резерв)", None, url.as_str()));
    }
    plan
}

/// Автоматическая загрузка официального бинарника AdGuard Home с CDN и установка
pub async fn install_adguard_package() -> Result<String, String> {
    install_adguard_package_with_proxy(None).await
}

async fn install_adguard_package_with_proxy(preferred_proxy: Option<&str>) -> Result<String, String> {
    #[cfg(target_os = "linux")]
    {
        let arch = detect_adguard_arch();
        crate::log_i!("Запуск загрузки и установки AdGuard Home для архитектуры '{}'...", arch);

        let filename = format!("AdGuardHome_linux_{arch}.tar.gz");
        let archive_urls = vec![
            format!("https://static.adguard.com/adguardhome/release/{filename}"),
            format!("https://github.com/AdguardTeam/AdGuardHome/releases/latest/download/{filename}"),
        ];
        let checksum_urls = vec![
            "https://static.adguard.com/adguardhome/release/checksums.txt".to_string(),
            "https://github.com/AdguardTeam/AdGuardHome/releases/latest/download/checksums.txt".to_string(),
        ];

        for dir in ["/opt/var/log", "/opt/var/run", "/opt/etc/AdGuardHome", "/opt/bin", "/opt/AdGuardHome"] {
            let _ = tokio::fs::create_dir_all(dir).await;
        }

        let stage_dir = crate::system::private_runtime_dir().join(format!(
            "agh_stage_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_millis()
        ));
        {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&stage_dir)
                .map_err(|e| format!("Не удалось создать приватный каталог {stage_dir:?}: {e}"))?;
        }
        let archive_path = stage_dir.join(&filename);
        let dl_started_all = std::time::Instant::now();
        let _ = dl_started_all;

        let download_plan = build_adguard_download_plan(&archive_urls, preferred_proxy);
        let mut downloaded_ok: Option<(u64, String, &'static str, &'static str)> = None;
        for (route_label, px_opt, url) in download_plan {
            let source_label = if url.contains("static.adguard.com") {
                "CDN static.adguard.com"
            } else {
                "GitHub Releases"
            };
            crate::log_i!("[AGH] Попытка загрузки {filename} ({source_label}, {route_label})...");
            update_install_status(|st| {
                st.stage = "downloading".to_string();
                st.source_label = Some(source_label.to_string());
                st.route = Some(route_label.to_string());
                st.stage_label = format!("Подключение: {source_label} ({route_label})…");
                st.downloaded_bytes = 0;
                st.total_bytes = None;
                st.speed_bps = 0;
                st.percent = st.percent.max(5);
            })
            .await;

            let started = std::time::Instant::now();
            let mut last_ui_emit = std::time::Instant::now();
            let (tx, mut rx) = tokio::sync::watch::channel((0u64, None::<u64>));
            let progress_task = tokio::spawn(async move {
                while rx.changed().await.is_ok() {
                    let (dl, total) = *rx.borrow();
                    let elapsed = started.elapsed().as_secs_f64().max(0.1);
                    let speed = (dl as f64 / elapsed) as u64;
                    let pct = match total {
                        Some(tot) if tot > 0 => {
                            let ratio = (dl as f64 / tot as f64).clamp(0.0, 1.0);
                            (8.0 + ratio * 67.0).round() as u8
                        }
                        _ => {
                            let mb = dl as f64 / (1024.0 * 1024.0);
                            (8.0 + (mb * 3.5).min(60.0)).round() as u8
                        }
                    };
                    let mb_done = dl as f64 / (1024.0 * 1024.0);
                    let mb_total = total.map(|t| format!(" / {:.1} МБ", t as f64 / (1024.0 * 1024.0))).unwrap_or_default();
                    let spd_kb = speed / 1024;
                    update_install_status(|st| {
                        st.downloaded_bytes = dl;
                        st.total_bytes = total;
                        st.speed_bps = speed;
                        st.percent = pct.clamp(5, 75);
                        st.stage_label = format!(
                            "Скачивание ({source_label}, {route_label}): {mb_done:.1}{mb_total} МБ · {spd_kb} КБ/с"
                        );
                    })
                    .await;
                }
            });

            let timeout_secs = if px_opt.is_some() { 120 } else { 45 };
            let dl_res = crate::safe_http::fetch_to_file_bounded_with_proxy(
                url,
                &archive_path,
                64 * 1024 * 1024,
                timeout_secs,
                false,
                &[],
                px_opt,
                |dl, tot| {
                    if dl == 0 || Some(dl) == tot || last_ui_emit.elapsed() >= Duration::from_millis(250) {
                        last_ui_emit = std::time::Instant::now();
                        let _ = tx.send((dl, tot));
                    }
                },
            )
            .await;
            drop(tx);
            let _ = progress_task.await;

            match dl_res {
                Ok((bytes_len, _, sha_hex)) if bytes_len > 1_000_000 => {
                    crate::log_i!(
                        "[AGH] ✓ Архив загружен ({:.2} МБ) с {source_label} ({route_label}) за {:.1} с",
                        bytes_len as f64 / (1024.0 * 1024.0),
                        started.elapsed().as_secs_f64()
                    );
                    downloaded_ok = Some((bytes_len, sha_hex, source_label, route_label));
                    break;
                }
                Ok((bytes_len, _, _)) => {
                    crate::log_w!("[AGH] Ответ слишком мал ({bytes_len} байт) с {source_label} ({route_label})");
                    let _ = tokio::fs::remove_file(&archive_path).await;
                }
                Err(e) => {
                    crate::log_w!("[AGH] Ошибка загрузки с {source_label} ({route_label}): {e}");
                    let _ = tokio::fs::remove_file(&archive_path).await;
                }
            }
        }

        let (_, archive_sha_hex, _, _) = match downloaded_ok {
            Some(v) => v,
            None => {
                let _ = tokio::fs::remove_dir_all(&stage_dir).await;
                return Err(format!(
                    "Ошибка: не удалось скачать архив {filename} с CDN static.adguard.com и GitHub."
                ));
            }
        };

        update_install_status(|st| {
            st.stage = "verifying".to_string();
            st.percent = 78;
            st.speed_bps = 0;
            st.stage_label = "Загрузка checksums.txt и проверка SHA-256…".to_string();
        })
        .await;

        let mut checksums_txt: Option<String> = None;
        for (route_label, px_opt, c_url) in build_adguard_download_plan(&checksum_urls, preferred_proxy) {
            let timeout_secs = if px_opt.is_some() { 20 } else { 10 };
            match crate::safe_http::fetch_bytes_bounded_with_proxy(
                c_url,
                512 * 1024,
                timeout_secs,
                false,
                &[],
                px_opt,
            )
            .await
            {
                Ok(bytes) => {
                    let txt = String::from_utf8_lossy(&bytes).to_string();
                    if !txt.trim().is_empty() {
                        crate::log_i!("[AGH] ✓ Загружен checksums.txt ({route_label})");
                        checksums_txt = Some(txt);
                        break;
                    }
                }
                Err(e) => {
                    crate::log_w!("[AGH] Не удалось загрузить checksums.txt ({route_label}): {e}");
                }
            }
        }
        let checksums_txt = match checksums_txt {
            Some(txt) => txt,
            None => {
                let _ = tokio::fs::remove_dir_all(&stage_dir).await;
                return Err("SHA-256 проверка AdGuard Home обязательна (fail-closed): не удалось загрузить checksums.txt".to_string());
            }
        };
        if let Err(e) = crate::api::zapret::diagnostics::verify_sha256_digest_manifest(
            &archive_sha_hex,
            &filename,
            &checksums_txt,
        ) {
            let _ = tokio::fs::remove_dir_all(&stage_dir).await;
            return Err(e);
        }

        update_install_status(|st| {
            st.stage = "extracting".to_string();
            st.percent = 84;
            st.stage_label = "Распаковка бинарного файла AdGuard Home…".to_string();
        })
        .await;

        let archive_clone = archive_path.clone();
        let stage_clone = stage_dir.clone();
        let extract_res = tokio::task::spawn_blocking(move || {
            let file = std::fs::File::open(&archive_clone)
                .map_err(|e| format!("Не удалось открыть архив для распаковки: {e}"))?;
            let reader = std::io::BufReader::with_capacity(64 * 1024, file);
            crate::api::zapret::diagnostics::safe_extract_targz_reader_to_dir(reader, &stage_clone)
        })
        .await
        .map_err(|e| format!("Ошибка задачи распаковки AdGuard Home: {e}"))?;
        let _ = tokio::fs::remove_file(&archive_path).await;
        if let Err(e) = extract_res {
            let _ = tokio::fs::remove_dir_all(&stage_dir).await;
            return Err(e);
        }

        update_install_status(|st| {
            st.stage = "configuring".to_string();
            st.percent = 92;
            st.stage_label = "Установка бинарника и создание службы AdGuard Home…".to_string();
        })
        .await;

        let extracted_bin = if stage_dir.join("AdGuardHome/AdGuardHome").is_file() {
            stage_dir.join("AdGuardHome/AdGuardHome")
        } else if stage_dir.join("AdGuardHome").is_file() {
            stage_dir.join("AdGuardHome")
        } else {
            let _ = tokio::fs::remove_dir_all(&stage_dir).await;
            return Err("Ошибка: бинарный файл AdGuardHome не найден после распаковки архива.".to_string());
        };

        // Fail-closed проверка ELF-заголовка распакованного бинарника на соответствие архитектуре/endianness
        {
            use tokio::io::AsyncReadExt;
            let mut hdr = [0u8; 20];
            let read_res = match tokio::fs::File::open(&extracted_bin).await {
                Ok(mut f) => f.read(&mut hdr).await.map_err(|e| format!("Ошибка чтения заголовка AdGuardHome: {e}")),
                Err(e) => Err(format!("Ошибка открытия распакованного AdGuardHome: {e}")),
            };
            let n = match read_res {
                Ok(n) => n,
                Err(e) => {
                    let _ = tokio::fs::remove_dir_all(&stage_dir).await;
                    return Err(e);
                }
            };
            if let Err(e) = crate::updater::validate_elf_header(&hdr[..n], crate::updater::current_arch()) {
                let _ = tokio::fs::remove_dir_all(&stage_dir).await;
                return Err(format!("Проверка ELF-бинарника AdGuardHome не пройдена: {e}"));
            }
        }

        let target_bin = std::path::Path::new("/opt/AdGuardHome/AdGuardHome");
        let tmp_bin = std::path::Path::new("/opt/AdGuardHome/AdGuardHome.new");
        tokio::fs::copy(&extracted_bin, tmp_bin)
            .await
            .map_err(|e| format!("Ошибка копирования бинарника AdGuardHome: {e}"))?;
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(tmp_bin, std::fs::Permissions::from_mode(0o755));
        }
        tokio::fs::rename(tmp_bin, target_bin)
            .await
            .map_err(|e| format!("Ошибка установки бинарника AdGuardHome: {e}"))?;
        {
            let _ = tokio::fs::remove_file("/opt/bin/AdGuardHome").await;
            let _ = std::os::unix::fs::symlink(target_bin, "/opt/bin/AdGuardHome");
        }
        let _ = tokio::fs::remove_dir_all(&stage_dir).await;

        let bin = find_adguard_binary().ok_or_else(|| {
            "Установка завершена, но бинарный файл не обнаружен в /opt/AdGuardHome/AdGuardHome.".to_string()
        })?;

        // Создаем готовый конфиг AdGuardHome.yaml (если его еще нет), с проверкой занятости 53 и 5353 (avahi-daemon)
        let is_53_free = std::net::UdpSocket::bind("0.0.0.0:53").is_ok();
        let is_5353_free = std::net::UdpSocket::bind("0.0.0.0:5353").is_ok();
        let dns_port = if is_53_free { 53 } else if is_5353_free { 5353 } else { DEFAULT_ADGUARD_DNS_FALLBACK_PORT };
        let conf_path = ensure_default_adguard_config(dns_port, 3000);

        // Создаем init-скрипт службы
        let script = ensure_adguard_init_script().map_err(|e| {
            format!("Бинарник установлен ({:?}), но не удалось создать init-скрипт: {e}", bin)
        })?;

        crate::log_i!("AdGuard Home успешно установлен: bin={:?}, conf={:?}, script={:?}", bin, conf_path, script);

        Ok(format!(
            "AdGuard Home ({arch}) успешно загружен с официального CDN, распакован и настроен (DNS порт: {dns_port}, Web UI порт: 3000)."
        ))
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = preferred_proxy;
        Ok("[dev/win] Пакет AdGuard Home успешно установлен (эмуляция)".to_string())
    }
}

/// Чистый идемпотентный патч init-скрипта AdGuard Home для управления `ENABLED=yes|no`.
/// Если в унаследованном скрипте нет строки `ENABLED=` и проверки в `start()`, автоматически инжектит их,
/// чтобы `rc.unslung start` при перезагрузке роутера не запускал выключенный AdGuard Home.
pub fn patch_adguard_init_script_enabled(raw: &str, enabled: bool) -> Option<String> {
    let target = if enabled { "ENABLED=yes" } else { "ENABLED=no" };
    let mut has_enabled_line = false;
    let mut lines: Vec<String> = raw
        .lines()
        .map(|line| {
            let trimmed = line.trim();
            if trimmed.starts_with("ENABLED=") {
                has_enabled_line = true;
                target.to_string()
            } else {
                line.to_string()
            }
        })
        .collect();

    if !has_enabled_line {
        let insert_idx = if lines.first().map(|l| l.starts_with("#!")).unwrap_or(false) {
            1
        } else {
            0
        };
        lines.insert(insert_idx, target.to_string());
    }

    let joined_check = lines.join("\n");
    if !joined_check.contains("\"$ENABLED\" != \"yes\"") && !joined_check.contains("$ENABLED != yes") {
        if let Some(start_idx) = lines.iter().position(|l| {
            let t = l.trim();
            t == "start() {" || t == "start(){"
        }) {
            let guard = [
                "    if [ \"$ENABLED\" != \"yes\" ] && [ \"${XKEEN_AGH_FORCE:-0}\" != \"1\" ]; then",
                "        echo \"$NAME is disabled (ENABLED=$ENABLED), skipping start\"",
                "        return 0",
                "    fi",
            ];
            for (offset, g) in guard.iter().enumerate() {
                lines.insert(start_idx + 1 + offset, (*g).to_string());
            }
        }
    }

    let mut content = lines.join("\n");
    if raw.ends_with('\n') {
        content.push('\n');
    }
    if content == raw {
        None
    } else {
        Some(content)
    }
}

/// Переключить флаг ENABLED=yes/no в init-скрипте Entware для AdGuard Home.
pub fn set_init_script_enabled(script_path: &std::path::Path, enabled: bool) -> Result<bool, String> {
    let raw = std::fs::read_to_string(script_path).map_err(|e| e.to_string())?;
    let Some(content) = patch_adguard_init_script_enabled(&raw, enabled) else {
        return Ok(false);
    };
    std::fs::write(script_path, content).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Управление системной службой AdGuard Home (/opt/etc/init.d/S99adguardhome)
pub async fn service_action(action: &str) -> Result<String, String> {
    let act = action.trim().to_lowercase();
    if !["start", "stop", "restart", "status"].contains(&act.as_str()) {
        return Err(format!("Недопустимое действие службы: '{action}'"));
    }

    #[cfg(target_os = "linux")]
    {
        let log_path = agh_service_log_path();
        let log_file = log_path.to_string_lossy().to_string();
        if act == "stop" {
            if let Ok(script_path) = ensure_adguard_init_script() {
                let script = script_path.to_string_lossy().to_string();
                if crate::config::is_valid_init_script_path(&script) {
                    let cmd_str = format!("exec '{script}' 'stop' </dev/null >'{log_file}' 2>&1");
                    let mut cmd = tokio::process::Command::new("sh");
                    cmd.arg("-c").arg(&cmd_str).kill_on_drop(true);
                    let _ = tokio::time::timeout(Duration::from_secs(10), cmd.status()).await;
                    let _ = set_init_script_enabled(&script_path, false);
                }
            }
            let _ = remove_adguard_iptables_async(None).await;
            let _ = tokio::process::Command::new("sh")
                .arg("-c")
                .arg("killall -9 AdGuardHome 2>/dev/null || true; pkill -9 -f AdGuardHome 2>/dev/null || true")
                .status()
                .await;
            return Ok("Служба AdGuard Home остановлена и выгружена из памяти".to_string());
        }

        let script_path = match ensure_adguard_init_script() {
            Ok(p) => p,
            Err(e) => {
                if act == "start" {
                    crate::log_i!("Служба AdGuard Home не найдена, выполняем автоматическую установку с CDN...");
                    match install_adguard_package().await {
                        Ok(_) => ensure_adguard_init_script().map_err(|e2| {
                            format!("AdGuard Home был установлен, но init-скрипт не найден: {e2}")
                        })?,
                        Err(install_err) => {
                            return Err(format!(
                                "AdGuard Home не установлен. Попытка автоматической загрузки завершилась с ошибкой: {install_err}"
                            ));
                        }
                    }
                } else {
                    return Err(e);
                }
            }
        };

        if act == "start" || act == "restart" {
            let _ = set_init_script_enabled(&script_path, true);
            let total_mb = crate::system::detect_total_ram_mb();
            let (agh_mem_mb, agh_gogc) = crate::system::recommended_adguard_memory_profile(total_mb);
            let _ = ensure_init_script_memory_limits(&script_path, agh_mem_mb, agh_gogc);
            // Гарантируем права +x на init-скрипт перед запуском
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = std::fs::metadata(&script_path) {
                let mut perms = meta.permissions();
                if perms.mode() & 0o111 == 0 {
                    perms.set_mode(perms.mode() | 0o755);
                    let _ = std::fs::set_permissions(&script_path, perms);
                }
            }
            // Перед стартом лечим очевидный DNS-луп / невалидный порт 53 в AdGuardHome.yaml
            if let Some(conf_path) = find_adguard_config() {
                if let Ok(conf_str) = tokio::fs::read_to_string(&conf_path).await {
                    let current_port = get_adguard_port_from_yaml(&conf_str);
                    let safe_target_port = if current_port == 53 || current_port == 0 {
                        DEFAULT_ADGUARD_PORT
                    } else {
                        current_port
                    };
                    let (patched, changed) = sanitize_and_heal_adguard_yaml(&conf_str, safe_target_port);
                    if changed {
                        let _ = crate::api::atomic_write_file(&conf_path, &patched).await;
                    }
                }
            }
        }

        let script = script_path.to_string_lossy().to_string();
        if !crate::config::is_valid_init_script_path(&script) {
            return Err(format!("Недопустимый путь к init-скрипту AdGuard Home: '{script}'"));
        }
        // КРИТИЧЕСКИ ВАЖНО:
        // Перенаправление stdin/stdout/stderr в приватный лог (0700 runtime dir)
        // и жесткий таймаут 15 секунд с kill_on_drop исключают зависание tokio на пайпах фонового демона!
        let cmd_str = format!("exec '{script}' '{act}' </dev/null >'{log_file}' 2>&1");
        let total_mb = crate::system::detect_total_ram_mb();
        let (agh_mem_mb, agh_gogc) = crate::system::recommended_adguard_memory_profile(total_mb);
        let mut cmd = tokio::process::Command::new("sh");
        cmd.arg("-c")
            .arg(&cmd_str)
            .env("GOMEMLIMIT", format!("{agh_mem_mb}MiB"))
            .env("GOGC", agh_gogc.to_string())
            .kill_on_drop(true);
        let timeout_res = tokio::time::timeout(Duration::from_secs(15), cmd.status()).await;

        let status = match timeout_res {
            Ok(Ok(st)) => st,
            Ok(Err(e)) => return Err(format!("Ошибка запуска команды для {script}: {e}")),
            Err(_) => return Err(format!("Таймаут (15 сек) выполнения службы {script} {act}")),
        };

        let log_content = tokio::fs::read_to_string(&log_file)
            .await
            .unwrap_or_default()
            .trim()
            .to_string();

        if act == "status" {
            let is_running = crate::system::is_process_running("AdGuardHome");
            return Ok(if is_running {
                "Служба AdGuard Home активна (работает)".to_string()
            } else {
                "Служба AdGuard Home остановлена".to_string()
            });
        }

        // Для start и restart: верифицируем фактический запуск процесса (до 3.5 сек на ARM/MIPS)
        let mut is_running = false;
        for _ in 0..7 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if crate::system::is_process_running("AdGuardHome") {
                is_running = true;
                break;
            }
        }

        // Если процесс не запустился из-за конфликта порта 53 (ndnproxy на Keenetic) или 5353 (avahi-daemon), автоматически переключаем на 5354
        if !is_running && (act == "start" || act == "restart") {
            if let Ok(agh_log) = tokio::fs::read_to_string("/opt/var/log/adguardhome.log").await {
                if agh_log.contains("address already in use") || agh_log.contains("bind: address already in use") {
                    crate::log_w!("Обнаружен конфликт порта DNS. Автоматическое переключение DNS-порта AdGuard Home на {}...", DEFAULT_ADGUARD_DNS_FALLBACK_PORT);
                    if let Some(conf_path) = find_adguard_config() {
                        if let Ok(conf_str) = tokio::fs::read_to_string(&conf_path).await {
                            let (patched, _) = sanitize_and_heal_adguard_yaml(&conf_str, DEFAULT_ADGUARD_DNS_FALLBACK_PORT);
                            let _ = crate::api::atomic_write_file(&conf_path, &patched).await;
                            let cmd_retry = format!("exec '{script}' '{act}' </dev/null >'{log_file}' 2>&1");
                            let mut retry_cmd = tokio::process::Command::new("sh");
                            retry_cmd.arg("-c").arg(&cmd_retry).kill_on_drop(true);
                            let _ = tokio::time::timeout(Duration::from_secs(15), retry_cmd.status()).await;
                            for _ in 0..6 {
                                tokio::time::sleep(Duration::from_millis(500)).await;
                                if crate::system::is_process_running("AdGuardHome") {
                                    is_running = true;
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }

        if is_running {
            if act == "start" || act == "restart" {
                let active_port = tokio::task::spawn_blocking(detect_adguard_dns_port)
                    .await
                    .ok()
                    .flatten()
                    .unwrap_or(DEFAULT_ADGUARD_DNS_FALLBACK_PORT);
                let _ = apply_adguard_iptables_async(active_port).await;
            }
            let msg = if !log_content.is_empty() {
                format!("Служба AdGuard Home успешно выполнила команду '{act}': {log_content}")
            } else {
                format!("Служба AdGuard Home успешно выполнила команду '{act}'")
            };
            Ok(msg)
        } else {
            let mut err_msg = format!("Команда '{act}' завершилась (код {:?}), но процесс AdGuardHome не обнаружен.", status.code());
            if !log_content.is_empty() {
                err_msg.push_str(&format!(" Вывод службы: {log_content}."));
            }
            if let Ok(agh_log) = tokio::fs::read_to_string("/opt/var/log/adguardhome.log").await {
                let tail = agh_log.lines().rev().take(5).collect::<Vec<_>>();
                if !tail.is_empty() {
                    let reversed_tail = tail.into_iter().rev().collect::<Vec<_>>().join(" | ");
                    if reversed_tail.contains("address already in use") || reversed_tail.contains("bind:") {
                        err_msg.push_str(" Внимание: Порт DNS (53) или веб-панели (3000) занят другой службой роутера (например, dnsmasq).");
                    }
                    err_msg.push_str(&format!(" Лог: {reversed_tail}"));
                }
            }
            Err(err_msg)
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        Ok(format!("[dev/win] Выполнена команда службы AdGuard Home: {act}"))
    }
}

/// Чистый идемпотентный патч `GOMEMLIMIT` и `GOGC` в init-скрипте AdGuard Home.
/// Обновляет устаревшие значения (например заниженный 56MiB) или добавляет отсутствующие.
pub fn patch_adguard_init_script_memory_limits(
    raw: &str,
    mem_mb: u32,
    gogc: u32,
) -> Option<String> {
    let target_mem = format!("export GOMEMLIMIT=\"{mem_mb}MiB\"");
    let target_gogc = format!("export GOGC=\"{gogc}\"");
    let mut has_mem = false;
    let mut has_gogc = false;
    let mut lines: Vec<String> = raw
        .lines()
        .map(|line| {
            let trimmed = line.trim();
            if trimmed.starts_with("export GOMEMLIMIT=") || trimmed.starts_with("GOMEMLIMIT=") {
                has_mem = true;
                target_mem.clone()
            } else if trimmed.starts_with("export GOGC=") || trimmed.starts_with("GOGC=") {
                has_gogc = true;
                target_gogc.clone()
            } else {
                line.to_string()
            }
        })
        .collect();

    let mut insert_idx = if lines.first().map(|l| l.starts_with("#!")).unwrap_or(false) {
        1
    } else {
        0
    };
    if !has_mem {
        lines.insert(insert_idx, target_mem);
        insert_idx += 1;
    }
    if !has_gogc {
        lines.insert(insert_idx, target_gogc);
    }

    let mut content = lines.join("\n");
    if raw.ends_with('\n') {
        content.push('\n');
    }
    if content == raw {
        None
    } else {
        Some(content)
    }
}

/// Обновляет существующий init-скрипт AdGuard Home, добавляя или актуализируя `GOMEMLIMIT` и `GOGC`.
pub fn ensure_init_script_memory_limits(
    script_path: &std::path::Path,
    mem_mb: u32,
    gogc: u32,
) -> Result<bool, String> {
    let raw = std::fs::read_to_string(script_path).map_err(|e| e.to_string())?;
    let Some(updated) = patch_adguard_init_script_memory_limits(&raw, mem_mb, gogc) else {
        return Ok(false);
    };
    std::fs::write(script_path, updated).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Переключение AdBlock с синхронным управлением интеграцией AdGuard (Zero-Touch, единый источник истины):
/// - при включении (target=true) синхронно включает оба флага (`adblock_enabled` и `adguard.enabled`);
/// - при выключении (target=false) синхронно выключает оба флага и фиксирует выбор (`integration_choice_locked = true`),
///   чтобы сторож не воскрешал процесс `AdGuardHome` в фоне.
pub fn apply_adblock_toggle(cfg: &mut crate::config::AppConfig, target: bool) {
    cfg.adblock_enabled = target;
    cfg.adguard.enabled = target;
    cfg.adguard.integration_choice_locked = true;
}

/// Переключение интеграции AdGuard (вкладка AdGuard / остановка службы / автоподхват):
/// синхронно управляет `adguard.enabled` и `adblock_enabled` (единый источник истины)
/// и фиксирует выбор пользователя (`integration_choice_locked = true`).
pub fn apply_integration_toggle(cfg: &mut crate::config::AppConfig, target: bool) {
    cfg.adguard.enabled = target;
    cfg.adblock_enabled = target;
    cfg.adguard.integration_choice_locked = true;
}

/// Шаг переключения AdBlock (баг 60): общий план для API и Telegram-бота.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdblockStep {
    CommitConfig,
    SetProtection(bool),
    SyncIptables { enable: bool, port: u16 },
    ResyncTunnels,
}

/// Чистый планировщик переключения AdBlock (баг 60):
/// CommitConfig всегда строго первый, и только потом действия над AdGuard, iptables и туннелями.
pub fn plan_adblock_toggle(cfg: &crate::config::AppConfig, target: bool) -> Vec<AdblockStep> {
    vec![
        AdblockStep::CommitConfig,
        AdblockStep::SetProtection(target),
        AdblockStep::SyncIptables {
            enable: target,
            port: cfg.adguard.dns_port,
        },
        AdblockStep::ResyncTunnels,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_aud11_verify_adguard_checksums_txt_fail_closed() {
        use sha2::{Digest, Sha256};
        let payload = b"adguard-archive-payload";
        let digest = hex::encode(Sha256::digest(payload));
        let manifest = format!("{digest}  ./AdGuardHome_linux_arm64.tar.gz\n");
        assert!(verify_adguard_checksums_txt(payload, "AdGuardHome_linux_arm64.tar.gz", &manifest).is_ok());
        assert!(verify_adguard_checksums_txt(b"tampered", "AdGuardHome_linux_arm64.tar.gz", &manifest).is_err());
        assert!(verify_adguard_checksums_txt(payload, "AdGuardHome_linux_mipsle.tar.gz", &manifest).is_err());
        assert!(verify_adguard_checksums_txt(payload, "AdGuardHome_linux_arm64.tar.gz", "").is_err());
    }

    #[test]
    fn test_aud44_agh_service_log_in_private_runtime_dir() {
        let p = agh_service_log_path();
        assert_ne!(p, std::path::Path::new("/tmp/agh_service.log"));
        assert!(p.ends_with("agh_service.log"));
        assert!(p.starts_with(crate::system::private_runtime_dir()));
    }

    #[test]
    fn test_detect_adguard_arch_mips_uname_respects_little_endian() {
        assert_eq!(detect_adguard_arch_with_endian("mips", true), "mipsle_softfloat");
        assert_eq!(detect_adguard_arch_with_endian("mips", false), "mips_softfloat");
        assert_eq!(detect_adguard_arch_with_endian("mipsel", false), "mipsle_softfloat");
        assert_eq!(detect_adguard_arch_with_endian("mipsbe", true), "mips_softfloat");
        assert_eq!(detect_adguard_arch_with_endian("aarch64", true), "arm64");
    }
}

