# Phase 0 — 100% File Audit Tracker (`xkeen-ui-ext-main`)

> **Generated:** 2026-12-29 | **Phase 1 Audit Status:** `100% DONE` (339/339 non-doc files + 38 active docs = 377/377 checklist rows) | **Owner:** `@mapper` | **Scope:** 100% of repository files excluding build/dependency caches (`.git`, `node_modules`, `target`, `.vite`, `frontend/dist`, `__pycache__`).

## 1. Summary by Architectural Layer

| Layer | File Count | Total LOC (text files) | Binary Files |
| --- | ---: | ---: | ---: |
| `API/Transport` | 25 | 26961 | 0 |
| `Application/UseCase` | 32 | 45993 | 0 |
| `Config/Build` | 13 | 5623 | 0 |
| `Core/Domain` | 34 | 14722 | 0 |
| `Dead/Orphan` | 23 | 1590 | 1 |
| `Docs` | 352 | 92579 | 13 |
| `Entrypoint` | 5 | 2528 | 0 |
| `Infrastructure/IO` | 13 | 17149 | 0 |
| `Scripts` | 20 | 8102 | 0 |
| `Tests` | 69 | 35621 | 0 |
| `UI` | 90 | 47326 | 0 |
| `Vendored/Tools` | 15 | 1428 | 2 |
| **TOTAL (Included)** | **691** | **299622** | **16** |

## 2. Excluded Directories Accounting (Not in Checklist)

| Excluded Directory | File Count | Reason |
| --- | ---: | --- |
| `.git/` | 375 | Git repository metadata & object store |
| `.vite/` | 1 | Local Vite dependency cache |
| `backend/target/` | 7,144 | Rust/Cargo build artifacts |
| `frontend/dist/` | 37 | Generated Vite production bundle (embedded via `RustEmbed` at compile time) |
| `frontend/node_modules/` | 6,282 | Installed npm third-party dependencies |
| `scripts/__pycache__/` | 1 | Python bytecode cache |
| `tools/fleet-sign/target/` | 543 | Rust/Cargo build artifacts for `fleet-sign` CLI |
| **TOTAL Excluded** | **14,383** | — |

## 3. Master File Audit Checklist (377 Auditable Files)

Covers 100% of source, config, build, test, script, vendored/tool, dead/orphan, and active documentation files (`691` total included minus `301` historical `docs/fix_logs/*` and `13` binary `docs/screenshots/*.png`, accounted for in Section 4).

