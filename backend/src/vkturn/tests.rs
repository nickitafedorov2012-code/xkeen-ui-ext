use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

use super::*;

fn cfg_with(links: &[&str]) -> VkTurnConfig {
    let mut cfg = VkTurnConfig::default();
    cfg.enabled = true;
    cfg.peer = "1.2.3.4:46000".into();
    cfg.password = "s3cret-pass".into();
    cfg.links = links.iter().map(|s| s.to_string()).collect();
    cfg.vk_auth_mode = "vkcalls".into();
    cfg.vk_hash_mode = if cfg.links.is_empty() { "auto_api" } else { "manual" }.into();
    cfg
}

// Регрессия: установка ядра шла внутри запроса и обрывалась таймаутом веб-панели (30 с).
// Теперь она фоновая: повторное нажатие не запускает вторую, итог виден в статусе.
#[test]
fn core_install_runs_once_and_reports_result() {
    let mgr = VkTurnManager::with_core_path("/nonexistent/csqtt-client");
    assert_eq!(mgr.install_state(), CoreInstall::default());
    assert!(mgr.begin_install());
    assert!(!mgr.begin_install(), "вторая установка не должна стартовать, пока идёт первая");
    mgr.install.lock().unwrap().downloaded = 4096;
    assert!(mgr.install_state().running);
    mgr.finish_install(&Err("данные перестали приходить".into()));
    let st = mgr.install_state();
    assert!(!st.running);
    assert_eq!(st.error.as_deref(), Some("данные перестали приходить"));
    // Новая попытка сбрасывает прошлую ошибку и прогресс
    assert!(mgr.begin_install());
    assert_eq!(mgr.install_state(), CoreInstall { running: true, ..Default::default() });
    mgr.finish_install(&Ok("ok".into()));
    assert_eq!(mgr.install_state().error, None);
}

#[test]
fn test_parse_call_link() {
    assert_eq!(parse_call_link("https://vk.com/call/join/abc12345").unwrap(), "abc12345");
    assert_eq!(
        parse_call_link("  https://vk.com/call/join/Very_Long-Valid_Hash12345/  ").unwrap(),
        "Very_Long-Valid_Hash12345"
    );
    assert_eq!(parse_call_link("https://vk.ru/call/join/abc12345?from=app").unwrap(), "abc12345");
    assert_eq!(parse_call_link("abcDEF_12-34").unwrap(), "abcDEF_12-34", "голый хеш тоже принимается");
    // Реальная ссылка пользователя (vk.ru, хеш с _ и -)
    assert_eq!(
        parse_call_link("https://vk.ru/call/join/dVi6izW61Ty9UuE1hEkU_uSdoNuihCgPQnILjgk4AdI").unwrap(),
        "dVi6izW61Ty9UuE1hEkU_uSdoNuihCgPQnILjgk4AdI"
    );

    let e = parse_call_link("https://telemost.yandex.ru/j/12345678").unwrap_err();
    assert!(e.contains("Телемост"));

    assert!(parse_call_link("http://vk.com/call/join/abc12345").is_err());
    assert!(parse_call_link("https://vk.com.evil.ru/call/join/abc12345").is_err());
    assert!(parse_call_link("https://other.domain.com/call/join/abc12345").is_err());
    assert!(parse_call_link("https://vk.com/call/join/abc12;reboot").is_err());
    assert!(parse_call_link("https://vk.com/call/join/abc$(id)").is_err());
    assert!(parse_call_link("https://vk.com/call/join/short").is_err());
    assert!(parse_call_link("https://vk.com/call/join/has space 1234").is_err());
    assert!(parse_call_link("https://vk.com/call/join/has\nnewline123").is_err());
    assert!(parse_call_link("abc,def12345").is_err(), "запятая сломала бы список -vk");
}

#[test]
fn regression_android_encrypted_profile_is_readable() {
    let link = "csqtt://rGMTblReroqI7mbb2bHPcn2Ht7npV8ThxgOFgtHXHPhRHTbmWrXbOg8IO7oBJMO7wbpulj877bUgDF3do4Af6y1VvT9ipPKD4wwp7_lE6mItWw";
    let (peer, password) = parse_csqtt_link(link).expect("encrypted Android profile");
    assert_eq!(peer, "example.com:46000");
    assert_eq!(password, "dummy");
    let mut corrupted = link.to_string();
    corrupted.pop();
    corrupted.push('A');
    assert!(parse_csqtt_link(&corrupted).is_none());
}

#[test]
fn regression_csqtt_backend_preserves_encoded_password_and_rejects_lost_fields() {
    let parsed = parse_csqtt_link("csqtt://connect?v=2&host=example.com&peer=46000&password=abc%2Bxyz").unwrap();
    assert_eq!(parsed.1, "abc+xyz");
    assert!(parse_csqtt_link("csqtt://connect?v=2&host=example.com&peer=46000&password=p&token=profile").is_none());
    assert!(parse_csqtt_link("csqtt://connect?v=3&host=example.com&peer=46000&password=p").is_none());
    assert!(parse_csqtt_link("csqtt://connect?v=2&host=example.com&host=other.example&peer=46000&password=p").is_none());
}

#[test]
fn regression_csqtt_backend_rejects_invalid_profile_ports() {
    assert!(parse_csqtt_link("csqtt://connect?v=2&host=example.com&peer=46000oops&password=p").is_none());
    assert!(parse_csqtt_link("csqtt://connect?v=2&host=example.com&peer=0&password=p").is_none());
    assert!(parse_csqtt_link("csqtt://p@example.com:99999").is_none());
    assert!(parse_csqtt_link("csqtt://p@example.com:46000oops").is_none());
}

#[test]
fn regression_csqtt_backend_glued_query_and_scheme_less_call_links() {
    assert_eq!(
        parse_call_link("vk.com/call/join/abcDEF_1234567890").unwrap(),
        "abcDEF_1234567890"
    );
    assert_eq!(
        parse_call_link("m.vk.ru/call/join/abcDEF_1234567890?from=app").unwrap(),
        "abcDEF_1234567890"
    );
    let glued = "csqtt://connect?v=2host=example.com&peer=46000&password=secret_pw";
    assert_eq!(
        parse_csqtt_link(glued),
        Some(("example.com:46000".into(), "secret_pw".into()))
    );
    let prof = parse_csqtt_profile(glued).expect("glued profile");
    assert_eq!(prof.peer, "example.com:46000");
    assert_eq!(prof.password, "secret_pw");
    assert!(parse_csqtt_profile("csqtt://connect?v=2host=example.com&peer=46000&password=pwtoken=abc").is_none());
}

#[test]
fn test_validate_and_normalize_peer() {
    assert!(validate_peer("1.2.3.4:46000").is_ok());
    assert!(validate_peer("vps.example.com:46000").is_ok());
    assert!(validate_peer(":46000").is_err());
    assert!(validate_peer("1.2.3.4:0").is_err());
    assert!(validate_peer("1.2.3.4:70000").is_err());
    assert!(validate_peer("a b:1").is_err());
    assert!(validate_peer("1.2.3.4").is_err());

    assert_eq!(normalize_peer("203.0.113.7").unwrap(), "203.0.113.7:46000", "PEER-порт csqtt по умолчанию — 46000");
    assert_eq!(normalize_peer(" vps.example.com:443 ").unwrap(), "vps.example.com:443");
    assert_eq!(normalize_peer("").unwrap(), "");
    assert!(normalize_peer("1.2.3.4;reboot").is_err());

    // Проверка парсинга ссылок csqtt://
    let (p1, pw1) = parse_csqtt_link("csqtt://connect?v=2&host=203.0.113.88&peer=46000&password=secret_pw").unwrap();
    assert_eq!(p1, "203.0.113.88:46000");
    assert_eq!(pw1, "secret_pw");

    let (p2, pw2) = parse_csqtt_link("csqtt://myPass@198.51.100.5:1234").unwrap();
    assert_eq!(p2, "198.51.100.5:1234");
    assert_eq!(pw2, "myPass");

    assert_eq!(normalize_peer("csqtt://connect?v=2&host=1.2.3.4&peer=46000&password=pw").unwrap(), "1.2.3.4:46000");
}

#[test]
fn test_validate_password() {
    assert!(validate_password("abc").is_ok());
    assert!(validate_password("a|b").is_ok(), "пароль идёт в переменную окружения — | допустим");
    assert!(validate_password("").is_err());
    assert!(validate_password("a\nb").is_err());
    assert!(validate_password(&"x".repeat(129)).is_err());
}

#[test]
fn test_effective_workers() {
    let mut cfg = cfg_with(&["https://vk.com/call/join/abc12345"]);
    assert_eq!(effective_workers(&cfg), 10, "10 workers per link (TRN-WRK-01)");
    cfg.links.push("https://vk.com/call/join/def67890".into());
    assert_eq!(effective_workers(&cfg), 20, "20 workers for 2 links");
    cfg.streams = 35;
    assert_eq!(effective_workers(&cfg), 40, "квантование WorkerLimits (5 или кратно 10)");
    cfg.streams = 200;
    assert_eq!(effective_workers(&cfg), 100);
    cfg.streams = 1;
    assert_eq!(effective_workers(&cfg), 5);
}

/// Пароль не должен попадать в аргументы процесса (их видно в `ps` любому пользователю роутера).
#[test]
fn regression_tun_scripts_do_not_delete_foreign_policy_rules_or_flush_table() {
    let configure = tun_configure_script("10.66.67.3".parse().unwrap());
    let teardown = tun_teardown_script();
    for script in [&configure, &teardown] {
        assert!(!script.contains("ip rule del pref 40 2>"));
        assert!(!script.contains("ip rule del pref 45 2>"));
        assert!(!script.contains("ip rule del pref 222 2>"));
        assert!(!script.contains("ip route flush table 222"));
    }
    assert!(configure.contains("ip rule show"));
    assert!(configure.contains("ip route show table 222"));
}

#[tokio::test]
async fn regression_failed_tun_setup_is_not_ready_and_same_config_retries() {
    let rt = RwLock::new(VkTurnRuntime::default());
    let ip = "10.66.67.3".parse().unwrap();
    let first = apply_tun_config(&rt, ip, None, |_| async { Err("route failed".into()) }).await;
    assert!(first.is_err());
    assert!(rt.read().await.tunnel_ip.is_none());
    let called = std::sync::atomic::AtomicBool::new(false);
    apply_tun_config(&rt, ip, None, |_| async { called.store(true, std::sync::atomic::Ordering::SeqCst); Ok(()) }).await.unwrap();
    assert!(called.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(rt.read().await.tunnel_ip, Some(ip));
}

#[test]
fn regression_handoff_retries_are_bounded_and_nonparallel() {
    assert_eq!(handoff_decision(true, false, true, 0, true), HandoffDecision::Wait);
    assert_eq!(handoff_decision(true, false, false, 1, false), HandoffDecision::Wait);
    assert_eq!(handoff_decision(true, false, false, 1, true), HandoffDecision::Start);
    assert_eq!(handoff_decision(true, false, false, 3, true), HandoffDecision::Restart);
    assert_eq!(handoff_decision(true, true, false, 0, true), HandoffDecision::Wait);
}

#[test]
fn regression_handoff_retry_stops_after_cancellation() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let cancelled = AtomicBool::new(false);
    let mut calls = 0;
    let result = retry_fd_send(&cancelled, 3, Duration::ZERO, || {
        calls += 1;
        cancelled.store(true, Ordering::SeqCst);
        Err("unavailable".into())
    });
    assert!(result.is_err());
    assert_eq!(calls, 1);
}

#[test]
fn regression_client_launches_use_distinct_tun_socket_names() {
    let cfg = cfg_with(&["abcdefghijklmnop"]);
    let first = build_client_args_with_hashes(&cfg, &call_hashes(&cfg));
    let second = build_client_args_with_hashes(&cfg, &call_hashes(&cfg));
    let socket = |args: &[String]| args[args.iter().position(|s| s == "-tun-uds").unwrap() + 1].clone();
    assert_ne!(socket(&first), socket(&second));
}

#[test]
fn test_build_client_args_and_env() {
    let cfg = cfg_with(&["https://vk.com/call/join/abc12345", "https://vk.com/call/join/def67890"]);
    let args = build_client_args_for_uds_with_transport_and_salt(
        &cfg,
        &call_hashes(&cfg),
        &new_tun_uds_name(),
        "udp",
        "test-salt",
    );
    let uds_idx = args.iter().position(|a| a == "-tun-uds").unwrap() + 1;
    let uds_name = args[uds_idx].clone();
    assert!(uds_name.starts_with(&format!("{TUN_UDS_NAME}_")));
    assert_eq!(uds_name.len(), TUN_UDS_NAME.len() + 17);
    assert!(args.windows(2).any(|w| w == ["-vk", "abc12345,def67890"]), "csqtt-client требует -vk в argv");
    assert!(args.windows(2).any(|w| w == ["-salt", "test-salt"]), "соль передаётся через -salt");
    assert!(!args.iter().any(|a| a.contains("s3cret-pass")), "пароль не должен попадать в аргументы процесса");
    assert!(args.windows(2).any(|w| w == ["-peer", "1.2.3.4:46000"]));
    assert!(args.windows(2).any(|w| w == ["-n", "20"]));
    assert!(args.windows(2).any(|w| w == ["-turn-transport", "udp"]));
    assert!(args.windows(2).any(|w| w == ["-vk-auth-mode", "vkcalls"]));
    assert!(args.windows(2).any(|w| w == ["-srtp-mode", "auto"]));
    assert!(args.windows(2).any(|w| w == ["-fingerprint", "chrome"]));
    let env = client_env_with_hashes(&cfg, &call_hashes(&cfg), "test-salt");
    assert!(env.contains(&("CSQTT_PASSWORD", "s3cret-pass".to_string())));
    assert!(env.contains(&("CSQTT_EVENTS", "1".to_string())));
    assert!(env.contains(&("CSQTT_TRAFFIC_DIAGNOSTICS", "1".to_string())));
    assert!(!env.iter().any(|(k, _)| *k == "CSQTT_VK_HASHES" || *k == "CSQTT_SALT" || *k == "CSQTT_SERVER_CERT_FINGERPRINT"));
    let dup = cfg_with(&["https://vk.com/call/join/abc12345", "abc12345"]);
    assert_eq!(call_hashes(&dup), vec!["abc12345"]);
}

#[test]
fn test_vk_auth_parsing_and_bootstrap_formatting() {
    let url = "https://oauth.vk.ru/blank.html#access_token=vk1.a.TestTokenSecret123&user_id=12345678&expires_in=0";
    let (token, uid) = parse_vk_redirect_hash(url).expect("redirect url should be parsed");
    assert_eq!(token, "vk1.a.TestTokenSecret123");
    assert_eq!(uid, Some(12345678));

    let frag = "#access_token=vk1.a.AnotherToken&user_id=987654";
    let (token2, uid2) = parse_vk_redirect_hash(frag).expect("fragment should be parsed");
    assert_eq!(token2, "vk1.a.AnotherToken");
    assert_eq!(uid2, Some(987654));

    let raw = "vk1.a.RawDirectTokenOnly";
    let (token3, uid3) = parse_vk_redirect_hash(raw).expect("raw token should be accepted");
    assert_eq!(token3, "vk1.a.RawDirectTokenOnly");
    assert_eq!(uid3, None);

    assert!(parse_vk_redirect_hash("https://oauth.vk.ru/blank.html#error=access_denied").is_err());

    // Проверка формирования строки VK_JS_BOOTSTRAP
    let b_line = format_vk_bootstrap_line("vk1.a.SecretToken", 12345);
    assert!(b_line.starts_with("VK_JS_BOOTSTRAP:"));
    assert!(b_line.ends_with('\n'));
    let b64 = b_line.trim_start_matches("VK_JS_BOOTSTRAP:").trim();
    let decoded = crate::subscription_parser::base64_decode(b64).expect("valid base64");
    let json: serde_json::Value = serde_json::from_slice(&decoded).expect("valid json in bootstrap");
    assert_eq!(json["token"], "vk1.a.SecretToken");
    assert_eq!(json["access_token"], "vk1.a.SecretToken");
    assert_eq!(json["user_id"], 12345);

    // Проверка кодирования сырого JSON / токена из vk_js_bootstrap в base64-строку для stdin
    let mut boot_cfg = cfg_with(&[]);
    boot_cfg.vk_hash_mode = "auto_js".into();
    boot_cfg.vk_js_bootstrap = r#"{"token":"vk1.a.JsSecret"}"#.into();
    let stdin_line = format_vk_js_bootstrap_stdin_line(&boot_cfg).expect("raw json bootstrap must encode");
    assert!(stdin_line.starts_with("VK_JS_BOOTSTRAP:"));
    assert!(stdin_line.ends_with('\n'));
    let b64_boot = stdin_line.trim_start_matches("VK_JS_BOOTSTRAP:").trim();
    let dec_boot = crate::subscription_parser::base64_decode(b64_boot).expect("valid base64");
    let json_boot: serde_json::Value = serde_json::from_slice(&dec_boot).expect("valid json");
    assert_eq!(json_boot["token"], "vk1.a.JsSecret");

    // Проверка маскирования токена
    assert_eq!(mask_vk_token("vk1.a.SensitiveData"), "vk1.a.***");
    assert_eq!(mask_vk_token("other_token_secret"), "[REDACTED]");
    assert_eq!(mask_vk_token(""), "");

    // В обычном режиме хеши из auto_api передаются в -vk argv, а не в CSQTT_VK_HASHES
    let mut oauth_cfg = cfg_with(&[]);
    oauth_cfg.exact_workers = true;
    let oauth_args = build_client_args_with_hashes(&oauth_cfg, &["autoGeneratedHash123".into()]);
    assert!(oauth_args.windows(2).any(|w| w == ["-vk", "autoGeneratedHash123"]));
    assert!(oauth_args.contains(&"--exact-workers".to_string()));
    let oauth_env = client_env_with_hashes(&oauth_cfg, &["autoGeneratedHash123".into()], "");
    assert!(!oauth_env.iter().any(|(k, _)| *k == "CSQTT_VK_HASHES"));
}

