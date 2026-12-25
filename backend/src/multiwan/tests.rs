use std::time::{Duration, Instant};

use crate::config::MultiWanWeightMode;
use crate::multiwan::{
    CpuAutoScaleGuard,
    discovery::{
        DiscoveredWan, WanKind, assemble_discovered_wans, assemble_discovered_wans_full,
        detect_gateway_collision, is_excluded_linux_iface,
    },
    extract_proxy_servers_from_yaml,
    format_wan_marks_spec,
    health::{
        ChannelHealthEntry, ChannelHealthSnapshot, QUARANTINE_DURATION, WanChannelState,
        WeightedChannelInput, compute_effective_weights, parse_proc_net_dev,
    },
    routing::{
        ActiveWanRoute, CHAIN_OUT, CHAIN_PRE, LAN_DIRECT_MARK, MULTIWAN_MARK_MASK, SINGLE_IP_SET,
        build_iptables_mangle_commands, build_routing_plan, build_routing_plan_full,
        check_routing_integrity, mark_hex,
    },
};

#[test]
fn discovery_detects_dual_wisp_and_usb_modem_and_excludes_lan_and_tunnels() {
    let rci_ifaces = serde_json::json!({
        "Bridge0": { "id": "Bridge0", "type": "Bridge", "address": "192.168.1.1", "state": "up" },
        "WifiMaster0/WifiStation0": { "id": "WifiMaster0/WifiStation0", "type": "WifiStation", "description": "Modem-1", "ssid": "LTE-1", "address": "192.168.10.22", "state": "up", "link": "up" },
        "WifiMaster1/WifiStation0": { "id": "WifiMaster1/WifiStation0", "type": "WifiStation", "description": "Modem-2", "ssid": "LTE-2", "address": "192.168.2.52", "state": "up", "link": "up" },
        "UsbQmi0": { "id": "UsbQmi0", "type": "UsbQmi", "description": "Quectel 4G", "address": "10.42.0.7", "state": "up", "link": "up" },
        "Wireguard0": { "id": "Wireguard0", "type": "Wireguard", "address": "10.9.0.2", "state": "up" }
    });
    let ip_addr_out = "\
1: lo: <LOOPBACK,UP> mtu 65536
    inet 127.0.0.1/8 scope host lo
2: br0: <BROADCAST,MULTICAST,UP> mtu 1500
    inet 192.168.1.1/24 brd 192.168.1.255 scope global br0
3: apcli0: <BROADCAST,MULTICAST,UP> mtu 1500
    inet 192.168.10.22/24 brd 192.168.10.255 scope global apcli0
4: apcli1: <BROADCAST,MULTICAST,UP> mtu 1500
    inet 192.168.2.52/24 brd 192.168.2.255 scope global apcli1
5: wwan0: <POINTOPOINT,UP> mtu 1500
    inet 10.42.0.7/24 scope global wwan0
6: csq0: <POINTOPOINT,UP> mtu 1400
    inet 10.10.0.2/32 scope global csq0
7: tun0: <POINTOPOINT,UP> mtu 1500
    inet 198.18.0.1/16 scope global tun0
";
    let ip_route_out = "\
default via 192.168.10.1 dev apcli0 table 16390 proto static
default via 192.168.2.1 dev apcli1 table 16389 proto static
default via 10.42.0.1 dev wwan0 table 42 proto static
default via 10.10.0.1 dev csq0 table 222 proto static
";

    let (wans, lan_cidrs) = assemble_discovered_wans(
        Some(&rci_ifaces),
        None,
        ip_addr_out,
        ip_route_out,
    );

    assert_eq!(lan_cidrs, vec!["192.168.1.0/24".to_string()]);
    assert_eq!(wans.len(), 3);
    assert!(wans.iter().any(|w| w.linux_iface == "apcli0" && w.kind == WanKind::Wisp && w.gateway == "192.168.10.1"));
    assert!(wans.iter().any(|w| w.linux_iface == "apcli1" && w.kind == WanKind::Wisp && w.gateway == "192.168.2.1"));
    assert!(wans.iter().any(|w| w.linux_iface == "wwan0" && w.kind == WanKind::Modem && w.gateway == "10.42.0.1"));
    assert!(!wans.iter().any(|w| w.linux_iface == "br0" || w.linux_iface == "csq0" || w.linux_iface == "tun0" || w.linux_iface == "lo"));
    assert!(is_excluded_linux_iface("br0"));
    assert!(is_excluded_linux_iface("csq0"));
    assert!(is_excluded_linux_iface("nwg0"));
    assert!(!is_excluded_linux_iface("apcli0"));
    assert!(!is_excluded_linux_iface("cdc_br0"));
}

#[test]
fn health_hysteresis_quarantine_and_standby_promotion() {
    let mut entry = ChannelHealthEntry::default();
    let t0 = Instant::now();

    // 1 fail does not drop Online
    entry.record_probe_outcome(false, None, 100, t0);
    assert_eq!(entry.state, WanChannelState::Online);

    // 2 consecutive fails -> Offline
    entry.record_probe_outcome(false, None, 100, t0 + Duration::from_secs(4));
    assert_eq!(entry.state, WanChannelState::Offline);

    // 2 consecutive successes -> Online
    entry.record_probe_outcome(true, Some(30), 0, t0 + Duration::from_secs(8));
    assert_eq!(entry.state, WanChannelState::Offline);
    entry.record_probe_outcome(true, Some(30), 0, t0 + Duration::from_secs(12));
    assert_eq!(entry.state, WanChannelState::Online);

    // 2 more drops within 60s -> 3 total drops -> Quarantine + flapping
    entry.record_probe_outcome(false, None, 100, t0 + Duration::from_secs(16));
    entry.record_probe_outcome(false, None, 100, t0 + Duration::from_secs(20));
    entry.record_probe_outcome(true, Some(25), 0, t0 + Duration::from_secs(22));
    entry.record_probe_outcome(true, Some(25), 0, t0 + Duration::from_secs(24));
    entry.record_probe_outcome(false, None, 100, t0 + Duration::from_secs(28));
    entry.record_probe_outcome(false, None, 100, t0 + Duration::from_secs(32));
    assert_eq!(entry.state, WanChannelState::Quarantine);
    assert!(entry.flapping);

    // After quarantine duration, recovers through Offline -> 2 ok -> Online
    let after_q = t0 + Duration::from_secs(32) + QUARANTINE_DURATION + Duration::from_secs(1);
    entry.record_probe_outcome(true, Some(20), 0, after_q);
    assert_eq!(entry.state, WanChannelState::Offline);
    entry.record_probe_outcome(true, Some(20), 0, after_q + Duration::from_secs(4));
    assert_eq!(entry.state, WanChannelState::Online);
}

