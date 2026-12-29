use super::AGH_IPTABLES_CHAIN;
#[cfg(target_os = "linux")]
use super::{AGH_LAN_INTERFACES, DEFAULT_ADGUARD_DNS_FALLBACK_PORT, detect_adguard_dns_port};

/// каждое правило вставляется на нарастающую позицию 1, 2, 3..., а не все на позицию 1.
pub fn reinsert_rules_commands(rules: &[&str], to_port: u16) -> Vec<String> {
    let mut cmds = Vec::with_capacity(rules.len() * 2);
    for (idx, raw_line) in rules.iter().enumerate() {
        let line = raw_line.trim();
        if !line.starts_with("-A ") {
            continue;
        }
        let pos = idx + 1;
        let del_cmd = line.replacen("-A ", "-D ", 1);
        let mut parts = line.splitn(3, ' ');
        let _flag = parts.next();
        let chain = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("");
        let updated_rest = if let Some(p_idx) = rest.find("--to-ports ") {
            let after = &rest[p_idx + "--to-ports ".len()..];
            let end = after.find(' ').unwrap_or(after.len());
            format!("{}--to-ports {}{}", &rest[..p_idx], to_port, &after[end..])
        } else {
            rest.to_string()
        };
        let ipt = crate::system::iptables_cmd_str();
        cmds.push(format!("{ipt} -t nat {del_cmd}"));
        cmds.push(format!("{ipt} -t nat -I {chain} {pos} {updated_rest}"));
    }
    cmds
}

pub fn build_sync_tunnel_dns_ports_script(from_ports: &str, to_port: u16) -> String {
    let ipt = crate::system::iptables_cmd_str();
    format!(
        "set -f; \\\n\
        for chain in XKEEN_GAMING XKEEN_BS; do \\\n\
            saved_rules=$({ipt} -t nat -S $chain 2>/dev/null | grep -E -- '--to-ports ({from_ports})([[:space:]]|$)'); \\\n\
            for num in $({ipt} -t nat -L $chain -n --line-numbers 2>/dev/null | grep -E -- 'redir ports ({from_ports})([[:space:]]|$)' | awk '{{print $1}}' | sort -rn); do \\\n\
                {ipt} -t nat -D $chain \"$num\" 2>/dev/null || true; \\\n\
            done; \\\n\
            pos=$({ipt} -t nat -S $chain 2>/dev/null | grep -E '^-A ' | awk '{{if ($0 ~ /-j RETURN([[:space:]]|$)/) c++; else exit}} END {{print c+1}}'); \\\n\
            case \"$pos\" in ''|*[!0-9]*) pos=1 ;; esac; \\\n\
            [ \"$pos\" -lt 1 ] && pos=1; \\\n\
            printf '%s\\n' \"$saved_rules\" | while IFS= read -r line; do \\\n\
                [ -n \"$line\" ] || continue; \\\n\
                rule_body=$(printf '%s' \"$line\" | sed -E 's/^-A[[:space:]]+[^[:space:]]+[[:space:]]+//; s/--to-ports[[:space:]]+({from_ports})([[:space:]]|$)/--to-ports {to_port}\\2/g'); \\\n\
                [ -n \"$rule_body\" ] || continue; \\\n\
                if [ \"$pos\" -eq 1 ]; then \\\n\
                    {ipt} -t nat -I $chain 1 $rule_body 2>/dev/null || true; \\\n\
                else \\\n\
                    {ipt} -t nat -I $chain \"$pos\" $rule_body 2>/dev/null || true; \\\n\
                fi; \\\n\
                pos=$((pos + 1)); \\\n\
            done; \\\n\
        done; \\\n\
        for hook in /opt/etc/ndm/netfilter.d/060-xkeen-gaming.sh /opt/etc/ndm/netfilter.d/061-xkeen-bs.sh; do \\\n\
            if [ -f \"$hook\" ]; then \\\n\
                tmp_hook=\"${{hook}}.tmp.$$\"; \\\n\
                if sed -E 's/--to-ports ({from_ports})([[:space:]]|'\"'\"'|\"|$)/--to-ports {to_port}\\2/g' \"$hook\" > \"$tmp_hook\" 2>/dev/null; then \\\n\
                    chmod 755 \"$tmp_hook\" 2>/dev/null || true; \\\n\
                    mv -f \"$tmp_hook\" \"$hook\" 2>/dev/null || rm -f \"$tmp_hook\"; \\\n\
                else \\\n\
                    rm -f \"$tmp_hook\"; \\\n\
                fi; \\\n\
            fi; \\\n\
        done",
        ipt = ipt,
        from_ports = from_ports,
        to_port = to_port
    )
}

