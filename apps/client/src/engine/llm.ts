// LLM requests proxied through a LAN host. Browsers cannot call most LLM
// providers directly because of CORS, so when connected to a host we let the
// host make the HTTP request and return the result over the existing socket.
import type { ClientMsg } from '../generated/ClientMsg'
import type { ServerMsg } from '../generated/ServerMsg'
import type { LlmProfile } from '../generated/LlmProfile'
import type { LlmTurn } from '../generated/LlmTurn'
import type { Connection } from './connection'

type Result = string | string[]
type Pending = {
  resolve: (value: Result) => void
  reject: (error: Error) => void
  timer: ReturnType<typeof setTimeout>
}

const pending = new Map<number, Pending>()
let nextId = 1

function request<T>(conn: Connection, make: (id: number) => ClientMsg, timeoutSecs: number): Promise<T> {
  const id = nextId++
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => {
      pending.delete(id)
      reject(new Error('LLM request timed out'))
    }, Math.max(5, timeoutSecs) * 1000)
    pending.set(id, { resolve: (value) => resolve(value as T), reject, timer })
    conn.send(make(id))
  })
}

export function remoteLlmExplain(
  conn: Connection,
  profile: LlmProfile,
  game: string,
  view: unknown,
  seat: number,
  question: string,
  history: LlmTurn[],
  session: string | null,
): Promise<string> {
  return request(
    conn,
    (id) => ({ type: 'llmExplain', id, profile, game, view: view as never, seat, question, history, session }),
    profile.timeoutSecs,
  )
}

export function remoteLlmListModels(conn: Connection, profile: LlmProfile): Promise<string[]> {
  return request(conn, (id) => ({ type: 'llmListModels', id, profile }), profile.timeoutSecs)
}

/** Resolve a host proxy reply. Returns true when the message was consumed. */
export function handleLlmResponse(m: ServerMsg): boolean {
  if (m.type !== 'llmExplain' && m.type !== 'llmListModels') return false
  const item = pending.get(m.id)
  if (!item) return true
  pending.delete(m.id)
  clearTimeout(item.timer)
  if (m.error) item.reject(new Error(m.error))
  else item.resolve(m.type === 'llmExplain' ? m.text ?? '' : m.models)
  return true
}

/** A notice for the table when an LLM seat is played by a local bot instead. */
export function llmFallbackNotice(seat: number, error: unknown): ServerMsg {
  const reason = String(error).slice(0, 160)
  return {
    type: 'notice',
    code: 'llmFallback',
    message: `座位 ${seat + 1} 的大模型调用失败，已改用本地 AI 出牌：${reason}`,
    args: [String(seat + 1), reason],
  }
}
