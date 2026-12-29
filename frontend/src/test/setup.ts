import { afterEach, beforeAll, beforeEach, vi } from 'vitest'

function enableReactActEnvironment(): void {
  ;(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true
  if (typeof self !== 'undefined') {
    ;(self as unknown as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true
  }
}

// BUG-185 / Wave 4: React 18 `act(...)` requires this flag, otherwise tests log act-environment warnings.
enableReactActEnvironment()

// BUG-184: snapshot host objects that tests habitually overwrite and restore them after each test.
type Snapshot = {
  clipboard: PropertyDescriptor | undefined
  getContext: HTMLCanvasElement['getContext'] | undefined
}
let snapshot: Snapshot = { clipboard: undefined, getContext: undefined }

beforeAll(() => {
  enableReactActEnvironment()
  snapshot = {
    clipboard:
      typeof navigator !== 'undefined'
        ? Object.getOwnPropertyDescriptor(navigator, 'clipboard')
        : undefined,
    getContext:
      typeof HTMLCanvasElement !== 'undefined' ? HTMLCanvasElement.prototype.getContext : undefined,
  }
})

beforeEach(() => {
  enableReactActEnvironment()
})

afterEach(() => {
  vi.unstubAllGlobals()
  enableReactActEnvironment()
  vi.useRealTimers()
  if (typeof navigator !== 'undefined') {
    if (snapshot.clipboard) {
      Object.defineProperty(navigator, 'clipboard', snapshot.clipboard)
    } else {
      Reflect.deleteProperty(navigator, 'clipboard')
    }
  }
  if (typeof HTMLCanvasElement !== 'undefined' && snapshot.getContext) {
    HTMLCanvasElement.prototype.getContext = snapshot.getContext
  }
})