pub fn build_adguard_ndm_hook_content(dns_port: u16) -> String {
    build_adguard_ndm_hook_content_for(dns_port, &crate::config::MihomoConfig::default().config_path)
}

pub fn build_adguard_ndm_hook_content_for(dns_port: u16, mihomo_config_path: &str) -> String {
    let port_str = dns_port.to_string();
    let mihomo_port = crate::routing::mihomo_dns_port_from_path(mihomo_config_path);
    let sync_script = build_sync_tunnel_dns_ports_script(&format!("{mihomo_port}|5353|5354"), dns_port);
    let ipt = crate::system::iptables_cmd_str();
    let ip6t = if crate::system::iptables_wait_arg().is_some() { "ip6tables -w" } else { "ip6tables" };
    format!(
        "#!/bin/sh\n[ \"$table\" != \"nat\" ] && [ \"$table\" != \"filter\" ] && [ -n \"$table\" ] && exit 0\n\
        {nf_lock}\n\
        {ipt} -t nat -N {chain} 2>/dev/null || true\n\
        {ipt} -t nat -F {chain}\n\
        {ipt} -t nat -A {chain} -d 127.0.0.1 -j RETURN\n\
        {ipt} -t nat -A {chain} -p udp --dport 53 -j REDIRECT --to-ports {port}\n\
        {ipt} -t nat -A {chain} -p tcp --dport 53 -j REDIRECT --to-ports {port}\n\
        for iface in br+ Bridge+ ra+; do\n\
            {ipt} -t filter -C INPUT -i \"$iface\" -p udp --dport {port} -j ACCEPT 2>/dev/null || {ipt} -t filter -I INPUT 1 -i \"$iface\" -p udp --dport {port} -j ACCEPT\n\
            {ipt} -t filter -C INPUT -i \"$iface\" -p tcp --dport {port} -j ACCEPT 2>/dev/null || {ipt} -t filter -I INPUT 1 -i \"$iface\" -p tcp --dport {port} -j ACCEPT\n\
            {ipt} -t nat -C PREROUTING -i \"$iface\" -p udp --dport 53 -j {chain} 2>/dev/null || {ipt} -t nat -I PREROUTING 1 -i \"$iface\" -p udp --dport 53 -j {chain}\n\
            {ipt} -t nat -C PREROUTING -i \"$iface\" -p tcp --dport 53 -j {chain} 2>/dev/null || {ipt} -t nat -I PREROUTING 1 -i \"$iface\" -p tcp --dport 53 -j {chain}\n\
            if command -v ip6tables >/dev/null 2>&1; then\n\
                {ip6t} -t filter -C INPUT -i \"$iface\" -p udp --dport 53 -j DROP 2>/dev/null || {ip6t} -t filter -I INPUT 1 -i \"$iface\" -p udp --dport 53 -j DROP 2>/dev/null || true\n\
                {ip6t} -t filter -C INPUT -i \"$iface\" -p tcp --dport 53 -j DROP 2>/dev/null || {ip6t} -t filter -I INPUT 1 -i \"$iface\" -p tcp --dport 53 -j DROP 2>/dev/null || true\n\
                {ip6t} -t filter -C FORWARD -i \"$iface\" -p udp --dport 53 -j DROP 2>/dev/null || {ip6t} -t filter -I FORWARD 1 -i \"$iface\" -p udp --dport 53 -j DROP 2>/dev/null || true\n\
                {ip6t} -t filter -C FORWARD -i \"$iface\" -p tcp --dport 53 -j DROP 2>/dev/null || {ip6t} -t filter -I FORWARD 1 -i \"$iface\" -p tcp --dport 53 -j DROP 2>/dev/null || true\n\
            fi\n\
        done\n\
        {ipt} -t filter -C INPUT -i lo -p udp --dport {port} -j ACCEPT 2>/dev/null || {ipt} -t filter -I INPUT 1 -i lo -p udp --dport {port} -j ACCEPT\n\
        {ipt} -t filter -C INPUT -i lo -p tcp --dport {port} -j ACCEPT 2>/dev/null || {ipt} -t filter -I INPUT 1 -i lo -p tcp --dport {port} -j ACCEPT\n\
        {sync_script}\n",
        nf_lock = crate::system::NDM_NETFILTER_LOCK_SNIPPET,
        ipt = ipt,
        ip6t = ip6t,
        chain = AGH_IPTABLES_CHAIN,
        port = port_str,
        sync_script = sync_script
    )
}

