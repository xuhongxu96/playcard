// The player's hand: overlapping cards that fit the available width (two rows
// when a 27-card 掼蛋 hand would get too tight), with tap and swipe selection.
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { motion } from 'framer-motion'
import type { Card as CardCode } from '../generated/Card'
import { Card } from './Card'

export interface HandProps {
  cards: CardCode[]
  selected: Set<number>
  onChange: (next: Set<number>) => void
  /** Indices that cannot be selected (e.g. not a valid tribute card). */
  disabled?: Set<number>
  level?: (c: CardCode) => { level: boolean; wild: boolean }
  /** Single-pick mode (tribute / return). */
  single?: boolean
  /** Cards to briefly highlight (e.g. just received in 进贡 / 还贡). */
  glow?: CardCode[]
  /** Changes on every new deal: the cards fly in one after another. */
  dealt?: number
}

const MIN_STEP = 24

export function Hand({ cards, selected, onChange, disabled, level, single, glow, dealt = 0 }: HandProps) {
  const ref = useRef<HTMLDivElement>(null)
  const probe = useRef<HTMLDivElement>(null)
  const [width, setWidth] = useState(800)
  const [cardW, setCardW] = useState(72)
  const drag = useRef<{ mode: boolean; seen: Set<number> } | null>(null)

  useLayoutEffect(() => {
    const el = ref.current
    if (!el) return
    // --card-w is a clamp() expression; measure its resolved size via a probe.
    const ro = new ResizeObserver(() => {
      setWidth(el.clientWidth)
      setCardW(probe.current?.offsetWidth || 72)
    })
    ro.observe(el)
    if (probe.current) ro.observe(probe.current)
    return () => ro.disconnect()
  }, [])

  const n = cards.length
  // Stable keys (code + occurrence) so re-sorting slides cards instead of re-mounting them.
  const keys = cards.map((c, i) => `${c}#${cards.slice(0, i).filter((x) => x === c).length}`)
  const fresh = glow?.length ? indicesOf(cards, glow) : null
  const oneRowStep = n > 1 ? (width - cardW) / (n - 1) : 0
  const rows = n > 14 && oneRowStep < MIN_STEP ? 2 : 1
  const perRow = Math.ceil(n / rows)
  const step = Math.min(cardW * 0.62, perRow > 1 ? (width - cardW) / (perRow - 1) : 0)
  const rowWidth = (k: number) => cardW + step * (k - 1)

  const apply = (i: number, mode: boolean) => {
    if (disabled?.has(i)) return
    if (single) {
      onChange(mode ? new Set([i]) : new Set())
      return
    }
    const next = new Set(selected)
    if (mode) next.add(i)
    else next.delete(i)
    onChange(next)
  }

  const indexAt = (x: number, y: number): number | null => {
    const el = document.elementFromPoint(x, y)?.closest('[data-idx]') as HTMLElement | null
    return el ? Number(el.dataset.idx) : null
  }

  useEffect(() => {
    const up = () => (drag.current = null)
    window.addEventListener('pointerup', up)
    window.addEventListener('pointercancel', up)
    return () => {
      window.removeEventListener('pointerup', up)
      window.removeEventListener('pointercancel', up)
    }
  }, [])

  return (
    <div
      ref={ref}
      className="hand"
      style={{ height: `calc(var(--card-w) * 1.4 * ${rows} - ${rows - 1} * var(--card-w) * 0.62 + 26px)` }}
      onPointerMove={(e) => {
        if (!drag.current) return
        const i = indexAt(e.clientX, e.clientY)
        if (i !== null && !drag.current.seen.has(i)) {
          drag.current.seen.add(i)
          if (!single) apply(i, drag.current.mode)
        }
      }}
    >
      <div ref={probe} style={{ width: 'var(--card-w)', height: 0, position: 'absolute', visibility: 'hidden' }} />
      {cards.map((c, i) => {
        const row = rows === 2 ? Math.floor(i / perRow) : 0
        const col = i - row * perRow
        const inRow = rows === 2 ? (row === 0 ? perRow : n - perRow) : n
        const offset = (width - rowWidth(inRow)) / 2
        const sel = selected.has(i)
        const lv = level?.(c)
        return (
          <motion.div
            key={`${dealt}-${keys[i]}`}
            data-idx={i}
            className={`hand-card ${sel ? 'selected' : ''} ${disabled?.has(i) ? 'disabled' : ''} ${fresh?.has(i) ? 'fresh' : ''}`}
            style={{ zIndex: i + 1 }}
            initial={dealt ? { x: width / 2 - cardW / 2, y: -260, opacity: 0, rotate: -20 } : false}
            animate={{ x: offset + col * step, y: row * cardW * 0.78 + (sel ? -18 : 0), opacity: 1, rotate: 0 }}
            transition={{ type: 'spring', stiffness: 520, damping: 38, delay: dealt ? i * 0.03 : 0 }}
            onPointerDown={(e) => {
              e.preventDefault()
              // Touch implicitly captures the pointer; release it so swipes reach other cards.
              const t = e.target as Element
              if (t.hasPointerCapture?.(e.pointerId)) t.releasePointerCapture(e.pointerId)
              const mode = !sel
              drag.current = { mode, seen: new Set([i]) }
              apply(i, mode)
            }}
          >
            <Card code={c} level={lv?.level} wild={lv?.wild} dim={disabled?.has(i)} />
          </motion.div>
        )
      })}
    </div>
  )
}

/** Map a combo's cards back to hand indices (multiset match). */
export function indicesOf(hand: CardCode[], cards: CardCode[]): Set<number> {
  const used = new Set<number>()
  for (const c of cards) {
    const i = hand.findIndex((h, k) => h === c && !used.has(k))
    if (i >= 0) used.add(i)
  }
  return used
}
