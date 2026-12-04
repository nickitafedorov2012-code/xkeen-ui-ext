import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { createRef } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { act } from 'react'
import { SystemSettingsCards } from './settings/SystemSettingsCards'
import type { AppSettings } from '../types'

const apiPostMock = vi.fn().mockResolvedValue({ saved: true, applied: true })

vi.mock('../api', () => ({
  apiPost: (...args: unknown[]) => apiPostMock(...args),
}))

function baseSettings(): AppSettings {
  return {
    rci: { host: '127.0.0.1', port: 79, login: 'admin', password: '', use_https: false, token: '' },
    mihomo: { host: '127.0.0.1', port: 9090, secret: '', config_path: '/opt/etc/mihomo/config.yaml', device_providers: [], gomemlimit_mb: 0 },
    routing_presets: {
      proxy_mode: 'blocked_only',
      torrent_trackers_mode: 'proxy',
      torrent_mode: 'direct',
      torrent_client_ports: [1569],
      ru_tlds_direct: true,
      block_quic: true,
      game_downloads_direct: false,
    },
    failover: {
      enabled: false,
      ping_threshold_ms: 300,
      priority_server: '',
      auto_restore_priority: true,
      interval_secs: 60,
      device_failover_enabled: false,
    },
    refresh_interval_sec: 10,
    system: { xkeen_init: '/opt/etc/init.d/S05xkeen', backup_dir: '/opt/backups' },
    logs: { level: 'info', remote_syslog: '', log_requests: false },
  }
}

describe('SystemSettingsCards — Правила маршрутизации (Блок 1)', () => {
  let container: HTMLDivElement | null = null
  let root: Root | null = null

  beforeEach(() => {
    apiPostMock.mockClear()
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
  })

  afterEach(() => {
    act(() => {
      root?.unmount()
    })
    container?.remove()
    container = null
    root = null
  })

  it('показывает режим «Только заблокированное» по умолчанию и скрывает тумблер РФ-доменов', async () => {
    const settings = baseSettings()
    await act(async () => {
      root!.render(
        <SystemSettingsCards
          settings={settings}
          saving={false}
          patch={vi.fn()}
          save={vi.fn()}
          adblockEnabled={false}
          adblockBusy={false}
          handleToggleAdblock={vi.fn()}
          svc={vi.fn()}
          svcBusy=""
          dnsMode="fake-ip"
          dnsModeBusy={false}
          handleSetDnsMode={vi.fn()}
          geoInfo={null}
          geoUpdating={false}
          handleUpdateGeo={vi.fn()}
          backups={[]}
          backupDir="/opt/backups"
          backupBusy={false}
          backupFileRef={createRef<HTMLInputElement>()}
          createBackup={vi.fn()}
          handleImportBackup={vi.fn()}
          restoreBackup={vi.fn()}
          deleteBackup={vi.fn()}
          notify={vi.fn()}
        />
      )
    })

    const card = container!.querySelector('[data-testid="routing-presets-card"]')
    expect(card).toBeTruthy()
    const radios = Array.from(card!.querySelectorAll('[role="radio"]'))
    const blockedRadio = radios.find((r) => r.textContent?.includes('Только заблокированное'))
    expect(blockedRadio?.getAttribute('aria-checked')).toBe('true')
    expect(card!.textContent).not.toContain('РФ-домены')
    const portsInput = card!.querySelector('[data-testid="torrent-client-ports-input"]') as HTMLInputElement | null
    expect(portsInput?.value).toBe('1569')
  })

  it('показывает тумблер РФ-доменов в режиме «Всё, кроме РФ» и вызывает apply-default-presets', async () => {
    const settings = baseSettings()
    settings.routing_presets!.proxy_mode = 'all_except_ru'
    await act(async () => {
      root!.render(
        <SystemSettingsCards
          settings={settings}
          saving={false}
          patch={vi.fn()}
          save={vi.fn()}
          adblockEnabled={false}
          adblockBusy={false}
          handleToggleAdblock={vi.fn()}
          svc={vi.fn()}
          svcBusy=""
          dnsMode="fake-ip"
          dnsModeBusy={false}
          handleSetDnsMode={vi.fn()}
          geoInfo={null}
          geoUpdating={false}
          handleUpdateGeo={vi.fn()}
          backups={[]}
          backupDir="/opt/backups"
          backupBusy={false}
          backupFileRef={createRef<HTMLInputElement>()}
          createBackup={vi.fn()}
          handleImportBackup={vi.fn()}
          restoreBackup={vi.fn()}
          deleteBackup={vi.fn()}
          notify={vi.fn()}
        />
      )
    })

    const card = container!.querySelector('[data-testid="routing-presets-card"]')
    expect(card!.textContent).toContain('РФ-домены')
    const applyBtn = card!.querySelector('[data-testid="apply-default-presets-btn"]') as HTMLButtonElement | null
    expect(applyBtn).toBeTruthy()
    await act(async () => {
      applyBtn!.click()
    })
    expect(apiPostMock).toHaveBeenCalledWith('routing/apply-default-presets', {})
  })

  it('показывает два независимых переключателя: «Трекеры» (Через VPN) и «Торренты и P2P» (Напрямую)', async () => {
    const settings = baseSettings()
    const patchMock = vi.fn()
    await act(async () => {
      root!.render(
        <SystemSettingsCards
          settings={settings}
          saving={false}
          patch={patchMock}
          save={vi.fn()}
          adblockEnabled={false}
          adblockBusy={false}
          handleToggleAdblock={vi.fn()}
          svc={vi.fn()}
          svcBusy=""
          dnsMode="fake-ip"
          dnsModeBusy={false}
          handleSetDnsMode={vi.fn()}
          geoInfo={null}
          geoUpdating={false}
          handleUpdateGeo={vi.fn()}
          backups={[]}
          backupDir="/opt/backups"
          backupBusy={false}
          backupFileRef={createRef<HTMLInputElement>()}
          createBackup={vi.fn()}
          handleImportBackup={vi.fn()}
          restoreBackup={vi.fn()}
          deleteBackup={vi.fn()}
          notify={vi.fn()}
        />
      )
    })

    const trackersRow = container!.querySelector('[data-testid="torrent-trackers-row"]')
    const p2pRow = container!.querySelector('[data-testid="torrent-p2p-row"]')
    expect(trackersRow).toBeTruthy()
    expect(p2pRow).toBeTruthy()

    const trackersRadios = Array.from(trackersRow!.querySelectorAll('[role="radio"]'))
    expect(trackersRadios.find((r) => r.textContent?.includes('Через VPN'))?.getAttribute('aria-checked')).toBe('true')
    const p2pRadios = Array.from(p2pRow!.querySelectorAll('[role="radio"]'))
    expect(p2pRadios.find((r) => r.textContent?.includes('Напрямую'))?.getAttribute('aria-checked')).toBe('true')

    const trackersDirectBtn = trackersRadios.find((r) => r.textContent?.includes('Напрямую')) as HTMLButtonElement | undefined
    expect(trackersDirectBtn).toBeTruthy()
    await act(async () => {
      trackersDirectBtn!.click()
    })
    expect(apiPostMock).toHaveBeenCalledWith(
      'settings',
      expect.objectContaining({
        routing_presets: expect.objectContaining({
          torrent_trackers_mode: 'direct',
          torrent_mode: 'direct',
        }),
      })
    )
  })
})
