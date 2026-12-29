#[cfg(unix)]
use std::collections::HashSet;

#[cfg(unix)]
use crate::multiwan::discovery::{BASE_ROUTE_TABLE, MAX_WAN_SLOTS};
use crate::multiwan::discovery::DiscoveredWan;

pub const MULTIWAN_MARK_MASK: u32 = 0xf000_0000;
pub const LAN_DIRECT_MARK: u32 = 0x9000_0000;
pub const ECMP_ROUTE_TABLE: u32 = 189;
pub const FWMARK_RULE_PREF_BASE: u32 = 60;
pub const ECMP_RULE_PREF: u32 = 68;
pub const SRC_RULE_PREF_BASE: u32 = 70;
pub const SINGLE_IP_SET: &str = "xkeen_mw_single_ip";
#[cfg(unix)]
const LEGACY_PROXY_SERVERS_SET: &str = "xkeen_mw_proxies";
pub const DEFAULT_MANAGEMENT_PORTS: &[u16] = &[22, 80, 222, 1000, 1001];
pub const MULTIWAN_NAT_COMMENT: &str = "xkeen-route-multiwan";
pub const CHAIN_OUT: &str = "XKEEN_MULTIWAN_OUT";
pub const CHAIN_PRE: &str = "XKEEN_MULTIWAN_PRE";
pub const CHAIN_NAT: &str = "XKEEN_MULTIWAN_NAT";
pub const NDM_NETFILTER_HOOK: &str = "/opt/etc/ndm/netfilter.d/070-xkeen-multiwan.sh";
pub const NDM_IFSTATE_HOOK: &str = "/opt/etc/ndm/ifstatechanged.d/070-xkeen-multiwan.sh";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveWanRoute {
    pub wan: DiscoveredWan,
    pub weight: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutingPlan {
    pub active_wans: Vec<ActiveWanRoute>,
    pub lan_cidrs: Vec<String>,
    pub single_ip_targets: Vec<String>,
    pub proxy_server_targets: Vec<String>,
    pub use_statistic: bool,
    pub use_ipset: bool,
    pub ecmp_supported: bool,
    pub main_default_iface: Option<String>,
    pub management_ports: Vec<u16>,
}

impl RoutingPlan {
    pub fn with_ecmp_supported(mut self, ecmp_supported: bool) -> Self {
        self.ecmp_supported = ecmp_supported;
        self
    }

    pub fn with_main_default_iface(mut self, main_default_iface: Option<String>) -> Self {
        self.main_default_iface = main_default_iface.filter(|s| !s.trim().is_empty());
        self
    }
}

/// Извлекает имя интерфейса default-маршрута из вывода `ip -4 route show table main`.
pub fn parse_main_default_iface(ip_route_main_out: &str) -> Option<String> {
    for line in ip_route_main_out.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("default ") {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        while let Some(tok) = parts.next() {
            if tok == "dev" {
                if let Some(iface) = parts.next() {
                    if !iface.is_empty() {
                        return Some(iface.to_string());
                    }
                }
            }
        }
    }
    None
}

#[cfg(unix)]
pub async fn detect_main_default_iface() -> Option<String> {
    let out = run_cmd_stdout_local("ip", &["-4", "route", "show", "table", "main"]).await;
    parse_main_default_iface(&out)
}

#[cfg(not(unix))]
pub async fn detect_main_default_iface() -> Option<String> {
    None
}

pub fn mark_hex(mark: u32) -> String {
    format!("0x{mark:08x}")
}

pub fn mark_masked(mark: u32) -> String {
    format!("0x{mark:08x}/0x{MULTIWAN_MARK_MASK:08x}")
}

/// Строит детерминированный план маршрутизации (совместимая 4-аргументная обёртка).
pub fn build_routing_plan(
    active_wans: Vec<ActiveWanRoute>,
    lan_cidrs: Vec<String>,
    single_ip_targets: Vec<String>,
    use_statistic: bool,
) -> RoutingPlan {
    build_routing_plan_full(
        active_wans,
        lan_cidrs,
        single_ip_targets,
        Vec::new(),
        use_statistic,
        true,
        DEFAULT_MANAGEMENT_PORTS.to_vec(),
    )
}

/// Строит полный детерминированный план маршрутизации с прокси-ipset и портами управления.
pub fn build_routing_plan_full(
    active_wans: Vec<ActiveWanRoute>,
    mut lan_cidrs: Vec<String>,
    mut single_ip_targets: Vec<String>,
    mut proxy_server_targets: Vec<String>,
    use_statistic: bool,
    use_ipset: bool,
    mut management_ports: Vec<u16>,
) -> RoutingPlan {
    let mut filtered: Vec<ActiveWanRoute> = active_wans
        .into_iter()
        .filter(|w| w.weight > 0 && !w.wan.linux_iface.is_empty() && !w.wan.ipv4.is_empty())
        .collect();
    filtered.sort_by_key(|w| w.wan.slot);
    if lan_cidrs.is_empty() {
        lan_cidrs.push("192.168.1.0/24".to_string());
    }
    single_ip_targets.sort();
    single_ip_targets.dedup();
    proxy_server_targets.sort();
    proxy_server_targets.dedup();
    for &p in DEFAULT_MANAGEMENT_PORTS {
        if !management_ports.contains(&p) {
            management_ports.push(p);
        }
    }
    management_ports.sort_unstable();
    management_ports.dedup();
    RoutingPlan {
        active_wans: filtered,
        lan_cidrs,
        single_ip_targets,
        proxy_server_targets,
        use_statistic,
        use_ipset,
        ecmp_supported: true,
        main_default_iface: None,
        management_ports,
    }
}

/// Генерирует правила `nat` цепочки `XKEEN_MULTIWAN_NAT` (`MASQUERADE` для всех активных WAN).
pub fn build_iptables_nat_commands(plan: &RoutingPlan) -> Vec<Vec<String>> {
    let mut cmds: Vec<Vec<String>> = vec![
        vec!["-t".into(), "nat".into(), "-N".into(), CHAIN_NAT.into()],
        vec!["-t".into(), "nat".into(), "-F".into(), CHAIN_NAT.into()],
    ];
    for item in &plan.active_wans {
        if !item.wan.linux_iface.is_empty() {
            cmds.push(vec![
                "-t".into(), "nat".into(), "-A".into(), CHAIN_NAT.into(),
                "-o".into(), item.wan.linux_iface.clone(),
                "-j".into(), "MASQUERADE".into(),
            ]);
        }
    }
    cmds
}

pub fn build_iptables_mangle_commands(plan: &RoutingPlan) -> Vec<Vec<String>> {
    let mut cmds: Vec<Vec<String>> = Vec::new();
    let mask_hex = mark_hex(MULTIWAN_MARK_MASK);
    let zero_masked = format!("0x0/{mask_hex}");

    // Сброс и создание цепочек
    cmds.push(vec!["-t".into(), "mangle".into(), "-N".into(), CHAIN_OUT.into()]);
    cmds.push(vec!["-t".into(), "mangle".into(), "-F".into(), CHAIN_OUT.into()]);
    cmds.push(vec!["-t".into(), "mangle".into(), "-N".into(), CHAIN_PRE.into()]);
    cmds.push(vec!["-t".into(), "mangle".into(), "-F".into(), CHAIN_PRE.into()]);

    if plan.active_wans.is_empty() {
        return cmds;
    }

    // --- XKEEN_MULTIWAN_OUT (mangle OUTPUT) ---
    // 1. Сохраняем явный SO_MARK от csqtt-client / canary-проб (верхний ниббл != 0)
    cmds.push(vec![
        "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
        "-m".into(), "mark".into(), "!".into(), "--mark".into(), zero_masked.clone(),
        "-j".into(), "RETURN".into(),
    ]);
    // 2. Не трогаем служебные метки csq0 (222), TPROXY/Mihomo (0x111, 0x115) и DSCP 0x3e
    cmds.push(vec![
        "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
        "-m".into(), "mark".into(), "--mark".into(), "222".into(),
        "-j".into(), "RETURN".into(),
    ]);
    for sys_mark in ["0x111/0x111", "0x115/0x115"] {
        cmds.push(vec![
            "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
            "-m".into(), "mark".into(), "--mark".into(), sys_mark.into(),
            "-j".into(), "RETURN".into(),
        ]);
    }
    cmds.push(vec![
        "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
        "-m".into(), "dscp".into(), "--dscp".into(), "0x3e".into(),
        "-j".into(), "RETURN".into(),
    ]);
    for dev in ["lo", "csq0"] {
        cmds.push(vec![
            "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
            "-o".into(), dev.into(), "-j".into(), "RETURN".into(),
        ]);
    }
    // 3. Неприкосновенность портов управления роутером и веб-панели (SSH/HTTP/XKeen)
    for &port in &plan.management_ports {
        let p_str = port.to_string();
        cmds.push(vec![
            "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
            "-p".into(), "tcp".into(), "--sport".into(), p_str.clone(),
            "-j".into(), "RETURN".into(),
        ]);
        cmds.push(vec![
            "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
            "-p".into(), "tcp".into(), "--dport".into(), p_str,
            "-j".into(), "RETURN".into(),
        ]);
    }
    // 4. Пропускаем только реальные локальные/мультикаст подсети (БЕЗ 192.168.0.0/16!)
    for cidr in ["127.0.0.0/8", "169.254.0.0/16", "224.0.0.0/4", "255.255.255.255/32"] {
        cmds.push(vec![
            "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
            "-d".into(), cidr.into(), "-j".into(), "RETURN".into(),
        ]);
    }
    for cidr in &plan.lan_cidrs {
        cmds.push(vec![
            "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
            "-d".into(), cidr.clone(), "-j".into(), "RETURN".into(),
        ]);
    }
    // 5. Восстанавливаем только верхний ниббл (0xf0000000) из conntrack
    cmds.push(vec![
        "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
        "-j".into(), "CONNMARK".into(), "--restore-mark".into(),
        "--nfmask".into(), mask_hex.clone(), "--ctmask".into(), mask_hex.clone(),
    ]);
    cmds.push(vec![
        "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
        "-m".into(), "mark".into(), "!".into(), "--mark".into(), zero_masked.clone(),
        "-j".into(), "RETURN".into(),
    ]);

    let primary = plan
        .active_wans
        .iter()
        .max_by_key(|w| w.weight)
        .unwrap_or(&plan.active_wans[0]);

    // 5b. Локальные сокеты, явно привязанные к IP вторичного WAN (bind(secondary_ip) без SO_MARK):
    //     маркируем меткой этого WAN и выходим из цепочки, чтобы mangle OUTPUT не перекинул их в чужой WAN.
    //     Интерфейс default-маршрута таблицы `main` (main_default_iface) НИКОГДА не пиним по `-s`,
    //     иначе все непривязанные сокеты Mihomo (получающие saddr default-WAN ядром) залипнут на одном модеме.
    let main_default_iface = plan.main_default_iface.as_deref();
    for item in &plan.active_wans {
        let is_main_default = main_default_iface
            .map(|iface| iface == item.wan.linux_iface)
            .unwrap_or_else(|| item.wan.slot == primary.wan.slot);
        if !is_main_default && !item.wan.ipv4.is_empty() {
            let src_cidr = format!("{}/32", item.wan.ipv4);
            cmds.push(vec![
                "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
                "-s".into(), src_cidr.clone(),
                "-j".into(), "MARK".into(), "--set-xmark".into(), mark_masked(item.wan.fwmark),
            ]);
            cmds.push(vec![
                "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
                "-s".into(), src_cidr,
                "-j".into(), "RETURN".into(),
            ]);
        }
    }

    // 6. Защита от бана за 2 IP на платных подписках: пиним dst IP из ipset к primary WAN
    if !plan.single_ip_targets.is_empty() {
        if plan.use_ipset {
            cmds.push(vec![
                "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
                "-m".into(), "set".into(), "--match-set".into(), SINGLE_IP_SET.into(), "dst".into(),
                "-j".into(), "MARK".into(), "--set-xmark".into(), mark_masked(primary.wan.fwmark),
            ]);
        } else {
            for ip in plan.single_ip_targets.iter().take(32) {
                cmds.push(vec![
                    "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
                    "-d".into(), ip.clone(),
                    "-j".into(), "MARK".into(), "--set-xmark".into(), mark_masked(primary.wan.fwmark),
                ]);
            }
        }
    }

    // 7. Per-flow балансировка новых исходящих соединений из OUTPUT (Mihomo DIRECT, VLESS/VPS, Zapret):
    //    На ядре KeeneticOS 4.9 `OUTPUT` ECMP (ip_route_me_harder) хэширует только L3 (src_ip, dst_ip),
    //    поэтому многопоточные загрузки с одного хоста прилипают к одному модему.
    //    При наличии xt_statistic распределяем каждое новое соединение по весам + фиксируем в CONNMARK.
    if plan.active_wans.len() == 1 {
        cmds.push(vec![
            "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
            "-m".into(), "mark".into(), "--mark".into(), zero_masked.clone(),
            "-j".into(), "MARK".into(), "--set-xmark".into(), mark_masked(plan.active_wans[0].wan.fwmark),
        ]);
    } else if plan.use_statistic {
        let mut remaining: u32 = plan.active_wans.iter().map(|w| u32::from(w.weight)).sum();
        for (idx, item) in plan.active_wans.iter().enumerate() {
            if idx + 1 == plan.active_wans.len() || remaining <= u32::from(item.weight) {
                cmds.push(vec![
                    "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
                    "-m".into(), "mark".into(), "--mark".into(), zero_masked.clone(),
                    "-j".into(), "MARK".into(), "--set-xmark".into(), mark_masked(item.wan.fwmark),
                ]);
                break;
            }
            let prob = (f64::from(item.weight) / f64::from(remaining)).clamp(0.01, 0.99);
            remaining = remaining.saturating_sub(u32::from(item.weight));
            cmds.push(vec![
                "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
                "-m".into(), "mark".into(), "--mark".into(), zero_masked.clone(),
                "-m".into(), "statistic".into(), "--mode".into(), "random".into(),
                "--probability".into(), format!("{prob:.4}"),
                "-j".into(), "MARK".into(), "--set-xmark".into(), mark_masked(item.wan.fwmark),
            ]);
        }
    } else if plan.ecmp_supported {
        cmds.push(vec![
            "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
            "-m".into(), "mark".into(), "--mark".into(), zero_masked.clone(),
            "-j".into(), "MARK".into(), "--set-xmark".into(), mark_masked(LAN_DIRECT_MARK),
        ]);
    } else {
        cmds.push(vec![
            "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
            "-m".into(), "mark".into(), "--mark".into(), zero_masked.clone(),
            "-j".into(), "MARK".into(), "--set-xmark".into(), mark_masked(plan.active_wans[0].wan.fwmark),
        ]);
    }

    // 8. Сохраняем только верхний ниббл в conntrack
    cmds.push(vec![
        "-t".into(), "mangle".into(), "-A".into(), CHAIN_OUT.into(),
        "-j".into(), "CONNMARK".into(), "--save-mark".into(),
        "--nfmask".into(), mask_hex.clone(), "--ctmask".into(), mask_hex,
    ]);

    // --- XKEEN_MULTIWAN_PRE (mangle PREROUTING — ТОЛЬКО packet MARK, БЕЗ CONNMARK!) ---
    // AUD-31: положительное совпадение LAN-интерфейсов (br+, Bridge+, ra+) вместо `! -i br+`
    for cidr in ["127.0.0.0/8", "169.254.0.0/16", "224.0.0.0/4", "255.255.255.255/32"] {
        cmds.push(vec![
            "-t".into(), "mangle".into(), "-A".into(), CHAIN_PRE.into(),
            "-d".into(), cidr.into(), "-j".into(), "RETURN".into(),
        ]);
    }
    for cidr in &plan.lan_cidrs {
        cmds.push(vec![
            "-t".into(), "mangle".into(), "-A".into(), CHAIN_PRE.into(),
            "-d".into(), cidr.clone(), "-j".into(), "RETURN".into(),
        ]);
    }
    for sys_mark in ["222", "0x111/0x111", "0x115/0x115"] {
        cmds.push(vec![
            "-t".into(), "mangle".into(), "-A".into(), CHAIN_PRE.into(),
            "-m".into(), "mark".into(), "--mark".into(), sys_mark.into(),
            "-j".into(), "RETURN".into(),
        ]);
    }
    cmds.push(vec![
        "-t".into(), "mangle".into(), "-A".into(), CHAIN_PRE.into(),
        "-m".into(), "dscp".into(), "--dscp".into(), "0x3e".into(),
        "-j".into(), "RETURN".into(),
    ]);
    for &port in &plan.management_ports {
        let p_str = port.to_string();
        cmds.push(vec![
            "-t".into(), "mangle".into(), "-A".into(), CHAIN_PRE.into(),
            "-p".into(), "tcp".into(), "--sport".into(), p_str.clone(),
            "-j".into(), "RETURN".into(),
        ]);
        cmds.push(vec![
            "-t".into(), "mangle".into(), "-A".into(), CHAIN_PRE.into(),
            "-p".into(), "tcp".into(), "--dport".into(), p_str,
            "-j".into(), "RETURN".into(),
        ]);
    }
    if plan.ecmp_supported {
        for lan_if in ["br+", "Bridge+", "ra+"] {
            cmds.push(vec![
                "-t".into(), "mangle".into(), "-A".into(), CHAIN_PRE.into(),
                "-i".into(), lan_if.into(),
                "-m".into(), "mark".into(), "--mark".into(), zero_masked.clone(),
                "-j".into(), "MARK".into(), "--set-xmark".into(), mark_masked(LAN_DIRECT_MARK),
            ]);
        }
    }

    cmds
}

#[cfg(unix)]
async fn run_cmd(cmd: &str, args: &[&str]) -> bool {
    tokio::process::Command::new(cmd)
        .args(args)
        .output()
        .await
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(unix)]
async fn run_cmd_str(cmd: &str, args: &[String]) -> bool {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run_cmd(cmd, &refs).await
}

#[cfg(unix)]
pub async fn probe_xt_statistic() -> bool {
    // Проверяем поддержку xt_statistic в ядре без побочных эффектов
    let _ = crate::system::run_iptables(&["-t", "mangle", "-N", "XKEEN_MW_PROBE"]);
    let ok = crate::system::run_iptables_ok(&[
        "-t", "mangle", "-A", "XKEEN_MW_PROBE",
        "-m", "statistic", "--mode", "random", "--probability", "0.5",
        "-j", "RETURN",
    ]);
    let _ = crate::system::run_iptables(&["-t", "mangle", "-F", "XKEEN_MW_PROBE"]);
    let _ = crate::system::run_iptables(&["-t", "mangle", "-X", "XKEEN_MW_PROBE"]);
    ok
}

#[cfg(not(unix))]
pub async fn probe_xt_statistic() -> bool {
    true
}

#[cfg(unix)]
pub async fn probe_ipset_available() -> bool {
    run_cmd("ipset", &["list", "-n"]).await
}

#[cfg(not(unix))]
pub async fn probe_ipset_available() -> bool {
    true
}

pub fn check_ip_version_supports_ecmp(version_output: &str) -> bool {
    !version_output.to_ascii_lowercase().contains("busybox")
}

#[cfg(unix)]
pub async fn probe_ecmp_nexthop_supported() -> bool {
    match tokio::process::Command::new("ip").arg("-V").output().await {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            check_ip_version_supports_ecmp(&stdout) && check_ip_version_supports_ecmp(&stderr)
        }
        Err(_) => false,
    }
}