/// Применение изолированной цепочки XKEEN_ADGUARD в iptables -t nat для перехвата портов 53 UDP/TCP
pub fn apply_adguard_iptables(dns_port: u16) -> Result<(), String> {
    apply_adguard_iptables_for(dns_port, &crate::config::MihomoConfig::default().config_path)
}

/// Применение изолированной цепочки XKEEN_ADGUARD с явным путём к `config.yaml` Mihomo
/// (для синхронизации туннельных DNS-портов и NDM-хука с кастомным `mihomo.config_path`).
pub fn apply_adguard_iptables_for(dns_port: u16, mihomo_config_path: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let _nf_lock = crate::system::acquire_netfilter_lock_blocking();
        let apply_res: Result<(), String> = (|| {
            // 1. Создаем цепочку XKEEN_ADGUARD, если она не создана, и очищаем ее
            if !crate::system::run_iptables_ok(&["-t", "nat", "-N", AGH_IPTABLES_CHAIN]) {
                // Цепочка могла уже существовать — проверяем через -F ниже
            }
            crate::system::run_iptables(&["-t", "nat", "-F", AGH_IPTABLES_CHAIN])?;

            // 2. Исключаем трафик loopback
            crate::system::run_iptables(&["-t", "nat", "-A", AGH_IPTABLES_CHAIN, "-d", "127.0.0.1", "-j", "RETURN"])?;

            // 3. Редирект входящих DNS-запросов (порт 53) на порт AdGuard Home
            let port_str = dns_port.to_string();
            crate::system::run_iptables(&["-t", "nat", "-A", AGH_IPTABLES_CHAIN, "-p", "udp", "--dport", "53", "-j", "REDIRECT", "--to-ports", &port_str])?;
            crate::system::run_iptables(&["-t", "nat", "-A", AGH_IPTABLES_CHAIN, "-p", "tcp", "--dport", "53", "-j", "REDIRECT", "--to-ports", &port_str])?;

            // 4. Сначала разрешаем входящий трафик на порт AdGuard в цепочке INPUT таблицы filter
            // ТОЛЬКО для LAN-интерфейсов и lo (защита от WAN-доступа, баг 44; Atomicity #4: INPUT ACCEPT ДО PREROUTING REDIRECT)
            let mut allowed_input_ifaces = AGH_LAN_INTERFACES.to_vec();
            allowed_input_ifaces.push("lo");
            for iface in &allowed_input_ifaces {
                for proto in &["udp", "tcp"] {
                    if !crate::system::run_iptables_ok(&["-t", "filter", "-C", "INPUT", "-i", iface, "-p", proto, "--dport", &port_str, "-j", "ACCEPT"]) {
                        crate::system::run_iptables(&["-t", "filter", "-I", "INPUT", "1", "-i", iface, "-p", proto, "--dport", &port_str, "-j", "ACCEPT"])?;
                    }
                }
            }

            // 5. Затем встраиваем переход в XKEEN_ADGUARD в PREROUTING для LAN мостов и Wi-Fi интерфейсов (br+, Bridge+, ra+)
            for iface in AGH_LAN_INTERFACES {
                if !crate::system::run_iptables_ok(&["-t", "nat", "-C", "PREROUTING", "-i", iface, "-p", "udp", "--dport", "53", "-j", AGH_IPTABLES_CHAIN]) {
                    crate::system::run_iptables(&["-t", "nat", "-I", "PREROUTING", "1", "-i", iface, "-p", "udp", "--dport", "53", "-j", AGH_IPTABLES_CHAIN])?;
                }
                if !crate::system::run_iptables_ok(&["-t", "nat", "-C", "PREROUTING", "-i", iface, "-p", "tcp", "--dport", "53", "-j", AGH_IPTABLES_CHAIN]) {
                    crate::system::run_iptables(&["-t", "nat", "-I", "PREROUTING", "1", "-i", iface, "-p", "tcp", "--dport", "53", "-j", AGH_IPTABLES_CHAIN])?;
                }
            }
            Ok(())
        })();

        if let Err(err) = apply_res {
            // Откатываем частично применённые правила PREROUTING, INPUT ACCEPT и цепочку XKEEN_ADGUARD (BUG-104 / Atomicity #4)
            let port_str = dns_port.to_string();
            for iface in AGH_LAN_INTERFACES {
                for proto in &["udp", "tcp"] {
                    for _ in 0..20 {
                        if !crate::system::run_iptables_ok(&["-t", "nat", "-D", "PREROUTING", "-i", iface, "-p", proto, "--dport", "53", "-j", AGH_IPTABLES_CHAIN]) {
                            break;
                        }
                    }
                }
            }
            let mut rollback_input_ifaces = AGH_LAN_INTERFACES.to_vec();
            rollback_input_ifaces.push("lo");
            for iface in rollback_input_ifaces {
                for proto in &["udp", "tcp"] {
                    for _ in 0..20 {
                        if !crate::system::run_iptables_ok(&["-t", "filter", "-D", "INPUT", "-i", iface, "-p", proto, "--dport", &port_str, "-j", "ACCEPT"]) {
                            break;
                        }
                    }
                }
            }
            let _ = crate::system::run_iptables_ok(&["-t", "nat", "-F", AGH_IPTABLES_CHAIN]);
            let _ = crate::system::run_iptables_ok(&["-t", "nat", "-X", AGH_IPTABLES_CHAIN]);
            return Err(err);
        }

        // 5.1 AUD-16: закрываем утечку IPv6 DNS (port 53 INPUT/FORWARD на br+, Bridge+, ra+) в обход AdGuard Home
        for iface in AGH_LAN_INTERFACES {
            for chain in &["INPUT", "FORWARD"] {
                for proto in &["udp", "tcp"] {
                    if !crate::system::run_ip6tables_ok(&["-t", "filter", "-C", chain, "-i", iface, "-p", proto, "--dport", "53", "-j", "DROP"]) {
                        let _ = crate::system::run_ip6tables_ok(&["-t", "filter", "-I", chain, "1", "-i", iface, "-p", proto, "--dport", "53", "-j", "DROP"]);
                    }
                }
            }
        }

        // 6. Синхронизируем XKEEN_GAMING и XKEEN_BS, если цепочки активны (перехват DNS туннелями на порт AdGuard, баг 1)
        let mihomo_port = crate::routing::mihomo_dns_port_from_path(mihomo_config_path);
        let sync_cmd = build_sync_tunnel_dns_ports_script(&format!("{mihomo_port}|5353|5354"), dns_port);
        if let Ok(out) = std::process::Command::new("sh").arg("-c").arg(&sync_cmd).output() {
            if !out.status.success() {
                crate::log_w!("[ADGUARD] Предупреждение синхронизации туннельных DNS-правил: {}", String::from_utf8_lossy(&out.stderr).trim());
            }
        }

        // 7. Устанавливаем NDM hook атомарно (tmp + sync_all + rename) для защиты от сброса правил KeeneticOS
        let hook_path = std::path::Path::new("/opt/etc/ndm/netfilter.d/040-adguard.sh");
        if let Some(parent) = hook_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let hook_content = build_adguard_ndm_hook_content_for(dns_port, mihomo_config_path);
        crate::transaction::sync_atomic_write_or_remove(hook_path, Some(&hook_content))
            .map_err(|e| format!("Не удалось записать NDM-хук 040-adguard.sh: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(hook_path, std::fs::Permissions::from_mode(0o755));
        }
    }
    let _ = (dns_port, mihomo_config_path);
    Ok(())
}

