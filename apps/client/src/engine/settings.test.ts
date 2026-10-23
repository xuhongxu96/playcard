import { describe, expect, it, vi } from 'vitest'
import { botDelayMs, displayName, useSettings } from './settings'

const profile = { id: 'p', name: 'P', kind: 'anthropic' as const, baseUrl: 'u', model: 'm', apiKey: 'k', effort: null, workspaceId: null, timeoutSecs: 30 }

describe('settings', () => {
  it('persists changes and manages profiles', () => {
    const s = useSettings.getState()
    s.set({ name: '小明', theme: 'midnight' })
    expect(JSON.parse(localStorage.getItem('playcard.settings.v1')!).theme).toBe('midnight')
    s.upsertProfile(profile)
    s.upsertProfile({ ...profile, name: 'Q' })
    expect(useSettings.getState().profiles).toHaveLength(1)
    expect(useSettings.getState().profiles[0].name).toBe('Q')
    useSettings.getState().removeProfile('p')
    expect(useSettings.getState().profiles).toHaveLength(0)
  })

  it('display name defaults per language', () => {
    useSettings.getState().set({ name: '  ', lang: 'en' })
    expect(displayName()).toBe('Player')
    useSettings.getState().set({ lang: 'zh' })
    expect(displayName()).toBe('玩家')
    useSettings.getState().set({ name: 'Ann' })
    expect(displayName()).toBe('Ann')
  })

  it('bot delays', () => {
    expect([botDelayMs('fast'), botDelayMs('normal'), botDelayMs('slow')]).toEqual([250, 650, 1200])
  })

  it('survives unavailable storage', () => {
    const spy = vi.spyOn(localStorage, 'setItem').mockImplementation(() => {
      throw new Error('quota')
    })
    expect(() => useSettings.getState().set({ sound: false })).not.toThrow()
    spy.mockRestore()
  })

  it('loads saved settings on startup and tolerates corrupt data', async () => {
    localStorage.setItem('playcard.settings.v1', JSON.stringify({ theme: 'light', fourColor: true }))
    vi.resetModules()
    const fresh = await import('./settings')
    expect(fresh.useSettings.getState().theme).toBe('light')
    expect(fresh.useSettings.getState().fourColor).toBe(true)
    localStorage.setItem('playcard.settings.v1', '{not json')
    vi.resetModules()
    const again = await import('./settings')
    expect(again.useSettings.getState().theme).toBe('felt')
  })
})
