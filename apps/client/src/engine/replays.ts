// Recently finished matches, kept per device for replay / review.
import type { ReplayData } from '../generated/ReplayData'
import type { RoomInfo } from '../generated/RoomInfo'
import { LEVEL_NAME } from '../games/labels'
import { t } from './i18n'

export interface SavedReplay {
  id: string
  at: number
  data: ReplayData
  /** The seat this device played (null = spectator). */
  seat: number | null
  names: string[]
}

const KEY = 'playcard.replays.v1'
const MAX = 12

export function listReplays(): SavedReplay[] {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? '[]')
  } catch {
    return []
  }
}

export function saveReplay(data: ReplayData, seat: number | null, room: RoomInfo | null): string {
  const names = (room?.seats ?? []).map((s, i) => {
    if (s.kind.type === 'bot') return `AI·${t(LEVEL_NAME[s.kind.level])}`
    if (s.kind.type === 'llm') return `${t('大模型')}·${s.kind.profile}`
    return room?.clients.find((c) => s.occupant !== null && Number(c.id) === Number(s.occupant))?.name ?? s.name ?? `#${i + 1}`
  })
  const entry: SavedReplay = { id: `${Date.now()}`, at: Date.now(), data, seat, names }
  try {
    const all = [entry, ...listReplays()].slice(0, MAX)
    localStorage.setItem(KEY, JSON.stringify(all))
  } catch {
    /* storage full or unavailable: replay just isn't kept */
  }
  latest = entry
  return entry.id
}

/** The most recent replay in memory (works even without storage). */
export let latest: SavedReplay | null = null