#[test]
fn test_turn_transport_fallback_and_tcp_mtu() {
    assert!(!should_fallback_to_tcp("auto", "udp", Duration::from_secs(10), 0, 5, false));
    assert!(should_fallback_to_tcp("auto", "udp", Duration::from_secs(25), 0, 2, false));
    assert!(should_fallback_to_tcp("auto", "udp", Duration::from_secs(30), 1, 9, false));
    assert!(!should_fallback_to_tcp("auto", "udp", Duration::from_secs(30), 5, 5, false));
    assert!(should_fallback_to_tcp("auto", "udp", Duration::from_secs(5), 5, 0, true));
    assert!(!should_fallback_to_tcp("udp", "udp", Duration::from_secs(30), 0, 5, true));
    assert!(!should_fallback_to_tcp("auto", "tcp", Duration::from_secs(30), 0, 5, true));

    let mut cfg = cfg_with(&["https://vk.com/call/join/abc12345", "https://vk.com/call/join/def67890"]);
    let tcp_args = build_client_args_for_uds_with_transport(&cfg, &call_hashes(&cfg), "sock1", "tcp");
    assert!(tcp_args.windows(2).any(|w| w == ["-turn-transport", "tcp"]));
    assert!(tcp_args.windows(2).any(|w| w == ["-n", "10"]), "TCP авто-кап должен ограничивать 20->10 потоков");
    cfg.streams = 20;
    assert_eq!(effective_workers_for_transport(&cfg, "tcp"), 20, "ручной выбор потоков сохраняется");

    assert_eq!(TUN_MTU, 900);
    assert_eq!(TUN_TCP_MSS, 840);
    assert_eq!(TUN_MTU_TCP, 1280);
    assert_eq!(TUN_TCP_MSS_TCP, 1220);
    const _: () = {
        assert!(TUN_MTU_TCP <= 1280, "MTU для TCP не должен превышать порог фрагментации csqttr (1280)");
        assert!(TUN_TCP_MSS_TCP + 52 <= 1280, "MSS + 52 (IPv4 + TCP с timestamps) должен укладываться в 1280");
        assert!(TUN_TCP_MSS_TCP + 60 <= TUN_MTU_TCP, "MSS + 60 должен укладываться в MTU TUN");
    };
    assert!(tcp_args.windows(2).any(|w| w == ["-obfs", "audio"]));

    let ip: std::net::Ipv4Addr = "10.66.67.2".parse().unwrap();
    let tcp_script = tun_configure_script_for_transport(ip, "tcp");
    assert!(tcp_script.contains("mtu 1280 up"));
    assert!(!tcp_script.contains("mtu 1360 up"));
    assert!(tcp_script.contains("-I \"$ch\" 1 -o csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 1220"));
    assert!(tcp_script.contains("-I \"$ch\" 1 -i csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 1220"));
    assert!(!tcp_script.contains("-I \"$ch\" 1 -o csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 1300"));
    assert!(!tcp_script.contains("-I \"$ch\" 1 -i csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 1300"));
    assert!(tcp_script.contains("-D \"$ch\" -o csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 840"));
    assert!(tcp_script.contains("-D \"$ch\" -i csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 840"));
    assert!(tcp_script.contains("-D \"$ch\" -o csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 1300"));
    assert!(tcp_script.contains("-D \"$ch\" -i csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 1300"));

    let udp_script = tun_configure_script_for_transport(ip, "udp");
    assert!(udp_script.contains("mtu 900 up"));
    assert!(udp_script.contains("-I \"$ch\" 1 -o csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 840"));
    assert!(udp_script.contains("-I \"$ch\" 1 -i csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 840"));
    assert!(udp_script.contains("-D \"$ch\" -o csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 1220"));
    assert!(udp_script.contains("-D \"$ch\" -i csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 1220"));
    assert!(udp_script.contains("-D \"$ch\" -o csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 1300"));
    assert!(udp_script.contains("-D \"$ch\" -i csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 1300"));

    let teardown = tun_teardown_script();
    for mss in [840, 1220, 1300] {
        assert!(teardown.contains(&format!("-D \"$ch\" -o csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss {mss}")));
        assert!(teardown.contains(&format!("-D \"$ch\" -i csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss {mss}")));
    }

    let mut rt = VkTurnRuntime::default();
    let now = Instant::now();
    apply_log_line(&mut rt, r#"__CSQTT_STREAM__|{"stage":"dtls","status":"ok","worker":1}"#, now);
    apply_log_line(&mut rt, r#"__CSQTT_STREAM__|{"stage":"dtls","status":"error","worker":2,"reason":"timeout"}"#, now);
    apply_log_line(&mut rt, r#"__CSQTT_STREAM__|{"stage":"dtls","status":"error","worker":3,"reason":"timeout"}"#, now);
    assert_eq!(rt.dtls_ok_streams, 1);
    assert_eq!(rt.dtls_fallback_streams, 2);
}

#[test]
fn test_with_primary_link() {
    let links = vec![
        "https://vk.com/call/join/oldmain1234".to_string(),
        "https://vk.com/call/join/backup5678".to_string(),
    ];
    let out = with_primary_link(&links, "  https://vk.com/call/join/fresh12345/ ").unwrap();
    assert_eq!(out, vec![
        "https://vk.com/call/join/fresh12345".to_string(),
        "https://vk.com/call/join/oldmain1234".to_string(),
        "https://vk.com/call/join/backup5678".to_string(),
    ]);
    let out2 = with_primary_link(&out, "backup5678").unwrap();
    assert_eq!(out2.len(), 3);
    assert_eq!(out2[0], "https://vk.com/call/join/backup5678");
    let many: Vec<String> = (0..10).map(|i| format!("https://vk.com/call/join/link{i:06}")).collect();
    assert_eq!(with_primary_link(&many, "https://vk.com/call/join/newlink000").unwrap().len(), MAX_LINKS);
    assert!(with_primary_link(&links, "https://telemost.yandex.ru/j/12345678").is_err());
}

// Строки ниже — формат событий и сообщений из исходников клиента csqtt (events.rs, worker.rs, protocol.rs).
const EV_READY: &str = r#"__CSQTT_EVENT__|READY|{"worker":1}"#;
const EV_STATS_3: &str = r#"__CSQTT_EVENT__|STATS|{"active":3,"bytes_down":2048,"bytes_up":1024}"#;
const EV_STATS_0: &str = r#"__CSQTT_EVENT__|STATS|{"active":0,"bytes_down":2048,"bytes_up":1024}"#;
const EV_AUTH: &str = r#"__CSQTT_EVENT__|ERROR|{"code":"authentication_rejected","fatal":true,"message":"FATAL_AUTH: invalid password"}"#;

#[test]
fn regression_tun_lost_requests_replacement_while_client_runs() {
    let mut rt = VkTurnRuntime::default();
    let ip = "10.66.67.3".parse().unwrap();
    rt.tunnel_ip = Some(ip);
    rt.tunnel_dns = Some("1.1.1.1".into());
    rt.tun_attached = true;
    let result = apply_log_line(&mut rt, r#"__CSQTT_EVENT__|TUN_LOST|{}"#, Instant::now());
    assert_eq!(result, LineEffect::TunConfig { ip, dns: Some("1.1.1.1".into()) });
    assert!(!rt.tun_attached);
}

#[test]
fn distinguishes_csqtt_vk_and_timeout_error_sources() {
    let mut rt = VkTurnRuntime::default();
    apply_log_line(&mut rt, EV_AUTH, Instant::now());
    assert_eq!((rt.error_source, rt.error_reason), (Some("csqtt"), Some("password_invalid")));
    apply_log_line(&mut rt, "User authorization failed", Instant::now());
    assert_eq!((rt.error_source, rt.error_reason), (Some("vk"), Some("token_invalid")));
    rt.phase = VkTurnPhase::Starting;
    rt.connected_streams = 0;
    for _ in 0..GETCONF_SILENT_THRESHOLD { note_getconf_silent(&mut rt); }
    assert_eq!((rt.error_source, rt.error_reason), (Some("network"), Some("server_timeout")));
}

#[tokio::test]
async fn regression_stale_log_reader_cannot_change_new_status() {
    let manager = VkTurnManager::with_core_path("unused");
    let (reader, mut writer) = tokio::io::duplex(1024);
    let (sender, receiver) = mpsc::unbounded_channel();
    let task = manager.spawn_log_reader(Box::new(reader), sender, StreamSource::Stdout);
    let mut rt = manager.rt.write().await;
    rt.phase = VkTurnPhase::Starting;
    writer.write_all(format!("{EV_AUTH}\n").as_bytes()).await.unwrap();
    tokio::task::yield_now().await; // читатель может ждать блокировку состояния
    drop(receiver); // завершённый запуск больше не имеет получателя событий
    drop(rt);
    drop(writer);
    tokio::time::timeout(Duration::from_secs(2), task).await.unwrap().unwrap();
    assert_eq!(manager.rt.read().await.phase, VkTurnPhase::Starting);
}

#[tokio::test]
async fn regression_stale_handoff_completion_cannot_mark_new_run_ready() {
    let manager = VkTurnManager::with_core_path("unused");
    let old_generation = manager.begin_run().await;
    let (release, delayed) = tokio::sync::oneshot::channel();
    let old_manager = manager.clone();
    let old_task = tokio::spawn(async move {
        let _ = delayed.await;
        old_manager.publish_handoff_result(old_generation, Ok(())).await;
    });
    manager.stop().await;
    let new_generation = manager.begin_run().await;
    assert_ne!(old_generation, new_generation);
    release.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(2), old_task).await.unwrap().unwrap();
    assert!(!manager.rt.read().await.tun_attached);
    manager.publish_handoff_result(new_generation, Ok(())).await;
    manager.publish_handoff_result(old_generation, Err("old failure".into())).await;
    let rt = manager.rt.read().await;
    assert!(rt.tun_attached);
    assert!(rt.last_error.is_none());
}
const L_CREDS: &str = "[ГРУППА #1] Запрос кредов (хеш: dVi6izW6...)";
const L_VKCALLS: &str = "[STREAM 100] [VKCalls] step1 OK, anonymous_token (290 chars)";
const L_CAPTCHA_START: &str = "[STREAM 100] [КАПЧА] AUTO: старт цепочки (captcha attempt 1)";
const L_CAPTCHA_FAIL: &str = "[ГРУППА #1] Ошибка кредов: all VK credentials failed: CAPTCHA_WAIT_REQUIRED";
const L_AUTH_WRONG: &str = "[ВОРКЕР #1] Фатальная ошибка: FATAL_AUTH: неверный пароль подключения";
const L_AUTH_EXPIRED: &str = "[ВОРКЕР #1] Фатальная ошибка: FATAL_AUTH: срок действия пароля истёк";
const L_WRAP_TIMEOUT: &str = "[ВОРКЕР #2] [HANDSHAKE][RETRY] WRAP_AUTH_TIMEOUT, 3 попыток восстановления";
const L_CALL_DEAD: &str = "[ГРУППА #1] Ошибка кредов: VK returns error: Call not found (error_code=9000)";
const L_TURN_URL: &str = "[VKCalls] turn_server.urls[0]=95.163.34.143:19302";

#[test]
fn events_drive_streams_and_traffic() {
    let mut rt = VkTurnRuntime::default();
    let now = Instant::now();
    assert_eq!(apply_log_line(&mut rt, L_CREDS, now), LineEffect::None);
    assert_eq!(rt.phase, VkTurnPhase::Authorizing);
    apply_log_line(&mut rt, EV_READY, now);
    assert_eq!(rt.phase, VkTurnPhase::Connected);
    assert_eq!(rt.connected_streams, 1);
    apply_log_line(&mut rt, EV_STATS_3, now);
    assert_eq!(rt.connected_streams, 3);
    assert_eq!((rt.bytes_up, rt.bytes_down), (1024, 2048));
    apply_log_line(&mut rt, EV_STATS_0, now);
    assert_eq!(rt.connected_streams, 0);
    assert_eq!(rt.phase, VkTurnPhase::Degraded);
    assert!(rt.zero_streams_since.is_some());
    assert!(rt.log_tail.iter().all(|l| !l.contains("__CSQTT_EVENT__")), "машинные события не засоряют лог");
}

/// Адрес туннеля от сервера (protocol.rs: `TUNCONF:{ip}:{dns}:0:stream-v1`, бывает с хвостом pad=…).
#[test]
fn tunconf_event_returns_tunnel_address() {
    let mut rt = VkTurnRuntime::default();
    let ev = r#"__CSQTT_EVENT__|CONFIG|{"config":"TUNCONF:10.66.67.3:1.1.1.1:0:stream-v1"}"#;
    assert_eq!(
        apply_log_line(&mut rt, ev, Instant::now()),
        LineEffect::TunConfig { ip: "10.66.67.3".parse().unwrap(), dns: Some("1.1.1.1".into()) }
    );
    assert_eq!(
        parse_tunconf("TUNCONF:10.66.67.9:8.8.8.8,1.1.1.1:0:stream-v1:pad=xxxx"),
        Some(("10.66.67.9".parse().unwrap(), Some("8.8.8.8,1.1.1.1".into())))
    );
    assert_eq!(parse_tunconf("TUNCONF:10.66.67.9:;reboot:0"), Some(("10.66.67.9".parse().unwrap(), None)), "мусор в DNS отбрасывается");
    assert_eq!(parse_tunconf("TUNCONF:0.0.0.0:1.1.1.1"), None);
    assert_eq!(parse_tunconf("TUNCONF:10.66.67.3;id:1.1.1.1"), None, "инъекция в адрес невозможна");
    assert_eq!(parse_tunconf("GARBAGE"), None);
    // Туннель «готов» только когда и адрес получен, и TUN передан клиенту
    rt.tunnel_ip = Some("10.66.67.3".parse().unwrap());
    assert!(!rt.tunnel_ready());
    rt.tun_attached = true;
    assert!(!rt.tunnel_ready());
    rt.tun_configured = true;
    assert!(rt.tunnel_ready());
}

#[test]
fn tun_scripts_only_use_constants_and_parsed_ip() {
    let s = tun_configure_script("10.66.67.3".parse().unwrap());
    assert!(s.contains("ip addr add 10.66.67.3/32 dev csq0"));
    assert!(s.contains("ip link set dev csq0 mtu 900 up"));
    assert!(s.contains("TCPMSS --set-mss 840"));
    assert!(s.contains("-o csq0 -p udp --dport 443 -m comment --comment xkeen-route-vkturn -j REJECT"));
    assert!(s.contains("ip route add default dev csq0 table 222"));
    assert!(s.contains("ip rule add dev csq0 table 222 pref 222"));
    assert!(s.contains("ip rule del pref 222"), "правило не дублируется при повторной настройке");
    assert!(s.contains("ip rule add from 10.66.67.3 table 222 pref 40"));
    assert!(s.contains("ip rule add fwmark 222 table 222 pref 45"));
    let t = tun_teardown_script_for_ip(Some("10.66.67.3".parse().unwrap()));
    assert!(t.contains("TCPMSS --set-mss 840"));
    assert!(t.contains("-o csq0 -p udp --dport 443 -m comment --comment xkeen-route-vkturn -j REJECT"));
    assert!(t.contains("ip rule del pref 222 dev csq0 table 222"));
    assert!(t.contains("ip route del default dev csq0 table 222"));
    assert!(t.contains("ip rule del pref 40 from 10.66.67.3 table 222"));
    assert!(t.contains("ip rule del pref 45 fwmark 222 table 222"));
}

#[test]
fn captcha_solve_request_is_answered_and_token_hidden() {
    let mut rt = VkTurnRuntime::default();
    let now = Instant::now();
    let req = "CAPTCHA_SOLVE|auto|https://id.vk.ru/not_robot_captcha?session_token=FAKE_SESSION_TOKEN_1|FAKE_SESSION_TOKEN_1";
    assert_eq!(apply_log_line(&mut rt, req, now), LineEffect::CaptchaSolve);
    assert_eq!(rt.phase, VkTurnPhase::SolvingCaptcha);
    assert!(rt.log_tail.iter().all(|l| !l.contains("FAKE_SESSION_TOKEN_1")));
    assert!(CAPTCHA_NO_WEBVIEW_REPLY.starts_with("CAPTCHA_RESULT|error:"), "клиент ждёт error:… чтобы сразу идти дальше");
    assert!(CAPTCHA_NO_WEBVIEW_REPLY.ends_with('\n'));
}

#[test]
fn captcha_failure_is_sticky_until_connected() {
    let mut rt = VkTurnRuntime::default();
    let now = Instant::now();
    apply_log_line(&mut rt, L_VKCALLS, now);
    apply_log_line(&mut rt, L_CAPTCHA_START, now);
    assert_eq!(rt.phase, VkTurnPhase::SolvingCaptcha);
    apply_log_line(&mut rt, L_CAPTCHA_FAIL, now);
    assert_eq!(rt.phase, VkTurnPhase::CaptchaRequired);
    assert!(rt.last_error.as_deref().unwrap().contains("не робот"));
    apply_log_line(&mut rt, L_CREDS, now);
    apply_log_line(&mut rt, L_CAPTCHA_START, now);
    assert_eq!(rt.phase, VkTurnPhase::CaptchaRequired);
    apply_log_line(&mut rt, EV_READY, now);
    assert_eq!(rt.phase, VkTurnPhase::Connected);
    assert!(rt.last_error.is_none());
}

// Строки клиента csqtt с роутера: DTLS с сервером проходит, а GETCONF с неверным паролем остаётся без ответа.
const S_DTLS_OK: &str = r#"__CSQTT_STREAM__|{"attempt":177,"elapsed_ms":164,"reason":"DTLS-SRTP established","sequence":1939,"stage":"dtls","status":"ok","time_ms":1793949028092,"transport":"UDP","turn":"95.163.34.139:19302","worker":16}"#;
const S_GETCONF_START: &str = r#"__CSQTT_STREAM__|{"attempt":177,"elapsed_ms":0,"reason":"","sequence":1940,"stage":"getconf","status":"start","time_ms":1793949028092,"transport":"UDP","turn":"95.163.34.139:19302","worker":16}"#;
const S_GETCONF_TIMEOUT: &str = r#"__CSQTT_STREAM__|{"attempt":160,"elapsed_ms":5804,"reason":"GETCONF чтение ответа конфига: timeout после 4 попыток","sequence":1950,"stage":"getconf","status":"error","time_ms":1793949030728,"transport":"UDP","turn":"95.163.34.176:19302","worker":5}"#;
const S_GETCONF_OK: &str = r#"__CSQTT_STREAM__|{"attempt":1,"elapsed_ms":90,"reason":"","sequence":20,"stage":"getconf","status":"ok","time_ms":1793949030728,"transport":"UDP","turn":"95.163.34.176:19302","worker":2}"#;

#[test]
fn regression_vk_getconf_timeouts_do_not_prove_wrong_password() {
    let now = Instant::now();
    let mut rt = VkTurnRuntime {
        phase: VkTurnPhase::Authorizing,
        ..Default::default()
    };
    for _ in 0..3 {
        apply_log_line(&mut rt, S_GETCONF_TIMEOUT, now);
    }
    assert_eq!(rt.phase, VkTurnPhase::ServerUnreachable);
    assert!(rt.last_error.as_deref().unwrap().contains("пароль"));
    apply_log_line(&mut rt, "[DTLS] retry", now);
    assert_eq!(rt.phase, VkTurnPhase::ServerUnreachable);
    apply_log_line(&mut rt, EV_READY, now);
    assert_eq!(rt.phase, VkTurnPhase::Connected);
}

// Регрессия: при неверном пароле сервер csqtt молчит на GETCONF, а панель ждала строку
// WRAP_AUTH_TIMEOUT прежнего ядра — статус навсегда оставался «Подключаюсь…» без поля для пароля.
#[test]
fn silent_getconf_after_dtls_reports_unreachable_server() {
    let now = Instant::now();
    let mut rt = VkTurnRuntime {
        phase: VkTurnPhase::Authorizing,
        ..Default::default()
    };
    apply_log_line(&mut rt, S_DTLS_OK, now);
    apply_log_line(&mut rt, S_GETCONF_START, now);
    apply_log_line(&mut rt, S_GETCONF_TIMEOUT, now);
    apply_log_line(&mut rt, S_GETCONF_TIMEOUT, now);
    assert_eq!(rt.phase, VkTurnPhase::Authorizing, "одна-две потери пакетов — ещё не повод");
    apply_log_line(&mut rt, S_GETCONF_TIMEOUT, now);
    assert_eq!(rt.phase, VkTurnPhase::ServerUnreachable);
    assert!(rt.last_error.as_deref().unwrap().contains("пароль"));
    assert!(is_sticky(rt.phase), "фаза держится и показывает поле для нового пароля");

    // Журнал: успешные этапы не засоряют его JSON-ом, ошибки — коротко
    assert!(rt.log_tail.iter().all(|l| !l.contains("__CSQTT_STREAM__")));
    assert!(rt.log_tail.iter().any(|l| l == "[ПОТОК #5] getconf: GETCONF чтение ответа конфига: timeout после 4 попыток"));
}

#[test]
fn getconf_answer_resets_silence_counter() {
    let now = Instant::now();
    let mut rt = VkTurnRuntime {
        phase: VkTurnPhase::Authorizing,
        ..Default::default()
    };
    apply_log_line(&mut rt, S_GETCONF_TIMEOUT, now);
    apply_log_line(&mut rt, S_GETCONF_TIMEOUT, now);
    apply_log_line(&mut rt, S_GETCONF_OK, now);
    apply_log_line(&mut rt, S_GETCONF_TIMEOUT, now);
    apply_log_line(&mut rt, S_GETCONF_TIMEOUT, now);
    assert_eq!(rt.phase, VkTurnPhase::Authorizing, "сервер ответил — пароль верный, редкие потери не считаются");

    // При живых потоках потерянный GETCONF не объявляет пароль неверным
    let mut rt2 = VkTurnRuntime {
        connected_streams: 3,
        phase: VkTurnPhase::Connected,
        ..Default::default()
    };
    for _ in 0..5 {
        apply_log_line(&mut rt2, S_GETCONF_TIMEOUT, now);
    }
    assert_eq!(rt2.phase, VkTurnPhase::Connected);
}

#[test]
fn server_auth_errors_are_recognized() {
    let now = Instant::now();
    let mut rt = VkTurnRuntime::default();
    apply_log_line(&mut rt, L_AUTH_WRONG, now);
    assert_eq!(rt.phase, VkTurnPhase::AuthFailed);
    assert!(rt.last_error.as_deref().unwrap().contains("неверный"));
    apply_log_line(&mut rt, L_WRAP_TIMEOUT, now);
    assert_eq!(rt.phase, VkTurnPhase::AuthFailed, "таймаут после отказа не меняет понятную причину");

    let mut rt2 = VkTurnRuntime::default();
    apply_log_line(&mut rt2, L_AUTH_EXPIRED, now);
    assert!(rt2.last_error.as_deref().unwrap().contains("истёк"));

    let mut rt3 = VkTurnRuntime::default();
    apply_log_line(&mut rt3, L_WRAP_TIMEOUT, now);
    assert_eq!(rt3.phase, VkTurnPhase::ServerUnreachable);
    assert!(rt3.last_error.as_deref().unwrap().contains("пароль"), "при неверном пароле сервер молчит — подсказываем");

    let mut rt4 = VkTurnRuntime::default();
    apply_log_line(&mut rt4, EV_AUTH, now);
    assert_eq!(rt4.phase, VkTurnPhase::AuthFailed, "машинное событие ERROR authentication_rejected");
    assert!(rt4.last_error.as_deref().unwrap().contains("неверный"));
}

#[test]
fn dead_call_link_is_recognized_but_does_not_hide_working_streams() {
    let now = Instant::now();
    let mut rt = VkTurnRuntime::default();
    apply_log_line(&mut rt, L_CALL_DEAD, now);
    assert_eq!(rt.phase, VkTurnPhase::LinkInvalid);

    let mut rt2 = VkTurnRuntime::default();
    apply_log_line(&mut rt2, EV_STATS_3, now);
    apply_log_line(&mut rt2, L_CALL_DEAD, now);
    assert_eq!(rt2.phase, VkTurnPhase::Connected);
    assert!(rt2.last_error.is_some());
}

/// Регрессия WDTT: адреса TURN ВК в реальном логе идут без префикса `turn:` (95.163.34.143:19302) —
/// старый разбор их не видел, и исключения в iptables ставились только на подсеть 155.212.192.0/20.
#[test]
fn turn_addresses_are_learned_for_exemptions() {
    let mut rt = VkTurnRuntime::default();
    let now = Instant::now();
    apply_log_line(&mut rt, L_TURN_URL, now);
    apply_log_line(&mut rt, "[ГРУППА #1] Креды OK, TURN: [95.163.34.143:19302 95.163.34.131:19302], 10 воркеров", now);
    apply_log_line(&mut rt, "[СЕССИЯ #1] Relay: 95.163.34.131:62836", now);
    apply_log_line(&mut rt, "[TURN] Подключение к 127.0.0.1:3478", now);
    apply_log_line(&mut rt, "[TURN] Подключение к 10.0.0.1:3478", now);
    assert_eq!(
        rt.turn_ips.iter().map(|i| i.to_string()).collect::<Vec<_>>(),
        vec!["95.163.34.131", "95.163.34.143"]
    );
    for i in 0..100u8 {
        apply_log_line(&mut rt, &format!("[TURN] Подключение к 198.51.{i}.1:3478"), now);
    }
    assert!(rt.turn_ips.len() <= MAX_TURN_IPS, "список адресов TURN ограничен");
}

#[test]
fn log_tail_is_bounded_and_redacted() {
    let mut rt = VkTurnRuntime::default();
    for i in 0..400 {
        apply_log_line(&mut rt, &format!("log line {i}"), Instant::now());
    }
    assert_eq!(rt.log_tail.len(), LOG_TAIL);

    let r = redact_line("join https://vk.com/call/join/SecretCallToken123456789 ok");
    assert!(!r.contains("SecretCallToken123456789"));
    assert!(r.contains("call/join/Secr…"));
    let r = redact_line("x?session_token=abc123def456&variant=popup token=zzz999yyy888");
    assert!(!r.contains("abc123def456") && !r.contains("zzz999yyy888"));
    assert!(r.contains("&variant=popup"));
    let r = redact_line("[КЛИЕНТ] Запрос кредов (хеш: dVi6izW61Ty9UuE1hEkU)");
    assert!(!r.contains("dVi6izW61Ty9UuE1hEkU"), "хеш звонка скрыт: {r}");
}

#[test]
fn stall_limits() {
    assert_eq!(stall_limit(VkTurnPhase::AuthFailed), Duration::from_secs(15));
    assert_eq!(stall_limit(VkTurnPhase::LinkInvalid), Duration::from_secs(20));
    assert_eq!(stall_limit(VkTurnPhase::CaptchaRequired), Duration::from_secs(45));
    assert_eq!(stall_limit(VkTurnPhase::SolvingCaptcha), Duration::from_secs(300));
    assert_eq!(stall_limit(VkTurnPhase::Authorizing), Duration::from_secs(120));
}

#[test]
fn test_render_provider_yaml() {
    let yaml = render_provider_yaml();
    assert!(yaml.contains(PROXY_NAME));
    assert!(yaml.contains("[БС]"));
    assert!(yaml.contains("type: direct"));
    assert!(yaml.contains("interface-name: csq0"), "трафик узла уходит в TUN клиента csqtt");
    assert!(yaml.contains("routing-mark: 222"));
    assert!(yaml.contains("ip-version: ipv4"));
    assert!(yaml.contains("udp: false"));
    assert!(yaml.contains("tfo: false"));
}

#[test]
fn test_apply_and_remove_rules() {
    let yaml = "port: 7890\nrules:\n  - MATCH,DIRECT\n";
    let mut cfg = cfg_with(&["https://vk.com/call/join/abc12345"]);

    let applied = apply_rules(yaml, &cfg).expect("apply rules");
    assert!(applied.contains(RULES_BEGIN));
    assert!(applied.contains("IP-CIDR,155.212.192.0/20,DIRECT,no-resolve"));
    assert!(applied.contains("AND,((IP-CIDR,1.2.3.4/32,no-resolve),(DST-PORT,46000)),DIRECT"));
    assert_eq!(applied, apply_rules(&applied, &cfg).unwrap(), "идемпотентно");

    cfg.enabled = false;
    let disabled = apply_rules(&applied, &cfg).expect("disable rules");
    assert!(!disabled.contains(RULES_BEGIN));
    assert_eq!(disabled.trim(), yaml.trim());

    cfg.enabled = true;
    assert!(apply_rules("port: 7890\r\nrules:\r\n  - MATCH,DIRECT\r\n", &cfg).unwrap().contains("\r\n"));
    assert!(apply_rules("port: 7890\nproxies:\n", &cfg).is_err());
}

#[test]
fn test_core_asset_for_arch() {
    assert_eq!(core_asset_for_arch("arm64"), Some("csqtt-client-linux-arm64"));
    assert_eq!(core_asset_for_arch("aarch64"), Some("csqtt-client-linux-arm64"));
    assert_eq!(core_asset_for_arch("mipsle-softfloat"), None, "для MIPS сборки csqtt нет — понятная ошибка");
    assert_eq!(core_asset_for_arch("unknown_arch"), None);
    assert_eq!(elf_target_for_arch("mipsle-softfloat"), "mipsel");
    assert_eq!(elf_target_for_arch("arm64"), "aarch64");
    assert_eq!(elf_target_for_arch("armv7"), "arm");
}

/// Каждой архитектуре из сборки соответствует проверенный SHA-256 (64 hex), без заглушек.
#[test]
fn every_core_asset_has_a_real_hash() {
    let arch = "arm64";
    let asset = core_asset_for_arch(arch).unwrap();
    let hash = CORE_SHA256.iter().find(|(a, _)| *a == asset).map(|(_, h)| *h);
    let hash = hash.unwrap_or_else(|| panic!("нет хеша для {asset}"));
    assert_eq!(hash.len(), 64);
    assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(CORE_TAG.ends_with(&CORE_UPSTREAM_COMMIT[..7]), "тег релиза ядра соответствует коммиту сборки");
}

/// Пароль сервера csqtt и токен VK — секреты: в API настроек они скрыты, а «******» при сохранении не затирает настоящий.
#[test]
fn settings_api_masks_and_preserves_tunnel_password() {
    let mut cfg = crate::config::AppConfig::default();
    cfg.vkturn.password = "top-secret-pw".into();
    cfg.vkturn.vk_token = Some("vk1.a.VerySecretTokenLongString".into());
    let masked = crate::api::mask_settings_for_api(&cfg);
    assert_eq!(masked["vkturn"]["password"], "******");
    assert_eq!(masked["vkturn"]["vk_token"], "vk1.a.***");
    assert!(!masked.to_string().contains("top-secret-pw"));
    assert!(!masked.to_string().contains("VerySecretTokenLongString"));
    let merged = crate::api::merge_settings_update(&cfg, &masked).expect("merge masked settings");
    assert_eq!(merged.vkturn.password, "top-secret-pw");
}

#[tokio::test]
async fn regression_save_vkturn_auth_makes_zero_vk_api_calls() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = hits.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((_stream, _)) = listener.accept().await {
            hits_clone.fetch_add(1, Ordering::SeqCst);
        }
    });

    let (root, mut state) = setup_saved_state("auth-zero-vk-calls").await;
    state.http = reqwest::Client::builder()
        .resolve("api.vk.ru", addr)
        .resolve("api.vk.com", addr)
        .proxy(reqwest::Proxy::all(format!("http://{addr}")).unwrap())
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap();

    let req = crate::api::VkTurnAuthSaveReq {
        url: Some("https://oauth.vk.ru/blank.html#access_token=vk1.a.ZeroApiCallSyntheticToken&user_id=777111".into()),
        ..Default::default()
    };
    let result = response_json(
        crate::api::save_vkturn_auth(axum::extract::State(state.clone()), axum::Json(req)).await,
    )
    .await;
    assert_eq!(result["success"], true);
    assert_eq!(result["data"]["user_id"], 777111);
    assert_eq!(result["data"]["verified"], true);
    assert_eq!(hits.load(Ordering::SeqCst), 0, "POST /api/vkturn/auth/save MUST NOT call api.vk.com/api.vk.ru");

    let cfg = state.cfg_snapshot().await.vkturn.clone();
    assert_eq!(cfg.vk_token.as_deref(), Some("vk1.a.ZeroApiCallSyntheticToken"));
    assert!(!cfg.device_id.trim().is_empty(), "device_id must be auto-generated");
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn test_vk_auth_endpoints_save_and_logout() {
    let (root, mut state) = setup_saved_state("auth").await;
    state.http = reqwest::Client::builder()
        .proxy(reqwest::Proxy::all("http://127.0.0.1:1").unwrap())
        .timeout(Duration::from_secs(2)).build().unwrap();

    // 1. Сохранение авторизации через фрагмент URL
    let req = crate::api::VkTurnAuthSaveReq {
        url: Some("https://oauth.vk.ru/blank.html#access_token=vk1.a.UnitTestSecretToken&user_id=88889999".into()),
        auth_mode: Some("oauth".into()),
        ..Default::default()
    };
    let resp = crate::api::save_vkturn_auth(axum::extract::State(state.clone()), axum::Json(req)).await;
    let v = response_json(resp).await;
    assert_eq!(v["success"], true);
    assert_eq!(v["data"]["user_id"], 88889999);
    assert_eq!(v["data"]["verified"], true);

    let cur_cfg = state.config.read().await.vkturn.clone();
    assert_eq!(cur_cfg.vk_token.as_deref(), Some("vk1.a.UnitTestSecretToken"));
    assert_eq!(cur_cfg.vk_user_id, Some(88889999));
    assert_eq!(cur_cfg.auth_mode, "oauth");

    // 2. Проверка статуса API на отдачу маскированного токена и профиля
    let st_resp = crate::api::get_vkturn_status(axum::extract::State(state.clone())).await;
    let st = response_json(st_resp).await;
    assert_eq!(st["data"]["has_token"], true);
    assert_eq!(st["data"]["vk_token"], "vk1.a.***");
    assert_eq!(st["data"]["vk_user_id"], 88889999);

    // 3. Выход из аккаунта
    let logout_resp = crate::api::logout_vkturn_auth(axum::extract::State(state.clone())).await;
    let lv = response_json(logout_resp).await;
    assert_eq!(lv["success"], true);

    let logged_out_cfg = state.config.read().await.vkturn.clone();
    assert!(logged_out_cfg.vk_token.is_none());
    assert!(logged_out_cfg.vk_user_id.is_none());
    assert!(logged_out_cfg.vk_user_name.is_none());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_is_whitelist_server_full_vkturn() {
    let mut cfg = crate::config::AppConfig::default();
    cfg.whitelist_providers.push(PROVIDER_ID.to_string());
    assert!(crate::failover::is_whitelist_server_full(PROXY_NAME, "any_id", Some(PROVIDER_ID), &cfg));
}

// ---------- Анти-регрессионные тесты ----------

#[tokio::test]
async fn regression_vk_switch_rejects_unready_tunnel_before_contacting_mihomo() {
    let root = std::env::temp_dir();
    let mgr = VkTurnManager::with_core_path(root.join("nonexistent-csqtt"));
    let state = test_state(&root, mgr, 1);
    let error = crate::api::execute_server_switch_workflow(&state, PROXY_NAME).await.unwrap_err();
    assert!(error.contains("Туннель ещё не подключился"), "unexpected error: {error}");
}

#[tokio::test]
async fn regression_vk_switch_rejects_tun_without_connected_streams() {
    let root = std::env::temp_dir();
    let mgr = VkTurnManager::with_core_path(root.join("nonexistent-csqtt"));
    {
        let mut rt = mgr.rt.write().await;
        rt.tunnel_ip = Some("10.0.0.2".parse().unwrap());
        rt.tun_attached = true;
        rt.tun_configured = true;
        rt.connected_streams = 0;
    }
    let state = test_state(&root, mgr, 1);
    let error = crate::api::execute_server_switch_workflow(&state, PROXY_NAME).await.unwrap_err();
    assert!(error.contains("Туннель ещё не подключился"), "unexpected error: {error}");
}

fn test_state(root: &std::path::Path, mgr: Arc<VkTurnManager>, mihomo_port: u16) -> crate::AppState {
    let yaml_path = root.join("config.yaml");
    let json_path = root.join("config.json");
    let mut cfg = crate::config::AppConfig::default();
    cfg.mihomo.config_path = yaml_path.display().to_string();
    cfg.mihomo.port = mihomo_port;
    let config_arc = Arc::new(tokio::sync::RwLock::new(Arc::new(cfg)));
    let ag = Arc::new(crate::antigravity::AntigravityManager::new(config_arc.clone()));
    crate::AppState {
        config: config_arc,
        config_path: Arc::new(json_path),
        http: reqwest::Client::new(),
        failover_log: Arc::new(crate::failover::FailoverLog::default()),
        routing_lock: Arc::new(tokio::sync::Mutex::new(())),
        config_lock: Arc::new(tokio::sync::Mutex::new(())),
        speedtest_lock: Arc::new(tokio::sync::Mutex::new(())),
        zapret_lock: Arc::new(tokio::sync::Mutex::new(())),
        antigravity: ag,
        vkturn: mgr,
        multiwan: crate::multiwan::MultiWanManager::new(),
    }
}

/// Мок Mihomo: на любой запрос отвечает 204 (reload «принят»).
async fn spawn_mock_mihomo_204() -> u16 {
    use tokio::io::AsyncReadExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16384];
                let _ = sock.read(&mut buf).await;
                let _ = sock.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n").await;
                let _ = sock.shutdown().await;
            });
        }
    });
    port
}

