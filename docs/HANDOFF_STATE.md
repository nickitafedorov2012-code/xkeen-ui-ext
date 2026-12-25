# HANDOFF STATE — XKeen Route

## Последнее обновление: 2026-12-26 00:31 MSK

## Статус: [DONE] — Тотальный аудит, исправления, чистый рефакторинг и Quality Gate (0 предупреждений) завершены

### Итоговая верификация `[DONE]` (вычислительный ПК `192.168.2.118` `hermes-pc` + локальный фронтенд)
- **Backend `cargo clippy --offline --all-targets -- -D warnings`:** **EXIT 0 — 0 предупреждений** в `bin` и `test` (было 148 bin + 291 test = 439).
- **Backend `cargo test --offline --quiet` (Full):** **1075 passed, 0 failed, 0 ignored** (`55,84 с` на `.118`).
- **Backend `cargo test --offline --no-default-features --features lite --quiet` (Lite):** **1075 passed, 0 failed, 0 ignored** (`55,85 с` на `.118`).
- **Backend `#[allow(...)]`:** **0** вхождений во всём `backend/src/` (было 18).
- **Frontend `npx tsc --noEmit`:** **EXIT 0 (0 ошибок)**.
- **Frontend `npm test -- --run`:** **58/58 файлов, 444/444 тестов PASS**.
- **Frontend `npm run build`:** **EXIT 0 (125 модулей, 2,85 с)**.
- **Frontend `as any` / `@ts-ignore` в рабочем коде:** **0** (остались `25` старых `// @ts-ignore` только в `.test.*`).
- **Визуальный аудит скриншотов (Read-Only preview на реальных данных `192.168.1.1:1001`):** проверены `dashboard_dark`, `dashboard_light`, `servers_dark`, `whitelist_light_fixed`, `servers_light_fixed`, `zapret_light`, `settings_light`. Пойманы и исправлены 2 дефекта контраста в светлой теме (`Whitelist.tsx` `#f1f5f9`/`#94a3b8` → CSS-токены; `ActiveServerBanner.tsx` кнопка `Импорт ссылки` `btn sm ghost` → `btn sm`).
- **Документы обновлены:** `docs/CODE_MAP.md`, `docs/REWORK_FIRST.md`, `docs/FIX_LEDGER.md`, `docs/HANDOFF_STATE.md`.
- **Роутеры:** рабочий `192.168.2.1` не тронут; на тестовом `192.168.1.1` выполнялось только Read-Only чтение (`v1.18.1-beta.6.0`, `full`). Коммиты/теги/пуш/деплой НЕ выполнялись.

### Следующий шаг `[NEXT]`
- Ожидание решения пользователя: (1) согласование версии для коммита/бета-тега (`1.Y.Z.W` / `-beta.N`); (2) при необходимости деплоя на тестовый `192.168.1.1` — подтвердить обновление изменённого SSH host key `192.168.1.1:222` и сборку `aarch64-unknown-linux-musl` (установить `zig` или собрать через CI); (3) при желании — сжать глобальный `C:\Users\internet\.gemini\config\GEMINI.md` (`22 369` байт) и закрепить правило про `hermes-pc`.

---

## Предыдущее обновление: 2026-12-26 00:06 MSK

## Статус: [DONE] — Волны 1–2 завершены; Full/Lite тесты и `clippy --bin` 100% GREEN

### Что сделано и проверено
- **Backend `cargo test` (Full):** **1075 passed, 0 failed, 0 ignored** (71,28 с).
- **Backend `cargo test --no-default-features --features lite` (Lite):** **1075 passed, 0 failed, 0 ignored** (71,27 с).
- **Backend `cargo clippy --bin xkeen-route -- -D warnings`:** **PASS — 0 предупреждений** (было **148**).
- **Backend `auth::tests` (после переноса `revoke_token` в `mod tests`):** **19 passed, 0 failed** (13,54 с).
- **Backend `cargo clippy --all-targets`:** **0 bin-предупреждений**, **156 test-only предупреждений** (было **291**).
- **Backend `#[allow(...)]`:** **0** во всём `backend/src/` (было **18**).
- **Frontend:** `tsc --noEmit` (0 ошибок), `npm test -- --run` (**58/58 файлов, 444/444 тестов**), `npm run build` (OK). **0 `as any`**, **0 `@ts-ignore`** в рабочем коде (`25` `// @ts-ignore` только в `.test.*`).
- **Бенчмарк ПК `.118` (`hermes-pc`, 16 ядер):** **1075 passed, 0 failed, 0 ignored** — прогретый прогон `56,05 с` (`56,39 с` wall) против `71,28 с` на ноутбуке (**−15,2 с / −21,4% / 1,27× быстрее**); холодная сборка всех зависимостей `48,92 с`, сборка бинарника `xkeen-route` + линковки `~82,9 с`. Изолированный `CARGO_HOME` в `C:\Users\Public\xkeen-cargo-home` (глобальный `~/.cargo/config.toml` с `rsproxy-sparse` не тронут), рабочий каталог `C:\Users\Public\xkeen-build`.
- **Документы обновлены:** `docs/CODE_MAP.md` (`WhitelistClassifierModal.tsx`), `docs/REWORK_FIRST.md`.

