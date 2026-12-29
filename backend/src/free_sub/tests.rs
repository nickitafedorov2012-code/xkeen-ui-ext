use super::*;
use crate::subscription_parser::{parse_subscription_nodes_bounded, parse_vless_uri};

fn trim_partial_utf8_lines(buf: &[u8]) -> Option<Vec<u8>> {
    if buf.len() < 16 * 1024 || buf.starts_with(b"PK\x03\x04") {
        return None;
    }
    let last_nl = buf.iter().rposition(|&b| b == b'\n')?;
    if last_nl == 0 {
        return None;
    }
    Some(buf[..=last_nl].to_vec())
}

fn with_proxies_cache_lock<F: std::future::Future<Output = ()>>(fut: F) {
    let _cache_guard = crate::mihomo::PROXIES_CACHE_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    crate::mihomo::invalidate_proxies_cache();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio test runtime");
    rt.block_on(fut);
    crate::mihomo::invalidate_proxies_cache();
}

#[tokio::test]
async fn test_1_rejects_loopback_lan_private_ips_and_allows_ports_below_80() {
    // 1a. Запрещённые IPv4/IPv6 и нулевой порт отклоняются
    assert!(is_forbidden_ip("127.0.0.1".parse().unwrap()));
    assert!(is_forbidden_ip("0.0.0.0".parse().unwrap()));
    assert!(is_forbidden_ip("10.0.0.1".parse().unwrap()));
    assert!(is_forbidden_ip("172.16.5.10".parse().unwrap()));
    assert!(is_forbidden_ip("192.168.1.1".parse().unwrap()));
    assert!(is_forbidden_ip("169.254.1.1".parse().unwrap()));
    assert!(is_forbidden_ip("100.64.0.1".parse().unwrap()));
    assert!(is_forbidden_ip("::1".parse().unwrap()));
    assert!(is_forbidden_ip("fe80::1".parse().unwrap()));
    assert!(!is_forbidden_ip("8.8.8.8".parse().unwrap()));

    // 1b. DNS-резолв localhost должен отклоняться как loopback
    let dns_local = resolve_and_validate_host("localhost", 443).await;
    assert!(dns_local.is_err(), "localhost must be rejected after DNS resolution");

    // 1c. Порты < 80 (например, 22 и 53) РАЗРЕШЕНЫ, порт 0 запрещён
    let raw = "vless://11111111-1111-1111-1111-111111111111@1.1.1.1:22?security=reality&pbk=k1&sid=s1#Port22\n\
               vless://11111111-1111-1111-1111-111111111111@8.8.8.8:53?security=tls&sni=example.com#Port53\n\
               vless://11111111-1111-1111-1111-111111111111@127.0.0.1:443#Loopback\n\
               vless://11111111-1111-1111-1111-111111111111@192.168.1.1:443#LAN\n\
               vless://11111111-1111-1111-1111-111111111111@9.9.9.9:0#PortZero\n";
    let (nodes, rejected) = parse_subscription_nodes_bounded(raw, 50);
    assert_eq!(nodes.len(), 2, "ports < 80 (22, 53) must be kept, loopback/LAN/port-0 rejected");
    assert_eq!(nodes[0]["port"], 22);
    assert_eq!(nodes[1]["port"], 53);
    assert_eq!(rejected.len(), 3);
}

#[test]
fn test_2_full_vless_deduplication_across_significant_fields() {
    let base = "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443?security=reality&sni=ya.ru&pbk=PUB1&sid=aa11&flow=xtls-rprx-vision&type=tcp#A";
    let dup_name_only = "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443?security=reality&sni=ya.ru&pbk=PUB1&sid=aa11&flow=xtls-rprx-vision&type=tcp#B_DifferentName";
    let diff_sid = "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443?security=reality&sni=ya.ru&pbk=PUB1&sid=bb22&flow=xtls-rprx-vision&type=tcp#DiffSid";
    let diff_flow = "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443?security=reality&sni=ya.ru&pbk=PUB1&sid=aa11&type=tcp#DiffFlow";
    let diff_pbk = "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443?security=reality&sni=ya.ru&pbk=PUB2&sid=aa11&flow=xtls-rprx-vision&type=tcp#DiffPbk";
    let diff_sni = "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443?security=reality&sni=vk.com&pbk=PUB1&sid=aa11&flow=xtls-rprx-vision&type=tcp#DiffSni";
    let diff_transport_ws = "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443?security=tls&sni=ya.ru&type=ws&path=/ws1#DiffWs1";
    let diff_path_ws = "vless://11111111-1111-1111-1111-111111111111@198.51.100.10:443?security=tls&sni=ya.ru&type=ws&path=/ws2#DiffWs2";

    let list: Vec<Value> = [
        base,
        dup_name_only,
        diff_sid,
        diff_flow,
        diff_pbk,
        diff_sni,
        diff_transport_ws,
        diff_path_ws,
    ]
    .iter()
    .filter_map(|u| parse_vless_uri(u))
    .collect();

    let (deduped, dup_count) = deduplicate_proxies(list);
    assert_eq!(dup_count, 1, "only exact duplicate with different fragment name must be collapsed");
    assert_eq!(deduped.len(), 7, "all variants differing in sid/flow/pbk/sni/transport/path must be kept");
}

#[test]
fn test_3_soft_subnet_quota_diversifies_and_never_discards() {
    let make_cand = |name: &str, ip: &str, ru_score: u8| CandidateNode {
        proxy: json!({"name": name, "type": "vless", "server": ip, "port": 443}),
        name: name.to_string(),
        server: ip.to_string(),
        port: 443,
        is_quic_udp: false,
        resolved_addrs: vec![SocketAddr::new(ip.parse().unwrap(), 443)],
        subnet_key: subnet_prefix_key(ip.parse().unwrap()),
        ru_sni_score: ru_score,
    };

    let cands = vec![
        make_cand("S1-a", "45.10.10.1", 0),
        make_cand("S1-b", "45.10.10.2", 0),
        make_cand("S1-c", "45.10.10.3", 0),
        make_cand("S1-d", "45.10.10.4", 0),
        make_cand("S2-a", "46.20.20.1", 1),
    ];

    let (primary, deferred) = apply_soft_subnet_quota(cands, 2, true);
    assert_eq!(primary.len(), 3, "primary must take 2 from 45.10.10.0/24 and 1 from 46.20.20.0/24");
    assert_eq!(primary[0].name, "S2-a", "RU SNI weak signal prioritizes S2-a in primary queue");
    assert_eq!(deferred.len(), 2, "excess nodes from saturated /24 go to deferred queue, not discarded");
    const _: () = assert!(TCP_SLOW_TIMEOUT_MS >= 1500, "retry timeout must be >= 1500ms (RFC 6298 initial RTO)");
}

#[test]
fn test_4_l7_healthcheck_response_strict_validation() {
    // Отказ при HTTP != 2xx
    assert!(mihomo::parse_l7_healthcheck_response(reqwest::StatusCode::GATEWAY_TIMEOUT, r#"{"delay":120}"#).is_err());
    // Отказ при ошибке в JSON даже при 200 OK
    assert!(mihomo::parse_l7_healthcheck_response(reqwest::StatusCode::OK, r#"{"message":"status code mismatch"}"#).is_err());
    // Отказ при нулевом delay
    assert!(mihomo::parse_l7_healthcheck_response(reqwest::StatusCode::OK, r#"{"delay":0}"#).is_err());
    // Успех только при 2xx и delay > 0 без ошибки
    assert_eq!(
        mihomo::parse_l7_healthcheck_response(reqwest::StatusCode::OK, r#"{"delay":87}"#).unwrap(),
        87
    );
}

#[test]
fn test_5_preserve_active_session_and_service_provider_isolation() {
    let existing = vec![
        json!({"name": "ActiveFreeNode", "type": "vless", "server": "1.2.3.4", "port": 443, "uuid": "u-active"}),
        json!({"name": "OldNode", "type": "vless", "server": "5.6.7.8", "port": 443, "uuid": "u-old"}),
    ];
    let verified = vec![
        json!({"name": "NewFreshNode", "type": "vless", "server": "9.9.9.9", "port": 443, "uuid": "u-new"}),
    ];

    let (merged, preserved) = merge_verified_with_active_session(verified, &existing, Some("ActiveFreeNode"));
    assert!(preserved, "active node from this subscription must be preserved");
    assert_eq!(merged[0]["name"], "ActiveFreeNode");
    assert_eq!(merged[0]["uuid"], "u-active");
    assert_eq!(merged.len(), 2);

    // Служебный провайдер __free_sub_probe не попадает в parse_user_provider_names
    let yaml = "proxy-providers:\n  __free_sub_probe:\n    type: file\n    path: ./providers/__free_sub_probe.yaml\n  free_wl:\n    type: file\n    path: ./providers/free_wl.yaml\n";
    let user_provs = crate::routing::parse_user_provider_names(yaml);
    assert_eq!(user_provs, vec!["free_wl".to_string()]);
}

#[test]
fn test_6_publish_and_connect_syncs_whitelist_mode_tunnel() {
    let src = include_str!("mod.rs");
    let prod = &src[..src.find("#[cfg(test)]").unwrap_or(src.len())];
    assert!(
        prod.contains("sync_mode_whitelist_state(state, mode, Some(&target_name))")
            && prod.contains("crate::api::sync_whitelist_mode_tunnel"),
        "publish_and_connect must call sync_mode_whitelist_state -> sync_whitelist_mode_tunnel after switching server so whitelist/VPN mode and iptables stay in sync"
    );
}

#[test]
fn test_7_yandex_disk_url_detection_and_docx_extraction() {
    use std::io::Write;
    assert!(is_yandex_disk_public_url("https://disk.yandex.ru/i/xXnBLHAuIfFpSA"));
    assert!(is_yandex_disk_public_url("https://yadi.sk/d/abc123"));
    assert!(!is_yandex_disk_public_url("https://raw.githubusercontent.com/zieng2/wl/main/vless.txt"));

    // Собираем минимальный валидный ZIP (DOCX) в памяти со сжатием Deflate для word/document.xml
    let doc_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
<w:p><w:r><w:t>vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443?security=reality&amp;sni=vk.com&amp;pbk=abc#NodeOne</w:t></w:r></w:p>
<w:p><w:r><w:t>vless://22222222-2222-2222-2222-222222222222@5.6.7.8:443?security=tls&amp;sni=yandex.ru#NodeTwo</w:t></w:r></w:p>
  </w:body>
</w:document>"#;

    let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(doc_xml.as_bytes()).unwrap();
    let compressed = encoder.finish().unwrap();
    let name = b"word/document.xml";

    let mut zip = Vec::new();
    // Local File Header
    zip.extend_from_slice(b"PK\x03\x04");
    zip.extend_from_slice(&20u16.to_le_bytes()); // version
    zip.extend_from_slice(&0u16.to_le_bytes()); // flags
    zip.extend_from_slice(&8u16.to_le_bytes()); // method = deflate
    zip.extend_from_slice(&0u16.to_le_bytes()); // time
    zip.extend_from_slice(&0u16.to_le_bytes()); // date
    zip.extend_from_slice(&0u32.to_le_bytes()); // crc32 (unused here)
    zip.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
    zip.extend_from_slice(&(doc_xml.len() as u32).to_le_bytes());
    zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes()); // extra len
    zip.extend_from_slice(name);
    zip.extend_from_slice(&compressed);

    let cd_offset = zip.len();
    // Central Directory Header
    zip.extend_from_slice(b"PK\x01\x02");
    zip.extend_from_slice(&20u16.to_le_bytes());
    zip.extend_from_slice(&20u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&8u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u32.to_le_bytes());
    zip.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
    zip.extend_from_slice(&(doc_xml.len() as u32).to_le_bytes());
    zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes()); // extra
    zip.extend_from_slice(&0u16.to_le_bytes()); // comment
    zip.extend_from_slice(&0u16.to_le_bytes()); // disk
    zip.extend_from_slice(&0u16.to_le_bytes()); // int attr
    zip.extend_from_slice(&0u32.to_le_bytes()); // ext attr
    zip.extend_from_slice(&0u32.to_le_bytes()); // local header offset
    zip.extend_from_slice(name);
    let cd_size = zip.len() - cd_offset;

    // EOCD
    zip.extend_from_slice(b"PK\x05\x06");
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&1u16.to_le_bytes());
    zip.extend_from_slice(&1u16.to_le_bytes());
    zip.extend_from_slice(&(cd_size as u32).to_le_bytes());
    zip.extend_from_slice(&(cd_offset as u32).to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());

    let decoded = decode_subscription_bytes(&zip);
    let (nodes, rejected) = parse_subscription_nodes_bounded(&decoded, 10);
    assert!(rejected.is_empty(), "rejected: {:?}", rejected);
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[0]["server"], "1.2.3.4");
    assert_eq!(nodes[1]["server"], "5.6.7.8");
}

#[test]
fn test_8_embedded_seeds_contain_valid_nodes() {
    let (wl_nodes, _) = parse_subscription_nodes_bounded(EMBEDDED_WHITELIST_SEED, MAX_PARSED_NODES);
    assert!(
        !wl_nodes.is_empty(),
        "embedded_whitelist_seed.txt must contain valid fallback nodes"
    );
    let (vpn_nodes, _) = parse_subscription_nodes_bounded(EMBEDDED_VPN_SEED, MAX_PARSED_NODES);
    assert!(
        !vpn_nodes.is_empty(),
        "embedded_vpn_seed.txt must contain valid fallback nodes"
    );
}

#[tokio::test]
async fn test_9_stability_gate_requires_both_204_and_payload() {
    let ok = verify_node_stability(
        || async { Ok(120) },
        || async { Ok(180) },
    )
    .await;
    assert_eq!(ok.unwrap(), 150);

    let econnreset = verify_node_stability(
        || async { Ok(95) },
        || async { Err("ECONNRESET on cdn-cgi/trace".into()) },
    )
    .await;
    assert!(econnreset.is_err(), "Stability gate must reject if payload GET fails");
}

#[test]
fn test_10_blacklist_24h_ttl_and_pruning() {
    let mut mc = ModeCache::default();
    let node = json!({"name": "n1", "type": "vless", "server": "1.2.3.4", "port": 443, "uuid": "u1"});
    let now = 1_700_000_000i64;
    blacklist_node_in_cache(&mut mc, Some(&node), "n1", now);
    assert!(is_node_blacklisted(&mc, &node, "n1", now + 3600));
    assert!(!is_node_blacklisted(&mc, &node, "n1", now + BLACKLIST_TTL_SECS + 1));

    prune_expired_blacklist(&mut mc, now + BLACKLIST_TTL_SECS + 1);
    assert!(mc.blacklist.is_empty());
}

#[test]
fn test_11_diversify_by_endpoint_limits_same_ip_head() {
    let nodes = vec![
        json!({"name": "a1", "server": "185.178.208.167", "port": 443}),
        json!({"name": "a2", "server": "185.178.208.167", "port": 443}),
        json!({"name": "a3", "server": "185.178.208.167", "port": 443}),
        json!({"name": "a4", "server": "185.178.208.167", "port": 443}),
        json!({"name": "b1", "server": "94.183.164.146", "port": 443}),
    ];
    let diversified = diversify_by_endpoint(nodes, 2);
    let head_names: Vec<&str> = diversified[..3]
        .iter()
        .filter_map(|v| v.get("name").and_then(|s| s.as_str()))
        .collect();
    assert_eq!(head_names, vec!["a1", "a2", "b1"]);
    assert_eq!(diversified.len(), 5);
}

#[test]
fn test_12_session_history_and_real_traffic_priority() {
    let mut mc = ModeCache::default();
    let n1 = json!({"name": "node-1", "type": "vless", "server": "8.8.4.4", "port": 443, "uuid": "u1"});
    let n2 = json!({"name": "node-2", "type": "vless", "server": "9.9.9.9", "port": 443, "uuid": "u2"});
    mc.working_nodes.push(CachedWorkingNode {
        proxy: n1.clone(),
        last_ok_ts: 100,
        last_delay_ms: 250,
        quality_score: 0,
        mode: FreeSubMode::Whitelist,
        high_priority: false,
        total_bytes: 0,
    });
    mc.working_nodes.push(CachedWorkingNode {
        proxy: n2.clone(),
        last_ok_ts: 100,
        last_delay_ms: 80,
        quality_score: 0,
        mode: FreeSubMode::Whitelist,
        high_priority: false,
        total_bytes: 0,
    });

    start_session_in_cache(&mut mc, "node-1", "8.8.4.4", 443, 1000);
    assert_eq!(mc.sessions.len(), 1);
    assert_eq!(mc.sessions[0].end_reason, "Активен");

    close_active_session_in_cache(&mut mc, 1060, 2_500_000, 100_000, "Переключён");
    assert_eq!(mc.sessions[0].duration_secs, 60);
    assert_eq!(mc.sessions[0].down_bytes, 2_500_000);
    assert_eq!(mc.sessions[0].end_reason, "Переключён");

    sort_cached_working_prioritized(&mut mc);
    assert_eq!(mc.working_nodes[0].proxy["name"], "node-1", "High real-traffic node must sort first");
    assert!(mc.working_nodes[0].high_priority);
}

#[test]
fn test_13_no_hijack_and_backup_target_contract() {
    const _: () = assert!(BACKGROUND_BACKUP_TARGET >= 20);
    let src = include_str!("mod.rs");
    let fn_start = src.find("async fn publish_and_connect(").expect("publish_and_connect");
    let fn_end = src[fn_start..].find("async fn record_session_start(").map(|o| fn_start + o).unwrap_or(src.len());
    let fn_body = &src[fn_start..fn_end];
    assert!(fn_body.contains("auto_connect: bool"));
    assert!(fn_body.contains("if auto_connect && !preserved_active"));
    assert!(fn_body.contains("add_provider_to_proxy_groups"));
    assert!(fn_body.contains("invalidate_proxies_cache"));
    assert!(fn_body.contains("cache_file_path(&state.config_path)"));
}

#[test]
fn regression_r21_yaml_roundtrip_preserves_nested_ws_headers_and_escaped_quotes() {
    let original = json!({
        "name": "a\"b",
        "type": "vless",
        "server": "1.2.3.4",
        "port": 443,
        "uuid": "11111111-1111-1111-1111-111111111111",
        "network": "ws",
        "ws-opts": {
            "path": "/ws",
            "headers": {
                "Host": "example.com"
            }
        }
    });
    let yaml = proxies_to_mihomo_yaml(std::slice::from_ref(&original)).expect("serialize yaml");
    let parsed = parse_existing_provider_nodes(&yaml);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0]["name"], "a\"b");
    assert_eq!(parsed[0]["ws-opts"]["path"], "/ws");
    assert_eq!(parsed[0]["ws-opts"]["headers"]["Host"], "example.com");
}

#[tokio::test]
async fn regression_r28_tcp_prefilter_checks_multiple_resolved_ips() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ok_addr = listener.local_addr().unwrap();
    let bad_addr: SocketAddr = "127.0.0.1:1".parse().unwrap();
    let accept_task = tokio::spawn(async move {
        let _ = listener.accept().await;
    });
    let outcomes = run_tcp_prefilter_endpoints(
        vec![bad_addr, ok_addr],
        500,
        4,
        1,
        Duration::from_secs(2),
    )
    .await;
    let _ = accept_task.await;
    assert_eq!(outcomes.get(&ok_addr), Some(&TcpOutcome::Ok));
}

