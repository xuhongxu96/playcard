/// <reference lib="webworker" />
// Runs the authoritative room (Rust, via WASM) off the main thread for
// single-player games. Local bots run here; language-model jobs are handed to
// the main thread (which may route them through the native app to avoid CORS).
import init, { LocalRoom, run_bot } from '../wasm/pkg/pc_wasm.js'

const ME = 1
let room: LocalRoom | null = null
let botDelay = 650
const queue: Array<() => void> = []
let busy = false

// `pause_ms` asks for a wait so clients can finish an animation (掼蛋 进贡/还贡).
type Job = { job: number; seat: number; kind: { type: string }; pause_ms?: number }
type Out = { type: 'send'; client: number; msg: unknown } | { type: 'bot'; job: Job }

function handle(json: string) {
  for (const o of JSON.parse(json) as Out[]) {
    if (o.type === 'send') postMessage({ type: 'server', msg: o.msg })
    else schedule(o.job)
  }
}

function schedule(job: Job) {
  if (job.kind.type === 'llm') {
    postMessage({ type: 'llm', job })
    return
  }
  setTimeout(() => {
    queue.push(() => {
      if (!room) return
      const action = run_bot(JSON.stringify(job))
      handle(room.bot_done(job.job, job.seat, action, undefined))
    })
    pump()
  }, botDelay + (job.pause_ms ?? 0))
}

function pump() {
  if (busy) return
  busy = true
  while (queue.length) queue.shift()!()
  busy = false
}

let ready: Promise<void> | null = null

self.onmessage = async (e: MessageEvent) => {
  const m = e.data
  if (m.type === 'init') {
    botDelay = m.botDelay ?? 650
    ready = init().then(() => {
      room = new LocalRoom(m.name, m.token, Math.floor(Math.random() * 2 ** 52))
      handle(room.connect(ME))
      postMessage({ type: 'ready' })
    })
    return
  }
  // Messages may arrive while the WASM module is still loading.
  await ready
  switch (m.type) {
    case 'msg':
      queue.push(() => room && handle(room.message(ME, JSON.stringify(m.msg))))
      pump()
      break
    case 'botDone':
      queue.push(() => room && handle(room.bot_done(m.job, m.seat, JSON.stringify(m.action), m.summary)))
      pump()
      break
    case 'speed':
      botDelay = m.botDelay
      break
  }
}