#[test]
fn manual_standby_promotes_when_primary_offline() {
    let (wans, _) = assemble_discovered_wans(
        None,
        None,
        "3: apcli0: <UP>\n    inet 192.168.10.22/24 brd 192.168.10.255 scope global apcli0\n4: apcli1: <UP>\n    inet 192.168.2.52/24 brd 192.168.2.255 scope global apcli1\n",
        "default via 192.168.10.1 dev apcli0 table 16390\ndefault via 192.168.2.1 dev apcli1 table 16389\n",
    );
    assert_eq!(wans.len(), 2);

    let mut h_off = ChannelHealthEntry::default().snapshot();
    h_off.state = WanChannelState::Offline;
    let h_on = ChannelHealthEntry::default().snapshot();

    // Primary offline, Standby (manual_weight=0) online -> Standby promoted to 100%
    let inputs = vec![
        WeightedChannelInput { wan: &wans[0], health: &h_off, enabled: true, manual_weight: 100 },
        WeightedChannelInput { wan: &wans[1], health: &h_on, enabled: true, manual_weight: 0 },
    ];
    let weights = compute_effective_weights(&inputs, MultiWanWeightMode::Manual);
    assert_eq!(weights[0].effective_weight, 0);
    assert_eq!(weights[1].effective_weight, 100);
    assert_eq!(weights[1].display_state, WanChannelState::Online);
}

#[test]
fn routing_plan_uses_top_nibble_mask_no_connmark_in_prerouting_and_no_blanket_192_168_skip() {
    let (wans, lan_cidrs) = assemble_discovered_wans(
        None,
        None,
        "2: br0: <UP>\n    inet 192.168.1.1/24 brd 192.168.1.255 scope global br0\n3: apcli0: <UP>\n    inet 192.168.10.22/24 scope global apcli0\n4: apcli1: <UP>\n    inet 192.168.2.52/24 scope global apcli1\n",
        "default via 192.168.10.1 dev apcli0 table 16390\ndefault via 192.168.2.1 dev apcli1 table 16389\n",
    );
    let routes = vec![
        ActiveWanRoute { wan: wans[0].clone(), weight: 60 },
        ActiveWanRoute { wan: wans[1].clone(), weight: 40 },
    ];
    let spec = format_wan_marks_spec(&routes);
    assert!(spec.contains("0x10000000:60@192.168.10.22"));
    assert!(spec.contains("0x20000000:40@192.168.2.52"));

    let plan = build_routing_plan(routes, lan_cidrs, vec!["1.2.3.4".into()], true);
    let cmds = build_iptables_mangle_commands(&plan);
    let joined: Vec<String> = cmds.iter().map(|c| c.join(" ")).collect();
    let full = joined.join("\n");

    let mask = mark_hex(MULTIWAN_MARK_MASK);
    assert!(full.contains(&format!("--nfmask {mask} --ctmask {mask}")));
    assert!(full.contains("-d 192.168.1.0/24 -j RETURN"));
    assert!(!full.contains("192.168.0.0/16"), "Запрещено пропускать всю 192.168.0.0/16 из-за WISP-шлюзов");

    // XKEEN_MULTIWAN_PRE ни в коем случае не должен трогать CONNMARK (конфликт с _NDM_HOTSPOT_PREROUTING_MANGL 0xffffaaa)
    for line in &joined {
        if line.contains(CHAIN_PRE) {
            assert!(!line.contains("CONNMARK"), "PREROUTING не должен менять CONNMARK: {line}");
        }
    }

    // parse_proc_net_dev sanity
    let parsed = parse_proc_net_dev("Inter-|\n face |\n apcli0: 1000 1 0 0 0 0 0 0 2000 1\n");
    assert_eq!(parsed["apcli0"].rx_bytes, 1000);
    assert_eq!(parsed["apcli0"].tx_bytes, 2000);
}

#[test]
fn ndm_reset_integrity_detects_missing_jump_rules_and_routes() {
    let (wans, lan_cidrs) = assemble_discovered_wans(
        None,
        None,
        "3: apcli0: <UP>\n    inet 192.168.10.22/24 scope global apcli0\n4: apcli1: <UP>\n    inet 192.168.2.52/24 scope global apcli1\n",
        "default via 192.168.10.1 dev apcli0 table 16390\ndefault via 192.168.2.1 dev apcli1 table 16389\n",
    );
    let routes = vec![
        ActiveWanRoute { wan: wans[0].clone(), weight: 50 },
        ActiveWanRoute { wan: wans[1].clone(), weight: 50 },
    ];
    let plan = build_routing_plan(routes, lan_cidrs, Vec::new(), true);

    let ok_rules = "\
50: from 192.168.10.22 lookup 180
51: from 192.168.2.52 lookup 181
60: from all fwmark 0x10000000/0xf0000000 lookup 180
61: from all fwmark 0x20000000/0xf0000000 lookup 181
68: from all fwmark 0x90000000/0xf0000000 lookup 189
";
    let ok_routes = "\
default via 192.168.10.1 dev apcli0 table 180
default via 192.168.2.1 dev apcli1 table 181
default table 189
";

    let intact = check_routing_integrity(&plan, true, true, true, true, ok_rules, ok_routes);
    assert!(intact.is_intact());

    let missing_jump = check_routing_integrity(&plan, false, true, true, true, ok_rules, ok_routes);
    assert!(!missing_jump.is_intact());
    assert!(!missing_jump.out_jump_ok);

    let missing_rule = check_routing_integrity(
        &plan,
        true,
        true,
        true,
        true,
        "60: from all fwmark 0x10000000/0xf0000000 lookup 180\n68: from all fwmark 0x90000000/0xf0000000 lookup 189\n",
        ok_routes,
    );
    assert!(!missing_rule.is_intact());
    assert_eq!(missing_rule.missing_wan_slots, vec![1]);

    let missing_ecmp = check_routing_integrity(
        &plan,
        true,
        true,
        true,
        true,
        ok_rules,
        "default via 192.168.10.1 dev apcli0 table 180\ndefault via 192.168.2.1 dev apcli1 table 181\n",
    );
    assert!(!missing_ecmp.is_intact());
    assert!(missing_ecmp.missing_ecmp);
}

