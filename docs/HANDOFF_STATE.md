# HANDOFF STATE — XKeen Route UI/UX Swarm

## Последнее обновление: 2026-11-30 12:29 MSK

## Статус: [DONE] — Системное восстановление `Fastest` и `Fallback` (YAML + reload persistence + UI) реализовано и собрано

### Текущий шаг [DONE]
1. **`backend/src/routing/validator.rs` + `backend/src/routing/policy_routing.rs` + `backend/src/routing/iptables.rs`**:
   - Добавлена идемпотентная функция `ensure_auto_proxy_groups(yaml, cfg)` (создаёт `Fastest` (`url-test`, `tolerance: 50`, `lazy: true`) и `Fallback` (`fallback`, `lazy: true`), наполняет не-БС провайдерами и статическими узлами, ставит `DIRECT # xk-empty-use-fallback` при пустых провайдерах и добавляет `- Fastest` и `- Fallback` в `PROXY`).
   - Добавлена `ensure_active_providers_in_proxy_groups_for_cfg` для изоляции `free_wl` и `whitelist_providers` от `Fastest`/`Fallback`, и поправлена `apply_ignore_to_groups` в `policy_routing.rs`, чтобы не инжектить `include-all: true` при наличии `use:` без статических узлов и не ломать `# xk-empty-use-fallback`.
   - Вызовы встроены в `apply_routing_with_filters_and_default_ips` (работает и на `reconcile_startup_yaml`, и при добавлении подписок).
2. **`backend/src/mihomo.rs` + `backend/src/mihomo_tests.rs`**:
   - Добавлена `is_primary_selector_candidate`: выбор `Fastest` или `Fallback` в `PROXY` сохраняется после `reload_config` и рестарта панели, а `🛡️ Whitelist` по-прежнему остаётся на своём БС-сервере (`is_concrete_server_candidate`).
3. **`frontend/src/components/Servers.tsx` + `frontend/src/components/Servers.subscriptions.test.tsx`**:
   - `Fastest` и `Fallback` показываются сразу в основном списке серверов (наравне с `FREE-VPN`/`FREE-WL`, в т.ч. при включённом `Скрыть оффлайн`).
4. **Проверки после финальной правки**:
   - `npm --prefix frontend test -- --run`: **53 файла, 444/444** ✅
   - `npm --prefix frontend run build`: **built in 2.10s**, 0 ошибок TS ✅
   - `cargo test --manifest-path backend/Cargo.toml --quiet`: **953/953** ✅
   - `cargo zigbuild --manifest-path backend/Cargo.toml --release --target aarch64-unknown-linux-musl`: собран `backend/target/aarch64-unknown-linux-musl/release/xkeen-route` ✅

### Следующий шаг [DONE]
Выпущен коммит и тег `v1.17.4-beta.2` в ветку `dev` с обновлением `DEVELOPMENT.md`, `backend/Cargo.toml`, `backend/Cargo.lock` и `frontend/package.json` по согласованию с пользователем.

---

