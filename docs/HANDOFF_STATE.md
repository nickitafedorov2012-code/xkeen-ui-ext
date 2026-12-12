# HANDOFF STATE — XKeen Route

## Последнее обновление: 2026-12-12 19:05 MSK

## Статус: [DONE] — Исправлены все 7 аудиторских замечаний Zero-Visit Fleet Control Plane

### Выполненные шаги [DONE]
- **Фикс #1 [DONE]:** `backend/src/config.rs` (`FleetConfig::managed_provider_mirrors`), `backend/src/fleet/mod.rs`, `backend/src/transaction.rs` (`validate_and_sanitize_config_with_source` с передачей `self.write_source`), `backend/src/fleet/apply.rs` (`apply_profile_to_config` до 4 URL, `ensure_fleet_providers_in_yaml`, `apply_manifest` со снятием `yaml_before` и заглушкой `providers/{pid}.yaml`), `backend/src/api/servers/subscriptions.rs` (`sync_all_mobile_providers` / `try_refresh_provider_urls` с фоллбэком до 4 зеркал).
- **Фикс #2 [DONE]:** `backend/src/fleet/apply.rs` (`check_channel_health` + `rollback_manifest_changes` с откатом `config.json` + `config.yaml` через `commit_and_reload` и фоллбэком, восстановлением `vkturn`, обновлением подписок и записью в `bad_versions`).
- **Фикс #3 [DONE]:** `backend/src/fleet/agent.rs` + `backend/src/fleet/ota.rs` (атомарное сохранение `fleet_state.json` сразу после `apply_manifest`, после `csqtt-client`, и строго ДО `install_from_staged` для `xkeen-route` с откатом только при синхронном `Err`).
- **Фикс #4 [DONE]:** `backend/src/vkturn/health.rs` (`install_core_from_staged`: 5с smoke-тест `&new_path` до `rename`, строгий цикл `MAX_HEALTH_POLLS = 8` через `evaluate_core_health_poll`, откат `.bak` при сбое).
- **Фикс #5 [DONE]:** `frontend/src/styles/base-header.css` (`@media (max-width: 560px) .app` без горизонтального раздувания) и `frontend/src/components/FleetBanner.tsx` (адаптив 390×844 и аудит ФЗ-281).
- **Фикс #6 [DONE]:** `backend/src/ru_cloud.rs` (`discover_direct_wan_os`) и `backend/src/free_sub/mod.rs` (`resolve_yandex_disk_download_url`: приоритет `ru_cloud` при `proxy_url.is_none()`).
- **Фикс #7 [DONE]:** `backend/src/api/backups.rs` (`restore_backup` / `restore_backup_direct` под `fleet.sealed`), `backend/src/api/system_ssh.rs` (`save_config_file("mihomo")` с 403 при удалении managed-провайдера), `backend/src/api/servers/subscriptions.rs` (`delete_provider` / `update_provider_hwid` с 403 под `fleet.sealed`), `.gitignore` (`tools/*/target/`, `node_modules/`), удалена мусорная `node_modules/`.
- **Верификация [DONE]:**
  - `cargo test` (Full): **1033 passed, 0 failed** (72.20s).
  - `cargo test --no-default-features --features lite` (Lite): **1031 passed, 2 failed** (2 предсуществующих падения в нетронутом `routing::tests`).
  - `cargo clippy --all-targets`: **0 errors**.
  - `tools/fleet-sign`: `cargo test` **1/1 passed**.
  - `frontend`: `npm test -- --run` (**56/56 files, 425/425 tests passed**), `npm run build` (**OK**).
  - Playwright-аудит (`1440×900` и `390×844` для `FleetBanner` в `paused_unpaid` и `FleetSettingsCard` в обычном и `sealed = true` режимах): `overflowX = false`, без обрезаний, `undefined` и запрещённых слов ФЗ-281.

### [NEXT]
- Ожидание разрешения пользователя на коммит («Можно ли делать коммит?») и подтверждения версии (`v1.18.1-beta.4`).
- **[NEXT]**:
  - Фикс #3 (`backend/src/fleet/agent.rs`, `backend/src/fleet/ota.rs`)
  - Фикс #4 (`backend/src/vkturn/health.rs`)
  - Фикс #6 (`backend/src/ru_cloud.rs`, `backend/src/free_sub/mod.rs`)
  - Фикс #7 (`backend/src/api/backups.rs`, `backend/src/api/system_ssh.rs`, `.gitignore`, удаление `node_modules/`)
  - Фикс #5 (`frontend/src/styles/base-header.css`, `frontend/src/components/FleetBanner.tsx`)
  - Полная верификация + Playwright скриншоты

---

