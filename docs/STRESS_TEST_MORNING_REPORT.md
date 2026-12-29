# XKeen Route — Утренний отчёт по полному стресс-тесту и укреплению системы

**Дата:** 2026-12-29  
**Ветка:** `dev` (без `git commit` и без `git push` — ожидает вашего решения по версии)  
**Основной роутер `192.168.2.1`:** не затрагивался (0 обращений)  
**Вычислительный ПК `hermes-pc` (`192.168.2.118`):** был выключен ночью (не ответил на ping, SSH и Wake-on-LAN); все проверки и сборка `aarch64-unknown-linux-musl` выполнены в однопроцессном безопасном режиме (`-j 2`, Zero BSOD) локально.  
**Тестовый роутер `192.168.1.1` (`KN-3811`, KeeneticOS 5.1.10):** доступен, создан и проверен бэкап `xr-20261229-100738-901`, выкатана свежая бета-сборка, прогнан живой стресс-тест API и браузерный визуальный аудит.

---

## 1. Прогнанные сценарии стресс-теста и аудита

1. **Аварии точки доступа, модема и WAN (Zero-Touch Auto-Recovery):**
   - Кратковременный отвал WAN/модема на 5 с, серия из 10 обрывов подряд (flapping), длительный обрыв 10+ мин и возврат сети, переходы ТСПУ (полный интернет ↔ белые списки), смена IP/шлюза.
   - Аудит защиты от ложного карантина (`SERVER_QUARANTINE`, `WATCHDOG_DEAD_NODES`, пулы `free_vpn`/`free_wl`) и шторма ретраев в фоновых циклах (`failover`, `free_sub`, `vkturn`, `bot`, `PING-AUTO`, `antigravity`, `override_sync`, `multiwan`).
2. **Каскадные переключения, атомарность и порядок блокировок (`I3`):**
   - Конфликтующие переключения серверов, БС (`XKEEN_BS`), Игрового режима (`XKEEN_GAMING`), `Zapret` (`S51zapret`), `AdGuard Home` (`53 -> 5353`), `vkturn`, доменов и политик.
   - Проверка порядка локов (`config_lock -> routing_lock -> zapret_lock -> speedtest_lock`), отсутствия удержания `RwLock` через `.await`, отката при частичных сбоях `ConfigTx` / `iptables` / `S51zapret` / `AdGuard`.
3. **Сквозная правдивость состояния, кэши, утечки и защита флеша:**
   - Проверка `watchdog.rs` на авто-восстановление `mihomo`, `nfqws`, `AdGuardHome`, `XKEEN_BS`, `XKEEN_GAMING`, `XKEEN_ADGUARD`.
   - Аудит инвалидации `PROXIES_CACHE`, `PING_CACHE`, `OVERRIDE_CACHE`, верхних лимитов всех коллекций в RAM, перехвата зомби-процессов (`child.wait().await`) и полного отсутствия скрытых записей на флеш из GET-хэндлеров.
4. **Живой нагрузочный стресс-тест на тестовом роутере `192.168.1.1:1001`:**
   - 40 параллельных GET-запросов (4× по 10 эндпоинтам, 20 воркеров) с проверкой `config.json` mtime/SHA256 до и после, проверкой `VmRSS` и `/proc/<pid>/fd`, и >120 сек непрерывного аптайма после рестарта `S99xkeen-route`.
5. **Стресс-тест фронтенда, обрывов связи, Rapid Toggle Race и 60 FPS / CLS:**
   - Аудит и правка всех гонок тумблеров, отмен `AbortController` при обрыве Wi-Fi/502/504, лишних ререндеров React, тяжёлых списков, GPU-композитных CSS-анимаций и `tabular-nums`.
   - Живой браузерный визуальный и layout-shift аудит всех вкладок на `http://192.168.1.1:1001/` (`1440×900`) с личной проверкой каждого скриншота.

---

## 2. Все найденные и устранённые баги, гонки и UI-дефекты