## Предыдущая история (выполнено ранее)
### Предыдущий шаг [DONE] — Все оставшиеся открытые пункты из `КОСЯКИ.md` закрыты и покрыты автотестами
Все выявленные остаточные проблемы из `КОСЯКИ.md` закрыты и проверены тестами:
1. `frontend/src/components/Devices.tsx` (`Devices.test.tsx`): переведены все оставшиеся английские строки (`Нет оффлайн устройств`, `и ещё N…`, `Выбрано: N`, `Сменить политику`, `Сменить сервер`, `Удалить`, `Отмена`, `мс`).
2. `frontend/src/components/zapret/AnalyticsSection.tsx`, `ZapretMainCard.tsx`, `Zapret.tsx`, `frontend/src/styles/light-theme-sections.css` (`Zapret.test.tsx`): добавлены семантические хуки светлой темы (`zapret-analytics-card`, `zapret-main-card`) с полными `[data-theme="light"]` переопределениями (убраны нечитаемые тёмные градиенты и светлый текст на белом фоне), статус `○ НЕ УСТАНОВЛЕН` при отсутствии Zapret и `HelpTip` на `NFQUEUE`, `--queue-bypass` и `UDP 443 DROP`.
3. `frontend/src/components/AdGuard.tsx` (`AdGuard.test.tsx`): удалена дублирующая кнопка `adguard-duplicated-btn`, статус `НЕТ IPTABLES ⚠️` перенесён на основной тумблер `adguard-protection-toggle`, скрыта мёртвая ссылка `Веб-панель AGH` при неустановленном AGH.
4. `frontend/src/components/Gaming.tsx` (`Gaming.test.tsx`): нижняя панель сохранения переведена с `position: sticky` и тёмного хардкода на обычную секцию с `var(--bg-elevated)`.
5. `frontend/src/styles/cards-servers.css` + `light-theme-base.css`: добавлены стили `.btn.danger` для красной кнопки сброса настроек в обеих темах.
6. `frontend/src/components/ConnectionsViewer.tsx` (`ConnectionsViewer.test.tsx`): зафиксирована стабильная ширина `minWidth: 162px` у кнопки `connections-group-apps-btn`.
7. `frontend/src/components/Servers.tsx`, `FailoverSection.tsx`, `WhitelistDetectorSection.tsx`, `SystemSettingsCards.tsx`: добавлены подпись/HelpTip к выбору колонок, `HelpTip` для `Flow`, `Пулы`, `Tier 1/2`, `Гистерезис`, `Порог изоляции`, фикс переноса `select` размера пула (`gridColumn: '1 / -1'`) и `ToggleSwitch` для `log_requests`.
- **Проверки**: `npm test -- --run` -> **444/444** (53 файла) ✅; `npm run build` -> **built in 2.10s**, 0 ошибок TS ✅.

### Следующий шаг [NEXT]
1. Завершить проверку `cargo test --quiet`.
2. При необходимости пересобрать ARM64-бинарник и залить на тестовый роутер `192.168.1.1` (требуется SSH-пароль root).
3. Дождаться разрешения пользователя на коммит и номера версии.

---

### Предыдущая история (выполнено ранее)
## Статус: [DONE] — Все 6 пунктов (1–4 + 5a, 5b, 6 + фикс validate_zapret_conf) исправлены, покрыты анти-регрессионными тестами и собраны под aarch64; для деплоя на 192.168.1.1 требуется пароль SSH

### Итоги реализации и проверок (пункты 5–6)
- **Пункт 5a (стартовый `config.yaml` без Zapret)**:
  - `backend/src/routing/iptables.rs`: `ensure_default_routing_rules`, `has_match_direct_catchall_without_zapret`, `apply_default_routing_rules_force`. При `!cfg.zapret.enabled`, отсутствии глобального БС и отсутствии пользовательских правил чистый шаблон с `- MATCH,DIRECT` автоматически инициализируется на `GEOIP,private,DIRECT,no-resolve`, `GEOSITE,category-ru,DIRECT`, `GEOIP,RU,DIRECT`, `MATCH,<PROXY>`, не затрагивая кастомные правила.
  - Вызовы подключены в `backend/src/main.rs` (`reconcile_startup_yaml`), `backend/src/api/system_ssh.rs` (`reset_settings`), `backend/src/api/zapret/presets.rs`, `backend/src/api/servers/subscriptions.rs`, `backend/src/api/servers/mod.rs`, `backend/src/free_sub/mod.rs`.
  - Добавлен endpoint `POST /api/routing/init-default-rules` (`backend/src/api/routing/devices.rs`, `backend/src/api/router.rs`).
- **Пункт 5b (устройства в политике `default` при наличии `xkeen`)**:
  - `backend/src/routing/policy_isolation.rs`: `find_xkeen_policy`, `PolicySummary`, `summarize_xkeen_policy`.
  - `backend/src/api/routing/devices.rs`, `backend/src/api/status.rs`, `backend/src/system.rs`: `policy_summary` в `/api/devices` и `/api/system/diagnostics`, `match_direct_without_zapret` в `/api/status` и `/api/system/diagnostics`.
  - `frontend/src/components/PolicyRoutingWarningBanner.tsx` + интеграция в `Dashboard.tsx`, `Devices.tsx`, `SelfDiagnosticsCard.tsx`, `types.ts`: предупреждение и 1-клик перевод текущего / всех активных устройств в `xkeen` (и 1-клик инициализация правил при `MATCH,DIRECT`).