/// Асинхронное применение правил XKEEN_ADGUARD (через spawn_blocking, без блокировки tokio-rt-worker).
pub async fn apply_adguard_iptables_async(dns_port: u16) -> Result<(), String> {
    tokio::task::spawn_blocking(move || apply_adguard_iptables(dns_port))
        .await
        .map_err(|e| format!("Ошибка задачи iptables: {e}"))?
}

/// Асинхронное применение правил XKEEN_ADGUARD с явным путём к `config.yaml` Mihomo.
pub async fn apply_adguard_iptables_async_for(dns_port: u16, mihomo_config_path: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || apply_adguard_iptables_for(dns_port, &mihomo_config_path))
        .await
        .map_err(|e| format!("Ошибка задачи iptables: {e}"))?
}

/// Определяет порт возврата туннелей (dns.listen Mihomo) при снятии правил AdGuard (баг 1, баг 45).
pub fn resolve_adguard_restore_port(restore_port: Option<u16>, mihomo_config_path: &str) -> u16 {
    if let Some(p) = restore_port {
        return p;
    }
    std::fs::read_to_string(mihomo_config_path)
        .ok()
        .and_then(|y| crate::routing::parse_mihomo_dns_listen_port(&y))
        .unwrap_or(crate::routing::DEFAULT_MIHOMO_DNS_PORT)
}

