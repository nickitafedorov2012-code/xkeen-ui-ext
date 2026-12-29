import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { apiGet, apiPost } from '../api'
import { HelpTip } from './ui/HelpTip'
import {
  IconAlert,
  IconDevices,
  IconInfo,
  IconRefresh,
  IconRoute,
  IconZap,
} from './ui/Icons'

interface RuleItem {
  type: string
  payload: string
  proxy: string
}

interface RuleTestResult {
  matched_rule: string
  rule_type: string
  target_group: string
  resolved_server: string
  reason: string
  estimated?: boolean
  limitations?: string
}

interface RulesViewerProps {
  notify: (msg: string, error?: boolean) => void
}

const RULES_PAGE = 100

export default function RulesViewer({ notify }: RulesViewerProps) {
  const [rules, setRules] = useState<RuleItem[]>([])
  const [loading, setLoading] = useState(true)
  const [search, setSearch] = useState('')
  const [filterType, setFilterType] = useState('all')
  const [limit, setLimit] = useState(RULES_PAGE)

  // Симулятор «Куда пойдёт?»
  const [testDomain, setTestDomain] = useState('youtube.com')
  const [testIp, setTestIp] = useState('')
  const [testedIp, setTestedIp] = useState('')
  const [testResult, setTestResult] = useState<RuleTestResult | null>(null)
  const [testing, setTesting] = useState(false)

  const mountedRef = useRef(true)
  const loadControllerRef = useRef<AbortController | null>(null)

  const loadRules = useCallback(async () => {
    loadControllerRef.current?.abort()
    const controller = new AbortController()
    loadControllerRef.current = controller
    setLoading(true)
    try {
      const res = await apiGet<{ rules: RuleItem[] }>('rules', controller.signal)
      if (!mountedRef.current || controller.signal.aborted) return
      setRules(res.rules || [])
    } catch (e: unknown) {
      if (!mountedRef.current || controller.signal.aborted) return
      const msg = e instanceof Error ? e.message : String(e)
      notify('Ошибка загрузки правил: ' + msg, true)
    } finally {
      if (mountedRef.current && !controller.signal.aborted) {
        setLoading(false)
      }
    }
  }, [notify])

  useEffect(() => {
    mountedRef.current = true
    void loadRules()
    return () => {
      mountedRef.current = false
      loadControllerRef.current?.abort()
    }
  }, [loadRules])

  useEffect(() => {
    setLimit(RULES_PAGE)
  }, [search, filterType])

  const runDomainTest = async (domainToTest: string, ipToTest?: string) => {
    const d = domainToTest.trim()
    if (!d) return
    const effectiveIp = (ipToTest !== undefined ? ipToTest : testIp).trim()
    setTestDomain(d)
    setTesting(true)
    try {
      const res = await apiPost<RuleTestResult>('rules/test', {
        domain: d,
        source_ip: effectiveIp || undefined,
      })
      if (!mountedRef.current) return
      setTestedIp(effectiveIp)
      setTestResult(res)
    } catch (e: unknown) {
      if (!mountedRef.current) return
      const msg = e instanceof Error ? e.message : String(e)
      notify('Ошибка тестирования: ' + msg, true)
    } finally {
      if (mountedRef.current) setTesting(false)
    }
  }

  const handleTestMatch = async (e: React.FormEvent) => {
    e.preventDefault()
    await runDomainTest(testDomain, testIp)
  }

  const QUICK_DOMAINS = [
    { label: 'YouTube', domain: 'youtube.com' },
    { label: 'Discord', domain: 'discord.com' },
    { label: 'Gemini Labs', domain: 'aistudio.google.com' },
    { label: 'ChatGPT', domain: 'chatgpt.com' },
    { label: 'Telegram', domain: 'telegram.org' },
    { label: '2ip.ru', domain: '2ip.ru' },
    { label: 'GitHub', domain: 'github.com' },
  ]

  // Фильтрация правил (мемоизирована)
  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase()
    const ft = filterType.toLowerCase()
    return rules.filter((r) => {
      if (ft !== 'all' && r.type.toLowerCase() !== ft) return false
      if (!q) return true
      return (
        (r.payload || '').toLowerCase().includes(q) ||
        (r.proxy || '').toLowerCase().includes(q) ||
        (r.type || '').toLowerCase().includes(q)
      )
    })
  }, [rules, search, filterType])

  const visibleRules = useMemo(() => filtered.slice(0, limit), [filtered, limit])

  return (
    <div className="rules-view">
      <div className="section-header">
        <div>
          <h2 style={{ display: 'inline-flex', alignItems: 'center', gap: 8 }}>
            <IconRoute size={20} />
            Правила маршрутизации
          </h2>
          <p className="muted">
            Активные правила ядра Mihomo: доменные списки, AdBlock, маршрутизация по устройствам и финальный выбор прокси.
          </p>
        </div>
      </div>

      {/* Интерактивный симулятор «Куда пойдёт?» */}
      <section className="card simulator-card">
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: 12, flexWrap: 'wrap', gap: 8 }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <IconRoute size={20} style={{ color: 'var(--accent-blue, #38bdf8)' }} />
            <div>
              <h3 style={{ margin: 0, fontSize: 16, fontWeight: 600 }}>Интерактивный симулятор маршрутизации</h3>
              <p className="muted small" style={{ margin: 0 }}>
                Эмулирует прохождение запроса через цепочку правил Mihomo и перехват Zapret DPI в реальном времени.
              </p>
            </div>
          </div>
          <span className="simulator-fast-pill" style={{ display: 'inline-flex', alignItems: 'center', gap: 4 }}>
            <IconZap size={12} />
            Быстрая симуляция
          </span>
        </div>

        {/* Быстрые пресеты популярных доменов */}
        <div style={{ display: 'flex', alignItems: 'center', gap: 6, flexWrap: 'wrap', marginBottom: 14 }}>
          <span style={{ fontSize: 11, color: 'var(--muted)', fontWeight: 500, marginRight: 2 }}>Тест в 1 клик:</span>
          {QUICK_DOMAINS.map((q) => (
            <button
              key={q.domain}
              type="button"
              className={`btn sm ghost simulator-chip ${testDomain === q.domain ? 'active' : ''}`}
              onClick={() => runDomainTest(q.domain)}
              disabled={testing}
            >
              {q.label}
            </button>
          ))}
        </div>

        <form onSubmit={handleTestMatch} style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
          <div style={{ display: 'flex', gap: 10, flexWrap: 'wrap', alignItems: 'flex-end' }}>
            <div style={{ flex: '1 1 240px', display: 'flex', flexDirection: 'column', gap: 4 }}>
              <label style={{ fontSize: 12, fontWeight: 500, color: 'var(--muted)' }}>Домен или хост:</label>
              <input
                type="text"
                className="input sm"
                placeholder="например: youtube.com, 2ip.ru, chatgpt.com"
                value={testDomain}
                onChange={(e) => setTestDomain(e.target.value)}
                style={{ width: '100%', fontFamily: 'Consolas, monospace', fontSize: 13 }}
                required
              />
            </div>

            <div style={{ flex: '1 1 180px', display: 'flex', flexDirection: 'column', gap: 4 }}>
              <label style={{ fontSize: 12, fontWeight: 500, color: 'var(--muted)' }}>IP устройства (необязательно):</label>
              <input
                type="text"
                className="input sm"
                placeholder="например: 192.168.1.118"
                value={testIp}
                onChange={(e) => setTestIp(e.target.value)}
                style={{ width: '100%', fontFamily: 'Consolas, monospace', fontSize: 13 }}
              />
            </div>

            <button
              type="submit"
              className="btn sm primary"
              disabled={testing}
              style={{ minWidth: 150, height: 34, fontWeight: 600, display: 'inline-flex', alignItems: 'center', justifyContent: 'center', gap: 6 }}
            >
              <IconZap size={14} />
              {testing ? 'Анализ маршрута…' : 'Проверить путь'}
            </button>
          </div>
        </form>

        {testResult && (
          <div
            className="simulator-result"
            style={{
              marginTop: 16,
              padding: '14px 16px',
              background: 'rgba(0, 0, 0, 0.3)',
              borderRadius: 10,
              border: '1px solid var(--separator)',
              display: 'flex',
              flexDirection: 'column',
              gap: 12,
            }}
          >
            {testResult.estimated && (
              <div
                style={{
                  padding: '8px 12px',
                  borderRadius: 6,
                  fontSize: 12,
                  background: 'rgba(234, 179, 8, 0.1)',
                  border: '1px solid rgba(234, 179, 8, 0.3)',
                  color: '#facc15',
                  display: 'flex',
                  alignItems: 'center',
                  gap: 8,
                }}
              >
                <IconAlert size={16} style={{ flexShrink: 0 }} />
                <div>
                  <strong>Оценочный расчёт:</strong> {testResult.limitations || 'Расчёт произведён по статическому дереву правил (рантайм ядра Mihomo недоступен).'}
                </div>
              </div>
            )}

            {/* Visual Pipeline Flow */}
            <div
              style={{
                display: 'grid',
                gridTemplateColumns: 'repeat(auto-fit, minmax(130px, 1fr))',
                gap: 10,
                alignItems: 'stretch',
              }}
            >
              {/* Step 1: Client */}
              <div
                style={{
                  background: 'var(--bg-grouped)',
                  border: '1px solid var(--separator)',
                  borderRadius: 8,
                  padding: '10px 12px',
                  display: 'flex',
                  flexDirection: 'column',
                  gap: 4,
                }}
              >
                <span style={{ fontSize: 10.5, textTransform: 'uppercase', letterSpacing: 0.5, color: 'var(--muted)', fontWeight: 600, display: 'inline-flex', alignItems: 'center', gap: 4 }}>
                  <IconDevices size={12} />
                  Клиент
                </span>
                <span style={{ fontSize: 13, fontWeight: 600, fontFamily: 'Consolas, monospace', color: 'var(--text)' }}>
                  {testedIp ? testedIp : 'Любое устройство'}
                </span>
              </div>

              {/* Step 2: Matched Rule */}
              <div
                style={{
                  background: 'var(--bg-grouped)',
                  border: '1px solid var(--separator)',
                  borderRadius: 8,
                  padding: '10px 12px',
                  display: 'flex',
                  flexDirection: 'column',
                  gap: 4,
                }}
              >
                <span style={{ fontSize: 10.5, textTransform: 'uppercase', letterSpacing: 0.5, color: 'var(--muted)', fontWeight: 600 }}>
                  Правило
                </span>
                <span
                  style={{
                    fontSize: 12,
                    fontWeight: 600,
                    fontFamily: 'Consolas, monospace',
                    color: (testResult?.matched_rule || '').includes('DIRECT') ? '#10b981' : (testResult?.matched_rule || '').includes('MATCH') ? '#f59e0b' : '#38bdf8',
                    overflow: 'hidden',
                    textOverflow: 'ellipsis',
                    whiteSpace: 'nowrap',
                  }}
                  title={testResult?.matched_rule || '—'}
                >
                  {testResult?.matched_rule || '—'}
                </span>
              </div>

              {/* Step 3: Target Group */}
              <div
                style={{
                  background: 'var(--bg-grouped)',
                  border: '1px solid var(--separator)',
                  borderRadius: 8,
                  padding: '10px 12px',
                  display: 'flex',
                  flexDirection: 'column',
                  gap: 4,
                }}
              >
                <span style={{ fontSize: 10.5, textTransform: 'uppercase', letterSpacing: 0.5, color: 'var(--muted)', fontWeight: 600 }}>
                  Группа / Маршрут
                </span>
                <div>
                  <span
                    style={{
                      display: 'inline-block',
                      fontSize: 12,
                      fontWeight: 700,
                      padding: '2px 8px',
                      borderRadius: 6,
                      background:
                        testResult.target_group === 'DIRECT'
                          ? 'rgba(16, 185, 129, 0.2)'
                          : testResult.target_group === 'REJECT'
                          ? 'rgba(239, 68, 68, 0.2)'
                          : 'rgba(56, 189, 248, 0.2)',
                      color:
                        testResult.target_group === 'DIRECT'
                          ? '#34d399'
                          : testResult.target_group === 'REJECT'
                          ? '#f87171'
                          : '#38bdf8',
                    }}
                  >
                    {testResult.target_group}
                  </span>
                </div>
              </div>

              {/* Step 4: Resolved Server / Outbound */}
              <div
                style={{
                  background: 'var(--bg-grouped)',
                  border: '1px solid var(--separator)',
                  borderRadius: 8,
                  padding: '10px 12px',
                  display: 'flex',
                  flexDirection: 'column',
                  gap: 4,
                }}
              >
                <span style={{ fontSize: 10.5, textTransform: 'uppercase', letterSpacing: 0.5, color: 'var(--muted)', fontWeight: 600 }}>
                  Выходной узел
                </span>
                <span
                  style={{
                    fontSize: 13,
                    fontWeight: 600,
                    color:
                      testResult.target_group === 'DIRECT'
                        ? '#34d399'
                        : testResult.target_group === 'REJECT'
                        ? '#f87171'
                        : '#60a5fa',
                  }}
                >
                  {testResult.resolved_server}
                </span>
              </div>
            </div>

            {/* Verdict Explanation Box */}
            <div
              style={{
                padding: '10px 14px',
                borderRadius: 8,
                fontSize: 12.5,
                lineHeight: 1.5,
                background:
                  testResult.target_group === 'DIRECT'
                    ? 'rgba(16, 185, 129, 0.08)'
                    : testResult.target_group === 'REJECT'
                    ? 'rgba(239, 68, 68, 0.08)'
                    : 'rgba(56, 189, 248, 0.08)',
                border:
                  testResult.target_group === 'DIRECT'
                    ? '1px solid rgba(16, 185, 129, 0.25)'
                    : testResult.target_group === 'REJECT'
                    ? '1px solid rgba(239, 68, 68, 0.25)'
                    : '1px solid rgba(56, 189, 248, 0.25)',
              }}
            >
              <span style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                <IconInfo size={14} />
                <strong>Вердикт маршрутизатора:</strong>
              </span>{' '}
              {testResult.reason}
            </div>
          </div>
        )}
      </section>

      {/* Панель фильтрации правил */}
      <div className="card toolbar-card">
        <div className="rules-filters">
          <input
            type="text"
            className="input-text rules-search"
            placeholder="Поиск по домену, шаблону или группе..."
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />

          <div className="rules-actions-group">
            <button
              type="button"
              className="btn btn-sm btn-secondary"
              onClick={loadRules}
              title="Обновить список правил"
              style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}
            >
              <IconRefresh size={13} className={loading ? 'spin' : undefined} />
              Обновить список
            </button>
          </div>

          <div className="rules-types">
            {['all', 'geosite', 'domain-suffix', 'src-ip-cidr', 'match'].map((t) => (
              <button
                key={t}
                type="button"
                className={`btn btn-sm ${filterType === t ? 'btn-primary' : 'btn-secondary'}`}
                onClick={() => setFilterType(t)}
              >
                {t === 'all' ? `Все (${rules.length})` : t.toUpperCase()}
              </button>
            ))}
          </div>
        </div>
      </div>

      {/* Список правил */}
      {loading ? (
        <div className="card loading-placeholder">Загрузка правил ядра…</div>
      ) : filtered.length === 0 ? (
        <div className="card empty-placeholder">Правила не найдены</div>
      ) : (
        <div className="card table-card">
          <div className="table-responsive">
            <table className="rules-table">
              <thead>
                <tr>
                  <th style={{ width: '60px' }}>#</th>
                  <th>
                    <span style={{ display: 'inline-flex', alignItems: 'center', gap: 5 }}>
                      Тип правила
                      <HelpTip
                        text="Тип условия: суффикс домена (DomainSuffix), категория сайтов (GEOSITE), подсеть/IP устройства (SRC-IP-CIDR) или правило по умолчанию (MATCH)"
                        label="О типах правил"
                      />
                    </span>
                  </th>
                  <th>Шаблон / Параметр (Payload)</th>
                  <th>
                    <span style={{ display: 'inline-flex', alignItems: 'center', gap: 5 }}>
                      Группа назначения (Proxy)
                      <HelpTip
                        text="Целевая группа маршрутизации: прокси-туннель (PROXY), напрямую мимо VPN (DIRECT) или блокировка (REJECT)"
                        label="О группах назначения"
                      />
                    </span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {visibleRules.map((r, i) => {
                  const isQuicReject =
                    r.proxy === 'REJECT' &&
                    ((r.payload || '').toLowerCase().includes('udp') && (r.payload || '').includes('443'))
                  return (
                    <tr key={i}>
                      <td className="muted tabular-nums">{i + 1}</td>
                      <td>
                        <span className={`rule-type-badge ${r.type.toLowerCase().replace(/[^a-z0-9]/g, '-')}`}>
                          {r.type}
                        </span>
                      </td>
                      <td className="payload-cell">
                        <span style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                          <code>{r.payload || '—'}</code>
                          {isQuicReject && (
                            <HelpTip
                              text="Отключает протокол QUIC (UDP 443), чтобы браузеры корректно работали через TCP-обход"
                              label="Зачем блокируется QUIC"
                            />
                          )}
                        </span>
                      </td>
                      <td>
                        <span className={`proxy-target-badge ${r.proxy === 'REJECT' ? 'reject' : r.proxy === 'DIRECT' ? 'direct' : 'proxy'}`}>
                          {r.proxy}
                        </span>
                      </td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
          {filtered.length > limit && (
            <div style={{ padding: '10px 12px', textAlign: 'center', borderTop: '1px solid var(--separator, rgba(255,255,255,0.06))' }}>
              <button
                type="button"
                className="btn btn-sm btn-secondary"
                data-testid="rules-show-more-btn"
                onClick={() => setLimit((prev) => prev + RULES_PAGE)}
              >
                Показать ещё {Math.min(RULES_PAGE, filtered.length - limit)} (осталось {filtered.length - limit})
              </button>
            </div>
          )}
        </div>
      )}
    </div>
  )
}