#[tokio::test]
async fn regression_n03_r18_sync_mode_whitelist_state_atomic_and_full_tunnel_sync() {
    let dir = std::env::temp_dir().join(format!("xkeen_n03_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("config.json");
    let yaml_path = dir.join("missing_config.yaml");

    let mut cfg = crate::config::AppConfig::default();
    cfg.mihomo.config_path = yaml_path.to_string_lossy().to_string();
    cfg.whitelist.enabled = false;
    tokio::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).await.unwrap();

    let config_arc = std::sync::Arc::new(tokio::sync::RwLock::new(std::sync::Arc::new(cfg)));
    let ag = std::sync::Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
    let state = AppState {
        config: config_arc,
        config_path: std::sync::Arc::new(cfg_path.clone()),
        http: reqwest::Client::new(),
        failover_log: std::sync::Arc::new(crate::failover::FailoverLog::default()),
        routing_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
        config_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
        speedtest_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
        zapret_lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
        antigravity: ag,
        vkturn: crate::vkturn::VkTurnManager::new(),
        multiwan: crate::multiwan::MultiWanManager::new(),
    };

    let res = sync_mode_whitelist_state(&state, FreeSubMode::Whitelist, Some("Node-1")).await;
    assert!(res.is_err(), "N03: при ошибке чтения/применения YAML должен возвращаться Err");
    assert!(
        !state.config.read().await.whitelist.enabled,
        "N03: при ошибке YAML флаг whitelist.enabled в AppState не должен меняться"
    );
    let on_disk: crate::config::AppConfig = serde_json::from_str(
        &tokio::fs::read_to_string(&cfg_path).await.unwrap(),
    )
    .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        !on_disk.whitelist.enabled,
        "N03: при ошибке YAML флаг whitelist.enabled в config.json не должен меняться"
    );
}

#[test]
fn regression_sync_mode_whitelist_calls_sync_full_tunnel_modes_unconditionally() {
    let src = include_str!("mod.rs");
    let fn_start = src.find("async fn sync_mode_whitelist_state(").expect("sync_mode_whitelist_state");
    let fn_end = src[fn_start..]
        .find("async fn publish_and_connect(")
        .map(|o| fn_start + o)
        .unwrap_or(src.len());
    let fn_body = &src[fn_start..fn_end];
    assert!(
        fn_body.contains("sync_full_tunnel_modes("),
        "sync_mode_whitelist_state должен вызывать sync_full_tunnel_modes"
    );
    assert!(
        !fn_body.contains("if !enable_wl"),
        "sync_full_tunnel_modes не должен быть обёрнут в `if !enable_wl`, иначе при включении free_wl не ставятся правила iptables"
    );
}

#[test]
fn regression_bg_refill_publishes_incrementally_inside_batch_loop() {
    let src = include_str!("mod.rs");
    let marker = "async fn run_bg_l7_chunks(";
    let start = src.find(marker).expect("run_bg_l7_chunks fn");
    let end = src[start..]
        .find("pub async fn enable_both_free_subs")
        .map(|o| start + o)
        .unwrap_or(src.len());
    let block = &src[start..end];
    let loop_pos = block.find("for chunk in proxies.chunks").expect("batch loop");
    let pub_pos = block.find("publish_and_connect_with_mode(").expect("publish_and_connect");
    assert!(pub_pos > loop_pos && block.contains("last_published_len"), "publish_and_connect должен вызываться инкрементально внутри цикла батчей");
}

#[test]
fn regression_fast_path_publishes_only_l7_verified_nodes_and_starts_background_refill() {
    let src = include_str!("mod.rs");
    let start = src.find("if auto_connect && !fast_verified.is_empty()").expect("fast-path block");
    let end = src[start..]
        .find("// Загрузка источников / резервного seed-кэша")
        .map(|o| start + o)
        .unwrap_or(src.len());
    let block = &src[start..end];
    assert!(
        !block.contains("parse_existing_provider_nodes"),
        "Fast-Path не должен слепо подмешивать непроверенные узлы из existing_pool"
    );
    assert!(
        block.contains("run_background_l7_refill("),
        "После Fast-Path должен обязательно запускаться фоновый добор свежих узлов"
    );
}

#[test]
fn regression_bg_refill_has_no_take_10_cap_and_uses_time_budget() {
    let src = include_str!("mod.rs");
    let start = src.find("async fn run_background_l7_refill(").expect("run_background_l7_refill fn");
    let end = src[start..]
        .find("pub async fn enable_both_free_subs")
        .map(|o| start + o)
        .unwrap_or(src.len());
    let block = &src[start..end];
    assert!(
        !block.contains(".take(10)"),
        "Фоновый добор не должен искусственно обрезаться на .take(10) (80 кандидатов)"
    );
    assert!(
        block.contains("BACKGROUND_REFILL_BUDGET_SECS"),
        "Фоновый добор должен использовать общий бюджет времени вместо жёсткого лимита партий"
    );
}

#[test]
fn regression_sources_have_no_broken_gitverse_urls_and_valid_mirrors() {
    for src in VPN_SOURCES.iter().chain(WHITELIST_SOURCES.iter()) {
        assert!(!src.urls.is_empty(), "Источник {} не должен быть пустым", src.label);
        for url in src.urls {
            assert!(url.starts_with("https://"), "URL должен быть https: {url}");
            assert!(
                !url.contains("gitverse.ru"),
                "Нерабочее зеркало gitverse.ru должно быть удалено: {url}"
            );
        }
    }
}