#[cfg(not(unix))]
pub async fn probe_ecmp_nexthop_supported() -> bool {
    true
}

#[cfg(unix)]
async fn ensure_jump_rule(chain: &str, target: &str) {
    let check = ["-t", "mangle", "-C", chain, "-j", target];
    if !crate::system::run_iptables_ok(&check) {
        let _ = crate::system::run_iptables(&["-t", "mangle", "-A", chain, "-j", target]);
    }
}

#[cfg(unix)]
async fn remove_jump_rule(chain: &str, target: &str) {
    for _ in 0..8 {
        if !crate::system::run_iptables_ok(&["-t", "mangle", "-D", chain, "-j", target]) {
            break;
        }
    }
}

#[cfg(unix)]
async fn ensure_nat_jump_rule() {
    let check = ["-t", "nat", "-C", "POSTROUTING", "-j", CHAIN_NAT];
    if !crate::system::run_iptables_ok(&check) {
        let _ = crate::system::run_iptables(&["-t", "nat", "-I", "POSTROUTING", "1", "-j", CHAIN_NAT]);
    }
}

#[cfg(unix)]
async fn remove_nat_jump_rule() {
    for _ in 0..8 {
        if !crate::system::run_iptables_ok(&["-t", "nat", "-D", "POSTROUTING", "-j", CHAIN_NAT]) {
            break;
        }
    }
}

