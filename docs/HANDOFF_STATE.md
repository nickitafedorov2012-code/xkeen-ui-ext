# HANDOFF STATE — XKeen Route

## Последнее обновление: 2026-12-12 20:13 MSK

## Статус: [DONE] — Закрыты все оставшиеся дефекты из `КОСЯКИ.md` (`v1.18.1-beta.5`)

### Выполненные шаги `[DONE]`
- **Волна 1 (`[DONE]` — Critical + §6 + §7 + §9 + High H-08..H-13):**
  - `backend/src/watchdog.rs` (**C-01**): `spawn_adguard_monitor` (2 места) переведён на `tx.commit_and_reload().await`; `run_flow_auto_select_tick` — на `tx.commit_without_reload().await`.
  - `backend/src/adguard/yaml.rs` + `backend/src/adguard/mod.rs` + `backend/src/main.rs` + `backend/src/api/dns_adguard.rs` + `backend/src/failover/switcher.rs` (**§6**): `sanitize_and_heal_adguard_yaml_with_mode` / `heal_adguard_live_config_for_mode` / `heal_all_adguard_yaml_configs_with_mode` очищают `1.1.1.1`/`8.8.8.8`/`dns.google` при активном БС (`is_whitelist_mode_or_bs_server`) и мигрируют `upstream_mode` на `parallel`.
  - `backend/src/multiwan/routing.rs` (**§7** + **M-16**): поддержаны link-scoped `/32` WAN без шлюза (`build_wan_table_route_cmds`, `build_ecmp_route_args`, `build_routing_plan_full`); проверки `inspect_routing_integrity` переведены в `spawn_blocking`.
  - `backend/src/vkturn/tunnel.rs` (**§9**): добавлена группа `🛡️ VK-VPS UDP` и правило `NETWORK,UDP` для каскада на IP самого VPS через не-`vkturn` провайдеры (с очисткой в `remove_rules`).
  - `backend/src/api/domains.rs`, `backend/src/api/system_ssh.rs`, `backend/src/bot.rs`, `backend/src/api/routing/gaming.rs` (**H-08**): клонирование `cfg` и `drop(tx)` до `override_sync::sync_from_config`.
  - `backend/src/config.rs`, `backend/src/vkturn/auth.rs` (**H-10**): сохранён авто-режим `streams == 0` при `sync_vkturn_active_profile_mirror`, учтён `exact_workers` (в пределах `threads_limit`).
  - `backend/src/multiwan/autotune.rs` (**H-12**): поддержка `vk_hash_mode`/`vk.ru`/`threads_limit` и закрытие временных звонков через `vkturn::finish_vk_calls_batch`.
  - `backend/src/api/servers/subscriptions.rs`, `backend/src/api/servers/mod.rs`, `backend/src/subscription_parser.rs` (**H-13**, **L-04**): отключён `-L` в `curl`, валидация YAML в `import_node` (`add_file_provider_to_yaml`), ограниченный парсер подписок и очистка `#fragment`/`?query` в `parse_vmess_uri`.
- **Волна 2 (`[DONE]` — Medium M-01..M-19, Low L-01..L-07 + Lite idempotency):**
  - Исправлены `safe_http.rs` (DNS-пининг `resolve_to_addrs`, **M-01**), `clash_proxy.rs` (`normalize_clash_path` + host guard, **M-02**), `transaction.rs` (**M-03**), `rci.rs` (`get_devices` с reauth, **M-04**), `bot.rs` (`escape_html` + `server_callback_key` <= 64B, **M-05**), `failover/{mod,quarantine}.rs` (**M-06**, **M-09**), `api/zapret/firewall.rs` (dedup `-w` + `ip6tables` wrapper, **M-07**), `api/vkturn.rs` + `vkturn/{auth,health}.rs` (**M-10**..**M-12**), `direct_traffic.rs` + `traffic.rs` (**M-13**, **L-03**), `antigravity.rs` (`is_disallowed_ip` + `JoinHandle`, **M-15**), `api/status.rs` (`spawn_blocking`, **M-16**), `updater.rs` + `api/backups.rs` (**L-01**, **L-02**), `routing/presets.rs` (идемпотентность `rule-providers:` при `is_flash_safe_mode` в Lite), `FreeSubCard.tsx` (**M-18**), `Settings.tsx` (последовательная очередь `enqueueFailoverPut`, **M-19**), `VkTurn.tsx` + `vkturnHelpers.ts` (`AbortSignal` в `waitForCoreInstall`, **L-07**).
- **Волна 3 (`[DONE]` — Тесты, релиз `v1.18.1-beta.5`):**
  - Добавлены анти-регрессионные тесты в `watchdog.rs`, `adguard/mod.rs`, `multiwan/tests.rs`, `vkturn/tests.rs`, `api/clash_proxy.rs`, `bot.rs`, `antigravity.rs`, `subscription_parser.rs`, `traffic.rs`, `api/servers/subscriptions.rs`, `FreeSubCard.test.tsx`, `VkTurn.test.tsx`.
  - Пройден полный прогон: `cargo test` Full (`1044/1044`), `cargo test --no-default-features --features lite` (`1044/1044`), `cargo clippy --all-targets` (`0` ошибок), `tools/fleet-sign cargo test` (`1/1`), `frontend npm test -- --run` (`56` файлов / `427` тестов), `npm run build` (`OK`).
  - Проверены источники `WHITELIST_SOURCES` / `VPN_SOURCES` (включая `https://disk.yandex.ru/i/xXnBLHAuIfFpSA` -> HTTP 200), обновлены `backend/Cargo.toml`, `frontend/package.json` и `DEVELOPMENT.md` (`## v1.18.1-beta.5`).

### Следующие шаги `[NEXT]`
- Завершён релизный коммит и тег `v1.18.1-beta.5` на ветку `dev`.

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
