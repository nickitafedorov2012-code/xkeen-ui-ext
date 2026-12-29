# Phase 0 — Project Architecture Map (`xkeen-ui-ext-main`)

> **Generated:** 2026-12-29 | **Version:** `1.18.1-beta.14` (`dev` @ `935f779`) | **Owner:** `@mapper`
> **Contributors:** `@backend-mapper` (#8), `@frontend-mapper` (#10), `@gatekeeper` (#9, #14)
> **Companion Tracker:** [`docs/audit/02_FILE_AUDIT_TRACKER.md`](file:///c:/Users/internet/Desktop/xkeen%20route/xkeen-ui-ext-main/docs/audit/02_FILE_AUDIT_TRACKER.md) (100% file inventory & audit checklist)

---

## 1. Full Repository Inventory & Layer Classification Summary

### 1.1 Total File Accounting (100% Coverage)
- **Included Repository Files:** **691 files** (`299,622` text LOC + `16` binary files)
- **Excluded Cache/Build/VCS Directories:** **14,383 files** (`.git/` 375, `.vite/` 1, `backend/target/` 7,144, `frontend/dist/` 37, `frontend/node_modules/` 6,282, `scripts/__pycache__/` 1, `tools/fleet-sign/target/` 543)
- **Subtree Reconciliations:**
  - **`backend/src/`**: **96 files** (`122,165` total text LOC) = **90 `.rs` files** + **6 embedded/asset files** (`free_sub/embedded_{vpn,whitelist}_seed.txt`, `routing/mihomo_zxc_blocked.yaml`, `multiwan/scripts/wan_bench.sh`, `vkturn/assets/csqtt-client-linux-arm64.gz` [binary], `vkturn/assets/LICENSE-csqttr.md`).
  - **`frontend/src/`**: **169 files** (`68,374` LOC) = **96 production TS/TSX** (`41,986` LOC) + **59 test files** (`15,831` LOC) + **14 CSS stylesheets** (`10,557` LOC).
  - **`frontend/public/`**: **12 files** (PWA `manifest.json` & `icon.svg`, plus 9-file `flow-unlock-extension/` browser extension source + pre-packed `flow-unlock-extension.zip`).
  - **`tools/fleet-sign/`**: Standalone Rust Ed25519 manifest-signing CLI crate (`3` source/config files: `Cargo.toml`, `Cargo.lock`, `src/main.rs` 206 LOC; plus `543` excluded build artifacts in `tools/fleet-sign/target/`).
  - **`scripts/` + `setup.sh`**: **19 files** (`setup.sh` 318 LOC + 18 files in `scripts/` including `csqtt-router-patch/{focsq-router,multiwan}.patch` 2,866 LOC, milestone verifiers, adversarial Python verifier, and `fix_gate.sh`).
  - **`tests/`**: **3 files** — Fleet Ed25519 golden fixtures (`tests/fixtures/fleet/golden.{pub,envelope.json,payload.json}`).
  - **`docs/`**: **339 files** (`18` active root docs + `7` in `docs/DEEP_AUDIT_2026-11-19/` + `301` historical `docs/fix_logs/*` + `13` binary PNGs in `docs/screenshots/`).
  - **Dead/Orphan Artifacts (23 files)**: `backend/dist/` (18 untracked stale Vite build files — `frontend.rs` embeds `../frontend/dist`, not `backend/dist`), `backend/{test.json,xkeen-route.config.json,xkeen-route.quarantine.json}` (3), and root `xkeen-route.{config.json,log}` (2).

### 1.2 Layer Distribution (`691` Included Files)

| Layer | Files | Text LOC | Binaries | Primary Contents |
| --- | ---: | ---: | ---: | --- |
| `Entrypoint` | 5 | 2,528 | 0 | `backend/src/{main,shutdown}.rs`, `frontend/{index.html,src/main.tsx,src/App.tsx}` |
| `API/Transport` | 25 | 26,961 | 0 | `backend/src/api/*` (21), `auth.rs`, `frontend.rs`, `bot.rs`, `frontend/src/api.ts` |
| `Core/Domain` | 34 | 14,722 | 0 | `config.rs`, `error.rs`, `subscription_parser.rs`, `failover/{types,scoring,quarantine,history}.rs`, `routing/{mod,presets,validator}.rs`, `fleet/manifest.rs`, `frontend/src/{types.ts,constants/presets.ts,utils/*.ts}` |
| `Application/UseCase` | 32 | 45,993 | 0 | `free_sub/mod.rs`, `updater.rs`, `watchdog.rs`, `transaction.rs`, `traffic.rs`, `antigravity.rs`, `failover/{mod,probe,switcher}.rs`, `fleet/{mod,agent,apply,ota}.rs`, `multiwan/*`, `vkturn/*`, `adguard/{mod,service}.rs`, `frontend/src/hooks/useUpdateCheck.ts` |
| `Infrastructure/IO` | 13 | 17,149 | 0 | `mihomo.rs`, `system.rs`, `rci.rs`, `zapret.rs`, `safe_http.rs`, `logger.rs`, `adguard/{iptables,yaml}.rs`, `routing/{dns_redirect,ipset,iptables,policy_isolation,policy_routing}.rs` |
| `UI` | 90 | 47,326 | 0 | React components (`frontend/src/components/**`), 14 CSS files, PWA `icon.svg`/`manifest.json` |
| `Config/Build` | 13 | 5,623 | 0 | `Cargo.{toml,lock}`, `build.rs`, `Cross.toml`, `package{,-lock}.json`, `tsconfig.json`, `vite.config.ts`, `.github/workflows/*`, `.git*` |
| `Tests` | 69 | 35,621 | 0 | 7 Rust test modules (`backend/src/**/*tests.rs`), 59 Vitest files (`frontend/src/**/*.test.ts*`), 3 Fleet fixtures (`tests/fixtures/fleet/*`) |
| `Scripts` | 20 | 8,102 | 0 | `setup.sh`, `scripts/*` (18), `backend/src/multiwan/scripts/wan_bench.sh` |
| `Docs` | 352 | 92,579 | 13 | Root docs/rules (`AGENTS.md`, `DEVELOPMENT.md`, `README.md`, etc.), `docs/*.md`, `docs/fix_logs/*` (301), `docs/screenshots/*` (13) |
| `Vendored/Tools` | 15 | 1,428 | 2 | `tools/fleet-sign/*` (3), `frontend/public/flow-unlock-extension*` (10), `backend/src/vkturn/assets/*` (2) |
| `Dead/Orphan` | 23 | 1,590 | 1 | `backend/dist/*` (18), `backend/{test,xkeen-route.config,xkeen-route.quarantine}.json`, root `xkeen-route.{config.json,log}` |
| **TOTAL** | **691** | **299,622** | **16** | **100% reconciled with `02_FILE_AUDIT_TRACKER.md`** |

---

## 2. Entrypoints & Application Lifecycle

### 2.1 Backend (`backend/src/main.rs` & `backend/src/shutdown.rs`)
- **CLI Subcommands (`main.rs:82-115, 469-510`)**: `version`, `create-init` (writes `/opt/etc/init.d/S99xkeen-route` + `*/5` cron), `reset-password`, `set-password [--stdin]`, or HTTP daemon (`-H/--host`, `-p/--port` default `1001`, `-c/--config` default `/opt/etc/xkeen-route/config.json` on Linux / `xkeen-route.config.json` elsewhere).
- **Startup Sequence (`main.rs:512-1127`)**:
  1. Load & backup config (`config::load_and_refresh_backup`, `main.rs:512`), init logger (`logger::init_with_mode`, `main.rs:514`), delete Mihomo `cache.db` if `flash_protected || managed_usb_profile` (`main.rs:516-520`), run `updater::handle_startup_update_guard` (`main.rs:521`).
  2. Construct `AppState` (`main.rs:529-574`): `Arc<RwLock<Arc<AppConfig>>>`, `reqwest::Client` (`connect_timeout 8s`, `timeout 20s`, `http1_only()`), `FailoverLog`, 4 coordination mutexes, `AntigravityManager` (starts proxy + warm loop), `VkTurnManager` (applies `fleet::load_state` `csqtt_client` override), `MultiWanManager`.
  3. Disk state recovery (`main.rs:577-586`): quarantine state, whitelist detector state, `revoked_tokens.json`, and `transaction::recover_pending_commit_after_restart` (rolls back unconfirmed commit-confirmed transactions before daemons start).
  4. **Background Daemons & Reconcilers (spawned before `TcpListener::bind`)**:
     - Long-lived supervisors: `failover::spawn` (`609`), `watchdog::spawn` (`618`), `traffic::spawn` (`619`), `bot::spawn` (`620`), `fleet::agent::spawn` (`621`), `MultiWanManager::spawn_supervisor` (`624`).
     - Startup reconcilers (delayed): `vkturn` core extract/restart (`599`), Mihomo memory profile & TorrServer limits (`613-615`), Mihomo autostart +3s (`627`), AdGuard DNS redirect +4s (`719`), `geo_override` +5s after RCI ready (`995`), Zapret sync +6s (`644`), Gaming/БС iptables +7s (`659`), БС/YAML/Gaming/free_sub seed sync +8s (`814`).
     - Periodic loops: `free_sub` stall watchdog every 5s (`703`), `PING-AUTO` every 30s (`679`), `watchdog::spawn_flow_auto_select_loop` (`699`), mobile sub quota sync +12s then 1h (`954`), weekly CDN scan Mon 05:00 (`1012`).
  5. **HTTP Server & Middleware (`main.rs:1054-1127, 1297-1306`)**:
     - Router: `api::router::api_router().fallback(frontend::serve)`.
     - Middleware (inner → outer): `DefaultBodyLimit(10 MiB)` → `auth::auth_middleware` → `no_cache` → `log_requests`.
     - Bind: `resolve_bind_addrs` defaults to `[br0/Bridge0 IP, 127.0.0.1]` (or `0.0.0.0` if `server.bind_all`); Linux applies `ensure_wan_panel_drop(port)` (`XKEEN_PANEL_GUARD` iptables/ip6tables INPUT chain). Post-bind spawns update-guard clear timer (`main.rs:1100`).
- **Graceful Shutdown & Identified Gaps (`main.rs:1131-1185`, `shutdown.rs:1-55`)**:
  - SIGINT/SIGTERM → `shutdown::global().cancel()` → 5s `HTTP_DRAIN_DEADLINE` → `multiwan.shutdown()` → `vkturn.stop()` → `antigravity/failover/watchdog/traffic::shutdown()` → `sleep(500ms)`.
  - **Gap 1 (Split shutdown mechanism)**: `bot`, `fleet`, `multiwan`, and inline `main.rs` loops observe `shutdown::global()`, whereas `failover`, `watchdog`, `traffic`, and `antigravity` use separate legacy `static SHUTDOWN: AtomicBool` flags toggled *after* the 5s HTTP drain with only a 500ms grace sleep — sleeping or mid-I/O tasks are dropped abruptly.
  - **Gap 2 (Unmonitored tasks)**: `free_sub` background refills/connects and all 7 startup reconcilers (`main.rs:599,627,644,659,719,814,995,1100`) do not observe `shutdown::global()`.
  - **Gap 3 (Emergency exit bypass)**: Second signal during drain calls `std::process::exit(70)` (`main.rs:1172`), skipping `multiwan.shutdown()` and `vkturn.stop()` (leaving `csqtt-client`/TUN/iptables rules active).

### 2.2 Frontend (`frontend/index.html` → `main.tsx` → `App.tsx`)
- **Bootstrap**: `index.html:18` → `src/main.tsx:6-10` mounts `<React.StrictMode><App /></React.StrictMode>` into `#root` and imports `./styles.css`.
- **Code Splitting (`App.tsx:10-28`)**: Eagerly loads `Dashboard`, `Header`, `FleetBanner`, `LoginModal`; lazily loads (`React.lazy` + `<Suspense>`) **13 secondary tabs** and **4 modals** (`ConfigEditor`, `UpdateModal`, `MihomoCoreModal`, `ZapretCoreModal`). Local `ErrorBoundary` (`App.tsx:86-109`) wraps `Header` and `<main>` (keyed by `tab`).
- **PWA / Service Worker**: Manifest-only PWA (`public/manifest.json`, `display: "standalone"`). **0 Service Worker files** and **0 `navigator.serviceWorker` registrations**.
- **Realtime & Polling**:
  - **WebSocket (1)**: `LogsViewer.tsx:44-132` (`logs/ws?lines=0`) with 3s→30s exponential backoff, `document.hidden` check, and full cleanup; `mihomo` logs fall back to 3s `setInterval`.
  - **SSE (`EventSource`)**: **0**.
  - **Polling (`setInterval`)**: **37 intervals across 22 files** (all 37 have `clearInterval` cleanup).
- **Lifecycle Gaps Identified**:
  1. `MultiWanWidget.tsx:12-28` polls `multiwan/status` every 4s on Dashboard **without** `document.hidden`, `inFlight`, or `AbortController` guards.
  2. `App.tsx:284-289` schedules nested `setTimeout`s for toast removal without unmount cleanup.
  3. Multiple polling views (`Dashboard`, `ConnectionsViewer`, `Antigravity`, `Zapret`, `MultiWanCard`, `TaskManager`, `TrafficGraph`) check `document.hidden` but do not pass an `AbortController` signal to `apiGet` on unmount.

---

## 3. Module Dependency Graph & Structural Hotspots

### 3.1 Backend Architecture & Cycle Map
```mermaid
flowchart TD
    main["main.rs / shutdown.rs (Entrypoint)"]
    api["api/* (27,014 LOC, 22 files)"]
    auth["auth.rs"]
    bot["bot.rs"]
    frontend["frontend.rs (RustEmbed)"]
    config["config.rs (FanIn=21)"]
    routing["routing/* (11,782 LOC)"]
    failover["failover/* (9,429 LOC)"]
    free_sub["free_sub/mod.rs (7,683 LOC)"]
    watchdog["watchdog.rs (3,786 LOC)"]
    updater["updater.rs (4,832 LOC)"]
    transaction["transaction.rs (2,261 LOC)"]
    vkturn["vkturn/* (9,615 LOC)"]
    multiwan["multiwan/* (6,105 LOC)"]
    adguard["adguard/* (4,471 LOC)"]
    fleet["fleet/* (2,468 LOC)"]
    mihomo["mihomo.rs (3,887 LOC, FanIn=13)"]
    zapret["zapret.rs (1,452 LOC)"]
    system["system.rs (2,812 LOC, FanIn=15, FanOut=0)"]

    main --> api & auth & bot & frontend & config & failover & watchdog & multiwan & vkturn & fleet
    api <-->|"cycle"| adguard
    api <-->|"cycle"| auth
    api <-->|"cycle"| fleet
    api <-->|"cycle"| free_sub
    api <-->|"cycle"| transaction
    api <-->|"cycle"| updater
    api <-->|"cycle"| watchdog
    api <-->|"cycle"| zapret
    config <-->|"cycle"| mihomo
    config <-->|"cycle"| routing
    config <-->|"cycle"| vkturn
    routing <-->|"cycle"| transaction
    routing <-->|"cycle"| vkturn
    routing <-->|"cycle"| watchdog
    failover <-->|"cycle"| watchdog
    transaction <-->|"cycle"| watchdog
    bot -.->|"layer violation (15 refs)"| api
    mihomo --> system
    routing --> system
```

- **18 Verified 2-Node Backend Circular Dependencies**:
  - `api` ↔ `adguard`, `auth`, `fleet`, `free_sub`, `transaction`, `updater`, `watchdog`, `zapret` (**8 cycles**)
  - `config` ↔ `mihomo`, `routing`, `vkturn`, `whitelist_tags` (**4 cycles**)
  - `routing` ↔ `transaction`, `vkturn`, `watchdog` (**3 cycles**)
  - `failover` ↔ `watchdog`, `free_sub` ↔ `speedtest`, `transaction` ↔ `watchdog` (**3 cycles**)
- **9 Backend Layer Boundary Violations** (non-`main`/non-`api` modules importing `crate::api`):
  - `watchdog.rs` (17 refs), `bot.rs` (15 refs), `free_sub/mod.rs` (13 refs), `zapret.rs` (13 refs — `nfqws` arg builders live in `api/zapret/` instead of `zapret.rs`), `transaction.rs` (8 refs), `adguard/{service,yaml}.rs` (6 refs), `fleet/{agent,apply}.rs` (2 refs), `auth.rs` (1 ref), `updater.rs` (1 ref).
  - **Root cause**: Shared infrastructure primitives (`atomic_write_file`, `sync_parent_dir`, `verify_sha256_*`, `safe_extract_targz_*`, `resolve_active_dns_port`, `sync_full_tunnel_modes`, `nfqws` builders) are misplaced inside `backend/src/api/`.

### 3.2 Frontend Architecture Graph
```mermaid
flowchart LR
    index["index.html -> main.tsx"] --> App["App.tsx (597 LOC, FanOut=28)"]
    App --> Tabs["13 Lazy Tabs + Dashboard/Header/FleetBanner/LoginModal"]
    App --> Modals["4 Lazy Modals"]
    Tabs --> SubComp["Feature Sub-Components (servers/settings/vkturn/zapret/gaming/ui)"]
    Tabs --> Hooks["hooks/useUpdateCheck.ts"]
    Tabs --> API["api.ts (FanIn=46, 100% of HTTP)"]
    SubComp --> API
    Tabs --> Utils["utils/* & constants/presets.ts"]
    API --> Types["types.ts (1,574 LOC, FanIn=55)"]
    Utils --> Types
    Tabs --> Types
```

- **Frontend Graph Health**: **0 circular dependencies**, **0 unresolved imports**, **0 layer violations**, and **0 direct `fetch()`/`XHR`/`sendBeacon` calls outside `src/api.ts`**.
- **Dead Production Module**: `frontend/src/utils/geo.ts` (123 LOC, contains hardcoded `DE: 'Германия'`, `GB: 'Великобритания'`) has **fan-in = 0** in production (imported only by `geo.test.ts`).
- **Path Convention Inconsistency**: `AdGuard.tsx` passes leading slashes (`/adguard/...`, 17 calls) while all other callers omit them (`api.ts:82` normalizes via `.replace(/^\/+/, '')`).

### 3.3 God-Modules & Monolith Hotspots

| Side | Module / File | Size | Fan-In / Fan-Out | Notes |
| --- | --- | ---: | --- | --- |
| Backend | `backend/src/api/` (22 files) | 27,014 LOC | 10 / 27 | Mixes HTTP transport, business workflows & atomic file I/O; 8 cycles |
| Backend | `backend/src/free_sub/mod.rs` | 7,683 LOC | 2 / 13 | Largest single file in repo; 18 global statics |
| Backend | `backend/src/updater.rs` | 4,832 LOC | — | OTA self-update + Mihomo releases; 14 global statics |
| Backend | `backend/src/mihomo.rs` | 3,887 LOC | 13 / — | Clash API + YAML generation; cycle with `config` |
| Backend | `backend/src/watchdog.rs` | 3,786 LOC | — / 13 | 17 refs into `crate::api`; 3 cycles |
| Backend | `backend/src/config.rs` | 2,947 LOC | 21 / — | Central schema hub; 4 cycles |
| Backend | `backend/src/system.rs` | 2,812 LOC | 15 / 0 | Clean leaf, high LOC |
| Backend | `backend/src/transaction.rs` | 2,261 LOC | 10 / — | Commit-confirmed TX + seal policy; 3 cycles |
| Frontend | `frontend/src/components/AdGuard.tsx` | 1,627 LOC | — | Largest React component |
| Frontend | `frontend/src/components/Dashboard.tsx` | 1,596 LOC | — / 13 | 4 polling intervals |
| Frontend | `frontend/src/types.ts` | 1,574 LOC | 55 / 0 | Single global DTO monolith |
| Frontend | `frontend/src/components/ConnectionsViewer.tsx` | 1,391 LOC | — | Monolithic live table |
| Frontend | `frontend/src/components/Zapret.tsx` | 1,352 LOC | — / 9 | Orchestrates 7 sub-sections |
| Frontend | `frontend/src/components/Servers.tsx` | 1,317 LOC | — / 13 | High fan-out + sessionStorage ping cache |
| Frontend | `Whitelist.tsx` / `FailoverSection.tsx` / `Devices.tsx` / `Gaming.tsx` / `Settings.tsx` / `Header.tsx` | 1,002–1,229 LOC each | Settings FO=18 | 6 additional `>1,000` LOC UI monoliths |

---

## 4. Data Flow, Trust Boundaries & Shared State

### 4.1 Backend Trust Boundaries
1. **HTTP / WebSocket (`/api/*`, `/clash/*`, `/patch`, `/api/logs/ws`)** (`auth.rs:814-920+`):
   - `host_header_policy` (`is_legitimate_host`: loopback, RFC1918, link-local, ULA, `localhost`, `router`, `my.keenetic.net`, `*.lan`, `*.local`) runs on all `/api/`, `/clash/`, `/patch` requests before auth (DNS-rebinding protection).
   - Early public (no session): `/patch`, `/api/antigravity/fix.cmd`, `/api/flow/extension.zip`; token-exempt: `/api/auth/login`, `/api/auth/status`, `/api/health`.
   - WebSocket CSWSH guard (`auth.rs:850-878`): strict `Origin` scheme+host+port match.
   - CSRF guard on mutations (`POST/PUT/DELETE/PATCH`): `Origin`/`Referer` check or `X-Requested-With: XMLHttpRequest` / signed `X-CSRF-Token`.
   - Auth: PBKDF2-HMAC-SHA256 (100k iterations), HMAC-SHA256 `xr_session` HttpOnly/SameSite=Strict cookie (24h TTL), 5/min IP rate limit, persisted `revoked_tokens.json` (`0o600`). Auth is **disabled by default** (`auth.enabled = false`).
2. **Mihomo Reverse Proxy (`/clash/{*path}`)**: Validates loopback-only `cfg.mihomo.host`, 4 MiB body cap, blocks streaming paths including percent-encoded traversal.
3. **External HTTP / Subscriptions / Updates / Fleet (`safe_http.rs`, `ru_cloud.rs`, `subscription_parser.rs`)**: `validate_public_url` + DNS pre-resolution blocks loopback/RFC1918/CGNAT/Fake-IP (`198.18.0.0/15`)/ULA/link-local (max 5 redirects). Fleet manifests verified via Ed25519 (`ring`) against `trusted_keys` / `XKEEN_FLEET_PUBKEYS`.
4. **KeeneticOS RCI (`rci.rs`)**: Local HTTP/HTTPS to `127.0.0.1:79` using `X-Ndma-Tkn` (`/opt/etc/xkeen/xkeen.json`) or MD5/SHA256 challenge auth.
5. **OS / Shell / Netfilter (`Command::new`)**: 22 modules invoke external binaries (`sh`, `ip`, `ipset`, `iptables`/`ip6tables`, `iptables-save`, `S51zapret`, `S05xkeen`, `csqtt-client`, `mihomo`, etc.). Netfilter writes serialized via `system::NETFILTER_ASYNC_LOCK`.
6. **Files / Configs**: Atomic write (`tmp + fsync + rename + dir fsync`, `0o600` for secrets). `fleet.sealed` enforced by `transaction::validate_seal_policy` (`INV-5`).

### 4.2 Backend Shared State & Lock Hierarchy
- **`AppState` (`main.rs:118-139`)**: `config: Arc<RwLock<Arc<AppConfig>>>` (mutated exclusively via `AppState::*update_config*` or `transaction.rs`, enforced by `architecture_invariant_tests` in `main.rs:1526`), `config_path`, `http`, `failover_log`, `antigravity`, `vkturn`, `multiwan`.
- **Canonical Lock Order (`I3`)**: `config_lock` → `routing_lock` → `zapret_lock` → `speedtest_lock` (`AppState::lock_config_and_routing` enforces first two).
- **Global Statics (~75+ across crate)**: Concentrated in `traffic.rs`/`direct_traffic.rs` (23), `free_sub/mod.rs` (18), `failover/*` (16), `updater.rs` (14), `watchdog.rs` (7), `mihomo.rs` (7), `api/zapret/diagnostics.rs` (6), `rci.rs` (5), `logger.rs` (5), `auth.rs` (3), `override_sync.rs` (3), `system.rs` (2), `adguard/service.rs` (2), plus `transaction.rs`, `fleet/agent.rs`, `routing/policy_isolation.rs`.

### 4.3 Frontend State & Trust Boundaries
- **State Architecture**: **0 React Contexts**. Uses prop drilling from `App.tsx`, **13 `window` CustomEvents** (`xr:refresh-status`, `xr:data-changed`, `xr:auth-required`, `xr:auth-status-changed`, `xr:adguard-protection-changed`, `xr:switch-tab`, `xr:open-{mihomo,update,zapret}-modal`, `xr:focus-search`, `xr:ping-all`, `xr:servers-ready`, `xr:zapret-updated`), and **4 module-level mutable singletons** (`api.ts:68` `inflightPosts`, `hooks/useUpdateCheck.ts:22-30` ref-counted 15-min poller, `utils/dirtyGuard.ts:3-4` `useSyncExternalStore` registry, `App.tsx:84` `toastSeq`).
- **API Response Validation Gap**: `api.ts:21-66` enforces `X-Requested-With`, `same-origin`, 30s timeout, JSON `Content-Type`, and `ApiEnvelope.success === true`, but runtime schema validation (`validateEndpointData`) covers only **9 endpoints**; the remaining **163 endpoints** use unchecked TypeScript casts (`env.data as T`).
- **Browser Storage (11 keys)**: 9 `localStorage` keys (`xr_theme`, `xr_zapret_last_check`, `xr_servers_view`, `xr_servers_hide_offline`, `xkeen_last_ping_check`, `xkeen_tg_chat_id`, `SUBTAB_STORAGE_KEY`, `SERVERS_COLUMNS_KEY`, `xr_dash_pings_${serverId}`) + 2 `sessionStorage` keys (`xr_pings_${serverId}`, `xr_dash_pings_${serverId}`). Legacy `xkeen_tg_bot_token` is actively purged (`Settings.tsx:168,307`).
- **File Upload & Clipboard & XSS**: 1 file upload (`SystemSettingsCards.tsx:614`, `.xkbak/.tar.gz/.tar/.zip` → `validateAndParseBackupPayload`). Clipboard uses `utils/clipboard.ts` in 6 files, but `VkTurnAuthTab.tsx:257` and `VkTurnLogsTab.tsx:42` call `navigator.clipboard?.writeText(...)` directly, bypassing the HTTP-LAN `execCommand` fallback. **0 occurrences** of `dangerouslySetInnerHTML`, `.innerHTML`, `eval()`, or `new Function()`.

---

## 5. Contracts & External Dependencies

### 5.1 HTTP / WebSocket API Contract
- **Backend (`backend/src/api/router.rs:1-262`)**: **142 route bindings** across 10 functional groups + `/api/{*path}` 404 JSON + SPA fallback:
  - Auth (5), System & Fleet (13), Servers/Whitelist/Flow (25), Devices/Policies/Routing/Domains/DNS/Schedules (19), Config/Backups/Settings (18), Failover/Notifications/Providers/Free-Sub (25), Logs & Updates (11 incl. `/api/logs/ws`), Diagnostics/AGY/Xbox/Clash/AdBlock/Connections/Traffic/Rules (21), Zapret/VK-Turn/Multi-WAN (30), Gaming & AdGuard (24).
- **Frontend (`frontend/src/`)**: **172 unique static API call sites** across 36 top-level prefixes (largest: `/adguard` 18, `/providers` 16, `/vkturn` 16, `/whitelist` 8, `/devices` 7, `/multiwan` 7, `/zapret` 7). Only whitelist detector and `vkturn` have typed wrappers in `api.ts:219-455`; all other domains call `apiGet/apiPost/apiPut/apiDelete` directly.

### 5.2 Configuration Files & Environment Variables
- **Config Formats**: `config.json` (`AppConfig`, 34 top-level `#[serde(default)]` sections), Mihomo `config.yaml` (`# --- AUTO-*-BEGIN/END ---` marker blocks), `AdGuardHome.yaml`, Zapret `/opt/etc/zapret/config` (`S51zapret`), Keenetic `/opt/etc/xkeen/xkeen.json`, NDM hooks `/opt/etc/ndm/netfilter.d/`, Fleet state/manifest JSON, `revoked_tokens.json`, quarantine JSON.
- **ENV Variables**:
  - Compile-time: `XKEEN_ROUTE_VERSION` (`main.rs:48`), `XKEEN_FLEET_PUBKEYS` (`fleet/manifest.rs:26`), `CARGO_PKG_VERSION`, `OUT_DIR` (`build.rs:50`, embeds last 3 release sections of `DEVELOPMENT.md`).
  - Runtime: `XKEEN_ROUTE_PORT` (`fleet/mod.rs:453`), `SAFE_PATHS=/tmp/xkeen-route` (`main.rs:223`), `XR_API_TARGET` (`frontend/vite.config.ts`, dev proxy default `http://127.0.0.1:1001`).

### 5.3 Dependencies & Build/Embed Contract
- **Backend (`backend/Cargo.toml`)**: Rust 2021, features `default`/`lite`, size-optimized release profile (`opt-level="z"`, `lto=true`, `strip=true`, `panic="abort"`). Key crates: `axum 0.8` (`ws`), `tokio 1`, `reqwest 0.12` (`rustls-tls-webpki-roots`), `rust-embed 8`, `ring 0.17` (requires nightly `-Z build-std` cross-compile care on `mipsel`), `portable-atomic 1` (64-bit atomics on 32-bit `mipsel`/`armv7`), `libc 0.2` (unix TUN/SCM_RIGHTS), `md-5 0.10` (**cryptographically broken** — isolated to legacy KeeneticOS RCI challenge auth in `rci.rs`).
- **Frontend (`frontend/package.json`)**: Ultra-lean stack — 2 runtime deps (`react ^18.3.1`, `react-dom ^18.3.1`), 7 dev deps (`@types/react`, `@types/react-dom`, `@vitejs/plugin-react`, `happy-dom`, `typescript ^5.6.3`, `vite ^5.4.11`, `vitest ^2.1.9`). Zero unused or conflicting deps.
- **TypeScript & Vite**: `tsconfig.json` has `strict: true`, `noUnusedLocals: true`, `noUnusedParameters: true`, `noFallthroughCasesInSwitch: true` (does not enable `noUncheckedIndexedAccess` or `exactOptionalPropertyTypes`). `vite.config.ts` splits `vendor: ['react', 'react-dom']`, `sourcemap: false`, uses `// @ts-ignore vitest config` on line 26.
- **RustEmbed Contract (`backend/src/frontend.rs:6-160`)**: Embeds `../frontend/dist` at compile time. Resolution priority: (1) embedded `Assets::get(path)` → (2) `assets/` prefix/unprefix fallback in `Assets` → (3) disk fallback `/opt/share/xkeen-route/dist` (with `canonicalize` traversal guard) → (4) 404 for missing non-HTML static files → (5) SPA `index.html`. Special exception: `api/servers/mod.rs:1034-1057` checks disk `/opt/share/xkeen-route/dist/flow-unlock-extension.zip` *before* embedded `Assets`.
- **CI/CD (`.github/workflows/`)**: `ci.yml` (Node 20 Vitest+build → `frontend/dist` → `cargo fmt --check` advisory, `cargo clippy --no-deps`, `cargo test --bin xkeen-route` full + `--features lite`), `build.yml` (`arm64-v8a`, `armv7-v7a`, `mipsel` cross-compile + GitHub Release), `csqtt-core.yml` (ARM64 musl `csqtt-client` via `cargo-zigbuild@0.24.1` + `ziglang==0.14.1`).

---

## 6. Exact Baseline Metrics & Known Open Backlog

### 6.1 Git & Workspace State (Verified by `@gatekeeper` #9)
- **Branch / HEAD**: `dev` (`dev...origin/dev [ahead 1]`), HEAD `935f77978b03ae4e9cefb991889d04d75deb7d01` (`v1.18.1-beta.14`).
- **Uncommitted Working Tree**: **31 modified tracked files** (`+955 / -244` lines: `29` in `backend/src/` + `2` in `frontend/src/` — `UpdateModal.tsx`, `useUpdateCheck.ts`), all preserved untouched. Key scope: `/api/health` (`NR-01`), `clash_proxy.rs` percent-encoded traversal (`BR-25`), atomic NDM hooks in `adguard/iptables.rs` & `api/routing/gaming.rs` (`NR-07`), `updater.rs` (+229L), `vkturn/health.rs` (+186L).

### 6.2 Automated Verification Baseline

| Suite | Command | Status | Exact Results |
| --- | --- | --- | --- |
| **Backend Rust Tests (default)** | `cargo test -j 2` (`--bin xkeen-route`, `rustc 1.99.0`, Windows host) | **FAIL** (exit `101`) | **1,095 total** — **1,094 passed**, **1 failed**, **0 ignored**, **0 measured** (`74.67s`). Failing test: `api::servers::tests::regression_ping_servers_skips_ignored_canary_and_pools_network` at `src/api/servers/mod.rs:1688:9` (`pool PROXY must inherit active leaf delay without network storm`: `left: Some(-1)`, `right: Some(85)`). |
| **Backend Rust Tests (`lite`)** | `cargo test --features lite -j 2` (`--bin xkeen-route`) | **FAIL** (exit `101`) | **1,095 total** — **1,094 passed**, **1 failed**, **0 ignored**, **0 measured** (`75.86s`, 0 compiler warnings on fresh test compile). Identical failure (`api::servers::tests::regression_ping_servers_skips_ignored_canary_and_pools_network`). |
| **Backend Clippy** | `cargo clippy --all-targets --no-deps -j 2` (`clippy 0.1.99`) | **PASS** (exit `0`) | **5 warnings** (`2m 09s`): **4 × `dead_code`** on bin target (Windows host vs `cfg(unix)` callers: `api/clash_proxy.rs:85` `normalize_clash_path`, `api/routing/gaming.rs:1649` `build_ndm_netfilter_hook_content`, `updater.rs:1673` `build_flash_safe_update_script`, `system.rs:128` `parse_proc_mounts_is_usb_storage`) + **1 × `clippy::field_reassign_with_default`** on test target (`vkturn/tunnel.rs:1888`). |
| **Frontend TypeScript** | `npx tsc --noEmit` | **PASS** (exit `0`) | **0 errors**, **0 warnings** |
| **Frontend Linter** | *(none configured)* | **N/A** | No lint script in `frontend/package.json` |
| **Frontend Unit Tests** | `npm test` (`vitest run`) | **PASS** (exit `0`) | **59/59 files passed**, **444/444 tests passed**, 0 failed, 0 skipped (`40.11s`; stderr has non-fatal React `act(...)` warnings) |
| **Frontend Production Build** | `npm run build` (`tsc && vite build`) | **PASS** (exit `0`) | `125` modules transformed in `4.61s`, 0 errors/warnings; `frontend/dist/` = `37` files, **1,412,695 bytes** (~1.35 MiB). Largest assets: `index.css` 189.90 kB (gzip 32.11 kB), `Settings.js` 169.10 kB, `vendor.js` 140.87 kB, `index.js` 135.18 kB, `Servers.js` 109.56 kB. |
| **Python / Repo Tests** | `pytest` | **N/A** | No `pytest` suite or `conftest.py` in `xkeen-ui-ext-main`; `tests/` holds 3 Fleet golden fixtures; sole `.py` script is standalone `scripts/verify-whitelist-routing-adversarial.py`. |

*(Note: `hermes-pc` `192.168.2.118:22` was offline/unreachable from laptop `192.168.2.48/24`; local `-j 2` Rust baseline was executed with explicit user authorization per #11.)*

### 6.3 Open Backlog from `docs/REWORK_FIRST.md`
- **Resolved (Wave 1, 2026-12-25)**: Step 0, Step 1 (7 bugs + 9 warnings), Step 2 (57 audited items + 5 reopened + 1 partial), and 6 stand findings (2026-11-30).
- **Still Open / Blocked**:
  - **6 partially fixed items awaiting user decision**: bugs `11, 31, 38, 45, 69, 115` (`REWORK_FIRST.md:125`).
  - **51 unstarted Step 3 audit items**: `16, 18, 19, 20, 21, 22, 23, 34, 35, 40, 42, 43, 46, 47, 48, 49, 50, 52, 53, 54, 55, 60, 63, 65, 66, 74, 75, 78, 79, 87, 99, 100, 101, 104, 105, 106, 107, 112, 113, 117, 121, 123, 124, 126, 127, 129, 132, 137, 138, 139, 140` (`REWORK_FIRST.md:133`).