#[test]
fn proxy_ipset_balances_proxies_while_direct_uses_sticky_ecmp_and_protects_mgmt_ports() {
    let (wans, lan_cidrs) = assemble_discovered_wans(
        None,
        None,
        "3: apcli0: <UP>\n    inet 192.168.10.22/24 scope global apcli0\n4: apcli1: <UP>\n    inet 192.168.2.52/24 scope global apcli1\n",
        "default via 192.168.10.1 dev apcli0 table 16390\ndefault via 192.168.2.1 dev apcli1 table 16389\n",
    );
    let routes = vec![
        ActiveWanRoute { wan: wans[0].clone(), weight: 60 },
        ActiveWanRoute { wan: wans[1].clone(), weight: 40 },
    ];
    let plan = build_routing_plan_full(
        routes,
        lan_cidrs,
        vec!["45.12.34.56".into()],
        vec!["45.12.34.56".into(), "89.10.20.30".into()],
        true,
        true,
        vec![22, 80, 222, 1000, 1001],
    );
    let cmds = build_iptables_mangle_commands(&plan);
    let full = cmds.iter().map(|c| c.join(" ")).collect::<Vec<_>>().join("\n");

    // 1. В XKEEN_MULTIWAN_OUT при use_statistic=true весь неразмеченный трафик (Direct и прокси)
    //    балансируется per-flow через xt_statistic + CONNMARK (обход L3-only ECMP в OUTPUT Linux 4.9)
    let stat_lines: Vec<&str> = full.lines().filter(|l| l.contains("--mode random")).collect();
    assert!(!stat_lines.is_empty());
    assert!(
        stat_lines.iter().all(|l| l.contains(CHAIN_OUT)),
        "xt_statistic rules must belong to XKEEN_MULTIWAN_OUT: {stat_lines:?}"
    );
    assert!(
        full.contains(&format!("--match-set {SINGLE_IP_SET} dst")),
        "SINGLE_IP_SET pinning must stay active before probabilistic balancing"
    );

    // 2. В XKEEN_MULTIWAN_PRE транзитный LAN-трафик продолжает использовать ECMP 189 (0x90000000)
    assert!(
        full.lines().any(|l| l.contains(CHAIN_PRE) && l.contains(&mark_hex(LAN_DIRECT_MARK))),
        "XKEEN_MULTIWAN_PRE must keep LAN_DIRECT_MARK for ECMP table 189"
    );

    // 3. Порты управления 22, 80, 222, 1000, 1001 и DSCP 0x3e + метки 222/0x111/0x115 защищены
    for port in [22, 80, 222, 1000, 1001] {
        assert!(full.contains(&format!("--sport {port} -j RETURN")));
        assert!(full.contains(&format!("--dport {port} -j RETURN")));
    }
    assert!(full.contains("--dscp 0x3e -j RETURN"));
    assert!(full.contains("--mark 222 -j RETURN"));
    assert!(full.contains("--mark 0x111/0x111 -j RETURN"));
    assert!(full.contains("--mark 0x115/0x115 -j RETURN"));
}

#[test]
fn extract_proxy_servers_handles_flow_and_block_yaml() {
    let yaml = r#"
mixed-port: 7892
proxies:
  - { name: "DE-1", type: vless, server: 95.164.10.20, port: 443 }
  - name: "NL-Paid"
    type: trojan
    server: "nl-edge.example.org"
    port: 443
  - name: "Local"
    type: socks5
    server: 192.168.1.10
    port: 1080
proxy-groups:
  - name: PROXY
    type: select
"#;
    let servers = extract_proxy_servers_from_yaml(yaml);
    assert_eq!(servers, vec!["95.164.10.20".to_string(), "nl-edge.example.org".to_string()]);
}

#[test]
fn hilink_dual_192_168_8_1_collision_preserves_both_wans_and_sets_warning() {
    let rci_ifaces = serde_json::json!({
        "UsbLte0": { "id": "UsbLte0", "type": "UsbLte", "description": "Huawei-1", "address": "192.168.8.100", "system-name": "eth2", "state": "up", "link": "up" },
        "UsbLte1": { "id": "UsbLte1", "type": "UsbLte", "description": "Huawei-2", "address": "192.168.8.100", "system-name": "eth3", "state": "up", "link": "up" }
    });
    let rci_policy = serde_json::json!([
        { "id": "Policy0", "table": 16401, "interface": [{ "id": "UsbLte0" }] },
        { "id": "Policy1", "table": 16402, "interface": [{ "id": "UsbLte1" }] }
    ]);
    let ip_addr_out = "\
3: eth2: <UP>\n    inet 192.168.8.100/24 scope global eth2
4: eth3: <UP>\n    inet 192.168.8.100/24 scope global eth3
";
    let ip_route_out = "\
default via 192.168.8.1 dev eth2 table 16401
default via 192.168.8.1 dev eth3 table 16402
";
    let proc_net_dev = "Inter-|\n face |\n  eth2: 10 0 0 0 0 0 0 0 10 0\n  eth3: 20 0 0 0 0 0 0 0 20 0\n";

    let (wans, _) = assemble_discovered_wans_full(
        Some(&rci_ifaces),
        None,
        Some(&rci_policy),
        Some(proc_net_dev),
        ip_addr_out,
        ip_route_out,
    );

    assert_eq!(wans.len(), 2, "Оба HiLink-модема с 192.168.8.100 должны сохраниться");
    assert_eq!(wans[0].linux_iface, "eth2");
    assert_eq!(wans[1].linux_iface, "eth3");
    assert_eq!(wans[0].keenetic_table, Some(16401));
    assert_eq!(wans[1].keenetic_table, Some(16402));

    let warn = detect_gateway_collision(&wans).expect("Должно быть предупреждение о коллизии");
    assert!(warn.contains("192.168.8.1"));
    assert!(warn.contains("192.168.8.0/24"));
}

#[test]
fn cpu_autoscale_guard_scales_to_50_60_and_steps_down_only_after_30s_above_90pct() {
    let mut guard = CpuAutoScaleGuard::default();
    let t0 = Instant::now();

    // 2 активных WAN при CPU 40% -> потолок 50
    assert_eq!(guard.evaluate(2, 40.0, 30, t0), 50);
    // 3 активных WAN при CPU 40% -> плавный шаг до 58, затем 60
    assert_eq!(guard.evaluate(3, 40.0, 30, t0 + Duration::from_secs(12)), 58);
    assert_eq!(guard.evaluate(3, 40.0, 30, t0 + Duration::from_secs(24)), 60);

    // Кратковременный пик CPU 95% (0..25с) НЕ сбрасывает потоки
    assert_eq!(guard.evaluate(3, 95.0, 30, t0 + Duration::from_secs(30)), 60);
    assert_eq!(guard.evaluate(3, 95.0, 30, t0 + Duration::from_secs(55)), 60);

    // После >30с непрерывного CPU > 90% -> плавно снижает по -8
    assert_eq!(guard.evaluate(3, 95.0, 30, t0 + Duration::from_secs(61)), 52);
    // Слишком рано (через 4с) не снижает ещё раз
    assert_eq!(guard.evaluate(3, 95.0, 30, t0 + Duration::from_secs(65)), 52);
    // Через 12с снижает до 44
    assert_eq!(guard.evaluate(3, 95.0, 30, t0 + Duration::from_secs(73)), 44);

    // В полосе гистерезиса 85..=90% удерживает 44
    assert_eq!(guard.evaluate(3, 87.0, 30, t0 + Duration::from_secs(85)), 44);
    // При снижении CPU < 85% плавно восстанавливает +8
    assert_eq!(guard.evaluate(3, 70.0, 30, t0 + Duration::from_secs(86)), 52);
}

#[test]
fn ndm_hook_script_includes_csrf_origin_header() {
    let script = crate::multiwan::routing::format_ndm_hook_script(1001);
    assert!(script.contains("Origin: http://127.0.0.1:1001"));
    assert!(script.contains("http://127.0.0.1:1001/api/multiwan/reconcile"));
    assert!(
        script.contains("wget -qO /dev/null") && script.contains("--post-data="),
        "ifstatechanged hook must support BusyBox wget as primary HTTP client (curl may SIGILL on ARM64)"
    );
    assert!(
        !script.contains("wget --timeout"),
        "BusyBox wget does not support --timeout flag"
    );
}

