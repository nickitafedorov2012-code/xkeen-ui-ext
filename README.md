<div align="center">

# 🛣️ XKeen Route

**Высокопроизводительная веб-панель раздельной маршрутизации, Multi-WAN агрегации, обхода DPI (Zapret 1 & 2), Smart Failover 2.0, VK-туннеля, AdGuard Home и управления прокси для роутеров Keenetic / Netcraze с XKeen (Mihomo / Xray).**

[![Release](https://img.shields.io/github/v/release/nickitafedorov2012-code/xkeen-ui-ext?color=2B7FFF&label=Релиз&logo=github)](https://github.com/nickitafedorov2012-code/xkeen-ui-ext/releases)
[![License: AGPL-3.0](https://img.shields.io/badge/License-AGPL--3.0-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/Платформа-Entware%20(ARM64%20%7C%20ARMv7%20%7C%20MIPS)-success.svg)](https://entware.net/)
[![KeeneticOS](https://img.shields.io/badge/KeeneticOS-4.x%20%7C%205.x-00D3F2.svg)](https://keenetic.ru/)
[![Backend: Rust](https://img.shields.io/badge/Backend-Rust%20(Axum%200.8%20%2B%20Tokio)-DEA584?logo=rust)](backend/)
[![Frontend: React](https://img.shields.io/badge/Frontend-React%2018%20%2B%20TypeScript%20%2B%20Vite-61DAFB?logo=react)](frontend/)

[🔥 Ключевые возможности](#-ключевые-возможности) • [📸 Обзор разделов](#-обзор-разделов-интерфейса) • [📋 Полный каталог](#-полный-каталог-возможностей) • [⌨️ Горячие клавиши](#️-горячие-клавиши) • [⚡ Установка](#-быстрая-установка-entware) • [🪶 Lite-версия](#-xkeen-route-lite) • [⚙️ Конфигурация](#️-конфигурация) • [🔧 Сборка](#-сборка-из-исходников)

</div>

---

## 🆕 Что нового (`v1.17.1` / `v1.17.2-beta.5`)

Актуальная стабильная ветка — **`v1.17.1`**, текущая бета-ветка — **`v1.17.2-beta.5`**:

- 📞 **VK-туннель (`VkTurn` / `csqtt://`):** обход белых списков через TURN-серверы звонков ВКонтакте с поддержкой `auto`/`udp`/`tcp`/DTLS, `Gooby`, до 6 одновременных ссылок, слайдером потоков (`3–100`), импортом `csqtt://` и автоматической очисткой правил фаервола.
- 🌐 **Multi-WAN агрегация и хотсвап (`v1.17.1`):** суммирование каналов и модемов с мгновенным перебросом потоков без разрыва активного туннеля, авто/ручными весами (`%`), защитой платных подписок от блокировки за два IP (`single_ip_subscriptions`) и предупреждением о коллизии шлюзов HiLink.
- 🚀 **Бесплатная мульти-подписка (`free_sub`):** встроенный 1-клик доступ к независимым пулам бесплатных серверов **VPN** и **Белых списков** с проверкой реальной скорости отдачи (`TTFF` / L7), 24-часовым чёрным списком сбойных узлов, фоновым добором и историей сессий.
- 🛡️ **Защита панели и сети (`v1.17.2-beta`):** привязка веб-панели только к LAN-мосту и `127.0.0.1` с цепочкой `XKEEN_PANEL_GUARD` для блокировки входящего WAN-трафика на порт `1001`, строгая проверка путей, закрытие обходов IPv6 и проверка SHA-256 при любых загрузках.
- ⚡ **Best-Ping Failover, пресеты и XKeen Route Lite:** динамический выбор быстрейшего узла с гистерезисом, именованные слоты приоритетов, цепочки провайдеров Tier 1 / Tier 2 и облегчённая сборка **XKeen Route Lite** для роутеров с малым объёмом RAM/Flash.

Полный журнал версий — в [DEVELOPMENT.md](DEVELOPMENT.md).

---

## 📖 О проекте

**XKeen Route** — автономная система управления маршрутизацией, агрегацией каналов, обходом DPI и инфраструктурой прокси для роутеров Keenetic и Netcraze под управлением **Entware**.

- **Единый бинарный файл на Rust** (`Axum 0.8` + `Tokio`), в который встроены все ресурсы фронтенда (`rust-embed`).
- **Минимальное потребление ресурсов:** ~6–12 МБ ОЗУ и минимальная нагрузка на CPU роутера.
- **Современный реактивный SPA-интерфейс** на **React 18 + TypeScript + Vite** и кастомных модульных CSS-таблицах стилей (поддержка тёмной и светлой темы, порт по умолчанию `1001`).
- **Атомарная сохранность настроек:** запись конфигураций через временные файлы с nonce/PID и переименованием (`atomic_write_file`), защита управляемых блоков `config.yaml` сторожевым модулем (`watchdog.rs`).

---

## 🔥 Ключевые возможности

1. 🧠 **Smart Failover 2.0, Best-Ping и Tier 1 / Tier 2**
   - Разделение узлов и подписок на **Tier 1 (обычные VPS)** и **Tier 2 (серверы белых списков БС)**.
   - Переход на Tier 2 срабатывает **только при недоступности Tier 1**; возврат на VPS выполняется после **Canary Soak Test** (проверка реальной полезной нагрузки, по умолчанию 60 с для Smart Failover и 180 с для обычного возврата, настраиваемый `canary_url`).
   - **Best-Ping Failover:** автоматическое переключение на самый быстрый узел пула с настраиваемым размером выборки и гистерезисом (по умолчанию 40 мс) без лишних «качелей».
   - **Защита от «зомби-серверов» и чёрных дыр:** автоматический карантин узлов, которые пингуются, но не пропускают трафик; именованные слоты пресетов цепочек приоритета и независимый failover per-device.

2. 🌐 **Multi-WAN и балансировка каналов**
   - Объединение нескольких провайдеров, кабельных линий и USB/HiLink-модемов для VK-туннеля, прокси, прямого трафика и Zapret.
   - Автоматический расчёт весов по задержке/скорости или ручное распределение в процентах, мгновенный хотсвап при обрыве канала.
   - Режим `single_ip_subscriptions` (привязка платных подписок к одному живому WAN, чтобы не получать бан за вход с двух IP) и контроль коллизий шлюзов.

3. 🛡️ **Белые списки (`Whitelist`) и 📞 VK-туннель (`VkTurn`)**
   - Мастер-тумблер режима БС, автодетектор массовых блокировок VPS (`WhitelistDetector`) и автоклассификатор серверов/подписок БС.
   - **Две стратегии маршрутизации:** *Специальная логика XKeen Route* (`strict_x_keen` — весь трафик устройств идёт через узел БС, сайты из базового каталога РФ могут переключаться точечно `DIRECT`/`БС`, а «Мои домены» остаются `DIRECT`) и *Стандартная логика* (`standard`).
   - **VK-туннель (`csqtt://`):** встроенное управление ядром обхода БС через TURN-серверы звонков ВКонтакте (OAuth VK ID, токен профиля, до 6 ссылок звонков, транспорт `auto`/`udp`/`tcp`, параметры `SRTP`/`obfs`/`Gooby`, слайдер потоков `3–100`).

4. ⚡ **Двухъядерный Zapret DPI (`nfqws` / `nfqws2 + Lua`) + `/boost`**
   - Переключение движков **Zapret 1.x (`nfqws`)** ↔ **Zapret 2.0 (`nfqws2 + Lua`)** с подсказками по архитектуре CPU/RAM и безопасным откатом `v2 -> v1`.
   - 6 Direct-модулей (YouTube GGC, Discord Web, GitHub, Torrents, 18+, общий обход), профиль **Smart TV / Кинотеатр** (блокировка QUIC UDP 443 + GGC), 4 DPI-тюнинга, 6 пресетов, Mini-Blockcheck, Community Hostlists и `/boost` с авто-поиском CDN.
   - Индивидуальный тумблер Zapret (DPI) для каждого устройства в домашней сети.

5. 🚀 **Бесплатная мульти-подписка (`free_sub`) в 1 клик**
   - Два полностью независимых пула: **Бесплатный VPN** (`free_vpn`) и **Бесплатный обход БС** (`free_wl`).
   - Автоматический прогон кандидатов через DNS/TCP и L7-проверку (реальный `TTFF` и проверка доступности сервисов), быстрое переключение пред/след узла, бан проблемных узлов на 24 часа, фоновый добор пула и история подключений.

6. 🛡️ **Встроенный AdGuard Home (`53 -> 5353/5354`)**
   - Автоустановка AdGuard Home с GitHub/CDN, управление службой, статистика, живой Query Log, фильтры, DNS Rewrites и режим `managed` / `external`.
   - Автоматическое определение активного DNS-порта (`5353` / `5354`) и синхронизация редиректа iptables (`53 -> AdGuard`) с механизмом защиты от потери DNS (`failsafe_rollback`) и анти-петлевым upstream. *(Скрыт в сборке Lite).*

7. 📱 **Маршрутизация по устройствам, 🎮 Игры + Xbox DNS и 🤖 Google AI**
   - Привязка клиентов к серверам/DIRECT, лимиты скорости через Keenetic RCI, пер-девайс доменные правила (`AUTO-DEVICE-DOMAINS`) и расписания по дням недели и времени суток (`block`/`direct`/`proxy`).
   - Игровой режим (12 платформ, 3+ режима, Smart Auto-Gaming с инспектором сокетов, генератор `fix_xbox_dns.cmd` и встроенный справочник Xbox DNS).
   - **Google AI (`Flow` & `Antigravity`):** выделенный AI-узел с проверкой чистоты географии Google, расширение `Flow Unlocker`, локальный HTTP CONNECT прокси `:53129` и генератор `fix_antigravity.cmd` для ПК.

8. 🩺 **Наблюдение, диагностика, Task Manager и Swap**
   - Живой график трафика строго в **двух каналах** (Direct vs активный туннель `🔵 VPS` или `🟣 БС`), инспектор соединений и симулятор правил маршрутизации.
   - Smart DNS-диагностика («Почему не открывается сайт?»), веб-диспетчер процессов (`htop` с `SIGTERM`/`SIGKILL`), менеджер файла подкачки Swap на USB, бэкапы `.xkbak` и встроенный редактор конфигов с валидацией YAML/JSON.

---

## 📸 Обзор разделов интерфейса

Веб-панель содержит **11 основных вкладок**, **2 служебных раздела в шапке** (`Настройки` и `Помощь`), **подвкладки** (включая `Звонки ВКонтакте` внутри Белых списков) и **17 специализированных модальных окон**.

### 📊 1. Дашборд (`#dashboard`)
Центральный экран мониторинга и быстрого управления:
- **Статус-бар и карточка роутера:** подключение RCI, CPU, температура, RAM, баннер настройки пароля и `SwapRecommendationBanner` при нехватке ОЗУ.
- **График трафика (60 сек):** 2 раздельных канала — `🟢 Direct` и активный туннель (`🔵 VPS` или `🟣 БС`) без подмены значений, режимы `Down` / `Up` / `Both`, сброс счётчиков.
- **Виджет Multi-WAN:** статус подключённых линий и модемов, скорость и пинг в реальном времени.
- **Hero-карточка активного сервера:** спарклайн пинга (`PingSparkline`), порты `Mixed`/`TProxy`/`Redir`, количество онлайн-устройств.
- **Управление Failover и детектор БС:** тумблер авто-мониторинга и Smart Failover, превью цепочки приоритетов, счётчик трафика эпизода БС, сгруппированный журнал событий (`×N`), быстрая проверка домена и 1-клик разблокировка.

![Дашборд](docs/screenshots/dashboard.png)

---

### 🛰 2. Серверы и подписки (`#servers`)
Каталог узлов, подписок и встроенный доступ к бесплатным пулам:
- **Баннер активного сервера:** объём трафика, остаток квоты подписки, тест джиттера (`measureLiveJitter`), встроенный Speedtest, переименование, QR/Share (`ShareNodeModal`), метка БС/обычный, добавление в приоритет.
- **Поиск, фильтры и отображение:** мгновенный поиск (`Ctrl + K`), скрытие оффлайн-узлов, 6 режимов сортировки, фильтр по подпискам (`SubscriptionsModal`), виды **Карточки** / **Компакт** (Авто / 1–4 колонки), фильтр `✨ Flow`, генератор outbounds (`OutboundGeneratorModal` с разбором `csqtt://`), список исключений (`IgnoreListModal`), исправление кодировки имён (mojibake).
- **Бесплатная мульти-подписка (`free_sub`):** независимые пулы `free_vpn` и `free_wl`, индикатор этапов подключения (`Sources -> DNS/TCP -> L7 -> Connected`), реальный `TTFF`, управление пулом (`FreeSubPoolSubmenu`), переключение узлов и история сессий.

![Серверы](docs/screenshots/servers.png)

---

### 📱 3. Устройства и политики (`#devices`)
Персональная маршрутизация клиентов на базе DHCP Keenetic:
- Фильтры `Online` / `Offline` / `All`, поиск, массовое назначение политики/сервера/удаления.
- Для каждого устройства: имя, IP, MAC, тип подключения, живой трафик, выбор сервера/политики/`DIRECT`, лимит скорости (Мбит/с → RCI кбит/с), индивидуальные тумблеры **Zapret (DPI)**, **Игры 🎮**, **БС 🛡️**.
- **Детальные модалки:** `DeviceRoutingModal` (персональная цепочка Failover, порог пинга и пер-девайс правила доменов `DIRECT`/`PROXY`/`REJECT`/узел) и `DeviceScheduleModal` (расписания `block`/`direct`/`proxy` по часам и дням недели).
- **Карта политик (`PoliciesMap`):** визуализация привязки сетевых сегментов Keenetic.

![Устройства](docs/screenshots/devices.png)

---

### 🛡️ 4. Белые списки и 📞 Звонки ВКонтакте (`#whitelist`, `#vkturn`)
Раздел состоит из двух подвкладок:
1. **🛡️ Режим и устройства:**
   - Мастер-тумблер, активный БС-сервер, виджет автодетектора и автоклассификатор узлов/подписок БС.
   - Выбор из **2 стратегий:** `🛡️ Специальная логика XKeen Route` (`strict_x_keen`) или `🌐 Стандартная логика` (`standard`), плюс опции `auto_by_failover` и `follow_failover`.
   - Zero-Touch исключения устройств (`DIRECT`) и персональный выбор `📌 Фиксированный узел` на устройство.
   - **🇷🇺 Базовый каталог РФ** (9 категорий с индивидуальным переключателем каждого домена `DIRECT` / `через 🛡️ БС`) и список **➕ Мои домены** (`DIRECT`).
2. **📞 Звонки ВКонтакте (`VkTurn`):**
   - Пошаговый мастер подключения и расширенная панель управления ядром (`csqtt`/`wdtt`), расшифровка ссылки `csqtt://` из буфера обмена.
   - Авторизация через **OAuth VK ID** (с предупреждением о рисках), токен профиля или до 6 ручных ссылок на звонки с автопроверкой доступности.
   - Настройка числа потоков (`3–100`), транспорта TURN (`auto` / `udp` / `tcp`), отображение DTLS/Multi-WAN потоков, параметры `vk_auth_mode`, `vk_hash_mode`, `srtp_mode`, `obfs_mode`, `fingerprint`, `turn_subnet`, `custom_turn_ips`, `client_ids`, `vk_js_bootstrap`, `gooby_enabled`, `gooby_strategy` и живые логи.

---

### ⚡ 5. Zapret DPI (`#zapret`)
Автономный обход замедлений и ТСПУ без нагрузки на VPS *(в сборке Lite вкладка скрыта, если Zapret не установлен)*:
- Статус службы (`NFQUEUE #200` / `S51zapret` / `--queue-bypass`) и модалка управления ядром (`ZapretCoreModal`): переключение `v1 (nfqws)` ↔ `v2 (nfqws2 + Lua)`, подсказки под CPU и объём RAM, безопасный откат на `v1`.
- Встроенный **Mini-Blockcheck**, тест DPI, редакторы хостлистов и `zapret.conf`, живая аналитика (спасённый трафик VPS, пакеты, RAM/uptime).
- Профиль **Smart TV / Кинотеатр** (блокировка QUIC UDP 443 + оптимизация кэшей GGC), 6 Direct-модулей (`YouTube`, `Discord`, `GitHub`, `Torrents`, `18+`, общий обход), 4 DPI-тюнинга, 6 готовых пресетов, `/boost` с автопоиском CDN и синхронизация Community Hostlists раз в 24 часа.

![Запрет (DPI)](docs/screenshots/zapret.png)

---

### 🎮 6. Игры и Xbox DNS (`#gaming`)
Среда для консолей и онлайн-игр:
- **Режимы:** `Compatibility` (весь трафик устройства через игровую группу), `BypassRu` (всё кроме РФ), `KnownServices` (только игровые платформы), а также `SmartSplit`.
- Поддержка 12 платформ (`Discord`, `Steam`, `Xbox`, `PlayStation`, `Battle.net`, `Epic Games`, `EA`, `Riot`, `Supercell`, `Nintendo`, `Roblox`, `category_games`), выбор устройств с замером пинга и привязкой узла.
- **Smart Auto-Gaming:** автоматическая активация при старте игровой сессии с настраиваемым тайм-аутом простоя, инспектором недавних соединений и кнопкой исключения («Не реагировать»).
- **Xbox DNS (`#xbox-dns`):** проверка DNS-подмены, адреса DNS, генератор командного скрипта `fix_xbox_dns.cmd` для Windows и руководства для консолей.

![Игровой режим](docs/screenshots/gaming.png)

---

### 🤖 7. Google AI & Antigravity (`#google-ai`, `#antigravity`)
Выделенная инфраструктура для LLM-сервисов и CLI/IDE-агентов:
- **Google Flow & Gemini Labs:** проверка чистоты географии IP (`Clean Geo Check`), выделенный AI-узел (не затрагивающий основной PROXY/Failover), автоподбор лучшего узла по пингу, `FlowRepairModal` и экспорт браузерного расширения `Flow Unlocker` (`extension.zip`).
- **Google Antigravity / Cloud Code Bypass:** SNI reverse-proxy и встроенный локальный HTTP CONNECT прокси на порту `53129`, выбор режима (`auto`/`direct`/`vpn`/`proxy`), `own_proxy`, анти-блокировочный DNS, мониторинг событий.
- **ПК-разблокировщик (`fix_antigravity.cmd`):** готовые команды PowerShell/CMD для патчинга клиента и настройки `AG_LS_PROXY`.

![Google AI и Antigravity](docs/screenshots/google_ai.png)

---

### 🛡️ 8. AdGuard Home (`#adguard`)
*(Недоступно в сборке XKeen Route Lite)*
Полноценная интеграция сетевого блокировщика рекламы с **6 подвкладками**:
1. **Обзор и статистика:** общее число запросов, заблокировано, процент фильтрации, главный тумблер защиты.
2. **Журнал запросов (Query Log):** поиск и фильтрация запросов в реальном времени, блокировка/разблокировка домена в 1 клик.
3. **Фильтры и правила:** подписки на фильтры и пользовательские правила.
4. **DNS Переопределения:** управление локальными DNS Rewrites.
5. **Диагностика и сеть:** проверка слушателя, авто-синхронизация правил iptables (`53 -> 5353/5354`) и настройка `failsafe_rollback`.
6. **Настройки:** автоустановка AdGuard Home, переключение режима `managed` / `external`, upstream DNS.

---

### 🌐 9. Активные соединения (`#connections`) и 📋 10. Правила (`#rules`)
- **Соединения (`#connections`):** список активных и до 150 закрытых соединений с фильтрами (`all`/`active`/`proxy`/`direct`/`closed`), группировкой по приложениям, 1-клик переводом домена в `Force Proxy` или `Direct` (глобально или на устройство) и сбросом сокетов.
- **Правила (`#rules`):** интерактивный симулятор маршрута (`Клиент -> Правило -> Группа -> Выход` с 7 быстрыми чипами и выбором Client IP) и таблица активных правил Mihomo с поиском и фильтрами по типу.

![Активные соединения](docs/screenshots/connections.png)
![Правила и симулятор](docs/screenshots/rules.png)

---

### 🩺 11. Диагностика (`#diagnostics`)
Аудит здоровья подсистем роутера и Smart DNS тест **«Почему не открывается сайт?»**:
- Проверка RCI, Mihomo, дискового пространства, памяти и DNS-отравления (сравнение прямого и прокси-резолва на заглушки `127.0.0.1` / `0.0.0.0`), прямой HTTP-тест и выдача рекомендаций.

![Диагностика](docs/screenshots/diagnostics.png)

---

### ⚙️ 12. Настройки, Task Manager и Редактор (`#settings`)
Центр администрирования (открывается иконкой `⚙️` в шапке или `Ctrl + ,`):
- **Multi-WAN:** включение балансировки/хотсвапа, выбор авто/ручных долей, защита подписок `single_ip_subscriptions`.
- **Failover и Детектор БС:** слоты пресетов, цепочки серверов и провайдеров (Tier 1 / Tier 2), настройки Best-Ping, карантин, `canary_url`, настройка порогов автодетектора БС.
- **Домены и уведомления:** списки `Direct` / `Proxy`, мгновенное сохранение по офлайн-бандлам, ручной запуск `Сканировать CDN`, каталог пресетов (`PresetCatalogModal`), уведомления в Telegram и Webhook.
- **Системные настройки:** тумблер блокировки рекламы `adblock_enabled`, параметры Keenetic RCI, службы XKeen, режим DNS Mihomo (**`Fake-IP` ↔ `Redir-Host`**), обновление баз GeoIP/GeoSite, резервное копирование `.xkbak` (в Lite — прямой экспорт/импорт файла), интервал опроса панели, remote syslog, проверка обновлений (`UpdateModal` и `MihomoCoreModal`).
- **Безопасность:** включение 24-часовой сессионной авторизации и смена пароля панели (`LoginModal`).
- **Swap Manager:** создание и управление файлом подкачки на внешнем накопителе *(скрыто в Lite)*.
- **Task Manager (`htop` в вебе) и Logs Viewer:** список процессов роутера с сортировкой и завершением (`SIGTERM`/`SIGKILL`), а также потоковые логи демона (WebSocket) и Mihomo.
- **📝 Глобальный редактор конфигов (`ConfigEditor`):** правка `config.yaml`, `config.json`, списков и конфигов Zapret прямо из шапки панели с проверкой синтаксиса и hot-reload ядра.

![Настройки](docs/screenshots/settings.png)
![Обновление](docs/screenshots/update_modal.png)

---

### ❓ 13. Встроенная справка (`#help`)
Открывается кнопкой `❓` в шапке. Содержит структурированное руководство с 12 фильтрами разделов и ответами на частые сценарии настройки.

![Справка](docs/screenshots/help.png)

---

## 📋 Полный каталог возможностей

| Модуль | Реализованный функционал |
| :--- | :--- |
| **Failover 2.0 & Best-Ping** | Tier 1 (VPS) vs Tier 2 (БС); Canary Soak Test (60 с / 180 с, настраиваемый `canary_url`); Best-Ping с размером пула и гистерезисом (40 мс); детектор «зомби-серверов» и чёрных дыр с сохранением в `quarantine.json`; слоты пресетов; цепочка провайдеров; независимый failover per-device. |
| **Multi-WAN** | Агрегация нескольких WAN/модемов; мгновенный хотсвап без разрыва туннеля; авто-распределение весов и ручные проценты; `single_ip_subscriptions` для защиты платных подписок; детект коллизии шлюзов HiLink. |
| **Белые списки & VkTurn** | 2 стратегии (`strict_x_keen` и `standard`); автодетектор БС + автоклассификатор тегов; 9 категорий РФ-каталога с точечным переключателем `DIRECT`/`БС`; `📌 Фиксированный узел` на устройство; **VK-туннель (`csqtt://`)** с OAuth/токеном/до 6 ссылок, UDP/TCP/DTLS/SRTP/obfs/Gooby, потоки `3–100`. |
| **Бесплатная мульти-подписка** | Независимые пулы `free_vpn` и `free_wl`; этапы DNS/TCP + L7-проверка реального `TTFF`; переключение пред/след узла; 24-часовой blacklist; фоновый добор и история сессий. |
| **Zapret DPI** | Двухъядерное переключение `nfqws` (v1) ↔ `nfqws2 + Lua` (v2) с откатом; per-device DPI-тумблер; Mini-Blockcheck; профиль Smart TV (QUIC UDP 443 DROP + GGC); 6 Direct-сервисов; 6 пресетов; `/boost` автопоиск CDN; автообновление Community Hostlists. |
| **AdGuard Home** | Автоустановка и управление службой; автоопределение DNS-порта (`5353`/`5354`); синхронизация iptables `53 -> port`; защита `failsafe_rollback`; Query Log, фильтры, DNS Rewrites, режимы `managed`/`external` *(скрыто в Lite)*. |
| **Устройства и маршрутизация** | Таблица DHCP Keenetic + `PoliciesMap`; лимиты скорости через RCI; пер-девайс сервер, политика и доменные правила (`AUTO-DEVICE-DOMAINS`); расписания по часам/дням (`block`/`direct`/`proxy`); массовые операции. |
| **Игры и Xbox DNS** | Режимы `Compatibility`, `BypassRu`, `KnownServices`, `SmartSplit`; 12 игровых платформ; Smart Auto-Gaming (idle-таймаут + инспектор сокетов); генератор `fix_xbox_dns.cmd` и справочник Xbox DNS. |
| **Google AI & Antigravity** | Выделенный узел для Google Flow / Gemini Labs с проверкой географии (`Clean Geo`); расширение `Flow Unlocker`; локальный HTTP CONNECT прокси (`:53129`); SNI reverse-proxy и патч `fix_antigravity.cmd`. |
| **Инспекция и Диагностика** | Живые + до 150 закрытых соединений с 1-клик правилами; симулятор маршрута в `RulesViewer`; Smart DNS-проверка отравления провайдером; переключение `Fake-IP` ↔ `Redir-Host`. |
| **Система, Безопасность и Lite** | Веб-`TaskManager` (htop + kill); `SwapManager`; бэкапы `.xkbak`; веб-редактор конфигов; 24ч авторизация + CLI `set-password`/`reset-password`; LAN-изоляция и `XKEEN_PANEL_GUARD`; сборка **XKeen Route Lite** (`--features lite`). |

---

## ⌨️ Горячие клавиши

| Сочетание клавиш | Область | Действие |
| :--- | :--- | :--- |
| **`Ctrl + K`** *(или `Cmd + K`)* | Глобально | Перейти на вкладку **Серверы** и сфокусироваться на поиске |
| **`Ctrl + P`** *(или `Cmd + P`)* | Глобально | Перейти на вкладку **Серверы** и запустить **пинг всех узлов** |
| **`Ctrl + ,`** *(или `Cmd + ,`)* | Глобально | Мгновенно открыть **Настройки** панели |
| **`Alt + R`** *(или `Shift + R`, вне полей ввода)* | Глобально | Принудительно **обновить статус** и телеметрию |
| **`Ctrl + S`** *(или `Cmd + S`)* | Редактор конфигов | Проверить синтаксис и **сохранить файл** (с hot-reload ядра) |
| **`Ctrl + F`** *(или `Cmd + F`)* | Редактор конфигов | Открыть / скрыть **поиск по тексту** файла |
| **`Tab`** / **`Shift + Tab`** | Редактор конфигов | Добавить / убрать отступ в 2 пробела |
| **`Esc`** | Модальные окна | Закрыть открытое модальное окно (редактор, шеринг, фильтры и др.) |

---

## ⚡ Быстрая установка (Entware)

Установка выполняется на роутере Keenetic / Netcraze с установленным **Entware** через SSH:

### Стабильная версия (Latest):

```sh
curl -fsSL --proto '=https' -o setup.sh https://raw.githubusercontent.com/nickitafedorov2012-code/xkeen-ui-ext/main/setup.sh
sh setup.sh
```

Либо одной командой (интерактивное меню через `/dev/tty` или автоустановка):

```sh
curl -fsSL --proto '=https' https://raw.githubusercontent.com/nickitafedorov2012-code/xkeen-ui-ext/main/setup.sh | sh
```

### Бета-версия (`beta`) и облегчённая сборка (`lite`):

```sh
# Установить свежую бета-версию
curl -fsSL --proto '=https' https://raw.githubusercontent.com/nickitafedorov2012-code/xkeen-ui-ext/main/setup.sh | sh -s -- beta

# Установить облегчённую версию XKeen Route Lite (стабильную или бету)
curl -fsSL --proto '=https' https://raw.githubusercontent.com/nickitafedorov2012-code/xkeen-ui-ext/main/setup.sh | sh -s -- lite
LITE=true curl -fsSL --proto '=https' https://raw.githubusercontent.com/nickitafedorov2012-code/xkeen-ui-ext/main/setup.sh | sh -s -- beta
```

> [!IMPORTANT]
> В целях безопасности `setup.sh` принимает загрузки **только по прямому HTTPS с официального репозитория `github.com`** и обязательно проверяет **SHA-256 контрольную сумму** и заголовок `ELF` бинарного файла. Сторонние прокси-зеркала (вроде `ghproxy.net`) не поддерживаются и отклоняются скриптом.

---

### 🪶 XKeen Route Lite

Для роутеров с ограниченным объёмом оперативной или флэш-памяти доступна сборка **XKeen Route Lite** (флаг компиляции `--features lite` или аргумент `lite` / `LITE=true` в `setup.sh`):
- В интерфейсе скрываются ресурсоёмкие модули **AdGuard Home** и **Swap Manager**, а вкладка **Zapret** отображается только если Zapret уже установлен в системе.
- Вместо серверного хранения архивов на флэш-памяти используется прямой экспорт и импорт резервных копий `.xkbak` через браузер.
- В шапке панели отображается компактный бейдж `LITE`.

---

### 🕹 Управление сервисом и CLI

После установки панель доступна в локальной сети по адресу **`http://<IP-роутера>:1001`** (например, `http://192.168.1.1:1001`).

Управление через init-скрипт Entware:
```sh
sh /opt/etc/init.d/S99xkeen-route start    # Запустить панель
sh /opt/etc/init.d/S99xkeen-route stop     # Остановить панель
sh /opt/etc/init.d/S99xkeen-route restart  # Перезапустить панель
sh /opt/etc/init.d/S99xkeen-route status   # Проверить статус процесса
```

Поддерживаемые флаги и CLI-подкоманды бинарника `/opt/sbin/xkeen-route`:
```sh
xkeen-route -H 192.168.1.1 -p 1001 -c /opt/etc/xkeen-route/config.json
xkeen-route version               # Показать текущую версию
xkeen-route create-init           # Пересоздать /opt/etc/init.d/S99xkeen-route
xkeen-route set-password --stdin  # Установить пароль веб-панели (ввод из stdin)
xkeen-route reset-password        # Сбросить пароль (отключить авторизацию)
```

---

### 🗑 Удаление

- **Удалить бинарник, init-скрипт и cron-задачу (конфигурация сохраняется):**
  ```sh
  curl -fsSL --proto '=https' https://raw.githubusercontent.com/nickitafedorov2012-code/xkeen-ui-ext/main/setup.sh | sh -s -- uninstall
  ```
- **Полное удаление вместе с `/opt/etc/xkeen-route`:**
  ```sh
  curl -fsSL --proto '=https' https://raw.githubusercontent.com/nickitafedorov2012-code/xkeen-ui-ext/main/setup.sh | sh -s -- uninstall purge
  ```

---

## ⚙️ Конфигурация

Файл настроек расположен по пути `/opt/etc/xkeen-route/config.json`. При загрузке применяется автоматический `deep-merge` со значениями по умолчанию (файл может содержать только переопределённые секции):

```json
{
  "server": {
    "bind_all": false
  },
  "rci": {
    "host": "127.0.0.1",
    "port": 79,
    "login": "admin",
    "password": "",
    "use_https": false,
    "token": ""
  },
  "mihomo": {
    "host": "127.0.0.1",
    "port": 9090,
    "mixed_port": 7890,
    "secret": "",
    "config_path": "/opt/etc/mihomo/config.yaml"
  },
  "failover": {
    "enabled": false,
    "smart_failover_enabled": true,
    "best_ping_enabled": false,
    "best_ping_pool_size": 15,
    "best_ping_hysteresis_ms": 40,
    "quarantine_enabled": true,
    "ping_threshold_ms": 300,
    "priority_chain": [],
    "bs_priority_chain": [],
    "provider_chain": [],
    "auto_restore_priority": true,
    "interval_secs": 60,
    "canary_duration_secs": 180,
    "smart_failover_canary_duration_secs": 60,
    "canary_url": "http://speed.cloudflare.com/__down?bytes=65536",
    "device_failover_enabled": false
  },
  "whitelist": {
    "enabled": false,
    "strategy": "strict_x_keen",
    "auto_by_failover": true,
    "follow_failover": true
  },
  "zapret": {
    "enabled": true,
    "engine": "v2",
    "hybrid_youtube": true,
    "hybrid_discord": true,
    "discord_voice_udp": true,
    "youtube_turbo": true,
    "general_bypass": true,
    "aggressive_dpi": false,
    "isolated_proxy": true,
    "smart_tv_mode": false
  },
  "adguard": {
    "enabled": false,
    "host": "127.0.0.1",
    "http_port": 3000,
    "dns_port": 5354,
    "integration_mode": "managed",
    "failsafe_rollback": true
  },
  "multiwan": {
    "enabled": false,
    "mode": "auto",
    "single_ip_subscriptions": false
  },
  "vkturn": {
    "enabled": false,
    "auth_mode": "oauth",
    "turn_transport": "auto",
    "streams": 0
  },
  "antigravity": {
    "enabled": false,
    "mode": "auto",
    "proxy_port": 53129,
    "proxy_enabled": true
  },
  "refresh_interval_sec": 10,
  "adblock_enabled": false
}
```

> [!NOTE]
> - **Авторизация в Keenetic RCI:** панель считывает `X-Ndma-Tkn` из `/opt/etc/xkeen/xkeen.json` при наличии, либо использует challenge-response авторизацию по логину и паролю.
> - **Порт DNS AdGuard Home:** панель автоматически определяет фактический порт прослушивания AdGuard (`5353` или `5354`) и настраивает iptables-редирект `53 -> active_port`.

---

## 🔧 Сборка из исходников

### 1. Сборка фронтенда (Node.js 20+)
```sh
cd frontend
npm ci
npm run build
```

### 2. Сборка бэкенда (Rust)
```sh
cd backend
cargo build --release
# или облегчённая сборка Lite:
cargo build --release --features lite
```

### 3. Локальная разработка (с Hot-Reload)
```sh
# Терминал 1: Бэкенд на порту 1001
cd backend && cargo run

# Терминал 2: Дев-сервер Vite с проксированием /api -> :1001
cd frontend && npm run dev
```

### 4. Тесты
```sh
# Бэкенд (Rust)
cd backend && cargo test

# Фронтенд (Vitest)
cd frontend && npm test
```

### 5. Кросс-компиляция под роутеры
В [GitHub Actions](.github/workflows/build.yml) автоматически собираются `arm64-v8a` (`aarch64-unknown-linux-musl`) и `armv7-v7a` (`armv7-unknown-linux-musleabihf`) в полной и `lite`-версиях с `.sha256`. Локально через [`cross`](https://github.com/cross-rs/cross):
```sh
cross build --target aarch64-unknown-linux-musl --release
cross build --target armv7-unknown-linux-musleabihf --release
cross build --target mipsel-unknown-linux-musl --release
cross build --target mips-unknown-linux-musl --release
```

---

## ⚠️ Безопасность

- По умолчанию (`server.bind_all: false`) веб-панель слушает только IP LAN-моста (`br0` / `Bridge0`) и `127.0.0.1`, а на Linux дополнительно настраивает цепочку iptables **`XKEEN_PANEL_GUARD`**, разрешающую входящие подключения к порту панели только с `lo`, `br+`, `Bridge+`, `ra+` и блокирующую входящий трафик со стороны WAN.
- Встроенная 24-часовая сессионная авторизация по паролю включается в **Настройках → Безопасность** или через CLI (`xkeen-route set-password --stdin`).

> [!CAUTION]
> **Не пробрасывайте порт `1001` напрямую в интернет (через DMZ или Port Forwarding).**
> Для удалённого доступа используйте VPN-сервер роутера (WireGuard, OpenVPN, IPsec) или KeenDNS с обязательным включением авторизации в панели.

---

## 🤝 Совместимость и благодарности

Проект развивается в тесной интеграции с экосистемой XKeen:
- [zxc-rv/XKeen-UI](https://github.com/zxc-rv/XKeen-UI) — базовые архитектурные идеи
- [Skrill0/XKeen](https://github.com/Skrill0/XKeen) и [jameszeroX/XKeen](https://github.com/jameszeroX/XKeen) — пакет XKeen для роутеров Keenetic
- [bol-van/zapret](https://github.com/bol-van/zapret) — автономный обход DPI (`nfqws` / `nfqws2`)
- [Anonym-tsk/nfqws-keenetic](https://github.com/Anonym-tsk/nfqws-keenetic) — наработки запуска и интеграции nfqws в KeeneticOS

---

## 📄 Лицензия

Проект распространяется под лицензией **GNU Affero General Public License v3.0 (AGPL-3.0)**. См. файл [LICENSE](LICENSE).

Copyright (C) 2026 nickitafedorov2012-code
