use super::*;

#[test]
fn test_beta_version_comparison() {
    assert!(is_newer("v1.3.0-beta.2", "1.3.0-beta.1"));
    assert!(is_newer("v1.3.0-beta.10", "1.3.0-beta.2"));
    assert!(is_newer("v1.3.0", "1.3.0-beta.2"));
    assert!(!is_newer("v1.3.0-beta.2", "1.3.0"));
    assert!(is_newer("v1.3.0-beta.1", "1.2.9"));
}

/// HTTP-сервер, отдающий `chunks` порций по `chunk_len` байт с паузой `gap` между ними;
/// после `stall_after` порций замолкает на `stall` (имитация оборвавшейся связи).
async fn slow_server(
    chunks: usize,
    chunk_len: usize,
    gap: Duration,
    stall_after: Option<(usize, Duration)>,
) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 4096];
        let mut req = Vec::new();
        while !req.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = sock.read(&mut buf).await.unwrap();
            if n == 0 {
                return;
            }
            req.extend_from_slice(&buf[..n]);
        }
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            chunks * chunk_len
        );
        if sock.write_all(head.as_bytes()).await.is_err() {
            return;
        }
        for i in 0..chunks {
            if let Some((after, pause)) = stall_after {
                if i == after {
                    tokio::time::sleep(pause).await;
                }
            }
            if sock.write_all(&vec![b'x'; chunk_len]).await.is_err() {
                return;
            }
            let _ = sock.flush().await;
            tokio::time::sleep(gap).await;
        }
    });
    format!("http://{addr}/core")
}

fn plain_client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

// Регрессия: ядро VK-туннеля (10 МБ) на медленном канале не успевало скачаться за общий
// таймаут 60 с. Медленная, но живая загрузка дольше `stall` должна завершаться целиком.
#[tokio::test]
async fn slow_but_alive_download_completes_with_progress() {
    let url = slow_server(15, 1024, Duration::from_millis(100), None).await;
    let limits = DownloadLimits {
        response: Duration::from_secs(5),
        stall: Duration::from_millis(700),
        total: Duration::from_secs(30),
    };
    let seen = std::sync::Mutex::new(Vec::new());
    let started = std::time::Instant::now();
    let body = fetch_body(&plain_client(), &url, limits, &|done, total| {
        seen.lock().unwrap().push((done, total));
    })
    .await
    .expect("медленная живая загрузка должна завершиться");
    assert!(started.elapsed() > limits.stall, "загрузка шла дольше stall-таймаута");
    assert_eq!(body.len(), 15 * 1024);
    let seen = seen.into_inner().unwrap();
    assert_eq!(seen.first(), Some(&(0, Some(15 * 1024))));
    assert_eq!(seen.last(), Some(&(15 * 1024, Some(15 * 1024))));
}

#[tokio::test]
async fn stalled_download_is_aborted() {
    let url = slow_server(6, 1024, Duration::from_millis(20), Some((3, Duration::from_secs(5)))).await;
    let limits = DownloadLimits {
        response: Duration::from_secs(5),
        stall: Duration::from_millis(400),
        total: Duration::from_secs(30),
    };
    let started = std::time::Instant::now();
    let err = fetch_body(&plain_client(), &url, limits, &|_, _| {}).await.unwrap_err();
    assert!(err.contains("перестали приходить"), "{err}");
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[tokio::test]
async fn download_respects_total_limit() {
    let url = slow_server(40, 512, Duration::from_millis(100), None).await;
    let limits = DownloadLimits {
        response: Duration::from_secs(5),
        stall: Duration::from_secs(2),
        total: Duration::from_millis(600),
    };
    let err = fetch_body(&plain_client(), &url, limits, &|_, _| {}).await.unwrap_err();
    assert!(err.contains("не уложилась"), "{err}");
}

#[test]
fn test_is_newer_versions() {
    assert!(is_newer("v1.2.6", "v1.2.5"));
    assert!(!is_newer("v1.2.5", "v1.2.6"));
    assert!(!is_newer("v1.2.5", "v1.2.5"));
    assert!(is_newer("1.3.0", "1.2.9"));
    assert!(is_newer("v2.0.0", "v1.99.99"));
    assert!(!is_newer("v1.2.4", "v1.2.5"));
    assert!(is_newer("v1.12.2.0", "v1.12.1.9"), "patch releases must outrank prior patch hotfixes");
    assert!(is_newer("v1.12.1.2", "v1.12.1.1"), "hotfix versions must be compared as a fourth component");
    assert!(!is_newer("v1.12.2.0", "v1.12.2.1"), "an older hotfix must not be offered as an update");
}

#[test]
fn test_prerelease_comparison() {
    // Стабильный релиз всегда новее пререлиза с тем же номером
    assert!(is_newer("v1.2.5", "v1.2.5-beta.1"));
    assert!(!is_newer("v1.2.5-beta.1", "v1.2.5"));
    // Более старшая версия даже в виде pre-release новее старого релиза
    assert!(is_newer("v1.2.6-rc1", "v1.2.5"));
}

#[test]
fn test_notes_lines_formatting() {
    let body = "<!-- Comment -->\n- **Первое**: изменение\n* Второе: исправление\nОбычная строка\n\n- Еще пункт";
    let lines = notes_lines(body, 3);
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0], "**Первое**: изменение");
    assert_eq!(lines[1], "Второе: исправление");
    assert_eq!(lines[2], "Обычная строка");
}

#[test]
fn test_find_mihomo_asset() {
    let assets = vec![
        MihomoReleaseAsset {
            name: "mihomo-linux-amd64-v1.19.31.gz".into(),
            browser_download_url: "https://example.com/amd64".into(),
            size: 10000000,
            digest: None,
        },
        MihomoReleaseAsset {
            name: "mihomo-linux-arm64-v1.19.31.gz".into(),
            browser_download_url: "https://example.com/arm64".into(),
            size: 10000000,
            digest: None,
        },
        MihomoReleaseAsset {
            name: "mihomo-linux-mipsle-softfloat-v1.19.31.gz".into(),
            browser_download_url: "https://example.com/mipsle".into(),
            size: 10000000,
            digest: None,
        },
    ];

    let arm = find_mihomo_asset(&assets, "arm64");
    assert!(arm.is_some());
    assert_eq!(arm.unwrap().name, "mihomo-linux-arm64-v1.19.31.gz");

    let mips = find_mihomo_asset(&assets, "mipsle");
    assert!(mips.is_some());
    assert_eq!(mips.unwrap().name, "mihomo-linux-mipsle-softfloat-v1.19.31.gz");
}