#[test]
fn regression_bug5_ndm_netfilter_hook_restores_chains_directly_without_curl() {
    let w1 = test_wan("WifiMaster1/WifiStation0", "apcli1", 0);
    let plan = crate::multiwan::routing::build_routing_plan(
        vec![ActiveWanRoute { wan: w1, weight: 100 }],
        vec!["192.168.1.0/24".into()],
        vec![],
        true,
    );
    let script = crate::multiwan::routing::format_ndm_netfilter_hook_script(&plan, 1001);
    assert!(script.contains("ip6tables"), "must skip ip6tables events");
    assert!(script.contains("XKEEN_MULTIWAN_OUT"), "must restore mangle OUTPUT chain directly");
    assert!(script.contains("XKEEN_MULTIWAN_PRE"), "must restore mangle PREROUTING chain directly");
    assert!(script.contains("XKEEN_MULTIWAN_NAT"), "must restore nat POSTROUTING chain directly");
    assert!(
        !script.contains("curl "),
        "netfilter.d hook must restore iptables directly without relying on curl (which SIGILLs on WBR3000UAX)"
    );
}

#[test]
fn ip_rule_priorities_place_fwmark_and_ecmp_above_source_routing() {
    const _: () = {
        use crate::multiwan::routing::{ECMP_RULE_PREF, FWMARK_RULE_PREF_BASE, SRC_RULE_PREF_BASE};
        assert!(FWMARK_RULE_PREF_BASE + 7 < ECMP_RULE_PREF);
        assert!(ECMP_RULE_PREF < SRC_RULE_PREF_BASE);
    };
}

fn test_wan(rci_id: &str, linux_iface: &str, slot: u8) -> DiscoveredWan {
    DiscoveredWan {
        rci_id: rci_id.to_string(),
        name: rci_id.to_string(),
        kind: WanKind::Modem,
        linux_iface: linux_iface.to_string(),
        ipv4: format!("192.168.{}.2", 10 + slot),
        gateway: format!("192.168.{}.1", 10 + slot),
        slot,
        table_id: 181 + u32::from(slot),
        fwmark: (u32::from(slot) + 1) << 28,
        keenetic_table: None,
    }
}

#[test]
fn regression_auto_weights_bufferbloat_quantized_and_hysteresis() {
    use super::health::{quantize_weights_step5, should_commit_auto_weights};
    use std::time::Duration;

    let w1 = test_wan("ISP1", "cdc_br0", 0);
    let w2 = test_wan("ISP2", "cdc_br1", 1);
    let h1 = ChannelHealthSnapshot {
        state: WanChannelState::Online,
        flapping: false,
        rx_mbps: 11.4,
        tx_mbps: 2.0,
        rtt_ms: Some(45),
        loss_pct: 0,
        probe_reason: None,
        rtt_ema_ms: Some(45.0),
        baseline_rtt_ms: Some(40.0),
        ema_mbps: 12.0,
        peak_mbps: 13.5,
    };
    let h2 = ChannelHealthSnapshot {
        state: WanChannelState::Online,
        flapping: false,
        rx_mbps: 2.5,
        tx_mbps: 0.5,
        rtt_ms: Some(500),
        loss_pct: 0,
        probe_reason: None,
        rtt_ema_ms: Some(500.0),
        baseline_rtt_ms: Some(50.0),
        ema_mbps: 3.0,
        peak_mbps: 3.2,
    };
    let inputs = vec![
        WeightedChannelInput {
            wan: &w1,
            health: &h1,
            enabled: true,
            manual_weight: 50,
        },
        WeightedChannelInput {
            wan: &w2,
            health: &h2,
            enabled: true,
            manual_weight: 50,
        },
    ];
    let computed = compute_effective_weights(&inputs, MultiWanWeightMode::Auto);
    assert_eq!(computed[0].effective_weight + computed[1].effective_weight, 100);
    assert_eq!(computed[0].effective_weight % 5, 0);
    assert_eq!(computed[1].effective_weight % 5, 0);
    assert!(
        computed[0].effective_weight >= 75,
        "ISP1 must dominate ISP2 under bufferbloat: {:?}",
        computed
    );

    assert_eq!(quantize_weights_step5(&[63, 37]), vec![65, 35]);

    let prev = vec![("ISP1".to_string(), 75), ("ISP2".to_string(), 25)];
    let small_shift = vec![("ISP1".to_string(), 70), ("ISP2".to_string(), 30)];
    let big_shift = vec![("ISP1".to_string(), 85), ("ISP2".to_string(), 15)];
    assert!(!should_commit_auto_weights(&prev, &big_shift, Duration::from_secs(12), 10, Duration::from_secs(30)));
    assert!(!should_commit_auto_weights(&prev, &small_shift, Duration::from_secs(45), 10, Duration::from_secs(30)));
    assert!(should_commit_auto_weights(&prev, &big_shift, Duration::from_secs(31), 10, Duration::from_secs(30)));
    let failover = vec![("ISP1".to_string(), 100)];
    assert!(should_commit_auto_weights(&prev, &failover, Duration::from_secs(1), 10, Duration::from_secs(30)));
}

#[test]
fn regression_busybox_ip_omits_ecmp_table_and_uses_connmark_statistic() {
    use super::routing::check_ip_version_supports_ecmp;

    assert!(!check_ip_version_supports_ecmp("BusyBox v1.37.0 (2025-01-01) multi-call binary."));
    assert!(check_ip_version_supports_ecmp("ip utility, iproute2-6.11.0"));

    let plan = build_routing_plan_full(
        vec![
            ActiveWanRoute { wan: test_wan("ISP1", "cdc_br0", 0), weight: 75 },
            ActiveWanRoute { wan: test_wan("ISP2", "cdc_br1", 1), weight: 25 },
        ],
        vec!["192.168.2.0/24".into()],
        vec![],
        vec![],
        true,
        true,
        vec![1001],
    )
    .with_ecmp_supported(false);

    let cmds = build_iptables_mangle_commands(&plan);
    let joined: Vec<String> = cmds.iter().map(|c| c.join(" ")).collect();
    assert!(
        !joined.iter().any(|l| l.contains("0x90000000")),
        "BusyBox fallback must not emit LAN_DIRECT_MARK 0x90000000: {joined:?}"
    );
    assert!(
        joined.iter().any(|l| l.contains("XKEEN_MULTIWAN_OUT") && l.contains("--mode random")),
        "BusyBox fallback must use xt_statistic random balancing in OUTPUT: {joined:?}"
    );

    let integrity = check_routing_integrity(
        &plan,
        true,
        true,
        true,
        true,
        "60:\tfrom all fwmark 0x10000000/0xf0000000 lookup 181\n61:\tfrom all fwmark 0x20000000/0xf0000000 lookup 182\n",
        "default via 192.168.10.1 dev cdc_br0 table 181\ndefault via 192.168.11.1 dev cdc_br1 table 182\n",
    );
    assert!(!integrity.missing_ecmp, "missing_ecmp must be false when ecmp_supported is false");
    assert!(integrity.missing_wan_slots.is_empty());
}

#[test]
fn zapret_fwmark_is_disjoint_from_multiwan_mask() {
    assert_eq!(crate::system::FWMARK_ZAPRET & MULTIWAN_MARK_MASK, 0);
    assert_eq!(MULTIWAN_MARK_MASK, crate::system::FWMARK_MULTIWAN_MASK);
}

