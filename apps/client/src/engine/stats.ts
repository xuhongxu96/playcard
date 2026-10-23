// Per-device match history for the stats screen ("战绩").
import type { GameUpdate } from '../generated/GameUpdate'
import type { RoomInfo } from '../generated/RoomInfo'

export interface MatchRecord {
  /** Same id as the saved replay, when there is one. */
  id: string
  at: number
  game: string
  seat: number
  won: boolean
  score: number
  /** Who sat elsewhere: 'easy' | 'normal' | 'hard' | 'master' | 'llm' | 'human'. */
  opponents: string[]
  /** My plays by combo kind (climbing games). */
  plays: Record<string, number>
  /** Share of my decisions matching the Master AI (from replay review). */
  agreement?: number
}

const KEY = 'playcard.stats.v1'
const MAX = 500

export function listMatches(): MatchRecord[] {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? '[]')
  } catch {
    return []
  }
}

function store(list: MatchRecord[]) {
  try {
    localStorage.setItem(KEY, JSON.stringify(list.slice(0, MAX)))
  } catch {
    /* storage full / unavailable */
  }
}

/** Record a finished match from its final update (no-op for spectators). */
export function recordMatch(id: string, update: GameUpdate, room: RoomInfo | null): MatchRecord | null {
  const seat = update.seat
  const out = update.outcome
  if (seat === null || !out) return null
  const score = Number(out.scores[seat] ?? 0)
  // Team game: a positive score means my team won; otherwise first place wins.
  const won = update.game === 'guandan' ? score > 0 : out.ranking[0] === seat
  const opponents = (room?.seats ?? [])
    .map((s, i): string | null => (i === seat ? null : s.kind.type === 'bot' ? s.kind.level : s.kind.type))
    .filter((x): x is string => x !== null)
  const plays: Record<string, number> = {}
  for (const step of update.replay?.actions ?? []) {
    const a = step.action as { type?: string; combo?: { kind: string } }
    if (step.seat === seat && a?.type === 'play' && a.combo) plays[a.combo.kind] = (plays[a.combo.kind] ?? 0) + 1
  }
  const rec: MatchRecord = { id, at: Date.now(), game: update.game, seat, won, score, opponents, plays }
  store([rec, ...listMatches().filter((m) => m.id !== id)])
  return rec
}

export function setAgreement(id: string, agreement: number) {
  store(listMatches().map((m) => (m.id === id ? { ...m, agreement } : m)))
}

export interface GameSummary {
  matches: number
  wins: number
  score: number
  /** Win rate per strongest opponent AI level. */
  byLevel: Record<string, { matches: number; wins: number }>
  plays: Array<[string, number]>
  /** Results oldest → newest (1 = win). */
  results: number[]
  agreement: number[]
}

const LEVEL_ORDER = ['easy', 'normal', 'hard', 'master', 'llm']

export function summarize(list: MatchRecord[], game: string | null): GameSummary {
  const ms = list.filter((m) => game === null || m.game === game)
  const byLevel: GameSummary['byLevel'] = {}
  const plays: Record<string, number> = {}
  for (const m of ms) {
    const top = m.opponents.filter((o) => LEVEL_ORDER.includes(o)).sort((a, b) => LEVEL_ORDER.indexOf(b) - LEVEL_ORDER.indexOf(a))[0] ?? 'human'
    byLevel[top] ??= { matches: 0, wins: 0 }
    byLevel[top].matches++
    if (m.won) byLevel[top].wins++
    for (const [k, v] of Object.entries(m.plays)) plays[k] = (plays[k] ?? 0) + v
  }
  return {
    matches: ms.length,
    wins: ms.filter((m) => m.won).length,
    score: ms.reduce((s, m) => s + m.score, 0),
    byLevel,
    plays: Object.entries(plays).sort((a, b) => b[1] - a[1]),
    results: ms.map((m) => (m.won ? 1 : 0)).reverse(),
    agreement: ms.filter((m) => m.agreement !== undefined).map((m) => m.agreement!).reverse(),
  }
}
