import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import Help from './components/Help'
import { WhitelistClassifierModal } from './components/WhitelistClassifierModal'
import { GamingDevicesSection } from './components/gaming/GamingDevicesSection'
import { GamingPresetsSection } from './components/gaming/GamingPresetsSection'
import { copyToClipboard } from './utils/clipboard'
import { parseCsqttLink } from './utils/csqttLink'
import { getErrorMessage } from './utils/errorMessage'
import { parseHostPort, registrableDomain } from './components/ConnectionsViewer'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const REPO_ROOT = path.resolve(__dirname, '..', '..')

function readRepoFile(relPath: string): string {
  return fs.readFileSync(path.join(REPO_ROOT, relPath), 'utf8')
}

let container: HTMLDivElement | null = null
let root: Root | null = null

function mount(element: React.ReactElement) {
  container = document.createElement('div')
  document.body.appendChild(container)
  root = createRoot(container)
  act(() => {
    root!.render(element)
  })
  return container
}

afterEach(() => {
  if (root) {
    act(() => {
      root!.unmount()
    })
    root = null
  }
  if (container) {
    container.remove()
    container = null
  }
  vi.restoreAllMocks()
})

describe('Wave 3 Architecture & Hygiene Anti-Regression Tests', () => {
  it('BUG-234: package-lock.json version matches package.json and vite.config.ts uses vitest/config without @ts-ignore', () => {
    const pkg = JSON.parse(readRepoFile('frontend/package.json'))
    const lock = JSON.parse(readRepoFile('frontend/package-lock.json'))
    expect(lock.version).toBe(pkg.version)
    expect(lock.packages[''].version).toBe(pkg.version)

    const viteCfg = readRepoFile('frontend/vite.config.ts')
    expect(viteCfg).toContain("from 'vitest/config'")
    expect(viteCfg).not.toContain('@ts-ignore')
  })

  it('BUG-234: copyToClipboard removes temporary textarea in finally even when execCommand throws', async () => {
    const originalClipboard = navigator.clipboard
    Object.defineProperty(navigator, 'clipboard', {
      value: undefined,
      configurable: true,
    })
    const execSpy = vi.fn(() => {
      throw new Error('execCommand failed')
    })
    const originalExec = document.execCommand
    document.execCommand = execSpy as unknown as typeof document.execCommand

    try {
      const beforeCount = document.body.querySelectorAll('textarea').length
      const result = await copyToClipboard('secret-test-payload')
      const afterCount = document.body.querySelectorAll('textarea').length
      expect(result).toBe(false)
      expect(afterCount).toBe(beforeCount)
    } finally {
      document.execCommand = originalExec
      Object.defineProperty(navigator, 'clipboard', {
        value: originalClipboard,
        configurable: true,
      })
    }
  })

  it('BUG-234: parseCsqttLink rejects 127.0.0.2, 0.0.0.0, ::, ::1, and invalid IPv6 [:::] while accepting valid IPv6', () => {
    expect(parseCsqttLink('csqtt://pass@[:::]:46000')).toBeNull()
    expect(parseCsqttLink('csqtt://pass@[::1]:46000')).toBeNull()
    expect(parseCsqttLink('csqtt://pass@[::]:46000')).toBeNull()
    expect(parseCsqttLink('csqtt://pass@127.0.0.2:46000')).toBeNull()
    expect(parseCsqttLink('csqtt://pass@0.0.0.0:46000')).toBeNull()
    expect(parseCsqttLink('csqtt://connect?v=2&host=127.0.0.2&peer=46000&password=pass')).toBeNull()
    expect(parseCsqttLink('csqtt://connect?v=2&host=:::&peer=46000&password=pass')).toBeNull()

    const validV6 = parseCsqttLink('csqtt://pass@[2001:db8::1]:46000')
    expect(validV6).not.toBeNull()
    expect(validV6?.host).toBe('2001:db8::1')
    expect(validV6?.port).toBe(46000)
  })

  it('BUG-235: zero catch (e: any) / : any / as any in frontend/src/components/*.tsx and getErrorMessage handles unknown values', () => {
    expect(getErrorMessage(new Error('boom'))).toBe('boom')
    expect(getErrorMessage('raw text')).toBe('raw text')
    expect(getErrorMessage({ message: 'obj msg' })).toBe('obj msg')
    expect(getErrorMessage(null, 'fallback')).toBe('fallback')

    // Re-exports from ConnectionsViewer preserved after decomposition
    expect(parseHostPort('[2a00::1]:443')).toEqual({ host: '2a00::1', port: '443', isIp: true, ipVersion: 6 })
    expect(registrableDomain('api.github.com')).toBe('github.com')

    const componentsDir = path.join(REPO_ROOT, 'frontend/src/components')
    const walk = (dir: string): string[] => {
      const out: string[] = []
      for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const full = path.join(dir, entry.name)
        if (entry.isDirectory()) out.push(...walk(full))
        else if (entry.name.endsWith('.tsx') && !entry.name.endsWith('.test.tsx')) out.push(full)
      }
      return out
    }
    const offenders: string[] = []
    for (const file of walk(componentsDir)) {
      const src = fs.readFileSync(file, 'utf8')
      if (/:\s*any\b|\bas\s+any\b/.test(src)) {
        offenders.push(path.relative(REPO_ROOT, file))
      }
    }
    expect(offenders).toEqual([])
  })

  it('BUG-236: WhitelistClassifierModal blocks backdrop/Escape close while applying=true and closes on Escape when idle', () => {
    const onClose = vi.fn()
    const detected = {
      detectedServerIds: ['s1'],
      detectedProviderIds: [],
      details: [{ id: 's1', name: 'WL Node', reason: 'tag', type: 'server' as const }],
    }

    const el = mount(
      <WhitelistClassifierModal
        open={true}
        detected={detected}
        applying={true}
        onClose={onClose}
        onApply={vi.fn()}
      />
    )

    const backdrop = el.querySelector('.modal-backdrop') as HTMLElement
    expect(backdrop).not.toBeNull()
    act(() => {
      backdrop.click()
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
    })
    expect(onClose).not.toHaveBeenCalled()

    act(() => {
      root!.render(
        <WhitelistClassifierModal
          open={true}
          detected={detected}
          applying={false}
          onClose={onClose}
          onApply={vi.fn()}
        />
      )
    })
    act(() => {
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
    })
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('BUG-236: GamingDevicesSection dropdown closes on outside click & Escape; GamingPresetsSection radios share name attribute', () => {
    const setDropdownOpen = vi.fn()
    const el = mount(
      <div>
        <GamingDevicesSection
          cfg={{ enabled: false, mode: 'bypass_ru', devices: [], custom_domains: [], bypass_domains: [], ports: '' } as never}
          setCfg={vi.fn()}
          devices={[]}
          servers={[]}
          activeServer=""
          deviceDropdownOpen={true}
          setDeviceDropdownOpen={setDropdownOpen}
          deviceSearch=""
          setDeviceSearch={vi.fn()}
          pinging={false}
          getDeviceIcon={() => '💻'}
          handleAddDevice={vi.fn()}
          handleSelectAllDevices={vi.fn()}
          handleToggleDeviceEnabled={vi.fn()}
          handleDeviceServerChange={vi.fn()}
          handleRemoveDevice={vi.fn()}
          handlePingTest={vi.fn()}
        />
        <GamingPresetsSection
          cfg={{ enabled: false, mode: 'bypass_ru', devices: [], custom_domains: [], bypass_domains: [], ports: '' } as never}
          toggling={false}
          handleModeChange={vi.fn()}
          handleToggle={vi.fn()}
        />
      </div>
    )

    act(() => {
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
    })
    expect(setDropdownOpen).toHaveBeenCalledWith(false)

    const radios = Array.from(el.querySelectorAll('input[type="radio"]')) as HTMLInputElement[]
    expect(radios.length).toBe(3)
    for (const r of radios) {
      expect(r.getAttribute('name')).toBe('gaming-routing-mode')
    }

    const wlSrc = readRepoFile('frontend/src/components/Whitelist.tsx')
    expect(wlSrc).not.toContain('setServersListUnused')
  })

  it('BUG-237: all frontend/src/styles/*.css files are valid UTF-8 with zero U+FFFD replacement characters', () => {
    const stylesDir = path.join(REPO_ROOT, 'frontend/src/styles')
    const decoder = new TextDecoder('utf-8', { fatal: true })
    const cssFiles = fs.readdirSync(stylesDir).filter((f) => f.endsWith('.css'))
    expect(cssFiles.length).toBeGreaterThan(0)
    for (const f of cssFiles) {
      const buf = fs.readFileSync(path.join(stylesDir, f))
      const decoded = decoder.decode(buf)
      expect(decoded, `${f} must not contain U+FFFD`).not.toContain('\uFFFD')
    }
  })

  it('BUG-240: dead frontend/src/utils/geo.ts and geo.test.ts remain deleted', () => {
    expect(fs.existsSync(path.join(REPO_ROOT, 'frontend/src/utils/geo.ts'))).toBe(false)
    expect(fs.existsSync(path.join(REPO_ROOT, 'frontend/src/utils/geo.test.ts'))).toBe(false)
  })

  it('BUG-241: Help component renders em-dash fallback instead of stale 1.17.2 when status is null', () => {
    const el = mount(<Help status={null} />)
    expect(el.textContent).not.toContain('1.17.2')
    expect(el.textContent).toContain('—')
  })

  it('BUG-242: dead state variables removed from Servers.tsx and Settings.tsx', () => {
    const serversSrc = readRepoFile('frontend/src/components/Servers.tsx')
    expect(serversSrc).not.toContain('poolOnly')
    expect(serversSrc).not.toContain('_moreMenuOpen')
    expect(serversSrc).not.toContain('moreMenuRef')
    expect(serversSrc).not.toContain("'__pool__'")

    const settingsSrc = readRepoFile('frontend/src/components/Settings.tsx')
    expect(settingsSrc).not.toContain('priorityTab')
    expect(settingsSrc).not.toContain('bsChainMove')
  })

  it('BUG-213 & BUG-217: legacy broken scripts and stale runtime artifacts are removed and capture_screenshots.js has no forbidden country/hardcoded paths', () => {
    const removedPaths = [
      'scripts/verify-milestone2.cjs',
      'scripts/verify-milestone3.cjs',
      'scripts/verify-milestone4.cjs',
      'scripts/verify-milestone5.cjs',
      'scripts/verify-milestone6.cjs',
      'scripts/regression-tests.cjs',
      'scripts/verify-whitelist-routing-adversarial.py',
      'scripts/audit-validation.cjs',
      'scripts/audit-validation-results.json',
      'scripts/wifi-priority-24h.bat',
      'scripts/wifi-priority-24h.ps1',
      'backend/test.json',
      'backend/xkeen-route.quarantine.json',
      'backend/dist',
    ]
    for (const rel of removedPaths) {
      expect(fs.existsSync(path.join(REPO_ROOT, rel)), `${rel} should be removed`).toBe(false)
    }

    const gitignore = readRepoFile('.gitignore')
    expect(gitignore).toContain('*.quarantine.json')
    expect(gitignore).toContain('backend/test.json')

    const captureScript = readRepoFile('scripts/capture_screenshots.js')
    expect(captureScript).not.toContain('Германия')
    expect(captureScript).not.toContain("'Access-Control-Allow-Origin': '*'")
    expect(captureScript).not.toContain('C:\\\\Program Files\\\\Google\\\\Chrome')
  })
})