/// Атомарная синхронизация ipset через временный набор + `ipset swap` (AUD-15).
#[cfg(any(unix, test))]
pub(crate) fn build_ipset_swap_commands(set_name: &str, ips: &[String]) -> Vec<Vec<String>> {
    if ips.is_empty() {
        return vec![vec!["destroy".into(), set_name.into()]];
    }
    let tmp_name = format!("{set_name}_tmp");
    let mut cmds = vec![
        vec!["create".into(), set_name.into(), "hash:ip".into(), "-exist".into()],
        vec!["create".into(), tmp_name.clone(), "hash:ip".into(), "-exist".into()],
        vec!["flush".into(), tmp_name.clone()],
    ];
    let mut seen = std::collections::HashSet::new();
    for ip in ips {
        if seen.insert(ip.as_str()) {
            cmds.push(vec!["add".into(), tmp_name.clone(), ip.clone(), "-exist".into()]);
        }
    }
    cmds.push(vec!["swap".into(), tmp_name.clone(), set_name.into()]);
    cmds.push(vec!["destroy".into(), tmp_name]);
    cmds
}

#[cfg(unix)]
async fn sync_ipset(set_name: &str, ips: &[String]) {
    for args in build_ipset_swap_commands(set_name, ips) {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let _ = run_cmd("ipset", &refs).await;
    }
}

