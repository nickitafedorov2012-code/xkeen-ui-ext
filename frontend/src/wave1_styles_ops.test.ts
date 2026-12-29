import fs from 'node:fs'
import path from 'node:path'
import { describe, expect, it } from 'vitest'

const REPO_ROOT = path.resolve(__dirname, '../..')

function readRepoFile(relPath: string): string {
  return fs.readFileSync(path.join(REPO_ROOT, relPath), 'utf8')
}

describe('Wave 1 CI, Scripts, and Styles Anti-Regression Guards', () => {
  it('BUG-027: setup.sh enables set -u, skips menu on LITE=true, filters prerelease on fallback, backs up binary for create-init rollback, and guards crontab', () => {
    const setupSh = readRepoFile('setup.sh')
    expect(setupSh).toContain('set -u')
    expect(setupSh).toContain('[ "$LITE" != "true" ]')
    expect(setupSh).toContain('"$BIN.bak"')
    expect(setupSh).toContain('if ! "$BIN" create-init; then')
    expect(setupSh).toContain('"prerelease"')
    expect(setupSh).toContain('crontab -l > "$_cron_tmp"')
    expect(setupSh).not.toContain("(crontab -l 2>/dev/null | grep -v 'xkeen-route') | crontab -")
  })

  it('BUG-028: GitHub Actions workflows pin all actions to 40-hex SHAs, declare permissions, and avoid unsafe sed/word-splitting', () => {
    const workflows = [
      '.github/workflows/ci.yml',
      '.github/workflows/build.yml',
      '.github/workflows/csqtt-core.yml',
    ]

    for (const wf of workflows) {
      const content = readRepoFile(wf)
      // Top-level permissions: contents: read must be present
      expect(content, `${wf} missing permissions block`).toMatch(/^permissions:\s*\r?\n\s+contents:\s*read/m)

      // Every `uses:` must be pinned to a 40-char commit SHA
      const usesMatches = [...content.matchAll(/^\s*-?\s*uses:\s*([^\s#]+)/gm)]
      expect(usesMatches.length, `${wf} should have uses entries`).toBeGreaterThan(0)
      for (const m of usesMatches) {
        const ref = m[1]
        expect(ref, `${wf} has unpinned action: ${ref}`).toMatch(/@[0-9a-f]{40}$/)
      }
    }

    const buildYml = readRepoFile('.github/workflows/build.yml')
    expect(buildYml).toContain('tool: cross@0.2.5')
    expect(buildYml).not.toContain('sed -i "s/^version = .*/')
    expect(buildYml).not.toMatch(/cross \$CROSS_TC build/)
    expect(buildYml).toContain('pip install --user --no-deps ziglang==0.14.1')

    const csqttYml = readRepoFile('.github/workflows/csqtt-core.yml')
    expect(csqttYml).toContain('pip install --user --no-deps ziglang==0.14.1')
  })

  it('BUG-029: deadman switch & safe-server-switch avoid cmdline secret leakage, validate inputs, and fail non-zero on rollback error', () => {
    const sh = readRepoFile('scripts/router-deadman-switch.sh')
    expect(sh).toContain('set -eu')
    expect(sh).toContain('umask 077')
    expect(sh).toContain('AUTH_HEADER_FILE')
    expect(sh).toContain('-K "$CURL_CFG"')
    expect(sh).toContain("tr -d '\\n\\r\\t'")
    expect(sh).toContain('Refusing symlink')
    expect(sh).toContain('exit 1')

    const ps1 = readRepoFile('scripts/safe-server-switch.ps1')
    expect(ps1).toContain("Invalid RouterIp")
    expect(ps1).toContain("Invalid SshUser")
    expect(ps1).toContain('AUTH_HEADER_FILE=/tmp/xkeen_deadman.auth')
    // AuthHeader must not be interpolated directly into remote shell command args
    expect(ps1).not.toContain("'${escapedAuth}'")
  })

  it('BUG-067: Devices table column widths accommodate gaming & whitelist buttons without overflow', () => {
    const stylesCss = readRepoFile('frontend/src/styles.css')
    expect(stylesCss).toMatch(/table\.devices-table th:nth-child\(9\)\s*\{\s*width:\s*106px;\s*min-width:\s*106px;/)
    expect(stylesCss).toMatch(/table\.devices-table th:nth-child\(10\)\s*\{\s*width:\s*90px;\s*min-width:\s*90px;/)

    const dwCss = readRepoFile('frontend/src/styles/devices-whitelist.css')
    expect(dwCss).toMatch(/\.device-gaming-btn\s*\{[\s\S]*?width:\s*100%;[\s\S]*?min-width:\s*0;[\s\S]*?max-width:\s*98px;/)
    expect(dwCss).toMatch(/\.device-whitelist-btn\s*\{[\s\S]*?width:\s*100%;[\s\S]*?min-width:\s*0;[\s\S]*?max-width:\s*82px;/)
  })

  it('BUG-068: telemetry-viewers.css defines base .rules-table padding BEFORE @media (max-width: 768px)', () => {
    const tvCss = readRepoFile('frontend/src/styles/telemetry-viewers.css')
    const baseIdx = tvCss.indexOf('padding: 10px 12px;')
    const mediaIdx = tvCss.indexOf('@media (max-width: 768px)')
    const mobileIdx = tvCss.indexOf('padding: 8px 6px;')
    expect(baseIdx).toBeGreaterThan(-1)
    expect(mediaIdx).toBeGreaterThan(baseIdx)
    expect(mobileIdx).toBeGreaterThan(mediaIdx)
  })

  it('BUG-069: devices-whitelist.css unifies .device-whitelist-btn.active to purple semantic tokens and light-theme-sections.css does not re-darken .logs-terminal', () => {
    const dwCss = readRepoFile('frontend/src/styles/devices-whitelist.css')
    const activeBlock = dwCss.match(/\.device-whitelist-btn\.active\s*\{[^}]+\}/)?.[0] || ''
    expect(activeBlock).toContain('var(--accent-purple)')
    expect(activeBlock).not.toContain('#34d399')

    const lightActiveBlock = dwCss.match(/\[data-theme="light"\]\s*\.device-whitelist-btn\.active\s*\{[^}]+\}/)?.[0] || ''
    expect(lightActiveBlock).toContain('var(--accent-purple-soft)')
    expect(lightActiveBlock).not.toContain('#059669')

    const lightSectionsCss = readRepoFile('frontend/src/styles/light-theme-sections.css')
    expect(lightSectionsCss).not.toMatch(/\[data-theme="light"\]\s*\.logs-terminal\s*\{[^}]*#0f172a/)
  })

  it('BUG-116: owned CSS files contain zero undefined legacy tokens (--card, --bg-card, --primary, --surface-hover, --surface-alt)', () => {
    const ownedCss = [
      'frontend/src/styles.css',
      'frontend/src/styles/cards-servers.css',
      'frontend/src/styles/devices-whitelist.css',
      'frontend/src/styles/telemetry-settings-modals.css',
      'frontend/src/styles/telemetry-viewers.css',
      'frontend/src/styles/adguard.css',
      'frontend/src/styles/light-theme-sections.css',
    ]

    for (const file of ownedCss) {
      const css = readRepoFile(file)
      expect(css, `${file} uses undefined --card token`).not.toMatch(/var\(--card(?![a-zA-Z0-9_-])/)
      expect(css, `${file} uses undefined --bg-card token`).not.toMatch(/var\(--bg-card(?![a-zA-Z0-9_-])/)
      expect(css, `${file} uses undefined --primary token`).not.toMatch(/var\(--primary(?![a-zA-Z0-9_-])/)
      expect(css, `${file} uses undefined --surface-hover token`).not.toMatch(/var\(--surface-hover(?![a-zA-Z0-9_-])/)
      expect(css, `${file} uses undefined --surface-alt token`).not.toMatch(/var\(--surface-alt(?![a-zA-Z0-9_-])/)
    }
  })
})
