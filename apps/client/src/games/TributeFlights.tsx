// 掼蛋 进贡 / 还贡 animation: the exchanged card flies from giver to receiver
// with a caption — face up for 进贡, face down for 还贡 unless you are one of
// the two players exchanging it. Batches queue up so a quick 还贡 (e.g. by a bot)
// plays after the 进贡 instead of on top of it.
import { useEffect, useRef, useState } from 'react'
import { AnimatePresence, motion } from 'framer-motion'
import type { Card as CardCode } from '../generated/Card'
import type { GameUpdate } from '../generated/GameUpdate'
import type { GuandanTribute } from '../generated/GuandanTribute'
import type { GuandanView } from '../generated/GuandanView'
import { useT } from '../engine/i18n'
import { Card, CardBack } from '../ui/Card'
import { sfx } from '../ui/sfx'
import { seatPos } from './ClimbingTable'

const FLIGHT_MS = 1500
const GAP_MS = 350
const COMPASS = ['南', '东', '北', '西']

interface Flight {
  id: number
  kind: 'tribute' | 'return'
  /** `null` = face down (a 还贡 seen by someone not involved). */
  card: CardCode | null
  from: number
  to: number
  delay: number
}

export interface TributeFlightsProps {
  update: GameUpdate
  me: number
  spectator: boolean
  /** Called when a card lands in my hand (to highlight it). */
  onReceived: (card: CardCode) => void
  onAntiTribute: () => void
}

export function TributeFlights({ update, me, spectator, onReceived, onAntiTribute }: TributeFlightsProps) {
  const t = useT()
  const [flights, setFlights] = useState<Flight[]>([])
  const lastSeq = useRef(update.seq)
  const queueEnd = useRef(0)
  const nextId = useRef(1)
  // Pending sounds / highlights: cancelled when the table goes away so
  // nothing plays after leaving or ending the match.
  const timers = useRef<number[]>([])
  const later = (fn: () => void, ms: number) => {
    timers.current.push(window.setTimeout(fn, ms))
  }
  useEffect(() => () => timers.current.forEach((t) => clearTimeout(t)), [])
  const n = 4

  const pos = (seat: number) => {
    const rel = (seat - me + n) % n
    return rel === 0 && !spectator ? { x: 50, y: 80 } : seatPos(rel, n)
  }

  useEffect(() => {
    if (update.seq === lastSeq.current) return
    lastSeq.current = update.seq
    const now = performance.now()
    for (const e of update.events as Array<{ type: string; links?: GuandanTribute[] }>) {
      if (e.type === 'antiTribute') {
        onAntiTribute()
        continue
      }
      if ((e.type !== 'tributes' && e.type !== 'returns') || !e.links) continue
      const kind = e.type === 'tributes' ? 'tribute' : 'return'
      let start = Math.max(now, queueEnd.current)
      const batch: Flight[] = []
      // 进贡 is shown to everyone; 还贡 is face down, so only the two players
      // involved learn the card (from their own view, not the shared event).
      const mine = (update.view as unknown as GuandanView).tribute
      for (const l of e.links) {
        if (l.receiver === null) continue
        const card =
          kind === 'tribute' ? l.card : mine.find((m) => m.giver === l.giver && m.receiver === l.receiver)?.returned ?? null
        if (kind === 'tribute' && !card) continue
        const [from, to] = kind === 'tribute' ? [l.giver, l.receiver] : [l.receiver, l.giver]
        const delay = start - now
        batch.push({ id: nextId.current++, kind, card, from, to, delay })
        start += GAP_MS
        // Land in my hand: highlight it once it arrives.
        if (to === me && !spectator && card) later(() => onReceived(card), delay + FLIGHT_MS * 0.85)
        later(() => sfx.play(), delay + FLIGHT_MS * 0.8)
      }
      queueEnd.current = start + FLIGHT_MS
      if (!batch.length) continue
      setFlights((f) => [...f, ...batch])
      const ids = new Set(batch.map((b) => b.id))
      later(() => setFlights((f) => f.filter((x) => !ids.has(x.id))), queueEnd.current - now + 400)
    }
  }, [update.seq, update.events, update.view, me, spectator, onReceived, onAntiTribute])

  return (
    <AnimatePresence>
      {flights.map((f) => {
        const a = pos(f.from)
        const b = pos(f.to)
        // Arc through a point above the straight line between the seats.
        // Keep the arc's apex below the top bar.
        const mid = { x: (a.x + b.x) / 2, y: Math.max(22, Math.min(a.y, b.y) - 12) }
        return (
          <motion.div
            key={f.id}
            className="tribute-flight"
            style={{ x: '-50%', y: '-50%' }}
            initial={{ left: `${a.x}%`, top: `${a.y}%`, scale: 0.55, opacity: 0, rotate: -8 }}
            animate={{
              left: [`${a.x}%`, `${mid.x}%`, `${b.x}%`],
              top: [`${a.y}%`, `${mid.y}%`, `${b.y}%`],
              scale: [0.55, 1.25, 0.8],
              opacity: [0, 1, 1],
              rotate: [-8, 6, 0],
            }}
            exit={{ opacity: 0, scale: 0.6, transition: { duration: 0.25 } }}
            transition={{ duration: FLIGHT_MS / 1000, delay: f.delay / 1000, ease: 'easeInOut', times: [0, 0.5, 1] }}
          >
            {f.card ? <Card code={f.card} width="calc(var(--card-w) * 1.1)" /> : <CardBack width="calc(var(--card-w) * 1.1)" />}
            <span className={`tag ${f.kind}`}>
              {t('{from} → {to} {kind}', { from: t(COMPASS[f.from]), to: t(COMPASS[f.to]), kind: t(f.kind === 'tribute' ? '进贡' : '还贡') })}
            </span>
          </motion.div>
        )
      })}
    </AnimatePresence>
  )
}