## Предыдущее обновление: 2026-12-12 16:46 MSK

## Статус: [DONE] — Zero-Visit Fleet Control Plane (Мастер-промпт v3) реализован и проверен на `192.168.1.1`

### Выполненные волны [DONE]
- **Волна 0 [DONE]:** Прочитаны 3 файла правил, `docs/CODE_MAP.md`, `docs/HANDOFF_STATE.md`; зафиксированы контракты.
- **Волна 1 [DONE]:** `backend/src/config.rs` (`FleetConfig`), `backend/src/safe_http.rs` (Fake-IP `198.18.0.0/15`, без блокирующего `socket_addrs()`), `backend/src/ru_cloud.rs` (физический WAN + PPPoE `ppp0` fallback, UDP-53 DNS, ручной цикл редиректов `MAX_REDIRECTS=3`, Яндекс Диск файл/папка, потоковое скачивание + SHA-256), `backend/src/fleet/manifest.rs`, `tools/fleet-sign/`, `tests/fixtures/fleet/golden*`, `.gitignore`.
- **Волна 2 [DONE]:** `backend/src/free_sub/mod.rs`, `backend/src/api/servers/subscriptions.rs` (`ru_cloud`, `--max-time 8`, `refresh_all_mobile_subs`), `backend/src/vkturn/subscriptions.rs` (защита RU/presigned S3 URL, `ru_cloud`, `refresh_all`), `backend/src/updater.rs` (`install_from_staged`, `sync` до `rm` + проверка HTTP `127.0.0.1:1001`), `backend/src/vkturn/health.rs` (`fleet_core_override`, `active_core_tag`, `install_core_from_staged`, удалён `bytes.clone()`), `backend/src/api/vkturn.rs`, `backend/src/transaction.rs` (`ConfigWriteSource`, `begin_fleet`, `validate_seal_policy`), `backend/src/system.rs` (`is_usb_storage`), `backend/src/logger.rs` (`init_with_mode`), `backend/src/fleet/ota.rs`.
- **Волна 3 [DONE]:** `backend/src/fleet/{mod,apply,agent}.rs`, `backend/src/api/fleet.rs`, `backend/src/api/system_ssh.rs`, `backend/src/api/backups.rs`.
- **Волна 4 [DONE]:** `backend/src/api/{mod,router}.rs`, `backend/src/main.rs`, `frontend/src/types.ts`, `frontend/src/components/FleetBanner.tsx`, `frontend/src/components/FleetBanner.test.tsx`, `frontend/src/components/settings/FleetSettingsCard.tsx`, `frontend/src/components/Settings.tsx`, `frontend/src/App.tsx`, `docs/FLEET.md`.
- **Волна 5 [DONE]:** `cargo test` Full (**1021/1021 passed** + новый тест `test_parse_direct_wan_from_ip_cmds_supports_pppoe_peer`), `cargo test --no-default-features --features lite` (1019 passed; 2 предсуществующих падения в нетронутом `routing::tests`), `cargo clippy --all-targets` (0 errors), `tools/fleet-sign` (`cargo test` 1/1 + golden round-trip), `frontend` (`npm run build` OK, **56/56 files, 424/424 tests passed**), `cargo zigbuild --release --target aarch64-unknown-linux-musl` (`v1.18.1-beta.4` OK).
- **Волна 6 [DONE — Стенд `192.168.1.1`]:**
  - Создан бэкап панели `xr-20261212-141855-759` и SSH-бэкапы `.bak.pre_fleet`.
  - Подтверждён живой опрос по физическому WAN `ppp0` (`109.184.62.213`) с WAN DNS `[213.177.96.201, 213.177.97.201, 77.88.8.8]`, резолвом Яндекс Диска (`https://disk.yandex.ru/i/xXnBLHAuIfFpSA`) + 302-редиректом и отклонением неподписанного файла периметром Ed25519 (573 мс).
  - Подтверждена пломба `fleet.sealed = true` на `/api/fleet/settings` и `/api/config-files/save` (`route`).
  - Проведён визуальный аудит скриншотов на десктопе `1440x900` и мобильном `390x844`, исправлен перенос `FleetBanner.tsx` на 390px, пересобран фронтенд.
  - Выполнен полный откат `192.168.1.1` к исходному `1.18.1-beta.3` и `config.json`.

### [NEXT]
- Ожидание разрешения пользователя на коммит («Можно ли делать коммит?») и подтверждения версии (`v1.18.1-beta.4`) + записи «Что нового» в `DEVELOPMENT.md`.

---

## Предыдущее обновление: 2026-12-12 12:20 MSK

## Статус: [DONE] — Исправлены Косяки #10 (AdGuard zombie start) и #11 (TorrServer/AdGuard GC Thrashing + stack_memory)