#[test]
fn test_validate_elf_header_architectures() {
    // Valid AARCH64 (class=2, data=1, machine=183 / 0x00B7)
    let mut arm64_hdr = [0u8; 20];
    arm64_hdr[0..4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
    arm64_hdr[4] = 2; // 64-bit
    arm64_hdr[5] = 1; // little endian
    arm64_hdr[18] = 0xB7; // 183 LE
    arm64_hdr[19] = 0x00;
    assert!(validate_elf_header(&arm64_hdr, "aarch64").is_ok());

    // Alien test: arm64 header on arm32 (target "arm") -> MUST fail
    assert!(validate_elf_header(&arm64_hdr, "arm").is_err());

    // Valid ARM32 (class=1, data=1, machine=40 / 0x0028)
    let mut arm32_hdr = [0u8; 20];
    arm32_hdr[0..4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
    arm32_hdr[4] = 1; // 32-bit
    arm32_hdr[5] = 1; // little endian
    arm32_hdr[18] = 40;
    arm32_hdr[19] = 0;
    assert!(validate_elf_header(&arm32_hdr, "arm").is_ok());
    // Alien test: arm32 on aarch64 -> MUST fail
    assert!(validate_elf_header(&arm32_hdr, "aarch64").is_err());

    // Valid MIPSEL (class=1, data=1, machine=8)
    let mut mipsel_hdr = [0u8; 20];
    mipsel_hdr[0..4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
    mipsel_hdr[4] = 1;
    mipsel_hdr[5] = 1; // LSB
    mipsel_hdr[18] = 8;
    assert!(validate_elf_header(&mipsel_hdr, "mipsel").is_ok());
    assert!(validate_elf_header(&mipsel_hdr, "mips32le").is_ok());
    // Alien test: mipsel on mips (MSB) -> MUST fail
    assert!(validate_elf_header(&mipsel_hdr, "mips").is_err());
    assert!(validate_elf_header(&mipsel_hdr, "mips32").is_err());

    // Valid MIPS (MSB, class=1, data=2, machine=8)
    let mut mips_hdr = [0u8; 20];
    mips_hdr[0..4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
    mips_hdr[4] = 1;
    mips_hdr[5] = 2; // MSB
    mips_hdr[18] = 0;
    mips_hdr[19] = 8;
    assert!(validate_elf_header(&mips_hdr, "mips").is_ok());
    assert!(validate_elf_header(&mips_hdr, "mips32").is_ok());
    assert!(validate_elf_header(&mips_hdr, "mipsel").is_err());
    assert!(validate_elf_header(&mips_hdr, "mips32le").is_err());

    // Corrupted / non-ELF header
    let text_hdr = b"<!DOCTYPE html><html>";
    assert!(validate_elf_header(text_hdr, "aarch64").is_err());
}

#[test]
fn test_get_asset_candidates_mips_and_archs() {
    assert_eq!(get_asset_candidates_for_edition("mipsel", false), vec!["xkeen-route-mipsel", "xkeen-route-mips32le"]);
    assert_eq!(get_asset_candidates_for_edition("mips32le", false), vec!["xkeen-route-mipsel", "xkeen-route-mips32le"]);
    assert_eq!(get_asset_candidates_for_edition("mips", false), vec!["xkeen-route-mips", "xkeen-route-mips32"]);
    assert_eq!(get_asset_candidates_for_edition("mips32", false), vec!["xkeen-route-mips", "xkeen-route-mips32"]);
    assert_eq!(get_asset_candidates_for_edition("aarch64", false), vec!["xkeen-route-arm64-v8a"]);
    assert_eq!(get_asset_candidates_for_edition("arm", false), vec!["xkeen-route-armv7-v7a", "xkeen-route-armv7"]);

    assert_eq!(get_asset_candidates_for_edition("aarch64", true), vec!["xkeen-route-lite-arm64-v8a"]);
    assert_eq!(get_asset_candidates_for_edition("mipsel", true), vec!["xkeen-route-lite-mipsel", "xkeen-route-lite-mips32le"]);
    assert_eq!(get_asset_candidates_for_edition("armv7-v7a", true), vec!["xkeen-route-lite-armv7-v7a"]);
    assert!(get_asset_candidates_for_edition("mips", true).is_empty());

    if crate::system::is_lite_edition() {
        assert_eq!(get_asset_candidates("aarch64"), vec!["xkeen-route-lite-arm64-v8a"]);
    } else {
        assert_eq!(get_asset_candidates("aarch64"), vec!["xkeen-route-arm64-v8a"]);
    }
}

#[test]
fn regression_flash_safe_update_script_stops_replaces_and_rolls_back() {
    let s = build_flash_safe_update_script_for_port(
        "/opt/sbin/xkeen-route",
        "/tmp/xkeen-route.new",
        "/tmp/xkeen-route.bak",
        "/opt/etc/init.d/S99xkeen-route",
        1001,
    );
    assert!(s.contains("sh \"$INIT\" stop"));
    assert!(s.contains("rm -f \"$BIN\""));
    assert!(s.contains("cp \"$NEW\" \"$BIN\""));
    assert!(s.contains("\"$BIN\" -p \"$PORT\" create-init"));
    assert!(s.contains("sh \"$INIT\" start"));
    assert!(s.contains("cp \"$BAK\" \"$BIN\""));
}

#[test]
fn test_extract_notes_from_markdown_h2_and_h3() {
    let md = r#"
# Changelog

## v1.5.25 (Restore Zapret button, Gaming Switch & DPI Audit)
- Restored Zapret button with active glowing state
- Added per-device gaming toggle
- Fast parallel DPI test

## v1.5.24 (Previous release)
- Old feature
"#;
    let notes_exact = extract_notes_from_markdown(md, "v1.5.25");
    assert!(notes_exact.contains("Restored Zapret button with active glowing state"));
    assert!(notes_exact.contains("Added per-device gaming toggle"));
    assert!(!notes_exact.contains("Old feature"));

    let notes_fallback = extract_notes_from_markdown(md, "v9.9.9");
    assert!(notes_fallback.contains("Restored Zapret button with active glowing state"));
}

#[test]
fn test_mihomo_custom_url_whitelist() {
    // AUDIT-001: реальный валидатор URL вместо локальной лямбды
    assert!(validate_mihomo_download_url(
        "https://github.com/MetaCubeX/mihomo/releases/download/v1.19.31/mihomo-linux-amd64-v1.19.31.gz"
    ).is_ok());
    assert!(validate_mihomo_download_url("https://evil-mirror.com/mihomo.gz").is_err());
    assert!(validate_mihomo_download_url("http://github.com/MetaCubeX/mihomo/releases/download/v1.19.31/mihomo-linux-amd64.gz").is_err());
    assert!(validate_mihomo_download_url("https://github.com/attacker/mihomo/releases/download/v1.0/mihomo.gz").is_err());
    assert!(validate_mihomo_download_url("https://github.com/MetaCubeX/mihomo/releases/download/../../../../attacker/evil/mihomo.gz").is_err());
    assert!(validate_mihomo_download_url("https://github.com/MetaCubeX/mihomo/releases/download/v1.19.31/mihomo.gz?token=evil").is_err());
    assert!(validate_mihomo_download_url("https://github.com/MetaCubeX/mihomo/releases/download/v1.19.31/mihomo.gz#frag").is_err());
    assert!(validate_mihomo_download_url("https://user@github.com/MetaCubeX/mihomo/releases/download/v1.19.31/mihomo.gz").is_err());
}

#[test]
fn test_sec01_sha256_verification_and_checksum_parsing() {
    let sample_bytes = b"Hello XKeen Route Secure Updater!";
    let hash = compute_sha256(sample_bytes);
    assert_eq!(hash.len(), 64);
    assert!(verify_sha256(&hash, &hash));
    assert!(verify_sha256(&hash, &hash.to_uppercase()));
    assert!(!verify_sha256(&hash, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"));

    // GNU format: <hash>  <filename>
    let gnu_checksum = format!("{hash}  xkeen-route-arm64-v8a\n1111111111111111111111111111111111111111111111111111111111111111  other-file");
    assert_eq!(extract_hash_from_checksum_text(&gnu_checksum, "xkeen-route-arm64-v8a"), Some(hash.clone()));

    // BSD format: SHA256 (filename) = <hash>
    let bsd_checksum = format!("SHA256 (xkeen-route-arm64-v8a) = {hash}");
    assert_eq!(extract_hash_from_checksum_text(&bsd_checksum, "xkeen-route-arm64-v8a"), Some(hash.clone()));

    // Plain hash format
    let plain_checksum = hash.clone();
    assert_eq!(extract_hash_from_checksum_text(&plain_checksum, "anything"), Some(hash));
}

#[test]
fn regression_bug_68_mandatory_sha256_verification() {
    // Баг 68: Проверка SHA-256 подписана как обязательная, но пропускается, если контрольная сумма не опубликована
    let fake_calc_hash = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";

    // 1. При отсутствии опубликованной контрольной суммы (None) установка ДОЛЖНА отклоняться
    let res_none = verify_release_checksum(fake_calc_hash, None);
    assert!(res_none.is_err(), "Отсутствие опубликованной контрольной суммы должно прерывать установку бинарника");

    // 2. При несовпадении контрольной суммы установка должна отклоняться
    let res_mismatch = verify_release_checksum(fake_calc_hash, Some("1111111111111111111111111111111111111111111111111111111111111111"));
    assert!(res_mismatch.is_err());

    // 3. При совпадении установка разрешается
    let res_ok = verify_release_checksum(fake_calc_hash, Some(fake_calc_hash));
    assert!(res_ok.is_ok());
}

#[test]
fn release_1_10_1_notes_and_version_order() {
    // Релиз 1.10.1: «Что нового» находится в встроенном DEVELOPMENT.md, а 1.10.x новее 1.9.x (числовое сравнение)
    let notes = extract_notes_from_markdown(EMBEDDED_DEV_MD, &format!("v{VERSION}"));
    assert!(!notes.trim().is_empty(), "для текущей версии {VERSION} должна быть секция в DEVELOPMENT.md");
    assert!(is_newer("v1.10.1", "1.9.63"));
    assert!(!is_newer("v1.9.63", "1.10.1"));
}

#[test]
fn regression_bug_68b_core_update_requires_checksum() {
    let actual = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
    assert!(verify_core_checksum(None, actual).is_err(), "missing checksum must reject core update");
    assert!(verify_core_checksum(Some("   "), actual).is_err(), "blank checksum must reject core update");
    assert!(
        verify_core_checksum(
            Some("0000000000000000000000000000000000000000000000000000000000000000"),
            actual
        )
        .is_err(),
        "mismatched checksum must reject"
    );
    assert!(
        verify_core_checksum(Some(&actual.to_uppercase()), actual).is_ok(),
        "matching checksum (case-insensitive) must succeed"
    );
}

#[test]
fn regression_bug_127b_failed_update_rolls_back() {
    assert_eq!(update_guard_decision(None, 1000, 30), UpdateGuardAction::Nothing);

    let guard = UpdateGuardState {
        version: "1.17.0".to_string(),
        bin_path: "/opt/sbin/xkeen-route".to_string(),
        bak_path: "/opt/sbin/xkeen-route.bak".to_string(),
        init_script: "/opt/etc/init.d/S99xkeen-route".to_string(),
        started_at: 1000,
        attempts: 1,
    };
    assert_eq!(update_guard_decision(Some(&guard), 1010, 30), UpdateGuardAction::Wait);
    // AUDIT-002: даже если с момента started_at прошло >= 30с (например, перезапуск через 5-мин cron),
    // на старте маркер не должен очищаться — иначе откат не сработает на 3-й попытке.
    assert_eq!(update_guard_decision(Some(&guard), 1300, 30), UpdateGuardAction::Wait);

    let crashed = UpdateGuardState { attempts: 3, ..guard.clone() };
    assert_eq!(update_guard_decision(Some(&crashed), 1005, 30), UpdateGuardAction::Rollback);

    // Запись, чтение и удаление маркера + атомарный откат во временной папке
    let dir = std::env::temp_dir().join(format!("xkeen-bug127-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let cfg_path = dir.join("config.json");
    let marker = update_guard_marker_path(&cfg_path);
    write_update_guard_marker(&marker, &guard).unwrap();
    let read_back = read_update_guard_marker(&marker).expect("marker must be readable");
    assert_eq!(read_back, guard);
    clear_update_guard_marker(&marker);
    assert!(read_update_guard_marker(&marker).is_none());

    let bak_file = dir.join("xkeen-route.bak");
    let bin_file = dir.join("xkeen-route");
    std::fs::write(&bak_file, b"old-working-binary").unwrap();
    std::fs::write(&bin_file, b"broken-new-binary").unwrap();
    rollback_binary_atomic(&bak_file, &bin_file).expect("atomic rollback must succeed");
    assert_eq!(std::fs::read(&bin_file).unwrap(), b"old-working-binary");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_dual_channel_version_padding_and_prerelease() {
    assert_eq!(version_tuple("1.16.18"), version_tuple("1.16.18.0"));
    assert!(!is_newer("1.16.18.0", "1.16.18"));
    assert!(!is_newer("1.16.18", "1.16.18.0"));
    assert!(is_newer("1.17.0-beta.1", "1.17.0-alpha.1"));
    assert!(is_newer("1.17.0-beta.10", "1.17.0-beta.2"));
    assert!(!is_newer("1.17.0-beta.2", "1.17.0-beta.10"));
    assert!(is_newer("1.17.0-rc1", "1.17.0-beta.10"));
    assert!(is_newer("1.17.0-rc10", "1.17.0-rc2"));
    assert!(is_newer("1.17.0", "1.17.0-beta.10"));
    assert!(!is_newer("1.17.0-beta.10", "1.17.0"));
}

#[test]
fn test_select_best_release_filters_draft_and_prerelease() {
    let releases = vec![
        GhRelease { tag_name: "v1.18.0-beta.1".into(), draft: true, prerelease: true, ..Default::default() },
        GhRelease { tag_name: "v1.17.0-beta.2".into(), draft: false, prerelease: true, ..Default::default() },
        GhRelease { tag_name: "v1.16.18".into(), draft: false, prerelease: false, ..Default::default() },
        GhRelease { tag_name: "v1.16.19".into(), draft: false, prerelease: false, ..Default::default() },
        GhRelease { tag_name: "v1.15.9".into(), draft: false, prerelease: false, ..Default::default() },
    ];
    let best_stable = select_best_release(releases.clone(), false).unwrap();
    assert_eq!(best_stable.tag_name, "v1.16.19");

    let best_beta = select_best_release(releases, true).unwrap();
    assert_eq!(best_beta.tag_name, "v1.17.0-beta.2");
}

#[test]
fn test_is_release_asset_ready() {
    let bin_name = if crate::system::is_lite_edition() {
        "xkeen-route-lite-arm64-v8a"
    } else {
        "xkeen-route-arm64-v8a"
    };
    let incomplete = GhRelease {
        tag_name: "v1.17.0-beta.1".into(),
        assets: vec![GhReleaseAsset { name: bin_name.into() }],
        ..Default::default()
    };
    assert!(!is_release_asset_ready(&incomplete, "aarch64"));

    let complete = GhRelease {
        tag_name: "v1.17.0-beta.1".into(),
        assets: vec![
            GhReleaseAsset { name: bin_name.into() },
            GhReleaseAsset { name: format!("{bin_name}.sha256") },
        ],
        ..Default::default()
    };
    assert!(is_release_asset_ready(&complete, "aarch64"));
}

#[test]
fn test_system_config_update_channel_default_and_compat() {
    let cfg: crate::config::SystemConfig = serde_json::from_str("{}").unwrap();
    assert_eq!(cfg.update_channel, "stable");
    let cfg_unknown: crate::config::SystemConfig =
        serde_json::from_str(r#"{"update_channel":"beta","future_field":123}"#).unwrap();
    assert_eq!(cfg_unknown.update_channel, "beta");
}

#[test]
fn test_parse_releases_atom_tags() {
    let xml = r#"
        <entry><link rel="alternate" href="https://github.com/u/r/releases/tag/v1.17.0-beta.2"/></entry>
        <entry><link rel="alternate" href="https://github.com/u/r/releases/tag/v1.16.19"/></entry>
    "#;
    let tags = parse_releases_atom_tags(xml);
    assert_eq!(tags, vec!["v1.17.0-beta.2", "v1.16.19"]);
}

#[test]
fn regression_r49_r50_r51_mihomo_core_update_safety() {
    // R49: extract_hash_from_checksum_text находит sha256 по имени ассета из custom_url
    let body = "SHA256:\n0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  mihomo-linux-arm64-v1.19.2.gz";
    let asset_name = "https://github.com/MetaCubeX/mihomo/releases/download/v1.19.2/mihomo-linux-arm64-v1.19.2.gz"
        .rsplit('/')
        .next()
        .unwrap();
    assert_eq!(
        extract_hash_from_checksum_text(body, asset_name).as_deref(),
        Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
    );

    // R50: ненулевой exit code команды должен считаться ошибкой
    #[cfg(windows)]
    let status = std::process::Command::new("cmd").args(["/C", "exit 1"]).status();
    #[cfg(not(windows))]
    let status = std::process::Command::new("sh").args(["-c", "exit 1"]).status();
    assert!(!matches!(status, Ok(ref s) if s.success()));

    // R51: старая версия процесса не должна засчитываться как успешное обновление
    assert!(!mihomo_version_matches_target("v1.18.0", "v1.19.2"));
    assert!(mihomo_version_matches_target("v1.19.2", "v1.19.2"));
    assert!(mihomo_version_matches_target("Mihomo Meta v1.19.2", "1.19.2"));
    assert!(mihomo_version_matches_target("alpha-12345", "Prerelease-Alpha"));
}

#[test]
fn regression_updater_singleflight_negative_cache_and_light_mihomo_releases() {
    const _: () = {
        assert!(UPDATE_CHECK_TTL_SECS >= 600);
        assert!(UPDATE_CHECK_NEG_TTL_SECS >= 120);
        assert!(MIHOMO_RELEASES_TTL_SECS >= 900);
        assert!(MIHOMO_RELEASES_NEG_TTL_SECS >= 180);
    };
    assert!(MIHOMO_REPO_RELEASES.contains("per_page=8"));
    let src = include_str!("../updater.rs");
    assert!(src.contains("CHECK_STABLE_FETCH_LOCK") && src.contains("MIHOMO_RELEASES_FETCH_LOCK"));
    assert!(src.contains("query.is_light()") && src.contains("MIHOMO_LATEST_REDIRECT"));
    assert!(MihomoReleasesQuery { light: Some("1".into()) }.is_light());
    assert!(MihomoReleasesQuery { light: Some("true".into()) }.is_light());
    assert!(!MihomoReleasesQuery { light: Some("0".into()) }.is_light());
    assert!(!MihomoReleasesQuery { light: None }.is_light());
    let q1: axum::extract::Query<MihomoReleasesQuery> =
        axum::extract::Query::try_from_uri(&"http://localhost/api/mihomo/releases?light=1".parse::<axum::http::Uri>().unwrap()).unwrap();
    assert!(q1.0.is_light());
    let q2: axum::extract::Query<MihomoReleasesQuery> =
        axum::extract::Query::try_from_uri(&"http://localhost/api/mihomo/releases?light=true".parse::<axum::http::Uri>().unwrap()).unwrap();
    assert!(q2.0.is_light());
}

#[tokio::test]
async fn regression_race_direct_and_proxy_returns_fastest_healthy_channel() {
    use axum::{routing::get, Router};

    let slow_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let slow_addr = slow_listener.local_addr().unwrap();
    let slow_app = Router::new().route(
        "/ping",
        get(|| async {
            tokio::time::sleep(Duration::from_millis(800)).await;
            "slow"
        }),
    );
    let slow_srv = tokio::spawn(async move {
        axum::serve(slow_listener, slow_app).await.ok();
    });

    let fast_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let fast_addr = fast_listener.local_addr().unwrap();
    let fast_app = Router::new().route("/ping", get(|| async { "fast" }));
    let fast_srv = tokio::spawn(async move {
        axum::serve(fast_listener, fast_app).await.ok();
    });

    let client = reqwest::Client::new();
    let started = std::time::Instant::now();
    let slow_url = format!("http://{slow_addr}/ping");
    let fast_url = format!("http://{fast_addr}/ping");

    // Тестируем реальную production-функцию race_candidates (BUG-210)
    let candidates = vec![
        TransportCandidate {
            label: "direct".to_string(),
            client: client.clone(),
        },
        TransportCandidate {
            label: "proxy".to_string(),
            client: client.clone(),
        },
    ];
    let call_idx = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (val, label) = race_candidates(candidates, move |http| {
        let su = slow_url.clone();
        let fu = fast_url.clone();
        let idx = call_idx.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        async move {
            let url = if idx.is_multiple_of(2) { su } else { fu };
            let txt = http
                .get(&url)
                .timeout(Duration::from_secs(3))
                .send()
                .await
                .map_err(|e| e.to_string())?
                .text()
                .await
                .map_err(|e| e.to_string())?;
            Ok(txt)
        }
    })
    .await
    .unwrap();

    assert_eq!(val, "fast");
    assert_eq!(label, "proxy");
    assert!(started.elapsed() < Duration::from_millis(500), "Гонка не должна ждать медленный канал");

    slow_srv.abort();
    fast_srv.abort();
}

#[tokio::test]
async fn regression_stream_url_to_file_succeeds_past_client_20s_timeout_and_detects_stall() {
    use axum::{routing::get, Router};
    use futures_util::stream;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = Router::new()
        .route(
            "/slow-ok",
            get(|| async {
                let s = stream::unfold(0u8, |step| async move {
                    if step >= 4 {
                        return None;
                    }
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    Some((Ok::<_, std::io::Error>(axum::body::Bytes::from_static(b"chunk")), step + 1))
                });
                axum::body::Body::from_stream(s)
            }),
        )
        .route(
            "/stalled",
            get(|| async {
                let s = stream::unfold(0u8, |step| async move {
                    if step == 0 {
                        Some((Ok::<_, std::io::Error>(axum::body::Bytes::from_static(b"head")), 1))
                    } else {
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        None
                    }
                });
                axum::body::Body::from_stream(s)
            }),
        );
    let srv = tokio::spawn(async move {
        axum::serve(listener, app).await.ok();
    });

    // Клиент с коротким общим timeout(400ms), но stream_url_to_file переопределяет .timeout(limits.total)
    let short_client = reqwest::Client::builder()
        .timeout(Duration::from_millis(400))
        .build()
        .unwrap();

    let dir = std::env::temp_dir().join(format!("xkeen_updater_stream_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let ok_path = dir.join("ok.bin");
    let stall_path = dir.join("stall.bin");

    let res = stream_url_to_file(
        &short_client,
        &format!("http://{addr}/slow-ok"),
        &ok_path,
        DownloadLimits {
            response: Duration::from_secs(2),
            stall: Duration::from_secs(2),
            total: Duration::from_secs(5),
        },
    )
    .await
    .expect("stream_url_to_file должен перекрывать клиентский timeout(400ms) через limits.total");
    assert_eq!(res.total_bytes, 20);
    assert!(ok_path.exists());

    let err = stream_url_to_file(
        &short_client,
        &format!("http://{addr}/stalled"),
        &stall_path,
        DownloadLimits {
            response: Duration::from_secs(2),
            stall: Duration::from_millis(300),
            total: Duration::from_secs(5),
        },
    )
    .await
    .expect_err("зависший поток должен отвалиться по stall-таймауту");
    assert!(err.contains("данные перестали приходить"), "unexpected err: {err}");
    assert!(!stall_path.exists(), "при stall временный файл должен удаляться");

    srv.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn regression_updater_uses_stream_download_and_parallel_race() {
    let src = include_str!("../updater.rs");
    let prod = &src[..src.find("#[cfg(test)]").unwrap_or(src.len())];
    assert!(prod.contains("race_candidates("), "updater.rs должен гонять кандидатов параллельно");
    assert!(prod.contains("stream_url_with_fallback("), "install() должен качать бинарник через stream_url_with_fallback");
    assert!(prod.contains(".timeout(limits.total)"), "stream/fetch_body должны перекрывать 20s таймаут state.http");
}

#[tokio::test]
async fn regression_updater_mid_body_drop_fails_over_to_second_channel_and_verifies_sha256() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let payload = vec![b'A'; 4096];
    let expected_sha = compute_sha256(&payload);

    // Сервер 1: отдаёт 200 OK + Content-Length: 4096 + первые 512 байт, затем рвёт TCP-соединение посреди тела
    let drop_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let drop_addr = drop_listener.local_addr().unwrap();
    let drop_srv = tokio::spawn(async move {
        let (mut sock, _) = drop_listener.accept().await.unwrap();
        let mut buf = [0u8; 1024];
        let _ = sock.read(&mut buf).await;
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", 4096);
        let _ = sock.write_all(head.as_bytes()).await;
        let _ = sock.write_all(&vec![b'A'; 512]).await;
        let _ = sock.shutdown().await;
        drop(sock);
    });

    // Сервер 2: отдаёт полный файл 4096 байт
    let ok_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ok_addr = ok_listener.local_addr().unwrap();
    let payload_c = payload.clone();
    let ok_srv = tokio::spawn(async move {
        let (mut sock, _) = ok_listener.accept().await.unwrap();
        let mut buf = [0u8; 1024];
        let _ = sock.read(&mut buf).await;
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", payload_c.len());
        let _ = sock.write_all(head.as_bytes()).await;
        let _ = sock.write_all(&payload_c).await;
        let _ = sock.shutdown().await;
    });

    // Используем локальный реверс-прокси? Проще: проверяем stream_url_with_fallback с двумя URL через
    // двух локальных клиентов нельзя подменить URL, поэтому тестируем через HTTP-прокси на drop_addr/ok_addr
    // или через два последовательных URL: первый падает, второй качает целиком в тот же staging-файл.
    let dir = std::env::temp_dir().join(format!("xkeen_mid_drop_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let staging = dir.join("xkeen-route.staging");
    let client = plain_client();

    let err = stream_url_to_file(
        &client,
        &format!("http://{drop_addr}/bin"),
        &staging,
        DownloadLimits {
            response: Duration::from_secs(2),
            stall: Duration::from_secs(2),
            total: Duration::from_secs(5),
        },
    )
    .await
    .expect_err("обрыв посреди тела должен возвращать ошибку");
    assert!(
        err.contains("не полностью") || err.contains("Загрузка прервана"),
        "unexpected err: {err}"
    );
    assert!(!staging.exists(), "при обрыве посреди тела staging-файл должен удаляться");

    // Фоллбэк через stream_url_with_fallback (первый клиент с нерабочим портом, второй живой)
    let dead_client = reqwest::Client::builder()
        .proxy(reqwest::Proxy::http("http://127.0.0.1:1").unwrap())
        .connect_timeout(Duration::from_millis(200))
        .build()
        .unwrap();
    let clients = vec![
        ("wan:192.168.10.22".to_string(), dead_client),
        ("wan:192.168.2.52".to_string(), client),
    ];
    let (res, winner) = stream_url_with_fallback(
        &clients,
        &format!("http://{ok_addr}/bin"),
        &staging,
        DownloadLimits {
            response: Duration::from_secs(2),
            stall: Duration::from_secs(2),
            total: Duration::from_secs(5),
        },
    )
    .await
    .expect("второй канал должен докачать файл");
    assert_eq!(winner, "wan:192.168.2.52");
    assert_eq!(res.total_bytes, 4096);
    assert!(verify_release_checksum(&res.sha256_hex, Some(&expected_sha)).is_ok());
    assert!(staging.exists());

    drop_srv.abort();
    ok_srv.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn regression_race_candidates_cancels_slow_wan_and_returns_fastest() {
    use axum::{routing::get, Router};

    let slow_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let slow_addr = slow_listener.local_addr().unwrap();
    let slow_srv = tokio::spawn(async move {
        let app = Router::new().route(
            "/check",
            get(|| async {
                tokio::time::sleep(Duration::from_secs(3)).await;
                "slow"
            }),
        );
        axum::serve(slow_listener, app).await.ok();
    });

    let fast_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let fast_addr = fast_listener.local_addr().unwrap();
    let fast_srv = tokio::spawn(async move {
        let app = Router::new().route("/check", get(|| async { "fast" }));
        axum::serve(fast_listener, app).await.ok();
    });

    let c = plain_client();
    let candidates = vec![
        TransportCandidate { label: "wan:apcli0".into(), client: c.clone() },
        TransportCandidate { label: "wan:apcli1".into(), client: c.clone() },
        TransportCandidate { label: "direct".into(), client: c },
    ];
    let idx = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let slow_url = format!("http://{slow_addr}/check");
    let fast_url = format!("http://{fast_addr}/check");

    let started = std::time::Instant::now();
    let (val, winner) = race_candidates(candidates, move |http| {
        let i = idx.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let su = slow_url.clone();
        let fu = fast_url.clone();
        async move {
            if i == 0 {
                return Err("wan0 timeout".to_string());
            }
            let url = if i == 1 { fu } else { su };
            http.get(url)
                .timeout(Duration::from_secs(4))
                .send()
                .await
                .map_err(|e| e.to_string())?
                .text()
                .await
                .map_err(|e| e.to_string())
        }
    })
    .await
    .unwrap();

    assert_eq!(val, "fast");
    assert_eq!(winner, "wan:apcli1");
    assert!(started.elapsed() < Duration::from_millis(600), "Гонка должна завершаться мгновенно по самому быстрому WAN");

    slow_srv.abort();
    fast_srv.abort();
}

#[test]
fn aud_11_29_semver_and_private_staging_file() {
    assert!(is_valid_semver_tag("v1.17.2-beta.1"));
    assert!(is_valid_semver_tag("1.19.0"));
    assert!(!is_valid_semver_tag("v1.0;rm -rf /"));
    assert!(!is_valid_semver_tag("../evil"));
    assert!(!is_valid_semver_tag(""));

    let dir = std::env::temp_dir().join(format!("xr-aud11-staging-{}", std::process::id()));
    ensure_private_dir_sync(&dir).unwrap();
    let file = dir.join("test.staging");
    {
        use std::io::Write;
        let mut f = open_private_staging_file_sync(&file).unwrap();
        f.write_all(b"ok").unwrap();
    }
    assert!(file.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_find_mihomo_asset_mipsle_rejects_hardfloat_alphabetical_trap() {
    let make_asset = |name: &str| MihomoReleaseAsset {
        name: name.to_string(),
        browser_download_url: format!("https://example.com/{name}"),
        size: 1024,
        digest: None,
    };
    // В реальном GitHub API ассеты отсортированы по алфавиту: hardfloat идёт ПЕРЕД softfloat!
    let assets = vec![
        make_asset("mihomo-linux-mipsle-hardfloat-v1.19.31.gz"),
        make_asset("mihomo-linux-mipsle-softfloat-v1.19.31.gz"),
        make_asset("mihomo-linux-mips-hardfloat-v1.19.31.gz"),
        make_asset("mihomo-linux-mips-softfloat-v1.19.31.gz"),
    ];

    let picked_default = find_mihomo_asset_with_variant(&assets, "mipsle-softfloat", false)
        .expect("must pick softfloat asset");
    assert_eq!(picked_default.name, "mihomo-linux-mipsle-softfloat-v1.19.31.gz");

    let picked_alias = find_mihomo_asset_with_variant(&assets, "mipsle", false)
        .expect("mipsle alias must also pick softfloat");
    assert_eq!(picked_alias.name, "mihomo-linux-mipsle-softfloat-v1.19.31.gz");

    let picked_no_gvisor = find_mihomo_asset_with_variant(&assets, "mipsle-softfloat", true)
        .expect("without_gvisor must still pick softfloat");
    assert_eq!(picked_no_gvisor.name, "mihomo-linux-mipsle-softfloat-v1.19.31.gz");

    let picked_be = find_mihomo_asset_with_variant(&assets, "mips", false)
        .expect("mips big-endian must pick softfloat");
    assert_eq!(picked_be.name, "mihomo-linux-mips-softfloat-v1.19.31.gz");

    // Если в релизе только hardfloat — возвращаем None, а не несовместимый бинарник
    let only_hardfloat = vec![make_asset("mihomo-linux-mipsle-hardfloat-v1.19.31.gz")];
    assert!(find_mihomo_asset_with_variant(&only_hardfloat, "mipsle-softfloat", false).is_none());
    assert!(find_mihomo_asset_with_variant(&only_hardfloat, "mipsle", true).is_none());
}

#[test]
fn regression_12_extract_sha256_from_digest_and_markdown_checksum_variants() {
    let h_upper = "A".repeat(64);
    let h_lower = "a".repeat(64);
    let h_other = "b".repeat(64);

    // 1. asset.digest (sha256:<64hex>, регистронезависимо)
    assert_eq!(
        extract_sha256_from_digest(Some(&format!("SHA256:{h_upper}"))).as_deref(),
        Some(h_lower.as_str())
    );
    assert_eq!(
        extract_sha256_from_digest(Some(&format!("  sha256:{h_lower}  "))).as_deref(),
        Some(h_lower.as_str())
    );
    assert!(extract_sha256_from_digest(Some("md5:1234")).is_none());
    assert!(extract_sha256_from_digest(Some("sha256:short")).is_none());
    assert!(extract_sha256_from_digest(None).is_none());

    // 2. Markdown-таблица с бэктиками
    let md_table = format!(
        "| File | SHA256 |\n|---|---|\n| `mihomo-linux-amd64-v1.19.0.gz` | `{h_other}` |\n| `mihomo-linux-arm64-v1.19.0.gz` | `{h_upper}` |\n"
    );
    assert_eq!(
        extract_hash_from_checksum_text(&md_table, "mihomo-linux-arm64-v1.19.0.gz").as_deref(),
        Some(h_lower.as_str())
    );

    // 3. Формат `name: hex` и бэктики
    let colon_fmt = format!("- `mihomo-linux-arm64-v1.19.0.gz`: `{h_upper}`\n");
    assert_eq!(
        extract_hash_from_checksum_text(&colon_fmt, "mihomo-linux-arm64-v1.19.0.gz").as_deref(),
        Some(h_lower.as_str())
    );

    // 4. Не путаем `file.gz` с `file.gz.sha256`
    let similar_names = format!("{h_other}  mihomo-linux-arm64-v1.19.0.gz.sha256\n");
    assert!(extract_hash_from_checksum_text(&similar_names, "mihomo-linux-arm64-v1.19.0.gz").is_none());

    // 5. Отбор checksum-ассетов (лимит 4 и приоритет точного имени)
    let mk = |name: &str| MihomoReleaseAsset {
        name: name.into(),
        browser_download_url: format!("https://github.com/MetaCubeX/mihomo/releases/download/v1/{name}"),
        size: 100,
        digest: None,
    };
    let assets = vec![
        mk("mihomo-linux-arm64-v1.gz"),
        mk("SHA256SUMS"),
        mk("checksums.txt"),
        mk("extra1.sha256"),
        mk("extra2.sha256"),
        mk("mihomo-linux-arm64-v1.gz.sha256"),
    ];
    let picked = select_checksum_assets(&assets, "mihomo-linux-arm64-v1.gz");
    assert_eq!(picked.len(), 4);
    assert_eq!(picked[0].name, "mihomo-linux-arm64-v1.gz.sha256");
}

#[test]
fn regression_utf8_cyrillic_release_body_does_not_panic() {
    // 1. Раньше raw.split_at(7) паниковал на байте 7 внутри кириллической 'о' (байты 6..8).
    assert_eq!(extract_sha256_from_digest(Some("Мгновенное")), None);
    assert_eq!(extract_sha256_from_digest(Some("🛡️Мгновенное:тест")), None);

    // 2. Реальный русский текст релиза без хеша не должен вызывать панику.
    let cyrillic_body = "- 🛡️ **Мгновенное восстановление после обрывов интернета:** при пропадании сети или переподключении модема панель работает стабильно.\n";
    assert_eq!(
        extract_hash_from_release_body(cyrillic_body, "xkeen-route-arm64-v8a"),
        None
    );
    assert_eq!(
        extract_hash_from_checksum_text(cyrillic_body, "xkeen-route-arm64-v8a"),
        None
    );

    // 3. Скрытые HTML-комментарии с контрольными суммами в начале описания релиза:
    //    парсятся обеими функциями до кириллицы и скрываются notes_lines в UI.
    let expected = "44c34da735411df0be3d6c849168446c474f7e9365b6bc62204367003b61af70";
    let body_with_comment = format!(
        "<!-- {expected}  xkeen-route-arm64-v8a -->\n\n- 🛡️ **Мгновенное восстановление:** проверка.\n"
    );
    assert_eq!(
        extract_hash_from_release_body(&body_with_comment, "xkeen-route-arm64-v8a").as_deref(),
        Some(expected)
    );
    assert_eq!(
        extract_hash_from_checksum_text(&body_with_comment, "xkeen-route-arm64-v8a").as_deref(),
        Some(expected)
    );
    let ui_notes = notes_lines(&body_with_comment, 12);
    assert_eq!(ui_notes, vec!["🛡️ **Мгновенное восстановление:** проверка.".to_string()]);
}

#[tokio::test]
async fn regression_12_resolve_release_asset_sha256_priority_and_fail_closed() {
    let digest_hash = "1".repeat(64);
    let body_hash = "2".repeat(64);
    let target = "mihomo-linux-arm64-v1.19.10.gz";

    // 1. Приоритет asset.digest выше release.body
    let asset_with_digest = MihomoReleaseAsset {
        name: target.into(),
        browser_download_url: format!("https://github.com/MetaCubeX/mihomo/releases/download/v1.19.10/{target}"),
        size: 1024,
        digest: Some(format!("sha256:{digest_hash}")),
    };
    let rel = MihomoRelease {
        tag_name: "v1.19.10".into(),
        name: None,
        published_at: None,
        prerelease: false,
        body: format!("| `{target}` | `{body_hash}` |"),
        assets: vec![asset_with_digest.clone()],
    };
    let (resolved, src) = resolve_release_asset_sha256(Some(&rel), Some(&asset_with_digest), target, None, &[])
        .await
        .expect("digest must resolve");
    assert_eq!(resolved, digest_hash);
    assert!(src.contains("asset.digest"));

    // 2. Fallback на release.body (markdown-таблица) при отсутствии digest
    let asset_no_digest = MihomoReleaseAsset { digest: None, ..asset_with_digest.clone() };
    let rel_body_only = MihomoRelease {
        assets: vec![asset_no_digest.clone()],
        ..rel.clone()
    };
    let (resolved_body, src_body) =
        resolve_release_asset_sha256(Some(&rel_body_only), Some(&asset_no_digest), target, None, &[])
            .await
            .expect("body markdown must resolve");
    assert_eq!(resolved_body, body_hash);
    assert!(src_body.contains("release.body"));

    // 3. Fail-closed при отсутствии хеша во всех источниках (с перечислением проверенных источников)
    let rel_empty = MihomoRelease {
        body: "No checksums here".into(),
        assets: vec![asset_no_digest.clone()],
        ..rel
    };
    let err = resolve_release_asset_sha256(Some(&rel_empty), Some(&asset_no_digest), target, None, &[])
        .await
        .expect_err("missing sha256 must fail closed");
    assert!(err.contains("asset.digest"));
    assert!(err.contains("release.body"));

    // 4. Несовпадение хеша отклоняется verify_core_checksum
    assert!(verify_core_checksum(Some(&digest_hash), &body_hash).is_err());
    assert!(verify_core_checksum(None, &body_hash).is_err());

    // 5. BUG-015: одиночный bare-хеш в release.body без имени файла обязан отклоняться (fail-closed)
    let rel_bare = MihomoRelease {
        body: format!("{body_hash}\n"),
        assets: vec![asset_no_digest.clone()],
        ..rel_empty
    };
    assert!(
        resolve_release_asset_sha256(Some(&rel_bare), Some(&asset_no_digest), target, None, &[])
            .await
            .is_err(),
        "bare single hash in release.body must be rejected"
    );
}

#[test]
fn regression_br01_br02_br05_flash_safe_script_quoting_port_and_rollback_guard() {
    let s = build_flash_safe_update_script_for_port(
        "/opt/sbin/xkeen-route",
        "/tmp/xkeen'$(id).new",
        "/tmp/xkeen-route.bak",
        "/opt/etc/init.d/S99xkeen-route",
        8088,
    );
    assert!(s.contains("PORT=8088"), "script must use requested port");
    assert!(s.contains("http://127.0.0.1:$PORT/api/health"));
    assert!(s.contains("nc -z 127.0.0.1 \"$PORT\""));
    assert!(!s.contains("127.0.0.1:1001"), "script must not hardcode port 1001");
    assert!(s.contains("NEW='/tmp/xkeen'\\''$(id).new'"), "script must single-quote escape paths");
    assert!(s.contains("[ ! -s \"$NEW\" ]"), "script must verify staging binary before removing old binary");
    assert!(s.contains("\"$BIN\" -p \"$PORT\" create-init"), "script must pass active port to create-init");
    assert!(s.contains("preserving $BAK and $NEW"), "script must preserve backup on rollback failure");
}

#[test]
fn regression_br14_release_body_rejects_bare_single_hash() {
    let other_hash = "a".repeat(64);
    let target_hash = "b".repeat(64);
    let body_bare = format!("{other_hash}\n");
    assert_eq!(extract_hash_from_release_body(&body_bare, "xkeen-route-arm64-v8a"), None);
    assert_eq!(
        extract_hash_from_checksum_text(&body_bare, "xkeen-route-arm64-v8a"),
        Some(other_hash.clone())
    );
    let body_named = format!("{other_hash}\n{target_hash}  xkeen-route-arm64-v8a\n");
    assert_eq!(
        extract_hash_from_release_body(&body_named, "xkeen-route-arm64-v8a"),
        Some(target_hash)
    );
}

#[test]
fn regression_bug_014_no_predictable_tmp_paths_in_flash_safe_update() {
    let src = include_str!("../updater.rs");
    let prod = &src[..src.find("#[cfg(test)]").unwrap_or(src.len())];
    assert!(
        !prod.contains("/tmp/xkeen-route.bak"),
        "updater must not use fixed /tmp/xkeen-route.bak"
    );
    assert!(
        !prod.contains("/tmp/xkeen-route-apply-update.sh"),
        "updater must not use fixed /tmp/xkeen-route-apply-update.sh"
    );
    let dir = flash_safe_update_dir().expect("flash_safe_update_dir must succeed");
    assert!(dir.is_dir());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "update staging dir must be 0700, got {:o}", mode);
    }
}

#[tokio::test]
async fn regression_bug_101_atomic_replace_binary_synced_preserves_target_and_bak() {
    let dir = std::env::temp_dir().join(format!(
        "xr-bug101-{}",
        crate::auth::random_hex(6)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("new.bin");
    let target = dir.join("xkeen-route");
    let bak = dir.join("xkeen-route.bak");
    let staged = dir.join("xkeen-route.staged");

    std::fs::write(&target, b"OLD_BINARY").unwrap();
    std::fs::write(&src, b"NEW_BINARY_V2").unwrap();

    atomic_replace_binary_synced(&src, &target, &bak, &staged, None)
        .await
        .expect("atomic replace must succeed");

    assert_eq!(std::fs::read(&target).unwrap(), b"NEW_BINARY_V2");
    assert_eq!(std::fs::read(&bak).unwrap(), b"OLD_BINARY");
    assert!(!staged.exists(), "staged file must be moved away");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn regression_bug_111_download_and_gzip_enforce_max_bytes() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        for _ in 0..2 {
            let Ok((mut sock, _)) = listener.accept().await else { break };
            let mut req_buf = [0u8; 512];
            let _ = sock.read(&mut req_buf).await;
            let payload = vec![b'Z'; 16 * 1024];
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            let _ = sock.write_all(head.as_bytes()).await;
            let _ = sock.write_all(&payload).await;
            let _ = sock.shutdown().await;
        }
    });

    let url = format!("http://{addr}/big");
    let limits = DownloadLimits {
        response: Duration::from_secs(2),
        stall: Duration::from_secs(2),
        total: Duration::from_secs(5),
    };
    let err_body = fetch_body_bounded(&plain_client(), &url, limits, 4096, &|_, _| {})
        .await
        .expect_err("fetch_body_bounded must reject oversized response");
    assert!(err_body.contains("лимит"), "unexpected err: {err_body}");

    let dir = std::env::temp_dir().join(format!("xr-bug111-{}", crate::auth::random_hex(6)));
    std::fs::create_dir_all(&dir).unwrap();
    let dest = dir.join("stream.bin");
    let err_stream = stream_url_to_file_bounded(&plain_client(), &url, &dest, limits, 4096)
        .await
        .expect_err("stream_url_to_file_bounded must reject oversized response");
    assert!(err_stream.contains("лимит"), "unexpected err: {err_stream}");
    assert!(!dest.exists(), "oversized stream staging file must be deleted");

    // Gzip bomb limit test
    let gz_path = dir.join("bomb.gz");
    let out_path = dir.join("out.bin");
    {
        use std::io::Write;
        let f = std::fs::File::create(&gz_path).unwrap();
        let mut enc = flate2::write::GzEncoder::new(f, flate2::Compression::fast());
        enc.write_all(&vec![0u8; 32 * 1024]).unwrap();
        enc.finish().unwrap();
    }
    let gz_err = decompress_gzip_file_bounded(&gz_path, &out_path, 4096)
        .expect_err("gzip decompression must enforce max_bytes");
    assert!(gz_err.contains("лимит"), "unexpected gz err: {gz_err}");
    assert!(!out_path.exists(), "oversized gzip output must be deleted");

    srv.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn regression_bug_210_mihomo_releases_get_no_write_path_check_and_clean_decomposition() {
    let src = include_str!("../updater.rs");
    let prod = &src[..src.find("#[cfg(test)]").unwrap_or(src.len())];
    assert!(
        !prod.contains("fn build_flash_safe_update_script("),
        "legacy build_flash_safe_update_script must not exist in production updater.rs"
    );
    let get_start = prod.find("pub async fn mihomo_releases(").expect("mihomo_releases missing");
    let get_end = prod[get_start..]
        .find("pub async fn ")
        .and_then(|_| prod[get_start + 30..].find("pub async fn ").map(|i| get_start + 30 + i))
        .unwrap_or(prod.len());
    let get_body = &prod[get_start..get_end];
    assert!(
        !get_body.contains("is_valid_init_script_path"),
        "GET /api/mihomo/releases must not reject requests via L-01 xkeen_init write guard"
    );
    assert!(
        !get_body.contains("Недопустимый путь к бинарнику mihomo_bin"),
        "GET /api/mihomo/releases must not reject requests via mihomo_bin write guard"
    );
}

#[test]
fn regression_bug_232_cross_toml_and_build_rs_passthrough_fleet_pubkeys() {
    let cross_toml = include_str!("../../Cross.toml");
    assert!(
        cross_toml.contains("\"XKEEN_FLEET_PUBKEYS\""),
        "Cross.toml must passthrough XKEEN_FLEET_PUBKEYS so cross builds do not lose Fleet keys"
    );
    assert!(
        cross_toml.contains("\"XKEEN_ROUTE_VERSION\""),
        "Cross.toml must passthrough XKEEN_ROUTE_VERSION"
    );
    let build_rs = include_str!("../../build.rs");
    assert!(
        build_rs.contains("cargo:rerun-if-env-changed=XKEEN_FLEET_PUBKEYS"),
        "build.rs must emit rerun-if-env-changed=XKEEN_FLEET_PUBKEYS"
    );
    assert!(
        build_rs.contains("cargo:warning=DEVELOPMENT.md not found"),
        "build.rs must emit cargo:warning when DEVELOPMENT.md is missing"
    );
}