### A. Аварии WAN, ложный карантин и шторм ретраев (Backend)
| ID / Файл | Что ломалось | Как исправлено |
|---|---|---|
| **WAN-01 / WAN-13** `backend/src/free_sub/mod.rs` | `check_free_sub_stall_watchdog` каждые 5 с при отвале WAN выжигал весь пул `free_vpn`/`free_wl`, а `WATCHDOG_DEAD_NODES` не имел TTL и не сбрасывался при возврате сети; 10-мин cooldown блокировал refill после возврата WAN. | Закрыто проверками `!is_service_stopped()` и `is_wan_online_cached()` + повторная live-проверка `is_wan_online` перед блэклистом; `WATCHDOG_DEAD_NODES` получил TTL 600 с, лимит 256 записей и сброс на событии `WAN_RECOVERY`; `spawn_one_click_connect` блокируется в офлайне; cooldown refill сбрасывается при возврате WAN. |
| **WAN-02 / WAN-05 / WAN-12** `backend/src/failover/mod.rs`, `scoring.rs` | `run_device_check` вообще не проверял WAN и отправлял живые серверы в карантин; в `run_check` была TOCTOU-гонка перед 5 точками карантина; `is_wan_online` последовательно блокировал поток на 4.5 с без backoff. | Введён общий `WanMonitor` (`is_wan_online_cached`, `set_wan_online_cached`, `subscribe_wan_recovery`) с параллельными пробами (≤1.5 с); все точки карантина переведены на `quarantine_if_wan_online`; добавлен backoff 10→20→30 с и дедупликация офлайн-логов. |
| **WAN-03** `backend/src/watchdog.rs` | В `spawn_mihomo_health_monitor` после 1-й неудачной попытки рестарта `iptables_cleaned = true` навсегда делал `can_attempt_mihomo_restart` мёртвым кодом. | Одноразовая очистка `emergency_cleanup_full_tunnel_rules` отделена от повторяющихся рестартов `can_attempt_mihomo_restart` с backoff. |
| **WAN-04 / WAN-07** `backend/src/vkturn/health.rs` | Сетевые ошибки при отвале WAN триггерили `AccountSafetyBreaker` и блокировали `vkturn` на 30 минут без пробуждения; флаппинг переводил на TCP на 2–4 ч; `paused_by_probe` крутил 3 HTTPS-пробы каждые 10 с без backoff. | Сетевые ошибки (`error_source == "network"`) и офлайн исключены из `record_auth_failure`; перед `record_flapping` и UDP→TCP fallback проверяется доступность WAN/VK; добавлен backoff `10s -> 30s -> 60s` и мгновенное пробуждение по `subscribe_wan_recovery()`. |
| **WAN-06** `backend/src/failover/probe.rs`, `mod.rs` | Детектор БС одновременно пинговал РФ и зарубеж (ложные срабатывания при флапе), слепо переключал на БС при отказе всех узлов и не сбрасывал `DETECTOR_STATE` при Smart Restore. | Сначала проверяются домашние маяки, затем зарубежные узлы с перепроверкой при 100% отказе; отмена слепого БС-переключения при падении WAN; сброс `DETECTOR_STATE` в `Normal` при Smart Restore. |
| **WAN-08** `backend/src/bot.rs` | Цикл Telegram-бота крутил запросы каждые 4–5 с без backoff и спамил логи при офлайне. | Добавлен экспоненциальный backoff `4s -> 8s -> 16s -> 30s -> 60s`, проверка WAN/остановки сервиса, пробуждение по `subscribe_wan_recovery()` и дедупликация логов. |
| **WAN-09** `backend/src/main.rs` | При отвале WAN на старте `override_sync` и `mobile_sub` не восстанавливались часами/днями. | Добавлены dirty-флаги и авто-догон по событию `subscribe_wan_recovery()`. |
| **WAN-10** `backend/src/antigravity.rs` | Единичный 5-секундный сбой (`fails == 1`) сносил правила Keenetic и писал в NVRAM. | Пропуск отката при офлайне WAN; откат только при `fails >= 3` (`"error"`). |
| **WAN-11** `backend/src/mihomo.rs` | `PING-AUTO` каждые 30 с запускал до 24 прокси-проб при офлайне/остановленном сервисе. | Пропуск при `!is_wan_online_cached()` или остановке сервиса + backoff `60s -> 300s` при 100% провале. |
| **WAN-14** `backend/src/watchdog.rs` | В офлайне таймаут `probe.test` мог снять `XKEEN_ADGUARD` iptables для внешнего AdGuard. | При офлайне WAN и живом процессе/HTTP API AdGuard правила `XKEEN_ADGUARD` сохраняются. |
| **WAN-15** `backend/src/multiwan/mod.rs` | При выключенном Multi-WAN `discover_wans` всё равно дергал RCI/ip каждые 4 с. | Интервал при выключенном Multi-WAN снижен до 30 с; тяжёлые пробы вынесены из-под `self.runtime.lock()`. |

