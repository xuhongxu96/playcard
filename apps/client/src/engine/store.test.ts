import { renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { FakeWebSocket } from '../test/fakes'
import { useMySeat, useSession } from './store'
import { listReplays } from './replays'

beforeEach(() => {
  FakeWebSocket.instances = []
  vi.stubGlobal('WebSocket', FakeWebSocket)
  useSession.getState().leave()
})
afterEach(() => vi.unstubAllGlobals())

const ws = () => FakeWebSocket.instances.at(-1)!
const sent = () => ws().sent.map((s: string) => JSON.parse(s))

describe('session store (remote)', () => {
  it('joins with the saved reconnect token, falling back to ?host=', () => {
    history.replaceState(null, '', '/?host=HOSTTOKEN')
    useSession.getState().joinRemote('ws://a/ws')
    ws().open()
    expect(sent()[0]).toMatchObject({ type: 'hello', token: 'HOSTTOKEN' })
    ws().receive({ type: 'welcome', client: 5, token: 'mine', host: false, version: 1 })
    expect(sessionStorage.getItem('playcard.token.ws://a/ws')).toBe('mine')
    expect(useSession.getState().client).toBe(5)
    // Reconnecting reuses the token the host gave us.
    useSession.getState().joinRemote('ws://a/ws')
    ws().open()
    expect(sent()[0]).toMatchObject({ token: 'mine' })
    history.replaceState(null, '', '/')
  })

  it('handles room, game, replay, errors, chat and toasts', () => {
    vi.useFakeTimers()
    useSession.getState().joinRemote('ws://b/ws')
    const room = { name: 'r', game: {}, options: {}, seats: [], started: true, host: 1, clients: [] }
    ws().receive({ type: 'room', room })
    const replay = { game: 'zhengshangyou', options: {}, players: 3, seed: '1', actions: [] }
    ws().receive({ type: 'game', seq: 1, game: 'zhengshangyou', seat: 2, view: {}, events: [], toAct: [], outcome: null, actor: null, replay })
    expect(useSession.getState().update?.seq).toBe(1)
    expect(listReplays()).toHaveLength(1)
    // The same replay is not saved twice.
    ws().receive({ type: 'game', seq: 2, game: 'zhengshangyou', seat: 2, view: {}, events: [], toAct: [], outcome: null, actor: null, replay })
    expect(listReplays()).toHaveLength(1)
    expect(renderHook(() => useMySeat()).result.current).toBe(2)

    ws().receive({ type: 'error', code: 'seatEmpty', message: 'x', args: ['3'] })
    expect(useSession.getState().toasts.at(-1)?.text).toBe('座位 3 还没有玩家（可设为 AI）')
    ws().receive({ type: 'error', code: 'brandNew', message: '后备消息', args: [] })
    expect(useSession.getState().toasts.at(-1)?.text).toBe('后备消息')
    for (let i = 0; i < 60; i++) ws().receive({ type: 'chat', from: 'a', text: `${i}` })
    expect(useSession.getState().chat).toHaveLength(51)
    ws().receive({ type: 'pong', t: 1 })
    // A room update for a finished match clears the table.
    ws().receive({ type: 'room', room: { ...room, started: false } })
    expect(useSession.getState().update).toBeNull()

    useSession.getState().toast('info', 'info')
    vi.advanceTimersByTime(4000)
    expect(useSession.getState().toasts).toEqual([])

    useSession.getState().send({ type: 'ping', t: 1 })
    useSession.getState().act({ type: 'pass' })
    ws().open()
    expect(sent().slice(-2)).toEqual([
      { type: 'ping', t: 1 },
      { type: 'action', action: { type: 'pass' } },
    ])
  })

  it('warns once per seat when an LLM falls back to the local AI', () => {
    vi.useFakeTimers()
    useSession.getState().joinRemote('ws://n/ws')
    const room = { name: 'r', game: {}, options: {}, seats: [], started: true, host: 1, clients: [] }
    ws().receive({ type: 'room', room })
    const notice = { type: 'notice', code: 'llmFallback', message: 'x', args: ['3', 'HTTP 503'] }
    ws().receive(notice)
    expect(useSession.getState().toasts.at(-1)).toMatchObject({
      kind: 'warning',
      text: '座位 3 的大模型调用失败，已改用本地 AI 出牌：HTTP 503',
    })
    ws().receive(notice)
    expect(useSession.getState().toasts.filter((t) => t.kind === 'warning')).toHaveLength(1)
    // A new match starts with a clean slate and warns again.
    ws().receive({ type: 'room', room: { ...room, started: false } })
    ws().receive({ type: 'room', room })
    ws().receive(notice)
    expect(useSession.getState().toasts.filter((t) => t.kind === 'warning')).toHaveLength(2)
    vi.useRealTimers()
  })

  it('starts a new coach session for each match', () => {
    useSession.getState().joinRemote('ws://s/ws')
    const room = { name: 'r', game: {}, options: {}, seats: [], started: true, host: 1, clients: [] }
    ws().receive({ type: 'room', room })
    const first = useSession.getState().matchSession
    expect(first).toBeTruthy()
    ws().receive({ type: 'room', room })
    expect(useSession.getState().matchSession).toBe(first)
    ws().receive({ type: 'room', room: { ...room, started: false } })
    expect(useSession.getState().matchSession).toBe('')
    ws().receive({ type: 'room', room })
    const second = useSession.getState().matchSession
    expect(second).toBeTruthy()
    expect(second).not.toBe(first)
  })

  it('works when session storage is unavailable', () => {
    const get = vi.spyOn(sessionStorage, 'getItem').mockImplementation(() => {
      throw new Error('blocked')
    })
    const set = vi.spyOn(sessionStorage, 'setItem').mockImplementation(() => {
      throw new Error('blocked')
    })
    useSession.getState().joinRemote('ws://c/ws')
    ws().open()
    ws().receive({ type: 'welcome', client: 1, token: 't', host: true, version: 1 })
    expect(useSession.getState().isHost).toBe(true)
    get.mockRestore()
    set.mockRestore()
  })
})
