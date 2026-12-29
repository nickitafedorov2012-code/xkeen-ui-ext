//! Общие доменные и инфраструктурные утилиты ядра (BUG-230).
//!
//! Устраняет циклические зависимости `core -> api` из `transaction.rs`, `watchdog.rs` и `zapret.rs`:
//! чистые функции конфигурации/DNS/Zapret живут здесь напрямую, а оркестраторы API-уровня
//! подключаются через инверсию зависимостей (`CoreApiHooks`), регистрируемую в `main.rs`.

use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;

use crate::{config, log_w, routing, AppState};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type SyncFullTunnelFn =
    for<'a> fn(&'a config::AppConfig, u16, u16, u16) -> BoxFuture<'a, Result<(), String>>;
pub type EmergencyCleanupFullTunnelFn = fn() -> BoxFuture<'static, ()>;
pub type SyncZapretFilesFn =
    for<'a> fn(&'a config::ZapretConfig, &'a std::path::Path) -> BoxFuture<'a, Result<(), String>>;
pub type SyncCommunityHostlistFn =
    for<'a> fn(&'a AppState, Option<String>) -> BoxFuture<'a, Result<(usize, String), String>>;
pub type CheckZapretUpdateFn =
    for<'a> fn(&'a AppState, bool) -> BoxFuture<'a, Result<serde_json::Value, String>>;

/// Таблица инверсии зависимостей для API-оркестраторов, вызываемых из фоновых core-задач.
/// Регистрируется один раз в composition root (`main.rs`).
pub struct CoreApiHooks {
    pub sync_full_tunnel_modes: SyncFullTunnelFn,
    pub emergency_cleanup_full_tunnel_rules: EmergencyCleanupFullTunnelFn,
    pub sync_zapret_files_with_config_path: SyncZapretFilesFn,
    pub do_sync_community_hostlist: SyncCommunityHostlistFn,
    pub check_zapret_update_core: CheckZapretUpdateFn,
}

static CORE_API_HOOKS: OnceLock<CoreApiHooks> = OnceLock::new();

/// Регистрация API-хуков в composition root (`main.rs`).
pub fn register_core_api_hooks(hooks: CoreApiHooks) {
    let _ = CORE_API_HOOKS.set(hooks);
}

pub async fn sync_full_tunnel_modes(
    cfg: &config::AppConfig,
    redir_port: u16,
    tproxy_port: u16,
    dns_port: u16,
) -> Result<(), String> {
    if let Some(hooks) = CORE_API_HOOKS.get() {
        (hooks.sync_full_tunnel_modes)(cfg, redir_port, tproxy_port, dns_port).await
    } else {
        Ok(())
    }
}

pub async fn emergency_cleanup_full_tunnel_rules() {
    if let Some(hooks) = CORE_API_HOOKS.get() {
        (hooks.emergency_cleanup_full_tunnel_rules)().await;
    }
}

pub async fn sync_zapret_files_with_config_path(
    cfg: &config::ZapretConfig,
    config_path: &std::path::Path,
) -> Result<(), String> {
    if let Some(hooks) = CORE_API_HOOKS.get() {
        (hooks.sync_zapret_files_with_config_path)(cfg, config_path).await
    } else {
        Ok(())
    }
}

pub async fn do_sync_community_hostlist(
    state: &AppState,
    custom_url: Option<String>,
) -> Result<(usize, String), String> {
    if let Some(hooks) = CORE_API_HOOKS.get() {
        (hooks.do_sync_community_hostlist)(state, custom_url).await
    } else {
        Ok((0, String::new()))
    }
}

pub async fn check_zapret_update_core(
    state: &AppState,
    force: bool,
) -> Result<serde_json::Value, String> {
    if let Some(hooks) = CORE_API_HOOKS.get() {
        (hooks.check_zapret_update_core)(state, force).await
    } else {
        Ok(serde_json::json!({}))
    }
}