### B. Атомарность переключений, дедлоки и порядок блокировок (Backend)
| ID / Файл | Что ломалось | Как исправлено |
|---|---|---|
| **Atomicity #1** `backend/src/watchdog.rs` | Классический ABBA-дедлок: `spawn_zapret_monitor` держал `zapret_lock` при вызове `ConfigTx::begin` (`config_lock -> routing_lock`), а `diagnostics.rs` брал `config_lock -> zapret_lock`. | `_zapret_guard` освобождается строго ДО `disable_zapret_after_failed_starts` (соблюдён инвариант `I3`). |
| **Atomicity #2** `backend/src/api/routing/gaming.rs` | 10-секундный самодедлок `flock(/tmp/xkeen-netfilter.lock)`: `sync_whitelist_full_tunnel` держал `_nf_lock` при запуске `040-adguard.sh` с тем же `flock`. | `_nf_lock` освобождается строго ДО запуска `040-adguard.sh`. |
| **Atomicity #3 / #4 / #13** `backend/src/main.rs`, `watchdog.rs`, `api/dns_adguard.rs`, `adguard/iptables.rs` | Сторожи убивали `nfqws`/`AdGuardHome` в середине включения; частичный сбой AdGuard оставлял `53->5353` на мёртвом порту (DNS-блэкаут); правило `53->5353` вставало выше `-j RETURN`; при выключенном AdGuard `ConfigTx` открывался каждые 6 с. | Введён `ADGUARD_LOCK` (`LazyLock<Mutex<()>>`); очистка сирот Zapret и AdGuard-сторож сериализованы и перечитывают `cfg` под локом; компенсирующий откат `set_protection` + iptables при ошибке `ConfigTx`; `INPUT ACCEPT` ставится строго ДО `PREROUTING REDIRECT`; DNS-правила в `XKEEN_BS`/`XKEEN_GAMING` ставятся ПОСЛЕ `-j RETURN`; YAML сканируется до `ConfigTx`. |
| **Atomicity #5 / #10** `backend/src/api/routing/{gaming,whitelist,devices}.rs` | Ошибки `iptables`/`ipset` молча глотались с `Ok(())`; `tx.commit()` шёл ДО применения iptables; `set_ignore` возвращал HTTP 200 после отката `ConfigTx`. | Ненулевой выход `sh` возвращает `Err` (с `timeout(15s)` + `kill_on_drop`); единый `_nf_lock` на пару gaming+whitelist и на `emergency_cleanup_full_tunnel_rules`; `sync_full_tunnel_modes` выполняется ДО `tx.commit()` с откатом при ошибке; `set_ignore` возвращает `api_err` при откате. |
| **Atomicity #6** `backend/src/api/zapret/{presets,diagnostics}.rs` | Вызовы `S51zapret` не имели таймаута и `kill_on_drop`; `toggle_device_zapret` и `schedule_zapret_reload_fw` писали файлы без `zapret_lock`; `ZapretFilesSnapshot::restore` сбрасывал права `+x` (`0o755`) у `S51zapret`; слепой `kill -9 $(pidof ...)`. | Введён `run_s51_zapret_bounded` (20 с + `kill_on_drop(true)`); все записи файлов/fw сериализованы под `zapret_lock` + `CURRENT_OPERATION_STATE`; восстановление прав `0o755` при откате; безопасное завершение только через `find_our_zapret_pid()`. |
| **Atomicity #7 / #14** `backend/src/api/servers/{mod,subscriptions}.rs`, `failover/switcher.rs` | Параллельные переключения серверов интерливились; `handle_whitelist_transition` глотал ошибки `ConfigTx`; `repair_flow` читал устаревший `cfg`; `delete_provider` удалял захардкоженный путь. | Введён `SERVER_SWITCH_LOCK`; `handle_whitelist_transition` возвращает `Result<(), String>` с откатом селектора Mihomo; перечитывание свежего `cfg_snapshot` в `repair_flow`; проверка `switch_flow_server` до сохранения; путь провайдера выводится из `mihomo.config_path`. |
| **Atomicity #8** `backend/src/antigravity.rs`, `backend/src/multiwan/autotune.rs` | Удержание `RwLock` через `.await` (`client.write_all` и `tokio::time::sleep(600ms)`). | Гарды `RwLock` освобождаются строго до `.await`. |
| **Atomicity #9** `backend/src/transaction.rs`, `backend/src/mihomo.rs` | `ConfigTx::apply_disk_files` писал файлы до валидации; `reload_config` блокировал `ConfigTx` до 143 с и вызывал `auto_heal` даже при ошибке; после релоада терялись селекторы `🎮 Gaming`, `Google AI` и `AUTO-DEVICE-*`. | Валидация перенесена ДО записи на диск; бюджет таймаута `reload_config` ограничен (20 с + 10 с retry), `auto_heal` пропускается при `Err`; расширено восстановление селекторов после релоада. |
| **Atomicity #11 / #12 / #15** `backend/src/api/vkturn.rs`, `api/domains.rs`, `main.rs` | Перезапись `cfg.vkturn` целиком; гонки `override_sync` старыми снапшотами; `update_geo_databases` без `routing_lock` и без отката `geoip.dat`; инверсия порядка освобождения в `ConfigRoutingGuard`. | Поэлементный патч `apply_save_vkturn_config_patch` внутри `commit_vkturn` + `config_update_lock` в `install_core`; `spawn_override_sync_latest` под `OVERRIDE_BG_LOCK`; `atomic_swap_geo_pair` + `routing_lock`; поля `ConfigRoutingGuard` переставлены (`_routing` освобождается раньше `_config`). |

