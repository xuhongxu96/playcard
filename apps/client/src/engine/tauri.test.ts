// Code paths only taken inside the desktop/mobile app (Tauri).
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { FakeWorker } from '../test/fakes'

const invoke = vi.fn()
const listeners: Record<string, (p: unknown) => void> = {}
vi.mock('./platform', () => ({
  isTauri: true,
  isTouch: false,
  invoke: (cmd: string, args?: unknown) => invoke(cmd, args),
  listen: async (ev: string, cb: (p: unknown) => void) => {
    listeners[ev] = cb
    return () => delete listeners[ev]
  },
}))

const profile = { id: 'p', name: 'P', kind: 'anthropic' as const, baseUrl: '', model: 'm', apiKey: 'secret', effort: null, workspaceId: null, timeoutSecs: 5 }

beforeEach(() => {
  invoke.mockReset()
  vi.stubGlobal('Worker', FakeWorker)
})

describe('in the app', () => {
  it('hosts natively and relays host messages', async () => {
    invoke.mockImplementation(async (cmd: string) => (cmd === 'host_start' ? { port: 7878, token: 'tok', urls: ['http://1.2.3.4:7878/'] } : cmd === 'llm_get_profiles' ? [] : undefined))
    const { hostConnection } = await import('./connection')
    const onMessage = vi.fn()
    const onStatus = vi.fn()
    const { conn, info } = await hostConnection('房', { onMessage, onStatus })
    expect(info.urls[0]).toContain('7878')
    listeners['host-msg']({ type: 'pong', t: 1 })
    expect(onMessage).toHaveBeenCalledWith({ type: 'pong', t: 1 })
    conn.send({ type: 'ping', t: 2 })
    expect(invoke).toHaveBeenCalledWith('host_send', { msg: { type: 'ping', t: 2 } })
    conn.close()
    expect(invoke).toHaveBeenCalledWith('host_stop', undefined)
    expect(listeners['host-msg']).toBeUndefined()
    expect(onStatus).toHaveBeenLastCalledWith('closed')
  })

  it('store.hostLan reports failures', async () => {
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === 'host_start') throw new Error('port busy')
      return []
    })
    const { useSession } = await import('./store')
    await useSession.getState().hostLan('房')
    expect(useSession.getState().mode).toBeNull()
    expect(useSession.getState().toasts.at(-1)?.text).toMatch(/port busy/)
  })

  it('store.hostLan joins as host', async () => {
    invoke.mockImplementation(async (cmd: string) => (cmd === 'host_start' ? { port: 1, token: 'tok', urls: [] } : []))
    const { useSession } = await import('./store')
    await useSession.getState().hostLan('房')
    expect(useSession.getState().mode).toBe('host')
    expect(invoke).toHaveBeenCalledWith('host_send', { msg: expect.objectContaining({ type: 'hello', token: 'tok' }) })
    useSession.getState().leave()
  })

  it('LLM jobs and model lists go through the native side', async () => {
    invoke.mockImplementation(async (cmd: string) =>
      cmd === 'llm_decide'
        ? { action: { type: 'pass' }, summary: '过牌（等一手）' }
        : cmd === 'discover_rooms'
          ? [{ name: 'r', addrs: ['1.1.1.1'], port: 1 }]
          : [],
    )
    const { localConnection, discoverRooms } = await import('./connection')
    localConnection({ onMessage: vi.fn(), onStatus: vi.fn() }, { name: 'r', botDelay: 0, profiles: () => [profile] })
    const w = FakeWorker.last!
    w.emit({ type: 'llm', job: { job: 1, seat: 2, game: 'x', view: {}, kind: { type: 'llm', profile: 'p', fallback: 'easy' } } })
    await vi.waitFor(() =>
      expect(w.posted.at(-1)).toEqual({ type: 'botDone', job: 1, seat: 2, action: { type: 'pass' }, summary: '过牌（等一手）' }),
    )
    expect(await discoverRooms()).toHaveLength(1)
  })

  it('keeps API keys out of web storage and syncs profiles natively', async () => {
    invoke.mockImplementation(async (cmd: string) => (cmd === 'llm_get_profiles' ? [profile] : undefined))
    vi.resetModules()
    const { useSettings } = await import('./settings')
    await vi.waitFor(() => expect(useSettings.getState().profiles).toEqual([profile]))
    useSettings.getState().upsertProfile({ ...profile, name: 'Q' })
    expect(invoke).toHaveBeenCalledWith('llm_set_profiles', { profiles: [{ ...profile, name: 'Q' }] })
    const stored = JSON.parse(localStorage.getItem('playcard.settings.v1')!)
    expect(stored.profiles[0].apiKey).toBe('')
  })
})