async fn response_json(resp: axum::response::Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

const BASE_YAML: &str = "mode: rule\nproxies: []\nproxy-providers:\nproxy-groups:\n  - name: PROXY\n    type: select\n    proxies: [DIRECT]\nrules:\n  - MATCH,PROXY\n";

async fn setup_saved_state(tag: &str) -> (std::path::PathBuf, crate::AppState) {
    let root = std::env::temp_dir().join(format!("xkeen-vkturn-{tag}-{}", crate::auth::random_hex(8)));
    std::fs::create_dir_all(&root).unwrap();
    let port = spawn_mock_mihomo_204().await;
    let state = test_state(&root, VkTurnManager::with_core_path(root.join("no-core")), port);
    std::fs::write(root.join("config.yaml"), BASE_YAML).unwrap();
    let cfg = (**state.config.read().await).clone();
    crate::config::save(&root.join("config.json"), &cfg).await.unwrap();
    (root, state)
}

fn enable_req() -> crate::api::SaveVkTurnConfigReq {
    crate::api::SaveVkTurnConfigReq {
        enabled: Some(true),
        peer: Some("1.2.3.4".into()),
        password: Some("s3cret-pass".into()),
        links: Some(vec!["https://vk.com/call/join/abcdEFGH1234".into()]),
        ..Default::default()
    }
}

/// Ревью: обработчик сам захватывал routing_lock/config_lock, а затем ConfigTx::begin
/// захватывал их повторно — вечная взаимная блокировка.
/// csqtt: провайдер (direct через csq0) добавляется сразу при включении и попадает в серверы БС.
#[tokio::test]
async fn regression_save_config_does_not_deadlock_and_adds_provider() {
    let (root, state) = setup_saved_state("save").await;
    let resp = tokio::time::timeout(
        Duration::from_secs(15),
        crate::api::save_vkturn_config(axum::extract::State(state.clone()), axum::Json(enable_req())),
    )
    .await
    .expect("сохранение VK-туннеля зависло (взаимная блокировка)");
    let v = response_json(resp).await;
    assert_eq!(v["success"], true, "ответ: {v}");
    assert!(state.routing_lock.try_lock().is_ok(), "routing_lock остался занятым");
    assert!(state.config_lock.try_lock().is_ok(), "config_lock остался занятым");

    let saved = state.config.read().await.vkturn.clone();
    assert_eq!(saved.peer, "1.2.3.4:46000", "PEER-порт по умолчанию подставлен");
    assert_eq!(saved.links, vec!["https://vk.com/call/join/abcdEFGH1234"]);

    let yaml = std::fs::read_to_string(root.join("config.yaml")).unwrap();
    assert!(yaml.contains(RULES_BEGIN), "правила DIRECT для TURN/VPS ставятся сразу");
    assert!(yaml.contains("  vkturn:"), "провайдер VK-туннеля добавлен: {yaml}");
    let prov = std::fs::read_to_string(root.join("providers").join("vkturn.yaml")).unwrap();
    assert!(prov.contains("interface-name: csq0"));
    assert!(prov.contains("routing-mark: 222"));
    assert!(state.config.read().await.whitelist_providers.iter().any(|p| p == PROVIDER_ID));

    // Повторное сохранение не теряет пароль
    let v = response_json(
        crate::api::save_vkturn_config(
            axum::extract::State(state.clone()),
            axum::Json(crate::api::SaveVkTurnConfigReq { streams: Some(30), ..Default::default() }),
        )
        .await,
    )
    .await;
    assert_eq!(v["success"], true, "ответ: {v}");
    assert_eq!(state.config.read().await.vkturn.password, "s3cret-pass", "пароль сохраняется");
    assert_eq!(state.config.read().await.vkturn.streams, 30);

    // Выключение через тот же обработчик тоже не зависает и снимает правила
    let resp = tokio::time::timeout(
        Duration::from_secs(15),
        crate::api::vkturn_action(
            axum::extract::State(state.clone()),
            axum::Json(crate::api::VkTurnActionReq { action: "disable".into() }),
        ),
    )
    .await
    .expect("выключение VK-туннеля зависло");
    assert_eq!(response_json(resp).await["success"], true);
    assert!(!std::fs::read_to_string(root.join("config.yaml")).unwrap().contains(RULES_BEGIN));

    // Сброс через reset очищает peer, password и links
    let reset_resp = tokio::time::timeout(
        Duration::from_secs(15),
        crate::api::vkturn_action(
            axum::extract::State(state.clone()),
            axum::Json(crate::api::VkTurnActionReq { action: "reset".into() }),
        ),
    )
    .await
    .expect("сброс VK-туннеля завис");
    let reset_json = response_json(reset_resp).await;
    assert_eq!(reset_json["success"], true);
    let cur = state.config.read().await.vkturn.clone();
    assert!(!cur.enabled);
    assert!(cur.peer.is_empty());
    assert!(cur.password.is_empty());
    assert!(cur.links.is_empty());

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn regression_reset_clears_profile_token_and_runtime_state() {
    let (root, state) = setup_saved_state("reset-profile-token").await;
    let req = crate::api::SaveVkTurnConfigReq {
        enabled: Some(true),
        peer: Some("example.com:46000".into()),
        password: Some("dummy".into()),
        auth_mode: Some("profile_token".into()),
        profile_token: Some("profile-secret".into()),
        vk_token: Some("vk1.a.PersonalSavedToken".into()),
        streams: Some(35),
        ..Default::default()
    };
    let saved = response_json(crate::api::save_vkturn_config(axum::extract::State(state.clone()), axum::Json(req)).await).await;
    assert_eq!(saved["success"], true);
    {
        let mut rt = state.vkturn.rt.write().await;
        rt.phase = VkTurnPhase::AuthFailed;
        rt.last_error = Some("Сервер csqtt отклонил пароль".into());
        rt.error_source = Some("csqtt");
        rt.error_reason = Some("password_invalid");
        rt.restarts = 4;
        rt.bytes_up = 1024;
        rt.bytes_down = 2048;
        rt.log_tail.push_back("old log".into());
    }

    let reset_resp = crate::api::vkturn_action(
        axum::extract::State(state.clone()),
        axum::Json(crate::api::VkTurnActionReq { action: "reset".into() }),
    )
    .await;
    let reset_json = response_json(reset_resp).await;
    assert_eq!(reset_json["success"], true);
    assert!(!reset_json.to_string().contains("PersonalSavedToken"));

    let cur = state.config.read().await.vkturn.clone();
    assert!(!cur.enabled);
    assert!(cur.peer.is_empty());
    assert!(cur.password.is_empty());
    assert!(cur.links.is_empty());
    assert!(cur.profile_token.is_none());
    assert_eq!(cur.auth_mode, "oauth");
    assert_eq!(cur.vk_token.as_deref(), Some("vk1.a.PersonalSavedToken"));

    let rt = state.vkturn.rt.read().await;
    assert_eq!(rt.phase, VkTurnPhase::Disabled);
    assert!(rt.last_error.is_none());
    assert!(rt.error_source.is_none());
    assert!(rt.error_reason.is_none());
    assert_eq!(rt.restarts, 0);
    assert_eq!(rt.bytes_up, 0);
    assert_eq!(rt.bytes_down, 0);
    assert!(rt.log_tail.is_empty());
    drop(rt);

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn regression_logout_keeps_profile_source_and_running_status() {
    let (root, state) = setup_saved_state("profile-logout").await;
    let req = crate::api::SaveVkTurnConfigReq {
        enabled: Some(true), peer: Some("example.com:46000".into()), password: Some("dummy".into()),
        auth_mode: Some("profile_token".into()), profile_token: Some("profile-synthetic".into()),
        vk_token: Some("vk1.a.PersonalSyntheticToken".into()), ..Default::default()
    };
    let saved = response_json(crate::api::save_vkturn_config(axum::extract::State(state.clone()), axum::Json(req)).await).await;
    assert_eq!(saved["success"], true);
    state.vkturn.rt.write().await.phase = VkTurnPhase::Connected;
    let result = response_json(crate::api::logout_vkturn_auth(axum::extract::State(state.clone())).await).await;
    assert_eq!(result["success"], true);
    assert_eq!(state.vkturn.rt.read().await.phase, VkTurnPhase::Connected);
    let persisted = crate::config::load(&root.join("config.json"));
    assert_eq!(selected_vk_token(&persisted.vkturn), Some("profile-synthetic"));
    assert!(persisted.vkturn.vk_token.is_none());
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn regression_direct_profile_import_preserves_source_and_workers() {
    let (root, state) = setup_saved_state("direct-profile").await;
    let req = crate::api::SaveVkTurnConfigReq {
        enabled: Some(true),
        peer: Some("csqtt://connect?v=2&host=example.com&peer=46000&password=abc%2Bxyz&hashes=abcdefghijklmnop+qrstuvwxyzABCDEF&power=27".into()),
        vk_token: Some("vk1.a.PersonalSyntheticToken".into()),
        ..Default::default()
    };
    let result = response_json(crate::api::save_vkturn_config(axum::extract::State(state.clone()), axum::Json(req)).await).await;
    assert_eq!(result["success"], true);
    let saved = state.config.read().await.vkturn.clone();
    assert_eq!(saved.password, "abc+xyz");
    assert_eq!(saved.auth_mode, "manual");
    assert_eq!(call_hashes(&saved), vec!["abcdefghijklmnop", "qrstuvwxyzABCDEF"]);
    assert_eq!(saved.streams, 30);
    assert_eq!(selected_vk_token(&saved), None);
    let req = crate::api::SaveVkTurnConfigReq {
        peer: Some("csqtt://connect?v=2&host=second.example&peer=443&password=p&token=profile-synthetic&workers=35".into()),
        ..Default::default()
    };
    let result = response_json(crate::api::save_vkturn_config(axum::extract::State(state.clone()), axum::Json(req)).await).await;
    assert_eq!(result["success"], true);
    let saved = state.config.read().await.vkturn.clone();
    assert!(saved.links.is_empty());
    assert_eq!(selected_vk_token(&saved), Some("profile-synthetic"));
    assert_eq!(saved.vk_token.as_deref(), Some("vk1.a.PersonalSyntheticToken"));
    assert_eq!(saved.streams, 40);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn regression_profile_token_is_separate_and_masked() {
    let (root, state) = setup_saved_state("profile-token").await;
    let req: crate::api::SaveVkTurnConfigReq = serde_json::from_value(serde_json::json!({
        "enabled": true, "peer": "example.com:46000", "password": "dummy",
        "auth_mode": "profile_token", "profile_token": "profile-secret", "vk_token": "personal-secret", "streams": 27
    })).unwrap();
    let result = response_json(crate::api::save_vkturn_config(axum::extract::State(state.clone()), axum::Json(req)).await).await;
    assert_eq!(result["success"], true);
    let saved = state.config.read().await.vkturn.clone();
    assert_eq!(selected_vk_token(&saved), Some("profile-secret"));
    assert_eq!(saved.vk_token.as_deref(), Some("personal-secret"));
    assert_eq!(effective_workers(&saved), 30);
    let masked = crate::api::mask_settings_for_api(&**state.config.read().await);
    assert!(!masked.to_string().contains("profile-secret"));
    assert!(!masked.to_string().contains("personal-secret"));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn regression_manual_source_requires_hashes_even_with_saved_account() {
    let mut source = cfg_with(&["abcdefghijklmnop"]);
    source.vk_token = Some("synthetic-token".into());
    source.auth_mode = "manual".into();
    assert_eq!(selected_vk_token(&source), None);
    assert_eq!(call_hashes(&source), vec!["abcdefghijklmnop"]);
    source.auth_mode = "oauth".into();
    assert_eq!(selected_vk_token(&source), Some("synthetic-token"));
    let (root, state) = setup_saved_state("manual-source").await;
    let req = crate::api::SaveVkTurnConfigReq {
        auth_mode: Some("manual".into()),
        vk_token: Some("synthetic-token".into()),
        links: Some(vec![]),
        ..enable_req()
    };
    let result = response_json(crate::api::save_vkturn_config(axum::extract::State(state.clone()), axum::Json(req)).await).await;
    assert_eq!(result["success"], false);
    assert!(!state.config.read().await.vkturn.enabled);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn regression_enable_requires_peer_password_and_vk_link() {
    let (root, state) = setup_saved_state("validate").await;
    for (req, what) in [
        (crate::api::SaveVkTurnConfigReq { peer: Some(String::new()), ..enable_req() }, "без адреса сервера"),
        (crate::api::SaveVkTurnConfigReq { password: Some(String::new()), ..enable_req() }, "без пароля"),
        (crate::api::SaveVkTurnConfigReq { links: Some(vec![]), ..enable_req() }, "без ссылки"),
        (
            crate::api::SaveVkTurnConfigReq {
                links: Some(vec!["https://telemost.yandex.ru/j/12345678".into()]),
                ..enable_req()
            },
            "со ссылкой Телемоста",
        ),
        (crate::api::SaveVkTurnConfigReq { password: Some("a\nb".into()), ..enable_req() }, "с переводом строки в пароле"),
    ] {
        let v = response_json(crate::api::save_vkturn_config(axum::extract::State(state.clone()), axum::Json(req)).await).await;
        assert_eq!(v["success"], false, "включение {what} должно отклоняться: {v}");
    }
    assert!(!state.config.read().await.vkturn.enabled);
    let _ = std::fs::remove_dir_all(&root);
}

/// Ревью: два одновременных restart() перезаписывали канал остановки — первый надзор «осиротевал»,
/// и оказывались два клиента.
#[tokio::test]
async fn regression_concurrent_restarts_leave_single_supervisor() {
    let root = std::env::temp_dir().join(format!("xkeen-vkturn-race-{}", crate::auth::random_hex(8)));
    std::fs::create_dir_all(&root).unwrap();
    // Файл существует, но не исполняется: надзор жив и ждёт паузу после неудачного запуска.
    let fake_core = root.join("fake-core.txt");
    std::fs::write(&fake_core, "not a binary").unwrap();
    let mgr = VkTurnManager::with_core_path(&fake_core);
    let state = test_state(&root, mgr.clone(), 1);
    let cfg = cfg_with(&["https://vk.com/call/join/abcdEFGH1234"]);

    tokio::join!(
        mgr.restart(cfg.clone(), state.clone()),
        mgr.restart(cfg.clone(), state.clone()),
        mgr.restart(cfg.clone(), state.clone()),
    );
    assert_eq!(mgr.active_supervisors(), 1, "после одновременных перезапусков должен остаться один надзор");
    mgr.restart(cfg.clone(), state.clone()).await;
    assert_eq!(mgr.active_supervisors(), 1);
    mgr.stop().await;
    assert_eq!(mgr.active_supervisors(), 0, "stop() обязан дождаться завершения надзора");
    assert_eq!(mgr.rt.read().await.phase, VkTurnPhase::Disabled);

    // Без пароля клиент не запускается вовсе (csqtt сразу вышел бы с ошибкой)
    let mut no_pw = cfg.clone();
    no_pw.password.clear();
    mgr.restart(no_pw, state.clone()).await;
    assert_eq!(mgr.active_supervisors(), 0);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn regression_explanatory_phases_survive_backoff() {
    assert!(keeps_phase_during_backoff(VkTurnPhase::CaptchaRequired));
    assert!(keeps_phase_during_backoff(VkTurnPhase::LinkInvalid));
    assert!(keeps_phase_during_backoff(VkTurnPhase::AuthFailed));
    assert!(!keeps_phase_during_backoff(VkTurnPhase::Crashed));
    assert!(!keeps_phase_during_backoff(VkTurnPhase::Degraded));
    assert!(!keeps_phase_during_backoff(VkTurnPhase::Connected));
}

#[test]
fn decide_after_exit_definitive_failures_pause_and_notify_once() {
    for phase in [VkTurnPhase::CaptchaRequired, VkTurnPhase::LinkInvalid, VkTurnPhase::AuthFailed] {
        let mut backoff = Duration::from_secs(5);
        let mut last = None;
        let d1 = decide_after_exit(phase, Duration::from_secs(10), &mut backoff, &mut last);
        assert_eq!(d1.wait, Duration::from_secs(600), "{phase:?}: не долбим ВК и сервер");
        assert!(d1.notice.is_some());
        let d2 = decide_after_exit(phase, Duration::from_secs(10), &mut backoff, &mut last);
        assert!(d2.notice.is_none(), "{phase:?}: повторное уведомление — спам");
        let d3 = decide_after_exit(phase, Duration::from_secs(400), &mut backoff, &mut last);
        assert!(d3.notice.is_some(), "{phase:?}: после долгой работы — новая серия");
    }
}

#[test]
fn decide_after_exit_backoff_grows_and_resets() {
    let mut backoff = Duration::from_secs(5);
    let mut last = None;
    let d = decide_after_exit(VkTurnPhase::Crashed, Duration::from_secs(1), &mut backoff, &mut last);
    assert_eq!(d.wait, Duration::from_secs(10));
    for _ in 0..10 {
        decide_after_exit(VkTurnPhase::Crashed, Duration::from_secs(1), &mut backoff, &mut last);
    }
    assert_eq!(backoff, Duration::from_secs(120), "пауза ограничена 120 с");
    let d = decide_after_exit(VkTurnPhase::Crashed, Duration::from_secs(301), &mut backoff, &mut last);
    assert_eq!(d.wait, Duration::from_secs(5), "после долгой работы пауза сбрасывается");
}

/// Ревью: без исключений в iptables трафик клиента мог уйти в xkeen_mask (петля) или под nfqws.
#[test]
fn iptables_exemptions_cover_turn_and_peer() {
    let mut turn = BTreeSet::new();
    turn.insert("203.0.113.50".parse().unwrap());
    turn.insert("155.212.200.1".parse().unwrap()); // уже покрыт подсетью ВК
    let dsts = exempt_destinations(Some("198.51.100.7".parse().unwrap()), &turn);
    let mut expected = VK_NETWORK_CIDRS.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    expected.push("203.0.113.50/32".into());
    expected.push("198.51.100.7/32".into());
    assert_eq!(dsts, expected);
    assert_eq!(exempt_destinations(None, &BTreeSet::new()), VK_NETWORK_CIDRS);

    let apply = iptables_apply_script(&dsts);
    assert!(apply.contains("for ch in xkeen xkeen_mask XKEEN_BS zapret"));
    assert!(apply.contains("iptables -w -t"));
    assert!(!apply.contains("-w 2"));
    assert!(!apply.contains("-A XKEEN_VKTURN"), "RETURN внутри подцепочки не выводит пакет из вызывающей цепочки");
    assert!(apply.contains("-m mark --mark 222 -m comment --comment xkeen-route-vkturn -j RETURN"));
    assert!(apply.contains("-o csq0 -m comment --comment xkeen-route-vkturn -j RETURN"));
    assert!(apply.contains("-i csq0 -m comment --comment xkeen-route-vkturn -j RETURN"));
    assert!(apply.contains("-I \"$ch\" 1 -m mark --mark 222"));
    assert!(apply.contains("|| continue"), "отсутствующая цепочка пропускается");
    let remove = iptables_remove_script();
    assert!(remove.contains("for ch in xkeen xkeen_mask XKEEN_BS zapret"));
    assert!(remove.contains("iptables -w -t"));
    assert!(!remove.contains("-w 2"));
    assert!(!remove.contains("eval"), "AUD-38: eval запрещён");
    assert!(remove.contains("--comment xkeen-route-vkturn"), "должен удалять inline-правила без eval");
    assert!(remove.contains("-F XKEEN_VKTURN"));
    assert!(remove.contains("-X XKEEN_VKTURN"));
}

#[tokio::test]
async fn resolve_peer_ipv4_accepts_literal_and_rejects_garbage() {
    assert_eq!(resolve_peer_ipv4("1.2.3.4:46000").await, Some("1.2.3.4".parse().unwrap()));
    assert_eq!(resolve_peer_ipv4("no-port").await, None);
}

#[test]
fn regression_narrow_direct_rules_and_router_exemptions() {
    let cfg = cfg_with(&["https://vk.com/call/join/abcdEFGH1234"]);
    let block = rules_block(&cfg);
    assert!(block.contains("IP-CIDR,155.212.192.0/20,DIRECT,no-resolve"));
    assert!(block.contains("AND,((IP-CIDR,1.2.3.4/32,no-resolve),(DST-PORT,46000)),DIRECT"));
    assert!(!block.contains("  - IP-CIDR,1.2.3.4/32,DIRECT,no-resolve"));

    // csqtt:// схема и IPv6 должны корректно разбираться и ограничиваться портом
    let mut cfg_csqtt = cfg_with(&["https://vk.com/call/join/abcdEFGH1234"]);
    cfg_csqtt.peer = "csqtt://1.2.3.4:46000/test".into();
    let block_csqtt = rules_block(&cfg_csqtt);
    assert!(block_csqtt.contains("AND,((IP-CIDR,1.2.3.4/32,no-resolve),(DST-PORT,46000)),DIRECT"));

    let mut cfg_v6 = cfg_with(&["https://vk.com/call/join/abcdEFGH1234"]);
    cfg_v6.peer = "[2001:db8::1]:46000".into();
    let block_v6 = rules_block(&cfg_v6);
    assert!(block_v6.contains("AND,((IP-CIDR6,2001:db8::1/128,no-resolve),(DST-PORT,46000)),DIRECT"));
    assert!(block.contains("DOMAIN,api.vk.com,DIRECT"));
    assert!(block.contains("DOMAIN,oauth.vk.ru,DIRECT"));
    assert!(!block.contains("DOMAIN,vk.com,DIRECT"));
    assert!(!block.contains("DOMAIN,vk.ru,DIRECT"));
    assert!(!block.contains("87.240.128.0/18"));
    assert!(!block.contains("95.213.0.0/17"));

    let mut turn = BTreeSet::new();
    turn.insert("87.240.130.10".parse().unwrap());
    turn.insert("95.213.10.20".parse().unwrap());
    turn.insert("203.0.113.50".parse().unwrap());
    let dsts = exempt_destinations(Some("198.51.100.7".parse().unwrap()), &turn);
    assert!(!dsts.contains(&"87.240.130.10/32".to_string()));
    assert!(!dsts.contains(&"95.213.10.20/32".to_string()));
    assert!(dsts.contains(&"203.0.113.50/32".to_string()));
    assert!(dsts.contains(&"198.51.100.7/32".to_string()));

    let apply = iptables_apply_script(&dsts);
    assert!(apply.contains("for ch in xkeen xkeen_mask XKEEN_BS zapret"));
    assert!(apply.contains("case \"$ch\" in"));
    assert!(apply.contains("xkeen_mask|zapret)"));
    let remove = iptables_remove_script();
    assert!(remove.contains("for ch in xkeen xkeen_mask XKEEN_BS zapret"));
}

#[test]
fn regression_vkturn_25_tun_configure_precleans_stale_csq0_and_supervise_tears_down() {
    let script = tun_configure_script("10.66.67.3".parse().unwrap());
    let check_pos = script
        .find("if printf '%s\\n' \"$existing_rules\"")
        .expect("foreign rule guard must stay");
    for stale_cleanup in [
        "ip rule del pref 222 dev csq0 table 222",
        "ip rule del pref 45 fwmark 222 table 222",
        "ip route del default dev csq0 table 222",
        "ip addr flush dev csq0",
    ] {
        let pos = script
            .find(stale_cleanup)
            .unwrap_or_else(|| panic!("missing pre-cleanup command: {stale_cleanup}"));
        assert!(
            pos < check_pos,
            "stale csq0 cleanup `{stale_cleanup}` must run BEFORE foreign rule check"
        );
    }
    assert!(
        script.contains("ip rule del pref 40 from") && script.find("ip rule del pref 40 from").unwrap() < check_pos,
        "stale pref 40 from old csq0 address must be pre-cleaned before foreign rule check"
    );

    let src = concat!(include_str!("auth.rs"), "\n", include_str!("tunnel.rs"), "\n", include_str!("health.rs"), "\n", include_str!("mod.rs"));
    let sup_body = src
        .split("async fn supervise(")
        .nth(1)
        .and_then(|s| s.split("fn spawn_log_reader(").next())
        .expect("supervise function must exist");
    assert!(
        sup_body.contains("tun_teardown_script_for_ip") && sup_body.contains("rt.tun_configured = false"),
        "supervise post-exit must tear down csq0 routes/rules and reset tun_configured before backoff"
    );

    let commit_body = src
        .split("pub async fn commit_vkturn")
        .nth(1)
        .and_then(|s| s.split("struct Supervisor").next())
        .expect("commit_vkturn function must exist");
    assert!(
        commit_body.contains("delete_provider_from_yaml"),
        "commit_vkturn must remove phantom vkturn provider when tunnel is disabled"
    );
}

#[test]
fn regression_vkturn_speed_fix_mtu_mss_quic_and_mark222_exemptions() {
    // 1. MTU TUN = 900 / TCP MSS = 840 (учитывает оверхед WebRTC/TURN/WRAP-SRTP и пониженный Path MTU на LTE)
    assert_eq!(TUN_MTU, 900);
    assert_eq!(TUN_TCP_MSS, 840);

    // 2. TCP MSS clamping и мгновенный fallback с QUIC (UDP/443 REJECT) на csq0 + очистка
    let configure = tun_configure_script("10.66.67.3".parse().unwrap());
    let teardown = tun_teardown_script_for_ip(Some("10.66.67.3".parse().unwrap()));
    for ch in ["POSTROUTING", "OUTPUT"] {
        assert!(configure.contains(ch), "отсутствует цепочка исходящего зажима MSS: {ch}");
    }
    for ch in ["PREROUTING", "INPUT", "FORWARD"] {
        assert!(configure.contains(ch), "отсутствует цепочка входящего зажима MSS: {ch}");
    }
    assert!(configure.contains("-o csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 840"));
    assert!(configure.contains("-i csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 840"));
    assert!(configure.contains("-o csq0 -p udp --dport 443 -m comment --comment xkeen-route-vkturn -j REJECT"));

    assert!(teardown.contains("-o csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 840"));
    assert!(teardown.contains("-i csq0 -p tcp --tcp-flags SYN,RST SYN -m comment --comment xkeen-route-vkturn -j TCPMSS --set-mss 840"));
    assert!(teardown.contains("-o csq0 -p udp --dport 443 -m comment --comment xkeen-route-vkturn -j REJECT"));

    // 3. Inline-исключения в xkeen/xkeen_mask/XKEEN_BS/zapret для mark 222 и интерфейса csq0 + зачистка legacy XKEEN_VKTURN
    let apply = iptables_apply_script(&[]);
    assert!(!apply.contains("-A XKEEN_VKTURN"));
    assert!(apply.contains("-I \"$ch\" 1 -m mark --mark 222 -m comment --comment xkeen-route-vkturn -j RETURN"));
    assert!(apply.contains("-I \"$ch\" 1 -o csq0 -m comment --comment xkeen-route-vkturn -j RETURN"));
    assert!(apply.contains("-I \"$ch\" 1 -i csq0 -m comment --comment xkeen-route-vkturn -j RETURN"));

    let remove = iptables_remove_script();
    assert!(!remove.contains("eval"));
    assert!(remove.contains("--comment xkeen-route-vkturn"));
    assert!(remove.contains("-D \"$ch\" -j XKEEN_VKTURN"));
    assert!(remove.contains("-F XKEEN_VKTURN"));
    assert!(remove.contains("for ch in OUTPUT FORWARD; do"));

    // 4. Провайдер vkturn использует IPv4-only и tfo: false (включая добавление и миграцию config.yaml)
    let prov_yaml = render_provider_yaml();
    assert!(prov_yaml.contains("ip-version: ipv4"));
    assert!(prov_yaml.contains("tfo: false"));
    assert!(!prov_yaml.contains("tfo: true"));

    let base = "proxy-providers:\n  other:\n    type: file\n    override:\n      tfo: true\nrules:\n  - MATCH,DIRECT\n";
    let with_vk = crate::routing::add_file_provider_to_yaml(base, PROVIDER_ID, "./providers/vkturn.yaml", None, None).unwrap();
    let vk_section = with_vk.split("  vkturn:").nth(1).unwrap().split("  other:").next().unwrap();
    assert!(vk_section.contains("tfo: false"), "add_file_provider_to_yaml обязан ставить tfo: false для vkturn: {vk_section}");
    assert!(!vk_section.contains("tfo: true"));
    let other_section = with_vk.split("  other:").nth(1).unwrap();
    assert!(other_section.contains("tfo: true"), "другие провайдеры не должны терять tfo: true");

    let legacy_yaml = "proxy-providers:\r\n  sub1:\r\n    type: http\r\n    override:\r\n      tfo: true\r\n  vkturn:\r\n    type: file\r\n    override:\r\n      udp: true\r\n      tfo: true\r\n  sub2:\r\n    type: file\r\n    override:\r\n      tfo: true\r\nrules:\r\n  - MATCH,PROXY\r\n";
    let normalized = normalize_vkturn_provider_in_yaml(legacy_yaml);
    assert!(normalized.contains("\r\n"), "CRLF должен сохраняться");
    let norm_vk = normalized.split("  vkturn:").nth(1).unwrap().split("  sub2:").next().unwrap();
    assert!(norm_vk.contains("tfo: false") && !norm_vk.contains("tfo: true"));
    assert!(normalized.split("  sub1:").nth(1).unwrap().split("  vkturn:").next().unwrap().contains("tfo: true"));
    assert!(normalized.split("  sub2:").nth(1).unwrap().contains("tfo: true"));
    assert_eq!(normalize_vkturn_provider_in_yaml(&normalized), normalized, "идемпотентность нормализации");
    let unchanged = "proxy-providers:\n  vkturn:\n    type: file\n    path: ./providers/vkturn.yaml\nrules:\n  - MATCH,PROXY\n";
    assert_eq!(normalize_vkturn_provider_in_yaml(unchanged), unchanged);
}

#[test]
fn test_vkturn_provider_disables_udp_quic() {
    let yaml = render_provider_yaml();
    assert!(yaml.contains("udp: false"), "VK Calls provider must disable UDP/QUIC to force instant TCP: {yaml}");
}

#[test]
fn test_iptables_apply_script_includes_filter_reject() {
    let script = iptables_apply_script(&[]);
    assert!(
        script.contains("-t filter -I \"$ch\" 1 -o csq0 -p udp --dport 443 -m comment --comment xkeen-route-vkturn -j REJECT --reject-with icmp-port-unreachable"),
        "iptables_apply_script must persistently include filter table UDP 443 REJECT: {script}"
    );
}

#[test]
fn test_tun_configure_script_enables_mtu_probing() {
    let script = tun_configure_script("10.66.67.3".parse().unwrap());
    assert!(
        script.contains("echo 1 > /proc/sys/net/ipv4/tcp_mtu_probing"),
        "tun_configure_script must enable kernel tcp_mtu_probing: {script}"
    );
    assert!(
        script.contains("-t filter -I \"$ch\" 1 -o csq0 -p udp --dport 443 -m comment --comment xkeen-route-vkturn -j REJECT --reject-with icmp-port-unreachable"),
        "tun_configure_script must include icmp-port-unreachable reject: {script}"
    );
}

#[tokio::test]
async fn regression_bug_a14_vkturn_notification_does_not_block() {
    let start = std::time::Instant::now();
    let handle = spawn_vkturn_notification_task(Duration::from_millis(50), async {
        tokio::time::sleep(Duration::from_secs(5)).await;
    });
    assert!(
        start.elapsed() < Duration::from_millis(40),
        "notification dispatch must not block caller"
    );
    let completed_within_timeout = handle.await.unwrap();
    assert!(
        !completed_within_timeout,
        "stalled notification task must time out instead of hanging"
    );
}

#[tokio::test]
async fn regression_vkturn_commit_adds_provider_to_proxy_group_use() {
    let (root, state) = setup_saved_state("proxy-group-use").await;
    let resp = tokio::time::timeout(
        Duration::from_secs(15),
        crate::api::save_vkturn_config(axum::extract::State(state.clone()), axum::Json(enable_req())),
    )
    .await
    .expect("save_vkturn_config timed out");
    let v = response_json(resp).await;
    assert_eq!(v["success"], true, "unexpected response: {v}");
    let yaml = std::fs::read_to_string(root.join("config.yaml")).unwrap();
    assert!(
        yaml.contains("use:\n      - vkturn") || yaml.contains("- vkturn"),
        "PROXY group must include vkturn in use: {yaml}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn regression_verify_core_file_sha256_detects_mismatch_and_match() {
    use sha2::{Digest, Sha256};

    let tmp = std::env::temp_dir().join(format!("csqtt-sha-test-{}.bin", std::process::id()));
    let payload = b"csqtt-core-test-payload";
    std::fs::write(&tmp, payload).unwrap();
    let expected = format!("{:x}", Sha256::digest(payload));

    assert!(VkTurnManager::verify_core_file_sha256(&tmp, &expected));
    assert!(!VkTurnManager::verify_core_file_sha256(
        &tmp,
        "0000000000000000000000000000000000000000000000000000000000000000"
    ));
    let _ = std::fs::remove_file(&tmp);
    assert!(!VkTurnManager::verify_core_file_sha256(&tmp, &expected));
}

#[test]
fn regression_aud04_parity_args_and_env() {
    let mut cfg = cfg_with(&["https://vk.com/call/join/abc12345"]);
    cfg.vk_auth_mode = "auto_js".into();
    cfg.vk_hash_mode = "auto_js".into();
    cfg.srtp_mode = "dtls-srtp".into();
    cfg.obfs_mode = "video".into();
    cfg.fingerprint = "chrome".into();
    cfg.client_ids = vec!["11111".into(), "22222".into()];
    cfg.turn_transport = "tcp".into();
    cfg.gooby_enabled = true;
    cfg.gooby_strategy = "gentle".into();
    cfg.turn_subnet = "95_163_34_0_24".into();
    cfg.generation_id = 42;

    let args = build_client_args_for_uds_with_transport_and_salt(
        &cfg,
        &["abc12345".into()],
        "uds1",
        "tcp",
        "rand-salt",
    );
    assert!(args.windows(2).any(|w| w == ["-vk-auth-mode", "auto_js"]));
    assert!(args.windows(2).any(|w| w == ["-vk-hash-mode", "auto_js"]));
    assert!(!args.iter().any(|a| a == "-vk"), "в auto_js -vk не передаётся");
    assert!(args.windows(2).any(|w| w == ["-srtp-mode", "dtls-srtp"]));
    assert!(args.windows(2).any(|w| w == ["-obfs", "video"]));
    assert!(args.windows(2).any(|w| w == ["-fingerprint", "chrome"]));
    assert!(args.windows(2).any(|w| w == ["-client-ids", "11111,22222"]));
    assert!(args.windows(2).any(|w| w == ["-salt", "rand-salt"]));
    assert!(args.contains(&"--gooby".to_string()), "H-09: gooby_cli_args must be passed on TCP when enabled");
    assert!(args.windows(2).any(|w| w[0] == "--gooby-strategy"));
    assert!(args.windows(2).any(|w| w == ["-gen", "42"]));
    assert!(args.windows(2).any(|w| w[0] == "-custom-turn-ips" && w[1].contains("95.163.34.48")));

    cfg.vk_auth_mode = "vkcalls".into();
    cfg.vk_hash_mode = "auto".into();
    let args_vk = build_client_args_for_uds_with_transport_and_salt(
        &cfg,
        &["abc12345".into()],
        "uds2",
        "tcp",
        "rand-salt",
    );
    assert!(args_vk.windows(2).any(|w| w == ["-vk", "abc12345"]));

    // Gooby must NEVER be added for UDP
    assert!(gooby_cli_args(true, "udp", "gentle").is_empty());

    let env = client_env_with_hashes(&cfg, &["abc12345".into()], "rand-salt");
    assert!(env.contains(&("CSQTT_EVENTS", "1".to_string())));
    assert!(env.contains(&("CSQTT_PASSWORD", "s3cret-pass".to_string())));
    assert!(env.contains(&("CSQTT_TRAFFIC_DIAGNOSTICS", "1".to_string())));
    assert!(!env.iter().any(|(k, _)| *k == "CSQTT_VK_HASHES" || *k == "CSQTT_SALT" || *k == "CSQTT_SERVER_CERT_FINGERPRINT"));
}

#[test]
fn regression_aud04_event_and_recovery_state_machine() {
    let mut rt = VkTurnRuntime::default();
    let now = Instant::now();

    apply_log_line(&mut rt, r#"__CSQTT_EVENT__|WORKERS|{"workers":20}"#, now);
    assert_eq!(rt.target_workers, 20);

    apply_log_line(&mut rt, r#"__CSQTT_EVENT__|PROGRESS|{"kind":"dtls_started"}"#, now);
    assert_eq!(rt.startup_progress.as_deref(), Some("dtls_started"));
    assert!(rt.last_progress_at.is_some());

    // Реальные сообщения ядра csqttr@0e90df2/session.rs
    apply_log_line(&mut rt, r#"__CSQTT_EVENT__|DTLS|{"worker":1,"message":"DTLS-хендшейк успешен (ECDSA P-256)"}"#, now);
    assert_eq!(rt.dtls_ok_streams, 1);
    apply_log_line(&mut rt, r#"__CSQTT_STREAM__|{"stage":"dtls","status":"error","worker":2,"reason":"did not finish"}"#, now);
    apply_log_line(&mut rt, r#"__CSQTT_EVENT__|DTLS|{"worker":2,"message":"рукопожатие не состоялось (DTLS handshake did not finish in time)"}"#, now);
    assert_eq!(rt.dtls_ok_streams, 1);
    assert_eq!(rt.dtls_fallback_streams, 1, "русский таймаут DTLS обязан попадать в fallback, а не в dtls_ok_workers");
    apply_log_line(&mut rt, r#"__CSQTT_STREAM__|{"stage":"dtls","status":"timeout","worker":3,"reason":"timeout"}"#, now);
    apply_log_line(&mut rt, r#"__CSQTT_STREAM__|{"stage":"dtls","status":"fallback","worker":4,"reason":"wrap"}"#, now);
    assert_eq!(rt.dtls_fallback_streams, 3);

    let eff = apply_log_line(&mut rt, r#"__CSQTT_EVENT__|ACTIVE_ZERO|{}"#, now);
    assert_eq!(eff, LineEffect::NetworkProbe);
    let eff = apply_log_line(&mut rt, r#"__CSQTT_EVENT__|NETWORK_SUSPECT|{}"#, now);
    assert_eq!(eff, LineEffect::NetworkProbe);
    assert!(rt.network_suspect);

    let eff = apply_log_line(&mut rt, r#"__CSQTT_EVENT__|CALL_UNAVAILABLE|{"hash":"abc","code":951}"#, now);
    assert_eq!(eff, LineEffect::CallUnavailable { hash: "abc".into(), code: 951 });

    let eff = apply_log_line(&mut rt, r#"__CSQTT_EVENT__|SERVER_RESTART|{"source":"panel"}"#, now);
    assert_eq!(eff, LineEffect::ServerRestart);

    let eff = apply_log_line(&mut rt, r#"__CSQTT_EVENT__|CAPTCHA_REQUEST|{}"#, now);
    assert_eq!(eff, LineEffect::CaptchaSolve);

    // Реальный формат __CSQTT_TRAFFIC__| из traffic_diagnostics.rs (app_up_bytes/app_down_bytes/elapsed_ms/active)
    apply_log_line(&mut rt, r#"__CSQTT_TRAFFIC__|{"sequence":1,"time_ms":1700000000000,"elapsed_ms":5000,"active":18,"app_up_bytes":2500,"app_down_bytes":10000,"counters":{}}"#, now);
    assert_eq!(rt.traffic_tx_bps, 500);
    assert_eq!(rt.traffic_rx_bps, 2000);
    assert_eq!(rt.connected_streams, 18);
    assert_eq!(rt.phase, VkTurnPhase::Connected);

    apply_log_line(&mut rt, "[GOOBY] Выбрана стратегия: gentle; обработка только при установлении соединения", now);
    assert!(rt.gooby_active);
    assert_eq!(rt.gooby_strategy.as_deref(), Some("gentle"));

    // Русская ошибка Gooby НЕ должна ставить gooby_active = true
    apply_log_line(&mut rt, "[КЛИЕНТ] Встроенный Gooby требует TCP/TLS", now);
    assert!(!rt.gooby_active);
    apply_log_line(&mut rt, "[ФАТАЛ] ошибка запуска встроенного Gooby", now);
    assert!(!rt.gooby_active);

    let eff = apply_log_line(&mut rt, r#"__CSQTT_EVENT__|ERROR|{"code":"protocol_mismatch","message":"FATAL_PROTOCOL","fatal":true}"#, now);
    assert_eq!(eff, LineEffect::FatalStop);
    assert!(rt.fatal_protocol);

    // WorkerRecoveryPolicy stepped degradation 90s / 120s / 300s
    let mut pol = WorkerRecoveryPolicy::default();
    let t0 = Instant::now();
    assert_eq!(pol.observe(20, 20, t0), RecoveryAction::None);
    assert_eq!(pol.observe(4, 20, t0), RecoveryAction::None);
    assert_eq!(pol.observe(4, 20, t0 + Duration::from_secs(91)), RecoveryAction::WarnPartialDegradation);
    assert_eq!(pol.observe(4, 20, t0 + Duration::from_secs(121)), RecoveryAction::RestartDegraded);
    assert_eq!(pol.observe(4, 20, t0 + Duration::from_secs(200)), RecoveryAction::None); // cooldown 300s
}

#[test]
fn regression_aud11_and_aud12_health_hardening() {
    // BUG-227: поведенческая проверка редактирования чувствительных ссылок/хешей и наличия лицензии CSQTT
    let redacted = redact_line("join https://vk.com/call/join/SecretJoinHash998877");
    assert!(
        !redacted.contains("SecretJoinHash998877"),
        "AUD-12: полный join hash должен редактироваться в логах: {redacted}"
    );
    assert!(
        CSQTTR_LICENSE_TEXT.contains("PolyForm Noncommercial License 1.0.0"),
        "BUG-227: лицензия CSQTT должна быть встроена"
    );
    assert!(
        CSQTTR_LICENSE_TEXT.contains("Required Notice: Copyright 2026 amurcanov."),
        "BUG-227: текст лицензии должен содержать Required Notice"
    );
    assert!(
        CSQTTR_REQUIRED_NOTICE.contains("Copyright 2026 amurcanov"),
        "BUG-227: константа CSQTTR_REQUIRED_NOTICE должна содержать атрибуцию"
    );
}

#[test]
fn regression_aud15_ok_hosts_and_turn_ip_validation() {
    use std::net::Ipv4Addr;
    assert!(VK_API_HOSTS.contains(&"calls.okcdn.ru"));
    assert!(VK_API_HOSTS.contains(&"api.ok.ru"));

    let mut rt = VkTurnRuntime::default();
    let now = Instant::now();
    // Valid TURN subnet IP
    apply_log_line(&mut rt, "TURN: [95.163.34.143:19302]", now);
    assert!(rt.turn_ips.contains(&"95.163.34.143".parse::<Ipv4Addr>().unwrap()));

    // RFC 6890 special-use & non-TURN IPs must be rejected
    for bad in ["10.0.0.1", "100.64.0.1", "127.0.0.1", "192.0.2.1", "198.18.0.1", "224.0.0.1", "8.8.8.8"] {
        apply_log_line(&mut rt, &format!("TURN: [{bad}:19302]"), now);
        assert!(!rt.turn_ips.contains(&bad.parse::<Ipv4Addr>().unwrap()), "should reject {bad}");
    }
}

#[test]
fn regression_aud25_stdout_events_stats_pacer_depth_and_redact() {
    let mut rt = VkTurnRuntime::default();
    let now = Instant::now();

    // Events on stderr MUST be ignored
    apply_log_line_with_source(&mut rt, r#"__CSQTT_EVENT__|READY|{}"#, now, StreamSource::Stderr);
    assert_ne!(rt.phase, VkTurnPhase::Connected);

    // Events on stdout work
    apply_log_line_with_source(&mut rt, r#"__CSQTT_EVENT__|READY|{}"#, now, StreamSource::Stdout);
    assert_eq!(rt.phase, VkTurnPhase::Connected);
    apply_log_line_with_source(&mut rt, r#"__CSQTT_EVENT__|STATS|{"active":12}"#, now, StreamSource::Stdout);
    assert_eq!(rt.connected_streams, 12);

    // Malformed STATS without active MUST NOT reset connected_streams to 0
    apply_log_line_with_source(&mut rt, r#"__CSQTT_EVENT__|STATS|{"bytes_up":999}"#, now, StreamSource::Stdout);
    assert_eq!(rt.connected_streams, 12);
    assert_eq!(rt.bytes_up, 999);

    // call_count_for_workers = ceil(workers / 10), clamped to MAX_LINKS (6)
    assert_eq!(MAX_LINKS, 6);
    assert_eq!(call_count_for_workers(1), 1);
    assert_eq!(call_count_for_workers(10), 1);
    assert_eq!(call_count_for_workers(11), 2);
    assert_eq!(call_count_for_workers(20), 2);
    assert_eq!(call_count_for_workers(100), 6);

    // redact_line masks secrets and public IPs, keeps private 10.x
    let redacted = redact_line(r#"vk1.a.SECRET123 {"token":"abc","password":"xyz","session_key":"k","salt":"s"} VK_JS_BOOTSTRAP:base64data peer=95.163.34.143 tun=10.66.0.2"#);
    assert!(!redacted.contains("SECRET123"));
    assert!(!redacted.contains("\"abc\""));
    assert!(!redacted.contains("\"xyz\""));
    assert!(!redacted.contains("base64data"));
    assert!(!redacted.contains("95.163.34.143"));
    assert!(redacted.contains("95.163.*.*"));
    assert!(redacted.contains("10.66.0.2"));
}

#[test]
fn regression_aud27_and_aud42_rules_host_and_dtls_dedup() {
    let mut cfg = cfg_with(&["https://vk.com/call/join/abc12345"]);
    cfg.peer = "bad.host\n- MATCH,DIRECT:46000".into();
    let block = rules_block(&cfg);
    assert!(!block.contains("bad.host"));

    cfg.peer = "bad,host:46000".into();
    assert!(!rules_block(&cfg).contains("bad,host"));

    let mut rt = VkTurnRuntime::default();
    let now = Instant::now();
    apply_log_line(&mut rt, "Поток #3 WRAP-SRTP входящих 0", now);
    apply_log_line(&mut rt, "Поток #3 WRAP-SRTP входящих 0", now);
    assert_eq!(rt.dtls_fallback_streams, 1, "AUD-42: same worker_id must deduplicate");
}

#[tokio::test]
async fn regression_auto_js_validate_auth_source_and_reset_clears_vk_js_bootstrap() {
    let mut cfg = VkTurnConfig {
        enabled: true,
        peer: "1.2.3.4:46000".into(),
        password: "secret".into(),
        auth_mode: "manual".into(),
        vk_hash_mode: "auto_js".into(),
        ..Default::default()
    };
    assert!(validate_auth_source(&cfg).is_err());

    cfg.vk_js_bootstrap = r#"{"token":"vk1.a.BootstrapSecret"}"#.into();
    assert!(validate_auth_source(&cfg).is_ok(), "auto_js с vk_js_bootstrap не должен требовать vk_token или links");

    let (root, state) = setup_saved_state("reset-bootstrap").await;
    let req = crate::api::SaveVkTurnConfigReq {
        enabled: Some(true),
        peer: Some("1.2.3.4:46000".into()),
        password: Some("secret".into()),
        vk_hash_mode: Some("auto_js".into()),
        vk_js_bootstrap: Some(r#"{"token":"vk1.a.BootstrapSecret"}"#.into()),
        ..Default::default()
    };
    let save_resp = response_json(
        crate::api::save_vkturn_config(axum::extract::State(state.clone()), axum::Json(req)).await,
    )
    .await;
    assert_eq!(save_resp["success"], true, "auto_js с bootstrap должен сохраняться: {save_resp}");

    let reset_resp = response_json(
        crate::api::vkturn_action(
            axum::extract::State(state.clone()),
            axum::Json(crate::api::VkTurnActionReq { action: "reset".into() }),
        )
        .await,
    )
    .await;
    assert_eq!(reset_resp["success"], true);
    assert!(!reset_resp.to_string().contains("BootstrapSecret"), "reset не должен утекать vk_js_bootstrap");
    assert_eq!(state.config.read().await.vkturn.vk_js_bootstrap, "");
    let _ = std::fs::remove_dir_all(root);
}


// =====================================================================
// focsq v2.5.0: OAuth URL parser, subscriptions, profiles, WorkerLimits,
// migration, CLI flags and AuthRequired state machine tests
// =====================================================================

#[test]
fn test_parse_vk_auth_url_fragment_query_priority_silent_and_foreign() {
    // 1. Фрагмент побеждает query при совпадении ключа
    let cap = parse_vk_auth_url(
        "https://oauth.vk.ru/blank.html?access_token=vk1.a.FromQuery&user_id=111#access_token=vk1.a.FromFragment&user_id=222",
    )
    .expect("valid vk oauth url");
    assert_eq!(cap.access_token.as_deref(), Some("vk1.a.FromFragment"));
    assert_eq!(cap.user_id, Some(222));
    assert!(!cap.silent_token);

    // 2. Query-only URL
    let cap_q = parse_vk_auth_url(
        "https://oauth.vk.com/blank.html?access_token=vk1.a.QueryOnlyToken&user_id=333",
    )
    .expect("query only");
    assert_eq!(cap_q.access_token.as_deref(), Some("vk1.a.QueryOnlyToken"));
    assert_eq!(cap_q.user_id, Some(333));

    // 3. silent_token диагностируется отдельной ошибкой
    let err_silent = parse_vk_auth_url(
        "https://id.vk.ru/auth#silent_token=abc123&payload=%7B%22type%22%3A%22silent_token%22%7D",
    )
    .unwrap_err();
    assert!(err_silent.contains("silent_token"), "unexpected err: {err_silent}");

    // 4. Чужой хост отклоняется
    let err_foreign = parse_vk_auth_url(
        "https://evil.example.com/blank.html#access_token=vk1.a.StolenToken",
    )
    .unwrap_err();
    assert!(err_foreign.contains("не принадлежит ВКонтакте"), "unexpected err: {err_foreign}");
}

#[test]
fn test_migrate_legacy_vkturn_config_creates_profile_and_device_id() {
    let mut cfg = VkTurnConfig {
        peer: "1.2.3.4:46000".into(),
        password: "secretpass".into(),
        streams: 30,
        vk_token: Some("vk1.a.LegacyToken".into()),
        vk_auth_mode: "vkcalls".into(),
        vk_hash_mode: "auto".into(),
        device_id: String::new(),
        ..Default::default()
    };

    crate::config::migrate_legacy_vkturn_config(&mut cfg);

    assert_eq!(cfg.profiles.len(), 1);
    assert_eq!(cfg.active_profile_id.as_deref(), Some(cfg.profiles[0].id.as_str()));
    assert_eq!(cfg.profiles[0].peer, "1.2.3.4:46000");
    assert_eq!(cfg.profiles[0].password, "secretpass");
    assert_eq!(cfg.profiles[0].power, 30);
    assert_eq!(cfg.vk_hash_mode, "auto_api");
    assert!(!cfg.device_id.is_empty());

    // Идемпотентность повторной миграции
    let saved_id = cfg.profiles[0].id.clone();
    let saved_dev = cfg.device_id.clone();
    crate::config::migrate_legacy_vkturn_config(&mut cfg);
    assert_eq!(cfg.profiles.len(), 1);
    assert_eq!(cfg.profiles[0].id, saved_id);
    assert_eq!(cfg.device_id, saved_dev);
}

#[test]
fn test_subscriptions_merge_idempotent_clamp_orphan_and_delete_rules() {
    let sub_url = "https://sub.example.com/v1/sub";
    let body_v1 = r#"{
        "ok": true,
        "group": {
            "name": "My Provider",
            "hashes": ["https://vk.com/call/join/AbCdEfGh1234"],
            "items": [
                {"name": "DE-1", "sub_uuid": "u-1", "link": "csqtt://connect?v=2&host=10.0.0.1&peer=46000&password=pw1&power=40&threadsLimit=50"},
                {"name": "NL-1", "sub_uuid": "u-2", "link": "csqtt://connect?v=2&host=10.0.0.2&peer=46000&password=pw2&power=20"}
            ]
        }
    }"#;
    let parsed_v1 = parse_subscription_body(body_v1, "fallback").expect("parse v1");
    assert_eq!(parsed_v1.nodes.len(), 2);

    let mut cfg = VkTurnConfig {
        enabled: true,
        ..Default::default()
    };
    let s1 = merge_subscription_into_config(&mut cfg, sub_url, &parsed_v1, true);
    assert_eq!(s1.added, 2);
    assert_eq!(s1.updated, 0);
    assert_eq!(s1.removed, 0);
    assert!(s1.hashes_applied);
    assert_eq!(cfg.links.len(), 1);
    assert_eq!(cfg.profiles.len(), 2);
    assert!(cfg.active_profile_id.is_some());

    // Пользователь переименовал DE-1 и поднял power до 50
    cfg.profiles[0].name = "Мой DE".into();
    cfg.profiles[0].power = 50;
    cfg.active_profile_id = Some(cfg.profiles[1].id.clone()); // активен NL-1

    // v2: DE-1 теперь с threadsLimit=30 (power 50 должен зажаться до 30, имя сохраниться), NL-1 исчез (осиротел!)
    let body_v2 = r#"{
        "ok": true,
        "group": {
            "name": "My Provider",
            "items": [
                {"name": "DE-1-new", "sub_uuid": "u-1", "link": "csqtt://connect?v=2&host=10.0.0.99&peer=46000&password=pw1new&threadsLimit=30"}
            ]
        }
    }"#;
    let parsed_v2 = parse_subscription_body(body_v2, "fallback").expect("parse v2");
    let s2 = merge_subscription_into_config(&mut cfg, sub_url, &parsed_v2, false);
    assert_eq!(s2.added, 0);
    assert_eq!(s2.updated, 1);
    assert_eq!(s2.removed, 1);
    assert!(s2.active_switched, "active NL-1 removed -> must switch to DE-1");
    assert!(!s2.stopped_no_profiles);
    assert_eq!(cfg.profiles.len(), 1);
    assert_eq!(cfg.profiles[0].name, "Мой DE");
    assert_eq!(cfg.profiles[0].peer, "10.0.0.99:46000", "BUG-227: обновление по sub_uuid должно менять peer без создания дубля");
    assert_eq!(cfg.profiles[0].password, "pw1new");
    assert_eq!(cfg.profiles[0].power, 30, "manual power 50 must clamp to threads_limit 30");
    assert_eq!(cfg.active_profile_id.as_deref(), Some(cfg.profiles[0].id.as_str()));

    // Удаление подписки удаляет последний профиль -> enabled=false, active_profile_id=None
    let sub_id = cfg.subscriptions[0].id.clone();
    let del = delete_subscription_from_config(&mut cfg, &sub_id).expect("delete sub");
    assert_eq!(del.removed_nodes, 1);
    assert!(del.stopped_no_profiles);
    assert!(cfg.profiles.is_empty());
    assert!(cfg.active_profile_id.is_none());
    assert!(!cfg.enabled);
}

#[test]
fn test_subscription_url_blocks_http_by_default() {
    assert!(validate_subscription_url("http://sub.example.com/sub", false).is_err());
    assert!(validate_subscription_url("http://sub.example.com/sub", true).is_ok());
    assert!(validate_subscription_url("https://sub.example.com/sub", false).is_ok());
}

#[test]
fn test_worker_limits_normalization() {
    assert_eq!(WorkerLimits::normalize_count(1, None), 5);
    assert_eq!(WorkerLimits::normalize_count(5, None), 5);
    assert_eq!(WorkerLimits::normalize_count(7, None), 5);
    assert_eq!(WorkerLimits::normalize_count(14, None), 10);
    assert_eq!(WorkerLimits::normalize_count(16, None), 20);
    assert_eq!(WorkerLimits::normalize_count(80, Some(30)), 30);
    assert_eq!(WorkerLimits::normalize_count(120, None), 100);
}

#[test]
fn test_focsq_v250_cli_args_no_gooby_and_has_device_id() {
    let cfg = VkTurnConfig {
        peer: "10.0.0.1:46000".into(),
        password: "pw".into(),
        device_id: "11111111-2222-4333-8444-555555555555".into(),
        vk_auth_mode: "auto_js".into(),
        vk_hash_mode: "auto_js".into(),
        allow_hash_redistribution: true,
        exact_workers: true,
        extra_threads: true,
        gooby_enabled: true, // legacy flag must NOT emit --gooby
        ..Default::default()
    };

    let args = build_client_args_for_uds_with_transport_and_salt(
        &cfg,
        &[],
        "test_uds",
        "udp",
        "deadbeef",
    );
    assert!(args.iter().any(|a| a == "--device-id"));
    assert!(args.iter().any(|a| a == "11111111-2222-4333-8444-555555555555"));
    assert!(args.iter().any(|a| a == "--allow-hash-redistribution"));
    assert!(args.iter().any(|a| a == "--exact-workers"));
    assert!(args.iter().any(|a| a == "--runtime-threads"));
    assert!(!args.iter().any(|a| a.contains("gooby")), "gooby flags must be removed: {args:?}");
}

#[test]
fn test_token_invalid_and_960_transition_to_auth_required_fatal_stop() {
    let mut rt = VkTurnRuntime::default();
    let now = std::time::Instant::now();
    let eff = apply_log_line_with_source(
        &mut rt,
        "VK_JS_EVENT:{\"kind\":\"tokenInvalid\",\"code\":5,\"message\":\"User authorization failed\"}",
        now,
        StreamSource::Stdout,
    );
    assert!(matches!(eff, LineEffect::FatalStop));
    assert_eq!(rt.phase, VkTurnPhase::AuthRequired);
    assert!(!rt.tunnel_ready());

    let mut rt2 = VkTurnRuntime::default();
    let eff2 = apply_log_line_with_source(
        &mut rt2,
        "error_code=960 anonymous join rejected",
        now,
        StreamSource::Stderr,
    );
    assert!(matches!(eff2, LineEffect::FatalStop));
    assert_eq!(rt2.phase, VkTurnPhase::AuthRequired);
}

#[tokio::test]
async fn regression_save_vkturn_auth_promotes_manual_auth_mode_preserves_hash_mode() {
    let (root, state) = setup_saved_state("auth-promotes-manual").await;
    commit_vkturn(&state, |v| {
        v.enabled = true;
        v.peer = "10.0.0.1:46000".into();
        v.password = "pw".into();
        v.auth_mode = "manual".into();
        v.vk_hash_mode = "manual".into();
        v.links = vec!["https://vk.com/call/join/abcdefghijklmnop".into()];
        Ok(())
    })
    .await
    .unwrap();

    let auth_req = crate::api::VkTurnAuthSaveReq {
        token: Some("vk1.a.PersonalToken1234567890".into()),
        user_id: Some(825705916),
        ..Default::default()
    };
    let res = response_json(
        crate::api::save_vkturn_auth(axum::extract::State(state.clone()), axum::Json(auth_req)).await,
    )
    .await;
    assert_eq!(res["success"], true);

    let saved = state.config.read().await.vkturn.clone();
    assert_eq!(saved.auth_mode, "oauth");
    assert_eq!(saved.vk_hash_mode, "manual");
    assert_eq!(selected_vk_token(&saved), Some("vk1.a.PersonalToken1234567890"));

    // Переключение на «Авто ВК» должно пройти валидацию без ошибки отсутствия входа VK
    let mode_req = crate::api::SaveVkTurnConfigReq {
        vk_auth_mode: Some("auto_js".into()),
        ..Default::default()
    };
    let mode_res = response_json(
        crate::api::save_vkturn_config(axum::extract::State(state.clone()), axum::Json(mode_req)).await,
    )
    .await;
    assert_eq!(mode_res["success"], true, "unexpected error: {mode_res}");
    let after = state.config.read().await.vkturn.clone();
    assert_eq!(after.vk_auth_mode, "auto_js");
    assert_eq!(after.vk_hash_mode, "auto_js");
    assert_eq!(after.auth_mode, "oauth");
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn regression_switching_to_auto_js_promotes_stale_manual_auth_mode() {
    let (root, state) = setup_saved_state("stale-manual-to-auto-js").await;
    commit_vkturn(&state, |v| {
        v.enabled = true;
        v.peer = "10.0.0.1:46000".into();
        v.password = "pw".into();
        v.auth_mode = "manual".into();
        v.vk_hash_mode = "manual".into();
        v.vk_token = Some("vk1.a.ExistingToken1234567890".into());
        v.links = vec!["https://vk.com/call/join/abcdefghijklmnop".into()];
        Ok(())
    })
    .await
    .unwrap();

    let mode_req = crate::api::SaveVkTurnConfigReq {
        vk_hash_mode: Some("auto_js".into()),
        ..Default::default()
    };
    let mode_res = response_json(
        crate::api::save_vkturn_config(axum::extract::State(state.clone()), axum::Json(mode_req)).await,
    )
    .await;
    assert_eq!(mode_res["success"], true, "unexpected error: {mode_res}");
    let after = state.config.read().await.vkturn.clone();
    assert_eq!(after.auth_mode, "oauth");
    assert_eq!(after.vk_hash_mode, "auto_js");
    assert_eq!(after.vk_auth_mode, "auto_js");
    assert_eq!(selected_vk_token(&after), Some("vk1.a.ExistingToken1234567890"));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn regression_stop_clears_stale_vk_error_banner() {
    let (_root, state) = setup_saved_state("clear-stale-vk-error").await;
    {
        let mut rt = state.vkturn.rt.write().await;
        rt.phase = VkTurnPhase::AuthRequired;
        rt.last_error = Some("VK отклонил анонимный вход (error_code=960).".into());
        rt.error_source = Some("vk");
        rt.error_reason = Some("vkcalls_960");
    }
    state.vkturn.stop().await;
    let rt = state.vkturn.rt.read().await;
    assert_eq!(rt.phase, VkTurnPhase::Disabled);
    assert!(rt.last_error.is_none(), "stale last_error must be cleared on stop/restart");
    assert!(rt.error_source.is_none(), "stale error_source must be cleared on stop/restart");
    assert!(rt.error_reason.is_none(), "stale error_reason must be cleared on stop/restart");
    let _ = std::fs::remove_dir_all(_root);
}

#[test]
fn regression_focsq_plain_text_getconf_timeout_triggers_server_unreachable() {
    let mut rt = VkTurnRuntime {
        phase: VkTurnPhase::Authorizing,
        ..Default::default()
    };
    let now = Instant::now();

    for _ in 0..GETCONF_SILENT_THRESHOLD {
        apply_log_line(
            &mut rt,
            "[TURN][TCP] создание аллокации завершилось: GETCONF чтение ответа конфига: timeout после 4 попыток",
            now,
        );
    }
    assert_eq!(rt.phase, VkTurnPhase::ServerUnreachable);
    assert_eq!(rt.error_source, Some("network"));
    assert_eq!(rt.error_reason, Some("server_timeout"));
    assert!(rt.last_error.as_deref().unwrap_or("").contains("не ответил"));

    // Также проверяем строку [GETCONF][RETRY]
    let mut rt2 = VkTurnRuntime {
        phase: VkTurnPhase::Authorizing,
        ..Default::default()
    };
    for _ in 0..GETCONF_SILENT_THRESHOLD {
        apply_log_line(
            &mut rt2,
            "[GETCONF][RETRY] Нет подтверждения, 40 попыток восстановления",
            now,
        );
    }
    assert_eq!(rt2.phase, VkTurnPhase::ServerUnreachable);
    assert_eq!(rt2.error_reason, Some("server_timeout"));
}

#[test]
fn regression_embedded_core_decompresses_and_verifies_sha256() {
    let gz: &[u8] = include_bytes!("assets/csqtt-client-linux-arm64.gz");
    let expected = CORE_SHA256
        .iter()
        .find(|(a, _)| *a == "csqtt-client-linux-arm64")
        .map(|(_, h)| *h)
        .expect("CORE_SHA256 must include csqtt-client-linux-arm64");

    let raw = decompress_embedded_core(gz, expected)
        .expect("embedded csqtt-client-linux-arm64.gz must decompress and match CORE_SHA256");
    assert!(raw.len() > 1_000_000, "embedded ELF must not be empty");
    assert_eq!(&raw[0..4], b"\x7fELF", "must be valid ELF");

    let err = decompress_embedded_core(gz, "0000000000000000000000000000000000000000000000000000000000000000")
        .expect_err("wrong SHA-256 must be rejected");
    assert!(err.contains("SHA-256"), "err={err}");
}

#[test]
fn regression_is_ip_host_ipv4_ipv6_and_domain() {
    let ipv4 = reqwest::Url::parse("https://185.10.20.30:8443/sub").unwrap();
    assert!(subscriptions::is_ip_host(&ipv4), "IPv4 host must be detected as IP");

    let ipv6 = reqwest::Url::parse("https://[2001:db8::1]:8443/sub").unwrap();
    assert!(subscriptions::is_ip_host(&ipv6), "IPv6 host must be detected as IP");

    let domain = reqwest::Url::parse("https://sub.example.com/sub").unwrap();
    assert!(!subscriptions::is_ip_host(&domain), "Domain must not be treated as IP");

    let nip_domain = reqwest::Url::parse("https://1.2.3.4.nip.io/sub").unwrap();
    assert!(!subscriptions::is_ip_host(&nip_domain), "Domain starting with digits must not be treated as IP");
}

#[tokio::test]
async fn test_vkturn_core_arch_supported_and_status_fields() {
    assert!(!is_core_arch_supported("mipsel"));
    assert!(!is_core_arch_supported("mips"));
    assert!(!is_core_arch_supported("x86_64"));
    assert!(is_core_arch_supported("aarch64"));
    assert!(is_core_arch_supported("arm64"));

    let (root, state) = setup_saved_state("vkturn-arch-status").await;
    let resp = crate::api::get_vkturn_status(axum::extract::State(state.clone())).await;
    let body = response_json(resp).await;
    assert_eq!(body["success"], true, "status response: {body}");
    assert_eq!(body["data"]["arch"], crate::updater::current_arch());
    assert_eq!(
        body["data"]["core_supported"],
        is_core_arch_supported(crate::updater::current_arch())
    );
    if !is_core_arch_supported(crate::updater::current_arch()) {
        assert!(
            body["data"]["unsupported_reason"].as_str().unwrap_or("").contains("ARM64"),
            "unsupported_reason must mention ARM64: {body}"
        );
        let install_resp = crate::api::vkturn_action(
            axum::extract::State(state.clone()),
            axum::Json(crate::api::VkTurnActionReq { action: "install_core".into() }),
        )
        .await;
        let install_body = response_json(install_resp).await;
        assert_eq!(install_body["success"], false, "install_core must fail fast on non-ARM64: {install_body}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_install_core_health_poll_policy() {
    use super::health::{evaluate_core_health_poll, HealthPollDecision};

    // 1. Early exit Healthy ONLY when tunnel_ready == true
    assert_eq!(
        evaluate_core_health_poll(VkTurnPhase::Connected, true, true, 0, 8),
        HealthPollDecision::Healthy
    );

    // 2. Early exit Failed on fatal phases (even on first tick with pid)
    for fatal in [
        VkTurnPhase::Crashed,
        VkTurnPhase::AuthFailed,
        VkTurnPhase::NotInstalled,
    ] {
        assert_eq!(
            evaluate_core_health_poll(fatal, false, true, 0, 8),
            HealthPollDecision::Failed
        );
    }

    // 3. No false-positive pass on tick 0..6 when only pid.is_some() (tunnel not ready yet)
    for tick in 0..7 {
        assert_eq!(
            evaluate_core_health_poll(VkTurnPhase::Authorizing, false, true, tick, 8),
            HealthPollDecision::Continue,
            "tick {tick} must NOT pass solely on pid.is_some()"
        );
    }

    // 4. Surviving all 8 iterations with pid.is_some() passes; losing pid on final tick fails
    assert_eq!(
        evaluate_core_health_poll(VkTurnPhase::Authorizing, false, true, 7, 8),
        HealthPollDecision::Healthy
    );
    assert_eq!(
        evaluate_core_health_poll(VkTurnPhase::Disabled, false, false, 7, 8),
        HealthPollDecision::Failed
    );
}

#[test]
fn regression_section9_vps_udp_rule_and_remove() {
    let base_yaml = "\
proxy-providers:
  vps_main:
    type: http
    url: https://example.com/sub.yaml
    path: ./providers/vps_main.yaml
proxy-groups:
  - name: PROXY
    type: select
    proxies:
      - DIRECT
    use:
      - vps_main
rules:
  - MATCH,PROXY
";
    let cfg = crate::config::VkTurnConfig {
        enabled: true,
        peer: "203.0.113.10:443".into(),
        ..Default::default()
    };

    let applied = super::tunnel::apply_rules(base_yaml, &cfg).expect("apply_rules must succeed");
    assert!(
        applied.contains("🛡️ VK-VPS UDP"),
        "expected VPS UDP group for vkturn->VPS cascade:\n{applied}"
    );
    assert!(
        applied.contains("AND,((IP-CIDR,203.0.113.10/32,no-resolve),(NETWORK,UDP)),🛡️ VK-VPS UDP"),
        "expected UDP cascade rule for vkturn peer:\n{applied}"
    );

    let cleaned = super::tunnel::remove_rules(&applied);
    assert!(!cleaned.contains("🛡️ VK-VPS UDP"), "remove_rules must remove VK-VPS UDP group and rules:\n{cleaned}");
    assert!(!cleaned.contains("NETWORK,UDP"), "remove_rules must remove vkturn UDP cascade rule:\n{cleaned}");
}

#[test]
fn regression_h10_m11_effective_workers_streams_zero_and_vk_ru_links() {
    let mut cfg = crate::config::VkTurnConfig::default();
    cfg.profiles.push(crate::config::VkTurnProfile {
        id: "p1".into(),
        name: "Test".into(),
        peer: "203.0.113.10:443".into(),
        password: "secret".into(),
        power: 30,
        threads_limit: Some(8),
        token: None,
        sub_uuid: None,
        subscription_url: None,
        cert_fingerprint: None,
    });
    cfg.active_profile_id = Some("p1".into());
    cfg.exact_workers = true;
    cfg.streams = 5;
    assert_eq!(super::auth::effective_workers(&cfg), 5);
    cfg.streams = 16;
    assert_eq!(super::auth::effective_workers(&cfg), 8, "exact_workers must be capped by threads_limit");

    cfg.streams = 0; // auto streams mode must not be overwritten to 16
    crate::config::sync_vkturn_active_profile_mirror(&mut cfg);
    assert_eq!(cfg.streams, 0, "streams == 0 auto mode must be preserved on mirror sync");

    // M-11: vk.ru / www / m / uppercase https call links (while keeping http:// rejected)
    assert_eq!(
        super::auth::parse_call_link("HTTPS://WWW.VK.RU/call/join/AbCdEf_123?foo=bar").unwrap(),
        "AbCdEf_123"
    );
    assert_eq!(
        super::auth::parse_call_link("https://m.vk.com/call/join/XYZ-789012").unwrap(),
        "XYZ-789012"
    );
    assert!(super::auth::parse_call_link("http://m.vk.com/call/join/XYZ-789012").is_err());
}

#[test]
fn regression_new_vkturn_config_defaults_to_auto_js_while_legacy_json_preserves_vkcalls() {
    let fresh = VkTurnConfig::default();
    assert_eq!(fresh.vk_auth_mode, "auto_js");
    assert_eq!(fresh.vk_hash_mode, "auto_js");
    assert!(!fresh.idle_auto_scale);

    let legacy_loaded: VkTurnConfig = serde_json::from_str("{}").unwrap();
    assert_eq!(legacy_loaded.vk_auth_mode, "vkcalls");
    assert_eq!(legacy_loaded.vk_hash_mode, "auto_api");
}

#[test]
fn regression_active_calls_persistence_roundtrip_and_flash_safe() {
    let flash_path = active_calls_file_for(true);
    assert!(flash_path.to_string_lossy().contains("csqtt"));
    assert!(flash_path.to_string_lossy().ends_with("active_calls.json"));

    let dir = std::env::temp_dir().join(format!("xkeen-calls-{}", crate::auth::random_hex(6)));
    let file = dir.join("active_calls.json");
    save_active_call_ids(&file, &["call_1".into(), "call_2".into()]);
    assert_eq!(load_active_call_ids(&file), vec!["call_1", "call_2"]);

    save_active_call_ids(&file, &[]);
    assert!(load_active_call_ids(&file).is_empty());
    assert!(!file.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn regression_account_safety_breaker_and_api18_ban_message() {
    let mut breaker = AccountSafetyBreaker::default();
    let t0 = Instant::now();
    assert!(breaker.record_auth_failure(t0).is_none());
    assert!(breaker.record_auth_failure(t0 + Duration::from_secs(10)).is_none());
    let pause = breaker.record_auth_failure(t0 + Duration::from_secs(20));
    assert_eq!(pause, Some(Duration::from_secs(CIRCUIT_BREAKER_PAUSE_SECS)));

    // Stable run clears flapping history
    for i in 0..4 {
        assert!(breaker.record_flapping(t0 + Duration::from_secs(i * 10)).is_none());
    }
    breaker.record_stable_run(Duration::from_secs(301));
    assert!(breaker.record_flapping(t0 + Duration::from_secs(400)).is_none());

    // API 18 / User was deleted or banned -> account_banned + 48 hours warning
    let mut rt = VkTurnRuntime::default();
    let eff = apply_log_line(&mut rt, "VK API error: API 18: User was deleted or banned", t0);
    assert_eq!(eff, LineEffect::FatalStop);
    assert_eq!(rt.phase, VkTurnPhase::AuthRequired);
    assert_eq!(rt.error_reason, Some("account_banned"));
    assert!(rt.last_error.as_deref().unwrap_or("").contains("48 часов"));
}

#[test]
fn regression_dtls_cert_fingerprint_parsing_and_cli_args() {
    let hex_fp = "AbCdEf0123456789".repeat(4);
    let url = format!(
        "csqtt://connect?v=2&host=example.com&peer=46000&password=pw123456&fp=sha256:{hex_fp}"
    );
    let prof = parse_csqtt_profile(&url).expect("valid fp must parse");
    let expected = hex_fp.to_ascii_lowercase();
    assert_eq!(prof.cert_fingerprint.as_deref(), Some(expected.as_str()));

    let bad_url = "csqtt://connect?v=2&host=example.com&peer=46000&password=pw123456&fp=deadbeef";
    assert!(parse_csqtt_profile(bad_url).is_none(), "invalid fingerprint must reject profile");

    let mut cfg = cfg_with(&[]);
    cfg.profiles.push(crate::config::VkTurnProfile {
        id: "p1".into(),
        name: "Test".into(),
        peer: "example.com:46000".into(),
        password: "pw123456".into(),
        power: 20,
        threads_limit: None,
        token: None,
        sub_uuid: None,
        subscription_url: None,
        cert_fingerprint: Some(expected.clone()),
    });
    cfg.active_profile_id = Some("p1".into());
    crate::config::sync_vkturn_active_profile_mirror(&mut cfg);
    assert_eq!(cfg.server_cert_fingerprint, expected);

    let args = build_client_args_for_uds_with_transport_and_salt(&cfg, &[], "uds", "udp", "");
    assert!(args.windows(2).any(|w| w == ["--server-cert-fingerprint", expected.as_str()]));
}

#[test]
fn regression_log_diagnostics_stun486_api1104_device_mismatch_invalid_workers() {
    let now = Instant::now();

    let mut rt1 = VkTurnRuntime::default();
    let eff1 = apply_log_line(&mut rt1, "[TURN] STUN error 486: Allocation Quota Reached", now);
    assert_eq!(eff1, LineEffect::StunQuota486);
    assert_eq!(rt1.error_reason, Some("stun_quota_486"));

    let mut rt2 = VkTurnRuntime::default();
    let eff2 = apply_log_line(&mut rt2, "[VK JS] API 1104 VCHAT_EXTERNAL_API_ERROR", now);
    assert_eq!(eff2, LineEffect::VkApiTempError);
    assert_eq!(rt2.phase, VkTurnPhase::Backoff);
    assert_eq!(rt2.error_reason, Some("api_temp_error"));
    assert_ne!(rt2.phase, VkTurnPhase::AuthRequired);

    let mut rt3 = VkTurnRuntime::default();
    let eff3 = apply_log_line(&mut rt3, "FATAL_AUTH DENIED:device_mismatch", now);
    assert_eq!(eff3, LineEffect::FatalStop);
    assert_eq!(rt3.phase, VkTurnPhase::AuthFailed);
    assert_eq!(rt3.error_reason, Some("device_mismatch"));

    let mut rt4 = VkTurnRuntime::default();
    let eff4 = apply_log_line(&mut rt4, "ERROR: invalid_worker_count", now);
    assert_eq!(eff4, LineEffect::FatalStop);
    assert_eq!(rt4.phase, VkTurnPhase::Crashed);
    assert_eq!(rt4.error_reason, Some("invalid_worker_count"));
}

#[test]
fn regression_deterministic_device_id_and_idle_scaling_no_false_restart() {
    let d1 = deterministic_device_id_from_seed("aa:bb:cc:dd:ee:01");
    let d2 = deterministic_device_id_from_seed("aa:bb:cc:dd:ee:01");
    let d3 = deterministic_device_id_from_seed("aa:bb:cc:dd:ee:02");
    assert_eq!(d1, d2);
    assert_ne!(d1, d3);
    assert_eq!(d1.len(), 36);
    assert_eq!(&d1[14..15], "4");

    let mut tracker = IdleScaleTracker::default();
    let mut recovery = WorkerRecoveryPolicy::default();
    let t0 = Instant::now();
    // Normal run at 20 workers
    assert_eq!(recovery.observe(20, 20, t0), RecoveryAction::None);

    // 5 low-traffic ticks -> no scale down yet
    for _ in 0..5 {
        assert_eq!(tracker.observe(true, 20, 1024, 100), IdleScaleAction::None);
    }
    // 6th tick -> ScaleDown(4)
    assert_eq!(tracker.observe(true, 20, 1024, 100), IdleScaleAction::ScaleDown(4));
    recovery.on_scale(4, true);

    // Even after 200 seconds at 4 active workers in idle mode, must NOT trigger RestartDegraded
    assert_eq!(
        recovery.observe(4, 20, t0 + Duration::from_secs(200)),
        RecoveryAction::None
    );

    // Traffic resumes -> immediate Restore(20)
    assert_eq!(tracker.observe(true, 20, 50_000, 10_000), IdleScaleAction::Restore(20));
    recovery.on_scale(20, false);
}

#[test]
fn regression_tcp_to_udp_recovery_and_proc_rss_parser() {
    let t0 = Instant::now();
    assert!(!should_probe_udp_recovery("tcp", "tcp", Some(t0), true, t0 + Duration::from_secs(20_000)));
    assert!(!should_probe_udp_recovery("auto", "tcp", Some(t0), false, t0 + Duration::from_secs(7200)));
    assert!(should_probe_udp_recovery("auto", "tcp", Some(t0), true, t0 + Duration::from_secs(7200)));
    assert!(should_probe_udp_recovery("auto", "tcp", Some(t0), false, t0 + Duration::from_secs(14400)));

    let status_sample = "Name:\tcsqtt-client\nVmHWM:\t64000 kB\nVmRSS:\t42100 kB\nThreads:\t12\n";
    assert_eq!(parse_proc_status_vm_rss_kb(status_sample), Some(42100));
    assert_eq!(parse_proc_status_vm_rss_kb("NoRssHere: 1\n"), None);
}

#[test]
fn regression_bug_201_subscription_node_cap_and_runtime_collection_bounds() {
    // 1. JSON подписка на 150 узлов обрезается до MAX_SUBSCRIPTION_NODES (128)
    let items: Vec<serde_json::Value> = (1..=150)
        .map(|i| {
            serde_json::json!({
                "name": format!("Node-{i}"),
                "sub_uuid": format!("u-{i}"),
                "link": format!("csqtt://connect?v=2&host=10.0.{}.{}&peer=46000&password=pw{i}", i / 250, (i % 250) + 1)
            })
        })
        .collect();
    let body = serde_json::json!({
        "ok": true,
        "group": { "name": "Huge", "items": items }
    })
    .to_string();
    let parsed = parse_subscription_body(&body, "Huge").expect("parse huge sub");
    assert_eq!(parsed.nodes.len(), MAX_SUBSCRIPTION_NODES);
    assert_eq!(parsed.skipped, 150 - MAX_SUBSCRIPTION_NODES);

    // 2. wan_streams в STATS ограничен MAX_WAN_STREAMS (32)
    let mut ws = serde_json::Map::new();
    for i in 0..50 {
        ws.insert(format!("eth{i}"), serde_json::json!(1));
    }
    let mut rt = VkTurnRuntime::default();
    let now = Instant::now();
    let stats = serde_json::json!({"active": 10, "wan_streams": ws});
    let _ = apply_event(&mut rt, "STATS", &stats, now);
    assert_eq!(rt.wan_streams.len(), MAX_WAN_STREAMS);

    // 3. dtls_ok_workers / dtls_fallback_workers ограничены MAX_DTLS_TRACKED_WORKERS
    for w in 0..(MAX_DTLS_TRACKED_WORKERS as u32 + 50) {
        let ev = serde_json::json!({"worker": w, "message": "ok"});
        let _ = apply_event(&mut rt, "DTLS", &ev, now);
    }
    assert_eq!(rt.dtls_ok_workers.len(), MAX_DTLS_TRACKED_WORKERS);
    for w in 0..(MAX_DTLS_TRACKED_WORKERS as u32 + 50) {
        let ev = serde_json::json!({"worker": w + 10_000, "message": "error"});
        let _ = apply_event(&mut rt, "DTLS", &ev, now);
    }
    assert_eq!(rt.dtls_fallback_workers.len(), MAX_DTLS_TRACKED_WORKERS);
}

#[test]
fn regression_bug_206_effective_peer_and_password_follow_active_profile() {
    let cfg = VkTurnConfig {
        peer: "198.51.100.1:46000".into(),
        password: "legacy-password".into(),
        active_profile_id: Some("p-active".into()),
        profiles: vec![crate::config::VkTurnProfile {
            id: "p-active".into(),
            name: "Active".into(),
            peer: "203.0.113.55:47000".into(),
            password: "profile-password".into(),
            ..Default::default()
        }],
        ..Default::default()
    };

    assert_eq!(effective_peer(&cfg), "203.0.113.55:47000");
    assert_eq!(effective_password(&cfg), "profile-password");

    let args = build_client_args_with_hashes(&cfg, &[]);
    let peer_idx = args.iter().position(|a| a == "-peer").expect("-peer arg");
    assert_eq!(args[peer_idx + 1], "203.0.113.55:47000");

    let env = client_env_with_hashes(&cfg, &[], "");
    let pw = env
        .iter()
        .find(|(k, _)| *k == "CSQTT_PASSWORD")
        .map(|(_, v)| v.as_str());
    assert_eq!(pw, Some("profile-password"));
}

#[test]
fn regression_bug_207_u32_max_no_overflow_in_recovery_and_dtls_fallback() {
    let mut pol = WorkerRecoveryPolicy::default();
    let t0 = Instant::now();
    // Не должно паниковать при переполнении active * 2
    assert_eq!(pol.observe(u32::MAX, u32::MAX, t0), RecoveryAction::None);
    assert_eq!(pol.observe(u32::MAX - 1, u32::MAX, t0 + Duration::from_secs(200)), RecoveryAction::None);

    // Не должно паниковать при переполнении dtls_ok * 2
    assert!(!should_fallback_to_tcp("auto", "udp", Duration::from_secs(30), u32::MAX, u32::MAX, false));
    assert!(!should_fallback_to_tcp("auto", "udp", Duration::from_secs(30), u32::MAX / 2 + 1, u32::MAX, false));
}