/// Полное и чистое удаление правил XKEEN_ADGUARD из iptables.
/// Порт возврата туннелей (XKEEN_GAMING, XKEEN_BS) параметризован (баг 1, баг 45).
pub fn remove_adguard_iptables() -> Result<(), String> {
    remove_adguard_iptables_with_restore_port(None)
}

/// Удаление правил XKEEN_ADGUARD с автоматическим определением порта возврата из указанного `config.yaml` Mihomo.
pub fn remove_adguard_iptables_for_mihomo_config(mihomo_config_path: &str) -> Result<(), String> {
    let restore_port = resolve_adguard_restore_port(None, mihomo_config_path);
    remove_adguard_iptables_with_restore_port(Some(restore_port))
}

/// Асинхронное снятие правил XKEEN_ADGUARD (через spawn_blocking).
pub async fn remove_adguard_iptables_async(restore_port: Option<u16>) -> Result<(), String> {
    tokio::task::spawn_blocking(move || remove_adguard_iptables_with_restore_port(restore_port))
        .await
        .map_err(|e| format!("Ошибка задачи iptables: {e}"))?
}

/// Асинхронное снятие правил XKEEN_ADGUARD с чтением порта возврата из config.yaml.
pub async fn remove_adguard_iptables_for_mihomo_config_async(mihomo_config_path: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || remove_adguard_iptables_for_mihomo_config(&mihomo_config_path))
        .await
        .map_err(|e| format!("Ошибка задачи iptables: {e}"))?
}