#[cfg(unix)]
async fn write_ndm_hooks(plan: &RoutingPlan, port: u16) {
    let nf_script = format_ndm_netfilter_hook_script(plan, port);
    let if_script = format_ndm_hook_script(port);
    for (path, script) in [(NDM_NETFILTER_HOOK, &nf_script), (NDM_IFSTATE_HOOK, &if_script)] {
        let p = std::path::PathBuf::from(path);
        let content = script.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if crate::transaction::sync_atomic_write_or_remove(&p, Some(&content)).is_ok() {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755));
            }
        })
        .await;
    }
}

#[cfg(any(unix, test))]
fn format_iptables_shell_cmd(args: &[String]) -> String {
    let mut out = String::from("mw_ipt");
    for arg in args {
        out.push(' ');
        // BUG-021: строгий whitelist безопасных shell-токенов; любые метасимволы (`;`, `` ` ``, `|`, `&`, `(`, `)`, `<`, `>`, `*`, `?`, `\`, `\n`, пробелы, кавычки, `!`) — в single quotes
        let safe_unquoted = !arg.is_empty()
            && arg != "!"
            && arg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/' | b':' | b'+' | b','));
        if safe_unquoted {
            out.push_str(arg);
        } else {
            let clean: String = arg.chars().filter(|&c| c != '\0' && c != '\r' && c != '\n').collect();
            out.push('\'');
            out.push_str(&clean.replace('\'', "'\\''"));
            out.push('\'');
        }
    }
    out
}

/// Генерирует NDM netfilter.d хук (`070-xkeen-multiwan.sh`), который при сбросе таблиц
/// `mangle` / `nat` со стороны KeeneticOS ndm немедленно восстанавливает цепочки и jump-правила
/// напрямую через `iptables` (без зависимости от `/opt/bin/curl`, который может падать с SIGILL).
#[cfg(any(unix, test))]
pub(crate) fn format_ndm_netfilter_hook_script(plan: &RoutingPlan, _port: u16) -> String {
    let mut mangle_out = Vec::new();
    let mut mangle_pre = Vec::new();
    for args in build_iptables_mangle_commands(plan) {
        if args.iter().any(|a| a == CHAIN_OUT) {
            mangle_out.push(format_iptables_shell_cmd(&args));
        } else if args.iter().any(|a| a == CHAIN_PRE) {
            mangle_pre.push(format_iptables_shell_cmd(&args));
        }
    }
    let nat_cmds: Vec<String> = build_iptables_nat_commands(plan)
        .iter()
        .map(|args| format_iptables_shell_cmd(args))
        .collect();
    let ipt = crate::system::iptables_cmd_str();

    format!(
        "#!/bin/sh\n\
        [ \"${{type:-iptables}}\" = \"ip6tables\" ] && exit 0\n\
        case \"${{table:-}}\" in \"\"|mangle|nat) ;; *) exit 0 ;; esac\n\
        {lock}\n\
        mw_ipt() {{ {ipt} \"$@\" 2>/dev/null || true; }}\n\
        if [ -z \"${{table:-}}\" ] || [ \"${{table:-}}\" = \"mangle\" ]; then\n\
          if ! {ipt} -t mangle -S {chain_out} 2>/dev/null | grep -q '^-A '; then\n\
            {out_rules}\n\
          fi\n\
          if ! {ipt} -t mangle -S {chain_pre} 2>/dev/null | grep -q '^-A '; then\n\
            {pre_rules}\n\
          fi\n\
          {ipt} -t mangle -C OUTPUT -j {chain_out} 2>/dev/null || mw_ipt -t mangle -A OUTPUT -j {chain_out}\n\
          {ipt} -t mangle -C PREROUTING -j {chain_pre} 2>/dev/null || mw_ipt -t mangle -A PREROUTING -j {chain_pre}\n\
        fi\n\
        if [ -z \"${{table:-}}\" ] || [ \"${{table:-}}\" = \"nat\" ]; then\n\
          if ! {ipt} -t nat -S {chain_nat} 2>/dev/null | grep -q '^-A '; then\n\
            {nat_rules}\n\
          fi\n\
          {ipt} -t nat -C POSTROUTING -j {chain_nat} 2>/dev/null || mw_ipt -t nat -I POSTROUTING 1 -j {chain_nat}\n\
        fi\n\
        exit 0\n",
        lock = crate::system::NDM_NETFILTER_LOCK_SNIPPET,
        ipt = ipt,
        chain_out = CHAIN_OUT,
        chain_pre = CHAIN_PRE,
        chain_nat = CHAIN_NAT,
        out_rules = mangle_out.join("\n    "),
        pre_rules = mangle_pre.join("\n    "),
        nat_rules = nat_cmds.join("\n    "),
    )
}

/// Генерирует NDM ifstatechanged.d хук (`070-xkeen-multiwan.sh`) для вызова `/api/multiwan/reconcile`.
/// Использует BusyBox-совместимый `wget` в приоритете (с fallback на `curl`), т.к. Entware `curl`
/// может падать с `Illegal instruction` на части ARM64-роутеров.
#[cfg(any(unix, test))]
pub(crate) fn format_ndm_hook_script(port: u16) -> String {
    format!(
        "#!/bin/sh\n{lock}\n\
        URL=\"http://127.0.0.1:{port}/api/multiwan/reconcile\"\n\
        ORIGIN=\"Origin: http://127.0.0.1:{port}\"\n\
        (\n\
          if command -v wget >/dev/null 2>&1; then\n\
            wget -qO /dev/null --header=\"$ORIGIN\" --post-data=\"\" \"$URL\" >/dev/null 2>&1 && exit 0\n\
          fi\n\
          if command -v curl >/dev/null 2>&1; then\n\
            curl -fsS --max-time 5 -X POST -H \"$ORIGIN\" \"$URL\" >/dev/null 2>&1 || true\n\
          fi\n\
        ) &\n",
        lock = crate::system::NDM_NETFILTER_LOCK_SNIPPET,
    )
}

