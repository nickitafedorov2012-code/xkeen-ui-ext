import { useEffect, useRef, useState } from 'react'
import { apiGet, apiPost } from '../api'
import { getErrorMessage } from '../utils/errorMessage'

export interface DeviceSchedule {
  id: string
  ip: string
  enabled: boolean
  time_start: string // "23:00"
  time_end: string // "07:00"
  days: number[] // 1..=7
  action: 'block' | 'direct' | 'proxy'
  target_server?: string
}

export interface ScheduleServerOption {
  id: string
  name: string
}

interface DeviceScheduleModalProps {
  isOpen: boolean
  onClose: () => void
  deviceIp: string
  deviceName: string
  notify: (msg: string, error?: boolean) => void
  availableServers: Array<ScheduleServerOption | string>
}

const DAY_NAMES = [
  { id: 1, label: 'Пн' },
  { id: 2, label: 'Вт' },
  { id: 3, label: 'Ср' },
  { id: 4, label: 'Чт' },
  { id: 5, label: 'Пт' },
  { id: 6, label: 'Сб' },
  { id: 7, label: 'Вс' },
]

export default function DeviceScheduleModal({
  isOpen,
  onClose,
  deviceIp,
  deviceName,
  notify,
  availableServers,
}: DeviceScheduleModalProps) {
  const [allSchedules, setAllSchedules] = useState<DeviceSchedule[]>([])
  const [revision, setRevision] = useState<string | undefined>(undefined)
  const [loading, setLoading] = useState(false)
  const [saving, setSaving] = useState(false)
  const isMountedRef = useRef(true)

  useEffect(() => {
    isMountedRef.current = true
    return () => {
      isMountedRef.current = false
    }
  }, [])

  // Новое / редактируемое расписание
  const [startTime, setStartTime] = useState('23:00')
  const [endTime, setEndTime] = useState('07:00')
  const [selectedDays, setSelectedDays] = useState<number[]>([1, 2, 3, 4, 5, 6, 7])
  const [action, setAction] = useState<'block' | 'direct' | 'proxy'>('block')
  const [targetServer, setTargetServer] = useState('')

  const getServerName = (targetId?: string) => {
    if (!targetId) return ''
    for (const s of availableServers) {
      if (typeof s === 'string') {
        if (s === targetId) return s
      } else {
        if (s.id === targetId) return s.name
      }
    }
    return targetId
  }

  const load = async () => {
    setLoading(true)
    try {
      const res = await apiGet<{ schedules: DeviceSchedule[]; revision?: string }>('schedules')
      if (!isMountedRef.current) return
      setAllSchedules(res.schedules || [])
      setRevision(res.revision)
    } catch (e: unknown) {
      if (!isMountedRef.current) return
      const msg = e instanceof Error ? e.message : String(e)
      notify('Ошибка загрузки расписаний: ' + msg, true)
    } finally {
      if (isMountedRef.current) setLoading(false)
    }
  }

  useEffect(() => {
    let isMounted = true
    if (!isOpen) return
    const fetchSchedules = async () => {
      setLoading(true)
      try {
        const res = await apiGet<{ schedules: DeviceSchedule[]; revision?: string }>('schedules')
        if (!isMounted) return
        setAllSchedules(res.schedules || [])
        setRevision(res.revision)
      } catch (e: unknown) {
        if (!isMounted) return
        notify('Ошибка загрузки расписаний: ' + getErrorMessage(e), true)
      } finally {
        if (isMounted) setLoading(false)
      }
    }
    fetchSchedules()
    return () => {
      isMounted = false
    }
  }, [isOpen, notify])

  if (!isOpen) return null

  const deviceSchedules = allSchedules.filter((s) => s.ip === deviceIp)

  const toggleDay = (dayId: number) => {
    setSelectedDays((prev) =>
      prev.includes(dayId) ? prev.filter((d) => d !== dayId) : [...prev, dayId].sort()
    )
  }

  const handleAddSchedule = async (e: React.FormEvent) => {
    e.preventDefault()
    if (selectedDays.length === 0) {
      notify('Выберите хотя бы один день недели', true)
      return
    }

    const newSched: DeviceSchedule = {
      id: 'sched_' + Date.now(),
      ip: deviceIp,
      enabled: true,
      time_start: startTime,
      time_end: endTime,
      days: selectedDays,
      action,
      target_server: action === 'proxy' ? targetServer : undefined,
    }

    const updated = [...allSchedules, newSched]
    setSaving(true)
    try {
      const res = await apiPost<{ saved: boolean; revision?: string }>('schedules', {
        schedules: updated,
        expected_revision: revision,
      })
      if (!isMountedRef.current) return
      setAllSchedules(updated)
      if (res?.revision) setRevision(res.revision)
      notify('Расписание добавлено')
    } catch (e: unknown) {
      if (!isMountedRef.current) return
      const msg = e instanceof Error ? e.message : String(e)
      notify('Ошибка сохранения: ' + msg, true)
      await load()
    } finally {
      if (isMountedRef.current) setSaving(false)
    }
  }

  const handleDeleteSchedule = async (id: string) => {
    if (saving) return
    const updated = allSchedules.filter((s) => s.id !== id)
    setSaving(true)
    try {
      const res = await apiPost<{ saved: boolean; revision?: string }>('schedules', {
        schedules: updated,
        expected_revision: revision,
      })
      if (!isMountedRef.current) return
      setAllSchedules(updated)
      if (res?.revision) setRevision(res.revision)
      notify('Расписание удалено')
    } catch (e: unknown) {
      if (!isMountedRef.current) return
      const msg = e instanceof Error ? e.message : String(e)
      notify('Ошибка: ' + msg, true)
      await load()
    } finally {
      if (isMountedRef.current) setSaving(false)
    }
  }

  const handleToggleSchedule = async (id: string) => {
    if (saving) return
    const updated = allSchedules.map((s) => (s.id === id ? { ...s, enabled: !s.enabled } : s))
    setSaving(true)
    try {
      const res = await apiPost<{ saved: boolean; revision?: string }>('schedules', {
        schedules: updated,
        expected_revision: revision,
      })
      if (!isMountedRef.current) return
      setAllSchedules(updated)
      if (res?.revision) setRevision(res.revision)
    } catch (e: unknown) {
      if (!isMountedRef.current) return
      const msg = e instanceof Error ? e.message : String(e)
      notify('Ошибка: ' + msg, true)
      await load()
    } finally {
      if (isMountedRef.current) setSaving(false)
    }
  }

  const cleanDeviceName = (deviceName || deviceIp).replace(/\s*-\s*Home network.*$/i, '').trim() || deviceName || deviceIp

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div
        className="modal-card schedule-modal"
        onClick={(e) => e.stopPropagation()}
        style={{ padding: '22px 24px', maxWidth: 640, width: '94vw', maxHeight: '88vh' }}
      >
        <div className="modal-header">
          <div>
            <h3>Расписание для: {cleanDeviceName}</h3>
            <p className="muted">
              {deviceName && deviceName !== cleanDeviceName ? `${deviceName} · ` : ''}Автоматическая блокировка или переключение режима устройства по часам и дням недели (например, блокировка PlayStation после 23:00).
            </p>
          </div>
          <button type="button" className="btn-close" onClick={onClose} title="Закрыть">✕</button>
        </div>

        {/* Список текущих расписаний */}
        <div className="schedules-current-list">
          <h4>Текущие правила ({deviceSchedules.length})</h4>
          {loading ? (
            <div className="muted">Загрузка…</div>
          ) : deviceSchedules.length === 0 ? (
            <div className="muted">Для этого устройства нет активных правил расписания.</div>
          ) : (
            <div className="schedule-cards">
              {deviceSchedules.map((s) => (
                <div key={s.id} className={`schedule-item-card ${s.enabled ? 'active' : 'disabled'}`}>
                  <div className="schedule-item-header">
                    <span className="schedule-time">
                      {s.time_start} — {s.time_end}
                    </span>
                    <span className={`schedule-action-badge ${s.action}`}>
                      {s.action === 'block' ? 'Блокировка' : s.action === 'direct' ? 'DIRECT' : (getServerName(s.target_server) || 'Прокси')}
                    </span>
                    <button
                      type="button"
                      className="btn btn-xs btn-secondary"
                      disabled={saving}
                      onClick={() => handleToggleSchedule(s.id)}
                    >
                      {s.enabled ? 'Включено' : 'Выключено'}
                    </button>
                    <button
                      type="button"
                      className="btn-icon-danger"
                      disabled={saving}
                      onClick={() => handleDeleteSchedule(s.id)}
                      title="Удалить"
                    >
                      ✕
                    </button>
                  </div>
                  <div className="schedule-days-row">
                    Дни: {s.days.map((d) => DAY_NAMES.find((n) => n.id === d)?.label).join(', ')}
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>

        {/* Форма добавления нового расписания */}
        <form onSubmit={handleAddSchedule} className="schedule-add-form card">
          <h4>Добавить интервал</h4>

          <div className="form-row">
            <div className="form-col">
              <label>Время начала:</label>
              <input
                type="time"
                className="input-text"
                value={startTime}
                onChange={(e) => setStartTime(e.target.value)}
                required
              />
            </div>
            <div className="form-col">
              <label>Время окончания:</label>
              <input
                type="time"
                className="input-text"
                value={endTime}
                onChange={(e) => setEndTime(e.target.value)}
                required
              />
            </div>
          </div>

          <div className="form-days">
            <label>Дни недели:</label>
            <div className="days-pills">
              {DAY_NAMES.map((d) => (
                <button
                  key={d.id}
                  type="button"
                  className={`day-pill ${selectedDays.includes(d.id) ? 'active' : ''}`}
                  onClick={() => toggleDay(d.id)}
                >
                  {d.label}
                </button>
              ))}
            </div>
          </div>

          <div className="form-row">
            <div className="form-col">
              <label>Действие в интервале:</label>
              <select
                className="editor-select"
                value={action}
                onChange={(e) => {
                  const val = e.target.value
                  if (val === 'block' || val === 'direct' || val === 'proxy') {
                    setAction(val)
                  }
                }}
              >
                <option value="block">Блокировать интернет (REJECT)</option>
                <option value="direct">Прямое соединение (DIRECT)</option>
                <option value="proxy">Направить на сервер (Proxy)</option>
              </select>
            </div>

            {action === 'proxy' && (
              <div className="form-col">
                <label>Сервер:</label>
                <select
                  className="editor-select"
                  value={targetServer}
                  onChange={(e) => setTargetServer(e.target.value)}
                  required
                >
                  <option value="">-- Выберите сервер --</option>
                  {availableServers.map((s) => {
                    const id = typeof s === 'string' ? s : s.id
                    const label = typeof s === 'string' ? s : s.name
                    return (
                      <option key={id} value={id}>
                        {label}
                      </option>
                    )
                  })}
                </select>
              </div>
            )}
          </div>

          <div className="modal-actions">
            <button type="submit" className="btn btn-primary" disabled={saving}>
              {saving ? 'Сохранение…' : 'Добавить расписание'}
            </button>
          </div>
        </form>
      </div>
    </div>
  )
}
