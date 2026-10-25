// Table for climbing games (争上游 / 掼蛋). Purely presentational: legality,
// hints, hand ordering and the card counter all come from the Rust engine via
// `query`. With `replay` set it renders read-only with every hand face up.
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { AnimatePresence, motion } from 'framer-motion'
import type { Card as CardCode } from '../generated/Card'
import type { Combo } from '../generated/Combo'
import type { GameUpdate } from '../generated/GameUpdate'
import type { GuandanView } from '../generated/GuandanView'
import type { RoomInfo } from '../generated/RoomInfo'
import type { ZsyView } from '../generated/ZsyView'
import type { DdzView } from '../generated/DdzView'
import type { TableAct } from '../generated/TableAct'
import { useSession } from '../engine/store'
import { useT } from '../engine/i18n'
import { query } from '../engine/wasm'
import { Card, CardBack, parseCard } from '../ui/Card'
import { Hand, indicesOf } from '../ui/Hand'
import { Avatar, Modal } from '../ui/common'
import { sfx } from '../ui/sfx'
import { COMBO_NAME, GUANDAN_COMBO_NAME, PLACE_NAME, RANK_NAME } from './labels'
import { CoachButton, CoachHint, EmoteBubbles, EmoteButton, seatAvatar, seatName, TableMenu } from './shared'
import { TributeFlights } from './TributeFlights'

type View = (ZsyView | GuandanView | DdzView) & { level?: number }
type T = ReturnType<typeof useT>

const RANK_CHAR: Record<number, string> = { 10: 'T', 11: 'J', 12: 'Q', 13: 'K', 14: 'A' }

export function comboName(t: T, game: string, c: Combo): string {
  return t((game === 'guandan' ? GUANDAN_COMBO_NAME[c.kind] : undefined) ?? COMBO_NAME[c.kind])
}

/** Position of a seat relative to me (rel 0 = bottom), as % of the table. */
export function seatPos(rel: number, n: number): { x: number; y: number } {
  const theta = ((90 - (rel * 360) / n) * Math.PI) / 180
  return { x: 50 + 43 * Math.cos(theta), y: 45 + 30 * Math.sin(theta) }
}

function isBombKind(c: Combo) {
  return c.kind === 'bomb' || c.kind === 'straightFlush' || c.kind === 'jokerBomb'
}

function ActView({ act, game, mini }: { act: TableAct; game: string; mini?: boolean }) {
  const t = useT()
  if (act.type === 'pass') return <div className="pass-tag">{t('不出')}</div>
  const c = act.combo
  const w = mini ? 'calc(var(--card-w) * 0.62)' : 'calc(var(--card-w) * 0.78)'
  return (
    <motion.div initial={{ scale: 0.6, opacity: 0, y: 10 }} animate={{ scale: 1, opacity: 1, y: 0 }} className="col" style={{ alignItems: 'center', gap: 4 }}>
      <div className="mini-cards" style={{ ['--mini-w' as string]: w }}>
        {c.cards.map((code, i) => (
          <Card key={i} code={code} width={w} />
        ))}
      </div>
      <span className="tag" style={{ background: isBombKind(c) ? 'var(--danger)' : undefined }}>
        {comboName(t, game, c)}
      </span>
    </motion.div>
  )
}

/** 记牌器: unseen cards per rank. */
function Counter({ game, view, onClose }: { game: string; view: View; onClose: () => void }) {
  const t = useT()
  const rows = query<Array<{ rank: number; left: number }>>(game, view, { type: 'counter' }) ?? []
  return (
    <motion.div
      className="panel counter"
      initial={{ opacity: 0, y: -8 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.14, ease: 'easeOut' }}
      style={{ position: 'absolute', top: 'calc(56px + var(--safe-t))', right: 10, zIndex: 35, padding: 10, maxWidth: 'min(92vw, 520px)' }}
      onClick={onClose}
    >
      <div className="muted" style={{ fontSize: 12, marginBottom: 6 }}>
        {t('记牌器 · 未出现的牌（不含自己手牌）')}
      </div>
      <div className="row wrap" style={{ gap: 6 }}>
        {rows.map((r) => (
          <div
            key={r.rank}
            className="col"
            style={{
              alignItems: 'center',
              gap: 0,
              minWidth: 34,
              padding: '3px 4px',
              borderRadius: 8,
              background: r.left ? 'rgba(255,255,255,.08)' : 'transparent',
              opacity: r.left ? 1 : 0.35,
            }}
          >
            <b style={{ fontSize: 14 }}>{r.rank >= 16 ? t(RANK_NAME(r.rank)) : RANK_NAME(r.rank)}</b>
            <span style={{ fontSize: 13, color: r.left ? 'var(--accent)' : undefined }}>{r.left}</span>
          </div>
        ))}
      </div>
    </motion.div>
  )
}

