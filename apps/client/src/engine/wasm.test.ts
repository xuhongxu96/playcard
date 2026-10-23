import { describe, expect, it, vi } from 'vitest'
import { defaultOptions, llmPresets, query } from './wasm'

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

  // The LLM calls (llmDecide / llmExplain / llmListModels) go through reqwest's
  // fetch backend, which needs a real browser: covered by e2e/llm.spec.ts.
})
