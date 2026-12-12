# Спецификация абстракции Tier-2 БС-провайдеров в `failover/` (резервный транспорт на случай закрытия VK TURN)

> **Статус:** Архитектурная спецификация (Design Spec v1.0, 2026-12-12)  
> **Контекст:** После отключения анонимных звонков ВКонтакте (`error_code=960`, 02.12.2026), ОК и Сбер Jazz единственной рабочей точкой входа для VK TURN остался `Авто ВК` (`auto_js`). В случае полного закрытия/блокировки VK TURN панель XKeen Route должна поддерживать независимые резервные БС-транспорты уровня Tier 2 **без смешивания сырых протоколов в ядро `csqttr`**.

---

## 1. Ключевые архитектурные принципы

1. **Изоляция ядер и процессов (Zero Protocol Mixing):**
   - `csqttr` отвечает исключительно за транспорт VK TURN + DTLS/WRAP-SRTP + TUN `csq0`.
   - Альтернативные БС-транспорты (`DION + SRTP`, `VLESS + XHTTP CDN`, `MasterDNSVPN`) работают как **независимые провайдеры Tier 2** со своими жизненными циклами (или штатными прокси-узлами Mihomo).
2. **Единый интерфейс Tier-2 провайдера для `failover/`:**
   - Модуль `failover/` не должен знать детали конкретного обфускатора. Он опирается на единый контракт готовности и прокси-вывода:
     - `provider_id: &'static str` (например `"vkturn"`, `"dion_srtp"`, `"vless_xhttp"`, `"masterdnsvpn"`),
     - `proxy_name: &'static str` (метка `[БС]` в Mihomo YAML, например `"📞 VK-туннель [БС]"`, `"🎥 DION [БС]"`, `"🌐 XHTTP CDN [БС]"`, `"🛟 DNS-резерв [БС]"`),
     - `tier_priority: u8` (приоритет переключения при активных БС: `1 = основной БС`, `2 = тёплый резерв`, `3 = аварийный текстовый канал`),
     - `bandwidth_class: BandwidthClass` (`High` >= 20 Мбит/с для видео/стриминга, `Medium` 3–20 Мбит/с, `EmergencyLow` < 2 Мбит/с только для мессенджеров/уведомлений),
     - `is_ready(&self) -> bool` (проверка живого data-plane, аналогично `VkTurnRuntime::tunnel_ready()` — не ICMP до VPS!),
     - `traffic_rx_tx_bps(&self) -> (u64, u64)`,
     - `start()` / `stop()` / `health_probe()`.
3. **Совместимость с текущей схемой 2 каналов (`Direct` vs `БС/VPS`):**
   - Канал 1: всегда `🟢 Direct`.
   - Канал 2 (Mihomo): при `is_whitelist = true` трафик идёт в активный Tier-2 `[БС]` провайдер с наивысшим приоритетом среди `is_ready() == true`.

---

## 2. Кандидаты Tier-2 провайдеров

### 2.1. `DION + SRTP` (`provider_id = "dion_srtp"`, `BandwidthClass::High`)
- **Назначение:** Главный высокоскоростной резерв (70+ Мбит/с по замерам сообщества, декабрь 2026) поверх звонков DION.
- **Интеграция в Mihomo:**
  - Внешний бинарник клиента поднимает TUN (`dion0` + отдельная таблица маршрутизации, аналогично `csq0`) либо локальный SOCKS5 (`127.0.0.1:<port>`).
  - В `config.yaml` генерируется file-провайдер или `direct` outbound с `interface-name: dion0` (или `socks5` outbound) и пометкой `[БС]` + добавлением в `whitelist_providers`.
- **Исключения iptables:** подсети DION + исключение из `xkeen`/`zapret` по аналогии с `VK_NETWORK_CIDRS`.

### 2.2. `VLESS + XHTTP CDN` (`provider_id = "vless_xhttp"`, `BandwidthClass::Medium` / `High`)
- **Назначение:** Беспроцессный резерв на базе уже установленного ядра **Mihomo** (без отдельного демона на роутере), работающий через разрешённые CDN/российские домены из белого списка или CDN-прокладки.
- **Интеграция в `failover/`:**
  - Автоматически классифицируется `is_whitelist_server_full()` по тегу `[БС]` или включению в `whitelist_providers`.
  - В политике `failover` уступает по приоритету высокоскоростному `vkturn`/`dion_srtp` и подхватывает при их падении.

### 2.3. `MasterDNSVPN` (`provider_id = "masterdnsvpn"`, `BandwidthClass::EmergencyLow`)
- **Назначение:** Аварийный канал последней надежды (~0.6 Мбит/с) поверх UDP/53 (авторитативный DNS-туннель) для Telegram/SSH/управления роутером при полном закрытии WebRTC/CDN.
- **Ограничения для роутера:**
  - Строгий фильтр в политике `failover`: пока активен `EmergencyLow`, крупные фоновые задачи (OTA-скачивания, обновление гео-баз, торренты) **блокируются**, чтобы не забить канал `0.6 Мбит/с`.
  - Подключается к Mihomo только как `socks5` outbound (`127.0.0.1:<dnsvpn_port>`) и не перехватывает порт `53` самого роутера (`AdGuard Home` на `5353` не затрагивается).

---

## 3. Предлагаемый Rust-трейт для `backend/src/failover/`

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum WhitelistBandwidthClass {
    High,         // VK TURN, DION+SRTP
    Medium,       // VLESS+XHTTP
    EmergencyLow, // MasterDNSVPN (~0.6 Mbps)
}

#[derive(Debug, Clone)]
pub struct Tier2ProviderDescriptor {
    pub id: &'static str,
    pub mihomo_proxy_name: &'static str,
    pub priority: u8,
    pub bandwidth_class: WhitelistBandwidthClass,
    pub ready: bool,
    pub last_rtt_ms: Option<u32>,
}
```

- `failover::quarantine` и `failover::switcher` выбирают среди всех `Tier2ProviderDescriptor` с `ready == true` провайдер с минимальным `priority` (при равенстве — `High` > `Medium` > `EmergencyLow`), а при потере `ready` за 1–2 тика переключают селектор `[БС]` на следующий живой резерв без обрыва `Direct`-трафика.
