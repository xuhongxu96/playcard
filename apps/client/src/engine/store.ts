// Session state: the active connection and the latest room / game messages.
import { create } from 'zustand'
import type { ClientMsg } from '../generated/ClientMsg'
import type { GameUpdate } from '../generated/GameUpdate'
import type { RoomInfo } from '../generated/RoomInfo'
import type { ServerMsg } from '../generated/ServerMsg'
import {
  hostConnection,
  localConnection,
  LOCAL_HOST_TOKEN,
  wsConnection,
  type ConnStatus,
  type Connection,
  type HostInfo,
  type Mode,
} from './connection'
import { botDelayMs, displayName, useSettings } from './settings'
import { t } from './i18n'
import { saveReplay } from './replays'
import { recordMatch } from './stats'
import { handleLlmResponse } from './llm'

export interface Toast {
  id: number
  text: string
  kind: 'error' | 'info'
}

export interface ChatLine {
  from: string
  seat: number | null
  text: string
  at: number
}

/** Chat messages starting with this are emotes shown at the sender's seat. */
export const EMOTE_PREFIX = 'emote:'

interface Session {
  mode: Mode | null
  status: ConnStatus | 'idle'
  conn: Connection | null
  client: number | null
  isHost: boolean
  room: RoomInfo | null
  update: GameUpdate | null
  hostInfo: HostInfo | null
  toasts: Toast[]
  chat: ChatLine[]

  startLocal: () => void
  joinRemote: (wsUrl: string) => void
  hostLan: (roomName: string) => Promise<void>
  leave: () => void
  send: (msg: ClientMsg) => void
  act: (action: unknown) => void
  emote: (e: string) => void
  toast: (text: string, kind?: Toast['kind']) => void
}

const PROTOCOL_VERSION = 1

// Room error codes → message templates (translated via i18n).
const ERRORS: Record<string, string> = {
  notHost: '只有房主可以这样做',
  helloFirst: '连接尚未就绪',
  noSuchSeat: '没有这个座位',
  notHumanSeat: '该座位不是玩家座位',
  seatTaken: '座位已被占用',
  matchInProgress: '对局进行中',
  unknownGame: '未知游戏',
  playerCount: '该游戏需要 {a1}–{a2} 人',
  seatEmpty: '座位 {a0} 还没有玩家（可设为 AI）',
  notSeated: '你还没有入座',
  notStarted: '对局未开始',
  versionMismatch: '版本不兼容（主机 {a0}，本机 {a1}），请更新 App',
  rule: '操作无效：{a0}',
}
let toastId = 0
let unsubSpeed: (() => void) | undefined

function tokenKey(url: string) {
  return `playcard.token.${url}`
}

function readToken(url: string): string | null {
  try {
    return sessionStorage.getItem(tokenKey(url))
  } catch {
    return null
  }
}

export const useSession = create<Session>((set, get) => {
  const onMessage = (tokenUrl: string | null) => (m: ServerMsg) => {
    switch (m.type) {
      case 'welcome':
        set({ client: Number(m.client), isHost: m.host })
        if (tokenUrl) {
          try {
            sessionStorage.setItem(tokenKey(tokenUrl), m.token)
          } catch {
            /* ignore */
          }
        }
        break
      case 'room':
        set((s) => ({ room: m.room, update: m.room.started ? s.update : null }))
        break
      case 'game': {
        const { type: _t, ...u } = m
        const update = u as GameUpdate
        if (update.replay && !get().update?.replay) {
          const id = saveReplay(update.replay, update.seat, get().room)
          recordMatch(id, update, get().room)
        }
        set({ update })
        break
      }
      case 'error': {
        const tpl = ERRORS[m.code]
        const vars = Object.fromEntries(m.args.map((a, i) => [`a${i}`, a]))
        get().toast(tpl ? t(tpl, vars) : m.message)
        break
      }
      case 'chat':
        set((s) => ({ chat: [...s.chat.slice(-50), { from: m.from, seat: m.seat, text: m.text, at: Date.now() }] }))
        break
      case 'llmExplain':
      case 'llmListModels':
        handleLlmResponse(m)
        break
      default:
        break
    }
  }
  const onStatus = (status: ConnStatus) => set({ status })
  const reset = { client: null, isHost: false, room: null, update: null, hostInfo: null, chat: [] }

  return {
    mode: null,
    status: 'idle',
    conn: null,
    toasts: [],
    ...reset,

    startLocal: () => {
      get().conn?.close()
      const s = useSettings.getState()
      const conn = localConnection(
        { onMessage: onMessage(null), onStatus },
        { name: t('{name} 的牌桌', { name: displayName() }), botDelay: botDelayMs(s.botSpeed), profiles: () => useSettings.getState().profiles },
      )
      set({ ...reset, mode: 'local', conn })
      conn.send({ type: 'hello', name: displayName(), token: LOCAL_HOST_TOKEN, version: PROTOCOL_VERSION, avatar: useSettings.getState().avatar })
      unsubSpeed?.()
      unsubSpeed = useSettings.subscribe((st, prev) => {
        if (st.botSpeed !== prev.botSpeed) conn.setBotDelay(botDelayMs(st.botSpeed))
      })
    },

    joinRemote: (wsUrl: string) => {
      get().conn?.close()
      const hostToken = new URLSearchParams(location.search).get('host')
      const conn = wsConnection(wsUrl, { onMessage: onMessage(wsUrl), onStatus }, () => ({
        type: 'hello',
        name: displayName(),
        token: readToken(wsUrl) ?? hostToken,
        version: PROTOCOL_VERSION,
        avatar: useSettings.getState().avatar,
      }))
      set({ ...reset, mode: 'remote', conn })
    },

    hostLan: async (roomName: string) => {
      get().conn?.close()
      set({ ...reset, mode: 'host', status: 'connecting' })
      try {
        const { conn, info } = await hostConnection(roomName, { onMessage: onMessage(null), onStatus })
        set({ conn, hostInfo: info })
        conn.send({ type: 'hello', name: displayName(), token: info.token, version: PROTOCOL_VERSION, avatar: useSettings.getState().avatar })
      } catch (e) {
        set({ mode: null, status: 'idle' })
        get().toast(t('无法创建房间：{e}', { e: String(e) }))
      }
    },

    leave: () => {
      get().conn?.close()
      set({ ...reset, mode: null, conn: null, status: 'idle' })
    },

    send: (msg) => get().conn?.send(msg),
    act: (action) => get().conn?.send({ type: 'action', action: action as never }),
    emote: (e) => get().conn?.send({ type: 'chat', text: EMOTE_PREFIX + e }),

    toast: (text, kind = 'error') => {
      const id = ++toastId
      set((s) => ({ toasts: [...s.toasts, { id, text, kind }] }))
      setTimeout(() => set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })), 3500)
    },
  }
})

/** My seat in the current game (null = spectating). */
export function useMySeat(): number | null {
  return useSession((s) => s.update?.seat ?? null)
}
