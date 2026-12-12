import { describe, it, expect } from 'vitest'
import { validateYaml } from './yamlValidator'

describe('yamlValidator', () => {
  it('passes on valid simple yaml', () => {
    const yaml = `
port: 7890
socks-port: 7891
mode: rule
rules:
  - DOMAIN-SUFFIX,google.com,PROXY
`
    const res = validateYaml(yaml)
    expect(res.valid).toBe(true)
  })

  it('detects tab characters', () => {
    const yaml = `
port: 7890
\tmode: rule
`
    const res = validateYaml(yaml)
    expect(res.valid).toBe(false)
    expect(res.error).toContain('табуляция')
  })

  it('detects unclosed double quotes', () => {
    const yaml = `
name: "my node
port: 443
`
    const res = validateYaml(yaml)
    expect(res.valid).toBe(false)
    expect(res.error).toContain('двойная кавычка')
  })

  it('detects unclosed brackets', () => {
    const yaml = `
proxies: [
  - name: node1
`
    const res = validateYaml(yaml)
    expect(res.valid).toBe(false)
    expect(res.error).toContain('незакрытая скобка')
  })

  it('detects missing space after colon', () => {
    const yaml = `
key:value
`
    const res = validateYaml(yaml)
    expect(res.valid).toBe(false)
    expect(res.error).toContain('пропущен пробел после двоеточия')
  })

  it('correctly handles doubled single quotes inside strings', () => {
    const yaml = `
name: 'It''s a valid node name'
port: 443
`
    const res = validateYaml(yaml)
    expect(res.valid).toBe(true)
  })

  it('allows URL schemes and IPv6 addresses without false-positive colon errors (FE-11)', () => {
    const yaml = `
proxies:
  - vless://550e8400@198.51.100.1:443?type=tcp
  - tls://example.com:8443
  - hysteria2://pass@example.com:443
server: 2606:4700::1
`
    const res = validateYaml(yaml)
    expect(res.valid).toBe(true)
  })

  it('allows scalar host:port and IP:port list items, key: host:port values, and colons in quotes (regression #17)', () => {
    const yaml = `
dns:
  enable: true
  listen: 127.0.0.1:5354
  nameserver:
    - 127.0.0.1:5354
    - 127.0.0.1:53
    - 77.88.8.8:53
    - 192.168.1.1:8080
    - example.com:443
    - "[::1]:53"
    - [::1]:53
  fallback:
    - "127.0.0.1:5354"
    - 'custom:value:in:quotes'
rules:
  - IP-CIDR6,2001:db8::/32,DIRECT
`
    const res = validateYaml(yaml)
    expect(res.valid).toBe(true)
  })

  it('still rejects real missing-space key:value errors like port:7890 and mode:rule (regression #17)', () => {
    expect(validateYaml('port:7890\n').valid).toBe(false)
    expect(validateYaml('mode:rule\n').valid).toBe(false)
    expect(validateYaml('mode:rule\n').error).toContain("пропущен пробел после двоеточия в 'mode:'")
  })
})
