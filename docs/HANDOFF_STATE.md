# HANDOFF STATE — XKeen Route

## Последнее обновление: 2026-12-05 14:32 MSK

## Статус: [DONE] — Все 8 задач реализованы, протестированы локально и подтверждены на живом тестовом роутере `192.168.1.1` (KeeneticOS 5.1.10)

### Живая проверка на `192.168.1.1` [DONE]
1. **Политика `xkeen` и WISP/WAN интерфейсы (`xkeen-auto-installer/app/router_detect.py`)**:
   - На живом KeeneticOS 5.1.10 уточнён и исправлен синтаксис RCI/CLI:
     - `ip policy xkeen permit global <iface>` / RCI `{"name": "xkeen", "permit": {"interface": iface, "global": True}}`
     - `ip policy xkeen permit auto` / RCI `{"name": "xkeen", "permit": {"auto": True}}`
     - `no ip hotspot auto-register disable` / RCI `ip/hotspot/auto-register: {"disable": False}`
   - Живой вызов `_get_available_global_interfaces(ssh_session=ssh)` обнаружил `['GigabitEthernet0/Vlan2', 'WifiMaster0/WifiStation0', 'WifiMaster1/WifiStation0']` (без локальных `Bridge0`/`AccessPoint*`), `ensure_xkeen_policy_created()` подтверждён в `show/rc/ip/policy` (`GigabitEthernet0/Vlan2`, `WifiMaster0/WifiStation0`, `{"auto": true}`).
   - `pytest` (56 тестов) — **100% зелёный**.
2. **Авторегистрация клиентов и политика `xkeen` по умолчанию (`router_detect.py`, `backend/src/rci.rs`, `watchdog.rs`)**:
   - В `show/rc/ip/hotspot` подтверждены `Bridge0 -> xkeen`, `auto-register.disable: false` и оба хоста в политике `xkeen`.
3. **Автозаполнение бесплатных пулов `free_vpn` / `free_wl` при чистом старте (`free_sub/mod.rs`, `main.rs`)**:
   - Подтверждено по живому логу `/opt/etc/xkeen-route/xkeen-route.log`: `free_wl.yaml` засеян из seed (**73 узла**, 27 696 Б), `free_vpn.yaml` засеян из seed (**99 узлов**, 33 817 Б).
4. **Нет ложного пинга и «АКТИВНЫЙ УЗЕЛ» при 0 серверов / `COMPATIBLE` (`mihomo.rs`, `ActiveServerBanner.tsx`, `ServerList.tsx`)**:
   - По визуальному аудиту скриншота устранён баг ложной подписи «Пул пуст» на заполненных карточках `free_vpn`/`free_wl` при `ping_ms = -1`, пересобран бинарник и повторно проверен скриншотом.
5. **Вшитое ядро `focsq` и self-signed SSL для IP-подписок (`vkturn/*`, `build.yml`)**:
   - В панели отображается `focsq-core-30bcdcb`, `is_ip_host` покрыт тестами, `build.yml` проверен.
6. **7 статусов и фоновый прогресс-бар плашки сервиса (`watchdog.rs`, `api/status.rs`, `api/system_ssh.rs`, `Header.tsx`, `base-header.css`)**:
   - Подтверждено живым рестартом `POST /api/xkeen/service`: зафиксированы переходы `running (100)` → `restarting (20, 'Перезапуск служб…')` → `applying (55, 'Применение маршрутов…')` → `applying (80, 'Синхронизация модулей…')` → `running (100)`.
7. **Автозапуск VK-туннеля (`api/vkturn.rs`, `VkTurnProfilesTab.tsx`)**:
   - Подтверждено живым `POST /api/vkturn/profiles` (`auto_connect: true` → `auto_started: true`, `"Профиль VK-туннеля сохранён, подключение запущено"`); тестовый профиль удалён.
8. **Одна галочка `is_active` и бейдж `Выбран в авто-пуле` (`mihomo.rs`, `ServerList.tsx`)**:
   - Подтверждено по `/api/servers` (`is_active count: 1`, `is_pool_selected count: 1`) и визуально на скриншоте `step_20_shot_1_servers_v2.png`.

### Следующий шаг [NEXT]
- Получить явное разрешение пользователя на коммит и релиз `v1.18.1-beta.1` (записать «Что нового» в `DEVELOPMENT.md`, актуализировать сиды/источники, коммит/пуш/тег/GitHub Release).
