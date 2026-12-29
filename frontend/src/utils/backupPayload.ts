export interface ParsedBackupPayload {
  name: string
  files: Record<string, string>
  [key: string]: unknown
}

const FORBIDDEN_KEYS = new Set(['__proto__', 'constructor', 'prototype'])

export function validateAndParseBackupPayload(
  text: string,
  fileName: string
): ParsedBackupPayload {
  let payload: unknown
  try {
    payload = JSON.parse(text)
  } catch {
    throw new Error('Файл не является корректным JSON/xkbak архивом')
  }
  if (
    !payload ||
    typeof payload !== 'object' ||
    Array.isArray(payload) ||
    !('files' in payload)
  ) {
    throw new Error('Некорректный формат архива бэкапа: отсутствует секция files')
  }
  const record = payload as Record<string, unknown>
  const rawFiles = record.files
  if (!rawFiles || typeof rawFiles !== 'object' || Array.isArray(rawFiles)) {
    throw new Error('Некорректный формат архива бэкапа: секция files должна быть объектом')
  }
  const validatedFiles: Record<string, string> = {}
  for (const [key, val] of Object.entries(rawFiles as Record<string, unknown>)) {
    if (FORBIDDEN_KEYS.has(key)) {
      throw new Error(`Некорректный ключ файла в архиве бэкапа: ${key}`)
    }
    if (typeof val !== 'string') {
      throw new Error(`Некорректное содержимое файла "${key}" в архиве бэкапа`)
    }
    validatedFiles[key] = val
  }
  const fallbackName = fileName.replace(/\.[^/.]+$/, '').trim()
  const name =
    typeof record.name === 'string' && record.name.trim().length > 0
      ? record.name
      : fallbackName || 'xr-imported-fallback'
  return {
    ...record,
    name,
    files: validatedFiles,
  }
}

export function sanitizeBackupName(rawName: string): string {
  const filtered = rawName.replace(/[^a-zA-Z0-9_-]/g, '')
  const base = filtered.replace(/^xr-/, '').replace(/^[-_]+|[-_]+$/g, '')
  if (!base) {
    return 'xr-imported-fallback'
  }
  return `xr-${base}`
}