### Выполненный шаг [DONE]
- **Косяк #10 (AdGuard Home 6 дефектов):**
  - `backend/src/adguard/service.rs`: синхронное выключение/включение `apply_adblock_toggle`/`apply_integration_toggle`, `ENABLED=yes` + guard в `generate_adguard_init_script_content_with_mem`, авто-инжекция `ENABLED=` и guard в `patch_adguard_init_script_enabled`/`set_init_script_enabled`, актуализация существующих `GOMEMLIMIT`/`GOGC` в `patch_adguard_init_script_memory_limits`/`ensure_init_script_memory_limits`.
  - `backend/src/api/dns_adguard.rs`: `adguard_set_protection` + транзакционный `adguard_service` (`stop` сбрасывает оба флага, пересобирает `config.yaml`, снимает `iptables`; `start`/`restart` синхронизируют конфиг).
  - `backend/src/watchdog.rs` + `backend/src/main.rs`: `should_stop_idle_adguard(enabled, integration_choice_locked, process_running, protection_enabled)` выгружает `AdGuardHome` при `!enabled && (!protection_enabled || integration_choice_locked)` и удаляет осиротевший `AUTO-ADGUARD-DNS`; стартовая ветка `else` в `main.rs` гасит висящий `AdGuardHome` сразу при старте панели.
  - `backend/src/api/system_ssh.rs`: `POST /api/service` `stop` останавливает `AdGuardHome` и снимает `XKEEN_ADGUARD` без изменения флагов в `config.json`; `start`/`restart` поднимают `AdGuardHome`, если он включён.
- **Косяк #11 (TorrServer & AdGuard GC Thrashing + `stack_memory`):**
  - `backend/src/system.rs`: `recommended_adguard_memory_profile` повышен до `(64, 40)` / `(112, 50)` / `(160, 60)`; реализованы `recommended_torrserver_memory_profile`, `patch_torrserver_init_script_limits`, `heal_torrserver_init_script_file` (без `S*.bak` в `/opt/etc/init.d/`, бэкап в `/opt/var/torrserver/`) и `heal_torrserver_memory_limits` (мягкий рестарт только при отсутствии активных `ESTABLISHED`-стримов на `:8090`); добавлены `TorrServer` и `external_services_rss_mb` в `get_stack_memory_info`.
  - `backend/src/main.rs`: фоновый запуск `system::heal_torrserver_memory_limits` при старте панели.
- **Верификация:**
  - `cargo test --quiet`: **1001/1001 passed** (75.81s).
  - `npm test -- --run`: **55/55 files, 422/422 tests passed**.
  - `npm run build` (`tsc && vite build`): **OK**.
- **[NEXT]:** Ожидание указаний пользователя (тест на стенде `192.168.1.1` / разрешение коммита и номер версии).

---

## Предыдущее обновление: 2026-12-12 11:52 MSK

## Статус: [DONE] — Полная адаптация XKeen Route под `mipsel` (MT7621A, softfloat, 32-bit LE)

### Выполненный шаг [DONE]
- **Узлы 1–6 реализованы и проверены:**
  - `backend/src/adguard/service.rs`: `detect_adguard_arch_with_endian`, `detect_adguard_arch` с `cfg!(target_endian = "little")`, fail-closed ELF-валидация `extracted_bin` через `updater::validate_elf_header` + тест `test_detect_adguard_arch_mips_uname_respects_little_endian`.
  - `backend/src/api/zapret/diagnostics.rs`: `zapret_target_tuple`, передача `ZAPRET_TARGET_ARCH`/`ZAPRET_Z2_ARCH` в shell (`install` и `rollback_v1`/`switch_engine`) с фоллбэком `od` + `hexdump`, fail-closed ELF-валидация `nfqws`/`nfqws2` + тест `test_zapret_target_tuple_mipsel_vs_mips`.
  - `backend/src/updater.rs`: строгий softfloat в `find_mihomo_asset_with_variant` (защита от алфавитной ловушки `hardfloat` < `softfloat` в GitHub API) и `detect_mihomo_arch` + тест `test_find_mihomo_asset_mipsle_rejects_hardfloat_alphabetical_trap`.
  - `backend/src/vkturn/mod.rs`, `backend/src/vkturn/health.rs`, `backend/src/api/vkturn.rs`: `is_core_arch_supported`, `unsupported_arch_message`, поля `arch`/`core_supported`/`unsupported_reason` в `GET /api/vkturn/status`, быстрый отказ в `install_core`/`start`/`restart`/`check_vkturn_links`/`probe_vkturn` без блокировки `decrypt-profile` + тест `test_vkturn_core_arch_supported_and_status_fields`.
  - `frontend/src/types.ts`, `frontend/src/components/vkturn/VkTurnHeader.tsx`, `frontend/src/components/VkTurn.test.tsx`: баннер `vkturn-unsupported-arch-banner` и `disabled` кнопок `vkturn-header-install-btn`/`vkturn-toggle-btn` при `core_supported === false`.
  - `backend/src/multiwan/scripts/wan_bench.sh`: расчёт дельты счётчиков байт/дропов и суммы `WAN_SUM_BYTES` через `awk` (float64) с защитой от 32-битного wrap-around `4294967296`.
  - `setup.sh`: `export PATH="/opt/sbin:/opt/bin:/usr/sbin:/usr/bin:/sbin:/bin:$PATH"` и фоллбэк `get_arch()` по `uname -m` + 6-му байту ELF (`EI_DATA`).