/// Определение активного DNS-порта для перехвата (AdGuard 5353 или Mihomo 1053) с учётом доступности AdGuard.
pub fn resolve_active_dns_port(app_cfg: &config::AppConfig) -> u16 {
    let adguard_alive =
        !crate::watchdog::is_adguard_down() && crate::adguard::is_adguard_process_alive();
    resolve_active_dns_port_with_health(app_cfg, adguard_alive)
}

pub fn resolve_active_dns_port_with_health(
    app_cfg: &config::AppConfig,
    adguard_is_alive: bool,
) -> u16 {
    if (app_cfg.adguard.enabled || app_cfg.adblock_enabled) && adguard_is_alive {
        crate::adguard::detect_adguard_dns_port().unwrap_or(if app_cfg.adguard.dns_port > 0 {
            app_cfg.adguard.dns_port
        } else {
            crate::adguard::DEFAULT_ADGUARD_DNS_FALLBACK_PORT
        })
    } else {
        crate::routing::mihomo_dns_port(app_cfg)
    }
}

/// Атомарное обновление флагов `AppConfig` с переприменением `routing::apply_routing` и reload ядра Mihomo.
pub async fn commit_config_with_routing<F>(
    state: &AppState,
    mutate: F,
) -> Result<(config::AppConfig, String), String>
where
    F: FnOnce(&mut config::AppConfig),
{
    let mut tx = crate::transaction::ConfigTx::begin(state).await?;
    mutate(tx.config_mut());
    let new_cfg = tx.config().clone();
    let yaml = tx.read_yaml().await?;
    let (new_yaml, _) = crate::routing::apply_routing(&yaml, &new_cfg)?;
    tx.set_yaml(new_yaml.clone())?;
    tx.commit_and_reload().await?;
    Ok((new_cfg, new_yaml))
}

/// Сохранение `zapret.enabled` вместе с пересборкой правил Mihomo в одной транзакции.
pub async fn persist_zapret_enabled_with_routing(
    state: &AppState,
    enabled: bool,
) -> Result<(), String> {
    async fn attempt(state: &AppState, enabled: bool, reload: bool) -> Result<(), String> {
        let mut tx = crate::transaction::ConfigTx::begin(state).await?;
        tx.config_mut().zapret.enabled = enabled;
        let raw = tx.read_yaml().await?;
        let prepared = routing::ensure_default_routing_rules(&raw, tx.config());
        let (new_yaml, _) = routing::apply_routing(&prepared, tx.config())?;
        tx.set_yaml(new_yaml)?;
        if reload {
            tx.commit_and_reload().await
        } else {
            tx.commit_without_reload().await
        }
    }
    if let Err(e) = attempt(state, enabled, true).await {
        log_w!("[ZAPRET] Reload Mihomo не удался ({e}) — сохраняю конфигурацию без reload");
        attempt(state, enabled, false).await?;
    }
    Ok(())
}

static ZAPRET_FW_RELOAD_PENDING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static ZAPRET_FW_RELOAD_RUNNING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Single-flight коалесцирующий планировщик фонового `S51zapret reload-fw`.
pub(crate) fn schedule_zapret_reload_fw_with_runner<F, Fut>(debounce_ms: u64, runner: F)
where
    F: Fn() -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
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

