// Vector playing cards, drawn in code: crisp at any size, tiny to ship.
// Suit symbols are SVG paths (not Unicode glyphs, which some platforms render as emoji).
import { memo } from 'react'
import type { Card as CardCode } from '../generated/Card'
import { useSettings, type CardBack as BackStyle } from '../engine/settings'

export type SuitKey = 'S' | 'H' | 'C' | 'D'

export interface Parsed {
  rank: string // '2'..'9','T','J','Q','K','A','LJ','BJ'
  suit: SuitKey | 'J'
}

export function parseCard(code: CardCode): Parsed {
  if (code === 'LJ' || code === 'BJ') return { rank: code, suit: 'J' }
  return { rank: code[0], suit: code[1] as SuitKey }
}

export const RANK_LABEL: Record<string, string> = { T: '10', J: 'J', Q: 'Q', K: 'K', A: 'A' }
export const rankLabel = (r: string) => RANK_LABEL[r] ?? r

const SUIT_PATH: Record<SuitKey, string> = {
  H: 'M50 90C50 90 6 61 6 33C6 16 19 6 32 6C41 6 47 11 50 18C53 11 59 6 68 6C81 6 94 16 94 33C94 61 50 90 50 90Z',
  D: 'M50 3L89 50L50 97L11 50Z',
  S: 'M50 3C50 3 7 37 7 60C7 74 18 83 31 83C39 83 45 79 48 74C47 83 43 90 35 97H65C57 90 53 83 52 74C55 79 61 83 69 83C82 83 93 74 93 60C93 37 50 3 50 3Z',
  C: 'M50 6A21 21 0 0 0 33 40A21 21 0 1 0 46 72C45 82 41 90 34 97H66C59 90 55 82 54 72A21 21 0 1 0 67 40A21 21 0 0 0 50 6Z',
}

export function suitColor(s: SuitKey | 'J', fourColor: boolean, rank?: string): string {
  if (s === 'J') return rank === 'BJ' ? 'var(--card-red)' : 'var(--card-black)'
  if (s === 'H') return 'var(--card-red)'
  if (s === 'D') return fourColor ? 'var(--card-blue)' : 'var(--card-red)'
  if (s === 'C') return fourColor ? 'var(--card-green)' : 'var(--card-black)'
  return 'var(--card-black)'
}

export function SuitIcon({ suit, size = 16, color }: { suit: SuitKey; size?: number; color?: string }) {
  const four = useSettings((s) => s.fourColor)
  return (
    <svg width={size} height={size} viewBox="0 0 100 100" aria-hidden style={{ display: 'inline-block', verticalAlign: '-0.12em' }}>
      <path d={SUIT_PATH[suit]} fill={color ?? suitColor(suit, four)} />
    </svg>
  )
}

function Pip({ suit, x, y, size, flip, color }: { suit: SuitKey; x: number; y: number; size: number; flip?: boolean; color: string }) {
  const s = size / 100
  return (
    <path
      d={SUIT_PATH[suit]}
      fill={color}
      transform={`translate(${x} ${y}) ${flip ? 'rotate(180)' : ''} scale(${s}) translate(-50 -50)`}
    />
  )
}

// Classic pip layouts on a 100×140 card. [x, y, flipped]
const L = 31
const C = 50
const R = 69
const PIPS: Record<string, Array<[number, number, boolean?]>> = {
  '2': [[C, 32], [C, 108, true]],
  '3': [[C, 32], [C, 70], [C, 108, true]],
  '4': [[L, 32], [R, 32], [L, 108, true], [R, 108, true]],
  '5': [[L, 32], [R, 32], [C, 70], [L, 108, true], [R, 108, true]],
  '6': [[L, 32], [R, 32], [L, 70], [R, 70], [L, 108, true], [R, 108, true]],
  '7': [[L, 32], [R, 32], [C, 51], [L, 70], [R, 70], [L, 108, true], [R, 108, true]],
  '8': [[L, 32], [R, 32], [C, 51], [L, 70], [R, 70], [C, 89, true], [L, 108, true], [R, 108, true]],
  '9': [[L, 32], [R, 32], [L, 57], [R, 57], [C, 70], [L, 83, true], [R, 83, true], [L, 108, true], [R, 108, true]],
  T: [[L, 32], [R, 32], [C, 45], [L, 57], [R, 57], [L, 83, true], [R, 83, true], [C, 95, true], [L, 108, true], [R, 108, true]],
}

function FaceArt({ rank, suit, color }: { rank: string; suit: SuitKey; color: string }) {
  const ornament =
    rank === 'K' ? (
      <path d="M36 44l5-12 9 8 9-8 5 12z" fill={color} opacity="0.9" />
    ) : rank === 'Q' ? (
      <g fill={color} opacity="0.9">
        <circle cx="40" cy="40" r="3.2" />
        <circle cx="50" cy="35" r="3.8" />
        <circle cx="60" cy="40" r="3.2" />
        <path d="M37 45h26l-2 3H39z" />
      </g>
    ) : (
      <path d="M50 31l7 8-7 8-7-8z" fill={color} opacity="0.9" />
    )
  return (
    <g>
      <rect x="21" y="22" width="58" height="96" rx="7" fill={color} opacity="0.07" />
      <rect x="21" y="22" width="58" height="96" rx="7" fill="none" stroke={color} strokeOpacity="0.35" strokeWidth="1.2" />
      {ornament}
      <text x="50" y="86" textAnchor="middle" fontSize="40" fontWeight="800" fill={color} fontFamily="var(--font-card)">
        {rank}
      </text>
      <Pip suit={suit} x={50} y={103} size={14} color={color} />
    </g>
  )
}

