# HANDOFF STATE — XKeen Route

## Последнее обновление: 2026-12-04 17:12 MSK

## Статус: [DONE] — Разделены переключатели «Трекеры» (`torrent_trackers_mode`) и «Торренты и P2P» (`torrent_mode`); проверено на `192.168.1.1`

### Изменённые файлы
- `backend/src/config.rs`: добавлено поле `RoutingPresetsConfig.torrent_trackers_mode` (`"proxy"` по умолчанию | `"direct"`).
- `backend/src/routing/presets.rs`: домены трекеров (`TORRENT_DOMAINS`, кроме `retracker.local` → `DIRECT`) управляются `torrent_trackers_mode`, а P2P-порты (`6881-6889` и `torrent_client_ports`) — `torrent_mode`.
- `backend/src/api/clash_proxy.rs`: проверка маршрута доменов трекеров приведена в соответствие с `torrent_trackers_mode` и `retracker.local`.
- `frontend/src/types.ts`, `frontend/src/components/settings/SystemSettingsCards.tsx`: добавлен отдельный переключатель **«Трекеры»** (`Через VPN` / `Напрямую`), оставлен **«Торренты и P2P»** (`Напрямую` / `Через VPN`).
- `backend/src/routing/tests.rs`, `frontend/src/components/Settings.routing-presets.test.tsx`: добавлены анти-регрессионные тесты.

### Выполненные проверки
- `frontend`: `npx vitest run` → **447/447 PASSED**, `npm run build` (`tsc && vite build`) → **OK (2.47s)**.
- `backend`: `cargo test` → **955/955 PASSED**.
- `backend`: `cargo zigbuild --release --target aarch64-unknown-linux-musl` → **OK**.
- **Тестовый роутер `192.168.1.1`** (бэкап старого бинарника: `/opt/sbin/xkeen-route.bak`):
  - `GET /api/settings` → `torrent_trackers_mode: "proxy"`, `torrent_mode: "direct"`.
  - `/opt/etc/mihomo/config.yaml` → `rutracker.org`, `rutor.info`, `kinozal.tv`, `t-ru.org` и др. идут через `PROXY`; `retracker.local` и `DST-PORT,6881-6889` идут через `DIRECT`.
  - `iptables -t mangle -S XKEEN_P2P_BYPASS` → UDP `6881:6889` обходят TPROXY.
  - Mihomo PID `24730`: `VmRSS 98.9 MB`, `VmSwap 0 kB`.

### Следующий шаг [NEXT]
- Ожидание разрешения пользователя на коммит/пуш и подтверждения номера версии (`v1.17.4-beta.4`).
