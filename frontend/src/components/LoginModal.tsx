import { useState, useEffect } from 'react'
import { apiPost } from '../api'
import { HelpTip } from './ui/HelpTip'
import { IconAlert, IconEye, IconEyeOff, IconLock } from './ui/Icons'
import { getErrorMessage } from '../utils/errorMessage'

interface LoginModalProps {
  isOpen?: boolean
  onSuccess: () => void
  notify?: (msg: string, error?: boolean) => void
}

export default function LoginModal({ isOpen = true, onSuccess, notify }: LoginModalProps) {
  const [password, setPassword] = useState('')
  const [showPassword, setShowPassword] = useState(false)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    if (!isOpen) {
      setPassword('')
      setShowPassword(false)
      setError(null)
    }
  }, [isOpen])

  const handleLogin = async (e?: React.FormEvent) => {
    if (e) e.preventDefault()
    if (!password) {
      setError('Введите пароль')
      return
    }

    setLoading(true)
    setError(null)
    try {
      const res = await apiPost<{ authenticated: boolean }>('auth/login', { password })
      if (res.authenticated) {
        notify?.('Авторизация успешна')
        onSuccess()
      } else {
        setError('Неверный пароль')
      }
    } catch (err: unknown) {
      setError(getErrorMessage(err, 'Ошибка входа'))
    } finally {
      setLoading(false)
    }
  }

  if (!isOpen) return null

  return (
    <div className="modal-backdrop login-backdrop">
      <div className="modal-card login-card" role="dialog" aria-modal="true" aria-labelledby="login-modal-title">
        <div className="login-header">
          <div className="login-icon" aria-hidden="true">
            <IconLock size={22} />
          </div>
          <h2 id="login-modal-title">Авторизация</h2>
          <p className="muted">Панель управления XKeen Route защищена паролем</p>
        </div>

        <form onSubmit={handleLogin} className="login-form">
          <div className="form-group">
            <div className="login-label-row">
              <label htmlFor="login-password">Пароль администратора</label>
              <HelpTip
                label="О входе и сроке сессии"
                text="Авторизация сохраняется на 24 часа. Если пароль забыт или вход временно заблокирован, выполните на роутере команду xkeen-route reset-password."
              />
            </div>
            <div className="login-password-wrap">
              <input
                id="login-password"
                type={showPassword ? 'text' : 'password'}
                autoComplete="current-password"
                className="input input-text login-input"
                placeholder="••••••••"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                autoFocus
                disabled={loading}
              />
              <button
                type="button"
                className="login-eye-btn"
                onClick={() => setShowPassword((prev) => !prev)}
                aria-label={showPassword ? 'Скрыть пароль' : 'Показать пароль'}
                aria-pressed={showPassword}
                title={showPassword ? 'Скрыть пароль' : 'Показать пароль'}
                disabled={loading}
              >
                {showPassword ? <IconEyeOff size={16} /> : <IconEye size={16} />}
              </button>
            </div>
          </div>

          {error && (
            <div className="login-error" role="alert">
              <IconAlert size={15} />
              <span>{error}</span>
            </div>
          )}

          <div className="login-actions">
            <button type="submit" className="btn btn-primary login-btn" disabled={loading}>
              {loading ? 'Проверка…' : 'Войти'}
            </button>
          </div>
        </form>

        <div className="login-footer muted">
          <small>
            Сессия активна 24 часа · сброс пароля: <code>xkeen-route reset-password</code>
          </small>
        </div>
      </div>
    </div>
  )
}