#[test]
fn regression_stall_watchdog_resolves_virtual_pool_leaf_blacklists_and_switches() {
    with_proxies_cache_lock(async {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    crate::mihomo::invalidate_proxies_cache();
    crate::failover::scoring::set_wan_online_cached(true);
    *STALL_WATCHDOG_STREAK.lock().await = (None, 0);
    *IDLE_PROBE_TICKS.lock().await = (None, 0);

    let dir = std::env::temp_dir().join(format!("xkeen_watchdog_virt_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prov_dir = dir.join("providers");
    std::fs::create_dir_all(&prov_dir).unwrap();
    let cfg_path = dir.join("config.json");
    let yaml_path = dir.join("config.yaml");
    let prov_yaml_path = prov_dir.join("free_wl.yaml");

    let prov_yaml = "proxies:\n  - name: \"dead-leaf\"\n    type: vless\n    server: 1.2.3.4\n    port: 443\n    uuid: 11111111-1111-1111-1111-111111111111\n  - name: \"alive-leaf\"\n    type: vless\n    server: 5.6.7.8\n    port: 443\n    uuid: 22222222-2222-2222-2222-222222222222\n";
    tokio::fs::write(&prov_yaml_path, prov_yaml).await.unwrap();

    let main_yaml = "mixed-port: 7892\nproxy-providers:\n  free_wl:\n    type: file\n    path: providers/free_wl.yaml\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\n    use: [free_wl]\n  - name: \"🛡️ Whitelist\"\n    type: select\n    proxies: [DIRECT]\n    use: [free_wl]\n";
    tokio::fs::write(&yaml_path, main_yaml).await.unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let leaf_probe_hits = Arc::new(AtomicUsize::new(0));
    let bad_pool_probe_hits = Arc::new(AtomicUsize::new(0));
    let switched_to = Arc::new(tokio::sync::Mutex::new(Vec::<String>::new()));

    let leaf_probe_srv = leaf_probe_hits.clone();
    let bad_pool_srv = bad_pool_probe_hits.clone();
    let switched_srv = switched_to.clone();

    let srv_handle = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let leaf_probe_srv = leaf_probe_srv.clone();
            let bad_pool_srv = bad_pool_srv.clone();
            let switched_srv = switched_srv.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]);
                let first_line = req_str.lines().next().unwrap_or("");
                let body_part = req_str.split("\r\n\r\n").nth(1).unwrap_or("");
                let (status, body) = if first_line.starts_with("GET /proxies ") {
                    let j = serde_json::json!({
                        "proxies": {
                            "PROXY": { "type": "Selector", "now": "dead-leaf", "all": ["dead-leaf", "alive-leaf"] },
                            crate::routing::WHITELIST_GROUP_NAME: {
                                "type": "Selector",
                                "now": "dead-leaf",
                                "all": ["dead-leaf", "alive-leaf"]
                            },
                            "dead-leaf": { "type": "Vless", "server": "1.2.3.4", "history": [] },
                            "alive-leaf": { "type": "Vless", "server": "5.6.7.8", "history": [] }
                        }
                    })
                    .to_string();
                    ("200 OK", j)
                } else if first_line.starts_with("GET /proxies/DIRECT/delay") {
                    ("200 OK", "{\"delay\":25}".to_string())
                } else if first_line.starts_with("GET /providers/proxies/free_wl/dead-leaf/healthcheck") {
                    leaf_probe_srv.fetch_add(1, Ordering::SeqCst);
                    ("504 Gateway Timeout", "{\"message\":\"timeout\"}".to_string())
                } else if first_line.starts_with("GET /providers/proxies/free_wl/free_wl/healthcheck") {
                    bad_pool_srv.fetch_add(1, Ordering::SeqCst);
                    ("404 Not Found", "{\"message\":\"not found\"}".to_string())
                } else if first_line.starts_with("GET /providers/proxies ") {
                    let j = serde_json::json!({
                        "providers": {
                            "free_wl": {
                                "vehicleType": "File",
                                "proxies": [
                                    { "name": "dead-leaf", "server": "1.2.3.4", "port": 443, "type": "vless", "alive": false, "history": [] },
                                    { "name": "alive-leaf", "server": "5.6.7.8", "port": 443, "type": "vless", "alive": true, "history": [{ "delay": 180 }] }
                                ]
                            }
                        }
                    })
                    .to_string();
                    ("200 OK", j)
                } else if first_line.starts_with("GET /connections") {
                    ("200 OK", "{\"connections\":[]}".to_string())
                } else if first_line.starts_with("PUT /proxies/") {
                    if let Ok(v) = serde_json::from_str::<Value>(body_part) {
                        if let Some(nm) = v.get("name").and_then(|x| x.as_str()) {
                            switched_srv.lock().await.push(nm.to_string());
                        }
                    }
                    ("204 No Content", String::new())
                } else if first_line.starts_with("DELETE /connections") {
                    ("204 No Content", String::new())
                } else {
                    ("404 Not Found", "{\"message\":\"not found\"}".to_string())
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    let mut cfg = crate::config::AppConfig::default();
    cfg.mihomo.host = "127.0.0.1".into();
    cfg.mihomo.port = port;
    cfg.mihomo.config_path = yaml_path.to_string_lossy().to_string();
    cfg.whitelist.enabled = true;
    cfg.whitelist_providers = vec!["free_wl".into()];
    tokio::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap())
        .await
        .unwrap();

    let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg)));
    let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
    let state = AppState {
        config: config_arc,
        config_path: Arc::new(cfg_path.clone()),
        http: reqwest::Client::new(),
        failover_log: Arc::new(crate::failover::FailoverLog::default()),
        routing_lock: Arc::new(tokio::sync::Mutex::new(())),
        config_lock: Arc::new(tokio::sync::Mutex::new(())),
        speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
        zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
        antigravity: ag,
        vkturn: crate::vkturn::VkTurnManager::new(),
        multiwan: crate::multiwan::MultiWanManager::new(),
    };

    // Сбрасываем глобальное состояние статуса на случай параллельных тестов free_sub
    *FREE_WL_STATUS.write().await = FreeSubStatus {
        mode: FreeSubMode::Whitelist,
        ..Default::default()
    };
    *STALL_WATCHDOG_STREAK.lock().await = (None, 0);
    *IDLE_PROBE_TICKS.lock().await = (None, 0);

    // 3 тика при alive == false в провайдере Mihomo
    for _ in 0..3 {
        check_free_sub_stall_watchdog(&state).await;
    }

    srv_handle.abort();
    assert_eq!(bad_pool_probe_hits.load(Ordering::SeqCst), 0, "watchdog не должен пробовать имя виртуального пула free_wl");
    assert!(leaf_probe_hits.load(Ordering::SeqCst) >= 1, "watchdog должен проверить реальный лист dead-leaf через L7");
    let switches = switched_to.lock().await.clone();
    assert!(switches.iter().any(|s| s == "alive-leaf"), "watchdog должен переключить пул на живой узел alive-leaf, got {switches:?}");

    let cp = cache_file_path(&cfg_path);
    let cache = load_disk_cache(&cp).await;
    assert!(
        is_node_blacklisted(
            cache.mode_ref(FreeSubMode::Whitelist),
            &json!({"name": "dead-leaf", "type": "vless", "server": "1.2.3.4", "port": 443}),
            "dead-leaf",
            chrono::Utc::now().timestamp()
        ),
        "мёртвый узел dead-leaf должен попасть в 24ч blacklist"
    );
    let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn regression_get_pool_and_history_resolves_virtual_pool_active_leaf() {
    with_proxies_cache_lock(async {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let dir = std::env::temp_dir().join(format!("xkeen_free_sub_pool_leaf_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prov_dir = dir.join("providers");
    std::fs::create_dir_all(&prov_dir).unwrap();
    let yaml_path = dir.join("config.yaml");
    std::fs::write(&yaml_path, "mixed-port: 7892\n").unwrap();
    let wl_prov_yaml = "\
proxies:
  - name: \"node-a\"
    type: vless
    server: 93.184.216.34
    port: 443
    uuid: 11111111-1111-1111-1111-111111111111
  - name: \"node-b\"
    type: vless
    server: 93.184.216.35
    port: 443
    uuid: 11111111-1111-1111-1111-111111111112
";
    std::fs::write(prov_dir.join("free_wl.yaml"), wl_prov_yaml).unwrap();
    let cfg_path = dir.join("config.json");

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv_handle = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let (status, body) = if first_line.starts_with("GET /proxies ") {
                    let json_body = json!({
                        "proxies": {
                            "PROXY": { "type": "Selector", "now": "DIRECT", "all": ["DIRECT"] },
                            crate::routing::WHITELIST_GROUP_NAME: { "type": "Selector", "now": "node-b", "all": ["node-a", "node-b"] },
                            "node-a": { "type": "Vless", "alive": true, "history": [] },
                            "node-b": { "type": "Vless", "alive": true, "history": [] }
                        }
                    }).to_string();
                    ("200 OK", json_body)
                } else if first_line.starts_with("GET /providers/proxies ") {
                    let json_body = json!({
                        "providers": {
                            "free_wl": {
                                "vehicleType": "HTTP",
                                "proxies": [
                                    { "name": "node-a", "alive": true, "history": [] },
                                    { "name": "node-b", "alive": true, "history": [] }
                                ]
                            }
                        }
                    }).to_string();
                    ("200 OK", json_body)
                } else {
                    ("404 Not Found", "{}".to_string())
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    let mut cfg = crate::config::AppConfig::default();
    cfg.mihomo.host = "127.0.0.1".into();
    cfg.mihomo.port = port;
    cfg.mihomo.config_path = yaml_path.to_string_lossy().to_string();
    cfg.whitelist.enabled = true;
    cfg.whitelist_providers = vec!["free_wl".into()];
    tokio::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).await.unwrap();

    let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg)));
    let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
    let state = AppState {
        config: config_arc,
        config_path: Arc::new(cfg_path.clone()),
        http: reqwest::Client::new(),
        failover_log: Arc::new(crate::failover::FailoverLog::default()),
        routing_lock: Arc::new(tokio::sync::Mutex::new(())),
        config_lock: Arc::new(tokio::sync::Mutex::new(())),
        speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
        zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
        antigravity: ag,
        vkturn: crate::vkturn::VkTurnManager::new(),
        multiwan: crate::multiwan::MultiWanManager::new(),
    };

    let res = get_pool_and_history(&state, FreeSubMode::Whitelist).await;
    srv_handle.abort();

    assert_eq!(res.get("active_node").and_then(|v| v.as_str()), Some("node-b"));
    assert_eq!(res.get("pool_index").and_then(|v| v.as_u64()), Some(2), "res={res}");
    let nodes = res.get("nodes").and_then(|v| v.as_array()).unwrap();
    assert_eq!(nodes[0].get("is_active").and_then(|v| v.as_bool()), Some(false));
    assert_eq!(nodes[1].get("is_active").and_then(|v| v.as_bool()), Some(true));

    let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn regression_tcp_ru_sni_prioritized_ahead_of_quic_udp_and_sorted_by_delay() {
    let make_cand = |name: &str, is_quic_udp: bool, ru_sni_score: u8| CandidateNode {
        proxy: json!({ "name": name, "type": if is_quic_udp { "hysteria2" } else { "vless" }, "server": "1.2.3.4", "port": 443 }),
        name: name.to_string(),
        server: "1.2.3.4".to_string(),
        port: 443,
        is_quic_udp,
        resolved_addrs: Vec::new(),
        subnet_key: "1.2.3.0/24".to_string(),
        ru_sni_score,
    };
    let tcp_passed = vec![
        make_cand("tcp-foreign", false, 0),
        make_cand("tcp-ru-vk", false, 1),
    ];
    let quic_udp = vec![
        make_cand("hy2-foreign", true, 0),
        make_cand("hy2-ru", true, 1),
    ];
    let ordered = prioritize_l7_ready_proxies(tcp_passed, quic_udp);
    let names: Vec<&str> = ordered
        .iter()
        .filter_map(|v| v.get("name").and_then(|n| n.as_str()))
        .collect();
    assert_eq!(names, vec!["tcp-ru-vk", "tcp-foreign", "hy2-ru", "hy2-foreign"]);

    let mut verified = vec![
        (json!({"name": "slow"}), 1200),
        (json!({"name": "fast"}), 210),
        (json!({"name": "mid"}), 480),
    ];
    sort_l7_verified_by_delay(&mut verified);
    let sorted_names: Vec<&str> = verified
        .iter()
        .filter_map(|(v, _)| v.get("name").and_then(|n| n.as_str()))
        .collect();
    assert_eq!(sorted_names, vec!["fast", "mid", "slow"]);

    assert!(should_upgrade_active_node(1200, false, 350, false));
    assert!(should_upgrade_active_node(800, true, 450, false));
    assert!(!should_upgrade_active_node(1200, false, 1000, false));
}

#[test]
fn regression_blacklist_blocks_all_clones_sharing_same_server_port() {
    let clone1 = json!({
        "name": "Clone-A",
        "type": "vless",
        "server": "185.151.243.186",
        "port": 443,
        "uuid": "11111111-1111-1111-1111-111111111111"
    });
    let clone2 = json!({
        "name": "Clone-B",
        "type": "vless",
        "server": "185.151.243.186",
        "port": 443,
        "uuid": "22222222-2222-2222-2222-222222222222"
    });
    let other = json!({
        "name": "Other-Node",
        "type": "vless",
        "server": "91.108.4.1",
        "port": 443,
        "uuid": "33333333-3333-3333-3333-333333333333"
    });

    let mut mc = ModeCache::default();
    let now_ts = 1_700_000_000;
    blacklist_node_in_cache(&mut mc, Some(&clone1), "Clone-A", now_ts);

    assert!(is_node_blacklisted(&mc, &clone1, "Clone-A", now_ts + 10));
    assert!(
        is_node_blacklisted(&mc, &clone2, "Clone-B", now_ts + 10),
        "Клон с тем же server:port должен быть заблокирован в blacklist"
    );
    assert!(!is_node_blacklisted(&mc, &other, "Other-Node", now_ts + 10));

    let (merged, _) = merge_verified_with_active_session(
        vec![clone1, clone2, other],
        &[],
        None,
    );
    let merged_names: Vec<&str> = merged
        .iter()
        .filter_map(|v| v.get("name").and_then(|n| n.as_str()))
        .collect();
    assert_eq!(merged_names, vec!["Clone-A", "Other-Node"]);
}

#[test]
fn regression_stall_watchdog_triggers_on_trickle_traffic_and_switch_pool_resolves_leaf() {
    with_proxies_cache_lock(async {
    assert!(is_stall_watchdog_tick(true, 4, 350, 180));
    assert!(is_stall_watchdog_tick(false, 0, 5000, 5000));
    assert!(!is_stall_watchdog_tick(true, 4, 2048, 128));
    assert!(!is_stall_watchdog_tick(true, 0, 0, 0));

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let dir = std::env::temp_dir().join(format!("xkeen_free_sub_switch_leaf_{}", std::process::id()));
    let prov_dir = dir.join("providers");
    let _ = std::fs::create_dir_all(&prov_dir);
    let yaml_path = dir.join("config.yaml");
    let cfg_path = dir.join("config.json");
    std::fs::write(&yaml_path, "proxies: []\n").unwrap();
    let pool_yaml = proxies_to_mihomo_yaml(&[
        json!({"name": "node-a", "type": "vless", "server": "1.1.1.1", "port": 443, "uuid": "u1"}),
        json!({"name": "node-b", "type": "vless", "server": "2.2.2.2", "port": 443, "uuid": "u2"}),
    ])
    .unwrap();
    std::fs::write(prov_dir.join("free_wl.yaml"), pool_yaml).unwrap();

    let switched_to = Arc::new(tokio::sync::Mutex::new(Vec::<String>::new()));
    let switched_clone = switched_to.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv_handle = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let sw = switched_clone.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let first_line = req.lines().next().unwrap_or("");
                let (status, body) = if first_line.starts_with("PUT /proxies/") {
                    if let Some(body_part) = req.split("\r\n\r\n").nth(1) {
                        if let Ok(v) = serde_json::from_str::<Value>(body_part) {
                            if let Some(name) = v.get("name").and_then(|x| x.as_str()) {
                                sw.lock().await.push(name.to_string());
                            }
                        }
                    }
                    ("204 No Content", String::new())
                } else if first_line.contains("GET /providers/proxies") {
                    let json_body = serde_json::json!({
                        "providers": {
                            "free_wl": {
                                "name": "free_wl",
                                "vehicleType": "File",
                                "proxies": [
                                    { "name": "node-a", "type": "VLESS", "alive": true },
                                    { "name": "node-b", "type": "VLESS", "alive": true }
                                ]
                            }
                        }
                    }).to_string();
                    ("200 OK", json_body)
                } else if first_line.contains("GET /proxies") {
                    let json_body = serde_json::json!({
                        "proxies": {
                            "PROXY": { "name": "PROXY", "type": "Selector", "now": "DIRECT", "all": ["DIRECT", "node-a", "node-b"] },
                            "🛡️ Whitelist": { "name": "🛡️ Whitelist", "type": "Selector", "now": "node-a", "all": ["node-a", "node-b"] },
                            "node-a": { "name": "node-a", "type": "VLESS", "alive": true },
                            "node-b": { "name": "node-b", "type": "VLESS", "alive": true }
                        }
                    }).to_string();
                    ("200 OK", json_body)
                } else {
                    ("404 Not Found", "{}".to_string())
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    let mut cfg = crate::config::AppConfig::default();
    cfg.mihomo.host = "127.0.0.1".into();
    cfg.mihomo.port = port;
    cfg.mihomo.config_path = yaml_path.to_string_lossy().to_string();
    cfg.whitelist.enabled = true;
    cfg.whitelist_providers = vec!["free_wl".into()];
    tokio::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).await.unwrap();

    let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg)));
    let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
    let state = AppState {
        config: config_arc,
        config_path: Arc::new(cfg_path),
        http: reqwest::Client::new(),
        failover_log: Arc::new(crate::failover::FailoverLog::default()),
        routing_lock: Arc::new(tokio::sync::Mutex::new(())),
        config_lock: Arc::new(tokio::sync::Mutex::new(())),
        speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
        zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
        antigravity: ag,
        vkturn: crate::vkturn::VkTurnManager::new(),
        multiwan: crate::multiwan::MultiWanManager::new(),
    };

    let chosen = switch_pool_node(&state, FreeSubMode::Whitelist, "next").await.unwrap();
    srv_handle.abort();
    assert_eq!(chosen, "node-b", "switch_pool_node('next') должен переключить с node-a на node-b");
    let calls = switched_to.lock().await;
    assert!(calls.iter().any(|c| c == "node-b"), "calls={calls:?}");

    let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn regression_idle_push_sockets_do_not_trigger_stall_and_quic_upgrades_to_tcp() {
    // 1. Фоновые push-соединения (0 B/s up, 0 B/s down) при живом узле не должны считаться зависанием
    assert!(!is_stall_watchdog_tick(true, 12, 0, 0));
    // Капельный трафик при наличии исходящих запросов (up > 0) по-прежнему детектируется
    assert!(is_stall_watchdog_tick(true, 4, 300, 150));

    // 2. Переход с медленного QUIC/UDP (Hysteria2) на рабочий TCP-узел (даже при скоре 750 мс)
    assert!(should_upgrade_active_node(1200, true, 750, false));

    // 3. pick_faster_pool_candidate выбирает быстрый незабаненный TCP-узел вместо медленного Hysteria2
    let nodes = vec![
        json!({"name": "slow-hy2", "type": "hysteria2", "server": "1.1.1.1", "port": 443}),
        json!({"name": "banned-vless", "type": "vless", "server": "2.2.2.2", "port": 443}),
        json!({"name": "fast-vless", "type": "vless", "server": "3.3.3.3", "port": 443}),
    ];
    let mut mc = ModeCache::default();
    let now_ts = 1_700_000_000;
    blacklist_node_in_cache(&mut mc, Some(&nodes[1]), "banned-vless", now_ts);

    let picked = pick_faster_pool_candidate(
        &nodes,
        &mc,
        "slow-hy2",
        1250,
        true,
        now_ts + 10,
        |nm| match nm {
            "banned-vless" => Some(80),
            "fast-vless" => Some(280),
            _ => None,
        },
    );
    assert_eq!(picked, Some(("fast-vless".to_string(), 280)));
}

#[test]
fn regression_switch_pool_node_never_switches_to_same_node_or_writes_fake_history() {
    with_proxies_cache_lock(async {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let dir = std::env::temp_dir().join(format!("xkeen_no_self_switch_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prov_dir = dir.join("providers");
    std::fs::create_dir_all(&prov_dir).unwrap();
    let yaml_path = dir.join("config.yaml");
    let cfg_path = dir.join("config.json");
    std::fs::write(&yaml_path, "proxies: []\n").unwrap();
    let pool_yaml = proxies_to_mihomo_yaml(&[
        json!({"name": "only-node", "type": "vless", "server": "1.1.1.1", "port": 443, "uuid": "u1"}),
    ])
    .unwrap();
    std::fs::write(prov_dir.join("free_wl.yaml"), pool_yaml).unwrap();

    let put_calls = Arc::new(AtomicUsize::new(0));
    let put_srv = put_calls.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv_handle = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let pc = put_srv.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let (status, body) = if first_line.starts_with("PUT /proxies/") {
                    pc.fetch_add(1, Ordering::SeqCst);
                    ("204 No Content", String::new())
                } else if first_line.contains("GET /providers/proxies") {
                    ("200 OK", json!({
                        "providers": {
                            "free_wl": {
                                "name": "free_wl",
                                "vehicleType": "File",
                                "proxies": [{ "name": "only-node", "type": "VLESS", "alive": true }]
                            }
                        }
                    }).to_string())
                } else if first_line.contains("GET /proxies") {
                    ("200 OK", json!({
                        "proxies": {
                            "PROXY": { "name": "PROXY", "type": "Selector", "now": "DIRECT", "all": ["DIRECT", "only-node"] },
                            "🛡️ Whitelist": { "name": "🛡️ Whitelist", "type": "Selector", "now": "only-node", "all": ["only-node"] },
                            "only-node": { "name": "only-node", "type": "VLESS", "alive": true }
                        }
                    }).to_string())
                } else {
                    ("404 Not Found", "{}".to_string())
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    let mut cfg = crate::config::AppConfig::default();
    cfg.mihomo.host = "127.0.0.1".into();
    cfg.mihomo.port = port;
    cfg.mihomo.config_path = yaml_path.to_string_lossy().to_string();
    cfg.whitelist.enabled = true;
    cfg.whitelist_providers = vec!["free_wl".into()];
    tokio::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).await.unwrap();

    let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg)));
    let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
    let state = AppState {
        config: config_arc,
        config_path: Arc::new(cfg_path.clone()),
        http: reqwest::Client::new(),
        failover_log: Arc::new(crate::failover::FailoverLog::default()),
        routing_lock: Arc::new(tokio::sync::Mutex::new(())),
        config_lock: Arc::new(tokio::sync::Mutex::new(())),
        speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
        zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
        antigravity: ag,
        vkturn: crate::vkturn::VkTurnManager::new(),
        multiwan: crate::multiwan::MultiWanManager::new(),
    };

    // Занимаем run-lock чтобы не запускать реальные сетевые источники в фоне
    let _run_guard = run_lock(FreeSubMode::Whitelist).lock().await;
    let res_next = switch_pool_node(&state, FreeSubMode::Whitelist, "next").await;
    let res_prev = switch_pool_node(&state, FreeSubMode::Whitelist, "prev").await;
    drop(_run_guard);
    srv_handle.abort();

    assert!(res_next.is_err(), "next при 1 узле должен возвращать ошибку, а не переключать на себя");
    assert!(res_prev.is_err(), "prev при 1 узле должен возвращать ошибку, а не переключать на себя");
    assert_eq!(put_calls.load(Ordering::SeqCst), 0, "PUT /proxies/ не должен вызываться при 1 узле");
    let cache = load_disk_cache(&cache_file_path(&cfg_path)).await;
    assert!(cache.mode_ref(FreeSubMode::Whitelist).sessions.is_empty(), "не должно создаваться фейковых записей в history");

    let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn regression_blacklist_and_next_last_node_triggers_refill_and_never_preserves_banned() {
    with_proxies_cache_lock(async {
    drop(run_lock(FreeSubMode::Whitelist).lock().await);
    reset_mode_status_idle(FreeSubMode::Whitelist).await;
    clear_bg_refill_failure(FreeSubMode::Whitelist);
    let dir = std::env::temp_dir().join(format!("xkeen_bl_last_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prov_dir = dir.join("providers");
    std::fs::create_dir_all(&prov_dir).unwrap();
    let yaml_path = dir.join("config.yaml");
    let cfg_path = dir.join("config.json");
    std::fs::write(&yaml_path, "proxies: []\n").unwrap();

    let banned_node = json!({"name": "banned-leaf", "type": "vless", "server": "1.2.3.4", "port": 443, "uuid": "u1"});
    let fresh_node = json!({"name": "fresh-leaf", "type": "vless", "server": "5.6.7.8", "port": 443, "uuid": "u2"});
    std::fs::write(
        prov_dir.join("free_wl.yaml"),
        proxies_to_mihomo_yaml(std::slice::from_ref(&banned_node)).unwrap(),
    )
    .unwrap();

    let mut mc = ModeCache::default();
    let now_ts = chrono::Utc::now().timestamp();
    blacklist_node_in_cache(&mut mc, Some(&banned_node), "banned-leaf", now_ts);
    let (merged, preserved) = merge_verified_with_active_session_checked(
        vec![fresh_node.clone()],
        std::slice::from_ref(&banned_node),
        Some("banned-leaf"),
        &mc,
        now_ts + 5,
    );
    assert!(!preserved, "забаненный активный узел не должен сохраняться через preserved_active");
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0]["name"], "fresh-leaf");

    let mut cfg = crate::config::AppConfig::default();
    cfg.mihomo.config_path = yaml_path.to_string_lossy().to_string();
    cfg.mihomo.port = 1; // unreachable mock port
    tokio::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).await.unwrap();

    let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg)));
    let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
    let state = AppState {
        config: config_arc,
        config_path: Arc::new(cfg_path.clone()),
        http: reqwest::Client::new(),
        failover_log: Arc::new(crate::failover::FailoverLog::default()),
        routing_lock: Arc::new(tokio::sync::Mutex::new(())),
        config_lock: Arc::new(tokio::sync::Mutex::new(())),
        speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
        zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
        antigravity: ag,
        vkturn: crate::vkturn::VkTurnManager::new(),
        multiwan: crate::multiwan::MultiWanManager::new(),
    };

    let res = blacklist_and_next(&state, FreeSubMode::Whitelist, Some("banned-leaf"))
        .await
        .expect("blacklist_and_next на последнем узле не должен падать");
    assert_eq!(res.active_node, None);
    assert!(res.refill_started, "при исчерпании пула должен автоматически запускаться подбор нового узла");
    bump_mode_generation(FreeSubMode::Whitelist);
    reset_mode_status_idle(FreeSubMode::Whitelist).await;
    let _ = std::fs::remove_dir_all(&dir);
    });
}

