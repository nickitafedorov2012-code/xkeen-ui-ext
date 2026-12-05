# HANDOFF STATE — XKeen Route

## Последнее обновление: 2026-12-05 03:02 MSK

## Статус: [DONE] — Все 8 дефектов UI/UX и AdGuard Home исправлены, проверены тестами и визуальным аудитом

### Выполненные этапы [DONE]
1. **Вкладка «🩺 Диагностика»**: `frontend/src/styles/base-header.css` (компактные отступы `.tab`, fade `18px`, `padding-right: 12px` при скролле), `frontend/src/App.tsx` (порог `6px` + `ResizeObserver`).
2. **Тумблер «🛡️ AdGuard»**:
   - `backend/src/adguard/mod.rs`: `start_adguard_if_needed` (ошибка `service_action("start")` не проглатывается), увеличено окно опроса HTTP API (10×600 мс), автоопределение DNS-порта (`5353`/`5354`) и применение iptables.
   - `backend/src/adguard/service.rs`: `chmod +x` init-скрипта, предварительное лечение `AdGuardHome.yaml`, polling старта процесса до 3.5 с, синхронизация `cfg.adguard.enabled` в `apply_adblock_toggle` при незаблокированном выборе.
   - `frontend/src/components/Dashboard.tsx`: убран дубль префикса `Ошибка переключения` в тосте.
3. **Удаление Google Flow / Flow OK и блока «Google Flow & Gemini Labs» (п. 3 и п. 8)**:
   - `ServerList.tsx`, `ActiveServerBanner.tsx`, `Servers.tsx`, `Antigravity.tsx`, `App.tsx` (вкладка переименована в `Antigravity`), удалён `FlowRepairModal.tsx`.
4. **Вёрстка карточек серверов и модалки «Ссылка подключения»**:
   - `cards-servers.css`: `flex-wrap: wrap` для `.server-card-actions` и `.server-card-action-secondary`, удалён дубль `.share-qr-wrapper`.
   - `modals-editors.css` и `ShareNodeModal.tsx`: `grid-template-columns: 224px minmax(0, 1fr)`, QR `196×196`, `marginBottom: 14` под предупреждением, `flex-shrink: 0` для `.modal-header` / `.modal-footer`.
5. **Удалена кнопка «Исправить имена»**: `Servers.tsx`.
6. **Таблица устройств**: `Devices.tsx` (`Zapret: 110px`, `Игры: 110px`, `БС: 96px`, `Действия: 72px`) и `devices-whitelist.css` (`min-width: 1120px`, ширина `.device-whitelist-btn` `82px`).
7. **Игровой режим (Gaming Mode)**: `GamingPresetsSection.tsx` (`btn-primary` только на выбранном пресете, `btn-secondary` на невыбранных), `Gaming.tsx` и `GamingSmartSection.tsx` (замена `⚪` на 8px CSS-индикатор, `alignItems: 'start'` в полосе телеметрии).
8. **Попутные фиксы для 100% зелёных тестов**: `MultiWanCard.tsx` (null-safety для `per_wan`, `vk_steps`, `log_lines`), `backend/src/free_sub/embedded_vpn_seed.txt` (удалены 20 незашифрованных строк `security=none`).

### Верификация
- `npx tsc --noEmit`: 0 ошибок.
- `npx vitest run`: **416 passed, 0 failed** (включая новый `frontend/src/ui_ux_8fixes_regression.test.tsx`).
- `npm run build`: **успешно за 2.40 с**.
- `cargo test`: **979 passed, 0 failed** (включая 2 новых unit-теста AdGuard).
- Визуальный аудит 6 свежих скриншотов (`1366×900`) пройден лично через `read_file`.

### Следующий шаг [NEXT]
- Тестовый роутер `192.168.1.1` на момент прогона был недоступен (ping timeout); при подключении `192.168.1.1` можно проверить сборку и тумблер AdGuard на реальном железе.
- Ожидание разрешения пользователя на коммит и согласования версии (по умолчанию `v1.17.4-beta.9`).
