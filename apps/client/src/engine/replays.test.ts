import { describe, expect, it, vi } from 'vitest'
import { listReplays, saveReplay } from './replays'
import * as replays from './replays'
import type { RoomInfo } from '../generated/RoomInfo'
import { useSettings } from './settings'

const data = { game: 'zhengshangyou', options: {}, players: 3, seed: '1', actions: [] }
const room = {
  seats: [
    { kind: { type: 'bot', level: 'hard' }, occupant: null, name: '', connected: true },
    { kind: { type: 'llm', profile: 'claude', fallback: 'hard' }, occupant: null, name: '', connected: true },
    { kind: { type: 'human' }, occupant: 7, name: 'x', connected: true },
  ],
  clients: [{ id: 7, name: '小红', connected: true, avatar: '' }],
} as unknown as RoomInfo

describe('replays', () => {
  it('saves newest first, keeps a bounded list, names seats', () => {
    useSettings.getState().set({ lang: 'zh' })
    for (let i = 0; i < 15; i++) saveReplay({ ...data, seed: String(i) }, 2, room)
    const list = listReplays()
    expect(list).toHaveLength(12)
    expect(list[0].data.seed).toBe('14')
    expect(list[0].names).toEqual(['AI·困难', '大模型·claude', '小红'])
    expect(replays.latest?.data.seed).toBe('14')
  })

  it('handles missing room and broken storage', () => {
    saveReplay(data, null, null)
    expect(listReplays()[0].names).toEqual([])
    localStorage.setItem('playcard.replays.v1', 'oops')
    expect(listReplays()).toEqual([])
    const spy = vi.spyOn(localStorage, 'setItem').mockImplementation(() => {
      throw new Error('full')
    })
    expect(() => saveReplay(data, 0, null)).not.toThrow()
    expect(replays.latest?.seat).toBe(0)
    spy.mockRestore()
  })
})
