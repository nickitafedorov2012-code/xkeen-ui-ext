# Phase 1 — Canonical Bug Register (`xkeen-ui-ext-main`)

> **Generated:** 2026-12-29 | **Owner:** `@mapper` | **Version:** `v1.18.1-beta.14` (`dev` @ `935f779`)
> **Sources:** 100% line-by-line audit across 5 specialized Read-Only auditors (`audit-be-api`, `audit-be-core`, `audit-be-subsystems`, `audit-fe-app`, `audit-fe-ui-ops`) — zero overlaps dropped, 242 unique verified defects.

## 0. Remediation Progress Summary (Final — 100% Complete)

| Severity | Total | FIXED + TESTED | OPEN | Notes |
| --- | ---: | ---: | ---: | --- |
| `P0` | 4 | **4** | 0 | 100% resolved in Wave 1 |
| `P1` | 112 | **112** | 0 | 100% resolved in Wave 1 |
| `P2` | 101 | **101** | 0 | 100% resolved across Waves 1–4 |
| `P3` | 25 | **25** | 0 | 100% resolved across Waves 3–4 |
| **TOTAL** | **242** | **242** | **0** | **ALL 4 WAVES 100% VERIFIED GREEN** (`@gatekeeper` #216/#230: Frontend `tsc` 0 err / Vitest 66 files 548/548 / 0 React `act` warnings / build OK; Backend `clippy` 0 warnings, default 1291/1291, lite 1291/1291, `fleet-sign` 2/2) |

## 1. Summary Matrix (Severity × Category)

| Категория | P0 | P1 | P2 | P3 | Total |
| --- | ---: | ---: | ---: | ---: | ---: |
| `Security` | 3 | 25 | 7 | 1 | **36** |
| `Logic` | 1 | 43 | 37 | 6 | **87** |
| `Concurrency` | 0 | 23 | 25 | 0 | **48** |
| `ErrorHandling` | 0 | 14 | 12 | 0 | **26** |
| `Resource/Perf` | 0 | 5 | 7 | 1 | **13** |
| `Types/Contract` | 0 | 2 | 5 | 3 | **10** |
| `Architecture` | 0 | 0 | 4 | 9 | **13** |
| `DeadCode` | 0 | 0 | 4 | 5 | **9** |
| **TOTAL** | **4** | **112** | **101** | **25** | **242** |

## 2. Summary by Auditor Scope

| Auditor | Scope | Defects |
| --- | --- | ---: |
| `audit-be-api` | `backend/src/api/**`, `auth.rs`, `bot.rs`, `frontend.rs`, `main.rs` (26 files) | 36 |
| `audit-be-core` | `backend/src/{core,services,failover,routing}/**` (42 files) | 55 |
| `audit-be-subsystems` | `adguard/`, `fleet/`, `free_sub/`, `multiwan/`, `vkturn/`, `updater.rs`, `tools/fleet-sign/`, `tests/` (37 files) | 64 |
| `audit-fe-app` | `frontend/{package,vite,tsconfig,index,public}`, `src/{main,App,api,types,constants,hooks,utils}/**` (39 files) | 19 |
| `audit-fe-ui-ops` | `frontend/src/{components,styles,*.test.*}`, `setup.sh`, `scripts/**`, `.github/workflows/**`, Dead/Orphan (189 files) | 68 |
| **TOTAL** | **100% of non-doc repo files (339/339 incl. `backend/Cargo.lock`)** | **242** |

## 3. Canonical Defect Cards (`[BUG-001]` .. `[BUG-242]`)

### P0 — Critical (RCE / Crash on Boot / OOM DoS)

#### [BUG-001] (BE-CORE-002) — P0 | Security
- **Severity:** P0
- **Категория:** Security
- **Локация:** `backend/src/zapret.rs:823, 872-885` (`serialize_zapret_conf_with_adguard`)
- **Трассировка и первопричина:** `sanitized_args = args.replace(['\r', '\n'], " ").replace('"', "")` подставляется в `NFQWS_ARGS="{}"` файла `zapret.conf`, который затем исполняется через `. /opt/etc/zapret/zapret.conf` от `root` в `/opt/etc/init.d/S51zapret`. Внутри двойных кавычек POSIX `sh` раскрывает `$(...)`, `` `...` ``, `$VAR` и `\`.
- **Сценарий воспроизведения (Repro):** Задать `zapret.custom_args = Some("--daemon --qnum=200 $(touch /tmp/pwned)".into())`, вызвать `serialize_zapret_conf_with_adguard` и выполнить `. zapret.conf` в `sh`.
- **Последствия:** Arbitrary command execution от `root` на роутере при старте/перезапуске Zapret.
- **Целевое исправление:** Использовать одиночные кавычки с POSIX-экранированием `'\''` (`NFQWS_ARGS='...'`) и строгий allowlist символов аргументов `nfqws`/`nfqws2` (запрет `$`, `` ` ``, `\`, `;`, `|`, `&`, `>`, `<`).
- **План теста:** Unit-тест с `$(id)`, `` `id` ``, `$HOME`, `\` в `custom_args` — проверка отсутствия неэкранированных подстановок.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_001_zapret_conf_no_shell_injection_in_nfqws_args`)

#### [BUG-002] (BE-CORE-003) — P0 | Security
- **Severity:** P0
- **Категория:** Security
- **Локация:** `backend/src/system.rs:2323-2373` (`build_direct_mihomo_fallback_script`)
- **Трассировка и первопричина:** `config_path` (`cfg.mihomo.config_path`) и `config_dir` подставляются напрямую в одинарные кавычки shell-скрипта (`if [ ! -f '{config_path}' ]`, `nohup "$MIHOMO_BIN" -d '{config_dir}'`), без проверки на `'` и метасимволы (в отличие от `custom_bin` на L2335-2339, который проверяет только `'`, `"`, `;`, но не `$(...)`, `` ` ``, `\n`).
- **Сценарий воспроизведения (Repro):** Задать `mihomo.config_path = "/opt/etc/mihomo/a';id;#.yaml"` при отсутствующем `S05xkeen` -> `start_or_restart_mihomo_core` выполняет произвольную команду через `sh -c`.
- **Последствия:** Shell command injection от `root` через поля конфигурации `mihomo.config_path` / `system.mihomo_bin`.
- **Целевое исправление:** Валидировать `mihomo.config_path` и `system.mihomo_bin` строгим allowlist (`is_valid_init_script_path`) и передавать пути через `Command::env` + `"$VAR"` вместо интерполяции в shell-строку.
- **План теста:** Unit-тест `build_direct_mihomo_fallback_script` с `'` / `$(id)` в `config_path` и `mihomo_bin` — проверка отказа или безопасного экранирования.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_002_direct_mihomo_fallback_rejects_shell_injection`)

#### [BUG-003] (BE-SUB-013) — P0 | Security / Resource/Perf
- **Severity:** P0
- **Категория:** Security / Resource/Perf
- **Локация:** `backend/src/free_sub/mod.rs:5098-5119` (`check_free_sub_stall_watchdog`) -> `backend/src/updater.rs:308-316` (`proxied_client`)
- **Трассировка и первопричина:** При плановой проверке (`periodic_probe_due`, раз в 120 с) watchdog создаёт `crate::updater::proxied_client(&cfg.mihomo_proxy_url())` (дефолтный `Policy::limited(10)` редиректов в `reqwest`) и скачивает `mihomo::FREE_SUB_L7_THROUGHPUT_URL` (`https://speed.cloudflare.com/__down?bytes=50000`) через `resp.bytes()` **без лимита размера тела**. Трафик идёт через недоверенный публичный бесплатный прокси-узел.
- **Сценарий воспроизведения (Repro):** Вредоносный узел из публичной подписки отвечает потоком нулей на высокой скорости (или 302-редиректом на крупный файл / локальный адрес через прокси). В течение 4-секундного окна `resp.bytes()` буферизует 50–150 МБ в RAM.
- **Последствия:** Немедленный OOM-kill демона `xkeen-route` на роутере Keenetic (128–256 МБ RAM); при редиректе на внутренний адрес — SSRF через прокси-клиент.
- **Целевое исправление:** Использовать `crate::safe_http::fetch_bytes_bounded_with_proxy` (с `Policy::none()` и жёстким лимитом `max_bytes = 64 * 1024`) либо читать `resp.chunk()` с жёстким счётчиком байт и `redirect(Policy::none())`.
- **План теста:** Mock HTTP-сервер, отдающий 5 МБ (или 302 на `http://127.0.0.1:9090`), через локальный HTTP-прокси -> загрузка прерывается при >64 КБ, редирект не выполняется.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_003_throughput_probe_enforces_size_limit_and_blocks_redirects`)

#### [BUG-004] (BE-CORE-001) — P0 | Logic
- **Severity:** P0
- **Категория:** Logic
- **Локация:** `backend/src/failover/mod.rs:1314-1317` (`spawn`)
- **Трассировка и первопричина:** В первой строке `tokio::spawn` выполняется `let mut last_device_check = Instant::now() - Duration::from_secs(3600);`. На Linux `Instant` опирается на `CLOCK_MONOTONIC` (uptime ядра). `Instant::sub` паникует (`overflow when subtracting duration from instant`), если `uptime < 3600` с.
- **Сценарий воспроизведения (Repro):** Перезагрузить роутер Keenetic (uptime 20–120 с) -> запуск `xkeen-route` -> `failover::spawn(state)` немедленно паникует.
- **Последствия:** При каждой перезагрузке роутера (uptime < 1 ч) весь фоновый движок Failover, Per-Device Failover и Детектор БС полностью умирает до ручного рестарта.
- **Целевое исправление:** Заменить `last_device_check: Instant` на `Option<Instant>` (`None` -> срабатывает сразу; `last_device_check.is_none_or(|t| t.elapsed() >= Duration::from_secs(dev_interval))`).
- **План теста:** Unit-тест планировщика `device_check_due(last: Option<Instant>, interval: Duration)` с `None` и `Some(Instant::now())`, без вычитания из `Instant::now()`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_004_device_check_due_no_instant_underflow`)

### P1 — High (Security / Data Loss / Broken Core Logic / Deadlocks)

#### [BUG-005] (BE-API-004) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/api/dns_adguard.rs:822-896 (merge_adguard_config_patch, adguard_set_config)`
- **Трассировка и первопричина:** `merge_adguard_config_patch` принимает из JSON-патча произвольные невалидированные `config_path`, `host`, `port`, `dns_port` без вызова `validate_and_sanitize_config` / `validate_system_paths` / проверки loopback для `host`. Значение `adguard.config_path` далее используется для чтения/записи файлов (`backups.rs`, `system_ssh.rs`, `adguard/yaml.rs`), а `adguard.host` — для исходящих HTTP-запросов (SSRF). Дополнительно: на L856 `adguard_enabled_changed` — мёртвая логика (всегда `false`, т.к. L830 игнорирует поле `enabled`).
- **Сценарий воспроизведения (Repro):** `POST /api/adguard/config` с `{"config_path": "/etc/passwd", "host": "169.254.169.254", "port": 80}` -> сохраняется в `config.json` и используется при следующих вызовах AdGuard API и бэкапах.
- **Последствия:** Произвольное чтение/перезапись файлов роутера (Path Traversal) и SSRF.
- **Целевое исправление:** Валидировать `config_path` (строгий префикс `/opt/`, без `..`, проверка `validate_system_paths`), `host` (только loopback/RFC1918 IP без URL-инъекций), `port`/`dns_port` (`1..=65535`); удалить мёртвую ветку `adguard_enabled_changed` или вынести валидацию в единый `config::validate_adguard_config`.
- **План теста:** Unit-тесты на `merge_adguard_config_patch`: отклонение `config_path: "/etc/shadow"`, `"../x"`, `host: "evil.com/a#"` и `port: 0`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `api::dns_adguard::tests::regression_bug_005_adguard_config_patch_validates_path_host_and_ports`)

#### [BUG-006] (BE-API-005) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/api/zapret/diagnostics.rs:687-838 (handle_zapret_install)`
- **Трассировка и первопричина:** В отличие от `handle_zapret_upgrade_v2` (которая проверяет semver через `validate_semver_tag`, сверяет SHA-256 fail-closed и распаковывает через Rust `safe_extract_targz_to_dir`), `handle_zapret_install` (1) **не валидирует `body.version`** через `validate_semver_tag` (L696-716) — строка передаётся в `TARGET_VER` и подставляется прямо в URL GitHub (`.../download/${TARGET_VER}/...`), позволяя path traversal (`../../attacker/repo`); (2) скачивает архив Zapret 2 через `sh -c curl` **без проверки SHA-256**; (3) распаковывает архив через системный `tar -xzf` (уязвимость к Tar Slip / symlink escape).
- **Сценарий воспроизведения (Repro):** `POST /api/zapret/install` с `{"engine":"v2","version":"../../../attacker/malicious"}` -> `curl` качает архив с произвольного пути на GitHub и распаковывает его от root без проверки хэша.
- **Последствия:** RCE / supply-chain компрометация роутера при подмене версии или MITM.
- **Целевое исправление:** Вынести общий безопасный загрузчик-распаковщик из `handle_zapret_upgrade_v2`: обязательный `validate_semver_tag`, загрузка через Rust `state.http`, fail-closed проверка SHA-256 и распаковка через `safe_extract_targz_to_dir`.
- **План теста:** Unit-тест: `handle_zapret_install` отклоняет `version = "../evil"`, `"; id"`, а при несовпадении SHA-256 не записывает бинарник.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `api::zapret::diagnostics::tests::regression_bug_006_handle_zapret_install_rejects_bad_version_and_uses_safe_loader`)

#### [BUG-007] (BE-API-006) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/api/zapret/diagnostics.rs:203-263 (handle_zapret_switch_engine)`
- **Трассировка и первопричина:** В ветке переключения на `v1` (`zapret-v72.13.tar.gz`) скачивание выполняется через shell `curl` **без проверки SHA-256**, распаковка через `tar -xzf` (нет защиты от Tar Slip), а сам `Command::new("sh")` (L256) запускается **без `tokio::time::timeout` и без `.kill_on_drop(true)`**.
- **Сценарий воспроизведения (Repro):** `POST /api/zapret/engine` с `{"engine":"v1"}` при отсутствующем `/opt/zapret/nfq/nfqws` и зависшем/подменённом ответе GitHub.
- **Последствия:** MITM/supply-chain риск (нет SHA-256), Tar Slip и вечное зависание HTTP-запроса/удержание `zapret_lock`.
- **Целевое исправление:** Использовать Rust HTTP-загрузку с пиннингом ожидаемого SHA-256 для `zapret-v72.13.tar.gz`, распаковку через `safe_extract_targz_to_dir` и жёсткий таймаут.
- **План теста:** Тест проверки SHA-256 для v1 архива и отклонения архива с `../` в пути.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `api::zapret::diagnostics::tests::regression_bug_007_v1_archive_verifies_sha256_and_blocks_tar_slip`)

#### [BUG-008] (BE-API-007) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/api/dns_adguard.rs:234-295 (test_dns_domain)`
- **Трассировка и первопричина:** SSRF на внутренние/LAN/loopback хосты. Хендлер отклоняет только литералы `"localhost"` и `"127.*"` (L249-250), затем резолвит домен и вычисляет `has_loopback` и `has_private_ip` (L264-274), но **не блокирует HTTP-запрос** и на L280 всё равно выполняет `state.http.get(format!("https://{}", domain))` — даже если `domain` это `192.168.1.1`, `10.0.0.1`, `169.254.169.254` или DNS-имя, резолвящееся в `127.0.0.1`/RFC1918.
- **Сценарий воспроизведения (Repro):** `POST /api/dns/test` с `{"domain": "192.168.1.1"}` или `{"domain": "127.0.0.1.nip.io"}` -> роутер делает HTTPS-запрос к внутреннему хосту и возвращает статус/ошибку TLS.
- **Последствия:** Сканирование внутренних сервисов LAN и loopback (SSRF).
- **Целевое исправление:** При `has_loopback || has_private_ip` (включая `::1`, `fc00::/7`, `fe80::/10`, `169.254.0.0/16`) не выполнять `state.http.get` и возвращать результат DNS без HTTP-пробы (либо использовать `crate::safe_http`).
- **План теста:** Unit-тест: `test_dns_domain` не делает HTTP-запрос к `127.0.0.1` / `192.168.1.1` / домену с loopback A-записью.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `api::dns_adguard::tests::regression_bug_008_test_dns_domain_blocks_ssrf_http_probe`)

#### [BUG-009] (BE-API-009) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/api/servers/mod.rs:1410-1438 (import_node)`
- **Трассировка и первопричина:** При `target != "provider"` пользовательский `yaml_content` вставляется в `config.yaml` сразу после строки `proxies:` без проверки, что содержимое действительно является элементом последовательности с отступом под `proxies:`. Пользователь может передать top-level YAML ключи (`external-controller: 0.0.0.0:9090`, `secret: ""`, `dns: ...`), которые пройдут `validate_yaml_syntax` и перезапишут корневые настройки Mihomo.
- **Сценарий воспроизведения (Repro):** `POST /api/servers/import` с `target: "config"` и `yaml_content: "  - name: ok\n    type: direct\nexternal-controller: 0.0.0.0:9090\nsecret: \"\""`.
- **Последствия:** Перезапись критических top-level секций `config.yaml` (открытие Clash API наружу без секрета).
- **Целевое исправление:** Парсить `yaml_content` через `serde_yaml` как строго один `serde_yaml::Mapping` (прокси-объект с валидными `name`/`type`) и сериализовать его с принудительным отступом `  - ` вместо сырой строковой вставки.
- **План теста:** Тест `import_node`: payload с top-level ключом `external-controller:` отклоняется (HTTP 400).
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `api::servers::tests::regression_bug_009_import_node_rejects_top_level_yaml_injection`)

#### [BUG-010] (BE-API-010) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/api/zapret/presets.rs:836-974 (validate_custom_args, validate_zapret_conf)`
- **Трассировка и первопричина:** (1) `validate_zapret_conf` (L966) проверяет только имена ключей для `DISCORD_VOICE_ENABLED`, `BLOCK_QUIC`, `SMART_TV_MODE`, `ADGUARD_ENABLED`, но **не валидирует их значения** (должны быть строго `"0"` или `"1"`), хотя `zapret.conf` читается shell-скриптом `S51zapret`. (2) `validate_custom_args` (L836-904) разрешает `--hostlist=...`, `--hostlist-exclude=...`, `--ipset=...`, `--ipset-exclude=...` с произвольными путями файловой системы без ограничения на `/opt/` и без проверки `..`.
- **Сценарий воспроизведения (Repro):** `POST /api/zapret/config` с `BLOCK_QUIC="1; id"` или `custom_args = "--hostlist=/etc/shadow"`.
- **Последствия:** Порча/инъекция конфигурации `zapret.conf` и передача произвольных системных файлов в `nfqws`/`nfqws2`.
- **Целевое исправление:** В `validate_zapret_conf` требовать `matches!(val, "0" | "1")` для всех булевых флагов; в `validate_custom_args` требовать для файловых аргументов строгий префикс `/opt/etc/zapret/` без `..`.
- **План теста:** Unit-тесты: `validate_zapret_conf("BLOCK_QUIC=\"2\"\n").is_err()`, `validate_custom_args("--hostlist=/etc/passwd").is_err()`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `api::zapret::presets::tests::regression_bug_010_validate_zapret_conf_booleans_and_custom_args_paths`)

#### [BUG-011] (BE-CORE-008) — P1 | Security / Logic
- **Severity:** P1
- **Категория:** Security / Logic
- **Локация:** `backend/src/safe_http.rs:109-127, 200-215` (`validate_and_resolve_hop`, `send_safe_get_with_proxy`)
- **Трассировка и первопричина:** (1) В `send_safe_get_with_proxy` при `proxy_url.is_some()` функция `validate_and_resolve_hop` пропускает DNS-резолв и IP-валидацию (`if use_proxy { return Ok((u, None)); }`), а затем локальный прокси (`http://127.0.0.1:7890`) сам резолвит хост и может подключиться к внутреннему/private IP (DNS rebinding -> `192.168.1.1`/`127.0.0.1`). (2) `is_disallowed_ipv6` (L34-46) не проверяет IPv4-compatible (`::a.b.c.d`), NAT64 (`64:ff9b::/96`), documentation (`2001:db8::/32`) и discard/benchmark префиксы. (3) `fetch_to_file_bounded_with_proxy` (L343-376) пишет напрямую в `dest_path`, и при ошибке `timeout`/`write_all`/`chunk_res` (L355, L359, L368) НЕ удаляет частично записанный файл `dest_path` (удаляется только при превышении `max_bytes` на L361).
- **Сценарий воспроизведения (Repro):** Обрыв сети или таймаут 20 с посреди `fetch_to_file_bounded_with_proxy` -> на диске остаётся недокачанный `dest_path`.
- **Последствия:** Частично записанные/битые файлы на диске при обрыве загрузки; ослабленная SSRF-защита при `use_proxy=true`.
- **Целевое исправление:** В `fetch_to_file_bounded_with_proxy` удалять `dest_path` (или писать в `.tmp` + `rename`) при любой ошибке чтения/записи/таймаута; расширить `is_disallowed_ipv6` для NAT64/6to4.
- **План теста:** Async-тест с mock-сервером, обрывающим соединение на середине ответа -> `dest_path` отсутствует / исходный файл не повреждён.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_011_ipv6_ssrf_and_partial_file_cleanup`)

#### [BUG-012] (BE-CORE-023) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/antigravity.rs:521-536, 1300-1305` (`AntigravityManager::check_and_update`, `handle_proxy_conn`)
- **Трассировка и первопричина:** `check_and_update` (L523) проверяет только `is_loopback() || is_unspecified()`, но не `is_ssrf_ip(IpAddr::V4(ip))`, тогда как `handle_proxy_conn` отклоняет такие IP.
- **Сценарий воспроизведения (Repro):** DNS возвращает `192.168.1.1` или `198.18.0.5` -> прописывается в `ip host`/`ip rule`/`ipset`, прокси возвращает `403`.
- **Последствия:** SSRF-адрес попадает в системную маршрутизацию роутера и ломает прокси.
- **Целевое исправление:** Фильтровать кандидатов через `is_ssrf_ip` до `probe_latency`.
- **План теста:** Unit-тест фильтрации `192.168.1.1`, `10.0.0.1`, `100.64.0.1`, `198.18.0.1`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_012_filter_valid_substituted_ips_rejects_ssrf`)

#### [BUG-013] (BE-CORE-030) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/routing/validator.rs:282-328, 372-415, 1131-1162` (`add_provider_to_yaml_full`, `add_file_provider_to_yaml`, `add_service_file_provider_to_yaml`), `backend/src/routing/dns_redirect.rs:1167-1176, 1260-1266, 1472-1581` (`apply_gaming_fake_ip_filter`, `get_gaming_domains_filtered`, `apply_gaming_rules_with_zapret`)
- **Трассировка и первопричина:** Невалидированные `id`/`file_path` и отсутствие `yaml_quote`/`validate_provider_health_check_url` в `add_*provider*`; невалидированные `gaming.custom_domains` (`,`, `'`, `\n`) и `dev.ip`/`dev.ipv6` в Gaming-генераторах.
- **Сценарий воспроизведения (Repro):** `gaming.custom_domains = ["evil.com,DIRECT"]` или `id = "sub: bad"` в `add_provider_to_yaml_full`.
- **Последствия:** YAML/rule-инъекция в `config.yaml`, поломка Mihomo или обход маршрутизации.
- **Целевое исправление:** Валидировать `id` через `is_valid_provider_id`, использовать `yaml_quote` и `validate_provider_health_check_url`; пропускать `custom_domains` через `sanitize_domains`, IP через `format_src_ip_cidr`.
- **План теста:** Негативные тесты с инъекциями + `serde_yaml::from_str`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_013_add_providers_validate_id_hc_url_and_quote_path; regression_bug_013_gaming_custom_domains_and_ips_reject_yaml_injection`)

#### [BUG-014] (BE-SUB-001) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/updater.rs:1853-1890` (`install_from_staged`), `backend/src/updater.rs:2311-2358` (`install`)
- **Трассировка и первопричина:** В ветке `flash_safe == true` обе функции используют фиксированные предсказуемые пути в world-writable `/tmp`: `/tmp/xkeen-route.new` (`L2179`), `/tmp/xkeen-route.bak` (`L1854, L2312`) и `/tmp/xkeen-route-apply-update.sh` (`L1861, L2320`), записывая их через `tokio::fs::copy` / `tokio::fs::write` **без** `0o700`-каталога, **без** `create_new(true)` и **без** `O_NOFOLLOW`, после чего исполняют `/tmp/xkeen-route-apply-update.sh` через `sh` от `root`. Кроме того, в `install_from_staged` (`L1853-1889`) вообще не записывается `update-guard.json`, а в `install()` (`L2178-2180`) staging-файл в `flash_safe` также лежит в `/tmp/xkeen-route.new` вместо приватного каталога.
- **Сценарий воспроизведения (Repro):** В `flash_safe` режиме создать symlink `/tmp/xkeen-route-apply-update.sh` или подменить файл между `tokio::fs::write` и `sh /tmp/xkeen-route-apply-update.sh` (или между `remove_file` и `copy` для `/tmp/xkeen-route.bak`).
- **Последствия:** Локальная эскалация привилегий / произвольное выполнение кода от `root`, подмена резервного бинарника при откате.
- **Целевое исправление:** Использовать приватный каталог `crate::system::runtime_tmp_dir().join("update")` с правами `0o700` (`ensure_private_dir_sync`) и случайными именами файлов, создавать скрипт и бэкап через `open_private_staging_file` (`O_NOFOLLOW | create_new(true)`, `0o600`/`0o700`), и передавать точный путь скрипта в `sh` через `$1` (без хардкода `/tmp/xkeen-route-apply-update.sh` в `cleanup()`).
- **План теста:** Тест на отсутствие фиксированных путей `/tmp/xkeen-route.bak` и `/tmp/xkeen-route-apply-update.sh` и проверку `0o700` прав staging-каталога.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_014_no_predictable_tmp_paths_in_flash_safe_update`)

#### [BUG-015] (BE-SUB-003) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/updater.rs:2859-2937` (`resolve_release_asset_sha256`), `backend/src/updater.rs:2902`
- **Трассировка и первопричина:** На `L2902` для извлечения хеша из `release.body` вызывается `extract_hash_from_checksum_text(&r.body, target_filename)` (`allow_single_hash = true`) вместо `extract_hash_from_release_body(&r.body, target_filename)` (`allow_single_hash = false`, которая была специально введена для BR-14 и используется в `install()` на `L2221`). Если в описании релиза Mihomo или Zapret 2 на отдельной строке встречается любой 64-hex SHA-256 (например, хеш чужого ассета или коммита), функция вернёт его как ожидаемый хеш `target_filename`.
- **Сценарий воспроизведения (Repro):** Передать `MihomoRelease` с `digest: None`, без checksum-ассетов и с `body = "<64hex_other_asset>\n"` в `resolve_release_asset_sha256(..., "mihomo-linux-arm64.gz", ...)` -> вернёт `Ok(<64hex_other_asset>)` вместо fail-closed `Err`.
- **Последствия:** Подмена ожидаемого SHA-256 на хеш чужого файла / нарушение инварианта BR-14.
- **Целевое исправление:** Заменить `extract_hash_from_checksum_text(&r.body, target_filename)` на `extract_hash_from_release_body(&r.body, target_filename)` на `L2902`.
- **План теста:** Расширить `regression_12_resolve_release_asset_sha256_priority_and_fail_closed` кейсом с одиночным bare-хешем в `rel.body` -> обязан вернуть `Err`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_12_resolve_release_asset_sha256_priority_and_fail_closed`)

#### [BUG-016] (BE-SUB-005) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/fleet/apply.rs:36-41` (`apply_profile_to_config`), `backend/src/fleet/manifest.rs:250-269` (`merged_trusted_keys`)
- **Трассировка и первопричина:** В `apply_profile_to_config` (`L36-41`) ротация `manifest.trusted_keys` целиком заменяет `cfg.fleet.trusted_keys = new_keys.clone()` **без валидации** содержимого `new_keys` (не проверяется, что `key_id` непустой и каждый base64-ключ декодируется ровно в 32 байта Ed25519). Если в манифесте окажется битый base64 или пустые/неверной длины ключи (и нет `XKEEN_FLEET_PUBKEYS`), агент навсегда теряет способность принимать новые манифесты (permanent fleet brick). Кроме того, `merged_trusted_keys` (`L263-267`) разрешает `cfg_keys` перезаписывать вшитый `EMBEDDED_PUBKEYS_ENV` с тем же `key_id` без запрета или явного приоритета.
- **Сценарий воспроизведения (Repro):** Подписать манифест с `"trusted_keys": {"k2": "not-valid-base64"}` -> `verify_and_parse_manifest` пропускает его (поле `trusted_keys` вообще не валидируется в `manifest.rs`!), `apply_profile_to_config` перезаписывает `cfg.fleet.trusted_keys`, после чего все последующие манифесты отклоняются.
- **Последствия:** Необратимая потеря управления роутерами парка (Zero-Visit Fleet lockout).
- **Целевое исправление:** В `verify_and_parse_manifest` (`manifest.rs`) валидировать `manifest.trusted_keys`: непустая карта, непустые `key_id`, валидный base64 длиной ровно 32 байта для каждого ключа (и запретить ротацию, оставляющую 0 валидных ключей).
- **План теста:** Юнит-тесты в `fleet/manifest.rs` на отклонение манифеста с `trusted_keys: {}`, битым base64 или ключом длиной != 32 байта.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_016_rejects_invalid_trusted_keys_rotation`)

#### [BUG-017] (BE-SUB-009) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `tools/fleet-sign/src/main.rs:65-86` (`run_keygen`), `tools/fleet-sign/src/main.rs:110-135` (`verify_bytes`)
- **Трассировка и первопричина:** (1) `run_keygen` записывает приватный Ed25519 PKCS#8 ключ (`out_key`) через `fs::write` с дефолтными правами umask (обычно `0o644` — **world-readable** на Unix!) и молча перезаписывает существующий файл ключа при повторном запуске. (2) `verify_bytes` (`L117-132`) не проверяет длину `pub_bytes == 32` и `sig_bytes == 64` (полагаясь лишь на общую ошибку `ring`) и не проверяет, что `payload_bytes` является валидным JSON (в отличие от `sign_bytes`).
- **Сценарий воспроизведения (Repro):** Запустить `fleet-sign keygen --out-key fleet.key --out-pub fleet.pub` на Linux -> `stat -c %a fleet.key` покажет `644`. Повторный запуск молча уничтожит действующий приватный ключ парка!
- **Последствия:** Утечка приватного ключа подписи парка локальным пользователям; случайное уничтожение приватного ключа.
- **Целевое исправление:** В `run_keygen` создавать `out_key` через `OpenOptions::new().write(true).create_new(true)` (отказ от перезаписи без явного `--force`) с `mode(0o600)` на `#[cfg(unix)]`.
- **План теста:** Тест `run_keygen` на отказ при существующем `out_key` и проверку `mode & 0o077 == 0` на Unix.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_017_keygen_permissions_no_overwrite_and_verify_validation`)

#### [BUG-018] (BE-SUB-014) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/free_sub/mod.rs:1022-1052` (`resolve_and_validate_host`), `1443-1475` (`run_l7_batch_probe`), `2201-2202` (`publish_and_connect_with_mode`)
- **Трассировка и первопричина:** `resolve_and_validate_host` проверяет DNS-резолв `server` через `is_forbidden_ip`, но возвращает `Vec<SocketAddr>` только для TCP-предфильтра. В `proxy["server"]` остаётся исходное доменное имя, которое затем записывается в `__free_sub_probe.yaml` и `free_vpn.yaml`/`free_wl.yaml` и повторно резолвится ядром Mihomo (DNS Rebinding TOCTOU).
- **Сценарий воспроизведения (Repro):** Узел `vless://...@rebind.attacker.tld:443?...` с DNS TTL=0: на 1-й запрос возвращается `1.2.3.4`, на 2-й (от Mihomo) — `127.0.0.1` или `192.168.1.1`.
- **Последствия:** Обход защиты `is_forbidden_ip` и обращение Mihomo к loopback/LAN-сервисам роутера (`127.0.0.1:9090`, `192.168.1.1:80`, SSH `:22/:222`).
- **Целевое исправление:** Для доменных `server` закреплять (pinning) проверенный публичный IP в `proxy["server"]`, сохраняя исходный домен в `servername`/`sni` и `ws-opts.headers.Host`/`xhttp-opts.host` (если не заданы явно).
- **План теста:** Unit-тест: кандидат с доменом после `resolve_and_validate_host` получает закреплённый публичный IP в `proxy["server"]` и исходный домен в `servername`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_018_pin_resolved_ip_prevents_dns_rebinding_and_preserves_sni_host`)

#### [BUG-019] (BE-SUB-028) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/adguard/service.rs:254-361` (`generate_adguard_init_script_content_with_mem`), `service.rs:1009, 1084, 1135` (`service_action`)
- **Трассировка и первопричина:** (1) `generate_adguard_init_script_content_with_mem` подставляет `bin_path`, `work_dir`, `conf_path` в двойные кавычки (`BIN="{bin_path}"`) без экранирования `$`, `` ` ``, `"`, `\`. (2) `service_action` запускает `sh -c "exec '{script}' '{act}' </dev/null >'{log_file}' 2>&1"` без экранирования одинарных кавычек в `script` и `log_file` (из `private_runtime_dir()`).
- **Сценарий воспроизведения (Repro):** Путь с `$(id)` в `generate_adguard_init_script_content_with_mem` или `XDG_RUNTIME_DIR="/tmp/a';id;'"` перед `service_action`.
- **Последствия:** Command injection от `root`.
- **Целевое исправление:** В `service_action` запускать `Command::new(&script_path).arg(&act)` напрямую с открытым `File` для stdout/stderr (без `sh -c`); в генераторе init-скрипта использовать строгое POSIX single-quote экранирование и валидацию путей.
- **План теста:** Тест на спецсимволы (`$()`, `` ` ``, `'`, `"`, `;`) + проверка отсутствия `sh -c` в `service_action`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `adguard::service::tests::regression_bug_019_init_script_single_quote_and_no_sh_c_in_service_action`)

#### [BUG-020] (BE-SUB-029) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/adguard/mod.rs:971-1004` (`check_domain_adguard`), `mod.rs:1068-1098` (`unblock_domain_adguard`)
- **Трассировка и первопричина:** (1) `check_domain_adguard:1003` вставляет `clean_domain` в `/control/filtering/check_host?name={}` без `urlencoding_lite`. (2) `L995-997` матчит `clean_domain.ends_with(&d.to_lowercase())` без границы точки (`evil-ya.ru` матчит `ya.ru`). (3) `unblock_domain_adguard:1090` формирует `@@||{clean_domain}^` без `is_valid_rewrite_domain` — передача `*` даёт `@@||*^` (разблокировка всего интернета), а `\n||...` инжектит произвольные правила.
- **Сценарий воспроизведения (Repro):** `check_domain_adguard(..., "example.com&qtype=ANY")`; `unblock_domain_adguard(..., "*")`.
- **Последствия:** Query injection в API AGH, ложная диагностика маршрута, обход блокировки / инъекция правил фильтрации.
- **Целевое исправление:** Применять `urlencoding_lite`; точный доменный матч (`== d || ends_with(".{d}")`); валидировать через `is_valid_rewrite_domain` (запретить `*` и управляющие символы).
- **План теста:** Юнит-тесты на `urlencoding_lite`, `evil-ya.ru` vs `sub.ya.ru`, отклонение `*`/`\n`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `adguard::regression_bug_115_tests::regression_bug_020_check_domain_boundary_urlencode_and_unblock_validation`)

#### [BUG-021] (BE-SUB-041) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/multiwan/routing.rs:564-629` (`format_iptables_shell_cmd`, `format_ndm_netfilter_hook_script`)
- **Трассировка и первопричина:** (1) `format_iptables_shell_cmd` (`L568`) не квотирует `` ` ``, `;`, `|`, `&`, `(`, `)`, `<`, `>`, `*`, `?`, `\`, `\n` в root-хуке `070-xkeen-multiwan.sh`. (2) `format_ndm_netfilter_hook_script` хардкодит `iptables -w` вместо `crate::system::iptables_cmd_str()` (на старом iptables без `-w` весь хук падает и молча гасится `2>/dev/null || true`).
- **Сценарий воспроизведения (Repro):** Имя интерфейса с `;id` -> shell injection; старый iptables без `-w` -> 0 правил восстановлено.
- **Последствия:** Shell-инъекция в root NDM-хуке; полный отказ NDM-хука на старых прошивках.
- **Целевое исправление:** Whitelist безопасных символов + single-quote экранирование в `format_iptables_shell_cmd`; использовать `iptables_cmd_str()`.
- **План теста:** Тесты на квотирование `;`, `` ` ``, `|`, `\n` и на `iptables_cmd_str()`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `multiwan::routing::routing_wave1_tests::regression_bug_021_shell_quoting_and_iptables_cmd_str`)

#### [BUG-022] (BE-SUB-044) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/multiwan/scripts/wan_bench.sh:14-23, 43-56, 63-113, 169-197`
- **Трассировка и первопричина:** (1) `shift 2` без `[ $# -ge 2 ]`. (2) `$IFACE`/`$IFACES` не валидируются (path traversal в `/sys/class/net/$1`, неквотированный `for w in $WAN_LIST`). (3) `curl` без `-L`, без `--` перед URL и без проверки `SIGILL` на ARM64. (4) Нет дедупликации `WAN_LIST` (дубли удваивают `WAN_SUM_BYTES` и ломают JSON). (5) Неэкранированный JSON (`$IFACE`, `$PICKED_URL`, пустой `$CPU_AVG`). (6) Ложный 32-bit wrap при сбросе 64-bit счётчика с `v0 < 4 GiB` в `0`.
- **Сценарий воспроизведения (Repro):** `wan_bench.sh --ifaces "eth0,eth0"`; URL с 302-редиректом; `--iface` без аргумента.
- **Последствия:** 0 Mbps / фальшивые пики, невалидный JSON, SIGILL на ARM64, shell/JSON injection.
- **Целевое исправление:** Проверка `$# >= 2`, валидация `^[a-zA-Z0-9_.-]+$`, дедупликация `WAN_LIST`, `-L --` + fallback на `wget`, экранирование JSON, порог wrap `v0 > 3758096384`.
- **План теста:** Shell-тест `wan_bench.sh` на дубли, 302, пустой флаг, валидность JSON.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `multiwan::autotune::autotune_wave1_tests::regression_bug_022_wan_bench_script_hardening_invariants`)

#### [BUG-023] (BE-SUB-049) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/vkturn/subscriptions.rs:72-102` (`validate_subscription_url`), `214-251` (`fetch_url_limited`)
- **Трассировка и первопричина:** `validate_subscription_url` проверяет только схему и непустой `host_str()`. Ни начальный URL, ни DNS-резолв, ни `Location`-редиректы (`L246-248`, до 5 хопов) не проверяются через `is_rfc6890_special_ipv4` / IPv6 loopback/ULA/link-local.
- **Сценарий воспроизведения (Repro):** `302 Location: http://127.0.0.1:9090/configs` или `http://192.168.1.1/rci/...` -> `fetch_subscription_with_fallback` обращается к локальным сервисам роутера.
- **Последствия:** SSRF из контекста роутера к Mihomo API / KeeneticOS RCI / LAN.
- **Целевое исправление:** Добавить `validate_public_http_target` в `validate_subscription_url` и на каждый хоп редиректа в `fetch_url_limited`; для direct-клиента резолвить DNS вручную с проверкой всех IP и `resolve_to_addrs`.
- **План теста:** Unit-тесты на отклонение `127.0.0.1`, `localhost`, `192.168.1.1`, `169.254.169.254`, `[::1]`, `[::ffff:127.0.0.1]` + тест `302 -> http://127.0.0.1`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `vkturn::subscriptions::subscriptions_wave1_tests::regression_bug_023_ssrf_blocks_loopback_private_link_local_and_ipv6`)

#### [BUG-024] (BE-SUB-050) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/vkturn/subscriptions.rs:167-178` (`build_candidate_urls`), `188-199` (`build_sub_http_client`), `294-306` (`fetch_subscription_with_fallback`)
- **Трассировка и первопричина:** (1) `L294` `accept_invalid_certs = is_ip_host(&parsed_url)` автоматически включает `danger_accept_invalid_certs(true)` для любого IP-URL (включая все редиректы). (2) `L167-178` при `allow_http=true` для `https://` URL автоматически добавляет `http://` кандидатов (тихий даунгрейд при блокировке 443).
- **Сценарий воспроизведения (Repro):** MITM на LTE/ISP перехватывает HTTPS к IP-серверу или режет порт 443 при `allow_http=true`.
- **Последствия:** Подмена `csqtt://` профилей (`peer`/`password`/`token`) -> перехват всего трафика БС-туннеля.
- **Целевое исправление:** Убрать автоматический `danger_accept_invalid_certs(true)` по `is_ip_host`; убрать автоматический `https -> http` fallback в `build_candidate_urls`.
- **План теста:** Тест с self-signed TLS на `127.0.0.1` (отклоняется); тест `build_candidate_urls("https://...", true)` без `http://`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `vkturn::subscriptions::subscriptions_wave1_tests::regression_bug_024_no_https_to_http_downgrade_and_no_auto_invalid_certs`)

#### [BUG-025] (BE-SUB-054) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `backend/src/vkturn/health.rs:1946-1952` (`core_backup_path`), `1998-2085, 2206-2210` (`install_core_from_staged`)
- **Трассировка и первопричина:** (1) В `flash_safe` `core_backup_path` возвращает фиксированный `/tmp/csqtt-client.bak` в world-writable `/tmp`, копируется без `0o700`-каталога, `create_new(true)` и `O_NOFOLLOW` (регрессия AUD-11), а при откате (`L2207`) ставится в `/opt/sbin/csqtt-client` (`0o755`, root). (2) `install_core_from_staged` не вызывает `begin_install()`/`finish_install()` и не берёт `config_update_lock` -> гонка с `install_core()` за `CORE_PATH.new`.
- **Сценарий воспроизведения (Repro):** Symlink-атака на `/tmp/csqtt-client.bak`; параллельный Fleet OTA и `install_core()`.
- **Последствия:** Локальная эскалация привилегий; порча бинарника ядра при гонке.
- **Целевое исправление:** Приватный `0o700`-каталог, случайное имя, `create_new(true)` + `O_NOFOLLOW` + проверка SHA-256 бэкапа; сериализовать через `begin_install()`/`finish_install()` и `config_update_lock`.
- **План теста:** Тест на отсутствие `/tmp/csqtt-client.bak` и взаимное исключение `install_core` / `install_core_from_staged`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `vkturn::health::br_regression_tests::regression_bug_025_private_backup_and_install_mutex`)

#### [BUG-026] (FE-APP-003) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `frontend/src/utils/antigravity_commands.ts:L7-L41 (computeAntigravityParams)`
- **Трассировка и первопричина:** (1) `statusRouterIp`, `loc.host`, `loc.hostname` и `proxyPort` интерполируются напрямую в команды PowerShell (`irm http://${patchHost}/patch | iex`, `$env:AG_LS_PROXY="${proxyUrl}"`), CMD (`powershell ... "irm http://${patchHost}/patch | iex"`) и POSIX shell (`export AG_LS_PROXY="${proxyUrl}"`) без валидации формата host/IP/port. (2) В `L23` проверка локального хоста покрывает только `rawHost.includes('localhost')`, пропуская `127.0.0.1` (хотя `L18` проверяет оба варианта).
- **Сценарий воспроизведения (Repro):** (a) Передать `statusRouterIp = '192.168.1.1"; calc.exe; #'` — возвращается команда с инъекцией в PowerShell/CMD. (b) Открыть панель на `http://127.0.0.1:1001` при `statusRouterIp = '192.168.2.1'` — `patchHost` остаётся `127.0.0.1:1001` вместо `192.168.2.1:1001`.
- **Последствия:** Риск command injection в копируемых пользователем командах (при компрометации ответа `/api/status` или URL), а также нерабочая команда `/patch` при открытии через `127.0.0.1`.
- **Целевое исправление:** Строго валидировать `routerIp` и `patchHost` regex-ом `^[a-zA-Z0-9.-]+$` / `^[a-zA-Z0-9.-]+:\d{1,5}$` (или `[ipv6]`), валидировать `proxyPort` в диапазоне `1..65535`, и проверять `(rawHostname === 'localhost' || rawHostname === '127.0.0.1')` для `patchHost`.
- **План теста:** Добавить в `antigravity_commands.test.ts` кейсы с инъекционными символами (`;`, `"`, `$()`, пробелы) и с `loc = { hostname: '127.0.0.1', host: '127.0.0.1:1001', port: '1001' }`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-026: computeAntigravityParams sanitizes injected hosts/ports and resolves 127.0.0.1 patchHost`)

#### [BUG-027] (FE-OPS-001) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `setup.sh:L224-L226, L246-L248` (`do_install`, `do_uninstall`) + `setup.sh:L170-L210`
- **Трассировка и первопричина:** (1) `setup.sh` не использует `set -eu`/`pipefail`. На L225 `(crontab -l 2>/dev/null | grep -v 'xkeen-route'; echo "...") | crontab -`: если `crontab -l` упал по ошибке прав/блокировки, существующий crontab стирается. На L247 если в crontab была только строка `xkeen-route`, `grep -v` возвращает exit 1, а пустой stdout перезаписывает crontab (или в BusyBox `crontab -` очищает всё). (2) На L209 `chmod +x "$BIN.tmp" && mv -f "$BIN.tmp" "$BIN"` перезаписывает работающий бинарник без бэкапа и без отката, если L217 `"$BIN" create-init` упадёт; если `setup.sh` запущен с `LITE=true` или `sh setup.sh lite` (L29), на L294 проверяется только `[ "$ACTION" = "install" ] && [ "$BETA" = false ]` — при `sh setup.sh lite` интерактивно показывается меню вместо автоматической установки Lite. (3) На L131 `du_url=$(echo "$du_releases_json" | grep ...)` не фильтрует `prerelease: true` в fallback L128 (если `/releases/latest` вернул 404/rate-limit, stable-установщик молча ставит beta/prerelease).
- **Сценарий воспроизведения (Repro):** Запустить `sh setup.sh lite` в TTY — вместо установки Lite открывается меню. При временной ошибке `releases/latest` L128 скачивает `/releases`, где первым может быть pre-release.
- **Последствия:** Непредвиденная установка нестабильной beta-версии на stable-роутеры; повреждение бинарника/init без отката при частичной установке; риск потери пользовательских cron-задач.
- **Целевое исправление:** Добавить `set -u` (и явные проверки `$?`); при `LITE=true` пропускать интерактивное меню; в `download_url` при `BETA=false` не откатываться на `/releases` с prerelease (либо фильтровать `"prerelease": false`); делать бэкап `"$BIN.bak"` перед `mv -f` и откат при провале `create-init`; обновлять crontab атомарно только при успешном `crontab -l` (или пустом `no crontab`).
- **План теста:** Shell-тест (`sh -n setup.sh` + моки `curl`/`crontab`/`mv`): (1) `sh setup.sh lite` не ждёт TTY; (2) провал `create-init` откатывает `$BIN.bak`; (3) fallback `/releases` не выбирает prerelease при `BETA=false`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_styles_ops.test.ts :: BUG-027`)

#### [BUG-028] (FE-OPS-002) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `.github/workflows/ci.yml:L49` (`dtolnay/rust-toolchain@stable`), `.github/workflows/build.yml:L154, L273`, `.github/workflows/csqtt-core.yml:L53`
- **Трассировка и первопричина:** (1) В `ci.yml:L49` экшен `dtolnay/rust-toolchain@stable` закреплён по мутабельной ветке `@stable`, а не по commit SHA (в отличие от всех остальных `uses:` в воркфлоу), и в `ci.yml` отсутствуют top-level `permissions: contents: read` (используются дефолтные широкие права токена). (2) В `build.yml:L273` `tool: cross` не имеет пина версии (в отличие от `cargo-zigbuild@0.24.1`), а `build.yml:L154` / `csqtt-core.yml:L53` ставят `pip install --user ziglang==0.14.1` без `--require-hashes`. (3) В `build.yml:L314, L325` `$EXTRA_ARGS` и `$CROSS_TC` передаются без кавычек/массива (word-splitting из matrix JSON) и в `build.yml:L260` `sed -i "s/^version = .*/version = \"${CARGO_VER}\"/"` без проверки, что `CARGO_VER` не содержит `/` или `&`.
- **Сценарий воспроизведения (Repro):** Компрометация ветки `dtolnay/rust-toolchain@stable` или релизного тега `cross` исполнит произвольный код в CI с дефолтными правами `GITHUB_TOKEN`.
- **Последствия:** Supply-chain уязвимость в CI/CD релизном пайплайне.
- **Целевое исправление:** Закрепить `dtolnay/rust-toolchain` по полному 40-char commit SHA, добавить `permissions: contents: read` в `ci.yml`, запинить версию `cross@0.2.5` (или актуальную) в `build.yml:L273`, для `build.yml:L260` использовать python/toml-обновление версии вместо `sed`.
- **План теста:** Статическая проверка YAML воркфлоу: каждый `uses:` содержит 40-hex SHA, каждый workflow задаёт явный `permissions:`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_styles_ops.test.ts :: BUG-028`)

#### [BUG-029] (FE-OPS-003) — P1 | Security
- **Severity:** P1
- **Категория:** Security
- **Локация:** `scripts/router-deadman-switch.sh:L55-L56, L66, L82`, `scripts/safe-server-switch.ps1:L97`
- **Трассировка и первопричина:** (1) В `router-deadman-switch.sh:L14, L66, L82` `AUTH_HEADER` (токен/пароль авторизации) передаётся аргументом командной строки `sh /tmp/router-deadman-switch.sh ... '${escapedAuth}'` из `safe-server-switch.ps1:L97` — виден в `ps`/`/proc/<pid>/cmdline` на роутере на всё время таймаута (`60s`). (2) В `router-deadman-switch.sh:L55` экранируются только `\` и `"`, но не управляющие символы (`\n`, `\r`, `\t`) — при переводе строки в `PREV_SERVER` формируется невалидный JSON и откат молча падает (скрипт всегда выходит с `exit 0` на L97). (3) `PID_FILE`/`CANCEL_FILE`/`LOG_FILE` в `/tmp/xkeen_deadman.*` с предсказуемыми именами без проверки симлинков и `set -e`. (4) `safe-server-switch.ps1:L97` интерполирует `${SshUser}@${RouterIp}` без проверки `RouterIp`/`SshUser` и передает `AUTH_HEADER` в удалённую shell-строку.
- **Сценарий воспроизведения (Repro):** Запустить `safe-server-switch.ps1 -UseRouterDeadman -AuthHeader "Cookie: session=secret"` и выполнить `ps w` на роутере — токен виден открытым текстом.
- **Последствия:** Утечка сессионного токена через таблицу процессов и риск срыва аварийного отката.
- **Целевое исправление:** Передавать `AUTH_HEADER` через stdin/временный файл `chmod 600` (удаляемый `trap`), использовать `curl -K` / `--config`, экранировать control-chars в JSON (или отказать при `\n`/`\r`), возвращать ненулевой exit code при провале отката.
- **План теста:** Shell-тест `router-deadman-switch.sh` с моком `curl`: проверка, что секрет не попадает в аргументы `ps`, и проверка невалидных символов в `PREV_SERVER`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_styles_ops.test.ts :: BUG-029`)

#### [BUG-030] (BE-CORE-007) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/transaction.rs:646-651, 665-670, 684-689` (`check_external_collisions`), `1141-1155` (`three_way_merge_yaml`)
- **Трассировка и первопричина:** (1) В `check_external_collisions` условия `if current_hash != original_hash { return Err(...) }` сразу же дублируются мёртвой веткой `if mtime != orig_mtime && current_hash != original_hash` (всегда `false` после первого `if`). (2) В `three_way_merge_yaml` (L1147-1154), даже если `current == applied` (сторонних правок не было), `original` прогоняется через `apply_routing(original, final_cfg)`. Если транзакция меняла только `config.yaml` вручную (редактор YAML) без изменения `config.json`, `apply_routing` может перезаписать пользовательские ручные секции или вернуть не исходный `original`, а при `current != applied` изменения самой транзакции внутри пользовательской части YAML не откатываются вовсе.
- **Сценарий воспроизведения (Repro):** Пользователь редактирует `config.yaml` через `apply_with_confirmation` (без правок `config.json`) и не подтверждает -> при откате `three_way_merge_yaml` прогоняет `original` через `apply_routing`, модифицируя исходный YAML.
- **Последствия:** Неполный/искажённый откат ручных правок YAML при `commit-confirmed`.
- **Целевое исправление:** Когда `current == applied`, возвращать `original` напрямую (пересобирая `apply_routing` только если `final_cfg` отличается от исходного `config.json`); удалить мёртвые ветки `mtime` в `check_external_collisions`.
- **План теста:** Тест `three_way_merge_yaml` при `current == applied` и неизменном `config.json` — результат строго равен `original`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_030_three_way_merge_yaml_returns_exact_original_when_unchanged`)

#### [BUG-031] (BE-CORE-011) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/failover/mod.rs:472` (`run_check`) vs `backend/src/failover/scoring.rs:260-267` (`is_active_server_healthy`)
- **Трассировка и первопричина:** В `scoring.rs:260-267` живой трафик защищает только при таймауте (`ping <= 0`), но не маскирует высокий пинг (`ping > threshold`). В основном пути `run_check` (`mod.rs:472`) захардкожено `!is_blackhole && ((current > 0 && current <= threshold) || has_live_traffic || ...)`, где `has_live_traffic` не ограничено `current <= 0`.
- **Сценарий воспроизведения (Repro):** `best_ping_enabled = false`, `threshold = 200`, `current = 800 мс`, `has_live_traffic = true` -> `is_active_healthy = true`.
- **Последствия:** Деградировавший медленный сервер не переключается при минимальном фоновом трафике (>1 КБ).
- **Целевое исправление:** Заменить формулу в `mod.rs:472` на `is_active_server_healthy(current, threshold, has_live_traffic, is_blackhole) || (!is_blackhole && is_manual_vkturn && vkturn_tunnel_ready)`.
- **План теста:** Интеграционный тест `run_check` с mock Mihomo (`delay = 800`, `threshold = 200`, `delta_dl = 4096`) -> инициируется переключение.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_031_high_ping_with_live_traffic_triggers_switch`)

#### [BUG-032] (BE-CORE-013) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/failover/mod.rs:774-778` (`run_check`)
- **Трассировка и первопричина:** `unreachable_ids` для Smart Restore берёт ВСЕ ключи `SERVER_QUARANTINE` без проверки `now < quarantined_at + duration_secs` и без учёта `cfg.failover.quarantine_enabled`, хотя истёкшие записи хранятся в `SERVER_QUARANTINE` 12 часов (`QUARANTINE_AMNESTY_SECS = 43200`).
- **Сценарий воспроизведения (Repro):** VPS отсидел 15-мин карантин и ожил, клиент на `[БС]`. Запись ещё 11ч 45м в амнистии -> Smart Restore исключает VPS из скаутинга.
- **Последствия:** Клиент застревает на `[БС]` до 12 часов вместо возврата через 15 минут.
- **Целевое исправление:** Вынести `active_quarantined_ids()` в `quarantine.rs`, фильтрующий по `quarantine_enabled` и активному сроку.
- **План теста:** Unit-тест: истёкшая запись в амнистии не попадает в `active_quarantined_ids()`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_032_active_quarantined_ids_excludes_amnesty_and_disabled`)

#### [BUG-033] (BE-CORE-015) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/failover/probe.rs:105-126` (`classify_server_whitelist_suitability`)
- **Трассировка и первопричина:** (1) `sni_pos` ищется в `snippet.to_lowercase()`, но применяется к оригинальному `snippet[sni_pos..]` -> panic (`byte index is not a char boundary`) при символах вроде `İ` (`İstanbul`). (2) Ищутся только `sni:` и `server-name:`, но не `servername:` (стандарт Mihomo VLESS/Trojan/Reality). (3) Окно 1500 байт не ограничено границей следующего `- name:`.
- **Сценарий воспроизведения (Repro):** Нода с `İstanbul` и `sni: gosuslugi.ru` -> panic; нода с `servername: gosuslugi.ru` -> 0 баллов за SNI.
- **Последствия:** Паника (DoS) эндпоинта автоопределения БС; пропуск реальных БС-нод.
- **Целевое исправление:** Искать и резать в `snippet_lower`, ограничить `snippet` до следующего `- name:`, добавить `servername:`.
- **План теста:** Unit-тесты на `İ` перед `sni:`, на `servername: gosuslugi.ru` и на отсутствие утечки SNI между соседними нодами.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_033_classify_sni_utf8_servername_and_node_boundary`)

#### [BUG-034] (BE-CORE-017) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/failover/quarantine.rs:306, 339, 341, 346` (`get_zombie_servers`, `quarantine_status`)
- **Трассировка и первопричина:** Непроверенное сложение `v.quarantined_at + v.duration_secs` (в отличие от `saturating_add` в других методах) и `prev_count + 1` (L252, L287).
- **Сценарий воспроизведения (Repro):** `quarantine.json` с `quarantined_at = u64::MAX - 10`, `duration_secs = 900` -> panic в debug / wrap-around в release.
- **Последствия:** Паника `/api/failover/quarantine` или искажённый `remaining_secs`.
- **Целевое исправление:** Заменить все `+` на `saturating_add`.
- **План теста:** Unit-тест с `quarantined_at = u64::MAX - 10, duration_secs = 900`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_034_quarantine_saturating_add_no_overflow`)

#### [BUG-035] (BE-CORE-018) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/failover/scoring.rs:297-370` (`build_fast_failover_shortlist`), `backend/src/failover/mod.rs:601-634` (`run_check`)
- **Трассировка и первопричина:** `build_fast_failover_shortlist` отбирает до 12 узлов по старому кэшу пингов без учёта `effective_providers` (`provider_chain`) и `SERVER_QUARANTINE`.
- **Сценарий воспроизведения (Repro):** 8 карантинных/упавших узлов с хорошим старым кэшем занимают все Tier1-слоты шортлиста -> живые VPS не пингуются, failover уходит на `[БС]`.
- **Последствия:** Преждевременный уход на `[БС]` или отказ failover при наличии живых VPS.
- **Целевое исправление:** Передавать в `build_fast_failover_shortlist` активный карантин и `effective_providers`; при 0 здоровых Tier1 делать второй залп по оставшимся узлам.
- **План теста:** Unit-тест: 8 карантинных (20 мс) + 4 живых (100 мс) -> живые попадают в шортлист первыми.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_035_shortlist_prioritizes_non_quarantined_and_provider_chain`)

#### [BUG-036] (BE-CORE-020) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/traffic.rs:309-334` (`reset_traffic`)
- **Трассировка и первопричина:** В `reset_traffic` для `"proxy"|"vps"`, `"whitelist"|"bs"` и `"all"` забыты `TOTAL_PROXY_UP_BYTES` (L23) и `TOTAL_WHITELIST_UP_BYTES` (L21).
- **Сценарий воспроизведения (Repro):** Ненулевые `UP_BYTES` -> `reset_traffic("all")` -> `get_mode_up_down_bytes(false).1 != 0`.
- **Последствия:** Отдача (UP) не сбрасывается, искажая телеметрию.
- **Целевое исправление:** Сбрасывать `TOTAL_PROXY_UP_BYTES` и `TOTAL_WHITELIST_UP_BYTES` в соответствующих ветках.
- **План теста:** Расширить `regression_l03_reset_traffic_clears_down_byte_totals` проверкой `UP_BYTES`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_l03_reset_traffic_clears_down_byte_totals`)

#### [BUG-037] (BE-CORE-022) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/antigravity.rs:730-733, 1244-1377` (`start_proxy`, `handle_proxy_conn`)
- **Трассировка и первопричина:** Весь `handle_proxy_conn` (включая `copy_bidirectional` на L1375) обёрнут в `tokio::time::timeout(Duration::from_secs(60), ...)`.
- **Сценарий воспроизведения (Repro):** Долгое HTTP/2/gRPC соединение через Antigravity-прокси > 60 с.
- **Последствия:** Принудительный обрыв активных стриминговых сессий IDE/LLM ровно через 60 с.
- **Целевое исправление:** Убрать общий 60-с таймаут вокруг `copy_bidirectional`, оставив таймауты только на handshake/connect (и опциональный idle-таймаут).
- **План теста:** Тест на туннель с обменом данными дольше handshake-таймаута.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_037_proxy_tunnel_not_wrapped_in_60s_total_timeout`)

#### [BUG-038] (BE-CORE-025) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/ru_cloud.rs:29, 532-555, 742-847` (`build_direct_wan_client`, `fetch_to_file`, `stream_response_to_file`)
- **Трассировка и первопричина:** `build_direct_wan_client` ставит общий `.timeout(20s)`, который в `reqwest` ограничивает суммарное время загрузки всего тела, обрывая скачивание бинарников на мобильном модеме.
- **Сценарий воспроизведения (Repro):** Скачивание файла >5 МБ через `fetch_to_file` при скорости <2 Мбит/с.
- **Последствия:** Систематический срыв обновлений/загрузок из RU-облака.
- **Целевое исправление:** Убрать общий 20-с `.timeout()` для потокового клиента `fetch_to_file`, оставить `connect_timeout` + per-chunk timeout.
- **План теста:** Тест потоковой загрузки дольше `REQUEST_TIMEOUT_SECS`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_038_streaming_client_has_no_total_request_timeout`)

#### [BUG-039] (BE-CORE-026) — P1 | Logic / Resource/Perf / Concurrency
- **Severity:** P1
- **Категория:** Logic / Resource/Perf / Concurrency
- **Локация:** `backend/src/cdn_discovery.rs:245-262` (`scan_html_cdns`), `backend/src/override_sync.rs:46-103` (`resolve_domains_map`), `backend/src/zapret.rs:165-194` (`ZapretLockGuard::acquire_at`), `backend/src/zapret.rs:335-353` (`build_zapret_pid_check_fn_with_qnum`)
- **Трассировка и первопричина:** (a) `cdn_discovery::scan_html_cdns` игнорирует `_proxy_url` и шлёт прямые запросы к заблокированным `force_domains`. (b) `override_sync::resolve_domains_map` спавнит `2*N` (200-600) неограниченных параллельных DNS-задач в `JoinSet`, исчерпывая blocking pool на роутере. (c) `ZapretLockGuard::acquire_at` выставляет `CURRENT_OPERATION_STATE` до `.await` на `acquire_fs_lock_with_limits` -> при отмене future статус навсегда залипает. (d) `build_zapret_pid_check_fn_with_qnum` генерирует `local cmdline=$(tr ...)` без двойных кавычек -> word splitting в BusyBox `ash`/`dash`.
- **Сценарий воспроизведения (Repro):** (a) `scan_html_cdns("instagram.com", proxy)`; (b) 150 доменов в `resolve_domains_map`; (c) `timeout(100ms, acquire_at(...))`; (d) `ash` на `nfqws --daemon --qnum=200`.
- **Последствия:** Неработающий CDN-сканер; DNS-шторм на роутере; залипание статуса операции Zapret; дубликаты `nfqws` / отказ остановки.
- **Целевое исправление:** Пробросить `proxy_url` в `safe_http`; ограничить `resolve_domains_map` `Semaphore(8..16)`; добавить RAII-guard сброса `CURRENT_OPERATION_STATE`; взять `$(tr ...)` в двойные кавычки.
- **План теста:** Unit/async-тесты для каждого из 4 подпунктов.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_039_scan_html_cdns_forwards_proxy_url; regression_bug_039_resolve_domains_map_bounds_concurrency; regression_bug_039_zapret_lock_cancel_resets_op_state_and_quotes_cmdline`)

#### [BUG-040] (BE-CORE-027) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/routing/policy_routing.rs:436-438, 479-514` (`filter_line`, `apply_ignore_to_groups`)
- **Трассировка и первопричина:** `filter_line(ignore)` не фильтрует пустые/пробельные элементы -> генерируется `exclude-filter: 'BadNode|'`. В Go regexp Mihomo пустая альтернатива матчит любую строку, исключая ВСЕ серверы. Также `apply_ignore_to_groups` не отслеживает границы секции `proxy-groups:`.
- **Сценарий воспроизведения (Repro):** `apply_ignore_to_groups(yaml, &["BadNode".into(), "  ".into()])`.
- **Последствия:** Полное исключение всех серверов из `Fastest`/`Fallback`, поломка проксирования.
- **Целевое исправление:** Фильтровать `!s.trim().is_empty()` в `filter_line` и ограничивать правку секцией `proxy-groups:`.
- **План теста:** Unit-тест с `ignore = ["NodeA", "", "  "]` и прокси `Fastest` в `proxies:`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_040_ignore_filter_strips_empty_and_stays_in_proxy_groups`)

#### [BUG-041] (BE-CORE-029) — P1 | Logic / Security
- **Severity:** P1
- **Категория:** Logic / Security
- **Локация:** `backend/src/routing/validator.rs:1651-1670, 1748-1800` (`remove_hwid_from_url_line`, `update_provider_hwid_in_yaml`)
- **Трассировка и первопричина:** (1) `&line[pos - 1..pos]` паникует при многобайтовом UTF-8 перед `hwid=`. (2) `line.find("hwid=")` матчит `myhwid=`. (3) `add_provider_to_yaml_full` пишет `interval:` выше `header:`, из-за чего `update_provider_hwid_in_yaml` (L1794) вставляет дублирующий ключ `header:`. (4) В URL подставляется YAML-экранированный `clean_hwid` вместо URL-encoded.
- **Сценарий воспроизведения (Repro):** `update_provider_hwid_in_yaml` на URL с кириллицей перед `hwid=` -> panic; `add_provider_to_yaml_full` + `update_provider_hwid_in_yaml` -> два ключа `header:`.
- **Последствия:** Паника бэкенда; невалидный YAML с дублирующимся `header:`.
- **Целевое исправление:** Проверять границу query через `line[..pos].ends_with('?') || ends_with('&')`; буферизованная правка блока провайдера; URL-encoding для query-параметра.
- **План теста:** Тест `add_provider_to_yaml_full` -> `update_provider_hwid_in_yaml` + `serde_yaml::from_str`; тест UTF-8 перед `hwid=`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_041_update_provider_hwid_no_duplicate_header_and_utf8_url_safe`)

#### [BUG-042] (BE-CORE-031) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/routing/validator.rs:1368-1370` (`sync_disabled_providers_in_yaml`)
- **Трассировка и первопричина:** `&raw_val[1..raw_val.len() - 1]` без проверки `raw_val.starts_with('[')` паникует при `raw_val == "]"` или многобайтовом UTF-8 в начале.
- **Сценарий воспроизведения (Repro):** Строка `"    # use-disabled: ]"` или `"    # use-disabled: тест]"`.
- **Последствия:** Паника процесса при синхронизации подписок.
- **Целевое исправление:** Заменить срез на `raw_val.strip_prefix('[').and_then(|s| s.strip_suffix(']'))`.
- **План теста:** Unit-тесты с `"]"` и `"кириллица]"`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_042_sync_disabled_providers_handles_malformed_use_disabled_no_panic`)

#### [BUG-043] (BE-CORE-034) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/routing/iptables.rs:260-352` (`apply_routing_with_filters_and_default_ips`)
- **Трассировка и первопричина:** В не-глобальной ветке (`enabled_by = Devices`, `StrictXKeen`) `assignments` не включает `cfg.whitelist.devices` с `server = Some(...)`. Группа не создаётся, и `sanitize_rule_targets` подменяет её на `🛡️ Whitelist`.
- **Сценарий воспроизведения (Repro):** `whitelist.enabled = true`, `enabled_by = Devices`, устройство в `whitelist.devices` с `server = Some("NodeA")` без записи в `device_routing`.
- **Последствия:** BS-PIN не работает в режиме `WhitelistEnabledBy::Devices`.
- **Целевое исправление:** Включать закреплённые устройства из `cfg.whitelist.devices` в `assignments` в обеих ветках.
- **План теста:** Unit-тест с `enabled_by = Devices` и `whitelist.devices` с `server = Some(...)`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_043_bs_pin_included_in_devices_whitelist_mode`)

#### [BUG-044] (BE-CORE-035) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/routing/iptables.rs:487-504` (`sanitize_rule_targets`)
- **Трассировка и первопричина:** `line.rfind(&target)` при суффиксе `,no-resolve` и `target` являющемся подстрокой (`no`, `re`, `resolve`, `""`) заменяет фрагмент внутри `no-resolve`, генерируя битое правило.
- **Сценарий воспроизведения (Repro):** `  - AND,((SRC-IP-CIDR,192.168.1.10/32),(DOMAIN-SUFFIX,a.com)),no,no-resolve`.
- **Последствия:** Mihomo отклоняет весь `config.yaml`.
- **Целевое исправление:** Вычислять точный байтовый диапазон `(start, end)` поля цели структурно внутри `rule_target_of`.
- **План теста:** Unit-тесты с `target = "no"`, `"re"`, `""` и суффиксом `,no-resolve`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_044_sanitize_rule_targets_preserves_no_resolve_suffix`)

#### [BUG-045] (BE-SUB-006) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/fleet/manifest.rs:368-373` (`verify_and_parse_manifest`), `backend/src/fleet/agent.rs:146-164` (`check_now`)
- **Трассировка и первопричина:** (1) В `verify_and_parse_manifest` (`L368`) проверка `manifest.manifest_version <= last_version` выполняется **до** проверки `expires_at` (`L383`), а в `agent.rs:148-163` при совпадении строки ошибки (`exact_current`) агент мгновенно возвращает `Ok(noop)` и обрывает цикл опроса остальных зеркал (`return Ok(...)`). Если первое зеркало (кэширующее/отстающее) отдаёт старую текущую версию `vN`, а второе зеркало уже содержит новую версию `vN+1`, агент **никогда не опрашивает второе зеркало**! (2) Кроме того, распознавание `noop` в `agent.rs:148-152` завязано на точное совпадение русской строки ошибки (`"Replay-защита: manifest_version={} не больше текущей версии {}"`) вместо типизированного enum `ManifestError::AlreadyApplied(u64)`.
- **Сценарий воспроизведения (Repro):** Настроить 2 зеркала: mirror1 отдаёт `v5` (текущая), mirror2 отдаёт `v6` (новая). Вызвать `check_now` -> агент получает `v5` с mirror1 и возвращает `noop`, не проверяя mirror2.
- **Последствия:** При рассинхронизации зеркал (например, кэш Яндекс Диска / задержка обновления одного из зеркал) роутеры парка застревают на старом манифесте.
- **Целевое исправление:** Заменить `Result<VerifiedManifest, String>` на типизированный `ManifestVerifyError` (`AlreadyCurrent(u64)` vs `Replay` vs `Invalid`); в `check_now` при `AlreadyCurrent` запоминать факт `saw_current = true` и **продолжать** опрос оставшихся зеркал в поисках более новой версии, возвращая `noop` только если ни одно зеркало не отдало `v > last_version`.
- **План теста:** Тест с 2 зеркалами (`v5` и `v6` при `last_version=5`) -> `check_now` обязан выбрать `v6`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_045_stale_current_mirror_does_not_short_circuit_newer_mirror`)

#### [BUG-046] (BE-SUB-008) — P1 | Logic / Security
- **Severity:** P1
- **Категория:** Logic / Security
- **Локация:** `backend/src/fleet/apply.rs:106-135` (`apply_profile_to_config`), `backend/src/fleet/apply.rs:44-103`, `backend/src/fleet/manifest.rs:394-422` (`verify_and_parse_manifest`)
- **Трассировка и первопричина:** (1) В `verify_and_parse_manifest` валидируются `manifest.mirrors` и `bin.urls`, но **НЕ валидируются** URL подписок в `defaults.mihomo_subscriptions`, `defaults.vkturn.subscriptions` и `clients[*].overrides` (нет проверки схемы `https://` / `validate_ru_cloud_https_url` или запрета локальных/file URL). (2) В `apply_profile_to_config` (`L106-135`) при удалении URL из `vk.subscriptions` в новом манифесте старые записи в `cfg.vkturn.subscriptions` **никогда не удаляются** (удаляется только из `cfg.fleet.managed_vkturn_subscriptions`), аналогично при удалении провайдера из `mihomo_subscriptions` его URL остаётся в `cfg.mobile_provider_urls` и провайдер остаётся в `config.yaml`. (3) Если в `effective.profile.mihomo_subscriptions` передан пустой массив (например, отозваны все подписки), `if !effective.profile.mihomo_subscriptions.is_empty()` (`L44`) просто пропускает весь блок, оставляя старые подписки активными.
- **Сценарий воспроизведения (Repro):** Опубликовать манифест v2, убрав старый `fleet_sub` и добавив `fleet_sub_v2` -> `fleet_sub` остаётся в `cfg.mobile_provider_urls` и `config.yaml`.
- **Последствия:** Накопление мёртвых/отозванных подписок на роутерах парка; отсутствие валидации URL подписок в манифесте.
- **Целевое исправление:** Добавить валидацию URL подписок в `verify_and_parse_manifest`; при обновлении `managed_providers` / `managed_vkturn_subscriptions` вычислять diff со старым списком `cfg.fleet.managed_*` и удалять снятые с управления записи из `mobile_provider_urls`/`vkturn.subscriptions`.
- **План теста:** Юнит-тест замены/удаления управляемой подписки в манифесте v2 -> старая подписка удалена из `mobile_provider_urls` и `vkturn.subscriptions`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_046_validates_subscription_urls_in_manifest; regression_bug_046_apply_profile_removes_revoked_managed_subscriptions`)

#### [BUG-047] (BE-SUB-018) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/free_sub/mod.rs:2593-2599` (`fetch_sources_or_cache_with`), `2987-2988`, `3139-3140`, `3533-3536`, `3919-3920`
- **Трассировка и первопричина:** `fetch_sources_or_cache_with` записывает `mc.seed_nodes` и `mc.last_success_ts` в `&mut FreeSubCache` в памяти (`L2595-2597`), но ни один из 3 вызывающих мест не сохраняет эти поля на диск при успехе (мутируют локальный `bg_cache` и выбрасывают его, либо сохраняют только `working_nodes`).
- **Сценарий воспроизведения (Repro):** Выполнить успешное подключение онлайн, прочитать `free_sub_cache.json` -> `seed_nodes: []`, `last_success_ts: null`.
- **Последствия:** Tier 3 fallback («локальный seed-кэш на диске») фактически не работает.
- **Целевое исправление:** Сохранять `seed_nodes` и `last_success_ts` в `free_sub_cache.json` через `update_disk_cache` сразу после успешного сбора.
- **План теста:** После прогона `fetch_sources_or_cache_with` проверить непустые `seed_nodes` и `last_success_ts` в `free_sub_cache.json`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_047_and_082_seed_persists_and_zero_nodes_preserves_concurrent_cache_updates`)

#### [BUG-048] (BE-SUB-019) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/free_sub/mod.rs:4636-4642` (`blacklist_and_next_with_ttl`), `2372-2396` (`record_session_start`), `5244-5259` (`check_free_sub_stall_watchdog`)
- **Трассировка и первопричина:** (1) `blacklist_and_next_with_ttl` (`L4636-4641`) закрывает активную сессию с нулевым трафиком `(0, 0)` без извлечения `ACTIVE_SESSION_TRAFFIC_BASE`; последующий `record_session_start` уже не находит открытую сессию. (2) В `check_free_sub_stall_watchdog` (`L5244-5259`) `prev_base` извлекается без проверки `pm == mode`, приписывая трафик чужого режима.
- **Сценарий воспроизведения (Repro):** Скачать 50 МБ через `free_wl`, нажать «В ЧС и следующий» -> в истории сессий `down_bytes = 0, up_bytes = 0`, `high_priority` не ставится.
- **Последствия:** Искажение статистики трафика и поломка `REAL_TRAFFIC_PRIORITY_BYTES`.
- **Целевое исправление:** В `blacklist_and_next_with_ttl` извлекать `ACTIVE_SESSION_TRAFFIC_BASE` (при `pm == mode`) и передавать реальную дельту; в watchdog закрывать сессию `pm` и `mode` раздельно при `pm != mode`.
- **План теста:** Unit-тест `blacklist_and_next` после дельты трафика -> закрытая сессия содержит реальные `down_bytes`/`up_bytes`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_048_blacklist_and_next_records_real_session_traffic`)

#### [BUG-049] (BE-SUB-027) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/adguard/mod.rs:592-651` (`set_protection`), `backend/src/adguard/service.rs:1152-1160` (`service_action`)
- **Трассировка и первопричина:** При включении защиты на остановленном AdGuardHome `set_protection(true)` вызывает `service_action("start")`, который сразу после появления PID (без проверки UDP DNS listener) безусловно вешает `apply_adguard_iptables_async(active_port)` (`service.rs:1159`). Затем `set_protection` проверяет `test_agh_dns_listener` (`mod.rs:643`) и при отказе возвращает `Err("... редирект iptables не применён")`, НЕ снимая уже применённый редирект и НЕ останавливая процесс.
- **Сценарий воспроизведения (Repro):** Вызвать `set_protection(true)` при остановленном AGH с занятым/битым DNS-портом.
- **Последствия:** Весь LAN DNS (UDP/TCP 53) уходит в неработающий порт — полный отказ DNS в сети при ложном сообщении.
- **Целевое исправление:** Убрать безусловное применение iptables из `service_action("start")` (или проверять `test_agh_dns_listener` до `apply_adguard_iptables_async`); при ошибке в `set_protection` выполнять откат (`remove_adguard_iptables_async` + stop); на `mod.rs:630` заменить `if !api_success && !status.protection_enabled` на `if !status.protection_enabled`.
- **План теста:** Тест с mock `starter` и падающим `test_agh_dns_listener`: проверка отсутствия редиректа и выполнения отката.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `adguard::regression_bug_115_tests::regression_bug_049_set_protection_rolls_back_on_dead_dns_listener`)

#### [BUG-050] (BE-SUB-032) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/adguard/service.rs:628, 874-896` (`install_adguard_package_with_proxy`)
- **Трассировка и первопричина:** (1) Архив качается для `detect_adguard_arch()` (`uname -m` -> `arm64` на 64-битном ядре с 32-битным `armv7` Entware), а ELF проверяется против `current_arch()` (`armv7`) — гарантированный fail-closed отказ. (2) При ошибке `copy` (`L882`) или `rename` (`L889`) срабатывает `?` ДО `remove_dir_all(&stage_dir)` (`L896`), оставляя ~30 МБ мусора в tmpfs/флеше.
- **Сценарий воспроизведения (Repro):** Установка AGH из 32-bit `armv7` на ARM64-ядре или нехватка места в `/opt/AdGuardHome`.
- **Последствия:** Невозможность установки AGH на ARM64+armv7; утечка ~30 МБ ОЗУ/флеша.
- **Целевое исправление:** Согласовать архитектуру (использовать `current_arch()` или валидировать по `arch`); обернуть `stage_dir`/`tmp_bin` в RAII Drop-guard.
- **План теста:** Тест согласованности `arch` и очистки `stage_dir` при ошибке `copy`/`rename`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `adguard::service::tests::regression_bug_050_arch_mapping_and_stage_cleanup_guard`)

#### [BUG-051] (BE-SUB-033) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/adguard/yaml.rs:598-604, 680-683, 692-743` (`sanitize_and_heal_adguard_yaml_with_mode_and_mihomo_path`)
- **Трассировка и первопричина:** (1) `L598-604` заменяет `port: 5353`/`53` по всему файлу без проверки секции `dns:`. (2) `L680-683` вставляет `http_proxy:` в индекс `0` (ломает YAML при `---` в первой строке). (3) `L714` не удаляет кавыченные `- "127.0.0.1:1053"` и `127.0.0.1:7874`. (4) `L730-743` не матчит `upstream_dns: []` / `bootstrap_dns: []`.
- **Сценарий воспроизведения (Repro):** `sanitize_and_heal_adguard_yaml` на YAML с `---\ndns:\n  upstream_dns: []\n` или `- "127.0.0.1:1053"`.
- **Последствия:** Синтаксически невалидный `AdGuardHome.yaml` (AGH не стартует) или сохранённая DNS-петля / пустые апстримы.
- **Целевое исправление:** Ограничить замену `port:` секцией `dns:`; вставлять `http_proxy:` после `---`; нормализовать кавычки и обрабатывать `[]`.
- **План теста:** Юнит-тесты на `---`, `upstream_dns: []`, `- "127.0.0.1:1053"`, стороннюю секцию `port: 5353`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `adguard::yaml::flash_safety_tests::regression_bug_051_sanitize_yaml_doc_marker_section_port_quoted_loop_and_empty_array`)

#### [BUG-052] (BE-SUB-034) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/adguard/yaml.rs:23-48` (`detect_agh_loop_risk`), `131-147` (`clean_adguard_upstreams_with_mode_and_mihomo_path`), `190-195` (`clean_adguard_bootstrap_dns_with_mode`), `backend/src/adguard/iptables.rs:349-350` (`is_adguard_iptables_active`)
- **Трассировка и первопричина:** Подстрочные проверки без разделителей: `contains("127.0.0.1:53")` матчит `127.0.0.1:5335`; `starts_with("192.168.1.1")` матчит `192.168.1.10`; `rules.contains("--to-ports 53")` в `is_adguard_iptables_active(53)` матчит `--to-ports 5354`.
- **Сценарий воспроизведения (Repro):** `clean_adguard_upstreams(&["192.168.1.10", "127.0.0.1:5335"], Some("192.168.1.1"))` удаляет оба валидных апстрима; `is_adguard_iptables_active(53)` на `--to-ports 5354` -> `true`.
- **Последствия:** Удаление легитимных LAN/локальных резолверов, ложная диагностика порта 53.
- **Целевое исправление:** Структурный парсинг host/port апстримов; токенная проверка (`split_whitespace`) в `is_adguard_iptables_active`.
- **План теста:** Тесты с `192.168.1.10`, `127.0.0.1:5335`, `--to-ports 5354` при проверке порта `53`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `adguard::yaml::flash_safety_tests::regression_bug_052_structural_upstream_and_bootstrap_matching; adguard::iptables::tests::regression_bug_052_iptables_active_token_boundary`)

#### [BUG-053] (BE-SUB-037) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/multiwan/autotune.rs:935-949, 989-995` (`run_pipeline_inner`), `337-355` (`apply_last_recommendation`), `1258-1281` (`apply_vkturn_step`)
- **Трассировка и первопричина:** При `req.auto_apply == false` (`L936-947`) `finish_vk_calls_batch` немедленно закрывает ВСЕ созданные звонки VK, после чего эти мёртвые ссылки (`best_vk_links`) сохраняются в `PendingApplyPayload` (`L991`). При ручном `apply_last_recommendation` в конфиг пишутся мёртвые ссылки и принудительно выставляется `auth_mode = "manual"`, `vk_hash_mode = "manual"` (`L1270-1271`), затирая OAuth/auto_js.
- **Сценарий воспроизведения (Repro):** AutoTune с `auto_apply: false, allow_create_vk_links: true` на OAuth-профиле -> `POST /api/multiwan/autotune/apply`.
- **Последствия:** Неработоспособность VK-туннеля + необратимая потеря режима `oauth`/`auto_js`.
- **Целевое исправление:** При `auto_apply == false` сохранять только число ссылок/потоков (создавать свежие при apply) или не закрывать до TTL; не затирать `oauth`/`auto_js` на `manual`.
- **План теста:** Тест цикла `auto_apply=false -> apply_last_recommendation` с проверкой сохранения `auth_mode="oauth"`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `multiwan::autotune::autotune_wave1_tests::regression_bug_053_apply_vkturn_step_preserves_oauth_and_auto_js_modes`)

#### [BUG-054] (BE-SUB-039) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/multiwan/discovery.rs:500, 580-586` (`assemble_discovered_wans_full`), `backend/src/multiwan/mod.rs:702-708` (`reconcile_inner`)
- **Трассировка и первопричина:** `slot`, `table_id` (`180 + slot`) и `fwmark` (`(slot + 1) << 28`) назначаются по алфавитному индексу `linux_iface` в `BTreeMap`. При подключении `apcli0` перед `cdc_br0`/`cdc_br1` все существующие WAN сдвигают `fwmark`, а `reconcile_inner` (`L702-708`) не сбрасывает conntrack для `rci_id` со сменившимся `fwmark`.
- **Сценарий воспроизведения (Repro):** `[cdc_br0, cdc_br1]` -> добавить `apcli0` -> `cdc_br0` меняет `fwmark` с `0x10000000` на `0x20000000`.
- **Последствия:** Разрыв активных TCP-сессий (уходят в чужой WAN); `VkZeroStreamGuard` читает счётчики чужого модема.
- **Целевое исправление:** Персистентно закреплять `slot` за `rci_id` (или сбрасывать conntrack старой метки при смене `fwmark`).
- **План теста:** Тест стабильности `(slot, table_id, fwmark)` при появлении/исчезновении `apcli0`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `multiwan::discovery::discovery_bug054_tests::regression_bug_054_stable_wan_slots_when_apcli0_appears_and_disappears`)

#### [BUG-055] (BE-SUB-040) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/multiwan/routing.rs:1050-1063` (`inspect_routing_integrity`), `980-1037` (`check_routing_integrity_full`)
- **Трассировка и первопричина:** `inspect_routing_integrity` проверяет `iptables -L CHAIN -n`, который возвращает `0` даже для пустой цепочки после `ndm` flush (`iptables -F`). `check_routing_integrity_full` проверяет только `pref 60..67` и игнорирует потерю `src`-правил `pref 70..77`.
- **Сценарий воспроизведения (Repro):** `iptables -t mangle -F XKEEN_MULTIWAN_OUT` -> `inspect_routing_integrity` возвращает `is_intact() == true`.
- **Последствия:** Саморемонт Multi-WAN не запускается после сброса правил `ndm`.
- **Целевое исправление:** Проверять наличие `-A <CHAIN>` через `iptables -S` (и `-o <iface>` в `CHAIN_NAT`) + проверку `SRC_RULE_PREF_BASE + slot`.
- **План теста:** Юнит-тест на пустую цепочку (только `-N`) и отсутствие `pref 70` -> `is_intact() == false`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `multiwan::routing::routing_wave1_tests::regression_bug_055_empty_chain_and_missing_src_rule_detected`)

#### [BUG-056] (BE-SUB-043) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/multiwan/mod.rs:472-484, 539, 1021-1069` (`reconcile_inner`, `resolve_hosts_cached`)
- **Трассировка и первопричина:** (1) `resolve_hosts_cached` (`L1064`) кэширует пустой `vec![]` при таймауте DNS на 300 с. (2) `all_proxy_hosts` (включая `free_wl`/`free_vpn`) ставятся **перед** `paid_proxy_hosts`, а `L1029` обрезает список до `.take(48)` — при >=48 бесплатных узлах платные хосты не попадают в `SINGLE_IP_SET`. (3) `rt.dns_cache` и `rt.health` никогда не чистятся (утечка RAM).
- **Сценарий воспроизведения (Repro):** 50 бесплатных + 1 платный сервер -> платный IP отсутствует в `xkeen_mw_single_ip`.
- **Последствия:** Балансировка платной подписки через 2 WAN-IP -> **риск бана аккаунта провайдером**; утечка RAM.
- **Целевое исправление:** Не кэшировать пустой DNS на 300 с (<=15 с); ставить `paid_proxy_hosts` первыми с гарантированным бюджетом; периодический `retain` в `dns_cache`/`health`.
- **План теста:** Тест с 60 бесплатными + 2 платными хостами и тест на негативный TTL DNS.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `multiwan::multiwan_bug056_tests::regression_bug_056_paid_hosts_prioritized_over_60_free_and_negative_dns_ttl`)

#### [BUG-057] (BE-SUB-045) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/multiwan/health.rs:414-472` (`probe_single_target`)
- **Трассировка и первопричина:** Ошибки `sock.bind` (`L441`) и `SO_BINDTODEVICE` (`L449`) игнорируются (`let _ = ...`). При `fwmark == 0` сокет уходит через системный default-маршрут другого живого WAN и рапортует мёртвый WAN как `Online`.
- **Сценарий воспроизведения (Repro):** `probe_wan_canary_detailed(0, Some("192.168.99.99"), Some("nonexistent0"))` на хосте с живым WAN -> `ok: true`.
- **Последствия:** Ложный `Online` у мёртвого WAN.
- **Целевое исправление:** При `fwmark == 0` и заданных `bind_ip`/`iface` возвращать `Err(WanProbeFailure::ConnectError)` (fail-closed) при сбое `bind`/`SO_BINDTODEVICE`.
- **План теста:** Тест на fail-closed `ConnectError` при невалидном `bind_ip`/`iface`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `multiwan::health::health_bug057_tests::regression_bug_057_probe_fail_closed_on_invalid_bind_or_iface_when_fwmark_zero`)

#### [BUG-058] (BE-SUB-052) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/vkturn/tunnel.rs:757-760` (`apply_event` -> `"STATS"`), `backend/src/vkturn/mod.rs:686-724` (`WorkerRecoveryPolicy::observe`), `backend/src/vkturn/health.rs:1214` (`supervise`)
- **Трассировка и первопричина:** `apply_event("STATS")` (раз в 1–2 с) вызывает `rt.worker_recovery.observe(...)` и отбрасывает возвращённый `RecoveryAction`. При достижении 120 с `observe()` внутри `STATS` возвращает `RestartDegraded`, сбрасывает `degraded_since` и ставит кулдаун 300 с. Последующий 10-секундный тик в `health.rs:1214` натыкается на кулдаун.
- **Сценарий воспроизведения (Repro):** 20 потоков падают до 4, клиент шлёт `STATS` каждую секунду >120 с.
- **Последствия:** Автоперезапуск `RestartDegraded` в продакшене практически никогда не срабатывает.
- **Целевое исправление:** Убрать `observe()` из `apply_event("STATS")` (оставив единственную точку в 10-секундном тике `supervise`), либо пробрасывать `LineEffect::RestartDegraded`.
- **План теста:** Последовательность `STATS` (t=0, t=121s) + тик `observe` на t=125s -> обязан вернуть `RestartDegraded`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `vkturn::health::br_regression_tests::regression_bug_058_stats_does_not_swallow_restart_degraded`)

#### [BUG-059] (BE-SUB-057) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `backend/src/vkturn/auth.rs:448-451` (`validate_auth_source`), `health.rs:707-711, 826-845` (`restart`, `supervise`), `tunnel.rs:41-48, 113-128` (`build_client_args_for_uds_with_transport_and_salt`)
- **Трассировка и первопричина:** При `auth_mode == "manual"`, `vk_hash_mode == "auto_js"` и непустом `vk_js_bootstrap`: `validate_auth_source` разрешает конфиг, `restart`/`supervise` передают пустой `hashes`, но `build_client_args_*` (`tunnel.rs:41-45`) подменяет режимы на `("vkcalls", "manual")` — клиент запускается без `-vk`.
- **Сценарий воспроизведения (Repro):** Сохранить конфиг с `auth_mode="manual"`, `vk_hash_mode="auto_js"`, `vk_js_bootstrap` и запустить туннель.
- **Последствия:** Бесконечный краш-луп `csqtt-client` (`"Нет хешей VK"`).
- **Целевое исправление:** Единая функция `resolve_effective_auth_modes(cfg)` для всех 4 точек.
- **План теста:** Тест согласованности `validate_auth_source` и `build_client_args` на этой комбинации.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `vkturn::health::br_regression_tests::regression_bug_059_validate_auth_source_consistent_with_build_client_args`)

#### [BUG-060] (FE-APP-001) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `frontend/src/utils/qrCode.ts:L200-L341 (createMatrix)`
- **Трассировка и первопричина:** `VERSIONS` (`L69-L90`) объявляет QR-версии 1..20, но `createMatrix` не резервирует и не записывает две 18-битные области Version Information (`6×3` в `[0..5][size-11..size-9]` и `3×6` в `[size-11..size-9][0..5]`), обязательные по ISO/IEC 18004 §7.10 для всех версий `>= 7`. Из-за этого цикл зигзаг-размещения (`L278-L301`) заполняет эти модули битами данных, сдвигая все последующие data/EC codewords и оставляя Version Info невалидным.
- **Сценарий воспроизведения (Repro):** Вызвать `generateQrSvg(link)` для любой типичной VLESS+Reality/VMess ссылки длиной > 134 байт UTF-8 (выбирается версия >= 7, т.к. у версии 6 `dataCodewords = 136`, `overheadBytes = 2`). Попытаться отсканировать полученный SVG любым стандартным QR-сканером (iOS Camera / Android / v2rayNG / Hiddify).
- **Последствия:** Все QR-коды для реальных VLESS Reality / VMess / длинных подписок (> 134 байт) структурно повреждены и не сканируются.
- **Целевое исправление:** Для `spec.version >= 7` зарезервировать области `[0..5][size-11..size-9]` и `[size-11..size-9][0..5]` до этапа 6 (размещения данных) и записать корректный 18-битный BCH(18,6) код версии после размещения данных.
- **План теста:** Юнит-тест в `qrCode.test.ts` с декодированием (или проверкой резервации/битов Version Info и контрольной суммы матрицы) для версии 1 (короткая строка), версии 7 (150 байт) и версии 10 (250 байт, VLESS Reality URI).
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `qrCode.test.ts :: BUG-060: reserves and writes 18-bit BCH(18,6) version info for QR version >= 7 (v7 and v10)`)

#### [BUG-061] (FE-APP-002) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `frontend/src/utils/qrCode.ts:L303-L326 (createMatrix)`
- **Трассировка и первопричина:** `formatBits` (`L306-L308`) заполняется от LSB к MSB (`formatBits[0]` = бит 0, `formatBits[14]` = бит 14). Для top-right (`L328-L330`) и bottom-left (`L333-L335`) полос биты расставлены верно по ISO/IEC 18004, но для top-left (`L311-L325`) порядок инвертирован: в `(8,0)` записан `formatBits[0]` (LSB) вместо `formatBits[14]` (MSB), а в `(0,8)` — `formatBits[14]` вместо `formatBits[0]`.
- **Сценарий воспроизведения (Repro):** Сгенерировать QR для `"hello"` (версия 1, `FORMAT_INFO_L[0] = 0x77c4`, бит 14 = `1`, бит 0 = `0`). Проверить модуль `(8,0)`: он равен `false` вместо `true`, а `(0,8)` равен `true` вместо `false`.
- **Последствия:** Основная (top-left) полоса Format Information всегда невалидна; строгие декодеры или сканеры при частичном перекрытии нижнего/правого края не могут распознать QR-код.
- **Целевое исправление:** Записывать в top-left полосу `formatBits[14]` в `(8,0)` ... `formatBits[7]` в `(8,8)`, `formatBits[6]` в `(7,8)` ... `formatBits[0]` в `(0,8)` согласно ISO/IEC 18004 Figure 25.
- **План теста:** Юнит-тест в `qrCode.test.ts`, проверяющий все 15 бит top-left полосы и 15 бит bottom-left/top-right полосы против `0x77c4` (EC L, Mask 0).
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `qrCode.test.ts :: BUG-061: writes top-left format info in ISO/IEC 18004 MSB->LSB order matching 0x77c4 (EC L, Mask 0)`)

#### [BUG-062] (FE-OPS-027) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `frontend/src/components/Gaming.tsx:L1024-1075 (platform cards)` + `ui/ToggleSwitch.tsx:L35-39`
- **Трассировка и первопричина:** `<div onClick={handlePlatformToggle}>` оборачивает `<ToggleSwitch onChange={handlePlatformToggle} />` без `e.stopPropagation()` -> двойной клик-инверт (`false -> true -> false`).
- **Сценарий воспроизведения (Repro):** Клик прямо по свитчу платформы в Gaming
- **Последствия:** Переключатель не меняет состояние
- **Целевое исправление:** `onClick={(e) => e.stopPropagation()}` на обёртке `ToggleSwitch`
- **План теста:** Клик по `role="switch"` меняет `aria-checked` ровно 1 раз
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-062: Gaming platform ToggleSwitch click does not double-toggle via parent card onClick`)

#### [BUG-063] (FE-OPS-028) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `frontend/src/components/Whitelist.tsx:L309-329, L949-951 (handlePinServer)`
- **Трассировка и первопричина:** У оффлайн-устройств `ip === ''`, из-за чего `pd.ip === d.ip` совпадает для всех оффлайн-устройств, а `filter(d => d.ip !== ip)` стирает их пины.
- **Сценарий воспроизведения (Repro):** 2 оффлайн-устройства с `ip: ""` -> пин A отображается на B и затирается пином B
- **Последствия:** Ложные и потерянные привязки оффлайн-устройств
- **Целевое исправление:** Сравнивать `Boolean(d.ip) && pd.ip === d.ip`
- **План теста:** 2 устройства с `ip: ''` — пины изолированы по MAC
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-063 & BUG-064: Whitelist isolates offline device pins by MAC and removes matched IP exclusions`)

#### [BUG-064] (FE-OPS-029) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `frontend/src/components/Whitelist.tsx:L272-306, L455-460, L978 (handleToggleExclude, isDeviceExcluded)`
- **Трассировка и первопричина:** `isDeviceExcluded` матчит MAC или IP, но кнопка возврата всегда шлёт `d.mac`, оставляя IP-запись в `excluded_devices`.
- **Сценарий воспроизведения (Repro):** `excluded_devices: ['192.168.1.50']`, клик «Исключено (DIRECT)»
- **Последствия:** Невозможно вернуть устройство в БС из UI
- **Целевое исправление:** Удалять фактический совпавший ключ (MAC и IP)
- **План теста:** Клик по `btn-include-...` снимает IP-исключение
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-063 & BUG-064: Whitelist isolates offline device pins by MAC and removes matched IP exclusions`)

#### [BUG-065] (FE-OPS-045) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `frontend/src/components/settings/SecurityCard.tsx:L41-66 (handleConfirmDisable)`, `Settings.tsx:L784-798`
- **Трассировка и первопричина:** Отключение пароля не обновляет `settings.auth.enabled` и `loadedSettingsRef.current` в `Settings.tsx`.
- **Сценарий воспроизведения (Repro):** Отключить пароль -> снова включить без перезагрузки -> обход валидации пустого нового пароля
- **Последствия:** Рассинхрон UI безопасности и отправка пустого пароля
- **Целевое исправление:** Перечитывать `settings` или вызывать `onAuthStateUpdated(false)`
- **План теста:** Отключить -> включить пароль: пустой пароль блокируется
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-065: SecurityCard disable calls onAuthStateUpdated(false) so re-enabling blocks empty password`)

#### [BUG-066] (FE-OPS-047) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `frontend/src/components/vkturn/VkTurnCoreSettingsTab.tsx:L26-58`
- **Трассировка и первопричина:** Из 20+ полей формы только `power` синхронизируется с `status` через `useEffect`; остальные застревают на значении при маунте.
- **Сценарий воспроизведения (Repro):** Смена профиля/конфига на поллинге + «Сохранить настройки ядра» -> перезатирает бэкенд старыми значениями
- **Последствия:** Потеря настроек ядра `focsq`
- **Целевое исправление:** Флаг `dirty` и синхронизация полей из `status`, пока форма не редактируется
- **План теста:** Ре-рендер с новым `turn_transport` обновляет select
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-066: VkTurnCoreSettingsTab syncs turn_transport when status updates while not dirty`)

#### [BUG-067] (FE-OPS-056) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `frontend/src/styles.css:L83-84` vs `frontend/src/styles/devices-whitelist.css:L202-209, L285-289, L717-735, L798-816`
- **Трассировка и первопричина:** В `table-layout: fixed` колонки 9 (`88px`) и 10 (`74px`) уже вложенных кнопок `.device-gaming-btn` (`98px`) и `.device-whitelist-btn` (`82px`) + padding -> кнопки вылезают/обрезаются.
- **Сценарий воспроизведения (Repro):** См. трассировку и локацию выше.
- **Последствия:** См. трассировку и категорию дефекта.
- **Целевое исправление:** Синхронизировать ширины колонок (`106px`/`90px`) или `width: 100%; min-width: 0;`
- **План теста:** DOM bounding box `btn.right <= td.right`
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_styles_ops.test.ts :: BUG-067`)

#### [BUG-068] (FE-OPS-057) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `frontend/src/styles/telemetry-viewers.css:L496-501` vs `L508-513`
- **Трассировка и первопричина:** Базовое `.rules-table th, td { padding: 10px 12px }` идёт ПОСЛЕ `@media (max-width: 768px) { padding: 8px 6px }`, полностью перебивая мобильный стиль.
- **Сценарий воспроизведения (Repro):** См. трассировку и локацию выше.
- **Последствия:** См. трассировку и категорию дефекта.
- **Целевое исправление:** Перенести базовое правило выше `@media`
- **План теста:** Computed padding при `390px` = `8px 6px`
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_styles_ops.test.ts :: BUG-068`)

#### [BUG-069] (FE-OPS-058) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `frontend/src/styles/telemetry-settings-modals.css:L344-348` vs `light-theme-sections.css:L607-610` (`.logs-terminal`) + `devices-whitelist.css:L734-870` vs `light-theme-sections.css:L388-398` (`.device-whitelist-btn.active`)
- **Трассировка и первопричина:** (1) `light-theme-sections.css` перетирает светлый `.logs-terminal` обратно в тёмный `#0f172a`. (2) Инверсия семантики `--accent-purple`: в Dark `.device-whitelist-btn.active` зелёная, а в Light фиолетовая.
- **Сценарий воспроизведения (Repro):** См. трассировку и локацию выше.
- **Последствия:** См. трассировку и категорию дефекта.
- **Целевое исправление:** Удалить тёмный override `.logs-terminal`; унифицировать `--accent-purple` для БС в обеих темах
- **План теста:** Computed colors в Dark/Light
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_styles_ops.test.ts :: BUG-069`)

#### [BUG-070] (FE-OPS-062) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `frontend/src/quota_and_provider_chain.test.ts:L51-100`
- **Трассировка и первопричина:** Все 3 теста `provider_chain` ложно-зелёные: тестируют локальные функции `move`/`toggle` внутри теста, не вызывая продакшн-код.
- **Сценарий воспроизведения (Repro):** См. трассировку и локацию выше.
- **Последствия:** См. трассировку и категорию дефекта.
- **Целевое исправление:** Тестировать реальный хелпер/компонент `FailoverSection` + payload `PUT settings`
- **План теста:** Добавить регрессионный тест на указанный сценарий.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `quota_and_provider_chain.test.ts :: FailoverSection provider_chain order/move/reset/toggle`)

#### [BUG-071] (FE-OPS-063) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `frontend/src/App.test.tsx:L652-658`, `Servers.vk-call.test.tsx:L128-133`, `Devices.test.tsx:L304-314`
- **Трассировка и первопричина:** Условные `if (el) { expect(...) }` молча пропускают ассерты; в `App.test.tsx:L652` селектор `[data-testid="nav-servers"]` вообще не существует (`App.tsx:L444` использует `data-tab="servers"`), ветка никогда не выполняется.
- **Сценарий воспроизведения (Repro):** См. трассировку и локацию выше.
- **Последствия:** См. трассировку и категорию дефекта.
- **Целевое исправление:** Заменить на `button[data-tab="servers"]` и безусловный `expect(el).not.toBeNull()`
- **План теста:** Добавить регрессионный тест на указанный сценарий.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `App.test.tsx; Servers.vk-call.test.tsx; Devices.test.tsx`)

#### [BUG-072] (FE-OPS-064) — P1 | Logic
- **Severity:** P1
- **Категория:** Logic
- **Локация:** `frontend/src/components/Zapret.test.tsx:L1053-1101`, `TaskManager.test.tsx:L182-200`, `ModalsHookOrder.test.tsx:L94-157`
- **Трассировка и первопричина:** (1) В `Zapret.test.tsx:L1088` повторный `root.render` без `unmount()` не перезапускает `useEffect([], ...)` — часть 2 проверяет старый DOM. (2) В `TaskManager.test.tsx:L199` поиск `'mihomo'` не проверяет отсутствие `ndm`/`nfqws`/`xkeen-route`. (3) В `ModalsHookOrder.test.tsx:L107-118` мок `fetch` возвращает `{ ok: true }` вместо `{ success: true }`, поэтому `ConfigEditor` тестируется в ветке ошибки `loadError`.
- **Сценарий воспроизведения (Repro):** См. трассировку и локацию выше.
- **Последствия:** См. трассировку и категорию дефекта.
- **Целевое исправление:** Пересоздавать `root` в `Zapret.test.tsx`, проверять отрицательные совпадения в `TaskManager.test.tsx`, вернуть `{ success: true }` и `expect(notify).not.toHaveBeenCalled()` в `ModalsHookOrder.test.tsx`
- **План теста:** Добавить регрессионный тест на указанный сценарий.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `Zapret.test.tsx; TaskManager.test.tsx; ModalsHookOrder.test.tsx`)

#### [BUG-073] (BE-CORE-004) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `backend/src/config.rs:2203-2270` (`save`), `backend/src/config.rs:2125-2150` (`write_file_synced`)
- **Трассировка и первопричина:** (1) В `save` на L2255-2261 вызывается синхронный `write_file_synced` (с `std::fs::File::sync_all()`) прямо на Tokio worker thread и с фиксированным именем tmp-файла `config.json.bak.<pid>.tmp` (без nonce). (2) На L2267-2269 вызывается синхронный `dir.sync_all()` в async-функции. (3) При параллельных вызовах `save` (вне `config_lock`) два потока конкурируют за один и тот же `config.json.bak.<pid>.tmp`.
- **Сценарий воспроизведения (Repro):** Два параллельных вызова `config::save` на медленном NAND/USB роутера -> гонка на `config.json.bak.<pid>.tmp` (ENOENT при `rename`) и блокировка async-воркера на `fsync`.
- **Последствия:** Повреждение/пропуск `.bak`, фриз Tokio worker threads на роутере.
- **Целевое исправление:** Добавить уникальный nonce (атомарный счётчик) к tmp-имени в `write_file_synced`, перевести запись `.bak` и `dir.sync_all()` в `tokio::task::spawn_blocking`.
- **План теста:** Конкурентный async-тест 16 параллельных `config::save` — без ошибок `ENOENT` и с валидными `config.json` и `config.json.bak`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_073_concurrent_config_save_no_enoent_and_valid_bak`)

#### [BUG-074] (BE-CORE-005) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `backend/src/system.rs:686-730` (`acquire_netfilter_lock`), `735-775` (`acquire_netfilter_lock_blocking`), `646-663` (`NDM_NETFILTER_LOCK_SNIPPET`)
- **Трассировка и первопричина:** (1) `acquire_netfilter_lock` вызывает `libc::flock(fd, libc::LOCK_EX)` в бесконечном цикле без таймаута (`LOCK_NB` + polling/timeout), удерживая `NETFILTER_ASYNC_LOCK` — зависший внешний NDM-хук навсегда блокирует все netfilter-операции панели. (2) В `NDM_NETFILTER_LOCK_SNIPPET` при отсутствии `flock` fallback использует `mkdir /tmp/xkeen-netfilter.lock.d`, который вообще не синхронизируется с `flock("/tmp/xkeen-netfilter.lock")` в Rust. (3) В `acquire_netfilter_lock_blocking` на `current_thread` Tokio runtime `mutex.blocking_lock()` вызовет панику.
- **Сценарий воспроизведения (Repro):** Внешний процесс держит `flock` на `/tmp/xkeen-netfilter.lock` -> `acquire_netfilter_lock()` зависает навсегда, блокируя все последующие вызовы и `spawn_blocking` поток.
- **Последствия:** Deadlock всех операций iptables/ipset/AdGuard/Multi-WAN при зависшем хуке; отсутствие взаимного исключения на роутерах без утилиты `flock`.
- **Целевое исправление:** Добавить bounded retry с `LOCK_EX | LOCK_NB` и таймаутом (10–15 с) с логированием предупреждения; на Linux при отсутствии `flock` синхронизировать также lock-директорию или единый механизм.
- **План теста:** Unit-тест: захваченный `flock` в другом дескрипторе -> `acquire_netfilter_lock` не зависает навечно (укладывается в таймаут).
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_074_netfilter_lock_bounded_timeout_and_current_thread_safe`)

#### [BUG-075] (BE-CORE-009) — P1 | Concurrency / Logic
- **Severity:** P1
- **Категория:** Concurrency / Logic
- **Локация:** `backend/src/watchdog.rs:185-379` (`spawn`), `220-265` (`config.yaml` monitor), `1556-1721` (`spawn_adguard_monitor`)
- **Трассировка и первопричина:** (1) В `watchdog::spawn` на L358 `let _ = tx.commit().await;` — если `apply_and_reload` успешен, а `commit` или `apply_and_reload` вернул ошибку, `reload_pending = true` на L355 приводит к тому, что на следующем тике (L211-218) вызывается `mihomo::reload_config`, хотя `apply_and_reload` уже откатил `config.yaml` к старому (сломанному) файлу! (2) В `spawn_adguard_monitor` (L1683-1721) при `adguard_down` или восстановлении `ConfigTx::begin` вызывается каждые 6 секунд на каждом тике, пока `commit_and_reload` падает (например, при невалидном YAML) — бесконечный спам транзакций и reload Mihomo. (3) `spawn_flow_auto_select_loop` (L2397, L2403) делает `sleep(15 * 60)` одним куском без проверки `is_shutdown()` / `CancellationToken`, блокируя graceful shutdown.
- **Сценарий воспроизведения (Repro):** Временный сбой `apply_and_reload` в `watchdog::spawn` -> `tx` откатывает YAML -> на следующем тике `reload_pending` перегружает старый YAML без восстановленных правил и сбрасывает `reload_pending = false`.
- **Последствия:** Правила маршрутизации остаются невосстановленными после транзиентного сбоя reload; шторм reload Mihomo каждые 6 с в `spawn_adguard_monitor`.
- **Целевое исправление:** Убрать `reload_pending` (раз `last_mtime = None` уже гарантирует повторную полную проверку и пересборку `config.yaml`); добавить backoff в `spawn_adguard_monitor` при сбое `commit_and_reload`; использовать `tokio::select!` с `shutdown::global().cancelled()` в циклах сна watchdog.
- **План теста:** Тест на повторную пересборку YAML после сбоя `apply_and_reload`; тест немедленного выхода `spawn_flow_auto_select_loop` при `shutdown()`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_075_sleep_or_shutdown_wakes_immediately_and_no_stale_reload_pending`)

#### [BUG-076] (BE-CORE-010) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `backend/src/mihomo.rs:2694-2772` (`probe_server_l7`)
- **Трассировка и первопричина:** `probe_server_l7` (L2750) переключает глобальную группу `🛡️ Canary Probe` (`PUT /proxies/🛡️ Canary Probe`) и делает замер задержки БЕЗ какой-либо блокировки (`Mutex`). При параллельных вызовах `probe_server_l7` (или одновременном `run_speedtest` / `failover` Canary) запросы перезаписывают `Canary Probe` друг у друга, замеряя задержку чужого сервера.
- **Сценарий воспроизведения (Repro):** Одновременно вызвать `probe_server_l7(..., "NodeA", ...)` и `probe_server_l7(..., "NodeB", ...)` -> `NodeA` замеряется через `NodeB`.
- **Последствия:** Ложные результаты L7-проб, искажение решений failover/speedtest.
- **Целевое исправление:** Сериализовать использование `CANARY_PROBE_GROUP_NAME` общим `tokio::sync::Mutex<()>` (единым с `speedtest` и `failover` Canary) или предпочитать `/providers/proxies/{prov}/{node}/healthcheck` / `/proxies/{id}/delay` до переключения `Canary Probe`.
- **План теста:** Конкурентный async-тест двух `probe_server_l7` против mock Mihomo с проверкой отсутствия чередования `PUT`/`GET` для разных узлов.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_076_probe_server_l7_serializes_canary_probe_group`)

#### [BUG-077] (BE-CORE-012) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `backend/src/failover/mod.rs:98-116, 242, 380, 539, 665, 1017` (`run_check`), `backend/src/failover/probe.rs:978, 981, 1186, 1270-1293` (`evaluate_and_apply_whitelist_detector`, `run_whitelist_detector_check`), `backend/src/failover/switcher.rs:252` (`handle_whitelist_transition`)
- **Трассировка и первопричина:** Канонический порядок локов (`config_lock -> CHECK_IN_PROGRESS -> speedtest_lock`) нарушается: `run_check` и `run_whitelist_detector_check` удерживают `CHECK_IN_PROGRESS` и `speedtest_lock` и внутри вызывают `handle_whitelist_transition` -> `commit_config_with_routing` (`config_lock` + `routing_lock`) и `state.update_config` (`config_lock`). Также `speedtest_lock` держится на время сетевых уведомлений `notify_failover`.
- **Сценарий воспроизведения (Repro):** Одновременный `run_check` с переходом на `[БС]` и API-хендлер, соблюдающий `config_lock -> CHECK_IN_PROGRESS`.
- **Последствия:** AB-BA deadlock при совпадении переключения на БС и операции конфигурации; длительная блокировка Speedtest.
- **Целевое исправление:** Освобождать `speedtest_lock` и `CHECK_IN_PROGRESS` перед `handle_whitelist_transition`/`update_config`/`notify_failover`.
- **План теста:** Конкурентный tokio-тест с `config_lock` и `run_check` с переходом на БС — завершение <2с без deadlock.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_077_no_abba_deadlock_between_config_lock_and_run_check`)

#### [BUG-078] (BE-CORE-021) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `backend/src/speedtest.rs:195-398` (`run_speedtest`)
- **Трассировка и первопричина:** Отсутствует сериализация вызовов `run_speedtest`, хотя все вызовы мутируют единую глобальную группу `Canary Probe` в Mihomo.
- **Сценарий воспроизведения (Repro):** Два параллельных `run_speedtest` для ServerA и ServerB.
- **Последствия:** Измерение скорости чужого узла с `verified: true` и поломка восстановления `Canary Probe`.
- **Целевое исправление:** Захватывать `SPEEDTEST_LOCK` (или `try_lock` с понятной ошибкой) на всё время `run_speedtest`.
- **План теста:** Async-тест двух конкурентных `run_speedtest`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_078_concurrent_run_speedtest_rejected_while_busy`)

#### [BUG-079] (BE-CORE-024) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `backend/src/antigravity.rs:282-305, 667-751` (`stop_proxy`, `start_proxy`)
- **Трассировка и первопричина:** `start_proxy` сохраняет `JoinHandle` через `try_lock()`, а `proxy_cancel_tx` пишется внутри `tokio::spawn` ПОСЛЕ `bind` и `iptables` -> быстрый `stop_proxy()` видит `None`.
- **Сценарий воспроизведения (Repro):** `start_proxy(port)` + немедленный `stop_proxy().await`.
- **Последствия:** Утечка фоновой задачи, занятый порт, неснятые правила `iptables`.
- **Целевое исправление:** Создавать `(cancel_tx, cancel_rx)` синхронно до `tokio::spawn`, перевести `start_proxy` в `async fn` с `lock().await`.
- **План теста:** Async-тест `start_proxy` + немедленный `stop_proxy` без `sleep`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_079_immediate_stop_proxy_cancels_without_race`)

#### [BUG-080] (BE-CORE-032) — P1 | Concurrency / Resource/Perf
- **Severity:** P1
- **Категория:** Concurrency / Resource/Perf
- **Локация:** `backend/src/routing/iptables.rs:810-831` (`sync_tproxy_p2p_udp_bypass`), `backend/src/routing/policy_isolation.rs:288-349` (`sync_ipsets_linux`, `sync_default_policy_isolation_with_data`)
- **Трассировка и первопричина:** Subprocess-вызовы `iptables`/`ipset` без таймаута; `sync_tproxy_p2p_udp_bypass` делает `-F` + N×`-A` без блокировки (`acquire_netfilter_lock`) и атомарности; `sync_ipsets_linux` делает до `2*N` форков `ipset` и глотает ошибки `ipset list -n`.
- **Сценарий воспроизведения (Repro):** Конкурентный `sync_tproxy_p2p_udp_bypass` или зависший `xtables.lock`; LAN с 50+ устройствами.
- **Последствия:** Зависание async-задач, дыры в правилах, высокий CPU на роутере.
- **Целевое исправление:** Добавить `tokio::time::timeout` + `kill_on_drop(true)`, захватывать `acquire_netfilter_lock()`, использовать batch `ipset restore -!`.
- **План теста:** Тест генерации batch `ipset restore -!` + тест сериализации/таймаута.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_080_build_ipset_restore_batch_generates_single_stream`)

#### [BUG-081] (BE-SUB-016) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `backend/src/free_sub/mod.rs:2814-2816` (`spawn_free_sub_job`), `2977-3103`, `3588-3608` (`run_free_sub_job_inner`), `4221-4267` (`remove_free_sub`)
- **Трассировка и первопричина:** (1) `run_free_sub_job_inner` спавнит фоновый добор (`L2982`, `L3594`) и освобождает `run_lock(mode)`. (2) В Fast-Path (`L2982-3088`) фоновая задача делает HTTP/DNS/TCP до входа в `run_background_l7_refill` (где ставится `BgRefillActiveGuard`), поэтому `is_bg_refill_active(mode) == false`. (3) `remove_free_sub` (`L4221`) и `disconnect_free_sub` (`L4120`) не берут `run_lock(mode)`, ограничиваясь `bump_mode_generation(mode)`.
- **Сценарий воспроизведения (Repro):** `remove_free_sub` вызывается в момент, когда `publish_and_connect_with_mode` прошёл проверку `expected_gen` на `L2136` -> `remove_free_sub` удаляет провайдер, а `publish_and_connect_with_mode` заново создаёт `{pid}.yaml` и регистрирует его в `config.yaml`.
- **Последствия:** Воскрешение удалённой подписки («зомби-провайдер»), двойной расход сокетов/RAM/CPU.
- **Целевое исправление:** Захватывать `BgRefillActiveGuard` в самом начале spawned-задачи (через `compare_exchange`); сериализовать `remove_free_sub` и секцию записи `publish_and_connect_with_mode` общим per-mode lifecycle mutex с проверкой `expected_gen` внутри критической секции.
- **План теста:** Конкурентный тест `publish_and_connect_with_mode` + `remove_free_sub` -> `{pid}.yaml` отсутствует и провайдера нет в `config.yaml`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_081_and_103_lifecycle_serialization_and_publish_rollback`)

#### [BUG-082] (BE-SUB-017) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `backend/src/free_sub/mod.rs:2892-2895, 3498-3506` (`run_free_sub_job_inner`)
- **Трассировка и первопричина:** В начале `run_free_sub_job_inner` (`L2892`) загружается снимок `cache` с диска. После 10–30 с работы при `verified_nodes.is_empty()` на `L3500-3505` выполняется `*c.mode_mut(mode) = cache.mode_ref(mode).clone()`, целиком перезаписывая актуальный `ModeCache` на диске устаревшим снимком.
- **Сценарий воспроизведения (Repro):** Во время 25-секундного `start_background_refill` пользователь банит узел или переключает сервер; затем фоновый добор находит 0 узлов и затирает новые записи в `free_sub_cache.json`.
- **Последствия:** Потеря истории сессий, новых записей `blacklist`, `high_priority_keys` и `last_selected_node`.
- **Целевое исправление:** На `L3500` обновлять в `c.mode_mut(mode)` только целевые поля (`seed_nodes`/`last_success_ts`) и вызывать `amnesty_blacklist_gradual` поверх актуального `c.mode_mut(mode)`.
- **План теста:** Записать сессию и бан между загрузкой `cache` и финализацией с 0 узлов -> новые записи сохранены.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_047_and_082_seed_persists_and_zero_nodes_preserves_concurrent_cache_updates`)

#### [BUG-083] (BE-SUB-038) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `backend/src/multiwan/autotune.rs:306-317` (`start`), `710, 1032-1092` (`run_bench_script`), `backend/src/multiwan/scripts/wan_bench.sh:29-37, 104-114`
- **Трассировка и первопричина:** (1) `run_bench_script` использует `.kill_on_drop(true)` -> при отмене/таймауте `sh` получает `SIGKILL`, `trap cleanup` не срабатывает, 6–12 фоновых `curl` становятся сиротами. (2) При общем таймауте `MAX_AUTOTUNE_TOTAL_SECS` (`L311-317`) `fut` дропается вместе с локальным `created_calls` (`L710`) — звонки VK не закрываются.
- **Сценарий воспроизведения (Repro):** Запустить AutoTune, через 2 с вызвать `cancel()` -> `curl` продолжают качать.
- **Последствия:** Утечка процессов `curl` (паразитный трафик/CPU) и утечка активных звонков VK.
- **Целевое исправление:** Запускать `sh` в отдельной процессной группе (`setpgid(0, 0)`) и слать `SIGTERM` -> `SIGKILL` группе `-pgid`; вынести `created_calls` в `Arc<Mutex<...>>` и закрывать при таймауте/отмене.
- **План теста:** Интеграционный тест отмены `run_bench_script` без процессов-сирот.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `multiwan::autotune::autotune_wave1_tests::regression_bug_083_autotune_uses_process_group_kill_and_shared_created_calls`)

#### [BUG-084] (BE-SUB-051) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `backend/src/vkturn/subscriptions.rs:372-413` (`refresh_all`)
- **Трассировка и первопричина:** (1) Не берёт `state.vkturn.config_update_lock`. (2) Сохраняет через `tx.commit_without_reload()` (`L403`) вместо `commit_vkturn`, не обновляя правила `config.yaml` (риск петли при смене `peer` IP). (3) При опустевшей подписке (`cfg.enabled = false`) `if changed_runtime && vk_cfg.enabled` (`L405`) ложна — `stop()` и `evacuate_vkturn_selectors()` не вызываются. (4) `changed_runtime` игнорирует `profile_token`, `cert_fingerprint`, `streams`/`power`.
- **Сценарий воспроизведения (Repro):** Fleet вызывает `refresh_all`, подписка меняет peer IP или удаляет все узлы.
- **Последствия:** Гонка с UI, петля маршрутизации в Mihomo, работающий `csqtt-client` при `enabled == false`.
- **Целевое исправление:** Захватывать `config_update_lock`, применять через `commit_vkturn`, сравнивать полный runtime-снапшот, при `!vk_cfg.enabled` вызывать `stop()` + `evacuate_vkturn_selectors()`.
- **План теста:** Async-тест `refresh_all` со сменой peer IP и с опустевшей подпиской.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `vkturn::subscriptions::subscriptions_wave1_tests::regression_bug_084_runtime_fingerprint_and_refresh_all_lock_commit_stop`)

#### [BUG-085] (BE-SUB-053) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `backend/src/vkturn/health.rs:744-750` (`stop_locked`), `818, 850, 1220` (`supervise`), `backend/src/vkturn/tunnel.rs:1394-1403, 1444-1453` (`run_sh`, `apply_exemptions`, `remove_exemptions`)
- **Трассировка и первопричина:** (1) `supervise()` вызывает `create_for_workers` (`L850`, до >150 с) вне `tokio::select!` с `stop_rx`. (2) `apply_exemptions`/`remove_exemptions` держат `netfilter_lock` поверх `run_sh()`, у которого НЕТ `timeout` и НЕТ `.kill_on_drop(true)`. При `stop()`/`restart()` `stop_locked` ждёт 15 с и делает `task.abort()`.
- **Сценарий воспроизведения (Repro):** Нажать Stop/Save во время зависшего VK API или блокировки `iptables -w`.
- **Последствия:** 15-секундное зависание API, утечка звонков VK, осиротевшие процессы `sh`/`iptables`.
- **Целевое исправление:** Обернуть `create_for_workers`/`apply_exemptions` в `tokio::select!` с `stop_rx` (закрывая созданные звонки при отмене); добавить `.kill_on_drop(true)` и 10с таймаут в `run_sh()`.
- **План теста:** Async-тест: `stop()` во время зависшего `create_for_workers` завершается <1 с.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `vkturn::health::br_regression_tests::regression_bug_085_supervise_selects_stop_rx_and_run_sh_bounded`)

#### [BUG-086] (FE-OPS-008) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/ConnectionsViewer.tsx:L550-L581 (handleOneClickDirect)`
- **Трассировка и первопричина:** В отличие от `handleForceProxySubmit` (`L523-529`, который перевели на атомарный `domains/force-add`), `handleOneClickDirect` по-прежнему делает неатомарный read-modify-write: `GET domains` -> `POST domains` **без `expected_revision`** (тогда как `PresetCatalogModal.tsx:L104` её передаёт). При параллельной правке доменов в другой вкладке или авто-добавлении CDN происходит потерянное обновление. Кроме того, кнопка «⚡ В обход» не имеет `disabled`/pending-состояния во время запроса — двойной клик шлёт 2 гонки `POST domains`.
- **Сценарий воспроизведения (Repro):** Дважды кликнуть «⚡ В обход» на соединении или параллельно добавить домен в Settings и нажать «⚡ В обход» в ConnectionsViewer.
- **Последствия:** Гонка и тихое затирание списков `direct`/`force` доменов.
- **Целевое исправление:** Передавать `expected_revision: domRes.revision` в `POST domains` (либо добавить атомарный эндпоинт `domains/direct-add`) и отслеживать `busyHostId` для блокировки повторного клика.
- **План теста:** Тест `ConnectionsViewer.test.tsx`: `handleOneClickDirect` передаёт `expected_revision` и блокирует кнопку на время запроса.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-086: ConnectionsViewer handleOneClickDirect passes expected_revision and disables button while pending`)

#### [BUG-087] (FE-OPS-009) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/UpdateModal.tsx:L101-L143 (startStatusPolling)`
- **Трассировка и первопричина:** (1) `poll()` (`L117-141`) не проверяет флаг `mountedRef` после `await apiGet('status')`: если модалка размонтирована во время in-flight запроса, вызывается `setInstalling`/`setInstallError` или `window.location.reload()` после unmount. (2) В `L105-115` `elapsed` считается в замыкании `setInterval`, а при `sawRestart && newVer === oldVer` (`L127-134`) останавливается `timerRef`, но `pollTimeoutRef` не сбрасывается явно, и если пользователь повторно нажмёт «Повторить», параллельный поллинг не отменяется через `AbortController`. (3) На `L26` `UpdateModal` не проверяет `assetReady` в `handleInstall` при нажатии «Повторить» (`L332`), позволяя повторить установку при `assetReady === false`.
- **Сценарий воспроизведения (Repro):** Начать установку обновления, закрыть/размонтировать компонент во время `poll` -> `setState` на размонтированном компоненте и неожиданный `window.location.reload()`.
- **Последствия:** Утечка асинхронного колбэка и неконтролируемая перезагрузка страницы.
- **Целевое исправление:** Добавить `mountedRef` + `AbortController` для `startStatusPolling`, очищать оба таймера и отменять controller в unmount cleanup.
- **План теста:** Тест `UpdateModal` с fake timers и unmount во время pending `apiGet('status')` -> `reload` и `setState` не вызываются.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-087: UpdateModal cancels status polling on unmount and does not reload`)

#### [BUG-088] (FE-OPS-010) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/Header.tsx:L474-L543 (handleRestart, handleToggle)`
- **Трассировка и первопричина:** (1) `setTimeout(() => setServiceFeedback(null), 4000/5000)` на L485, L495, L529, L538 не хранятся в `ref` и не очищаются ни при повторном действии, ни при unmount. (2) При быстром `handleRestart` -> `handleToggle` старый таймер сбросит новый `serviceFeedback` раньше времени. (3) После `await new Promise((r) => setTimeout(r, 1200))` (L486) и `await refresh()` (L489, L532) отсутствует проверка `mountedRef`. (4) В `L297-336` `checkZapretDaily` не имеет `inFlight`-гарда (в отличие от `fetchMetrics` и `checkMihomoUpdate`) и `AbortController`.
- **Сценарий воспроизведения (Repro):** Нажать «Перезапустить», через 2с нажать «Остановить» — старый 4-секундный таймер очищает фидбек текущей операции.
- **Последствия:** Утечка таймеров, преждевременное исчезновение статусного сообщения в шапке, React act warnings в тестах.
- **Целевое исправление:** Вынести `feedbackTimerRef` с `clearTimeout` перед переустановкой и в unmount cleanup; добавить `mountedRef` и `inFlight` для `checkZapretDaily`.
- **План теста:** Тест `Header.test.tsx` с fake timers: повторное действие отменяет старый `feedbackTimerRef`; unmount очищает все таймеры.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-088: Header clears feedback timer on unmount without throwing or leaking timers`)

#### [BUG-089] (FE-OPS-011) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/LogsViewer.tsx:L68-L132 (useEffect, connectWs, fetchLogs)`
- **Трассировка и первопричина:** (1) Если `fetchLogs(false)` для `source === 'daemon'` завершился с ошибкой сети (L98), `connectWs()` (L102) никогда не вызывается и реконнект WebSocket не запускается — терминал логов навсегда остаётся мёртвым до ручного переключения таба. (2) При `document.hidden === true` в момент завершения `fetchLogs(false)` (L102) `connectWs()` выходит по `if (document.hidden) return` (L69) **без вызова `scheduleReconnect()`**, так что возврат на вкладку никогда не откроет WebSocket! (3) Событие `visibilitychange` не слушается: при возврате на вкладку нужно ждать до 30s backoff. (4) На L250 `<a href="/api/logs/download" download="xkeen-route.log">` всегда скачивает лог демона, даже если выбран `source === 'mihomo'`.
- **Сценарий воспроизведения (Repro):** Открыть вкладку Logs, сразу переключиться на другую вкладку браузера до завершения `GET logs?lines=300`, затем вернуться — WebSocket не подключён и новые логи никогда не появляются.
- **Последствия:** Полный отказ live-потока логов после фонового открытия или единичного сбоя `GET /api/logs`; скачивание не того лога при выбранном Mihomo.
- **Целевое исправление:** В `connectWs()` при `document.hidden` вызывать `scheduleReconnect()`; подписаться на `visibilitychange` для мгновенного подключения при возврате на вкладку; при ошибке `fetchLogs` для `daemon` всё равно запускать `scheduleReconnect()`; для `source === 'mihomo'` менять URL скачивания или скрывать/адаптировать кнопку.
- **План теста:** Тест `LogsViewer.test.tsx`: при `document.hidden = true` во время `fetchLogs` + последующем `visibilitychange` (visible) создаётся `WebSocket`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-089: LogsViewer opens WebSocket on visibilitychange when initially hidden during fetchLogs`)

#### [BUG-090] (FE-OPS-012) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/MihomoCoreModal.tsx:L71-L145 (loadReleases, handleInstall)` и `frontend/src/components/ZapretCoreModal.tsx:L30-L121 (loadData, handleSwitchEngine, handleUpgradeZapret2)`
- **Трассировка и первопричина:** (1) В `MihomoCoreModal.tsx:L136-139` `setTimeout(..., 1800)` не сохраняется в ref и не очищается при unmount/закрытии модалки; `loadReleases` не имеет `AbortController`/unmount-проверки. (2) В `ZapretCoreModal.tsx` вообще отсутствует обработчик клавиши `Escape` (в отличие от `MihomoCoreModal`, `UpdateModal`, `ConfigEditor`), а `loadData` (L33-34) проглатывает ошибки через `.catch(() => null)`, из-за чего `catch (e)` на L38-40 недостижим (мёртвый код) и при падении обоих запросов пользователь видит пустую модалку без сообщения об ошибке. (3) В `ZapretCoreModal.tsx:L100` `resolvedVersion` при обновлении берёт старый `updInfo?.latest_version` вместо фактической версии, возвращённой `GET zapret/update/check?force=1` на L94 (ответ L94 игнорируется!).
- **Сценарий воспроизведения (Repro):** В `ZapretCoreModal` вернуть 500 от `zapret/status` и `zapret/update/check` — `notify(..., true)` не вызывается. Нажать `Escape` в `ZapretCoreModal` — модалка не закрывается.
- **Последствия:** Недостижимая обработка ошибок, утечка таймера в `MihomoCoreModal`, неверная версия в событии `xr:zapret-updated`.
- **Целевое исправление:** Добавить `mountedRef` + очистку таймера в `MihomoCoreModal`; в `ZapretCoreModal` убрать глушащие `.catch(() => null)` (или проверять `!st && !upd`), использовать ответ `zapret/update/check?force=1` для `resolvedVersion` и добавить `Escape`-listener.
- **План теста:** Unit-тесты для `ZapretCoreModal` (Escape, ошибка обоих API -> `notify(..., true)`) и `MihomoCoreModal` (unmount во время 1800ms таймера).
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-090: ZapretCoreModal closes on Escape and notifies when both status and update/check fail; MihomoCoreModal cleans up timer on unmount`)

#### [BUG-091] (FE-OPS-026) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/DeviceRoutingModal.tsx:L50-60, L83-97, L281 (useEffect, handleSaveAll)`
- **Трассировка и первопричина:** `GET devices/domain-rules` без `loading`/`loadError`/`AbortController`; при ошибке `domainRules = []`, а «Сохранить всё» отправляет `POST devices/domain-rules { ip, rules: [] }`.
- **Сценарий воспроизведения (Repro):** Сбой `GET devices/domain-rules` + клик «Сохранить всё»
- **Последствия:** Удаление всех персональных доменных правил устройства
- **Целевое исправление:** Добавить `AbortController`, `rulesLoading`/`rulesError`, блокировать отправку правил до успешной загрузки; заменить `alert()` (L91) на `notify`
- **План теста:** Reject `GET devices/domain-rules` блокирует отправку `rules: []`
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-091: DeviceRoutingModal blocks saving when GET devices/domain-rules fails`)

#### [BUG-092] (FE-OPS-030) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/AdGuard.tsx:L79-117, L153, L261, L282, L437 (loadData)` и `frontend/src/components/Devices.tsx:L127-130, L630, L662 (load)`
- **Трассировка и первопричина:** `if (loadInFlightRef.current) return` пропускает пост-мутационный рефетч во время фонового поллинга, и старый ответ перезатирает мутацию; в `Devices.tsx` `handleToggleGaming`/`handleToggleWhitelist` не откатывают оптимистичный стейт при ошибке.
- **Сценарий воспроизведения (Repro):** Фоновый поллинг в полёте + мутация/ошибка
- **Последствия:** Откат UI к устаревшим данным
- **Целевое исправление:** Версионировать `reqIdRef` + отменять фоновый `AbortController` при явном `load(false)` + локальный rollback в `catch`
- **План теста:** Отложенный фоновый `load(true)` не затирает более свежий `load(false)`
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-092 & BUG-108 + AdGuard explicit loadData(false) supersedes slower background poll`)

#### [BUG-093] (FE-OPS-043) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/Settings.tsx:L401-465 (Settings)`
- **Трассировка и первопричина:** Cleanup эффекта `[failoverJson, refresh, notify]` при ненулевом `autoSaveTimerRef` немедленно сдвигает `initialFailoverRef` и шлёт `enqueueFailoverPut(changed).catch(() => {})` — полностью ломает 400ms debounce и глотает ошибки.
- **Сценарий воспроизведения (Repro):** 3 быстрых изменения `ping_threshold_ms` -> 3 `PUT /api/settings`
- **Последствия:** Шквал перезаписей конфига и тихая потеря правок при сбое
- **Целевое исправление:** В cleanup `[failoverJson]` делать только `clearTimeout`; unmount flush вынести в `useEffect(..., [])` без сдвига `initialFailoverRef` до успеха
- **План теста:** 3 быстрых патча за 200ms -> ровно 1 `PUT /api/settings`
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-093: Settings debounces rapid failover changes into a single PUT /api/settings`)

#### [BUG-094] (FE-OPS-044) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/servers/ServerList.tsx:L81-122 (applyFreeSubPayload), L141-156`
- **Трассировка и первопричина:** Побочные эффекты `notify`/`onFreeSubChanged` вызываются внутри функционального апдейтера `setState(prev => ...)`; интервал поллинга `600/2500ms` не проверяет `document.hidden`, не имеет `inFlight` и `AbortController`.
- **Сценарий воспроизведения (Repro):** StrictMode -> дубль тостов и двойной рефетч; фоновая вкладка -> постоянный поллинг
- **Последствия:** Дубли уведомлений, React warnings, нагрузка на роутер
- **Целевое исправление:** Хранить prev `running` в `useRef`, вызывать side-effects вне `setState`, добавить `document.hidden`/`inFlight`/`AbortController`
- **План теста:** `<StrictMode>` переход `running: true -> false` -> 1 вызов `notify`
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-094: ServerList under StrictMode notifies exactly once on running: true -> false transition`)

#### [BUG-095] (FE-OPS-048) — P1 | Concurrency
- **Severity:** P1
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/Zapret.tsx:L107-182 (loadStatus)`
- **Трассировка и первопричина:** `setCommunityUrl` на каждом 10с тике без `dirtyRef`; `if (document.hidden || statusInFlightRef.current) return` применяется даже к ручным вызовам после мутаций; нет проверки `zapretMountedRef`.
- **Сценарий воспроизведения (Repro):** Ввод URL Community Hostlists + 10с тик затирает ввод
- **Последствия:** Потеря вводимого URL и устаревший UI после фоновой установки
- **Целевое исправление:** `communityUrlDirtyRef`, `loadStatus(isBackground = false)` и `zapretMountedRef`
- **План теста:** Тик поллинга не затирает редактируемый URL
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-095: Zapret 10s poll tick does not overwrite edited community hostlist URL`)

#### [BUG-096] (BE-CORE-006) — P1 | ErrorHandling
- **Severity:** P1
- **Категория:** ErrorHandling
- **Локация:** `backend/src/transaction.rs:58-92` (`sync_atomic_write_or_remove`), `1012-1057` (`Drop for ConfigTx`), `1307-1366` (`apply_with_confirmation`)
- **Трассировка и первопричина:** (1) `ConfigTx::drop` (L1023) выполняет синхронные `sync_atomic_write_or_remove` + `fsync` прямо в `Drop` на Tokio worker thread; при этом `Drop` (L1023) не вызывает `crate::watchdog::record_own_yaml_write`, из-за чего watchdog принимает откатанный `config.yaml` за внешнюю перезапись. (2) В `apply_with_confirmation` (L1309-1338) `tx` дропается (освобождая `config_lock` и `routing_lock`) ДО записи `PersistedPendingCommit` на диск и ДО установки `PENDING_COMMIT`. При параллельном вызове `apply_with_confirmation` или падении процесса в этом окне откат теряется, а `cancel_tx` второй транзакции может быть перезатёрт в неправильном порядке.
- **Сценарий воспроизведения (Repro):** (a) Отмена future `ConfigTx` после `apply_disk_files` -> `Drop` откатывает `config.yaml`, watchdog не видит `LAST_OWN_YAML_HASH` и запускает ложный restore. (b) Два параллельных `apply_with_confirmation` — гонка между `drop(tx)` и записью `PENDING_COMMIT`.
- **Последствия:** Гонка при `commit-confirmed` с потерей исходного снапшота; ложные срабатывания watchdog после аварийного отката `ConfigTx`.
- **Целевое исправление:** (1) В `ConfigTx::drop` вызывать `record_own_yaml_write` при восстановлении `yaml_path`. (2) В `apply_with_confirmation` записывать `PersistedPendingCommit` и обновлять `PENDING_COMMIT` ДО `drop(tx)`.
- **План теста:** Тест на `Drop` `ConfigTx` с проверкой `is_own_yaml_write`; конкурентный тест двух `apply_with_confirmation`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_096_drop_records_own_yaml_write_and_persists_before_unlock`)

#### [BUG-097] (BE-CORE-014) — P1 | ErrorHandling
- **Severity:** P1
- **Категория:** ErrorHandling
- **Локация:** `backend/src/failover/mod.rs:958-975, 1001-1004` (`run_check`)
- **Трассировка и первопричина:** (1) Финальная загрузка 64 КБ (`perform_canary_download_with_url`) обёрнута в `if let Ok(...)` — ошибка `Err` молча игнорируется и узел объявляется прошедшим Canary. (2) Перед финальной загрузкой не переключается `CANARY_PROBE_GROUP_NAME`. (3) `is_manual_vkturn` (L1001) использует устаревший снимок до 5+ с сетевого I/O.
- **Сценарий воспроизведения (Repro):** На 180-й секунде Canary DPI обрывает 64 КБ -> `Err` игнорируется, клиенты переключаются на зомби-узел.
- **Последствия:** Переключение всех клиентов на деградировавший узел при провале финальной проверки Canary.
- **Целевое исправление:** Переключать `CANARY_PROBE_GROUP_NAME` перед финальной загрузкой; при `Err` делать fallback на `run_canary_probe`, при провале обоих сбрасывать `CANARY_STAGE` и карантинить узел; перечитывать `LAST_ACTIVATED_SERVER` непосредственно перед `switch_res`.
- **План теста:** Тест с mock-сервером (502/усечённый ответ на финальной загрузке) -> возврат отменён.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_097_canary_final_download_failure_cancels_restore`)

#### [BUG-098] (BE-CORE-016) — P1 | ErrorHandling
- **Severity:** P1
- **Категория:** ErrorHandling
- **Локация:** `backend/src/failover/probe.rs:848, 972-1044, 1099, 1177-1240` (`evaluate_and_apply_whitelist_detector`)
- **Трассировка и первопричина:** `set_detector_state(WhitelistDetected)` и `set_detector_state(Normal)` вызываются и пишутся на диск ДО `mihomo::switch_server`. При сбое `switch_server` или отсутствии кандидата состояние детектора всё равно меняется, а в лог пишется `switched = true`.
- **Сценарий воспроизведения (Repro):** Mihomo возвращает 503 на `switch_server` при срабатывании детектора БС -> детектор фиксирует `WhitelistDetected`, повторных переключений нет.
- **Последствия:** Рассинхрон состояния детектора с Mihomo и потеря авто-переключения/возврата.
- **Целевое исправление:** Вызывать `set_detector_state` и `switched = true` только после `Ok(_)` от `switch_server`.
- **План теста:** Тест с mock Mihomo 500 на `PUT /proxies/PROXY` -> `DETECTOR_STATE` не меняется, `switched == false`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_098_detector_state_unchanged_on_switch_500`)

#### [BUG-099] (BE-CORE-028) — P1 | ErrorHandling
- **Severity:** P1
- **Категория:** ErrorHandling
- **Локация:** `backend/src/routing/ipset.rs:162-181, 534-561, 568-605, 1195-1228`, `backend/src/routing/dns_redirect.rs:525-552, 1670-1692`, `backend/src/routing/presets.rs:24-51` (`remove_quic_reject_rules`, `remove_whitelist_rules`, `remove_whitelist_dns`, `remove_canary_rules`, `remove_adguard_dns_upstream`, `remove_gaming_fake_ip_filter`, `strip_marker_block`)
- **Трассировка и первопричина:** Все 7 функций ставят `skip = true` на маркере `BEGIN` без проверки наличия парного `END`. При отсутствии `END` удаляется весь хвост `config.yaml` до конца файла.
- **Сценарий воспроизведения (Repro):** Подать YAML с `BEGIN`-маркером без парного `END` в `apply_routing`.
- **Последствия:** Тихое усечение и потеря `config.yaml` (включая `rules:`, `proxy-groups:`, `MATCH`).
- **Целевое исправление:** Единый `strip_marker_block_safe(yaml, begin, end)` + `validate_marker_pair` во всех `apply_*`.
- **План теста:** Регрессионные тесты с отсутствующим `END` для каждого из 7 блоков.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_099_orphan_begin_markers_do_not_truncate_yaml`)

#### [BUG-100] (BE-CORE-033) — P1 | ErrorHandling
- **Severity:** P1
- **Категория:** ErrorHandling
- **Локация:** `backend/src/routing/policy_isolation.rs:342-348, 363-390` (`sync_default_policy_isolation_with_data`, `rebuild_and_reload_mihomo`)
- **Трассировка и первопричина:** `set_cached_default_policy_ips` обновляет кэш ДО `rebuild_and_reload_mihomo`. При ошибке `commit_and_reload` кэш не откатывается, и повторные циклы пропускают обновление.
- **Сценарий воспроизведения (Repro):** Временная ошибка Mihomo при первом добавлении устройства в `default` -> последующие тики видят `changed == false`.
- **Последствия:** Устройство политики `default` остаётся без `DIRECT` в Mihomo до рестарта панели.
- **Целевое исправление:** Обновлять `DEFAULT_POLICY_IPS` только после `Ok(())` от `rebuild_and_reload_mihomo`.
- **План теста:** Async-тест с фейлом на 1-м вызове и успешным повтором на 2-м.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_100_default_policy_cache_not_updated_when_mihomo_reload_fails`)

#### [BUG-101] (BE-SUB-004) — P1 | ErrorHandling
- **Severity:** P1
- **Категория:** ErrorHandling
- **Локация:** `backend/src/updater.rs:3616-3645` (`mihomo_install`), `backend/src/updater.rs:1937-1944` (`install_from_staged`), `backend/src/updater.rs:2418-2426` (`install`)
- **Трассировка и первопричина:** (1) В `mihomo_install` (`L3616-3638`) перед `rename(staged_bin, target_bin)` **отсутствует `sync_all()`** на `staged_bin` (и `fsync` родительского каталога), что при потере питания на UBIFS/ext4 оставляет 0-байтный `/opt/sbin/mihomo`. (2) Во всех трёх местах (`L1938`, `L2420`, `L3633`) при провале `rename` выполняется fallback `tokio::fs::copy(staged, target_bin)` напрямую поверх работающего/существующего бинарника — это неатомарно, подвержено `ETXTBSY` и при обрыве портит рабочий бинарник. (3) В `mihomo_install` (`L3608-3614`) и `install` (`L2364-2370`) бэкап `.bak` копируется без `sync_all()`.
- **Сценарий воспроизведения (Repro):** Потеря питания сразу после `rename` в `mihomo_install`, либо сбой `rename` на `install` с переходом в неатомарный `copy`.
- **Последствия:** Повреждённый (0 байт / усечённый) `/opt/sbin/mihomo` или `/opt/sbin/xkeen-route` (окирпичивание панели/прокси).
- **Целевое исправление:** Добавить `sync_all()` для `staged_bin` и `bak_bin` в `mihomo_install` (вынести единый хелпер `atomic_replace_binary_synced`); убрать небезопасный fallback `copy` поверх `target_bin` (при провале `rename` возвращать ошибку, сохраняя прежний бинарник нетронутым).
- **План теста:** Юнит-тест на `atomic_replace_binary_synced` (проверка прав `0o755`, целостности старого файла при ошибке, сохранения `.bak`).
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_101_atomic_replace_binary_synced_preserves_target_and_bak`)

#### [BUG-102] (BE-SUB-007) — P1 | ErrorHandling / Concurrency
- **Severity:** P1
- **Категория:** ErrorHandling / Concurrency
- **Локация:** `backend/src/fleet/apply.rs:476-501` (`apply_manifest`), `backend/src/fleet/apply.rs:329-373` (`rollback_manifest_changes`), `backend/src/fleet/agent.rs:193-209` (`check_now`)
- **Трассировка и первопричина:** (1) В `apply_manifest` (`L476-501`) отложенный 3-минутный автооткат запускается только если `was_healthy && (routing_changed || yaml_changed || vkturn_runtime_changed)`. Если манифест изменил только URL подписок (`mihomo_subscriptions` / `vkturn.subscriptions` без смены `vkturn.profile` и без новых провайдеров в YAML), `routing_changed == false && yaml_changed == false && vkturn_runtime_changed == false` — 3-минутный автооткат **не запускается**, хотя подписки обновляются сразу после `apply_manifest` (`agent.rs:196-197`) и могут сломать канал! (2) При срабатывании `rollback_manifest_changes` (`L364-372`) записывается `bad_versions.push(bad_ver)`, но `fleet_state.last_version` остаётся равным `bad_ver`, а `snapshot_before` перезаписывает целиком весь `AppConfig` (включая изменения, которые пользователь или `vkturn` внесли за эти 3 минуты). (3) В `apply_manifest` (`L404-414`) `fleet_state` мутируется ДО `tx.commit_*` (`L457-464`); если `commit` возвращает `Err`, вызывающий `agent.rs:186-188` сохраняет `next_state` с уже обновлённым `last_version = manifest.manifest_version` на диск! После этого этот же манифест будет вечно отклоняться как `noop` (`manifest_version == last_version`), хотя он так и не был применён!
- **Сценарий воспроизведения (Repro):** `tx.commit_and_reload()` в `apply_manifest` (`L457`) возвращает ошибку (например, Mihomo временно недоступен) -> `agent.rs:187` сохраняет `next_state` (где `last_version` уже увеличен на `L404`) в `fleet_state.json`. На следующем цикле манифест считается уже применённым.
- **Последствия:** Неприменённый манифест навсегда помечается как применённый (`last_version` продвинут при ошибке `commit`); сломанные URL подписок не откатываются.
- **Целевое исправление:** Мутировать `fleet_state` в `apply_manifest` **строго после** успешного `tx.commit_*`; в `agent.rs:186` при ошибке `apply_manifest` писать `last_error` поверх `prev_state` (а не мутированного `next_state`); запускать 3-минутный health-check также при изменении `mihomo_subscriptions` / `vkturn.subscriptions`.
- **План теста:** Тест, где `commit_and_reload` падает с ошибкой -> `fleet_state.last_version` остаётся прежним, `last_error` заполнен.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_102_failed_commit_does_not_advance_fleet_state_last_version`)

#### [BUG-103] (BE-SUB-015) — P1 | ErrorHandling
- **Severity:** P1
- **Категория:** ErrorHandling
- **Локация:** `backend/src/free_sub/mod.rs:2126-2365` (`publish_and_connect_with_mode`)
- **Трассировка и первопричина:** (1) `L2279-2283`: при несовпадении `expected_gen` функция возвращает `Err` без `rollback_provider_file()`, хотя уже перезаписала `{pid}.yaml` (`L2202`), закоммитила `ConfigTx` (`L2248`) и обновила провайдер в Mihomo (`L2259`). (2) `L2306`: ошибка `sync_mode_whitelist_state` выходит по `?` без `rollback_provider_file()`. (3) `L2329-2339`: при провале `mihomo::switch_server` после `pre_synced_wl == true` откат вызывает `tx.commit_without_reload()`, восстанавливая только `config.json`, но оставляя `config.yaml`, Mihomo, `traffic::set_whitelist_active(true)` и `iptables` в режиме БС, и не вызывает `mihomo::force_update_provider` после `rollback_provider_file()`.
- **Сценарий воспроизведения (Repro):** В режиме VPN запускается `FreeSubMode::Whitelist`; `sync_mode_whitelist_state` применяет БС, затем `mihomo::switch_server` 3 раза возвращает 500/404.
- **Последствия:** Рассинхрон `config.json` (`whitelist.enabled=false`) с `config.yaml`, Mihomo и `iptables`; провайдер в памяти Mihomo не совпадает с откатанным `{pid}.yaml`.
- **Целевое исправление:** При `switch_err` выполнять полный откат через `sync_mode_whitelist_state(state, FreeSubMode::Vpn, None)` (если `!prev_wl_enabled`), откатывать `prov_path` и вызывать `mihomo::force_update_provider` (включая ветки L2281 и L2306).
- **План теста:** Тест с mock Mihomo (`PUT /configs -> 204`, `PUT /proxies/PROXY -> 500`): проверить откат `config.json`, `config.yaml` и `{pid}.yaml`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_081_and_103_lifecycle_serialization_and_publish_rollback`)

#### [BUG-104] (BE-SUB-031) — P1 | ErrorHandling
- **Severity:** P1
- **Категория:** ErrorHandling
- **Локация:** `backend/src/adguard/iptables.rs:33-65` (`build_sync_tunnel_dns_ports_script`), `116-191` (`apply_adguard_iptables_for`), `290-294` (`remove_adguard_iptables_with_restore_port`), `backend/src/adguard/mod.rs:570, 649`
- **Трассировка и первопричина:** (1) Регулярки `to-ports ({from_ports})` и `sed -i -E` не имеют границы слова (при `53` портят `5354` -> `535454`); при перевставке (`L45-52`) теряются матчеры правила (`-i`, `! -d`, `-m comment`, `-m mac`); `sed -i` на NDM-хуках неатомарен. (2) В `apply_adguard_iptables_for` нет отката при падении на шаге 5 (`INPUT ACCEPT`) после `PREROUTING -j XKEEN_ADGUARD`, ошибка записи `040-adguard.sh` (`L181`) проглатывается. (3) `set_protection`/`service_action` передают дефолтный `MihomoConfig::default().config_path` вместо `cfg.mihomo.config_path`.
- **Сценарий воспроизведения (Repro):** Кастомный `mihomo.config_path` с `dns.listen: 0.0.0.0:7853` или `from_ports="53|5353"` при правиле `5354`.
- **Последствия:** Поломка DNS в `XKEEN_GAMING`/`XKEEN_BS`, повреждение NDM-хуков при сбое питания, частичный iptables без отката.
- **Целевое исправление:** Границы слова `($|[[:space:]])`, сохранение всех матчеров, атомарная запись NDM-хуков через `sync_atomic_write_or_remove`, откат `apply_adguard_iptables_for`, проброс `cfg.mihomo.config_path`.
- **План теста:** Тесты `build_sync_tunnel_dns_ports_script("53|5353|5354", 5354)` (без порчи `535454`) и сохранения флагов.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `adguard::iptables::tests::regression_bug_104_sync_tunnel_dns_ports_word_boundary_and_atomic_hook`)

#### [BUG-105] (BE-SUB-035) — P1 | ErrorHandling / Concurrency
- **Severity:** P1
- **Категория:** ErrorHandling / Concurrency
- **Локация:** `backend/src/adguard/service.rs:446` (`ensure_adguard_init_script`), `990` (`set_init_script_enabled`), `1253` (`ensure_init_script_memory_limits`), `114-119` (`get_diagnostics`), `backend/src/adguard/mod.rs:208, 583, 599`
- **Трассировка и первопричина:** Init-скрипт `S99adguardhome` перезаписывается неатомарным `std::fs::write` из async-функций; `get_diagnostics`, `get_health` и `set_protection` вызывают блокирующие `std::fs` и `std::process::Command` на worker-потоках Tokio без `spawn_blocking`.
- **Сценарий воспроизведения (Repro):** Сбой питания во время записи init-скрипта; вызов `/api/adguard/diagnostics` под нагрузкой.
- **Последствия:** 0-байтный `S99adguardhome` (отказ автозапуска); блокировка Tokio runtime.
- **Целевое исправление:** Использовать `sync_atomic_write_or_remove` (с `0o755`) через `spawn_blocking`; вынести блокирующие вызовы в `spawn_blocking`.
- **План теста:** Проверка отсутствия прямых `std::fs::write` в `adguard/service.rs` и сохранения `0o755`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `adguard::service::tests::regression_bug_105_atomic_init_script_writes_no_std_fs_write`)

#### [BUG-106] (BE-SUB-042) — P1 | ErrorHandling
- **Severity:** P1
- **Категория:** ErrorHandling
- **Локация:** `backend/src/multiwan/routing.rs:728-762` (`apply_wan_table_and_rules`), `779-845` (`apply_routing_plan`), `429-510, 853-904, 1097-1141`
- **Трассировка и первопричина:** (1) Ошибки `ip route replace` (`L734-736`) и всех `run_iptables` (`L829-840`) игнорируются (`let _ = ...`), `apply_routing_plan` возвращает `Ok(())` и кэширует `last_plan`, подавляя ретрай. (2) Десятки синхронных `std::process::Command` вызываются в `async fn` без `spawn_blocking`.
- **Сценарий воспроизведения (Repro):** Отказ `ip route replace` или `iptables -t nat` -> `apply_routing_plan` возвращает `Ok(())`.
- **Последствия:** Блэкхол трафика при пустой таблице, отсутствие самовосстановления, блокировка Tokio-воркеров.
- **Целевое исправление:** Возвращать `Err` без сохранения `last_plan` при ошибке `ip route`/критичных `iptables`; выполнять пакетно в `spawn_blocking` (или `iptables-restore --noflush`).
- **План теста:** Тест на возврат `Err` и несохранение `last_plan` при ошибке.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `multiwan::routing::routing_wave1_tests::regression_bug_106_apply_routing_plan_checks_errors_in_spawn_blocking`)

#### [BUG-107] (BE-SUB-055) — P1 | ErrorHandling
- **Severity:** P1
- **Категория:** ErrorHandling
- **Локация:** `backend/src/vkturn/health.rs:1862-1892` (`install_core`)
- **Трассировка и первопричина:** В ветке `flash_safe == true`: (1) `dest_tmp` (`/opt/sbin/csqtt-client.new` на NAND) переименовывается в `CORE_PATH` **без `sync_all()`** (раньше `sync_all` вызывался только для `tmp` в RAM `/tmp`). (2) На `L1864` туннель останавливается, но при успешной установке не запускается обратно.
- **Сценарий воспроизведения (Repro):** Обновление ядра в `flash_safe` с пропаданием питания после `rename`, либо вызов `install_core` при активном туннеле.
- **Последствия:** 0-байтный `csqtt-client` на NAND; остановленный туннель после штатного обновления.
- **Целевое исправление:** Добавить `sync_all()` для `dest_tmp` + `fsync` директории; восстанавливать запуск при `prev_cfg.enabled`.
- **План теста:** Тест на `fsync` при установке и состояние туннеля после `install_core` при `flash_safe=true`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `vkturn::health::br_regression_tests::regression_bug_107_flash_safe_install_core_syncs_and_restarts`)

#### [BUG-108] (FE-OPS-025) — P1 | ErrorHandling
- **Severity:** P1
- **Категория:** ErrorHandling
- **Локация:** `frontend/src/components/Devices.tsx:L127-208 (load)`
- **Трассировка и первопричина:** `Promise.allSettled` заменяет отклонённые запросы пустыми объектами и безусловно перезатирает `devices`/`routing`/`drMap`/`excludedZapretDevices`; `catch` (L200-203) недостижим.
- **Сценарий воспроизведения (Repro):** Обрыв `/api/devices` на 12с поллинге
- **Последствия:** Стирание таблицы устройств и статусов без уведомления
- **Целевое исправление:** Обновлять стейт только при `status === 'fulfilled'`; уведомлять при отказе первичной загрузки
- **План теста:** Reject на повторном `load(true)` сохраняет текущий список
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-092 & BUG-108: Devices preserves list when background poll fails and rolls back optimistic toggle on error`)

#### [BUG-109] (FE-OPS-046) — P1 | ErrorHandling
- **Severity:** P1
- **Категория:** ErrorHandling
- **Локация:** `frontend/src/components/settings/SystemSettingsCards.tsx:L92-110 (saveRoutingPresets)`
- **Трассировка и первопричина:** Оптимистичный `patch(s => s.routing_presets = next)` не откатывается в `catch`, не обновляет `loadedSettingsRef`, `torrentPortsDraft` не синхронизируется с внешним обновлением `settings`.
- **Сценарий воспроизведения (Repro):** Reject `POST /api/settings` на `block_quic` -> свитч остаётся включён и уходит в следующем диффе
- **Последствия:** Ложное состояние правил и случайное применение отклонённых настроек
- **Целевое исправление:** Откат `prevPresets` в `catch` + синхронизация `loadedSettingsRef` и `torrentPortsDraft`
- **План теста:** Reject возвращает `routing_presets` к исходному
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_ui_regressions.test.tsx :: BUG-109: SystemSettingsCards rolls back routing_presets on POST settings reject and syncs torrentPortsDraft`)

#### [BUG-110] (BE-API-008) — P1 | Resource/Perf
- **Severity:** P1
- **Категория:** Resource/Perf
- **Локация:** `backend/src/api/domains.rs:558-661 (update_geo_databases)`
- **Трассировка и первопричина:** Хендлер загружает `geoip.dat` и `geosite.dat` полностью в оперативную память (`r.bytes().await`, без лимита `Content-Length`/streaming) одновременно (~25–30 МБ пиково в RAM) и пишет в статические временные файлы `geoip.dat.tmp`/`geosite.dat.tmp` без блокировки.
- **Сценарий воспроизведения (Repro):** Вызвать `POST /api/domains/update-geo` дважды параллельно на роутере Keenetic с 128–256 МБ RAM (или при ответе сервера > 50 МБ).
- **Последствия:** OOM-kill панели/Mihomo на малопамятных роутерах; гонка на `.tmp` файлах при конкурентных вызовах с порчей geo-баз.
- **Целевое исправление:** Скачивать поочерёдно потоково (`bytes_stream()` -> `BufWriter` с лимитом размера, например 32 МБ) во временный файл с уникальным суффиксом под `state.config_lock` (или отдельным `geo_lock`), затем `sync_all` + `rename`.
- **План теста:** Тест потоковой записи с превышением лимита размера -> ошибка без OOM и без порчи существующих `.dat`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `api::domains::tests::regression_bug_110_stream_geo_db_enforces_max_bytes_and_preserves_existing`)

#### [BUG-111] (BE-SUB-002) — P1 | Resource/Perf
- **Severity:** P1
- **Категория:** Resource/Perf
- **Локация:** `backend/src/updater.rs:635-696` (`fetch_body`), `backend/src/updater.rs:705-832` (`stream_url_to_file`), `backend/src/updater.rs:3453-3477` (`mihomo_install`)
- **Трассировка и первопричина:** Ни одна из 3 функций скачивания не ограничивает максимальный размер загружаемого файла (`max_bytes`). В `fetch_body` (`L685`) `body.extend_from_slice(&chunk)` растёт в RAM без верхней границы (лимит `64 << 20` стоит только на `Vec::with_capacity`, не на рост!). В `stream_url_to_file` (`L804-809`) и `mihomo_install` (`L3458-3465`) файл на `/tmp` (tmpfs/RAM) или `/opt/tmp` (NAND) растёт без лимита байт. В `mihomo_install` (`L3512-3516`) распаковка `.gz` через `gunzip -c` также не имеет лимита размера (gzip-бомба).
- **Сценарий воспроизведения (Repro):** Скомпрометированный прокси/редирект отдаёт 200 OK с потоком нулей или gzip-бомбу (1 МБ `.gz` -> 500 МБ).
- **Последствия:** OOM-kill панели `xkeen-route` (128–256 МБ RAM на Keenetic) или 100% заполнение `/tmp` / `/opt` NAND-флеша.
- **Целевое исправление:** Добавить `max_bytes: u64` в `DownloadLimits` (например, `40 * 1024 * 1024` для бинарников) и проверять `total_bytes + chunk.len() > max_bytes` в `fetch_body`, `stream_url_to_file` и `mihomo_install`; распаковку `.gz` в `mihomo_install` выполнять потоково в Rust (`flate2::read::GzDecoder` + `Read::take(MAX_DECOMPRESSED_BYTES)`) вместо `sh -c "gunzip -c ..."`.
- **План теста:** Async-тест с локальным HTTP-сервером, отдающим поток больше `max_bytes` -> `fetch_body` и `stream_url_to_file` прерывают загрузку и удаляют временный файл.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_111_download_and_gzip_enforce_max_bytes`)

#### [BUG-112] (BE-SUB-030) — P1 | Resource/Perf
- **Severity:** P1
- **Категория:** Resource/Perf
- **Локация:** `backend/src/adguard/service.rs:306` (`generate_adguard_init_script_content_with_mem`), `service.rs:1127-1150, 1172-1181` (`service_action`), `backend/src/adguard/yaml.rs:520` (`generate_default_adguard_yaml`)
- **Трассировка и первопричина:** Init-скрипт бесконечно дописывает в `/opt/var/log/adguardhome.log`, шаблон YAML задаёт `log_max_size: 100` (100 МБ на флеше). При неудачном старте `service_action` делает `tokio::fs::read_to_string("/opt/var/log/adguardhome.log")` целиком в ОЗУ и ищет `address already in use` по всей истории лога.
- **Сценарий воспроизведения (Repro):** Старая запись `address already in use` (или лог >50 МБ), затем рестарт AGH с битым YAML.
- **Последствия:** OOM-kill панели на 128–256 МБ RAM, износ флеша, ложное переключение DNS-порта на `5354`.
- **Целевое исправление:** Снизить `log_max_size` до 2–5 МБ; в `service_action` читать только хвост (16–32 KiB с `SeekFrom::End`) и проверять только записи после `pre_start_offset`.
- **План теста:** Тест на чтение ограниченного хвоста и игнорирование старых строк до `pre_start_offset`.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `adguard::service::tests::regression_bug_112_read_file_tail_after_offset_bounded_and_ignores_old`)

#### [BUG-113] (BE-SUB-056) — P1 | Resource/Perf
- **Severity:** P1
- **Категория:** Resource/Perf
- **Локация:** `backend/src/vkturn/health.rs:1673-1691` (`decompress_embedded_core`), `1742-1813` (`install_core`), `510, 626-656, 1703` (`core_sha256_matches_expected`, `core_update_required`)
- **Трассировка и первопричина:** (1) `csqtt-client-linux-arm64.gz` (5.82 МБ -> 11.77 МБ) распаковывается целиком в heap `Vec<u8>` (пик 16–24 МБ, +11.77 МБ в tmpfs при `flash_safe` -> 24–36 МБ ОЗУ поверх `.rodata`). (2) Async-функции `sync_wan_marks` (`L510`) и `ensure_embedded_core_installed` (`L1703`) вызывают синхронный `core_update_required()` (читает/хеширует 11.77 МБ в Tokio worker thread, хотя есть `core_sha256_matches_expected_async`).
- **Сценарий воспроизведения (Repro):** Старт/распаковка ядра на Keenetic ARM64 128–256 МБ RAM.
- **Последствия:** OOM-kill панели/Mihomo; блокировка Tokio runtime на сотни мс – секунды.
- **Целевое исправление:** Потоковая распаковка `GzDecoder -> File` чанками по 64 КБ с инкрементальным SHA-256 (O(1) RAM); перевести async-пути на `core_update_required_async()`.
- **План теста:** Тест потоковой распаковки с проверкой SHA-256, ELF и лимита 32 МБ.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `vkturn::health::br_regression_tests::regression_bug_113_stream_decompress_embedded_core_and_async_hash_check`)

#### [BUG-114] (FE-OPS-065) — P1 | Resource/Perf
- **Severity:** P1
- **Категория:** Resource/Perf
- **Локация:** `TaskManager.test.tsx:L112-115` (нет `root.unmount()` в `afterEach` -> утечка 7 `setInterval`), `ModalsHookOrder.test.tsx`, `versionUpdate.t
- **Трассировка и первопричина:** `TaskManager.test.tsx:L112-115` (нет `root.unmount()` в `afterEach` -> утечка 7 `setInterval`), `ModalsHookOrder.test.tsx`, `versionUpdate.test.ts`, `utils/edition.test.tsx`, `settings/MultiWanCard.test.tsx` (cleanup без `afterEach`/`try-finally` -> при падении теста утекают fake timers/mocks).
- **Сценарий воспроизведения (Repro):** См. трассировку и локацию выше.
- **Последствия:** См. трассировку и категорию дефекта.
- **Целевое исправление:** Вынести `root.unmount()`, `vi.useRealTimers()`, `vi.restoreAllMocks()` в `afterEach`
- **План теста:** Добавить регрессионный тест на указанный сценарий.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `TaskManager.test.tsx; ModalsHookOrder.test.tsx; versionUpdate.test.ts; edition.test.tsx; MultiWanCard.test.tsx`)

#### [BUG-115] (BE-CORE-019) — P1 | Types/Contract
- **Severity:** P1
- **Категория:** Types/Contract
- **Локация:** `backend/src/failover/switcher.rs:285-305` (`handle_whitelist_transition`)
- **Трассировка и первопричина:** При `auto_by_failover == false && cfg.whitelist.enabled` группа `🛡️ Whitelist` безусловно переключается на `resolved_id` без проверки `follow_failover` и закреплённого `target_server`. В ветке `if is_bs` `switch_selector` вызывается даже при `Err` от `commit_config_with_routing` и с устаревшим `cfg`.
- **Сценарий воспроизведения (Repro):** `whitelist.enabled = true`, `auto_by_failover = false`, `follow_failover = false`, `target_server = Some("pinned_bs")` -> failover перебивает `🛡️ Whitelist` на `de_vps`.
- **Последствия:** Нарушение контракта закреплённого `target_server`.
- **Целевое исправление:** Делегировать переключение селектора в `sync_whitelist_on_switch` с актуальным `cur` конфигом и только при успешном `commit_config_with_routing`.
- **План теста:** Тест `handle_whitelist_transition` с `follow_failover = false, target_server = Some("pinned_bs")` -> `PUT /proxies/🛡️ Whitelist` не вызывается.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `regression_bug_115_handle_whitelist_transition_respects_pinned_target_server`)

#### [BUG-116] (FE-OPS-059) — P1 | Types/Contract
- **Severity:** P1
- **Категория:** Types/Contract
- **Локация:** `frontend/src/styles/cards-servers.css:L176,187`, `devices-whitelist.css:L889,927,930`, `adguard.css:L689,712`
- **Трассировка и первопричина:** 5 необъявленных CSS-токенов (`--card`, `--bg-card`, `--primary`, `--surface-hover`, `--surface-alt`) с dark-only fallback; `.modal-actions` в Light Theme остаётся тёмной `#171a21`.
- **Сценарий воспроизведения (Repro):** См. трассировку и локацию выше.
- **Последствия:** См. трассировку и категорию дефекта.
- **Целевое исправление:** Заменить на канонические токены `tokens.css` (`--bg-surface`, `--accent-blue`, `--bg-grouped`, `--bg-elevated`)
- **План теста:** CSS-линтер на все `var(--*)`
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `wave1_styles_ops.test.ts :: BUG-116`)

### P2 — Medium (Resilience / Concurrency / Contract Drift / Perf / Test Flakes)

#### [BUG-117] (BE-API-014) — P2 | Security / Logic
- **Severity:** P2
- **Категория:** Security / Logic
- **Локация:** `backend/src/api/routing/devices.rs:767-802 (validate_schedules)`
- **Трассировка и первопричина:** `validate_schedules` проверяет `id`, `time_start`/`time_end`, `days`, `action`, `target_server`, но **нигде не валидирует `s.ip`** (`is_valid_ip_or_cidr`). Значение `s.ip` далее попадает в генерацию правил маршрутизации Mihomo.
- **Сценарий воспроизведения (Repro):** `POST /api/routing/schedules` с `ip: "1.2.3.4,DIRECT\n  - MATCH,DIRECT"`.
- **Последствия:** Инъекция произвольных YAML-правил или порча `config.yaml` через расписание устройств.
- **Целевое исправление:** Добавить проверку `crate::config::is_valid_ip_or_cidr(&s.ip)` в `validate_schedules`.
- **План теста:** Unit-тест `validate_schedules`: невалидный `ip` (`"bad"`, `"1.2.3.4\n- MATCH,DIRECT"`) возвращает `Err`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_117_validate_schedules_rejects_invalid_ip`)

#### [BUG-118] (BE-API-021) — P2 | Security / Logic
- **Severity:** P2
- **Категория:** Security / Logic
- **Локация:** `backend/src/bot.rs:666, 672, 778, 801, 824, 873-874, 956, 962, 997, 1039, 1133, 1286, 1304`
- **Трассировка и первопричина:** Динамические строки (`d.name`, `s.name`, `active_server_name`, `model`, `ev.message`, release notes, тексты ошибок) подставляются в сообщения Telegram с `parse_mode: "HTML"` без `escape_html(...)`.
- **Сценарий воспроизведения (Repro):** Задать серверу/устройству имя `Server <1> & Test` и вызвать `/status` или `/devices` в Telegram-боте.
- **Последствия:** Telegram Bot API возвращает HTTP 400 (`can't parse entities`), бот молча не отвечает; возможна HTML-инъекция ссылок/тегов.
- **Целевое исправление:** Обернуть все динамические вставки в `escape_html(...)` во всех HTML-сообщениях `bot.rs`.
- **План теста:** Unit-тесты форматирования ответов бота с именами содержащими `<script>&"`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_118_bot_html_formatters_escape_dynamic_strings`)

#### [BUG-119] (BE-API-028) — P2 | Security
- **Severity:** P2
- **Категория:** Security
- **Локация:** `backend/src/api/zapret/diagnostics.rs:650-684 (handle_zapret_save_hosts), 949-953 (handle_zapret_features), 1726-1736 (do_sync_community_hostlist)`
- **Трассировка и первопричина:** (1) `do_sync_community_hostlist` фильтрует домены слабой проверкой `domain.contains('.')` вместо `crate::config::is_valid_domain(&domain)`. (2) `handle_zapret_save_hosts` записывает произвольный невалидированный `hosts_content` в `zapret-hosts.txt` без лимита размера/символов. (3) `handle_zapret_features` (L949-953) сохраняет произвольный `community_hostlist_url` без проверки `https://` и `validate_public_url` (SSRF при последующем автообновлении).
- **Сценарий воспроизведения (Repro):** `POST /api/zapret/features` с `community_hostlist_url: "http://127.0.0.1:9090/configs"` -> сохраняется в конфиг.
- **Последствия:** SSRF при синхронизации hostlist; мусор/невалидные строки в `zapret-hosts.txt`.
- **Целевое исправление:** Валидировать `community_hostlist_url` через `safe_http::validate_public_url` (`https://`); валидировать строки доменов через `is_valid_domain` и ограничить размер `hosts_content`.
- **План теста:** Unit-тесты: отклонение `http://127.0.0.1/...` в `community_hostlist_url` и невалидных строк в `do_sync_community_hostlist`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_119_community_hostlist_url_and_hosts_validation`)

#### [BUG-120] (BE-API-029) — P2 | Security
- **Severity:** P2
- **Категория:** Security
- **Локация:** `backend/src/api/vkturn.rs:21-34 (masked_profile_json), 134-135 (get_vkturn_status)`, `backend/src/api/system_ssh.rs:263-277 (mask_settings_for_api)`
- **Трассировка и первопричина:** Утечка секретов в API-ответах. `masked_profile_json` и `get_vkturn_status` возвращают **незамаскированные** `p.subscription_url` в `profiles` и `v.subscriptions` (содержащие `sub.url` с секретными токенами подписок), хотя `backups.rs:518,529` явно классифицирует оба поля как секреты. Аналогично `mask_settings_for_api` (`system_ssh.rs:263-277`) забывает замаскировать `vkturn.profiles[].subscription_url`, `vkturn.subscriptions[].url` и `vkturn.wg.{private_key, preshared_key}`.
- **Сценарий воспроизведения (Repro):** Задать `vkturn.profiles[0].subscription_url` и `vkturn.wg.private_key`, запросить `GET /api/settings` и `GET /api/vkturn/status` -> секреты видны в открытом виде.
- **Последствия:** Утечка приватных ключей WireGuard и токенов подписок через API/экран/логи браузера.
- **Целевое исправление:** Маскировать `profiles[].subscription_url`, `subscriptions[].url`, `wg.private_key`, `wg.preshared_key` в `mask_settings_for_api` и `masked_profile_json`/`get_vkturn_status`, а в `merge_settings_update` / `save_vkturn_config` восстанавливать оригиналы при получении плейсхолдера `"******"`.
- **План теста:** Расширить `regression_bug_141b_all_masked_secrets_survive_put` проверкой `vkturn.profiles[].subscription_url`, `vkturn.subscriptions[].url`, `vkturn.wg.private_key`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_120_vkturn_status_masks_subscription_urls; regression_bug_120_settings_masks_and_preserves_vkturn_subscription_urls`)

#### [BUG-121] (BE-SUB-025) — P2 | Security / Resource/Perf
- **Severity:** P2
- **Категория:** Security / Resource/Perf
- **Локация:** `backend/src/free_sub/embedded_vpn_seed.txt:1-99`, `backend/src/free_sub/embedded_whitelist_seed.txt:1-100`
- **Трассировка и первопричина:** В `embedded_vpn_seed.txt` невалидные unbracketed IPv6 (`L60-61`), ~20 `hysteria2` с `insecure=1`/`sni=off` (гарантированно отбрасываются после удаления `skip-cert-verify`); в `embedded_whitelist_seed.txt` ~40%+ дублей `server:port` (15 копий `185.178.208.167:443`, 8 копий `sni=fuck.rkn`), динамический DNS `lesnoy-cherdak.duckdns.org` (`L95-98`).
- **Сценарий воспроизведения (Repro):** Офлайн-старт / fallback на встроенный seed.
- **Последствия:** Раздув бинарника на флэше, трата L7-бюджета на заведомо битые/дублирующиеся узлы.
- **Целевое исправление:** Дедуплицировать оба seed-файла по `endpoint_blacklist_key` (<=2 на endpoint), удалить `insecure=1`/`sni=off`/unbracketed IPv6/dynamic DNS.
- **План теста:** Расширить `regression_aud30_yandex_href_ssrf_and_free_sub_security_and_seeds` проверками на дубли и `insecure=1`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_aud30_yandex_href_ssrf_and_free_sub_security_and_seeds (extended)`)

#### [BUG-122] (BE-SUB-060) — P2 | Security
- **Severity:** P2
- **Категория:** Security
- **Локация:** `backend/src/vkturn/auth.rs:69, 119-163, 190-203, 241`, `backend/src/vkturn/tunnel.rs:932-970` (`redact_line`)
- **Трассировка и первопричина:** (1) `parse_csqtt_link_depth` не проверяет loopback/unspecified хосты (`127.0.0.0/8`, `0.0.0.0/8`, `localhost`) и пробелы в пароле (обход `parse_csqtt_profile_depth`). (2) `redact_line` не маскирует `csqtt://...` (ключ обфускации публичный `"csqtt-chiper-key"`) и `Authorization: Bearer ...`.
- **Сценарий воспроизведения (Repro):** `parse_csqtt_profile("csqtt://pw@127.0.0.1:46000")` -> принимается; `csqtt://` в логе -> утечка пароля.
- **Последствия:** Обход запрета loopback-пиров; утечка секретов в логах.
- **Целевое исправление:** Общая проверка `is_disallowed_peer_host` в обеих функциях; добавить регексы `csqtt://...` и `Bearer ...` в `redact_line`.
- **План теста:** Тесты на отклонение `127.0.0.1`/`127.0.0.2`/`localhost` и маскирование в `redact_line`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_122_csqtt_rejects_loopback_peers_and_whitespace_password; regression_bug_122_redact_line_masks_csqtt_link_and_bearer`)

#### [BUG-123] (FE-APP-015) — P2 | Security
- **Severity:** P2
- **Категория:** Security
- **Локация:** `frontend/public/flow-unlock-extension/{background.js,hook.js,status.js}` + `frontend/public/flow-unlock-extension.zip`
- **Трассировка и первопричина:** Три исполняемых JS-файла браузерного расширения (`background.js` — 13.8 KB, `hook.js` — 40.9 KB, `status.js` — 9.4 KB), загружаемого в `MAIN world` браузера пользователя (`chrome.scripting`, `https://flow.google.com/*`), закоммичены исключительно в обфусцированном виде (`javascript-obfuscator` с RC4-массивом строк `_0x3f9c`/`_0x3b1b`/`_0x1a68`) без исходников и build-скрипта в репозитории. (Байтовый паритет между папкой и `.zip` подтверждён.)
- **Сценарий воспроизведения (Repro):** Открыть `frontend/public/flow-unlock-extension/hook.js` — 1 строка обфусцированного кода; невозможно верифицировать отсутствие скрытой эксфильтрации токенов/cookies Google Flow при ревью PR.
- **Последствия:** Нарушение принципа аудируемости supply-chain для исполняемого кода, внедряемого в браузер пользователей; невозможность безопасного сопровождения.
- **Целевое исправление:** Хранить читаемые исходники расширения в репозитории (напр., `extensions/flow-unlock/src/`) и собирать `public/flow-unlock-extension/` + `.zip` воспроизводимым скриптом без обфускации.
- **План теста:** CI-проверка синхронности исходников и `flow-unlock-extension.zip`, отсутствие обфусцированных артефактов без исходников.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-123: flow-unlock-extension JS files are plain auditable source without obfuscation`)

#### [BUG-124] (BE-API-015) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `backend/src/api/routing/whitelist.rs:391-537 (save_whitelist)`
- **Трассировка и первопричина:** В отличие от `set_whitelist_strategy`, `toggle_whitelist_exclude`, `toggle_whitelist_device`, хендлер `save_whitelist` не вызывает `config::device_conflicts(tx.config())` перед коммитом.
- **Сценарий воспроизведения (Repro):** При активном Gaming-устройстве отправить `POST /api/routing/whitelist` с `enabled: true` и тем же устройством в `excluded_devices`.
- **Последствия:** Обход инварианта `device_conflicts` — сохранение конфликтующих правил Gaming + Whitelist.
- **Целевое исправление:** Проверять `config::device_conflicts(tx.config())` в `save_whitelist` до `set_yaml`/`commit_and_reload` и возвращать HTTP 400 при конфликте.
- **План теста:** Интеграционный тест `save_whitelist` с конфликтующим устройством -> HTTP 400.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_124_save_whitelist_rejects_gaming_device_conflict`)

#### [BUG-125] (BE-API-018) — P2 | Logic / Architecture
- **Severity:** P2
- **Категория:** Logic / Architecture
- **Локация:** `backend/src/api/servers/mod.rs:1033-1058 (get_flow_extension)`
- **Трассировка и первопричина:** Хендлер сначала проверяет файл на диске `/opt/share/xkeen-route/dist/flow-unlock-extension.zip`, и только если его нет — отдаёт встроенный `Assets::get(...)`. Это прямо нарушает архитектурное правило embedded-first (AUDIT-021): после OTA-обновления бинарника на роутере со старой папкой `dist/` будет отдаваться устаревшее расширение.
- **Сценарий воспроизведения (Repro):** Положить старый zip в `/opt/share/xkeen-route/dist/flow-unlock-extension.zip` и запросить `GET /api/flow/extension.zip`.
- **Последствия:** Пользователь скачивает устаревшую версию расширения после обновления панели.
- **Целевое исправление:** Сначала проверять `Assets::get("flow-unlock-extension.zip")`, а диск использовать только как fallback.
- **План теста:** Unit-тест приоритета embedded-ассета над файлом на диске.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_125_flow_extension_embedded_has_priority_over_disk`)

#### [BUG-126] (BE-API-019) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `backend/src/api/servers/subscriptions.rs:827-830 (delete_provider)`
- **Трассировка и первопричина:** (1) Путь файла провайдера захардкожен как `/opt/etc/mihomo/providers/{id}.yaml` вместо вычисления `providers_dir` относительно `cfg.mihomo.config_path`. (2) При удалении подписки её `id` не вычищается из `disabled_providers`, `whitelist_providers` и `fleet.managed_provider_mirrors`.
- **Сценарий воспроизведения (Repro):** Добавить подписку, пометить её как БС (`whitelist_providers`) или отключить (`disabled_providers`), затем удалить через `DELETE /api/providers/{id}`.
- **Последствия:** Осиротевшие ссылки в `config.json` (при повторном создании провайдера с тем же `id` неожиданно применяются старые флаги) и не удалённый файл провайдера при нестандартном `config_path`.
- **Целевое исправление:** Вычислять `providers_dir` от `Path::new(&cfg.mihomo.config_path).parent()` и удалять `id` из `disabled_providers`, `whitelist_providers`, `fleet.managed_provider_mirrors` внутри `ConfigTx`.
- **План теста:** Интеграционный тест `delete_provider`: проверяет удаление файла в temp-каталоге и очистку всех 3 списков.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_126_and_127_delete_cleans_refs_and_hwid_validates_id_and_updates_mobile`)

#### [BUG-127] (BE-API-020) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `backend/src/api/servers/subscriptions.rs:842-901 (update_provider_hwid)`
- **Трассировка и первопричина:** Хендлер не валидирует `is_valid_provider_id(&id)` и не обновляет `cfg.mobile_provider_hwids` — меняет только `config.yaml`. Для мобильных (`type: file`) провайдеров при обновлении подписки HWID берётся из `cfg.mobile_provider_hwids`, поэтому изменение HWID через этот эндпоинт для них игнорируется.
- **Сценарий воспроизведения (Repro):** Вызвать `POST /api/providers/{id}/hwid` для мобильного провайдера, затем обновить подписку -> отправляется старый HWID.
- **Последствия:** Смена HWID не работает для мобильных провайдеров; отсутствует валидация `id`.
- **Целевое исправление:** Проверять `is_valid_provider_id(&id)` и синхронно обновлять `tx.config_mut().mobile_provider_hwids` в рамках `ConfigTx`.
- **План теста:** Unit-тест: невалидный `id` -> 400; для мобильного провайдера обновляется `mobile_provider_hwids`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_126_and_127_delete_cleans_refs_and_hwid_validates_id_and_updates_mobile`)

#### [BUG-128] (BE-API-022) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `backend/src/bot.rs:1376, 1382, 1388 (handle_domain_analysis)`
- **Трассировка и первопричина:** Сырой домен напрямую подставляется в `callback_data` inline-кнопок (`add_force:{domain}`, `add_direct:{domain}`, `del_rule:{domain}`). У Telegram жёсткий лимит `callback_data <= 64` байт. Любой домен длиннее 53 байт (например, поддомены CDN/AWS/Google) превышает лимит.
- **Сценарий воспроизведения (Repro):** Отправить боту домен длиной 60 символов (например, `a.very.long.subdomain.cloudfront.amazonaws.example-service.com`).
- **Последствия:** Telegram API отклоняет всё сообщение с `400 Bad Request: BUTTON_DATA_INVALID`.
- **Целевое исправление:** Хранить короткий токен/хэш (или кэш `id -> domain` с TTL) в `callback_data` при `callback_data.len() > 64` либо не рендерить кнопки с усечением/сообщением.
- **План теста:** Unit-тест построения кнопок для домена длиной 80 символов: все `callback_data.len() <= 64`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_128_domain_analysis_buttons_respect_64_byte_limit`)

#### [BUG-129] (BE-API-024) — P2 | Logic / Types/Contract
- **Severity:** P2
- **Категория:** Logic / Types/Contract
- **Локация:** `backend/src/api/clash_proxy.rs:148-156 (clash_proxy), 344-801 (test_rule_match)`
- **Трассировка и первопричина:** (1) `test_rule_match` (457-строчная God-функция): при успешном получении runtime `/rules` от Mihomo (`is_runtime = true`) шаг 2.1 пропускает правила `RULE-SET`, `GEOIP`, `GEOSITE`, `MATCH`, `AND`, `IP-CIDR` и проваливается в статические эвристики (шаги 3–9), но в ответе всё равно возвращает `"estimated": false` (ложная точность). (2) `clash_proxy` (L148-156) не вырезает hop-by-hop заголовки `upgrade`, `te`, `keep-alive`, `proxy-connection`.
- **Сценарий воспроизведения (Repro):** Вызвать `POST /api/rules/test` для домена, попадающего в `GEOSITE`/`RULE-SET` при запущенном Mihomo -> эвристический ответ с `"estimated": false`.
- **Последствия:** Вводящий в заблуждение результат диагностики правил; потенциальные проблемы проксирования HTTP/1.1 hop-by-hop заголовков.
- **Целевое исправление:** Выставлять `"estimated": true`, если сработала эвристическая ветка (шаги 3–9), независимо от `is_runtime`; вырезать все RFC 7230 hop-by-hop заголовки; разбить `test_rule_match` на подфункции.
- **План теста:** Unit-тесты: fallback-матч возвращает `estimated: true`; hop-by-hop заголовки фильтруются.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_129_hop_by_hop_headers_stripped_and_heuristics_marked_estimated`)

#### [BUG-130] (BE-API-027) — P2 | Logic / ErrorHandling
- **Severity:** P2
- **Категория:** Logic / ErrorHandling
- **Локация:** `backend/src/api/zapret/diagnostics.rs:1431-1472 (get_zapret_analytics), 1726-1765 (do_sync_community_hostlist)`
- **Трассировка и первопричина:** (1) `get_zapret_analytics` (L1443) парсит `/proc/{pid}/stat` через `stat_str.split_whitespace()`. Если имя процесса в скобках `(comm)` содержит пробелы, все последующие индексы смещаются (классическая ошибка парсинга Linux `/proc/pid/stat`: нужно искать последний `')'` и сплитить хвост). (2) `do_sync_community_hostlist` (L1760) записывает `community-hosts.txt` неатомарно через `tokio::fs::write` вместо `atomic_write_file` и глотает ошибки (`let _ =`).
- **Сценарий воспроизведения (Repro):** `/proc/<pid>/stat` с comm `(nfqws 2)` -> `get_zapret_analytics` читает неверные поля utime/stime/rss; сбой записи на полном диске в `do_sync_community_hostlist` оставляет обрезанный файл без ошибки.
- **Последствия:** Битая телеметрия CPU/RAM Zapret и риск порчи `community-hosts.txt`.
- **Целевое исправление:** Парсить `/proc/{pid}/stat` строго после `stat_str.rfind(')')`; писать `community-hosts.txt` через `atomic_write_file` с возвратом ошибки.
- **План теста:** Unit-тест парсера `/proc/pid/stat` с пробелами и скобками в `(comm)`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_130_proc_stat_parser_handles_spaces_and_parens_in_comm`)

#### [BUG-131] (BE-CORE-037) — P2 | Logic / Resource/Perf
- **Severity:** P2
- **Категория:** Logic / Resource/Perf
- **Локация:** `backend/src/logger.rs:38, 104-134, 245-250, 299-301, 416-429` (`MIN_LEVEL`, `redact_token_after_prefix`, `reconfigure_syslog`, `init_with_mode`, `clear`, `read_all`)
- **Трассировка и первопричина:** (1) `MIN_LEVEL` инициализирован `0` (`DEBUG`), хотя комментарий L38 и `LogsConfig::default()` предполагают `1` (`INFO`) — до вызова `set_level` все `DEBUG`-логи пишутся. (2) `redact_token_after_prefix` на L107-118 использует `to_ascii_lowercase()`, но при `abs` + `prefix.len()` всё безопасно для ASCII, однако `init_with_mode` (L299) проверяет `if count % 16 <= drained as u32` — когда `count` упирается в `u32::MAX` (после `saturating_add`), `u32::MAX % 16 == 15`, ротация перестаёт срабатывать при `drained < 15`. (3) `reconfigure_syslog` (L92) делает синхронный DNS `to_socket_addrs()` (может блокировать поток на секунды при недоступном DNS). (4) `clear()` пишет в файл мимо потока `xr-logger`, конкурируя с `append` и не очищая `RING_BUFFER`. (5) `read_all()` загружает до 2 МБ лога целиком в `String` без лимита.
- **Сценарий воспроизведения (Repro):** Вызов `logger::clear()` -> `get_recent_logs()` продолжает возвращать старые записи; `reconfigure_syslog("unresolvable.host:514")` блокирует Tokio-хендлер.
- **Последствия:** Блокировка async-потока на DNS, несогласованность `clear()` с ring-buffer.
- **Целевое исправление:** Инициализировать `MIN_LEVEL` в `1`; заменить `saturating_add` счётчика ротации на `wrapping_add` / явный `since_last_rotate >= 16`; очищать `ring_buffer()` в `clear()`; вынести DNS-резолв `build_syslog_target` в `spawn_blocking` / таймаут.
- **План теста:** Unit-тесты на `clear()` (очищает и ring buffer), `MIN_LEVEL` дефолт = INFO, и ротацию при переполнении счётчика.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_131_min_level_default_is_info_and_rotation_counter_no_stick; regression_bug_131_syslog_host_port_parse_without_dns; regression_bug_131_clear_resets_ring_buffer`)

#### [BUG-132] (BE-CORE-038) — P2 | Logic / Security
- **Severity:** P2
- **Категория:** Logic / Security
- **Локация:** `backend/src/config.rs:1656-1677` (`ip_matches_cidr`), `1957-1979` (`merge_value`), `2047-2062` (`extract_string_field_fallback`)
- **Трассировка и первопричина:** (1) `ip_matches_cidr` поддерживает только IPv4 CIDR (`IpAddr::V4`), для любых IPv6 CIDR (например `2001:db8::/32`) всегда возвращает `false`. (2) `extract_string_field_fallback` не обрабатывает экранированные кавычки `\"` и ищет первое вхождение `"salt"` / `"password_hash"` во всём файле (может совпасть с полем в другой секции). (3) `AppConfig::mihomo_proxy_url()` (L1930-1940) делает синхронное чтение диска (`exists()` + `read_to_string`) внутри `mihomo_mixed_port_from_path` при каждом вызове из async-кода.
- **Сценарий воспроизведения (Repro):** `ip_matches_cidr("2001:db8::1", "2001:db8::/32")` -> `false`.
- **Последствия:** Неработающее сопоставление IPv6 подсетей; лишний синхронный файловый I/O на async-воркерах.
- **Целевое исправление:** Добавить ветку `IpAddr::V6` в `ip_matches_cidr` (`u128` маска); учитывать `\"` в `extract_string_field_fallback`.
- **План теста:** Unit-тест `ip_matches_cidr` для IPv6 CIDR (`/64`, `/128`, `/0`).
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_132_ip_matches_cidr_ipv6; regression_bug_132_extract_string_field_fallback_handles_escapes_and_non_string_keys`)

#### [BUG-133] (BE-CORE-039) — P2 | Logic / Resource/Perf
- **Severity:** P2
- **Категория:** Logic / Resource/Perf
- **Локация:** `backend/src/system.rs:1325-1389` (`collect_linux_snapshot`), `1782-1831` (`get_stack_memory_info`), `2190` (`parse_listening_ports_from_proc_net`), `2258-2279` (`check_opt_storage`), `631-638` (`sync_mihomo_memory_profile`), `405-419` (`heal_torrserver_init_script_file`)
- **Трассировка и первопричина:** (1) `collect_linux_snapshot` (L1330, L1383) перезаписывает `*guard = Some(...)` даже если `elapsed < 0.2`, обнуляя `cpu_total_percent` и `proc_cpu_map` при частых запросах UI. (2) `get_stack_memory_info` (L1810) читает `/proc/<pid>/cmdline` для каждого PID на диске ещё до проверки `comm`, и суммирует RSS всех совпавших процессов с `pid` только первого. (3) `parse_listening_ports_from_proc_net` (L2190) использует `split_once(':')` (корректно для hex `IP:PORT`, но в `has_active_tcp_streams_on_port` используется `rsplit_once(':')` — неконсистентно). (4) `check_opt_storage` (L2261-2269) создаёт и удаляет файл `/opt/.xkeen_write_test` на NAND/USB-флешке при КАЖДОМ вызове диагностики -> износ флеша (нарушение Flash Wear Protection). (5) `sync_mihomo_memory_profile` (L635) пишет `/opt/etc/xkeen/xkeen.json` неатомарно (`std::fs::write`), а `heal_torrserver_init_script_file` (L413) не делает `sync_all()` перед `rename`.
- **Сценарий воспроизведения (Repro):** Два вызова `get_task_manager_snapshot` за 100 мс -> CPU = 0%; частый опрос диагностики -> записи на NAND.
- **Последствия:** Нулевой CPU при частом опросе; износ флеш-памяти; риск порчи `xkeen.json` при потере питания.
- **Целевое исправление:** Обновлять `TRACKER` только при `elapsed >= 0.2` (или `guard.is_none()`); в `check_opt_storage` проверять флаг `ro` в `/proc/mounts` (или `libc::access("/opt", W_OK)`) вместо записи на флеш; писать `xkeen.json` и `torrserver` init атомарно с `sync_all()`.
- **План теста:** Unit-тесты на `check_opt_storage` без записи файла, и на сохранение `TRACKER` при `elapsed < 0.2`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_133_check_opt_storage_no_flash_write_and_mounts_parser`)

#### [BUG-134] (BE-CORE-040) — P2 | Logic / Resource/Perf
- **Severity:** P2
- **Категория:** Logic / Resource/Perf
- **Локация:** `backend/src/mihomo.rs:528-576` (`get_proxies`), `1893-1952` (`get_servers`), `2483-2523` (`ping_server_url_expected_range`), `3273-3311` (`auto_heal_proxy_selectors`)
- **Трассировка и первопричина:** (1) `get_proxies` (в отличие от `get_provider_proxies`, где есть `PROVIDER_PROXIES_FETCH_LOCK`) не имеет singleflight-лока — при холодном кэше N конкурентных запросов бьют в `/proxies` одновременно. (2) `get_servers` (L1948-1952) резолвит DNS активных узлов последовательно (`for s in &mut servers { resolve_host_ip().await }`). (3) `auto_heal_proxy_selectors` (L3281) проверяет `p_type != "Selector"` с учётом регистра (в отличие от `to_lowercase() == "selector"` везде в файле) и не вызывает `invalidate_proxies_cache()` после `m_put`. (4) `ping_server_url_expected_range` (L2454-2474) для виртуальных пулов игнорирует `expected_status` из `ping_all_url` (L3027 передаёт `None`), что позволяет captive portal 200/302 засчитаться как живой пинг.
- **Сценарий воспроизведения (Repro):** Captive portal возвращает 302 на `generate_204` -> `ping_all_url` для `free_wl` передаёт `expected_status = None` -> ложный живой пинг.
- **Последствия:** Шторм `/proxies` на холодном кэше; ложные пинги виртуальных пулов при captive portal; устаревший кэш после `auto_heal_proxy_selectors`.
- **Целевое исправление:** Добавить `PROXIES_FETCH_LOCK` в `get_proxies`; проверять `p_type.eq_ignore_ascii_case("selector")` + `invalidate_proxies_cache()` в `auto_heal_proxy_selectors`; передавать `Some("204")` для `generate_204` в L3027.
- **План теста:** Тест singleflight для `get_proxies` и тест `ping_all_url` для `free_wl` с проверкой `expected=204`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_134_expected_status_for_probe_url_and_singleflight; regression_bug_134_get_proxies_singleflight_coalesces_cold_requests`)

#### [BUG-135] (BE-CORE-042) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `backend/src/failover/mod.rs:227-236, 256-289, 308-328` (`run_check`, Best-Ping), `1122-1130, 1280-1289` (`run_device_check`)
- **Трассировка и первопричина:** (1) В Best-Ping при устаревшем `priority_chain` нет fallback на остальные серверы (в отличие от основного пути). (2) В Best-Ping Smart Failover `select_from_candidates` позволяет slow/quarantined Tier1 перебить fast Tier2 (нарушение Anchor Cutoff). (3) В Best-Ping нет проверки `is_early_failure` (300с) для постановки в карантин. (4) В `run_device_check` при ошибке `/connections` `DEV_CONN_SNAPSHOT` затирается пустой картой (ложный `has_live_traffic` на следующем тике) и не проверяется `is_wan_online`.
- **Сценарий воспроизведения (Repro):** Устаревший `priority_chain` в Best-Ping; транзиентный сбой `/connections` в `run_device_check`.
- **Последствия:** Отказ failover или флеппинг в Best-Ping; пропуск сбоя per-device сервера.
- **Целевое исправление:** Унифицировать fallback-наполнение пула, 3-корзинный отбор и карантин early-failure в Best-Ping; обновлять `DEV_CONN_SNAPSHOT` только при `Ok(_)` и проверять `is_wan_online`.
- **План теста:** Unit-тесты для каждого из 4 сценариев.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_135_best_ping_stale_chain_falls_back_to_all_servers; regression_bug_135_best_ping_smart_failover_fast_tier2_beats_slow_tier1`)

#### [BUG-136] (BE-CORE-044) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `backend/src/failover/history.rs:54-65` (`calc_hysteresis`, `calc_ping_timeout`), `backend/src/failover/scoring.rs:389, 773, 854-863` (`ping_servers_staggered`, `select_failover_target_tiered`)
- **Трассировка и первопричина:** (1) `calc_ping_timeout(-1)` и `calc_hysteresis(i64::MIN)` переполняются (panic в debug). (2) `ping_servers_staggered` обрезает `timeout_ms` до 2500 мс (а `run_check` до 1500 мс), игнорируя `calc_ping_timeout`. (3) В Bucket 3 (`scoring.rs:855, 860`) `preserve_order = !provider_chain.is_empty()` на плоском списке выбирает первый slow-узел вместо самого быстрого внутри провайдера.
- **Сценарий воспроизведения (Repro):** `calc_ping_timeout(-1)` в debug; 2 медленных узла одного провайдера (900 мс и 350 мс) в Bucket 3.
- **Последствия:** Паника на отрицательном пороге; невозможность найти медленный резерв в LTE; субоптимальный выбор в Bucket 3.
- **Целевое исправление:** Использовать `.max(0)` и `saturating_add`; группировать Bucket 3 по `provider_chain` с `preserve_order = false` внутри провайдера.
- **План теста:** Unit-тесты `calc_ping_timeout(-1)`, `calc_hysteresis(i64::MIN)` и Bucket 3.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_136_calc_ping_timeout_and_hysteresis_no_overflow; regression_bug_136_bucket3_picks_fastest_slow_node_within_provider`)

#### [BUG-137] (BE-CORE-048) — P2 | Logic / Types/Contract
- **Severity:** P2
- **Категория:** Logic / Types/Contract
- **Локация:** `backend/src/subscription_parser.rs:27-68, 712-715, 1227-1280` (`base64_decode`, `parse_xray_json_profile`, `parse_subscription_nodes_bounded`), `backend/src/whitelist_catalog.rs:384-392` (`DOMESTIC_CATALOG`)
- **Трассировка и первопричина:** (1) Самописный `base64_decode` молча игнорирует невалидные символы. (2) JSON-массив с 0 валидных профилей проваливается в URI-парсер и засоряет `rejected`. (3) `parse_xray_json_profile` не валидирует `network` (пропускает `kcp`/`quic`), `parse_vmess_uri` молча превращает неизвестные `net` в `tcp`, `parse_hysteria2_uri` игнорирует `allowInsecure`. (4) В `DOMESTIC_CATALOG` у `ngenix.net` и 7 доменов Ozon не совпадают суффиксы категорий (`(45 domains)`/`(55 domains)`), раздваивая категории 3 и 4 в UI.
- **Сценарий воспроизведения (Repro):** Группировка `DOMESTIC_CATALOG` по `category` даёт 11 категорий вместо 9; JSON-массив с 0 узлов в `parse_subscription_nodes_bounded`.
- **Последствия:** Дубли категорий в UI; невалидный YAML Mihomo из подписок; мусор в `rejected`.
- **Целевое исправление:** Использовать крейт `base64`; не делать URI-fallback для JSON-массивов; валидировать `network` и поддержать `allowInsecure`; вынести 9 констант категорий в `whitelist_catalog.rs`.
- **План теста:** Unit-тесты для парсера и `assert_eq!(unique_categories.len(), 9)` для `DOMESTIC_CATALOG`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_137_base64_json_array_network_and_hy2_allowinsecure; regression_bug_137_domestic_catalog_has_exact_9_unique_categories`)

#### [BUG-138] (BE-CORE-049) — P2 | Logic / ErrorHandling / Security
- **Severity:** P2
- **Категория:** Logic / ErrorHandling / Security
- **Локация:** `backend/src/zapret.rs:82-145, 635-650` (`acquire_fs_lock_with_limits`, `detect_dns_loop_risk`), `backend/src/notifications.rs:241-261, 312-333` (`resolve_and_pin_webhook_target`, `notify_failover`), `backend/src/antigravity.rs:1189-1198, 1246-1261` (`connect_via_socks5_proxy`, `handle_proxy_conn`)
- **Трассировка и первопричина:** (1) `detect_dns_loop_risk` разбивает IPv6 по `:`, из-за чего `[::1]:1053` обходит защиту от DNS-петли. (2) `acquire_fs_lock_with_limits` любую ошибку `create_dir` (вкл. `NotFound`/`PermissionDenied`) трактует как `AlreadyExists` и спит до конца таймаута. (3) `notifications::resolve_and_pin_webhook_target` зовёт `lookup_host` без таймаута, а `notify_failover` спавнит неограниченные задачи с новым `reqwest::Client`. (4) `antigravity::handle_proxy_conn` fail-open при ошибке `peer_addr()`, не проверяет `to_ipv4_mapped()`, а `connect_via_socks5_proxy` не ставит таймаут на финальные `read_exact`.
- **Сценарий воспроизведения (Repro):** `detect_dns_loop_risk(&["[::1]:1053".into()], &[1053])` -> `Ok(())`; `acquire_fs_lock_with_limits` с несуществующим родителем.
- **Последствия:** Обход защиты от DNS-петли; зависания и утечка ресурсов; fail-open проверка клиента прокси.
- **Целевое исправление:** Парсить IPv6 через `SocketAddr`/`IpAddr`; проверять `ErrorKind::AlreadyExists` и создавать `parent`; добавить таймауты и семафор на уведомления; сделать fail-closed `peer_addr()` + `to_ipv4_mapped()`.
- **План теста:** Unit/async-тесты для каждого из 4 случаев.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_138_ipv6_dns_loop_and_fs_lock_missing_parent; regression_bug_138_notifications_dns_timeout_and_bounded_semaphore; regression_bug_138_antigravity_client_ip_ipv4_mapped_and_fail_closed`)

#### [BUG-139] (BE-CORE-050) — P2 | Logic / ErrorHandling (Routing P2)
- **Severity:** P2
- **Категория:** Logic / ErrorHandling (Routing P2)
- **Локация:** `backend/src/routing/presets.rs:74, 115, 321-327`, `backend/src/routing/iptables.rs:134-378`, `backend/src/routing/dns_redirect.rs:564-575, 685-834, 900-924, 1260-1266, 1491-1580`, `backend/src/routing/policy_routing.rs:397-425`, `backend/src/routing/validator.rs:79-100, 1247-1341`, `backend/src/routing/ipset.rs:933-949`
- **Трассировка и первопричина:** (1) `presets.rs:321`: `torrent_client_ports` не фильтрует системные порты `53|443|5353|5354`; `parse_zxc_template_providers` не квотирует `proxy_target` в flow-mapping. (2) `iptables.rs`: ошибки `apply_assignments`/`apply_adblock_rules`/`apply_adguard_dns_upstream`/`apply_flow_rules`/`vkturn::apply_rules`/`sync_disabled_providers_in_yaml` молча глотаются. (3) `find_proxy_target_group` ищет `- name: Proxy ` по всему YAML (матчит `Proxy Select` и `proxies:`). (4) `apply_assignments` ищет `proxy-groups:`/`rules:` через `find()` (матчит комментарии) и при невалидном IP оставляет осиротевшую группу. (5) `apply_gaming_rules_with_zapret` дублирует `cfg.custom_domains`. (6) `delete_provider_from_yaml` оставляет пустой `use: []`; `ip_key_from_group` портит IPv6 CIDR; `apply_whitelist_rules_with_default_ips` добавляет `/32` к IPv6. (7) `inject_adguard_into_dns_list`/`ensure_dns_anti_poison` ломаются на inline-комментариях после `]`; `collect_existing_rule_provider_names` хардкодит `indent == 2`.
- **Сценарий воспроизведения (Repro):** `torrent_client_ports = [443]`; `# rules:` в комментарии выше `rules:`; `nameserver: [1.1.1.1] # wan`; удаление последнего провайдера из группы.
- **Последствия:** Утечка HTTPS/DNS в DIRECT; битый YAML; дублирование правил; тихое игнорирование ошибок роутинга.
- **Целевое исправление:** Фильтровать системные порты и квотировать `proxy_target`; пробрасывать критические ошибки через `?`; искать секции построчно и использовать `parse_existing_group_names`; дедуплицировать `custom_domains`; чистить пустой `use:` с fallback `DIRECT`; резать inline-комментарии вне кавычек.
- **План теста:** Unit-тесты с `serde_yaml::from_str` на каждый из 7 сценариев.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_139_routing_p2_all_seven_scenarios`)

#### [BUG-140] (BE-SUB-020) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `backend/src/free_sub/mod.rs:4860-4867` (`is_stall_watchdog_tick`), `4964-4972` (`check_free_sub_stall_watchdog`)
- **Трассировка и первопричина:** `is_stall_watchdog_tick` содержит `&& up_speed < 1024`, из-за чего при `down_speed == 0` и активных исходящих ретраях (`up_speed >= 1024 B/s`) stall не детектируется до 120 с. На `L4964-4972` режим определяется только по `active.provider` (без fallback по списку узлов `{pid}.yaml`).
- **Сценарий воспроизведения (Repro):** Blackhole (`down_speed = 0, up_speed = 3072, node_conns = 8`) -> `is_stall_watchdog_tick` возвращает `false`.
- **Последствия:** Задержка автопереключения до 2 минут при активной нагрузке.
- **Целевое исправление:** Убрать `&& up_speed < 1024`; унифицировать определение `mode` с `resolve_pool_leaf_name`.
- **План теста:** Unit-тест `is_stall_watchdog_tick(true, 5, 0, 4096) == true`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_140_stall_watchdog_detects_high_upload_blackhole`)

#### [BUG-141] (FE-APP-004) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/types.ts:L625-L692 (getFlowRegion / getFlowStatus)`
- **Трассировка и первопричина:** (1) В `getFlowStatus` (`L680-L685`) при `typeof serverOrName === 'object'` без `flow_status` вызывается `const fromId = getFlowStatus(serverOrName.id); if (fromId !== 'unknown') return fromId`. Но для любой непустой строки `getFlowStatus` возвращает либо `'blocked'`, либо `'ok'` (никогда `'unknown'`), поэтому проверка `serverOrName.name` на `L684` **недостижима**. (2) В `FLOW_BLOCKED_KEYWORDS` и `getFlowRegion` используется `.includes()` без границ слов (`'ru '`, `'by '`, `'us '`, `'us-'`, `'ca '`), что даёт ложные срабатывания на подстроках (`"Peru 1"` -> `'blocked'`, `"Derby 1"` -> `'blocked'`, `"Cyprus 1"` / `"Radius-1"` -> `'us'`, `"Africa 1"` -> `'ca'`).
- **Сценарий воспроизведения (Repro):** Вызвать `getFlowStatus({ id: 'node-42', name: '🇷🇺 Россия Москва', ... })` -> возвращает `'ok'` вместо `'blocked'`. Вызвать `getFlowStatus('Peru 1')` -> возвращает `'blocked'`.
- **Последствия:** Российские/белорусские серверы с непрозрачным `id` помечаются как подходящие для Google Flow (`ok`), а серверы других стран (Peru, Cyprus, Africa) классифицируются неверно.
- **Целевое исправление:** В `getFlowStatus` проверять объединённую строку `${serverOrName.id} ${serverOrName.name}` (или проверять `fromId === 'blocked'` перед переходом к `name`), а для коротких кодов (`ru`, `by`, `us`, `ca`) использовать word-boundary regex `/(?:^|[\s[\]()_-])(ru|by)(?:$|[\s[\]()_-])/i`.
- **План теста:** Добавить кейсы в `flowStatus.test.ts` на `{ id: 'node-42', name: '🇷🇺 Россия Москва' }`, `'Peru 1'`, `'Derby 1'`, `'Cyprus 1'`, `'Africa 1'`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-141: getFlowStatus inspects server.name when id is opaque and avoids false substring matches`)

#### [BUG-142] (FE-APP-008) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/App.tsx:L371-L398 (handleKeyDown)`
- **Трассировка и первопричина:** В `L393-L397` условие `(e.shiftKey && e.key === 'R')` не исключает `e.ctrlKey`/`e.metaKey`, перехватывая стандартную браузерную горячую клавишу жёсткой перезагрузки `Ctrl+Shift+R`; проверка `isInput` (`L373`) не учитывает `<SELECT>`; кроме того `refresh()` вызывается без `force = true` и без `await`, а `notify('Данные обновлены')` показывается немедленно даже при офлайн-роутере или пропущенном запросе.
- **Сценарий воспроизведения (Repro):** Нажать `Ctrl+Shift+R` на странице панели — браузер не перезагружается; при отключённом роутере нажать `Alt+R` — появляется зелёный тост «Данные обновлены».
- **Последствия:** Ломается стандартный hard-reload браузера (критично при сбросе кэша PWA после обновления прошивки!) и ложный тост об успешном обновлении при потере связи.
- **Целевое исправление:** Добавить `target.tagName === 'SELECT'` в `isInput`, исключить `!e.ctrlKey && !e.metaKey` для `Shift+R`, вызывать `await refresh(true)` и показывать тост только при успешном результате (или ошибку при сбое).
- **План теста:** Тест в `App.test.tsx`: `Ctrl+Shift+R` не вызывает `preventDefault()`; `Alt+R` при ошибке `/api/status` не показывает успешный тост «Данные обновлены».
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-142, BUG-174 & BUG-193: App survives SecurityError in localStorage, ignores Ctrl+Shift+R, polls once on mount with safe NaN interval`)

#### [BUG-143] (FE-APP-010) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/utils/nodeParser.ts:L88-L122,L127-L440,L557,L563 (parseHostPort / parseVless / parseVmess / parseShadowsocks / parseTrojan / parseHysteria2 / parseTuic / exportServerToLink)`
- **Трассировка и первопричина:** (1) `parseShadowsocks` (`L267, L279`) использует `split('@')` и `parseVless/Trojan/Hysteria2/Tuic` (`L132, L318, L358, L402`) используют `indexOf('@')` вместо `lastIndexOf('@')` — пароль с символом `@` ломает разбор `host:port`. (2) `parseShadowsocks` (`L269-L271`) не проверяет `colonIdx === -1`, передавая `slice(0, -1)` как `cipher`. (3) `parseVless/Vmess/Trojan/Hysteria2/Tuic` не валидируют `!server` (и `!uuid` для VLESS/VMess/TUIC), генерируя невалидный YAML (`server: "undefined"`). (4) `parseHostPort` (`L99, L120`) не проверяет диапазон порта `1..65535` (пропускает отрицательные и `>65535`). (5) `decodeURIComponent` на `#fragment` (`L129, L258, L315, L355, L399`) бросает `URIError` на буквальном `%` (напр. `#Node 100%`), отбрасывая валидную ссылку. (6) 9 использований `Record<string, any>` + устаревший `unescape()` (`L557, L563`).
- **Сценарий воспроизведения (Repro):** `parseProxyLink('trojan://p@ss@example.com:443#Node 100%')` -> возвращает `null`; `parseProxyLink('vmess://e30=')` (`{}`) -> возвращает узел с `server: "undefined"`.
- **Последствия:** Потеря валидных прокси-ссылок при импорте и генерация сломанного YAML-конфига Mihomo из битых ссылок.
- **Целевое исправление:** Заменить `indexOf('@')`/`split('@')` на `lastIndexOf('@')`, проверять `colonIdx === -1`, валидировать `server` и порт `1..65535` (и `uuid`), сделать безопасный `safeDecodeURIComponent` с fallback на исходную строку, заменить `any` на `Record<string, unknown>` и `unescape()` на `TextEncoder`.
- **План теста:** Добавить в `nodeParser.test.ts` кейсы: пароль с `@`, `#Node 100%`, `vmess://e30=`, `vless://@:443`, порт `99999`/`-1`, `ss://invalidbase64@example.com:8388`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-143: nodeParser handles @ in password, % in fragment, validates server/port/uuid, avoids unescape`)

#### [BUG-144] (FE-APP-011) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/utils/version.ts:L12-L29 (parseVersion)`
- **Трассировка и первопричина:** На `L18` используется `const [mainPart, prePart] = cleaned.split('-', 2)`. В JavaScript `split(sep, 2)` отбрасывает всё после второго дефиса: для `"1.18.1-beta-2"` возвращается `["1.18.1", "beta"]`, теряя `"-2"`. Также не отбрасываются build metadata (`+...`), из-за чего `"1.18.1+20261229"` падает на `/^\d+$/` и возвращает `null`.
- **Сценарий воспроизведения (Repro):** Вызвать `compareVersions("1.18.1-beta-1", "1.18.1-beta-2")` -> возвращает `0` вместо `-1`; `isUpdateAvailable("1.18.1-beta-1", "1.18.1-beta-2")` -> `false`.
- **Последствия:** Пропуск доступных обновлений для тегов с несколькими дефисами или build-метаданными.
- **Целевое исправление:** Убрать `+build` через `cleaned.split('+')[0]`, затем разделять prerelease по первому `indexOf('-')` (`mainPart = noBuild.slice(0, dashIdx)`, `prePart = noBuild.slice(dashIdx + 1)`).
- **План теста:** Добавить в `version.test.ts` тесты на `"1.18.1-beta-1"` vs `"1.18.1-beta-2"`, `"1.18.1-rc-1-hotfix"` и `"1.18.1+abc123"`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-144: version parser preserves multi-hyphen prerelease and strips +build metadata`)

#### [BUG-145] (FE-APP-012) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/utils/backupPayload.ts:L7-L45 (validateAndParseBackupPayload / sanitizeBackupName)`
- **Трассировка и первопричина:** (1) `validateAndParseBackupPayload` (`L17-L25`) проверяет `typeof payload.files !== 'object'`, что пропускает массивы (`{"files": []}`) и не проверяет, что значения `files` являются строками, а при пустом `fileName` (`".xkbak"`) возвращает `name: ""`. (2) `sanitizeBackupName` (`L40-L44`) вычисляет очищенный `base = filtered.replace(/^xr-/, '').replace(/^[-_]+|[-_]+$/g, '')`, проверяет `if (!base)`, но в `L44` возвращает `filtered` вместо `` `xr-${base}` ``!
- **Сценарий воспроизведения (Repro):** (a) `validateAndParseBackupPayload('{"files":[]}', 'test.xkbak')` не бросает ошибку. (b) `sanitizeBackupName('---my_backup---')` возвращает `'xr----my_backup---'` вместо `'xr-my_backup'`.
- **Последствия:** Некорректные архивы проходят клиентскую валидацию, а имена импортированных бэкапов сохраняют мусорные ведущие/хвостовые дефисы.
- **Целевое исправление:** Добавить `!Array.isArray(files)` и проверку, что все значения `Object.values(files)` — `string` (и ключи не `__proto__`/`constructor`/`prototype`); в `sanitizeBackupName` возвращать `` `xr-${base}` ``.
- **План теста:** Добавить юнит-тесты для `validateAndParseBackupPayload` (`{"files":[]}`, нестроковые значения) и `sanitizeBackupName('---my_backup---') === 'xr-my_backup'`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-145: backupPayload rejects array/non-string files and sanitizeBackupName strips junk dashes`)

#### [BUG-146] (FE-APP-014) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/utils/yamlValidator.ts:L25-L207 (validateYaml)`
- **Трассировка и первопричина:** (1) `L54` распознаёт многострочный блок только по `trimmed.endsWith('|') || trimmed.endsWith('>')`, игнорируя стандартные chomping/indent индикаторы YAML (`|-`, `|+`, `>-`, `>+`, `|2`). (2) Проверка табуляции (`L30`) выполняется ДО проверки комментариев (`L39`) и ДО `inMultilineBlock` (`L46`), отклоняя валидный YAML с `\t` внутри `# комментария`, блочного скаляра или `"строки"`. (3) Проверка пробела после `:` (`L172`) отклоняет валидный YAML 1.2 / JSON flow-mapping вида `{"a":1}` (после закрывающей `"` перед `:` стоит `:1` без пробела).
- **Сценарий воспроизведения (Repro):** Передать в `validateYaml` валидный конфиг с `script: |-` или строкой `#\tcomment` или `meta: {"a":1}` — валидатор возвращает `{ valid: false }`, блокируя сохранение в `ConfigEditor`.
- **Последствия:** Пользователь не может сохранить валидный YAML-конфиг в `ConfigEditor`.
- **Целевое исправление:** Распознавать блочные индикаторы regex-ом `/[|>][+-]?\d*$/` (после снятия комментария), проверять табуляции только в отступах/вне комментариев, кавычек и блочных скаляров, и разрешать `:` без пробела после закрывающей кавычки ключа в flow-контексте (`bracketStack.length > 0`).
- **План теста:** Добавить кейсы в `yamlValidator.test.ts`: `key: |-`, `#\tcomment`, `meta: {"a":1}` -> `valid: true`, сохраняя отклонение реальных ошибок (`\tkey: val`, `key:val`).
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-146: yamlValidator accepts block chomping indicators, tabs in comments, and JSON flow mappings`)

#### [BUG-147] (FE-OPS-007) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `scripts/fix_gate.sh:L24, L28-29, L58`
- **Трассировка и первопричина:** (1) L24: `xargs -r -d '\n' cat` использует GNU-расширения `-r` и `-d` (падает на macOS/BusyBox). (2) L28: `count_tests` считает `#[test]` в `backend/src` через `grep -rhoE '#\[(tokio::)?test'`, что включает закомментированные `// #[test]` и строки в тестах/доках, искажая защиту от удаления тестов. (3) L14 не включает `set -e`/`pipefail`.
- **Сценарий воспроизведения (Repro):** Запустить `scripts/fix_gate.sh status` на не-GNU xargs или добавить комментарий `// #[test]` и удалить реальный тест — счётчик не изменится.
- **Последствия:** Ложные срабатывания/пропуски в локальном gate-скрипте.
- **Целевое исправление:** Заменить `xargs -r -d '\n'` на POSIX-цикл `while IFS= read -r f`, в `count_tests` игнорировать строки комментариев `^\s*#\[`.
- **План теста:** Прогон `bash -n scripts/fix_gate.sh` и проверка `count_tests` с закомментированным `// #[test]`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ops_regressions.test.ts :: BUG-147: fix_gate.sh is POSIX-safe (no GNU xargs flags, strict mode, comment-aware count)`)

#### [BUG-148] (FE-OPS-017) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/components/TrafficGraph.tsx:L137-L239 (useEffect poll)` и `L292 (step)`
- **Трассировка и первопричина:** (1) При `history.length <= 1` выражение `width / (history.length - 1)` на L292 даёт `Infinity`/`NaN` (сейчас инициализируется 60 точками, но если `data.history` вернёт 1 элемент и `padLen` изменится, защита не помешает). (2) На L187, L206 шаги истории размечаются по `1000ms` (`* 1000`), но сам поллинг идёт каждые `1500ms` (`L234`), из-за чего временные метки на тултипе и шаг оси X расходятся (40 точек = 60 секунд, а отображается 60 точек как 60 секунд). (3) На L113 `traffic/reset?target=${target}` при успешном сбросе сбрасывает `directBytes`/`proxyBytes`/`whitelistBytes`, но не сбрасывает `peakDirect`/`peakTunnel`, которые продолжают показывать старый пик до перезагрузки.
- **Сценарий воспроизведения (Repro):** Подождать 30 секунд на дашборде — в тултипе разница между соседними точками 1.5с, а для начальной истории с сервера 1.0с.
- **Последствия:** Несогласованная шкала времени графика и несбрасываемые пики.
- **Целевое исправление:** Согласовать шаг поллинга/истории с бэкендом (`traffic.rs`), защитить делитель `Math.max(1, history.length - 1)`, сбрасывать соответствующий `peak*` при `handleResetTraffic`.
- **План теста:** Тест `TrafficGraph.test.tsx`: сброс `direct` обнуляет `directBytes` и `peakDirect`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-148: TrafficGraph resets peakDirect when resetting direct traffic`)

#### [BUG-149] (FE-OPS-018) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/components/ConnectionsViewer.tsx:L386-L420, L693-L695, L945-L973`
- **Трассировка и первопричина:** (1) На L694 `counts` проверяет `c.chains[0].toUpperCase()` без `String(c.chains[0] || '')` (в отличие от L622/L1117) — если элемент `chains[0]` равен `null`/`undefined`, бросит `TypeError` в рендере. (2) На L956-973 кнопки группового действия «⚡ В обход (Direct)» / «⚡ В прокси» в режиме «По приложениям» действуют только на `conns[0]` (первое соединение группы), что для приложения вроде YouTube/Discord добавит только один случайный CDN/поддомен, а не все домены группы. (3) `closedConnections` хранит до 150 закрытых соединений, но `connections` (активные) не имеют лимита рендера/виртуализации — при 500+ активных торрент-соединениях каждые 2.5s перерисовывается огромная DOM-таблица (500+ `<tr>` × 8 `<td>` + 2-3 `isHostAlreadyForced`/`parseHostPort` на строку).
- **Сценарий воспроизведения (Repro):** Передать соединение с `chains: [null as any]` -> падение компонента. Открыть 500 соединений -> лаги UI каждые 2.5s.
- **Последствия:** Потенциальный крэш рендера и деградация производительности при большом числе соединений.
- **Целевое исправление:** Использовать безопасный `String(c.chains[0] ?? '').toUpperCase()` в `counts`; ограничить рендер таблицы (пагинация / «Показать ещё» по 100 строк) и мемоизировать `isHostAlreadyForced`/`parseHostPort`.
- **План теста:** Тест `ConnectionsViewer.test.tsx`: `chains: [null]` не роняет компонент; при 300 соединениях рендерится батч с кнопкой «Показать ещё».
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-149: ConnectionsViewer handles null chains[0] without crashing`)

#### [BUG-150] (FE-OPS-019) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/components/NumberInput.tsx:L39-L65 (handleChange, handleBlur)`
- **Трассировка и первопричина:** В `handleChange` (`L46-49`) `onChange(num)` вызывается **без клампинга `min`/`max`**, тогда как клампинг делается только в `handleBlur` (`L60-61`). Если пользователь ввёл `-50` или `999999` и сразу нажал Enter / Ctrl+S (или кнопку «Сохранить» до blur), в родительский state и на бэкенд уходит невалидное значение вне `[min, max]`.
- **Сценарий воспроизведения (Repro):** Ввести `99999` в `NumberInput` с `max={600}` и нажать Ctrl+S без потери фокуса.
- **Последствия:** Сохранение значений за пределами допустимого диапазона.
- **Целевое исправление:** Не передавать в `onChange` значения вне `[min, max]` (или клампить перед вызовом `onChange`, оставляя `text` редактируемым до blur).
- **План теста:** Unit-тест `NumberInput`: ввод `999` при `max={100}` не передаёт `999` в `onChange` до blur (или клампит к `100`).
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-150: NumberInput clamps values outside [min, max] in onChange before blur`)

#### [BUG-151] (FE-OPS-020) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/components/RulesViewer.tsx:L253-L255`
- **Трассировка и первопричина:** Карточка результата симуляции показывает `{testIp ? testIp : 'Любое устройство'}` напрямую из live-инпута `testIp`, а не из последнего выполненного запроса. Если пользователь протестировал `192.168.1.10`, а затем изменил поле `testIp` на `192.168.1.20` (не нажимая «Проверить путь»), карточка результата показывает старый вердикт с подписью нового IP.
- **Сценарий воспроизведения (Repro):** Проверить домен для IP `A`, затем отредактировать поле IP на `B` -> в блоке результата отображается клиент `B` с правилом от `A`.
- **Последствия:** Вводящий в заблуждение результат диагностики маршрута.
- **Целевое исправление:** Сохранять `testedIp` вместе с `testResult` при получении ответа от `rules/test`.
- **План теста:** Тест `RulesViewer`: изменение `testIp` после теста не меняет IP в уже показанном результате.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-151: RulesViewer freezes testedIp in simulation result when testIp input changes`)

#### [BUG-152] (FE-OPS-021) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/components/PresetCatalogModal.tsx:L124, L204-L209`
- **Трассировка и первопричина:** (1) `modal-backdrop` (L124) не имеет `onClick` для закрытия, но при нажатии `Escape` (`L28`) закрывает модалку даже когда `saving === true`. (2) Чекбокс на L204-209 имеет пустой `onChange={() => {}}` внутри кликабельного `div`, но не останавливает двойную активацию через клавиатуру (пробел на чекбоксе не вызывает `onClick` родителя, и сервис не переключается с клавиатуры).
- **Сценарий воспроизведения (Repro):** Перейти табом на чекбокс сервиса в `PresetCatalogModal` и нажать `Space` — состояние не меняется.
- **Последствия:** Сломанная клавиатурная доступность и закрытие во время сохранения.
- **Целевое исправление:** Блокировать `Escape` при `saving`; повесить `onChange={() => toggleService(srv.id)}` и `onClick={(e) => e.stopPropagation()}` на чекбокс.
- **План теста:** Тест `PresetCatalogModal`: `Space`/change на чекбоксе переключает выбор; при `saving` Escape не закрывает модалку.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-152: PresetCatalogModal checkbox toggles on change and Escape is blocked while saving`)

#### [BUG-153] (FE-OPS-031) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/components/Dashboard.tsx:L1049, L1288-1295`
- **Трассировка и первопричина:** `activeWlProv` откатывается на первый обычный провайдер с `total_bytes > 0` при отсутствии квоты у БС-провайдера.
- **Сценарий воспроизведения (Repro):** БС без квоты + обычный VPS с квотой
- **Последствия:** Чужая квота в карточке БС
- **Целевое исправление:** Убрать второй `.find(...)` fallback
- **План теста:** Проверка `card-bs-quota-remaining` без БС-квоты
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-153 & BUG-181: Dashboard does not show regular VPS quota as BS quota and counts +N from list length`)

#### [BUG-154] (FE-OPS-032) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/components/Gaming.tsx:L113-118 (formatBytes)`
- **Трассировка и первопричина:** Индекс массива `units` не зажат, при `>= 1 TB` возвращает `'B'`.
- **Сценарий воспроизведения (Repro):** `formatBytes(1024 ** 4)`
- **Последствия:** `1 TB` показывается как `1.0 B`
- **Целевое исправление:** Добавить `'TB'` и `Math.min(..., units.length - 1)`
- **План теста:** `formatBytes(1024 ** 4) === '1.0 TB'`
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-154: Gaming formatBytes handles >= 1 TB cleanly`)

#### [BUG-155] (FE-OPS-034) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/components/DeviceRow.tsx:L358, L372`
- **Трассировка и первопричина:** `isOfflineOrNoIp` и точка статуса не учитывают `d.is_current_device` (в отличие от `Devices.tsx:L251`).
- **Сценарий воспроизведения (Repro):** `{ online: false, is_current_device: true, ip: '192.168.1.10' }`
- **Последствия:** Красная точка и заблокированные контролы в секции «В сети»
- **Целевое исправление:** `const isOnline = Boolean(d.online || d.is_current_device)`
- **План теста:** Контролы активны для `is_current_device`
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-155: DeviceRow treats is_current_device as online even when online flag is false`)

#### [BUG-156] (FE-OPS-037) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/components/AdGuard.tsx:L245-267, L418-441, L1559-1565, L1619`
- **Трассировка и первопричина:** Stale closure `setStatus({ ...status })`, нет валидации `http_port` `1..65535`, submit без `disabled={saving}`, при `config === null` отправляет дефолтный `settingsForm` (`dns_port: 53`).
- **Сценарий воспроизведения (Repro):** Сохранить при `http_port = -1` или `config = null`
- **Последствия:** Невалидный порт или перезапись конфига дефолтами
- **Целевое исправление:** Функциональный `setStatus`, валидация порта, блокировка формы при `config === null`
- **План теста:** Невалидный порт/`config=null` не шлёт `/adguard/config`
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-156: AdGuard blocks config submit when config is null`)

#### [BUG-157] (FE-OPS-041) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/components/Gaming.tsx:L195-198, L254-322` + `gaming/GamingSmartSection.tsx:L85, L105`
- **Трассировка и первопричина:** `handleToggle` шлёт только `device_mac` без `device_ip`/`device_name`; кнопка «Обновить» в `GamingSmartSection` вызывает `loadData()` и сбрасывает всю несохранённую форму; `smart_idle_timeout_mins` не зажат `1..180`.
- **Сценарий воспроизведения (Repro):** Изменить платформы + клик «Обновить» в детекторе игр
- **Последствия:** Потеря правок и неполный payload
- **Целевое исправление:** Передавать `device_ip`/`device_name`; обновлять только `status`; кламп `1..180`
- **План теста:** «Обновить» не сбрасывает `cfg`
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-157 & BUG-195: Gaming smart_mode reverts on reject`)

#### [BUG-158] (FE-OPS-050) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/components/vkturn/VkTurnAuthTab.tsx:L111-119 (requestModeChange)`
- **Трассировка и первопричина:** При `!ban_disclaimer_accepted` хардкодит оба поля `{ vk_auth_mode: 'auto_js', vk_hash_mode: 'auto_js' }` вместо переданного `patch`.
- **Сценарий воспроизведения (Repro):** Изменить только `vk_hash_mode` -> меняется и `vk_auth_mode`
- **Последствия:** Самопроизвольное изменение режима авторизации
- **Целевое исправление:** `setPendingModeChange(patch)`
- **План теста:** Payload содержит только изменённое поле + `ban_disclaimer_accepted: true`
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-158 & BUG-197: VkTurnAuthTab preserves only changed mode in disclaimer and uses copyToClipboard`)

#### [BUG-159] (FE-OPS-051) — P2 | Logic
- **Severity:** P2
- **Категория:** Logic
- **Локация:** `frontend/src/components/vkturn/VkTurnLogsTab.tsx:L62-76`
- **Трассировка и первопричина:** Кнопка установки ядра игнорирует `status.core_supported === false` (в отличие от `VkTurnHeader.tsx:L42`).
- **Сценарий воспроизведения (Repro):** MIPS-роутер -> кнопка активна
- **Последствия:** Запуск несовместимой установки
- **Целевое исправление:** Добавить `!coreSupported` в `disabled`
- **План теста:** `core_supported: false` -> кнопка `disabled`
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-159 & BUG-197: VkTurnLogsTab disables install when core_supported is false and uses copyToClipboard`)

#### [BUG-160] (FE-OPS-060) — P2 | Logic / Resource/Perf
- **Severity:** P2
- **Категория:** Logic / Resource/Perf
- **Локация:** `adguard.css:L679-709` (перетирает `.badge-help-btn`), `cards-servers.css:L637-652, L876` (`.subscription-dropdown-panel` `z-index: 100` ==
- **Трассировка и первопричина:** `adguard.css:L679-709` (перетирает `.badge-help-btn`), `cards-servers.css:L637-652, L876` (`.subscription-dropdown-panel` `z-index: 100` == `--z-header`, `.card { overflow-x: auto }` клипает dropdown), `devices-whitelist.css:L1219-1236` & `antigravity-tab.css:L361-385` (отсутствует `min-width: 0` во flex), `base-header.css:L394` & `adguard.css:L719` (`animation: fadeIn` без `@keyframes fadeIn`), `telemetry-settings-modals.css:L91-162` vs `L430-613` (дубль ScheduleModal), `telemetry-viewers.css:L346-375` (`border` затирает `border-left: 4px`), `light-theme-sections.css` + `telemetry-settings-modals.css` (139 `!important`, перебивают мобильный padding модалок на `390px`), `devices-whitelist.css:L513-525` (`backdrop-filter: blur(16px)` на скроллируемом `.custom-select-menu`).
- **Сценарий воспроизведения (Repro):** См. трассировку и локацию выше.
- **Последствия:** См. трассировку и категорию дефекта.
- **Целевое исправление:** Удалить дубли/мёртвые анимации, выставить `z-index: var(--z-popover)`, добавить `min-width: 0`, убрать `backdrop-filter` со скроллируемого меню и `!important` с padding модалок
- **План теста:** CSS-линтер (keyframes/tokens/duplicates) + viewport `390px` проверки
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ops_regressions.test.ts :: BUG-160: CSS fixes (z-index token, fadeIn keyframes, no blur on scroll menu, min-width: 0)`)

#### [BUG-161] (BE-API-001) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `backend/src/api/servers/mod.rs:1583-1695 (regression_ping_servers_skips_ignored_canary_and_pools_network)`, `backend/src/api/tests.rs:2603-2767 (regression_marking_active_subscription_enables_whitelist_mode)`, `backend/src/api/tests.rs:2375, 4164`, `backend/src/api/system_ssh.rs:2204`
- **Трассировка и первопричина:** Падающий baseline-тест `regression_ping_servers_skips_ignored_canary_and_pools_network` (`src/api/servers/mod.rs:1688:9`, `left: Some(-1), right: Some(85)`) берёт `PROXIES_CACHE_TEST_LOCK` (L1584), кладёт мок-данные в глобальный `PROXIES_CACHE` (L1645) и поднимает локальный TCP-мок (L1608-1643), который отвечает **404** на `GET /proxies` (L1633). Внутри `execute_ping_servers` (L614) сначала вызывается `mihomo::get_servers` (читает кэш -> `["PROXY", "Fastest", "node-ok"]`), а затем на L632 — `mihomo::ping_all_url`, который снова вызывает `get_proxies` (`mihomo.rs:2977`). Параллельные `#[tokio::test]` (`tests.rs:2606, 2746, 2765`, `tests.rs:2375`, `tests.rs:4164`, `system_ssh.rs:2204`) вызывают `invalidate_proxies_cache()` / `mihomo::reload_config()` **без захвата `PROXIES_CACHE_TEST_LOCK`**. Если кэш сброшен между L614 и `mihomo.rs:2977`, `get_proxies` идёт на мок, получает 404 -> `proxies_map = None` -> `is_group` становится `false` (`mihomo.rs:2992`) -> `"PROXY"` попадает в `leaf_ids`, получает 404 на `/proxies/PROXY/delay` -> `-1`, тогда как `node-ok` всё ещё даёт `85`.
- **Сценарий воспроизведения (Repro):** `cargo test --lib` в параллельном режиме (воспроизводится стабильно и с `--features lite`).
- **Последствия:** Стабильно падающий baseline CI/test suite, маскирующий реальные регрессии.
- **Целевое исправление:** (1) Защитить `PROXIES_CACHE_TEST_LOCK` все тесты, трогающие `PROXIES_CACHE` / `reload_config` / `get_proxies` (`tests.rs:2375, 2603, 4164`, `system_ssh.rs:2204`). (2) В мок-сервере `servers/mod.rs:1620-1634` также отдавать валидный JSON на `GET /proxies` и `GET /providers/proxies` вместо 404.
- **План теста:** Прогнать `cargo test --lib -- --test-threads=16` 10 раз подряд (default и `--features lite`) — 0 падений.
- **Статус:** FIXED + TESTED (Wave 1, `@gatekeeper` #91/#128 — `api::servers::tests::regression_ping_servers_skips_ignored_canary_and_pools_network`)

#### [BUG-162] (BE-API-011) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `backend/src/auth.rs:81-145 (persist_revoked_tokens_to, revoke_token_async)`
- **Трассировка и первопричина:** `persist_revoked_tokens_to` пишет в статический временный файл `path.with_extension("tmp")` из `spawn_blocking` без сериализации записей. При двух параллельных `logout` два потока одновременно пишут и переименовывают один и тот же `revoked_tokens.tmp`, а более старый снимок может перезаписать более новый.
- **Сценарий воспроизведения (Repro):** Два параллельных `POST /api/auth/logout` с разных сессий.
- **Последствия:** Ошибка `ENOENT` при `rename` или потеря отзыва токена после рестарта панели.
- **Целевое исправление:** Сериализовать запись на диск через `tokio::sync::Mutex` (или глобальный файл-мьютекс), использовать уникальное имя `.tmp.<pid>.<counter>` и снимать актуальный снимок `REVOKED_TOKENS` внутри критической секции.
- **План теста:** Конкурентный тест с 10 параллельными `revoke_token_async` -> на диске сохранены все 10 токенов без ошибок.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_162_concurrent_revoke_token_async_persists_all`)

#### [BUG-163] (BE-API-012) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `backend/src/api/fleet.rs:19-27 (try_acquire_manual_check_slot)`
- **Трассировка и первопричина:** Проверка и обновление `LAST_MANUAL_CHECK_EPOCH` сделаны неатомарно (`load`, затем `store`), а не через `compare_exchange`.
- **Сценарий воспроизведения (Repro):** Два одновременных `POST /api/fleet/check` при истёкшем cooldown.
- **Последствия:** TOCTOU-гонка позволяет обойти 60-секундный rate limit и запустить параллельные проверки флота.
- **Целевое исправление:** Заменить `load`+`store` на цикл `compare_exchange(prev, now, Ordering::SeqCst, Ordering::SeqCst)`.
- **План теста:** Тест с `std::thread::scope` / `tokio::join!` из 8 потоков: слот получает ровно 1 вызов.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_163_manual_check_slot_atomic_under_contention`)

#### [BUG-164] (BE-API-013) — P2 | Concurrency / ErrorHandling
- **Severity:** P2
- **Категория:** Concurrency / ErrorHandling
- **Локация:** `backend/src/api/routing/devices.rs:178-188 (set_ignore), 303-367 (set_device_routing), 489-573 (apply_routing)`, `backend/src/api/routing/whitelist.rs:93-136 (toggle_whitelist_exclude), 161-225 (toggle_whitelist_device), 395-536 (save_whitelist), 703-764 (set_whitelist_strategy)`
- **Трассировка и первопричина:** (1) `ConfigTx` (удерживающий `config_lock` и `routing_lock`) не сбрасывается (`drop(tx)`) после `commit_and_reload()`/`commit()` и остаётся захваченным на время `tokio::time::sleep(800ms)` и серии HTTP-вызовов к Mihomo (`force_update_all_providers`, `switch_group_scoped`, `switch_selector`, `sync_whitelist_runtime_after_commit`, `sync_full_tunnel_modes`). (2) В `set_ignore` (`devices.rs:182-187`) при ошибке `commit_and_reload` (которая уже **откатила** изменения!) хендлер возвращает `api_ok` с вводящим в заблуждение `"warning"`, утверждающим, что список игнорируемых серверов сохранён.
- **Сценарий воспроизведения (Repro):** Вызвать `save_whitelist` при медленном Mihomo -> все операции конфига/маршрутизации блокируются на секунды; вызвать `set_ignore` при недоступном Mihomo -> HTTP 200 `success: true`, но на диске изменений нет.
- **Последствия:** Лишняя контенция локов, деградация отзывчивости UI; в `set_ignore` — ложный успех при откате.
- **Целевое исправление:** Явно закрывать scope `ConfigTx` до сетевых вызовов/sleep; в `set_ignore` при ошибке `commit_and_reload` возвращать `api_err`.
- **План теста:** Тест `set_ignore` при недоступном Mihomo (`port = 1`) -> `success: false` и конфиг не изменён.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_164_set_device_routing_drops_tx_before_network_calls; regression_atomicity_10_set_ignore_returns_error_when_reload_rolls_back`)

#### [BUG-165] (BE-API-016) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `backend/src/api/backups.rs:256-300, 944-962 (restore_backup, restore_backup_direct)`
- **Трассировка и первопричина:** Снимок текущего `cfg` читается и передаётся в `preserve_sealed_fields` + `validate_and_sanitize_config` **до** вызова `ConfigTx::begin(&state)`. Если `state.config` (например, `fleet.sealed`, `auth`, пароли) изменился между чтением и захватом `config_lock`, `restore_backup` перезапишет новые защищённые поля устаревшим снимком.
- **Сценарий воспроизведения (Repro):** Параллельно с `POST /api/backups/restore` сменить пароль панели (`auth`) или `fleet.sealed`.
- **Последствия:** TOCTOU-гонка, откат свежих security/sealed полей.
- **Целевое исправление:** Выполнять `preserve_sealed_fields(tx.config(), ...)` строго после `ConfigTx::begin(&state)` на актуальном `tx.config()`.
- **План теста:** Проверка порядка операций: `ConfigTx::begin` предшествует чтению `current` для `preserve_sealed_fields`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_165_preserve_sealed_fields_runs_after_config_tx_begin`)

#### [BUG-166] (BE-API-023) — P2 | Concurrency / Perf
- **Severity:** P2
- **Категория:** Concurrency / Perf
- **Локация:** `backend/src/bot.rs:207-213 (run_bot_loop)`
- **Трассировка и первопричина:** `handle_update` ожидается синхронно (`.await`) прямо внутри цикла long-polling. Долгие команды (`/speedtest`, `/ping`) полностью блокируют обработку всех последующих апдейтов, включая критическую команду `/emergency`.
- **Сценарий воспроизведения (Repro):** Запустить `/speedtest` в боте и сразу отправить `/emergency` или `/status`.
- **Последствия:** Бот «замирает» на 15–60 секунд, аварийная команда недоступна.
- **Целевое исправление:** Выполнять `handle_update` в `tokio::spawn` с ограничением конкурентности (например, `Semaphore::new(4)`).
- **План теста:** Тест: медленный обработчик не блокирует параллельную обработку второго апдейта.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_166_bot_update_loop_spawns_updates_concurrently`)

#### [BUG-167] (BE-API-026) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `backend/src/main.rs:447-465, 626-672, 718-810, 813-950, 994-1008 (main)`
- **Трассировка и первопричина:** (1) Стартовые фоновые задачи (`wait_for_router_ready`, `mihomo_autostart`, `zapret_sync`, `gaming_sync`, `adguard_sync`, `wl_sync`, `sync_state`) не слушают `shutdown::global().cancelled()` — при остановке демона в первые 10 секунд задачи продолжают мутировать iptables/файлы в фоне. (2) `adguard_sync` (4s), `gaming_sync` (7s) и `wl_sync` (8s) читают `config.yaml` и вызывают `sync_full_tunnel_modes` конкурентно без захвата `state.routing_lock`.
- **Сценарий воспроизведения (Repro):** Перезапустить сервис `xkeen-route` во время стартового окна (0–8 с) или при активных Gaming + AdGuard + Whitelist.
- **Последствия:** Гонка на iptables (`XKEEN_GAMING` / `XKEEN_BS`) при старте и некорректный graceful shutdown.
- **Целевое исправление:** Оборачивать стартовые `sleep` и шаги в `tokio::select! { _ = shutdown::global().cancelled() => return, ... }`; сериализовать стартовую синхронизацию туннелей/iptables в одну последовательную задачу под `state.routing_lock`.
- **План теста:** Тест отмены `shutdown::global()` до истечения таймера -> задача завершается мгновенно без вызова sync.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_167_startup_sleep_exits_immediately_on_shutdown`)

#### [BUG-168] (BE-API-030) — P2 | Concurrency / ErrorHandling
- **Severity:** P2
- **Категория:** Concurrency / ErrorHandling
- **Локация:** `backend/src/api/servers/mod.rs:1285-1308 (speedtest_server, speedtest_server_by_id)`, `backend/src/api/system_ssh.rs:1813-1891 (get_diagnostics_health)`
- **Трассировка и первопричина:** (1) `speedtest_server` и `speedtest_server_by_id` используют блокирующий `state.speedtest_lock.lock().await` (в отличие от `bot.rs:1007`, где используется `try_lock()`), ставя повторные HTTP-запросы в неограниченную очередь. (2) `get_diagnostics_health` выполняет 5 проверок последовательно без `timeout` на `tokio::net::lookup_host("google.com:80")` и `Command::new("df")`.
- **Сценарий воспроизведения (Repro):** Отправить 3 параллельных `POST /api/servers/speedtest` -> 2-й и 3-й висят по 30–60 с вместо немедленного 429/409.
- **Последствия:** Исчерпание HTTP-соединений/зависание UI при повторных кликах на speedtest или проблемах DNS в `get_diagnostics_health`.
- **Целевое исправление:** Использовать `state.speedtest_lock.try_lock()` с возвратом 409 Conflict/понятной ошибки «Замер скорости уже выполняется»; в `get_diagnostics_health` обернуть `lookup_host` и `df` в `tokio::time::timeout(3s)` + `kill_on_drop(true)`.
- **План теста:** Тест параллельного вызова `speedtest_server` -> второй возвращает ошибку сразу (<100 мс).
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_168_speedtest_second_call_fails_fast; regression_bug_168_diagnostics_health_uses_timeouts_and_kill_on_drop`)

#### [BUG-169] (BE-CORE-041) — P2 | Concurrency / ErrorHandling
- **Severity:** P2
- **Категория:** Concurrency / ErrorHandling
- **Локация:** `backend/src/failover/quarantine.rs:152-167, 215, 239, 269, 297, 324, 333` (`spawn_quarantine_save`), `44-49, 318-334, 366` (`current_unix_timestamp`, `clear_quarantine`, `clear_all_quarantine`)
- **Трассировка и первопричина:** (1) `QUARANTINE_SAVE_SEQ.fetch_add(1)` выполняется ПОСЛЕ отпускания `SERVER_QUARANTINE.lock()` -> гонка с перезаписью диска устаревшим снапшотом. (2) `clear_quarantine` / `clear_all_quarantine` всегда пишут на диск, даже если ничего не удалено (износ flash). (3) Карантин зависит от `SystemTime`: до NTP-синхронизации (`1970`) старые записи 2026 года блокируют узлы на ~56 лет.
- **Сценарий воспроизведения (Repro):** Конкурентный `add_quarantine` + `clear_quarantine`; холодный старт роутера без NTP.
- **Последствия:** Потеря мутаций карантина, износ flash, 56-летний карантин до NTP.
- **Целевое исправление:** Инкрементировать `QUARANTINE_SAVE_SEQ` под `SERVER_QUARANTINE.lock()`; писать только при реальном изменении; при `now < 1_700_000_000` или `quarantined_at > now + 300` ограничивать `remaining_secs <= duration_secs`.
- **План теста:** Тесты `spawn_quarantine_save_with_seq`, no-op `clear_quarantine`, и `now < quarantined_at`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_169_clock_skew_caps_remaining_to_duration; regression_bug_169_noop_clear_does_not_bump_save_seq`)

#### [BUG-170] (BE-CORE-045) — P2 | Concurrency / Logic
- **Severity:** P2
- **Категория:** Concurrency / Logic
- **Локация:** `backend/src/rci.rs:148-237` (`ensure_auth`, `ensure_auth_locked`, `reauth`), `924-961` (`auto_register_new_hosts_to_xkeen`)
- **Трассировка и первопричина:** (1) При устаревшем `rci_token` и успешном `challenge_auth` быстрый путь в `ensure_auth` никогда не срабатывает, и каждый RCI-запрос захватывает `AUTH_LOCK` и делает 2 лишних HTTP-запроса `/rci/show/version`. (2) `reauth` сбрасывает сессию без generation-счётчика (гонка параллельных 401). (3) `HOME_POLICY_SYNCED.store(true)` (L960) выполняется даже при `Err` обоих `rci_post`.
- **Сценарий воспроизведения (Repro):** Невалидный `rci.token` + валидный `rci.password`; временный 500 от RCI на старте.
- **Последствия:** Сериализация и замедление всех RCI-запросов; новые устройства не получают политику `xkeen` до перезапуска.
- **Целевое исправление:** В `ensure_auth` доверять `AUTHED` при протухшем токене; добавить epoch в `reauth`; ставить `HOME_POLICY_SYNCED = true` только при `Ok`.
- **План теста:** Mock RCI тесты на повторный `ensure_auth`, параллельные 401 и ошибку `auto_register_new_hosts_to_xkeen`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_170_ensure_auth_fast_path_and_home_policy_retry`)

#### [BUG-171] (BE-CORE-046) — P2 | Concurrency / Resource/Perf
- **Severity:** P2
- **Категория:** Concurrency / Resource/Perf
- **Локация:** `backend/src/direct_traffic.rs:46-91, 143-179, 209-238` (`init_direct_iptables`, `read_direct_bytes`, `ensure_forward_jump_active`)
- **Трассировка и первопричина:** `init_direct_iptables` и `read_direct_bytes` запускаются параллельно без мьютекса -> дублирование правил в `XKEEN_DIRECT`; `read_direct_bytes` форкает `iptables -C FORWARD` каждую 1 с (120 форков/мин).
- **Сценарий воспроизведения (Repro):** Старт `traffic::spawn` на роутере.
- **Последствия:** Дублирование счётчиков трафика и постоянная нагрузка на CPU.
- **Целевое исправление:** Добавить `DIRECT_IPTABLES_LOCK` и троттлинг `ensure_forward_jump_active` (раз в 15–30 с).
- **План теста:** Тест сериализации и троттлинга `ensure_forward_jump_active`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_171_throttle_due_limits_forward_jump_checks; regression_bug_171_direct_iptables_lock_serializes`)

#### [BUG-172] (BE-SUB-046) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `backend/src/multiwan/mod.rs:433-435` (`shutdown`), `520-759` (`reconcile_inner`), `924-957` (`extract_proxy_servers_from_yaml`)
- **Трассировка и первопричина:** (1) `shutdown()` вызывает `teardown_routing()` без `reconcile_lock` и без сброса `rt.last_plan` (гонка с `reconcile_inner`). (2) `reconcile_inner` держит `self.runtime.lock()` поверх 4 асинхронных подпроцессов `probe_*`/`detect_main_default_iface`. (3) `extract_proxy_servers_from_yaml:943` на `- { name: "My server: DE", server: 1.2.3.4 }` извлекает `"DE"` и теряет `1.2.3.4`.
- **Сценарий воспроизведения (Repro):** `extract_proxy_servers_from_yaml` на имени с подстрокой `server:`.
- **Последствия:** Гонка при выключении; пропуск IP прокси-серверов из `SINGLE_IP_SET`.
- **Целевое исправление:** Брать `reconcile_lock` в `shutdown()`; выполнять `probe_*` до `runtime.lock()`; структурно парсить ключ `server:`.
- **План теста:** Юнит-тест `extract_proxy_servers_from_yaml` на `name: "My server: DE", server: 95.164.10.20`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_172_extract_servers_ignores_server_substring_in_name; regression_bug_172_shutdown_takes_reconcile_lock_and_clears_plan`)

#### [BUG-173] (BE-SUB-059) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `backend/src/vkturn/health.rs:1624-1650` (`notify_user`), `tests.rs:1547-1561`
- **Трассировка и первопричина:** `notify_user` вызывает `spawn_vkturn_notification_task(10s, ...)` и тут же делает `.await` на `JoinHandle` (`L1649`), блокируя `supervise()` до 10 с без реакции на `stop_rx`.
- **Сценарий воспроизведения (Repro):** Уведомление при недоступном Telegram под БС.
- **Последствия:** Задержка `stop()`/`restart()` до 10 с.
- **Целевое исправление:** Убрать `.await` (fire-and-forget с внутренним 10с таймаутом).
- **План теста:** Тест `notify_user` с чёрной дырой Telegram -> возврат <50 мс.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_173_notify_user_does_not_await_notification_task`)

#### [BUG-174] (FE-APP-006) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `frontend/src/App.tsx:L293-L336 (App / refresh)`
- **Трассировка и первопричина:** (1) `refresh()` вызывает `apiGet<StatusInfo>('status')` без `AbortController` и без проверки `mounted`, обновляя state после размонтирования. (2) `useEffect` на `L331-L336` зависит от `status?.refresh_interval_sec`: при монтировании (`undefined`) вызывается `refresh()`, после первого ответа `refresh_interval_sec` меняется на число (напр. `5`), что немедленно перезапускает эффект и шлёт повторный `GET /api/status`. (3) `Math.max(3, status?.refresh_interval_sec ?? 3)` при `NaN` даёт `NaN`, и `setInterval(..., NaN)` начинает опрос каждые ~4 мс.
- **Сценарий воспроизведения (Repro):** (a) Смонтировать `App` с `refresh_interval_sec: 5` — в сети сразу 2 запроса `/api/status`. (b) Передать `refresh_interval_sec: NaN` — бесконечный шторм запросов.
- **Последствия:** Лишняя нагрузка на слабый CPU роутера при загрузке, утечка обновления state при unmount и потенциальный DoS роутера при невалидном интервале.
- **Целевое исправление:** Хранить `mountedRef`/отменять запрос через `AbortController` при unmount, нормализовать интервал через `const rawSec = Number(status?.refresh_interval_sec); const intervalSec = Number.isFinite(rawSec) ? Math.max(3, rawSec) : 3`, и разделить первичный `refresh()` (1 раз на mount) от эффекта таймера `setInterval`.
- **План теста:** Тест в `App.test.tsx` с `vi.useFakeTimers()`: проверка ровно 1 вызова `/api/status` на mount при `refresh_interval_sec: 5`, и безопасного фолбэка на 3000 мс при `NaN`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-142, BUG-174 & BUG-193: App survives SecurityError in localStorage, ignores Ctrl+Shift+R, polls once on mount with safe NaN interval`)

#### [BUG-175] (FE-APP-009) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `frontend/src/hooks/useUpdateCheck.ts:L43-L148 (useUpdateCheck / fetchUpdateCheck / switchUpdateChannel / stopPollingIfEmpty)`
- **Трассировка и первопричина:** (1) `useUpdateCheck` (`L135-L148`) инициализирует state значением `globalState`, но при подписке в `useEffect` не синхронизирует `setState(globalState)` (при изменении между рендером и эффектом возникает stale state). (2) `stopPollingIfEmpty` (`L127-L132`) очищает `pollTimer`, но не вызывает `activeController?.abort()`, оставляя in-flight запрос. (3) `switchUpdateChannel` (`L115-L118`) не сериализует и не отменяет параллельные `apiPost('update/channel')`, поэтому два быстрых клика (`beta` -> `stable`) могут прийти на бэкенд в обратном порядке. (4) `catch {}` (`L99-L103`) молча глотает сетевую ошибку без записи `error` в `updateInfo`.
- **Сценарий воспроизведения (Repro):** Быстро переключить канал `beta` -> `stable` при медленном ответе сети; либо нажать ручное обновление (`force: true`) при офлайн-роутере — спиннер пропадает без какого-либо сообщения об ошибке.
- **Последствия:** Рассинхрон выбранного канала обновлений с бэкендом, скрытые сетевые ошибки при ручной проверке обновлений и незакрытые запросы после размонтирования.
- **Целевое исправление:** Использовать `useSyncExternalStore` (как в `dirtyGuard.ts`), в `stopPollingIfEmpty` отменять `activeController`, сериализовать/отменять `switchUpdateChannel` через `AbortController`/request-id, и сохранять текст ошибки в `globalState.updateInfo.error` при `force: true`.
- **План теста:** Юнит-тест хука `useUpdateCheck`: проверка синхронизации state, отмены запроса при unmount последнего подписчика, и отображения `error` при отказе `apiGet` с `force: true`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-175: useUpdateCheck aborts in-flight fetch on unmount of last subscriber`)

#### [BUG-176] (FE-OPS-013) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/OutboundGeneratorModal.tsx:L26-L32 (useEffect Escape)`
- **Трассировка и первопричина:** `useEffect` вешает `window.addEventListener('keydown', onKeyDown)` **безусловно**, игнорируя `isOpen` и `importing`. Если компонент смонтирован с `isOpen={false}`, нажатие `Escape` на любой странице вызывает `onClose()`; если `importing === true`, `Escape` закрывает модалку посреди запроса. Кроме того, на L77-107 если пользователь вставил одновременно `csqtt://` и `vless://` ссылки, импортируется только первая `csqtt://` ссылка, а остальные `csqtt://` и все `vless://` молча игнорируются (хотя кнопка показывает `Импортировать (${totalFound})`).
- **Сценарий воспроизведения (Repro):** Вставить 2 ссылки (`csqtt://...` и `vless://...`), кнопка покажет `Импортировать (2)`, но импортируется только 1. Смонтировать с `isOpen={false}` и нажать Escape -> вызывается `onClose`.
- **Последствия:** Потеря части вставленных пользователем ссылок и лишний глобальный keydown-listener.
- **Целевое исправление:** Добавить `if (!isOpen) return` и `if (e.key === 'Escape' && !importing)` в `useEffect`; при наличии нескольких `csqtt://` или смеси с `parsedNodes` явно предупреждать пользователя или импортировать оба типа.
- **План теста:** Тест `OutboundGeneratorModal`: при `isOpen={false}` Escape не вызывает `onClose`; при `importing={true}` Escape заблокирован.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-176: OutboundGeneratorModal does not attach Escape listener when isOpen=false`)

#### [BUG-177] (FE-OPS-014) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/ConfigEditor.tsx:L48-L58, L165-L177, L260-L270, L356-L359`
- **Трассировка и первопричина:** (1) `fetchList` (L48-58) и `loadFile` (L61-95) запускаются даже при `isOpen={false}`, делая лишние API-запросы при скрытой модалке. (2) `setTimeout` в `handleKeyDown` (L165, L174) не очищаются при unmount. (3) На L357 `await copyToClipboard(content)` не проверяет возвращаемый `boolean` и всегда показывает `'Скопировано в буфер обмена'`. (4) При `Escape` (L263) и клике по backdrop (L278) закрытие происходит **без проверки `isDirty`**, молча теряя несохранённые правки конфига (при переключении файла на L305 `window.confirm` есть, а при закрытии модалки — нет).
- **Сценарий воспроизведения (Repro):** Отредактировать `config.yaml` в `ConfigEditor` и нажать `Escape` или кликнуть мимо модалки — правки мгновенно теряются без подтверждения.
- **Последствия:** Потеря ручных правок конфигурации и лишние сетевые запросы при `isOpen={false}`.
- **Целевое исправление:** Добавить `if (!isOpen) return` в эффекты загрузки; добавить `confirmClose()` с проверкой `isDirty`; проверять `ok` от `copyToClipboard`.
- **План теста:** Тест `ConfigEditor`: редактирование + Escape вызывает `window.confirm`; отказ от confirm оставляет модалку открытой.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-177: ConfigEditor skips API fetch when closed and confirms before discarding dirty edits on Escape`)

#### [BUG-178] (FE-OPS-015) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/TaskManager.tsx:L113 (handleKill)` и `frontend/src/components/SelfDiagnosticsCard.tsx:L64 (handleStartMihomo)` и `frontend/src/components/ShareNodeModal.tsx:L76 (handleCopy)` и `frontend/src/components/Antigravity.tsx:L136-L146 (copyToClipboard)`
- **Трассировка и первопричина:** В 4 компонентах используются несохранённые в ref и неочищаемые при unmount `setTimeout(...)` (`TaskManager:L113` 500ms, `SelfDiagnosticsCard:L64` 2000ms, `ShareNodeModal:L76` 2500ms, `Antigravity:L140,143` 2000ms). В `Antigravity.tsx:L137` также игнорируется возвращаемый `boolean` от `doCopy(text)`. В `SelfDiagnosticsCard.tsx:L27-38`, `RulesViewer.tsx:L45-59`, `Diagnostics.tsx:L66-90`, `PoliciesMap.tsx:L45-65` отсутствуют `AbortController`/unmount-проверки после `await apiGet/apiPost`.
- **Сценарий воспроизведения (Repro):** Размонтировать любой из компонентов до завершения таймера/fetch -> обновление состояния размонтированного компонента и React `act(...)` warnings.
- **Последствия:** Утечки таймеров и нестабильные тесты.
- **Целевое исправление:** Хранить таймеры в `useRef` с очисткой в unmount-эффекте; добавить `AbortController`/`mountedRef` в эффекты загрузки; проверять результат `doCopy` в `Antigravity.tsx`.
- **План теста:** Тесты с unmount во время pending fetch/timer -> 0 предупреждений React.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-178: SelfDiagnosticsCard and ShareNodeModal clean up timers/controllers on unmount`)

#### [BUG-179] (FE-OPS-035) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/DeviceScheduleModal.tsx:L172-185, L224-236 (handleToggleSchedule)`
- **Трассировка и первопричина:** Не ставит `saving`, кнопки toggle/delete без `disabled={saving}` -> гонка `expected_revision` (409).
- **Сценарий воспроизведения (Repro):** Быстрый клик toggle + delete
- **Последствия:** Потеря действия/конфликт ревизии
- **Целевое исправление:** `setSaving(true)/finally`, `disabled={saving}`, `isMountedRef`
- **План теста:** Кнопки `disabled` во время pending `POST schedules`
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-179: DeviceScheduleModal disables toggle and delete buttons while saving`)

#### [BUG-180] (FE-OPS-038) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/XboxDns.tsx:L44-58, L88-97, L327`
- **Трассировка и первопричина:** Неочищаемый `setTimeout(..., 2500)` в `copyToClipboard`, хардкод fallback `'188.68.214.130'` при пустом `resolved_ips`, нет `mountedRef`.
- **Сценарий воспроизведения (Repro):** `resolved_ips: []` -> рендерит `'188.68.214.130'`
- **Последствия:** Недостоверный IP и утечка таймера
- **Целевое исправление:** `copyTimerRef` + `'—'` при пустом массиве + `mountedRef`
- **План теста:** Проверка `'—'` и таймера
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-180: XboxDns displays em-dash when resolved_ips is empty instead of hardcoded IP`)

#### [BUG-181] (FE-OPS-039) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/Dashboard.tsx:L193-240, L321-334, L373-394, L989-993`
- **Трассировка и первопричина:** Нет `AbortController` в `loadAuthStatus`/`loadAdguardStatus`/`loadEvents`; stale closure в `handleUnblockDomain`; бейдж `+N` считает по `providers.length - 4` вместо `list.length - 4`.
- **Сценарий воспроизведения (Repro):** 5 провайдеров и 2 в `provider_chain`
- **Последствия:** Неверный счётчик и гонка `domainResult`
- **Целевое исправление:** `AbortController`, функциональный `setDomainResult`, `list.length - 4`
- **План теста:** Корректный `+N` счётчик
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-153 & BUG-181: Dashboard does not show regular VPS quota as BS quota and counts +N from list length`)

#### [BUG-182] (FE-OPS-052) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/servers/FreeSubPoolSubmenu.tsx:L41-62`
- **Трассировка и первопричина:** Интервал 3000ms без `document.hidden`, `inFlight` и `AbortController`.
- **Сценарий воспроизведения (Repro):** Открыть подменю и свернуть вкладку/закрыть
- **Последствия:** Лишние запросы и setState после unmount
- **Целевое исправление:** `AbortController` + `inFlightRef` + `document.hidden`
- **План теста:** Unmount вызывает abort
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-182: FreeSubPoolSubmenu aborts pool fetch on unmount`)

#### [BUG-183] (FE-OPS-053) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `frontend/src/components/Zapret.tsx:L295-350, L666-858`
- **Трассировка и первопричина:** При остановке Zapret фальсифицирует `running: false`, даже если демон остался жив; мутации custom domains затирают `features` без учёта параллельных `pendingKeysRef`.
- **Сценарий воспроизведения (Repro):** Остановить зависший демон или переключить 2 фичи параллельно
- **Последствия:** Ложный статус и откат параллельного тумблера
- **Целевое исправление:** Не фальсифицировать `running: false`; единый `mergeFeaturesWithPending`
- **План теста:** Зависший демон остаётся `running: true` с предупреждением
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-183: Zapret mounts and fetches status without faking running=false`)

#### [BUG-184] (FE-OPS-066) — P2 | Concurrency
- **Severity:** P2
- **Категория:** Concurrency
- **Локация:** `api.test.ts`, `LogsViewer.test.tsx`, `clipboard.test.ts`, `v193_layout_anti_regression.test.tsx`, `VkTurn.test.tsx`, `AdGuard.test.tsx`
- **Трассировка и первопричина:** Утечка `vi.stubGlobal`, `navigator.clipboard`, `HTMLCanvasElement.prototype.getContext`, `vkTurnTiming.installPollMs` и `mockRejectedValueOnce` между тестами.
- **Сценарий воспроизведения (Repro):** См. трассировку и локацию выше.
- **Последствия:** См. трассировку и категорию дефекта.
- **Целевое исправление:** `vi.unstubAllGlobals()` + восстановление дескрипторов в `afterEach`, `mockReset()` в `AdGuard.test.tsx`
- **План теста:** Добавить регрессионный тест на указанный сценарий.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ops_regressions.test.ts :: BUG-184: global afterEach restores stubbed globals, clipboard and canvas getContext`)

#### [BUG-185] (FE-OPS-068) — P2 | Concurrency / DeadCode
- **Severity:** P2
- **Категория:** Concurrency / DeadCode
- **Локация:** (1) `frontend/vite.config.ts:L27-29` не имеет `test.setupFiles` -> 13 тест-файлов вызывают `act(...)` без `IS_REACT_ACT_ENVIRONMENT = true` (React 18 warnings). (2) `frontend/src/utils/geo.test.ts`
- **Трассировка и первопричина:** мёртвый тест на мёртвый `utils/geo.ts` (`fan-in = 0`, содержит DE/GB/Германия). (3) Реальные `setTimeout(..., 500/50/10)` в `Settings.test.tsx:L82`, `Header.test.tsx`, `ModalsHookOrder.test.tsx`.
- **Сценарий воспроизведения (Repro):** См. трассировку и локацию выше.
- **Последствия:** См. трассировку и категорию дефекта.
- **Целевое исправление:** Добавить `frontend/src/test/setup.ts` в `vite.config.ts`, удалить `geo.test.ts` + `geo.ts`, заменить реальные `setTimeout` на fake timers/microtasks
- **План теста:** Добавить регрессионный тест на указанный сценарий.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ops_regressions.test.ts :: BUG-185: vite test config registers the shared setup file; dead utils/geo.ts removed; no real-timer sleeps`)

#### [BUG-186] (BE-API-017) — P2 | ErrorHandling
- **Severity:** P2
- **Категория:** ErrorHandling
- **Локация:** `backend/src/api/dns_adguard.rs:539-625 (adguard_set_protection)`
- **Трассировка и первопричина:** Хендлер применяет `adguard::set_protection` и меняет правила iptables **до** `ConfigTx::begin`, но при ошибке `ConfigTx::begin`, `tx.set_yaml` или `tx.commit_and_reload` не откатывает ни состояние AdGuard Home, ни iptables.
- **Сценарий воспроизведения (Repro):** Вызвать `POST /api/adguard/protection` при недоступном Mihomo (reload падает).
- **Последствия:** Split-brain: AdGuard и iptables переключены, а `config.json` и `config.yaml` остались в старом состоянии.
- **Целевое исправление:** При ошибке транзакции компенсировать состояние (`adguard::set_protection` назад + `resync_full_tunnel_from_disk`), либо выполнять `ConfigTx` первым и при ошибке внешнего применения откатывать конфиг.
- **План теста:** Тест `adguard_set_protection` с упавшим reload -> состояние AdGuard возвращено в исходное.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_186_adguard_set_protection_rollback_resyncs_tunnels`)

#### [BUG-187] (BE-API-025) — P2 | ErrorHandling / Resource/Perf
- **Severity:** P2
- **Категория:** ErrorHandling / Resource/Perf
- **Локация:** `backend/src/api/status.rs:281-444 (get_system_diagnostics), 647-697 (mihomo_logs_tail)`
- **Трассировка и первопричина:** (1) `get_system_diagnostics` последовательно вызывает `mihomo::get_version`, `adguard::get_status`, `adguard::get_health`, `spawn_blocking`, `rci::get_system`, `rci::get_policies/get_devices` без таймаутов на пробах AdGuard/Mihomo (суммарное зависание до ~60 с). (2) `mihomo_logs_tail` (L647-697): делает `f.read_to_end(&mut buf)` без верхнего лимита, если файл растёт после `metadata()`, а в fallback вызывает `GET {mihomo_url}/logs?level=info` (бесконечный streaming-эндпоинт Mihomo) через `resp.text().await` с таймаутом 2 с — запрос **гарантированно** всегда падает по таймауту и возвращает `""` после 2-секундной задержки.
- **Сценарий воспроизведения (Repro):** Вызвать `/api/mihomo/logs` без файла логов на диске -> 2 секунды ожидания и пустой ответ.
- **Последствия:** Бесполезная 2-секундная задержка на каждом запросе логов; потенциальное зависание `/api/system/diagnostics`.
- **Целевое исправление:** В `get_system_diagnostics` выполнять независимые пробы через `tokio::join!` с `timeout(3s)`. В `mihomo_logs_tail` ограничить чтение файла через `Read::take(MAX_TAIL_BYTES)` и читать поток `/logs` чанками через `bytes_stream()` с дедлайном, а не `resp.text().await`.
- **План теста:** Тест `mihomo_logs_tail` против мок-стрима, отдающего строки и не закрывающего соединение -> возвращает собранные строки без пустого fallback.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_187_mihomo_logs_stream_returns_collected_chunks_from_open_stream`)

#### [BUG-188] (BE-CORE-047) — P2 | ErrorHandling
- **Severity:** P2
- **Категория:** ErrorHandling
- **Локация:** `backend/src/ru_cloud.rs:742-800` (`fetch_to_file`, `stream_response_to_file`)
- **Трассировка и первопричина:** `stream_response_to_file` обрезает `dest` напрямую (`File::create(dest)`), а при ошибке `fetch_to_file` удаляет `dest` (L782) -> при обрыве или неверном SHA-256 уничтожается существующий рабочий файл.
- **Сценарий воспроизведения (Repro):** Вызвать `fetch_to_file` на существующий файл с битым SHA-256.
- **Последствия:** Потеря рабочего файла/бинарника при неудачном обновлении.
- **Целевое исправление:** Писать во временный `.tmp` файл, проверять размер/SHA-256/`sync_all`, затем `rename`.
- **План теста:** Тест `fetch_to_file` с существующим `dest` и ошибкой SHA-256 -> `dest` не изменён.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_188_tmp_download_path_is_sibling_with_tmp_suffix; regression_bug_188_failed_download_keeps_existing_dest`)

#### [BUG-189] (BE-SUB-010) — P2 | ErrorHandling / Resource/Perf
- **Severity:** P2
- **Категория:** ErrorHandling / Resource/Perf
- **Локация:** `backend/src/fleet/mod.rs:77-83` (`load_state`), `backend/src/fleet/mod.rs:106-124` (`save_state_if_changed`), `backend/src/fleet/ota.rs:244-278` (`process_manifest_binaries`)
- **Трассировка и первопричина:** (1) `load_state` (`L79-82`) при повреждении `fleet_state.json` (ошибка парсинга JSON) молча возвращает `FleetState::default()` (`last_version = 0, bad_versions = []`) без лога — это сбрасывает replay-защиту и `bad_versions`. (2) `save_state_if_changed` (`L106-119`) не делает `fsync` родительского каталога после `rename` и не использует `O_NOFOLLOW`. (3) В `ota.rs:249` для `xkeen_route` используется `is_newer(&entry.version, crate::VERSION)`, поэтому **невозможно выполнить экстренный откат/downgrade** через Fleet OTA, а для `csqtt_client` (`L190-194`) сравнение идёт только по `applied_binaries["csqtt_client"].sha256` без сверки с фактическим файлом на диске (если файл ядра удалили или переустановили, Fleet OTA считает его уже установленным).
- **Сценарий воспроизведения (Repro):** Повредить `fleet_state.json` -> `last_version` молча падает в `0`; удалить `/opt/sbin/csqtt-client` при наличии записи в `applied_binaries` -> Fleet OTA не переустановит его.
- **Последствия:** Тихий сброс replay-защиты при коррупции состояния; неспособность самовосстановить удалённый `csqtt-client`.
- **Целевое исправление:** Логировать ошибку парсинга `fleet_state.json` (`log_e!`) и сохранять `.corrupt` копию; для `csqtt_client` сверять `entry.sha256` также с фактическим бинарником на диске (`core_sha256_matches_expected_async`).
- **План теста:** Тест `load_state` на битом JSON и тест `process_manifest_binaries` при отсутствующем файле ядра.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_189_load_state_corrupt_json_preserves_backup; regression_bug_189_csqtt_ota_reinstalls_when_binary_missing_or_tampered`)

#### [BUG-190] (BE-SUB-021) — P2 | ErrorHandling / Resource/Perf
- **Severity:** P2
- **Категория:** ErrorHandling / Resource/Perf
- **Локация:** `backend/src/free_sub/mod.rs:671-752` (`extract_zip_entry`)
- **Трассировка и первопричина:** Непроверенное сложение `local_off + 30` и `local_off + 30 + l_name_len + l_extra_len` в самописном ZIP-парсере для `.docx`. На 32-битных роутерах (MIPS/MIPSEL/ARMv7, `usize == u32`) `local_off >= u32::MAX - 29` вызывает integer overflow.
- **Сценарий воспроизведения (Repro):** ZIP Central Directory с `local_off = 0xFFFF_FFE8` на 32-битном таргете.
- **Последствия:** Паника (DoS) или wrap-around границ буфера.
- **Целевое исправление:** Заменить все вычисления смещений на `checked_add`.
- **План теста:** Unit-тест с подделанным ZIP (`local_off = u32::MAX - 10`) -> `Err(...)` без паники.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_190_extract_zip_entry_handles_u32_max_local_off_without_panic`)

#### [BUG-191] (BE-SUB-022) — P2 | ErrorHandling / Resource/Perf
- **Severity:** P2
- **Категория:** ErrorHandling / Resource/Perf
- **Локация:** `backend/src/free_sub/mod.rs:1235-1277` (`ensure_probe_symlink_or_file`), `4055-4063` (`enable_both_free_subs`)
- **Трассировка и первопричина:** `enable_both_free_subs` пишет `__free_sub_probe.yaml` напрямую на флэш в обход `ensure_probe_symlink_or_file`; сама `ensure_probe_symlink_or_file` использует неатомарный `tokio::fs::write` и проглатывает ошибки `remove_file`/`symlink`, из-за чего Mihomo может читать старую заглушку при сбое симлинка.
- **Сценарий воспроизведения (Repro):** Вызов `enable_both_free_subs` в `flash_safe` или ошибка создания симлинка.
- **Последствия:** Износ флэша + тихий отказ L7-валидации.
- **Целевое исправление:** Вызывать `ensure_probe_symlink_or_file` в `enable_both_free_subs`, возвращать `Result<PathBuf, String>` с фактическим путём и атомарной записью.
- **План теста:** Тест `ensure_probe_symlink_or_file` при ошибке симлинка.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `regression_bug_191_ensure_probe_symlink_or_file_atomic_and_fallback`)

#### [BUG-192] (FE-APP-005) — P2 | ErrorHandling
- **Severity:** P2
- **Категория:** ErrorHandling
- **Локация:** `frontend/src/api.ts:L21-L66 (validateEndpointData)`
- **Трассировка и первопричина:** На `L26-L28` стоит ранний возврат `if (data === null) { return }` до всех проверок критических эндпоинтов (`config-files/read`, `servers`, `diagnostics/health`, `rules`, `antigravity/status`, `status`, `routing`, `zapret/status`, `adguard/status`).
- **Сценарий воспроизведения (Repro):** Бэкенд возвращает `200 OK` с `{"success": true, "data": null}` на `/api/status` или `/api/rules`. `validateEndpointData` не бросает ошибку, `apiFetch` возвращает `null as T`, вызывающий компонент падает при чтении полей.
- **Последствия:** Обход защиты UI-08; неперехваченный `TypeError` в UI вместо контролируемого сообщения об ошибке API.
- **Целевое исправление:** Пропускать `data === null` только для некритических эндпоинтов (после `if/else if` веток критических маршрутов), а для перечисленных критических эндпоинтов считать `null` нарушением контракта и выбрасывать ошибку.
- **План теста:** Добавить тест в `api.test.ts`, проверяющий, что `validateEndpointData('status', null)` и `validateEndpointData('servers', null)` выбрасывают `Error`, а `validateEndpointData('other/endpoint', null)` допускает `null`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-192: validateEndpointData rejects null for critical endpoints and allows null for non-critical`)

#### [BUG-193] (FE-APP-007) — P2 | ErrorHandling
- **Severity:** P2
- **Категория:** ErrorHandling
- **Локация:** `frontend/src/App.tsx:L183-L185,L215-L218,L545-L592 (App)`
- **Трассировка и первопричина:** (1) `localStorage.getItem('xr_theme')` (`L184`) и `localStorage.setItem('xr_theme', theme)` (`L217`) не обёрнуты в `try/catch`, а значение не валидируется (`as 'dark' | 'light'`). (2) Четыре `React.lazy` модалки (`ConfigEditor`, `UpdateModal`, `MihomoCoreModal`, `ZapretCoreModal` на `L545-L592`) находятся вне `<ErrorBoundary>`.
- **Сценарий воспроизведения (Repro):** (a) Открыть панель с заблокированным `localStorage` (`SecurityError`) — белый экран при старте. (b) Перезагрузить роутер и открыть `UpdateModal` / `ConfigEditor` — ошибка загрузки lazy-чанка роняет всё приложение вместо локального fallback.
- **Последствия:** Полное падение веб-панели (white screen) вместо локальной ошибки модалки или дефолтной темы.
- **Целевое исправление:** Обернуть чтение/запись `localStorage` в `try/catch` с проверкой `saved === 'light' ? 'light' : 'dark'`; обернуть каждую lazy-модалку (или блок модалок) в `<ErrorBoundary>` с кнопкой закрытия/повтора.
- **План теста:** Тест в `App.test.tsx`: мок `localStorage.getItem` с `throw new DOMException('Denied', 'SecurityError')` не роняет рендер; ошибка внутри lazy-модалки изолируется `ErrorBoundary`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-142, BUG-174 & BUG-193: App survives SecurityError in localStorage, ignores Ctrl+Shift+R, polls once on mount with safe NaN interval`)

#### [BUG-194] (FE-OPS-004) — P2 | ErrorHandling
- **Severity:** P2
- **Категория:** ErrorHandling
- **Локация:** `scripts/build-csqtt-core.sh:L15, L38, L70-L72` vs `.github/workflows/csqtt-core.yml:L67`
- **Трассировка и первопричина:** (1) `L15`: `REPO_ROOT="$(cd "$HERE/../.." && pwd)"` поднимается на 2 уровня вверх (родитель репозитория, а не корень репо), поэтому `LOCAL_CSQTTR_CLIENT` ищет соседнюю папку `../csqttr/rust-client` вне репо; если там есть старая/грязная копия, скрипт молча собирает её вместо `CSQTT_REPO`/`CSQTT_REF`. (2) `L38`: `git checkout --force "$CSQTT_REF" || git checkout --force FETCH_HEAD` молча переключается на `FETCH_HEAD` даже при опечатке в `CSQTT_REF`. (3) В режиме `CSQTT_UPSTREAM=focsq` (`L70-L72`) без `LICENSE` файл `LICENSE-*.md` не создаётся, и `csqtt-core.yml:L67` (`ls -la ... LICENSE-*.md`) падает. (4) `RUST_TOOLCHAIN` объявлена на L20, но нигде не используется (мертвая переменная).
- **Сценарий воспроизведения (Repro):** Запустить `CSQTT_REF=nonexistent scripts/build-csqtt-core.sh /tmp/w` при наличии соседнего `../csqttr/rust-client` — `CSQTT_REF` полностью игнорируется.
- **Последствия:** Недетерминированные сборки ядра VK-туннеля.
- **Целевое исправление:** Исправить приоритет: если заданы `CSQTT_REPO`/`CSQTT_REF` явно — использовать их; убрать молчаливый fallback на `FETCH_HEAD`; использовать `$RUST_TOOLCHAIN` или удалить переменную; всегда генерировать `LICENSE-*.md`.
- **План теста:** Dry-run тест `build-csqtt-core.sh` с проверкой обработки `CSQTT_REF` и `CSQTT_SOURCE_DIR`.
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ops_regressions.test.ts :: BUG-194: build-csqtt-core.sh resolves repo root, honours CSQTT_REF, always writes a LICENSE`)

#### [BUG-195] (FE-OPS-033) — P2 | ErrorHandling
- **Severity:** P2
- **Категория:** ErrorHandling
- **Локация:** `frontend/src/components/Gaming.tsx:L487-495 (handleToggleSmartMode)` + `gaming/GamingSmartSection.tsx:L63-67`
- **Трассировка и первопричина:** Оптимистичный `smart_mode` не откатывается в `catch`, чекбокс без `disabled`.
- **Сценарий воспроизведения (Repro):** Reject `gaming/save`
- **Последствия:** Ложный статус умного режима
- **Целевое исправление:** Откат в `catch` + `savingSmart`
- **План теста:** Reject возвращает чекбокс назад
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-157 & BUG-195: Gaming smart_mode reverts on reject`)

#### [BUG-196] (FE-OPS-036) — P2 | ErrorHandling
- **Severity:** P2
- **Категория:** ErrorHandling
- **Локация:** `frontend/src/components/Devices.tsx:L446-450, L1040-1130 (handleBatchPolicyApply)`
- **Трассировка и первопричина:** `applyPolicy` глотает ошибки, сбрасывая `selected` при сбое; 5 кнопок `floating-batch-bar` без `disabled={busy}`.
- **Сценарий воспроизведения (Repro):** Reject `devices/policy` или двойной клик `Zapret ВКЛ`
- **Последствия:** Потеря выделения и дубль запросов
- **Целевое исправление:** Возвращать `boolean` из `applyPolicy`, добавить `disabled={busy}`
- **План теста:** Reject сохраняет `selected`
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-196: Devices keeps selection when batch policy apply fails`)

#### [BUG-197] (FE-OPS-049) — P2 | ErrorHandling
- **Severity:** P2
- **Категория:** ErrorHandling
- **Локация:** `frontend/src/components/vkturn/VkTurnAuthTab.tsx:L253-263`, `VkTurnLogsTab.tsx:L39-44`
- **Трассировка и первопричина:** Прямой `navigator.clipboard?.writeText(...)` без fallback `copyToClipboard` и безусловный тост успеха (на HTTP-панели роутера `navigator.clipboard === undefined`).
- **Сценарий воспроизведения (Repro):** Копирование по HTTP
- **Последствия:** Ложный тост успеха, буфер пуст
- **Целевое исправление:** Использовать `await copyToClipboard(...)` с проверкой `ok`
- **План теста:** `navigator.clipboard = undefined` -> fallback `execCommand('copy')`
- **Статус:** FIXED + TESTED (Wave 2, `@gatekeeper` #159/#174 — `wave2_ui_regressions.test.tsx :: BUG-158 & BUG-197; BUG-159 & BUG-197`)

#### [BUG-198] (BE-CORE-043) — P2 | Resource/Perf / Concurrency / Security
- **Severity:** P2
- **Категория:** Resource/Perf / Concurrency / Security
- **Локация:** `backend/src/failover/probe.rs:194, 253, 376-409, 433-479, 867-878` (`detect_whitelist_servers_and_providers`, `check_domestic_direct_beacons`, `set_detector_state`, `evaluate_and_apply_whitelist_detector`), `backend/src/failover/types.rs:56-98, 166-174` (`perform_canary_download_detailed`, `select_scouting_window`)
- **Трассировка и первопричина:** (1) `probe.rs:194`: `prov_dir.join(format!("{prov_name}.yaml"))` без проверки path traversal. (2) `probe.rs:433-479`: `set_detector_state` делает синхронный `std::fs::write`/`rename` с общим `.tmp.<pid>` прямо в async-потоке. (3) `probe.rs:376-409`: `check_domestic_direct_beacons` пересоздаёт `reqwest::Client`, ждёт маяки последовательно и не `abort()`-ит оставшиеся. (4) `probe.rs:253, 867-878`: несортированный `regular_providers` и устаревшие ID в `bs_priority_chain` забивают лимит 12. (5) `types.rs:83, 167`: `resp.bytes().await` без лимита размера (OOM-риск при кастомном `canary_url`) и `cached_ping` внутри `sort_by_key` (нестабильный `Ord`).
- **Сценарий воспроизведения (Repro):** `prov_name = "../../etc/passwd"`; `canary_url` на 100 МБ файл; параллельные `set_detector_state`.
- **Последствия:** Path traversal; OOM на роутере; блокировка Tokio и гонка `.tmp`; задержка детектора на 2.5 с.
- **Целевое исправление:** Валидировать `prov_name`; использовать `JoinSet` + кэшированный `reqwest::Client`; читать Canary чанками с лимитом `chunk_bytes`; кэшировать пинги до `sort_by_key`; сериализовать запись `detector_state`.
- **План теста:** Unit/async-тесты на path traversal, bounded Canary download, быстрый возврат маяков, и конкурентный `set_detector_state`.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `failover::probe::tests::regression_bug_198_is_safe_provider_name_blocks_traversal; regression_bug_198_beacons_fast_return_and_abort_hanging; regression_bug_198_concurrent_set_detector_state_no_tmp_race; regression_bug_198_canary_download_bounded_no_oom`)

#### [BUG-199] (BE-SUB-024) — P2 | Resource/Perf
- **Severity:** P2
- **Категория:** Resource/Perf
- **Локация:** `backend/src/free_sub/mod.rs:1133-1190` (`run_tcp_prefilter_endpoints_budgeted`)
- **Трассировка и первопричина:** `tokio::time::interval` (`L1152`) использует дефолтный `MissedTickBehavior::Burst`, накапливая тики во время ожидания семафора и выстреливая пачкой SYN без паузы `rate_interval_ms`.
- **Сценарий воспроизведения (Repro):** 16 первых IP таймаутятся 700 мс -> следующие 16 SYN уходят за <1 мс.
- **Последствия:** Всплески SYN-трафика на conntrack/модеме вопреки rate limit.
- **Целевое исправление:** Выставить `ticker.set_missed_tick_behavior(MissedTickBehavior::Delay)`.
- **План теста:** Тест с `tokio::time::pause()` на соблюдение интервала после 700 мс задержки.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `free_sub::tests::regression_bug_199_tcp_rate_limit_ticker_uses_delay_no_burst_after_stall`)

#### [BUG-200] (BE-SUB-036) — P2 | Resource/Perf
- **Severity:** P2
- **Категория:** Resource/Perf
- **Локация:** `backend/src/adguard/mod.rs:22-35, 81, 89` (`build_auth_header`, `agh_base_url`, `agh_request`), `service.rs:505-573, 1136-1138`, `yaml.rs:396-405`
- **Трассировка и первопричина:** (1) `agh_request` читает ответ неограниченным `resp.text().await` (OOM). (2) `build_auth_header` делает `.trim()` на пароле. (3) `agh_base_url` не оборачивает IPv6 в `[...]`. (4) `ADGUARD_INSTALL_RUNNING` не имеет RAII Drop-guard (вечная блокировка при панике). (5) При retry после конфликта порта (`service.rs:1136-1138`) забыты `GOMEMLIMIT`/`GOGC`. (6) `parse_adguard_dns_port_from_yaml` ломается на `port: 5354 # comment`.
- **Сценарий воспроизведения (Repro):** Пароль `" secret "` -> 401; `host = "::1"` -> невалидный URL; `port: 5354 # c` -> `None`.
- **Последствия:** Отказ авторизации/IPv6, залипание флага установки, OOM, неверный порт.
- **Целевое исправление:** Лимит тела 4 МБ в `agh_request`; не триммить пароль; `[...]` для IPv6; RAII-guard; `GOMEMLIMIT`/`GOGC` в `retry_cmd`; обрезать `#...` в YAML.
- **План теста:** Юнит-тесты на `build_auth_header`, `agh_base_url("::1")`, `parse_adguard_dns_port_from_yaml`.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `adguard::tests::regression_bug_200_auth_header_preserves_password_spaces_and_ipv6_base_url_and_yaml_comment; regression_bug_200_agh_request_enforces_4mb_response_limit`)

#### [BUG-201] (BE-SUB-061) — P2 | Resource/Perf
- **Severity:** P2
- **Категория:** Resource/Perf
- **Локация:** `backend/src/vkturn/subscriptions.rs:519, 617, 640-641, 679`, `auth.rs:7, 11, 48, 104-105`, `tunnel.rs:412, 417, 730, 735, 750-755`
- **Трассировка и первопричина:** Нет лимита числа узлов в подписке (>40k узлов в 2 МБ -> раздув `config.json`/OOM); нет лимита `wan_streams`/`dtls_*_workers`; `Regex::new` в горячих функциях вместо `OnceLock<Regex>`.
- **Сценарий воспроизведения (Repro):** Подписка на 10 000 узлов или поток событий с разными ключами.
- **Последствия:** Деградация CPU, исчерпание RAM/NAND.
- **Целевое исправление:** `MAX_SUBSCRIPTION_NODES = 128`, лимиты `wan_streams <= 32` / `dtls_* <= MAX_WORKERS * 2`, `OnceLock<Regex>`.
- **План теста:** Тесты на обрезку/отклонение превышений лимитов.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `vkturn::tests::regression_bug_201_subscription_node_cap_and_runtime_collection_bounds`)

#### [BUG-202] (FE-OPS-016) — P2 | Resource/Perf
- **Severity:** P2
- **Категория:** Resource/Perf
- **Локация:** `frontend/src/components/MultiWanWidget.tsx:L12-L28 (useEffect)`
- **Трассировка и первопричина:** `window.setInterval(load, 4000)` не проверяет `document.hidden` и не имеет `inFlight`-гарда. В фоновой вкладке виджет продолжает опрашивать `/api/multiwan/status` каждые 4 секунды, а на медленном роутере запросы наслаиваются.
- **Сценарий воспроизведения (Repro):** Свернуть вкладку браузера на дашборде — запросы `GET /api/multiwan/status` продолжают идти каждые 4s.
- **Последствия:** Постоянная нагрузка на CPU роутера в фоновых вкладках.
- **Целевое исправление:** Добавить `if (document.hidden || inFlight) return` и `AbortController`.
- **План теста:** Тест `MultiWanWidget.test.tsx` с `document.hidden = true` и `vi.advanceTimersByTime(12000)` -> дополнительных вызовов `apiGet` нет.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `wave4_polish_regressions.test.tsx :: BUG-202: MultiWanWidget skips polling while document.hidden is true, prevents overlap, and aborts on unmount`)

#### [BUG-203] (FE-OPS-040) — P2 | Resource/Perf
- **Severity:** P2
- **Категория:** Resource/Perf
- **Локация:** `frontend/src/components/Devices.tsx:L901-1030` + `DeviceRow.tsx:L288-292, L332, L449-471`
- **Трассировка и первопричина:** `React.memo` на `DeviceRow` сломан немемоизированными колбэками на 3с тиках `trafficMap`; дубль скрытого `<select>` (L449-471); в `SpeedCell` клик `✕` триггерит `onBlur={commit}` до `onClick={clearLimit}` (два конкурирующих `POST devices/speed`).
- **Сценарий воспроизведения (Repro):** Ввод скорости + клик `✕`
- **Последствия:** Гонка лимита скорости и ре-рендер всех строк каждые 3с
- **Целевое исправление:** `onMouseDown={(e) => e.preventDefault()}` на `✕`, убрать дубль `<select>`, мемоизировать колбэки
- **План теста:** Ввод + `✕` -> ровно 1 `POST devices/speed` с `0`
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `wave4_polish_regressions.test.tsx :: BUG-203: DeviceRow SpeedCell clear button prevents mousedown blur race and fires applySpeed once with 0`)

#### [BUG-204] (FE-OPS-054) — P2 | Resource/Perf
- **Severity:** P2
- **Категория:** Resource/Perf
- **Локация:** `frontend/src/components/Settings.tsx:L377-382`, `Servers.tsx:L747-752, L807-812`
- **Трассировка и первопричина:** `setInterval(refresh, 1800)` в `Settings` без `document.hidden`; в `Servers` `copyToClipboard` без проверки `boolean` и неочищаемые `setTimeout(..., 2500)`.
- **Сценарий воспроизведения (Repro):** Фоновая вкладка Settings -> опрос каждые 1.8s
- **Последствия:** Нагрузка на роутер и гонка индикатора копирования
- **Целевое исправление:** `if (!document.hidden) refresh()`, `ref`-таймеры и проверка `ok`
- **План теста:** `document.hidden = true` пропускает `refresh`
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `wave4_polish_regressions.test.tsx :: BUG-204: Settings pauses 1.8s status refresh when document.hidden is true`)

#### [BUG-205] (BE-SUB-023) — P2 | Types/Contract
- **Severity:** P2
- **Категория:** Types/Contract
- **Локация:** `backend/src/free_sub/mod.rs:1664-1793` (`unquote_yaml_scalar`, `parse_yaml_block`, `parse_existing_provider_nodes`), `1990, 2379, 3020, 3207, 3938`
- **Трассировка и первопричина:** `parse_yaml_block` (`L1709`) бьёт `- "https://..."` по `split_once(':')` в `Value::Object`; `unquote_yaml_scalar` не поддерживает flow-коллекции (`alpn: [h2, http/1.1]`) и комментарии; в 5 местах порт извлекается как `v.as_u64().unwrap_or(0) as u16` (без поддержки строковых портов и с усечением >65535).
- **Сценарий воспроизведения (Repro):** Round-trip YAML узла с `alpn: [h2, http/1.1]` и `port: "443"`.
- **Последствия:** Тихая порча параметров существующих узлов пула при доборе/слиянии.
- **Целевое исправление:** Единый корректный YAML-парсер (с flow-синтаксисом и quoted scalars) и хелпер `extract_proxy_port` через `u16::try_from`.
- **План теста:** Round-trip тест `parse_existing_provider_nodes`.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `free_sub::tests::regression_bug_205_yaml_parser_flow_collections_quoted_urls_and_string_port`)

#### [BUG-206] (BE-SUB-058) — P2 | Types/Contract
- **Severity:** P2
- **Категория:** Types/Contract
- **Локация:** `backend/src/vkturn/tunnel.rs:58-61, 178-184`, `backend/src/vkturn/health.rs:715, 818, 1220`
- **Трассировка и первопричина:** `build_client_args_*` берёт `peer` из `active_profile(cfg)`, а `client_env_with_hashes`, `restart` и `apply_exemptions` читают legacy `cfg.peer`/`cfg.password`.
- **Сценарий воспроизведения (Repro):** Рассинхрон `active_profile` и `cfg.{peer,password}`.
- **Последствия:** `AuthFailed` или петля трафика в `iptables`.
- **Целевое исправление:** Хелперы `effective_peer(cfg)` / `effective_password(cfg)` во всех точках.
- **План теста:** Unit-тест с различающимися `active_profile` и `cfg.{peer,password}`.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `vkturn::tests::regression_bug_206_effective_peer_and_password_follow_active_profile`)

#### [BUG-207] (BE-SUB-062) — P2 | Types/Contract
- **Severity:** P2
- **Категория:** Types/Contract
- **Локация:** `backend/src/vkturn/tunnel.rs:1638-1655` (`tun_sys::send_fd`), `mod.rs:705` (`WorkerRecoveryPolicy::observe`), `tunnel.rs:486` (`should_fallback_to_tcp`)
- **Трассировка и первопричина:** (1) В `tun_sys::send_fd` `Vec<u8>` (align 1) передаётся как `*mut libc::cmsghdr` (align 8 на aarch64) без проверки `cmsg.is_null()` — UB. (2) `active * 2 < floor` и `dtls_ok * 2 < dtls_fallback` переполняют `u32`.
- **Сценарий воспроизведения (Repro):** Невыровненный буфер в `send_fd` или `active = u32::MAX`.
- **Последствия:** UB в unsafe FFI; паника/wrap при аномальных числах.
- **Целевое исправление:** `#[repr(C)] union CmsgBuf` + `cmsg.is_null()` check; `.saturating_mul(2)`.
- **План теста:** Тесты с `u32::MAX` без паники.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `vkturn::tests::regression_bug_207_u32_max_no_overflow_in_recovery_and_dtls_fallback`)

#### [BUG-208] (FE-APP-013) — P2 | Types/Contract
- **Severity:** P2
- **Категория:** Types/Contract
- **Локация:** `frontend/src/types.ts:L858-L868 (AghStatus)` (сверено с `backend/src/api/dns_adguard.rs:L474-L484`)
- **Трассировка и первопричина:** Бэкенд `GET /api/adguard/status` (`dns_adguard.rs:L474-L484`) добавляет в ответ поля `iptables_active: bool` и `watchdog: { enabled: bool, adblock_enabled: bool, dns_port: u16 }`. В `types.ts` интерфейс `AghStatus` объявляет несуществующее поле `iptables_redirect_active?: boolean` и полностью пропускает `iptables_active` и `watchdog`.
- **Сценарий воспроизведения (Repro):** Обратиться к `status.iptables_redirect_active` на результате `apiGet<AghStatus>('adguard/status')` — в рантайме всегда `undefined`, тогда как реальное поле называется `iptables_active`.
- **Последствия:** DTO drift между Rust-бэкендом и TypeScript-контрактом; скрытые баги при отображении статуса iptables-редиректа AdGuard.
- **Целевое исправление:** Синхронизировать `AghStatus` с `dns_adguard.rs`: добавить `iptables_active?: boolean` и `watchdog?: { enabled: boolean; adblock_enabled: boolean; dns_port: number }` (и проверить использование `iptables_redirect_active` в `AdGuard.tsx`).
- **План теста:** Типовой и контрактный тест, проверяющий соответствие полей `AghStatus` реальному JSON-ответу `adguard_status`.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `wave4_polish_regressions.test.tsx :: BUG-208: AghStatus DTO includes iptables_active & watchdog and AdGuard honors iptables_active=false`)

#### [BUG-209] (FE-OPS-067) — P2 | Types/Contract
- **Severity:** P2
- **Категория:** Types/Contract
- **Локация:** `Dashboard.test.tsx:L11-42`, `ui_ux_regression_fixes.test.tsx:L152-225`, `ConflictPairs.test.tsx:L281-285`, `MultiWanWidget.test.tsx`, `MultiWanCard.test.tsx`, `SecurityCard.test.tsx`, `Servers.subscriptions.test.tsx`
- **Трассировка и первопричина:** `as any`/`as never` скрывают дрейф контрактов (`mihomo_running`/`xkeen_running`/`adblock` вместо `service_running`/`adblock_enabled`, `active_server: 's1'` вместо `ServerInfo`, плоский `TaskManager` вместо `resources`, `'adguard/protection'` vs `'/adguard/protection'`).
- **Сценарий воспроизведения (Repro):** См. трассировку и локацию выше.
- **Последствия:** См. трассировку и категорию дефекта.
- **Целевое исправление:** Строго типизированные factory-фикстуры без `as any`/`as never`
- **План теста:** Добавить регрессионный тест на указанный сценарий.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `wave4_polish_regressions.test.tsx :: BUG-209: strict test fixtures build valid DTOs and refactored test files contain zero as any / as never`)

#### [BUG-210] (BE-SUB-011) — P2 | Architecture / DeadCode
- **Severity:** P2
- **Категория:** Architecture / DeadCode
- **Локация:** `backend/src/updater.rs:1673-1680` (`build_flash_safe_update_script`), `backend/src/updater.rs:1-4832` (4832 LOC), `backend/src/updater.rs:3736-3774` (`race_direct_and_proxy`)
- **Трассировка и первопричина:** (1) **Clippy warning `updater.rs:1673`**: `build_flash_safe_update_script` (`L1673-1680`) имеет `0` вызовов в production-коде (вызывается только из 2 юнит-тестов `fleet/mod.rs:314` и `updater.rs:4025`), т.к. весь production переведён на `build_flash_safe_update_script_for_port` (из-за чего clippy/dead_code предупреждает или держит устаревшую обёртку с хардкодом порта 1001). (2) В `updater.rs:3736-3774` функция `race_direct_and_proxy` определена внутри `mod tests` и тестирует сама себя (в production заменена на `race_candidates`). (3) **God-module**: `backend/src/updater.rs` разросся до 4,832 LOC, совмещая SemVer, SHA-256 парсинг, потоковый HTTP-загрузчик, Update Guard / rollback, HTTP API панели, Mihomo core updater и 1,100 строк тестов. (4) В `mihomo_releases` (`L3101-3108`) скопирована проверка `L-01` (`xkeen_init` и `mihomo_bin`) с комментарием «ДО замены бинарника на диске» прямо в GET-эндпоинт чтения релизов, из-за чего GET `/api/mihomo/releases` падает с ошибкой при нестандартном пути, даже не пытаясь ничего менять.
- **Сценарий воспроизведения (Repro):** `cargo clippy --all-targets` на `updater.rs:1673`; чтение `updater.rs:3101-3108`.
- **Последствия:** Предупреждения компилятора/clippy, высокая когнитивная сложность монолита, ложные отказы GET `/api/mihomo/releases`.
- **Целевое исправление:** Удалить `build_flash_safe_update_script` (перевести 2 теста на `build_flash_safe_update_script_for_port(..., 1001)`); убрать тест-only `race_direct_and_proxy`; декомпозировать `updater.rs` на `updater/{mod.rs, version.rs, checksum.rs, download.rs, guard.rs, panel.rs, mihomo_core.rs, tests.rs}`; убрать лишнюю проверку `xkeen_init` из GET `mihomo_releases`.
- **План теста:** `cargo clippy --all-targets -- -D warnings` зелёный; все тесты `updater` проходят.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `regression_bug_210_mihomo_releases_get_no_write_path_check_and_clean_decomposition; regression_race_direct_and_proxy_returns_fastest_healthy_channel`)

#### [BUG-211] (BE-SUB-026) — P2 | Architecture / DeadCode
- **Severity:** P2
- **Категория:** Architecture / DeadCode
- **Локация:** `backend/src/free_sub/mod.rs:1-7683` (production `L1-5294`, tests `L5295-7683`)
- **Трассировка и первопричина:** God-module 7,683 LOC с 14 глобальными статиками; трёхкратное copy-paste дублирование конвейера DNS->TCP->L7 (`L3018-3088`, `L3205-3317`, `L3936-3999`), где в Phase 3 (`L3944-3972`) забыт вызов `apply_soft_subnet_quota`; мёртвый код (`HTTP_FETCH_TIMEOUT_SECS` L45; 5 функций L1306/1322/1411/1599/1655 вызываются только из тестов; `trim_partial_utf8_lines` L5300); 10+ хрупких `include_str!("mod.rs")` source-grep тестов.
- **Сценарий воспроизведения (Repro):** Рефакторинг `free_sub/mod.rs` ломает 10+ source-grep тестов; Phase 3 игнорирует `/24` квоту.
- **Последствия:** Copy-paste дрейф, высокая связность, риск флаков глобальных статиков в тестах.
- **Целевое исправление:** Разбить `free_sub/` на `types.rs`, `state.rs`, `sources.rs`, `yaml_store.rs`, `pipeline.rs`, `cache.rs`, `publish.rs`, `pool.rs`, `watchdog.rs`; удалить dead code; заменить `include_str!` тесты поведенческими.
- **План теста:** `cargo test free_sub -- --test-threads=8` (5 прогонов без флаков) + тест `apply_soft_subnet_quota` в Phase 3.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `regression_bug_211_phase3_applies_soft_subnet_quota_and_removes_dead_timeout_const`)

#### [BUG-212] (BE-SUB-063) — P2 | Architecture / DeadCode
- **Severity:** P2
- **Категория:** Architecture / DeadCode
- **Локация:** `backend/src/vkturn/tunnel.rs:1887-1888` (clippy warning!), `mod.rs:290-291, 605-620, 889-892`, `tunnel.rs:1297-1312`, `auth.rs:424-426, 898-920`, `health.rs:473-478, 773-1479`
- **Трассировка и первопричина:** (1) **Clippy warning `vkturn/tunnel.rs:1888`**: `clippy::field_reassign_with_default` (также `tests.rs:10-16, 2353-2368`). (2) Дублирование `ipv4_in_cidr` (`mod.rs:605` и `tunnel.rs:1297`). (3) Dead code: `VkRequestPacer`, `WORKER_ZERO_CONFIRMATION_SECS`, `PANEL_SERVER_RESTART_DELAY_SECS`, `send_wan_marks`, ветка `auth.rs:424-426`. (4) God-модули `health.rs` (2,280 LOC, `supervise()` 706 LOC) и `tunnel.rs` (1,913 LOC); wildcard `pub use *` в `mod.rs:889`.
- **Сценарий воспроизведения (Repro):** `cargo clippy --all-targets`.
- **Последствия:** Предупреждения clippy, дублирование, высокая связность.
- **Целевое исправление:** Struct update syntax в `tunnel.rs:1887-1888`; удалить дубль и dead code; вынести `install.rs` и `net.rs`.
- **План теста:** `cargo clippy --all-targets -- -D warnings` зелёный.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `vk_teams_validation_and_client_args_do_not_require_token_or_links; regression_bug_212_tunnel_reuses_single_ipv4_in_cidr`)

#### [BUG-213] (FE-OPS-005) — P2 | Architecture
- **Severity:** P2
- **Категория:** Architecture
- **Локация:** `scripts/verify-milestone2.cjs:L36`, `scripts/verify-milestone3.cjs:L28`, `scripts/verify-milestone4.cjs:L28`, `scripts/verify-milestone5.cjs:L28-29, L40`, `scripts/verify-milestone6.cjs:L30-31`, `scripts/regression-tests.cjs:L254, L745, L941, L978`, `scripts/verify-whitelist-routing-adversarial.py:L24-25`
- **Трассировка и первопричина:** Все 7 верификационных скриптов сломаны после модульной декомпозиции бэкенда: они синхронно читают несуществующие монолитные файлы `backend/src/api.rs`, `backend/src/routing.rs`, `backend/src/failover.rs`, `backend/src/adguard.rs`, а также удалённый `frontend/src/components/FlowRepairModal.tsx` (`verify-milestone5.cjs:L40`) и жёстко зашитый абсолютный путь пользователя `C:/Users/internet/.gemini/config/skills/xkeen-troubleshooting/SKILL.md` (`regression-tests.cjs:L745`). Кроме того, `scripts/audit-validation.cjs` + `scripts/audit-validation-results.json` — одноразовый scratch-скрипт со старым дампом vitest, а `scripts/wifi-priority-24h.bat` / `scripts/wifi-priority-24h.ps1` содержат хардкод личного Wi-Fi адаптера `'Waffle'` (`L10, L21`).
- **Сценарий воспроизведения (Repro):** Выполнить `node scripts/verify-milestone2.cjs` или `python scripts/verify-whitelist-routing-adversarial.py` — немедленный `ENOENT` / `FileNotFoundError` на `backend/src/api.rs` / `routing.rs`.
- **Последствия:** 7 из 9 скриптов проверки в `scripts/` неработоспособны (мертвый код), создают ложную иллюзию наличия регрессионного покрытия и утечку локальных путей машины разработчика.
- **Целевое исправление:** Удалить устаревшие milestone-скрипты и одноразовые scratch-файлы (`audit-validation.*`, личный `wifi-priority-24h.*`), либо перенести реальные инварианты в `cargo test` / `vitest`.
- **План теста:** Проверить, что все оставшиеся скрипты в `scripts/` успешно выполняются в CI без хардкода путей машины разработчика.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `wave3_arch_regressions.test.tsx :: BUG-213 & BUG-217: legacy broken scripts and stale runtime artifacts are removed and capture_screenshots.js has no forbidden country/hardcoded paths`)

#### [BUG-214] (BE-CORE-036) — P2 | DeadCode
- **Severity:** P2
- **Категория:** DeadCode
- **Локация:** `backend/src/system.rs:128` (`parse_proc_mounts_is_usb_storage`)
- **Трассировка и первопричина:** (**root-cause clippy warning `system.rs:128`**): `parse_proc_mounts_is_usb_storage` вызывается только внутри `#[cfg(target_os = "linux")]` блока в `is_usb_flash_storage` (L99-112) и не имеет `#[cfg(any(target_os = "linux", test))]` (в отличие от соседней `parse_proc_mounts_is_internal_flash` на L24, которая имеет этот атрибут) и вообще не имеет unit-теста. На Windows-хосте (non-Linux) компилятор и `clippy` выдают `warning: function parse_proc_mounts_is_usb_storage is never used`.
- **Сценарий воспроизведения (Repro):** `cargo clippy --all-targets --no-deps` на Windows.
- **Последствия:** Warning при каждой сборке/clippy на Windows и отсутствие тестов на парсер USB-монтирований.
- **Целевое исправление:** Добавить `#[cfg(any(target_os = "linux", test))]` над `parse_proc_mounts_is_usb_storage` (как на L24) и написать unit-тест `test_parse_proc_mounts_is_usb_storage`.
- **План теста:** `cargo clippy --all-targets --no-deps` -> 0 warnings в `system.rs`; unit-тест на `/dev/sda1 /opt ext4`, `/tmp/mnt/usb`, `rootfs /`.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `test_parse_proc_mounts_is_usb_storage`)

#### [BUG-215] (BE-CORE-051) — P2 | DeadCode / Architecture (Test Quality)
- **Severity:** P2
- **Категория:** DeadCode / Architecture (Test Quality)
- **Локация:** `backend/src/failover/tests.rs:269-370, 769-797, 884-1168, 3934-4521`, `backend/src/override_sync_tests.rs:36-99, 302-309`, `backend/src/antigravity.rs:1426-1462, 1656-1685`, `backend/src/ru_cloud.rs:854-880, 1004-1037`, `backend/src/watchdog.rs:2412-2417`
- **Трассировка и первопричина:** (1) `test_failover_shutdown` (`failover/tests.rs:366`) и `test_watchdog_shutdown_flag` (`watchdog.rs:2413`) навсегда выставляют глобальные `SHUTDOWN = true`, ломая другие тесты при параллельном прогоне. (2) Множество тестов в `failover/tests.rs` мутируют глобальные статики без `FAILOVER_TEST_LOCK` и дублируют устаревшую локальную логику. (3) Тесты в `override_sync_tests.rs`, `antigravity.rs`, `ru_cloud.rs` проверяют `#[cfg(test)]`-клоны функций, не вызываемые в production; `antigravity.rs:1462` делает небезопасный byte-slice `&ag_src[start..start + 500]` по кириллице.
- **Сценарий воспроизведения (Repro):** `cargo test --lib` с параллельными потоками — гонки на `SHUTDOWN`/`CANARY_STAGE`/`QUARANTINE_PATH_OVERRIDE`.
- **Последствия:** Flaky-тесты и ложное чувство покрытия production-кода.
- **Целевое исправление:** Изолировать `SHUTDOWN`-тесты (сбрасывать флаг или тестировать локальный `AtomicBool`), закрыть глобальные статики `FAILOVER_TEST_LOCK`, переписать тесты на реальные production-функции и убрать небезопасные байтовые срезы.
- **План теста:** 10 подряд прогонов `cargo test --lib` без `--test-threads=1` — 0 flaky-падений.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `test_watchdog_shutdown_flag; test_failover_shutdown; test_eradication_of_fake_constants; test_whitelist_detector_state_and_threshold_logic; regression_bug_a01_quarantine_path_is_not_cwd; test_fetch_to_file_deletes_on_bad_sha256_or_size_or_max_bytes`)

#### [BUG-216] (BE-SUB-047) — P2 | DeadCode
- **Severity:** P2
- **Категория:** DeadCode
- **Локация:** `backend/src/multiwan/routing.rs:15, 825, 902` (`PROXY_SERVERS_SET`), `backend/src/multiwan/discovery.rs:62, 67-70, 536` (`is_excluded_linux_iface`, `classify_wan_kind`), `backend/src/multiwan/autotune.rs:1226-1236` (`deploy_bench_script`)
- **Трассировка и первопричина:** (1) `PROXY_SERVERS_SET` (`xkeen_mw_proxies`) синхронизируется через `ipset`, но нигде не используется в `iptables`. (2) Префиксы `ra0`/`rax`/`rai` в `PREFIXES` мертвы из-за раннего `return false`; в `classify_wan_kind` передаётся пустой `rci_type=""`. (3) `deploy_bench_script` неатомарно перезаписывает `wan_bench.sh` на флеш на каждый запуск без проверки совпадения.
- **Сценарий воспроизведения (Repro):** Поиск `PROXY_SERVERS_SET` -> 0 правил iptables; повторный запуск `deploy_bench_script`.
- **Последствия:** Лишние DNS/ipset вызовы, износ флеша, неверная классификация `WanKind`.
- **Целевое исправление:** Удалить `PROXY_SERVERS_SET` (или подключить); убрать мёртвые префиксы и пробросить `rci_type`; писать `wan_bench.sh` только при изменении и атомарно.
- **План теста:** Тест `classify_wan_kind` с `rci_type="WifiStation"` и `linux_iface="eth3"`.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `regression_bug_216_no_unused_proxy_servers_ipset_sync; regression_bug_216_classify_wan_kind_uses_rci_type_and_is_excluded_iface; regression_bug_216_deploy_bench_script_atomic_and_skips_unchanged`)

#### [BUG-217] (FE-OPS-006) — P2 | DeadCode
- **Severity:** P2
- **Категория:** DeadCode
- **Локация:** `backend/dist/**` (18 файлов), `backend/test.json`, `backend/xkeen-route.quarantine.json`, `backend/xkeen-route.config.json`, `xkeen-route.config.json`, `xkeen-route.log`, `.gitignore`
- **Трассировка и первопричина:** (1) `backend/dist/**` — устаревшая копия фронтенд-бандла (игнорируется `.gitignore:L3`, но лежит на диске; `backend/src/frontend.rs` встраивает `../frontend/dist`, а `build.yml:L289-291` создаёт `./dist` только на раннере). (2) `backend/test.json` (203 LOC, содержит `"geodema2": "keenetic-router-229"` на L201) и `backend/xkeen-route.quarantine.json` **отслеживаются в Git** (`git ls-files`), хотя являются локальными runtime/scratch артефактами; `.gitignore` не содержит `xkeen-route.quarantine.json` и `backend/test.json`. (3) `scripts/capture_screenshots.js:L38, L67, L132` содержит запрещённые в UI строки «🇩🇪 Германия Frankfurt» (противоречит проектному правилу визуального аудита) и хардкод Windows-путей Chrome/Edge (`L428-429`) + небезопасный CORS `*` (`L280`).
- **Сценарий воспроизведения (Repro):** `git ls-files backend/test.json backend/xkeen-route.quarantine.json` — оба файла в индексе Git.
- **Последствия:** Засорение репозитория runtime-артефактами (включая реальный `hwid` провайдера `geodema2`), риск случайного попадания старого `backend/dist` при локальной сборке.
- **Целевое исправление:** Удалить `backend/test.json` и `backend/xkeen-route.quarantine.json` из Git (`git rm`), очистить локальные `backend/dist/`, `backend/xkeen-route.config.json`, `xkeen-route.config.json`, `xkeen-route.log`, добавить `*.quarantine.json` в `.gitignore`. Обновить моки в `scripts/capture_screenshots.js`.
- **План теста:** `git status` и `git ls-files` не содержат runtime JSON/log и `backend/dist`.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `wave3_arch_regressions.test.tsx :: BUG-213 & BUG-217: legacy broken scripts and stale runtime artifacts are removed and capture_screenshots.js has no forbidden country/hardcoded paths`)

### P3 — Low (Architecture / Dead Code / Clippy / Hygiene)

#### [BUG-218] (BE-API-031) — P3 | Security
- **Severity:** P3
- **Категория:** Security
- **Локация:** `backend/src/frontend.rs:55-80 (serve_frontend)`
- **Трассировка и первопричина:** В fallback-ветке для `assets/` отсутствует заголовок `X-Content-Type-Options: nosniff` (в отличие от основной ветки ответа).
- **Сценарий воспроизведения (Repro):** Запросить файл через fallback-ветку `assets/` -> нет заголовка `nosniff`.
- **Последствия:** Ослабление защиты от MIME-sniffing.
- **Целевое исправление:** Добавить `X-Content-Type-Options: nosniff` во все ветки `serve_frontend` через единый helper ответа.
- **План теста:** Unit-тест наличия `nosniff` во всех ветках `serve_frontend`.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `frontend::tests::regression_bug_218_serve_frontend_nosniff_all_branches`)

#### [BUG-219] (BE-API-032) — P3 | Logic / ErrorHandling
- **Severity:** P3
- **Категория:** Logic / ErrorHandling
- **Локация:** `backend/src/api/backups.rs:99-103 (list_backups), 768-773 (import_backup), 1123 (regression_adguard_config_path_preserved)`
- **Трассировка и первопричина:** (1) `list_backups` не фильтрует директории через `valid_backup_name`, поэтому отдаёт клиенту незавершённые `.tmp` staging-каталоги. (2) `import_backup` молча игнорирует ошибки записи `zapret.conf` и `zapret-hosts.txt` (`let _ =`). (3) Source-grep тест на L1123 (`src[restore_start..].contains("adguard.config_path = current_adguard_config_path")`) матчит **сам себя**, т.к. строка 289 была отрефакторена в `cfg.adguard.config_path.clone()`.
- **Сценарий воспроизведения (Repro):** Оставить каталог `backup_123.tmp` в папке бэкапов и вызвать `GET /api/backups`.
- **Последствия:** Битые записи в списке бэкапов, тихая потеря файлов Zapret при импорте, ложно-зелёный тест.
- **Целевое исправление:** Фильтровать `list_backups` через `valid_backup_name`; возвращать warning/ошибку при сбое записи файлов Zapret; заменить source-grep тест на поведенческий тест `restore_backup`.
- **План теста:** Unit-тест `list_backups` с `.tmp` каталогом и поведенческий тест сохранения `adguard.config_path`.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `api::backups::tests::regression_bug_219_list_backups_skips_tmp_and_restore_preserves_adguard_path`)

#### [BUG-220] (BE-API-034) — P3 | Logic / DeadCode
- **Severity:** P3
- **Категория:** Logic / DeadCode
- **Локация:** `backend/src/api/servers/subscriptions.rs:205 (update_provider), 423-445 (refresh_mobile_sub)`, `backend/src/bot.rs:350-352 (is_authorized), 642/648, 679/682`
- **Трассировка и первопричина:** (1) `subscriptions.rs:205`: `update_provider` хардкодит `SubscriptionBodyKind::Base64OrUri` при вызове `provider_update_action`, делая ветки `NativeYaml`/`Unknown` недостижимыми в production; при обновлении одиночного `pid` пропускается fallback на `fleet.managed_provider_mirrors`; `refresh_mobile_sub` (L423-445) делает прямой (непроксированный) 6s запрос за `Subscription-Userinfo`, который на модеме с белыми списками всегда висит 6 с. (2) `bot.rs:350-352`: `pub fn is_authorized` — dead code (только в тесте); двойные вызовы `answer_callback` на L642/648 и L679/682.
- **Сценарий воспроизведения (Repro):** Обновить одиночную подписку при недоступном основном URL и настроенном `managed_provider_mirrors`.
- **Последствия:** Лишняя задержка 6 с, неиспользуемый fallback зеркал, мёртвый код и лишние HTTP-запросы к Telegram API.
- **Целевое исправление:** Классифицировать тело подписки реально, подключить `managed_provider_mirrors` fallback в `update_provider`, убрать лишние `answer_callback` и `is_authorized`.
- **План теста:** Unit-тесты `provider_update_action` и `update_provider` с mirror fallback.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `api::servers::subscriptions::tests::regression_bug_220_provider_update_action_and_mirror_fallback; bot::tests::test_is_authorized_sender_basic`)

#### [BUG-221] (BE-API-035) — P3 | Logic / Architecture
- **Severity:** P3
- **Категория:** Logic / Architecture
- **Локация:** `backend/src/api/domains.rs:492` vs `backend/src/api/clash_proxy.rs:102` (`is_valid_connection_id`); `backend/src/api/system_ssh.rs:1645` vs `backend/src/api/backups.rs:560` (`redact_adguard_yaml`); `backend/src/api/routing/gaming.rs:1600-1642 (ping_gaming_targets)`
- **Трассировка и первопричина:** (1) Дубликат `is_valid_connection_id` с расходящимися правилами (`domains.rs` разрешает `.`, `clash_proxy.rs` запрещает). (2) Дубликат `redact_adguard_yaml` в `system_ssh.rs` и `backups.rs`. (3) `ping_gaming_targets` делает прямой `TcpStream::connect` с роутера, который на мобильном модеме с белыми списками блокируется провайдером (не отражает реальный пинг через игровой туннель).
- **Сценарий воспроизведения (Repro):** Сравнить `domains::is_valid_connection_id("a.b")` (`true`) и `clash_proxy::is_valid_connection_id("a.b")` (`false`).
- **Последствия:** Дрейф валидации и редактирования секретов; ложные таймауты в `ping_gaming_targets` при белых списках.
- **Целевое исправление:** Вынести единые `is_valid_connection_id` и `redact_adguard_yaml` в общие модули (`api/mod.rs` / `adguard/yaml.rs`); в `ping_gaming_targets` поддержать проксированную пробу через Mihomo или явно помечать прямой тест.
- **План теста:** Unit-тесты единых хелперов.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `api::tests::regression_bug_221_unified_connection_id_and_redact_adguard_yaml`)

#### [BUG-222] (BE-CORE-052) — P3 | Logic
- **Severity:** P3
- **Категория:** Logic
- **Локация:** `backend/src/rci.rs:490-539` (`get_proc_stats`), `backend/src/override_sync.rs:538-543, 694-730` (`sync_geo_override`, `run_ipset`, `run_ipset_restore`), `backend/src/speedtest.rs:339-357` (`run_speedtest`)
- **Трассировка и первопричина:** (1) `rci::get_proc_stats` перезаписывает `LAST_CPU` при `elapsed < 0.2s` и парсит `/proc/self/stat` через `split_whitespace()` вместо `rfind(')')`. (2) `override_sync::run_ipset`/`run_ipset_restore` не имеют таймаута под `IPSET_SYNC_LOCK`, а при ошибке `write_override_file_streaming` не удаляется `tmp_file`. (3) `speedtest::run_speedtest` при `Err` из `resp.chunk().await` молча выходит из `while` и засчитывает замер успешным при `chunk_bytes > 100_000`.
- **Сценарий воспроизведения (Repro):** Частые вызовы `get_proc_stats`; ошибка записи в `write_override_file_streaming`; обрыв потока на 150 КБ в `run_speedtest`.
- **Последствия:** Нулевой CPU%, утечка `.tmp`, неточный результат speedtest при обрыве.
- **Целевое исправление:** Обновлять `LAST_CPU` только при `elapsed >= 0.2` и парсить после `rfind(')')`; добавить таймауты `ipset` и cleanup `tmp_file`; явно обрабатывать `Err` в `resp.chunk().await`.
- **План теста:** Unit-тесты на парсинг `stat` с пробелами в `comm`, cleanup `tmp_file`, и ошибку `chunk()`.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `rci::tests::regression_bug_222_proc_stat_comm_with_spaces_and_cpu_debounce; override_sync::tests::regression_bug_222_write_override_streaming_cleans_tmp_on_error; speedtest::tests::regression_bug_222_speedtest_rejects_errored_chunk_stream`)

#### [BUG-223] (FE-APP-017) — P3 | Logic
- **Severity:** P3
- **Категория:** Logic
- **Локация:** `frontend/src/types.ts:L555-L573 (pingClass / fmtBytes / fmtSpeed)`, `frontend/src/utils/serversLayout.ts:L46-L60 (getSignalBarsInfo)`, `frontend/src/utils/jitter.ts:L6-L62 (calcJitter / loadServerPingHistory / loadDashPingHistory / saveDashPingHistory)`
- **Трассировка и первопричина:** (1) `pingClass(NaN)` -> `'ping-bad'`, `fmtBytes(NaN)` -> `'NaN ГБ'`, `fmtBytes(-5)` -> `'-5 Б'`, `fmtSpeed(Infinity)` -> `'Infinity Мбит/с'`, `getSignalBarsInfo(NaN)` -> `'Слабое (1/4)'` вместо `'timeout'`. (2) `loadServerPingHistory` и `loadDashPingHistory` проверяют только `Array.isArray(parsed)`, не фильтруя невалидные элементы, из-за чего `calcJitter` возвращает `NaN`. (3) `saveDashPingHistory` дублирует запись в оба хранилища (`localStorage` + `sessionStorage`) без лимита длины массива и без очистки старых ключей `xr_dash_pings_*`.
- **Сценарий воспроизведения (Repro):** `fmtBytes(NaN)` -> `'NaN ГБ'`; `getSignalBarsInfo(NaN)` -> `{ active: 1, status: 'slow', ... }`; `calcJitter([10, NaN, 20])` -> `NaN`.
- **Последствия:** Артефакты `NaN` и неверная индикация сигнала в UI при битых данных/хранилище; постепенное переполнение `localStorage`.
- **Целевое исправление:** Добавить `Number.isFinite(...)` и проверку `< 0` во все форматтеры и `getSignalBarsInfo`; валидировать элементы массивов в `load*PingHistory`; ограничить длину истории и хранить `xr_dash_pings_*` только в одном хранилище с LRU/капом.
- **План теста:** Юнит-тесты на `NaN`/`Infinity`/`-1` для `pingClass`, `fmtBytes`, `fmtSpeed`, `getSignalBarsInfo`, `calcJitter` и битый JSON в `loadDashPingHistory`.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `wave4_polish_regressions.test.tsx :: BUG-223: formatters, signal bars, calcJitter and ping history sanitize NaN/Infinity/negative values`)

#### [BUG-224] (FE-OPS-024) — P3 | Logic
- **Severity:** P3
- **Категория:** Logic
- **Локация:** `frontend/src/components/ui/HelpTip.tsx:L107-L147`
- **Трассировка и первопричина:** На L107 `isMobileViewport()` использует `window.innerWidth <= 640`, но `handleClick` на десктопе при открытом по hover тултипе (L112) устанавливает `pinned = true` на первый клик, а закрывает только на второй клик; при скролле контейнера `handleReposition` (`L94`) вызывается синхронно на каждый `scroll`-событие без `requestAnimationFrame` throttling.
- **Сценарий воспроизведения (Repro):** Открыть `HelpTip` и проскроллить длинную таблицу Devices/Connections — `getBoundingClientRect` + `setCoords` вызываются на каждый scroll-тик.
- **Последствия:** Лишние layout thrashing ре-рендеры при скролле с открытым тултипом.
- **Целевое исправление:** Обернуть `handleReposition` в `requestAnimationFrame` guard.
- **План теста:** Тест `uiPrimitives.test.tsx`: множественные `scroll`-события в одном кадре вызывают пересчёт позиции 1 раз.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `wave4_polish_regressions.test.tsx :: BUG-224: HelpTip throttles multiple scroll events into a single requestAnimationFrame reposition`)

#### [BUG-225] (BE-API-033) — P3 | Resource/Perf
- **Severity:** P3
- **Категория:** Resource/Perf
- **Локация:** `backend/src/api/status.rs:456 (get_recent_logs), 474 (logs_tail), 526 (logs_ws), 640 (mihomo_logs_tail)`
- **Трассировка и первопричина:** Query-параметры `lines`/`limit` не имеют верхнего clamp (клиент может передать `lines=10000000`).
- **Сценарий воспроизведения (Repro):** `GET /api/logs/tail?lines=10000000`.
- **Последствия:** Избыточное потребление RAM/CPU на роутере.
- **Целевое исправление:** Добавить `.clamp(1, 2000)` для всех параметров `lines`/`limit`.
- **План теста:** Unit-тест: `lines=999999` обрезается до 2000.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `api::status::tests::regression_bug_225_log_lines_clamped_to_max_2000`)

#### [BUG-226] (BE-CORE-055) — P3 | Types/Contract
- **Severity:** P3
- **Категория:** Types/Contract
- **Локация:** `backend/src/error.rs:12-17, 65-87` (`AppError`), `backend/src/mihomo.rs:394-397` (`PROXIES_CACHE`, `LAST_SELECTED_TUNNEL_SERVER`), `backend/src/config.rs:1068, 1077` vs `1020-1030` (`VkTurnConfig::default` vs `default_vk_*_mode`)
- **Трассировка и первопричина:** (1) `AppError` не имеет вариантов `Unauthorized`/`Forbidden`/`Conflict`/`NotFound`, из-за чего `From<String>` всегда мапит ошибки в `500 Internal Server Error`, а `From<serde_json::Error>` всегда мапит в `400 Bad Request` (даже при внутренней ошибке сериализации/парсинга ответа от Mihomo/RCI). (2) В `mihomo.rs:431, 527, 579` комментарии говорят о «3-секундном TTL», хотя `PROXIES_CACHE_TTL_SECS = 5`. (3) В `VkTurnConfig` дефолтные значения при `Default::default()` (`"auto_js"`) отличаются от `#[serde(default = "default_vk_*_mode")]` (`"vkcalls"`/`"auto_api"`), что документировано, но создаёт неочевидное расхождение между `AppConfig::default()` и `serde_json::from_str("{}")`.
- **Сценарий воспроизведения (Repro):** `AppError::from(serde_json::from_str::<Value>("bad").unwrap_err())` на внутреннем парсинге возвращает HTTP `400` вместо `500`.
- **Последствия:** Некорректные HTTP-статусы при внутренних ошибках JSON; устаревшие комментарии TTL.
- **Целевое исправление:** Не использовать `From<serde_json::Error>` как `BadRequest` глобально (явно мапить входные ошибки в `BadRequest`, внутренние в `Internal`), добавить `Conflict`/`NotFound`; актуализировать комментарии TTL в `mihomo.rs`.
- **План теста:** Unit-тесты маппинга новых вариантов `AppError`.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `error::tests::regression_bug_226_app_error_extended_status_codes`)

#### [BUG-227] (BE-SUB-064) — P3 | Types/Contract
- **Severity:** P3
- **Категория:** Types/Contract
- **Локация:** `backend/src/vkturn/tests.rs:1935, 1967, 1726-1733, 2023`, `backend/src/vkturn/assets/LICENSE-csqttr.md:37-41`
- **Трассировка и первопричина:** Фикстура `tests.rs:1935` использует `"uuid"` вместо `"sub_uuid"` (ветка `sub_uuid` не покрыта); `tests.rs:1726` использует хрупкий `include_str!("health.rs").contains("O_NOFOLLOW")`; `LICENSE-csqttr.md` (PolyForm Noncommercial 1.0.0) требует передачи текста лицензии и `Required Notice` с бинарником, но не встроен в UI/API. (Ассет `csqtt-client-linux-arm64.gz` проверен: 5,822,610 байт сжатый / 11,768,728 байт ELF, SHA-256 совпадает с `CORE_SHA256`.)
- **Сценарий воспроизведения (Repro):** Инспекция `tests.rs:1935` и UI «О программе».
- **Последствия:** Непокрытая ветка `sub_uuid`; риск нарушения условий лицензии `csqttr`.
- **Целевое исправление:** Исправить тест на `sub_uuid` со сменой `peer`; заменить `include_str!` поведенческим тестом; экспонировать `LICENSE-csqttr.md` в API/UI.
- **План теста:** Тест обновления узла по `sub_uuid` при смене `peer`.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `vkturn::tests::test_subscriptions_merge_idempotent_clamp_orphan_and_delete_rules; vkturn::tests::regression_aud11_and_aud12_health_hardening`)

#### [BUG-228] (FE-APP-018) — P3 | Types/Contract
- **Severity:** P3
- **Категория:** Types/Contract
- **Локация:** `frontend/src/api.ts:L128,L181-L214,L273-L301,L307-L454` + `frontend/src/types.ts:L185`
- **Трассировка и первопричина:** (1) `apiPut` и `apiDelete` (`L200-L214`), а также все 15 обёрток `vkturn/*` (`L307-L454`, включая долгие сетевые `testVkTurnSubnets`/`checkVkTurnLinks`/`importVkTurnSubscription`) не принимают `AbortSignal` и `timeoutMs`. (2) `apiDelete` (`L211`) всегда ставит `Content-Type: application/json`, даже когда `body === undefined`. (3) `apiFetch` (`L128`) проверяет `content-type` регистрозависимо (`ct.includes('application/json')` без `.toLowerCase()`). (4) `applyDetectedWhitelistServers` (`L273-L301`) делает два последовательных неатомарных POST (`servers/whitelist`, затем `whitelist/providers`), оставляя частичное состояние при сбое второго. (5) `ServerInfo.raw` (`types.ts:L185`) типизирован как `Record<string, any>`.
- **Сценарий воспроизведения (Repro):** Перейти на другую вкладку во время `testVkTurnSubnets()` — запрос нельзя отменить через `AbortSignal`; при ответе с `Content-Type: Application/JSON` `apiFetch` отвергнет ответ.
- **Последствия:** Неотменяемые долгие запросы на мобильном модеме, ослабленная типобезопасность.
- **Целевое исправление:** Добавить опциональные `signal`/`timeoutMs` в `apiPut`, `apiDelete` и `vkturn/*` обёртки; не отправлять `Content-Type` при `body === undefined` в `apiDelete`; привести `ct` к `.toLowerCase()`; заменить `Record<string, any>` на `Record<string, unknown>`.
- **План теста:** Тесты в `api.test.ts` на `AbortSignal` в `apiPut`/`apiDelete`, отсутствие `Content-Type` при `apiDelete(path)` без тела, и `Content-Type: Application/JSON`.
- **Статус:** FIXED + TESTED (Wave 4, `@gatekeeper` #216/#230 — `wave4_polish_regressions.test.tsx :: BUG-228: apiDelete omits Content-Type without body, apiFetch accepts mixed-case Content-Type, and vkturn wrappers forward AbortSignal`)

#### [BUG-229] (BE-API-036) — P3 | Architecture
- **Severity:** P3
- **Категория:** Architecture
- **Локация:** `backend/src/main.rs:280-995 (main, ~715 LOC)`, `backend/src/api/system_ssh.rs:591-985 (xkeen_service, ~395 LOC)`, `backend/src/api/vkturn.rs` (`save_vkturn_config`, ~390 LOC), `backend/src/api/zapret/diagnostics.rs` (2945 LOC), `backend/src/api/tests.rs` (4285 LOC, множество хрупких `include_str!`-тестов)
- **Трассировка и первопричина:** Монолитные God-функции и God-файлы смешивают HTTP-слой, бизнес-логику, генерацию shell-скриптов и I/O; в `api/tests.rs` десятки тестов полагаются на строковый поиск по исходникам (`fn_body(production_source(), ...)`) вместо поведенческой проверки, что тормозит рефакторинг.
- **Сценарий воспроизведения (Repro):** Любое разбиение `xkeen_service` или `save_whitelist` ломает `fn_body`-тесты в `tests.rs`.
- **Последствия:** Высокая связность, риск регрессий при правках.
- **Целевое исправление:** Поэтапно вынести стартовые задачи из `main()`, разбить `zapret/diagnostics.rs` (install/upgrade, analytics, blockcheck, hostlists), `xkeen_service` и `save_vkturn_config`; мигрировать source-grep тесты на поведенческие.
- **План теста:** `cargo test --lib` зелёный после декомпозиции.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `regression_architecture_invariants; regression_bug_4_gaming_not_restored_on_unknown_or_bs_node_after_boot; regression_bug_167_startup_sleep_exits_immediately_on_shutdown`)

#### [BUG-230] (BE-CORE-053) — P3 | Architecture
- **Severity:** P3
- **Категория:** Architecture
- **Локация:** `backend/src/transaction.rs:83, 723, 749, 775, 908, 1203, 1215-1216`, `backend/src/watchdog.rs:921, 937, 961, 1151-1152, 1269, 1377, 1427, 1456, 1458, 1814, 1864-1865, 2265, 2277-2278`, `backend/src/zapret.rs:798-869, 918, 1002-1013`
- **Трассировка и первопричина:** Системная инверсия слоёв (layer violation): core/service модули (`transaction.rs`, `watchdog.rs`, `zapret.rs`) импортируют и вызывают функции из `crate::api::*` (`atomic_write_file`, `sync_parent_dir`, `sync_full_tunnel_modes`, `commit_config_with_routing`, `build_nfqws2_args`, и др.), создавая циклические зависимости `core <-> api`.
- **Сценарий воспроизведения (Repro):** Статический анализ графа импортов (`crate::api::` в `transaction.rs`, `watchdog.rs`, `zapret.rs`).
- **Последствия:** Высокая связность, невозможность изолированного тестирования/компиляции core-слоя без API.
- **Целевое исправление:** Вынести общие инфраструктурные утилиты (`atomic_write_file`, `sync_parent_dir`, `sync_full_tunnel_modes`, `commit_config_with_routing`, сборщики аргументов Zapret) из `api/` в core/domain модули (Wave 3).
- **План теста:** Проверка отсутствия `crate::api::` в `transaction.rs`, `watchdog.rs`, `zapret.rs` + полный `cargo test`.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `regression_architecture_invariants (0 crate::api:: in prod code of transaction.rs, watchdog.rs, zapret.rs)`)

#### [BUG-231] (BE-CORE-054) — P3 | Architecture / DeadCode
- **Severity:** P3
- **Категория:** Architecture / DeadCode
- **Локация:** `backend/src/routing/mod.rs:1-25`, `backend/src/routing/iptables.rs:833-850`, `backend/src/routing/validator.rs:1167, 1862`, `backend/src/routing/ipset.rs:4`, `backend/src/failover/mod.rs:571-573`, `backend/src/failover/switcher.rs:77`, `backend/src/notifications.rs:46-49`
- **Трассировка и первопричина:** (1) 4 `#[cfg(test)]`-only dead-функции в `routing/` (`cleanup_stale_mode_ipsets`, `convert_http_provider_to_file_in_yaml`, `section_end_offset`, `get_all_whitelist_domains`); несоответствие имён файлов содержимому в `routing/` + wildcard `pub use *`. (2) Недостижимая ветка `if chain_candidates.is_empty()` в `failover/mod.rs:571-573`; `switcher.rs:77` вызывает `is_whitelist_server` без `provider`. (3) `validate_telegram_chat_id("-")` возвращает `Ok("-")`. (4) God-модули `mihomo.rs` (3,887 LOC), `watchdog.rs` (3,786 LOC), `config.rs` (2,947 LOC), `system.rs` (2,812 LOC), `transaction.rs` (2,261 LOC).
- **Сценарий воспроизведения (Repro):** `validate_telegram_chat_id("-", None)` -> `Ok("-")`; поиск вызовов dead-функций в production.
- **Последствия:** Мёртвый код, сложность сопровождения, пропуск `chat_id = "-"`.
- **Целевое исправление:** Удалить мёртвые функции/ветки, добавить `!rest.is_empty()` в `validate_telegram_chat_id`, декомпозировать God-модули и добавить `serde_yaml::from_str` проверки в `routing/tests.rs`.
- **План теста:** `assert!(validate_telegram_chat_id("-", None).is_err())`; `cargo clippy --all-targets -- -D warnings`.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `regression_bug_231_validate_telegram_chat_id_rejects_bare_minus`)

#### [BUG-232] (BE-SUB-012) — P3 | Architecture / Types/Contract
- **Severity:** P3
- **Категория:** Architecture / Types/Contract
- **Локация:** `backend/build.rs:38-60` (`find_development_md`, `main`), `backend/Cargo.toml:39` (`md-5`), `backend/Cross.toml:1-2`
- **Трассировка и первопричина:** (1) `backend/build.rs:53-59`: если `DEVELOPMENT.md` не найден (например, при сборке изолированного tarball без корня репо), `cargo:rerun-if-changed` для него не эмитится, и в бинарник молча вшивается пустой `embedded_changelog.md` (ломая тест `release_1_10_1_notes_and_version_order` при сборке из `backend/`). (2) `backend/Cross.toml` пробрасывает `XKEEN_ROUTE_VERSION`, но не пробрасывает `XKEEN_FLEET_PUBKEYS` (используемый через `option_env!("XKEEN_FLEET_PUBKEYS")` в `fleet/manifest.rs:26`), из-за чего кросс-сборки через `cross` молча теряют вшитые ключи парка!
- **Сценарий воспроизведения (Repro):** Запустить `XKEEN_FLEET_PUBKEYS="k1=..." cross build --target mipsel-unknown-linux-musl` -> в бинарнике `EMBEDDED_PUBKEYS_ENV == None`.
- **Последствия:** Потеря вшитых Ed25519-ключей Fleet при сборке через `cross`.
- **Целевое исправление:** Добавить `"XKEEN_FLEET_PUBKEYS"` в `passthrough` в `backend/Cross.toml`; в `build.rs` добавить `println!("cargo:rerun-if-env-changed=XKEEN_FLEET_PUBKEYS");` (и `cargo:warning` при отсутствии `DEVELOPMENT.md`).
- **План теста:** Проверка `backend/Cross.toml` на наличие `XKEEN_FLEET_PUBKEYS`.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `regression_bug_232_cross_toml_and_build_rs_passthrough_fleet_pubkeys`)

#### [BUG-233] (BE-SUB-048) — P3 | Architecture
- **Severity:** P3
- **Категория:** Architecture
- **Локация:** `backend/src/adguard/mod.rs` (1852 LOC), `multiwan/autotune.rs` (1341 LOC), `adguard/service.rs` (1332 LOC), `multiwan/routing.rs` (1150 LOC), `multiwan/mod.rs` (1083 LOC), `adguard/mod.rs:1318-1321` (`test_adguard_installer_flags_and_urls`)
- **Трассировка и первопричина:** 5 god-модулей >1000 LOC; тест `test_adguard_installer_flags_and_urls` (`adguard/mod.rs:1318-1321`) не содержит ни одного `assert!` (`let _ = install_adguard_package().await;`), хотя заявлена проверка SEC-06.
- **Сценарий воспроизведения (Repro):** Инспекция `adguard/mod.rs:1318-1321`.
- **Последствия:** Высокая связность, фиктивный тест безопасности SEC-06.
- **Целевое исправление:** Вынести `adguard/tests.rs` и `adguard/installer.rs`; добавить реальные `assert!` в `test_adguard_installer_flags_and_urls`.
- **План теста:** Проверка отсутствия `ghproxy`, `-k`, `--no-check-certificate` в плане URL установщика.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `test_adguard_installer_flags_and_urls`)

#### [BUG-234] (FE-APP-019) — P3 | Architecture
- **Severity:** P3
- **Категория:** Architecture
- **Локация:** `frontend/package-lock.json:L3,L9`, `frontend/vite.config.ts:L26`, `frontend/src/utils/clipboard.ts:L27-L31`, `frontend/src/utils/csqttLink.ts:L24-L27`
- **Трассировка и первопричина:** (1) `package-lock.json` отстаёт по версии (`1.18.1-beta.9` vs `package.json` `1.18.1-beta.14`). (2) `vite.config.ts:L26` подавляет TS-ошибку через `// @ts-ignore vitest config` вместо `import { defineConfig } from 'vitest/config'`. (3) `clipboard.ts:L27-L31` удаляет временный `<textarea>` вне `finally` — при исключении в `execCommand` элемент утекает в `document.body`. (4) `csqttLink.ts:L24-L27 (isUsableHost)` блокирует только `127.0.0.1`/`::1`, пропуская `127.0.0.2` и невалидный IPv6 вида `":::"`.
- **Сценарий воспроизведения (Repro):** `parseCsqttLink('csqtt://pass@[:::]:46000')` возвращает объект вместо `null`; при выбросе в `document.execCommand('copy')` в DOM остаётся скрытый `<textarea>`.
- **Последствия:** Мелкие дефекты гигиены сборки, DOM-утечка при ошибке копирования, слабая валидация IPv6-хостов в `csqttLink`.
- **Целевое исправление:** Синхронизировать `package-lock.json`, импортировать `defineConfig` из `'vitest/config'`, обернуть `removeChild(ta)` в `finally`, и ужесточить `isUsableHost` (блокировать `127.0.0.0/8`, `0.0.0.0`, валидировать IPv6).
- **План теста:** Тесты в `clipboard.test.ts` (DOM чист при throw в `execCommand`) и `csqttLink.test.ts` (`[:::]` и `127.0.0.2` отклоняются).
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `wave3_arch_regressions.test.tsx :: BUG-234: package-lock.json version matches package.json; copyToClipboard finally cleanup; parseCsqttLink strict IPv4/IPv6`)

#### [BUG-235] (FE-OPS-023) — P3 | Architecture
- **Severity:** P3
- **Категория:** Architecture
- **Локация:** `frontend/src/components/ConnectionsViewer.tsx` (1391 LOC), `frontend/src/components/Header.tsx` (1002 LOC), `frontend/src/components/TaskManager.tsx` (884 LOC) + `as any` (`ConnectionsViewer.tsx:L453,463,541,578`, `ConfigEditor.tsx:L53,82,109,223,248`, `Diagnostics.tsx:L80,105`, `RulesViewer.tsx:L50,72`, `SelfDiagnosticsCard.tsx:L33,51,66`, `UpdateModal.tsx:L50,94,165`, `LogsViewer.tsx:L147,155`, `TaskManager.tsx:L114`, `TrafficGraph.tsx:L124`, `LoginModal.tsx:L43`, `PoliciesMap.tsx:L56`, `PolicyRoutingWarningBanner.tsx:L110,126`, `PresetCatalogModal.tsx:L114`)
- **Трассировка и первопричина:** 29+ использований `catch (e: any)` в компонентах (нарушает политику `0 as any` / strict typing) и 2 God-компонента `>= 1000 LOC` (`ConnectionsViewer.tsx`, `Header.tsx`).
- **Сценарий воспроизведения (Repro):** Поиск `catch (.*: any)` по `frontend/src/components/`.
- **Последствия:** Потеря строгой типизации ошибок и высокая когнитивная сложность поддержки.
- **Целевое исправление:** Заменить все `catch (e: any)` на `catch (e: unknown)` с единым хелпером `getErrorMessage(e)`; декомпозировать `ConnectionsViewer.tsx` (вынести парсер доменов + модалку `ForceProxyModal` + таблицу) и `Header.tsx` (вынести `ServiceStatusPopover` и `VersionPills`).
- **План теста:** `tsc --noEmit` + grep-проверка `0` вхождений `: any` / `as any` в `frontend/src/components/**/*.tsx`.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `wave3_arch_regressions.test.tsx :: BUG-235: zero catch (e: any) / : any / as any in frontend/src/components/*.tsx and getErrorMessage handles unknown values`)

#### [BUG-236] (FE-OPS-042) — P3 | Architecture
- **Severity:** P3
- **Категория:** Architecture
- **Локация:** `Whitelist.tsx:L59-60`, `WhitelistClassifierModal.tsx:L61,85,152`, `gaming/GamingDevicesSection.tsx:L75-157`, `gaming/GamingPresetsSection.tsx:L55,105,168`, `AdGuard.tsx` (1627L), `Dashboard.tsx` (1596L), `Whitelist.tsx` (1229L), `Devices.tsx` (1166L), `Gaming.tsx` (1165L)
- **Трассировка и первопричина:** Мёртвый хук `setServersListUnused`; 5 God-компонентов >1100 LOC; `WhitelistClassifierModal` закрывается во время `applying` и без `Escape`; dropdown `GamingDevicesSection` без outside-click/Escape; radio в `GamingPresetsSection` без `name`.
- **Сценарий воспроизведения (Repro):** См. трассировку и локацию выше.
- **Последствия:** См. трассировку и категорию дефекта.
- **Целевое исправление:** Удалить dead state, блокировать закрытие при `applying`, добавить outside-click/Escape/`name`, декомпозировать God-компоненты
- **План теста:** Backdrop click при `applying={true}` не закрывает `WhitelistClassifierModal`
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `wave3_arch_regressions.test.tsx :: BUG-236: WhitelistClassifierModal blocks close while applying; GamingDevicesSection outside-click/Escape; GamingPresetsSection radio name`)

#### [BUG-237] (FE-OPS-061) — P3 | Architecture
- **Severity:** P3
- **Категория:** Architecture
- **Локация:** `devices-whitelist.css` (1293L), `base-header.css` (1287L), `cards-servers.css` (1226L), `modals-editors.css` (1120L) + невалидный UTF-8 (CP
- **Трассировка и первопричина:** `devices-whitelist.css` (1293L), `base-header.css` (1287L), `cards-servers.css` (1226L), `modals-editors.css` (1120L) + невалидный UTF-8 (CP1251 байты в комментариях 5 CSS-файлов: `adguard.css`, `cards-servers.css`, `devices-whitelist.css`, `modals-editors.css`, `telemetry-settings-modals.css` и `U+FFFD` в `base-header.css`).
- **Сценарий воспроизведения (Repro):** См. трассировку и локацию выше.
- **Последствия:** См. трассировку и категорию дефекта.
- **Целевое исправление:** Перекодировать в валидный UTF-8 и разбить 4 монолита по доменам
- **План теста:** CI UTF-8 check + лимит LOC
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `wave3_arch_regressions.test.tsx :: BUG-237: all frontend/src/styles/*.css files are valid UTF-8 with zero U+FFFD replacement characters`)

#### [BUG-238] (BE-API-002) — P3 | DeadCode
- **Severity:** P3
- **Категория:** DeadCode
- **Локация:** `backend/src/api/clash_proxy.rs:85-88 (normalize_clash_path)`
- **Трассировка и первопричина:** Clippy `dead_code` #1. `pub fn normalize_clash_path(path: &str) -> String` вызывается только из unit-теста `regression_m02_normalize_clash_path_prevents_stream_bypass` (`clash_proxy.rs:824-830`), а production-хендлер `clash_proxy` (L124) использует `normalize_encoded_clash_path`.
- **Сценарий воспроизведения (Repro):** `cargo clippy --all-targets` -> warning: `function normalize_clash_path is never used`.
- **Последствия:** Нарушает zero-warnings policy, тест проверяет мёртвую функцию вместо реальной `normalize_encoded_clash_path`.
- **Целевое исправление:** Удалить `normalize_clash_path` и перевести тест `clash_proxy.rs:824-830` на `normalize_encoded_clash_path`.
- **План теста:** `cargo clippy --all-targets -- -D warnings` + `cargo test clash_proxy`.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `regression_m02_normalize_clash_path_prevents_stream_bypass`)

#### [BUG-239] (BE-API-003) — P3 | DeadCode
- **Severity:** P3
- **Категория:** DeadCode
- **Локация:** `backend/src/api/routing/gaming.rs:1649-1664 (build_ndm_netfilter_hook_content)`
- **Трассировка и первопричина:** Clippy `dead_code` #2. `pub(crate) fn build_ndm_netfilter_hook_content` вызывается только внутри `#[cfg(target_os = "linux")]` (`gaming.rs:578, 924`) и в `#[cfg(test)]` (`gaming.rs:1886`), но не имеет атрибута `#[cfg(any(target_os = "linux", test))]` (в отличие от соседних хелперов на L317, 341, 349, 622, 857).
- **Сценарий воспроизведения (Repro):** `cargo clippy` на Windows/macOS -> warning: `function build_ndm_netfilter_hook_content is never used`.
- **Последствия:** Warning при сборке/проверке на не-Linux хостах.
- **Целевое исправление:** Добавить `#[cfg(any(target_os = "linux", test))]` над `build_ndm_netfilter_hook_content` (`gaming.rs:1649`).
- **План теста:** `cargo clippy --all-targets -- -D warnings` на Windows и Linux.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `build_ndm_netfilter_hook_content gated with #[cfg(any(target_os = "linux", test))] (clippy clean)`)

#### [BUG-240] (FE-APP-016) — P3 | DeadCode
- **Severity:** P3
- **Категория:** DeadCode
- **Локация:** `frontend/src/utils/geo.ts:L1-L123`
- **Трассировка и первопричина:** Модуль имеет `fan-in = 0` в продакшен-коде (проверено поиском по всему `frontend/src/**`: импортируется только в `frontend/src/utils/geo.test.ts`), при этом содержит устаревшие удалённые гео-строки `DE: 'Германия'`, `GB: 'Великобритания'` (`L40, L42, L90-L91`).
- **Сценарий воспроизведения (Repro):** Поиск `utils/geo` по `frontend/src/` показывает 0 импортов в приложении.
- **Последствия:** Мёртвый код и наличие устаревших гео-констант в репозитории.
- **Целевое исправление:** Удалить `frontend/src/utils/geo.ts` и `frontend/src/utils/geo.test.ts`.
- **План теста:** `npm run build` и `npm test` проходят зелёными после удаления.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `wave3_arch_regressions.test.tsx :: BUG-240: dead frontend/src/utils/geo.ts and geo.test.ts remain deleted`)

#### [BUG-241] (FE-OPS-022) — P3 | DeadCode
- **Severity:** P3
- **Категория:** DeadCode
- **Локация:** `frontend/src/components/Help.tsx:L130`
- **Трассировка и первопричина:** Хардкод fallback-версии `{status?.version || '1.17.2'}` устарел (текущая ветка `v1.18.x`). При загрузке статуса пользователь видит устаревшую версию `1.17.2`.
- **Сценарий воспроизведения (Repro):** Открыть вкладку `Help` при `status = null`.
- **Последствия:** Недостоверная версия в справке.
- **Целевое исправление:** Заменить fallback `'1.17.2'` на `'—'`.
- **План теста:** Тест `Help.test.tsx` с `status={null}` проверяет отсутствие устаревшей версии.
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `wave3_arch_regressions.test.tsx :: BUG-241: Help component renders em-dash fallback instead of stale 1.17.2 when status is null`)

#### [BUG-242] (FE-OPS-055) — P3 | DeadCode
- **Severity:** P3
- **Категория:** DeadCode
- **Локация:** `frontend/src/components/Servers.tsx:L53,65,122,413,420`, `Settings.tsx:L228,545-556`
- **Трассировка и первопричина:** Мёртвые состояния/ветки (`poolOnly`, `_moreMenuOpen`/`moreMenuRef`, `__pool__`/`__static__`, `void`-заглушки `priorityTab`/`bsChain`) в God-компонентах (`Servers` 1317L, `Settings` 1094L).
- **Сценарий воспроизведения (Repro):** См. трассировку и локацию выше.
- **Последствия:** См. трассировку и категорию дефекта.
- **Целевое исправление:** Удалить мёртвый код и декомпозировать в хуки
- **План теста:** `tsc --noEmit` + vitest
- **Статус:** FIXED + TESTED (Wave 3, `@gatekeeper` #192/#197 — `wave3_arch_regressions.test.tsx :: BUG-242: dead state variables removed from Servers.tsx and Settings.tsx`)