export interface ReplayProps {
  /** Every player's cards at this point. */
  hands: CardCode[][]
  /** Extra content shown above my hand (e.g. the AI review). */
  overlay?: ReactNode
}

export function ClimbingTable({ update, room, replay }: { update: GameUpdate; room: RoomInfo; replay?: ReplayProps }) {
  const t = useT()
  const act = useSession((s) => s.act)
  const send = useSession((s) => s.send)
  const isHost = useSession((s) => s.isHost)
  const game = update.game
  const v = update.view as unknown as View
  const gd = game === 'guandan' ? (v as GuandanView) : null
  const dz = game === 'doudizhu' ? (v as unknown as DdzView) : null
  const n = v.handCounts.length
  const me = v.me ?? 0
  const spectator = v.me === null
  const readOnly = Boolean(replay)
  const myTurn = !spectator && !readOnly && update.toAct.includes(me)
  const phase = v.phase.type

  const myCards = replay ? replay.hands[me] ?? [] : v.hand
  // Display order from the engine (strongest first).
  const hand = useMemo(
    () => query<CardCode[]>(game, { ...v, hand: myCards }, { type: 'arrange' }) ?? myCards,
    [game, v, myCards],
  )
  const [selected, setSelected] = useState<Set<number>>(new Set())
  const [hintIdx, setHintIdx] = useState(0)
  // The combo a hint / suggestion selected: playing it needs no "which way?" question.
  const [hinted, setHinted] = useState<Combo | null>(null)
  const [choose, setChoose] = useState<Combo[] | null>(null)
  const [banner, setBanner] = useState<string | null>(null)
  const [showCounter, setShowCounter] = useState(false)
  const [shake, setShake] = useState(false)
  // Increments on every new deal: the hand animates in.
  const [dealt, setDealt] = useState(0)
  const [glow, setGlow] = useState<CardCode[]>([])
  const onReceived = useCallback((card: CardCode) => {
    setGlow((g) => [...g, card])
    setTimeout(() => setGlow((g) => g.filter((c, i) => i !== g.indexOf(card) || c !== card)), 3000)
  }, [])
  const onAntiTribute = useCallback(() => {
    setBanner(t('抗贡'))
    setTimeout(() => setBanner(null), 1600)
  }, [t])
  const lastSeq = useRef(update.seq)

  useEffect(() => {
    setSelected(new Set())
    setHintIdx(0)
    setChoose(null)
  }, [v.hand.length, phase])

  // Sounds and bomb banner from events (live play only).
  useEffect(() => {
    if (update.seq === lastSeq.current || readOnly) return
    lastSeq.current = update.seq
    for (const e of update.events as Array<Record<string, unknown>>) {
      const ev = (e.type === 'trick' ? e.event : e) as { type: string; combo?: Combo }
      if (ev.type === 'deal') {
        setDealt((d) => d + 1)
        sfx.deal()
      }
      if (ev.type === 'landlord') {
        const seat = (e as { seat: number }).seat
        setBanner(t('{name} 成为地主', { name: seatName(room, seat) }))
        setTimeout(() => setBanner(null), 1300)
        sfx.bomb()
      } else if (ev.type === 'played' && ev.combo) {
        if (isBombKind(ev.combo)) {
          sfx.bomb()
          setShake(true)
          setTimeout(() => setShake(false), 500)
          setBanner(comboName(t, game, ev.combo))
          setTimeout(() => setBanner(null), 1100)
        } else sfx.play()
      } else if (ev.type === 'passed') sfx.pass()
    }
    if (myTurn && phase === 'playing') sfx.turn()
  }, [update.seq, update.events, myTurn, phase, game, readOnly, t])

  const selCards = useMemo(() => [...selected].sort((a, b) => a - b).map((i) => hand[i]), [selected, hand])
  const matches = useMemo(
    () => (myTurn && phase === 'playing' && selCards.length ? query<Combo[]>(game, v, { type: 'match', cards: selCards }) ?? [] : []),
    [myTurn, phase, selCards, game, v],
  )
  const hints = useMemo(() => (myTurn && phase === 'playing' ? query<Combo[]>(game, v, { type: 'hints' }) ?? [] : []), [myTurn, phase, game, v])

  const play = (c: Combo) => {
    act({ type: 'play', combo: c })
    setChoose(null)
  }
  const sameCards = (a: CardCode[], b: CardCode[]) => a.length === b.length && [...a].sort().join() === [...b].sort().join()
  const onPlay = () => {
    if (hinted && sameCards(hinted.cards, selCards)) play(hinted)
    else if (matches.length === 1) play(matches[0])
    else if (matches.length > 1) setChoose(matches)
  }
  const onHint = () => {
    if (!hints.length) {
      if (v.last) act({ type: 'pass' })
      return
    }
    const c = hints[hintIdx % hints.length]
    setHintIdx((i) => i + 1)
    setSelected(indicesOf(hand, c.cards))
    setHinted(c)
  }

  // 掼蛋 level / wild marks.
  const levelChar = gd ? RANK_CHAR[gd.level] ?? String(gd.level) : null
  const levelOf = gd
    ? (c: CardCode) => {
        const p = parseCard(c)
        const isLevel = p.rank === levelChar
        return { level: isLevel, wild: isLevel && p.suit === 'H' }
      }
    : undefined

  // Tribute phases.
  const tributeMode = gd && (phase === 'tribute' || phase === 'return') && gd.tributeOptions.length > 0 && myTurn
  const tributeDisabled = useMemo(() => {
    if (!tributeMode || !gd) return undefined
    const allowed = new Set(gd.tributeOptions)
    return new Set(hand.map((c, i) => (allowed.has(c) ? -1 : i)).filter((i) => i >= 0))
  }, [tributeMode, gd, hand])

  const finishedPlace = (s: number) => v.finished.indexOf(s)
  const teamColor = (s: number) =>
    gd ? (s % 2 === 0 ? 'var(--team-a)' : 'var(--team-b)') : dz?.landlord === s ? 'var(--gold)' : undefined
  const roundResult = gd ? gd.lastResult : dz ? dz.lastResult : (v as ZsyView).lastResult
  const roundOver = phase === 'dealOver' || phase === 'roundOver'

  return (
    <div className={`table-screen ${shake ? 'shake' : ''}`}>
      <div className="topbar" style={readOnly ? { top: 'calc(64px + var(--safe-t))' } : undefined}>
        {!readOnly && <TableMenu />}
        <span className="chip" style={{ fontWeight: 700 }}>
          {t(game === 'guandan' ? '掼蛋' : game === 'doudizhu' ? '斗地主' : '争上游')}
        </span>
        {gd ? (
          <>
            <span className="chip">
              {t('本局打')} <b style={{ color: 'var(--gold)', fontSize: 15 }}>{RANK_NAME(gd.level)}</b>
            </span>
            <span className="chip">
              <span style={{ color: 'var(--team-a)' }}>●</span> {t('南北')} {RANK_NAME(gd.levels[0])}
              <span style={{ color: 'var(--team-b)', marginLeft: 6 }}>●</span> {t('东西')} {RANK_NAME(gd.levels[1])}
            </span>
          </>
        ) : (
          <span className="chip">{t('第 {r}/{n} 局', { r: (v as ZsyView).round, n: (v as ZsyView).opts.rounds })}</span>
        )}
        {dz && dz.bid > 0 && (
          <span className="chip">
            {t('叫分 {b}', { b: dz.bid })} · <b style={{ color: 'var(--gold)' }}>×{dz.multiplier}</b>
          </span>
        )}
        <div className="grow" />
        {!readOnly && (
          <button className={`btn small ${showCounter ? 'primary' : ''}`} onClick={() => setShowCounter((x) => !x)}>
            {t('记牌器')}
          </button>
        )}
        {!readOnly && <EmoteButton />}
        {!readOnly && <CoachButton game={game} view={v} seat={me} disabled={spectator} />}
      </div>
      {showCounter && !readOnly && <Counter game={game} view={v} onClose={() => setShowCounter(false)} />}

      {/* Opponents */}
      {Array.from({ length: n }, (_, s) => s)
        .filter((s) => spectator || s !== me)
        .map((s) => {
          const rel = (s - me + n) % n
          const pos = seatPos(rel, n)
          const place = finishedPlace(s)
          const count = v.handCounts[s]
          const turn = update.toAct.includes(s) && phase === 'playing'
          const revealed = replay?.hands[s]
          return (
            <div key={s} className="seat" style={{ left: `${pos.x}%`, top: `${pos.y}%` }}>
              <div style={{ position: 'relative' }}>
                <Avatar name={seatName(room, s)} emoji={seatAvatar(room, s)} seat={s} turn={turn} ring={teamColor(s)} />
                {place >= 0 ? (
                  <span className="place">{t(PLACE_NAME[place])}</span>
                ) : (
                  <span className={`badge ${count <= (gd ? 6 : dz ? 2 : 3) ? 'warn' : ''}`}>{count}</span>
                )}
              </div>
              <span className="seat-name">{seatName(room, s)}</span>
              {dz && dz.landlord !== null && <span className={`tag ${dz.landlord === s ? 'tribute' : ''}`}>{t(dz.landlord === s ? '地主' : '农民')}</span>}
              {revealed ? (
                <div className="mini-cards revealed" style={{ ['--mini-w' as string]: '36px', maxWidth: n > 3 ? '30vw' : '38vw', flexWrap: 'wrap', rowGap: 4 }}>
                  {(query<CardCode[]>(game, { ...v, hand: revealed }, { type: 'arrange' }) ?? revealed).map((c, i) => (
                    <Card key={i} code={c} width={36} wild={levelOf?.(c).wild} />
                  ))}
                </div>
              ) : (
                count > 0 && (
                  <div className="mini-cards" style={{ ['--mini-w' as string]: '22px', opacity: 0.9 }}>
                    {Array.from({ length: Math.min(count, 5) }, (_, i) => (
                      <CardBack key={i} width={22} />
                    ))}
                  </div>
                )
              )}
            </div>
          )
        })}

      {dz && (
        <div className="act-bubble" style={{ left: '50%', top: 'calc(56px + var(--safe-t) + 40px)' }}>
          <div className="mini-cards" style={{ ['--mini-w' as string]: '34px' }}>
            {dz.kitty.length ? dz.kitty.map((c) => <Card key={c} code={c} width={34} />) : [0, 1, 2].map((i) => <CardBack key={i} width={34} />)}
          </div>
        </div>
      )}
      {dz &&
        phase === 'bidding' &&
        dz.bids.map((b, s) => {
          if (b === null) return null
          const rel = (s - me + n) % n
          const mine = rel === 0 && !spectator
          const pos = mine ? { x: 50, y: 58 } : seatPos(rel, n)
          const cx = mine ? pos.x : 50 + (pos.x - 50) * 0.55
          const cy = mine ? pos.y : 45 + (pos.y - 45) * 0.5
          return (
            <div key={`bid-${s}`} className="act-bubble" style={{ left: `${cx}%`, top: `${cy}%` }}>
              <div className="pass-tag" style={b ? { background: 'var(--accent)', color: 'var(--accent-ink)' } : undefined}>
                {b ? t('{n} 分', { n: b }) : t('不叫')}
              </div>
            </div>
          )
        })}

      {/* Played combos */}
      {v.table.map((tact, s) => {
        if (!tact) return null
        const rel = (s - me + n) % n
        const mine = rel === 0 && !spectator
        const pos = mine ? { x: 50, y: 58 } : seatPos(rel, n)
        const cx = mine ? pos.x : 50 + (pos.x - 50) * 0.52
        const cy = mine ? pos.y : 45 + (pos.y - 45) * 0.5
        const isTop = v.last?.[0] === s
        return (
          <div key={`${s}-${JSON.stringify(tact)}`} className="act-bubble" style={{ left: `${cx}%`, top: `${cy}%`, zIndex: isTop ? 14 : 12 }}>
            <ActView act={tact} game={game} mini={!isTop} />
          </div>
        )
      })}

      <AnimatePresence>
        {banner && (
          <motion.div
            key="banner"
            initial={{ scale: 0.3, opacity: 0, rotate: -8 }}
            animate={{ scale: 1, opacity: 1, rotate: 0 }}
            exit={{ scale: 1.6, opacity: 0 }}
            style={{
              position: 'absolute',
              left: '50%',
              top: '38%',
              transform: 'translate(-50%, -50%)',
              zIndex: 40,
              fontSize: 56,
              fontWeight: 900,
              color: '#fff',
              textShadow: '0 4px 24px rgba(255,80,80,.9), 0 0 2px #000',
              pointerEvents: 'none',
            }}
          >
            {banner}!
          </motion.div>
        )}
      </AnimatePresence>

      {gd && !readOnly && (
        <TributeFlights update={update} me={me} spectator={spectator} onReceived={onReceived} onAntiTribute={onAntiTribute} />
      )}

      {gd && (phase === 'tribute' || phase === 'return') && !readOnly && (
        <div className="chip" style={{ position: 'absolute', top: '30%', left: '50%', transform: 'translateX(-50%)', zIndex: 30, fontSize: 15 }}>
          {tributeMode
            ? phase === 'tribute'
              ? t('请进贡：选一张最大的牌（红桃级牌除外）')
              : t('请还贡：选一张 10 或以下的牌（都大于 10 时还最小的牌）')
            : phase === 'tribute'
              ? t('等待进贡…')
              : t('等待还贡…')}
        </div>
      )}

      {!readOnly && <EmoteBubbles pos={(s) => (s === me && !spectator ? { x: 50, y: 74 } : seatPos((s - me + n) % n, n))} />}

      {/* My area */}
      {!spectator && (
        <div className="bottom">
          {replay?.overlay}
          {!readOnly && (
            <CoachHint
              game={game}
              view={v}
              seat={me}
              active={myTurn}
              onAdopt={(a) => {
                const x = a as { type: string; combo?: Combo; card?: CardCode }
                if (x.type === 'play' && x.combo) {
                  setSelected(indicesOf(hand, x.combo.cards))
                  setHinted(x.combo)
                }
                else if ((x.type === 'tribute' || x.type === 'return') && x.card) setSelected(indicesOf(hand, [x.card]))
                else act(a)
              }}
            />
          )}
          {!readOnly && (
            <div className="action-bar">
              {dz && phase === 'bidding' && myTurn ? (
                <>
                  <button className="btn" onClick={() => act({ type: 'bid', points: 0 })}>
                    {t('不叫')}
                  </button>
                  {[1, 2, 3]
                    .filter((p) => p > dz.bid)
                    .map((p) => (
                      <button key={p} className="btn primary" onClick={() => act({ type: 'bid', points: p })}>
                        {t('{n} 分', { n: p })}
                      </button>
                    ))}
                </>
              ) : dz && phase === 'bidding' ? (
                <span className="chip muted">{t('等待 {name} 叫分…', { name: seatName(room, dz.bidTurn) })}</span>
              ) : tributeMode ? (
                <button
                  className="btn primary"
                  disabled={selected.size !== 1}
                  onClick={() => act({ type: phase === 'tribute' ? 'tribute' : 'return', card: hand[[...selected][0]] })}
                >
                  {t(phase === 'tribute' ? '进贡' : '还贡')}
                </button>
              ) : myTurn && phase === 'playing' ? (
                <>
                  <button className="btn" disabled={!v.last} onClick={() => act({ type: 'pass' })}>
                    {t('不出')}
                  </button>
                  <button className="btn" onClick={onHint}>
                    {t(hints.length ? '提示' : '要不起')}
                  </button>
                  <button className="btn primary" disabled={!matches.length} onClick={onPlay} style={{ minWidth: 96 }}>
                    {t('出牌')}
                  </button>
                </>
              ) : finishedPlace(me) >= 0 || phase === 'playing' ? (
                <span className="chip muted">
                  {finishedPlace(me) >= 0
                    ? t('你是{place}', { place: t(PLACE_NAME[finishedPlace(me)]) })
                    : t('等待 {name}…', { name: seatName(room, v.turn) })}
                </span>
              ) : null}
              {selected.size > 0 && (
                <button className="btn ghost small" onClick={() => setSelected(new Set())}>
                  {t('重选')}
                </button>
              )}
            </div>
          )}
          <div className="row" style={{ alignItems: 'flex-end', gap: 8 }}>
            <div className="col" style={{ alignItems: 'center', gap: 2, flex: 'none' }}>
              <Avatar name={seatName(room, me)} emoji={seatAvatar(room, me)} seat={me} turn={(myTurn || (readOnly && update.toAct.includes(me))) && phase === 'playing'} ring={teamColor(me)} />
              {dz && dz.landlord !== null && <span className={`tag ${dz.landlord === me ? 'tribute' : ''}`}>{t(dz.landlord === me ? '地主' : '农民')}</span>}
            </div>
            <div className="grow">
              <Hand
                cards={hand}
                selected={readOnly ? new Set() : selected}
                onChange={readOnly ? () => {} : setSelected}
                level={levelOf}
                single={Boolean(tributeMode)}
                disabled={tributeDisabled}
                glow={glow}
                dealt={readOnly ? 0 : dealt}
              />
            </div>
          </div>
        </div>
      )}

      {choose && (
        <Modal onClose={() => setChoose(null)}>
          <h3>{t('这手牌可以有多种出法')}</h3>
          <div className="col" style={{ marginTop: 14 }}>
            {choose.map((c, i) => (
              <button key={i} className="btn" onClick={() => play(c)} style={{ justifyContent: 'space-between' }}>
                <span>{comboName(t, game, c)}</span>
                <span className="muted">{c.kind === 'straight' || c.kind === 'straightFlush' ? t('到 {r}', { r: RANK_NAME(c.key) }) : ''}</span>
              </button>
            ))}
          </div>
        </Modal>
      )}

      {!readOnly && roundOver && roundResult && !update.outcome && (
        <Modal>
          <RoundSummary game={game} room={room} v={v} />
          <div className="row" style={{ justifyContent: 'flex-end', marginTop: 18 }}>
            {update.toAct.includes(me) && !spectator ? (
              <button className="btn primary" onClick={() => act({ type: 'next' })}>
                {t('继续下一局')}
              </button>
            ) : (
              <span className="muted">{t('等待其他玩家…')}</span>
            )}
          </div>
        </Modal>
      )}

      {!readOnly && update.outcome && (
        <Modal>
          <MatchSummary game={game} room={room} v={v} scores={update.outcome.scores.map(Number)} me={me} />
          <MatchOverActions isHost={isHost} send={send} />
        </Modal>
      )}
    </div>
  )
}

