# Phase 2 — Atomic 4-Wave Refactor & Remediation Plan (`xkeen-ui-ext-main`)

> **Generated:** 2026-12-29 | **Owner:** `@mapper` | **Scope:** All **242** canonical defects from [`03_BUG_REGISTER.md`](file:///c:/Users/internet/Desktop/xkeen%20route/xkeen-ui-ext-main/docs/audit/03_BUG_REGISTER.md)
> **Swarm Execution Rule:** Within every wave, **1 writing worker = 1 disjoint file set** (zero overlapping file writes). Only `@gatekeeper` runs full `cargo test` / `cargo clippy` / `npm run build` / `vitest` verification after wave integration.

## Wave Overview

| Wave | Focus | Total Bugs | P0 | P1 | P2 | P3 | Worker Slices |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| **Wave 1** | Critical Safety (All P0 + P1 + Failing Baseline Test) | **117** | 4 | 112 | 1 | 0 | 9 |
| **Wave 2** | Resilience, Concurrency & Trust Boundaries | **80** | 0 | 0 | 80 | 0 | 8 |
| **Wave 3** | Core Architecture, Decomposition & Dead Code Cleanup | **22** | 0 | 0 | 8 | 14 | 7 |
| **Wave 4** | Performance, Strict Types, Zero Warnings & Polish | **23** | 0 | 0 | 12 | 11 | 7 |
| **TOTAL** | **All 4 Waves** | **242** | **4** | **112** | **101** | **25** | — |

---

## Wave 1 — Critical Safety (All P0 + P1 + Failing Baseline Test)

- **Defect Count:** **117**
- **Regression Risk:** High (touches security boundaries, shell/iptables generation, failover boot crash, OTA staging, and core UI state mutations). Mitigated by TDD reproducing tests before every fix and strict disjoint file ownership.
- **Definition of Done:**
  - All 4 `P0` defects (`BUG-001`..`BUG-004`) resolved with reproducing unit/integration tests.
  - All 112 `P1` defects resolved with reproducing tests.
  - Baseline failing test `api::servers::tests::regression_ping_servers_skips_ignored_canary_and_pools_network` (`BE-API-001`) fixed and passes 10 consecutive parallel runs.
  - `cargo test -j 2` (default & `--features lite`): **100% PASS, 0 failed**.
  - `npx tsc --noEmit`, `npm test` (Vitest), and `npm run build`: **100% PASS, 0 failed**.
  - Zero breaking changes to `/api/*` JSON contracts, `config.json` schema, or `data-testid` attributes.

### Disjoint Per-Worker Slices

#### `slice-be-api` (8 bugs — P1:7, P2:1)
- **Bug IDs:** `BUG-005`, `BUG-006`, `BUG-007`, `BUG-008`, `BUG-009`, `BUG-010`, `BUG-110`, `BUG-161`
- **Exclusive File Ownership (7 files):** `backend/src/api/dns_adguard.rs`, `backend/src/api/domains.rs`, `backend/src/api/servers/mod.rs`, `backend/src/api/system_ssh.rs`, `backend/src/api/tests.rs`, `backend/src/api/zapret/diagnostics.rs`, `backend/src/api/zapret/presets.rs`

#### `slice-be-core-services` (16 bugs — P0:2, P1:14)
- **Bug IDs:** `BUG-001`, `BUG-002`, `BUG-011`, `BUG-012`, `BUG-030`, `BUG-036`, `BUG-037`, `BUG-038`, `BUG-039`, `BUG-073`, `BUG-074`, `BUG-075`, `BUG-076`, `BUG-078`, `BUG-079`, `BUG-096`
- **Exclusive File Ownership (13 files):** `backend/src/antigravity.rs`, `backend/src/cdn_discovery.rs`, `backend/src/config.rs`, `backend/src/mihomo.rs`, `backend/src/override_sync.rs`, `backend/src/ru_cloud.rs`, `backend/src/safe_http.rs`, `backend/src/speedtest.rs`, `backend/src/system.rs`, `backend/src/traffic.rs`, `backend/src/transaction.rs`, `backend/src/watchdog.rs`, `backend/src/zapret.rs`

#### `slice-be-routing-failover` (19 bugs — P0:1, P1:18)
- **Bug IDs:** `BUG-004`, `BUG-013`, `BUG-031`, `BUG-032`, `BUG-033`, `BUG-034`, `BUG-035`, `BUG-040`, `BUG-041`, `BUG-042`, `BUG-043`, `BUG-044`, `BUG-077`, `BUG-080`, `BUG-097`, `BUG-098`, `BUG-099`, `BUG-100`, `BUG-115`
- **Exclusive File Ownership (12 files):** `backend/src/failover/mod.rs`, `backend/src/failover/probe.rs`, `backend/src/failover/quarantine.rs`, `backend/src/failover/scoring.rs`, `backend/src/failover/switcher.rs`, `backend/src/routing/dns_redirect.rs`, `backend/src/routing/ipset.rs`, `backend/src/routing/iptables.rs`, `backend/src/routing/policy_isolation.rs`, `backend/src/routing/policy_routing.rs`, `backend/src/routing/presets.rs`, `backend/src/routing/validator.rs`

#### `slice-be-net-subsystems` (27 bugs — P1:27)
- **Bug IDs:** `BUG-019`, `BUG-020`, `BUG-021`, `BUG-022`, `BUG-023`, `BUG-024`, `BUG-025`, `BUG-049`, `BUG-050`, `BUG-051`, `BUG-052`, `BUG-053`, `BUG-054`, `BUG-055`, `BUG-056`, `BUG-057`, `BUG-058`, `BUG-059`, `BUG-083`, `BUG-084`, `BUG-085`, `BUG-104`, `BUG-105`, `BUG-106`, `BUG-107`, `BUG-112`, `BUG-113`
- **Exclusive File Ownership (15 files):** `backend/src/adguard/iptables.rs`, `backend/src/adguard/mod.rs`, `backend/src/adguard/service.rs`, `backend/src/adguard/yaml.rs`, `backend/src/multiwan/autotune.rs`, `backend/src/multiwan/discovery.rs`, `backend/src/multiwan/health.rs`, `backend/src/multiwan/mod.rs`, `backend/src/multiwan/routing.rs`, `backend/src/multiwan/scripts/wan_bench.sh`, `backend/src/vkturn/auth.rs`, `backend/src/vkturn/health.rs`, `backend/src/vkturn/mod.rs`, `backend/src/vkturn/subscriptions.rs`, `backend/src/vkturn/tunnel.rs`

#### `slice-be-ota-freesub` (16 bugs — P0:1, P1:15)
- **Bug IDs:** `BUG-003`, `BUG-014`, `BUG-015`, `BUG-016`, `BUG-017`, `BUG-018`, `BUG-045`, `BUG-046`, `BUG-047`, `BUG-048`, `BUG-081`, `BUG-082`, `BUG-101`, `BUG-102`, `BUG-103`, `BUG-111`
- **Exclusive File Ownership (6 files):** `backend/src/fleet/agent.rs`, `backend/src/fleet/apply.rs`, `backend/src/fleet/manifest.rs`, `backend/src/free_sub/mod.rs`, `backend/src/updater.rs`, `tools/fleet-sign/src/main.rs`

#### `slice-fe-app-ui` (20 bugs — P1:20)
- **Bug IDs:** `BUG-026`, `BUG-060`, `BUG-061`, `BUG-062`, `BUG-063`, `BUG-064`, `BUG-065`, `BUG-066`, `BUG-086`, `BUG-087`, `BUG-088`, `BUG-089`, `BUG-090`, `BUG-091`, `BUG-092`, `BUG-093`, `BUG-094`, `BUG-095`, `BUG-108`, `BUG-109`
- **Exclusive File Ownership (19 files):** `frontend/src/components/AdGuard.tsx`, `frontend/src/components/ConnectionsViewer.tsx`, `frontend/src/components/DeviceRoutingModal.tsx`, `frontend/src/components/Devices.tsx`, `frontend/src/components/Gaming.tsx`, `frontend/src/components/Header.tsx`, `frontend/src/components/LogsViewer.tsx`, `frontend/src/components/MihomoCoreModal.tsx`, `frontend/src/components/Settings.tsx`, `frontend/src/components/UpdateModal.tsx`, `frontend/src/components/Whitelist.tsx`, `frontend/src/components/Zapret.tsx`, `frontend/src/components/ZapretCoreModal.tsx`, `frontend/src/components/servers/ServerList.tsx`, `frontend/src/components/settings/SecurityCard.tsx`, `frontend/src/components/settings/SystemSettingsCards.tsx`, `frontend/src/components/vkturn/VkTurnCoreSettingsTab.tsx`, `frontend/src/utils/antigravity_commands.ts`, `frontend/src/utils/qrCode.ts`

#### `slice-fe-styles` (4 bugs — P1:4)
- **Bug IDs:** `BUG-067`, `BUG-068`, `BUG-069`, `BUG-116`
- **Exclusive File Ownership (5 files):** `frontend/src/styles.css`, `frontend/src/styles/cards-servers.css`, `frontend/src/styles/devices-whitelist.css`, `frontend/src/styles/telemetry-settings-modals.css`, `frontend/src/styles/telemetry-viewers.css`

#### `slice-fe-tests` (3 bugs — P1:3)
- **Bug IDs:** `BUG-070`, `BUG-071`, `BUG-072`
- **Exclusive File Ownership (3 files):** `frontend/src/App.test.tsx`, `frontend/src/components/Zapret.test.tsx`, `frontend/src/quota_and_provider_chain.test.ts`

#### `slice-ops-ci-scripts` (4 bugs — P1:4)
- **Bug IDs:** `BUG-027`, `BUG-028`, `BUG-029`, `BUG-114`
- **Exclusive File Ownership (5 files):** `.github/workflows/build.yml`, `.github/workflows/ci.yml`, `.github/workflows/csqtt-core.yml`, `scripts/router-deadman-switch.sh`, `scripts/safe-server-switch.ps1`

---

## Wave 2 — Resilience, Concurrency & Trust Boundaries

- **Defect Count:** **80**
- **Regression Risk:** Medium (modifies async locking, graceful shutdown, timeouts, rollback paths, and UI polling lifecycles). Mitigated by lock-order invariant tests (`config_lock -> routing_lock -> zapret_lock -> speedtest_lock`) and fake-timer Vitest suites.
- **Definition of Done:**
  - All Wave 2 `P2` Security, Concurrency, ErrorHandling, and Logic defects resolved with tests.
  - Unified `shutdown::global()` cancellation across startup reconcilers and background daemons; zero unguarded polling intervals on hidden tabs.
  - Atomic file writes & bounded streams across all remaining I/O endpoints.
  - Full backend (`default` + `lite`) and frontend test suites **100% PASS**.

### Disjoint Per-Worker Slices

#### `slice-be-api` (20 bugs — P2:20)
- **Bug IDs:** `BUG-117`, `BUG-118`, `BUG-119`, `BUG-120`, `BUG-124`, `BUG-125`, `BUG-126`, `BUG-127`, `BUG-128`, `BUG-129`, `BUG-130`, `BUG-162`, `BUG-163`, `BUG-164`, `BUG-165`, `BUG-166`, `BUG-167`, `BUG-168`, `BUG-186`, `BUG-187`
- **Exclusive File Ownership (15 files):** `backend/src/api/backups.rs`, `backend/src/api/clash_proxy.rs`, `backend/src/api/dns_adguard.rs`, `backend/src/api/fleet.rs`, `backend/src/api/routing/devices.rs`, `backend/src/api/routing/whitelist.rs`, `backend/src/api/servers/mod.rs`, `backend/src/api/servers/subscriptions.rs`, `backend/src/api/status.rs`, `backend/src/api/system_ssh.rs`, `backend/src/api/vkturn.rs`, `backend/src/api/zapret/diagnostics.rs`, `backend/src/auth.rs`, `backend/src/bot.rs`, `backend/src/main.rs`

#### `slice-be-core-services` (9 bugs — P2:9)
- **Bug IDs:** `BUG-131`, `BUG-132`, `BUG-133`, `BUG-134`, `BUG-137`, `BUG-138`, `BUG-170`, `BUG-171`, `BUG-188`
- **Exclusive File Ownership (12 files):** `backend/src/antigravity.rs`, `backend/src/config.rs`, `backend/src/direct_traffic.rs`, `backend/src/logger.rs`, `backend/src/mihomo.rs`, `backend/src/notifications.rs`, `backend/src/rci.rs`, `backend/src/ru_cloud.rs`, `backend/src/subscription_parser.rs`, `backend/src/system.rs`, `backend/src/whitelist_catalog.rs`, `backend/src/zapret.rs`

#### `slice-be-routing-failover` (4 bugs — P2:4)
- **Bug IDs:** `BUG-135`, `BUG-136`, `BUG-139`, `BUG-169`
- **Exclusive File Ownership (10 files):** `backend/src/failover/history.rs`, `backend/src/failover/mod.rs`, `backend/src/failover/quarantine.rs`, `backend/src/failover/scoring.rs`, `backend/src/routing/dns_redirect.rs`, `backend/src/routing/ipset.rs`, `backend/src/routing/iptables.rs`, `backend/src/routing/policy_routing.rs`, `backend/src/routing/presets.rs`, `backend/src/routing/validator.rs`

#### `slice-be-net-subsystems` (3 bugs — P2:3)
- **Bug IDs:** `BUG-122`, `BUG-172`, `BUG-173`
- **Exclusive File Ownership (4 files):** `backend/src/multiwan/mod.rs`, `backend/src/vkturn/auth.rs`, `backend/src/vkturn/health.rs`, `backend/src/vkturn/tunnel.rs`

#### `slice-be-ota-freesub` (5 bugs — P2:5)
- **Bug IDs:** `BUG-121`, `BUG-140`, `BUG-189`, `BUG-190`, `BUG-191`
- **Exclusive File Ownership (5 files):** `backend/src/fleet/mod.rs`, `backend/src/fleet/ota.rs`, `backend/src/free_sub/embedded_vpn_seed.txt`, `backend/src/free_sub/embedded_whitelist_seed.txt`, `backend/src/free_sub/mod.rs`

#### `slice-fe-app-ui` (34 bugs — P2:34)
- **Bug IDs:** `BUG-123`, `BUG-141`, `BUG-142`, `BUG-143`, `BUG-144`, `BUG-145`, `BUG-146`, `BUG-148`, `BUG-149`, `BUG-150`, `BUG-151`, `BUG-152`, `BUG-153`, `BUG-154`, `BUG-155`, `BUG-156`, `BUG-157`, `BUG-158`, `BUG-159`, `BUG-174`, `BUG-175`, `BUG-176`, `BUG-177`, `BUG-178`, `BUG-179`, `BUG-180`, `BUG-181`, `BUG-182`, `BUG-183`, `BUG-192`, `BUG-193`, `BUG-195`, `BUG-196`, `BUG-197`
- **Exclusive File Ownership (32 files):** `frontend/public/flow-unlock-extension.zip`, `frontend/public/flow-unlock-extension/{background.js`, `frontend/src/App.tsx`, `frontend/src/api.ts`, `frontend/src/components/AdGuard.tsx`, `frontend/src/components/Antigravity.tsx`, `frontend/src/components/ConfigEditor.tsx`, `frontend/src/components/ConnectionsViewer.tsx`, `frontend/src/components/Dashboard.tsx`, `frontend/src/components/DeviceRow.tsx`, `frontend/src/components/DeviceScheduleModal.tsx`, `frontend/src/components/Devices.tsx`, `frontend/src/components/Gaming.tsx`, `frontend/src/components/NumberInput.tsx`, `frontend/src/components/OutboundGeneratorModal.tsx`, `frontend/src/components/PresetCatalogModal.tsx`, `frontend/src/components/RulesViewer.tsx`, `frontend/src/components/SelfDiagnosticsCard.tsx`, `frontend/src/components/ShareNodeModal.tsx`, `frontend/src/components/TaskManager.tsx`, `frontend/src/components/TrafficGraph.tsx`, `frontend/src/components/XboxDns.tsx`, `frontend/src/components/Zapret.tsx`, `frontend/src/components/servers/FreeSubPoolSubmenu.tsx`, `frontend/src/components/vkturn/VkTurnAuthTab.tsx`, `frontend/src/components/vkturn/VkTurnLogsTab.tsx`, `frontend/src/hooks/useUpdateCheck.ts`, `frontend/src/types.ts`, `frontend/src/utils/backupPayload.ts`, `frontend/src/utils/nodeParser.ts`, `frontend/src/utils/version.ts`, `frontend/src/utils/yamlValidator.ts`

#### `slice-fe-tests` (1 bugs — P2:1)
- **Bug IDs:** `BUG-185`
- **Exclusive File Ownership (2 files):** `frontend/src/utils/geo.test.ts`, `frontend/vite.config.ts`

#### `slice-ops-ci-scripts` (4 bugs — P2:4)
- **Bug IDs:** `BUG-147`, `BUG-160`, `BUG-184`, `BUG-194`
- **Exclusive File Ownership (3 files):** `.github/workflows/csqtt-core.yml`, `scripts/build-csqtt-core.sh`, `scripts/fix_gate.sh`

---

## Wave 3 — Core Architecture, Decomposition & Dead Code Cleanup

- **Defect Count:** **22**
- **Regression Risk:** Medium-High (structural module splits, breaking 18 circular dependencies and 9 `core -> api` layer violations, removing orphan files). Mitigated by preserving `pub use` re-exports during splits and running full build/tests after every slice.
- **Definition of Done:**
  - Shared primitives (`atomic_write_file`, `sync_parent_dir`, `verify_sha256_*`, `nfqws` arg builders) extracted out of `backend/src/api/` — **0 non-`main`/non-`api` modules importing `crate::api`**.
  - God-modules decomposed (`free_sub/mod.rs`, `updater.rs`, `vkturn/health.rs`, `api/zapret/diagnostics.rs`, `ConnectionsViewer.tsx`, `Header.tsx`, 4 >1,000 LOC CSS monoliths).
  - Dead code removed (`frontend/src/utils/geo.ts`, unused Rust functions/constants) and untracked/tracked Dead/Orphan artifacts cleaned (`backend/dist/*`, `backend/test.json`, `backend/xkeen-route.quarantine.json`).
  - All `include_str!` source-grep tests migrated or preserved cleanly; full test suites **100% PASS**.

### Disjoint Per-Worker Slices

#### `slice-be-api` (3 bugs — P3:3)
- **Bug IDs:** `BUG-229`, `BUG-238`, `BUG-239`
- **Exclusive File Ownership (7 files):** `backend/src/api/clash_proxy.rs`, `backend/src/api/routing/gaming.rs`, `backend/src/api/system_ssh.rs`, `backend/src/api/tests.rs`, `backend/src/api/vkturn.rs`, `backend/src/api/zapret/diagnostics.rs`, `backend/src/main.rs`

#### `slice-be-core-services` (3 bugs — P2:2, P3:1)
- **Bug IDs:** `BUG-214`, `BUG-230`, `BUG-215`
- **Exclusive File Ownership (8 files):** `backend/src/antigravity.rs`, `backend/src/failover/tests.rs`, `backend/src/override_sync_tests.rs`, `backend/src/ru_cloud.rs`, `backend/src/system.rs`, `backend/src/transaction.rs`, `backend/src/watchdog.rs`, `backend/src/zapret.rs`

#### `slice-be-routing-failover` (1 bugs — P3:1)
- **Bug IDs:** `BUG-231`
- **Exclusive File Ownership (7 files):** `backend/src/failover/mod.rs`, `backend/src/failover/switcher.rs`, `backend/src/notifications.rs`, `backend/src/routing/ipset.rs`, `backend/src/routing/iptables.rs`, `backend/src/routing/mod.rs`, `backend/src/routing/validator.rs`

#### `slice-be-net-subsystems` (3 bugs — P2:2, P3:1)
- **Bug IDs:** `BUG-212`, `BUG-216`, `BUG-233`
- **Exclusive File Ownership (5 files):** `backend/src/adguard/mod.rs`, `backend/src/multiwan/autotune.rs`, `backend/src/multiwan/discovery.rs`, `backend/src/multiwan/routing.rs`, `backend/src/vkturn/tunnel.rs`

#### `slice-be-ota-freesub` (3 bugs — P2:2, P3:1)
- **Bug IDs:** `BUG-210`, `BUG-211`, `BUG-232`
- **Exclusive File Ownership (5 files):** `backend/Cargo.toml`, `backend/Cross.toml`, `backend/build.rs`, `backend/src/free_sub/mod.rs`, `backend/src/updater.rs`

#### `slice-fe-app-ui` (5 bugs — P3:5)
- **Bug IDs:** `BUG-234`, `BUG-235`, `BUG-240`, `BUG-241`, `BUG-242`
- **Exclusive File Ownership (10 files):** `frontend/package-lock.json`, `frontend/src/components/ConnectionsViewer.tsx`, `frontend/src/components/Header.tsx`, `frontend/src/components/Help.tsx`, `frontend/src/components/Servers.tsx`, `frontend/src/components/TaskManager.tsx`, `frontend/src/utils/clipboard.ts`, `frontend/src/utils/csqttLink.ts`, `frontend/src/utils/geo.ts`, `frontend/vite.config.ts`

#### `slice-ops-ci-scripts` (4 bugs — P2:2, P3:2)
- **Bug IDs:** `BUG-213`, `BUG-217`, `BUG-236`, `BUG-237`
- **Exclusive File Ownership (11 files):** `backend/dist/**`, `backend/test.json`, `backend/xkeen-route.config.json`, `backend/xkeen-route.quarantine.json`, `scripts/regression-tests.cjs`, `scripts/verify-milestone2.cjs`, `scripts/verify-milestone3.cjs`, `scripts/verify-milestone4.cjs`, `scripts/verify-milestone5.cjs`, `scripts/verify-milestone6.cjs`, `scripts/verify-whitelist-routing-adversarial.py`

---

## Wave 4 — Performance, Strict Types, Zero Warnings & Polish

- **Defect Count:** **23**
- **Regression Risk:** Low (hot-path optimizations, DTO contract sync, TypeScript strictness, clippy/React `act(...)` cleanup, CSS polish).
- **Definition of Done:**
  - `cargo clippy --all-targets --no-deps -j 2`: **0 warnings** (resolving all 5 baseline warnings including `clash_proxy.rs:85`, `gaming.rs:1649`, `system.rs:128`, `updater.rs:1673`, `vkturn/tunnel.rs:1888`).
  - `frontend/src/`: **0 `as any` / `: any`** in production components and strict DTO sync (`AghStatus`, `api.ts` validation).
  - Vitest suite: **0 React `act(...)` warnings** in stderr; `npx tsc --noEmit` & `npm run build` **0 warnings/errors**.
  - All 242 items in `docs/audit/03_BUG_REGISTER.md` marked `FIXED` + verified.

### Disjoint Per-Worker Slices

#### `slice-be-api` (8 bugs — P2:1, P3:7)
- **Bug IDs:** `BUG-208`, `BUG-218`, `BUG-219`, `BUG-220`, `BUG-221`, `BUG-225`, `BUG-223`, `BUG-228`
- **Exclusive File Ownership (14 files):** `backend/src/api/backups.rs`, `backend/src/api/clash_proxy.rs`, `backend/src/api/dns_adguard.rs`, `backend/src/api/domains.rs`, `backend/src/api/routing/gaming.rs`, `backend/src/api/servers/subscriptions.rs`, `backend/src/api/status.rs`, `backend/src/api/system_ssh.rs`, `backend/src/bot.rs`, `backend/src/frontend.rs`, `frontend/src/api.ts`, `frontend/src/types.ts`, `frontend/src/utils/jitter.ts`, `frontend/src/utils/serversLayout.ts`

#### `slice-be-core-services` (2 bugs — P3:2)
- **Bug IDs:** `BUG-222`, `BUG-226`
- **Exclusive File Ownership (6 files):** `backend/src/config.rs`, `backend/src/error.rs`, `backend/src/mihomo.rs`, `backend/src/override_sync.rs`, `backend/src/rci.rs`, `backend/src/speedtest.rs`

#### `slice-be-routing-failover` (1 bugs — P2:1)
- **Bug IDs:** `BUG-198`
- **Exclusive File Ownership (2 files):** `backend/src/failover/probe.rs`, `backend/src/failover/types.rs`

#### `slice-be-net-subsystems` (5 bugs — P2:4, P3:1)
- **Bug IDs:** `BUG-200`, `BUG-201`, `BUG-206`, `BUG-207`, `BUG-227`
- **Exclusive File Ownership (6 files):** `backend/src/adguard/mod.rs`, `backend/src/vkturn/assets/LICENSE-csqttr.md`, `backend/src/vkturn/health.rs`, `backend/src/vkturn/subscriptions.rs`, `backend/src/vkturn/tests.rs`, `backend/src/vkturn/tunnel.rs`

#### `slice-be-ota-freesub` (2 bugs — P2:2)
- **Bug IDs:** `BUG-199`, `BUG-205`
- **Exclusive File Ownership (1 files):** `backend/src/free_sub/mod.rs`

#### `slice-fe-app-ui` (4 bugs — P2:3, P3:1)
- **Bug IDs:** `BUG-202`, `BUG-203`, `BUG-204`, `BUG-224`
- **Exclusive File Ownership (4 files):** `frontend/src/components/Devices.tsx`, `frontend/src/components/MultiWanWidget.tsx`, `frontend/src/components/Settings.tsx`, `frontend/src/components/ui/HelpTip.tsx`

#### `slice-ops-ci-scripts` (1 bugs — P2:1)
- **Bug IDs:** `BUG-209`
- **Exclusive File Ownership (0 files):** *(cross-cutting / see bug cards)*

