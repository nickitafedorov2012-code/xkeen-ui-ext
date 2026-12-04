# HANDOFF STATE — XKeen Route

## Последнее обновление: 2026-12-04 20:50 MSK

## Статус: [IN_PROGRESS] — Этап 7: Ожидание доступности тестового роутера `192.168.1.1` (порты 222 и 1001 недоступны)

### Базовое состояние (НЕ откатывать!)
- В рабочей копии сохранены проверенные на `192.168.1.1` незакоммиченные правки разделения переключателей «Трекеры» (`torrent_trackers_mode`) и «Торренты и P2P» (`torrent_mode`). Они войдут в общий релиз `v1.17.4-beta.6`.

### Выполненные этапы [DONE]
- **Этап 1 [DONE]**: Ядро `focsq` v2.5.0 ARM64 собрано (`C:\Users\internet\.gemini\antigravity\brain\df476f0a-86cd-410c-a501-6a4f30105c51\scratch\focsq-out\csqtt-client-linux-arm64`, 9 138 408 байт, `SHA256=f932908445e8ee8441d86966dd6482761cc0f615ebde140aa1f22b4123666220`), `SHA256SUMS` и `LICENSE-focsq.md` готовы. `scripts/csqtt-router-patch/focsq-router.patch`, `scripts/build-csqtt-core.sh`, `.github/workflows/csqtt-core.yml` обновлены; `gooby_lua_stub.rs` удалён.
- **Этап 2 [DONE]**: `backend/src/config.rs` (`VkTurnProfile`, `VkTurnSubscription`, миграция, `device_id`, `normalize_vkturn_power`).
- **Этап 3 [DONE]**: `backend/src/vkturn/{mod,auth,subscriptions,tunnel,health}.rs`.
- **Этап 4 [DONE]**: `backend/src/api/{vkturn,router,system_ssh}.rs`, `backend/src/transaction.rs`, `backend/src/vkturn/tests.rs` — 963/963 бэкенд-тестов зелёные.
- **Этап 5 [DONE]**: `frontend/src/types.ts`, `frontend/src/api.ts`, `frontend/src/components/VkTurn.tsx` + `frontend/src/components/vkturn/{BanDisclaimerModal,VkTurnHeader,VkTurnProfilesTab,VkTurnAuthTab,VkTurnCoreSettingsTab,VkTurnLogsTab,vkturnHelpers}.ts(x)` + `VkTurn.test.tsx` — 407/407 фронтенд-тестов зелёные, `npm run build` успешен.
- **Этап 6 [DONE]**: Визуальный аудит 6 скриншотов всех 4 под-вкладок и `BanDisclaimerModal` выполнен через `read_file` (10/10, без наплывов/обрезаний/ошибок консоли). ARM64 панель `backend/target/aarch64-unknown-linux-musl/release/xkeen-route` собрана (`cargo zigbuild`, exit code 0).

### Текущий шаг [IN_PROGRESS]
- **Этап 7**: Тестовый роутер `192.168.1.1` недоступен по SSH (222) и HTTP (1001). По правилу 1 работа приостановлена до ответа пользователя (на `192.168.2.1` тесты запрещены).

### План следующих этапов [NEXT]
- Этап 7: Заливка `csqtt-client-linux-arm64` и `xkeen-route` на `192.168.1.1` (с `.bak`) и живая проверка.
- Этап 8: Релиз ядра `focsq-core-30bcdcb`, коммит и релиз `v1.17.4-beta.6` (с обновлением сидов/ссылок и `DEVELOPMENT.md`), обновление `192.168.2.1` (ТОЛЬКО после явного подтверждения пользователя).