pub fn remove_adguard_iptables_with_restore_port(restore_port: Option<u16>) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let _nf_lock = crate::system::acquire_netfilter_lock_blocking();
        let port = detect_adguard_dns_port().unwrap_or(DEFAULT_ADGUARD_DNS_FALLBACK_PORT);
        let port_str = port.to_string();

        for iface in AGH_LAN_INTERFACES {
            for proto in &["udp", "tcp"] {
                for _ in 0..20 {
                    if !crate::system::run_iptables_ok(&["-t", "nat", "-D", "PREROUTING", "-i", iface, "-p", proto, "--dport", "53", "-j", AGH_IPTABLES_CHAIN]) {
                        break;
                    }
                }
            }
        }
        let mut allowed_input_ifaces = AGH_LAN_INTERFACES.to_vec();
        allowed_input_ifaces.push("lo");
        for iface in allowed_input_ifaces {
            for proto in &["udp", "tcp"] {
                for _ in 0..20 {
                    if !crate::system::run_iptables_ok(&["-t", "filter", "-D", "INPUT", "-i", iface, "-p", proto, "--dport", &port_str, "-j", "ACCEPT"]) {
                        break;
                    }
                }
                for _ in 0..20 {
                    if !crate::system::run_iptables_ok(&["-t", "filter", "-D", "INPUT", "-i", iface, "-p", proto, "--dport", "5353", "-j", "ACCEPT"]) {
                        break;
                    }
                }
            }
        }
        for proto in &["udp", "tcp"] {
            for _ in 0..20 {
                if !crate::system::run_iptables_ok(&["-t", "filter", "-D", "INPUT", "-p", proto, "--dport", &port_str, "-j", "ACCEPT"]) {
                    break;
                }
            }
            // Также подчищаем старый порт 5353, если он был прописан в filter INPUT
            for _ in 0..20 {
                if !crate::system::run_iptables_ok(&["-t", "filter", "-D", "INPUT", "-p", proto, "--dport", "5353", "-j", "ACCEPT"]) {
                    break;
                }
            }
        }
        // Возвращаем XKEEN_GAMING и XKEEN_BS на порт Mihomo при остановке/падении AdGuard (баг 1, баг 45)
        let target_restore_port = resolve_adguard_restore_port(
            restore_port,
            &crate::config::MihomoConfig::default().config_path,
        );
        let restore_cmd = build_sync_tunnel_dns_ports_script(&format!("{port_str}|5353|5354"), target_restore_port);
        let _ = std::process::Command::new("sh")
            .arg("-c")
            .arg(&restore_cmd)
            .output();

        let _ = crate::system::run_iptables_ok(&["-t", "nat", "-F", AGH_IPTABLES_CHAIN]);
        let _ = crate::system::run_iptables_ok(&["-t", "nat", "-X", AGH_IPTABLES_CHAIN]);

        for iface in AGH_LAN_INTERFACES {
            for chain in &["INPUT", "FORWARD"] {
                for proto in &["udp", "tcp"] {
                    for _ in 0..20 {
                        if !crate::system::run_ip6tables_ok(&["-t", "filter", "-D", chain, "-i", iface, "-p", proto, "--dport", "53", "-j", "DROP"]) {
                            break;
                        }
                    }
                }
            }
        }

        let hook_path = std::path::Path::new("/opt/etc/ndm/netfilter.d/040-adguard.sh");
        let _ = std::fs::remove_file(hook_path);
    }
    let _ = restore_port;
    Ok(())
}

/// Токенная проверка наличия редиректа `--dport 53` -> `--to-ports {dns_port}` в выводе `iptables -t nat -S`.
/// Исключает подстрочные ложные совпадения (например, `--to-ports 5354` при проверке порта `53`, BUG-052).
pub fn rules_have_adguard_redirect(rules: &str, dns_port: u16) -> bool {
    let target_port = dns_port.to_string();
    rules.lines().any(|line| {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let has_dport_53 = tokens
            .windows(2)
            .any(|w| w[0] == "--dport" && w[1] == "53");
        let has_to_port = tokens
            .windows(2)
            .any(|w| w[0] == "--to-ports" && w[1] == target_port);
        has_dport_53 && has_to_port
    })
}

