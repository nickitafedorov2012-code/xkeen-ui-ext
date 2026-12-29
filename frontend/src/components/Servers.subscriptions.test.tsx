import { afterEach, describe, expect, it, vi } from 'vitest'
import { act, type ComponentProps } from 'react'
import { createRoot } from 'react-dom/client'
import Servers from './Servers'
import ShareNodeModal from './ShareNodeModal'
import { IgnoreListModal } from './servers/IgnoreListModal'
import { ActiveServerBanner } from './servers/ActiveServerBanner'
import { SubscriptionsModal } from './servers/SubscriptionsModal'

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true })
const response = (data: unknown) => new Response(JSON.stringify({ success: true, data }), { headers: { 'Content-Type': 'application/json' } })
function button(container: HTMLElement, label: string) {
  const found = Array.from(container.querySelectorAll('button')).find((item) => item.textContent?.includes(label))
  if (!found) throw new Error(`Button not found: ${label}`)
  return found
}
describe('subscription controls', () => {
  afterEach(() => { vi.unstubAllGlobals(); localStorage.clear() })
  it('allows adding the first subscription when the list is empty', async () => {
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => response(String(input) === '/api/providers' ? { providers: [] } : { servers: [] })))
    const container = document.createElement('div'); document.body.appendChild(container)
    const root = createRoot(container)
    try {
      await act(async () => { root.render(<Servers notify={vi.fn()} />) })
      await act(async () => { button(container, 'Подписки').click() })
      expect(container.textContent).toContain('Нет активных подписок')
      await act(async () => { button(container, 'Добавить новую подписку').click() })
      expect(container.querySelector('input[placeholder^="ID"]')).not.toBeNull()
    } finally { await act(async () => { root.unmount() }); container.remove() }
  })
  it('shows the loading failure and retries without confusing it with an empty list', async () => {
    let fail = true
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      if (String(input) === '/api/providers') {
        if (fail) throw new Error('timeout')
        return response({ providers: [{ id: 'sample', name: 'Sample', count: 1, enabled: true }] })
      }
      return response({ servers: [] })
    }))
    const container = document.createElement('div'); document.body.appendChild(container)
    const root = createRoot(container)
    try {
      await act(async () => { root.render(<Servers notify={vi.fn()} />) })
      await act(async () => { button(container, 'Подписки').click() })
      expect(container.querySelector('[role="alert"]')?.textContent).toContain('Не удалось загрузить список подписок')
      expect(container.textContent).not.toContain('Нет активных подписок')
      expect(container.textContent).toContain('Добавить новую подписку')
      fail = false
      await act(async () => { button(container, 'Повторить').click() })
      expect(container.querySelector('[role="alert"]')).toBeNull()
      expect(container.textContent).toContain('Sample')
    } finally { await act(async () => { root.unmount() }); container.remove() }
  })
  it('keeps the last subscription list if a later refresh fails', async () => {
    let fail = false
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      if (String(input) === '/api/providers') {
        if (fail) throw new Error('timeout')
        return response({ providers: [{ id: 'sample', name: 'Sample', count: 1, enabled: true }] })
      }
      return response({ servers: [] })
    }))
    const container = document.createElement('div'); document.body.appendChild(container)
    const root = createRoot(container)
    try {
      await act(async () => { root.render(<Servers notify={vi.fn()} />) })
      fail = true
      await act(async () => { container.querySelector<HTMLButtonElement>('button[title="Обновить список"]')!.click() })
      await act(async () => { button(container, 'Подписки').click() })
      expect(container.textContent).toContain('Sample')
      expect(container.querySelector('[role="alert"]')?.textContent).toContain('Показаны последние загруженные данные')
    } finally { await act(async () => { root.unmount() }); container.remove() }
  })

  it('renders servers and the subscription button while providers are still loading', async () => {
    let finish!: (value: Response) => void
    const pending = new Promise<Response>((resolve) => { finish = resolve })
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      if (String(input) === '/api/providers') return pending
      if (String(input) === '/api/servers') return response({ servers: [{
        id: 'slow-test', name: 'Пример сервера', protocol: 'VLESS', host: 'example.com', port: 443,
        ping_ms: 10, is_active: false, is_priority: false, is_pool: false, is_whitelist: false,
      }] })
      return response({ servers: [] })
    }))
    const container = document.createElement('div'); document.body.appendChild(container)
    const root = createRoot(container)
    try {
      await act(async () => { root.render(<Servers notify={vi.fn()} />) })
      expect(container.textContent).toContain('Пример сервера')
      await act(async () => { button(container, 'Подписки').click() })
      expect(container.textContent).toContain('Загрузка подписок…')
      expect(container.textContent).not.toContain('Нет активных подписок')
    } finally {
      await act(async () => { finish(response({ providers: [] })) })
      await act(async () => { root.unmount() }); container.remove()
    }
  })

  it('renders FREE-VPN, FREE-WL, Fastest and Fallback cards even when showPools is false, while hiding PROXY', async () => {
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      if (String(input) === '/api/providers') {
        return response({ providers: [
          { id: 'free_vpn', name: 'Бесплатный VPN', count: 20, enabled: true },
          { id: 'free_wl', name: 'Бесплатный обход БС', count: 15, enabled: true },
        ] })
      }
      if (String(input) === '/api/servers') {
        return response({ servers: [
          {
            id: 'free_vpn', name: '🆓 Бесплатный VPN (Авто)', protocol: 'FREE-VPN', host: 'pool', port: 0,
            ping_ms: 85, is_active: false, is_priority: false, is_pool: true, is_whitelist: false, provider: 'free_vpn',
          },
          {
            id: 'free_wl', name: '🛡️ Бесплатный обход БС (Авто)', protocol: 'FREE-WL', host: 'pool', port: 0,
            ping_ms: 95, is_active: false, is_priority: false, is_pool: true, is_whitelist: true, provider: 'free_wl',
          },
          {
            id: 'Fastest', name: '⚡ Fastest (Авто)', protocol: 'URL-TEST', host: 'Авто: NL', port: 0,
            ping_ms: 50, is_active: false, is_priority: false, is_pool: true, is_whitelist: false,
          },
          {
            id: 'Fallback', name: '🛡️ Fallback (Авто)', protocol: 'FALLBACK', host: 'Авто: NL', port: 0,
            ping_ms: 60, is_active: false, is_priority: false, is_pool: true, is_whitelist: false,
          },
          {
            id: 'PROXY', name: '🌐 PROXY', protocol: 'POOL (SELECTOR)', host: 'Выбран: NL', port: 0,
            ping_ms: 50, is_active: false, is_priority: false, is_pool: true, is_whitelist: false,
          },
        ] })
      }
      return response({})
    }))
    const container = document.createElement('div'); document.body.appendChild(container)
    const root = createRoot(container)
    try {
      await act(async () => { root.render(<Servers notify={vi.fn()} />) })
      expect(container.textContent).toContain('Бесплатный VPN (Авто)')
      expect(container.textContent).toContain('Бесплатный обход БС (Авто)')
      expect(container.textContent).toContain('⚡ Fastest (Авто)')
      expect(container.textContent).toContain('🛡️ Fallback (Авто)')
      expect(container.textContent).not.toContain('🌐 PROXY')
    } finally { await act(async () => { root.unmount() }); container.remove() }
  })

  it('blocks ShareNodeModal link/QR for pool servers (GLOBAL, PROXY, Canary Probe, is_pool)', async () => {
    const container = document.createElement('div'); document.body.appendChild(container)
    const root = createRoot(container)
    try {
      await act(async () => {
        root.render(
          <ShareNodeModal
            server={{
              id: 'GLOBAL',
              name: 'Canary Probe',
              protocol: 'SELECTOR',
              host: 'pool',
              port: 0,
              ping_ms: 0,
              is_active: false,
              is_priority: false,
              is_pool: true,
              is_whitelist: false,
            }}
            onClose={vi.fn()}
            notify={vi.fn()}
          />,
        )
      })
      expect(container.querySelector('[data-testid="share-pool-blocked"]')).not.toBeNull()
      expect(container.textContent).not.toContain('selector://')
    } finally { await act(async () => { root.unmount() }); container.remove() }
  })

  it('IgnoreListModal excludes GLOBAL, PROXY, Canary Probe, and is_pool candidates', async () => {
    const container = document.createElement('div'); document.body.appendChild(container)
    const root = createRoot(container)
    const candidates = [
      { id: 'GLOBAL', name: 'GLOBAL', protocol: 'SELECTOR', host: 'pool', port: 0, ping_ms: 0, is_active: false, is_priority: false, is_pool: true, is_whitelist: false },
      { id: 'PROXY', name: 'PROXY', protocol: 'SELECTOR', host: 'pool', port: 0, ping_ms: 0, is_active: false, is_priority: false, is_pool: true, is_whitelist: false },
      { id: 'canary', name: 'Canary Probe', protocol: 'URL-TEST', host: 'pool', port: 0, ping_ms: 0, is_active: false, is_priority: false, is_pool: true, is_whitelist: false },
      { id: 'node-1', name: 'Finland 1', protocol: 'VLESS', host: 'fi.example.com', port: 443, ping_ms: 42, is_active: false, is_priority: false, is_pool: false, is_whitelist: false },
    ]
    try {
      await act(async () => {
        root.render(
          <IgnoreListModal
            ignoreOpen={true}
            setIgnoreOpen={vi.fn()}
            providers={[]}
            providerColorMap={new Map()}
            ignoreCandidates={candidates}
            filteredIgnoreCandidates={candidates}
            ignoreDraft={new Set()}
            setIgnoreDraft={vi.fn()}
            initialIgnored={new Set()}
            ignoreSearch=""
            setIgnoreSearch={vi.fn()}
            ignoreProviderFilter=""
            setIgnoreProviderFilter={vi.fn()}
            ignoreSaving={false}
            toggleIgnoreDraft={vi.fn()}
            selectAllFilteredIgnore={vi.fn()}
            unselectAllFilteredIgnore={vi.fn()}
            saveIgnore={vi.fn()}
          />,
        )
      })
      expect(container.textContent).toContain('Finland 1')
      expect(container.textContent).not.toContain('GLOBAL')
      expect(container.textContent).not.toContain('PROXY')
      expect(container.textContent).not.toContain('Canary Probe')
    } finally { await act(async () => { root.unmount() }); container.remove() }
  })

  it('empty ActiveServerBanner renders compact state with CTA buttons', async () => {
    const container = document.createElement('div'); document.body.appendChild(container)
    const root = createRoot(container)
    try {
      await act(async () => {
        root.render(
          <ActiveServerBanner
            activeServer={null}
            status={null}
            providers={[]}
            providerColorMap={new Map()}
            failoverChain={[]}
            pingHistory={[]}
            jitterVal={0}
            jitterMeasuring={false}
            liveTraffic={null}
            speedResults={{}}
            speedtestingId={null}
            editingAliasId={null}
            aliasInput=""
            aliasSaving={false}
            setEditingAliasId={vi.fn()}
            setAliasInput={vi.fn()}
            setShareServer={vi.fn()}
            openProvidersModal={vi.fn()}
            saveAlias={vi.fn()}
            saveAliasWithVal={vi.fn()}
            runSpeedtest={vi.fn()}
            measureLiveJitter={vi.fn()}
            toggleWhitelist={vi.fn()}
            makeServerNormal={vi.fn()}
            addToFailover={vi.fn()}
            hasServers={false}
            hasFreeSubs={false}
            onImportLinks={vi.fn()}
            onAddFreeSubs={vi.fn()}
          />,
        )
      })
      expect(container.querySelector('[data-testid="active-server-empty"]')).not.toBeNull()
      expect(container.textContent).toContain('Добавить подписку')
    } finally { await act(async () => { root.unmount() }); container.remove() }
  })

  it('SubscriptionsModal uses Cyrillic с in HWID label', async () => {
    const container = document.createElement('div'); document.body.appendChild(container)
    const root = createRoot(container)
    try {
      await act(async () => {
        const props: ComponentProps<typeof SubscriptionsModal> = {
          providersOpen: true,
          setProvidersOpen: vi.fn(),
          providers: [],
          providersLoading: false,
          providersLoaded: true,
          providersError: false,
          confirmDeleteSub: null,
          setConfirmDeleteSub: vi.fn(),
          deletingSub: false,
          editingAliases: {},
          setEditingAliases: vi.fn(),
          togglingProvider: null,
          updatingProvider: null,
          updatingAllProviders: false,
          urlVisibility: {},
          setUrlVisibility: vi.fn(),
          copiedUrlId: null,
          editingProviderNameId: null,
          setEditingProviderNameId: vi.fn(),
          editingHwidId: null,
          setEditingHwidId: vi.fn(),
          hwidInput: '',
          setHwidInput: vi.fn(),
          copiedHwidId: null,
          savingHwidId: null,
          addingSub: false,
          providerColorMap: new Map(),
          togglingWhitelistSub: null,
          newSubOpen: false,
          setNewSubOpen: vi.fn(),
          newSubId: '',
          setNewSubId: vi.fn(),
          newSubName: '',
          setNewSubName: vi.fn(),
          newSubUrl: '',
          setNewSubUrl: vi.fn(),
          newSubHwid: '',
          setNewSubHwid: vi.fn(),
          newSubAppendHwid: false,
          setNewSubAppendHwid: vi.fn(),
          generateHwid: vi.fn(),
          handleAddSubscription: vi.fn(),
          handleSaveHwid: vi.fn(),
          handleCopyHwid: vi.fn(),
          handleDeleteSubscription: vi.fn(),
          executeDeleteSubscription: vi.fn(),
          loadProviders: vi.fn(),
          saveProviderAlias: vi.fn(),
          toggleProviderEnable: vi.fn(),
          toggleProviderWhitelist: vi.fn(),
          updateProviderNow: vi.fn(),
          updateAllProvidersNow: vi.fn(),
          copySubUrl: vi.fn(),
        }
        root.render(<SubscriptionsModal {...props} />)
      })
      expect(container.textContent).toContain('с HWID')
      expect(container.textContent).not.toContain('c HWID')
    } finally { await act(async () => { root.unmount() }); container.remove() }
  })

})
