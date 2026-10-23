// The room worker, run in-process: messages in, server messages / LLM jobs out.
import { beforeAll, describe, expect, it, vi } from 'vitest'

const out: Array<{ type: string; msg?: { type: string }; job?: { job: number; seat: number } }> = []
let onmessage: (e: { data: unknown }) => Promise<void>

beforeAll(async () => {
  vi.stubGlobal('postMessage', (m: (typeof out)[number]) => out.push(m))
  await import('./worker')
  onmessage = (self as unknown as { onmessage: typeof onmessage }).onmessage
})

const send = (data: unknown) => onmessage({ data })
const types = () => out.map((o) => o.msg?.type ?? o.type)

describe('room worker', () => {
  it('queues messages sent before WASM is ready, then runs a game with bots', async () => {
    const init = send({ type: 'init', name: 't', token: 'host', botDelay: 0 })
    // Sent immediately — must not be lost while loading.
    const hello = send({ type: 'msg', msg: { type: 'hello', name: 'me', token: 'host', version: 1, avatar: '' } })
    await init
    await hello
    expect(types()).toContain('ready')
    expect(types()).toContain('welcome')

    await send({ type: 'speed', botDelay: 0 })
    await send({ type: 'msg', msg: { type: 'configure', game: 'zhengshangyou', options: { rounds: 1 }, players: 3 } })
    // One LLM seat: its job goes to the main thread.
    await send({ type: 'msg', msg: { type: 'setSeat', seat: 1, kind: { type: 'llm', profile: 'x', fallback: 'easy' } } })
    await send({ type: 'msg', msg: { type: 'setSeat', seat: 0, kind: { type: 'bot', level: 'easy' } } })
    await send({ type: 'msg', msg: { type: 'start' } })

    // Answer LLM jobs with a pass-or-first-hint until the match ends.
    const wasm = await import('../wasm/pkg/pc_wasm.js')
    const done = () => out.some((o) => o.type === 'server' && (o.msg as { outcome?: unknown }).outcome)
    for (let i = 0; i < 2000 && !done(); i++) {
      const llm = out.findIndex((o) => o.type === 'llm')
      if (llm >= 0) {
        const job = out.splice(llm, 1)[0].job!
        const action = JSON.parse(wasm.run_bot(JSON.stringify({ ...job, kind: { type: 'bot', level: 'easy' } })))
        await send({ type: 'botDone', job: job.job, seat: job.seat, action })
      }
      await new Promise((r) => setTimeout(r, 1))
    }
    expect(done()).toBe(true)
  })
})