### Следующий шаг `[NEXT]`
- При желании: перенести `~/.cargo/registry` на `.118` для ускорения будущих прогонов; добить оставшиеся `156` test-only clippy-предупреждений и `25` тестовых `// @ts-ignore`; выполнить локальный визуальный аудит скриншотов (тёмная/светлая темы); обновить `docs/FIX_LEDGER.md` и согласовать версию `1.Y.Z.W` перед коммитом.

---

## Предыдущее обновление: 2026-12-25 23:23 MSK

## Статус: [IN_PROGRESS] — Волна 2: Фикс 3 оставшихся тестов бэкенда + 0 предупреждений Clippy + удаление всех 18 `#[allow(...)]` + чистый рефакторинг

### Результат Волны 1 (`@gatekeeper-2` #55)
- **Frontend:** 100% GREEN (`tsc --noEmit`: 0 ошибок, `vitest`: **57/57 файлов, 441/441 тестов**, `npm run build`: OK).
- **Backend:** 1072/1075 passed (Full и Lite идентично); 3 точечных фейла в файлах `@be-core-fixer` (`regression_xkeen_service_fallback_starts_mihomo_and_verifies_process`, `tail_handles_multibyte_boundary`, `perform_commit_rollback_records_own_yaml_write_hash`); `cargo clippy --all-targets`: 0 ошибок (140 bin + 284 test warnings).