#[test]
fn test_aud15_aud31_ipset_swap_flock_and_positive_lan_match() {
    let cmds = crate::multiwan::routing::build_ipset_swap_commands(
        "mw_single",
        &["1.1.1.1".to_string(), "1.1.1.1".to_string(), "8.8.8.8".to_string()],
    );
    let joined: Vec<String> = cmds.iter().map(|c| c.join(" ")).collect();
    assert!(joined.iter().any(|c| c == "swap mw_single_tmp mw_single"));
    assert!(joined.iter().any(|c| c == "destroy mw_single_tmp"));

    let hook = crate::multiwan::routing::format_ndm_hook_script(1001);
    assert!(hook.contains("command -v flock"), "NDM hook must guard flock with command -v: {hook}");
    assert!(hook.contains("flock -w 10"), "NDM hook must use flock -w 10: {hook}");
    assert!(hook.contains("mkdir \"$_nf_lockd\""), "NDM hook must have POSIX mkdir fallback: {hook}");
    assert!(hook.contains("trap 'rmdir /tmp/xkeen-netfilter.lock.d"), "NDM hook must clean up mkdir lock on EXIT: {hook}");

    let (_wans, lan_cidrs) = assemble_discovered_wans(
        None,
        None,
        "2: br0: <UP>\n    inet 192.168.1.1/24 brd 192.168.1.255 scope global br0\n3: eth3: <UP>\n    inet 10.0.0.2/24 scope global eth3\n",
        "default via 10.0.0.1 dev eth3 table 16390\n",
    );
    let routes = vec![ActiveWanRoute {
        wan: _wans[0].clone(),
        weight: 100,
    }];
    let plan = build_routing_plan(routes, lan_cidrs, vec![], true);
    let mangle: Vec<String> = build_iptables_mangle_commands(&plan)
        .into_iter()
        .map(|a| a.join(" "))
        .collect();
    assert!(
        !mangle.iter().any(|l| l.contains(CHAIN_PRE) && l.contains("! -i br+")),
        "XKEEN_MULTIWAN_PRE must not use negative ! -i br+"
    );
    for lan_if in ["br+", "Bridge+", "ra+"] {
        assert!(
            mangle.iter().any(|l| l.contains(CHAIN_PRE) && l.contains(&format!("-i {lan_if}")) && l.contains("-j MARK")),
            "XKEEN_MULTIWAN_PRE must positively match -i {lan_if}"
        );
    }
}

#[test]
fn test_aud25_clamp_auto_workers_respects_tcp_cap_and_workers_per_group() {
    let mut vk = crate::config::VkTurnConfig {
        auth_mode: "manual".to_string(),
        turn_transport: "udp".to_string(),
        links: vec!["https://vk.com/call/join/abc".to_string()],
        ..Default::default()
    };
    assert_eq!(crate::multiwan::clamp_auto_workers_for_vkturn(50, &vk), 10);

    vk.links = vec![
        "https://vk.com/call/join/abc".to_string(),
        "https://vk.com/call/join/def".to_string(),
    ];
    assert_eq!(crate::multiwan::clamp_auto_workers_for_vkturn(50, &vk), 20);

    vk.turn_transport = "tcp".to_string();
    assert_eq!(crate::multiwan::clamp_auto_workers_for_vkturn(50, &vk), 10);

    // OAuth-режим без links: должен учитывать число созданных звонков (1 группа при streams=0 -> cap 10)
    let mut oauth_vk = crate::config::VkTurnConfig {
        auth_mode: "oauth".to_string(),
        vk_token: Some("vk1.a.test".to_string()),
        turn_transport: "auto".to_string(),
        ..Default::default()
    };
    assert_eq!(
        crate::multiwan::clamp_auto_workers_for_vkturn_with_transport(50, &oauth_vk, "udp"),
        10
    );

    // Фактический active_transport="tcp" режет до 10 даже при turn_transport="auto"
    oauth_vk.streams = 30;
    assert_eq!(
        crate::multiwan::clamp_auto_workers_for_vkturn_with_transport(50, &oauth_vk, "tcp"),
        10
    );
}