- **Пункт 6 (ускорение `POST /api/devices/zapret-toggle`) + фикс `validate_zapret_conf`**:
  - `backend/src/zapret.rs`: `serialize_zapret_conf_with_adguard` (без лишнего чтения `config.json` с диска).
  - `backend/src/api/zapret/presets.rs`: `sync_zapret_conf_only` (пишет только `zapret.conf`, если `S51zapret` уже есть, и пропускает неизменённый файл), а также добавлена валидация `DEVICE_MODE`, `INCLUDED_IPS`, `INCLUDED_MACS` в `validate_zapret_conf`.
  - `backend/src/api/zapret/firewall.rs`: условная очистка таблиц `nat`/`ip6tables`/`mangle` в `remove_fw_rules`.
  - `backend/src/api/zapret/diagnostics.rs`: `schedule_zapret_reload_fw_with_runner` (single-flight коалесцирующий `reload-fw` в фоне, отклик API < 50 мс), поддержка батча `devices` в `toggle_device_zapret`.
  - `frontend/src/components/Devices.tsx`: кнопки батч-управления `Zapret ВКЛ` / `Zapret ВЫКЛ` в панели выбранных устройств.
- **Проверки (все зелёные после финальной правки)**:
  - `npm test -- --run`: **442/442** (53 файла) ✅
  - `npm run build`: **built in 2.95s**, 0 ошибок TS ✅
  - `cargo test --quiet`: **951/951** ✅
  - `cargo zigbuild --release --target aarch64-unknown-linux-musl`: собран `backend/target/aarch64-unknown-linux-musl/release/xkeen-route` (8 251 800 байт) ✅
  - Стенд `192.168.1.1`: HTTP API `:1001` доступен, SSH `:222` требует пароль `root` (без ключа), поэтому свежий бинарник на `192.168.1.1` ещё не залит.

### Текущий шаг [DONE]
Все правки кода и тесты завершены.

### Следующий шаг [NEXT]
1. Залить собранный бинарник на тестовый роутер `192.168.1.1` (при получении SSH-пароля/доступа от пользователя) и проверить пункты 5–6 вживую.
2. После проверки спросить разрешение на коммит и номер версии (например `v1.17.2-beta.6` или `v1.17.4` по согласованию с пользователем).

### Итоги правок и проверок
- **Паника `tokio-rt-worker` в `system.rs:246`**:
  - `backend/src/system.rs`: `acquire_netfilter_lock_blocking` защищён `block_in_place` при случайном вызове внутри multi-thread runtime + добавлен анти-регрессионный тест `test_acquire_netfilter_lock_blocking_does_not_panic_in_tokio_runtime`.
  - `backend/src/adguard/iptables.rs`: добавлены `apply_adguard_iptables_async`, `remove_adguard_iptables_async`, `remove_adguard_iptables_for_mihomo_config_async` через `spawn_blocking`.
  - Все async-вызовы переведены на `*_async` в `backend/src/main.rs`, `backend/src/adguard/mod.rs`, `backend/src/adguard/service.rs`, `backend/src/watchdog.rs`, `backend/src/api/system_ssh.rs`.
- **Установка AdGuard Home (`AdGuard.tsx` + `adguard/service.rs` + `safe_http.rs`)**:
  - `frontend/src/components/AdGuard.tsx`: передаётся `timeoutMs = 240_000` для `/adguard/install` и первичного `/adguard/service` (`start` при `!isInstalled`).
  - `backend/src/safe_http.rs` + `backend/src/adguard/service.rs`: добавлен `fetch_bytes_bounded_with_proxy` как fallback через локальный Mihomo-прокси (`127.0.0.1:7890` / `7892`) при сбое прямого CDN.
- **Zapret выключен по умолчанию и устройства не включены по умолчанию**:
  - `backend/src/config.rs`: `ZapretConfig::default()` имеет `enabled: false`, `device_mode: "selected"` (`included_devices: []`); старые `config.json` без `device_mode` сохраняют `"all_except_excluded"`.
  - `backend/src/zapret.rs`, `backend/src/api/zapret/diagnostics.rs`, `backend/src/api/zapret/firewall.rs`: поддержка `DEVICE_MODE`, `INCLUDED_IPS`, `INCLUDED_MACS` в `zapret.conf`, API и `S51zapret`.
  - `backend/src/api/status.rs`: `zapret.running` и `zapret_chain_active` проверяют реальный PID и установку (`zapret_installed && find_our_zapret_pid()`).
  - `backend/src/routing/iptables.rs`: явная проверка пустого/без-`rules:` `config.yaml` в `apply_routing_with_filters_and_default_ips`.
  - `frontend/src/components/Devices.tsx` + `DeviceRow.tsx`: отображение `Zapret ВЫКЛ` при `zapret_enabled: false` или в режиме `selected` без явного включения.