/// Проверка активности редиректа AdGuard в iptables.
/// G-01: активность = (1) PREROUTING реально прыгает в XKEEN_ADGUARD И (2) цепочка
/// содержит рабочий REDIRECT --to-ports {dns_port}. Раньше совпадение имени цепочки
/// где угодно (существование без jump) или «--dport 53 + to-ports N» в ЛЮБОЙ цепочке
/// (например XKEEN_GAMING с 5353) давало ложный позитив: watchdog считал редирект
/// активным и не восстанавливал его — «тумблер горит, а фильтр не работает».
pub fn is_adguard_iptables_active(dns_port: u16) -> bool {
    #[cfg(target_os = "linux")]
    {
        let prerouting_out = crate::system::run_iptables(&["-t", "nat", "-S", "PREROUTING"]);
        let jump_active = prerouting_out
            .ok()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .any(|l| {
                        let toks: Vec<&str> = l.split_whitespace().collect();
                        toks.windows(2).any(|w| w[0] == "-j" && w[1] == AGH_IPTABLES_CHAIN)
                    })
            })
            .unwrap_or(false);
        if !jump_active {
            return false;
        }

        let chain_out = crate::system::run_iptables(&["-t", "nat", "-S", AGH_IPTABLES_CHAIN]);
        let rules = chain_out
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        return rules_have_adguard_redirect(&rules, dns_port);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = dns_port;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_aud15_aud16_aud38_adguard_hook_and_sync_script() {
        let hook = build_adguard_ndm_hook_content(5353);
        assert!(hook.contains("command -v flock"), "NDM hook must guard flock with command -v");
        assert!(hook.contains("flock -w 10"), "NDM hook must use flock -w 10 when available");
        assert!(hook.contains("mkdir \"$_nf_lockd\""), "NDM hook must have POSIX mkdir fallback");
        assert!(hook.contains("trap 'rmdir /tmp/xkeen-netfilter.lock.d"), "NDM hook must clean up mkdir lock on EXIT");
        assert!(hook.contains("ip6tables"), "NDM hook must guard IPv6 DNS port 53");
        assert!(hook.contains("INPUT -i \"$iface\" -p udp --dport 53 -j DROP"));
        assert!(hook.contains("FORWARD -i \"$iface\" -p udp --dport 53 -j DROP"));
        assert!(!hook.contains("eval "), "NDM hook must not use eval");
        assert!(!hook.contains("$del_cmd"), "NDM hook must not use unquoted $del_cmd");
    }

    #[test]
    fn regression_bug_052_iptables_active_token_boundary() {
        let rules = "-N XKEEN_ADGUARD\n-A XKEEN_ADGUARD -p udp --dport 53 -j REDIRECT --to-ports 5354\n";
        assert!(!rules_have_adguard_redirect(rules, 53), "--to-ports 5354 must not match port 53");
        assert!(!rules_have_adguard_redirect(rules, 535), "--to-ports 5354 must not match port 535");
        assert!(rules_have_adguard_redirect(rules, 5354), "exact port 5354 must match");
    }

    #[test]
    fn regression_bug_104_sync_tunnel_dns_ports_word_boundary_and_atomic_hook() {
        let script = build_sync_tunnel_dns_ports_script("53|5353|5354", 5354);
        assert!(
            script.contains("([[:space:]]|$)"),
            "grep/sed must use word boundaries so 53 does not corrupt 5354 -> 535454"
        );
        assert!(
            !script.contains("sed -i"),
            "NDM hooks must be updated atomically via tmp+mv instead of sed -i"
        );
        assert!(
            script.contains("rule_body=") && script.contains("-I $chain 1 $rule_body"),
            "reinsertion must preserve full rule matchers (-i, ! -d, -m comment, -m mac)"
        );
        assert!(
            script.contains("-j RETURN([[:space:]]|$)"),
            "reinsertion must place tunnel DNS rules after leading RETURN bypass rules"
        );
        let hook = build_adguard_ndm_hook_content(5353);
        let input_pos = hook.find("-t filter -C INPUT -i \"$iface\" -p udp --dport 5353").expect("INPUT ACCEPT");
        let pre_pos = hook.find("-t nat -C PREROUTING -i \"$iface\" -p udp --dport 53").expect("PREROUTING REDIRECT");
        assert!(input_pos < pre_pos, "INPUT ACCEPT must be installed before PREROUTING REDIRECT");
    }
}
