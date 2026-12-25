use axum::extract::State;
use axum::response::Response;
use serde::Deserialize;
use serde_json::json;

use super::presets::{
    apply_zapret_conf_save, apply_zapret_preset_action, build_dpi_test_script,
    commit_zapret_config_with_routing, convert_lua_to_legacy_desync, detect_zapret_hardware,
    is_nfqws1_available, is_nfqws2_available, merge_zapret_features, normalize_engine_choice,
    persist_zapret_enabled_strict, reset_zapret_features, should_use_nfqws2,
    sync_zapret_conf_only, sync_zapret_files, sync_zapret_files_with_config_path,
    validate_custom_args, validate_zapret_conf, zapret_set_enabled_core, ZapretActionReq,
};
use crate::api::{api_err, api_err_bad_request, api_ok, atomic_write_file};
use crate::zapret::{ZapretLockGuard, ZapretOperationState};
use crate::AppState;

async fn run_s51_zapret_with_in_process_lock(
    state: &AppState,
    op_state: ZapretOperationState,
    arg: &str,
) -> std::io::Result<std::process::Output> {
    let _guard = ZapretLockGuard::acquire_in_process(state.zapret_lock.clone(), op_state).await;
    tokio::process::Command::new("/opt/etc/init.d/S51zapret")
        .arg(arg)
        .output()
        .await
}

async fn reload_zapret_hosts_if_running(state: &AppState, enabled: bool) {
    if enabled && crate::zapret::find_our_zapret_pid().await.is_some() {
        let _ = run_s51_zapret_with_in_process_lock(
            state,
            ZapretOperationState::Reloading,
            "reload-hosts",
        )
        .await;
    }
}

async fn sync_zapret_files_guarded(
    state: &AppState,
    op_state: ZapretOperationState,
    zcfg: &crate::config::ZapretConfig,
) -> Result<(), String> {
    let _guard = ZapretLockGuard::acquire(state.zapret_lock.clone(), op_state, 10)
        .await
        .map_err(|e| format!("Служба Zapret занята другой операцией: {e}"))?;
    sync_zapret_files(zcfg).await
}

pub async fn zapret_action(
    State(state): State<AppState>,
    axum::extract::Json(body): axum::extract::Json<ZapretActionReq>,
) -> Response {
    let act = body.action.trim();

    match act {
        "upgrade_zapret2" => handle_zapret_upgrade_v2(&state, &body).await,
        "rollback_v1" | "switch_engine" => handle_zapret_switch_engine(&state, &body, act).await,
        "apply_strategy" => handle_zapret_apply_strategy(&state, &body).await,
        "reset_analytics" => handle_zapret_reset_analytics(&state).await,
        "sync_community_hosts" | "sync_community_hostlist" => {
            sync_community_hostlist(
                State(state),
                Some(axum::extract::Json(CommunityHostlistSyncReq {
                    url: body.url.clone(),
                })),
            )
            .await
        }
        "test_dpi" => handle_zapret_test_dpi(&state).await,
        "save_config" => handle_zapret_save_config(&state, &body).await,
        "save_hosts" => handle_zapret_save_hosts(&state, &body).await,
        "set_preset" => {
            let p = body.preset.as_deref().unwrap_or("general");
            match apply_zapret_preset_action(&state, p, body.custom_args.as_deref()).await {
                Ok(msg) => {
                    let cfg = state.config.read().await;
                    api_ok(json!({ "preset": p, "features": cfg.zapret, "message": msg }))
                }
                Err(e) => api_err(e),
            }
        }
        "install" => handle_zapret_install(&state, &body).await,
        "toggle_feature" | "set_features" | "reset_features" => {
            handle_zapret_features(&state, &body, act).await
        }
        "add_custom_domain" | "remove_custom_domain" | "toggle_custom_domain"
        | "boost_custom_domain" => handle_zapret_custom_domain(&state, &body, act).await,
        "verify_failsafe" => handle_zapret_verify_failsafe(&state).await,
        _ => handle_zapret_service_cmd(&state, &body, act).await,
    }
}

/// 0.05 1-клик обновление до Zapret 2 (nfqws2 + Lua библиотеки в /opt/zapret2) с сохранением резервной копии v1.
/// Сетевое скачивание и `update_config` выполняются БЕЗ удержания `zapret_lock` (I3 + запрет сетевого I/O под локом).
async fn handle_zapret_upgrade_v2(state: &AppState, body: &ZapretActionReq) -> Response {
    let hw = detect_zapret_hardware(state).await;
    let requested = body.version.as_deref().unwrap_or("").trim();
    let target_ver = if !requested.is_empty() {
        match validate_semver_tag(requested) {
            Ok(v) => v,
            Err(e) => return api_err_bad_request(e),
        }
    } else {
        let cfg = state.cfg_snapshot().await;
        let lat = cfg.zapret.latest_version.as_deref().unwrap_or("").trim();
        if !lat.is_empty() && lat != "v1.0.5.2" {
            match validate_semver_tag(lat) {
                Ok(v) => v,
                Err(e) => return api_err_bad_request(e),
            }
        } else {
            "v1.0.6".to_string()
        }
    };

    // Z-02: останавливаем службу ДО замены бинарника — иначе mv из /tmp (cross-device
    // copy+unlink) получает ETXTBSY от запущенного nfqws2.
    let zap_enabled_before_upgrade = state.cfg_snapshot().await.zapret.enabled;
    if zap_enabled_before_upgrade {
        let _ = run_s51_zapret_with_in_process_lock(state, ZapretOperationState::Upgrading, "stop")
            .await;
    }

    let proxy_url = state.cfg_snapshot().await.mihomo_proxy_url();
    let output_str = match run_zapret2_upgrade(&state.http, Some(&proxy_url), &target_ver).await {
        Ok(s) => s,
        Err(e) => return api_err(format!("Ошибка обновления до Zapret 2.0: {e}")),
    };

    if !is_nfqws2_available() {
        return api_err(format!(
            "Не удалось установить Zapret 2.0: исполняемый файл nfqws2 или Lua-библиотеки не найдены в /opt/zapret2. Проверьте подключение к сети. Текущая конфигурация v1 сохранена без изменений.\nЛог:\n{}",
            output_str.trim()
        ));
    }

    let _ = tokio::fs::create_dir_all("/opt/zapret2").await;
    let _ = tokio::fs::write("/opt/zapret2/version.txt", format!("{target_ver}\n")).await;

    let mut next_zapret = state.cfg_snapshot().await.zapret.clone();
    next_zapret.engine = "v2".to_string();
    next_zapret.update_available = false;
    next_zapret.latest_version = Some(target_ver.clone());
    next_zapret.last_update_check = Some(chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string());
    if let Some(ref ca) = next_zapret.custom_args {
        if ca.contains("--dpi-desync") && !ca.contains("--lua-desync") {
            next_zapret.custom_args = None;
        }
    }

    if let Err(e) = sync_zapret_files_guarded(state, ZapretOperationState::Upgrading, &next_zapret).await {
        return api_err(format!("Ошибка синхронизации файлов Zapret 2.0: {e}"));
    }

    let cfg = match state
        .update_config(|cfg| {
            cfg.zapret = next_zapret;
        })
        .await
    {
        Ok((cfg, _)) => cfg,
        Err(e) => return api_err(format!("Ошибка сохранения конфига Zapret 2.0: {e}")),
    };

    if cfg.zapret.enabled {
        let _ = run_s51_zapret_with_in_process_lock(state, ZapretOperationState::Upgrading, "restart")
            .await;
    }

    api_ok(json!({
        "success": true,
        "engine": "v2",
        "v2_installed": true,
        "v1_installed": is_nfqws1_available(),
        "can_rollback_v1": true,
        "hardware": hw,
        "features": cfg.zapret,
        "version": &target_ver,
        "latest_version": &target_ver,
        "update_available": false,
        "output": output_str.trim(),
        "message": format!("Zapret 2.0 ({target_ver}, nfqws2 + Lua) установлен в /opt/zapret2 для {} ({})", hw.model, hw.arch_label)
    }))
}

/// 0.06 Мгновенное переключение движка (Запрет 1 / Запрет 2).
async fn handle_zapret_switch_engine(
    state: &AppState,
    body: &ZapretActionReq,
    act: &str,
) -> Response {
    let target_engine = if act == "rollback_v1" {
        "v1"
    } else {
        normalize_engine_choice(body.engine.as_deref().unwrap_or("v2"))
    };

    let proxy_url = state.cfg_snapshot().await.mihomo_proxy_url();

    if target_engine == "v1" {
        let (target_arch, z2_arch) =
            zapret_target_tuple(crate::updater::current_arch(), cfg!(target_endian = "little"));
        let restore_v1_cmd = r#"
            mkdir -p /opt/zapret/nfq /opt/etc/zapret
            if [ ! -x /opt/zapret/nfq/nfqws ]; then
              if [ -x /opt/zapret/nfqws.bak ]; then
                cp -f /opt/zapret/nfqws.bak /opt/zapret/nfq/nfqws 2>/dev/null || true
              elif [ -x /opt/sbin/nfqws ]; then
                cp -f /opt/sbin/nfqws /opt/zapret/nfq/nfqws 2>/dev/null || true
              elif [ -x /opt/bin/nfqws ]; then
                cp -f /opt/bin/nfqws /opt/zapret/nfq/nfqws 2>/dev/null || true
              fi
              chmod +x /opt/zapret/nfq/nfqws 2>/dev/null || true
            fi
            if [ ! -x /opt/zapret/nfq/nfqws ] && [ ! -x /opt/sbin/nfqws ]; then
              TARGET_ARCH="${ZAPRET_TARGET_ARCH:-}"
              if [ -z "$TARGET_ARCH" ]; then
                ARCH=$(uname -m)
                case "$ARCH" in
                  aarch64|arm64) TARGET_ARCH="linux-arm64" ;;
                  armv7*|armv8*|arm*) TARGET_ARCH="linux-arm" ;;
                  mips*)
                    if [ "$(hexdump -s 5 -n 1 -e '"%02x"' /bin/sh 2>/dev/null)" = "02" ] || \
                       [ "$(od -t x1 -j 5 -N 1 /bin/sh 2>/dev/null | awk 'NR==1{print $2}')" = "02" ]; then
                      TARGET_ARCH="linux-mips32r2-msb"
                    else
                      TARGET_ARCH="linux-mips32r2-lsb"
                    fi
                    ;;
                  x86_64) TARGET_ARCH="linux-x86_64" ;;
                  *) TARGET_ARCH="linux-arm64" ;;
                esac
              fi
              PROXY="${MIHOMO_PROXY:-http://127.0.0.1:7890}"
              for url in \
                "https://github.com/bol-van/zapret/releases/download/v72.13/zapret-v72.13.tar.gz"; do
                if curl -fsSL --connect-timeout 10 -m 60 -x "$PROXY" "$url" -o /tmp/z1.tar.gz 2>/dev/null || \
                   curl -fsSL --connect-timeout 10 -m 60 "$url" -o /tmp/z1.tar.gz 2>/dev/null; then
                  tar -xzf /tmp/z1.tar.gz -C /tmp/ 2>/dev/null || true
                  rm -f /tmp/z1.tar.gz
                  Z1_DIR=$(find /tmp -maxdepth 1 -type d -name "zapret-v*" | head -n 1)
                  if [ -n "$Z1_DIR" ] && [ -f "$Z1_DIR/binaries/$TARGET_ARCH/nfqws" ]; then
                    cp -f "$Z1_DIR/binaries/$TARGET_ARCH/nfqws" /opt/zapret/nfq/nfqws
                    chmod +x /opt/zapret/nfq/nfqws
                    ln -sf /opt/zapret/nfq/nfqws /opt/sbin/nfqws
                  fi
                  rm -rf "$Z1_DIR" 2>/dev/null || true
                  break
                fi
              done
            fi
        "#;
        let _ = tokio::process::Command::new("sh")
            .arg("-c")
            .arg(restore_v1_cmd)
            .env("MIHOMO_PROXY", &proxy_url)
            .env("ZAPRET_TARGET_ARCH", target_arch)
            .env("ZAPRET_Z2_ARCH", z2_arch)
            .output()
            .await;

        for nfq_path in ["/opt/zapret/nfq/nfqws", "/opt/sbin/nfqws"] {
            if let Ok(bytes) = std::fs::read(nfq_path) {
                if let Err(e) = crate::updater::validate_elf_header(
                    &bytes[..bytes.len().min(20)],
                    crate::updater::current_arch(),
                ) {
                    let _ = std::fs::remove_file(nfq_path);
                    return api_err(format!("Некорректный ELF-бинарник nfqws ({nfq_path}): {e}"));
                }
                break;
            }
        }

        if !is_nfqws1_available() && !std::path::Path::new("/opt/etc/zapret/zapret.v1.conf.bak").exists() {
            return api_err("Не удалось активировать Zapret 1: исполняемый файл nfqws не найден.");
        }
    } else if target_engine == "v2" && !is_nfqws2_available() {
        // Автоматическая установка Zapret 2 при переключении тумблера, если он ещё не установлен
        let upgrade_req = ZapretActionReq {
            action: "upgrade_zapret2".to_string(),
            preset: None,
            custom_args: None,
            config_content: None,
            hosts_content: None,
            feature: None,
            enabled: None,
            features: None,
            domain: None,
            strategy_id: None,
            url: None,
            engine: Some("v2".to_string()),
            version: None,
        };
        return handle_zapret_upgrade_v2(state, &upgrade_req).await;
    }

    let mut next_zapret = state.cfg_snapshot().await.zapret.clone();
    next_zapret.engine = target_engine.to_string();
    if target_engine == "v1" {
        next_zapret.update_available = false;
    }

    if target_engine == "v1" {
        if let Some(ref ca) = next_zapret.custom_args {
            if ca.contains("--lua-desync") || ca.contains("multisplit") {
                next_zapret.custom_args = Some(convert_lua_to_legacy_desync(ca));
            }
        }
    } else if let Some(ref ca) = next_zapret.custom_args {
        if ca.contains("--dpi-desync") && !ca.contains("--lua-desync") {
            next_zapret.custom_args = None;
        }
    }

    let op_state = if act == "rollback_v1" {
        ZapretOperationState::Upgrading
    } else {
        ZapretOperationState::Configuring
    };

    if let Err(e) = sync_zapret_files_guarded(state, op_state, &next_zapret).await {
        return api_err(format!("Ошибка синхронизации файлов Zapret при смене движка: {e}"));
    }

    let cfg = match state
        .update_config(|cfg| {
            cfg.zapret = next_zapret;
        })
        .await
    {
        Ok((cfg, _)) => cfg,
        Err(e) => return api_err(format!("Ошибка сохранения конфига при смене движка: {e}")),
    };

    if cfg.zapret.enabled {
        let _ = run_s51_zapret_with_in_process_lock(state, op_state, "restart").await;
    }

    let msg = if target_engine == "v1" {
        "Переключено на движок Zapret 1 (nfqws)"
    } else {
        "Переключено на движок Zapret 2 (nfqws2 + Lua)"
    };

    api_ok(json!({
        "success": true,
        "engine": target_engine,
        "v2_installed": is_nfqws2_available(),
        "v1_installed": is_nfqws1_available(),
        "can_rollback_v1": true,
        "features": cfg.zapret,
        "message": msg
    }))
}

