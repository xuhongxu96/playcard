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
    const saved: unknown = JSON.parse(localStorage.getItem(KEY) ?? '[]')
    if (!Array.isArray(saved)) return []
    return saved.filter(isSavedReplay)
  } catch {
    return []
  }
}

function isSavedReplay(value: unknown): value is SavedReplay {
  if (!value || typeof value !== 'object') return false
  const replay = value as Partial<SavedReplay>
  return typeof replay.id === 'string' && typeof replay.at === 'number' && Array.isArray(replay.names) &&
    !!replay.data && typeof replay.data === 'object' && typeof replay.data.game === 'string' &&
    typeof replay.data.seed === 'string' && Array.isArray(replay.data.actions)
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

export function deleteReplay(id: string) {
  try {
    localStorage.setItem(KEY, JSON.stringify(listReplays().filter((r) => r.id !== id)))
  } catch {
    /* storage unavailable */
  }
  if (latest?.id === id) latest = null
}

/** The most recent replay in memory (works even without storage). */
export let latest: SavedReplay | null = null