### Текущий шаг `[IN_PROGRESS]` (Финальный срез Волны 2 — `@gatekeeper-2` на `gemini-4-hydrogen-high`)
- **Все 5 воркеров Волны 2 `[DONE]`:**
  - `@fe-fixer` (#61) — Frontend Wave 2 прошёл `@gatekeeper-2` (#65): `tsc --noEmit` 0 ошибок, `vitest` **58/58 файлов, 444/444 тестов**, `npm run build` OK.
  - `@be-zapret-fixer` (#63) — 0 `#[allow(...)]`, `dead_code` под `#[cfg(test)]`, clippy-правки в `zapret.rs`, `api/zapret/*`, `subscriptions.rs`, `api/vkturn.rs`, `api/tests.rs`, `antigravity.rs`, `updater.rs`, `notifications.rs`, `cdn_discovery.rs`, `override_sync.rs`.
  - `@be-core-fixer` (#64) — исправлены все 3 фейла тестов Волны 1 + 0 `#[allow(...)]` + clippy-правки в `main.rs`, `api/{status,mod,system_ssh}.rs`, `safe_http.rs`, `transaction.rs`, `frontend.rs`, `vkturn/*`, `system.rs`, `logger.rs`, `adguard/*`, `auth.rs`, `fleet/ota.rs`.
  - `@be-routing-fixer` (#66) — 0 `#[allow(...)]`, перенос mid-file `#[cfg(test)]`, clippy-правки в `failover/*`, `routing/*`, `api/routing/*`, `watchdog.rs`, `bot.rs`, `api/domains.rs`.
  - `@be-refactor-2` (#67) — 0 `#[allow(...)]`, перенос mid-file `#[cfg(test)]`, clippy-правки в `mihomo.rs`, `config.rs`, `traffic.rs`, `subscription_parser.rs`, `ru_cloud.rs`, `multiwan/*`, `free_sub/mod.rs`.
- **Квота:** `gemini-4-neon-medium` исчерпал лимит (429), `@gatekeeper-2` переключён на `gemini-4-hydrogen-high` (100% квоты).
- **Следующий шаг `[NEXT]`:** Проверить отчёт `@gatekeeper-2`, добить оставшиеся clippy-предупреждения до 0 (если есть), обновить `docs/REWORK_FIRST.md`, `docs/FIX_LEDGER.md`, `docs/CODE_MAP.md`, провести визуальный аудит скриншотов и выдать итоговый отчёт.

---

## Предыдущее обновление: 2026-12-25 22:48 MSK

## Статус: [IN_PROGRESS] — Волна 1: Закрытие 5 REOPENED багов + Critical/High Backend + High/Medium Frontend

### Текущий шаг `[IN_PROGRESS]`
- **Согласованные решения по развилкам:**
  1. 8 продуктовых развилок `BLOCKED` (`11, 16, 31, 38, 42, 45, 69, 115`) остаются в `BLOCKED`; по Багу 116 сохраняем RAM-сбережение и чиним `adblock_enabled` в `watchdog.rs`.
  2. 46 тестовых `dead_code` переводим под `#[cfg(test)]` (в Волне 2), 2 полностью мёртвых символа (`is_usb_storage`, `FREE_SPACE_HEADROOM_BYTES`) удаляем, все 18 `#[allow(...)]` убираем без заглушек.
- **Параллельный рой Волны 1 (изолированное владение файлами, 0 пересечений):**
  - `@be-zapret-fixer`: `api/zapret/diagnostics.rs`, `api/zapret/presets.rs`, `zapret.rs` (Critical самодедлок + I3 + сетевой I/O, Bug 111, stale lockdir backoff).
  - `@be-core-fixer`: `main.rs`, `api/status.rs`, `safe_http.rs`, `transaction.rs`, `api/system_ssh.rs`, `frontend.rs`, `vkturn/health.rs`, `system.rs`, `logger.rs`, `adguard/yaml.rs`, `auth.rs`, `api/mod.rs`, `fleet/ota.rs` (Critical `/api/logs/ws` shutdown, unawaited future, truncate, SSRF redirects, rollback hash, `.kill_on_drop(true)`, asset priority, секреты в логах).
  - `@be-routing-fixer`: `failover/switcher.rs`, `failover/tests.rs`, `api/routing/gaming.rs`, `watchdog.rs`, `bot.rs`, `api/domains.rs` (REOPENED Bugs 5, 6, 32, 33, 116, flaky amnesty test, единый core доменов).
  - `@fe-fixer`: `frontend/src/**` (6 High + Medium багов, удаление `tabCache.ts` и 18 `any`, Vitest тесты).
  - `@gatekeeper`: единый прогон сборок и тестов после Волны 1.
- **Следующий шаг `[NEXT]`:** Прогон `@gatekeeper` после Волны 1 -> Волна 2 (0 предупреждений `cargo clippy --all-targets`, удаление 18 `#[allow(...)]`, рефакторинг дубля модалки БС и mid-file `#[cfg(test)]`) -> Финальный Quality Gate и визуальный аудит скриншотов.

---

## Предыдущее обновление: 2026-12-25 21:55 MSK

## Статус: [DONE] — Фаза 0: Базовый срез, аудит `REWORK_FIRST.md`, бэкенда и фронтенда

### Выполненный шаг `[DONE]`
- **Базовый срез (`@gatekeeper`):**
  - `git status`: незакоммиченные `backend/src/api/routing/gaming.rs`, `docs/HANDOFF_STATE.md`, `КОСЯКИ.md` (не трогать/не откатывать).
  - `backend`: `cargo test --quiet` — **1057 passed, 0 failed** (2 `dead_code` предупреждения: `system.rs:131`, `fleet/ota.rs:11`).
  - `backend`: `cargo clippy --all-targets` — exit 0, **148 предупреждений** в bin (`vkturn/health.rs:1621` `non-binding let on a future`, `system.rs:2524` `create` без `truncate`, 48 `dead_code`, 98 прочих) + **189 test-only предупреждений**.
  - `frontend`: после `npm ci` — `tsc --noEmit` **PASS (0 errors)**, `npm test -- --run` — **56/56 files, 436/436 tests PASS**, `npm run build` — **PASS (0 warnings)**.
- **Аудит `docs/REWORK_FIRST.md` (`@rework-auditor` + `step2-audit-1..3`):**
  - Шаги 0–1 (баги `37, 1, 13, 70, 91, 36, 114`) и 9 предупреждений компилятора из `REWORK_FIRST.md` — **все уже исправлены в текущем коде** (файл устарел, нужно вычеркнуть).
  - Шаг 4: `main.rs` CDN lock и токен в `bot.rs` исправлены; остаточный флаки-риск в `failover/tests.rs:3616` (`init_quarantine_from_disk()`).
  - Шаг 2 (57 непроверенных `FIXED`): **51 VERIFIED_CLEAN**, **5 REOPENED** (`5, 6, 32, 33, 111`), **1 PARTIAL/SUSPECT** (`116`).
  - Зафиксированы 8 `BLOCKED` пунктов в `FIX_LEDGER.md` (`11, 16, 31, 38, 42, 45, 69, 115`).
- **Аудит Backend (`@be-auditor`):** 3 Critical (самодедлок `zapret_action` с `S51zapret`, инверсия локов I3 + сетевой I/O под `zapret_lock`, дедлок graceful shutdown при открытом `/api/logs/ws`), 4 High (SSRF DNS-rebinding на редиректах `safe_http.rs`, отсутствие `record_own_yaml_write` при commit-confirmed rollback, subprocess timeout без `.kill_on_drop(true)`, приоритет disk/embedded в `frontend.rs`), 6 Medium, 18 `#[allow(...)]`.
- **Аудит Frontend (`@fe-auditor`):** 6 High (неработающая проверка обновлений Mihomo в Lite без Zapret, фейковые 12 точек `PingSparkline` на Dashboard, неконтролируемые штормы поллинга в 5 компонентах, сломанная пауза и ложный счётчик ошибок в `LogsViewer`, `nowrap`-переполнения, порядок импортов CSS ломает светлую тему), 8 Medium, мёртвый код (`tabCache.ts`, `jitter.ts`), 18 не-catch `any`.

### Следующий шаг `[NEXT]`
- Согласовать с пользователем архитектурные развилки и приступить к Фазе 1 (закрытие 5 REOPENED багов + Critical/High бэкенда и фронтенда по RED→GREEN), затем Фазе 2 (Medium + 0 предупреждений `clippy` + удаление `#[allow(...)]`), Фазе 3 (чистый рефакторинг) и Фазе 4–5 (Quality Gate + визуальный аудит скриншотов).

---

## Предыдущее обновление: 2026-12-13 00:40 MSK

## Статус: [DONE] — Реализация пакета P0/P1/P2 для `csqttr/` и `vkturn/`

### Выполненные шаги `[DONE]`
- **P0 1.1 (`csqttr/rust-client/vendor/gooby/src/lua.rs`):** LuaJIT переведён в песочницу (`StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::BIT`), удалены `dofile`/`loadfile`/`load`/`loadstring`/`require`/`module`/`os`/`io`/`package`/`debug`/`ffi`/`jit`, добавлены лимит памяти (4 МБ) и лимит инструкций (`set_hook`), добавлены тесты `sandbox_rejects_dangerous_stdlib_and_infinite_loops`, `sandbox_allows_valid_gooby_fragment_tls_sni_strategy`, `sandbox_memory_limit_blocks_memory_bomb`.
- **P0 1.2 (`csqttr/rust-server/{web_panel.rs, main.rs}`):** закрыта утечка `web_secret_path` на корневой `/manifest.webmanifest` и PWA-роутах, из `authorized()` убрана проверка `startup_main_password`/`db.main_password`, добавлен rate-limiter для `X-Api-Key` / `Authorization: Bearer` (`MAX_API_AUTH_ATTEMPTS`), добавлен `--web-bind` (`CSQTT_WEB_BIND`); тесты `secret_path_hides_root_manifest_and_serves_under_secret_prefix`, `api_rejects_tunnel_main_password_and_rate_limits_failures`, CLI-тест `--web-bind`.
- **P0 1.3 (`xkeen-ui-ext-main/backend/src/vkturn/{health.rs, mod.rs, auth.rs, tunnel.rs}`, `config.rs`, UI):** персистентность `auto_call_ids` в `active_calls.json` (`/tmp/xkeen-route/csqtt/active_calls.json` в `flash_safe_mode`) с очисткой при старте `supervise()`, `AccountSafetyBreaker` + `API 18` баннер 48ч, минимизация `VK_OAUTH_SCOPE = "offline"`, дефолт новых конфигов `auto_js` без поломки старых JSON и ручных ссылок.
- **P0 1.4 (`xkeen-ui-ext-main/backend/src/{config.rs, vkturn/{auth.rs, tunnel.rs, subscriptions.rs}, api/vkturn.rs}`, `frontend/...`):** сквозной SHA-256 DTLS пиннинг (`fp` / `cert_fp` в `csqtt://`, `--server-cert-fingerprint`, поле в профиле/UI).
- **P1 2.1 (`csqttr/domains.txt`, `csqttr/app/src/main/assets/domains.txt`, `csqttr/rust-client/direct_relay.rs`):** удалены 7 IP-чекеров, в `relay_dns_query()` добавлена проверка `src == upstream` и 2-байтного DNS TXID (`test_dns_relay_rejects_spoofed_sender_and_mismatched_txid`).
- **P1 2.2 (`vkturn/{tunnel.rs, mod.rs, health.rs}`, `config.rs`, `VkTurnCoreSettingsTab.tsx`):** диагностика `STUN error 486`, `API 1104`, `DENIED:device_mismatch`, `invalid_worker_count`, детерминированный `device_id`, предупреждение UI при `> 50` или `> 10` на 1 ссылку.
- **P1 2.3 (`vkturn/{health.rs, mod.rs}`, `config.rs`, `api/vkturn.rs`, UI):** опциональный `idle_auto_scale` (`SCALE_WORKERS|4` / восстановление) и защита `WorkerRecoveryPolicy::on_scale`.
- **P1 2.4 (`scripts/build-csqtt-core.sh`, `vkturn/{mod.rs, health.rs}`, `assets/csqtt-client-linux-arm64.gz`):** пересборка ARM64 ядра из `csqttr/rust-client` с обновлением `CORE_SHA256`, периодический авто-возврат `TCP -> UDP` (2–4 ч в простое) и баннер при подозрении на шейпинг TCP (`< 3 Мбит/с`).
- **P1 2.5 (`xkeen-ui-ext-main/docs/BS_TIER2_BACKUP_SPEC.md`):** спецификация абстракции Tier-2 БС-провайдеров (`DION + SRTP` / `VLESS + XHTTP` / `MasterDNSVPN`).
- **P2 3.1 (`csqttr/rust-client/{dns.rs, main.rs}`, `api/vkturn.rs`, `VkTurnCoreSettingsTab.tsx`):** `--bootstrap-dns` (`CSQTT_BOOTSTRAP_DNS`) и `POST /api/vkturn/test-subnets` с кнопкой замера RTT подсетей.
- **P2 3.2 (`vkturn/health.rs`, `csqttr/PORT.md`, `VKTURN_PROMPT.md`):** мониторинг `VmRSS` (`/proc/<pid>/status`, порог `128 МБ`), убран дубль `session_salt`, обновлена документация.
- **Верификация (100% зелёная):**
  - `csqttr/rust-client/vendor/gooby` (`cargo test`): **14 passed** (`2 suites`, 0 failed);
  - `csqttr/rust-client` (`cargo test`): **415 passed, 11 ignored** (`0 failed`);
  - `csqttr/rust-server` (`cargo zigbuild --tests --target aarch64-unknown-linux-musl`): **OK** (скомпилированы и слинкованы все тесты и веб-панель под Linux ARM64);
  - `csqtt-client` ARM64 (`cargo zigbuild --release --target aarch64-unknown-linux-musl --bin client`): **OK**, перепакован в `assets/csqtt-client-linux-arm64.gz`;
  - `xkeen-ui-ext-main/backend` (`cargo test`, Full): **1056 passed, 0 failed**;
  - `xkeen-ui-ext-main/backend` (`cargo test --no-default-features --features lite`, Lite): **1056 passed, 0 failed**;
  - `xkeen-ui-ext-main/frontend` (`npm test -- --run` и `npm run build`): **56/56 files, 436/436 tests passed**, сборка `dist/` **OK**.

### Следующие шаги `[NEXT]`
- Оформление бета-релиза `v1.18.1-beta.6`, коммит и пуш в `nickitafedorov2012-code/csqttr` и `nickitafedorov2012-code/xkeen-ui-ext` с тегом `v1.18.1-beta.6` для сборки в GitHub Actions.

---

## Предыдущее обновление: 2026-12-12 22:11 MSK

## Статус: [DONE] — Системно исправлены все 6 оставшихся косяков (№12–17 из `КОСЯКИ.md`)

### Выполненные шаги `[DONE]`
- **№12 (`backend/src/updater.rs` — SHA-256 верификация ядра Mihomo):**
  - В `MihomoReleaseAsset` добавлено поле `digest: Option<String>` и хелпер `extract_sha256_from_digest` (`sha256:<64hex>`, регистронезависимо).
  - Расширен `extract_hash_from_checksum_text` (markdown-таблицы, бэктики, `name: hex`, `SHA256 (name) = hex`, `<hex> [*]name`, без ложного совпадения `file.gz` с `file.gz.sha256`).
  - Реализованы `select_checksum_assets` (лимит ≤ 4, приоритет точного `<file>.sha256*`), `fetch_github_release_by_tag` (точечный дозапрос с proxy fallback при промахе кэша `per_page=8`), `resolve_release_asset_sha256` (`asset.digest` → checksum-ассеты → `release.body` → extra URLs).
  - В `mihomo_install` добавлена проверка `expected_sha256` ДО скачивания архива (fail-fast + fail-closed) с логированием проверенных источников.
  - Тесты: `regression_12_extract_sha256_from_digest_and_markdown_checksum_variants`, `regression_12_resolve_release_asset_sha256_priority_and_fail_closed`.
- **№14 (`backend/src/api/zapret/diagnostics.rs` — обновление Zapret 2 / `nfqws2`):**
  - Добавлены `normalize_zapret2_tags` (`v1.0.8` + fallback `1.0.8`) и `select_zapret2_archive_asset`.
  - `run_zapret2_upgrade` переведён на GitHub Releases API `/repos/bol-van/zapret2/releases/tags/{tag}` с proxy fallback, единый резолвер `resolve_release_asset_sha256` ДО скачивания архива, proxy fallback при скачивании архива и Lua-скриптов, а также подробное логирование проверенных источников при ошибке.
  - Тесты: `regression_14_zapret2_tag_normalization_and_asset_selection`, `regression_14_zapret2_sha256_resolution_and_fail_closed`.
- **№13 (`backend/src/api/system_ssh.rs`, `frontend/src/api.ts`, `frontend/src/components/Gaming.tsx` — вкладка «Игры» и `Ошибка API`):**
  - На стенде `192.168.1.1` инструментально подтверждена первопричина: `GET /api/xbox-dns/status` и `POST /api/xbox-dns/check` возвращали сырой `Json(...)` без обёртки `api_ok` (`{ success: true, data: ... }`), из-за чего `XboxDns` внутри вкладки «Игры» мгновенно выбрасывал голую `Ошибка API`. Оба хендлера переведены на `api_ok(json!(...))`.
  - В `frontend/src/api.ts` улучшена диагностика: при отсутствии `env.error` выводится `Ошибка API (/api/${cleanPath}): некорректный статус ответа`, а в ошибке таймаута используется реальный `timeoutMs` в секундах вместо хардкода `30 сек.`.
  - В `Gaming.tsx` добавлена явная проверка отсутствия выбранных устройств при включении `compatibility`/`bypass_ru` до отправки запроса.
  - Тесты: `test_xbox_dns_apply_keenetic_route_rci_and_fix_cmd` (`backend/src/api/tests.rs`), `frontend/src/api.test.ts`, `frontend/src/components/Gaming.test.tsx`.
- **№15 (`frontend/src/components/Zapret.tsx`, `frontend/src/components/zapret/CustomSitesBoostSection.tsx` — карточка `/boost`):**
  - На стенде `192.168.1.1` подтверждено, что `/opt/zapret/nfq` и `/opt/zapret2/{binaries,lua}` пусты (`installed: false` от бэкенда корректен).
  - Разведены состояния: `statusError` → `🔴 Ошибка статуса`, `!isInstalled` → `⚪ Требуется Zapret`, далее состояния `/boost` (`выключен (Zapret остановлен)`, `(нет сайтов)`, `выключен`, `активен (N)`).
- **№16 (`frontend/src/components/zapret/DirectServicesAndTuningSection.tsx`, `frontend/src/components/Zapret.tsx` — дубли YouTube/Discord и статусы карточек):**
  - `YouTube Turbo (GGC)` (`youtube_turbo`) сгруппирован внутрь карточки `YouTube Direct`, `Discord Voice RTC` (`discord_voice_udp`) — внутрь карточки `Discord Web & Chat`; в нижней секции DPI Tuning остались только уникальные режимы (`aggressive_dpi`, `isolated_proxy`).
  - В `renderStrategyCard` убран повтор `badgeText` в нижней полоске, убрана тавтология `(Zapret остановлен)` + `Остановлена со службой`, исправлен ложный статус `⚪ ВЫКЛЮЧЕН (Zapret остановлен)` при работающем демоне, выведены `_activeInfo` / `_inactiveInfo`.
  - Заменён дублирующийся `data-testid="zapret-dpi-tuning-grid"` на верхней сетке на `data-testid="zapret-direct-services-grid"`.
- **№17 (`frontend/src/utils/yamlValidator.ts`, `frontend/src/utils/yamlValidator.test.ts` — редактор `config.yaml`):**
  - Поиск двоеточия выполняется вне кавычек и `#`-комментариев; скалярные элементы списка вида `- 127.0.0.1:5354`, `- 127.0.0.1:53`, `- 77.88.8.8:53`, `- example.com:443`, `- [::1]:53` и значения после `key: ` (`listen: 127.0.0.1:5354`) не вызывают ложную ошибку, а реальные нарушения `port:7890` и `mode:rule` по-прежнему ловятся.
- **Верификация (100% зелёная):**
  - `cargo test` (Full): **1049 passed, 0 failed**.
  - `cargo test --no-default-features --features lite` (Lite): **1049 passed, 0 failed**.
  - `cargo clippy --all-targets`: **0 errors**.
  - `tools/fleet-sign cargo test`: **1 passed**.
  - `frontend npm test -- --run`: **56/56 files, 434/434 tests passed**.
  - `frontend npm run build` (`tsc && vite build`): **OK**.
  - Визуальный аудит скриншотов через `read_file` (`Zapret` `1440px` и `390px`, `Игры`, редактор `config.yaml`): замечаний нет.

### Следующие шаги `[NEXT]`
- Ожидание разрешения пользователя на коммит, пуш и тег (предлагаемая версия `v1.18.1-beta.6`).

---

## Предыдущее обновление: 2026-12-12 21:41 MSK

## Статус: [DONE] — Исправлена сборка `mipsel-unknown-linux-musl` (`AtomicU64` -> `portable_atomic::AtomicU64`) и гонка теста в `traffic.rs`

### Выполненные шаги `[DONE]`
- **Фикс сборки `mipsel-unknown-linux-musl`:**
  - `backend/src/api/fleet.rs`: `LAST_MANUAL_CHECK_EPOCH` переведён с `std::sync::atomic::AtomicU64` на `portable_atomic::{AtomicU64, Ordering}`.
  - `backend/src/failover/quarantine.rs`: `QUARANTINE_SAVE_SEQ` переведён с `std::sync::atomic::AtomicU64` на `portable_atomic::AtomicU64`.
  - `backend/src/main.rs`: добавлен статический анти-регрессионный тест `regression_no_std_64bit_atomics_in_backend_src`, запрещающий `std::sync::atomic::AtomicU64`/`AtomicI64` и `core::sync::atomic::AtomicU64`/`AtomicI64` во всех `.rs` файлах `backend/src`.
  - `backend/src/traffic.rs`: добавлена блокировка `TEST_LOCK.lock()` в тест `regression_l03_reset_traffic_clears_down_byte_totals` для исключения гонки по общим счётчикам при параллельном прогоне.
- **Верификация:**
  - `cargo test` (Full): **1045 passed, 0 failed**.
  - `cargo test --no-default-features --features lite` (Lite): **1045 passed, 0 failed**.
  - `cargo clippy --all-targets`: **0 errors**.
  - `tools/fleet-sign cargo test`: **1 passed**.

### Следующие шаги `[NEXT]`
- Ожидание разрешения пользователя на коммит, пуш и тег (предлагаемая версия `v1.18.1-beta.6`, чтобы GitHub Actions собрал `mipsel`, `armv7-v7a`, `arm64-v8a` и опубликовал релиз).

---

## Предыдущее обновление: 2026-12-12 20:13 MSK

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
