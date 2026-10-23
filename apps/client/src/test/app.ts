// Render the whole app against the real Rust room (WASM, in-process).
import { vi } from 'vitest'
import { inProcessRoom } from './harness'
import type { ServerMsg } from '../generated/ServerMsg'
import type { ConnStatus } from '../engine/connection'

vi.mock('../engine/connection', async (orig) => {
  const actual = await orig<typeof import('../engine/connection')>()
  return {
    ...actual,
    localConnection: (h: { onMessage: (m: ServerMsg) => void; onStatus: (s: ConnStatus) => void }) => {
      const room = inProcessRoom(h.onMessage, actual.LOCAL_HOST_TOKEN, 1)
      h.onStatus('open')
      return {
        mode: 'local',
        send: room.send,
        close: () => {
          room.close()
          h.onStatus('closed')
        },
        setBotDelay: () => {},
      }
    },
  }
})