#[cfg(unix)]
async fn remove_ndm_hooks() {
    for path in [NDM_NETFILTER_HOOK, NDM_IFSTATE_HOOK] {
        let _ = tokio::fs::remove_file(path).await;
    }
}

#[cfg(unix)]
pub async fn flush_conntrack_for_dropped_wan(wan_ip: &str, fwmark: u32) {
    let conntrack_bin = if std::path::Path::new("/opt/sbin/conntrack").exists() {
        "/opt/sbin/conntrack"
    } else {
        "conntrack"
    };
    let _ = run_cmd(conntrack_bin, &["-D", "--reply-dst", wan_ip]).await;
    let mark_arg = mark_masked(fwmark);
    let _ = run_cmd(conntrack_bin, &["-D", "-m", &mark_arg]).await;
}

#[cfg(not(unix))]
pub async fn flush_conntrack_for_dropped_wan(_wan_ip: &str, _fwmark: u32) {}

/// Формирует команды `ip route replace` для таблицы канала WAN, поддерживая link-scoped `/32` маршруты без `via <gateway>`.
pub fn build_wan_table_route_cmds(w: &crate::multiwan::discovery::DiscoveredWan) -> Vec<Vec<String>> {
    let tbl = w.table_id.to_string();
    let gw = w.gateway.trim();
    if gw.is_empty() {
        vec![vec![
            "route".into(), "replace".into(), "default".into(),
            "dev".into(), w.linux_iface.clone(),
            "scope".into(), "link".into(),
            "src".into(), w.ipv4.clone(),
            "table".into(), tbl,
        ]]
    } else {
        vec![
            vec![
                "route".into(), "replace".into(), gw.to_string(),
                "dev".into(), w.linux_iface.clone(),
                "scope".into(), "link".into(),
                "table".into(), tbl.clone(),
            ],
            vec![
                "route".into(), "replace".into(), "default".into(),
                "via".into(), gw.to_string(),
                "dev".into(), w.linux_iface.clone(),
                "src".into(), w.ipv4.clone(),
                "table".into(), tbl,
            ],
        ]
    }
}

/// Формирует аргументы `ip route replace default ...` для ECMP таблицы 189 (без `via` для link-scoped `/32` WAN).
pub fn build_ecmp_route_args(active_wans: &[ActiveWanRoute]) -> Vec<String> {
    let ecmp_tbl = ECMP_ROUTE_TABLE.to_string();
    let mut ecmp_args: Vec<String> = vec![
        "route".into(), "replace".into(), "default".into(),
        "scope".into(), "global".into(), "table".into(), ecmp_tbl,
    ];
    for item in active_wans {
        ecmp_args.push("nexthop".into());
        let gw = item.wan.gateway.trim();
        if !gw.is_empty() {
            ecmp_args.push("via".into());
            ecmp_args.push(gw.to_string());
        }
        ecmp_args.push("dev".into());
        ecmp_args.push(item.wan.linux_iface.clone());
        ecmp_args.push("weight".into());
        ecmp_args.push(item.weight.max(1).to_string());
    }
    ecmp_args
}

#[cfg(unix)]
async fn apply_wan_table_and_rules(item: &ActiveWanRoute) -> Result<(), String> {
    let w = &item.wan;
    let sysctl_key = format!("net.ipv4.conf.{}.rp_filter=2", w.linux_iface);
    let _ = run_cmd("sysctl", &["-w", &sysctl_key]).await;

    let tbl = w.table_id.to_string();
    for route_args in build_wan_table_route_cmds(w) {
        if !run_cmd_str("ip", &route_args).await {
            return Err(format!(
                "Не удалось применить маршрут ip {} для {} (table {})",
                route_args.join(" "),
                w.linux_iface,
                tbl
            ));
        }
    }

    // fwmark-маршрутизация (pref 60..67) должна срабатывать ДО source-policy (pref 70..77)
    let legacy_src_pref = (50 + u32::from(w.slot)).to_string();
    let _ = run_cmd("ip", &["rule", "del", "pref", &legacy_src_pref]).await;
    let src_pref = (SRC_RULE_PREF_BASE + u32::from(w.slot)).to_string();
    let src_cidr = format!("{}/32", w.ipv4);
    let _ = run_cmd("ip", &["rule", "del", "pref", &src_pref]).await;
    if !run_cmd(
        "ip",
        &["rule", "add", "pref", &src_pref, "from", &src_cidr, "lookup", &tbl],
    )
    .await
    {
        return Err(format!("Не удалось добавить src ip rule для {} ({src_cidr} -> {tbl})", w.linux_iface));
    }

    let pref = (FWMARK_RULE_PREF_BASE + u32::from(w.slot)).to_string();
    let _ = run_cmd("ip", &["rule", "del", "pref", &pref]).await;
    let mark_str = mark_masked(w.fwmark);
    if !run_cmd(
        "ip",
        &["rule", "add", "pref", &pref, "fwmark", &mark_str, "lookup", &tbl],
    )
    .await
    {
        return Err(format!("Не удалось добавить ip rule для {} ({mark_str} -> {tbl})", w.linux_iface));
    }
    Ok(())
}

#[cfg(unix)]
async fn apply_ecmp_table_and_rule(plan: &RoutingPlan) {
    let ecmp_tbl = ECMP_ROUTE_TABLE.to_string();
    let ecmp_args = build_ecmp_route_args(&plan.active_wans);
    let _ = run_cmd_str("ip", &ecmp_args).await;
    let _ = run_cmd("ip", &["rule", "del", "pref", "68"]).await;
    let lan_mark = mark_masked(LAN_DIRECT_MARK);
    let _ = run_cmd(
        "ip",
        &["rule", "add", "pref", "68", "fwmark", &lan_mark, "lookup", &ecmp_tbl],
    )
    .await;
}

