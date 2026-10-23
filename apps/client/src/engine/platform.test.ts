import { describe, expect, it, vi } from 'vitest'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async (cmd: string, args: unknown) => ({ cmd, args })) }))
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async (_ev: string, cb: (e: { payload: unknown }) => void) => {
    cb({ payload: 42 })
    return () => {}
  }),
}))

describe('platform', () => {
  it('wraps Tauri invoke/listen', async () => {
    const { invoke, listen, isTauri, isTouch } = await import('./platform')
    expect(isTauri).toBe(false)
    expect(isTouch).toBe(false)
    expect(await invoke('x', { a: 1 })).toEqual({ cmd: 'x', args: { a: 1 } })
    const got: unknown[] = []
    const off = await listen('e', (p) => got.push(p))
    expect(got).toEqual([42])
    off()
  })
})
