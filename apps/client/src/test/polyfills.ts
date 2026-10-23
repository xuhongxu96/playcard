// Browser APIs jsdom lacks. Loaded before any app module (see vitest.config.ts),
// because some modules touch them at import time.

// Node ≥ 22 ships an experimental global localStorage that shadows jsdom's
// and is unusable without --localstorage-file; use an in-memory Storage.
class MemoryStorage {
  private m = new Map<string, string>()
  get length() {
    return this.m.size
  }
  key(i: number) {
    return [...this.m.keys()][i] ?? null
  }
  getItem(k: string) {
    return this.m.has(k) ? this.m.get(k)! : null
  }
  setItem(k: string, v: string) {
    this.m.set(k, String(v))
  }
  removeItem(k: string) {
    this.m.delete(k)
  }
  clear() {
    this.m.clear()
  }
}
for (const name of ['localStorage', 'sessionStorage'] as const) {
  const store = new MemoryStorage()
  Object.defineProperty(globalThis, name, { value: store, configurable: true })
  Object.defineProperty(window, name, { value: store, configurable: true })
}

class RO {
  cb: ResizeObserverCallback
  constructor(cb: ResizeObserverCallback) {
    this.cb = cb
  }
  observe() {
    this.cb([], this as unknown as ResizeObserver)
  }
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver ??= RO as unknown as typeof ResizeObserver

window.matchMedia ??= ((q: string) => ({
  matches: false,
  media: q,
  onchange: null,
  addListener: () => {},
  removeListener: () => {},
  addEventListener: () => {},
  removeEventListener: () => {},
  dispatchEvent: () => false,
})) as typeof window.matchMedia

// Records every synthesized sound so tests can assert when sounds happen.
export const sounds: number[] = []
class FakeAudioContext {
  state: AudioContextState = 'running'
  currentTime = 0
  destination = {}
  createOscillator() {
    return {
      type: 'sine',
      frequency: { setValueAtTime() {} },
      connect: (x: unknown) => x,
      start: () => sounds.push(Date.now()),
      stop() {},
    }
  }
  createGain() {
    return { gain: { setValueAtTime() {}, exponentialRampToValueAtTime() {} }, connect: (x: unknown) => x }
  }
  resume() {
    this.state = 'running'
    return Promise.resolve()
  }
  close() {
    this.state = 'closed'
    return Promise.resolve()
  }
}
;(globalThis as unknown as { AudioContext: unknown }).AudioContext = FakeAudioContext

document.elementFromPoint ??= () => null
HTMLElement.prototype.hasPointerCapture ??= () => false



