import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { act } from 'react'
import { createRoot } from 'react-dom/client'
import VkTurn, {
  hostFromPeer,
  formatTraffic,
  installProgressText,
  waitForCoreInstall,
  vkTurnTiming,
  parseVkRedirectFragment,
} from './VkTurn'
import * as api from '../api'
import type { VkTurnStatus, VkTurnPhase } from '../types'

// @ts-ignore
globalThis.IS_REACT_ACT_ENVIRONMENT = true

const inputSetter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')?.set!

async function typeInto(el: HTMLInputElement, value: string) {
  await act(async () => {
    inputSetter.call(el, value)
    el.dispatchEvent(new Event('input', { bubbles: true }))
  })
}

describe('VkTurn Component (ядро csqtt)', () => {
  let container: HTMLDivElement | null = null
  let root: ReturnType<typeof createRoot> | null = null
  const notifyMock = vi.fn()

  const defaultUnconfiguredStatus: VkTurnStatus = {
    installed: true,
    core_version: 'csqtt-core-0e90df2',
    phase: 'disabled',
    pid: null,
    connected_streams: 0,
    target_streams: 100,
    bytes_up: 0,
    bytes_down: 0,
    links_count: 0,
    links: [],
    max_links: 6,
    restarts: 0,
    last_error: null,
    enabled: false,
    peer: '',
    has_password: false,
    tunnel_ready: false,
    tunnel_ip: null,
    tunnel_dns: null,
    interface: 'csq0',
    default_port: 46000,
  }

  const defaultConnectedStatus: VkTurnStatus = {
    installed: true,
    core_version: 'csqtt-core-0e90df2',
    phase: 'connected',
    pid: 12345,
    connected_streams: 3,
    target_streams: 100,
    bytes_up: 1536,
    bytes_down: 3 * 1024 * 1024,
    links_count: 2,
    links: ['https://vk.com/call/join/abcd…', 'https://vk.com/call/join/efgh…'],
    max_links: 6,
    restarts: 1,
    last_error: null,
    enabled: true,
    peer: '1.2.3.4:46000',
    has_password: true,
    tunnel_ready: true,
    tunnel_ip: '10.66.67.3',
    tunnel_dns: '1.1.1.1',
    interface: 'csq0',
    default_port: 46000,
  }

  const findButton = (text: string) =>
    Array.from(container?.querySelectorAll('button') || []).find((b) => b.textContent?.includes(text)) as
      | HTMLButtonElement
      | undefined

  const fillWizard = async (opts: { host?: string; password?: string; link?: string }) => {
    const hostInput = container?.querySelector('input[placeholder*="203.0.113.10"]') as HTMLInputElement
    const pwInput = container?.querySelector('input[type="password"]') as HTMLInputElement
    const linkInput = container?.querySelector('input[placeholder*="Основная ссылка"]') as HTMLInputElement
    expect(hostInput).not.toBeNull()
    expect(pwInput).not.toBeNull()
    expect(linkInput).not.toBeNull()
    if (opts.host !== undefined) await typeInto(hostInput, opts.host)
    if (opts.password !== undefined) await typeInto(pwInput, opts.password)
    if (opts.link !== undefined) await typeInto(linkInput, opts.link)
  }

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    vi.restoreAllMocks()
    notifyMock.mockClear()
  })

  afterEach(() => {
    if (root && container) {
      act(() => {
        root!.unmount()
      })
      container.remove()
    }
  })

  it('wizard asks for server, password and VK links — no WireGuard config paste', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue(defaultUnconfiguredStatus)
    const saveConfigSpy = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })

    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })

    expect(container?.textContent).toContain('Мастер настройки VK-туннеля')
    expect(container?.textContent).toContain('Сервер csqtt на VPS')
    expect(container?.textContent).toContain('Пароль подключения')
    expect(container?.textContent).not.toContain('Установить на мой VPS автоматически')
    // csqtt: адрес туннеля выдаёт сервер — вставлять конфиги не нужно
    expect(container?.querySelector('textarea')).toBeNull()
    expect(container?.textContent).not.toContain('Телемост')

    await fillWizard({ host: '198.51.100.1', password: 'router-pass', link: 'https://vk.com/call/join/abcdef123' })

    const enableBtn = findButton('Включить')!
    await act(async () => {
      enableBtn.click()
    })

    // Одно сохранение, без отдельного вызова enable; PEER-порт по умолчанию 46000
    expect(saveConfigSpy).toHaveBeenCalledTimes(1)
    expect(saveConfigSpy).toHaveBeenCalledWith({
      enabled: true,
      peer: '198.51.100.1:46000',
      password: 'router-pass',
      links: ['https://vk.com/call/join/abcdef123'],
      auth_mode: 'manual',
    })
    // Пароль не остаётся в поле после сохранения
    expect((container?.querySelector('input[type="password"]') as HTMLInputElement).value).toBe('')
  })

  it('imports owner hashes in manual mode even when a VK account is saved', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({ ...defaultUnconfiguredStatus, has_token: true, auth_mode: 'oauth' })
    const save = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })
    await act(async () => { root!.render(<VkTurn notify={notifyMock} />) })
    const host = container!.querySelector('input[placeholder*="203.0.113.10"]') as HTMLInputElement
    await typeInto(host, 'csqtt://connect?v=2&host=example.com&peer=46000&password=p&hashes=abcdefghijklmnop+qrstuvwxyzABCDEF')
    await act(async () => { findButton('Включить')!.click() })
    expect(save).toHaveBeenCalledWith(expect.objectContaining({
      auth_mode: 'manual',
      links: ['https://vk.com/call/join/abcdefghijklmnop', 'https://vk.com/call/join/qrstuvwxyzABCDEF'],
    }))
  })

  it('saves profile token and workers separately from the personal VK account', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({ ...defaultUnconfiguredStatus, has_token: true, auth_mode: 'oauth' })
    const save = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })
    await act(async () => { root!.render(<VkTurn notify={notifyMock} />) })
    const host = container!.querySelector('input[placeholder*="203.0.113.10"]') as HTMLInputElement
    await typeInto(host, 'csqtt://connect?v=2&host=example.com&peer=46000&password=p&token=synthetic-token&workers=27')
    await act(async () => { findButton('Включить')!.click() })
    expect(save).toHaveBeenCalledWith(expect.objectContaining({ auth_mode: 'profile_token', profile_token: 'synthetic-token', streams: 27 }))
    expect(save.mock.calls[0][0]).not.toHaveProperty('vk_token')
  })

  it('recognizes a saved profile-token connection after refreshing status', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({
      ...defaultConnectedStatus, links: [], links_count: 0, has_token: false,
      has_profile_token: true, auth_mode: 'profile_token',
    })
    await act(async () => { root!.render(<VkTurn notify={notifyMock} />) })
    expect(container!.textContent).not.toContain('Первоначальная настройка')
    expect(container!.querySelector('[data-testid="reset-server-btn"]')).not.toBeNull()
  })

  it('imports an encrypted Android profile through the local backend', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue(defaultUnconfiguredStatus)
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response(JSON.stringify({
      success: true, data: { link: 'csqtt://connect?v=2&host=example.com&peer=46000&password=dummy&hashes=abcdefghijklmnop' },
    }), { headers: { 'Content-Type': 'application/json' } }))
    const save = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })
    await act(async () => { root!.render(<VkTurn notify={notifyMock} />) })
    const host = container!.querySelector('input[placeholder*="203.0.113.10"]') as HTMLInputElement
    await typeInto(host, 'csqtt://rGMTblReroqI7mbb2bHPcn2Ht7npV8ThxgOFgtHXHPhRHTbmWrXbOg8IO7oBJMO7wbpulj877bUgDF3do4Af6y1VvT9ipPKD4wwp7_lE6mItWw')
    expect(fetchSpy).toHaveBeenCalledWith('/api/vkturn/decrypt-profile', expect.objectContaining({ method: 'POST' }))
    await act(async () => { findButton('Включить')!.click() })
    expect(save).toHaveBeenCalledWith(expect.objectContaining({ peer: 'example.com:46000', auth_mode: 'manual', links: ['https://vk.com/call/join/abcdefghijklmnop'] }))
  })

  it('rejects an IPv6 profile before reporting a successful import', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue(defaultUnconfiguredStatus)
    await act(async () => { root!.render(<VkTurn notify={notifyMock} />) })
    const host = container!.querySelector('input[placeholder*="203.0.113.10"]') as HTMLInputElement
    await typeInto(host, 'csqtt://dummy@[2001:db8::1]:46000')
    expect(notifyMock).toHaveBeenCalledWith(expect.stringContaining('IPv6'), true)
    expect(notifyMock).not.toHaveBeenCalledWith(expect.stringContaining('успешно извлечены'))
  })

  it('does not keep previous profile hashes after importing a profile without them', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({ ...defaultUnconfiguredStatus, has_token: true, auth_mode: 'oauth' })
    const save = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })
    await act(async () => { root!.render(<VkTurn notify={notifyMock} />) })
    const host = container!.querySelector('input[placeholder*="203.0.113.10"]') as HTMLInputElement
    await typeInto(host, 'csqtt://connect?v=2&host=one.example&peer=46000&password=p&hashes=abcdefghijklmnop')
    await typeInto(host, 'csqtt://connect?v=2&host=two.example&peer=46000&password=q')
    await act(async () => { findButton('Включить')!.click() })
    expect(save).toHaveBeenCalledWith(expect.objectContaining({ auth_mode: 'oauth', links: [], peer: 'two.example:46000' }))
  })

  it('does not show first-time setup when the tunnel status is unavailable and allows retry', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockRejectedValueOnce(new Error('offline')).mockResolvedValue(defaultUnconfiguredStatus)
    await act(async () => { root!.render(<VkTurn notify={notifyMock} />) })
    expect(container!.textContent).toContain('Не удалось получить состояние VK-туннеля')
    expect(container!.textContent).not.toContain('Мастер настройки VK-туннеля')

    const retry = findButton('Повторить')!
    await act(async () => { retry.click() })
    expect(container!.textContent).toContain('Мастер настройки VK-туннеля')
  })

  it('marks the tunnel status unavailable after a polling failure and recovers', async () => {
    vi.useFakeTimers()
    try {
      vi.spyOn(api, 'getVkTurnStatus')
        .mockResolvedValueOnce(defaultConnectedStatus)
        .mockRejectedValueOnce(new Error('offline'))
        .mockResolvedValue(defaultConnectedStatus)
      await act(async () => { root!.render(<VkTurn notify={notifyMock} />) })
      expect(container!.textContent).toContain('Подключён · соединений')
      await act(async () => { await vi.advanceTimersByTimeAsync(3000) })
      expect(container!.textContent).toContain('Не удалось получить состояние VK-туннеля')
      await act(async () => { await vi.advanceTimersByTimeAsync(3000) })
      expect(container!.textContent).not.toContain('Не удалось получить состояние VK-туннеля')
      expect(container!.textContent).toContain('Подключён · соединений')
    } finally {
      vi.useRealTimers()
    }
  })

  it('wizard refuses to save without server address, password or link', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue(defaultUnconfiguredStatus)
    const saveConfigSpy = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })

    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })

    const enableBtn = findButton('Включить')!
    await fillWizard({ password: 'pw', link: 'https://vk.com/call/join/abcdef123' })
    await act(async () => {
      enableBtn.click()
    })
    expect(notifyMock).toHaveBeenCalledWith('Укажите адрес сервера VPS (IP или домен)', true)

    await fillWizard({ host: 'vps.example.com', password: '' })
    await act(async () => {
      enableBtn.click()
    })
    expect(notifyMock).toHaveBeenCalledWith('Укажите пароль подключения к серверу csqtt', true)

    await fillWizard({ password: 'pw', link: '' })
    await act(async () => {
      enableBtn.click()
    })
    expect(notifyMock).toHaveBeenCalledWith('Укажите хотя бы одну ссылку на звонок или выполните вход через VK ID', true)
    expect(saveConfigSpy).not.toHaveBeenCalled()

    // Свой порт сервера сохраняется как есть
    const portInput = container?.querySelector('input[aria-label="Порт сервера csqtt"]') as HTMLInputElement
    await typeInto(portInput, '443')
    await fillWizard({ link: 'https://vk.com/call/join/abcdef123' })
    await act(async () => {
      enableBtn.click()
    })
    expect(saveConfigSpy).toHaveBeenCalledWith(expect.objectContaining({ peer: 'vps.example.com:443' }))
  })

  it('wizard allows at most max_links call links', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue(defaultUnconfiguredStatus)
    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })
    for (let i = 0; i < 5; i++) {
      await act(async () => {
        findButton('Добавить запасную ссылку')!.click()
      })
    }
    expect(container?.querySelectorAll('input[placeholder*="ссылка"]').length).toBe(6)
    expect(findButton('Добавить запасную ссылку')).toBeUndefined()
  })

  // Регрессия: скачивание компонента шло одним запросом и обрывалось таймаутом панели (30 с).
  // Теперь компонент качается в фоне, мастер ждёт окончания по статусу и только потом сохраняет.
  it('in wizard mode installs the component in background and saves after it is installed', async () => {
    vkTurnTiming.installPollMs = 0
    vi.spyOn(api, 'getVkTurnStatus')
      .mockResolvedValueOnce({ ...defaultUnconfiguredStatus, installed: false })
      .mockResolvedValueOnce({
        ...defaultUnconfiguredStatus,
        installed: false,
        install: { running: true, downloaded: 3 * 1024 * 1024, total: 10 * 1024 * 1024, error: null },
      })
      .mockResolvedValue({ ...defaultUnconfiguredStatus, installed: true, install: { running: false, downloaded: 1, total: 1, error: null } })
    const actionSpy = vi.spyOn(api, 'vkTurnAction').mockResolvedValue({ success: true })
    const saveConfigSpy = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })

    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })
    await fillWizard({ host: '198.51.100.7', password: 'pw', link: 'https://vk.com/call/join/link12345' })
    await act(async () => {
      findButton('Включить')!.click()
    })
    await act(async () => {
      await vi.waitFor(() => expect(saveConfigSpy).toHaveBeenCalled())
    })

    expect(actionSpy).toHaveBeenCalledWith('install_core')
    expect(actionSpy.mock.invocationCallOrder[0]).toBeLessThan(saveConfigSpy.mock.invocationCallOrder[0])
    expect(notifyMock).not.toHaveBeenCalledWith(expect.anything(), true)
  })

  it('in wizard mode reports a failed background download and does not save', async () => {
    vkTurnTiming.installPollMs = 0
    vi.spyOn(api, 'getVkTurnStatus')
      .mockResolvedValueOnce({ ...defaultUnconfiguredStatus, installed: false })
      .mockResolvedValue({
        ...defaultUnconfiguredStatus,
        installed: false,
        install: { running: false, downloaded: 4096, total: 10_000_000, error: 'Не удалось скачать (direct): данные перестали приходить' },
      })
    vi.spyOn(api, 'vkTurnAction').mockResolvedValue({ success: true })
    const saveConfigSpy = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })

    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })
    await fillWizard({ host: '198.51.100.7', password: 'pw', link: 'https://vk.com/call/join/link12345' })
    await act(async () => {
      findButton('Включить')!.click()
    })
    await act(async () => {
      await vi.waitFor(() =>
        expect(notifyMock).toHaveBeenCalledWith(
          'Не удалось скачать компонент: Не удалось скачать (direct): данные перестали приходить',
          true,
        ),
      )
    })
    expect(saveConfigSpy).not.toHaveBeenCalled()
  })

  it('shows download progress while the component is being installed', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({
      ...defaultConnectedStatus,
      phase: 'not_installed',
      installed: false,
      install: { running: true, downloaded: 3 * 1024 * 1024, total: 10 * 1024 * 1024, error: null },
    })
    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })
    expect(container?.querySelector('[data-testid="install-progress"]')?.textContent).toContain('3.0 МБ из 10.0 МБ (30%)')
    expect(findButton('Установить компонент')).toBeUndefined()
  })

  // Регрессия: пока статус «Подключаюсь…», поменять пароль было негде — поле появлялось только
  // в фазах отказа, а ядро csqtt при неверном пароле до них не доходило.
  it('lets the user change the connection password in tunnel settings while connecting', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({
      ...defaultConnectedStatus,
      phase: 'authorizing',
      connected_streams: 0,
      tunnel_ready: false,
      tunnel_ip: null,
    })
    const saveConfigSpy = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })
    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })
    expect(container?.querySelector('[data-testid="password-fix"]')).toBeNull()
    const accordionToggle = Array.from(container?.querySelectorAll('[role="button"]') || []).find((el) =>
      el.textContent?.includes('Настройки туннеля и подробности'),
    ) as HTMLElement
    await act(async () => {
      accordionToggle.click()
    })
    const pw = container?.querySelector('input[placeholder="Сменить пароль подключения"]') as HTMLInputElement
    expect(pw).toBeTruthy()
    await typeInto(pw, 'TEST')
    await act(async () => {
      findButton('Сменить пароль')!.click()
    })
    expect(saveConfigSpy).toHaveBeenCalledWith({ password: 'TEST' })
    expect(notifyMock).toHaveBeenCalledWith('Пароль подключения обновлён, переподключаюсь')
  })

  it('lets the user change stream count and saves only a supported value', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue(defaultConnectedStatus)
    const saveConfigSpy = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })
    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })
    const accordionToggle = Array.from(container?.querySelectorAll('[role="button"]') || []).find((el) =>
      el.textContent?.includes('Настройки туннеля и подробности'),
    ) as HTMLElement
    await act(async () => accordionToggle.click())

    const input = container?.querySelector('[data-testid="stream-count"]') as HTMLInputElement
    expect(input).toBeTruthy()
    expect(input.value).toBe('100')
    await act(async () => {
      inputSetter.call(input, '40')
      input.dispatchEvent(new Event('change', { bubbles: true }))
    })
    const saveBtn = container?.querySelector('[data-testid="save-streams-btn"]') as HTMLButtonElement
    expect(saveBtn).toBeTruthy()
    await act(async () => {
      saveBtn.click()
    })
    expect(saveConfigSpy).toHaveBeenCalledWith({ streams: 40 })
    expect(notifyMock).toHaveBeenCalledWith('Число потоков изменено на 40; туннель переподключается')
  })

  it('installProgressText and waitForCoreInstall', async () => {
    expect(installProgressText({ running: true, downloaded: 0, total: null })).toBe('подключаюсь к серверу загрузки')
    expect(installProgressText({ running: true, downloaded: 2048, total: null })).toBe('2.0 КБ')
    expect(installProgressText({ running: true, downloaded: 512, total: 1024 })).toBe('512 Б из 1.0 КБ (50%)')

    const seen: VkTurnStatus[] = []
    const seq: VkTurnStatus[] = [
      { ...defaultUnconfiguredStatus, installed: false, install: { running: true, downloaded: 1, total: 2 } },
      { ...defaultUnconfiguredStatus, installed: true, install: { running: false, downloaded: 2, total: 2 } },
    ]
    let i = 0
    await waitForCoreInstall(async () => seq[Math.min(i++, seq.length - 1)], (s) => seen.push(s), 0)
    expect(seen.length).toBe(2)

    // Роутер на мгновение не ответил — ждём дальше, а не падаем
    let calls = 0
    await waitForCoreInstall(
      async () => {
        calls++
        if (calls === 1) throw new Error('network')
        return { ...defaultUnconfiguredStatus, installed: true, install: { running: false, downloaded: 2, total: 2 } }
      },
      () => {},
      0,
    )
    expect(calls).toBe(2)

    await expect(
      waitForCoreInstall(
        async () => ({ ...defaultUnconfiguredStatus, installed: false, install: { running: true, downloaded: 1 } }),
        () => {},
        5,
        30,
      ),
    ).rejects.toThrow('слишком долго')
  })

  it('renders monitoring card for connected phase and handles toggle actions', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue(defaultConnectedStatus)
    const saveConfigSpy = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })
    const actionSpy = vi.spyOn(api, 'vkTurnAction').mockResolvedValue({ delay_ms: 42, success: true })
    const logsSpy = vi.spyOn(api, 'getVkTurnLogs').mockResolvedValue({
      lines: ['[ГРУППА #1] Креды OK', '[ВОРКЕР #1] [READY] Туннель готов к работе ✓'],
    })

    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })

    const badge = container?.querySelector('[data-testid="status-badge"]')
    expect(badge?.textContent).toContain('🟢 Подключён · соединений: 3')
    expect(container?.textContent).toContain('сервер csqtt: 1.2.3.4:46000')
    expect(container?.textContent).toContain('Ядро csqtt')
    expect(container?.querySelector('[data-testid="traffic-line"]')?.textContent).toContain('↓ 3.0 МБ ↑ 1.5 КБ')
    expect(container?.querySelector('[data-testid="waiting-tunnel"]')).toBeNull()

    const toggleInput = container?.querySelector('input[type="checkbox"][aria-label*="VK-туннель"]') as HTMLInputElement
    expect(toggleInput.checked).toBe(true)
    await act(async () => {
      toggleInput.click()
    })
    expect(saveConfigSpy).toHaveBeenCalledWith({ enabled: false })

    await act(async () => {
      findButton('Проверить')!.click()
    })
    expect(actionSpy).toHaveBeenCalledWith('test')
    expect(container?.textContent).toContain('Задержка 42 мс')

    await act(async () => {
      findButton('Перезапустить')!.click()
    })
    expect(actionSpy).toHaveBeenCalledWith('restart')

    const accordionToggle = Array.from(container?.querySelectorAll('[role="button"]') || []).find((el) =>
      el.textContent?.includes('Настройки туннеля и подробности')
    ) as HTMLElement
    await act(async () => {
      accordionToggle.click()
    })
    expect(logsSpy).toHaveBeenCalled()
    expect(container?.textContent).toContain('Число перезапусков')
    expect(container?.querySelector('[data-testid="tunnel-ip"]')?.textContent).toBe('10.66.67.3 · csq0')
    expect(container?.textContent).toContain('2 из 6')
    expect(container?.querySelector('[data-testid="links-list"]')?.textContent).toContain('abcd… (основная)')
    expect(container?.textContent).toContain('Туннель готов к работе')
  })

  it('shows waiting banner and disables check while the tunnel is not attached yet', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({
      ...defaultConnectedStatus,
      tunnel_ready: false,
      tunnel_ip: null,
    })
    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })
    expect(container?.querySelector('[data-testid="waiting-tunnel"]')?.textContent).toContain('подключаю туннель')
    expect(findButton('Проверить')!.disabled).toBe(true)
  })

  // Сервер csqtt при неверном пароле молчит так же, как выключенный: поле нового пароля нужно и здесь
  it('server_unreachable phase explains silent wrong password and lets user re-enter it', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({
      ...defaultConnectedStatus,
      phase: 'server_unreachable',
      connected_streams: 0,
      tunnel_ready: false,
      last_error: 'Сервер csqtt на VPS не отвечает',
    })
    const saveConfigSpy = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })
    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })
    expect(container?.querySelector('[data-testid="status-badge"]')?.textContent).toContain('🔴 Сервер на VPS не отвечает')
    expect(container?.querySelector('[data-testid="password-fix"]')?.textContent).toContain('При неверном пароле сервер тоже молчит')
    expect(container?.querySelector('[data-testid="last-error"]')).toBeNull()
    const pw = container?.querySelector('input[placeholder="Новый пароль подключения"]') as HTMLInputElement
    await typeInto(pw, 'fixed-pass')
    await act(async () => {
      findButton('Сохранить пароль')!.click()
    })
    expect(saveConfigSpy).toHaveBeenCalledWith({ password: 'fixed-pass' })
  })

  it('renders captcha_required phase banner with auto-retry hint', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({ ...defaultConnectedStatus, phase: 'captcha_required' })
    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })
    const badge = container?.querySelector('[data-testid="status-badge"]')
    expect(badge?.textContent).toContain('🔴 ВК запросил капчу, повторю через 10 минут')
    expect(container?.textContent).toContain('через 10 минут')
  })

  it('auth_failed phase shows server reason and lets user save a new password', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({
      ...defaultConnectedStatus,
      phase: 'auth_failed',
      last_error: 'Срок действия пароля подключения истёк — получите новый у владельца сервера',
    })
    const saveConfigSpy = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })
    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })
    expect(container?.querySelector('[data-testid="status-badge"]')?.textContent).toContain('🔴 Сервер отклонил пароль')
    expect(container?.textContent).toContain('Срок действия пароля')
    // Причина показана один раз, без дубля в строке ошибки
    expect(container?.querySelector('[data-testid="last-error"]')).toBeNull()

    const pw = container?.querySelector('input[placeholder="Новый пароль подключения"]') as HTMLInputElement
    await typeInto(pw, 'fresh-pass')
    await act(async () => {
      findButton('Сохранить пароль')!.click()
    })
    expect(saveConfigSpy).toHaveBeenCalledWith({ password: 'fresh-pass' })
  })

  it('renders link_invalid phase with input to update call link', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({ ...defaultConnectedStatus, phase: 'link_invalid' })
    const saveConfigSpy = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })
    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })
    expect(container?.querySelector('[data-testid="status-badge"]')?.textContent).toContain('🔴 Ссылка на звонок не работает')

    const newLinkInput = container?.querySelector('input[placeholder*="Новая ссылка на звонок"]') as HTMLInputElement
    await typeInto(newLinkInput, 'https://vk.com/call/join/freshlink')
    await act(async () => {
      findButton('Обновить ссылку')!.click()
    })
    // Новая ссылка становится основной, переключая источник на ручные ссылки и сохраняя запасные
    expect(saveConfigSpy).toHaveBeenCalledWith({ primary_link: 'https://vk.com/call/join/freshlink', auth_mode: 'manual' })
  })

  it('offers password recovery for a CSQTTR rejection even with a saved VK account', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({
      ...defaultConnectedStatus, phase: 'auth_failed', has_token: true,
      error_source: 'csqtt', error_reason: 'password_expired',
      last_error: 'Срок действия пароля подключения истёк',
    })
    await act(async () => { root!.render(<VkTurn notify={notifyMock} />) })
    expect(container!.querySelector('[data-testid="password-fix"]')).not.toBeNull()
    expect(container!.querySelector('[data-testid="vk-auth-failure"]')).toBeNull()
  })

  it('shows partial-failure warning while still connected', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({
      ...defaultConnectedStatus,
      last_error: 'Ссылка на звонок ВК не работает: звонок завершён или удалён',
    })
    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })
    expect(container?.querySelector('[data-testid="status-badge"]')?.textContent).toContain('Подключён')
    expect(container?.querySelector('[data-testid="last-error"]')?.textContent).toContain('звонок завершён')
  })

  it('renders not_installed phase with installation button', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({ ...defaultConnectedStatus, phase: 'not_installed', installed: false })
    const actionSpy = vi.spyOn(api, 'vkTurnAction').mockResolvedValue({ success: true })
    vkTurnTiming.installPollMs = 0
    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })
    expect(container?.querySelector('[data-testid="status-badge"]')?.textContent).toContain('Компонент не установлен')
    await act(async () => {
      findButton('Установить компонент')!.click()
    })
    expect(actionSpy).toHaveBeenCalledWith('install_core')
    // Статус так и не показал установленный компонент — пользователь видит понятную ошибку
    await act(async () => {
      await vi.waitFor(() => expect(notifyMock).toHaveBeenCalledWith('Компонент не установился — попробуйте ещё раз', true))
    })
  })

  it('renders all phases correctly', async () => {
    const phases: Array<{ phase: VkTurnPhase; expectedText: string }> = [
      { phase: 'starting', expectedText: '🟡 Подключаюсь…' },
      { phase: 'authorizing', expectedText: '🟡 Подключаюсь…' },
      { phase: 'solving_captcha', expectedText: '🟡 ВК проверяет, что мы не робот…' },
      { phase: 'degraded', expectedText: '🟡 Переподключаюсь' },
      { phase: 'backoff', expectedText: '🟡 Переподключаюсь' },
      { phase: 'crashed', expectedText: '🔴 Сбой процесса' },
      { phase: 'server_unreachable', expectedText: '🔴 Сервер на VPS не отвечает' },
      { phase: 'auth_failed', expectedText: '🔴 Сервер отклонил пароль' },
    ]

    for (const item of phases) {
      if (root && container) {
        act(() => {
          root!.unmount()
        })
        container.remove()
      }
      container = document.createElement('div')
      document.body.appendChild(container)
      root = createRoot(container)

      vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({ ...defaultConnectedStatus, phase: item.phase })
      await act(async () => {
        root!.render(<VkTurn notify={notifyMock} />)
      })
      const badge = container?.querySelector('[data-testid="status-badge"]')
      expect(badge?.textContent).toContain(item.expectedText)
      expect(container?.textContent).not.toContain('undefined')
    }
  })

  it('polls status every 3s while component is mounted', async () => {
    vi.useFakeTimers()
    const getStatusSpy = vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue(defaultConnectedStatus)
    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })
    expect(getStatusSpy).toHaveBeenCalledTimes(1)
    await act(async () => {
      vi.advanceTimersByTime(3000)
    })
    expect(getStatusSpy).toHaveBeenCalledTimes(2)
    await act(async () => {
      vi.advanceTimersByTime(3000)
    })
    expect(getStatusSpy).toHaveBeenCalledTimes(3)
    vi.useRealTimers()
  })

  it('handles test latency error gracefully and notifies user', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue(defaultConnectedStatus)
    vi.spyOn(api, 'vkTurnAction').mockRejectedValue(new Error('Connection timed out'))
    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })
    await act(async () => {
      findButton('Проверить')!.click()
    })
    expect(notifyMock).toHaveBeenCalledWith('Connection timed out', true)
  })

  it('replaces a previous successful latency result when the next test fails', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue(defaultConnectedStatus)
    vi.spyOn(api, 'vkTurnAction').mockResolvedValueOnce({ delay_ms: 25 }).mockRejectedValueOnce(new Error('offline'))
    await act(async () => { root!.render(<VkTurn notify={notifyMock} />) })
    await act(async () => { findButton('Проверить')!.click() })
    expect(container!.textContent).toContain('25 мс')
    await act(async () => { findButton('Проверить')!.click() })
    expect(container!.textContent).not.toContain('25 мс')
    expect(container!.textContent).toContain('Последняя проверка: ошибка')
  })

  it('does not label an unattached tunnel as working', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({ ...defaultConnectedStatus, tunnel_ready: false })
    await act(async () => { root!.render(<VkTurn notify={notifyMock} />) })
    expect(container!.querySelector('[data-testid="status-badge"]')?.textContent).not.toContain('Работает')
    expect(container!.querySelector('[data-testid="status-badge"]')?.textContent).toContain('Подключаю')
    expect(container!.querySelector('[data-testid="waiting-tunnel"]')).not.toBeNull()
  })

  it('hostFromPeer and formatTraffic helpers', () => {
    expect(hostFromPeer('198.51.100.1:46000')).toBe('198.51.100.1')
    expect(hostFromPeer('vps.example.com:46000')).toBe('vps.example.com')
    expect(hostFromPeer('[2001:db8::1]:46000')).toBe('2001:db8::1')
    expect(hostFromPeer(undefined)).toBe('')
    expect(formatTraffic(0)).toBe('0 Б')
    expect(formatTraffic(2048)).toBe('2.0 КБ')
    expect(formatTraffic(5 * 1024 ** 3)).toBe('5.00 ГБ')
    expect(formatTraffic(undefined)).toBe('0 Б')
  })

  it('parses VK redirect URL fragments correctly', () => {
    const full = 'https://oauth.vk.ru/blank.html#access_token=vk1.a.TestTokenSecret&user_id=12345678&expires_in=0'
    const parsed = parseVkRedirectFragment(full)
    expect(parsed?.token).toBe('vk1.a.TestTokenSecret')
    expect(parsed?.userId).toBe(12345678)

    const fragOnly = '#access_token=vk1.a.Short&user_id=999'
    expect(parseVkRedirectFragment(fragOnly)).toEqual({ token: 'vk1.a.Short', userId: 999 })

    const raw = 'vk1.a.DirectPastedToken12345'
    expect(parseVkRedirectFragment(raw)).toEqual({ token: 'vk1.a.DirectPastedToken12345' })

    expect(parseVkRedirectFragment('')).toBeNull()
    expect(parseVkRedirectFragment('#error=access_denied')).toBeNull()
  })

  it('renders VK auth card when not authorized and saves manual token', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue(defaultConnectedStatus)
    const saveAuthSpy = vi.spyOn(api, 'saveVkTurnAuth').mockResolvedValue({
      success: true,
      user_id: 555666,
      user_name: 'Иван Иванов',
      message: 'Учетная запись подключена',
    })

    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })

    // Карточка входа видна и чиста (без дублей буфера/ручного поля на самой карточке)
    const authCard = container?.querySelector('[data-testid="vk-auth-card"]')
    expect(authCard).not.toBeNull()
    const loginBtn = container?.querySelector('[data-testid="vk-login-btn"]') as HTMLButtonElement
    expect(loginBtn).not.toBeNull()

    // Открытие модального окна и ввод токена вручную
    await act(async () => {
      loginBtn.click()
    })

    const tokenInput = container?.querySelector('[data-testid="modal-token-input"]') as HTMLInputElement
    expect(tokenInput).not.toBeNull()
    await typeInto(tokenInput, 'https://oauth.vk.ru/blank.html#access_token=vk1.a.MyToken&user_id=555666')

    const saveBtn = container?.querySelector('[data-testid="modal-save-btn"]') as HTMLButtonElement
    await act(async () => {
      saveBtn.click()
    })

    expect(saveAuthSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        token: 'vk1.a.MyToken',
        user_id: 555666,
      })
    )
    expect(notifyMock).toHaveBeenCalledWith('Учетная запись подключена')
  })

  it('offers manual VK callback without reading the cross-origin popup', async () => {
    vi.useFakeTimers()
    try {
      vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue(defaultConnectedStatus)
      const readLocation = vi.fn(() => { throw new Error('cross-origin') })
      const popup = Object.create(null) as Window
      Object.defineProperty(popup, 'closed', { value: false })
      Object.defineProperty(popup, 'location', { get: readLocation })
      vi.spyOn(window, 'open').mockReturnValue(popup)
      await act(async () => { root!.render(<VkTurn notify={notifyMock} />) })
      await act(async () => { (container!.querySelector('[data-testid="vk-login-btn"]') as HTMLButtonElement).click() })
      await act(async () => { await vi.advanceTimersByTimeAsync(600) })
      expect(readLocation).not.toHaveBeenCalled()
      expect(container!.querySelector('[data-testid="modal-token-input"]')).not.toBeNull()
    } finally {
      vi.useRealTimers()
    }
  })

  it('renders authorized VK profile badge and allows logging out', async () => {
    const authorizedStatus: VkTurnStatus = {
      ...defaultConnectedStatus,
      has_token: true,
      vk_user_id: 777888,
      vk_user_name: 'Алексей Смирнов',
      vk_token: 'vk1.a.***',
    }
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue(authorizedStatus)
    const logoutSpy = vi.spyOn(api, 'logoutVkTurnAuth').mockResolvedValue({
      success: true,
      message: 'Вы успешно вышли из учетной записи VK',
    })
    vi.spyOn(window, 'confirm').mockReturnValue(true)

    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })

    expect(container?.querySelector('[data-testid=\"vk-account-card\"]')).not.toBeNull()
    expect(container?.textContent).toContain('Алексей Смирнов')
    expect(container?.textContent).toContain('ID: 777888')
    expect(container?.textContent).toContain('✓ Учетная запись подключена')

    const logoutBtn = findButton('Выйти из аккаунта')!
    expect(logoutBtn).not.toBeNull()
    await act(async () => {
      logoutBtn.click()
    })

    expect(logoutSpy).toHaveBeenCalled()
    expect(notifyMock).toHaveBeenCalledWith('Вы вышли из учетной записи VK')
  })

  it('automatically parses csqtt:// link pasted into host input and populates host, port, password', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue(defaultUnconfiguredStatus)

    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })

    const hostInput = container?.querySelector('input[placeholder*="203.0.113.10"]') as HTMLInputElement
    expect(hostInput).not.toBeNull()

    await act(async () => {
      // Имитируем react onChange
      const nativeInputValueSetter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')?.set
      nativeInputValueSetter?.call(hostInput, 'csqtt://connect?v=2&host=203.0.113.99&peer=46100&password=my_secret_token&hashes=abcdefghijklmnop')
      hostInput.dispatchEvent(new Event('input', { bubbles: true }))
      hostInput.dispatchEvent(new Event('change', { bubbles: true }))
    })

    expect(hostInput.value).toBe('203.0.113.99')
    const portInput = container?.querySelector('input[aria-label="Порт сервера csqtt"]') as HTMLInputElement
    expect(portInput.value).toBe('46100')
    const passwordInput = container?.querySelector('input[placeholder="Пароль от сервера csqtt"]') as HTMLInputElement
    expect(passwordInput.value).toBe('my_secret_token')
    expect(notifyMock).toHaveBeenCalledWith(expect.stringContaining('Настройки сервера, порт и пароль успешно извлечены'))
  })

  it('allows user to reset configured server and return to wizard', async () => {
    vi.spyOn(window, 'confirm').mockReturnValue(true)
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue(defaultConnectedStatus)
    const actionSpy = vi.spyOn(api, 'vkTurnAction').mockResolvedValue({ success: true })

    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })

    const resetBtn = container?.querySelector('[data-testid="reset-server-btn"]') as HTMLButtonElement
    expect(resetBtn).toBeTruthy()

    await act(async () => {
      resetBtn.click()
    })

    expect(actionSpy).toHaveBeenCalledWith('reset')
    expect(notifyMock).toHaveBeenCalledWith(expect.stringContaining('Настройки сервера csqtt сброшены'))
  })

  it('opens setup wizard when active auth_mode has no credentials even if another source exists', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({
      ...defaultConnectedStatus,
      enabled: false,
      phase: 'disabled',
      auth_mode: 'manual',
      links_count: 0,
      links: [],
      has_token: true,
      vk_user_id: 777888,
      vk_user_name: 'Алексей Смирнов',
    })

    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })

    expect(container?.textContent).toContain('Мастер настройки VK-туннеля')
  })

  it('clears profileToken and profilePower when resetting server back to wizard', async () => {
    vi.spyOn(window, 'confirm').mockReturnValue(true)
    const statusSpy = vi.spyOn(api, 'getVkTurnStatus').mockResolvedValueOnce(defaultUnconfiguredStatus)
    const saveConfigSpy = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })
    vi.spyOn(api, 'vkTurnAction').mockResolvedValue({ success: true })

    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })

    const hostInput = container?.querySelector('input[placeholder*="203.0.113.10"]') as HTMLInputElement
    await typeInto(hostInput, 'csqtt://connect?v=2&host=203.0.113.99&peer=46100&password=my_secret_token&token=vk1.a.ProfileSecretToken123456&power=32')

    statusSpy.mockResolvedValueOnce({
      ...defaultConnectedStatus,
      peer: '203.0.113.99:46100',
      auth_mode: 'profile_token',
      has_profile_token: true,
      links_count: 0,
      links: [],
    })

    await act(async () => {
      findButton('Включить')!.click()
    })

    expect(saveConfigSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        auth_mode: 'profile_token',
        profile_token: 'vk1.a.ProfileSecretToken123456',
        streams: 32,
      })
    )

    statusSpy.mockResolvedValueOnce(defaultUnconfiguredStatus)
    const resetBtn = container?.querySelector('[data-testid="reset-server-btn"]') as HTMLButtonElement
    expect(resetBtn).not.toBeNull()
    await act(async () => {
      resetBtn.click()
    })

    expect(container?.textContent).toContain('Мастер настройки VK-туннеля')
    expect(container?.textContent).not.toContain('Токен профиля')
  })
})

