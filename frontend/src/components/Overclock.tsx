import { useCallback, useEffect, useState } from 'react'
import { apiGet, apiPost } from '../api'
import { IconActivity, IconAlert, IconCheck, IconRefresh, IconZap } from './ui/Icons'

export interface CpuBenchmarkResult {
  ops_per_sec: number
  duration_ms: number
  threads: number
  freq_before_mhz: number | null
  freq_after_mhz: number | null
  temp_start_c: number | null
  temp_peak_c: number | null
  temp_end_c: number | null
  overheated: boolean
  timestamp: string
}

export interface OverclockStatus {
  supported: boolean
  can_apply: boolean
  method: string
  method_label: string
  soc_model: string
  soc_compatible: string
  arch: string
  kernel_version: string
  cpu_cores: number
  current_freq_mhz: number | null
  stock_freq_mhz: number
  min_freq_mhz: number
  max_freq_mhz: number
  target_freq_mhz: number
  available_freqs_mhz: number[]
  cpu_temp_c: number | null
  cpu_load_percent: number
  thermal_limit_c: number
  apply_on_boot: boolean
  lkm_installed: boolean
  lkm_path: string
  pending_confirm: boolean
  confirm_remaining_secs: number | null
  last_benchmark: CpuBenchmarkResult | null
  note: string
}

interface Props {
  notify: (msg: string, error?: boolean) => void
}

function tempColor(temp: number | null): string {
  if (temp === null) return 'var(--text-secondary)'
  if (temp >= 80) return 'var(--accent-red, #ef4444)'
  if (temp >= 70) return 'var(--accent-amber, #f59e0b)'
  return 'var(--accent-green, #22c55e)'
}

