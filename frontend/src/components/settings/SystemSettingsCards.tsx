import { useEffect, useState, type ChangeEvent, type RefObject } from 'react'
import { apiPost } from '../../api'
import type { AppSettings, DnsEnhancedMode, RoutingPresetsConfig, StatusInfo } from '../../types'
import NumberInput from '../NumberInput'
import { HelpTip } from '../ui/HelpTip'
import { SegmentedControl } from '../ui/SegmentedControl'
import { ToggleSwitch } from '../ui/ToggleSwitch'
import { isLiteEdition } from '../../utils/edition'

const DEFAULT_ROUTING_PRESETS: RoutingPresetsConfig = {
  proxy_mode: 'blocked_only',
  torrent_trackers_mode: 'proxy',
  torrent_mode: 'direct',
  torrent_client_ports: [],
  ru_tlds_direct: true,
  block_quic: true,
  game_downloads_direct: false,
}

export interface GeoInfo {
  geoip: { size: number; updated_at: string }
  geosite: { size: number; updated_at: string }
}

interface SystemSettingsCardsProps {
  settings: AppSettings
  status?: StatusInfo | null
  saving: boolean
  patch: (fn: (s: AppSettings) => void) => void
  save: () => void
  adblockEnabled: boolean
  adblockBusy: boolean
  handleToggleAdblock: (enabled: boolean) => void
  svc: (action: string) => void
  svcBusy: string
  dnsMode: DnsEnhancedMode
  dnsModeBusy: boolean
  handleSetDnsMode: (mode: DnsEnhancedMode) => void
  geoInfo: GeoInfo | null
  geoUpdating: boolean
  handleUpdateGeo: () => void
  backups: string[]
  backupDir: string
  backupBusy: boolean
  backupFileRef: RefObject<HTMLInputElement>
  createBackup: () => void
  handleImportBackup: (e: ChangeEvent<HTMLInputElement>) => void
  restoreBackup: (name: string) => void
  deleteBackup: (name: string) => void
  notify?: (msg: string, isError?: boolean) => void
  onRoutingPresetsSaved?: (presets: RoutingPresetsConfig) => void
}

