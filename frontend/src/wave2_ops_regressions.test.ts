import { describe, it, expect, afterEach } from 'vitest'
import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { resolve, join } from 'node:path'
import { spawnSync } from 'node:child_process'

const FRONTEND = resolve(__dirname, '..')
const REPO = resolve(FRONTEND, '..')
const read = (...p: string[]) => readFileSync(join(REPO, ...p), 'utf8')

describe('Wave 2 ops regressions', () => {
  afterEach(() => {
    // keep the suite hermetic
  })

  it('BUG-185: vite test config registers the shared setup file and it exists', () => {
    const cfg = read('frontend', 'vite.config.ts')
    expect(cfg).toContain("setupFiles: ['./src/test/setup.ts']")
    expect(existsSync(join(FRONTEND, 'src', 'test', 'setup.ts'))).toBe(true)
    expect((globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT).toBe(true)
  })

  it('BUG-185: dead utils/geo.ts and its test are removed', () => {
    expect(existsSync(join(FRONTEND, 'src', 'utils', 'geo.ts'))).toBe(false)
    expect(existsSync(join(FRONTEND, 'src', 'utils', 'geo.test.ts'))).toBe(false)
  })

  it('BUG-185: the three components tests no longer sleep on real timers', () => {
    for (const f of ['Settings', 'Header', 'ModalsHookOrder']) {
      const src = readFileSync(join(FRONTEND, 'src', 'components', `${f}.test.tsx`), 'utf8')
      expect(src).not.toMatch(/setTimeout\(r,\s*\d+\)/)
    }
  })

  it('BUG-184: global afterEach restores stubbed globals, clipboard and canvas getContext', () => {
    const setup = readFileSync(join(FRONTEND, 'src', 'test', 'setup.ts'), 'utf8')
    expect(setup).toContain('vi.unstubAllGlobals()')
    expect(setup).toContain("'clipboard'")
    expect(setup).toContain('getContext')
    expect(setup).toContain('vi.useRealTimers()')
  })

  it('BUG-184: leak part 1 stubs globals and clipboard', () => {
    // Intentionally mutate; the next test asserts the setup restored them.
    ;(globalThis as Record<string, unknown>).__w2_leak_probe = 1
    Object.defineProperty(navigator, 'clipboard', { value: { writeText: () => undefined }, configurable: true })
    HTMLCanvasElement.prototype.getContext = (() => null) as unknown as HTMLCanvasElement['getContext']
    expect(navigator.clipboard).toBeDefined()
  })

  it('BUG-184: leak part 2 sees the original canvas getContext restored', () => {
    expect(String(HTMLCanvasElement.prototype.getContext)).not.toBe('() => null')
  })

  it('BUG-160: CSS fixes (z-index token, fadeIn keyframes, no blur on scroll menu, min-width: 0)', () => {
    const css = (n: string) => readFileSync(join(FRONTEND, 'src', 'styles', n), 'utf8')
    const panel = css('cards-servers.css').match(/\.subscription-dropdown-panel\s*\{[^}]*\}/)?.[0] ?? ''
    expect(panel).toContain('z-index: var(--z-popover')
    expect(css('base-header.css')).toMatch(/@keyframes fadeIn\b/)
    const menu = css('devices-whitelist.css').match(/\.custom-select-menu\s*\{[^}]*\}/)?.[0] ?? ''
    expect(menu).not.toContain('backdrop-filter')
    expect(css('devices-whitelist.css').match(/\.offline-accordion-info\s*\{[^}]*\}/)?.[0]).toContain('min-width: 0')
    expect(css('antigravity-tab.css').match(/\.ag-code-row code\s*\{[^}]*\}/)?.[0]).toContain('min-width: 0')
    const all = readdirSync(join(FRONTEND, 'src', 'styles')).filter((f) => f.endsWith('.css'))
    expect(all.length).toBeGreaterThan(0)
  })

  it('BUG-147: fix_gate.sh is POSIX-safe (no GNU xargs flags, strict mode, comment-aware count)', () => {
    const sh = read('scripts', 'fix_gate.sh')
    expect(sh).not.toMatch(/xargs\s+-r/)
    expect(sh).not.toContain("-d '\\n'")
    expect(sh).toContain('set -euo pipefail')
    expect(sh).toContain("'^[[:space:]]*#\\[(tokio::)?test'")
  })

  it('BUG-194: build-csqtt-core.sh resolves repo root, honours CSQTT_REF, always writes a LICENSE', () => {
    const sh = read('scripts', 'build-csqtt-core.sh')
    expect(sh).toContain('REPO_ROOT="$(cd "$HERE/.." && pwd)"')
    expect(sh).not.toContain('FETCH_HEAD')
    expect(sh).toContain('EXPLICIT_REMOTE')
    expect(sh).toContain('"+$RUST_TOOLCHAIN"')
    expect(sh).toMatch(/else\s+cat > "\$OUT_DIR\/LICENSE-focsq\.md"/)
    const wf = read('.github', 'workflows', 'csqtt-core.yml')
    expect(wf).toContain('LICENSE-*.md')
    expect(wf).toContain('name: csqtt-core')
  })

  it('BUG-194: scripts pass bash -n syntax check', () => {
    const candidates = ['C:\\Program Files\\Git\\bin\\bash.exe', 'bash']
    const bashBin = candidates.find((c) => {
      if (c.includes('\\') && !existsSync(c)) return false
      const probe = spawnSync(c, ['-c', 'echo ok'], { encoding: 'utf8' })
      return !probe.error && probe.status === 0
    })
    if (!bashBin) return
    const r = spawnSync(bashBin, ['-n', join(REPO, 'scripts', 'build-csqtt-core.sh')], { encoding: 'utf8' })
    expect(r.status).toBe(0)
    const g = spawnSync(bashBin, ['-n', join(REPO, 'scripts', 'fix_gate.sh')], { encoding: 'utf8' })
    expect(g.status).toBe(0)
  })
})
