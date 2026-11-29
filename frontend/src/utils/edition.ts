import type { StatusInfo } from '../types'

export function isLiteEdition(status?: StatusInfo | null): boolean {
  const viteEdition = (import.meta as ImportMeta & { env?: { VITE_EDITION?: string } }).env?.VITE_EDITION
  return (
    viteEdition === 'lite' ||
    status?.edition === 'lite' ||
    Boolean(status?.flash_safe_mode)
  )
}