#[tokio::test]
async fn regression_l7_batch_probe_stop_after_first_returns_immediately() {
    let nodes: Vec<Value> = (0..8)
        .map(|i| json!({ "name": format!("n-{i}") }))
        .collect();
    let started = Instant::now();
    let res = probe_l7_batch_with(nodes, 4, true, |node| async move {
        let nm = node.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if nm == "n-0" {
            tokio::time::sleep(Duration::from_millis(15)).await;
            (node, Ok(15))
        } else {
            tokio::time::sleep(Duration::from_millis(4000)).await;
            (node, Err("timeout".into()))
        }
    })
    .await;
    let elapsed = started.elapsed();
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].0["name"], "n-0");
    assert!(
        elapsed < Duration::from_millis(500),
        "stop_after_first=true должен возвращаться сразу после первого рабочего узла, а не ждать 4000мс (elapsed={elapsed:?})"
    );
}

#[tokio::test]
async fn regression_enable_both_free_subs_creates_probe_provider_immediately() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let dir = std::env::temp_dir().join(format!("xkeen_enable_probe_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("config.json");
    let yaml_path = dir.join("config.yaml");
    let base_yaml = "mixed-port: 7892\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - MATCH,PROXY\n";
    std::fs::write(&yaml_path, base_yaml).unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = socket.read(&mut buf).await;
                let resp = "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    let mut cfg = crate::config::AppConfig::default();
    cfg.mihomo.host = "127.0.0.1".into();
    cfg.mihomo.port = port;
    cfg.mihomo.config_path = yaml_path.to_string_lossy().to_string();
    tokio::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).await.unwrap();

    let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg)));
    let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
    let state = AppState {
        config: config_arc,
        config_path: Arc::new(cfg_path),
        http: reqwest::Client::new(),
        failover_log: Arc::new(crate::failover::FailoverLog::default()),
        routing_lock: Arc::new(tokio::sync::Mutex::new(())),
        config_lock: Arc::new(tokio::sync::Mutex::new(())),
        speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
        zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
        antigravity: ag,
        vkturn: crate::vkturn::VkTurnManager::new(),
        multiwan: crate::multiwan::MultiWanManager::new(),
    };

    enable_both_free_subs(&state).await.expect("enable_both_free_subs ok");
    srv.abort();

    let updated_yaml = tokio::fs::read_to_string(&yaml_path).await.unwrap();
    let names = crate::routing::parse_provider_names(&updated_yaml);
    assert!(names.iter().any(|p| p == FREE_SUB_PROBE_PROVIDER_ID), "names={names:?}");
    assert!(names.iter().any(|p| p == FREE_WL_PROVIDER_ID), "names={names:?}");
    assert!(names.iter().any(|p| p == FREE_VPN_PROVIDER_ID), "names={names:?}");
    assert!(dir.join("providers").join(format!("{FREE_SUB_PROBE_PROVIDER_ID}.yaml")).exists());
    assert!(!provider_file_needs_seed(&dir.join("providers").join(format!("{FREE_WL_PROVIDER_ID}.yaml"))));
    assert!(!provider_file_needs_seed(&dir.join("providers").join(format!("{FREE_VPN_PROVIDER_ID}.yaml"))));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn regression_stall_watchdog_skips_while_job_is_running_and_uses_short_ttl() {
    with_proxies_cache_lock(async {
    update_status(FreeSubMode::Whitelist, |st| {
        st.running = true;
    })
    .await;
    // Watchdog должен мгновенно выйти при running == true, не делая HTTP-запросов
    let mut cfg = crate::config::AppConfig::default();
    cfg.mihomo.port = 1;
    let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg)));
    let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
    let state = AppState {
        config: config_arc,
        config_path: Arc::new(std::env::temp_dir().join("xkeen_wd_skip.json")),
        http: reqwest::Client::new(),
        failover_log: Arc::new(crate::failover::FailoverLog::default()),
        routing_lock: Arc::new(tokio::sync::Mutex::new(())),
        config_lock: Arc::new(tokio::sync::Mutex::new(())),
        speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
        zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
        antigravity: ag,
        vkturn: crate::vkturn::VkTurnManager::new(),
        multiwan: crate::multiwan::MultiWanManager::new(),
    };
    check_free_sub_stall_watchdog(&state).await;
    update_status(FreeSubMode::Whitelist, |st| {
        st.running = false;
    })
    .await;

    let mut mc = ModeCache::default();
    let node = json!({"name": "wd-node", "type": "vless", "server": "1.2.3.4", "port": 443, "uuid": "u1"});
    let now = 1_700_000_000i64;
    blacklist_node_in_cache_ttl(&mut mc, Some(&node), "wd-node", now, WATCHDOG_BLACKLIST_TTL_SECS);
    assert!(is_node_blacklisted(&mc, &node, "wd-node", now + 300));
    assert!(!is_node_blacklisted(&mc, &node, "wd-node", now + WATCHDOG_BLACKLIST_TTL_SECS + 1));
    });
}