export function SystemSettingsCards({
  settings,
  status,
  saving,
  patch,
  save,
  adblockEnabled,
  adblockBusy,
  handleToggleAdblock,
  svc,
  svcBusy,
  dnsMode,
  dnsModeBusy,
  handleSetDnsMode,
  geoInfo,
  geoUpdating,
  handleUpdateGeo,
  backups,
  backupDir,
  backupBusy,
  backupFileRef,
  createBackup,
  handleImportBackup,
  restoreBackup,
  deleteBackup,
  notify,
  onRoutingPresetsSaved,
}: SystemSettingsCardsProps) {
  const [confirmReset, setConfirmReset] = useState(false)
  const [resetBusy, setResetBusy] = useState(false)
  const [presetsBusy, setPresetsBusy] = useState(false)
  const liteMode = isLiteEdition(status)

  const routingPresets: RoutingPresetsConfig = {
    ...DEFAULT_ROUTING_PRESETS,
    ...(settings.routing_presets || {}),
    torrent_client_ports: Array.isArray(settings.routing_presets?.torrent_client_ports)
      ? settings.routing_presets.torrent_client_ports
      : [],
  }
  const serializedTorrentPorts = routingPresets.torrent_client_ports.join(', ')
  const [torrentPortsDraft, setTorrentPortsDraft] = useState<string>(serializedTorrentPorts)

  useEffect(() => {
    setTorrentPortsDraft(serializedTorrentPorts)
  }, [serializedTorrentPorts])

  const isBlockedOnly = !routingPresets.proxy_mode || routingPresets.proxy_mode === 'blocked_only'

  const saveRoutingPresets = async (next: RoutingPresetsConfig, toastMsg?: string) => {
    const prevPresets: RoutingPresetsConfig = {
      ...routingPresets,
      torrent_client_ports: [...routingPresets.torrent_client_ports],
    }
    const prevDraft = prevPresets.torrent_client_ports.join(', ')
    setPresetsBusy(true)
    patch((s) => {
      s.routing_presets = next
    })
    try {
      await apiPost('settings', { routing_presets: next })
      onRoutingPresetsSaved?.(next)
      if (toastMsg) notify?.(toastMsg)
    } catch (e) {
      patch((s) => {
        s.routing_presets = prevPresets
      })
      setTorrentPortsDraft(prevDraft)
      notify?.(`Ошибка сохранения правил: ${e instanceof Error ? e.message : String(e)}`, true)
    } finally {
      setPresetsBusy(false)
    }
  }

  const handleApplyDefaultPresets = async () => {
    setPresetsBusy(true)
    try {
      const res = await apiPost<{ routing_presets?: RoutingPresetsConfig; message?: string }>(
        'routing/apply-default-presets',
        {}
      )
      const applied = res?.routing_presets || DEFAULT_ROUTING_PRESETS
      patch((s) => {
        s.routing_presets = applied
      })
      onRoutingPresetsSaved?.(applied)
      setTorrentPortsDraft((applied.torrent_client_ports || []).join(', '))
      notify?.(res?.message || 'Рекомендуемые правила маршрутизации применены')
    } catch (e) {
      notify?.(`Ошибка применения правил: ${e instanceof Error ? e.message : String(e)}`, true)
    } finally {
      setPresetsBusy(false)
    }
  }

  const handleCommitTorrentPorts = () => {
    const parsed = Array.from(
      new Set(
        torrentPortsDraft
          .split(/[\s,;]+/)
          .map((s) => parseInt(s.trim(), 10))
          .filter((n) => Number.isFinite(n) && n >= 1 && n <= 65535)
      )
    )
    setTorrentPortsDraft(parsed.join(', '))
    saveRoutingPresets(
      { ...routingPresets, torrent_client_ports: parsed },
      parsed.length > 0 ? `Порты торрент-клиентов сохранены (${parsed.join(', ')})` : 'Список портов торрент-клиентов очищен'
    )
  }

  const handleResetSettings = async () => {
    setResetBusy(true)
    try {
      await apiPost<{ reset?: boolean }>('settings/reset', {})
      notify?.('Настройки сброшены к значениям по умолчанию')
      window.location.reload()
    } catch (e) {
      notify?.(`Ошибка сброса настроек: ${e instanceof Error ? e.message : String(e)}`, true)
      setConfirmReset(false)
    } finally {
      setResetBusy(false)
    }
  }

  return (
    <>
          {/* ПРАВИЛА МАРШРУТИЗАЦИИ MIHOMO (БЛОК 1) */}
          <section className="card" data-testid="routing-presets-card">
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 8, marginBottom: 8, flexWrap: 'wrap' }}>
              <h2 style={{ margin: 0 }}>Правила маршрутизации</h2>
              <span className="badge badge-accent">
                {isBlockedOnly ? 'Только заблокированное' : 'Всё, кроме РФ'}
              </span>
            </div>

            <div style={{ marginBottom: 12 }}>
              <div style={{ display: 'flex', alignItems: 'center', gap: 6, marginBottom: 6 }}>
                <span style={{ fontSize: 13, fontWeight: 600 }}>Режим проксирования</span>
                <HelpTip text="«Только заблокированное» использует локальный шаблон refilter + zkeenip (YouTube, Discord, Telegram, Meta, AI и заблокированные ресурсы идут через VPN, остальное напрямую). «Всё, кроме РФ» направляет весь зарубежный трафик через VPN." />
              </div>
              <SegmentedControl
                fullWidth
                value={isBlockedOnly ? 'blocked_only' : 'all_except_ru'}
                onChange={(val) =>
                  saveRoutingPresets(
                    { ...routingPresets, proxy_mode: val },
                    val === 'blocked_only'
                      ? 'Включён режим «Только заблокированное» (refilter + zkeenip)'
                      : 'Включён режим «Всё, кроме РФ»'
                  )
                }
                options={[
                  { value: 'blocked_only', label: 'Только заблокированное', disabled: presetsBusy },
                  { value: 'all_except_ru', label: 'Всё, кроме РФ', disabled: presetsBusy },
                ]}
              />
              <p className="muted small" style={{ marginTop: 6, marginBottom: 0 }}>
                {isBlockedOnly
                  ? 'Локальный шаблон refilter + zkeenip: через VPN идут только заблокированные сервисы и домены, весь остальной трафик идёт напрямую без лишней нагрузки на VPS.'
                  : 'Весь зарубежный трафик идёт через VPN; российские домены и IP идут напрямую.'}
              </p>
            </div>

            <div className="row" style={{ justifyContent: 'space-between', alignItems: 'center', gap: 10 }} data-testid="torrent-trackers-row">
              <span style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                Трекеры
                <HelpTip text="Маршрут для сайтов трекеров (RuTracker, Rutor, Kinozal, NNM-Club и др.). Режим «Через VPN» открывает заблокированные сайты и HTTP-трекеры, а локальный retracker.local всегда идёт напрямую." />
              </span>
              <SegmentedControl
                size="sm"
                value={routingPresets.torrent_trackers_mode === 'direct' ? 'direct' : 'proxy'}
                onChange={(val) =>
                  saveRoutingPresets(
                    { ...routingPresets, torrent_trackers_mode: val },
                    val === 'proxy' ? 'Трекеры направлены через VPN' : 'Трекеры направлены напрямую'
                  )
                }
                options={[
                  { value: 'proxy', label: 'Через VPN', disabled: presetsBusy },
                  { value: 'direct', label: 'Напрямую', disabled: presetsBusy },
                ]}
              />
            </div>

            <div className="row" style={{ justifyContent: 'space-between', alignItems: 'center', gap: 10 }} data-testid="torrent-p2p-row">
              <span style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                Торренты и P2P
                <HelpTip text="Работает всегда, независимо от Zapret. Режим «Напрямую» пускает DHT/P2P-порты 6881–6889 и порты клиента мимо VPN (защита от DMCA и обрезки P2P на сервере)." />
              </span>
              <SegmentedControl
                size="sm"
                value={routingPresets.torrent_mode === 'proxy' ? 'proxy' : 'direct'}
                onChange={(val) =>
                  saveRoutingPresets(
                    { ...routingPresets, torrent_mode: val },
                    val === 'direct' ? 'Торренты и P2P направлены напрямую' : 'Торренты и P2P направлены через VPN'
                  )
                }
                options={[
                  { value: 'direct', label: 'Напрямую', disabled: presetsBusy },
                  { value: 'proxy', label: 'Через VPN', disabled: presetsBusy },
                ]}
              />
            </div>

            <div className="row" style={{ alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: 8 }}>
              <span style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                Порты торрент-клиентов
                <HelpTip text="Укажите порты входящих соединений ваших торрент-клиентов (например, 1569 для qBittorrent) через запятую. Трафик по этим портам обойдёт TPROXY и не будет копить UDP-сокеты в Mihomo." />
              </span>
              <div style={{ display: 'flex', gap: 6, flex: '1 1 200px', maxWidth: 280 }}>
                <input
                  className="input"
                  style={{ width: '100%' }}
                  data-testid="torrent-client-ports-input"
                  placeholder="Например: 1569, 51413"
                  value={torrentPortsDraft}
                  disabled={presetsBusy}
                  onChange={(e) => setTorrentPortsDraft(e.target.value)}
                  onBlur={handleCommitTorrentPorts}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') handleCommitTorrentPorts()
                  }}
                />
              </div>
            </div>

            <div className="row" style={{ justifyContent: 'space-between', alignItems: 'center' }}>
              <span style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                Блокировать QUIC (UDP 443)
                <HelpTip text="Отклоняет HTTP/3 (UDP 443), чтобы браузеры переходили на TCP/TLS и Mihomo корректно определял домены по SNI." />
              </span>
              <ToggleSwitch
                checked={routingPresets.block_quic}
                disabled={presetsBusy}
                onChange={(checked) =>
                  saveRoutingPresets(
                    { ...routingPresets, block_quic: checked },
                    checked ? 'Блокировка QUIC (UDP 443) включена' : 'Блокировка QUIC отключена'
                  )
                }
              />
            </div>

            <div className="row" style={{ justifyContent: 'space-between', alignItems: 'center' }}>
              <span style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                Игровые загрузки напрямую
                <HelpTip text="Направляет CDN скачивания игр Steam, PlayStation, Xbox и Epic Games напрямую в обход VPN для максимальной скорости." />
              </span>
              <ToggleSwitch
                checked={routingPresets.game_downloads_direct}
                disabled={presetsBusy}
                onChange={(checked) =>
                  saveRoutingPresets(
                    { ...routingPresets, game_downloads_direct: checked },
                    checked ? 'CDN игровых загрузок направлены напрямую' : 'Игровые загрузки идут по общим правилам'
                  )
                }
              />
            </div>

            {!isBlockedOnly && (
              <div className="row" style={{ justifyContent: 'space-between', alignItems: 'center' }}>
                <span style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                  РФ-домены (.ru / .su / .рф) напрямую
                  <HelpTip text="Направляет российские домены и GeoIP RU мимо VPN в режиме «Всё, кроме РФ»." />
                </span>
                <ToggleSwitch
                  checked={routingPresets.ru_tlds_direct}
                  disabled={presetsBusy}
                  onChange={(checked) =>
                    saveRoutingPresets(
                      { ...routingPresets, ru_tlds_direct: checked },
                      checked ? 'РФ-домены направлены напрямую' : 'РФ-домены идут по общим правилам'
                    )
                  }
                />
              </div>
            )}

            <div style={{ marginTop: 10, display: 'flex', justifyContent: 'flex-end' }}>
              <button
                type="button"
                className="btn sm primary"
                data-testid="apply-default-presets-btn"
                disabled={presetsBusy}
                onClick={handleApplyDefaultPresets}
              >
                {presetsBusy ? 'Применение…' : 'Применить рекомендуемые правила'}
              </button>
            </div>
          </section>

          {/* ADBLOCK */}
          <section className="card">
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 8 }}>
              <h2 style={{ margin: 0 }}>Блокировка рекламы (AdBlock)</h2>
              <span className={`badge ${adblockEnabled ? 'badge-online' : ''}`} style={{ color: adblockEnabled ? 'var(--green)' : 'var(--muted)' }}>
                {adblockEnabled ? 'Активно на роутере' : 'Отключено'}
              </span>
            </div>
            <p className="muted small">
              Блокирует рекламные баннеры, видеовставки, счетчики трекеров и аналитику для всех устройств в сети без установки расширений в браузеры (правило <code>category-ads-all</code> из базы GeoSite).
            </p>
            <div className="row" style={{ justifyContent: 'space-between', alignItems: 'center' }}>
              <span>Включить AdBlock для всех устройств</span>
              <div style={{ display: 'inline-flex', alignItems: 'center', gap: 10 }}>
                <ToggleSwitch
                  checked={adblockEnabled}
                  disabled={adblockBusy}
                  onChange={(checked) => handleToggleAdblock(checked)}
                />
                <span style={{ fontSize: 13, minWidth: 64, color: adblockEnabled ? 'var(--green)' : 'var(--muted)' }}>
                  {adblockBusy ? '…' : adblockEnabled ? 'Да' : 'Нет'}
                </span>
              </div>
            </div>
          </section>

          {/* RCI (KEENETIC) */}
          <section className="card">
            <h2>🔌 RCI (Keenetic)</h2>
            <label className="row"><span>Host</span>
              <input className="input" value={settings.rci.host} onChange={(e) => patch((s) => (s.rci.host = e.target.value))} />
            </label>
            <label className="row"><span>Порт</span>
              <NumberInput
                min={1}
                max={65535}
                fallback={79}
                value={settings.rci.port}
                onChange={(val) => patch((s) => (s.rci.port = val))}
              />
            </label>
            <label className="row"><span>Логин</span>
              <input className="input" value={settings.rci.login} onChange={(e) => patch((s) => (s.rci.login = e.target.value))} />
            </label>
            <label className="row"><span>Пароль (fallback)</span>
              <input className="input" type="password" value={settings.rci.password} onChange={(e) => patch((s) => (s.rci.password = e.target.value))} />
            </label>
            <label className="row"><span>Токен (X-Ndma-Tkn)</span>
              <input className="input" value={settings.rci.token} placeholder="пусто = из /opt/etc/xkeen/xkeen.json"
                onChange={(e) => patch((s) => (s.rci.token = e.target.value))} />
            </label>
            <p className="muted small">Если токен не задан, панель возьмёт его из /opt/etc/xkeen/xkeen.json; иначе — challenge-auth.</p>
          </section>

          {/* СЕРВИС XKEEN */}
          <section className="card">
            <h2>🖥 Сервис XKeen</h2>
            <p className="muted small">Restart перегенерирует config.yaml — настройки маршрутизации возвращаются к исходным (до любых изменений из панели).</p>
            <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
              <button className="btn" disabled={svcBusy !== ''} onClick={() => svc('status')}>📊 Статус</button>
              <button className="btn" disabled={svcBusy !== ''} onClick={() => svc('start')}>▶ Старт</button>
              <button className="btn" disabled={svcBusy !== ''} onClick={() => svc('restart')}>🔄 Рестарт</button>
              <button className="btn" style={{ borderColor: 'var(--red)', color: 'var(--red)' }} disabled={svcBusy !== ''} onClick={() => { if (confirm('Остановить сервис XKeen? Интернет через прокси пропадёт.')) svc('stop') }}>⏹ Стоп</button>
            </div>
            <label className="row" style={{ marginTop: 10 }}><span>Init-скрипт XKeen</span>
              <input className="input" value={settings.system?.xkeen_init ?? '/opt/etc/init.d/S05xkeen'}
                onChange={(e) => patch((s) => (s.system.xkeen_init = e.target.value))} />
            </label>
          </section>

          {/* DNS РЕЖИМ (MIHOMO) */}
          <section className="card">
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: 8 }}>
              <h2 style={{ margin: 0 }}>🧭 DNS Режим (Mihomo)</h2>
              <span className="badge" style={{ textTransform: 'uppercase' }}>{dnsMode}</span>
            </div>
            <p className="muted small">Режим обработки DNS-запросов ядром. Изменение режима перезапускает службу DNS.</p>
            <div className="tile-options-grid" style={{ gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))' }}>
              <label className={`option-tile-card ${dnsMode === 'fake-ip' ? 'active' : ''}`}>
                <div className="option-tile-header">
                  <input
                    type="radio"
                    name="dns_mode_setting"
                    checked={dnsMode === 'fake-ip'}
                    onChange={() => handleSetDnsMode('fake-ip')}
                    disabled={dnsModeBusy}
                  />
                  <span className="option-tile-title" style={{ display: 'inline-flex', alignItems: 'center', gap: 4 }}>
                    ⚡ Fake-IP
                    <HelpTip text="Fake-IP: роутер мгновенно выдаёт виртуальный IP без ожидания DNS-ответа. Redir-Host: классический DNS-режим, совместимый со всеми устройствами." />
                  </span>
                  <span className="badge badge-accent" style={{ fontSize: 10, padding: '1px 5px', marginLeft: 'auto' }}>
                    Рекомендуется
                  </span>
                </div>
                <div className="option-tile-desc">
                  Мгновенный отклик DNS (~1 мс), эффективный обход DPI и блокировок, идеален для стримов, мессенджеров и игр.
                </div>
              </label>

              <label className={`option-tile-card ${dnsMode === 'redir-host' ? 'active' : ''}`}>
                <div className="option-tile-header">
                  <input
                    type="radio"
                    name="dns_mode_setting"
                    checked={dnsMode === 'redir-host'}
                    onChange={() => handleSetDnsMode('redir-host')}
                    disabled={dnsModeBusy}
                  />
                  <span className="option-tile-title">🌐 Redir-Host</span>
                  <span className="badge" style={{ fontSize: 10, padding: '1px 5px', marginLeft: 'auto' }}>
                    Прямой
                  </span>
                </div>
                <div className="option-tile-desc">
                  Классический резолв реальных IP-адресов. Используйте, если требуются локальные домены роутера (.keenetic.io / Home LAN).
                </div>
              </label>
            </div>
          </section>


          {/* GEOIP / GEOSITE */}
          <section className="card">
            <h2>🔄 Базы данных GeoIP и GeoSite</h2>
            <p className="muted small">
              Используются ядром Mihomo для точного определения стран и категорий сайтов (включая списки рекламы AdBlock). Загрузка выполняется через прокси Mihomo для стабильности.
            </p>
            <div className="stats-grid four-col" style={{ marginBottom: 12 }}>
              <div className="stat-card">
                <div className="stat-label">База GeoIP</div>
                <div className="stat-value" style={{ fontSize: 16 }}>
                  {geoInfo?.geoip?.size ? `${(geoInfo.geoip.size / (1024 * 1024)).toFixed(1)} МБ` : '—'}
                </div>
                <div className="muted small">
                  {geoInfo?.geoip?.updated_at && !/^\d{4}-01-01/.test(geoInfo.geoip.updated_at) && geoInfo.geoip.updated_at !== 'Неизвестно'
                    ? geoInfo.geoip.updated_at
                    : 'Не обновлялось'}
                </div>
              </div>
              <div className="stat-card">
                <div className="stat-label">База GeoSite</div>
                <div className="stat-value" style={{ fontSize: 16 }}>
                  {geoInfo?.geosite?.size ? `${(geoInfo.geosite.size / (1024 * 1024)).toFixed(1)} МБ` : '—'}
                </div>
                <div className="muted small">{geoInfo?.geosite?.updated_at || 'Meta Rules Dat'}</div>
              </div>
              <div className="stat-card">
                <div className="stat-label">Источник баз</div>
                <div className="stat-value" style={{ fontSize: 14, color: '#38bdf8' }}>
                  MetaCubeX
                </div>
                <div className="muted small">Загрузка через прокси</div>
              </div>
              <div className="stat-card">
                <div className="stat-label">Интеграция</div>
                <div className="stat-value" style={{ fontSize: 14, color: '#22c55e' }}>
                  ✓ Активны
                </div>
                <div className="muted small">Маршрутизация & AdBlock</div>
              </div>
            </div>
            <button
              type="button"
              className="btn primary"
              onClick={handleUpdateGeo}
              disabled={geoUpdating}
            >
              {geoUpdating ? '⏳ Загрузка баз (может занять до 1 мин)…' : '🔄 Обновить GeoIP / GeoSite базы'}
            </button>
          </section>

          {/* MIHOMO */}
          <section className="card">
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: 10 }}>
              <h2 style={{ margin: 0 }}>⚙️ Mihomo</h2>
              <button
                type="button"
                className="btn sm primary"
                onClick={() => window.dispatchEvent(new CustomEvent('xr:open-mihomo-modal'))}
                title="Открыть список релизов MetaCubeX и обновить ядро Mihomo"
              >
                🚀 Релизы и обновление ядра
              </button>
            </div>
            <label className="row"><span>Host</span>
              <input className="input" value={settings.mihomo.host} onChange={(e) => patch((s) => (s.mihomo.host = e.target.value))} />
            </label>
            <label className="row"><span>Порт</span>
              <NumberInput
                min={1}
                max={65535}
                fallback={9090}
                value={settings.mihomo.port}
                onChange={(val) => patch((s) => (s.mihomo.port = val))}
              />
            </label>
            <label className="row"><span>Secret</span>
              <input className="input" value={settings.mihomo.secret} onChange={(e) => patch((s) => (s.mihomo.secret = e.target.value))} />
            </label>
            <label className="row"><span>Путь к config.yaml</span>
              <input className="input" value={settings.mihomo.config_path} onChange={(e) => patch((s) => (s.mihomo.config_path = e.target.value))} />
            </label>
            <label className="row"><span>Провайдеры групп устройств</span>
              <input
                className="input"
                placeholder="пусто = авто из config.yaml"
                value={(Array.isArray(settings?.mihomo?.device_providers) ? settings.mihomo.device_providers : []).join(', ')}
                onChange={(e) => patch((s) => (s.mihomo.device_providers = e.target.value.split(',').map((x) => x.trim()).filter(Boolean)))}
              />
            </label>
            <label className="row"><span>Лимит памяти Go GC (GOMEMLIMIT, МБ)</span>
              <NumberInput
                min={0}
                max={512}
                fallback={0}
                value={settings.mihomo.gomemlimit_mb ?? 0}
                onChange={(val) => patch((s) => (s.mihomo.gomemlimit_mb = val))}
              />
            </label>
            <p className="muted small">0 = автоподбор по ОЗУ роутера (112 МБ для 512 МБ RAM, 72 МБ для 256 МБ RAM). Позволяет избежать раздувания Mihomo в памяти.</p>
          </section>

          {/* БЭКАПЫ */}
          <section className="card">
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: 6, flexWrap: 'wrap', gap: 8 }}>
              <h2 style={{ margin: 0 }}>💾 Бэкапы (.xkbak)</h2>
              <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
                {liteMode ? (
                  <a
                    className="btn sm primary"
                    href="/api/backups/export-direct"
                    download
                    data-testid="lite-backup-download-btn"
                    title="Скачать полный снимок конфигурации в файл на компьютер (без записи на внутреннюю память роутера)"
                  >
                    ⬇ Скачать бэкап (.xkbak)
                  </a>
                ) : (
                  <button className="btn sm primary" onClick={createBackup} disabled={backupBusy}>
                    {backupBusy ? 'Создание…' : '＋ Создать бэкап'}
                  </button>
                )}
                <button
                  className="btn sm"
                  onClick={() => backupFileRef.current?.click()}
                  disabled={backupBusy}
                  title={liteMode ? 'Восстановить конфигурацию напрямую из файла .xkbak' : 'Загрузить архив бэкапа с компьютера'}
                >
                  {liteMode ? '📤 Восстановить из файла' : '📤 Загрузить архив'}
                </button>
                {!confirmReset ? (
                  <button
                    type="button"
                    className="btn sm danger"
                    disabled={backupBusy || resetBusy}
                    title="Сбросить все настройки панели к значениям по умолчанию"
                    onClick={() => setConfirmReset(true)}
                  >
                    🗑️ Сбросить настройки
                  </button>
                ) : (
                  <>
                    <button
                      type="button"
                      className="btn sm danger"
                      disabled={backupBusy || resetBusy}
                      onClick={handleResetSettings}
                    >
                      {resetBusy ? 'Сброс…' : 'Подтвердить сброс'}
                    </button>
                    <button
                      type="button"
                      className="btn sm ghost"
                      disabled={resetBusy}
                      onClick={() => setConfirmReset(false)}
                    >
                      Отмена
                    </button>
                  </>
                )}
                <input
                  ref={backupFileRef}
                  type="file"
                  accept=".xkbak,.tar.gz,.tar,.zip"
                  style={{ display: 'none' }}
                  onChange={handleImportBackup}
                />
              </div>
            </div>
            {liteMode ? (
              <p className="muted small">
                В Lite-версии бэкапы не сохраняются во внутреннюю память роутера, а скачиваются и восстанавливаются напрямую через браузер.
              </p>
            ) : (
              <>
                <p className="muted small">Снимок config.yaml (Mihomo) + config.json (панель). Каталог: {backupDir || '…'}</p>
                <div className="modal-list" style={{ marginTop: 10 }}>
                  {backups.length === 0 && <p className="muted small">Бэкапов пока нет.</p>}
                  {backups.map((b) => (
                    <div key={b} className="check-row" style={{ display: 'flex', gap: 6, alignItems: 'center' }}>
                      <span className="server-name" style={{ flex: 1 }}>{b}</span>
                      <button className="btn sm" disabled={backupBusy} onClick={() => restoreBackup(b)}>Восстановить</button>
                      <a className="btn sm ghost" href={`/api/backups/export/${encodeURIComponent(b)}`} download title="Скачать архив бэкапа (.xkbak)">
                        ⬇ .xkbak
                      </a>
                      <button className="btn sm ghost" disabled={backupBusy} onClick={() => deleteBackup(b)}>✕</button>
                    </div>
                  ))}
                </div>
                <label className="row" style={{ marginTop: 10 }}><span>Каталог бэкапов</span>
                  <input className="input" value={settings.system?.backup_dir ?? ''}
                    onChange={(e) => patch((s) => (s.system.backup_dir = e.target.value))} />
                </label>
              </>
            )}
          </section>

          {/* ПАНЕЛЬ */}
          <section className="card">
            <h2>🖥 Панель</h2>
            <label className="row"><span>Интервал автообновления, сек</span>
              <NumberInput
                min={3}
                max={300}
                step={1}
                fallback={10}
                value={settings.refresh_interval_sec}
                onChange={(val) => patch((s) => (s.refresh_interval_sec = val))}
              />
            </label>
            <label className="row"><span>Уровень логов</span>
              <select className="select" value={settings.logs?.level ?? 'info'}
                onChange={(e) => patch((s) => { s.logs.level = e.target.value })}>
                <option value="info">info (подробно)</option>
                <option value="warn">warn (предупреждения и ошибки)</option>
                <option value="error">error (только ошибки)</option>
              </select>
            </label>
            <div className="row" style={{ justifyContent: 'space-between', alignItems: 'center' }}>
              <span>Логировать HTTP-запросы к панели</span>
              <ToggleSwitch
                checked={settings.logs?.log_requests ?? true}
                onChange={(checked) => patch((s) => (s.logs.log_requests = checked))}
                label="Логировать HTTP-запросы к панели"
                size="sm"
              />
            </div>
            <label className="row"><span>Удалённый syslog (host:port, UDP)</span>
              <input className="input" placeholder="пусто = не отправлять, напр. 192.168.2.10:514"
                value={settings.logs?.remote_syslog ?? ''}
                onChange={(e) => patch((s) => (s.logs.remote_syslog = e.target.value))} />
            </label>
            <p className="muted small">Syslog начнёт работать после перезапуска панели (restart в разделе «Сервис XKeen» не нужен — перезапуск S99xkeen-route).</p>
            <button className="btn primary" onClick={save} disabled={saving}>
              {saving ? 'Сохранение…' : '💾 Сохранить настройки'}
            </button>
            <p className="muted small">Конфиг хранится в <code>/opt/etc/xkeen-route/config.json</code>.</p>

            <div style={{ marginTop: 14, borderTop: '1px solid var(--border)', paddingTop: 12 }}>
              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 12, flexWrap: 'wrap' }}>
                <span className="muted small">
                  Версия панели: <b style={{ color: 'var(--text-bright)' }}>{status?.version || '…'}</b>
                </span>
                <button
                  type="button"
                  className="btn sm"
                  onClick={() => window.dispatchEvent(new CustomEvent('xr:open-update-modal'))}
                  title="Открыть окно управления версией и обновления панели"
                >
                  🚀 Меню обновления панели
                </button>
              </div>
            </div>
          </section>
    </>
  )
}