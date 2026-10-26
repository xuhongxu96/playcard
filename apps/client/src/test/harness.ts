// In-process stand-in for the Web Worker: runs the Rust room (WASM) in the
// test, executes bot jobs right away, and delivers messages synchronously-ish.
import { LocalRoom, run_bot } from '../wasm/pkg/pc_wasm.js'
import type { ServerMsg } from '../generated/ServerMsg'
import type { ClientMsg } from '../generated/ClientMsg'

const ME = 1

export function inProcessRoom(onMessage: (m: ServerMsg) => void, token: string, botDelay = 0) {
  const room = new LocalRoom('test', token, 42)
  let closed = false
  const handle = (json: string) => {
    for (const o of JSON.parse(json) as Array<{ type: string; msg?: ServerMsg; job?: { job: number; seat: number; kind: { type: string } } }>) {
      if (o.type === 'send') onMessage(o.msg!)
      else {
        const job = o.job!
        setTimeout(() => {
          if (closed) return
          const action = run_bot(JSON.stringify(job))
          handle(room.bot_done(job.job, job.seat, action, undefined))
        }, botDelay)
      }
    }
  }
  handle(room.connect(ME))
  return {
    send: (msg: ClientMsg) => {
      if (!closed) handle(room.message(ME, JSON.stringify(msg)))
    },
    close: () => {
      closed = true
    },
  }
}

/** Wait until `pred` holds, flushing timers/microtasks. */
export async function until(pred: () => boolean, ms = 30_000) {
  const end = Date.now() + ms
  while (!pred()) {
    if (Date.now() > end) throw new Error('timed out waiting for condition')
    await new Promise((r) => setTimeout(r, 5))
  }
}
