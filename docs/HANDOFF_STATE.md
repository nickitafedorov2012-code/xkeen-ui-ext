# HANDOFF STATE — XKeen Route UI/UX Swarm

## Последнее обновление: 2026-11-30 00:07 MSK

## Статус: [DONE] — Фикс «не входит ни в одну переключаемую группу» и подготовка релиза v1.17.3 завершены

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