#[tokio::test]
async fn test_tls_canary_probe_detects_server_hello_vs_captive_rst_and_http302() {
    use crate::multiwan::health::{
        WanProbeFailure, build_tls_client_hello, classify_tls_probe_response, probe_tls_stream,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    let hello = build_tls_client_hello("vk.com");
    assert!(hello.len() > 40);
    assert_eq!(&hello[0..3], &[0x16, 0x03, 0x01]);
    assert_eq!(hello[5], 0x01); // ClientHello
    assert!(hello.windows(6).any(|w| w == b"vk.com"));
    // Анти-регрессия: не анонсировать TLS 1.3 supported_versions (0x002b) без key_share,
    // иначе строгие TLS 1.3-серверы (vk.com, ya.ru) отвечают Alert(handshake_failure 0x28).
    assert!(
        !hello.windows(5).any(|w| w == [0x00, 0x2b, 0x00, 0x05, 0x04]),
        "ClientHello must not advertise TLS 1.3 supported_versions without key_share"
    );

    assert_eq!(
        classify_tls_probe_response(&[0x16, 0x03, 0x03, 0x00, 0x35, 0x02]),
        Ok(())
    );
    assert_eq!(
        classify_tls_probe_response(b"HTTP/1.1 302 Found\r\nLocation: http://internet-block.t2.ru/?p=NCDEF\r\n\r\n"),
        Err(WanProbeFailure::CaptiveOrTlsReset)
    );
    assert_eq!(
        classify_tls_probe_response(&[0x15, 0x03, 0x03, 0x00, 0x02, 0x02, 0x28]),
        Err(WanProbeFailure::CaptiveOrTlsReset)
    );

    // 1. Валидный TLS ServerHello -> Ok(rtt)
    let ok_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ok_addr = ok_listener.local_addr().unwrap();
    tokio::spawn(async move {
        if let Ok((mut s, _)) = ok_listener.accept().await {
            let mut buf = [0u8; 512];
            let _ = s.read(&mut buf).await;
            let _ = s.write_all(&[0x16, 0x03, 0x03, 0x00, 0x05, 0x02, 0x00, 0x00, 0x01, 0x00]).await;
        }
    });
    let mut client = TcpStream::connect(ok_addr).await.unwrap();
    let res = probe_tls_stream(&mut client, "vk.com", Duration::from_secs(2)).await;
    assert!(res.is_ok(), "Expected valid TLS ServerHello to pass, got {res:?}");

    // 2. Мгновенный обрыв (EOF/RST как у заглушки T2) -> CaptiveOrTlsReset
    let rst_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let rst_addr = rst_listener.local_addr().unwrap();
    tokio::spawn(async move {
        if let Ok((mut s, _)) = rst_listener.accept().await {
            let mut buf = [0u8; 512];
            let _ = s.read(&mut buf).await;
            drop(s);
        }
    });
    let mut client2 = TcpStream::connect(rst_addr).await.unwrap();
    let res2 = probe_tls_stream(&mut client2, "vk.com", Duration::from_secs(2)).await;
    assert_eq!(res2, Err(WanProbeFailure::CaptiveOrTlsReset));

    // 3. Captive Portal HTTP 302 -> CaptiveOrTlsReset
    let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let http_addr = http_listener.local_addr().unwrap();
    tokio::spawn(async move {
        if let Ok((mut s, _)) = http_listener.accept().await {
            let mut buf = [0u8; 512];
            let _ = s.read(&mut buf).await;
            let _ = s
                .write_all(b"HTTP/1.1 302 Found\r\nLocation: http://internet-block.t2.ru/?p=NCDEF\r\n\r\n")
                .await;
        }
    });
    let mut client3 = TcpStream::connect(http_addr).await.unwrap();
    let res3 = probe_tls_stream(&mut client3, "vk.com", Duration::from_secs(2)).await;
    assert_eq!(res3, Err(WanProbeFailure::CaptiveOrTlsReset));
}

#[test]
fn test_manual_probe_force_immediate_marks_captive_offline_on_first_hit() {
    use crate::multiwan::health::{ChannelHealthEntry, WanChannelState, WanProbeFailure, WanProbeOutcome};

    let mut entry = ChannelHealthEntry::default();
    let t0 = Instant::now();
    let fail = WanProbeOutcome {
        ok: false,
        rtt_ms: None,
        loss_pct: 100,
        reason: Some(WanProbeFailure::CaptiveOrTlsReset),
    };
    // Ручной test-probe должен мгновенно переводить канал в Offline с причиной captive_or_tls_reset
    entry.record_probe_outcome_detailed(&fail, t0, true);
    assert_eq!(entry.state, WanChannelState::Offline);
    assert_eq!(entry.probe_reason.as_deref(), Some("captive_or_tls_reset"));

    // После оплаты связи повторный test-probe мгновенно возвращает Online и очищает причину
    let ok = WanProbeOutcome {
        ok: true,
        rtt_ms: Some(42),
        loss_pct: 0,
        reason: None,
    };
    entry.record_probe_outcome_detailed(&ok, t0 + Duration::from_secs(5), true);
    assert_eq!(entry.state, WanChannelState::Online);
    assert_eq!(entry.probe_reason, None);
    assert_eq!(entry.rtt_ms, Some(42));
}

#[test]
fn test_vk_zero_stream_guard_excludes_udp_blocked_wan_only_from_vk() {
    use crate::multiwan::{VkZeroStreamGuard, format_wan_marks_spec, renormalize_routes_for_vk};
    use std::collections::BTreeMap;

    let mut guard = VkZeroStreamGuard::default();
    let t0 = Instant::now();
    let wans = vec![
        ("UsbQmi0".to_string(), 0x1000_0000u32),
        ("CdcEthernet0".to_string(), 0x2000_0000u32),
    ];

    let mut streams = BTreeMap::new();
    streams.insert("0x10000000".to_string(), 30);
    streams.insert("0x20000000".to_string(), 0);

    // До 30с канал ещё не исключается
    assert!(guard.evaluate(&wans, true, &streams, t0).is_empty());
    assert!(guard.evaluate(&wans, true, &streams, t0 + Duration::from_secs(20)).is_empty());

    // После 30с при 0 потоков CdcEthernet0 исключается только из wan_marks_spec
    let excluded = guard.evaluate(&wans, true, &streams, t0 + Duration::from_secs(31));
    assert!(excluded.contains("CdcEthernet0"));
    assert!(!excluded.contains("UsbQmi0"));

    let mut w1 = test_wan("UsbQmi0", "cdc_br0", 0);
    w1.ipv4 = "192.168.8.139".to_string();
    w1.gateway = "192.168.8.1".to_string();
    let mut w2 = test_wan("CdcEthernet0", "cdc_br1", 1);
    w2.ipv4 = "192.168.9.100".to_string();
    w2.gateway = "192.168.9.1".to_string();
    let routes = vec![
        ActiveWanRoute { wan: w1, weight: 70 },
        ActiveWanRoute { wan: w2, weight: 30 },
    ];
    let vk_routes = renormalize_routes_for_vk(&routes, &excluded);
    assert_eq!(format_wan_marks_spec(&vk_routes), "0x10000000:100@192.168.8.139");
    // Direct-маршруты (исходный вектор) не затронуты
    assert_eq!(routes.len(), 2);

    // По истечении 120с кулдауна канал возвращается в пул для перепроверки
    let after_cooldown = guard.evaluate(&wans, true, &streams, t0 + Duration::from_secs(155));
    assert!(after_cooldown.is_empty());

    // Инвариант: если у обоих WAN 0 потоков, никого не исключаем
    let mut all_zero = BTreeMap::new();
    all_zero.insert("0x10000000".to_string(), 0);
    all_zero.insert("0x20000000".to_string(), 0);
    guard.reset();
    assert!(guard.evaluate(&wans, true, &all_zero, t0).is_empty());
    assert!(guard.evaluate(&wans, true, &all_zero, t0 + Duration::from_secs(60)).is_empty());
}

#[test]
fn test_secondary_wan_source_ip_pinned_in_mangle_out_without_breaking_primary() {
    use crate::multiwan::routing::CHAIN_OUT;
    let mut w1 = test_wan("UsbQmi0", "cdc_br0", 0);
    w1.ipv4 = "192.168.8.139".to_string();
    w1.gateway = "192.168.8.1".to_string();
    let mut w2 = test_wan("CdcEthernet0", "cdc_br1", 1);
    w2.ipv4 = "192.168.9.100".to_string();
    w2.gateway = "192.168.9.1".to_string();
    let routes = vec![
        ActiveWanRoute { wan: w1, weight: 70 },
        ActiveWanRoute { wan: w2, weight: 30 },
    ];
    let plan = build_routing_plan(routes, vec!["192.168.2.0/24".into()], vec![], true);
    let mangle: Vec<String> = build_iptables_mangle_commands(&plan)
        .into_iter()
        .map(|a| a.join(" "))
        .collect();

    assert!(
        mangle.iter().any(|l| l.contains(CHAIN_OUT)
            && l.contains("-s 192.168.9.100/32")
            && l.contains("--set-xmark 0x20000000/0xf0000000")),
        "Secondary WAN source IP must be marked with its fwmark in XKEEN_MULTIWAN_OUT"
    );
    assert!(
        mangle.iter().any(|l| l.contains(CHAIN_OUT)
            && l.contains("-s 192.168.9.100/32")
            && l.contains("-j RETURN")),
        "Secondary WAN source IP must RETURN in XKEEN_MULTIWAN_OUT"
    );
    assert!(
        !mangle.iter().any(|l| l.contains(CHAIN_OUT) && l.contains("-s 192.168.8.139/32")),
        "Primary WAN source IP must NOT be pinned in XKEEN_MULTIWAN_OUT so unbound local sockets stay balanced"
    );
}

#[test]
fn test_routing_source_pinning_skips_main_default_even_with_lower_weight() {
    use crate::multiwan::routing::{CHAIN_OUT, parse_main_default_iface};

    let main_out = "default via 192.168.8.1 dev cdc_br0  metric 1000 \n192.168.2.0/24 dev br0 proto kernel scope link src 192.168.2.1\n";
    assert_eq!(parse_main_default_iface(main_out).as_deref(), Some("cdc_br0"));
    assert_eq!(parse_main_default_iface("192.168.2.0/24 dev br0\n"), None);

    let mut w1 = test_wan("CdcEthernet0", "cdc_br0", 0);
    w1.ipv4 = "192.168.8.139".to_string();
    w1.gateway = "192.168.8.1".to_string();
    let mut w2 = test_wan("CdcEthernet1", "cdc_br1", 1);
    w2.ipv4 = "192.168.9.100".to_string();
    w2.gateway = "192.168.9.1".to_string();
    // cdc_br0 имеет МЕНЬШИЙ вес (35), но является default в таблице main
    let routes = vec![
        ActiveWanRoute { wan: w1, weight: 35 },
        ActiveWanRoute { wan: w2, weight: 65 },
    ];
    let plan = build_routing_plan(routes, vec!["192.168.2.0/24".into()], vec![], true)
        .with_main_default_iface(Some("cdc_br0".to_string()));
    let mangle: Vec<String> = build_iptables_mangle_commands(&plan)
        .into_iter()
        .map(|a| a.join(" "))
        .collect();

    assert!(
        !mangle.iter().any(|l| l.contains(CHAIN_OUT) && l.contains("-s 192.168.8.139/32")),
        "Main-table default WAN (cdc_br0) must NEVER be source-pinned even when secondary WAN has higher weight"
    );
    assert!(
        mangle.iter().any(|l| l.contains(CHAIN_OUT)
            && l.contains("-s 192.168.9.100/32")
            && l.contains("--set-xmark 0x20000000/0xf0000000")),
        "Non-default WAN (cdc_br1) must still be source-pinned for bind(secondary_ip) sockets"
    );
}

#[test]
fn test_routing_nat_chain_and_integrity_detect_missing_masquerade() {
    use crate::multiwan::routing::{
        CHAIN_NAT, IptablesIntegrityFlags, build_iptables_nat_commands,
        check_routing_integrity_full,
    };

    let mut w1 = test_wan("CdcEthernet0", "cdc_br0", 0);
    w1.ipv4 = "192.168.8.139".to_string();
    w1.gateway = "192.168.8.1".to_string();
    let mut w2 = test_wan("CdcEthernet1", "cdc_br1", 1);
    w2.ipv4 = "192.168.9.100".to_string();
    w2.gateway = "192.168.9.1".to_string();
    let plan = build_routing_plan(
        vec![
            ActiveWanRoute { wan: w1, weight: 35 },
            ActiveWanRoute { wan: w2, weight: 65 },
        ],
        vec!["192.168.2.0/24".into()],
        vec![],
        true,
    );

    let nat_cmds: Vec<String> = build_iptables_nat_commands(&plan)
        .into_iter()
        .map(|a| a.join(" "))
        .collect();
    assert!(nat_cmds.iter().any(|l| l == &format!("-t nat -N {CHAIN_NAT}")));
    assert!(nat_cmds.iter().any(|l| l == &format!("-t nat -F {CHAIN_NAT}")));
    assert!(nat_cmds.iter().any(|l| l == &format!("-t nat -A {CHAIN_NAT} -o cdc_br0 -j MASQUERADE")));
    assert!(nat_cmds.iter().any(|l| l == &format!("-t nat -A {CHAIN_NAT} -o cdc_br1 -j MASQUERADE")));

    let ok_rules = "60: from all fwmark 0x10000000/0xf0000000 lookup 181\n61: from all fwmark 0x20000000/0xf0000000 lookup 182\n68: from all fwmark 0x90000000/0xf0000000 lookup 189\n";
    let ok_routes = "default via 192.168.8.1 dev cdc_br0 table 181\ndefault via 192.168.9.1 dev cdc_br1 table 182\ndefault table 189\n";

    let missing_nat_jump = check_routing_integrity_full(
        &plan,
        IptablesIntegrityFlags {
            nat_jump_ok: false,
            ..IptablesIntegrityFlags::ALL_OK
        },
        ok_rules,
        ok_routes,
    );
    assert!(!missing_nat_jump.is_intact(), "Missing nat POSTROUTING jump must mark integrity broken");
    assert!(!missing_nat_jump.nat_jump_ok);

    let missing_nat_chain = check_routing_integrity_full(
        &plan,
        IptablesIntegrityFlags {
            nat_chain_ok: false,
            ..IptablesIntegrityFlags::ALL_OK
        },
        ok_rules,
        ok_routes,
    );
    assert!(!missing_nat_chain.is_intact(), "Missing XKEEN_MULTIWAN_NAT chain must mark integrity broken");
    assert!(!missing_nat_chain.nat_chain_ok);
}

#[test]
fn test_routing_output_uses_xt_statistic_even_when_ecmp_supported() {
    use crate::multiwan::routing::{CHAIN_OUT, LAN_DIRECT_MARK, mark_hex};

    let plan = build_routing_plan(
        vec![
            ActiveWanRoute { wan: test_wan("CdcEthernet0", "cdc_br0", 0), weight: 35 },
            ActiveWanRoute { wan: test_wan("CdcEthernet1", "cdc_br1", 1), weight: 65 },
        ],
        vec!["192.168.2.0/24".into()],
        vec![],
        true,
    )
    .with_ecmp_supported(true);

    let mangle: Vec<String> = build_iptables_mangle_commands(&plan)
        .into_iter()
        .map(|a| a.join(" "))
        .collect();
    let out_lines: Vec<&String> = mangle.iter().filter(|l| l.contains(CHAIN_OUT)).collect();
    assert!(
        out_lines.iter().any(|l| l.contains("--mode random --probability 0.3500") && l.contains("0x10000000/0xf0000000")),
        "XKEEN_MULTIWAN_OUT must use xt_statistic 0.3500 for 35/65 weights: {out_lines:?}"
    );
    assert!(
        !out_lines.iter().any(|l| l.contains(&mark_hex(LAN_DIRECT_MARK))),
        "XKEEN_MULTIWAN_OUT must NOT route OUTPUT flows to L3-only ECMP LAN_DIRECT_MARK when xt_statistic is available"
    );
}

#[test]
fn test_autotune_parse_wan_bench_json_and_script_invariants() {
    use crate::multiwan::autotune::{WAN_BENCH_SCRIPT, parse_wan_bench_json};

    assert!(WAN_BENCH_SCRIPT.starts_with("#!/bin/sh"));
    assert!(WAN_BENCH_SCRIPT.contains("trap cleanup EXIT INT TERM"));
    assert!(WAN_BENCH_SCRIPT.contains("/sys/class/net/"));

    let raw = "some warning line\n{\"duration_s\":10,\"iface\":\"csq0\",\"url\":\"https://cachefly.cachefly.net/100mb.test\",\"target_mbps\":71.86,\"wan_sum_mbps\":83.81,\"wan_mbps\":{\"cdc_br0\":27.88,\"cdc_br1\":55.93},\"cpu_avg_pct\":98.0,\"cpu_max_core_pct\":98.4,\"rx_drops\":0,\"tx_drops\":12}\n";
    let parsed = parse_wan_bench_json(raw).expect("must parse valid JSON line");
    assert_eq!(parsed.duration_s, 10);
    assert_eq!(parsed.iface, "csq0");
    assert!((parsed.target_mbps - 71.86).abs() < 0.01);
    assert!((parsed.wan_sum_mbps - 83.81).abs() < 0.01);
    assert_eq!(parsed.wan_mbps.get("cdc_br0").copied(), Some(27.88));
    assert_eq!(parsed.wan_mbps.get("cdc_br1").copied(), Some(55.93));
    assert!((parsed.cpu_max_core_pct - 98.4).abs() < 0.01);
    assert_eq!(parsed.tx_drops, 12);

    assert!(parse_wan_bench_json("not json").is_err());
}

#[test]
fn test_autotune_compute_optimal_weights_normalizes_to_100() {
    use crate::multiwan::autotune::{WanBenchResult, compute_optimal_weights};

    let samples = vec![
        WanBenchResult {
            rci_id: "CdcEthernet0".into(),
            name: "Modem 1".into(),
            linux_iface: "cdc_br0".into(),
            max_mbps: 30.0,
            cpu_max_core_pct: 40.0,
            recommended_weight: 0,
        },
        WanBenchResult {
            rci_id: "CdcEthernet1".into(),
            name: "Modem 2".into(),
            linux_iface: "cdc_br1".into(),
            max_mbps: 70.0,
            cpu_max_core_pct: 60.0,
            recommended_weight: 0,
        },
    ];
    let weights = compute_optimal_weights(&samples);
    assert_eq!(weights, vec![("CdcEthernet0".into(), 30), ("CdcEthernet1".into(), 70)]);
    assert_eq!(weights.iter().map(|(_, w)| *w as u32).sum::<u32>(), 100);

    // 3 канала с неровным делением: сумма всегда строго 100
    let three = vec![
        WanBenchResult {
            rci_id: "w1".into(),
            name: "W1".into(),
            linux_iface: "eth0".into(),
            max_mbps: 10.0,
            cpu_max_core_pct: 20.0,
            recommended_weight: 0,
        },
        WanBenchResult {
            rci_id: "w2".into(),
            name: "W2".into(),
            linux_iface: "eth1".into(),
            max_mbps: 10.0,
            cpu_max_core_pct: 20.0,
            recommended_weight: 0,
        },
        WanBenchResult {
            rci_id: "w3".into(),
            name: "W3".into(),
            linux_iface: "eth2".into(),
            max_mbps: 10.0,
            cpu_max_core_pct: 20.0,
            recommended_weight: 0,
        },
    ];
    let w3 = compute_optimal_weights(&three);
    assert_eq!(w3.iter().map(|(_, w)| *w as u32).sum::<u32>(), 100);
}

#[test]
fn test_autotune_vk_ladder_continues_while_headroom_and_stops_on_cpu_or_plateau() {
    use crate::multiwan::autotune::{
        VkStepBenchResult, select_best_vk_step_index, should_continue_vk_ladder,
    };

    let make_step = |links: usize, streams: u8, mbps: f64, cpu: f64| VkStepBenchResult {
        label: format!("{links}x{streams}"),
        links_count: links,
        streams,
        extra_threads: streams >= 80,
        allow_hash_redistribution: false,
        connected_streams: streams as u32,
        csq0_mbps: mbps,
        wan_sum_mbps: mbps * 1.15,
        per_wan_mbps: std::collections::BTreeMap::new(),
        cpu_avg_pct: cpu - 1.0,
        cpu_max_core_pct: cpu,
        rx_drops: 0,
        tx_drops: 0,
        is_baseline: links == 1,
        is_best: false,
    };

    // Есть запас CPU (72%) и сильный прирост (22 -> 67): продолжаем увеличивать звонки и потоки
    let step2 = make_step(2, 40, 67.0, 72.0);
    assert!(should_continue_vk_ladder(22.0, &step2));

    // CPU упёрся в потолок (96% >= 88%): останавливаем лестницу даже при приросте
    let step3_cpu_full = make_step(3, 60, 72.0, 96.0);
    assert!(!should_continue_vk_ladder(67.0, &step3_cpu_full));

    // CPU свободен (65%), но прирост < 5% (70 -> 71): плато канала, останавливаемся
    let step3_plateau = make_step(3, 60, 71.0, 65.0);
    assert!(!should_continue_vk_ladder(70.0, &step3_plateau));

    // Выбор лучшей ступени: 3x60 (71.86) выигрывает у 1x40 (21.89) и 4x80 (68.58)
    let steps = vec![
        make_step(1, 40, 21.89, 71.0),
        make_step(2, 40, 67.76, 96.4),
        make_step(3, 60, 71.86, 98.4),
        make_step(4, 80, 68.58, 98.3),
    ];
    assert_eq!(select_best_vk_step_index(&steps), Some(2));
}

#[test]
fn regression_section7_empty_gateway_wan_builds_scope_link_plan() {
    let w_modem = DiscoveredWan {
        rci_id: "UsbLte0".into(),
        name: "LTE Modem".into(),
        kind: WanKind::Modem,
        linux_iface: "lte_br0".into(),
        ipv4: "10.64.12.34".into(),
        gateway: String::new(), // P2P /32 modem interface has no gateway IP
        keenetic_table: None,
        slot: 0,
        table_id: 180,
        fwmark: 0x0100_0000,
    };
    let w_isp = DiscoveredWan {
        rci_id: "GigabitEthernet1".into(),
        name: "Fiber".into(),
        kind: WanKind::Ethernet,
        linux_iface: "eth3".into(),
        ipv4: "192.168.100.5".into(),
        gateway: "192.168.100.1".into(),
        keenetic_table: None,
        slot: 1,
        table_id: 181,
        fwmark: 0x0200_0000,
    };

    let cmds = crate::multiwan::routing::build_wan_table_route_cmds(&w_modem);
    assert_eq!(cmds.len(), 1);
    assert!(cmds[0].contains(&"scope".to_string()) && cmds[0].contains(&"link".to_string()));
    assert!(!cmds[0].contains(&"via".to_string()));

    let plan = crate::multiwan::routing::build_routing_plan_full(
        vec![
            crate::multiwan::routing::ActiveWanRoute { wan: w_modem.clone(), weight: 60 },
            crate::multiwan::routing::ActiveWanRoute { wan: w_isp.clone(), weight: 40 },
        ],
        vec![],
        vec![],
        vec![],
        true,
        true,
        vec![],
    );
    assert_eq!(plan.active_wans.len(), 2, "empty-gateway /32 LTE WAN must NOT be dropped from ECMP plan");

    let ecmp_args = crate::multiwan::routing::build_ecmp_route_args(&plan.active_wans);
    let ecmp_joined = ecmp_args.join(" ");
    assert!(ecmp_joined.contains("nexthop dev lte_br0 weight"), "ECMP must omit 'via' for empty-gateway iface: {ecmp_joined}");
    assert!(ecmp_joined.contains("nexthop via 192.168.100.1 dev eth3 weight"), "ECMP must keep 'via <gw>' for normal gateway: {ecmp_joined}");
}