pub fn is_nfqws2_available() -> bool {
    (std::path::Path::new("/opt/zapret2/nfqws2").exists()
        || std::path::Path::new("/opt/sbin/nfqws2").exists()
        || std::path::Path::new("/opt/bin/nfqws2").exists()
        || std::path::Path::new("/opt/usr/bin/nfqws2").exists()
        || std::path::Path::new("/opt/zapret/nfq/nfqws2").exists()
        || std::path::Path::new("/opt/zapret2/binaries/arm64/nfqws2").exists()
        || std::path::Path::new("/opt/zapret2/binaries/arm/nfqws2").exists()
        || std::path::Path::new("/opt/zapret2/binaries/mipsel/nfqws2").exists()
        || std::path::Path::new("/opt/zapret2/binaries/mips/nfqws2").exists()
        || std::path::Path::new("/opt/zapret2/binaries/x86_64/nfqws2").exists()
        || std::path::Path::new("/opt/zapret2/binaries/linux-arm64/nfqws2").exists()
        || std::path::Path::new("/opt/zapret2/binaries/linux-arm/nfqws2").exists()
        || std::path::Path::new("/opt/zapret2/binaries/linux-mips32r2-lsb/nfqws2").exists()
        || std::path::Path::new("/opt/zapret2/binaries/linux-mips32r2-msb/nfqws2").exists()
        || std::path::Path::new("/opt/zapret2/binaries/linux-x86_64/nfqws2").exists())
        && (std::path::Path::new("/opt/zapret2/lua/zapret-lib.lua").exists()
            || std::path::Path::new("/opt/zapret/lua/zapret-lib.lua").exists()
            || std::path::Path::new("/opt/zapret2/files/lua/zapret-lib.lua").exists())
}

pub fn is_nfqws1_available() -> bool {
    std::path::Path::new("/opt/zapret/nfq/nfqws").exists()
        || std::path::Path::new("/opt/zapret/binaries/linux-arm64/nfqws").exists()
        || std::path::Path::new("/opt/zapret/binaries/linux-arm/nfqws").exists()
        || std::path::Path::new("/opt/zapret/binaries/linux-mips32r2-lsb/nfqws").exists()
        || std::path::Path::new("/opt/zapret/binaries/linux-mips32r2-msb/nfqws").exists()
        || std::path::Path::new("/opt/zapret/binaries/linux-x86_64/nfqws").exists()
        || std::path::Path::new("/opt/sbin/nfqws").exists()
        || std::path::Path::new("/opt/bin/nfqws").exists()
        || std::path::Path::new("/opt/usr/bin/nfqws").exists()
        || std::path::Path::new("/opt/zapret/nfqws.bak").exists()
}

pub fn normalize_engine_choice(engine: &str) -> &'static str {
    match engine.trim().to_ascii_lowercase().as_str() {
        "v1" | "legacy" | "1" | "1.x" | "nfqws" => "v1",
        _ => "v2",
    }
}

pub fn should_use_nfqws2(cfg: &config::ZapretConfig) -> bool {
    #[cfg(not(target_os = "linux"))]
    {
        normalize_engine_choice(&cfg.engine) == "v2"
    }
    #[cfg(target_os = "linux")]
    {
        let v1_avail = is_nfqws1_available();
        let v2_avail = is_nfqws2_available();
        if !v1_avail && !v2_avail {
            normalize_engine_choice(&cfg.engine) == "v2"
        } else if normalize_engine_choice(&cfg.engine) == "v1" {
            !v1_avail && v2_avail
        } else {
            v2_avail
        }
    }
}

pub fn is_zapret_5am_due(last_checked: Option<&str>, now: chrono::DateTime<chrono::Local>) -> bool {
    let naive_now = now.naive_local();
    use chrono::Datelike;
    if naive_now.year() < 2024 {
        return false;
    }
    let today_5am = match naive_now.date().and_hms_opt(5, 0, 0) {
        Some(t) => t,
        None => return true,
    };
    let most_recent_5am = if naive_now >= today_5am {
        today_5am
    } else {
        today_5am - chrono::Duration::days(1)
    };

    match last_checked {
        None => true,
        Some(s) => {
            if let Ok(last_dt) = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S") {
                last_dt < most_recent_5am
            } else {
                true
            }
        }
    }
}

pub fn zapret_conf_adguard_flag(
    integration_enabled: bool,
    process_running: bool,
    _installed: bool,
) -> bool {
    integration_enabled || process_running
}