### C. Правдивость статусов, кэши, утечки, защита флеша и Linux-сборка (Backend)
| ID / Файл | Что ломалось | Как исправлено |
|---|---|---|
| **Desync #1** `backend/src/api/zapret/{diagnostics,presets}.rs`, `main.rs` | `GET /api/zapret/analytics` и `GET /api/zapret/update/check` писали `config.json` на флеш роутера. | Оба GET-эндпоинта переведены строго в RAM (`ZAPRET_PERIOD_SAVED_BYTES` сбрасывается на диск только при shutdown/stop; `ZAPRET_UPDATE_RAM_CACHE` с TTL 30 мин). Подтверждено на живом `192.168.1.1`. |
| **Desync #2 / #3 / #6** `backend/src/watchdog.rs`, `api/status.rs`, `api/zapret/presets.rs`, `api/dns_adguard.rs` | Watchdog не восстанавливал слетевшие `XKEEN_BS`/`XKEEN_GAMING` при живом Mihomo; `zapret_chain_active` проверял только PID без iptables; `get_zapret_status` скрывал сиротский `nfqws`; `adguard_status` не сообщал состояние DNS-листенера. | Добавлена периодическая проверка и авто-восстановление `XKEEN_BS`/`XKEEN_GAMING` в `watchdog.rs`; реальная проба `mangle`+`NFQUEUE` в `status.rs`; честные поля `running`/`iptables_active`/`orphaned` и `dns_listener_ok`/`adguard_down`. |
| **Desync #4 / #5 / #7 / #8 / #9 / #10** `backend/src/mihomo.rs`, `override_sync.rs`, `traffic.rs`, `auth.rs`, `watchdog.rs`, `vkturn/health.rs`, `multiwan/autotune.rs` | `PING_CACHE` не инвалидировался и не имел жёсткого лимита; `override_cache`/`active_schedules` игнорировали `is_flash_protected_storage()`; неограниченный рост `OVERRIDE_CACHE`, `CACHED_AUTO_CDNS`, `PROVIDER_TRAFFIC_DELTAS`, `FAILED_LOGIN_ATTEMPTS`; чтение `AdGuardHome.yaml` каждые 6 с; `child.kill()` без `child.wait()`. | `invalidate_ping_cache()` + жёсткий лимит 512; flash-safe пути + dirty-check + pruning и лимиты (`512`, `128`, `2048`) на все коллекции; троттлинг `heal_adguard_live_config_for_mode`; явный `child.wait().await` после `child.kill().await`. |
| **Linux-only / Compile Fixes** `backend/src/direct_traffic.rs`, `config.rs`, `override_sync.rs`, `routing/policy_isolation.rs`, `vkturn/{subscriptions,tunnel}.rs`, `api/backups.rs`, `auth.rs`, `subscription_parser.rs` | В ходе `aarch64-unknown-linux-musl` и `clippy --all-targets` вскрыты и устранены: неинициализированная `s` в Linux-ветке `direct_traffic.rs:175`, функции под `#[cfg(test)]` вызываемые из bin, сырой литерал в `vkturn/tunnel.rs`, 3 `unused_must_use` и все clippy-предупреждения. | Все исправлены корневыми правками без `#[allow]`. |

