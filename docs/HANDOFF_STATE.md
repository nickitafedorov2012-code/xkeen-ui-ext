# HANDOFF STATE — XKeen Route

## Последнее обновление: 2026-12-04 22:40 MSK

## Статус: [IN_PROGRESS] — Исправление 2 багов VK-туннеля (stale error_code=960 и детектор GETCONF timeout для focsq), релиз v1.17.4-beta.7, деплой и живая проверка на 192.168.2.1

### Текущая задача [IN_PROGRESS]
- `backend/src/vkturn/health.rs`: очистка `last_error`/`error_source`/`error_reason` при запуске/перезапуске процесса `csqtt-client` и при старте супервизора.
- `backend/src/vkturn/tunnel.rs`: детектирование текстовых строк `focsq` о таймауте `GETCONF` (`GETCONF ... timeout` / `[GETCONF][RETRY]`) в `apply_log_line_with_source` с вызовом `note_getconf_silent(rt)`.
- `backend/src/vkturn/tests.rs`: анти-регрессионные тесты на оба исправления.
- Релиз `v1.17.4-beta.7`, сборка ARM64, деплой на `192.168.2.1` и живая проверка коннекта VK-туннеля.