export function MatchOverActions({ isHost, send }: { isHost: boolean; send: (m: never) => void }) {
  const t = useT()
  const leave = useSession((s) => s.leave)
  const mode = useSession((s) => s.mode)
  return (
    <div className="row wrap" style={{ justifyContent: 'flex-end', marginTop: 18 }}>
      <button className="btn ghost" onClick={leave}>
        {t(mode === 'remote' ? '离开房间' : '退出到首页')}
      </button>
      <button className="btn" onClick={() => window.dispatchEvent(new CustomEvent('playcard:replay'))}>
        {t('回放与复盘')}
      </button>
      {isHost && (
        <>
          <button className="btn" onClick={() => send({ type: 'stop' } as never)}>
            {t('返回大厅')}
          </button>
          <button className="btn primary" onClick={() => send({ type: 'start' } as never)}>
            {t('再来一场')}
          </button>
        </>
      )}
    </div>
  )
}

function RoundSummary({ game, room, v }: { game: string; room: RoomInfo; v: View }) {
  const t = useT()
  if (game === 'doudizhu') {
    const r = (v as unknown as DdzView).lastResult!
    return (
      <div className="col">
        <h2>{t(r.landlordWon ? '地主获胜' : '农民获胜')}</h2>
        <div className="muted">
          {t('叫分 {b} · 炸弹 {n} · 倍数 ×{m}', { b: r.bid, n: r.bombs, m: r.multiplier })}
          {r.spring && <span className="tag tribute" style={{ marginLeft: 8 }}>{t(r.landlordWon ? '春天' : '反春')}</span>}
        </div>
        <div className="col" style={{ gap: 8, marginTop: 8 }}>
          {r.deltas.map((d, s) => (
            <div key={s} className="row" style={{ gap: 10 }}>
              <span className="tag" style={{ minWidth: 44, textAlign: 'center' }}>
                {t(s === r.landlord ? '地主' : '农民')}
              </span>
              <b style={{ minWidth: 80 }}>{seatName(room, s)}</b>
              <span style={{ color: d >= 0 ? 'var(--ok)' : 'var(--danger)', minWidth: 36 }}>{d > 0 ? `+${d}` : d}</span>
              <div className="mini-cards" style={{ ['--mini-w' as string]: '26px' }}>
                {r.leftovers[s].slice(0, 14).map((c, k) => (
                  <Card key={k} code={c} width={26} />
                ))}
              </div>
            </div>
          ))}
        </div>
      </div>
    )
  }
  if (game === 'guandan') {
    const r = (v as GuandanView).lastResult!
    return (
      <div className="col">
        <h2>{t('{team} 获胜 · 升 {n} 级', { team: t(r.winnerTeam === 0 ? '南北队' : '东西队'), n: r.upgrade })}</h2>
        <div className="muted">
          {t('南北')} {RANK_NAME(r.levelsBefore[0])} → {RANK_NAME(r.levelsAfter[0])} · {t('东西')} {RANK_NAME(r.levelsBefore[1])} →{' '}
          {RANK_NAME(r.levelsAfter[1])}
        </div>
        <Ranking room={room} ranking={r.ranking} leftovers={r.leftovers} />
      </div>
    )
  }
  const r = (v as ZsyView).lastResult!
  return (
    <div className="col">
      <h2>{t('第 {r} 局结束', { r: (v as ZsyView).round })}</h2>
      <Ranking room={room} ranking={r.ranking} leftovers={r.leftovers} deltas={r.deltas.map(Number)} />
    </div>
  )
}