#[cfg(unix)]
pub async fn apply_routing_plan(plan: &RoutingPlan, panel_port: u16) -> Result<(), String> {
    if plan.active_wans.is_empty() {
        teardown_routing().await;
        return Ok(());
    }
    let _nf_lock = crate::system::acquire_netfilter_lock().await;

    // 1. sysctl (L3 sticky = 0; L4 = 1 только при аварийном отсутствии xt_statistic)
    let hash_policy = if plan.use_statistic {
        "net.ipv4.fib_multipath_hash_policy=0"
    } else {
        "net.ipv4.fib_multipath_hash_policy=1"
    };
    let _ = run_cmd("sysctl", &["-w", hash_policy]).await;

    let mut active_slots: HashSet<u8> = HashSet::new();
    for item in &plan.active_wans {
        active_slots.insert(item.wan.slot);
        apply_wan_table_and_rules(item).await?;
    }

    // Очищаем неактивные слоты 0..7
    for slot in 0..MAX_WAN_SLOTS as u8 {
        if !active_slots.contains(&slot) {
            let legacy_src_pref = (50 + u32::from(slot)).to_string();
            let src_pref = (SRC_RULE_PREF_BASE + u32::from(slot)).to_string();
            let pref = (FWMARK_RULE_PREF_BASE + u32::from(slot)).to_string();
            let tbl = (BASE_ROUTE_TABLE + u32::from(slot)).to_string();
            let _ = run_cmd("ip", &["rule", "del", "pref", &legacy_src_pref]).await;
            let _ = run_cmd("ip", &["rule", "del", "pref", &src_pref]).await;
            let _ = run_cmd("ip", &["rule", "del", "pref", &pref]).await;
            let _ = run_cmd("ip", &["route", "flush", "table", &tbl]).await;
        }
    }

    // 2. ECMP таблица 189 для прямого/транзитного трафика (если ip поддерживает nexthop)
    if plan.ecmp_supported {
        apply_ecmp_table_and_rule(plan).await;
    } else {
        let _ = run_cmd("ip", &["rule", "del", "pref", "68"]).await;
        let _ = run_cmd("ip", &["route", "flush", "table", &ECMP_ROUTE_TABLE.to_string()]).await;
    }

    // 3. ipset для защиты платных подписок (неиспользуемый xkeen_mw_proxies не синхронизируем — BUG-216)
    if plan.use_ipset {
        sync_ipset(SINGLE_IP_SET, &plan.single_ip_targets).await;
    }

    // 4. Цепочки mangle + NAT MASQUERADE + jump-правила (выполняем пакетно в spawn_blocking с проверкой ошибок — BUG-106)
    let mangle_cmds = build_iptables_mangle_commands(plan);
    let nat_cmds = build_iptables_nat_commands(plan);
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        for args in &mangle_cmds {
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            let is_create_or_flush = refs.contains(&"-N") || refs.contains(&"-F");
            if let Err(e) = crate::system::run_iptables(&refs) {
                if !is_create_or_flush {
                    return Err(format!("Ошибка mangle iptables ({}): {e}", args.join(" ")));
                }
            }
        }
        for (chain, target) in [("OUTPUT", CHAIN_OUT), ("PREROUTING", CHAIN_PRE)] {
            if !crate::system::run_iptables_ok(&["-t", "mangle", "-C", chain, "-j", target]) {
                crate::system::run_iptables(&["-t", "mangle", "-A", chain, "-j", target])
                    .map_err(|e| format!("Ошибка jump {chain} -> {target}: {e}"))?;
            }
        }
        for args in &nat_cmds {
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            let is_create_or_flush = refs.contains(&"-N") || refs.contains(&"-F");
            if let Err(e) = crate::system::run_iptables(&refs) {
                if !is_create_or_flush {
                    return Err(format!("Ошибка nat iptables ({}): {e}", args.join(" ")));
                }
            }
        }
        if !crate::system::run_iptables_ok(&["-t", "nat", "-C", "POSTROUTING", "-j", CHAIN_NAT]) {
            crate::system::run_iptables(&["-t", "nat", "-I", "POSTROUTING", "1", "-j", CHAIN_NAT])
                .map_err(|e| format!("Ошибка jump POSTROUTING -> {CHAIN_NAT}: {e}"))?;
        }
        Ok(())
    })
    .await
    .map_err(|e| format!("Ошибка задачи iptables: {e}"))??;

    // 5. NDM-хуки
    write_ndm_hooks(plan, panel_port).await;
    Ok(())
}

#[cfg(not(unix))]
pub async fn apply_routing_plan(_plan: &RoutingPlan, _panel_port: u16) -> Result<(), String> {
    Ok(())
}

#[cfg(unix)]
pub async fn teardown_routing() {
    let _nf_lock = crate::system::acquire_netfilter_lock().await;
    remove_jump_rule("OUTPUT", CHAIN_OUT).await;
    remove_jump_rule("PREROUTING", CHAIN_PRE).await;
    for chain in [CHAIN_OUT, CHAIN_PRE] {
        let _ = crate::system::run_iptables(&["-t", "mangle", "-F", chain]);
        let _ = crate::system::run_iptables(&["-t", "mangle", "-X", chain]);
    }
    remove_nat_jump_rule().await;
    let _ = crate::system::run_iptables(&["-t", "nat", "-F", CHAIN_NAT]);
    let _ = crate::system::run_iptables(&["-t", "nat", "-X", CHAIN_NAT]);

    // Удаляем все NAT MASQUERADE правила с комментарием MULTIWAN_NAT_COMMENT
    if let Ok(out) = tokio::process::Command::new("iptables-save")
        .args(["-t", "nat"])
        .output()
        .await
    {
        if out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            for line in stdout.lines() {
                if line.contains(MULTIWAN_NAT_COMMENT) && line.starts_with("-A POSTROUTING ") {
                    let del_rule = line.replacen("-A ", "-D ", 1);
                    let parts: Vec<String> = del_rule
                        .split_whitespace()
                        .map(|s| s.trim_matches('"').to_string())
                        .collect();
                    let mut args = vec!["-t".to_string(), "nat".to_string()];
                    args.extend(parts);
                    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                    let _ = crate::system::run_iptables(&refs);
                }
            }
        }
    }

    for slot in 0..MAX_WAN_SLOTS as u8 {
        let legacy_src_pref = (50 + u32::from(slot)).to_string();
        let src_pref = (SRC_RULE_PREF_BASE + u32::from(slot)).to_string();
        let pref = (FWMARK_RULE_PREF_BASE + u32::from(slot)).to_string();
        let tbl = (BASE_ROUTE_TABLE + u32::from(slot)).to_string();
        let _ = run_cmd("ip", &["rule", "del", "pref", &legacy_src_pref]).await;
        let _ = run_cmd("ip", &["rule", "del", "pref", &src_pref]).await;
        let _ = run_cmd("ip", &["rule", "del", "pref", &pref]).await;
        let _ = run_cmd("ip", &["route", "flush", "table", &tbl]).await;
    }
    let _ = run_cmd("ip", &["rule", "del", "pref", "68"]).await;
    let _ = run_cmd("ip", &["route", "flush", "table", &ECMP_ROUTE_TABLE.to_string()]).await;
    let _ = run_cmd("ipset", &["destroy", SINGLE_IP_SET]).await;
    let _ = run_cmd("ipset", &["destroy", LEGACY_PROXY_SERVERS_SET]).await;
    remove_ndm_hooks().await;
}