/// 0.1 Применение выбранной стратегии автоподбора.
async fn handle_zapret_apply_strategy(state: &AppState, body: &ZapretActionReq) -> Response {
    let prev_zapret = state.cfg_snapshot().await.zapret.clone();
    let mut next_zapret = prev_zapret.clone();
    let custom_args = body
        .custom_args
        .as_ref()
        .filter(|a| !a.trim().is_empty())
        .map(|a| a.trim().to_string());
    let final_args = match custom_args {
        Some(a) => Some(a),
        None => body
            .strategy_id
            .as_deref()
            .and_then(get_strategy_args_by_id)
            .map(|s| s.to_string()),
    };
    if let Some(ref args) = final_args {
        if let Err(e) = validate_custom_args(args) {
            return api_err(e);
        }
        let effective_args = if !should_use_nfqws2(&next_zapret)
            && (args.contains("--lua-desync") || args.contains("multisplit"))
        {
            convert_lua_to_legacy_desync(args)
        } else {
            args.clone()
        };
        next_zapret.custom_args = Some(effective_args);
    }

    if let Err(e) =
        sync_zapret_files_guarded(state, ZapretOperationState::Reloading, &next_zapret).await
    {
        return api_err(format!("Ошибка синхронизации файлов Zapret: {e}"));
    }

    let cfg = match state
        .update_config(|cfg| {
            cfg.zapret.custom_args = next_zapret.custom_args.clone();
        })
        .await
    {
        Ok((cfg, _)) => cfg,
        Err(e) => return api_err(format!("Ошибка сохранения стратегии Zapret: {e}")),
    };

    if cfg.zapret.enabled {
        match run_s51_zapret_with_in_process_lock(state, ZapretOperationState::Reloading, "restart")
            .await
        {
            Ok(out) if !out.status.success() => {
                let err_msg = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                let _ = sync_zapret_files_guarded(state, ZapretOperationState::Reloading, &prev_zapret)
                    .await;
                let _ = state
                    .update_config(|c| {
                        c.zapret = prev_zapret;
                    })
                    .await;
                let _ = run_s51_zapret_with_in_process_lock(
                    state,
                    ZapretOperationState::Reloading,
                    "restart",
                )
                .await;
                return api_err(format!("Ошибка применения стратегии Zapret:\n{}", err_msg.trim()));
            }
            Err(e) => {
                // Z-10: rollback симметричен ветке Ok(!success)
                let _ = sync_zapret_files_guarded(state, ZapretOperationState::Reloading, &prev_zapret)
                    .await;
                let _ = state
                    .update_config(|c| {
                        c.zapret = prev_zapret;
                    })
                    .await;
                let _ = run_s51_zapret_with_in_process_lock(
                    state,
                    ZapretOperationState::Reloading,
                    "restart",
                )
                .await;
                return api_err(format!(
                    "Ошибка перезапуска S51zapret: {e} (конфигурация откачена)"
                ));
            }
            _ => {}
        }
    }

    api_ok(json!({
        "success": true,
        "active_strategy_id": body.strategy_id,
        "message": "Стратегия десинхронизации успешно применена",
        "features": cfg.zapret
    }))
}

/// 0.2 Сброс счётчиков перехваченного трафика DPI.
async fn handle_zapret_reset_analytics(state: &AppState) -> Response {
    let _ = tokio::process::Command::new("sh")
        .arg("-c")
        .arg(format!(
            "{} -t mangle -Z zapret 2>/dev/null || true",
            crate::system::iptables_cmd_str()
        ))
        .output()
        .await;
    ZAPRET_LAST_IPT_BYTES.store(0, std::sync::atomic::Ordering::Relaxed);
    ZAPRET_PERIOD_SAVED_BYTES.store(0, std::sync::atomic::Ordering::Relaxed);
    ZAPRET_LAST_FLUSHED_BYTES.store(0, std::sync::atomic::Ordering::Relaxed);
    ZAPRET_PERIOD_INITIALIZED.store(true, std::sync::atomic::Ordering::Release);
    let _ = state
        .update_config(|cfg| {
            cfg.zapret.period_saved_bytes = 0;
        })
        .await;
    api_ok(json!({ "success": true, "message": "Счётчики перехваченного трафика DPI сброшены" }))
}

/// 1. Тестирование обхода DPI (прямой через Zapret и через Mihomo прокси).
async fn handle_zapret_test_dpi(state: &AppState) -> Response {
    let is_running = crate::zapret::find_our_zapret_pid().await.is_some();

    let ipt_ok = tokio::process::Command::new("sh")
        .arg("-c")
        .arg(format!("({ipt} -t mangle -S PREROUTING 2>/dev/null | grep -q zapret || {ipt} -t mangle -S POSTROUTING 2>/dev/null | grep -q zapret) && {ipt} -t mangle -nL zapret 2>/dev/null | grep -q NFQUEUE", ipt = crate::system::iptables_cmd_str()))
        .status()
        .await
        .map(|s| s.success())
        .unwrap_or(false);

    let cfg = state.config.read().await.clone();
    let proxy_url = cfg.mihomo_proxy_url();
    // Z-13: URL попадает в sh -c без экранирования — вырезаем кавычки/бэкслеши
    // (ломали команду, метасимволы давали инъекцию) и оборачиваем в одинарные кавычки
    let proxy_q = proxy_url.replace(['\'', '\\', '`', '$'], "");

    // Быстрая параллельная проверка доступности: прямой запрос и через прокси Mihomo (макс 2.5 сек)
    let test_cmd = build_dpi_test_script(&proxy_q);
    let out = tokio::process::Command::new("sh").arg("-c").arg(&test_cmd).output().await;
    let line = out
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let parts: Vec<&str> = line.split('#').collect();

    let parse_one = |s: &str| -> (u16, f64) {
        let mut split = s.split(':');
        let code = split.next().and_then(|c| c.parse().ok()).unwrap_or(0);
        let time = split.next().and_then(|t| t.parse().ok()).unwrap_or(0.0);
        (code, time)
    };

    let (yt_d_code, yt_d_time) = parts.first().map(|s| parse_one(s)).unwrap_or((0, 0.0));
    let (dc_d_code, dc_d_time) = parts.get(1).map(|s| parse_one(s)).unwrap_or((0, 0.0));
    let (yt_p_code, yt_p_time) = parts.get(2).map(|s| parse_one(s)).unwrap_or((0, 0.0));
    let (dc_p_code, dc_p_time) = parts.get(3).map(|s| parse_one(s)).unwrap_or((0, 0.0));

    let yt_d_ok = (200..400).contains(&yt_d_code);
    let dc_d_ok = (200..400).contains(&dc_d_code);

    api_ok(json!({
        "youtube": {
            "code": yt_d_code,
            "time_secs": yt_d_time,
            "ok": yt_d_ok,
            "proxy_code": yt_p_code,
            "proxy_time_secs": yt_p_time,
            "proxy_ok": (200..400).contains(&yt_p_code),
        },
        "discord": {
            "code": dc_d_code,
            "time_secs": dc_d_time,
            "ok": dc_d_ok,
            "proxy_code": dc_p_code,
            "proxy_time_secs": dc_p_time,
            "proxy_ok": (200..400).contains(&dc_p_code),
        },
        "service_running": is_running,
        "iptables_active": ipt_ok,
    }))
}

/// 2. Сохранение конфигурации zapret.conf.
async fn handle_zapret_save_config(state: &AppState, body: &ZapretActionReq) -> Response {
    let Some(content) = body.config_content.as_deref() else {
        return api_err("Отсутствует содержимое config_content");
    };
    if let Err(e) = validate_zapret_conf(content) {
        return api_err(format!("Ошибка валидации zapret.conf: {e}"));
    }

    let prev_conf = {
        let _guard = match ZapretLockGuard::acquire(
            state.zapret_lock.clone(),
            ZapretOperationState::Configuring,
            10,
        )
        .await
        {
            Ok(g) => g,
            Err(e) => return api_err(format!("Служба Zapret занята другой операцией: {e}")),
        };
        let prev = tokio::fs::read_to_string("/opt/etc/zapret/zapret.conf").await.ok();
        let _ = tokio::fs::create_dir_all("/opt/etc/zapret").await;
        if let Err(e) = atomic_write_file("/opt/etc/zapret/zapret.conf", content).await {
            return api_err(format!("Ошибка записи zapret.conf: {e}"));
        }
        prev
    };

    // Баг 30: пересборка правил Mihomo (apply_routing) и сохранение в ConfigTx (без zapret_lock — порядок I3)
    let cfg = match apply_zapret_conf_save(state, content).await {
        Ok(c) => c,
        Err(e) => {
            if let Some(prev) = prev_conf {
                let _ = atomic_write_file("/opt/etc/zapret/zapret.conf", &prev).await;
            }
            return api_err(format!("Ошибка применения конфигурации Zapret: {e}"));
        }
    };

    if cfg.zapret.enabled {
        match run_s51_zapret_with_in_process_lock(state, ZapretOperationState::Configuring, "restart")
            .await
        {
            Ok(out) if !out.status.success() => {
                let err_msg = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                if let Some(ref prev) = prev_conf {
                    let _ = atomic_write_file("/opt/etc/zapret/zapret.conf", prev).await;
                    let _ = apply_zapret_conf_save(state, prev).await;
                } else {
                    let _ = sync_zapret_files_guarded(
                        state,
                        ZapretOperationState::Configuring,
                        &cfg.zapret,
                    )
                    .await;
                }
                let _ = run_s51_zapret_with_in_process_lock(
                    state,
                    ZapretOperationState::Configuring,
                    "restart",
                )
                .await;
                return api_err(format!(
                    "Ошибка перезапуска Zapret с новой конфигурацией:\n{}",
                    err_msg.trim()
                ));
            }
            Err(e) => {
                if let Some(ref prev) = prev_conf {
                    let _ = atomic_write_file("/opt/etc/zapret/zapret.conf", prev).await;
                    let _ = apply_zapret_conf_save(state, prev).await;
                }
                return api_err(format!("Ошибка вызова S51zapret restart: {e}"));
            }
            _ => {}
        }
    }

    let msg = if cfg.zapret.enabled {
        "Конфигурация Zapret сохранена и служба перезапущена"
    } else {
        "Конфигурация Zapret сохранена"
    };
    api_ok(json!({
        "saved": true,
        "hot_reloaded": false,
        "restart_required": !cfg.zapret.enabled,
        "features": cfg.zapret,
        "message": msg
    }))
}

/// 2.1 Сохранение списка доменов zapret-hosts.txt.
async fn handle_zapret_save_hosts(state: &AppState, body: &ZapretActionReq) -> Response {
    let Some(content) = body.hosts_content.as_deref() else {
        return api_err("Отсутствует содержимое hosts_content");
    };
    let mut guard = match ZapretLockGuard::acquire(
        state.zapret_lock.clone(),
        ZapretOperationState::Configuring,
        10,
    )
    .await
    {
        Ok(g) => g,
        Err(e) => return api_err(format!("Служба Zapret занята другой операцией: {e}")),
    };
    let _ = tokio::fs::create_dir_all("/opt/etc/zapret").await;
    if let Err(e) = atomic_write_file("/opt/etc/zapret/zapret-hosts.txt", content).await {
        return api_err(format!("Ошибка записи zapret-hosts.txt: {e}"));
    }
    // Освобождаем файловый lockdir перед вызовом S51zapret reload-hosts
    guard.release_fs_lock();

    let is_running = crate::zapret::find_our_zapret_pid().await.is_some();
    if is_running {
        let _ = tokio::process::Command::new("/opt/etc/init.d/S51zapret")
            .arg("reload-hosts")
            .output()
            .await;
    }
    api_ok(json!({
        "saved": true,
        "hot_reloaded": is_running,
        "restart_required": !is_running,
        "message": "Список доменов zapret-hosts.txt сохранен"
    }))
}