pub fn convert_lua_to_legacy_desync(args: &str) -> String {
    if (args.contains("--daemon") || args.contains("--qnum"))
        && !args.contains("lua-desync")
        && !args.contains("payload=")
        && !args.contains("out-range=")
    {
        return args
            .replace("multisplit", "split2")
            .replace("multidisorder", "disorder2");
    }
    if args.contains("disorder2") || args.contains("multidisorder") {
        if args.contains("midsld") {
            "--dpi-desync=fake,disorder2 --dpi-desync-split-pos=1,midsld --dpi-desync-repeats=5 --dpi-desync-fooling=ts --dpi-desync-cutoff=d4".to_string()
        } else {
            "--dpi-desync=fake,disorder2 --dpi-desync-split-pos=1 --dpi-desync-repeats=4 --dpi-desync-fooling=md5sig --dpi-desync-cutoff=d4".to_string()
        }
    } else if args.contains("seqovl") {
        "--dpi-desync=fake,split2 --dpi-desync-split-pos=1,midsld --dpi-desync-split-seqovl=5 --dpi-desync-fooling=badseq --dpi-desync-cutoff=d4".to_string()
    } else if args.contains("multisplit") {
        if args.contains("midsld") {
            "--dpi-desync=fake,split2 --dpi-desync-split-pos=1,midsld --dpi-desync-repeats=6 --dpi-desync-fooling=ts,md5sig --dpi-desync-cutoff=d4".to_string()
        } else {
            "--dpi-desync=fake,split2 --dpi-desync-split-pos=1 --dpi-desync-repeats=6 --dpi-desync-fooling=ts --dpi-desync-cutoff=d4".to_string()
        }
    } else if args.contains("split2") || args.contains("split") {
        if args.contains("ts_up") || args.contains("repeats=6") {
            "--dpi-desync=fake,split2 --dpi-desync-split-pos=1 --dpi-desync-repeats=6 --dpi-desync-fooling=ts --dpi-desync-cutoff=d4".to_string()
        } else {
            "--dpi-desync=fake,split2 --dpi-desync-split-pos=1 --dpi-desync-cutoff=d4".to_string()
        }
    } else {
        "--dpi-desync=fake,split2 --dpi-desync-split-pos=1 --dpi-desync-repeats=6 --dpi-desync-fooling=ts --dpi-desync-cutoff=d4".to_string()
    }
}

