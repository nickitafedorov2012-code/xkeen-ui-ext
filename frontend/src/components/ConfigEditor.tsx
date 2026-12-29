import React, { useEffect, useState, useRef } from 'react'
import { apiGet, apiPost } from '../api'
import type { ConfigFile } from '../types'
import { copyToClipboard } from '../utils/clipboard'
import { validateYaml } from '../utils/yamlValidator'
import { useDirtyGuard } from '../utils/dirtyGuard'
import { HelpTip } from './ui/HelpTip'
import { ToggleSwitch } from './ui/ToggleSwitch'
import { IconAlert, IconCopy, IconSearch } from './ui/Icons'
import { getErrorMessage } from '../utils/errorMessage'

interface ConfigEditorProps {
  isOpen?: boolean
  onClose: () => void
  notify: (msg: string, error?: boolean) => void
}

function IconFileCode() {
  return (
    <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" className="hig-icon">
      <path d="M14.5 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7.5L14.5 2z" />
      <polyline points="14 2 14 8 20 8" />
      <path d="m10 13-2 2 2 2" />
      <path d="m14 17 2-2-2-2" />
    </svg>
  )
}

export default function ConfigEditor({ isOpen = true, onClose, notify }: ConfigEditorProps) {
  const [files, setFiles] = useState<ConfigFile[]>([])
  const [selectedFile, setSelectedFile] = useState<string>('mihomo')
  const [filePath, setFilePath] = useState<string>('')
  const [content, setContent] = useState<string>('')
  const [originalContent, setOriginalContent] = useState<string>('')
  const [loading, setLoading] = useState<boolean>(true)
  const [saving, setSaving] = useState<boolean>(false)
  const [reloadMihomo, setReloadMihomo] = useState<boolean>(true)
  const [syntaxError, setSyntaxError] = useState<string | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [searchTerm, setSearchTerm] = useState<string>('')
  const [showSearch, setShowSearch] = useState<boolean>(false)

  const textareaRef = useRef<HTMLTextAreaElement>(null)
  const lineNumbersRef = useRef<HTMLDivElement>(null)
  const currentRequestIdRef = useRef<number>(0)
  const loadedFileIdRef = useRef<string | null>(null)
  const selectionTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const mountedRef = useRef(true)

  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
      if (selectionTimerRef.current) {
        clearTimeout(selectionTimerRef.current)
        selectionTimerRef.current = null
      }
    }
  }, [])

  // Загрузка списка файлов
  useEffect(() => {
    if (!isOpen) return
    const controller = new AbortController()
    const fetchList = async () => {
      try {
        const list = await apiGet<ConfigFile[]>('config-files/list', controller.signal)
        if (!mountedRef.current || controller.signal.aborted) return
        setFiles(list)
      } catch (err: unknown) {
        if (!mountedRef.current || controller.signal.aborted) return
        const msg = err instanceof Error ? err.message : String(err)
        notify('Ошибка загрузки списка файлов: ' + msg, true)
      }
    }
    void fetchList()
    return () => controller.abort()
  }, [isOpen, notify])

  // Загрузка содержимого выбранного файла (UI-01: привязка к requestId и fileId)
  useEffect(() => {
    if (!isOpen) return
    const controller = new AbortController()
    const requestId = ++currentRequestIdRef.current
    const targetFile = selectedFile

    const loadFile = async () => {
      setLoading(true)
      setSyntaxError(null)
      setLoadError(null)
      try {
        const res = await apiGet<{ file: string; path: string; content: string }>(
          `config-files/read?file=${encodeURIComponent(targetFile)}`,
          controller.signal
        )
        // UI-01: Отбрасываем запоздалый ответ, если пользователь уже переключил файл
        if (!mountedRef.current || controller.signal.aborted || requestId !== currentRequestIdRef.current) {
          return
        }
        setContent(res.content)
        setOriginalContent(res.content)
        setFilePath(res.path)
        loadedFileIdRef.current = targetFile
        setLoadError(null)
      } catch (err: unknown) {
        if (!mountedRef.current || controller.signal.aborted) return
        if (requestId === currentRequestIdRef.current) {
          const msg = err instanceof Error ? err.message : String(err)
          setLoadError(msg || 'Ошибка чтения файла')
          loadedFileIdRef.current = null
          notify('Ошибка чтения файла: ' + msg, true)
        }
      } finally {
        if (mountedRef.current && !controller.signal.aborted && requestId === currentRequestIdRef.current) {
          setLoading(false)
        }
      }
    }
    void loadFile()
    return () => controller.abort()
  }, [isOpen, selectedFile, notify])

  // Проверка синтаксиса YAML/JSON
  useEffect(() => {
    if (!content) {
      setSyntaxError(null)
      return
    }

    const curFile = files.find((f) => f.id === selectedFile)
    if (curFile?.syntax === 'json') {
      try {
        JSON.parse(content)
        setSyntaxError(null)
      } catch (e: unknown) {
        setSyntaxError('Ошибка JSON: ' + getErrorMessage(e))
      }
    } else if (curFile?.syntax === 'yaml') {
      const res = validateYaml(content)
      if (!res.valid) {
        setSyntaxError(res.error || 'Предупреждение структуры YAML')
      } else {
        setSyntaxError(null)
      }
    }
  }, [content, selectedFile, files])

  // Синхронизация скролла номеров строк и текстового поля
  const handleScroll = () => {
    if (textareaRef.current && lineNumbersRef.current) {
      lineNumbersRef.current.scrollTop = textareaRef.current.scrollTop
    }
  }

  // Обработка клавиш: Tab, Ctrl+S, Ctrl+F
  const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    // Ctrl+S: Сохранить
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
      e.preventDefault()
      handleSave()
      return
    }

    // Ctrl+F: Поиск
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'f') {
      e.preventDefault()
      setShowSearch((prev) => !prev)
      return
    }

    // Tab: Вставка 2 пробелов
    if (e.key === 'Tab') {
      e.preventDefault()
      const textarea = textareaRef.current
      if (!textarea) return

      const start = textarea.selectionStart
      const end = textarea.selectionEnd

      if (e.shiftKey) {
        // Shift+Tab: Уменьшить отступ
        const lines = content.substring(0, start).split('\n')
        const currentLineIdx = lines.length - 1
        const allLines = content.split('\n')
        const currentLine = allLines[currentLineIdx]

        if (currentLine.startsWith('  ')) {
          allLines[currentLineIdx] = currentLine.substring(2)
          const newContent = allLines.join('\n')
          setContent(newContent)
          if (selectionTimerRef.current) clearTimeout(selectionTimerRef.current)
          selectionTimerRef.current = setTimeout(() => {
            selectionTimerRef.current = null
            if (!mountedRef.current || !textareaRef.current) return
            textareaRef.current.selectionStart = Math.max(0, start - 2)
            textareaRef.current.selectionEnd = Math.max(0, end - 2)
          }, 0)
        }
      } else {
        // Tab: Вставить 2 пробела
        const newContent = content.substring(0, start) + '  ' + content.substring(end)
        setContent(newContent)
        if (selectionTimerRef.current) clearTimeout(selectionTimerRef.current)
        selectionTimerRef.current = setTimeout(() => {
          selectionTimerRef.current = null
          if (!mountedRef.current || !textareaRef.current) return
          textareaRef.current.selectionStart = start + 2
          textareaRef.current.selectionEnd = start + 2
        }, 0)
      }
    }
  }

  const handleSearchNext = (term: string, shouldFocus: boolean = false) => {
    if (!term || !textareaRef.current) return
    const ta = textareaRef.current
    const lower = content.toLowerCase()
    const target = term.toLowerCase()
    const startPos = shouldFocus ? (ta.selectionEnd || 0) : 0
    let idx = lower.indexOf(target, startPos)
    if (idx === -1) {
      idx = lower.indexOf(target, 0)
    }
    if (idx !== -1) {
      if (shouldFocus) {
        ta.focus()
        ta.setSelectionRange(idx, idx + target.length)
      }
      const linesBefore = content.substring(0, idx).split('\n').length
      const lineHeight = 20
      ta.scrollTop = Math.max(0, (linesBefore - 5) * lineHeight)
      if (lineNumbersRef.current) {
        lineNumbersRef.current.scrollTop = ta.scrollTop
      }
    }
  }

  const curFile = Array.isArray(files) ? files.find((f) => f.id === selectedFile) : null
  const isReadOnlyFile = selectedFile === 'crontab' || selectedFile === 'xkeen_conf'

  // Сохранение файла
  const handleSave = async () => {
    if (isReadOnlyFile) {
      notify('Этот файл доступен только для чтения', true)
      return
    }
    // UI-01: Запретить сохранение файла, если последняя загрузка завершилась ошибкой или файл не совпадает
    if (loading || !!loadError || loadedFileIdRef.current !== selectedFile) {
      notify('Невозможно сохранить файл: загрузка файла не завершилась успешно', true)
      return
    }
    if (curFile?.syntax === 'json' || filePath.endsWith('.json')) {
      try {
        JSON.parse(content)
      } catch (e: unknown) {
        notify('Ошибка JSON: ' + getErrorMessage(e, 'некорректный синтаксис'), true)
        return
      }
    }
    if (content.includes('"******"') && !originalContent.includes('"******"')) {
      notify('Нельзя перезаписывать секреты значением-маской "******"', true)
      return
    }
    setSaving(true)
    try {
      const res = await apiPost<{ saved: boolean; warning?: string }>('config-files/save', {
        file: selectedFile,
        content,
        reload_mihomo: reloadMihomo,
      })

      if (res.saved) {
        setOriginalContent(content)
        if (res.warning) {
          notify(res.warning, true)
        } else {
          notify(`Файл успешно сохранён${reloadMihomo ? ' и применён в ядре' : ''}`)
        }
      }
    } catch (err: unknown) {
      notify('Ошибка сохранения: ' + getErrorMessage(err), true)
    } finally {
      setSaving(false)
    }
  }

  const isDirty = content !== originalContent
  useDirtyGuard('config-editor', isOpen && isDirty)
  const linesCount = content ? content.split('\n').length : 1
  const lineNumbers = Array.from({ length: linesCount }, (_, i) => i + 1)

  const confirmClose = () => {
    if (isDirty && !window.confirm('У вас есть несохранённые изменения. Закрыть редактор без сохранения?')) {
      return
    }
    onClose()
  }

  useEffect(() => {
    if (!isOpen) return
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault()
        if (isDirty && !window.confirm('У вас есть несохранённые изменения. Закрыть редактор без сохранения?')) {
          return
        }
        onClose()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [isOpen, isDirty, onClose])

  if (!isOpen) return null

  return (
    <div
      className="modal-backdrop editor-backdrop"
      onClick={(e) => {
        if (e.target === e.currentTarget) confirmClose()
      }}
    >
      <div className="modal-card editor-card" onClick={(e) => e.stopPropagation()}>
        <div className="editor-header">
          <div className="editor-title-group">
            <div
              style={{
                width: 36,
                height: 36,
                borderRadius: 9,
                background: 'linear-gradient(135deg, rgba(56, 189, 248, 0.2), rgba(37, 99, 235, 0.2))',
                border: '1px solid rgba(56, 189, 248, 0.35)',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                color: '#38bdf8',
                flexShrink: 0,
              }}
            >
              <IconFileCode />
            </div>
            <h3 style={{ margin: 0, fontSize: 18, fontWeight: 700 }}>Редактор конфигураций</h3>
            <select
              className="select editor-select"
              value={selectedFile}
              onChange={(e) => {
                if (isDirty && !window.confirm('У вас есть несохранённые изменения. Переключить файл?')) {
                  return
                }
                setSelectedFile(e.target.value)
              }}
            >
              {files.map((f) => (
                <option key={f.id} value={f.id}>
                  {f.name}
                </option>
              ))}
            </select>
          </div>

          <div className="editor-header-actions">
            {showSearch && (
              <div className="editor-search-box">
                <input
                  type="text"
                  placeholder="Поиск в файле (Ctrl+F)…"
                  className="input-text editor-search-input"
                  value={searchTerm}
                  onChange={(e) => {
                    setSearchTerm(e.target.value)
                    handleSearchNext(e.target.value, false)
                  }}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') {
                      e.preventDefault()
                      handleSearchNext(searchTerm, true)
                    } else if (e.key === 'Escape') {
                      setShowSearch(false)
                      textareaRef.current?.focus()
                    }
                  }}
                  autoFocus
                />
              </div>
            )}

            <button
              className="btn btn-sm btn-secondary"
              title="Поиск в файле (Ctrl+F)"
              onClick={() => setShowSearch(!showSearch)}
            >
              <IconSearch size={15} />
            </button>

            <button
              className="btn btn-sm btn-secondary"
              title="Копировать всё в буфер"
              onClick={async () => {
                const ok = await copyToClipboard(content)
                if (ok) {
                  notify('Скопировано в буфер обмена')
                } else {
                  notify('Не удалось скопировать в буфер обмена', true)
                }
              }}
            >
              <IconCopy size={15} />
            </button>

            <button
              type="button"
              className="btn btn-sm ghost"
              title="Закрыть"
              onClick={confirmClose}
              style={{ fontSize: 16, width: 32, height: 32, display: 'inline-flex', alignItems: 'center', justifyContent: 'center', borderRadius: 8, padding: 0 }}
            >
              ✕
            </button>
          </div>
        </div>

        <div className="editor-meta-bar">
          <div style={{ display: 'flex', alignItems: 'center', gap: 8, overflow: 'hidden' }}>
            <span className="editor-path" title={filePath}>
              <code>{filePath || 'Загрузка…'}</code>
            </span>
            {curFile?.syntax && (
              <span className="badge" style={{ fontSize: 10, background: 'rgba(56, 189, 248, 0.12)', color: '#38bdf8', borderColor: 'rgba(56, 189, 248, 0.3)' }}>
                {curFile.syntax.toUpperCase()}
              </span>
            )}
            {isReadOnlyFile && (
              <span className="badge" data-testid="config-readonly-badge" style={{ fontSize: 10, background: 'rgba(245, 158, 11, 0.14)', color: '#f59e0b', borderColor: 'rgba(245, 158, 11, 0.35)' }}>
                Только чтение
              </span>
            )}
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 10, flexShrink: 0 }}>
            {isDirty && <span className="editor-badge-dirty">● Не сохранено</span>}
            {syntaxError && <span className="editor-badge-err">{syntaxError}</span>}
            <span className="editor-stats tabular-nums">
              Строк: {linesCount} · Символов: {content.length}
            </span>
          </div>
        </div>

        <div className="editor-body">
          {loading ? (
            <div className="editor-loading">Загрузка содержимого файла…</div>
          ) : loadError ? (
            <div className="editor-load-error-banner" style={{ padding: '28px 20px', textAlign: 'center', color: 'var(--accent-red, #ef4444)' }}>
              <div style={{ display: 'inline-flex', marginBottom: 8 }}>
                <IconAlert size={26} />
              </div>
              <div style={{ fontWeight: 600, fontSize: 15, marginBottom: 6 }}>Ошибка загрузки файла</div>
              <div style={{ color: 'var(--muted)', fontSize: 13, marginBottom: 12 }}>{loadError}</div>
              <div style={{ fontSize: 12, color: 'var(--accent-amber, #f59e0b)' }}>Сохранение заблокировано для предотвращения перезаписи файла поврежденными данными.</div>
            </div>
          ) : (
            <div className="editor-container">
              <div className="editor-line-numbers" ref={lineNumbersRef}>
                <pre style={{ margin: 0, padding: 0, fontFamily: 'inherit', fontSize: 'inherit', lineHeight: 'inherit', color: 'inherit' }}>
                  {lineNumbers.join('\n')}
                </pre>
              </div>

              <textarea
                ref={textareaRef}
                className="editor-textarea"
                value={content}
                readOnly={isReadOnlyFile}
                onChange={(e) => {
                  if (!isReadOnlyFile) setContent(e.target.value)
                }}
                onScroll={handleScroll}
                onKeyDown={handleKeyDown}
                spellCheck={false}
                placeholder="Содержимое файла пусто"
              />
            </div>
          )}
        </div>

        <div className="editor-footer">
          <div className="editor-reload-toggle">
            <ToggleSwitch
              id="config-editor-reload-switch"
              testId="config-editor-reload-switch"
              size="sm"
              checked={reloadMihomo}
              onChange={setReloadMihomo}
              label="Горячий перезапуск ядра Mihomo (Reload)"
            />
            <label htmlFor="config-editor-reload-switch" style={{ cursor: 'pointer', userSelect: 'none' }}>
              Горячий перезапуск ядра Mihomo (Reload)
            </label>
            <HelpTip
              label="О горячем перезапуске Mihomo"
              text="Применяет новый config.yaml без полного перезапуска процесса Mihomo и разрыва всех сессий"
            />
          </div>

          <div className="editor-footer-buttons">
            <button type="button" className="btn btn-secondary" onClick={confirmClose}>
              Отмена
            </button>
            <button
              type="button"
              className="btn btn-primary"
              disabled={saving || isReadOnlyFile || !isDirty || loading || !!loadError || loadedFileIdRef.current !== selectedFile || (curFile?.syntax === 'json' && !!syntaxError)}
              onClick={handleSave}
            >
              {saving ? 'Сохранение…' : 'Сохранить файл (Ctrl+S)'}
            </button>
          </div>
        </div>
      </div>
    </div>
  )
}
