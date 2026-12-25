# HANDOFF_STATE

## [DONE] Fix 5 bugs from v1.18.1-beta.8 testing on 192.168.1.1

### Completed:
1. Bug 1: `backend/src/mihomo.rs`, `backend/src/main.rs`, `backend/src/mihomo_tests.rs` — auto-select `📞 VK-туннель [БС]` in `PROXY` & `🛡️ Whitelist` on startup/reload when `whitelist.enabled && vkturn.enabled`, plus `resolve_active_leaf` fallback to `🛡️ Whitelist`. Verified live on 192.168.1.1.
2. Bug 2: `backend/src/api/routing/gaming.rs` — fixed `061-xkeen-bs.sh` to load `xt_comment`/`xt_connmark`, check real `xkeen-portfwd` signature (`xkeen-portfwd.conf` / `151:` / `0x5151`), and invoke `/opt/etc/ndm/netfilter.d/080-xkeen-portfwd.sh`. Verified live on 192.168.1.1.
3. Bug 3: `backend/src/api/status.rs`, `backend/src/api/tests.rs`, `frontend/src/components/Header.tsx`, `frontend/src/components/Header.test.ts` — unified `resolve_effective_zapret_engine` across `/api/status`, `/api/zapret/status`, `/api/system/diagnostics`; disabled green highlight on Zapret header pill when `installed == false || running == false`. Verified live on 192.168.1.1.
4. Bug 4: `backend/src/system.rs`, `backend/src/main.rs`, `backend/src/watchdog.rs`, `backend/src/api/system_ssh.rs` — log exit code + stderr on core start/restart failure; direct `mihomo` fallback when `/opt/etc/init.d/S05xkeen` is absent (no silent `/opt/sbin/xkeen -start/-restart`).
5. Bug 5: `backend/src/multiwan/routing.rs`, `backend/src/direct_traffic.rs`, `backend/src/multiwan/tests.rs` — direct iptables restore in `070-xkeen-multiwan.sh` netfilter.d hook (no broken `curl` SIGILL), BusyBox `wget` in ifstatechanged.d, and new `075-xkeen-direct.sh` netfilter.d hook + commentless fallback.

### Tests:
- Frontend: `npm test` (59 files, 447/447 passed), `npm run build` (0 errors).
- Backend on hermes-pc: `cargo test --offline` (1082/1082 passed), `aarch64-unknown-linux-musl` release built & deployed to 192.168.1.1 (backup `xr-20261225-230051-719`).

## [NEXT]
- Complete visual screenshot inspection of Zapret badge and 2+ min Multi-WAN log check on 192.168.1.1.
- Wait for user version confirmation before any commit/release.