- **Верификация:**
  - `cargo test`: **998/998 passed**
  - `npm test -- --run`: **55/55 files, 422/422 tests passed**
  - `npm run build` (`tsc && vite build`): **OK**
  - Статический аудит `backend/src`: 0 вхождений `std::sync::atomic::AtomicU64`/`AtomicI64`, 0 небезопасных матчей `"mips"` без `target_endian`.
  - Кросс-компиляция `mipsel-unknown-linux-musl` локально недоступна (в окружении установлен только `stable-x86_64-pc-windows-gnullvm`, `cross` и `nightly` отсутствуют).
- **[NEXT]:** Ожидание указаний пользователя (тест на стенде / коммит и версия).

---

## Предыдущее обновление: 2026-12-10 01:55 MSK

## Статус: [DONE] — Оптимизация ОЗУ и поллинга проверена на `192.168.1.1` (`v1.18.1-beta.3`)

### Выполненный шаг [DONE]
- **Файлы:** `backend/src/system.rs`, `backend/src/main.rs`, `backend/src/adguard/service.rs`, `backend/src/adguard/mod.rs`, `backend/src/watchdog.rs`, `backend/src/mihomo.rs`, `backend/src/routing/tests.rs`, `frontend/src/components/Servers.tsx`, `frontend/src/components/Dashboard.tsx`, `frontend/src/components/TrafficGraph.tsx`, `frontend/src/components/Header.tsx`.
- **Результат:**
  1. Исправлен баг #10: `apply_adblock_toggle(..., false)` сбрасывает `cfg.adguard.enabled = false` и ставит `integration_choice_locked = true`, чтобы сторож не воскрешал `AdGuardHome` (~81–121 МБ ОЗУ) при выключенном тумблере. Проверено на `192.168.1.1` (4+ мин): `AdGuardHome` остаётся остановлен (`0.0 MB`), `iptables_active: false`, `watchdog.enabled: false`.
  2. Исправлен `sync_mihomo_memory_profile` (`apply_mihomo_memory_profile_to_xkeen_json`) + вызов при старте панели в `main.rs`: раньше на дефолтном `/opt/etc/xkeen/xkeen.json` (`{"rci_token": ""}`) секция `xkeen` отсутствовала, запись молча пропускалась, и `S05xkeen` запускал Mihomo с `GOMEMLIMIT=243MiB` (50% ОЗУ). Теперь автоматически пишется `xkeen.mihomo.gomemlimit_mb = 84`, `gogc = 50`.
  3. Добавлен адаптивный `GOMEMLIMIT`/`GOGC` для `AdGuardHome` (`40/35`, `56/45`, `96/60`) с автопатчем `S99adguardhome` и передачей env в `service_action`; проверено на `192.168.1.1` (`S99adguardhome` пропатчен на `56MiB` / `45`).
  4. В `watchdog.rs` добавлена проверка реального PID `AdGuardHome` (`is_process_running`) перед попыткой перезапуска; `PROXIES_CACHE_TTL_SECS` увеличен с 3 до 5 с.
  5. Устранён шторм поллинга на фронтенде (`Servers.tsx`, `Dashboard.tsx`, `TrafficGraph.tsx`, `Header.tsx`): добавлены `document.hidden`, `inFlight`-гарды, O(1) `Map` в `Servers.tsx` и снижена частота опроса.
  6. Сборка и деплой на `192.168.1.1`: `aarch64-unknown-linux-musl` `v1.18.1-beta.3`, бэкап панели `xr-20261209-223513-584` + `.bak.pre_memfix`, доступная ОЗУ выросла с `64 MB` до `108–191 MB`.

### [NEXT]
- Ожидание подтверждения пользователя на коммит и номер версии (`v1.18.1-beta.3`).

---

## Предыдущее обновление: 2026-12-07 07:49 MSK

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
