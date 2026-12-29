import { HelpTip } from '../ui/HelpTip'
import { IconZap } from '../ui/Icons'

function IconCpu() {
  return (
    <svg className="hig-icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="4" y="4" width="16" height="16" rx="2" />
      <rect x="9" y="9" width="6" height="6" />
      <path d="M9 1v3M15 1v3M9 20v3M15 20v3M20 9h3M20 14h3M1 9h3M1 14h3" />
    </svg>
  )
}

function IconBox() {
  return (
    <svg className="hig-icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16z" />
      <polyline points="3.27 6.96 12 12.01 20.73 6.96" />
      <line x1="12" y1="22.08" x2="12" y2="12" />
    </svg>
  )
}

export interface VersionPillsProps {
  mihomoVersion: string
  mihomoUpdateAvailable: boolean
  mihomoLatestVersion: string
  appVersionDisplay: string
  updateAvailable: boolean
  latestVersion: string
  liteMode: boolean
  showBetaBadge: boolean
  showZapretPill: boolean
  zapretInstalled: boolean
  zapretRunning: boolean
  zapretEngineLabel: string
  zapretVersionDisplay: string
  effectiveZapretUpdate: boolean
  effectiveZapretLatest: string | null
  onSwitchTab: (tab: string) => void
  onOpenMihomoModal?: () => void
  onOpenUpdateModal?: () => void
  onOpenZapretModal?: () => void
}

export function VersionPills({
  mihomoVersion,
  mihomoUpdateAvailable,
  mihomoLatestVersion,
  appVersionDisplay,
  updateAvailable,
  latestVersion,
  liteMode,
  showBetaBadge,
  showZapretPill,
  zapretInstalled,
  zapretRunning,
  zapretEngineLabel,
  zapretVersionDisplay,
  effectiveZapretUpdate,
  effectiveZapretLatest,
  onSwitchTab,
  onOpenMihomoModal,
  onOpenUpdateModal,
  onOpenZapretModal,
}: VersionPillsProps) {
  return (
    <div className="header-versions-group">
      <button
        type="button"
        data-testid="header-mihomo-pill"
        className={`header-pill-btn ${mihomoUpdateAvailable ? 'header-pill-update-green' : ''}`}
        onClick={() => {
          if (onOpenMihomoModal) {
            onOpenMihomoModal()
          } else {
            onSwitchTab('servers')
          }
        }}
        title={
          mihomoUpdateAvailable
            ? `Доступно обновление ядра Mihomo до ${mihomoLatestVersion}! Нажмите для установки`
            : `Управление ядром Mihomo (версия: ${mihomoVersion})`
        }
      >
        <IconCpu />
        <span className="header-pill-title">Mihomo</span>
        <span className="header-pill-subtitle tabular-nums">{mihomoVersion}</span>
        {mihomoUpdateAvailable && (
          <span
            className="update-pill-badge update-pill-badge-green tabular-nums"
            data-testid="mihomo-update-badge"
            title={`Доступна новая версия ${mihomoLatestVersion}`}
          >
            ↑ {mihomoLatestVersion.replace(/^v/, '')}
          </span>
        )}
      </button>

      <button
        type="button"
        data-testid="header-app-pill"
        className={`header-pill-btn ${updateAvailable ? 'header-pill-update-blue' : ''}`}
        onClick={() => {
          if (onOpenUpdateModal) {
            onOpenUpdateModal()
          }
        }}
        title={
          updateAvailable
            ? `Доступно обновление XKeen Route до ${latestVersion}! Нажмите для установки`
            : `Версия XKeen Route: ${appVersionDisplay}. Нажмите для управления версией`
        }
      >
        <IconBox />
        <span className="header-pill-title">Панель</span>
        {liteMode && (
          <span
            data-testid="header-lite-badge"
            style={{
              fontSize: 9,
              fontWeight: 700,
              padding: '1px 5px',
              borderRadius: 4,
              background: 'rgba(16, 185, 129, 0.18)',
              color: '#34d399',
              border: '1px solid rgba(16, 185, 129, 0.4)',
              whiteSpace: 'nowrap',
              lineHeight: 1.2,
            }}
          >
            LITE
          </span>
        )}
        {showBetaBadge && (
          <span
            style={{
              fontSize: 9,
              fontWeight: 700,
              padding: '1px 4px',
              borderRadius: 4,
              background: 'rgba(245, 158, 11, 0.2)',
              color: '#fbbf24',
              border: '1px solid rgba(245, 158, 11, 0.35)',
              whiteSpace: 'nowrap',
              lineHeight: 1.2,
            }}
          >
            BETA
          </span>
        )}
        <span className="header-pill-subtitle tabular-nums">{appVersionDisplay}</span>
        {updateAvailable && (
          <span
            className="update-pill-badge update-pill-badge-blue tabular-nums"
            data-testid="app-update-badge"
            title={`Доступна новая версия ${latestVersion}`}
          >
            ↑ {latestVersion.replace(/^v/, '')}
          </span>
        )}
      </button>

      {showZapretPill && (
        <button
          type="button"
          data-testid="header-zapret-pill"
          className={`header-pill-btn ${effectiveZapretUpdate ? 'header-pill-update-green' : ''}`}
          onClick={() => {
            if (onOpenZapretModal) {
              onOpenZapretModal()
            } else {
              window.dispatchEvent(new CustomEvent('xr:open-zapret-modal'))
            }
            onSwitchTab('zapret')
          }}
          title={
            !zapretInstalled
              ? 'Zapret не установлен. Нажмите для установки и настройки'
              : !zapretRunning
              ? `${zapretEngineLabel} ${zapretVersionDisplay} (остановлен). Нажмите для управления Zapret`
              : effectiveZapretUpdate
              ? `Доступно обновление Zapret до ${effectiveZapretLatest || 'новой версии'}! Нажмите для перехода`
              : `${zapretEngineLabel} ${zapretVersionDisplay}. Нажмите для управления Zapret`
          }
        >
          <IconZap size={16} />
          <span className="header-pill-title">{zapretEngineLabel}</span>
          <span className="header-pill-subtitle tabular-nums">{zapretVersionDisplay}</span>
          {effectiveZapretUpdate && (
            <span
              className="update-pill-badge update-pill-badge-green tabular-nums"
              data-testid="zapret-update-badge"
              title={`Доступна новая версия ${effectiveZapretLatest}`}
            >
              ↑ {(effectiveZapretLatest || '').replace(/^v/, '')}
            </span>
          )}
        </button>
      )}

      <HelpTip
        className="header-inline-helptip"
        label="О версиях ядра и модулей"
        text="Версия активного прокси-ядра (Mihomo), веб-панели XKeen Route и модуля обхода DPI (Zapret); цветная метка со стрелкой означает доступное обновление."
      />
    </div>
  )
}
