import type { VkTurnProfile, VkTurnStatus } from '../../types'
import { formatSpeed, formatTraffic, installProgressText, phaseMeta } from './vkturnHelpers'

interface VkTurnHeaderProps {
  status: VkTurnStatus
  activeProfile: VkTurnProfile | null
  actionPending: boolean
  testingPing: boolean
  testResult: { delay: number | null; at: Date } | null
  onToggleEnabled: () => void
  onSelectProfile: (id: string) => void
  onInstallCore: () => void
  onTestPing: () => void
  onGoToAuth: () => void
}

function hashModeBadgeLabel(mode?: string): string {
  switch (mode) {
    case 'auto_js':
      return 'Авто ВК'
    case 'manual':
      return 'Ручные ссылки'
    default:
      return 'Авто API'
  }
}

export function VkTurnHeader({
  status,
  activeProfile,
  actionPending,
  testingPing,
  testResult,
  onToggleEnabled,
  onSelectProfile,
  onInstallCore,
  onTestPing,
  onGoToAuth,
}: VkTurnHeaderProps) {
  const meta = phaseMeta(status.phase)
  const profiles = status.profiles || []
  const coreSupported = status.core_supported !== false
  const unsupportedReason =
    status.unsupported_reason ||
    `На архитектуре роутера (${status.arch || 'не-ARM64'}) бинарное ядро focsq не поддерживается (требуется ARM64).`
  const installRunning = Boolean(status.install?.running)
  const needsCoreAction = !status.installed || Boolean(status.core_update_required)
  const hasToken = Boolean(status.vk_token_present ?? status.has_token)
  const isVkTeams = status.vk_auth_mode === 'vk_teams'
  const authRequired = !isVkTeams && status.phase === 'auth_required'
  const transportLabel = (status.active_transport || status.turn_transport || 'auto').toUpperCase()

  return (
    <div
      className="card"
      data-testid="vkturn-header"
      style={{
        padding: '14px 16px',
        marginBottom: 14,
        border: status.phase === 'auth_required'
          ? '1px solid rgba(245, 158, 11, 0.55)'
          : status.tunnel_ready
            ? '1px solid rgba(34, 197, 94, 0.4)'
            : undefined,
      }}
    >
      {/* Верхняя строка: заголовок, фаза, селектор профиля и главная кнопка */}
      <div
        style={{
          display: 'flex',
          flexWrap: 'wrap',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 10,
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: 10, flexWrap: 'wrap', minWidth: 0 }}>
          <span style={{ fontSize: 18, fontWeight: 700, whiteSpace: 'nowrap' }}>📞 VK-туннель</span>
          <span
            data-testid="vkturn-phase-badge"
            style={{
              fontSize: 12,
              fontWeight: 600,
              padding: '3px 10px',
              borderRadius: 999,
              color: meta.color,
              background: meta.bg,
              border: `1px solid ${meta.color}44`,
              whiteSpace: 'nowrap',
              flexShrink: 0,
            }}
          >
            {meta.label}
          </span>
          <span
            style={{
              fontSize: 12,
              padding: '3px 8px',
              borderRadius: 6,
              background: 'rgba(148, 163, 184, 0.12)',
              color: 'var(--text-secondary)',
              whiteSpace: 'nowrap',
              flexShrink: 0,
            }}
          >
            {isVkTeams ? 'VK Teams' : hashModeBadgeLabel(status.vk_hash_mode)}
          </span>
          <span
            data-testid="vkturn-token-badge"
            style={{
              fontSize: 12,
              padding: '3px 8px',
              borderRadius: 6,
              background: (isVkTeams || (hasToken && !authRequired)) ? 'rgba(34,197,94,0.12)' : 'rgba(245,158,11,0.12)',
              color: (isVkTeams || (hasToken && !authRequired)) ? '#22c55e' : '#f59e0b',
              whiteSpace: 'nowrap',
              flexShrink: 0,
            }}
          >
            {isVkTeams
              ? 'Без аккаунта'
              : authRequired
                ? hasToken
                  ? '⚠️ Токен VK устарел'
                  : '⚠️ Требуется вход VK'
                : hasToken
                  ? 'VK подключён'
                  : 'Нет токена VK'}
          </span>
        </div>

        <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
          {profiles.length > 0 && (
            <select
              aria-label="Активный профиль VK-туннеля"
              value={status.active_profile_id || activeProfile?.id || ''}
              disabled={actionPending}
              onChange={(e) => onSelectProfile(e.target.value)}
              style={{
                minWidth: 165,
                maxWidth: 240,
                height: 34,
                padding: '0 10px',
                borderRadius: 8,
                fontSize: 13,
              }}
            >
              {profiles.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name} ({p.power} пот.)
                </option>
              ))}
            </select>
          )}

          {needsCoreAction && (
            <button
              type="button"
              className="btn btn-primary"
              data-testid="vkturn-header-install-btn"
              disabled={!coreSupported || installRunning || actionPending}
              onClick={onInstallCore}
              style={{ whiteSpace: 'nowrap', flexShrink: 0 }}
              title={!coreSupported ? unsupportedReason : undefined}
            >
              {installRunning
                ? `Загрузка ядра: ${installProgressText(status.install)}`
                : !status.installed
                  ? '⬇️ Установить ядро focsq'
                  : '🔄 Обновить ядро focsq'}
            </button>
          )}

          <button
            type="button"
            className={status.enabled ? 'btn btn-danger' : 'btn btn-primary'}
            data-testid="vkturn-toggle-btn"
            disabled={actionPending || (!status.enabled && (!coreSupported || !status.installed || profiles.length === 0))}
            onClick={onToggleEnabled}
            style={{ whiteSpace: 'nowrap', flexShrink: 0 }}
            title={
              !coreSupported
                ? unsupportedReason
                : !status.installed
                  ? 'Сначала установите ядро focsq'
                  : profiles.length === 0
                    ? 'Добавьте хотя бы один профиль сервера'
                    : undefined
            }
          >
            {actionPending ? 'Подождите…' : status.enabled ? 'Отключить' : 'Подключить'}
          </button>
        </div>
      </div>

      {/* Нижняя строка: живые метрики и быстрая проверка пинга */}
      <div
        style={{
          display: 'flex',
          flexWrap: 'wrap',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 10,
          marginTop: 12,
          paddingTop: 10,
          borderTop: '1px solid var(--border)',
          fontSize: 12.5,
          color: 'var(--text-secondary)',
        }}
      >
        <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 14 }}>
          <span style={{ whiteSpace: 'nowrap' }}>
            Потоки:{' '}
            <strong style={{ color: 'var(--text-primary)' }}>
              {status.connected_streams} / {status.target_streams}
            </strong>
          </span>
          <span style={{ whiteSpace: 'nowrap' }}>
            Транспорт: <strong style={{ color: 'var(--text-primary)' }}>{transportLabel}</strong>
          </span>
          <span style={{ whiteSpace: 'nowrap' }}>
            Трафик:{' '}
            <strong style={{ color: 'var(--text-primary)' }}>
              ↓ {formatTraffic(status.bytes_down)} / ↑ {formatTraffic(status.bytes_up)}
            </strong>
          </span>
          {(Number(status.traffic_rx_bps) > 0 || Number(status.traffic_tx_bps) > 0) && (
            <span style={{ whiteSpace: 'nowrap' }}>
              Скорость:{' '}
              <strong style={{ color: '#22c55e' }}>
                ↓ {formatSpeed(status.traffic_rx_bps)} / ↑ {formatSpeed(status.traffic_tx_bps)}
              </strong>
            </span>
          )}
          {status.tunnel_ip && (
            <span style={{ whiteSpace: 'nowrap' }}>
              IP: <code style={{ fontSize: 12 }}>{status.tunnel_ip}</code>
            </span>
          )}
          {status.idle_scaled_down && (
            <span
              style={{
                fontSize: 11.5,
                padding: '1px 7px',
                borderRadius: 6,
                background: 'rgba(56, 189, 248, 0.14)',
                color: '#38bdf8',
                whiteSpace: 'nowrap',
              }}
            >
              Простой (4 пот.)
            </span>
          )}
          {typeof status.rss_kb === 'number' && status.rss_kb > 0 && (
            <span style={{ whiteSpace: 'nowrap' }}>
              RAM: <strong>{(status.rss_kb / 1024).toFixed(1)} МБ</strong>
            </span>
          )}
        </div>

        <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
          {testResult && (
            <span
              style={{
                fontSize: 12,
                color: testResult.delay ? '#22c55e' : '#ef4444',
                whiteSpace: 'nowrap',
              }}
            >
              {testResult.delay ? `Пинг: ${testResult.delay} мс` : 'Нет ответа'}
            </span>
          )}
          <button
            type="button"
            className="btn btn-secondary"
            disabled={!status.tunnel_ready || testingPing}
            onClick={onTestPing}
            style={{ fontSize: 12, padding: '4px 10px', whiteSpace: 'nowrap', flexShrink: 0 }}
          >
            {testingPing ? 'Проверка…' : 'Проверить пинг'}
          </button>
        </div>
      </div>

      {/* Баннер неподдерживаемой архитектуры (не-ARM64) */}
      {!coreSupported && (
        <div
          data-testid="vkturn-unsupported-arch-banner"
          style={{
            marginTop: 10,
            padding: '10px 12px',
            borderRadius: 8,
            background: 'rgba(245, 158, 11, 0.12)',
            border: '1px solid rgba(245, 158, 11, 0.4)',
            fontSize: 13,
            lineHeight: 1.45,
          }}
        >
          ⚠️ {unsupportedReason} Используйте основные протоколы Mihomo (VLESS/Reality, Hysteria2, Trojan и др.) или
          Zapret.
        </div>
      )}

      {/* Баннер auth_required */}
      {status.phase === 'auth_required' && (
        <div
          data-testid="vkturn-auth-required-banner"
          style={{
            marginTop: 10,
            padding: '10px 12px',
            borderRadius: 8,
            background: 'rgba(245, 158, 11, 0.12)',
            border: '1px solid rgba(245, 158, 11, 0.4)',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: 10,
            flexWrap: 'wrap',
            fontSize: 13,
          }}
        >
          <span>
            {status.error_reason === 'account_banned' && status.last_error
              ? `🚫 ${status.last_error}`
              : status.error_reason === 'vkcalls_960' && status.last_error
                ? `⚠️ ${status.last_error}`
                : '⚠️ Токен VK устарел или отклонён. Повторные попытки остановлены для защиты аккаунта — обновите токен, и туннель запустится сам.'}
          </span>
          <button
            type="button"
            className="btn btn-primary"
            onClick={onGoToAuth}
            style={{ fontSize: 12, padding: '5px 12px', whiteSpace: 'nowrap', flexShrink: 0 }}
          >
            Обновить токен VK
          </button>
        </div>
      )}

      {/* Подсказка при шейпинге TCP (< 3 Мбит/с без Gooby) */}
      {status.tcp_shaping_suspect && !status.gooby_enabled && (
        <div
          data-testid="vkturn-tcp-shaping-banner"
          style={{
            marginTop: 10,
            padding: '8px 12px',
            borderRadius: 8,
            background: 'rgba(245, 158, 11, 0.1)',
            border: '1px solid rgba(245, 158, 11, 0.35)',
            fontSize: 12.5,
            color: '#fcd34d',
          }}
        >
          ⚠️ Скорость по TCP ниже 3 Мбит/с — возможен шейпинг ТСПУ. Включите встроенный Gooby (DPI-обход TCP) в
          настройках ядра или проверьте другой транспорт.
        </div>
      )}

      {/* Баннер последней ошибки (если не auth_required) */}
      {status.phase !== 'auth_required' && status.last_error && (
        <div
          style={{
            marginTop: 10,
            padding: '8px 12px',
            borderRadius: 8,
            background: 'rgba(239, 68, 68, 0.1)',
            border: '1px solid rgba(239, 68, 68, 0.3)',
            fontSize: 12.5,
            color: '#fca5a5',
          }}
        >
          {status.last_error}
        </div>
      )}
    </div>
  )
}
