import { describe, expect, it, vi } from 'vitest'
import { createReplayer, defaultOptions, llmPresets, query } from './wasm'

describe('wasm bridge', () => {
  it('query returns null on a bad request', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    expect(query('nope', {}, { type: 'hints' })).toBeNull()
    expect(warn).toHaveBeenCalled()
    warn.mockRestore()
  })

  it('exposes presets and default options', () => {
    expect(llmPresets().map((p) => p.id)).toContain('deepseek')
    expect(defaultOptions('guandan')).toMatchObject({ startLevel: 2 })
  })

  it('replays the first action of a native desktop Holdem recording in WASM', () => {
    // Captured from the seed/options shape of the desktop replay that exposed
    // native usize sampling diverging from wasm32 usize sampling.
    const replay = createReplayer({
      game: 'texas-holdem',
      options: {
        mode: 'cash',
        startingStack: 2000,
        smallBlind: 10,
        bigBlind: 20,
        ante: 0,
        maxHands: 100,
        blindUpEvery: 10,
      },
      players: 2,
      seed: '4374154932385574342',
      actions: [{ seat: 0, action: { type: 'call' } }],
    })
    try {
      expect(replay.dropped).toBe(0)
      expect(replay.len).toBe(1)
      expect(replay.frame(0, 0).next).toEqual({ seat: 0, action: { type: 'call' } })
    } finally {
      replay.free()
    }
  })

  // The LLM calls (llmDecide / llmExplain / llmListModels) go through reqwest's
  // fetch backend, which needs a real browser: covered by e2e/llm.spec.ts.
})