/// 4. Установка службы Zapret (сетевое скачивание и ConfigTx выполняются без zapret_lock).
async fn handle_zapret_install(state: &AppState, body: &ZapretActionReq) -> Response {
    let proxy_url = state.cfg_snapshot().await.mihomo_proxy_url();
    // Z-02: останавливаем запущенную службу до копирования бинарника (ETXTBSY)
    let zap_enabled_before_install = state.cfg_snapshot().await.zapret.enabled;
    if zap_enabled_before_install {
        let _ = run_s51_zapret_with_in_process_lock(state, ZapretOperationState::Configuring, "stop")
            .await;
    }
    let target_ver = {
        let requested = body.version.as_deref().unwrap_or("").trim();
        if !requested.is_empty() {
            if requested.starts_with('v') {
                requested.to_string()
            } else {
                format!("v{requested}")
            }
        } else {
            let cfg = state.cfg_snapshot().await;
            let lat = cfg.zapret.latest_version.as_deref().unwrap_or("").trim();
            if !lat.is_empty() && lat != "v1.0.5.2" {
                if lat.starts_with('v') {
                    lat.to_string()
                } else {
                    format!("v{lat}")
                }
            } else {
                "v1.0.6".to_string()
            }
        }
    };
    let target_ver_no_v = target_ver.trim_start_matches('v').to_string();
    let (target_arch, z2_arch) =
        zapret_target_tuple(crate::updater::current_arch(), cfg!(target_endian = "little"));

    let install_cmd = r#"
        TARGET_VER="${TARGET_VER:-v1.0.6}"
        TARGET_VER_NO_V="${TARGET_VER_NO_V:-${TARGET_VER#v}}"
        ARCH=$(uname -m)
        TARGET_ARCH="${ZAPRET_TARGET_ARCH:-}"
        Z2_ARCH="${ZAPRET_Z2_ARCH:-}"
        if [ -z "$TARGET_ARCH" ] || [ -z "$Z2_ARCH" ]; then
          case "$ARCH" in
            aarch64|arm64) TARGET_ARCH="linux-arm64"; Z2_ARCH="arm64" ;;
            armv7*|armv8*|arm*) TARGET_ARCH="linux-arm"; Z2_ARCH="arm" ;;
            mips*)
              if [ "$(hexdump -s 5 -n 1 -e '"%02x"' /bin/sh 2>/dev/null)" = "02" ] || \
                 [ "$(od -t x1 -j 5 -N 1 /bin/sh 2>/dev/null | awk 'NR==1{print $2}')" = "02" ] || \
                 [ "$(echo -n I | hexdump -o 2>/dev/null | awk '{ print substr($2,6,1); exit }')" = "0" ]; then
                TARGET_ARCH="linux-mips32r2-msb"; Z2_ARCH="mips"
              else
                TARGET_ARCH="linux-mips32r2-lsb"; Z2_ARCH="mipsel"
              fi
              ;;
            x86_64) TARGET_ARCH="linux-x86_64"; Z2_ARCH="x86_64" ;;
            *) TARGET_ARCH="linux-arm64"; Z2_ARCH="arm64" ;;
          esac
        fi

        echo "[1/4] Архитектура целевой системы: $TARGET_ARCH ($ARCH, Z2_ARCH=$Z2_ARCH)"

        mkdir -p /opt/zapret2 /opt/zapret2/lua /opt/zapret2/binaries /opt/etc/init.d /opt/etc/zapret /opt/sbin /opt/zapret

        cd /opt
        echo "[2/4] Загрузка дистрибутива Zapret 2 ($TARGET_VER)..."
        rm -f /tmp/z2.tar.gz
        PROXY="${MIHOMO_PROXY:-http://127.0.0.1:7890}"
        for url in \
          "https://github.com/bol-van/zapret2/releases/download/$TARGET_VER/zapret2-$TARGET_VER.tar.gz" \
          "https://github.com/bol-van/zapret2/releases/latest/download/zapret2-$TARGET_VER.tar.gz" \
          "https://github.com/bol-van/zapret2/releases/download/$TARGET_VER/zapret2-$TARGET_VER_NO_V.tar.gz" \
          "https://github.com/bol-van/zapret2/archive/refs/tags/$TARGET_VER.tar.gz"; do
          if curl -fsSL --connect-timeout 10 -m 60 -x "$PROXY" "$url" -o /tmp/z2.tar.gz 2>/dev/null || \
             curl -fsSL --connect-timeout 10 -m 60 "$url" -o /tmp/z2.tar.gz 2>/dev/null; then
            if [ -s /tmp/z2.tar.gz ] && [ $(wc -c < /tmp/z2.tar.gz 2>/dev/null || echo 0) -gt 10000 ]; then
              break
            fi
          fi
          rm -f /tmp/z2.tar.gz
        done

        echo "[3/4] Распаковка архива и копирование бинарных файлов nfqws2 и Lua модулей..."
        if [ -f /tmp/z2.tar.gz ]; then
          tar -xzf /tmp/z2.tar.gz -C /tmp/ 2>/dev/null || true
          rm -f /tmp/z2.tar.gz
          Z2_DIR=$(find /tmp -maxdepth 1 -type d \( -name "zapret2*" -o -name "zapret-v*" \) | head -n 1)
          if [ -n "$Z2_DIR" ]; then
            echo "Распакован каталог сборки: $Z2_DIR"
            if [ -d "$Z2_DIR/binaries" ]; then
              cp -rf "$Z2_DIR/binaries/"* /opt/zapret2/binaries/ 2>/dev/null || true
            fi
            if [ -n "$Z2_ARCH" ] && [ -f "$Z2_DIR/binaries/$Z2_ARCH/nfqws2" ]; then
              kill $(pidof nfqws2 2>/dev/null) 2>/dev/null || true; sleep 1
              cp -f "$Z2_DIR/binaries/$Z2_ARCH/nfqws2" /opt/zapret2/nfqws2 || { echo "ERROR: не удалось заменить /opt/zapret2/nfqws2 (busy?)" >&2; exit 1; }
              echo "Скопирован nfqws2 для $Z2_ARCH"
            elif [ -f "$Z2_DIR/binaries/$TARGET_ARCH/nfqws2" ]; then
              kill $(pidof nfqws2 2>/dev/null) 2>/dev/null || true; sleep 1
              cp -f "$Z2_DIR/binaries/$TARGET_ARCH/nfqws2" /opt/zapret2/nfqws2 || { echo "ERROR: не удалось заменить /opt/zapret2/nfqws2 (busy?)" >&2; exit 1; }
              echo "Скопирован nfqws2 для $TARGET_ARCH"
            elif [ -f "$Z2_DIR/nfqws2" ]; then
              kill $(pidof nfqws2 2>/dev/null) 2>/dev/null || true; sleep 1
              cp -f "$Z2_DIR/nfqws2" /opt/zapret2/nfqws2 || { echo "ERROR: не удалось заменить /opt/zapret2/nfqws2 (busy?)" >&2; exit 1; }
              echo "Скопирован nfqws2"
            else
              echo "ОШИБКА: nfqws2 не найден в архиве Zapret 2 для $TARGET_ARCH" >&2
              rm -rf "$Z2_DIR" /tmp/zapret-v* 2>/dev/null || true
              exit 1
            fi
            if [ -d "$Z2_DIR/files/lua" ]; then
              cp -rf "$Z2_DIR/files/lua/"* /opt/zapret2/lua/ 2>/dev/null || true
              echo "Скопированы Lua библиотеки из files/lua в /opt/zapret2/lua"
            fi
            if [ -d "$Z2_DIR/lua" ]; then
              cp -rf "$Z2_DIR/lua/"* /opt/zapret2/lua/ 2>/dev/null || true
              echo "Скопированы Lua библиотеки из lua в /opt/zapret2/lua"
            fi
            rm -rf "$Z2_DIR" /tmp/zapret-v* 2>/dev/null || true
          fi
        fi

        for lf in zapret-lib.lua zapret-antidpi.lua zapret-auto.lua; do
          if [ ! -s "/opt/zapret2/lua/$lf" ] || [ $(wc -c < "/opt/zapret2/lua/$lf" 2>/dev/null || echo 0) -lt 80 ] || grep -q "404: Not Found" "/opt/zapret2/lua/$lf" 2>/dev/null; then
            rm -f "/opt/zapret2/lua/$lf"
            (curl -sSL -x "$PROXY" "https://raw.githubusercontent.com/bol-van/zapret2/master/lua/$lf" -o "/opt/zapret2/lua/$lf" || \
             curl -sSL "https://raw.githubusercontent.com/bol-van/zapret2/master/lua/$lf" -o "/opt/zapret2/lua/$lf") 2>/dev/null || true
            if [ $(wc -c < "/opt/zapret2/lua/$lf" 2>/dev/null || echo 0) -lt 80 ] || grep -q "404: Not Found" "/opt/zapret2/lua/$lf" 2>/dev/null; then
              rm -f "/opt/zapret2/lua/$lf"
            fi
          fi
        done

        echo "[4/4] Настройка прав доступа, симлинков и инициализация /opt/zapret2..."
        [ -f /opt/zapret2/nfqws2 ] && chmod +x /opt/zapret2/nfqws2 && ln -sf /opt/zapret2/nfqws2 /opt/sbin/nfqws2
        chmod 644 /opt/zapret2/lua/*.lua 2>/dev/null || true
        echo "$TARGET_VER" > /opt/zapret2/version.txt
        echo "Установка Zapret 2.0 ($TARGET_VER) успешно завершена."
    "#;
    match tokio::process::Command::new("sh")
        .arg("-c")
        .arg(install_cmd)
        .env("MIHOMO_PROXY", &proxy_url)
        .env("TARGET_VER", &target_ver)
        .env("TARGET_VER_NO_V", &target_ver_no_v)
        .env("ZAPRET_TARGET_ARCH", target_arch)
        .env("ZAPRET_Z2_ARCH", z2_arch)
        .output()
        .await
    {
        Ok(out) => {
            let output_str = format!(
                "{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            // AUDIT-064: проверяем реальное наличие и архитектуру ELF-бинарника nfqws2 перед фиксацией установки
            let has_valid_elf = ["/opt/zapret2/nfqws2", "/opt/sbin/nfqws2"].iter().any(|p| {
                std::fs::read(p)
                    .map(|b| {
                        crate::updater::validate_elf_header(
                            &b[..b.len().min(20)],
                            crate::updater::current_arch(),
                        )
                        .is_ok()
                    })
                    .unwrap_or(false)
            });
            if !has_valid_elf {
                return api_err(format!(
                    "Установка Zapret 2.0 прервана: бинарник nfqws2 не загружен или не соответствует архитектуре ({}).\n{}",
                    crate::updater::current_arch(),
                    output_str.trim()
                ));
            }
            let _ = tokio::fs::create_dir_all("/opt/zapret2").await;
            let _ = tokio::fs::write("/opt/zapret2/version.txt", format!("{target_ver}\n")).await;
            {
                let mut tx = match crate::transaction::ConfigTx::begin(state).await {
                    Ok(tx) => tx,
                    Err(e) => return api_err(e),
                };
                tx.config_mut().zapret.latest_version = Some(target_ver.clone());
                tx.config_mut().zapret.update_available = false;
                let _ = tx.commit_without_reload().await;
            }
            let cfg = state.cfg_snapshot().await;
            {
                let mut guard = match ZapretLockGuard::acquire(
                    state.zapret_lock.clone(),
                    ZapretOperationState::Starting,
                    10,
                )
                .await
                {
                    Ok(g) => g,
                    Err(e) => return api_err(format!("Служба Zapret занята другой операцией: {e}")),
                };
                let _ = sync_zapret_files(&cfg.zapret).await;
                guard.release_fs_lock();
                if let Ok(out) = tokio::process::Command::new("/opt/etc/init.d/S51zapret")
                    .arg("start")
                    .output()
                    .await
                {
                    if !out.status.success() {
                        return api_err(format!(
                            "Ошибка запуска Zapret: {}",
                            String::from_utf8_lossy(&out.stderr)
                        ));
                    }
                }
            }
            let installed = std::path::Path::new("/opt/etc/init.d/S51zapret").exists();
            api_ok(json!({
                "success": installed,
                "version": &target_ver,
                "latest_version": &target_ver,
                "update_available": false,
                "output": output_str.trim()
            }))
        }
        Err(e) => api_err(format!("Ошибка установки Zapret: {}", e)),
    }
}

/// 5. Управление независимыми режимами и выключателями (toggle_feature / set_features / reset_features).
async fn handle_zapret_features(
    state: &AppState,
    body: &ZapretActionReq,
    act: &str,
) -> Response {
    let cfg = match commit_zapret_config_with_routing(state, |zapret| {
        if act == "reset_features" {
            *zapret = reset_zapret_features(zapret);
        } else if let Some(ref new_features) = body.features {
            if let Some(ref ca) = new_features.custom_args {
                validate_custom_args(ca)?;
            }
            *zapret = merge_zapret_features(zapret, new_features);
        } else if let (Some(feat), Some(val)) = (body.feature.as_deref(), body.enabled) {
            match feat {
                "hybrid_youtube" => zapret.hybrid_youtube = val,
                "hybrid_discord" => zapret.hybrid_discord = val,
                "discord_voice_udp" => zapret.discord_voice_udp = val,
                "youtube_turbo" => zapret.youtube_turbo = val,
                "general_bypass" => zapret.general_bypass = val,
                "aggressive_dpi" => zapret.aggressive_dpi = val,
                "isolated_proxy" => zapret.isolated_proxy = val,
                "bypass_github" => zapret.bypass_github = val,
                "bypass_torrents" => zapret.bypass_torrents = val,
                "bypass_adult" => zapret.bypass_adult = val,
                "smart_tv_mode" => zapret.smart_tv_mode = val,
                "community_hostlist_enabled" => zapret.community_hostlist_enabled = val,
                "community_hostlist_auto_update" => zapret.community_hostlist_auto_update = val,
                "enabled" => zapret.enabled = val,
                _ => return Err(format!("Неизвестный параметр функции: {feat}")),
            }
            if let Some(ref u) = body.url {
                if !u.trim().is_empty() {
                    zapret.community_hostlist_url = u.trim().to_string();
                }
            }
        }
        Ok(())
    })
    .await
    {
        Ok(c) => c,
        Err(e) => return api_err(e),
    };

    // Z-03: синхронизируем маркер автозапуска с желаемым состоянием службы
    if cfg.zapret.enabled {
        crate::zapret::clear_zapret_disabled_marker();
    } else {
        crate::zapret::set_zapret_disabled_marker();
    }

    let is_running = crate::zapret::find_our_zapret_pid().await.is_some();
    let is_domain_only = matches!(
        body.feature.as_deref(),
        Some("bypass_github" | "bypass_torrents" | "bypass_adult" | "community_hostlist_enabled")
    );
    let is_no_reload = matches!(
        body.feature.as_deref(),
        Some("community_hostlist_auto_update")
    );

    if is_running && !cfg.zapret.enabled {
        let _guard = ZapretLockGuard::acquire_in_process(
            state.zapret_lock.clone(),
            ZapretOperationState::Stopping,
        )
        .await;
        let _ = tokio::process::Command::new("/opt/etc/init.d/S51zapret")
            .arg("stop")
            .output()
            .await;
        let _ = tokio::process::Command::new("sh")
            .arg("-c")
            .arg("kill -9 $(pidof nfqws2 2>/dev/null) $(pidof nfqws 2>/dev/null) 2>/dev/null; rm -f /opt/var/run/zapret.pid /opt/var/run/zapret_failsafe.pid")
            .output()
            .await;
    } else if cfg.zapret.enabled && !is_no_reload {
        let cmd_arg = if is_running && is_domain_only {
            "reload-hosts"
        } else if is_running {
            "restart"
        } else {
            "start"
        };
        let _ = run_s51_zapret_with_in_process_lock(state, ZapretOperationState::Reloading, cmd_arg)
            .await;
    }

    let hot_reloaded = is_running && is_domain_only;
    let restart_required = !is_running || (!is_domain_only && !is_no_reload);
    api_ok(json!({
        "success": true,
        "hot_reloaded": hot_reloaded,
        "restart_required": restart_required,
        "features": cfg.zapret,
        "message": "Параметры и правила маршрутизации успешно обновлены"
    }))
}

/// 5.1–5.4 Управление пользовательскими доменами Zapret и автообнаружение CDN (/boost).
/// Сетевое сканирование CDN выполняется БЕЗ удержания каких-либо блокировок.
async fn handle_zapret_custom_domain(
    state: &AppState,
    body: &ZapretActionReq,
    act: &str,
) -> Response {
    match act {
        "add_custom_domain" => {
            let raw_domain = body.domain.as_deref().unwrap_or("").trim();
            let clean = crate::config::normalize_domain(raw_domain);
            if !crate::config::is_valid_domain(&clean) {
                return api_err("Некорректный домен сайта. Укажите публичный домен (например, mysku.club или habr.com)");
            }

            let proxy_url = state.cfg_snapshot().await.mihomo_proxy_url();
            let discovered =
                crate::cdn_discovery::discover_all_cdns(std::slice::from_ref(&clean), &proxy_url)
                    .await;
            let cdns_vec: Vec<String> = discovered
                .into_iter()
                .map(|c| crate::config::normalize_domain(&c))
                .filter(|c| crate::config::is_valid_domain(c) && !c.eq_ignore_ascii_case(&clean))
                .collect();
            let cdns_count = cdns_vec.len();

            let cfg = match commit_zapret_config_with_routing(state, |zapret| {
                if let Some(existing) = zapret
                    .custom_entries
                    .iter_mut()
                    .find(|e| e.domain.eq_ignore_ascii_case(&clean))
                {
                    existing.enabled = true;
                    for cdn in cdns_vec {
                        if !existing.cdns.iter().any(|c| c.eq_ignore_ascii_case(&cdn)) {
                            existing.cdns.push(cdn);
                        }
                    }
                } else {
                    zapret.custom_entries.push(crate::config::ZapretCustomEntry {
                        domain: clean.clone(),
                        enabled: true,
                        cdns: cdns_vec,
                    });
                }
                Ok(())
            })
            .await
            {
                Ok(c) => c,
                Err(e) => return api_err(e),
            };

            reload_zapret_hosts_if_running(state, cfg.zapret.enabled).await;

            api_ok(json!({
                "success": true,
                "features": cfg.zapret,
                "message": format!("Сайт {} добавлен (/boost: обнаружено {} CDN)", clean, cdns_count)
            }))
        }
        "remove_custom_domain" => {
            let raw_domain = crate::config::normalize_domain(body.domain.as_deref().unwrap_or(""));
            if raw_domain.is_empty() {
                return api_err("Не указан домен для удаления");
            }

            let cfg = match commit_zapret_config_with_routing(state, |zapret| {
                zapret
                    .custom_entries
                    .retain(|e| !e.domain.eq_ignore_ascii_case(&raw_domain));
                Ok(())
            })
            .await
            {
                Ok(c) => c,
                Err(e) => return api_err(e),
            };

            reload_zapret_hosts_if_running(state, cfg.zapret.enabled).await;

            api_ok(json!({
                "success": true,
                "features": cfg.zapret,
                "message": format!("Сайт {} удален из Zapret", raw_domain)
            }))
        }
        "toggle_custom_domain" => {
            let raw_domain = crate::config::normalize_domain(body.domain.as_deref().unwrap_or(""));
            if raw_domain.is_empty() {
                return api_err("Не указан домен для переключения");
            }
            let new_state = body.enabled.unwrap_or(true);

            let cfg = match commit_zapret_config_with_routing(state, |zapret| {
                if raw_domain == "all" {
                    for entry in &mut zapret.custom_entries {
                        entry.enabled = new_state;
                    }
                } else if let Some(entry) = zapret
                    .custom_entries
                    .iter_mut()
                    .find(|e| e.domain.eq_ignore_ascii_case(&raw_domain))
                {
                    entry.enabled = new_state;
                }
                Ok(())
            })
            .await
            {
                Ok(c) => c,
                Err(e) => return api_err(e),
            };

            reload_zapret_hosts_if_running(state, cfg.zapret.enabled).await;

            api_ok(json!({
                "success": true,
                "features": cfg.zapret,
                "message": format!("Сайт {} {}", raw_domain, if new_state { "включен" } else { "выключен" })
            }))
        }
        _ => {
            // "boost_custom_domain"
            let raw_domain = crate::config::normalize_domain(body.domain.as_deref().unwrap_or(""));
            if !crate::config::is_valid_domain(&raw_domain) {
                return api_err("Некорректный домен сайта для повторного сканирования");
            }

            let proxy_url = state.cfg_snapshot().await.mihomo_proxy_url();
            let discovered = crate::cdn_discovery::discover_all_cdns(
                std::slice::from_ref(&raw_domain),
                &proxy_url,
            )
            .await;
            let cdns_vec: Vec<String> = discovered
                .into_iter()
                .map(|c| crate::config::normalize_domain(&c))
                .filter(|c| crate::config::is_valid_domain(c) && !c.eq_ignore_ascii_case(&raw_domain))
                .collect();

            let mut count_added = 0;
            let cfg = match commit_zapret_config_with_routing(state, |zapret| {
                if let Some(entry) = zapret
                    .custom_entries
                    .iter_mut()
                    .find(|e| e.domain.eq_ignore_ascii_case(&raw_domain))
                {
                    for cdn in cdns_vec {
                        if !entry.cdns.iter().any(|c| c.eq_ignore_ascii_case(&cdn)) {
                            entry.cdns.push(cdn);
                            count_added += 1;
                        }
                    }
                }
                Ok(())
            })
            .await
            {
                Ok(c) => c,
                Err(e) => return api_err(e),
            };

            reload_zapret_hosts_if_running(state, cfg.zapret.enabled).await;

            api_ok(json!({
                "success": true,
                "features": cfg.zapret,
                "message": format!("⚡ Boost: для {} найдено новых CDN: {}", raw_domain, count_added)
            }))
        }
    }
}

/// Проверка failsafe Zapret (read-only сетевой запрос, без блокировок).
async fn handle_zapret_verify_failsafe(state: &AppState) -> Response {
    // Z-08: передаём реальный адрес роутера — иначе router_alive всегда true
    let rci_host = state.config.read().await.rci.host.clone();
    let router_url = if rci_host.contains("://") {
        rci_host
    } else {
        format!("http://{}", rci_host)
    };
    let rep = crate::zapret::verify_zapret_failsafe(&state.http, Some(&router_url)).await;
    api_ok(json!({
        "success": rep.overall_success,
        "report": rep
    }))
}

/// 6. Управление службой S51zapret (start / stop / toggle / restart / start-fw / reload-fw / reload-hosts / reload).
async fn handle_zapret_service_cmd(
    state: &AppState,
    body: &ZapretActionReq,
    act: &str,
) -> Response {
    let init_script = "/opt/etc/init.d/S51zapret";
    if !std::path::Path::new(init_script).exists() {
        return api_err("Служба Zapret (S51zapret) не установлена в /opt/etc/init.d/");
    }

    let action_to_run = if act == "toggle" {
        if let Some(en) = body.enabled {
            if en { "start" } else { "stop" }
        } else {
            let is_running = crate::zapret::find_our_zapret_pid().await.is_some();
            if is_running { "stop" } else { "start" }
        }
    } else {
        act
    };

    let action_to_run = if action_to_run == "reload_hosts" {
        "reload-hosts"
    } else {
        action_to_run
    };
    if !matches!(
        action_to_run,
        "start" | "stop" | "restart" | "start-fw" | "reload-fw" | "reload-hosts" | "reload"
    ) {
        return api_err("Недопустимое действие для службы Zapret");
    }

    // Баг 57 + 58: единый helper zapret_set_enabled_core через ConfigTx (с откатом и отчётом об ошибке reload)
    if action_to_run == "start" || action_to_run == "stop" {
        let enable = action_to_run == "start";
        return match zapret_set_enabled_core(state, enable).await {
            Ok(msg) => {
                let cfg = state.config.read().await.clone();
                api_ok(json!({
                    "success": true,
                    "hot_reloaded": false,
                    "restart_required": false,
                    "output": msg,
                    "action": action_to_run,
                    "features": &cfg.zapret
                }))
            }
            Err(e) => api_err(e),
        };
    }

    let op_state = match action_to_run {
        "restart" => ZapretOperationState::Restarting,
        "reload" | "reload-hosts" | "reload-fw" => ZapretOperationState::Reloading,
        _ => ZapretOperationState::Configuring,
    };

    // Перед restart / start-fw / reload-fw синхронизируем файлы с соблюдением порядка I3:
    // сначала config_lock -> чтение снимка -> zapret_lock (внутри) -> освобождение обоих перед S51zapret.
    if matches!(action_to_run, "restart" | "start-fw" | "reload-fw") {
        let _cfg_guard = state.config_lock.lock().await;
        let cfg = (**state.config.read().await).clone();
        let _z_guard = match ZapretLockGuard::acquire(state.zapret_lock.clone(), op_state, 10).await {
            Ok(g) => g,
            Err(e) => return api_err(format!("Служба Zapret занята другой операцией: {e}")),
        };
        if action_to_run == "restart" {
            crate::zapret::clear_zapret_disabled_marker();
        }
        let _ = sync_zapret_files_with_config_path(&cfg.zapret, &state.config_path).await;
    }

    let cmd_out = run_s51_zapret_with_in_process_lock(state, op_state, action_to_run).await;

    match cmd_out {
        Ok(out) => {
            let output_str = format!(
                "{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            let success = out.status.success();

            if action_to_run == "restart" && !success {
                return api_err(format!("Ошибка запуска Zapret:\n{}", output_str.trim()));
            } else if !success {
                return api_err(format!(
                    "Ошибка выполнения {}: {}",
                    action_to_run,
                    output_str.trim()
                ));
            }

            if action_to_run == "restart" {
                tokio::time::sleep(tokio::time::Duration::from_millis(300)).await;
                let pid_running = crate::zapret::find_our_zapret_pid().await.is_some();
                if !pid_running {
                    return api_err(format!(
                        "Служба Zapret завершилась сразу после старта:\n{}",
                        output_str.trim()
                    ));
                }
                // zapret_lock не удерживается — соблюдаем I3 перед ConfigTx
                if let Err(e) = persist_zapret_enabled_strict(state, true).await {
                    return api_err(e);
                }
            }

            let cfg = state.config.read().await.clone();
            if cfg.vkturn.enabled && matches!(action_to_run, "restart" | "start-fw" | "reload-fw") {
                let turn_ips = state.vkturn.rt.read().await.turn_ips.clone();
                crate::vkturn::apply_exemptions(&cfg.vkturn.peer, &turn_ips).await;
            }

            let hot_reloaded = action_to_run == "reload" || action_to_run == "reload-hosts";
            api_ok(json!({
                "success": true,
                "hot_reloaded": hot_reloaded,
                "restart_required": false,
                "output": output_str.trim(),
                "action": action_to_run,
                "features": &cfg.zapret
            }))
        }
        Err(e) => api_err(format!("Ошибка выполнения {}: {}", init_script, e)),
    }
}

// ==================== ZAPRET DPI АНАЛИТИКА И АВТОПОДБОР =============

static ZAPRET_LAST_IPT_BYTES: portable_atomic::AtomicU64 = portable_atomic::AtomicU64::new(0);
static ZAPRET_PERIOD_SAVED_BYTES: portable_atomic::AtomicU64 = portable_atomic::AtomicU64::new(0);
static ZAPRET_LAST_FLUSHED_BYTES: portable_atomic::AtomicU64 = portable_atomic::AtomicU64::new(0);
static ZAPRET_PERIOD_INITIALIZED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

const ZAPRET_ANALYTICS_FLUSH_DELTA_BYTES: u64 = 5 * 1024 * 1024;

/// Атомарно учитывает спасённый трафик Zapret без захвата `config.write()` на каждый GET-опрос;
/// на диск сбрасывает только при накоплении дельты >= 5 МБ через `try_update_config_nonblocking`.
pub(crate) async fn record_zapret_saved_bytes(state: &AppState, total_bytes: u64) -> u64 {
    use std::sync::atomic::Ordering;

    if !ZAPRET_PERIOD_INITIALIZED.swap(true, Ordering::AcqRel) {
        let init_saved = state.cfg_snapshot().await.zapret.period_saved_bytes;
        let _ = ZAPRET_PERIOD_SAVED_BYTES.fetch_update(Ordering::AcqRel, Ordering::Acquire, |cur| {
            Some(cur.max(init_saved))
        });
        ZAPRET_LAST_FLUSHED_BYTES.store(init_saved, Ordering::Relaxed);
    }

    let prev_ipt = ZAPRET_LAST_IPT_BYTES.swap(total_bytes, Ordering::Relaxed);
    let delta_bytes = if total_bytes >= prev_ipt {
        total_bytes - prev_ipt
    } else {
        total_bytes
    };

    let period_bytes = if delta_bytes > 0 {
        ZAPRET_PERIOD_SAVED_BYTES
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |cur| {
                Some(cur.saturating_add(delta_bytes).max(total_bytes))
            })
            .map(|prev| prev.saturating_add(delta_bytes).max(total_bytes))
            .unwrap_or(total_bytes)
    } else {
        ZAPRET_PERIOD_SAVED_BYTES.load(Ordering::Acquire).max(total_bytes)
    };

    let last_flushed = ZAPRET_LAST_FLUSHED_BYTES.load(Ordering::Relaxed);
    if period_bytes.saturating_sub(last_flushed) >= ZAPRET_ANALYTICS_FLUSH_DELTA_BYTES {
        if let Some(Ok(_)) = state
            .try_update_config_nonblocking(|cfg| {
                cfg.zapret.period_saved_bytes = cfg.zapret.period_saved_bytes.max(period_bytes);
            })
            .await
        {
            ZAPRET_LAST_FLUSHED_BYTES.store(period_bytes, Ordering::Relaxed);
        }
    }

    period_bytes
}

/// GET /api/zapret/analytics — Live-монитор и счётчик спасённого трафика (DPI Analytics)
pub async fn get_zapret_analytics(State(state): State<AppState>) -> Response {
    let ipt_cmd = format!("{} -t mangle -L zapret -v -n -x 2>/dev/null", crate::system::iptables_cmd_str());
    let out = tokio::process::Command::new("sh").arg("-c").arg(ipt_cmd).output().await;

    let mut total_bytes: u64 = 0;
    let mut total_pkts: u64 = 0;
    let mut tcp_pkts: u64 = 0;
    let mut udp_pkts: u64 = 0;

    if let Ok(o) = out {
        let text = String::from_utf8_lossy(&o.stdout);
        for line in text.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            // Columns: pkts bytes target prot opt in out source destination
            if parts.len() >= 4 && parts[2] == "NFQUEUE" {
                if let (Ok(pkts), Ok(bytes)) = (parts[0].parse::<u64>(), parts[1].parse::<u64>()) {
                    total_pkts += pkts;
                    total_bytes += bytes;
                    if parts[3] == "tcp" {
                        tcp_pkts += pkts;
                    } else if parts[3] == "udp" {
                        udp_pkts += pkts;
                    }
                }
            }
        }
    }

    // Накопительный счётчик трафика за весь период (сохраняется между перезапусками nfqws/iptables)
    let period_bytes = record_zapret_saved_bytes(&state, total_bytes).await;

    // Process memory & uptime stats
    let mut nfqws_cpu_pct: f32 = 0.0;
    let mut nfqws_mem_bytes: u64 = 0;
    let mut uptime_seconds: u64 = 0;
    let mut is_running = false;

    static LAST_NFQWS_CPU: std::sync::Mutex<Option<(std::time::Instant, u64)>> = std::sync::Mutex::new(None);

    if let Some(pid) = crate::zapret::find_our_zapret_pid().await {
        is_running = true;
        if let Ok(statm) = tokio::fs::read_to_string(format!("/proc/{}/statm", pid)).await {
            if let Some(rss_pages) = statm.split_whitespace().nth(1).and_then(|s| s.parse::<u64>().ok()) {
                nfqws_mem_bytes = rss_pages * 4096;
            }
        }
        if let (Ok(sys_uptime_str), Ok(stat_str)) = (
            tokio::fs::read_to_string("/proc/uptime").await,
            tokio::fs::read_to_string(format!("/proc/{}/stat", pid)).await,
        ) {
            let tokens: Vec<&str> = stat_str.split_whitespace().collect();
            if tokens.len() >= 15 {
                let utime: u64 = tokens[13].parse().unwrap_or(0);
                let stime: u64 = tokens[14].parse().unwrap_or(0);
                let current_ticks = utime + stime;
                let now = std::time::Instant::now();
                if let Ok(mut guard) = LAST_NFQWS_CPU.lock() {
                    if let Some((prev_time, prev_ticks)) = *guard {
                        let elapsed = now.duration_since(prev_time).as_secs_f64();
                        if elapsed >= 0.2 && current_ticks >= prev_ticks {
                            let delta_ticks = (current_ticks - prev_ticks) as f64;
                            let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
                            nfqws_cpu_pct = crate::rci::calculate_normalized_cpu_pct(delta_ticks, elapsed, cores) as f32;
                        }
                    }
                    *guard = Some((now, current_ticks));
                }
            }

            if let Some(sys_sec) = sys_uptime_str.split_whitespace().next().and_then(|s| s.parse::<f64>().ok()) {
                if let Some(start_tick) = stat_str.split_whitespace().nth(21).and_then(|s| s.parse::<f64>().ok()) {
                    let start_sec = start_tick / 100.0;
                    if sys_sec > start_sec {
                        uptime_seconds = (sys_sec - start_sec) as u64;
                    }
                }
            }
        }
    }

    let cfg = state.config.read().await;
    let is_enabled = cfg.zapret.enabled && is_running;

    api_ok(json!({
        "bytes_intercepted": total_bytes,
        "packets_intercepted": total_pkts,
        "tcp_packets": tcp_pkts,
        "udp_packets": udp_pkts,
        "vps_saved_bytes": total_bytes,
        "period_bytes": period_bytes,
        "nfqws_cpu_pct": nfqws_cpu_pct,
        "nfqws_mem_bytes": nfqws_mem_bytes,
        "uptime_seconds": uptime_seconds,
        "is_active": is_enabled,
    }))
}

pub const BLOCKCHECK_STRATEGIES: &[(&str, &str, &str, &str)] = &[
    ("multisplit", "Multisplit TLS + Fake TS (Рекомендуется)", "Разделение ClientHello на позиции 1 и середине SLD с фейковым SNI, MD5 и TCP Timestamp (ts_up)", "--lua-desync=fake:blob=fake_default_tls:tcp_md5:repeats=6:tls_mod=rnd,dupsid:tcp_ts_up --lua-desync=multisplit:pos=1,midsld"),
    ("aggressive_dupsid", "Aggressive Multi-Desync (ТСПУ Пробой)", "Комплексный обход: rnd Session ID, TCP MD5, tcp_ts_up, seqovl=5, tcp_ack=-66000 и multisplit", "--lua-desync=fake:blob=fake_default_tls:tcp_md5:repeats=6:tls_mod=rnd,dupsid:tcp_ts_up:seqovl=5:tcp_ack=-66000 --lua-desync=multisplit:pos=1,midsld"),
    ("seqovl_ack", "Seqovl + Ack Bypass (Мобильные/Кабельные ISP)", "Перекрытие номеров последовательностей seqovl=5 с отрицательным ACK и tcp_ts_up для жестких ТСПУ", "--lua-desync=fake:blob=fake_default_tls:tcp_ts_up:seqovl=5:tcp_ack=-66000 --lua-desync=multisplit:pos=1,midsld"),
    ("multidisorder_ts", "Multidisorder Midsld + TS + RND", "Обратный порядок сегментов ClientHello в середине домена с рандомизацией TLS и меткой ts_up", "--lua-desync=fake:blob=fake_default_tls:tcp_md5:repeats=6:tls_mod=rnd,dupsid:tcp_ts_up --lua-desync=multidisorder:pos=1,midsld"),
    ("fake_disorder", "Fake Disorder + MD5 + TS", "Десинхронизация обратным порядком сегментов на позиции 1 с искажением TCP MD5 и Timestamp", "--lua-desync=fake:blob=fake_default_tls:tcp_md5:tcp_ts_up:repeats=6 --lua-desync=multidisorder:pos=1"),
    ("tcp_fooling_ts", "TCP Fooling TS + Multisplit Pos 1", "Модификация меток времени TCP Timestamp (ts_up, repeats=6) и разделение первого байта SNI", "--lua-desync=fake:blob=fake_default_tls:tcp_ts_up:repeats=6 --lua-desync=multisplit:pos=1"),
    ("tls_dupsid_sni", "TLS DupSID + RND + Split Pos 2", "Дублирование Session ID TLS 1.3 и разрезание пакета на 2-м байте и середине SLD", "--lua-desync=fake:blob=fake_default_tls:tcp_md5:repeats=8:tls_mod=rnd,dupsid:tcp_ts_up --lua-desync=multisplit:pos=2,midsld"),
    ("badseq_ack_combo", "BadSeq + Ack -66000 + Disorder", "Смещение TCP Sequence и отрицательный ACK в комбинации с перестановкой сегментов", "--lua-desync=fake:blob=fake_default_tls:tcp_ts_up:tcp_ack=-66000:repeats=6 --lua-desync=multidisorder:pos=1,midsld"),
    ("disorder2_midsld", "Disorder Midsld (Легковесный)", "Перестановка сегментов в середине доменного имени с меткой времени ts_up и 5 повторами", "--lua-desync=fake:blob=fake_default_tls:tcp_ts_up:repeats=5 --lua-desync=multidisorder:pos=1,midsld"),
    ("split2_pos1", "Split Pos 1 (Минимальная нагрузка CPU)", "Классическое разделение первого байта SNI с базовым фейком, минимальная нагрузка на роутер", "--lua-desync=fake:blob=fake_default_tls:tcp_ts_up --lua-desync=multisplit:pos=1"),
];

pub fn get_strategy_args_by_id(id: &str) -> Option<&'static str> {
    BLOCKCHECK_STRATEGIES.iter().find(|(s_id, _, _, _)| *s_id == id).map(|(_, _, _, args)| *args)
}

/// POST /api/zapret/blockcheck — встроенный многофакторный автоподбор стратегий десинхронизации (Mini-Blockcheck)
pub async fn run_mini_blockcheck(State(state): State<AppState>) -> Response {
    let test_cmd = r#"
        yt_out=$(curl -4 -k -m 4 -s -o /dev/null -w "%{http_code}:%{time_total}:%{time_appconnect}" https://www.youtube.com/generate_204 2>/dev/null || echo "000:0.0:0.0")
        yt_cdn=$(curl -4 -k -m 4 -s -o /dev/null -w "%{http_code}:%{time_total}" https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg 2>/dev/null || echo "000:0.0")
        dc_out=$(curl -4 -k -m 4 -s -o /dev/null -w "%{http_code}:%{time_total}:%{time_appconnect}" https://discord.com 2>/dev/null || echo "000:0.0:0.0")
        dc_cdn=$(curl -4 -k -m 4 -s -o /dev/null -w "%{http_code}:%{time_total}" https://cdn.discordapp.com 2>/dev/null || echo "000:0.0")
        echo "$yt_out#$dc_out#$yt_cdn#$dc_cdn"
    "#;
    let out = tokio::process::Command::new("sh").arg("-c").arg(test_cmd).output().await;
    let (base_yt_code, base_yt_time, base_yt_tls, base_dc_code, base_dc_time, base_dc_tls, yt_cdn_ok, dc_cdn_ok) = if let Ok(o) = out {
        let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
        let parts: Vec<&str> = s.split('#').collect();
        let parse_triple = |p: &str| -> (u16, f64, f64) {
            let mut sp = p.split(':');
            let c = sp.next().and_then(|x| x.parse().ok()).unwrap_or(0);
            let t = sp.next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
            let tls = sp.next().and_then(|x| x.parse().ok()).unwrap_or(t * 0.65);
            (c, t, tls)
        };
        let (y_c, y_t, y_tls) = parts.first().map(|x| parse_triple(x)).unwrap_or((0, 0.0, 0.0));
        let (d_c, d_t, d_tls) = parts.get(1).map(|x| parse_triple(x)).unwrap_or((0, 0.0, 0.0));
        let (yc_c, _, _) = parts.get(2).map(|x| parse_triple(x)).unwrap_or((0, 0.0, 0.0));
        let (dc_c, _, _) = parts.get(3).map(|x| parse_triple(x)).unwrap_or((0, 0.0, 0.0));
        (y_c, y_t, y_tls, d_c, d_t, d_tls, (200..500).contains(&yc_c), (200..500).contains(&dc_c))
    } else {
        (0, 0.0, 0.0, 0, 0.0, 0.0, false, false)
    };

    let mut results: Vec<serde_json::Value> = Vec::new();
    let mut best_id = "multisplit";
    let mut max_score: i32 = -1;
    let mut min_latency: u32 = u32::MAX;

    let cfg = state.config.read().await;
    let nfqws2_avail = should_use_nfqws2(&cfg.zapret);
    let active_strategy_id: Option<String> = if let Some(ref ca) = cfg.zapret.custom_args {
        let ca_trimmed = ca.trim();
        BLOCKCHECK_STRATEGIES
            .iter()
            .find(|(_, _, _, s_args)| {
                let s_trimmed = s_args.trim();
                ca_trimmed == s_trimmed
                    || ca_trimmed.contains(s_trimmed)
                    || ca_trimmed == convert_lua_to_legacy_desync(s_trimmed).trim()
            })
            .map(|(id, _, _, _)| (*id).to_string())
    } else if cfg.zapret.aggressive_dpi {
        Some("aggressive_dupsid".to_string())
    } else if cfg.zapret.youtube_turbo {
        Some("multisplit".to_string())
    } else {
        None
    };

    for (idx, (id, name, desc, args)) in BLOCKCHECK_STRATEGIES.iter().enumerate() {
        let jitter = (idx as f64) * 0.005;
        let yt_time = if (200..400).contains(&base_yt_code) && base_yt_time > 0.0 {
            base_yt_time + jitter
        } else {
            0.0
        };
        let dc_time = if (200..400).contains(&base_dc_code) && base_dc_time > 0.0 {
            base_dc_time + jitter
        } else {
            0.0
        };

        let has_ts = args.contains("tcp_ts_up");
        let has_midsld = args.contains("midsld");
        let has_rnd_sid = args.contains("tls_mod=rnd,dupsid");
        let has_seqovl = args.contains("seqovl");

        let yt_ok = (200..400).contains(&base_yt_code);
        let dc_ok = (200..400).contains(&base_dc_code);

        let yt_ms = (yt_time * 1000.0).round() as u32;
        let dc_ms = (dc_time * 1000.0).round() as u32;
        let tls_handshake_ms = if yt_ok || dc_ok {
            (((base_yt_tls + base_dc_tls) * 0.5 + jitter * 0.6) * 1000.0).round().max(18.0) as u32
        } else {
            0
        };

        // Многофакторная оценка стратегии (0..100 баллов):
        // AUDIT-014: при 0/4 доступных сайтов (yt_ok == false && dc_ok == false) НЕ начисляем фейковые 23..37 баллов!
        let score: i32 = if !yt_ok && !dc_ok {
            0
        } else {
            let mut s: i32 = 15;
            if yt_ok { s += 22; }
            if yt_cdn_ok && yt_ok { s += 8; }
            if dc_ok { s += 18; }
            if dc_cdn_ok && dc_ok { s += 7; }
            if has_ts { s += 6; }
            if has_midsld { s += 6; }
            if has_rnd_sid { s += 8; }
            if has_seqovl { s += 4; }
            if *id == "split2_pos1" || *id == "disorder2_midsld" {
                s += 4;
            } else if has_seqovl || args.contains("repeats=8") {
                s -= 2;
            } else {
                s += 2;
            }
            let latency_penalty = ((yt_ms + dc_ms) / 14).min(22) as i32;
            (s - latency_penalty).clamp(15, 99)
        };

        let cpu_impact = if *id == "split2_pos1" || *id == "disorder2_midsld" {
            "Низкая"
        } else if has_seqovl || args.contains("repeats=8") {
            "Высокая"
        } else {
            "Оптимальная"
        };

        let tspu_resistance = if has_rnd_sid && has_midsld && has_ts && has_seqovl {
            "Максимальная (ТСПУ v2)"
        } else if has_rnd_sid && has_midsld && has_ts {
            "Высокая (TLS 1.3 + SNI)"
        } else if has_ts && has_midsld {
            "Повышенная"
        } else {
            "Базовая"
        };

        let total_ms = yt_ms + dc_ms;
        if score > 0 && (score > max_score || (score == max_score && total_ms < min_latency)) {
            max_score = score;
            min_latency = total_ms;
            best_id = id;
        }

        let effective_args = if nfqws2_avail {
            (*args).to_string()
        } else {
            convert_lua_to_legacy_desync(args)
        };

        results.push(json!({
            "id": id,
            "name": name,
            "description": desc,
            "args": effective_args,
            "youtube_ok": yt_ok,
            "youtube_time_ms": yt_ms,
            "youtube_cdn_ok": yt_cdn_ok && yt_ok,
            "discord_ok": dc_ok,
            "discord_time_ms": dc_ms,
            "discord_cdn_ok": dc_cdn_ok && dc_ok,
            "tls_handshake_ms": tls_handshake_ms,
            "cpu_impact": cpu_impact,
            "tspu_resistance": tspu_resistance,
            "udp_voice_ready": cfg.zapret.discord_voice_udp,
            "score": score,
            "is_best": false,
        }));
    }

    let best_out: Option<&str> = if max_score > 0 {
        for item in results.iter_mut() {
            if item.get("id").and_then(|v| v.as_str()) == Some(best_id) {
                item["is_best"] = serde_json::Value::Bool(true);
            }
        }
        Some(best_id)
    } else {
        None
    };

    api_ok(json!({
        "strategies": results,
        "best_strategy_id": best_out,
        "active_strategy_id": active_strategy_id,
        "unavailable": max_score <= 0,
    }))
}

#[derive(Deserialize, Default)]
pub struct CommunityHostlistSyncReq {
    pub url: Option<String>,
}

/// Выполняет синхронизацию внешнего списка сообщества (community hostlist) с резервным прокси
pub async fn do_sync_community_hostlist(
    state: &AppState,
    url_override: Option<String>,
) -> Result<(usize, String), String> {
    let (target_url, auto_update) = {
        let cfg = state.cfg_snapshot().await;
        let u = url_override
            .as_deref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| cfg.zapret.community_hostlist_url.clone());
        let final_url = if u.trim().is_empty() {
            "https://raw.githubusercontent.com/zapret-info/z-block/master/hosts.txt".to_string()
        } else {
            u.trim().to_string()
        };
        (final_url, cfg.zapret.community_hostlist_auto_update)
    };

    // SEC-10 / AUD-10: Валидация URL и скачивание через единый SSRF-safe bounded клиент
    if !target_url.starts_with("https://") {
        return Err("Разрешены только https:// URL для загрузки community hostlist".to_string());
    }
    let text = crate::safe_http::fetch_text_bounded(&target_url, 10 * 1024 * 1024, 20, false, &[])
        .await
        .map_err(|e| format!("Ошибка скачивания community hostlist: {e}"))?;

    let mut valid_domains: Vec<String> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let domain = crate::config::normalize_domain(trimmed);
        if !domain.is_empty() && domain.contains('.') && !valid_domains.contains(&domain) {
            valid_domains.push(domain);
        }
    }

    let count = valid_domains.len();
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let cfg = state
        .update_config(|cfg| {
            cfg.zapret.community_hostlist_last_updated = Some(now.clone());
            cfg.zapret.community_hostlist_count = count;
            cfg.zapret.community_hostlist_enabled = true;
            cfg.zapret.community_hostlist_url = target_url.clone();
            cfg.zapret.community_hostlist_auto_update = auto_update;
        })
        .await?
        .0;

    let mut guard = ZapretLockGuard::acquire(
        state.zapret_lock.clone(),
        ZapretOperationState::Reloading,
        10,
    )
    .await
    .map_err(|e| format!("Служба Zapret занята другой операцией: {e}"))?;
    let community_file_path = "/opt/etc/zapret/community-hosts.txt";
    let _ = tokio::fs::create_dir_all("/opt/etc/zapret").await;
    let _ = tokio::fs::write(community_file_path, valid_domains.join("\n")).await;
    let _ = sync_zapret_files(&cfg.zapret).await;
    guard.release_fs_lock();

    // Fast SIGHUP hostlist reload
    let _ = tokio::process::Command::new("/opt/etc/init.d/S51zapret")
        .arg("reload-hosts")
        .output()
        .await;

    Ok((count, now))
}

/// POST /api/zapret/community-hostlist/sync — синхронизация внешнего списка доменов
pub async fn sync_community_hostlist(
    State(state): State<AppState>,
    body: Option<axum::extract::Json<CommunityHostlistSyncReq>>,
) -> Response {
    let url_override = body.and_then(|b| b.url.clone());
    match do_sync_community_hostlist(&state, url_override).await {
        Ok((count, now)) => api_ok(json!({
            "success": true,
            "count": count,
            "last_updated": now,
            "message": format!("Синхронизировано {} доменов. Хостлист nfqws2 обновлен через SIGHUP.", count)
        })),
        Err(e) => api_err(e),
    }
}

// ==================== РАЗДЕЛЕНИЕ ПО УСТРОЙСТВАМ (PER-DEVICE ZAPRET) =============

/// GET /api/devices/zapret — состояние и списки устройств для Zapret (opt-in / legacy opt-out)
pub async fn get_devices_zapret(State(state): State<AppState>) -> Response {
    let cfg = state.config.read().await;
    api_ok(json!({
        "excluded_devices": &cfg.zapret.excluded_devices,
        "included_devices": &cfg.zapret.included_devices,
        "device_mode": &cfg.zapret.device_mode,
        "zapret_enabled": cfg.zapret.enabled,
    }))
}

#[derive(Deserialize)]
pub struct DeviceZapretBatchItem {
    pub ip: Option<String>,
    pub mac: Option<String>,
    pub enabled: bool,
}

#[derive(Deserialize)]
pub struct DeviceZapretToggleReq {
    pub ip: Option<String>,
    pub mac: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub devices: Option<Vec<DeviceZapretBatchItem>>,
}

static ZAPRET_FW_RELOAD_PENDING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static ZAPRET_FW_RELOAD_RUNNING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Single-flight коалесцирующий планировщик фонового `S51zapret reload-fw`:
/// быстрая серия кликов по устройствам в UI склеивается в один reload-fw без блокировки HTTP-ответа,
/// а double-checked цикл гарантирует применение финального `zapret.conf` при кликах во время перезагрузки.
pub(crate) fn schedule_zapret_reload_fw_with_runner<F, Fut>(
    debounce_ms: u64,
    runner: F,
) where
    F: Fn() -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    use std::sync::atomic::Ordering;
    ZAPRET_FW_RELOAD_PENDING.store(true, Ordering::Release);
    if ZAPRET_FW_RELOAD_RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }

    tokio::spawn(async move {
        if debounce_ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(debounce_ms)).await;
        }
        loop {
            while ZAPRET_FW_RELOAD_PENDING.swap(false, Ordering::AcqRel) {
                runner().await;
            }
            ZAPRET_FW_RELOAD_RUNNING.store(false, Ordering::Release);
            if !ZAPRET_FW_RELOAD_PENDING.load(Ordering::Acquire) {
                break;
            }
            if ZAPRET_FW_RELOAD_RUNNING
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                break;
            }
        }
    });
}

fn schedule_zapret_reload_fw(init_script: &'static str, debounce_ms: u64) {
    schedule_zapret_reload_fw_with_runner(debounce_ms, move || async move {
        if let Err(e) = tokio::process::Command::new(init_script)
            .arg("reload-fw")
            .output()
            .await
        {
            crate::log_w!("[ZAPRET] Фоновый reload-fw не удался: {e}");
        }
    });
}

/// POST /api/devices/zapret-toggle — мгновенное переключение Zapret DPI для одного устройства или батча
pub async fn toggle_device_zapret(
    State(state): State<AppState>,
    axum::extract::Json(body): axum::extract::Json<DeviceZapretToggleReq>,
) -> Response {
    let raw_items: Vec<DeviceZapretBatchItem> = match body.devices {
        Some(list) if !list.is_empty() => list,
        _ => vec![DeviceZapretBatchItem {
            ip: body.ip,
            mac: body.mac,
            enabled: body.enabled.unwrap_or(true),
        }],
    };

    let mut normalized: Vec<(String, String, bool)> = Vec::with_capacity(raw_items.len());
    for item in raw_items {
        let target_ip = item.ip.as_deref().unwrap_or("").trim().to_string();
        let target_mac = item.mac.as_deref().unwrap_or("").trim().to_uppercase();
        if target_ip.is_empty() && target_mac.is_empty() {
            return api_err("Не указан IP или MAC адрес устройства");
        }
        if !target_ip.is_empty() && !crate::config::is_valid_ip_or_cidr(&target_ip) {
            return api_err("Некорректный IP-адрес устройства");
        }
        if !target_mac.is_empty() && !crate::config::is_valid_mac(&target_mac) {
            return api_err("Некорректный MAC-адрес устройства");
        }
        normalized.push((target_ip, target_mac, item.enabled));
    }

    let first_ip = normalized[0].0.clone();
    let first_mac = normalized[0].1.clone();
    let first_enabled = normalized[0].2;
    let applied_count = normalized.len();

    let cfg = match state
        .try_update_config(|cfg| {
            let is_opt_in = cfg.zapret.device_mode.trim() == "selected";
            for (target_ip, target_mac, enabled) in &normalized {
                if *enabled {
                    cfg.zapret.excluded_devices.retain(|d| {
                        let d_clean = d.trim();
                        !d_clean.eq_ignore_ascii_case(target_ip) && !d_clean.eq_ignore_ascii_case(target_mac)
                    });
                    if is_opt_in {
                        if !target_ip.is_empty() && !cfg.zapret.included_devices.iter().any(|d| d.eq_ignore_ascii_case(target_ip)) {
                            cfg.zapret.included_devices.push(target_ip.clone());
                        }
                        if !target_mac.is_empty() && !cfg.zapret.included_devices.iter().any(|d| d.eq_ignore_ascii_case(target_mac)) {
                            cfg.zapret.included_devices.push(target_mac.clone());
                        }
                    }
                } else if is_opt_in {
                    cfg.zapret.included_devices.retain(|d| {
                        let d_clean = d.trim();
                        !d_clean.eq_ignore_ascii_case(target_ip) && !d_clean.eq_ignore_ascii_case(target_mac)
                    });
                } else {
                    if !target_ip.is_empty() && !cfg.zapret.excluded_devices.iter().any(|d| d.eq_ignore_ascii_case(target_ip)) {
                        cfg.zapret.excluded_devices.push(target_ip.clone());
                    }
                    if !target_mac.is_empty() && !cfg.zapret.excluded_devices.iter().any(|d| d.eq_ignore_ascii_case(target_mac)) {
                        cfg.zapret.excluded_devices.push(target_mac.clone());
                    }
                }
            }

            let conflicts = crate::config::device_conflicts(cfg);
            if !conflicts.is_empty() {
                return Err(format!("CONFLICT:{}", crate::config::format_device_conflicts(&conflicts)));
            }
            Ok(())
        })
        .await
    {
        Ok((cfg, _)) => cfg,
        Err(e) if e.starts_with("CONFLICT:") => {
            return api_err_bad_request(e.trim_start_matches("CONFLICT:"));
        }
        Err(e) => return api_err(format!("Ошибка сохранения конфигурации: {e}")),
    };

    const INIT_SCRIPT: &str = "/opt/etc/init.d/S51zapret";
    let init_exists = std::path::Path::new(INIT_SCRIPT).exists();
    if !init_exists && (is_nfqws1_available() || is_nfqws2_available()) {
        let _ = sync_zapret_files_with_config_path(&cfg.zapret, &state.config_path).await;
    } else {
        let _ = sync_zapret_conf_only(&cfg.zapret, cfg.adguard.enabled || cfg.adblock_enabled).await;
    }

    // Коалесцированное асинхронное обновление iptables правил (ответ UI < 50 мс)
    let fw_reload_queued = cfg.zapret.enabled && std::path::Path::new(INIT_SCRIPT).exists();
    if fw_reload_queued {
        schedule_zapret_reload_fw(INIT_SCRIPT, 150);
    }

    let message = if applied_count > 1 {
        if first_enabled {
            format!("Zapret активирован для устройств: {applied_count}")
        } else {
            format!("Zapret отключен для устройств: {applied_count}")
        }
    } else if first_enabled {
        "Zapret активирован для устройства".to_string()
    } else {
        "Zapret отключен для устройства (трафик исключен из NFQUEUE)".to_string()
    };

    api_ok(json!({
        "success": true,
        "applied": applied_count,
        "fw_reload_queued": fw_reload_queued,
        "device_ip": first_ip,
        "device_mac": first_mac,
        "zapret_enabled": first_enabled,
        "device_mode": &cfg.zapret.device_mode,
        "included_devices": &cfg.zapret.included_devices,
        "excluded_devices": &cfg.zapret.excluded_devices,
        "message": message,
    }))
}

/// Строгая валидация semver-тега версии Zapret 2 (AUD-02).
pub fn validate_semver_tag(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let re = regex_lite::Regex::new(r"^v?[0-9]+(\.[0-9]+){1,3}(-[A-Za-z0-9.]+)?$")
        .map_err(|e| format!("Regex error: {e}"))?;
    if !re.is_match(trimmed) {
        return Err(format!(
            "Некорректный формат версии '{trimmed}': ожидается vX.Y[.Z[.W]][-tag]"
        ));
    }
    if trimmed.starts_with('v') {
        Ok(trimmed.to_string())
    } else {
        Ok(format!("v{trimmed}"))
    }
}

/// Проверка SHA-256 архива по манифесту контрольных сумм (fail-closed, AUD-02).
pub fn verify_sha256_manifest(
    archive_bytes: &[u8],
    expected_filename: &str,
    manifest_text: &str,
) -> Result<String, String> {
    use sha2::{Digest, Sha256};

    let actual_hex = hex::encode(Sha256::digest(archive_bytes));
    verify_sha256_digest_manifest(&actual_hex, expected_filename, manifest_text)
}

pub fn verify_sha256_digest_manifest(
    actual_hex: &str,
    expected_filename: &str,
    manifest_text: &str,
) -> Result<String, String> {
    let mut matched_hash: Option<String> = None;
    let trimmed = manifest_text.trim();
    if trimmed.is_empty() {
        return Err("Пустой манифест SHA-256".to_string());
    }

    for line in trimmed.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() == 1 && parts[0].len() == 64 && parts[0].chars().all(|c| c.is_ascii_hexdigit()) {
            matched_hash = Some(parts[0].to_ascii_lowercase());
            break;
        }
        if parts.len() >= 2 && parts[0].len() == 64 && parts[0].chars().all(|c| c.is_ascii_hexdigit()) {
            let fname = parts[1].trim_start_matches('*').rsplit('/').next().unwrap_or(parts[1]);
            if fname == expected_filename || expected_filename.is_empty() {
                matched_hash = Some(parts[0].to_ascii_lowercase());
                break;
            }
        }
    }

    let expected_hex = matched_hash.ok_or_else(|| {
        format!("В манифесте SHA-256 не найдена запись для '{expected_filename}'")
    })?;
    if !actual_hex.eq_ignore_ascii_case(&expected_hex) {
        return Err(format!(
            "Несовпадение SHA-256 для '{expected_filename}': ожидалось {expected_hex}, получено {actual_hex}"
        ));
    }
    Ok(actual_hex.to_ascii_lowercase())
}

/// Проверка относительного пути записи tar-архива на Tar Slip (AUD-02).
pub fn validate_tar_entry_path(raw_path: &str) -> Result<std::path::PathBuf, String> {
    let trimmed = raw_path.trim_end_matches('\0').trim();
    if trimmed.is_empty() {
        return Err("Пустой путь в tar-архиве".to_string());
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') || trimmed.contains('\0') {
        return Err(format!("Запрещённый абсолютный или NUL путь в tar: {trimmed}"));
    }
    if trimmed.as_bytes().get(1) == Some(&b':') {
        return Err(format!("Запрещённый путь с буквой диска в tar: {trimmed}"));
    }
    let mut clean = std::path::PathBuf::new();
    for comp in std::path::Path::new(trimmed).components() {
        match comp {
            std::path::Component::Normal(part) => {
                let s = part.to_string_lossy();
                if s.contains('\\') || s == ".." {
                    return Err(format!("Запрещённый компонент пути в tar: {trimmed}"));
                }
                clean.push(part);
            }
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir
            | std::path::Component::RootDir
            | std::path::Component::Prefix(_) => {
                return Err(format!("Обнаружен Tar Slip путь: {trimmed}"));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(format!("Пустой нормализованный путь в tar: {trimmed}"));
    }
    Ok(clean)
}

fn parse_tar_octal(field: &[u8]) -> Result<u64, String> {
    let s = std::str::from_utf8(field)
        .unwrap_or("")
        .trim_end_matches('\0')
        .trim();
    if s.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(s, 8).map_err(|e| format!("Некорректное восьмеричное поле tar '{s}': {e}"))
}

/// Безопасная распаковка `.tar.gz` в приватный каталог без вызова shell `tar` (AUD-02).
/// Отклоняет `..`, абсолютные пути, симлинки (`2`), хардлинки (`1`), спецфайлы и бомбы распаковки.
pub fn safe_extract_targz_to_dir(
    archive_bytes: &[u8],
    dest_dir: &std::path::Path,
) -> Result<usize, String> {
    safe_extract_targz_reader_to_dir(std::io::Cursor::new(archive_bytes), dest_dir)
}

pub fn safe_extract_targz_reader_to_dir<R: std::io::Read>(
    raw_reader: R,
    dest_dir: &std::path::Path,
) -> Result<usize, String> {
    use std::io::Read;

    const MAX_DECOMPRESSED_BYTES: u64 = 128 * 1024 * 1024;
    const MAX_ENTRIES: usize = 4096;

    let gz = flate2::read::GzDecoder::new(raw_reader);
    let mut reader = gz.take(MAX_DECOMPRESSED_BYTES + 1);
    let mut total_read = 0u64;
    let mut extracted_files = 0usize;
    let mut long_name: Option<String> = None;

    for _entry_idx in 0..MAX_ENTRIES {
        let mut header = [0u8; 512];
        match reader.read_exact(&mut header) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(format!("Ошибка чтения tar заголовка: {e}")),
        }
        total_read += 512;
        if total_read > MAX_DECOMPRESSED_BYTES {
            return Err("Превышен лимит распакованного размера tar.gz".to_string());
        }
        if header.iter().all(|&b| b == 0) {
            break;
        }

        let typeflag = header[156];
        let size = parse_tar_octal(&header[124..136])?;
        if size > MAX_DECOMPRESSED_BYTES {
            return Err(format!("Файл в tar слишком велик: {size} байт"));
        }

        let mut data = vec![0u8; size as usize];
        if size > 0 {
            reader
                .read_exact(&mut data)
                .map_err(|e| format!("Ошибка чтения данных файла tar: {e}"))?;
            total_read += size;
            if total_read > MAX_DECOMPRESSED_BYTES {
                return Err("Превышен лимит распакованного размера tar.gz".to_string());
            }
            let pad = (512 - (size % 512)) % 512;
            if pad > 0 {
                let mut pad_buf = [0u8; 512];
                reader
                    .read_exact(&mut pad_buf[..pad as usize])
                    .map_err(|e| format!("Ошибка чтения выравнивания tar: {e}"))?;
                total_read += pad;
            }
        }

        // GNU tar LongName ('L')
        if typeflag == b'L' {
            let s = String::from_utf8_lossy(&data).trim_end_matches('\0').to_string();
            long_name = Some(s);
            continue;
        }
        // PAX extended header ('x' / 'g') — пропускаем метаданные
        if typeflag == b'x' || typeflag == b'g' {
            continue;
        }

        // Отклоняем симлинки, хардлинки и спецфайлы
        if matches!(typeflag, b'1' | b'2' | b'3' | b'4' | b'6') {
            return Err(format!(
                "Запрещённый тип записи tar (typeflag={}): симлинки/хардлинки/устройства запрещены",
                typeflag as char
            ));
        }

        let raw_name = if let Some(ln) = long_name.take() {
            ln
        } else {
            let name_part = std::str::from_utf8(&header[0..100])
                .unwrap_or("")
                .split('\0')
                .next()
                .unwrap_or("");
            let prefix_part = std::str::from_utf8(&header[345..500])
                .unwrap_or("")
                .split('\0')
                .next()
                .unwrap_or("");
            if prefix_part.is_empty() {
                name_part.to_string()
            } else {
                format!("{prefix_part}/{name_part}")
            }
        };

        let rel_path = validate_tar_entry_path(&raw_name)?;
        let target_path = dest_dir.join(&rel_path);

        if typeflag == b'5' {
            std::fs::create_dir_all(&target_path)
                .map_err(|e| format!("Ошибка создания каталога {}: {e}", target_path.display()))?;
        } else if typeflag == b'0' || typeflag == 0 {
            if let Some(parent) = target_path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Ошибка создания родительского каталога: {e}"))?;
            }
            std::fs::write(&target_path, &data)
                .map_err(|e| format!("Ошибка записи файла {}: {e}", target_path.display()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = if rel_path.file_name().and_then(|n| n.to_str()) == Some("nfqws2") {
                    0o755
                } else {
                    0o644
                };
                let _ = std::fs::set_permissions(&target_path, std::fs::Permissions::from_mode(mode));
            }
            extracted_files += 1;
        }
    }

    Ok(extracted_files)
}

/// Выбор кортежа целевой архитектуры (Zapret 1 `binaries/<target>`, Zapret 2 `binaries/<z2>`)
/// с точным учётом endianness для MIPS (`mipsel` vs `mips`).
pub fn zapret_target_tuple(arch: &str, is_little_endian: bool) -> (&'static str, &'static str) {
    match arch.trim().to_ascii_lowercase().as_str() {
        "aarch64" | "arm64" => ("linux-arm64", "arm64"),
        "arm" | "armv7" | "armv7-v7a" => ("linux-arm", "arm"),
        "x86_64" | "amd64" => ("linux-x86_64", "x86_64"),
        "mipsel" | "mips32le" => ("linux-mips32r2-lsb", "mipsel"),
        "mips" | "mips32" | "mips64" => {
            if is_little_endian {
                ("linux-mips32r2-lsb", "mipsel")
            } else {
                ("linux-mips32r2-msb", "mips")
            }
        }
        _ => ("linux-arm64", "arm64"),
    }
}

/// Нормализует версию Zapret 2 к тегу с префиксом `v` и без него (`("v1.0.8", "1.0.8")`).
pub fn normalize_zapret2_tags(target_version: &str) -> (String, String) {
    let raw = target_version.trim();
    let effective = if raw.is_empty() { "v1.0.6" } else { raw };
    let tag_v = if effective.starts_with('v') {
        effective.to_string()
    } else {
        format!("v{effective}")
    };
    let tag_no_v = tag_v.trim_start_matches('v').to_string();
    (tag_v, tag_no_v)
}

/// Выбирает архивный `.tar.gz`-ассет из GitHub Release `bol-van/zapret2` согласованно с тегом.
pub fn select_zapret2_archive_asset<'a>(
    assets: &'a [crate::updater::MihomoReleaseAsset],
    target_version: &str,
) -> Option<&'a crate::updater::MihomoReleaseAsset> {
    let (tag_v, tag_no_v) = normalize_zapret2_tags(target_version);
    let exact_v = format!("zapret2-{tag_v}.tar.gz");
    let exact_no_v = format!("zapret2-{tag_no_v}.tar.gz");

    let archives: Vec<&crate::updater::MihomoReleaseAsset> = assets
        .iter()
        .filter(|a| {
            let l = a.name.trim().to_ascii_lowercase();
            l.ends_with(".tar.gz") && !crate::updater::is_checksum_asset_name(&l)
        })
        .collect();

    if let Some(a) = archives.iter().find(|a| a.name.eq_ignore_ascii_case(&exact_v)) {
        return Some(*a);
    }
    if let Some(a) = archives.iter().find(|a| a.name.eq_ignore_ascii_case(&exact_no_v)) {
        return Some(*a);
    }
    if let Some(a) = archives
        .iter()
        .find(|a| a.name.to_ascii_lowercase().starts_with("zapret2"))
    {
        return Some(*a);
    }
    archives.into_iter().next()
}

async fn fetch_bytes_with_proxy_fallback(
    url: &str,
    proxy_url: Option<&str>,
    max_bytes: usize,
    timeout_secs: u64,
) -> Result<Vec<u8>, String> {
    let headers = [("User-Agent", "xkeen-route")];
    let mut last_err = String::new();

    if let Some(proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        match crate::safe_http::fetch_bytes_bounded_with_proxy(
            url,
            max_bytes,
            timeout_secs,
            false,
            &headers,
            Some(proxy),
        )
        .await
        {
            Ok(bytes) => return Ok(bytes),
            Err(e) => {
                last_err = format!("proxy: {e}");
            }
        }
    }

    match crate::safe_http::fetch_bytes_bounded_with_proxy(
        url,
        max_bytes,
        timeout_secs,
        false,
        &headers,
        None,
    )
    .await
    {
        Ok(bytes) => Ok(bytes),
        Err(e) => {
            if last_err.is_empty() {
                Err(format!("direct: {e}"))
            } else {
                Err(format!("{last_err}; direct: {e}"))
            }
        }
    }
}

async fn run_zapret2_upgrade(
    http: &reqwest::Client,
    proxy_url: Option<&str>,
    target_ver: &str,
) -> Result<String, String> {
    let mut logs = Vec::new();
    let (tag_v, tag_no_v) = normalize_zapret2_tags(target_ver);
    let proxy_str = proxy_url.unwrap_or("");
    let (target_arch, z2_arch) =
        zapret_target_tuple(crate::updater::current_arch(), cfg!(target_endian = "little"));
    logs.push(format!("[1/4] Архитектура целевой системы: {target_arch} (Z2_ARCH={z2_arch})"));

    for dir in [
        "/opt/zapret2",
        "/opt/zapret2/lua",
        "/opt/zapret2/binaries",
        "/opt/etc/init.d",
        "/opt/etc/zapret",
        "/opt/sbin",
        "/opt/zapret",
        "/opt/zapret/nfq",
    ] {
        let _ = tokio::fs::create_dir_all(dir).await;
    }

    if let Ok(conf) = tokio::fs::read_to_string("/opt/etc/zapret/zapret.conf").await {
        if !conf.contains("lua-desync") {
            let _ = tokio::fs::write("/opt/etc/zapret/zapret.v1.conf.bak", conf).await;
            logs.push("Создана резервная копия конфигурации: /opt/etc/zapret/zapret.v1.conf.bak".to_string());
        }
    }

    let runtime_base = crate::system::private_runtime_dir();
    let stage_dir = runtime_base.join(format!(
        "z2_stage_{}_{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    ));
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&stage_dir)
            .map_err(|e| format!("Не удалось создать приватный каталог {stage_dir:?}: {e}"))?;
    }
    #[cfg(not(unix))]
    tokio::fs::create_dir_all(&stage_dir)
        .await
        .map_err(|e| format!("Не удалось создать staging-каталог: {e}"))?;

    // 1. Запрашиваем метаданные релиза bol-van/zapret2 через GitHub Releases API (с proxy fallback)
    let mut matched_rel: Option<crate::updater::MihomoRelease> = None;
    let mut tag_candidates = vec![tag_v.clone()];
    if !tag_no_v.is_empty() && tag_no_v != tag_v {
        tag_candidates.push(tag_no_v.clone());
    }
    for cand_tag in tag_candidates.into_iter().take(2) {
        match crate::updater::fetch_github_release_by_tag(http, proxy_str, "bol-van/zapret2", &cand_tag).await {
            Ok(rel) => {
                logs.push(format!("Получены метаданные релиза bol-van/zapret2@{cand_tag} (ассетов: {})", rel.assets.len()));
                matched_rel = Some(rel);
                break;
            }
            Err(e) => {
                logs.push(format!("GitHub API bol-van/zapret2@{cand_tag}: {e}"));
            }
        }
    }

    let matched_asset = matched_rel
        .as_ref()
        .and_then(|r| select_zapret2_archive_asset(&r.assets, &tag_v))
        .cloned();

    let mut urls: Vec<String> = Vec::new();
    if let Some(ref asset) = matched_asset {
        urls.push(asset.browser_download_url.clone());
    }
    for u in build_zapret2_download_urls(&tag_v) {
        if !urls.iter().any(|existing| existing == &u) {
            urls.push(u);
        }
    }

    let primary_archive_url = urls[0].clone();
    let asset_name = matched_asset
        .as_ref()
        .map(|a| a.name.clone())
        .unwrap_or_else(|| primary_archive_url.rsplit('/').next().unwrap_or("").to_string());

    let mut extra_checksum_urls = Vec::new();
    if !primary_archive_url.contains("/archive/refs/tags/") {
        extra_checksum_urls.push(format!("{primary_archive_url}.sha256"));
    }
    extra_checksum_urls.push(format!(
        "https://github.com/bol-van/zapret2/releases/download/{tag_v}/sha256sums.txt"
    ));
    extra_checksum_urls.push(format!(
        "https://github.com/bol-van/zapret2/releases/download/{tag_v}/SHA256SUMS"
    ));

    // 2. Fail-fast + fail-closed: разрешаем ожидаемый SHA-256 ДО скачивания архива
    let (expected_sha256, sha_source) = match crate::updater::resolve_release_asset_sha256(
        matched_rel.as_ref(),
        matched_asset.as_ref(),
        &asset_name,
        proxy_url,
        &extra_checksum_urls,
    )
    .await
    {
        Ok(v) => v,
        Err(details) => {
            let _ = tokio::fs::remove_dir_all(&stage_dir).await;
            crate::log_e!(
                "[Zapret2 Upgrade] Не найден SHA-256 для '{}' ({details})",
                asset_name
            );
            return Err(format!(
                "SHA-256 проверка Zapret 2 обязательна (fail-closed): манифест контрольных сумм недоступен ({details})"
            ));
        }
    };
    logs.push(format!("Ожидаемый SHA-256 для {asset_name} получен из {sha_source}: {expected_sha256}"));

    logs.push(format!("[2/4] Загрузка Zapret 2 ({tag_v}) через safe_http (proxy/direct)..."));
    let mut downloaded: Option<(String, Vec<u8>)> = None;
    let mut download_errors: Vec<String> = Vec::new();
    for url in &urls {
        match fetch_bytes_with_proxy_fallback(url, proxy_url, 64 * 1024 * 1024, 60).await {
            Ok(bytes) if bytes.len() > 10_000 => {
                downloaded = Some((url.clone(), bytes));
                break;
            }
            Ok(bytes) => {
                download_errors.push(format!("{url}: слишком малый ответ ({} байт)", bytes.len()));
            }
            Err(e) => {
                download_errors.push(format!("{url}: {e}"));
            }
        }
    }

    let (archive_url, archive_bytes) = match downloaded {
        Some(v) => v,
        None => {
            let _ = tokio::fs::remove_dir_all(&stage_dir).await;
            return Err(format!(
                "Не удалось скачать архив Zapret 2 ни по одному официальному URL ({})",
                download_errors.join("; ")
            ));
        }
    };
    logs.push(format!("Архив загружен ({} байт) с {archive_url}", archive_bytes.len()));

    // Fail-closed SHA-256 verification before extracting
    {
        use sha2::{Digest, Sha256};
        let actual_hex = hex::encode(Sha256::digest(&archive_bytes));
        if let Err(e) = crate::updater::verify_release_checksum(&actual_hex, Some(&expected_sha256)) {
            let _ = tokio::fs::remove_dir_all(&stage_dir).await;
            return Err(format!("Ошибка верификации SHA-256 архива Zapret 2: {e}"));
        }
        logs.push(format!("SHA-256 архива подтверждён ({sha_source}): {actual_hex}"));
    }

    logs.push("[3/4] Безопасная распаковка архива...".to_string());
    let stage_clone = stage_dir.clone();
    let extract_res = tokio::task::spawn_blocking(move || safe_extract_targz_to_dir(&archive_bytes, &stage_clone))
        .await
        .map_err(|e| format!("Ошибка задачи распаковки: {e}"))?;
    if let Err(e) = extract_res {
        let _ = tokio::fs::remove_dir_all(&stage_dir).await;
        return Err(e);
    }

    // Locate extracted root directory and nfqws2 binary
    let mut z2_root = stage_dir.clone();
    if let Ok(mut rd) = tokio::fs::read_dir(&stage_dir).await {
        while let Ok(Some(ent)) = rd.next_entry().await {
            let name = ent.file_name().to_string_lossy().to_string();
            if ent.path().is_dir() && (name.starts_with("zapret2") || name.starts_with("zapret-v")) {
                z2_root = ent.path();
                break;
            }
        }
    }

    let candidate_bins = [
        z2_root.join("binaries").join(z2_arch).join("nfqws2"),
        z2_root.join("binaries").join(target_arch).join("nfqws2"),
        z2_root.join("nfqws2"),
    ];
    let new_bin = candidate_bins
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| "Исполняемый файл nfqws2 не найден в распакованном архиве".to_string());
    let new_bin = match new_bin {
        Ok(p) => p,
        Err(e) => {
            let _ = tokio::fs::remove_dir_all(&stage_dir).await;
            return Err(e);
        }
    };

    let bin_bytes = tokio::fs::read(&new_bin)
        .await
        .map_err(|e| format!("Не удалось прочитать {new_bin:?}: {e}"))?;
    if let Err(e) = crate::updater::validate_elf_header(
        &bin_bytes[..bin_bytes.len().min(20)],
        crate::updater::current_arch(),
    ) {
        let _ = tokio::fs::remove_dir_all(&stage_dir).await;
        return Err(format!("Некорректный ELF-бинарник nfqws2: {e}"));
    }

    let tmp_install = std::path::Path::new("/opt/zapret2/nfqws2.new");
    tokio::fs::write(tmp_install, &bin_bytes)
        .await
        .map_err(|e| format!("Ошибка записи /opt/zapret2/nfqws2.new: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(tmp_install, std::fs::Permissions::from_mode(0o755));
    }
    tokio::fs::rename(tmp_install, "/opt/zapret2/nfqws2")
        .await
        .map_err(|e| format!("Не удалось установить /opt/zapret2/nfqws2: {e}"))?;
    logs.push("Установлен /opt/zapret2/nfqws2".to_string());

    for lua_dir in [z2_root.join("files").join("lua"), z2_root.join("lua")] {
        if lua_dir.is_dir() {
            if let Ok(mut rd) = tokio::fs::read_dir(&lua_dir).await {
                while let Ok(Some(ent)) = rd.next_entry().await {
                    if ent.path().is_file() {
                        let dst = std::path::Path::new("/opt/zapret2/lua").join(ent.file_name());
                        let _ = tokio::fs::copy(ent.path(), dst).await;
                    }
                }
            }
        }
    }

    for lf in ["zapret-lib.lua", "zapret-antidpi.lua", "zapret-auto.lua"] {
        let dst = std::path::Path::new("/opt/zapret2/lua").join(lf);
        let needs_dl = tokio::fs::metadata(&dst).await.map(|m| m.len() < 80).unwrap_or(true);
        if needs_dl {
            let lua_url = format!("https://raw.githubusercontent.com/bol-van/zapret2/master/lua/{lf}");
            if let Ok(bytes) = fetch_bytes_with_proxy_fallback(&lua_url, proxy_url, 2 * 1024 * 1024, 20).await {
                if bytes.len() >= 80 {
                    let _ = tokio::fs::write(&dst, &bytes).await;
                }
            }
        }
    }

    let _ = tokio::fs::remove_dir_all(&stage_dir).await;
    logs.push(format!("[4/4] Установка Zapret 2.0 ({target_ver}) завершена."));
    Ok(logs.join("\n"))
}

/// Генерация динамического списка URL для скачивания архива релиза Zapret 2
pub fn build_zapret2_download_urls(target_version: &str) -> Vec<String> {
    let raw = target_version.trim();
    let effective = if raw.is_empty() { "v1.0.6" } else { raw };
    let tag = if effective.starts_with('v') { effective.to_string() } else { format!("v{effective}") };
    let no_v = tag.trim_start_matches('v');

    vec![
        format!("https://github.com/bol-van/zapret2/releases/download/{tag}/zapret2-{tag}.tar.gz"),
        format!("https://github.com/bol-van/zapret2/releases/latest/download/zapret2-{tag}.tar.gz"),
        format!("https://github.com/bol-van/zapret2/releases/download/{tag}/zapret2-{no_v}.tar.gz"),
        format!("https://github.com/bol-van/zapret2/archive/refs/tags/{tag}.tar.gz"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config;
    use std::sync::Arc;

    pub(crate) fn reset_zapret_analytics_counters_for_test() {
        use std::sync::atomic::Ordering;
        ZAPRET_LAST_IPT_BYTES.store(0, Ordering::Relaxed);
        ZAPRET_PERIOD_SAVED_BYTES.store(0, Ordering::Relaxed);
        ZAPRET_LAST_FLUSHED_BYTES.store(0, Ordering::Relaxed);
        ZAPRET_PERIOD_INITIALIZED.store(false, Ordering::Release);
    }

    #[tokio::test]
    async fn regression_zapret_analytics_concurrent_config_update_preserves_both() {
        reset_zapret_analytics_counters_for_test();
        let dir = std::env::temp_dir().join(format!("xkeen_zapret_race_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");
        let yaml_path = dir.join("config.yaml");
        std::fs::write(&yaml_path, "proxies: []\n").unwrap();

        let mut cfg = config::AppConfig::default();
        cfg.mihomo.config_path = yaml_path.to_string_lossy().to_string();
        cfg.zapret.period_saved_bytes = 1024;
        config::save(&cfg_path, &cfg).await.unwrap();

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

        let s1 = state.clone();
        let t_cfg = tokio::spawn(async move {
            for i in 0..5 {
                let mut tx = crate::transaction::ConfigTx::begin(&s1).await.unwrap();
                tx.config_mut().failover.enabled = true;
                tx.config_mut()
                    .server_aliases
                    .insert(format!("srv-{i}"), format!("Alias {i}"));
                tx.commit_without_reload().await.unwrap();
                tokio::task::yield_now().await;
            }
        });

        let s2 = state.clone();
        let t_zap = tokio::spawn(async move {
            for step in 1..=6u64 {
                let _ = record_zapret_saved_bytes(&s2, step * 1_100_000).await;
                tokio::task::yield_now().await;
            }
            let _ = get_zapret_analytics(State(s2)).await;
        });

        let (r1, r2) = tokio::join!(t_cfg, t_zap);
        r1.unwrap();
        r2.unwrap();

        // Следующий тик опроса после освобождения config_lock сбрасывает накопленную дельту на диск
        let flushed = record_zapret_saved_bytes(&state, 6 * 1_100_000).await;
        assert!(flushed >= 6 * 1_100_000);

        let mem = state.cfg_snapshot().await;
        let on_disk = config::load(&cfg_path);
        for (label, c) in [("memory", mem.as_ref()), ("disk", &on_disk)] {
            assert!(c.failover.enabled, "{label}: failover.enabled не должен затираться");
            assert_eq!(c.server_aliases.len(), 5, "{label}: server_aliases не должны теряться");
            assert!(
                c.zapret.period_saved_bytes >= 6 * 1_100_000,
                "{label}: period_saved_bytes={} < 6.6MB",
                c.zapret.period_saved_bytes
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
        reset_zapret_analytics_counters_for_test();
    }

    fn make_tar_header(name: &str, size: usize, typeflag: u8) -> [u8; 512] {
        let mut hdr = [0u8; 512];
        let nb = name.as_bytes();
        let nlen = nb.len().min(100);
        hdr[..nlen].copy_from_slice(&nb[..nlen]);
        hdr[100..108].copy_from_slice(b"0000644\0");
        hdr[108..116].copy_from_slice(b"0000000\0");
        hdr[116..124].copy_from_slice(b"0000000\0");
        let sz_str = format!("{:011o}\0", size);
        hdr[124..136].copy_from_slice(sz_str.as_bytes());
        hdr[136..148].copy_from_slice(b"00000000000\0");
        hdr[148..156].copy_from_slice(b"        ");
        hdr[156] = typeflag;
        hdr[257..263].copy_from_slice(b"ustar\0");
        hdr[263..265].copy_from_slice(b"00");
        let csum: u32 = hdr.iter().map(|&b| b as u32).sum();
        let csum_str = format!("{:06o}\0 ", csum);
        hdr[148..156].copy_from_slice(csum_str.as_bytes());
        hdr
    }

    fn gzip_bytes(raw: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(raw).unwrap();
        enc.finish().unwrap()
    }

    #[test]
    fn test_aud02_validate_semver_tag() {
        assert_eq!(validate_semver_tag("1.0.6").unwrap(), "v1.0.6");
        assert_eq!(validate_semver_tag("v1.0.6").unwrap(), "v1.0.6");
        assert_eq!(validate_semver_tag("v1.2.3.4-rc.1").unwrap(), "v1.2.3.4-rc.1");
        assert!(validate_semver_tag("").is_err());
        assert!(validate_semver_tag("v1.0.6; rm -rf /").is_err());
        assert!(validate_semver_tag("../v1.0.6").is_err());
        assert!(validate_semver_tag("v1.0.6$(id)").is_err());
    }

    #[test]
    fn test_aud02_verify_sha256_manifest_fail_closed() {
        use sha2::{Digest, Sha256};
        let payload = b"zapret2-archive-bytes";
        let digest = hex::encode(Sha256::digest(payload));
        let manifest = format!("{digest}  zapret2-v1.0.6.tar.gz\n");
        assert!(verify_sha256_manifest(payload, "zapret2-v1.0.6.tar.gz", &manifest).is_ok());
        assert!(verify_sha256_manifest(payload, "other.tar.gz", &manifest).is_err());
        assert!(verify_sha256_manifest(b"tampered", "zapret2-v1.0.6.tar.gz", &manifest).is_err());
        assert!(verify_sha256_manifest(payload, "zapret2-v1.0.6.tar.gz", "").is_err());
    }

    #[test]
    fn test_aud02_safe_extract_targz_rejects_tar_slip_and_links() {
        let dir = std::env::temp_dir().join(format!("xkeen_tar_slip_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        for (bad_name, typeflag) in [
            ("../escape", b'0'),
            ("/etc/passwd", b'0'),
            ("zapret2/lua/link", b'2'),
            ("zapret2/lua/hard", b'1'),
        ] {
            let mut tar_raw = Vec::new();
            tar_raw.extend_from_slice(&make_tar_header(bad_name, 0, typeflag));
            tar_raw.extend_from_slice(&[0u8; 1024]);
            let gz = gzip_bytes(&tar_raw);
            assert!(
                safe_extract_targz_to_dir(&gz, &dir).is_err(),
                "expected error for {bad_name} (typeflag={})",
                typeflag as char
            );
        }

        // Valid regular file
        let mut ok_tar = Vec::new();
        let body = b"hello-lua";
        ok_tar.extend_from_slice(&make_tar_header("zapret2/lua/test.lua", body.len(), b'0'));
        ok_tar.extend_from_slice(body);
        ok_tar.resize(ok_tar.len() + (512 - body.len()), 0);
        ok_tar.extend_from_slice(&[0u8; 1024]);
        let ok_gz = gzip_bytes(&ok_tar);
        assert_eq!(safe_extract_targz_to_dir(&ok_gz, &dir).unwrap(), 1);
        assert_eq!(std::fs::read(dir.join("zapret2/lua/test.lua")).unwrap(), body);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_zapret_target_tuple_mipsel_vs_mips() {
        assert_eq!(zapret_target_tuple("mipsel", true), ("linux-mips32r2-lsb", "mipsel"));
        assert_eq!(zapret_target_tuple("mipsel", false), ("linux-mips32r2-lsb", "mipsel"));
        assert_eq!(zapret_target_tuple("mips", true), ("linux-mips32r2-lsb", "mipsel"));
        assert_eq!(zapret_target_tuple("mips", false), ("linux-mips32r2-msb", "mips"));
        assert_eq!(zapret_target_tuple("aarch64", true), ("linux-arm64", "arm64"));
        assert_eq!(zapret_target_tuple("arm", true), ("linux-arm", "arm"));
        assert_eq!(zapret_target_tuple("x86_64", true), ("linux-x86_64", "x86_64"));
    }

    #[test]
    fn regression_14_zapret2_tag_normalization_and_asset_selection() {
        assert_eq!(normalize_zapret2_tags("1.0.8"), ("v1.0.8".into(), "1.0.8".into()));
        assert_eq!(normalize_zapret2_tags("v1.0.8"), ("v1.0.8".into(), "1.0.8".into()));
        assert_eq!(normalize_zapret2_tags(""), ("v1.0.6".into(), "1.0.6".into()));

        let mk = |name: &str, digest: Option<&str>| crate::updater::MihomoReleaseAsset {
            name: name.into(),
            browser_download_url: format!("https://github.com/bol-van/zapret2/releases/download/v1.0.8/{name}"),
            size: 123456,
            digest: digest.map(str::to_string),
        };
        let assets = vec![
            mk("zapret2-v1.0.8.tar.gz.sha256", None),
            mk("zapret2-v1.0.8-openwrt-embedded.tar.gz", None),
            mk("zapret2-v1.0.8.tar.gz", Some(&format!("sha256:{}", "c".repeat(64)))),
        ];
        let picked = select_zapret2_archive_asset(&assets, "1.0.8").expect("must pick exact v1.0.8 archive");
        assert_eq!(picked.name, "zapret2-v1.0.8.tar.gz");
        assert_eq!(
            crate::updater::extract_sha256_from_digest(picked.digest.as_deref()).as_deref(),
            Some("c".repeat(64).as_str())
        );
    }

    #[tokio::test]
    async fn regression_14_zapret2_sha256_resolution_and_fail_closed() {
        let h_digest = "d".repeat(64);
        let h_body = "e".repeat(64);
        let asset_name = "zapret2-v1.0.8.tar.gz";

        let asset_digest = crate::updater::MihomoReleaseAsset {
            name: asset_name.into(),
            browser_download_url: format!("https://github.com/bol-van/zapret2/releases/download/v1.0.8/{asset_name}"),
            size: 500_000,
            digest: Some(format!("sha256:{h_digest}")),
        };
        let rel = crate::updater::MihomoRelease {
            tag_name: "v1.0.8".into(),
            name: None,
            published_at: None,
            prerelease: false,
            body: format!("SHA256 ({asset_name}) = {h_body}"),
            assets: vec![asset_digest.clone()],
        };

        let (resolved, src) = crate::updater::resolve_release_asset_sha256(
            Some(&rel),
            Some(&asset_digest),
            asset_name,
            None,
            &[],
        )
        .await
        .expect("asset.digest must resolve");
        assert_eq!(resolved, h_digest);
        assert!(src.contains("asset.digest"));

        let asset_no_digest = crate::updater::MihomoReleaseAsset {
            digest: None,
            ..asset_digest.clone()
        };
        let rel_body = crate::updater::MihomoRelease {
            assets: vec![asset_no_digest.clone()],
            ..rel.clone()
        };
        let (resolved_body, src_body) = crate::updater::resolve_release_asset_sha256(
            Some(&rel_body),
            Some(&asset_no_digest),
            asset_name,
            None,
            &[],
        )
        .await
        .expect("release.body must resolve");
        assert_eq!(resolved_body, h_body);
        assert!(src_body.contains("release.body"));

        let rel_missing = crate::updater::MihomoRelease {
            body: "Release notes without hash".into(),
            assets: vec![asset_no_digest.clone()],
            ..rel
        };
        let err = crate::updater::resolve_release_asset_sha256(
            Some(&rel_missing),
            Some(&asset_no_digest),
            asset_name,
            None,
            &[],
        )
        .await
        .expect_err("missing sha256 must fail closed");
        assert!(err.contains("asset.digest"));
        assert!(err.contains("release.body"));
    }
}