### D. Фронтенд: обрывы Wi-Fi, Rapid Toggle Race, 60 FPS и CLS
| Область / Файлы | Что ломалось | Как исправлено |
|---|---|---|
| **Rapid Toggle Race** `api.ts`, `Dashboard.tsx`, `Gaming.tsx`, `GamingSmartSection.tsx`, `AdGuard.tsx`, `Servers.tsx`, `ServerList.tsx`, `Zapret.tsx` | Быстрые клики по тумблерам слали параллельные несериализованные POST; `toggling*` снимался до `refresh()`; кнопка «Подключить» не блокировалась при переключении; `handleToggleProtection` брал устаревший closure `status`. | Добавлена очередь `enqueueApiMutation(key, task)` в `api.ts`; per-ID ref-локи, `disabled` до завершения `await refresh?.()`, монотонные `reqId` и оптимистичный откат при ошибке; функциональный `setStatus(prev => ...)`. |
| **Обрывы Wi-Fi / 502 / 504 / WS** `App.tsx`, `Header.tsx`, `Dashboard.tsx`, `MultiWanWidget.tsx`, `FleetBanner.tsx`, `Whitelist.tsx`, `Gaming.tsx`, `VkTurn.tsx`, `LogsViewer.tsx`, `ConnectionsViewer.tsx`, `RulesViewer.tsx`, `TaskManager.tsx` | Поллинг без `AbortController` забивал пул соединений и задерживал баннер офлайна на 30 с; `MultiWanWidget`/`FleetBanner` не имели `inFlight`/`document.hidden`; частичный 502 стирал списки устройств/серверов; при сбое `/adguard/diagnostics` `iptables_redirect_active` становился `true`; `LogsViewer` терял строки при реконнекте WS. | `AbortController` + короткие таймауты (4.5–8 с) во всех поллах; `inFlight` + `document.hidden`; сохранение прошлых данных при частичных ошибках (`Promise.allSettled`); честный fallback `false` при ошибке AdGuard diagnostics; статус-бейджи разрыва WS/полла и HTTP catch-up `logs?lines=100` при переподключении WS. |
| **60 FPS / Ререндеры / Тяжёлые списки** `App.tsx`, `Header.tsx`, `Dashboard.tsx`, `TrafficGraph.tsx`, `Devices.tsx`, `DeviceRow.tsx`, `LogsViewer.tsx`, `ConnectionsViewer.tsx`, `RulesViewer.tsx`, `Whitelist.tsx`, `ActiveServerBanner.tsx` | Тики статуса/трафика сбрасывали `memo(DeviceRow)` и перерисовывали всё дерево; `TrafficGraph` делал 10 `setState` за тик и пересчитывал SVG на каждый `mousemove`; рендер тысяч строк без пагинации; дублированный скрытый `<select>` в `DeviceRow`. | `React.memo` + стабильные `useCallback`; единый батч `graphState` + `useMemo` SVG-путей отдельно от hover + изоляция VPS↔БС; пагинация (`PAGE = 50/100`) для `Devices`, `Whitelist`, `ConnectionsViewer`, `RulesViewer`; `useMemo` фильтрации/подсчёта логов + rAF-скролл; удалён дубликат `<select>`. |
| **CSS-анимации, CLS и утечки** `base-header.css`, `telemetry-graph-tiles.css`, `styles.css`, `Zapret.tsx`, `TrafficGraph.tsx`, `utils/jitter.ts` | Бесконечные `box-shadow`/`background-position` keyframes, `transition: all`, `left` на hover-линии, скачки ширины цифр, неограниченный рост `xr_pings_*` в storage. | Композитные `::after` `opacity`/`transform` анимации, `transform: translateX(...)`, `tabular-nums` + `min-width` (`72px` `.badge-val`, `50px` `.ping`), LRU-лимит 20 серверов в `jitter.ts`, очистка всех `setTimeout` при unmount. |
| **Базовые ошибки сборки** `Settings.tsx`, `Zapret.tsx`, `wave1_styles_ops.test.ts`, `TaskManager.test.tsx` | `npm run build` падал на 3 ошибках TS; `npm test` падал на 2 тестовых файлах. | Все ошибки TS и тестовые регрессии полностью устранены. |