#[cfg(not(unix))]
pub async fn teardown_routing() {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutingIntegrity {
    pub out_jump_ok: bool,
    pub pre_jump_ok: bool,
    pub out_chain_ok: bool,
    pub pre_chain_ok: bool,
    pub nat_jump_ok: bool,
    pub nat_chain_ok: bool,
    pub missing_wan_slots: Vec<u8>,
    pub missing_ecmp: bool,
}

impl RoutingIntegrity {
    pub fn is_intact(&self) -> bool {
        self.out_jump_ok
            && self.pre_jump_ok
            && self.out_chain_ok
            && self.pre_chain_ok
            && self.nat_jump_ok
            && self.nat_chain_ok
            && self.missing_wan_slots.is_empty()
            && !self.missing_ecmp
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IptablesIntegrityFlags {
    pub out_jump_ok: bool,
    pub pre_jump_ok: bool,
    pub out_chain_ok: bool,
    pub pre_chain_ok: bool,
    pub nat_jump_ok: bool,
    pub nat_chain_ok: bool,
}

impl IptablesIntegrityFlags {
    pub const ALL_OK: Self = Self {
        out_jump_ok: true,
        pre_jump_ok: true,
        out_chain_ok: true,
        pre_chain_ok: true,
        nat_jump_ok: true,
        nat_chain_ok: true,
    };
}

/// Чистая проверка целостности маршрутизации (обнаруживает сброс netfilter/ip-rule со стороны ndm).
pub fn check_routing_integrity(
    plan: &RoutingPlan,
    out_jump_ok: bool,
    pre_jump_ok: bool,
    out_chain_ok: bool,
    pre_chain_ok: bool,
    ip_rule_out: &str,
    ip_route_all_out: &str,
) -> RoutingIntegrity {
    check_routing_integrity_inner(
        plan,
        IptablesIntegrityFlags {
            out_jump_ok,
            pre_jump_ok,
            out_chain_ok,
            pre_chain_ok,
            nat_jump_ok: true,
            nat_chain_ok: true,
        },
        ip_rule_out,
        ip_route_all_out,
        false,
    )
}

pub fn check_routing_integrity_full(
    plan: &RoutingPlan,
    flags: IptablesIntegrityFlags,
    ip_rule_out: &str,
    ip_route_all_out: &str,
) -> RoutingIntegrity {
    check_routing_integrity_inner(plan, flags, ip_rule_out, ip_route_all_out, true)
}

fn check_routing_integrity_inner(
    plan: &RoutingPlan,
    flags: IptablesIntegrityFlags,
    ip_rule_out: &str,
    ip_route_all_out: &str,
    require_src_rule: bool,
) -> RoutingIntegrity {
    if plan.active_wans.is_empty() {
        return RoutingIntegrity {
            out_jump_ok: true,
            pre_jump_ok: true,
            out_chain_ok: true,
            pre_chain_ok: true,
            nat_jump_ok: true,
            nat_chain_ok: true,
            missing_wan_slots: Vec::new(),
            missing_ecmp: false,
        };
    }

    let mut missing_wan_slots = Vec::new();
    for item in &plan.active_wans {
        let tbl_token = format!("lookup {}", item.wan.table_id);
        let tbl_route_token = format!("table {}", item.wan.table_id);
        let mark_pref = format!("{}:", FWMARK_RULE_PREF_BASE + u32::from(item.wan.slot));
        let src_pref = format!("{}:", SRC_RULE_PREF_BASE + u32::from(item.wan.slot));
        let has_rule = ip_rule_out
            .lines()
            .any(|l| l.contains(&tbl_token) && l.trim_start().starts_with(&mark_pref));
        let has_src_rule = !require_src_rule
            || ip_rule_out
                .lines()
                .any(|l| l.contains(&tbl_token) && l.trim_start().starts_with(&src_pref));
        let has_route = ip_route_all_out
            .lines()
            .any(|l| l.trim_start().starts_with("default ") && l.contains(&tbl_route_token));
        if !has_rule || !has_src_rule || !has_route {
            missing_wan_slots.push(item.wan.slot);
        }
    }

    let missing_ecmp = if plan.ecmp_supported {
        let ecmp_lookup = format!("lookup {ECMP_ROUTE_TABLE}");
        let ecmp_route_tbl = format!("table {ECMP_ROUTE_TABLE}");
        let has_ecmp_rule = ip_rule_out.lines().any(|l| l.contains(&ecmp_lookup));
        let has_ecmp_route = ip_route_all_out
            .lines()
            .any(|l| l.trim_start().starts_with("default ") && l.contains(&ecmp_route_tbl));
        !has_ecmp_rule || !has_ecmp_route
    } else {
        false
    };

    RoutingIntegrity {
        out_jump_ok: flags.out_jump_ok,
        pre_jump_ok: flags.pre_jump_ok,
        out_chain_ok: flags.out_chain_ok,
        pre_chain_ok: flags.pre_chain_ok,
        nat_jump_ok: flags.nat_jump_ok,
        nat_chain_ok: flags.nat_chain_ok,
        missing_wan_slots,
        missing_ecmp,
    }
}

#[cfg(unix)]
async fn run_cmd_stdout_local(cmd: &str, args: &[&str]) -> String {
    tokio::process::Command::new(cmd)
        .args(args)
        .output()
        .await
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// Проверяет вывод `iptables -t <table> -S <chain>`: цепочка должна содержать хотя бы одно `-A <chain>` правило (BUG-055).
pub fn iptables_chain_has_rules(stdout: &str, chain: &str) -> bool {
    let prefix = format!("-A {chain} ");
    stdout.lines().any(|l| l.trim_start().starts_with(&prefix))
}

#[cfg(unix)]
pub async fn inspect_routing_integrity(plan: &RoutingPlan) -> RoutingIntegrity {
    if plan.active_wans.is_empty() {
        return check_routing_integrity_full(plan, IptablesIntegrityFlags::ALL_OK, "", "");
    }
    let ipt_future = tokio::task::spawn_blocking(|| {
        let chain_non_empty = |table: &str, chain: &str| -> bool {
            crate::system::run_iptables(&["-t", table, "-S", chain])
                .ok()
                .map(|o| iptables_chain_has_rules(&String::from_utf8_lossy(&o.stdout), chain))
                .unwrap_or(false)
        };
        (
            crate::system::run_iptables_ok(&["-t", "mangle", "-C", "OUTPUT", "-j", CHAIN_OUT]),
            crate::system::run_iptables_ok(&["-t", "mangle", "-C", "PREROUTING", "-j", CHAIN_PRE]),
            chain_non_empty("mangle", CHAIN_OUT),
            chain_non_empty("mangle", CHAIN_PRE),
            crate::system::run_iptables_ok(&["-t", "nat", "-C", "POSTROUTING", "-j", CHAIN_NAT]),
            chain_non_empty("nat", CHAIN_NAT),
        )
    });
    let (ipt_res, ip_rule_out, ip_route_all_out) = tokio::join!(
        ipt_future,
        run_cmd_stdout_local("ip", &["rule", "show"]),
        run_cmd_stdout_local("ip", &["-4", "route", "show", "table", "all"]),
    );
    let (out_jump_ok, pre_jump_ok, out_chain_ok, pre_chain_ok, nat_jump_ok, nat_chain_ok) =
        ipt_res.unwrap_or((false, false, false, false, false, false));
    check_routing_integrity_full(
        plan,
        IptablesIntegrityFlags {
            out_jump_ok,
            pre_jump_ok,
            out_chain_ok,
            pre_chain_ok,
            nat_jump_ok,
            nat_chain_ok,
        },
        &ip_rule_out,
        &ip_route_all_out,
    )
}

#[cfg(not(unix))]
pub async fn inspect_routing_integrity(plan: &RoutingPlan) -> RoutingIntegrity {
    check_routing_integrity_full(plan, IptablesIntegrityFlags::ALL_OK, "", "")
}

pub async fn is_routing_intact(plan: &RoutingPlan) -> bool {
    inspect_routing_integrity(plan).await.is_intact()
}

/// Идемпотентный саморемонт после сброса `ndm` без `iptables -F` живых цепочек (сохраняет счётчики и соединения).
#[cfg(unix)]
pub async fn repair_routing_in_place(
    plan: &RoutingPlan,
    integrity: &RoutingIntegrity,
    panel_port: u16,
) -> Result<(), String> {
    if plan.active_wans.is_empty() || integrity.is_intact() {
        return Ok(());
    }
    let _nf_lock = crate::system::acquire_netfilter_lock().await;
    for &slot in &integrity.missing_wan_slots {
        if let Some(item) = plan.active_wans.iter().find(|w| w.wan.slot == slot) {
            apply_wan_table_and_rules(item).await?;
        }
    }
    if integrity.missing_ecmp {
        apply_ecmp_table_and_rule(plan).await;
    }
    if !integrity.out_chain_ok || !integrity.pre_chain_ok {
        for args in build_iptables_mangle_commands(plan) {
            let is_out = args.iter().any(|a| a == CHAIN_OUT);
            let is_pre = args.iter().any(|a| a == CHAIN_PRE);
            if (!integrity.out_chain_ok && is_out) || (!integrity.pre_chain_ok && is_pre) {
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                let _ = crate::system::run_iptables(&refs);
            }
        }
    }
    if !integrity.out_jump_ok {
        ensure_jump_rule("OUTPUT", CHAIN_OUT).await;
    }
    if !integrity.pre_jump_ok {
        ensure_jump_rule("PREROUTING", CHAIN_PRE).await;
    }
    if !integrity.nat_chain_ok {
        for args in build_iptables_nat_commands(plan) {
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            let _ = crate::system::run_iptables(&refs);
        }
    }
    if !integrity.nat_jump_ok {
        ensure_nat_jump_rule().await;
    }
    write_ndm_hooks(plan, panel_port).await;
    Ok(())
}

#[cfg(not(unix))]
pub async fn repair_routing_in_place(
    _plan: &RoutingPlan,
    _integrity: &RoutingIntegrity,
    _panel_port: u16,
) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod routing_wave1_tests {
    use super::*;
    use crate::multiwan::discovery::{DiscoveredWan, WanKind};

    fn sample_plan() -> RoutingPlan {
        let wan = DiscoveredWan {
            rci_id: "UsbLte0".to_string(),
            name: "Modem 1".to_string(),
            kind: WanKind::Modem,
            linux_iface: "cdc_br0".to_string(),
            ipv4: "10.0.0.2".to_string(),
            gateway: "10.0.0.1".to_string(),
            keenetic_table: None,
            slot: 0,
            table_id: 180,
            fwmark: 0x1000_0000,
        };
        build_routing_plan_full(
            vec![ActiveWanRoute { wan, weight: 100 }],
            vec!["192.168.1.0/24".to_string()],
            vec![],
            vec![],
            true,
            false,
            vec![1001],
        )
    }

    #[test]
    fn regression_bug_021_shell_quoting_and_iptables_cmd_str() {
        let cmd = format_iptables_shell_cmd(&[
            "-t".into(),
            "nat".into(),
            "-o".into(),
            "eth0;id|`whoami`\n".into(),
        ]);
        assert!(
            cmd.contains("'eth0;id|`whoami`'"),
            "shell metacharacters must be single-quoted and newlines stripped: {cmd}"
        );

        let plan = sample_plan();
        let hook = format_ndm_netfilter_hook_script(&plan, 1001);
        let expected_ipt = crate::system::iptables_cmd_str();
        assert!(
            hook.contains(&format!("mw_ipt() {{ {expected_ipt} \"$@\" 2>/dev/null || true; }}")),
            "NDM hook must use crate::system::iptables_cmd_str():\n{hook}"
        );
    }

    #[test]
    fn regression_bug_055_empty_chain_and_missing_src_rule_detected() {
        assert!(!iptables_chain_has_rules("-N XKEEN_MULTIWAN_OUT\n", CHAIN_OUT));
        assert!(iptables_chain_has_rules(
            "-N XKEEN_MULTIWAN_OUT\n-A XKEEN_MULTIWAN_OUT -j MARK --set-mark 0x10000000\n",
            CHAIN_OUT
        ));

        let plan = sample_plan().with_ecmp_supported(false);
        // Only pref 60 present, pref 70 (src rule) missing -> must NOT be intact
        let ip_rule_missing_src = "60:\tfrom all fwmark 0x10000000/0xf0000000 lookup 180\n";
        let ip_route = "default via 10.0.0.1 dev cdc_br0 table 180\n";
        let integrity = check_routing_integrity_full(
            &plan,
            IptablesIntegrityFlags::ALL_OK,
            ip_rule_missing_src,
            ip_route,
        );
        assert!(!integrity.is_intact(), "missing pref 70 src-rule must mark routing as broken");
        assert_eq!(integrity.missing_wan_slots, vec![0]);

        let ip_rule_full = "60:\tfrom all fwmark 0x10000000/0xf0000000 lookup 180\n70:\tfrom 10.0.0.2 lookup 180\n";
        let integrity_ok = check_routing_integrity_full(
            &plan,
            IptablesIntegrityFlags::ALL_OK,
            ip_rule_full,
            ip_route,
        );
        assert!(integrity_ok.is_intact(), "both pref 60 and pref 70 present -> intact");
    }

    #[test]
    fn regression_bug_106_apply_routing_plan_checks_errors_in_spawn_blocking() {
        let src = include_str!("routing.rs");
        let prod = &src[..src.find("#[cfg(test)]").unwrap_or(src.len())];
        assert!(
            !prod.contains("let _ = run_cmd_str(\"ip\", &route_args).await;"),
            "apply_wan_table_and_rules must not swallow ip route replace errors"
        );
        assert!(
            prod.contains("Ошибка mangle iptables") && prod.contains("Ошибка nat iptables"),
            "apply_routing_plan must propagate critical iptables errors"
        );
    }

    #[test]
    fn regression_bug_216_no_unused_proxy_servers_ipset_sync() {
        let src = include_str!("routing.rs");
        let prod = &src[..src.find("#[cfg(test)]").unwrap_or(src.len())];
        assert!(
            !prod.contains("sync_ipset(PROXY_SERVERS_SET"),
            "apply_routing_plan must not sync unused PROXY_SERVERS_SET ipset"
        );
        assert!(
            !prod.contains("pub const PROXY_SERVERS_SET"),
            "dead PROXY_SERVERS_SET constant must be removed"
        );
    }
}