function Ranking({ room, ranking, leftovers, deltas }: { room: RoomInfo; ranking: number[]; leftovers: CardCode[][]; deltas?: number[] }) {
  const t = useT()
  return (
    <div className="col" style={{ gap: 8, marginTop: 8 }}>
      {ranking.map((s, i) => (
        <div key={s} className="row" style={{ gap: 10 }}>
          <span className="tag" style={{ minWidth: 44, textAlign: 'center' }}>
            {t(PLACE_NAME[i])}
          </span>
          <b style={{ minWidth: 80 }}>{seatName(room, s)}</b>
          {deltas && <span style={{ color: deltas[s] >= 0 ? 'var(--ok)' : 'var(--danger)', minWidth: 36 }}>{deltas[s] > 0 ? `+${deltas[s]}` : deltas[s]}</span>}
          <div className="mini-cards" style={{ ['--mini-w' as string]: '26px' }}>
            {leftovers[s].slice(0, 14).map((c, k) => (
              <Card key={k} code={c} width={26} />
            ))}
          </div>
        </div>
      ))}
    </div>
  )
}

function MatchSummary({ game, room, v, scores, me }: { game: string; room: RoomInfo; v: View; scores: number[]; me: number }) {
  const t = useT()
  useEffect(() => {
    if (scores[me] > 0) sfx.win()
  }, [scores, me])
  if (game === 'guandan') {
    const phase = (v as GuandanView).phase
    const w = phase.type === 'matchOver' ? phase.winner : 0
    return (
      <div className="col">
        <div style={{ fontSize: 44, textAlign: 'center' }}>{scores[me] > 0 ? '🏆' : '🤝'}</div>
        <h2 style={{ textAlign: 'center' }}>{t('{team} 过 A 夺冠！', { team: t(w === 0 ? '南北队' : '东西队') })}</h2>
        <div className="muted" style={{ textAlign: 'center' }}>
          {[w, w + 2].map((s) => seatName(room, s)).join(' & ')}
        </div>
      </div>
    )
  }
  const order = scores.map((sc, s) => [s, sc]).sort((a, b) => b[1] - a[1])
  return (
    <div className="col">
      <div style={{ fontSize: 44, textAlign: 'center' }}>{order[0][0] === me ? '🏆' : '🃏'}</div>
      <h2 style={{ textAlign: 'center' }}>{t('比赛结束')}</h2>
      {order.map(([s, sc], i) => (
        <div key={s} className="row" style={{ justifyContent: 'space-between' }}>
          <span>
            {i + 1}. {seatName(room, s)}
          </span>
          <b>{sc > 0 ? `+${sc}` : sc}</b>
        </div>
      ))}
    </div>
  )
}
