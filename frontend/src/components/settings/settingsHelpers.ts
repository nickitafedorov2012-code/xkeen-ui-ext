export function fmtTrafficBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return '0 B'
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(2)} MB`
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`
}

export function cleanServerDisplayName(name: string): string {
  if (!name) return ''
  return name.trim()
}

export function formatActiveServerStatus(
  statusText?: string,
  activeServer?: { id?: string; name?: string } | null,
  chain?: string[]
): string {
  if (chain && chain.length > 0 && activeServer?.id) {
    const idx = chain.indexOf(activeServer.id)
    if (idx === 0) {
      return 'Штатно: активен основной узел #1'
    } else if (idx > 0) {
      return `Резерв #${idx + 1}: основной узел недоступен`
    }
  }
  if (!statusText) {
    return 'Штатный режим: переключения не требуются'
  }
  let s = statusText.replace(/\.?\s*В карантине.*$/i, '').trim()
  s = cleanServerDisplayName(s)
  if (s.length === 0) {
    if (activeServer?.name) {
      return `Штатно: активен узел '${cleanServerDisplayName(activeServer.name)}'`
    }
    return 'Штатный режим: переключения не требуются'
  }
  return s
}