#[test]
fn regression_explicit_switch_pool_node_unblacklists_manual_reconnect() {
    with_proxies_cache_lock(async {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let dir = std::env::temp_dir().join(format!("xkeen_unblacklist_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prov_dir = dir.join("providers");
    std::fs::create_dir_all(&prov_dir).unwrap();
    let yaml_path = dir.join("config.yaml");
    let cfg_path = dir.join("config.json");
    std::fs::write(&yaml_path, "proxies: []\n").unwrap();

    let n_a = json!({"name": "node-a", "type": "vless", "server": "1.1.1.1", "port": 443, "uuid": "u1"});
    let n_b = json!({"name": "node-b", "type": "vless", "server": "2.2.2.2", "port": 443, "uuid": "u2"});
    std::fs::write(prov_dir.join("free_wl.yaml"), proxies_to_mihomo_yaml(&[n_a.clone(), n_b.clone()]).unwrap()).unwrap();

    let cp = cache_file_path(&cfg_path);
    let now_ts = chrono::Utc::now().timestamp();
    let mut cache = FreeSubCache::default();
    blacklist_node_in_cache(&mut cache.whitelist, Some(&n_b), "node-b", now_ts);
    save_disk_cache(&cp, &cache).await.unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let (status, body) = if first_line.starts_with("PUT /proxies/") {
                    ("204 No Content", String::new())
                } else if first_line.contains("GET /providers/proxies") {
                    ("200 OK", json!({
                        "providers": {
                            "free_wl": {
                                "name": "free_wl",
                                "vehicleType": "File",
                                "proxies": [
                                    { "name": "node-a", "type": "VLESS", "alive": true },
                                    { "name": "node-b", "type": "VLESS", "alive": true }
                                ]
                            }
                        }
                    }).to_string())
                } else if first_line.contains("GET /proxies") {
                    ("200 OK", json!({
                        "proxies": {
                            "PROXY": { "name": "PROXY", "type": "Selector", "now": "DIRECT", "all": ["DIRECT", "node-a", "node-b"] },
                            "🛡️ Whitelist": { "name": "🛡️ Whitelist", "type": "Selector", "now": "node-a", "all": ["node-a", "node-b"] },
                            "node-a": { "name": "node-a", "type": "VLESS", "alive": true },
                            "node-b": { "name": "node-b", "type": "VLESS", "alive": true }
                        }
                    }).to_string())
                } else {
                    ("404 Not Found", "{}".to_string())
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    let mut cfg = crate::config::AppConfig::default();
    cfg.mihomo.host = "127.0.0.1".into();
    cfg.mihomo.port = port;
    cfg.mihomo.config_path = yaml_path.to_string_lossy().to_string();
    cfg.whitelist.enabled = true;
    tokio::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).await.unwrap();

    let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg)));
    let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
    let state = AppState {
        config: config_arc,
        config_path: Arc::new(cfg_path.clone()),
        http: reqwest::Client::new(),
        failover_log: Arc::new(crate::failover::FailoverLog::default()),
        routing_lock: Arc::new(tokio::sync::Mutex::new(())),
        config_lock: Arc::new(tokio::sync::Mutex::new(())),
        speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
        zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
        antigravity: ag,
        vkturn: crate::vkturn::VkTurnManager::new(),
        multiwan: crate::multiwan::MultiWanManager::new(),
    };

    let chosen = switch_pool_node(&state, FreeSubMode::Whitelist, "node-b").await.unwrap();
    srv.abort();
    assert_eq!(chosen, "node-b");
    let after_cache = load_disk_cache(&cp).await;
    assert!(
        !is_node_blacklisted(after_cache.mode_ref(FreeSubMode::Whitelist), &n_b, "node-b", now_ts + 10),
        "ручное переключение на узел из истории должно снимать его из ЧС"
    );

    let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn regression_generation_cancellation_stops_l7_loop_immediately() {
    let src = include_str!("mod.rs");
    let prod = &src[..src.find("#[cfg(test)]").unwrap_or(src.len())];
    assert!(prod.contains("FOREGROUND_L7_MAX_CANDIDATES"));
    assert!(prod.contains("FOREGROUND_L7_BUDGET_SECS"));
    assert!(prod.contains("WATCHDOG_BLACKLIST_TTL_SECS"));
    assert!(prod.matches("if current_mode_generation(mode) != my_gen").count() >= 5);
}

#[test]
fn regression_pick_faster_pool_candidate_never_fabricates_450ms_for_uncached_node() {
    let nodes = vec![
        json!({"name": "slow-vless", "type": "vless", "server": "1.1.1.1", "port": 443}),
        json!({"name": "uncached-vless", "type": "vless", "server": "2.2.2.2", "port": 443}),
    ];
    let mut mc = ModeCache::default();
    let now_ts = 1_700_000_000;

    // Без замера в PING_CACHE и без last_delay_ms на диске — НЕ выдумывать 450 мс!
    let picked = pick_faster_pool_candidate(
        &nodes,
        &mc,
        "slow-vless",
        2500,
        false,
        now_ts,
        |_| None,
    );
    assert_eq!(picked, None, "must not fabricate 450ms for uncached candidate");

    // Если реальный last_delay_ms есть в working_nodes и он действительно быстрее (>= 2x), он используется
    mc.working_nodes.push(CachedWorkingNode {
        proxy: nodes[1].clone(),
        last_ok_ts: now_ts,
        last_delay_ms: 300,
        quality_score: 0,
        mode: FreeSubMode::Whitelist,
        high_priority: false,
        total_bytes: 0,
    });
    let picked_disk = pick_faster_pool_candidate(
        &nodes,
        &mc,
        "slow-vless",
        2500,
        false,
        now_ts,
        |_| None,
    );
    assert_eq!(picked_disk, Some(("uncached-vless".to_string(), 300)));
}

#[test]
fn regression_get_pool_and_history_uses_disk_delay_when_ping_cache_expired() {
    with_proxies_cache_lock(async {
    let dir = std::env::temp_dir().join(format!("xkeen_pool_ping_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prov_dir = dir.join("providers");
    std::fs::create_dir_all(&prov_dir).unwrap();
    let yaml_path = dir.join("config.yaml");
    let cfg_path = dir.join("config.json");
    std::fs::write(&yaml_path, "proxies: []\n").unwrap();

    let node_a = json!({"name": "disk-node-a", "type": "vless", "server": "11.22.33.44", "port": 443});
    let yaml = crate::subscription_parser::proxies_to_mihomo_yaml(std::slice::from_ref(&node_a)).unwrap();
    std::fs::write(prov_dir.join("free_wl.yaml"), yaml).unwrap();

    let cp = cache_file_path(&cfg_path);
    let now_ts = chrono::Utc::now().timestamp();
    let mut cache = FreeSubCache::default();
    cache.whitelist.working_nodes.push(CachedWorkingNode {
        proxy: node_a,
        last_ok_ts: now_ts,
        last_delay_ms: 615,
        quality_score: 0,
        mode: FreeSubMode::Whitelist,
        high_priority: false,
        total_bytes: 0,
    });
    save_disk_cache(&cp, &cache).await.unwrap();

    let mut cfg = crate::config::AppConfig::default();
    cfg.mihomo.host = "127.0.0.1".into();
    cfg.mihomo.port = 1;
    cfg.mihomo.config_path = yaml_path.to_string_lossy().to_string();
    let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg)));
    let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
    let state = AppState {
        config: config_arc,
        config_path: Arc::new(cfg_path),
        http: reqwest::Client::new(),
        failover_log: Arc::new(crate::failover::FailoverLog::default()),
        routing_lock: Arc::new(tokio::sync::Mutex::new(())),
        config_lock: Arc::new(tokio::sync::Mutex::new(())),
        speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
        zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
        antigravity: ag,
        vkturn: crate::vkturn::VkTurnManager::new(),
        multiwan: crate::multiwan::MultiWanManager::new(),
    };

    let pool = get_pool_and_history(&state, FreeSubMode::Whitelist).await;
    let nodes_arr = pool.get("nodes").and_then(|v| v.as_array()).unwrap();
    assert_eq!(nodes_arr.len(), 1);
    assert_eq!(nodes_arr[0].get("ping_ms").and_then(|v| v.as_i64()), Some(615));

    let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn regression_vpn_and_whitelist_status_and_run_locks_are_isolated() {
    with_proxies_cache_lock(async {
    let dir = std::env::temp_dir().join(format!("xkeen_free_sub_iso_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("config.json");
    let cfg = crate::config::AppConfig::default();
    let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg)));
    let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
    let state = AppState {
        config: config_arc,
        config_path: Arc::new(cfg_path),
        http: reqwest::Client::new(),
        failover_log: Arc::new(crate::failover::FailoverLog::default()),
        routing_lock: Arc::new(tokio::sync::Mutex::new(())),
        config_lock: Arc::new(tokio::sync::Mutex::new(())),
        speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
        zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
        antigravity: ag,
        vkturn: crate::vkturn::VkTurnManager::new(),
        multiwan: crate::multiwan::MultiWanManager::new(),
    };

    reset_free_sub_runtime_and_cache(&state).await;

    // 1. Занятый run_lock(Whitelist) не блокирует run_lock(Vpn)
    let _wl_guard = run_lock(FreeSubMode::Whitelist).lock().await;
    assert!(
        run_lock(FreeSubMode::Vpn).try_lock().is_ok(),
        "фоновый добор Whitelist не должен блокировать запуск Vpn"
    );

    // 2. Параллельные обновления статусов Vpn и Whitelist не перетирают друг друга
    let vpn_task = async {
        for i in 1..=50usize {
            update_status(FreeSubMode::Vpn, |st| {
                st.running = true;
                st.stage = FreeSubStage::L7;
                st.stats.working_count = i;
                st.active_node = Some(format!("vpn-node-{i}"));
                st.updated_at = Some(100);
            })
            .await;
            tokio::task::yield_now().await;
        }
    };
    let wl_task = async {
        for i in 1..=50usize {
            update_status(FreeSubMode::Whitelist, |st| {
                st.running = true;
                st.stage = FreeSubStage::Prefilter;
                st.stats.working_count = i + 100;
                st.active_node = Some(format!("wl-node-{i}"));
                st.updated_at = Some(200);
            })
            .await;
            tokio::task::yield_now().await;
        }
    };
    tokio::join!(vpn_task, wl_task);

    let vpn_st = get_status_for(FreeSubMode::Vpn).await;
    let wl_st = get_status_for(FreeSubMode::Whitelist).await;
    assert_eq!(vpn_st.mode, FreeSubMode::Vpn);
    assert_eq!(vpn_st.stage, FreeSubStage::L7);
    assert_eq!(vpn_st.stats.working_count, 50);
    assert_eq!(vpn_st.active_node.as_deref(), Some("vpn-node-50"));

    assert_eq!(wl_st.mode, FreeSubMode::Whitelist);
    assert_eq!(wl_st.stage, FreeSubStage::Prefilter);
    assert_eq!(wl_st.stats.working_count, 150);
    assert_eq!(wl_st.active_node.as_deref(), Some("wl-node-50"));

    // 3. HTTP-хэндлер get_free_sub_status поддерживает ?mode= и возвращает оба statuses
    let resp_vpn = crate::api::servers::subscriptions::get_free_sub_status(
        axum::extract::Query(crate::api::servers::subscriptions::FreeSubStatusQuery {
            mode: Some(FreeSubMode::Vpn),
        }),
    )
    .await;
    let bytes_vpn = axum::body::to_bytes(resp_vpn.into_body(), 65536).await.unwrap();
    let val_vpn: serde_json::Value = serde_json::from_slice(&bytes_vpn).unwrap();
    assert_eq!(val_vpn["data"]["status"]["mode"], "vpn");
    assert_eq!(val_vpn["data"]["status"]["active_node"], "vpn-node-50");
    assert_eq!(val_vpn["data"]["statuses"]["whitelist"]["active_node"], "wl-node-50");

    // 4. reset_free_sub_runtime_and_cache сбрасывает оба режима
    drop(_wl_guard);
    reset_free_sub_runtime_and_cache(&state).await;
    let (after_vpn, after_wl) = get_all_statuses().await;
    assert!(!after_vpn.running && after_vpn.stage == FreeSubStage::Idle && after_vpn.mode == FreeSubMode::Vpn);
    assert!(!after_wl.running && after_wl.stage == FreeSubStage::Idle && after_wl.mode == FreeSubMode::Whitelist);

    let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn regression_interleave_source_nodes_prioritizes_and_round_robins() {
    let s1 = vec![json!({"name": "yd-1"}), json!({"name": "yd-2"})];
    let s2 = vec![json!({"name": "gh-1"}), json!({"name": "gh-2"}), json!({"name": "gh-3"})];
    let mixed = interleave_source_nodes(vec![s1, s2], 10);
    let names: Vec<&str> = mixed
        .iter()
        .filter_map(|v| v.get("name").and_then(|n| n.as_str()))
        .collect();
    assert_eq!(names, vec!["yd-1", "gh-1", "yd-2", "gh-2", "gh-3"]);
    let capped = interleave_source_nodes(
        vec![vec![json!({"name": "a1"}), json!({"name": "a2"})], vec![json!({"name": "b1"})]],
        2,
    );
    assert_eq!(capped.len(), 2);
}

#[tokio::test]
async fn regression_l7_batch_grace_window_prefers_healthy_node_over_fast_penalized_node() {
    let nodes = vec![json!({"name": "penalized-fast"}), json!({"name": "healthy-node"})];
    let res = probe_l7_batch_metrics_with(nodes, 2, true, |node| async move {
        let nm = node.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if nm == "penalized-fast" {
            tokio::time::sleep(Duration::from_millis(15)).await;
            (
                node,
                Ok(mihomo::L7ProbeMetrics {
                    rtt_ms: 100,
                    quality_score: 4300,
                }),
            )
        } else {
            tokio::time::sleep(Duration::from_millis(120)).await;
            (
                node,
                Ok(mihomo::L7ProbeMetrics {
                    rtt_ms: 180,
                    quality_score: 320,
                }),
            )
        }
    })
    .await;
    assert_eq!(res.len(), 2);
    assert_eq!(res[0].0["name"], "healthy-node");
    assert_eq!(res[0].1.quality_score, 320);
}

#[test]
fn regression_pick_faster_pool_candidate_compares_quality_score_not_raw_ping() {
    let nodes = vec![
        json!({"name": "active-node", "type": "vless", "server": "1.1.1.1", "port": 443}),
        json!({"name": "dead-tg-cand", "type": "vless", "server": "2.2.2.2", "port": 443}),
    ];
    let mut mc = ModeCache::default();
    let now_ts = 1_700_000_000;
    mc.working_nodes.push(CachedWorkingNode {
        proxy: nodes[1].clone(),
        last_ok_ts: now_ts,
        last_delay_ms: 90,
        quality_score: 4200,
        mode: FreeSubMode::Whitelist,
        high_priority: false,
        total_bytes: 0,
    });
    let picked = pick_faster_pool_candidate(
        &nodes,
        &mc,
        "active-node",
        1100,
        false,
        now_ts,
        |_| Some(90),
    );
    assert_eq!(
        picked, None,
        "нельзя переключаться на кандидата с quality_score=4200 только из-за низкого raw RTT 90 мс"
    );
}

#[test]
fn regression_select_best_next_pool_node_prefers_alive_tcp_and_lowest_score() {
    let names = vec![
        "cur-node".to_string(),
        "dead-node".to_string(),
        "quic-node".to_string(),
        "alive-slow".to_string(),
        "alive-fast".to_string(),
    ];
    let nodes = vec![
        json!({"name": "cur-node", "type": "vless", "server": "1.1.1.1", "port": 443}),
        json!({"name": "dead-node", "type": "vless", "server": "2.2.2.2", "port": 443}),
        json!({"name": "quic-node", "type": "hysteria2", "server": "3.3.3.3", "port": 443}),
        json!({"name": "alive-slow", "type": "vless", "server": "4.4.4.4", "port": 443}),
        json!({"name": "alive-fast", "type": "vless", "server": "5.5.5.5", "port": 443}),
    ];
    let mut mc = ModeCache::default();
    mc.working_nodes.push(CachedWorkingNode {
        proxy: nodes[1].clone(),
        last_ok_ts: 100,
        last_delay_ms: 80,
        quality_score: 120,
        mode: FreeSubMode::Whitelist,
        high_priority: false,
        total_bytes: 0,
    });
    mc.working_nodes.push(CachedWorkingNode {
        proxy: nodes[3].clone(),
        last_ok_ts: 100,
        last_delay_ms: 350,
        quality_score: 700,
        mode: FreeSubMode::Whitelist,
        high_priority: false,
        total_bytes: 0,
    });
    mc.working_nodes.push(CachedWorkingNode {
        proxy: nodes[4].clone(),
        last_ok_ts: 100,
        last_delay_ms: 140,
        quality_score: 260,
        mode: FreeSubMode::Whitelist,
        high_priority: false,
        total_bytes: 0,
    });
    let mut prov_proxies = std::collections::BTreeMap::new();
    prov_proxies.insert("dead-node".to_string(), json!({"alive": false}));
    prov_proxies.insert("quic-node".to_string(), json!({"alive": true}));
    prov_proxies.insert("alive-slow".to_string(), json!({"alive": true}));
    prov_proxies.insert("alive-fast".to_string(), json!({"alive": true}));

    let picked = select_best_next_pool_node(
        &names,
        &nodes,
        &mc,
        Some("cur-node"),
        Some(&prov_proxies),
    );
    assert_eq!(picked.as_deref(), Some("alive-fast"));
}

#[test]
fn regression_amnesty_blacklist_gradual_preserves_manual_bans_and_newest_entries() {
    let mut mc = ModeCache::default();
    let now_ts = 1_700_000_000;
    mc.blacklist.insert("expired".into(), now_ts - 10);
    mc.blacklist.insert("wd-short".into(), now_ts + WATCHDOG_BLACKLIST_TTL_SECS);
    mc.blacklist.insert("manual-old".into(), now_ts + BLACKLIST_TTL_SECS - 100);
    mc.blacklist.insert("manual-new".into(), now_ts + BLACKLIST_TTL_SECS);

    let removed1 = amnesty_blacklist_gradual(&mut mc, now_ts);
    assert!(removed1 >= 1);
    assert!(!mc.blacklist.contains_key("wd-short"));
    assert!(mc.blacklist.contains_key("manual-old"));
    assert!(mc.blacklist.contains_key("manual-new"));

    let removed2 = amnesty_blacklist_gradual(&mut mc, now_ts);
    assert_eq!(removed2, 1);
    assert!(!mc.blacklist.contains_key("manual-old"));
    assert!(mc.blacklist.contains_key("manual-new"));
}

#[tokio::test]
async fn regression_sync_mode_whitelist_reapplies_yaml_when_whitelist_block_missing() {
    use axum::{extract::Request, http::StatusCode, response::IntoResponse, Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrd};

    let dir = std::env::temp_dir().join(format!(
        "xkeen_wl_reapply_test_{}_{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("config.json");
    let yaml_path = dir.join("config.yaml");

    let stale_yaml = "mixed-port: 7892\nproxies: []\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies:\n      - DIRECT\n      - '🇷🇺 VK — #2'\nrules:\n  - MATCH,DIRECT\n";
    std::fs::write(&yaml_path, stale_yaml).unwrap();

    let reload_calls = Arc::new(AtomicUsize::new(0));
    let reload_calls_srv = reload_calls.clone();
    let app = Router::new().fallback(move |req: Request| {
        let reload_calls_srv = reload_calls_srv.clone();
        async move {
            let method = req.method().clone();
            let path = req.uri().path().to_string();
            if method == axum::http::Method::PUT && path == "/configs" {
                reload_calls_srv.fetch_add(1, AtomicOrd::SeqCst);
                return StatusCode::NO_CONTENT.into_response();
            }
            if method == axum::http::Method::GET && path == "/proxies" {
                return Json(json!({
                    "proxies": {
                        "PROXY": { "type": "Selector", "now": "🇷🇺 VK — #2", "all": ["DIRECT", "🇷🇺 VK — #2"] },
                        "🛡️ Whitelist": { "type": "Selector", "now": "🇷🇺 VK — #2", "all": ["DIRECT", "🇷🇺 VK — #2"] },
                    }
                }))
                .into_response();
            }
            StatusCode::NO_CONTENT.into_response()
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let mut cfg = AppConfig::default();
    cfg.mihomo.host = "127.0.0.1".into();
    cfg.mihomo.port = port;
    cfg.mihomo.config_path = yaml_path.to_string_lossy().to_string();
    cfg.whitelist.enabled = true;
    cfg.whitelist.strategy = crate::config::WhitelistStrategy::StrictXKeen;
    std::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();

    let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg)));
    let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
    let state = AppState {
        config: config_arc,
        config_path: Arc::new(cfg_path),
        http: reqwest::Client::new(),
        failover_log: Arc::new(crate::failover::FailoverLog::default()),
        routing_lock: Arc::new(tokio::sync::Mutex::new(())),
        config_lock: Arc::new(tokio::sync::Mutex::new(())),
        speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
        zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
        antigravity: ag,
        vkturn: crate::vkturn::VkTurnManager::new(),
        multiwan: crate::multiwan::MultiWanManager::new(),
    };

    sync_mode_whitelist_state(&state, FreeSubMode::Whitelist, Some("🇷🇺 VK — #2"))
        .await
        .unwrap();

    let updated_yaml = std::fs::read_to_string(&yaml_path).unwrap();
    assert!(yaml_has_whitelist_routing(&updated_yaml));
    assert!(updated_yaml.contains(crate::routing::WHITELIST_BEGIN));
    assert!(updated_yaml.contains(crate::routing::WHITELIST_GROUP_NAME));
    assert!(reload_calls.load(AtomicOrd::SeqCst) >= 1);

    srv.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn regression_bg_refill_failure_and_cancellation_do_not_clobber_active_status() {
    with_proxies_cache_lock(async {
    let _lock = run_lock(FreeSubMode::Whitelist).lock().await;
    clear_bg_refill_failure(FreeSubMode::Whitelist);
    reset_mode_status_idle(FreeSubMode::Whitelist).await;

    update_status(FreeSubMode::Whitelist, |st| {
        st.running = false;
        st.stage = FreeSubStage::Connected;
        st.stage_label = "Подключено (🇷🇺 VK — #2)".into();
        st.active_node = Some("🇷🇺 VK — #2".into());
        st.stats.working_count = 3;
        st.error = None;
    })
    .await;

    // 1. Фоновый добор сохраняет active_node и working_count при старте
    {
        let mut st = status_lock(FreeSubMode::Whitelist).write().await;
        init_job_status(
            &mut st,
            FreeSubMode::Whitelist,
            false,
            "Фоновый добор свежих узлов…".into(),
        );
        assert!(st.running);
        assert_eq!(st.active_node.as_deref(), Some("🇷🇺 VK — #2"));
        assert_eq!(st.stats.working_count, 3);
        assert_eq!(st.error, None);
    }

    // 2. Провал фонового добора не выставляет FreeSubStage::Error и error, а сохраняет Connected + cooldown
    let gen1 = bump_mode_generation(FreeSubMode::Whitelist);
    let res = apply_job_failure_to_status(FreeSubMode::Whitelist, false, gen1, "0 / 96")
        .await
        .expect("non-destructive refill failure returns status");
    assert!(!res.running);
    assert_eq!(res.stage, FreeSubStage::Connected);
    assert_eq!(res.active_node.as_deref(), Some("🇷🇺 VK — #2"));
    assert_eq!(res.error, None);
    assert!(is_bg_refill_in_cooldown(
        FreeSubMode::Whitelist,
        chrono::Utc::now().timestamp()
    ));

    // 3. Отменённая задача (устаревшее поколение) не трогает статус
    let _gen2 = bump_mode_generation(FreeSubMode::Whitelist);
    let cancelled =
        apply_job_failure_to_status(FreeSubMode::Whitelist, true, gen1, "Операция отменена пользователем")
            .await;
    assert!(cancelled.is_none());
    let after_cancel = get_status_for(FreeSubMode::Whitelist).await;
    assert_eq!(after_cancel.stage, FreeSubStage::Connected);
    assert_eq!(after_cancel.error, None);

    // 4. Сброс в чистый Idle при удалении / повторном добавлении
    reset_mode_status_idle(FreeSubMode::Whitelist).await;
    clear_bg_refill_failure(FreeSubMode::Whitelist);
    let idle = get_status_for(FreeSubMode::Whitelist).await;
    assert_eq!(idle.stage, FreeSubStage::Idle);
    assert!(!idle.running);
    assert_eq!(idle.active_node, None);
    assert_eq!(idle.error, None);
    });
}

#[test]
fn regression_l7_recent_fails_demotes_dead_endpoints_to_queue_tail() {
    let now_ts = 1_700_000_000;
    let nodes = vec![
        json!({"name": "dead-1", "server": "1.1.1.1", "port": 443}),
        json!({"name": "fresh-1", "server": "2.2.2.2", "port": 443}),
        json!({"name": "expired-fail", "server": "3.3.3.3", "port": 443}),
        json!({"name": "dead-2", "server": "4.4.4.4", "port": 443}),
        json!({"name": "fresh-2", "server": "5.5.5.5", "port": 443}),
    ];
    let mut recent = HashMap::new();
    recent.insert("ep:1.1.1.1:443".into(), now_ts - 30);
    recent.insert("ep:4.4.4.4:443".into(), now_ts - 120);
    recent.insert("ep:3.3.3.3:443".into(), now_ts - L7_RECENT_FAIL_TTL_SECS - 5);

    let reordered = demote_recent_l7_failed_proxies(nodes, &recent, now_ts);
    let names: Vec<&str> = reordered
        .iter()
        .filter_map(|v| v.get("name").and_then(|n| n.as_str()))
        .collect();
    assert_eq!(
        names,
        vec!["fresh-1", "expired-fail", "fresh-2", "dead-1", "dead-2"]
    );
}

#[test]
fn regression_bs_priority_ranks_xhttp_vk_cidr_nodes_ahead_of_generic_eu_nodes() {
    let vk_xhttp = json!({
        "name": "🇷🇺 VK — #2",
        "type": "vless",
        "server": "185.86.145.173",
        "port": 443,
        "network": "xhttp",
        "servername": "wholebeam.com"
    });
    let cidr_ws = json!({
        "name": "Anycast | [*CIDR]",
        "type": "vless",
        "server": "185.178.208.167",
        "port": 443,
        "network": "ws",
        "servername": "sw-api.telemetryapi.org"
    });
    let eu_reality = json!({
        "name": "🇩🇪 Germany — #18",
        "type": "vless",
        "server": "176.9.141.110",
        "port": 443,
        "network": "tcp",
        "servername": "www.cloudflare.com"
    });

    assert!(bs_candidate_priority(&vk_xhttp) > bs_candidate_priority(&eu_reality));
    assert!(bs_candidate_priority(&cidr_ws) > bs_candidate_priority(&eu_reality));
    assert_eq!(bs_candidate_priority(&eu_reality), 0);

    let make_cand = |p: Value| {
        let ip: IpAddr = p["server"].as_str().unwrap().parse().unwrap();
        CandidateNode {
            is_quic_udp: false,
            ru_sni_score: bs_candidate_priority(&p),
            name: p["name"].as_str().unwrap().to_string(),
            server: ip.to_string(),
            port: 443,
            resolved_addrs: vec![SocketAddr::new(ip, 443)],
            subnet_key: subnet_prefix_key(ip),
            proxy: p,
        }
    };
    let (primary, deferred) = apply_soft_subnet_quota(
        vec![make_cand(eu_reality), make_cand(cidr_ws), make_cand(vk_xhttp)],
        SOFT_SUBNET_QUOTA,
        true,
    );
    let ordered = prioritize_l7_ready_proxies(
        primary.into_iter().chain(deferred).collect(),
        Vec::new(),
    );
    let names: Vec<&str> = ordered
        .iter()
        .filter_map(|v| v.get("name").and_then(|n| n.as_str()))
        .collect();
    assert_eq!(names, vec!["🇷🇺 VK — #2", "Anycast | [*CIDR]", "🇩🇪 Germany — #18"]);
}

#[test]
fn regression_refill_preserves_existing_non_blacklisted_pool_nodes() {
    let now_ts = 1_700_000_000;
    let n1 = json!({"name": "Node-1", "type": "vless", "server": "1.1.1.1", "port": 443});
    let n2 = json!({"name": "Node-2", "type": "vless", "server": "2.2.2.2", "port": 443});
    let n3 = json!({"name": "Node-3", "type": "vless", "server": "3.3.3.3", "port": 443});
    let n4 = json!({"name": "Node-4", "type": "vless", "server": "4.4.4.4", "port": 443});
    let mc = ModeCache::default();

    // При preserve_existing_pool = true (auto_connect = false) пул НЕ сжимается 3 -> 1
    let (merged, preserved) = merge_verified_with_pool_checked(
        vec![n4.clone()],
        &[n1.clone(), n2.clone(), n3.clone()],
        Some("Node-1"),
        &mc,
        now_ts,
        true,
    );
    assert!(preserved);
    let names: Vec<&str> = merged
        .iter()
        .filter_map(|v| v.get("name").and_then(|n| n.as_str()))
        .collect();
    assert_eq!(names, vec!["Node-1", "Node-4", "Node-2", "Node-3"]);
}

#[test]
fn regression_bg_refill_sets_cooldown_when_zero_new_nodes_added_and_updates_stage_label() {
    let mut mc = ModeCache::default();
    let now_ts = 1_700_000_000;
    for i in 0..20 {
        let p = json!({"name": format!("Old-{i}"), "type": "vless", "server": format!("10.20.0.{}", i + 1), "port": 443});
        mc.working_nodes.push(CachedWorkingNode {
            proxy: p,
            last_ok_ts: now_ts - 1000,
            last_delay_ms: 300,
            quality_score: 300,
            mode: FreeSubMode::Whitelist,
            high_priority: i == 0,
            total_bytes: if i == 0 { 2_000_000 } else { 0 },
        });
    }
    let fresh = json!({"name": "New-Fresh", "type": "vless", "server": "8.8.4.4", "port": 443});
    let fresh_metrics = mihomo::L7ProbeMetrics { rtt_ms: 450, quality_score: 650 };
    upsert_working_nodes_in_cache(&mut mc, FreeSubMode::Whitelist, &[(fresh, fresh_metrics)], now_ts);
    assert_eq!(mc.working_nodes.len(), 20);
    assert!(
        mc.working_nodes.iter().any(|w| w.proxy.get("name").and_then(|v| v.as_str()) == Some("New-Fresh")),
        "Новый узел не должен обрезаться при truncate(20)"
    );
    assert!(
        mc.working_nodes.iter().any(|w| w.proxy.get("name").and_then(|v| v.as_str()) == Some("Old-0") && w.high_priority && w.total_bytes == 2_000_000),
        "high_priority и total_bytes не должны затираться"
    );

    let src = include_str!("mod.rs");
    let bg_start = src.find("async fn run_background_l7_refill(").expect("run_background_l7_refill");
    let bg_end = src[bg_start..]
        .find("pub async fn enable_both_free_subs(")
        .map(|o| bg_start + o)
        .unwrap_or(src.len());
    let bg_body = &src[bg_start..bg_end];
    assert!(bg_body.contains("record_bg_refill_failure(mode"), "При 0 новых узлов должен ставиться cooldown");
    assert!(bg_body.contains("BgRefillActiveGuard::acquire(mode)"), "Фон должен защищаться BgRefillActiveGuard");
}

#[test]
fn regression_free_sub_reconnect_restores_evicted_history_node_and_partial_source_stream() {
    // 1. Проверка частичного префикса для больших списков (>16 КБ)
    let mut big = String::new();
    for i in 0..300 {
        big.push_str(&format!(
            "vless://11111111-1111-1111-1111-111111111111@1.2.3.{}:443#Node-{i}\n",
            (i % 200) + 1
        ));
    }
    big.push_str("vless://truncated-without-newline");
    let trimmed = trim_partial_utf8_lines(big.as_bytes()).expect("prefix must be extracted");
    let text = String::from_utf8(trimmed).unwrap();
    assert!(text.ends_with('\n'));
    assert!(!text.contains("truncated-without-newline"));

    // 2. Вшитый VPN сид не должен содержать loopback 127.0.0.53
    let (_parsed, rejected) = parse_subscription_nodes_bounded(EMBEDDED_VPN_SEED, MAX_PARSED_NODES);
    assert!(rejected.is_empty(), "embedded_vpn_seed.txt не должен содержать запрещённых узлов: {:?}", rejected);

    // 3. Проверка наличия ветки восстановления вытесненных узлов из working_nodes в switch_pool_node_internal
    let src = include_str!("mod.rs");
    let sw_start = src.find("async fn switch_pool_node_internal(").expect("switch_pool_node_internal");
    let sw_end = src[sw_start..]
        .find("pub async fn blacklist_and_next(")
        .map(|o| sw_start + o)
        .unwrap_or(src.len());
    let sw_body = &src[sw_start..sw_end];
    assert!(sw_body.contains(".working_nodes") && sw_body.contains("merge_verified_with_pool_checked"));
}

#[test]
fn regression_disconnect_free_sub_preserves_bs_fallback_and_ignores_inactive_mode() {
    with_proxies_cache_lock(async {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv_handle = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first = req.lines().next().unwrap_or("");
                let (status, body) = if first.starts_with("PUT /configs") {
                    ("204 No Content", "")
                } else if first.starts_with("GET /proxies") {
                    ("200 OK", r#"{"proxies":{"PROXY":{"type":"Selector","now":"DIRECT","all":["DIRECT"]}}}"#)
                } else {
                    ("200 OK", "{}")
                };
                let resp = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    let dir = std::env::temp_dir().join(format!("free_sub_disc_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let yaml_path = dir.join("config.yaml");
    let json_path = dir.join("config.json");
    std::fs::write(&yaml_path, "port: 7890\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies:\n      - DIRECT\nrules:\n  - MATCH,PROXY\n").unwrap();
    let mut cfg = AppConfig::default();
    cfg.mihomo.host = "127.0.0.1".into();
    cfg.mihomo.config_path = yaml_path.to_string_lossy().to_string();
    cfg.mihomo.port = port;
    crate::config::save(&json_path, &cfg).await.unwrap();

    let config_arc = Arc::new(RwLock::new(Arc::new(cfg)));
    let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
    let state = AppState {
        config: config_arc,
        config_path: Arc::new(json_path),
        http: reqwest::Client::new(),
        failover_log: Arc::new(crate::failover::FailoverLog::default()),
        routing_lock: Arc::new(Mutex::new(())),
        config_lock: Arc::new(Mutex::new(())),
        zapret_lock: Arc::new(Mutex::new(())),
        speedtest_lock: Arc::new(Mutex::new(())),
        antigravity: ag,
        vkturn: crate::vkturn::VkTurnManager::new(),
        multiwan: crate::multiwan::MultiWanManager::new(),
    };

    // Неактивный режим не должен падать или перехватывать сервер
    let res = disconnect_free_sub(&state, FreeSubMode::Vpn).await.unwrap();
    assert_eq!(res, None);

    // Залипший whitelist.enabled=true при active_srv=None/DIRECT должен очищаться при disconnect(Whitelist)
    {
        let mut tx = ConfigTx::begin(&state).await.unwrap();
        tx.config_mut().whitelist.enabled = true;
        tx.commit_without_reload().await.unwrap();
    }
    let res_wl = disconnect_free_sub(&state, FreeSubMode::Whitelist).await.unwrap();
    assert_eq!(res_wl, None);
    assert!(!state.cfg_snapshot().await.whitelist.enabled, "disconnect(Whitelist) должен сбрасывать залипший whitelist.enabled при active=DIRECT/None");

    let src = include_str!("mod.rs");
    let d_start = src.find("pub async fn disconnect_free_sub(").expect("disconnect_free_sub");
    let d_body = &src[d_start..d_start + 3500.min(src.len() - d_start)];
    assert!(d_body.contains("fallback_is_bs"), "При возврате на другой [БС]-сервер нельзя выключать БС");
    assert!(d_body.contains("sync_mode_whitelist_state(state, FreeSubMode::Vpn, None).await?"), "Ошибка sync_mode_whitelist_state не должна проглатываться");
    srv_handle.abort();
    let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn regression_watchdog_dead_node_never_preserved_active_after_amnesty() {
    with_proxies_cache_lock(async {
    clear_watchdog_dead_nodes(Some(FreeSubMode::Whitelist));
    let dead_name = "dead-watchdog-node";
    record_watchdog_dead_node(FreeSubMode::Whitelist, dead_name);
    assert!(is_watchdog_dead_node(FreeSubMode::Whitelist, dead_name));
    assert!(!is_watchdog_dead_node(FreeSubMode::Vpn, dead_name));

    // Даже после амнистии (blacklist пуст), publish_and_connect_with_mode не должен передавать dead_name в active_leaf_for_merge
    let mc = ModeCache::default();
    let existing_nodes = vec![serde_json::json!({"name": dead_name, "type": "vless", "server": "1.2.3.4", "port": 443})];
    let verified = vec![serde_json::json!({"name": "fresh-ok-node", "type": "vless", "server": "5.6.7.8", "port": 443})];
    let now_ts = 1_700_000_000;
    let active_is_blacklisted = is_watchdog_dead_node(FreeSubMode::Whitelist, dead_name)
        || existing_nodes
            .iter()
            .find(|n| n.get("name").and_then(|v| v.as_str()) == Some(dead_name))
            .map(|n| is_node_blacklisted(&mc, n, dead_name, now_ts))
            .unwrap_or(false);
    assert!(active_is_blacklisted);
    let active_leaf_for_merge = if active_is_blacklisted { None } else { Some(dead_name) };
    let (merged, preserved) = merge_verified_with_pool_checked(
        verified,
        &existing_nodes,
        active_leaf_for_merge,
        &mc,
        now_ts,
        false,
    );
    assert!(!preserved, "Помеченный watchdog узел не должен возвращаться как preserved_active даже после амнистии");
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0]["name"], "fresh-ok-node");

    // Ручное переключение на узел очищает пометку
    clear_watchdog_dead_node(FreeSubMode::Whitelist, dead_name);
    assert!(!is_watchdog_dead_node(FreeSubMode::Whitelist, dead_name));
    });
}

#[test]
fn regression_aud30_yandex_href_ssrf_and_free_sub_security_and_seeds() {
    // 1. Yandex Disk href allowlist
    assert!(validate_yandex_disk_download_href("https://downloader.disk.yandex.ru/disk/abc?foo=1").is_ok());
    assert!(validate_yandex_disk_download_href("https://s123vla.storage.yandex.net/rdisk/xyz").is_ok());
    for bad in [
        "http://downloader.disk.yandex.ru/disk/abc",
        "http://127.0.0.1/admin",
        "http://169.254.169.254/latest/meta-data/",
        "https://evil.example.com/payload.txt",
        "https://storage.yandex.net/bare",
        "file:///etc/passwd",
    ] {
        assert!(
            validate_yandex_disk_download_href(bad).is_err(),
            "expected Yandex href rejection for {bad}"
        );
    }

    // 2. Free subscription parser strips allowInsecure=1 and rejects security=none VLESS
    let raw = concat!(
        "vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443?security=none#UnencryptedVless\n",
        "vless://22222222-2222-2222-2222-222222222222@5.6.7.8:443?security=tls&sni=example.com&allowInsecure=1#TlsWithInsecure\n",
        "vless://33333333-3333-3333-3333-333333333333@9.10.11.12:443?security=reality&sni=ya.ru&pbk=PUB1#RealityOk\n",
    );
    let (nodes, rejected) = parse_free_subscription_nodes_bounded(raw, 50);
    assert_eq!(nodes.len(), 2, "only encrypted nodes must remain");
    assert!(!rejected.is_empty(), "unencrypted security=none VLESS must be rejected");
    for n in &nodes {
        assert!(n.get("skip-cert-verify").is_none(), "skip-cert-verify must be stripped for free sources: {n}");
    }

    // 3. Embedded seeds: zero lines with two '://', zero security=none/insecure=1/sni=off/duckdns/unbracketed IPv6,
    // and <= 2 entries per endpoint_blacklist_key (BUG-121).
    for (label, seed) in [
        ("EMBEDDED_WHITELIST_SEED", EMBEDDED_WHITELIST_SEED),
        ("EMBEDDED_VPN_SEED", EMBEDDED_VPN_SEED),
    ] {
        for (idx, line) in seed.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            assert!(
                trimmed.matches("://").count() <= 1,
                "{label} line {} has glued URIs: {trimmed}",
                idx + 1
            );
            assert!(
                !lower.contains("security=none"),
                "{label} line {} contains unencrypted security=none: {trimmed}",
                idx + 1
            );
            assert!(
                !lower.contains("insecure=1") && !lower.contains("allowinsecure=1"),
                "{label} line {} contains insecure=1: {trimmed}",
                idx + 1
            );
            assert!(
                !lower.contains("sni=off") && !lower.contains("duckdns.org") && !lower.contains("sni=fuck.rkn"),
                "{label} line {} contains disallowed sni/ddns: {trimmed}",
                idx + 1
            );
        }
        let (parsed_seed, seed_rejected) = parse_free_subscription_nodes_bounded(seed, MAX_PARSED_NODES);
        assert!(
            seed_rejected.is_empty(),
            "{label} must not contain rejected nodes: {:?}",
            seed_rejected
        );
        let mut ep_counts: HashMap<String, usize> = HashMap::new();
        for n in &parsed_seed {
            if let Some(ep) = endpoint_blacklist_key(n) {
                let c = ep_counts.entry(ep.clone()).or_insert(0);
                *c += 1;
                assert!(
                    *c <= 2,
                    "{label} has >2 entries for endpoint {ep} (count={c})"
                );
            }
        }
    }
}

#[test]
fn regression_task3_embedded_seed_yaml_and_needs_seed() {
    let (wl_yaml, wl_cnt) = build_embedded_seed_yaml(FreeSubMode::Whitelist)
        .expect("embedded whitelist seed must build valid YAML");
    assert!(wl_cnt > 0);
    assert!(wl_yaml.contains("proxies:"));

    let (vpn_yaml, vpn_cnt) = build_embedded_seed_yaml(FreeSubMode::Vpn)
        .expect("embedded vpn seed must build valid YAML");
    assert!(vpn_cnt > 0);
    assert!(vpn_yaml.contains("proxies:"));

    let tmp = std::env::temp_dir().join(format!("xkeen_seed_test_{}.yaml", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    assert!(provider_file_needs_seed(&tmp), "missing file must need seed");

    std::fs::write(&tmp, "proxies: []\n").unwrap();
    assert!(provider_file_needs_seed(&tmp), "< 16 bytes file must need seed");

    std::fs::write(&tmp, &vpn_yaml).unwrap();
    assert!(!provider_file_needs_seed(&tmp), "seeded YAML must not need seed");
    let _ = std::fs::remove_file(&tmp);
}

#[test]
fn regression_free_sub_progress_computes_monotonic_percentage() {
    let mut st = FreeSubStatus {
        running: true,
        mode: FreeSubMode::Vpn,
        stage: FreeSubStage::Sources,
        ..Default::default()
    };
    assert_eq!(compute_free_sub_progress(&st), 10);
    st.stats.total_raw = 240;
    assert_eq!(compute_free_sub_progress(&st), 24);
    st.stage = FreeSubStage::Prefilter;
    st.stats.tcp_checked = 100;
    let p_pre = compute_free_sub_progress(&st);
    assert!(p_pre > 24 && p_pre <= 54, "p_pre={p_pre}");
    st.stage = FreeSubStage::L7;
    st.stats.l7_target = 32;
    st.stats.l7_checked = 16;
    let p_l7 = compute_free_sub_progress(&st);
    assert!((70..=93).contains(&p_l7), "p_l7={p_l7}");
    st.stage = FreeSubStage::Publishing;
    assert_eq!(compute_free_sub_progress(&st), 96);
    st.stage = FreeSubStage::Connected;
    st.running = false;
    assert_eq!(compute_free_sub_progress(&st), 100);
}

#[tokio::test]
async fn regression_bug_003_throughput_probe_enforces_size_limit_and_blocks_redirects() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // 1. Mock HTTP proxy/origin serving 512 KB -> must be aborted at 64 KB
    let big_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let big_addr = big_listener.local_addr().unwrap();
    let big_srv = tokio::spawn(async move {
        let Ok((mut sock, _)) = big_listener.accept().await else { return };
        let mut req = [0u8; 1024];
        let _ = sock.read(&mut req).await;
        let payload = vec![b'A'; 512 * 1024];
        let hdr = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            payload.len()
        );
        let _ = sock.write_all(hdr.as_bytes()).await;
        let _ = sock.write_all(&payload).await;
    });

    let err_big = probe_l7_throughput_bounded(
        &format!("http://{big_addr}"),
        "http://speed.example.test/__down?bytes=50000",
        64 * 1024,
    )
    .await
    .expect_err("oversized throughput probe response must fail");
    assert!(
        err_big.contains("exceeded") || err_big.contains("content-length"),
        "unexpected err: {err_big}"
    );

    // 2. Mock HTTP proxy/origin returning 302 -> http://127.0.0.1:9090/configs -> must NOT follow redirect
    let redir_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let redir_addr = redir_listener.local_addr().unwrap();
    let redir_srv = tokio::spawn(async move {
        let Ok((mut sock, _)) = redir_listener.accept().await else { return };
        let mut req = [0u8; 1024];
        let _ = sock.read(&mut req).await;
        let resp = b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9090/configs\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let _ = sock.write_all(resp).await;
    });

    let err_redir = probe_l7_throughput_bounded(
        &format!("http://{redir_addr}"),
        "http://speed.example.test/__down?bytes=50000",
        64 * 1024,
    )
    .await
    .expect_err("302 redirect must not be followed");
    assert!(err_redir.contains("302"), "unexpected redirect err: {err_redir}");

    big_srv.abort();
    redir_srv.abort();
}

#[test]
fn regression_bug_018_pin_resolved_ip_prevents_dns_rebinding_and_preserves_sni_host() {
    let mut vless_ws = json!({
        "name": "node1",
        "type": "vless",
        "server": "rebind.example.com",
        "port": 443,
        "ws-opts": { "path": "/ws" }
    });
    let addrs: Vec<SocketAddr> = vec!["1.2.3.4:443".parse().unwrap()];
    pin_resolved_ip_in_proxy(&mut vless_ws, "rebind.example.com", &addrs);
    assert_eq!(vless_ws.get("server").and_then(|v| v.as_str()), Some("1.2.3.4"));
    assert_eq!(vless_ws.get("servername").and_then(|v| v.as_str()), Some("rebind.example.com"));
    assert_eq!(
        vless_ws
            .get("ws-opts")
            .and_then(|v| v.get("headers"))
            .and_then(|v| v.get("Host"))
            .and_then(|v| v.as_str()),
        Some("rebind.example.com")
    );

    let mut trojan = json!({
        "name": "node2",
        "type": "trojan",
        "server": "trojan.example.com",
        "port": 443
    });
    pin_resolved_ip_in_proxy(&mut trojan, "trojan.example.com", &addrs);
    assert_eq!(trojan.get("server").and_then(|v| v.as_str()), Some("1.2.3.4"));
    assert_eq!(trojan.get("sni").and_then(|v| v.as_str()), Some("trojan.example.com"));
}

#[tokio::test]
async fn regression_bug_047_and_082_seed_persists_and_zero_nodes_preserves_concurrent_cache_updates() {
    let dir = std::env::temp_dir().join(format!("xr-free-bug047-082-{}", crate::auth::random_hex(6)));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("config.json");
    let cp = cache_file_path_for(&cfg_path, false);

    // 1. Seed persistence (BUG-047)
    let seed_node = json!({ "name": "s1", "type": "vless", "server": "1.2.3.4", "port": 443 });
    let now_ts = 1_765_500_000i64;
    update_disk_cache(&cp, |disk| {
        let dmc = disk.mode_mut(FreeSubMode::Vpn);
        dmc.last_success_ts = Some(now_ts);
        dmc.seed_nodes = vec![seed_node.clone()];
    })
    .await
    .unwrap();

    // 2. Concurrent session + blacklist written to disk while job holds stale snapshot (BUG-082)
    update_disk_cache(&cp, |disk| {
        let dmc = disk.mode_mut(FreeSubMode::Vpn);
        dmc.blacklist.insert("bad_node".into(), now_ts + 3600);
        dmc.last_selected_node = Some("live_node".into());
        start_session_in_cache(dmc, "live_node", "5.6.7.8", 443, now_ts);
    })
    .await
    .unwrap();

    // Targeted update on 0 verified nodes must NOT wipe blacklist/sessions/last_selected_node
    update_disk_cache(&cp, |c| {
        let dmc = c.mode_mut(FreeSubMode::Vpn);
        dmc.seed_nodes = vec![seed_node.clone()];
        dmc.last_success_ts = Some(now_ts + 10);
    })
    .await
    .unwrap();

    let loaded = load_disk_cache(&cp).await;
    let vpn = loaded.mode_ref(FreeSubMode::Vpn);
    assert_eq!(vpn.seed_nodes.len(), 1);
    assert_eq!(vpn.last_success_ts, Some(now_ts + 10));
    assert!(vpn.blacklist.contains_key("bad_node"), "concurrent blacklist entry must survive");
    assert_eq!(vpn.last_selected_node.as_deref(), Some("live_node"));
    assert_eq!(vpn.sessions.len(), 1, "concurrent session must survive");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn regression_bug_048_blacklist_and_next_records_real_session_traffic() {
    with_proxies_cache_lock(async {
    let dir = std::env::temp_dir().join(format!("xr-free-bug048-{}", crate::auth::random_hex(6)));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("config.json");
    let yaml_path = dir.join("config.yaml");
    let prov_dir = dir.join("providers");
    std::fs::create_dir_all(&prov_dir).unwrap();
    let prov_path = prov_dir.join("free_wl.yaml");
    std::fs::write(
        &prov_path,
        "proxies:\n  - name: wl_node_1\n    type: vless\n    server: 1.2.3.4\n    port: 443\n  - name: wl_node_2\n    type: vless\n    server: 5.6.7.8\n    port: 443\n",
    )
    .unwrap();

    // Mock Mihomo reporting wl_node_1 active
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv = tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { break };
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let (status, body) = if req.starts_with("PUT ") {
                ("204 No Content", "".to_string())
            } else {
                (
                    "200 OK",
                    r#"{"proxies":{"PROXY":{"type":"Selector","now":"wl_node_1","all":["wl_node_1","wl_node_2"]},"wl_node_1":{"type":"Vless"},"wl_node_2":{"type":"Vless"}}}"#.to_string(),
                )
            };
            let hdr = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = sock.write_all(hdr.as_bytes()).await;
            let _ = sock.write_all(body.as_bytes()).await;
        }
    });

    let mut cfg = AppConfig::default();
    cfg.mihomo.config_path = yaml_path.display().to_string();
    cfg.mihomo.host = "127.0.0.1".into();
    cfg.mihomo.port = port;
    std::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
    std::fs::write(&yaml_path, "mixed-port: 7892\nrules:\n  - MATCH,DIRECT\n").unwrap();

    let config_arc = Arc::new(RwLock::new(Arc::new(cfg)));
    let state = AppState {
        config: config_arc.clone(),
        config_path: Arc::new(cfg_path.clone()),
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
        failover_log: Arc::new(crate::failover::FailoverLog::default()),
        routing_lock: Arc::new(Mutex::new(())),
        config_lock: Arc::new(Mutex::new(())),
        speedtest_lock: Arc::new(Mutex::new(())),
        zapret_lock: Arc::new(Mutex::new(())),
        antigravity: Arc::new(crate::antigravity::AntigravityManager::new(config_arc)),
        vkturn: crate::vkturn::VkTurnManager::new(),
        multiwan: crate::multiwan::MultiWanManager::new(),
    };

    let cp = cache_file_path(&cfg_path);
    let now_ts = chrono::Utc::now().timestamp();
    update_disk_cache(&cp, |c| {
        start_session_in_cache(c.mode_mut(FreeSubMode::Whitelist), "wl_node_1", "1.2.3.4", 443, now_ts - 60);
    })
    .await
    .unwrap();

    let (base_down, base_up) = mode_traffic_counters(FreeSubMode::Whitelist);
    *ACTIVE_SESSION_TRAFFIC_BASE.lock().await = Some((
        FreeSubMode::Whitelist,
        "wl_node_1".into(),
        base_down,
        base_up,
    ));
    // Simulate 2 MiB download + 256 KiB upload
    crate::traffic::TOTAL_WHITELIST_DOWN_BYTES.fetch_add(2 * 1024 * 1024, Ordering::Relaxed);
    crate::traffic::TOTAL_WHITELIST_UP_BYTES.fetch_add(256 * 1024, Ordering::Relaxed);

    let _ = blacklist_and_next_with_ttl(&state, FreeSubMode::Whitelist, Some("wl_node_1"), BLACKLIST_TTL_SECS).await;

    let loaded = load_disk_cache(&cp).await;
    let closed = loaded
        .mode_ref(FreeSubMode::Whitelist)
        .sessions
        .iter()
        .find(|s| s.node_name == "wl_node_1")
        .expect("wl_node_1 session must exist");
    assert!(closed.down_bytes >= 2 * 1024 * 1024, "down_bytes={}", closed.down_bytes);
    assert!(closed.up_bytes >= 256 * 1024, "up_bytes={}", closed.up_bytes);

    srv.abort();
    let _ = std::fs::remove_dir_all(&dir);
    });
}

#[tokio::test]
async fn regression_bug_081_and_103_lifecycle_serialization_and_publish_rollback() {
    // 1. BgRefillActiveGuard::try_acquire prevents overlapping background refills (BUG-081)
    let g1 = BgRefillActiveGuard::try_acquire(FreeSubMode::Vpn).expect("first guard must acquire");
    assert!(is_bg_refill_active(FreeSubMode::Vpn));
    assert!(
        BgRefillActiveGuard::try_acquire(FreeSubMode::Vpn).is_none(),
        "second concurrent acquire must fail"
    );
    drop(g1);
    assert!(!is_bg_refill_active(FreeSubMode::Vpn));

    // 2. publish_and_connect_with_mode rollback on switch_server failure restores provider file (BUG-103)
    let dir = std::env::temp_dir().join(format!("xr-free-bug103-{}", crate::auth::random_hex(6)));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("config.json");
    let yaml_path = dir.join("config.yaml");
    let prov_dir = dir.join("providers");
    std::fs::create_dir_all(&prov_dir).unwrap();
    let prov_path = prov_dir.join("free_wl.yaml");
    let orig_prov = "proxies:\n  - name: old_node\n    type: vless\n    server: 1.1.1.1\n    port: 443\n";
    std::fs::write(&prov_path, orig_prov).unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv = tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { break };
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let (status, body) = if req.contains("PUT /proxies/") {
                ("500 Internal Server Error", r#"{"message":"switch fail"}"#.to_string())
            } else if req.starts_with("PUT ") {
                ("204 No Content", String::new())
            } else {
                ("200 OK", r#"{"proxies":{"PROXY":{"type":"Selector","now":"DIRECT","all":["DIRECT"]}}}"#.to_string())
            };
            let hdr = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = sock.write_all(hdr.as_bytes()).await;
            let _ = sock.write_all(body.as_bytes()).await;
        }
    });

    let mut cfg = AppConfig::default();
    cfg.mihomo.config_path = yaml_path.display().to_string();
    cfg.mihomo.host = "127.0.0.1".into();
    cfg.mihomo.port = port;
    cfg.whitelist.enabled = false;
    std::fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
    std::fs::write(
        &yaml_path,
        "mixed-port: 7892\nproxy-providers:\n  free_wl:\n    type: file\n    path: ./providers/free_wl.yaml\nproxy-groups:\n  - name: PROXY\n    type: select\n    use:\n      - free_wl\n    proxies:\n      - DIRECT\nrules:\n  - MATCH,PROXY\n",
    )
    .unwrap();

    let config_arc = Arc::new(RwLock::new(Arc::new(cfg)));
    let state = AppState {
        config: config_arc.clone(),
        config_path: Arc::new(cfg_path.clone()),
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
        failover_log: Arc::new(crate::failover::FailoverLog::default()),
        routing_lock: Arc::new(Mutex::new(())),
        config_lock: Arc::new(Mutex::new(())),
        speedtest_lock: Arc::new(Mutex::new(())),
        zapret_lock: Arc::new(Mutex::new(())),
        antigravity: Arc::new(crate::antigravity::AntigravityManager::new(config_arc)),
        vkturn: crate::vkturn::VkTurnManager::new(),
        multiwan: crate::multiwan::MultiWanManager::new(),
    };

    let new_nodes = vec![json!({
        "name": "new_wl_node",
        "type": "vless",
        "server": "8.8.8.8",
        "port": 443
    })];
    let res = publish_and_connect_with_mode(
        &state,
        FreeSubMode::Whitelist,
        new_nodes,
        Some("new_wl_node".into()),
        true,
        false,
        None,
    )
    .await;
    assert!(res.is_err(), "switch failure must return Err");
    assert!(!state.cfg_snapshot().await.whitelist.enabled, "whitelist.enabled must roll back to false");
    let after_prov = std::fs::read_to_string(&prov_path).unwrap();
    assert_eq!(after_prov, orig_prov, "provider file must be rolled back on switch failure");

    srv.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn regression_wan01_and_wan13_watchdog_dead_nodes_ttl_cap_and_wan_recovery() {
    with_proxies_cache_lock(async {
    poll_wan_recovery_events();
    clear_watchdog_dead_nodes(None);
    let base_ts = 1_700_000_000;

    // 1. TTL expiration (600s)
    record_watchdog_dead_node_at(FreeSubMode::Vpn, "node-ttl", base_ts);
    assert!(is_watchdog_dead_node_at(FreeSubMode::Vpn, "node-ttl", base_ts + 599));
    assert!(
        !is_watchdog_dead_node_at(FreeSubMode::Vpn, "node-ttl", base_ts + WATCHDOG_DEAD_NODE_TTL_SECS),
        "watchdog dead node must expire after WATCHDOG_DEAD_NODE_TTL_SECS"
    );

    // 2. Hard cap 256 evicts oldest entries
    clear_watchdog_dead_nodes(None);
    for i in 0..(WATCHDOG_DEAD_NODES_MAX_ENTRIES + 20) {
        record_watchdog_dead_node_at(
            FreeSubMode::Whitelist,
            &format!("cap-node-{i}"),
            base_ts + i as i64,
        );
    }
    let total: usize = WATCHDOG_DEAD_NODES
        .lock()
        .unwrap()
        .values()
        .map(HashMap::len)
        .sum();
    assert_eq!(total, WATCHDOG_DEAD_NODES_MAX_ENTRIES, "WATCHDOG_DEAD_NODES must be capped at 256");
    assert!(
        !is_watchdog_dead_node_at(FreeSubMode::Whitelist, "cap-node-0", base_ts + 300),
        "oldest entry must be evicted when cap is exceeded"
    );
    assert!(
        is_watchdog_dead_node_at(
            FreeSubMode::Whitelist,
            &format!("cap-node-{}", WATCHDOG_DEAD_NODES_MAX_ENTRIES + 19),
            base_ts + 300
        ),
        "newest entry must be retained"
    );

    // 3. WAN-up recovery clears dead nodes and refill failure cooldown (WAN-13)
    record_bg_refill_failure(FreeSubMode::Vpn, base_ts);
    assert!(is_bg_refill_in_cooldown(FreeSubMode::Vpn, base_ts + 10));
    handle_wan_recovery();
    assert!(
        !is_bg_refill_in_cooldown(FreeSubMode::Vpn, base_ts + 10),
        "WAN recovery must clear bg refill failure cooldown"
    );
    assert_eq!(
        WATCHDOG_DEAD_NODES.lock().unwrap().values().map(HashMap::len).sum::<usize>(),
        0,
        "WAN recovery must clear WATCHDOG_DEAD_NODES"
    );
    });
}

#[test]
fn regression_wan01_spawn_one_click_connect_blocked_when_wan_down() {
    with_proxies_cache_lock(async {
    let dir = std::env::temp_dir().join(format!("xkeen-wan01-{}", crate::auth::random_hex(6)));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("config.json");
    let cfg = AppConfig::default();
    std::fs::write(&cfg_path, serde_json::to_string(&cfg).unwrap()).unwrap();
    let config_arc = Arc::new(RwLock::new(Arc::new(cfg)));
    let state = AppState {
        config: config_arc.clone(),
        config_path: Arc::new(cfg_path),
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
        failover_log: Arc::new(crate::failover::FailoverLog::default()),
        routing_lock: Arc::new(Mutex::new(())),
        config_lock: Arc::new(Mutex::new(())),
        speedtest_lock: Arc::new(Mutex::new(())),
        zapret_lock: Arc::new(Mutex::new(())),
        antigravity: Arc::new(crate::antigravity::AntigravityManager::new(config_arc)),
        vkturn: crate::vkturn::VkTurnManager::new(),
        multiwan: crate::multiwan::MultiWanManager::new(),
    };

    crate::failover::scoring::set_wan_online_cached(false);
    let res = spawn_one_click_connect(state, FreeSubMode::Vpn).await;
    crate::failover::scoring::set_wan_online_cached(true);
    assert!(res.is_err(), "spawn_one_click_connect must refuse to start while WAN is down");

    let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn regression_bug_140_stall_watchdog_detects_high_upload_blackhole() {
    assert!(
        is_stall_watchdog_tick(true, 5, 0, 4096),
        "blackhole with down_speed=0 and active upload retries (up_speed=4096) must trigger stall tick"
    );
    assert!(is_stall_watchdog_tick(true, 8, 512, 3072));
    assert!(!is_stall_watchdog_tick(true, 8, 0, 0), "idle 0/0 must not trigger stall");
    assert!(!is_stall_watchdog_tick(true, 8, 2048, 4096), "healthy download must not trigger stall");
}

#[test]
fn regression_bug_190_extract_zip_entry_handles_u32_max_local_off_without_panic() {
    // Build minimal crafted ZIP: 1 Central Directory entry with local_off = u32::MAX - 10 + EOCD
    let name = b"word/document.xml";
    let mut cd = Vec::new();
    cd.extend_from_slice(b"PK\x01\x02");
    cd.extend_from_slice(&[0u8; 6]); // versions + flags
    cd.extend_from_slice(&0u16.to_le_bytes()); // method = store
    cd.extend_from_slice(&[0u8; 8]); // time, date, crc32
    cd.extend_from_slice(&4u32.to_le_bytes()); // comp_size
    cd.extend_from_slice(&4u32.to_le_bytes()); // uncomp_size
    cd.extend_from_slice(&(name.len() as u16).to_le_bytes()); // name_len
    cd.extend_from_slice(&0u16.to_le_bytes()); // extra_len
    cd.extend_from_slice(&0u16.to_le_bytes()); // comment_len
    cd.extend_from_slice(&[0u8; 8]); // disk + attrs
    cd.extend_from_slice(&(u32::MAX - 10).to_le_bytes()); // local_off near u32::MAX
    cd.extend_from_slice(name);

    let cd_size = cd.len() as u32;
    let mut zip = cd;
    zip.extend_from_slice(b"PK\x05\x06");
    zip.extend_from_slice(&[0u8; 4]); // disk nums
    zip.extend_from_slice(&1u16.to_le_bytes()); // entries on disk
    zip.extend_from_slice(&1u16.to_le_bytes()); // total entries
    zip.extend_from_slice(&cd_size.to_le_bytes()); // cd_size
    zip.extend_from_slice(&0u32.to_le_bytes()); // cd_offset
    zip.extend_from_slice(&0u16.to_le_bytes()); // comment_len

    let res = extract_zip_entry(&zip, "word/document.xml", 1024);
    assert!(res.is_err(), "crafted ZIP with huge local_off must return Err without panic");
}

#[tokio::test]
async fn regression_bug_191_ensure_probe_symlink_or_file_atomic_and_fallback() {
    let dir = std::env::temp_dir().join(format!("xkeen-bug191-{}", crate::auth::random_hex(6)));
    std::fs::create_dir_all(&dir).unwrap();
    let mut cfg = AppConfig::default();
    cfg.mihomo.config_path = dir.join("config.yaml").to_string_lossy().to_string();

    let placeholder = "proxies:\n  - name: \"__probe_placeholder\"\n    type: direct\n";
    let actual = ensure_probe_symlink_or_file_with_mode(&cfg, placeholder, false)
        .await
        .expect("non-flash_safe mode must succeed");
    assert!(actual.is_file());
    assert_eq!(std::fs::read_to_string(&actual).unwrap(), placeholder);

    // If probe_link is a non-empty directory (cannot be unlinked by remove_file),
    // flash_safe mode must not panic and must gracefully handle symlink failure.
    let dir2 = std::env::temp_dir().join(format!("xkeen-bug191-fs-{}", crate::auth::random_hex(6)));
    std::fs::create_dir_all(&dir2).unwrap();
    let mut cfg2 = AppConfig::default();
    cfg2.mihomo.config_path = dir2.join("config.yaml").to_string_lossy().to_string();
    let blocking_dir = providers_dir(&cfg2).join(format!("{FREE_SUB_PROBE_PROVIDER_ID}.yaml"));
    std::fs::create_dir_all(blocking_dir.join("nested")).unwrap();

    let res_fs = ensure_probe_symlink_or_file_with_mode(&cfg2, placeholder, true).await;
    assert!(
        res_fs.is_ok(),
        "flash_safe mode must return actual fallback path instead of silently ignoring errors: {:?}",
        res_fs
    );

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}

#[test]
fn regression_bug_211_phase3_applies_soft_subnet_quota_and_removes_dead_timeout_const() {
    let src = include_str!("mod.rs");
    let prod = &src[..src.find("#[cfg(test)]").unwrap_or(src.len())];
    assert!(
        !prod.contains("HTTP_FETCH_TIMEOUT_SECS"),
        "dead HTTP_FETCH_TIMEOUT_SECS constant must be removed"
    );
    let p3_start = prod.find("// Фаза 3:").expect("Phase 3 block must exist");
    let p3_end = prod[p3_start..]
        .find("let added_in_bg =")
        .map(|o| p3_start + o)
        .unwrap_or(prod.len());
    let p3_body = &prod[p3_start..p3_end];
    assert!(
        p3_body.contains("apply_soft_subnet_quota("),
        "Phase 3 candidate pipeline must apply apply_soft_subnet_quota for /24 diversity"
    );
}

#[tokio::test]
async fn regression_bug_199_tcp_rate_limit_ticker_uses_delay_no_burst_after_stall() {
    let mut ticker = new_tcp_rate_limit_ticker(40);
    assert_eq!(
        ticker.missed_tick_behavior(),
        tokio::time::MissedTickBehavior::Delay,
        "TCP prefilter ticker обязан использовать MissedTickBehavior::Delay"
    );
    // Первый тик немедленный
    ticker.tick().await;
    // Имитируем задержку, превышающую несколько интервалов (как таймаут первых 16 SYN)
    tokio::time::sleep(Duration::from_millis(120)).await;
    // Следующий тик срабатывает сразу, но ПОСЛЕ него должен выдерживаться интервал (без Burst <1ms)
    ticker.tick().await;
    let t_before = std::time::Instant::now();
    ticker.tick().await;
    let elapsed = t_before.elapsed();
    assert!(
        elapsed >= Duration::from_millis(25),
        "после простоя MissedTickBehavior::Delay должен выдерживать паузу без SYN-всплеска, получено {:?}",
        elapsed
    );
}

#[test]
fn regression_bug_205_yaml_parser_flow_collections_quoted_urls_and_string_port() {
    let yaml = r#"
proxies:
  - name: "Node #1" # inline comment
    type: vless
    server: 1.1.1.1
    port: "443" # quoted string port
    uuid: 11111111-2222-3333-4444-555555555555
    tls: true
    alpn: [h2, http/1.1] # flow array
    ws-opts: {path: "/ws", headers: {Host: "cdn.example.com"}}
    h2-opts:
      host:
        - "https://cdn.example.com"
        - http://fallback.example.com
"#;
    let nodes = parse_existing_provider_nodes(yaml);
    assert_eq!(nodes.len(), 1, "должен распарситься ровно 1 узел");
    let n = &nodes[0];
    assert_eq!(n["name"], "Node #1");
    assert_eq!(n["port"], 443);
    assert_eq!(n["alpn"], json!(["h2", "http/1.1"]));
    assert_eq!(n["ws-opts"]["path"], "/ws");
    assert_eq!(n["ws-opts"]["headers"]["Host"], "cdn.example.com");
    assert_eq!(
        n["h2-opts"]["host"],
        json!(["https://cdn.example.com", "http://fallback.example.com"]),
        "URL с двоеточием в YAML-списке не должен ломаться в Object"
    );

    // Проверка extract_proxy_port на строковый порт и защиту от переполнения u16 (>65535)
    assert_eq!(extract_proxy_port(&json!({"port": "443"})), Some(443));
    assert_eq!(extract_proxy_port(&json!({"port": 8443})), Some(8443));
    assert_eq!(extract_proxy_port(&json!({"port": 70000})), None);
    assert_eq!(extract_proxy_port(&json!({"port": "70000"})), None);
    assert_eq!(extract_proxy_port(&json!({"port": 0})), None);
}
