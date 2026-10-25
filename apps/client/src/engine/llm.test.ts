import { describe, expect, it, vi } from 'vitest'
import type { LlmProfile } from '../generated/LlmProfile'
import type { Connection } from './connection'
import { handleLlmResponse, remoteLlmExplain, remoteLlmListModels } from './llm'

const profile: LlmProfile = {
  id: 'p',
  name: 'Test',
  kind: 'openAiCompatible',
  baseUrl: 'http://localhost:1/v1',
  model: 'm',
  apiKey: 'k',
  effort: null,
  workspaceId: null,
  timeoutSecs: 5,
}

function fakeConn() {
  const send = vi.fn()
  return { conn: { mode: 'remote', send, close: vi.fn() } as unknown as Connection, send }
}

describe('remote LLM proxy', () => {
  it('sends an explain request and resolves the host reply', async () => {
    const { conn, send } = fakeConn()
    const answer = remoteLlmExplain(conn, profile, 'guandan', { hand: [] }, 2, '怎么打？')
    const request = send.mock.calls[0][0] as { type: string; id: number }
    expect(request.type).toBe('llmExplain')
    expect(handleLlmResponse({ type: 'llmExplain', id: request.id, text: '出对子。', error: null })).toBe(true)
    await expect(answer).resolves.toBe('出对子。')
  })

  it('resolves model lists and rejects host errors', async () => {
    const { conn, send } = fakeConn()
    const models = remoteLlmListModels(conn, profile)
    const request = send.mock.calls[0][0] as { type: string; id: number }
    expect(request.type).toBe('llmListModels')
    handleLlmResponse({ type: 'llmListModels', id: request.id, models: ['a', 'b'], error: null })
    await expect(models).resolves.toEqual(['a', 'b'])

    const failed = remoteLlmExplain(conn, profile, 'guandan', {}, 0, '?')
    const failedRequest = send.mock.calls[1][0] as { type: string; id: number }
    handleLlmResponse({ type: 'llmExplain', id: failedRequest.id, text: null, error: 'provider rejected' })
    await expect(failed).rejects.toThrow('provider rejected')
  })

  it('ignores unrelated messages', () => {
    expect(handleLlmResponse({ type: 'pong', t: 1 })).toBe(false)
  })
})
