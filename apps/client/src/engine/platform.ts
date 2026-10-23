// Thin wrappers over Tauri APIs, loaded lazily so the web build never needs them.
export const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window

export async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const core = await import('@tauri-apps/api/core')
  return core.invoke<T>(cmd, args)
}

export async function listen<T>(event: string, cb: (payload: T) => void): Promise<() => void> {
  const ev = await import('@tauri-apps/api/event')
  return ev.listen<T>(event, (e) => cb(e.payload))
}

export const isTouch = typeof window !== 'undefined' && matchMedia('(pointer: coarse)').matches
