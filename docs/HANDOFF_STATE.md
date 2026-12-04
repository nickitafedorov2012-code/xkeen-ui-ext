# HANDOFF STATE — XKeen Route

## Последнее обновление: 2026-12-05 02:05 MSK

## Статус: [DONE] — Встроенный скриптовый авто-разгон скорости Multi-WAN + VK-туннель реализован и собран (ARM64 release)

### Выполненные этапы [DONE]
- **POSIX shell-скрипт замера**:
  - `backend/src/multiwan/scripts/wan_bench.sh`: замер по счётчикам ядра `/sys/class/net/*/statistics/rx_bytes` и `/proc/stat` (универсально по всем ядрам CPU), авто-фолбэк зеркал, `trap cleanup EXIT INT TERM` для убийства дочерних `curl`, вывод одной JSON-строки. Вкомпилирован через `include_str!` и разворачивается в `/tmp/xkeen-route/wan_bench.sh` + `/opt/share/xkeen-route/scripts/wan_bench.sh`.
- **Rust оркестратор авто-разгона**:
  - `backend/src/multiwan/autotune.rs`: фоновая задача (`AutoTuneManager`) с защитой от двойного старта, мгновенной отменой по `generation`, снимком и RAII-откатом, расчётом оптимальных весов (`compute_optimal_weights`), динамической лестницей VK-туннеля (`2×40 → 3×60 → 4×80 → 5×100 → 6×120`, продолжение пока `cpu_max_core_pct < 88%` и прирост `>= +5%`), автосозданием ссылок звонков VK через `api.vk.com/method/calls.start` и автоприменением по умолчанию (`auto_apply = true`).
  - `backend/src/multiwan/mod.rs`: подключён `pub autotune: Arc<autotune::AutoTuneManager>`.
  - `backend/src/api/multiwan.rs` и `backend/src/api/router.rs`: добавлены `GET /api/multiwan/autotune/status`, `POST /api/multiwan/autotune/start`, `POST /api/multiwan/autotune/cancel`, `POST /api/multiwan/autotune/apply`.
- **Веб-интерфейс (Zero-Touch UI)**:
  - `frontend/src/types.ts`: добавлены типы `AutoTuneStatus`, `WanBenchResult`, `DirectBenchResult`, `VkStepBenchResult`, `AutoTuneRecommendation`.
  - `frontend/src/components/settings/MultiWanCard.tsx`: блок «🚀 Авто-разгон и тест максимума скорости» с живым прогресс-баром (поллинг 1 раз/сек), таймером, лентой логов, мгновенным появлением результатов модемов/Direct/ступеней VK, автоприменением по умолчанию и кнопкой «⏹ Остановить».
- **Тесты и сборка**:
  - `cargo test multiwan`: **26 passed, 0 failed**.
  - `npx vitest run MultiWanCard.test.tsx`: **4 passed, 0 failed**.
  - `npm run build` (`tsc && vite build`): **успешно за 4.07 с**.
  - `cargo zigbuild --release --target aarch64-unknown-linux-musl`: **собран** (`backend/target/aarch64-unknown-linux-musl/release/xkeen-route`).

### Следующий шаг [NEXT]
- Ожидание команды пользователя: залить собранный ARM64-бинарник на `192.168.2.1` и прогнать встроенный авто-разгон вживую, либо делать коммит (с согласованием версии, по умолчанию `v1.17.4-beta.8`).