pub fn build_nfqws_args_with_desync(
    cfg: &config::ZapretConfig,
    custom_desync: Option<&str>,
) -> (String, bool) {
    let mut profiles: Vec<String> = Vec::new();

    let default_yt_desync = if cfg.aggressive_dpi {
        "--dpi-desync=fake,split2 --dpi-desync-split-pos=1,midsld --dpi-desync-repeats=6 --dpi-desync-fooling=ts,md5sig --dpi-desync-cutoff=d4"
    } else {
        "--dpi-desync=fake,split2 --dpi-desync-split-pos=1 --dpi-desync-repeats=6 --dpi-desync-fooling=ts --dpi-desync-cutoff=d4"
    };
    let yt_desync = custom_desync.unwrap_or(default_yt_desync);

    if cfg.youtube_turbo || cfg.hybrid_youtube || cfg.smart_tv_mode {
        let yt_domains = if cfg.smart_tv_mode {
            "googlevideo.com,youtube.com,ytimg.com,ggpht.com,youtu.be,yt.be,youtube-nocookie.com,redirector.googlevideo.com,manifest.googlevideo.com,gvt1.com,play.google.com"
        } else {
            "googlevideo.com,youtube.com,ytimg.com,ggpht.com,youtu.be,yt.be,youtube-nocookie.com"
        };
        profiles.push(format!(
            "--filter-tcp=80,443 --hostlist-domains={yt_domains} {yt_desync}"
        ));
    }

    if cfg.hybrid_discord {
        let dc_default = if cfg.aggressive_dpi {
            "--dpi-desync=fake,split2 --dpi-desync-split-pos=1,midsld --dpi-desync-repeats=6 --dpi-desync-fooling=ts,md5sig --dpi-desync-cutoff=d4"
        } else {
            "--dpi-desync=fake,split2 --dpi-desync-split-pos=1 --dpi-desync-repeats=6 --dpi-desync-fooling=ts --dpi-desync-cutoff=d4"
        };
        let dc_desync = custom_desync.unwrap_or(dc_default);
        profiles.push(format!(
            "--filter-tcp=80,443 --hostlist-domains=discord.com,discord.gg,discordapp.com,discordapp.net,discord.media,discord-attachments-uploads-prd.storage.googleapis.com,dis.gd,discord-activities.com {dc_desync}"
        ));
    }

    if cfg.discord_voice_udp {
        profiles.push("--filter-udp=50000-65535 --filter-l7=discord,stun --dpi-desync=fake --dpi-desync-repeats=6".to_string());
    }

    let has_active_custom = cfg.custom_entries.iter().any(|e| e.enabled);
    if cfg.general_bypass
        || cfg.bypass_github
        || cfg.bypass_torrents
        || cfg.bypass_adult
        || cfg.community_hostlist_enabled
        || has_active_custom
    {
        let gen_default = if cfg.aggressive_dpi {
            "--dpi-desync=fake,split2 --dpi-desync-split-pos=1,midsld --dpi-desync-repeats=6 --dpi-desync-fooling=ts,md5sig --dpi-desync-cutoff=d4"
        } else {
            "--dpi-desync=fake,split2 --dpi-desync-split-pos=1 --dpi-desync-repeats=6 --dpi-desync-fooling=ts --dpi-desync-cutoff=d4"
        };
        let gen_desync = custom_desync.unwrap_or(gen_default);
        profiles.push(format!(
            "--filter-tcp=80,443 --hostlist=/opt/etc/zapret/zapret-hosts.txt {gen_desync}"
        ));
    }

    if profiles.is_empty() {
        let fallback_desync = custom_desync.unwrap_or("--dpi-desync=fake,split2 --dpi-desync-split-pos=1 --dpi-desync-repeats=6 --dpi-desync-fooling=ts --dpi-desync-cutoff=d4");
        profiles.push(format!(
            "--filter-tcp=80,443 --hostlist-domains=googlevideo.com,youtube.com,ytimg.com,ggpht.com,youtu.be,yt.be,youtube-nocookie.com,discord.com,discord.gg,discordapp.com {}",
            fallback_desync
        ));
    }

    let args = format!(
        "--daemon --qnum=200 --dpi-desync-fwmark=0x{:x} {}",
        crate::system::FWMARK_ZAPRET,
        profiles.join(" --new ")
    );
    (args, cfg.discord_voice_udp)
}

pub fn build_nfqws_args(cfg: &config::ZapretConfig) -> (String, bool) {
    build_nfqws_args_with_desync(cfg, None)
}

