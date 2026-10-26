import { t as tr, useT } from '../engine/i18n'
import { useEffect, useState } from 'react'
import { motion } from 'framer-motion'
import type { Combo } from '../generated/Combo'
import { comboName } from './ClimbingTable'
import type { RoomInfo } from '../generated/RoomInfo'
import type { LlmTurn } from '../generated/LlmTurn'
import { EMOTE_PREFIX, useSession } from '../engine/store'
import { useSettings } from '../engine/settings'
import { invoke, isTauri } from '../engine/platform'
import { botSuggest, llmExplain } from '../engine/wasm'
import { remoteLlmExplain } from '../engine/llm'
import { Modal } from '../ui/common'
import { LEVEL_NAME } from './labels'

export function seatName(room: RoomInfo, s: number): string {
  const t = tr
  const seat = room.seats[s]
  if (!seat) return t('座位{n}', { n: s + 1 })
  // Seat number tells several bots of the same level apart.
  if (seat.kind.type === 'bot') return `AI·${t(LEVEL_NAME[seat.kind.level])} #${s + 1}`
  if (seat.kind.type === 'llm') return `${t('大模型')}·${seat.kind.profile}`
  const c = room.clients.find((c) => seat.occupant !== null && Number(c.id) === Number(seat.occupant))
  return c?.name || seat.name || t('座位{n}', { n: s + 1 })
}

export function TableMenu() {
  const t = useT()
  const [open, setOpen] = useState(false)
  const isHost = useSession((s) => s.isHost)
  const mode = useSession((s) => s.mode)
  const send = useSession((s) => s.send)
  const leave = useSession((s) => s.leave)
  return (
    <>
      <button className="btn small" onClick={() => setOpen(true)} aria-label={t('菜单')}>
        ☰
      </button>
      {open && (
        <Modal onClose={() => setOpen(false)}>
          <h3>{t('菜单')}</h3>
          <div className="col" style={{ marginTop: 14 }}>
            {isHost && (
              <button
                className="btn"
                onClick={() => {
                  send({ type: 'stop' })
                  setOpen(false)
                }}
              >
                {t('结束对局，回到大厅')}
              </button>
            )}
            <button className="btn danger" onClick={leave}>
              {mode === 'remote' ? t('离开房间') : t('退出到首页')}
            </button>
            <button className="btn ghost" onClick={() => setOpen(false)}>
              {t('继续游戏')}
            </button>
          </div>
        </Modal>
      )}
    </>
  )
}

/** Ask a configured language model to explain the current situation. */
export function CoachButton({ game, view, seat, disabled }: { game: string; view: unknown; seat: number; disabled?: boolean }) {
  const t = useT()
  const profiles = useSettings((s) => s.profiles)
  const mode = useSession((s) => s.mode)
  const conn = useSession((s) => s.conn)
  const matchSession = useSession((s) => s.matchSession)
  const [answer, setAnswer] = useState<string | null>(null)
  const [history, setHistory] = useState<LlmTurn[]>([])
  const [busy, setBusy] = useState(false)
  const profile = profiles.find((p) => p.apiKey && p.model)
  const session = matchSession ? `${matchSession}:${seat}` : null
  // A new match, or a different seat, starts a fresh coach conversation.
  useEffect(() => {
    setHistory([])
    setAnswer(null)
  }, [matchSession, seat])
  if (!profile || disabled) return null
  const ask = async () => {
    setBusy(true)
    setAnswer(t('思考中…'))
    const question = t('现在这手该怎么打？请给出建议和理由。')
    const turns = history.slice(-6)
    try {
      const text =
        mode === 'remote' && conn
          ? await remoteLlmExplain(conn, profile, game, view, seat, question, turns, session)
          : isTauri
            ? await invoke<string>('llm_explain', { profile, game, view, seat, question, history: turns, session })
            : await llmExplain(profile, game, view, seat, question, turns, session)
      setAnswer(text)
      setHistory((h) => [...h, { role: 'user', content: question }, { role: 'assistant', content: text }].slice(-6))
    } catch (e) {
      setAnswer(t('暂时无法讲解：{e}', { e: String(e) }))
    } finally {
      setBusy(false)
    }
  }
  return (
    <>
      <button className="btn small" onClick={ask} disabled={busy} title={t('由 {name} 讲解', { name: profile.name })}>
        {t('💡 AI 教练')}
      </button>
      {answer && (
        <Modal onClose={() => setAnswer(null)}>
          <h3>{t('AI 教练')} · {profile.name}</h3>
          <p style={{ whiteSpace: 'pre-wrap', lineHeight: 1.7, userSelect: 'text' }}>{answer}</p>
          <div className="row" style={{ justifyContent: 'flex-end' }}>
            <button className="btn" onClick={() => setAnswer(null)}>
              {t('好的')}
            </button>
          </div>
        </Modal>
      )}
    </>
  )
}

/** A seat's emoji avatar ('' = show the name's initial). */
export function seatAvatar(room: RoomInfo, s: number): string {
  const seat = room.seats[s]
  if (!seat || seat.kind.type !== 'human' || seat.occupant === null) return ''
  return room.clients.find((c) => Number(c.id) === Number(seat.occupant))?.avatar ?? ''
}

type T = ReturnType<typeof useT>

