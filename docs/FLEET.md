# Zero-Visit Fleet Control Plane — Руководство администратора

Подсистема **Fleet Control Plane** позволяет централизованно управлять парком роутеров XKeen Route через публичные облачные хранилища РФ (Яндекс Диск, Yandex Object Storage, VK Cloud Storage) без доступа к роутеру по SSH и даже при неработающем туннеле.

## 1. Ключи подписи Ed25519 (`tools/fleet-sign`)

Приватные ключи (`*.fleet.key`, `*.pkcs8`) хранятся **только на ПК администратора** и исключены из Git через `.gitignore`.

```bash
cd tools/fleet-sign
cargo build --release

# 1. Генерация пары ключей
./target/release/fleet-sign keygen --out-key admin-k1.fleet.key --out-pub admin-k1.pub

# 2. Подпись манифеста
./target/release/fleet-sign sign --key admin-k1.fleet.key --key-id k1 --payload manifest_v1.json --out manifest.json

# 3. Локальная проверка конверта
./target/release/fleet-sign verify --pubkey admin-k1.pub --envelope manifest.json
```

Конверт подписывает точные байты payload с доменным префиксом `xkeen-fleet-v1\n` (алгоритм Ed25519, `ring 0.17`).

## 2. Ротация ключей

Чтобы безопасно сменить ключ без потери доступа к парку:
1. Сгенерируйте новый ключ `k2` (`fleet-sign keygen`).
2. Выпустите манифест `vN`, подписанный старым ключом `k1`, добавив поле `trusted_keys` с обоими ключами (`k1` и `k2`).
3. После того как парк применит `vN`, выпустите `v(N+1)`, подписанный ключом `k2`, оставив в `trusted_keys` только `k2`.

## 3. Публикация в RU-облаке

Поддерживаются только хосты из строгого allowlist:
- Яндекс Диск: `https://disk.yandex.ru/i/<key>` (одиночный файл) и `https://disk.yandex.ru/d/<folder_key>/manifest.json` (файл внутри публичной папки).
- Yandex Object Storage: `https://storage.yandexcloud.net/<bucket>/manifest.json`.
- VK Cloud Storage: `https://hb.ru-msk.vkcs.cloud/<bucket>/manifest.json` и `*.vkcloud-storage.ru`.

Роутер скачивает манифест, подписки и OTA-бинарники строго через физический WAN-интерфейс (`no_proxy`, собственный UDP-53 DNS-резолвер, ручная проверка 302-редиректов до 3 хопов с повторным WAN DNS и отбрасыванием Fake-IP `198.18.0.0/15`).

## 4. Пломба `fleet.sealed`

При `fleet.sealed = true` пользователь не может через веб-панель, редактор файлов, сброс настроек или восстановление бэкапа изменить секцию `fleet.*` или управляемые подписки. Изменения принимает только подписанный манифест (`ConfigWriteSource::FleetManifest`).

## 5. Риски NAND (`flash_safe`) vs USB (`managed_usb_profile`)

- **NAND (`ubifs`/`jffs2` / Lite):** работает в режиме `flash_safe` (OTA через `/tmp` со скриптом, `sync` перед заменой и проверкой HTTP-порта `1001`). Из-за ограниченного ресурса NAND частые OTA-обновления на NAND не рекомендуются.
- **Full + USB (`ext4`/`vfat`):** используется постоянный `update-guard.json` + `.bak` и 30-секундный таймер подтверждения после `TcpListener::bind`. Для снижения износа флешки включите `fleet.managed_usb_profile = true` — это перенесёт файловые логи в RAM (`/tmp/xkeen-route/xkeen-route.log`), не отключая постоянный `update-guard.json`.