describe('regression_vkturn_25_frontend — UI/UX редизайн и исправление дублей', () => {
  let container: HTMLDivElement | null = null
  let root: ReturnType<typeof createRoot> | null = null
  const notifyMock = vi.fn()

  const findBtn = (text: string) =>
    Array.from(container?.querySelectorAll('button') || []).find((b) => b.textContent?.includes(text))

  const remount = async () => {
    await act(async () => {
      root?.unmount()
    })
    root = createRoot(container!)
    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })
  }

  beforeEach(() => {
    container = document.createElement('div')
    document.body.appendChild(container)
    root = createRoot(container)
    notifyMock.mockClear()
    vi.restoreAllMocks()
    vi.spyOn(api, 'getVkTurnLogs').mockResolvedValue({ lines: [] })
  })

  afterEach(async () => {
    if (root) {
      await act(async () => {
        root!.unmount()
      })
    }
    container?.remove()
    container = null
    root = null
  })

  const connectedOAuth: VkTurnStatus = {
    installed: true,
    core_version: '0.1.5',
    phase: 'connected',
    pid: 4321,
    connected_streams: 12,
    target_streams: 20,
    bytes_up: 1024,
    bytes_down: 2048,
    links_count: 2,
    links: ['https://vk.com/call/join/aabbccdd11223344', 'https://vk.com/call/join/eeffgghh55667788'],
    max_links: 6,
    restarts: 0,
    last_error: null,
    enabled: true,
    peer: '203.0.113.10:46000',
    has_password: true,
    auth_mode: 'oauth',
    has_token: true,
    has_profile_token: false,
    vk_token_verified: true,
    vk_token: 'vk1.a.***6789',
    vk_user_id: 123456,
    vk_user_name: 'Иван Петров',
    tunnel_ready: true,
    tunnel_ip: '10.66.67.3',
    tunnel_dns: '10.66.67.1',
    interface: 'csq0',
    default_port: 46000,
  }

  it('removes stream count triplication, manual links in oauth mode, nested cards, and dark hardcoded blobs', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue(connectedOAuth)
    vi.spyOn(api, 'getVkTurnLogs').mockResolvedValue({ lines: [] })
    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })

    // Open accordion so stats grid and stream controls are mounted and verified
    const accordionToggle = Array.from(container?.querySelectorAll('[role="button"]') || []).find((el) =>
      el.textContent?.includes('Настройки туннеля и подробности'),
    ) as HTMLElement
    await act(async () => {
      accordionToggle.click()
    })

    const text = container?.textContent || ''
    // Item 1: No "(Workers / Streams)" jargon & no third "Соединений (сейчас / потоков)" stat card
    expect(text).not.toContain('Workers / Streams')
    expect(text).not.toContain('Соединений (сейчас / потоков)')
    expect(text).toContain('Мощность туннеля (потоки)')

    // Item 2: No manual call links card/input when auth_mode === 'oauth'
    expect(text).not.toContain('Ссылки на звонки:')
    expect(text).not.toContain('Добавить ссылку')

    // Item 5: No nested .card inside .card matryoshka & no hardcoded rgba(15, 23, 42
    expect(container?.querySelector('.card .card')).toBeNull()
    expect(container?.innerHTML).not.toContain('rgba(15, 23, 42')
    expect(container?.innerHTML).not.toContain('rgba(15,23,42')

    // Item 9: Source switcher available in monitoring
    expect(text).toContain('Источник звонков')
    expect(container?.querySelector('[data-testid="vk-source-switcher"]')).not.toBeNull()
  })

  it('does not duplicate password or call link forms when quick-fix banners are open, and supports editing peer without reset', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({
      ...connectedOAuth,
      auth_mode: 'manual',
      phase: 'link_invalid',
      tunnel_ready: false,
      last_error: 'Ссылка на звонок протухла',
    })
    vi.spyOn(api, 'getVkTurnLogs').mockResolvedValue({ lines: [] })
    const saveSpy = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })
    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })

    // Open accordion while quick-fix banners are rendered to ensure zero form duplication
    const accordionToggle = Array.from(container?.querySelectorAll('[role="button"]') || []).find((el) =>
      el.textContent?.includes('Настройки туннеля и подробности'),
    ) as HTMLElement
    await act(async () => {
      accordionToggle.click()
    })

    // Item 2: Only one call-link input exists on screen even when link-fix banner and accordion are open
    const linkInputs = container?.querySelectorAll('input[placeholder*="vk.com/call/join/"]') || []
    expect(linkInputs.length).toBe(1)

    // Switch to server_unreachable to verify no duplicate password inputs and editable peer
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({
      ...connectedOAuth,
      phase: 'server_unreachable',
      tunnel_ready: false,
      last_error: 'Сервер недоступен',
    })
    await remount()

    const pwInputs = container?.querySelectorAll('input[type="password"][placeholder*="пароль" i]') || []
    expect(pwInputs.length).toBe(1)
    const peerInput = container?.querySelector('[data-testid="quick-fix-peer-input"]') as HTMLInputElement
    expect(peerInput).not.toBeNull()
    await typeInto(peerInput, '198.51.100.77:46001')
    await act(async () => {
      findBtn('Сохранить адрес')!.click()
    })
    expect(saveSpy).toHaveBeenCalledWith(expect.objectContaining({ peer: '198.51.100.77:46001' }))

    // Item 9: Source switcher switches auth_mode to manual when clicked
    const manualPill = Array.from(container?.querySelectorAll('[data-testid="vk-source-switcher"] button') || []).find((b) =>
      b.textContent?.includes('Ручные ссылки'),
    ) as HTMLButtonElement
    expect(manualPill).toBeTruthy()
    await act(async () => {
      manualPill.click()
    })
    expect(saveSpy).toHaveBeenCalledWith({ auth_mode: 'manual' })
  })

  it('keeps auth card clean without duplicate clipboard/token controls and renders profile_token ready card', async () => {
    // Wizard view check (Items 4, 12, 13, 14)
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({
      installed: true,
      core_version: '0.1.5',
      phase: 'disabled',
      pid: null,
      connected_streams: 0,
      target_streams: 20,
      bytes_up: 0,
      bytes_down: 0,
      links_count: 0,
      links: [],
      max_links: 6,
      restarts: 0,
      enabled: false,
      peer: '',
      has_password: false,
      auth_mode: 'oauth',
      has_token: false,
      tunnel_ready: false,
      interface: 'csq0',
      default_port: 46000,
    })
    await act(async () => {
      root!.render(<VkTurn notify={notifyMock} />)
    })

    const authCard = container?.querySelector('.vk-auth-card')
    expect(authCard?.textContent).not.toContain('Вставить из буфера')
    expect(authCard?.textContent).not.toContain('Ввести токен или адрес вручную')
    expect(container?.textContent).not.toContain('Установить на мой VPS автоматически')

    // Port Backspace check (Item 13)
    const portInput = container?.querySelector('[data-testid="vk-port-input"]') as HTMLInputElement
    expect(portInput).not.toBeNull()
    await typeInto(portInput, '')
    expect(portInput.value).toBe('')

    // profile_token active card (Item 11) + streams Backspace check (Item 13)
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({
      ...connectedOAuth,
      auth_mode: 'profile_token',
      has_token: false,
      has_profile_token: true,
    })
    await remount()
    expect(container?.textContent).toContain('Токен из профиля')
    expect(container?.textContent).toContain('активен')

    const accordionToggle = Array.from(container?.querySelectorAll('[role="button"]') || []).find((el) =>
      el.textContent?.includes('Настройки туннеля и подробности'),
    ) as HTMLElement
    await act(async () => {
      accordionToggle.click()
    })
    const streamInput = container?.querySelector('[data-testid="stream-count"]') as HTMLInputElement
    await typeInto(streamInput, '')
    expect(streamInput.value).toBe('')
  })

  it('displays active transport with DTLS stats and saves turn_transport mode', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({
      ...connectedOAuth,
      turn_transport: 'auto',
      active_transport: 'udp',
      dtls_ok_streams: 2,
      dtls_fallback_streams: 8,
    })
    const saveSpy = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })
    await remount()

    const accordionToggle = Array.from(container?.querySelectorAll('[role="button"]') || []).find((el) =>
      el.textContent?.includes('Настройки туннеля и подробности'),
    ) as HTMLElement
    await act(async () => {
      accordionToggle.click()
    })

    const badge = container?.querySelector('[data-testid="active-transport-badge"]')
    expect(badge?.textContent).toContain('Активен: UDP')
    expect(badge?.textContent).toContain('DTLS: 2✓ / 8 fallback')

    const tcpBtn = container?.querySelector('[data-testid="transport-mode-tcp"]') as HTMLButtonElement
    expect(tcpBtn).not.toBeNull()
    await act(async () => {
      tcpBtn.click()
    })
    expect(saveSpy).toHaveBeenCalledWith({ turn_transport: 'tcp' })
  })

  it('shows oauth login error without fallback to manual links and warns before switching to VK account', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({
      ...connectedOAuth,
      auth_mode: 'oauth',
      has_token: false,
      links_count: 2,
      links: ['https://vk.com/call/join/test1', 'https://vk.com/call/join/test2'],
      phase: 'disabled',
      enabled: false,
    })
    await remount()

    const errBanner = container?.querySelector('[data-testid="vk-not-logged-in-error"]')
    expect(errBanner).not.toBeNull()
    expect(errBanner?.textContent).toContain('Выбран режим «Аккаунт VK», но вход в аккаунт не выполнен')

    const oauthSwitchBtn = Array.from(container?.querySelectorAll('button') || []).find((b) =>
      b.textContent?.includes('Аккаунт VK'),
    ) as HTMLButtonElement | undefined
    expect(oauthSwitchBtn).toBeDefined()
    await act(async () => {
      oauthSwitchBtn!.click()
    })
    expect(container?.textContent).toContain('Предупреждение о безопасности аккаунта VK')
  })

  it('shows core update banner when core_update_required is true and triggers installCore', async () => {
    vi.spyOn(api, 'getVkTurnStatus')
      .mockResolvedValueOnce({
        ...connectedOAuth,
        core_version: 'legacy',
        core_update_required: true,
      })
      .mockResolvedValue({
        ...connectedOAuth,
        core_update_required: false,
        install: { running: false, downloaded: 100, total: 100 },
      })
    const actionSpy = vi.spyOn(api, 'vkTurnAction').mockResolvedValue({ success: true })
    await remount()

    const btn = container?.querySelector('[data-testid="vkturn-core-update-btn"]') as HTMLButtonElement
    expect(btn).not.toBeNull()
    expect(container?.querySelector('[data-testid="vkturn-core-update-banner"]')?.textContent).toContain(
      'Требуется обновление ядра csqtt',
    )
    await act(async () => {
      btn.click()
    })
    expect(actionSpy).toHaveBeenCalledWith('install_core')
  })

  it('opens and saves advanced csqtt parameters with string custom_turn_ips, dynamic turn_subnet, and valid enums', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({
      ...connectedOAuth,
      vk_auth_mode: 'vkcalls',
      vk_hash_mode: 'auto',
      srtp_mode: 'auto',
      obfs_mode: 'audio',
      fingerprint: 'chrome',
      turn_subnet: '95_163_34_0_24',
      custom_turn_ips: '95.142.200.1,95.142.200.2',
      client_ids: ['8202606', '6287487'],
      gooby_enabled: true,
      gooby_strategy: 'gentle',
      traffic_tx_bps: 1024,
      traffic_rx_bps: 4096,
      turn_subnets: [
        { id: '95_163_34_0_24', title: '95.163.34.0/24', cidr: '95.163.34.0/24', count: 64 },
        { id: '91_231_135_0_24', title: '91.231.135.0/24', cidr: '91.231.135.0/24', count: 64 },
      ],
    })
    const saveSpy = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })
    await remount()

    // Отображается живой трафик ядра из traffic_tx_bps / traffic_rx_bps
    const trafficEl = container?.querySelector('[data-testid="csqtt-traffic-line"]')
    expect(trafficEl?.textContent).toContain('4.0 КБ/с')
    expect(trafficEl?.textContent).toContain('1.0 КБ/с')

    const toggleBtn = container?.querySelector('[data-testid="toggle-advanced-btn"]') as HTMLButtonElement
    await act(async () => {
      toggleBtn.click()
    })

    const panel = container?.querySelector('[data-testid="vkturn-advanced-controls"]') as HTMLElement
    expect(panel).not.toBeNull()
    expect(panel.textContent).not.toContain('server_cert_fingerprint')

    const customIpsInput = container?.querySelector('[data-testid="input-custom-turn-ips"]') as HTMLInputElement
    expect(customIpsInput.value).toBe('95.142.200.1,95.142.200.2')

    const vkAuthSelect = container?.querySelector('[data-testid="select-vk-auth-mode"]') as HTMLSelectElement
    const vkHashSelect = container?.querySelector('[data-testid="select-vk-hash-mode"]') as HTMLSelectElement
    const srtpSelect = container?.querySelector('[data-testid="select-srtp-mode"]') as HTMLSelectElement
    const obfsSelect = container?.querySelector('[data-testid="select-obfs-mode"]') as HTMLSelectElement
    const fpSelect = container?.querySelector('[data-testid="select-fingerprint"]') as HTMLSelectElement
    const subnetSelect = container?.querySelector('[data-testid="select-turn-subnet"]') as HTMLSelectElement
    const goobySelect = container?.querySelector('[data-testid="select-gooby-strategy"]') as HTMLSelectElement

    expect(Array.from(vkAuthSelect.options).map((o) => o.value)).toEqual(['vkcalls', 'legacy', 'auto_js'])
    expect(Array.from(vkHashSelect.options).map((o) => o.value)).toEqual(['auto', 'auto_js', 'manual'])
    expect(Array.from(srtpSelect.options).map((o) => o.value)).toEqual(['auto', 'dtls-srtp', 'wrap-srtp'])
    expect(Array.from(obfsSelect.options).map((o) => o.value)).toEqual(['audio', 'video', 'unified'])
    expect(Array.from(fpSelect.options).map((o) => o.value)).toEqual(['chrome', 'firefox', 'safari', 'edge', 'opera'])
    expect(Array.from(subnetSelect.options).map((o) => o.value)).toEqual(['', '95_163_34_0_24', '91_231_135_0_24'])
    expect(Array.from(goobySelect.options).map((o) => o.value)).toEqual(['current', 'gentle', 'extended'])

    await act(async () => {
      vkHashSelect.value = 'auto_js'
      vkHashSelect.dispatchEvent(new Event('change', { bubbles: true }))
      srtpSelect.value = 'dtls-srtp'
      srtpSelect.dispatchEvent(new Event('change', { bubbles: true }))
      obfsSelect.value = 'video'
      obfsSelect.dispatchEvent(new Event('change', { bubbles: true }))
      subnetSelect.value = '91_231_135_0_24'
      subnetSelect.dispatchEvent(new Event('change', { bubbles: true }))
    })
    await typeInto(customIpsInput, '95.142.200.10, 95.142.200.11')
    const bootInput = container?.querySelector('[data-testid="input-vk-js-bootstrap"]') as HTMLInputElement
    expect(bootInput).not.toBeNull()
    await typeInto(bootInput, '{"token":"vk1.a.test"}')

    const saveBtn = container?.querySelector('[data-testid="save-advanced-btn"]') as HTMLButtonElement
    await act(async () => {
      saveBtn.click()
    })

    expect(saveSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        vk_auth_mode: 'vkcalls',
        vk_hash_mode: 'auto_js',
        srtp_mode: 'dtls-srtp',
        obfs_mode: 'video',
        fingerprint: 'chrome',
        turn_subnet: '91_231_135_0_24',
        custom_turn_ips: '95.142.200.10,95.142.200.11',
        client_ids: ['8202606', '6287487'],
        gooby_enabled: true,
        gooby_strategy: 'gentle',
        vk_js_bootstrap: '{"token":"vk1.a.test"}',
      }),
    )
  })

  it('check-links button parses backend contract and notifies error on ok: false', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue(connectedOAuth)
    const apiPostSpy = vi.spyOn(api, 'apiPost').mockResolvedValue({
      ok: false,
      valid_count: 1,
      invalid_count: 1,
      total: 2,
      message: 'Рабочих ссылок: 1 из 2, нерабочих: 1',
    })
    await remount()

    const checkBtn = container?.querySelector('[data-testid="check-links-btn"]') as HTMLButtonElement
    await act(async () => {
      checkBtn.click()
    })

    expect(apiPostSpy).toHaveBeenCalledWith('vkturn/check-links', {})
    const resEl = container?.querySelector('[data-testid="link-check-result"]')
    expect(resEl?.textContent).toContain('Рабочих ссылок: 1 из 2')
    expect(notifyMock).toHaveBeenCalledWith('Рабочих ссылок: 1 из 2, нерабочих: 1', true)
  })

  it('handleUpdatePeer preserves hashes when importing a csqtt:// profile', async () => {
    vi.spyOn(api, 'getVkTurnStatus').mockResolvedValue({
      ...connectedOAuth,
      phase: 'server_unreachable',
      tunnel_ready: false,
      last_error: 'Сервер недоступен',
    })
    const saveSpy = vi.spyOn(api, 'saveVkTurnConfig').mockResolvedValue({ success: true })
    await remount()

    const peerInput = container?.querySelector('[data-testid="quick-fix-peer-input"]') as HTMLInputElement
    await typeInto(
      peerInput,
      'csqtt://connect?v=2&host=198.51.100.88&peer=46000&password=pw&hashes=abcdefghijklmnop+qrstuvwxyzABCDEF&power=24',
    )
    await act(async () => {
      findBtn('Сохранить адрес')!.click()
    })

    expect(saveSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        peer: '198.51.100.88:46000',
        password: 'pw',
        auth_mode: 'manual',
        streams: 24,
        links: ['https://vk.com/call/join/abcdefghijklmnop', 'https://vk.com/call/join/qrstuvwxyzABCDEF'],
      }),
    )
  })
})