export default function Overclock({ notify }: Props) {
  const [status, setStatus] = useState<OverclockStatus | null>(null)
  const [loading, setLoading] = useState(true)
  const [selectedFreq, setSelectedFreq] = useState<number>(1300)
  const [thermalLimit, setThermalLimit] = useState<number>(85)
  const [applyOnBoot, setApplyOnBoot] = useState<boolean>(false)
  const [applying, setApplying] = useState(false)
  const [benchRunning, setBenchRunning] = useState(false)
  const [benchDuration, setBenchDuration] = useState<number>(5)
  const [benchHistory, setBenchHistory] = useState<CpuBenchmarkResult[]>([])

  const fetchStatus = useCallback(async (initForm = false) => {
    try {
      const data = await apiGet<OverclockStatus>('/overclock/status')
      setStatus(data)
      if (initForm) {
        setSelectedFreq(data.target_freq_mhz || data.current_freq_mhz || data.stock_freq_mhz || 1300)
        setThermalLimit(data.thermal_limit_c || 85)
        setApplyOnBoot(Boolean(data.apply_on_boot))
        if (data.last_benchmark) {
          setBenchHistory((prev) => (prev.length === 0 ? [data.last_benchmark!] : prev))
        }
      }
    } catch (e) {
      if (initForm) notify(`Не удалось загрузить статус разгона: ${String(e)}`, true)
    } finally {
      setLoading(false)
    }
  }, [notify])

  useEffect(() => {
    fetchStatus(true)
    const timer = window.setInterval(() => {
      fetchStatus(false)
    }, 3000)
    return () => window.clearInterval(timer)
  }, [fetchStatus])

  const handleApply = async () => {
    setApplying(true)
    try {
      const res = await apiPost<{
        applied_freq_mhz: number
        actual_freq_mhz: number | null
        pending_confirm: boolean
        confirm_timeout_secs: number | null
      }>('/overclock/apply', {
        freq_mhz: selectedFreq,
        thermal_limit_c: thermalLimit,
        apply_on_boot: applyOnBoot,
      })
      notify(
        res.pending_confirm
          ? `Частота ${res.applied_freq_mhz} МГц применена! Подтвердите стабильность в течение ${res.confirm_timeout_secs ?? 45} с`
          : `Частота ${res.applied_freq_mhz} МГц применена`
      )
      await fetchStatus(false)
    } catch (e) {
      notify(`Ошибка применения частоты: ${String(e)}`, true)
    } finally {
      setApplying(false)
    }
  }

  const handleConfirm = async () => {
    setApplying(true)
    try {
      await apiPost('/overclock/confirm', { apply_on_boot: applyOnBoot })
      notify('Стабильность частоты подтверждена, автооткат отменён')
      await fetchStatus(false)
    } catch (e) {
      notify(`Ошибка подтверждения: ${String(e)}`, true)
    } finally {
      setApplying(false)
    }
  }

  const handleReset = async () => {
    setApplying(true)
    try {
      const res = await apiPost<{ stock_freq_mhz: number }>('/overclock/reset', {})
      setSelectedFreq(res.stock_freq_mhz)
      setApplyOnBoot(false)
      notify(`Частота сброшена на сток (${res.stock_freq_mhz} МГц)`)
      await fetchStatus(false)
    } catch (e) {
      notify(`Ошибка сброса частоты: ${String(e)}`, true)
    } finally {
      setApplying(false)
    }
  }

  const handleBenchmark = async () => {
    setBenchRunning(true)
    try {
      const res = await apiPost<CpuBenchmarkResult>('/overclock/benchmark', {
        duration_secs: benchDuration,
      })
      setBenchHistory((prev) => [res, ...prev].slice(0, 10))
      if (res.overheated) {
        notify(`Перегрев CPU (${res.temp_peak_c ?? '?'}°C)! Тест остановлен, выполнен откат.`, true)
      } else {
        notify(`Бенчмарк завершён: ${res.ops_per_sec.toFixed(2)} M ops/s (пик ${res.temp_peak_c ?? '—'}°C)`)
      }
      await fetchStatus(false)
    } catch (e) {
      notify(`Ошибка бенчмарка CPU: ${String(e)}`, true)
    } finally {
      setBenchRunning(false)
    }
  }

  if (loading && !status) {
    return (
      <div className="card" style={{ padding: 24, textAlign: 'center', color: 'var(--text-secondary)' }}>
        Загрузка телеметрии процессора...
      </div>
    )
  }

  if (!status) {
    return (
      <div className="card" style={{ padding: 24, textAlign: 'center', color: 'var(--accent-red, #ef4444)' }}>
        Не удалось получить данные о процессоре роутера.
      </div>
    )
  }

  const boostPct =
    status.current_freq_mhz && status.stock_freq_mhz > 0
      ? Math.round(((status.current_freq_mhz - status.stock_freq_mhz) / status.stock_freq_mhz) * 100)
      : 0

  const baselineOps = benchHistory.length > 0 ? benchHistory[benchHistory.length - 1].ops_per_sec : null

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: 16 }} data-testid="overclock-tab">
      {/* Заголовок и предупреждение */}
      <div className="card" style={{ padding: 18 }}>
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 12, flexWrap: 'wrap' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <IconZap size={20} />
            <div>
              <h2 style={{ margin: 0, fontSize: 18 }}>Разгон процессора (CPU Overclocking)</h2>
              <div style={{ fontSize: 12, color: 'var(--text-secondary)', marginTop: 2 }}>
                {status.soc_model} · {status.arch} · {status.cpu_cores} ядра · ядро {status.kernel_version}
              </div>
            </div>
          </div>
          <button type="button" className="btn btn-sm" onClick={() => fetchStatus(false)}>
            <IconRefresh size={14} /> Обновить
          </button>
        </div>

        {/* Живая телеметрия */}
        <div
          style={{
            display: 'grid',
            gridTemplateColumns: 'repeat(auto-fit, minmax(160px, 1fr))',
            gap: 12,
            marginTop: 16,
          }}
        >
          <div className="stat-box" style={{ padding: 12, borderRadius: 10, background: 'var(--bg-secondary, rgba(255,255,255,0.03))', border: '1px solid var(--border-color)' }}>
            <div style={{ fontSize: 11, color: 'var(--text-secondary)', textTransform: 'uppercase' }}>Текущая частота</div>
            <div style={{ fontSize: 22, fontWeight: 700, marginTop: 4 }} data-testid="oc-current-freq">
              {status.current_freq_mhz ? `${status.current_freq_mhz} МГц` : '—'}
            </div>
            <div style={{ fontSize: 12, color: boostPct > 0 ? 'var(--accent-green, #22c55e)' : 'var(--text-secondary)', marginTop: 2 }}>
              {status.stock_freq_mhz > 0
                ? boostPct > 0
                  ? `+${boostPct}% от стока (${status.stock_freq_mhz} МГц)`
                  : `Сток (${status.stock_freq_mhz} МГц)`
                : 'Частота не определена'}
            </div>
          </div>

          <div className="stat-box" style={{ padding: 12, borderRadius: 10, background: 'var(--bg-secondary, rgba(255,255,255,0.03))', border: '1px solid var(--border-color)' }}>
            <div style={{ fontSize: 11, color: 'var(--text-secondary)', textTransform: 'uppercase' }}>Температура CPU</div>
            <div style={{ fontSize: 22, fontWeight: 700, marginTop: 4, color: tempColor(status.cpu_temp_c) }} data-testid="oc-temp">
              {status.cpu_temp_c !== null ? `${status.cpu_temp_c.toFixed(1)} °C` : '—'}
            </div>
            <div style={{ fontSize: 12, color: 'var(--text-secondary)', marginTop: 2 }}>
              Порог защиты: {status.thermal_limit_c} °C
            </div>
          </div>

          <div className="stat-box" style={{ padding: 12, borderRadius: 10, background: 'var(--bg-secondary, rgba(255,255,255,0.03))', border: '1px solid var(--border-color)' }}>
            <div style={{ fontSize: 11, color: 'var(--text-secondary)', textTransform: 'uppercase' }}>Загрузка CPU</div>
            <div style={{ fontSize: 22, fontWeight: 700, marginTop: 4 }}>
              {Math.round(status.cpu_load_percent)}%
            </div>
            <div style={{ fontSize: 12, color: 'var(--text-secondary)', marginTop: 2 }}>
              {status.cpu_cores} потоков
            </div>
          </div>

          <div className="stat-box" style={{ padding: 12, borderRadius: 10, background: 'var(--bg-secondary, rgba(255,255,255,0.03))', border: '1px solid var(--border-color)' }}>
            <div style={{ fontSize: 11, color: 'var(--text-secondary)', textTransform: 'uppercase' }}>Режим управления</div>
            <div style={{ fontSize: 14, fontWeight: 600, marginTop: 6 }} data-testid="oc-method">
              {status.method_label}
            </div>
            <div style={{ fontSize: 12, color: status.can_apply ? 'var(--accent-green, #22c55e)' : 'var(--accent-amber, #f59e0b)', marginTop: 2 }}>
              {status.can_apply ? 'Управление активно' : 'Только мониторинг'}
            </div>
          </div>
        </div>
      </div>

      {/* Баннер таймера подтверждения (dead-man's switch) */}
      {status.pending_confirm && (
        <div
          className="card"
          data-testid="oc-confirm-banner"
          style={{
            padding: 16,
            border: '1px solid var(--accent-amber, #f59e0b)',
            background: 'rgba(245, 158, 11, 0.1)',
            display: 'flex',
            justifyContent: 'space-between',
            alignItems: 'center',
            gap: 12,
            flexWrap: 'wrap',
          }}
        >
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <IconAlert size={20} />
            <div>
              <div style={{ fontWeight: 600 }}>
                Подтвердите стабильность частоты ({status.confirm_remaining_secs ?? 0} с до автоотката)
              </div>
              <div style={{ fontSize: 12, color: 'var(--text-secondary)' }}>
                Если роутер работает стабильно, нажмите «Подтвердить». Иначе частота автоматически вернётся на сток.
              </div>
            </div>
          </div>
          <div style={{ display: 'flex', gap: 8 }}>
            <button type="button" className="btn btn-primary btn-sm" onClick={handleConfirm} disabled={applying}>
              <IconCheck size={14} /> Подтвердить
            </button>
            <button type="button" className="btn btn-sm" onClick={handleReset} disabled={applying}>
              Сбросить на сток
            </button>
          </div>
        </div>
      )}

      {/* Управление частотой */}
      <div className="card" style={{ padding: 18 }}>
        <h3 style={{ margin: '0 0 8px 0', fontSize: 15 }}>Выбор частоты (до {status.max_freq_mhz || 1600} МГц)</h3>
        <p style={{ margin: '0 0 14px 0', fontSize: 13, color: 'var(--text-secondary)' }}>
          {status.note}
        </p>

        {status.available_freqs_mhz.length > 0 && (
          <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap', marginBottom: 16 }}>
            {status.available_freqs_mhz.map((f) => {
              const active = selectedFreq === f
              const isStock = f === status.stock_freq_mhz
              return (
                <button
                  key={f}
                  type="button"
                  data-testid={`oc-freq-${f}`}
                  className={`btn btn-sm${active ? ' btn-primary' : ''}`}
                  onClick={() => setSelectedFreq(f)}
                  disabled={!status.can_apply || applying}
                  style={{ whiteSpace: 'nowrap' }}
                >
                  {f} МГц{isStock ? ' (сток)' : ''}
                </button>
              )
            })}
          </div>
        )}

        <div style={{ display: 'flex', gap: 18, alignItems: 'center', flexWrap: 'wrap', marginBottom: 16 }}>
          <label style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 13 }}>
            <span>Порог термозащиты (°C):</span>
            <input
              type="number"
              min={65}
              max={95}
              value={thermalLimit}
              onChange={(e) => setThermalLimit(Math.max(65, Math.min(95, Number(e.target.value) || 85)))}
              style={{ width: 70 }}
            />
          </label>

          <label style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 13, cursor: 'pointer' }}>
            <input
              type="checkbox"
              checked={applyOnBoot}
              onChange={(e) => setApplyOnBoot(e.target.checked)}
              disabled={!status.can_apply}
            />
            <span>Применять при загрузке роутера (только после подтверждения)</span>
          </label>
        </div>

        <div style={{ display: 'flex', gap: 10, flexWrap: 'wrap' }}>
          <button
            type="button"
            className="btn btn-primary"
            data-testid="oc-apply-btn"
            onClick={handleApply}
            disabled={!status.can_apply || applying}
          >
            <IconZap size={15} /> {applying ? 'Применяется...' : `Применить ${selectedFreq} МГц`}
          </button>
          <button
            type="button"
            className="btn"
            data-testid="oc-reset-btn"
            onClick={handleReset}
            disabled={!status.can_apply || applying}
          >
            Сбросить на сток ({status.stock_freq_mhz || 1300} МГц)
          </button>
        </div>
      </div>

      {/* CPU Стресс-тест и Бенчмарк */}
      <div className="card" style={{ padding: 18 }}>
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 12, flexWrap: 'wrap', marginBottom: 12 }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <IconActivity size={18} />
            <div>
              <h3 style={{ margin: 0, fontSize: 15 }}>Стресс-тест и бенчмарк CPU</h3>
              <div style={{ fontSize: 12, color: 'var(--text-secondary)' }}>
                Многопоточная нагрузка всех ядер с термоконтролем каждые 250 мс и автооткатом при перегреве
              </div>
            </div>
          </div>

          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <select
              value={benchDuration}
              onChange={(e) => setBenchDuration(Number(e.target.value))}
              disabled={benchRunning}
              aria-label="Длительность теста"
            >
              <option value={3}>3 сек</option>
              <option value={5}>5 сек</option>
              <option value={10}>10 сек</option>
            </select>
            <button
              type="button"
              className="btn btn-primary btn-sm"
              data-testid="oc-bench-btn"
              onClick={handleBenchmark}
              disabled={benchRunning}
            >
              {benchRunning ? 'Тестирование...' : 'Запустить тест'}
            </button>
          </div>
        </div>

        {benchHistory.length > 0 ? (
          <div style={{ overflowX: 'auto' }}>
            <table className="data-table" style={{ width: '100%', fontSize: 13 }}>
              <thead>
                <tr>
                  <th>Частота</th>
                  <th>Производительность</th>
                  <th>Прирост</th>
                  <th>Темп. старт → пик</th>
                  <th>Статус</th>
                </tr>
              </thead>
              <tbody>
                {benchHistory.map((item, idx) => {
                  const delta =
                    baselineOps && baselineOps > 0
                      ? Math.round(((item.ops_per_sec - baselineOps) / baselineOps) * 100)
                      : 0
                  return (
                    <tr key={`${item.timestamp}-${idx}`}>
                      <td>{item.freq_after_mhz ? `${item.freq_after_mhz} МГц` : '—'}</td>
                      <td style={{ fontWeight: 600 }}>{item.ops_per_sec.toFixed(2)} M ops/s</td>
                      <td style={{ color: delta > 0 ? 'var(--accent-green, #22c55e)' : 'var(--text-secondary)' }}>
                        {idx === benchHistory.length - 1 ? 'База' : `${delta >= 0 ? '+' : ''}${delta}%`}
                      </td>
                      <td>
                        {item.temp_start_c !== null ? `${item.temp_start_c.toFixed(1)}°C` : '—'} →{' '}
                        <span style={{ color: tempColor(item.temp_peak_c), fontWeight: 600 }}>
                          {item.temp_peak_c !== null ? `${item.temp_peak_c.toFixed(1)}°C` : '—'}
                        </span>
                      </td>
                      <td style={{ color: item.overheated ? 'var(--accent-red, #ef4444)' : 'var(--accent-green, #22c55e)' }}>
                        {item.overheated ? 'Перегрев (откат)' : 'Стабильно'}
                      </td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
        ) : (
          <div style={{ fontSize: 13, color: 'var(--text-secondary)' }}>
            Замеров пока нет. Запустите тест на стоковой частоте, затем после разгона — для честного сравнения прироста.
          </div>
        )}
      </div>
    </div>
  )
}