---

## 3. Новые автотесты и результаты прогонов (100% GREEN)

- **Frontend (`npm test`):** **63/63 файла, 493/493 теста PASSED** (было 448/451 с 3 падениями; добавлено 42+ новых анти-регрессионных теста, включая `toggles_resilience_perf.test.tsx` и `phase2_lists_css_anti_regression.test.tsx`).
- **Frontend (`npm run build`):** `tsc && vite build` — **EXIT 0** (0 ошибок, 0 предупреждений, свежий бандл `index-C2-iuoJg.js`, `index-D7KqYDD9.css`).
- **Backend (`cargo test -j 2 --offline -- --test-threads=4`):** **1262 passed; 0 failed; 0 ignored; 0 warnings** (включая новые регрессионные тесты по `WAN-01..13`, `Atomicity #2/#4/#5/#7/#8/#9/#10/#11/#12`, `Desync #1..8` в `failover/tests.rs`, `free_sub/mod.rs`, `bot.rs`, `antigravity.rs`, `mihomo_tests.rs`, `transaction.rs`, `watchdog.rs`, `override_sync.rs`, `traffic.rs`, `auth.rs`, `api/status.rs`, `api/dns_adguard.rs`, `api/routing/{gaming,devices}.rs`, `api/servers/mod.rs`, `api/domains.rs`, `api/vkturn.rs`, `vkturn/health.rs`, `main.rs`).
- **Backend (`cargo clippy --all-targets -j 2 --offline`):** **EXIT 0** (0 ошибок; устранены все `await_holding_lock`, `unused_must_use`, `too_many_arguments`, `large_enum_variant`, `while_let_loop`, `question_mark`).
- **Cross-Compile (`cargo zigbuild --release --target aarch64-unknown-linux-musl`):** **EXIT 0**, `14,872,344` байт (`14.18 MB`), SHA256 `6d9a7ed7e72666c1dc9752478764d138fa47c74ade70d1cd5a224be82ffc8d38`.
- **Живой стресс-тест на `192.168.1.1:1001`:**
  - Бэкап панели: `xr-20261229-100738-901` (проверен через `GET /api/backups`), бэкап бинарника `/opt/sbin/xkeen-route.pre-beta.bak`.
  - Стабильность PID `29914`: >120 сек непрерывного аптайма, 0 паник, 0 неожиданных `[SHUTDOWN]`, RAM `9.6 MB`, FD `38`.
  - 40 параллельных GET-запросов: `1,235 ms`, **0 HTTP 5xx, 0 таймаутов, 0 дедлоков**.
  - **Защита флеша подтверждена инструментально:** `config.json` mtime (`2026-12-29 05:41:29 +0000`) и SHA256 (`59cbb2538c2e703a87772260e19258d4fb7215adc8b0fb539f256f2e4e05da44`) **на 100% не изменились** после всех 40 GET-запросов (включая `/api/zapret/analytics` и `/api/zapret/update/check`).