function JokerArt({ big }: { big: boolean }) {
  const id = big ? 'jk-big' : 'jk-small'
  return (
    <g>
      <defs>
        <linearGradient id={id} x1="0" y1="0" x2="1" y2="1">
          {big ? (
            <>
              <stop offset="0" stopColor="#ff6b6b" />
              <stop offset="0.5" stopColor="#f59f00" />
              <stop offset="1" stopColor="#d6336c" />
            </>
          ) : (
            <>
              <stop offset="0" stopColor="#495057" />
              <stop offset="1" stopColor="#212529" />
            </>
          )}
        </linearGradient>
      </defs>
      <path
        d="M50 34l7.6 15.4 17 2.5-12.3 12 2.9 16.9L50 72.8l-15.2 8 2.9-16.9-12.3-12 17-2.5z"
        fill={`url(#${id})`}
      />
      <text x="50" y="104" textAnchor="middle" fontSize="13" fontWeight="800" letterSpacing="2" fill={`url(#${id})`} fontFamily="var(--font-card)">
        JOKER
      </text>
    </g>
  )
}

export interface CardProps {
  code: CardCode
  width?: number | string
  /** 掼蛋: the level card / the wild ♥level card. */
  level?: boolean
  wild?: boolean
  dim?: boolean
  className?: string
}

export const Card = memo(function Card({ code, width = 'var(--card-w)', level, wild, dim, className }: CardProps) {
  const four = useSettings((s) => s.fourColor)
  const { rank, suit } = parseCard(code)
  const color = suitColor(suit, four, rank)
  const isJoker = suit === 'J'
  const label = isJoker ? '' : rankLabel(rank)
  const corner = (
    <g>
      {isJoker ? (
        <text x="11" y="17" fontSize="10.5" fontWeight="800" fill={color} fontFamily="var(--font-card)">
          {'JOKER'.split('').map((ch, i) => (
            <tspan key={i} x="11.5" dy={i === 0 ? 0 : 11} textAnchor="middle">
              {ch}
            </tspan>
          ))}
        </text>
      ) : (
        <>
          <text
            x="12"
            y="25"
            textAnchor="middle"
            fontSize={label.length > 1 ? 19 : 22}
            fontWeight="800"
            fill={color}
            letterSpacing={label.length > 1 ? -1.5 : 0}
            fontFamily="var(--font-card)"
          >
            {label}
          </text>
          <Pip suit={suit as SuitKey} x={12} y={38} size={13} color={color} />
        </>
      )}
    </g>
  )
  return (
    <svg
      className={`pc-card ${dim ? 'dim' : ''} ${level ? 'level' : ''} ${className ?? ''}`}
      viewBox="0 0 100 140"
      style={{ width, height: 'auto' }}
      role="img"
      aria-label={code}
    >
      <rect x="1" y="1" width="98" height="138" rx="9" fill="var(--card-face)" stroke="var(--card-edge)" strokeWidth="1.5" />
      {corner}
      <g transform="rotate(180 50 70)">{corner}</g>
      {isJoker ? (
        <JokerArt big={rank === 'BJ'} />
      ) : rank === 'A' ? (
        <Pip suit={suit as SuitKey} x={50} y={70} size={suit === 'S' ? 50 : 42} color={color} />
      ) : rank === 'J' || rank === 'Q' || rank === 'K' ? (
        <FaceArt rank={rank} suit={suit as SuitKey} color={color} />
      ) : (
        PIPS[rank]?.map(([x, y, f], i) => <Pip key={i} suit={suit as SuitKey} x={x} y={y} size={19} flip={f} color={color} />)
      )}
      {wild && (
        <g>
          <circle cx="84" cy="16" r="11" fill="var(--gold)" />
          <text x="84" y="20.5" textAnchor="middle" fontSize="12" fontWeight="800" fill="#3b2a00">
            配
          </text>
        </g>
      )}
      {level && !wild && <rect x="2.5" y="2.5" width="95" height="135" rx="8" fill="none" stroke="var(--gold)" strokeWidth="2.5" />}
    </svg>
  )
})

const BACKS: Record<BackStyle, [string, string]> = {
  ruby: ['#b3243b', '#7c1427'],
  navy: ['#2f5aa8', '#1b3366'],
  jade: ['#1f8a6a', '#0f5240'],
}

export const CardBack = memo(function CardBack({
  width = 'var(--card-w)',
  className,
  variant,
}: {
  width?: number | string
  className?: string
  variant?: BackStyle
}) {
  const chosen = useSettings((s) => s.cardBack)
  const style = variant ?? chosen
  const [a, b] = BACKS[style]
  const id = `back-${style}`
  return (
    <svg className={`pc-card back ${className ?? ''}`} viewBox="0 0 100 140" style={{ width, height: 'auto' }} aria-hidden>
      <defs>
        <pattern id={id} width="10" height="10" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
          <rect width="10" height="10" fill={a} />
          <path d="M0 5h10M5 0v10" stroke={b} strokeWidth="2.2" />
        </pattern>
      </defs>
      <rect x="1" y="1" width="98" height="138" rx="9" fill="#fff" stroke="var(--card-edge)" strokeWidth="1.5" />
      <rect x="7" y="7" width="86" height="126" rx="6" fill={`url(#${id})`} />
      <circle cx="50" cy="70" r="15" fill="#fff" opacity="0.92" />
      <path d={SUIT_PATH.S} fill={b} transform="translate(50 70) scale(0.16) translate(-50 -50)" />
    </svg>
  )
})
