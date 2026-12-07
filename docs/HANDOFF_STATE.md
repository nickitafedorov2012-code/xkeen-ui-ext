# HANDOFF STATE — XKeen Route

## Последнее обновление: 2026-12-07 07:49 MSK

## Статус: [DONE] — Бета-коммит `v1.18.1-beta.2` подготовлен и проверен (993/993 backend tests, 421/421 frontend tests, `tsc --noEmit`, `vite build` GREEN)

### Фактическое состояние рабочего дерева (`git diff --stat`)
- В рабочем дереве 24 изменённых файла (`+1725 / -834`), включающих незакоммиченные правки бэкенда и фронтенда по Разделам 1–5 (`AdGuard.tsx`, `FreeSubCard.tsx`, `ServerList.tsx`, `adguard/service.rs`, `free_sub/mod.rs`, `mihomo.rs`, `safe_http.rs`, `system.rs`, `config.rs`, `api/vkturn.rs`, `multiwan/autotune.rs`).

### План волн
- [IN_PROGRESS] **Волна 1 (Critical C-01..C-03 + Раздел 9 VK-туннель [БС]):** `watchdog.rs`, `scripts/router-deadman-switch.sh`, `scripts/safe-server-switch.ps1`, `.gitattributes`, `vkturn/tunnel.rs`, `vkturn/tests.rs`, `api/routing/gaming.rs`, `api/tests.rs`.
- [NEXT] **Волна 2 (High H-01..H-13 + Раздел 6 AdGuard БС + Раздел 7 Multi-WAN `/32`)**
- [NEXT] **Волна 3 (Ревизия Разделов 1–5: `free_vpn`, `free_wl`, `AdGuard install`, `dns-test`, `csqtt AuthRequired`)**
- [NEXT] **Волна 4 (Medium M-01..M-19)**
- [NEXT] **Волна 5 (Low L-01..L-08)**
- [NEXT] **Финальная приёмка, стенд `192.168.1.1`, коммит беты `v1.18.1-beta.2`**

### Зафиксированные инварианты перед кодом
1. **I-AGH-1 (Неблокирующая фоновая установка AdGuard Home с прогрессом):** `POST /api/adguard/install` запускает single-flight `tokio::spawn` и мгновенно возвращает статус, отдавая живой прогресс через `GET /api/adguard/install/status`. Прямые попытки используют короткий connect-таймаут (`5s`); при активном не-DIRECT прокси используется `static.adguard.com` в приоритете (без `rev()` на github перед adguard), а загрузка стримится чанками на диск без аллокации всего архива в RAM.
2. **I-IP6 (Без шума `ip6tables` в логах):** `system::run_ip6tables_ok` подавляет вывод stdout/stderr, не засоряя журнал строками `Bad rule` / `No chain`.
3. **I-FREESUB-1 (Автозасев при включении + параллельные источники + прогресс-бар):** `enable_both_free_subs` засеивает `free_vpn.yaml` и `free_wl.yaml` из `build_embedded_seed_yaml(mode)` вместо пустых `proxies: []`. При наличии живого туннеля `fetch_sources_or_cache_with` не ждёт последовательно прямого таймаута 6–10 с перед прокси, а гонит direct/proxy параллельно (с фору 1.2 с для RU/Яндекс Диска) и сохраняет адекватное окно для `zieng2`/`igareck`. `FreeSubStatus` отдаёт вычисленный `progress` (0–100%).
4. **I-PING (Без ложных `-1` при пинге пулов):** `execute_ping_servers` и `ping_all_url` разрешают таймаут до `4500 мс`, а виртуальные пулы (`free_wl`/`free_vpn`) при таймауте основной L7-цели имеют fallback на `cp.cloudflare.com/generate_204`.
5. **I-BOOT-DNS (Стартовый reload Mihomo + честный `dns-test`):** `mihomo::reload_config` даёт 35 с на `/configs?force=true` с 1 ретраем на старте; `POST /api/diagnostics/dns-test` добавляет проверку доступности домена через активный прокси Mihomo при пустом локальном DNS.

### План шагов
- [IN_PROGRESS] **Шаг 1 (Бэкенд):**
  - `backend/src/system.rs` (`run_ip6tables_ok` подавляет stderr)
  - `backend/src/mihomo.rs` + `backend/src/api/servers/mod.rs` (`reload_config` 35s + ретрай, `ping_all_url` 4500ms + fallback виртуальных пулов)
  - `backend/src/api/dns_adguard.rs` (`test_dns_domain` proxy check + timeout `lookup_host`; async `/api/adguard/install` + `GET /api/adguard/install/status`)
  - `backend/src/adguard/service.rs` (`AdGuardInstallStatus`, `install_adguard_package_with_progress`, streaming на диск, connect_timeout 5s, правильный порядок CDN/proxy)
  - `backend/src/free_sub/mod.rs` (`enable_both_free_subs` seed, `fetch_sources_or_cache_with` race, `FreeSubStatus.progress`, актуализация сидов `embedded_vpn_seed.txt` / `embedded_whitelist_seed.txt`)
- [NEXT] **Шаг 2 (Фронтенд):**
  - `frontend/src/types.ts`, `frontend/src/components/AdGuard.tsx` (прогресс-бар установки + поллинг `/api/adguard/install/status`)
  - `frontend/src/components/servers/FreeSubCard.tsx`, `frontend/src/components/servers/ServerList.tsx` (визуальные прогресс-бары для `free_vpn` и `free_wl`)
- [NEXT] **Шаг 3 (Проверки и стенд `192.168.1.1`):**
  - `cargo test`, `npm test`, `npm run build`, кросс-компиляция aarch64, заливка на `192.168.1.1`, проверка всех сценариев + визуальный аудит скриншотов -> запрос разрешения коммита и релиза `v1.18.1`.
- [DONE] **Шаг 4 (Фикс рассинхрона `vkturn.streams` и `active_profile.power`):**
  - `backend/src/config.rs` (`set_vkturn_streams`, самолечение рассинхрона в `migrate_legacy_vkturn_config`, регрессионные тесты `regression_vkturn_set_streams_syncs_active_profile_power_and_respects_limit` и `regression_vkturn_migration_heals_streams_and_profile_power_desync`)
  - `backend/src/multiwan/autotune.rs` (`apply_vkturn_step` использует `set_vkturn_streams`)
  - `backend/src/api/vkturn.rs` (`save_vkturn_config` использует `set_vkturn_streams` и синхронизирует `prof.power` при `body.peer` = `csqtt://`)
