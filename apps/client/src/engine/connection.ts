// Transports to a room. All of them carry the same protocol messages; none of
// them contain game logic.
//
// - local:  a Web Worker running the Rust room compiled to WASM (single player)
// - remote: a WebSocket to a LAN host
// - host:   this device hosts natively (Tauri); we talk to the room in-process

import type { ClientMsg } from '../generated/ClientMsg'
import type { ServerMsg } from '../generated/ServerMsg'
import type { LlmProfile } from '../generated/LlmProfile'
import { invoke, isTauri, listen } from './platform'
import { llmDecide, runBot, wasmReady, type LlmDecision } from './wasm'
import { llmFallbackNotice } from './llm'

export type ConnStatus = 'connecting' | 'open' | 'reconnecting' | 'closed'
export type Mode = 'local' | 'remote' | 'host'

export interface Connection {
  mode: Mode
  send(msg: ClientMsg): void
  close(): void
}

export interface Handlers {
  onMessage: (m: ServerMsg) => void
  onStatus: (s: ConnStatus) => void
}

export const LOCAL_HOST_TOKEN = 'local-host'

interface LlmJob {
  job: number
  seat: number
  kind: { type: 'llm'; profile: string; fallback: string }
  [k: string]: unknown
}

/** Decide an LLM seat's move; falls back to the local bot on any failure. */
async function decideLlm(job: LlmJob, profiles: LlmProfile[], onFallback: (error: unknown) => void): Promise<LlmDecision> {
  const profile = profiles.find((p) => p.id === job.kind.profile)
  try {
    if (!profile) throw new Error(`未找到大模型配置 ${job.kind.profile}`)
    if (isTauri) return await invoke<LlmDecision>('llm_decide', { profile, job })
    return await llmDecide(profile, job)
  } catch (e) {
    console.warn('LLM failed, using local bot:', e)
    onFallback(e)
    await wasmReady()
    return { action: runBot({ ...job, kind: { type: 'bot', level: job.kind.fallback } }), summary: null }
  }
}

export function localConnection(
  h: Handlers,
  opts: { name: string; botDelay: number; profiles: () => LlmProfile[] },
): Connection & { setBotDelay(ms: number): void } {
  const worker = new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' })
  h.onStatus('connecting')
  worker.onmessage = (e: MessageEvent) => {
    const m = e.data
    if (m.type === 'ready') h.onStatus('open')
    else if (m.type === 'server') h.onMessage(m.msg as ServerMsg)
    else if (m.type === 'llm') {
      void decideLlm(m.job, opts.profiles(), (e) => h.onMessage(llmFallbackNotice(m.job.seat, e))).then((decision) =>
        worker.postMessage({ type: 'botDone', job: m.job.job, seat: m.job.seat, action: decision.action, summary: decision.summary }),
      )
    }
  }
  worker.postMessage({ type: 'init', name: opts.name, token: LOCAL_HOST_TOKEN, botDelay: opts.botDelay })
  return {
    mode: 'local',
    send: (msg) => worker.postMessage({ type: 'msg', msg }),
    close: () => {
      worker.terminate()
      h.onStatus('closed')
    },
    setBotDelay: (ms) => worker.postMessage({ type: 'speed', botDelay: ms }),
  }
}

/** WebSocket to a host; reconnects with backoff and re-sends `hello()` on each open. */
export function wsConnection(url: string, h: Handlers, hello: () => ClientMsg): Connection {
  let ws: WebSocket | null = null
  let closed = false
  let attempt = 0
  let timer: ReturnType<typeof setTimeout> | undefined
  const pending: string[] = []

  const open = () => {
    h.onStatus(attempt === 0 ? 'connecting' : 'reconnecting')
    ws = new WebSocket(url)
    ws.onopen = () => {
      attempt = 0
      ws!.send(JSON.stringify(hello()))
      while (pending.length) ws!.send(pending.shift()!)
      h.onStatus('open')
    }
    ws.onmessage = (e) => h.onMessage(JSON.parse(e.data))
    ws.onclose = () => {
      if (closed) return
      attempt += 1
      if (attempt > 12) {
        h.onStatus('closed')
        return
      }
      h.onStatus('reconnecting')
      timer = setTimeout(open, Math.min(8000, 400 * 2 ** attempt))
    }
  }
  open()
  return {
    mode: 'remote',
    send: (msg) => {
      const text = JSON.stringify(msg)
      if (ws?.readyState === WebSocket.OPEN) ws.send(text)
      else pending.push(text)
    },
    close: () => {
      closed = true
      clearTimeout(timer)
      ws?.close()
      h.onStatus('closed')
    },
  }
}

export interface HostInfo {
  port: number
  token: string
  urls: string[]
}

/** Host a LAN room natively and join it in-process. */
export async function hostConnection(roomName: string, h: Handlers): Promise<{ conn: Connection; info: HostInfo }> {
  h.onStatus('connecting')
  const unlisten = await listen<ServerMsg>('host-msg', h.onMessage)
  const info = await invoke<HostInfo>('host_start', { name: roomName })
  h.onStatus('open')
  return {
    info,
    conn: {
      mode: 'host',
      send: (msg) => void invoke('host_send', { msg }).catch((e) => console.warn(e)),
      close: () => {
        unlisten()
        void invoke('host_stop').catch(() => {})
        h.onStatus('closed')
      },
    },
  }
}

export interface Discovered {
  name: string
  addrs: string[]
  port: number
}

export async function discoverRooms(): Promise<Discovered[]> {
  if (!isTauri) return []
  return invoke<Discovered[]>('discover_rooms')
}

/** If this page was served by a LAN host, its room info. */
export async function servedByHost(): Promise<{ room: string } | null> {
  // A LAN host serves the web client over plain HTTP. Skip the probe on HTTPS
  // (for example the GitHub Pages build): /api/info is not there, and a ws://
  // room would be blocked as mixed content anyway.
  if (isTauri || location.protocol === 'file:' || location.protocol === 'https:') return null
  try {
    const r = await fetch('/api/info', { cache: 'no-store' })
    if (!r.ok) return null
    const j = await r.json()
    return typeof j.playcard === 'number' ? { room: j.room } : null
  } catch {
    return null
  }
}