| Status | File Path | Layer | LOC | Owner/Batch | Notes |
| :---: | --- | --- | ---: | --- | --- |
| [DONE] | `.agents/rules/diagnostics-and-release-lessons.md` | `Docs` | 64 | `Docs-Reviewed` | Untracked documentation/rule file |
| [DONE] | `.clinerules` | `Docs` | 9 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `.cursorrules` | `Docs` | 13 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `.gitattributes` | `Config/Build` | 1 | `audit-fe-ui-ops` | Git / GitHub Actions CI/CD workflow |
| [DONE] | `.github/copilot-instructions.md` | `Docs` | 13 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `.github/workflows/build.yml` | `Config/Build` | 439 | `audit-fe-ui-ops` | Git / GitHub Actions CI/CD workflow |
| [DONE] | `.github/workflows/ci.yml` | `Config/Build` | 73 | `audit-fe-ui-ops` | Git / GitHub Actions CI/CD workflow |
| [DONE] | `.github/workflows/csqtt-core.yml` | `Config/Build` | 106 | `audit-fe-ui-ops` | Git / GitHub Actions CI/CD workflow |
| [DONE] | `.gitignore` | `Config/Build` | 27 | `audit-fe-ui-ops` | Git / GitHub Actions CI/CD workflow |
| [DONE] | `AGENTS.md` | `Docs` | 282 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `backend/build.rs` | `Config/Build` | 62 | `audit-be-subsystems` | Rust crate manifest / build script / cross config |
| [DONE] | `backend/Cargo.lock` | `Config/Build` | 2512 | `mapper (verified)` | Rust crate manifest / build script / cross config |
| [DONE] | `backend/Cargo.toml` | `Config/Build` | 61 | `audit-be-subsystems` | Rust crate manifest / build script / cross config |
| [DONE] | `backend/Cross.toml` | `Config/Build` | 2 | `audit-be-subsystems` | Rust crate manifest / build script / cross config |
| [DONE] | `backend/dist/assets/index-DoOE_GEU.css` | `Dead/Orphan` | 1 | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/dist/assets/index-DQDxnZd3.js` | `Dead/Orphan` | 85 | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/dist/assets/index-L5Ln7DYX.js` | `Dead/Orphan` | 85 | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/dist/flow-unlock-extension.zip` | `Dead/Orphan` | binary | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/dist/flow-unlock-extension/background.js` | `Dead/Orphan` | 1 | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/dist/flow-unlock-extension/hook.js` | `Dead/Orphan` | 1 | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/dist/flow-unlock-extension/manifest.json` | `Dead/Orphan` | 33 | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/dist/flow-unlock-extension/popup.css` | `Dead/Orphan` | 380 | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/dist/flow-unlock-extension/popup.html` | `Dead/Orphan` | 73 | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/dist/flow-unlock-extension/popup.js` | `Dead/Orphan` | 147 | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/dist/flow-unlock-extension/README.md` | `Dead/Orphan` | 28 | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/dist/flow-unlock-extension/README.txt` | `Dead/Orphan` | 9 | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/dist/flow-unlock-extension/status.js` | `Dead/Orphan` | 1 | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/dist/icon.svg` | `Dead/Orphan` | 19 | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/dist/index.html` | `Dead/Orphan` | 21 | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/dist/index-0ij-S-8R.js` | `Dead/Orphan` | 78 | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/dist/index-C9ksqItD.css` | `Dead/Orphan` | 1 | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/dist/manifest.json` | `Dead/Orphan` | 18 | `audit-fe-ui-ops` | Untracked stale dist copy (frontend.rs embeds ../frontend/dist) |
| [DONE] | `backend/src/adguard/iptables.rs` | `Infrastructure/IO` | 376 | `audit-be-subsystems` | OS/iptables/ipset/RCI/Mihomo/HTTP/Zapret I/O adapter |
| [DONE] | `backend/src/adguard/mod.rs` | `Application/UseCase` | 1852 | `audit-be-subsystems` | Application service / background worker / use-case |
| [DONE] | `backend/src/adguard/service.rs` | `Application/UseCase` | 1332 | `audit-be-subsystems` | Application service / background worker / use-case |
| [DONE] | `backend/src/adguard/yaml.rs` | `Infrastructure/IO` | 911 | `audit-be-subsystems` | OS/iptables/ipset/RCI/Mihomo/HTTP/Zapret I/O adapter |
| [DONE] | `backend/src/antigravity.rs` | `Application/UseCase` | 1823 | `audit-be-core` | Application service / background worker / use-case |
| [DONE] | `backend/src/api/backups.rs` | `API/Transport` | 1350 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/clash_proxy.rs` | `API/Transport` | 857 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/dns_adguard.rs` | `API/Transport` | 911 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/domains.rs` | `API/Transport` | 763 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/fleet.rs` | `API/Transport` | 142 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/mod.rs` | `API/Transport` | 186 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/multiwan.rs` | `API/Transport` | 110 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/router.rs` | `API/Transport` | 262 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/routing/devices.rs` | `API/Transport` | 962 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/routing/gaming.rs` | `API/Transport` | 1899 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/routing/mod.rs` | `API/Transport` | 7 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/routing/whitelist.rs` | `API/Transport` | 812 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/servers/mod.rs` | `API/Transport` | 1745 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/servers/subscriptions.rs` | `API/Transport` | 1214 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/status.rs` | `API/Transport` | 984 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/system_ssh.rs` | `API/Transport` | 2400 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/tests.rs` | `Tests` | 4285 | `audit-be-api` | Rust unit/integration tests |
| [DONE] | `backend/src/api/vkturn.rs` | `API/Transport` | 2022 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/zapret/diagnostics.rs` | `API/Transport` | 2945 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/zapret/firewall.rs` | `API/Transport` | 1154 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/zapret/mod.rs` | `API/Transport` | 8 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/api/zapret/presets.rs` | `API/Transport` | 1996 | `audit-be-api` | Axum HTTP/WS handler or router |
| [DONE] | `backend/src/auth.rs` | `API/Transport` | 1539 | `audit-be-api` | Auth middleware, sessions & tokens |
| [DONE] | `backend/src/bot.rs` | `API/Transport` | 1950 | `audit-be-api` | Telegram bot transport & command handler |
| [DONE] | `backend/src/cdn_discovery.rs` | `Application/UseCase` | 467 | `audit-be-core` | Application service / background worker / use-case |
| [DONE] | `backend/src/config.rs` | `Core/Domain` | 2947 | `audit-be-core` | Domain model, config schema, parser, validator or embedded seed |
| [DONE] | `backend/src/direct_traffic.rs` | `Application/UseCase` | 350 | `audit-be-core` | Application service / background worker / use-case |
| [DONE] | `backend/src/error.rs` | `Core/Domain` | 128 | `audit-be-core` | Domain model, config schema, parser, validator or embedded seed |
| [DONE] | `backend/src/failover/history.rs` | `Core/Domain` | 83 | `audit-be-core` | Domain model, config schema, parser, validator or embedded seed |
| [DONE] | `backend/src/failover/mod.rs` | `Application/UseCase` | 1369 | `audit-be-core` | Application service / background worker / use-case |
| [DONE] | `backend/src/failover/probe.rs` | `Application/UseCase` | 1357 | `audit-be-core` | Application service / background worker / use-case |
| [DONE] | `backend/src/failover/quarantine.rs` | `Core/Domain` | 389 | `audit-be-core` | Domain model, config schema, parser, validator or embedded seed |
| [DONE] | `backend/src/failover/scoring.rs` | `Core/Domain` | 1046 | `audit-be-core` | Domain model, config schema, parser, validator or embedded seed |
| [DONE] | `backend/src/failover/switcher.rs` | `Application/UseCase` | 312 | `audit-be-core` | Application service / background worker / use-case |
| [DONE] | `backend/src/failover/tests.rs` | `Tests` | 4559 | `audit-be-core` | Rust unit/integration tests |
| [DONE] | `backend/src/failover/types.rs` | `Core/Domain` | 314 | `audit-be-core` | Domain model, config schema, parser, validator or embedded seed |
| [DONE] | `backend/src/fleet/agent.rs` | `Application/UseCase` | 293 | `audit-be-subsystems` | Application service / background worker / use-case |
| [DONE] | `backend/src/fleet/apply.rs` | `Application/UseCase` | 751 | `audit-be-subsystems` | Application service / background worker / use-case |
| [DONE] | `backend/src/fleet/manifest.rs` | `Core/Domain` | 644 | `audit-be-subsystems` | Domain model, config schema, parser, validator or embedded seed |
| [DONE] | `backend/src/fleet/mod.rs` | `Application/UseCase` | 392 | `audit-be-subsystems` | Application service / background worker / use-case |
| [DONE] | `backend/src/fleet/ota.rs` | `Application/UseCase` | 388 | `audit-be-subsystems` | Application service / background worker / use-case |
| [DONE] | `backend/src/free_sub/embedded_vpn_seed.txt` | `Core/Domain` | 99 | `audit-be-subsystems` | Domain model, config schema, parser, validator or embedded seed |
| [DONE] | `backend/src/free_sub/embedded_whitelist_seed.txt` | `Core/Domain` | 100 | `audit-be-subsystems` | Domain model, config schema, parser, validator or embedded seed |
| [DONE] | `backend/src/free_sub/mod.rs` | `Application/UseCase` | 7683 | `audit-be-subsystems` | God-module candidate (high LOC); application service/daemon |
| [DONE] | `backend/src/frontend.rs` | `API/Transport` | 288 | `audit-be-api` | RustEmbed SPA asset server (../frontend/dist) |
| [DONE] | `backend/src/logger.rs` | `Infrastructure/IO` | 655 | `audit-be-core` | OS/iptables/ipset/RCI/Mihomo/HTTP/Zapret I/O adapter |
| [DONE] | `backend/src/main.rs` | `Entrypoint` | 1808 | `audit-be-api` | Backend binary entrypoint & daemon bootstrap |
| [DONE] | `backend/src/mihomo.rs` | `Infrastructure/IO` | 3887 | `audit-be-core` | OS/iptables/ipset/RCI/Mihomo/HTTP/Zapret I/O adapter |
| [DONE] | `backend/src/mihomo_tests.rs` | `Tests` | 2596 | `audit-be-core` | Rust unit/integration tests |
| [DONE] | `backend/src/multiwan/autotune.rs` | `Application/UseCase` | 1341 | `audit-be-subsystems` | Application service / background worker / use-case |
| [DONE] | `backend/src/multiwan/discovery.rs` | `Application/UseCase` | 636 | `audit-be-subsystems` | Application service / background worker / use-case |
| [DONE] | `backend/src/multiwan/health.rs` | `Application/UseCase` | 754 | `audit-be-subsystems` | Application service / background worker / use-case |
| [DONE] | `backend/src/multiwan/mod.rs` | `Application/UseCase` | 1083 | `audit-be-subsystems` | Application service / background worker / use-case |
| [DONE] | `backend/src/multiwan/routing.rs` | `Application/UseCase` | 1150 | `audit-be-subsystems` | Application service / background worker / use-case |
| [DONE] | `backend/src/multiwan/scripts/wan_bench.sh` | `Scripts` | 197 | `audit-be-subsystems` | Embedded WAN benchmark shell script |
| [DONE] | `backend/src/multiwan/tests.rs` | `Tests` | 1141 | `audit-be-subsystems` | Rust unit/integration tests |
| [DONE] | `backend/src/notifications.rs` | `Application/UseCase` | 652 | `audit-be-core` | Application service / background worker / use-case |
| [DONE] | `backend/src/override_sync.rs` | `Application/UseCase` | 783 | `audit-be-core` | Application service / background worker / use-case |
| [DONE] | `backend/src/override_sync_tests.rs` | `Tests` | 512 | `audit-be-core` | Rust unit/integration tests |
| [DONE] | `backend/src/rci.rs` | `Infrastructure/IO` | 1303 | `audit-be-core` | OS/iptables/ipset/RCI/Mihomo/HTTP/Zapret I/O adapter |
| [DONE] | `backend/src/routing/dns_redirect.rs` | `Infrastructure/IO` | 1698 | `audit-be-core` | OS/iptables/ipset/RCI/Mihomo/HTTP/Zapret I/O adapter |
| [DONE] | `backend/src/routing/ipset.rs` | `Infrastructure/IO` | 1351 | `audit-be-core` | OS/iptables/ipset/RCI/Mihomo/HTTP/Zapret I/O adapter |
| [DONE] | `backend/src/routing/iptables.rs` | `Infrastructure/IO` | 850 | `audit-be-core` | OS/iptables/ipset/RCI/Mihomo/HTTP/Zapret I/O adapter |
| [DONE] | `backend/src/routing/mihomo_zxc_blocked.yaml` | `Core/Domain` | 74 | `audit-be-core` | Domain model, config schema, parser, validator or embedded seed |
| [DONE] | `backend/src/routing/mod.rs` | `Core/Domain` | 25 | `audit-be-core` | Domain model, config schema, parser, validator or embedded seed |
| [DONE] | `backend/src/routing/policy_isolation.rs` | `Infrastructure/IO` | 603 | `audit-be-core` | OS/iptables/ipset/RCI/Mihomo/HTTP/Zapret I/O adapter |
| [DONE] | `backend/src/routing/policy_routing.rs` | `Infrastructure/IO` | 683 | `audit-be-core` | OS/iptables/ipset/RCI/Mihomo/HTTP/Zapret I/O adapter |
| [DONE] | `backend/src/routing/presets.rs` | `Core/Domain` | 552 | `audit-be-core` | Domain model, config schema, parser, validator or embedded seed |
| [DONE] | `backend/src/routing/tests.rs` | `Tests` | 4108 | `audit-be-core` | Rust unit/integration tests |
| [DONE] | `backend/src/routing/validator.rs` | `Core/Domain` | 1912 | `audit-be-core` | Domain model, config schema, parser, validator or embedded seed |
| [DONE] | `backend/src/ru_cloud.rs` | `Application/UseCase` | 1083 | `audit-be-core` | Application service / background worker / use-case |
| [DONE] | `backend/src/safe_http.rs` | `Infrastructure/IO` | 568 | `audit-be-core` | OS/iptables/ipset/RCI/Mihomo/HTTP/Zapret I/O adapter |
| [DONE] | `backend/src/shutdown.rs` | `Entrypoint` | 93 | `audit-be-core` | Graceful shutdown signal coordinator |
| [DONE] | `backend/src/speedtest.rs` | `Application/UseCase` | 527 | `audit-be-core` | Application service / background worker / use-case |
| [DONE] | `backend/src/subscription_parser.rs` | `Core/Domain` | 1723 | `audit-be-core` | Domain model, config schema, parser, validator or embedded seed |
| [DONE] | `backend/src/system.rs` | `Infrastructure/IO` | 2812 | `audit-be-core` | OS/iptables/ipset/RCI/Mihomo/HTTP/Zapret I/O adapter |
| [DONE] | `backend/src/traffic.rs` | `Application/UseCase` | 1517 | `audit-be-core` | Application service / background worker / use-case |
| [DONE] | `backend/src/transaction.rs` | `Application/UseCase` | 2261 | `audit-be-core` | Application service / background worker / use-case |
| [DONE] | `backend/src/updater.rs` | `Application/UseCase` | 4832 | `audit-be-subsystems` | God-module candidate (high LOC); application service/daemon |
| [DONE] | `backend/src/vkturn/assets/csqtt-client-linux-arm64.gz` | `Vendored/Tools` | binary | `audit-be-subsystems` | Vendored csqtt-client binary/license asset |
| [DONE] | `backend/src/vkturn/assets/LICENSE-csqttr.md` | `Vendored/Tools` | 136 | `audit-be-subsystems` | Vendored csqtt-client binary/license asset |
| [DONE] | `backend/src/vkturn/auth.rs` | `Application/UseCase` | 1078 | `audit-be-subsystems` | Application service / background worker / use-case |
| [DONE] | `backend/src/vkturn/health.rs` | `Application/UseCase` | 2280 | `audit-be-subsystems` | Application service / background worker / use-case |
| [DONE] | `backend/src/vkturn/mod.rs` | `Application/UseCase` | 895 | `audit-be-subsystems` | Application service / background worker / use-case |
| [DONE] | `backend/src/vkturn/subscriptions.rs` | `Application/UseCase` | 897 | `audit-be-subsystems` | Application service / background worker / use-case |
| [DONE] | `backend/src/vkturn/tests.rs` | `Tests` | 2552 | `audit-be-subsystems` | Rust unit/integration tests |
| [DONE] | `backend/src/vkturn/tunnel.rs` | `Application/UseCase` | 1913 | `audit-be-subsystems` | Application service / background worker / use-case |
| [DONE] | `backend/src/watchdog.rs` | `Application/UseCase` | 3786 | `audit-be-core` | God-module candidate (high LOC); application service/daemon |
| [DONE] | `backend/src/whitelist_catalog.rs` | `Core/Domain` | 565 | `audit-be-core` | Domain model, config schema, parser, validator or embedded seed |
| [DONE] | `backend/src/whitelist_tags.rs` | `Core/Domain` | 85 | `audit-be-core` | Domain model, config schema, parser, validator or embedded seed |
| [DONE] | `backend/src/zapret.rs` | `Infrastructure/IO` | 1452 | `audit-be-core` | OS/iptables/ipset/RCI/Mihomo/HTTP/Zapret I/O adapter |
| [DONE] | `backend/test.json` | `Dead/Orphan` | 203 | `audit-fe-ui-ops` | Tracked runtime/scratch JSON artifact in backend/ |
| [DONE] | `backend/xkeen-route.config.json` | `Dead/Orphan` | 182 | `audit-fe-ui-ops` | Untracked local runtime config artifact |
| [DONE] | `backend/xkeen-route.quarantine.json` | `Dead/Orphan` | 1 | `audit-fe-ui-ops` | Tracked runtime/scratch JSON artifact in backend/ |
| [DONE] | `CLAUDE.md` | `Docs` | 20 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `DEVELOPMENT.md` | `Docs` | 3032 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/AUDIT-2026-09-28.md` | `Docs` | 74 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/BS_TIER2_BACKUP_SPEC.md` | `Docs` | 72 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/BUG_AUDIT.md` | `Docs` | 467 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/BUG_REVIEW_v1.9.33.md` | `Docs` | 296 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/CODE_MAP.md` | `Docs` | 66 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/DEEP_AUDIT_2026-11-19/00_EXECUTIVE_SUMMARY.md` | `Docs` | 71 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/DEEP_AUDIT_2026-11-19/01_BUG_REGISTRY.md` | `Docs` | 157 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/DEEP_AUDIT_2026-11-19/02_SPAGHETTI_AND_ARCHITECTURE.md` | `Docs` | 133 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/DEEP_AUDIT_2026-11-19/03_DUPLICATION_CATALOG.md` | `Docs` | 107 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/DEEP_AUDIT_2026-11-19/04_LIVE_ROUTER_TEST_REPORT.md` | `Docs` | 116 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/DEEP_AUDIT_2026-11-19/05_LEGACY_AUDIT_RECONCILIATION.md` | `Docs` | 92 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/DEEP_AUDIT_2026-11-19/06_REMEDIATION_ROADMAP.md` | `Docs` | 90 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/external_audit_part1_findings.md` | `Docs` | 136 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/external_audit_part2_findings.md` | `Docs` | 93 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/external_audit_part3_findings.md` | `Docs` | 83 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/external_audit_part4_findings.md` | `Docs` | 75 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/external_audit_part5_findings.md` | `Docs` | 78 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/FIX_LEDGER.md` | `Docs` | 2588 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/FIX_PROMPT.md` | `Docs` | 373 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/FIX_RULES.md` | `Docs` | 39 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/FLEET.md` | `Docs` | 48 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/HANDOFF_STATE.md` | `Docs` | 18 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/MASTER_AUDIT_REGISTRY.md` | `Docs` | 101 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/MASTER_FIX_PROMPT.md` | `Docs` | 102 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `docs/REWORK_FIRST.md` | `Docs` | 149 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `frontend/index.html` | `Entrypoint` | 20 | `audit-fe-app` | React/Vite SPA entrypoint |
| [DONE] | `frontend/package.json` | `Config/Build` | 25 | `audit-fe-app` | Frontend npm/TypeScript/Vite build config |
| [DONE] | `frontend/package-lock.json` | `Config/Build` | 2265 | `audit-fe-app` | Frontend npm/TypeScript/Vite build config |
| [DONE] | `frontend/public/flow-unlock-extension.zip` | `Vendored/Tools` | binary | `audit-fe-app` | Bundled Flow Unlock browser extension payload |
| [DONE] | `frontend/public/flow-unlock-extension/background.js` | `Vendored/Tools` | 1 | `audit-fe-app` | Bundled Flow Unlock browser extension payload |
| [DONE] | `frontend/public/flow-unlock-extension/hook.js` | `Vendored/Tools` | 1 | `audit-fe-app` | Bundled Flow Unlock browser extension payload |
| [DONE] | `frontend/public/flow-unlock-extension/manifest.json` | `Vendored/Tools` | 33 | `audit-fe-app` | Bundled Flow Unlock browser extension payload |
| [DONE] | `frontend/public/flow-unlock-extension/popup.css` | `Vendored/Tools` | 380 | `audit-fe-app` | Bundled Flow Unlock browser extension payload |
| [DONE] | `frontend/public/flow-unlock-extension/popup.html` | `Vendored/Tools` | 73 | `audit-fe-app` | Bundled Flow Unlock browser extension payload |
| [DONE] | `frontend/public/flow-unlock-extension/popup.js` | `Vendored/Tools` | 147 | `audit-fe-app` | Bundled Flow Unlock browser extension payload |
| [DONE] | `frontend/public/flow-unlock-extension/README.md` | `Vendored/Tools` | 28 | `audit-fe-app` | Bundled Flow Unlock browser extension payload |
| [DONE] | `frontend/public/flow-unlock-extension/README.txt` | `Vendored/Tools` | 9 | `audit-fe-app` | Bundled Flow Unlock browser extension payload |
| [DONE] | `frontend/public/flow-unlock-extension/status.js` | `Vendored/Tools` | 1 | `audit-fe-app` | Bundled Flow Unlock browser extension payload |
| [DONE] | `frontend/public/icon.svg` | `UI` | 19 | `audit-fe-app` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/public/manifest.json` | `UI` | 18 | `audit-fe-app` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/antigravity_commands.test.ts` | `Tests` | 52 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/api.test.ts` | `Tests` | 110 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/api.ts` | `API/Transport` | 455 | `audit-fe-app` | Frontend HTTP/API client |
| [DONE] | `frontend/src/App.test.tsx` | `Tests` | 875 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/App.tsx` | `Entrypoint` | 597 | `audit-fe-app` | React/Vite SPA entrypoint |
| [DONE] | `frontend/src/components/AdGuard.test.tsx` | `Tests` | 544 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/AdGuard.tsx` | `UI` | 1627 | `audit-fe-ui-ops` | God-component/stylesheet candidate (>=1000 LOC) |
| [DONE] | `frontend/src/components/Antigravity.test.tsx` | `Tests` | 63 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/Antigravity.tsx` | `UI` | 645 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/ConfigEditor.tsx` | `UI` | 474 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/ConflictPairs.test.tsx` | `Tests` | 483 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/ConnectionsViewer.test.tsx` | `Tests` | 156 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/ConnectionsViewer.tsx` | `UI` | 1391 | `audit-fe-ui-ops` | God-component/stylesheet candidate (>=1000 LOC) |
| [DONE] | `frontend/src/components/Dashboard.test.tsx` | `Tests` | 383 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/Dashboard.tsx` | `UI` | 1596 | `audit-fe-ui-ops` | God-component/stylesheet candidate (>=1000 LOC) |
| [DONE] | `frontend/src/components/DeviceRoutingModal.tsx` | `UI` | 288 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/DeviceRow.test.tsx` | `Tests` | 167 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/DeviceRow.tsx` | `UI` | 617 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/Devices.test.tsx` | `Tests` | 700 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/Devices.tsx` | `UI` | 1166 | `audit-fe-ui-ops` | God-component/stylesheet candidate (>=1000 LOC) |
| [DONE] | `frontend/src/components/DeviceScheduleModal.test.tsx` | `Tests` | 121 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/DeviceScheduleModal.tsx` | `UI` | 342 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/Diagnostics.test.tsx` | `Tests` | 148 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/Diagnostics.tsx` | `UI` | 343 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/FleetBanner.test.tsx` | `Tests` | 107 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/FleetBanner.tsx` | `UI` | 94 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/Gaming.test.tsx` | `Tests` | 762 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/Gaming.tsx` | `UI` | 1165 | `audit-fe-ui-ops` | God-component/stylesheet candidate (>=1000 LOC) |
| [DONE] | `frontend/src/components/gaming/GamingDevicesSection.tsx` | `UI` | 372 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/gaming/GamingPresetsSection.tsx` | `UI` | 201 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/gaming/GamingSmartSection.tsx` | `UI` | 189 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/Header.test.ts` | `Tests` | 70 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/Header.test.tsx` | `Tests` | 807 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/Header.tsx` | `UI` | 1002 | `audit-fe-ui-ops` | God-component/stylesheet candidate (>=1000 LOC) |
| [DONE] | `frontend/src/components/Help.test.tsx` | `Tests` | 59 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/Help.tsx` | `UI` | 431 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/LoginModal.tsx` | `UI` | 120 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/LogsViewer.test.tsx` | `Tests` | 108 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/LogsViewer.tsx` | `UI` | 303 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/MihomoCoreModal.test.tsx` | `Tests` | 104 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/MihomoCoreModal.tsx` | `UI` | 479 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/ModalsHookOrder.test.tsx` | `Tests` | 226 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/MultiWanWidget.test.tsx` | `Tests` | 223 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/MultiWanWidget.tsx` | `UI` | 122 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/NumberInput.tsx` | `UI` | 83 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/OutboundGeneratorModal.tsx` | `UI` | 277 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/PoliciesMap.tsx` | `UI` | 189 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/PolicyRoutingWarningBanner.tsx` | `UI` | 244 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/PresetCatalogModal.tsx` | `UI` | 247 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/RulesViewer.tsx` | `UI` | 505 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/SelfDiagnosticsCard.test.tsx` | `Tests` | 241 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/SelfDiagnosticsCard.tsx` | `UI` | 413 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/Servers.subscriptions.test.tsx` | `Tests` | 307 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/Servers.test.tsx` | `Tests` | 35 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/Servers.tsx` | `UI` | 1317 | `audit-fe-ui-ops` | God-component/stylesheet candidate (>=1000 LOC) |
| [DONE] | `frontend/src/components/Servers.vk-call.test.tsx` | `Tests` | 184 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/servers/ActiveServerBanner.tsx` | `UI` | 550 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/servers/FreeSubCard.test.tsx` | `Tests` | 261 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/servers/FreeSubCard.tsx` | `UI` | 371 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/servers/FreeSubPoolSubmenu.test.tsx` | `Tests` | 569 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/servers/FreeSubPoolSubmenu.tsx` | `UI` | 326 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/servers/IgnoreListModal.tsx` | `UI` | 180 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/servers/ServerList.tsx` | `UI` | 943 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/servers/serversHelpers.tsx` | `UI` | 133 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/servers/SubscriptionsModal.tsx` | `UI` | 752 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/Settings.routing-presets.test.tsx` | `Tests` | 207 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/Settings.test.tsx` | `Tests` | 657 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/Settings.tsx` | `UI` | 1094 | `audit-fe-ui-ops` | God-component/stylesheet candidate (>=1000 LOC) |
| [DONE] | `frontend/src/components/settings/DomainsAndNotificationsSection.tsx` | `UI` | 357 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/settings/FailoverSection.tsx` | `UI` | 1220 | `audit-fe-ui-ops` | God-component/stylesheet candidate (>=1000 LOC) |
| [DONE] | `frontend/src/components/settings/FleetSettingsCard.tsx` | `UI` | 217 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/settings/MultiWanCard.test.tsx` | `Tests` | 317 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/settings/MultiWanCard.tsx` | `UI` | 694 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/settings/SecurityCard.test.tsx` | `Tests` | 101 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/settings/SecurityCard.tsx` | `UI` | 188 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/settings/settingsHelpers.ts` | `UI` | 39 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/settings/SystemSettingsCards.tsx` | `UI` | 708 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/settings/TrafficSummaryCard.tsx` | `UI` | 174 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/settings/WhitelistDetectorSection.tsx` | `UI` | 629 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/SettingsBackup.test.ts` | `Tests` | 72 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/ShareNodeModal.tsx` | `UI` | 244 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/TaskManager.test.tsx` | `Tests` | 326 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/TaskManager.tsx` | `UI` | 884 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/TrafficGraph.test.tsx` | `Tests` | 246 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/TrafficGraph.tsx` | `UI` | 650 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/ui/HelpTip.tsx` | `UI` | 194 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/ui/Icons.tsx` | `UI` | 321 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/ui/SegmentedControl.tsx` | `UI` | 78 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/ui/ToggleSwitch.tsx` | `UI` | 48 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/ui/uiPrimitives.test.tsx` | `Tests` | 317 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/UpdateModal.tsx` | `UI` | 517 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/VkTurn.test.tsx` | `Tests` | 543 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/VkTurn.tsx` | `UI` | 418 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/vkturn/BanDisclaimerModal.tsx` | `UI` | 98 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/vkturn/VkTurnAuthTab.tsx` | `UI` | 548 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/vkturn/VkTurnCoreSettingsTab.tsx` | `UI` | 457 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/vkturn/VkTurnHeader.tsx` | `UI` | 377 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/vkturn/vkturnHelpers.ts` | `UI` | 311 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/vkturn/VkTurnLogsTab.tsx` | `UI` | 164 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/vkturn/VkTurnProfilesTab.tsx` | `UI` | 645 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/Whitelist.test.tsx` | `Tests` | 644 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/Whitelist.tsx` | `UI` | 1229 | `audit-fe-ui-ops` | God-component/stylesheet candidate (>=1000 LOC) |
| [DONE] | `frontend/src/components/WhitelistClassifierModal.test.tsx` | `Tests` | 134 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/WhitelistClassifierModal.tsx` | `UI` | 168 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/XboxDns.test.tsx` | `Tests` | 193 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/XboxDns.tsx` | `UI` | 510 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/Zapret.test.tsx` | `Tests` | 1878 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/components/Zapret.tsx` | `UI` | 1352 | `audit-fe-ui-ops` | God-component/stylesheet candidate (>=1000 LOC) |
| [DONE] | `frontend/src/components/zapret/AnalyticsSection.tsx` | `UI` | 190 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/zapret/BlockcheckAndSmartTvSection.tsx` | `UI` | 436 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/zapret/CommunityHostlistsSection.tsx` | `UI` | 199 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/zapret/CustomSitesBoostSection.tsx` | `UI` | 527 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/zapret/DirectServicesAndTuningSection.tsx` | `UI` | 310 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/zapret/zapretHelpers.tsx` | `UI` | 36 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/zapret/ZapretMainCard.tsx` | `UI` | 632 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/components/ZapretCoreModal.tsx` | `UI` | 372 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/connectionsViewer.test.ts` | `Tests` | 82 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/constants/presets.ts` | `Core/Domain` | 494 | `audit-fe-app` | Frontend domain types, presets or pure utility |
| [DONE] | `frontend/src/deviceSpeed.test.ts` | `Tests` | 26 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/flowStatus.test.ts` | `Tests` | 112 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/hooks/useUpdateCheck.ts` | `Application/UseCase` | 156 | `audit-fe-app` | React custom hook / stateful use-case |
| [DONE] | `frontend/src/jitter_and_stability_anti_regression.test.ts` | `Tests` | 72 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/main.tsx` | `Entrypoint` | 10 | `audit-fe-app` | React/Vite SPA entrypoint |
| [DONE] | `frontend/src/quota_and_provider_chain.test.ts` | `Tests` | 100 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/serversLayout.test.ts` | `Tests` | 110 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/styles.css` | `UI` | 589 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/styles/adguard.css` | `UI` | 720 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/styles/antigravity-tab.css` | `UI` | 479 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/styles/base-header.css` | `UI` | 1287 | `audit-fe-ui-ops` | God-component/stylesheet candidate (>=1000 LOC) |
| [DONE] | `frontend/src/styles/cards-servers.css` | `UI` | 1226 | `audit-fe-ui-ops` | God-component/stylesheet candidate (>=1000 LOC) |
| [DONE] | `frontend/src/styles/devices-whitelist.css` | `UI` | 1293 | `audit-fe-ui-ops` | God-component/stylesheet candidate (>=1000 LOC) |
| [DONE] | `frontend/src/styles/hig-primitives.css` | `UI` | 314 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/styles/light-theme-base.css` | `UI` | 606 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/styles/light-theme-sections.css` | `UI` | 884 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/styles/modals-editors.css` | `UI` | 1120 | `audit-fe-ui-ops` | God-component/stylesheet candidate (>=1000 LOC) |
| [DONE] | `frontend/src/styles/telemetry-graph-tiles.css` | `UI` | 557 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/styles/telemetry-settings-modals.css` | `UI` | 625 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/styles/telemetry-viewers.css` | `UI` | 688 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/styles/tokens.css` | `UI` | 169 | `audit-fe-ui-ops` | React UI component, stylesheet, or PWA asset |
| [DONE] | `frontend/src/tasks_4_6_7_8_regression.test.tsx` | `Tests` | 238 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/types.ts` | `Core/Domain` | 1574 | `audit-fe-app` | Frontend domain types, presets or pure utility |
| [DONE] | `frontend/src/ui_ux_8fixes_regression.test.tsx` | `Tests` | 227 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/ui_ux_regression_fixes.test.tsx` | `Tests` | 238 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/utils/antigravity_commands.ts` | `Core/Domain` | 41 | `audit-fe-app` | Frontend domain types, presets or pure utility |
| [DONE] | `frontend/src/utils/backupPayload.ts` | `Core/Domain` | 45 | `audit-fe-app` | Frontend domain types, presets or pure utility |
| [DONE] | `frontend/src/utils/clipboard.test.ts` | `Tests` | 50 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/utils/clipboard.ts` | `Core/Domain` | 36 | `audit-fe-app` | Frontend domain types, presets or pure utility |
| [DONE] | `frontend/src/utils/csqttLink.test.ts` | `Tests` | 117 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/utils/csqttLink.ts` | `Core/Domain` | 142 | `audit-fe-app` | Frontend domain types, presets or pure utility |
| [DONE] | `frontend/src/utils/deviceSpeed.ts` | `Core/Domain` | 15 | `audit-fe-app` | Frontend domain types, presets or pure utility |
| [DONE] | `frontend/src/utils/dirtyGuard.ts` | `Core/Domain` | 54 | `audit-fe-app` | Frontend domain types, presets or pure utility |
| [DONE] | `frontend/src/utils/edition.test.tsx` | `Tests` | 115 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/utils/edition.ts` | `Core/Domain` | 10 | `audit-fe-app` | Frontend domain types, presets or pure utility |
| [DONE] | `frontend/src/utils/geo.test.ts` | `Tests` | 65 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/utils/geo.ts` | `Core/Domain` | 123 | `audit-fe-app` | DEAD in prod (fan-in=0; only used by geo.test.ts; contains legacy DE/GB strings) |
| [DONE] | `frontend/src/utils/jitter.ts` | `Core/Domain` | 62 | `audit-fe-app` | Frontend domain types, presets or pure utility |
| [DONE] | `frontend/src/utils/nodeParser.test.ts` | `Tests` | 358 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/utils/nodeParser.ts` | `Core/Domain` | 600 | `audit-fe-app` | Frontend domain types, presets or pure utility |
| [DONE] | `frontend/src/utils/qrCode.test.ts` | `Tests` | 70 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/utils/qrCode.ts` | `Core/Domain` | 368 | `audit-fe-app` | Frontend domain types, presets or pure utility |
| [DONE] | `frontend/src/utils/serversLayout.ts` | `Core/Domain` | 71 | `audit-fe-app` | Frontend domain types, presets or pure utility |
| [DONE] | `frontend/src/utils/settingsDiff.ts` | `Core/Domain` | 33 | `audit-fe-app` | Frontend domain types, presets or pure utility |
| [DONE] | `frontend/src/utils/tabHash.ts` | `Core/Domain` | 46 | `audit-fe-app` | Frontend domain types, presets or pure utility |
| [DONE] | `frontend/src/utils/version.test.ts` | `Tests` | 24 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/utils/version.ts` | `Core/Domain` | 102 | `audit-fe-app` | Frontend domain types, presets or pure utility |
| [DONE] | `frontend/src/utils/yamlValidator.test.ts` | `Tests` | 105 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/utils/yamlValidator.ts` | `Core/Domain` | 220 | `audit-fe-app` | Frontend domain types, presets or pure utility |
| [DONE] | `frontend/src/v193_layout_anti_regression.test.tsx` | `Tests` | 125 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/src/versionUpdate.test.ts` | `Tests` | 97 | `audit-fe-ui-ops` | Vitest / RTL frontend test suite |
| [DONE] | `frontend/tsconfig.json` | `Config/Build` | 20 | `audit-fe-app` | Frontend npm/TypeScript/Vite build config |
| [DONE] | `frontend/vite.config.ts` | `Config/Build` | 30 | `audit-fe-app` | Frontend npm/TypeScript/Vite build config |
| [DONE] | `GEMINI.md` | `Docs` | 282 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `LICENSE` | `Docs` | 661 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `PROJECT.md` | `Docs` | 60 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `README.md` | `Docs` | 499 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `scripts/audit-validation.cjs` | `Scripts` | 31 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `scripts/audit-validation-results.json` | `Scripts` | 156 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `scripts/build-csqtt-core.sh` | `Scripts` | 80 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `scripts/capture_screenshots.js` | `Scripts` | 627 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `scripts/csqtt-router-patch/focsq-router.patch` | `Scripts` | 1340 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `scripts/csqtt-router-patch/multiwan.patch` | `Scripts` | 1526 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `scripts/fix_gate.sh` | `Scripts` | 159 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `scripts/regression-tests.cjs` | `Scripts` | 1400 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `scripts/router-deadman-switch.sh` | `Scripts` | 97 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `scripts/safe-server-switch.ps1` | `Scripts` | 164 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `scripts/verify-milestone2.cjs` | `Scripts` | 381 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `scripts/verify-milestone3.cjs` | `Scripts` | 344 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `scripts/verify-milestone4.cjs` | `Scripts` | 199 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `scripts/verify-milestone5.cjs` | `Scripts` | 231 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `scripts/verify-milestone6.cjs` | `Scripts` | 330 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `scripts/verify-whitelist-routing-adversarial.py` | `Scripts` | 461 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `scripts/wifi-priority-24h.bat` | `Scripts` | 14 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `scripts/wifi-priority-24h.ps1` | `Scripts` | 47 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `setup.sh` | `Scripts` | 318 | `audit-fe-ui-ops` | Install, build, patch, verification or operational script |
| [DONE] | `TEST_INFRA.md` | `Docs` | 42 | `Docs-Reviewed` | Project documentation, audit record, or agent rule |
| [DONE] | `tests/fixtures/fleet/golden.pub` | `Tests` | 1 | `audit-be-subsystems` | Fleet golden test fixture |
| [DONE] | `tests/fixtures/fleet/golden_envelope.json` | `Tests` | 6 | `audit-be-subsystems` | Fleet golden test fixture |
| [DONE] | `tests/fixtures/fleet/golden_payload.json` | `Tests` | 30 | `audit-be-subsystems` | Fleet golden test fixture |
| [DONE] | `tools/fleet-sign/Cargo.lock` | `Vendored/Tools` | 401 | `audit-be-subsystems` | Standalone fleet-sign Rust CLI tool |
| [DONE] | `tools/fleet-sign/Cargo.toml` | `Vendored/Tools` | 12 | `audit-be-subsystems` | Standalone fleet-sign Rust CLI tool |
| [DONE] | `tools/fleet-sign/src/main.rs` | `Vendored/Tools` | 206 | `audit-be-subsystems` | Standalone fleet-sign Rust CLI tool |
| [DONE] | `xkeen-route.config.json` | `Dead/Orphan` | 179 | `audit-fe-ui-ops` | Untracked local runtime config/log artifact in repo root |
| [DONE] | `xkeen-route.log` | `Dead/Orphan` | 44 | `audit-fe-ui-ops` | Untracked local runtime config/log artifact in repo root |
| [DONE] | `КОСЯКИ.md` | `Docs` | 20 | `Docs-Reviewed` | Untracked documentation/rule file |

## 4. Archived Logs & Binary Screenshots Accounting (314 Files)

- **docs/fix_logs/**: **301 files** (81958 LOC total, Layer: `Docs`, Batch: `Docs-Archive`) — historical red/green verification logs from prior bug-fix passes (aseline*.txt, ug-*-red.log, ug-*-green.log, 
ules_reads.log). Note: 300 of 301 files are untracked in Git (only aseline.txt / selected logs tracked; verify before cleanup).
- **docs/screenshots/**: **13 binary PNG files** (Layer: `Docs`, Batch: `Docs-Archive`): `connections.png`, `dashboard.png`, `devices.png`, `diagnostics.png`, `gaming.png`, `google_ai.png`, `help.png`, `providers_modal.png`, `rules.png`, `servers.png`, `settings.png`, `update_modal.png`, `zapret.png`.

**Accounting Reconciliation:** 377 (Section 3) + 301 (docs/fix_logs/) + 13 (docs/screenshots/) = **691** == **691** total included files (100% coverage).