- **Косяки зафиксированы**: в `docs/REWORK_FIRST.md` (раздел «Находки стендовой проверки на тестовом роутере 192.168.1.1 (2026-11-30)»).
- **Проверки**:
  - `npm test -- --run`: **440/440** (53 файла) ✅
  - `npm run build`: **built in 3.30s** ✅
  - `cargo test --quiet`: **946/946** ✅
  - `cargo zigbuild --release --target aarch64-unknown-linux-musl` ✅
  - Деплой и проверка на тестовом роутере `192.168.1.1`: панель `xkeen-route` стабильно переживает рестарт при работающем `AdGuardHome` (порт 3000, DNS 5354, `iptables_active: true`), Zapret выключен (`installed: false, running: false, zapret_enabled: false`), YouTube без Zapret работает через `PROXY` (`🇳🇱 Нидерланды ADS`, HTTP 200 за 0.56 с), `DESKTOP-CQCUM2G` и `Xiaomi-17T-Pro` переведены в политику `xkeen`.

---

### Итоги фикса и проверок
- **Привязка подписок (`use:`)**:
  - `backend/src/routing/validator.rs`: `add_provider_to_proxy_groups` (поддержка `# use-disabled:`, `# xk-empty-use-fallback`, `# - id`, кастомной основной группы из `find_proxy_target_group` / `MATCH`, сохранение `include-all: true` + `exclude-filter:`) и `ensure_active_providers_in_proxy_groups`.
  - `backend/src/routing/policy_routing.rs` и `backend/src/routing/iptables.rs`: идемпотентный учёт `# include-all: true # xk-disabled-include-all` и вызов `ensure_active_providers_in_proxy_groups` внутри `apply_routing_with_filters_and_default_ips` (чинит старые конфиги при старте через `reconcile_startup_yaml` сразу после обновления до `v1.17.3`).
  - `backend/src/api/servers/subscriptions.rs` (`add_provider`) и `backend/src/api/servers/mod.rs` (`import_node`): автоматическая привязка добавленного/импортированного провайдера к `proxy-groups`.
  - `backend/src/api/servers/mod.rs` (`execute_server_switch_workflow` + `try_repair_missing_provider_group_wiring`): самолечение на лету при переключении сервера из активной подписки, если `use:` ещё не прописан.
  - `backend/src/mihomo.rs` (`find_primary_group`, `select_groups_to_switch`): приоритет `PROXY` / `Proxy` / пользовательского селектора над встроенным `GLOBAL`.
- **Версия и чейнджлог**: `backend/Cargo.toml`, `backend/Cargo.lock`, `frontend/package.json` → `1.17.3`; секция `## v1.17.3` добавлена в `DEVELOPMENT.md`.
- **Проверки**: `npm test -- --run` (**439/439**), `npm run build` (**built in 2.71s**, 0 ошибок), `cargo test --quiet` (**944/944**).

---

## Итоги сборки (предыдущий UI/UX Swarm)

| Прогон | Результат |
|--------|-----------|
| `npm test -- --run` (Vitest) | ✅ **439/439** тестов пройдено, 53 файла |
| `npm run build` (tsc + Vite) | ✅ **built in 2.48s**, 0 ошибок TS |
| `cargo test` (backend) | ✅ **940/940** тестов пройдено |

---

## Выполненные воркеры