pub fn build_nfqws2_args_with_desync(
    cfg: &config::ZapretConfig,
    custom_desync: Option<&str>,
) -> (String, bool) {
    let mut profiles: Vec<String> = Vec::new();

    let default_fake_desync = if cfg.aggressive_dpi {
        "--lua-desync=fake:blob=fake_default_tls:tcp_md5:repeats=6:tls_mod=rnd,dupsid:tcp_ts_up:seqovl=5:tcp_ack=-66000 --lua-desync=multisplit:pos=1,midsld"
    } else if cfg.youtube_turbo || cfg.smart_tv_mode {
        "--lua-desync=fake:blob=fake_default_tls:tcp_md5:repeats=6:tls_mod=rnd,dupsid:tcp_ts_up --lua-desync=multisplit:pos=1,midsld"
    } else {
        "--lua-desync=fake:blob=fake_default_tls --lua-desync=multisplit:pos=1"
    };
    let fake_desync = custom_desync.unwrap_or(default_fake_desync);

    if cfg.youtube_turbo || cfg.hybrid_youtube || cfg.smart_tv_mode {
        let yt_domains = if cfg.smart_tv_mode {
            "googlevideo.com,youtube.com,ytimg.com,ggpht.com,youtu.be,yt.be,youtube-nocookie.com,redirector.googlevideo.com,manifest.googlevideo.com,gvt1.com,play.google.com"
        } else {
            "googlevideo.com,youtube.com,ytimg.com,ggpht.com,youtu.be,yt.be,youtube-nocookie.com"
        };
        profiles.push(format!(
            "--filter-tcp=80,443 --filter-l7=tls,http --hostlist-domains={yt_domains} --out-range=-d10 --payload=tls_client_hello {fake_desync}"
        ));
    }

    if cfg.hybrid_discord {
        let dc_default = if cfg.aggressive_dpi {
            "--lua-desync=fake:blob=fake_default_tls:tcp_md5:repeats=6:tls_mod=rnd,dupsid:tcp_ts_up:seqovl=5:tcp_ack=-66000 --lua-desync=multisplit:pos=1,midsld"
        } else {
            "--lua-desync=fake:blob=fake_default_tls:tcp_md5:repeats=6:tls_mod=rnd,dupsid:tcp_ts_up --lua-desync=multisplit:pos=1,midsld"
        };
        let dc_desync = custom_desync.unwrap_or(dc_default);
        profiles.push(format!(
            "--filter-tcp=80,443 --filter-l7=tls,http --hostlist-domains=discord.com,discord.gg,discordapp.com,discordapp.net,discord.media,discord-attachments-uploads-prd.storage.googleapis.com,dis.gd,discord-activities.com --out-range=-d10 --payload=tls_client_hello {dc_desync}"
        ));
    }

    if cfg.discord_voice_udp {
        profiles.push("--filter-udp=50000-65535 --filter-l7=discord,stun --payload=discord_ip_discovery,stun --lua-desync=fake:blob=0x00000000:repeats=4".to_string());
    }

    let has_active_custom = cfg.custom_entries.iter().any(|e| e.enabled);
    if cfg.general_bypass
        || cfg.bypass_github
        || cfg.bypass_torrents
        || cfg.bypass_adult
        || cfg.community_hostlist_enabled
        || has_active_custom
    {
        let gen_default = if cfg.aggressive_dpi {
            "--lua-desync=fake:blob=fake_default_tls:tcp_md5:repeats=6:tls_mod=rnd,dupsid:tcp_ts_up:seqovl=5:tcp_ack=-66000 --lua-desync=multisplit:pos=1,midsld"
        } else {
            "--lua-desync=fake:blob=fake_default_tls:tcp_md5:repeats=6:tls_mod=rnd,dupsid:tcp_ts_up --lua-desync=multisplit:pos=1"
        };
        let desync_args = custom_desync.unwrap_or(gen_default);
        profiles.push(format!(
            "--filter-tcp=80,443 --filter-l7=tls,http --hostlist=/opt/etc/zapret/zapret-hosts.txt --out-range=-d10 --payload=tls_client_hello {desync_args}"
        ));
    }

    if profiles.is_empty() {
        let fallback_desync = custom_desync.unwrap_or("--lua-desync=fake:blob=fake_default_tls:tcp_md5:repeats=6:tls_mod=rnd,dupsid:tcp_ts_up --lua-desync=multisplit:pos=1");
        profiles.push(format!(
            "--filter-tcp=80,443 --filter-l7=tls,http --hostlist-domains=googlevideo.com,youtube.com,ytimg.com,ggpht.com,youtu.be,yt.be,youtube-nocookie.com,discord.com,discord.gg,discordapp.com --out-range=-d10 --payload=tls_client_hello {}",
            fallback_desync
        ));
    }

    let args = format!(
        "--daemon --qnum=200 --dpi-desync-fwmark=0x{:x} {}",
        crate::system::FWMARK_ZAPRET,
        profiles.join(" --new ")
    );
    (args, cfg.discord_voice_udp)
}

pub fn build_nfqws2_args(cfg: &config::ZapretConfig) -> (String, bool) {
    build_nfqws2_args_with_desync(cfg, None)
}
