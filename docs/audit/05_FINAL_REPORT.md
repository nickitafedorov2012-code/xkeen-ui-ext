# Phase 5 — Final Engineering Audit & Remediation Report (`xkeen-ui-ext-main`)

> **Generated:** 2026-12-29 | **Version:** `v1.18.1-beta.14` (`dev` @ `935f779`, uncommitted) | **Owner:** `@mapper`
> **Audit Trail:**
> - [`01_PROJECT_MAP.md`](file:///c:/Users/internet/Desktop/xkeen%20route/xkeen-ui-ext-main/docs/audit/01_PROJECT_MAP.md) — Phase 0 Architecture Map & Baseline
> - [`02_FILE_AUDIT_TRACKER.md`](file:///c:/Users/internet/Desktop/xkeen%20route/xkeen-ui-ext-main/docs/audit/02_FILE_AUDIT_TRACKER.md) — 100% File Coverage Tracker (`377/377` auditable files `[DONE]`, `691/691` included files reconciled)
> - [`03_BUG_REGISTER.md`](file:///c:/Users/internet/Desktop/xkeen%20route/xkeen-ui-ext-main/docs/audit/03_BUG_REGISTER.md) — Canonical Bug Register (`242/242` `FIXED + TESTED`, `0 OPEN`)
> - [`04_REFACTOR_PLAN.md`](file:///c:/Users/internet/Desktop/xkeen%20route/xkeen-ui-ext-main/docs/audit/04_REFACTOR_PLAN.md) — 4-Wave Atomic Disjoint Execution Plan

---

## 1. Architecture Before vs After

### 1.1 Backend Layer Boundaries & Circular Dependency Remediation
- **Before (Phase 0):**
  - 9 non-`main`/non-`api` modules imported `crate::api::*` (`watchdog.rs`, `transaction.rs`, `zapret.rs`, `bot.rs`, `free_sub/mod.rs`, `adguard/*`, `fleet/*`, `auth.rs`, `updater.rs`), driving **18 two-node circular dependencies** because shared infrastructure primitives (`atomic_write_file`, `sync_parent_dir`, `nfqws` argument builders, tunnel sync hooks) lived inside `backend/src/api/`.
  - Monolithic files: `free_sub/mod.rs` (7,683 LOC), `updater.rs` (4,832 LOC), `main.rs` (`main()` ~715 LOC), `api/zapret/presets.rs` (duplicate builders), and 4 `dead_code` / 1 `clippy` warning at baseline (peaking at 43 during mid-wave churn).
- **After (Waves 1–4):**
  - Extracted dedicated core infrastructure modules:
    - `backend/src/fs_atomic.rs` — atomic file write (`tmp + fsync + rename + dir fsync`) and parent directory sync.
    - `backend/src/shared_utils.rs` — shared Zapret `nfqws`/`nfqws2` builders, DNS/tunnel sync helpers, and `CoreApiHooks` inversion-of-control registry initialized in `main.rs`.
    - Enforced via `regression_architecture_invariants`: **0 `crate::api::` production imports** remain in `transaction.rs`, `watchdog.rs`, and `zapret.rs`, while preserving 100% of public `api::*` signatures via re-exports.
  - Decomposed God-modules while preserving all external contracts:
    - `backend/src/updater/` split into `updater/checksum.rs`, `updater/version.rs`, and `updater/tests.rs`.
    - `backend/src/free_sub/tests.rs` extracted out of `free_sub/mod.rs`.
    - `backend/src/main.rs` extracted 5 startup background task functions out of `main()`, all wired to `shutdown::global().cancelled()`.
    - Unified duplicate helpers (`is_valid_connection_id`, `redact_adguard_yaml`, `ipv4_in_cidr`).

### 1.2 Frontend Architecture, Type Safety & Repository Hygiene
- **Before (Phase 0):**
  - `59+` occurrences of `catch (e: any)` / `: any` / `as any` across production components and utilities; `as any` / `as never` casts masking DTO drift in tests; `AghStatus` DTO mismatched backend `/api/adguard/status` (`iptables_active` & `watchdog` missing).
  - God-components `Header.tsx` (1,071 LOC) and `ConnectionsViewer.tsx` (1,476 LOC).
  - Dead production module `frontend/src/utils/geo.ts` (containing legacy country labels) + `geo.test.ts`; 6 CSS files containing invalid CP1251 bytes or `U+FFFD` replacement chars; 5 undefined CSS variables; dark/light theme semantic inversions.
  - 23 Dead/Orphan artifacts (`backend/dist/` 18 stale files, tracked `backend/test.json` & `backend/xkeen-route.quarantine.json`, untracked local configs/logs) and 11 broken/scratch scripts under `scripts/`.
- **After (Waves 1–4):**
  - Introduced `frontend/src/utils/errorMessage.ts` (`getErrorMessage(unknown)`) and `frontend/src/test/fixtures.ts` + `frontend/src/test/setup.ts`.
  - Achieved **0 `: any` / `as any`** across all production files in `frontend/src/` (enforced by automated test in `wave4_polish_regressions.test.tsx`).
  - Decomposed `Header.tsx` (→ `header/ServiceStatusPopover.tsx`, `header/VersionPills.tsx`) and `ConnectionsViewer.tsx` (→ `connections/connectionUtils.ts`, `connections/ForceProxyModal.tsx`).
  - Synced `AghStatus` DTO, hardened `api.ts` (`AbortSignal` forwarding, case-insensitive `Content-Type`, critical endpoint non-null checks), de-obfuscated `flow-unlock-extension` JS sources into plain auditable code.
  - Deleted dead `utils/geo.ts` + `geo.test.ts`, removed all 23 Dead/Orphan artifacts and 11 broken legacy scripts, transcoded all 13 CSS files to strict UTF-8 with 0 `U+FFFD`, and updated `.gitignore`.

---

## 2. Closed Defects Summary Table (`242/242` — 100%)

| Wave | Focus | P0 | P1 | P2 | P3 | Total Closed | Verification Gate |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| **Wave 1** | Critical Safety (RCE, Boot Panic, OOM/SSRF, Deadlocks, Baseline Fail) | 4 | 112 | 1 | 0 | **117** | `@gatekeeper` #91, #128 |
| **Wave 2** | Resilience, Concurrency, Shutdown, Validation & Trust Boundaries | 0 | 0 | 80 | 0 | **80** | `@gatekeeper` #159, #174 |
| **Wave 3** | Core Architecture, Decomposition, Layer Decoupling & Dead Code Cleanup | 0 | 0 | 8 | 14 | **22** | `@gatekeeper` #192, #197 |
| **Wave 4** | Performance, Strict Types, Zero Clippy/TS/React `act` Warnings & Polish | 0 | 0 | 12 | 11 | **23** | `@gatekeeper` #216, #232 |
| **TOTAL** | **100% of Canonical Bug Register (`[BUG-001]`..`[BUG-242]`)** | **4/4** | **112/112** | **101/101** | **25/25** | **242/242** | **0 OPEN** |

### Highlighted `P0` Remediations (All Closed in Wave 1)
1. **`BUG-001` (`backend/src/zapret.rs`)**: Eliminated root shell command injection in `serialize_zapret_conf_with_adguard` (`NFQWS_ARGS`) via strict POSIX single-quote escaping + argument allowlist.
2. **`BUG-002` (`backend/src/system.rs`)**: Eliminated root shell command injection in `build_direct_mihomo_fallback_script` via path validation and environment-variable passing instead of raw shell interpolation.
3. **`BUG-003` (`backend/src/free_sub/mod.rs`)**: Eliminated unbounded `resp.bytes()` OOM-kill & redirect SSRF in `check_free_sub_stall_watchdog` by enforcing a strict 64 KiB body cap and blocking redirects.
4. **`BUG-004` (`backend/src/failover/mod.rs`)**: Eliminated `Instant::now() - Duration::from_secs(3600)` monotonic clock underflow panic on routers with uptime `< 1h` by switching to `Option<Instant>`.

---

## 3. Added Anti-Regression Tests

- **Backend (`backend/`)**: `1,095` (1 failing at baseline) → **`1,291` passed, `0` failed** (**`+196` net new tests**; identical `1,291/1,291` pass in both default and `--features lite` profiles):
  - **Wave 1 (`+111` tests)**: Fixed baseline race `regression_ping_servers_skips_ignored_canary_and_pools_network` (`BUG-161`) and added targeted `regression_bug_001..115` unit/async tests covering shell injection, SSRF, DNS rebinding pinning, atomic OTA staging, ABBA deadlock prevention, YAML/iptables injection, and streaming size bounds.
  - **Wave 2 (`+56` tests)**: Added `regression_bug_117..191` tests covering concurrent token revocation, atomic rate-limit CAS, graceful shutdown cancellation, singleflight Mihomo proxy fetches, clock-skew quarantine bounds, seed hygiene, and ZIP `u32::MAX` overflow safety.
  - **Wave 3 (`+9` tests)**: Added architectural invariant tests (`0 crate::api::` in core modules, `Cross.toml`/`build.rs` `XKEEN_FLEET_PUBKEYS` passthrough, `free_sub` Phase 3 `/24` quota, AdGuard installer URL security assertions).
  - **Wave 4 (`+20` tests)**: Added `regression_bug_198..227` tests covering bounded canary downloads, TCP ticker `MissedTickBehavior::Delay`, AdGuard 4 MiB response cap & IPv6 URLs, VK-Turn collection bounds & `sub_uuid` merge, `AppError` status mapping, and `frontend.rs` `nosniff` coverage.
- **Frontend (`frontend/`)**: `444` (59 files) → **`548` passed, `0` failed** (66 files, **`+104` net new tests**):
  - New suites: `wave1_styles_ops.test.ts`, `wave1_ui_regressions.test.tsx`, `wave2_ops_regressions.test.ts`, `wave2_ui_regressions.test.tsx`, `wave3_arch_regressions.test.tsx`, `wave4_polish_regressions.test.tsx`, plus `test/setup.ts` and `test/fixtures.ts`.
  - Eliminated false-green tests (`quota_and_provider_chain.test.ts`, dead `[data-testid="nav-servers"]` in `App.test.tsx`, conditional `if (el)` skips) and real-timer sleeps.
- **Tooling (`tools/fleet-sign/`)**: **`2/2` passed** (Ed25519 keygen `0o600` permissions, overwrite protection, and verify validation).

---

## 4. Quality Metrics Before vs After

| Metric | Phase 0 Baseline | Phase 5 Final | Delta |
| --- | --- | --- | --- |
| **Backend `cargo test` (default)** | `1,094/1,095` (**1 FAILED**) | **`1,291/1,291` PASS (0 failed)** | `+197` passing |
| **Backend `cargo test --features lite`** | `1,094/1,095` (**1 FAILED**) | **`1,291/1,291` PASS (0 failed)** | `+197` passing |
| **Backend `cargo clippy --all-targets --no-deps`** | `5` warnings (peaked at `43` mid-refactor) | **`0` errors, `0` warnings** | `-5` (`100%` clean) |
| **Backend Compiler Warnings** | `4` (`dead_code` on Windows) | **`0` warnings** | `100%` clean |
| **Backend `cargo build --release` (LTO)** | Not run at baseline | **PASS (exit `0`, 0 warnings, `2m 50s`, `9,778,688` bytes / `9.33 MiB` on `hermes-pc`)** | Verified |
| **Tooling `tools/fleet-sign` `cargo test`** | Not run at baseline | **`2/2` PASS** | Verified |
| **Frontend `npx tsc --noEmit`** | `0` errors | **`0` errors, `0` warnings** | Maintained |
| **Frontend `vitest run`** | `59` files, `444/444` passed | **`66` files, `548/548` passed** | `+104` tests |
| **Frontend React `act(...)` Warnings in stderr** | Multiple across component tests | **`0` warnings** | `100%` clean |
| **Frontend `npm run build` (`vite build`)** | `125` modules (`4.61s`) | **`130` modules (`2.70s`), exit `0`** | Fresh `dist/` |
| **Frontend Prod `: any` / `as any`** | `59+` across components/utils | **`0`** (enforced by test) | `100%` clean |
| **Frontend CSS Strict UTF-8 / `U+FFFD`** | `6` files with CP1251 / `U+FFFD` | **`0` invalid files** | `100%` clean |
| **Dead/Orphan Artifacts & Broken Scripts** | `23` orphan files + `11` broken scripts | **`0`** | Removed |
| **Working Tree Diff Scope (`git diff --shortstat`)** | 31 pre-existing modified files | `215` files changed (`+22,593 / -11,821` lines) | Zero stray temp files |

---

## 5. Residual Risks & Conscious Architectural Trade-Offs

1. **`md-5` Crate Retained (Isolated to `backend/src/rci.rs`)**: `md-5 = "0.10"` remains in `backend/Cargo.toml` strictly for legacy KeeneticOS RCI HTTP challenge authentication (`rci.rs:44`). It is never used for passwords, sessions, tokens, or binary integrity (which use PBKDF2-HMAC-SHA256, HMAC-SHA256, SHA-256, and Ed25519 via `ring`).
2. **Host Verification vs Live Router Integration**: All automated tests (`1,291` Rust + `548` Vitest + `2` `fleet-sign`) and the release LTO build were verified on Windows hosts (`hermes-pc` and laptop). Linux-only runtime paths (`iptables`/`ip6tables`, `ipset`, `/opt/etc/ndm/netfilter.d/`, TUN ioctl, `S51zapret`, `S99xkeen-route`, KeeneticOS RCI `:79`) are covered by unit tests, script-content assertions, and `#[cfg(any(target_os = "linux", test))]` harnesses, but still warrant a live smoke-test on the physical router (`192.168.1.1`) before tagging a public release.
3. **Preserved Uncommitted User Changes & No `git commit`**: All 31 pre-existing uncommitted user changes on `dev` (`935f779`) were preserved intact throughout all 4 waves, and no `git commit` or `git push` was performed (awaiting explicit user review and commit command).
4. **Remaining Large Modules Kept Intentionally Cohesive**: Where splitting files further would break existing `include_str!` architectural tests or add unnecessary indirection (e.g. `backend/src/config.rs`, `frontend/src/types.ts`, and modular CSS boundaries verified by Wave 1–2 tests), files were cleaned, typed, and hardened in place rather than over-fragmented.
5. **Pre-existing `docs/REWORK_FIRST.md` User-Decision Items**: The 6 historical partially fixed items awaiting user product decisions (`11, 31, 38, 45, 69, 115` in `docs/REWORK_FIRST.md`) remain explicitly deferred to the user outside automated bug remediation.