| Воркер | Файлы | Тесты | Статус |
|--------|-------|-------|--------|
| `design-system` | `tokens.css`, `hig-primitives.css`, `HelpTip.tsx`, `ToggleSwitch.tsx`, `SegmentedControl.tsx`, `Icons.tsx`, `styles.css`, `light-theme-*.css` | 7/7 | ✅ DONE |
| `backend-fixer` | `antigravity.rs`, `api/router.rs`, `api/system_ssh.rs`, `api/tests.rs` | 3/3 | ✅ DONE |
| `shell-header` | `LoginModal.tsx`, `Header.tsx`, `App.tsx`, `MihomoCoreModal.tsx`, `UpdateModal.tsx`, `ConfigEditor.tsx`, CSS | 60/60 | ✅ DONE |
| `servers-ui` | `ShareNodeModal.tsx`, `ServerList.tsx`, `IgnoreListModal.tsx`, `SubscriptionsModal.tsx`, `ActiveServerBanner.tsx`, `Servers.tsx`, `OutboundGeneratorModal.tsx` | 17/17 | ✅ DONE |
| `devices-whitelist` | `Devices.tsx`, `DeviceRow.tsx`, `PoliciesMap.tsx`, `DeviceRoutingModal.tsx`, `DeviceScheduleModal.tsx`, `Whitelist.tsx`, `VkTurn.tsx`, `vkturn/*`, CSS | 82/82 + 20/20 | ✅ DONE |
| `dashboard-telemetry` | `TrafficGraph.tsx`, `Dashboard.tsx`, `ConnectionsViewer.tsx`, `RulesViewer.tsx`, `Diagnostics.tsx`, `SelfDiagnosticsCard.tsx` | 27/27 | ✅ DONE |
| `settings-help` | `FailoverSection.tsx`, `WhitelistDetectorSection.tsx`, `TaskManager.tsx`, `SystemSettingsCards.tsx`, `TrafficSummaryCard.tsx`, `MultiWanCard.tsx`, `SecurityCard.tsx`, `SwapManager.tsx`, `Help.tsx` | 34/34 | ✅ DONE |
| `modules-ui` | `Zapret.tsx`, `AdGuard.tsx`, `Gaming.tsx`, `XboxDns.tsx`, `Antigravity.tsx`, `FlowRepairModal.tsx`, `ZapretCoreModal.tsx`, CSS | 70/70 | ✅ DONE |
| `gatekeeper` (координатор) | `ui_ux_regression_fixes.test.tsx`, `Servers.subscriptions.test.tsx`, `Help.tsx`, `Servers.tsx`, `Zapret.tsx`, `SystemSettingsCards.tsx`, `XboxDns.tsx` — TS-фиксы | +2 баги → 439/439 | ✅ DONE |

---

## Исправления финального gatekeeper-прогона

1. **`ui_ux_regression_fixes.test.tsx:179`** — тест ожидал `'primary'` у кнопки «Активные», исправлено на `'active'` (реальный CSS-класс `ConnectionsViewer`)
2. **`Help.tsx:290`** — добавлен текст `Звонки ВКонтакте` в заголовок секции VK-туннель (требовался тестом `Servers.vk-call.test.tsx`)
3. **`Servers.tsx:66`** — `moreMenuOpen` → `_moreMenuOpen` (unused var TS6133)
4. **`Servers.tsx:880`** — `provider_id` → `provider` (несуществующее поле `ServerInfo`, TS2551)
5. **`SystemSettingsCards.tsx:6`** — удалён неиспользуемый `import ToggleSwitch` (TS6133)
6. **`XboxDns.tsx:5`** — удалён неиспользуемый `import HelpTip` (TS6133)
7. **`Zapret.tsx:891-892`** — `activeInfo`/`inactiveInfo` → `_activeInfo`/`_inactiveInfo` (unused params TS6133)
8. **`Servers.subscriptions.test.tsx`** — фикстуры: `ping_ms: null→0`, `pingHistory: Map→[]`, `jitterVal: null→0`, `liveTraffic: {direct}→null`, `speedResults: Map→{}`, `providersError: null→false`, `notify` добавлен в `ShareNodeModal`, `SubscriptionsModal` переписан через `as any` vars под новый интерфейс

---

## Следующий шаг (ожидает команды пользователя)

**ЖДЁМ явного разрешения на коммит и номер версии.**

Предлагаемая версия: `v1.17.2-beta.6` (следующая за текущей `v1.17.2-beta.5` из `package.json`).

Перед коммитом нужно:
- Получить явную команду пользователя «приступай к коммиту» + номер версии
- Написать «Что нового» в `DEVELOPMENT.md`
- `git commit` → `git tag vX.Y.Z` → `git push` → GitHub Release

---

## Правила (неизменны)

- Роутер для тестов: `192.168.1.1` (Ethernet), основной `192.168.2.1` — только по прямой команде
- Запрет смены паролей абсолютный
- Запрет gemini-3.8-flash-* — только Hydrogen
- Коммит только с явного разрешения + номер версии
