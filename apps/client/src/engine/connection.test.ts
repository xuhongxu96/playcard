import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { FakeWebSocket, FakeWorker } from '../test/fakes'
import { discoverRooms, localConnection, servedByHost, wsConnection } from './connection'
import * as wasm from './wasm'

const handlers = () => ({ onMessage: vi.fn(), onStatus: vi.fn() })

beforeEach(() => {
  FakeWebSocket.instances = []
  vi.stubGlobal('WebSocket', FakeWebSocket)
  vi.stubGlobal('Worker', FakeWorker)
})
afterEach(() => vi.unstubAllGlobals())

describe('wsConnection', () => {
  it('sends hello on open, queues while closed, delivers messages', () => {
    const h = handlers()
    const conn = wsConnection('ws://h/ws', h, () => ({ type: 'hello', name: 'a', token: null, version: 1, avatar: '' }))
    expect(h.onStatus).toHaveBeenLastCalledWith('connecting')
    conn.send({ type: 'ping', t: 1 })
    const ws = FakeWebSocket.instances[0]
    ws.open()
    expect(ws.sent.map((s) => JSON.parse(s).type)).toEqual(['hello', 'ping'])
    expect(h.onStatus).toHaveBeenLastCalledWith('open')
    conn.send({ type: 'chat', text: 'hi' })
    expect(JSON.parse(ws.sent[2]).type).toBe('chat')
    ws.receive({ type: 'pong', t: 1 })
    expect(h.onMessage).toHaveBeenCalledWith({ type: 'pong', t: 1 })
    conn.close()
    expect(h.onStatus).toHaveBeenLastCalledWith('closed')
    ws.drop() // closing on purpose does not reconnect
    expect(FakeWebSocket.instances).toHaveLength(1)
  })

  it('reconnects with backoff, then gives up', () => {
    vi.useFakeTimers()
    const h = handlers()
    wsConnection('ws://h/ws', h, () => ({ type: 'hello', name: 'a', token: 't', version: 1, avatar: '' }))
    for (let i = 0; i < 12; i++) {
      FakeWebSocket.instances.at(-1)!.drop()
      expect(h.onStatus).toHaveBeenLastCalledWith('reconnecting')
      vi.advanceTimersByTime(10_000)
    }
    expect(FakeWebSocket.instances).toHaveLength(13)
    FakeWebSocket.instances.at(-1)!.drop()
    expect(h.onStatus).toHaveBeenLastCalledWith('closed')
    // A successful reopen resets the backoff.
    const h2 = handlers()
    wsConnection('ws://h/ws', h2, () => ({ type: 'hello', name: 'a', token: null, version: 1, avatar: '' }))
    FakeWebSocket.instances.at(-1)!.drop()
    vi.advanceTimersByTime(10_000)
    FakeWebSocket.instances.at(-1)!.open()
    expect(h2.onStatus).toHaveBeenLastCalledWith('open')
  })
})

describe('localConnection', () => {
  it('drives a worker and relays LLM jobs, falling back to the local bot', async () => {
    const h = handlers()
    const conn = localConnection(h, { name: 'r', botDelay: 10, profiles: () => [] })
    const w = FakeWorker.last!
    expect(w.posted[0]).toMatchObject({ type: 'init', name: 'r', botDelay: 10 })
    w.emit({ type: 'ready' })
    expect(h.onStatus).toHaveBeenLastCalledWith('open')
    w.emit({ type: 'server', msg: { type: 'pong', t: 2 } })
    expect(h.onMessage).toHaveBeenCalledWith({ type: 'pong', t: 2 })
    conn.send({ type: 'ping', t: 3 })
    conn.setBotDelay(99)
    expect(w.posted.slice(1)).toEqual([{ type: 'msg', msg: { type: 'ping', t: 3 } }, { type: 'speed', botDelay: 99 }])

    // An LLM seat whose profile is missing is played by the local bot instead.
    const view = JSON.parse(wasm_session_view())
    w.emit({ type: 'llm', job: { job: 5, seat: view.seat, game: 'zhengshangyou', view: view.view, kind: { type: 'llm', profile: 'none', fallback: 'easy' } } })
    await vi.waitFor(() => expect(w.posted.at(-1)).toMatchObject({ type: 'botDone', job: 5, seat: view.seat }))
    expect(h.onMessage).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'notice', code: 'llmFallback', args: [String(view.seat + 1), expect.stringContaining('未找到大模型配置')] }),
    )
    conn.close()
    expect(w.terminated).toBe(true)
  })

  it('uses the language model when configured', async () => {
    const spy = vi.spyOn(wasm, 'llmDecide').mockResolvedValue({ action: { type: 'pass' }, summary: '过牌（等一手）' })
    const profile = { id: 'p', name: 'P', kind: 'anthropic' as const, baseUrl: '', model: 'm', apiKey: 'k', effort: null, workspaceId: null, timeoutSecs: 5 }
    localConnection(handlers(), { name: 'r', botDelay: 0, profiles: () => [profile] })
    const w = FakeWorker.last!
    w.emit({ type: 'llm', job: { job: 9, seat: 1, game: 'zhengshangyou', view: {}, kind: { type: 'llm', profile: 'p', fallback: 'easy' } } })
    await vi.waitFor(() =>
      expect(w.posted.at(-1)).toEqual({ type: 'botDone', job: 9, seat: 1, action: { type: 'pass' }, summary: '过牌（等一手）' }),
    )
    spy.mockRestore()
  })
})

/** A real (WASM) game view to hand to the fallback bot. */
function wasm_session_view(): string {
  const r = wasm.createReplayer({ game: 'zhengshangyou', options: null, players: 3, seed: '7', actions: [] })
  const f = r.frame(0, null)
  const seat = f.toAct[0]
  const mine = r.frame(0, seat)
  r.free()
  return JSON.stringify({ seat, view: mine.view })
}

describe('discovery helpers', () => {
  it('servedByHost recognises a PlayCard host', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: true, json: async () => ({ playcard: 1, room: '房' }) }))
    expect(await servedByHost()).toEqual({ room: '房' })
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: true, json: async () => ({ other: 1 }) }))
    expect(await servedByHost()).toBeNull()
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: false }))
    expect(await servedByHost()).toBeNull()
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new Error('offline')))
    expect(await servedByHost()).toBeNull()
  })

  it('discoverRooms is empty outside the app', async () => {
    expect(await discoverRooms()).toEqual([])
  })
})
