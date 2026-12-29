import { useEffect, useSyncExternalStore } from 'react'
import { apiGet, apiPost } from '../api'
import { isUpdateAvailable } from '../utils/version'

export type UpdateChannel = 'stable' | 'beta'

export interface UpdateCheckInfo {
  current: string
  latest: string
  notes: string[]
  update_available: boolean
  channel: UpdateChannel
  asset_ready: boolean
  error?: string
}

interface UpdateCheckState {
  updateInfo: UpdateCheckInfo | null
  loading: boolean
}

let globalState: UpdateCheckState = {
  updateInfo: null,
  loading: false,
}

const listeners = new Set<() => void>()
let pollTimer: ReturnType<typeof setInterval> | null = null
let inFlightPromise: Promise<void> | null = null
let activeController: AbortController | null = null
let channelController: AbortController | null = null
let channelSeq = 0

function notifyListeners() {
  for (const listener of listeners) {
    listener()
  }
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

function getSnapshot(): UpdateCheckState {
  return globalState
}

export interface FetchUpdateOptions {
  channel?: UpdateChannel
  force?: boolean
}

async function fetchUpdateCheck(opts?: FetchUpdateOptions): Promise<void> {
  if (!opts?.force && typeof document !== 'undefined' && document.hidden) return
  if (inFlightPromise && !opts?.force && !opts?.channel) return inFlightPromise

  if (activeController && (opts?.force || opts?.channel)) {
    activeController.abort()
  }
  const controller = new AbortController()
  activeController = controller

  const params = new URLSearchParams()
  const targetChannel = opts?.channel ?? globalState.updateInfo?.channel
  if (targetChannel) params.set('channel', targetChannel)
  if (opts?.force) params.set('force', 'true')
  const qs = params.toString()
  const path = qs ? `update/check?${qs}` : 'update/check'

  if (opts?.force || opts?.channel) {
    globalState = { ...globalState, loading: true }
    notifyListeners()
  }

  const run = (async () => {
    try {
      const res = await apiGet<{
        current: string
        latest: string
        notes?: string[]
        update_available: boolean
        channel?: string
        asset_ready?: boolean
        error?: string
      }>(path, controller.signal)
      if (controller.signal.aborted) return
      if (res) {
        const cur = res.current || ''
        const lat = res.latest || ''
        const hasUpd = isUpdateAvailable(cur, lat) || Boolean(res.update_available && (cur === '' || isUpdateAvailable(cur, lat)))
        const ch: UpdateChannel = res.channel === 'beta' ? 'beta' : 'stable'
        globalState = {
          updateInfo: {
            current: cur,
            latest: lat,
            notes: res.notes || [],
            update_available: hasUpd,
            channel: ch,
            asset_ready: res.asset_ready !== false,
            error: res.error,
          },
          loading: false,
        }
        notifyListeners()
      } else {
        globalState = { ...globalState, loading: false }
        notifyListeners()
      }
    } catch (err) {
      if (controller.signal.aborted) return
      const errMsg = err instanceof Error ? err.message : 'Ошибка проверки обновлений'
      if (opts?.force) {
        const prev = globalState.updateInfo
        globalState = {
          updateInfo: prev
            ? { ...prev, error: errMsg }
            : {
                current: '',
                latest: '',
                notes: [],
                update_available: false,
                channel: targetChannel ?? 'stable',
                asset_ready: false,
                error: errMsg,
              },
          loading: false,
        }
      } else {
        globalState = { ...globalState, loading: false }
      }
      notifyListeners()
    } finally {
      if (activeController === controller) {
        activeController = null
        inFlightPromise = null
      }
    }
  })()

  inFlightPromise = run
  return run
}

async function switchUpdateChannel(channel: UpdateChannel): Promise<void> {
  channelController?.abort()
  const controller = new AbortController()
  channelController = controller
  const seq = ++channelSeq
  try {
    await apiPost('update/channel', { channel }, controller.signal)
    if (controller.signal.aborted || seq !== channelSeq) return
    await fetchUpdateCheck({ channel, force: true })
  } finally {
    if (channelController === controller) {
      channelController = null
    }
  }
}

function startPollingIfNeeded() {
  if (!pollTimer && typeof window !== 'undefined') {
    void fetchUpdateCheck()
    pollTimer = setInterval(() => {
      void fetchUpdateCheck()
    }, 900_000)
  }
}

function stopPollingIfEmpty() {
  if (listeners.size === 0) {
    if (pollTimer) {
      clearInterval(pollTimer)
      pollTimer = null
    }
    if (activeController) {
      activeController.abort()
      activeController = null
      inFlightPromise = null
    }
    if (channelController) {
      channelController.abort()
      channelController = null
    }
  }
}

export function useUpdateCheck() {
  const state = useSyncExternalStore(subscribe, getSnapshot, getSnapshot)

  useEffect(() => {
    startPollingIfNeeded()

    return () => {
      stopPollingIfEmpty()
    }
  }, [])

  return {
    updateInfo: state.updateInfo,
    loading: state.loading,
    refresh: fetchUpdateCheck,
    setChannel: switchUpdateChannel,
  }
}