/** Human-readable description of any game action (hints, replays, coach). */
const SUIT: Record<string, string> = { S: '♠', H: '♥', C: '♣', D: '♦' }

/** "TS" → "10♠", "LJ" → 小王: card codes as players read them. */
export function cardText(t: T, code: string): string {
  if (code === 'LJ') return t('小王')
  if (code === 'BJ') return t('大王')
  return `${code[0] === 'T' ? '10' : code[0]}${SUIT[code[1]] ?? code[1]}`
}

export function actionText(t: T, game: string, a: unknown): string {
  const x = a as { type: string; combo?: Combo; card?: string; points?: number; to?: number }
  switch (x.type) {
    case 'play':
      return x.combo ? `${comboName(t, game, x.combo)} ${x.combo.cards.map((c) => cardText(t, c)).join(' ')}` : t('出牌')
    case 'pass':
      return t('不出')
    case 'tribute':
      return `${t('进贡')} ${cardText(t, x.card ?? '')}`
    case 'return':
      return `${t('还贡')} ${cardText(t, x.card ?? '')}`
    case 'bid':
      return x.points ? t('{n} 分', { n: x.points }) : t('不叫')
    case 'fold':
      return t('弃牌')
    case 'check':
      return t('过牌')
    case 'call':
      return t('跟注')
    case 'raise':
      return t('加注到 {n}', { n: x.to ?? 0 })
    case 'allIn':
      return t('全下')
    default:
      return t('继续')
  }
}

export const EMOTES = ['👍', '😂', '😮', '😡', '🤔', '👏', '🔥', '😭']
export const PHRASES = ['快点吧～', '好牌！', '厉害厉害', '这把稳了', '手下留情']

/** Emote / quick-phrase picker (sent as chat; shown at the sender's seat). */
export function EmoteButton() {
  const t = useT()
  const emote = useSession((s) => s.emote)
  const [open, setOpen] = useState(false)
  return (
    <div style={{ position: 'relative' }}>
      <button className="btn small" onClick={() => setOpen((o) => !o)} aria-label={t('表情')}>
        😊
      </button>
      {open && (
        <div className="panel col" style={{ position: 'absolute', right: 0, top: 40, padding: 8, gap: 6, zIndex: 60, width: 220 }}>
          <div className="row wrap" style={{ gap: 4 }}>
            {EMOTES.map((e) => (
              <button
                key={e}
                className="btn ghost small"
                style={{ fontSize: 20, padding: '0 6px' }}
                onClick={() => {
                  emote(e)
                  setOpen(false)
                }}
              >
                {e}
              </button>
            ))}
          </div>
          {PHRASES.map((p) => (
            <button
              key={p}
              className="btn small"
              onClick={() => {
                emote(t(p))
                setOpen(false)
              }}
            >
              {t(p)}
            </button>
          ))}
        </div>
      )}
    </div>
  )
}

/** Recent emotes, shown for a few seconds next to the seat that sent them. */
export function EmoteBubbles({ pos }: { pos: (seat: number) => { x: number; y: number } }) {
  const chat = useSession((s) => s.chat)
  const [, tick] = useState(0)
  useEffect(() => {
    const timer = setInterval(() => tick((x) => x + 1), 500)
    return () => clearInterval(timer)
  }, [])
  const now = Date.now()
  const latest = new Map<number, string>()
  for (const c of chat) {
    if (c.seat !== null && c.text.startsWith(EMOTE_PREFIX) && now - c.at < 3000) latest.set(c.seat, c.text.slice(EMOTE_PREFIX.length))
  }
  return (
    <>
      {[...latest].map(([seat, text]) => {
        const p = pos(seat)
        return (
          <motion.div
            key={`${seat}-${text}`}
            className="emote-bubble"
            initial={{ scale: 0.4, opacity: 0 }}
            animate={{ scale: 1, opacity: 1 }}
            style={{ left: `${p.x}%`, top: `${p.y}%` }}
          >
            {text}
          </motion.div>
        )
      })}
    </>
  )
}

/**
 * Practice mode: on your turn, show what the (Normal) AI would do, with a
 * button to adopt it. `onAdopt` receives the suggested action.
 */
export function CoachHint({ game, view, seat, active, onAdopt }: { game: string; view: unknown; seat: number; active: boolean; onAdopt: (a: unknown) => void }) {
  const t = useT()
  const enabled = useSettings((s) => s.coach)
  const [hint, setHint] = useState<unknown | null>(null)
  useEffect(() => {
    setHint(null)
    if (!enabled || !active) return
    // Off the render path: the bot may take a moment.
    const timer = setTimeout(() => {
      try {
        setHint(botSuggest(game, view, seat, 'normal'))
      } catch {
        setHint(null)
      }
    }, 30)
    return () => clearTimeout(timer)
  }, [enabled, active, game, view, seat])
  if (!enabled || !active || hint === null) return null
  return (
    <div className="panel row coach-hint" style={{ padding: '6px 10px', gap: 8, alignSelf: 'center', fontSize: 14 }}>
      <span>💡 {t('建议')}: <b>{actionText(t, game, hint)}</b></span>
      <button className="btn small primary" onClick={() => onAdopt(hint)}>
        {t('采用')}
      </button>
    </div>
  )
}