---

## 4. Результаты визуального и Layout/FPS-аудита фронтенда (`http://192.168.1.1:1001`, `1440×900`)

Все вкладки (`Дашборд`, `Серверы`, `Устройства`, `Zapret`, `AdGuard`, `Диагностика`, `Настройки / Логи`) открыты в живом браузере, сняты скриншоты и **лично проверены поэлементно**:
- **Ошибки консоли / сети:** `0` JS-ошибок, `0` HTTP 4xx/5xx.
- **Стабильность макета (CLS):** `maxShiftPxOver2s = 0 px` при живых тиках телеметрии (0 горизонтального скролла на `1440×900`, 0 `undefined`/`NaN`, 0 наплывов и дублей).
- **Строго 2 канала трафика:** на Дашборде отображаются ровно `🟢 Прямой` и `🟣 БС` (при активном `VK-туннель [БС]`), плашки VPS отсутствуют, подмены скорости нет.
- **Правдивость бейджей:** `Zapret 2 v1.0.6` в шапке нейтральный тёмный (НЕ зелёный, т.к. `running: false`), `AdGuard` — `ВЫКЛ`, вкладки `Zapret` и `AdGuard` честно показывают `🔴 Не установлен`.

### 2 наблюдения на живом стенде `KN-3811` (для отдельного точечного патча по вашему желанию)
1. **Multi-WAN `xt_dscp` на ядре `4.9-ndm-5` (`KN-3811`):** в журнале настроек каждые ~4 с пишется `[ERROR] [MULTI-WAN] Ошибка mangle iptables (-t mangle -A XKEEN_MULTIWAN_OUT -m dscp --dscp 0x3e -j RETURN): iptables: No chain/target/match by that name.`, т.к. в ядре `KN-3811` отсутствует модуль `xt_dscp`. Рекомендуется сделать DSCP-правило опциональным с предварительной пробой.
2. **Карточка «Самодиагностика в один клик» (`#diagnostics`):** показывает `Zapret (DPI) ГОТОВ` (`Движок: v1.0.6`, `Модули: nfqws2`), хотя `/api/zapret/status` возвращает `installed: false` и вкладка Zapret показывает `🔴 Не установлен`. Рекомендуется унифицировать статус на `НЕ УСТАНОВЛЕН` при `!installed`.

---

## 5. Готовность к коммиту

Проект полностью собран, протестирован (100% зелёных тестов бэкенда и фронтенда) и проверен на живом тестовом роутере `192.168.1.1`. Git-коммит и пуш **не выполнялись** согласно регламенту.

- Текущая версия в репозитории: `v1.18.1-beta.14`.
- **Предлагаемая версия для коммита (по правилу инкремента `-beta.(N+1)`):** **`v1.18.1-beta.15`**.
- Жду вашего подтверждения версии и разрешения на коммит (а также решения, включать ли предварительно 2 мелких фикса по `xt_dscp` и карточке Самодиагностики перед коммитом).
