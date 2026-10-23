// Texas Hold'em table. Legal bet ranges come from the engine (`view.legal`).
// With `replay` set it renders read-only with every hole card revealed.
import { useEffect, useRef, useState } from 'react'
import { motion } from 'framer-motion'
import type { Card as CardCode } from '../generated/Card'
import type { GameUpdate } from '../generated/GameUpdate'
import type { HoldemView } from '../generated/HoldemView'
import type { HoldemAction } from '../generated/HoldemAction'
import type { RoomInfo } from '../generated/RoomInfo'
import { useSession } from '../engine/store'
import { useT } from '../engine/i18n'
import { Card, CardBack } from '../ui/Card'
import { Avatar, Modal } from '../ui/common'
import { sfx } from '../ui/sfx'
import { MatchOverActions, type ReplayProps } from './ClimbingTable'
import { CoachButton, CoachHint, EmoteBubbles, EmoteButton, seatAvatar, seatName, TableMenu } from './shared'
import { HandRankings } from './HandRankings'
import type { ReactNode } from 'react'

type T = ReturnType<typeof useT>

const AUTO_NEXT_S = 12

const STREET: Record<string, string> = { preflop: '翻牌前', flop: '翻牌', turn: '转牌', river: '河牌', showdown: '摊牌' }

const HAND_NAMES = ['高牌', '一对', '两对', '三条', '顺子', '同花', '葫芦', '四条', '同花顺', '皇家同花顺']

export function fmt(n: number) {
  return n >= 10000 ? `${(n / 1000).toFixed(n % 1000 === 0 ? 0 : 1)}k` : String(n)
}

export function actionLabel(t: T, a: HoldemAction, amount: number): string {
  switch (a.type) {
    case 'fold':
      return t('弃牌')
    case 'check':
      return t('过牌')
    case 'call':
      return t('跟注')
    case 'raise':
      return t('加注 {n}', { n: fmt(amount || a.to) })
    case 'allIn':
      return t('全下')
    case 'next':
      return t('继续')
  }
}

function seatPos(rel: number, n: number) {
  const theta = ((90 - (rel * 360) / n) * Math.PI) / 180
  return { x: 50 + 44 * Math.cos(theta), y: 47 + 31 * Math.sin(theta) }
}

function Chips({ amount }: { amount: number }) {
  return (
    <span className="chip" style={{ padding: '3px 10px', gap: 5, fontWeight: 700 }}>
      <span style={{ width: 12, height: 12, borderRadius: 6, background: 'radial-gradient(circle at 35% 35%, #ffe08a, #e0a000)', boxShadow: '0 0 0 2px #fff3' }} />
      {fmt(amount)}
    </span>
  )
}

export function HoldemTable({ update, room, replay }: { update: GameUpdate; room: RoomInfo; replay?: ReplayProps }) {
  const t = useT()
  const act = useSession((s) => s.act)
  const send = useSession((s) => s.send)
  const isHost = useSession((s) => s.isHost)
  const v = update.view as unknown as HoldemView
  const readOnly = Boolean(replay)
  const n = v.players.length
  const me = v.me ?? 0
  const spectator = v.me === null
  const legal = readOnly ? null : v.legal
  const phase = v.phase.type
  const [raiseTo, setRaiseTo] = useState(0)
  const lastSeq = useRef(update.seq)
  const hole = (s: number): CardCode[] => (replay ? replay.hands[s] ?? [] : v.players[s].hole)

  useEffect(() => {
    if (legal?.minRaiseTo != null) setRaiseTo(Number(legal.minRaiseTo))
  }, [legal?.minRaiseTo, update.seq])

  useEffect(() => {
    if (update.seq === lastSeq.current || readOnly) return
    lastSeq.current = update.seq
    for (const e of update.events as Array<{ type: string }>) {
      if (e.type === 'acted') sfx.chip()
    }
    if (legal) sfx.turn()
  }, [update.seq, update.events, legal, readOnly])

  // Between hands: count down to the next hand, but stop as soon as the player
  // touches anything — they may want to study the showdown.
  const needNext = !readOnly && phase === 'handOver' && update.toAct.includes(me) && !spectator
  const [paused, setPaused] = useState(false)
  const [left, setLeft] = useState(AUTO_NEXT_S)
  useEffect(() => {
    setPaused(false)
    setLeft(AUTO_NEXT_S)
  }, [v.handNo])
  useEffect(() => {
    if (!needNext || paused) return
    const stop = () => setPaused(true)
    // Mouse events too: not every engine/automation emits pointer events for a mouse.
    const events = ['pointermove', 'pointerdown', 'mousemove', 'mousedown', 'keydown', 'wheel', 'touchstart'] as const
    // Ignore the first instants so the click that ended the hand doesn't count.
    const arm = setTimeout(() => events.forEach((e) => window.addEventListener(e, stop, { once: true })), 400)
    const tick = setInterval(() => setLeft((l) => Math.max(0, l - 1)), 1000)
    return () => {
      clearTimeout(arm)
      clearInterval(tick)
      events.forEach((e) => window.removeEventListener(e, stop))
    }
  }, [needNext, paused])
  useEffect(() => {
    if (needNext && !paused && left === 0) act({ type: 'next' })
  }, [needNext, paused, left, act])
  const [showRankings, setShowRankings] = useState(false)

  const lastAct = (s: number) => {
    for (let i = v.log.length - 1; i >= 0; i--) {
      const e = v.log[i]
      if (e.seat === s && e.street === v.street) return actionLabel(t, e.action, Number(e.amount))
    }
    return null
  }
  const result = phase !== 'betting' ? v.lastResult : null
  const winners = new Set(result?.pots.flatMap((p) => p.winners) ?? [])
  const pot = Number(v.pot)
  const handName = (zh: string) => (HAND_NAMES.includes(zh) ? t(zh) : zh)

  const minTo = legal?.minRaiseTo != null ? Number(legal.minRaiseTo) : null
  const maxTo = legal ? Number(legal.maxRaiseTo) : 0
  const potBet = (frac: number) => {
    if (minTo == null) return 0
    const to = Number(v.currentBet) + Math.round(frac * (pot + Number(legal!.toCall)))
    return Math.max(minTo, Math.min(maxTo, to))
  }

  return (
    <div className="table-screen">
      <div className="topbar" style={readOnly ? { top: 'calc(64px + var(--safe-t))' } : undefined}>
        {!readOnly && <TableMenu />}
        <span className="chip" style={{ fontWeight: 700 }}>
          {t('德州扑克')}
        </span>
        <span className="chip">
          {t('第 {n} 手 · 盲注 {sb}/{bb}', { n: v.handNo, sb: fmt(Number(v.blinds[0])), bb: fmt(Number(v.blinds[1])) })}
        </span>
        <div className="grow" />
        <button className="btn small" onClick={() => setShowRankings(true)}>
          {t('牌型')}
        </button>
        {!readOnly && <EmoteButton />}
        {!readOnly && <CoachButton game="texas-holdem" view={v} seat={me} disabled={spectator || !legal} />}
      </div>

      <div
        style={{
          position: 'absolute',
          left: '8%',
          right: '8%',
          top: '16%',
          bottom: '26%',
          borderRadius: '50% / 50%',
          border: '10px solid var(--rail)',
          boxShadow: 'inset 0 0 40px rgba(0,0,0,.35), 0 10px 40px rgba(0,0,0,.35)',
          background: 'radial-gradient(ellipse at center, rgba(255,255,255,.06), transparent 70%)',
        }}
      />

      <div className="col" style={{ position: 'absolute', left: '50%', top: '44%', transform: 'translate(-50%,-50%)', alignItems: 'center', zIndex: 5 }}>
        <div className="row" style={{ gap: 6 }}>
          {Array.from({ length: 5 }, (_, i) => {
            const c = v.board[i]
            return c ? (
              <motion.div key={c} initial={{ rotateY: 90, opacity: 0 }} animate={{ rotateY: 0, opacity: 1 }} transition={{ delay: i * 0.08 }}>
                <Card code={c} width="calc(var(--card-w) * 0.85)" />
              </motion.div>
            ) : (
              <div key={i} style={{ width: 'calc(var(--card-w) * 0.85)', aspectRatio: '100/140', borderRadius: 8, border: '2px dashed rgba(255,255,255,.18)' }} />
            )
          })}
        </div>
        <div className="row">
          <Chips amount={pot} />
          <span className="chip muted">{t(STREET[v.street])}</span>
        </div>
      </div>

      {v.players.map((p, s) => {
        if (s === me && !spectator) return null
        const rel = (s - me + n) % n
        const pos = seatPos(rel, n)
        const betPos = { x: 50 + (pos.x - 50) * 0.62, y: 47 + (pos.y - 47) * 0.58 }
        const label = lastAct(s)
        const cards = hole(s)
        return (
          <div key={s}>
            <div className="seat" style={{ left: `${pos.x}%`, top: `${pos.y}%`, opacity: p.folded || p.busted ? 0.45 : 1 }}>
              <div style={{ position: 'relative' }}>
                <Avatar name={seatName(room, s)} emoji={seatAvatar(room, s)} seat={s} turn={v.turn === s} ring={winners.has(s) ? 'var(--gold)' : undefined} />
                {v.button === s && (
                  <span className="badge" style={{ left: -10, right: 'auto' }}>
                    D
                  </span>
                )}
              </div>
              <span className="seat-name">{seatName(room, s)}</span>
              <span className="muted" style={{ fontSize: 12, fontWeight: 700 }}>
                {p.busted ? t('出局') : p.allIn ? t('全下') : fmt(Number(p.stack))}
              </span>
              {!p.busted && (!p.folded || readOnly) && (
                <div className="row" style={{ gap: 2 }}>
                  {cards.length ? cards.map((c) => <Card key={c} code={c} width={34} />) : [0, 1].map((i) => <CardBack key={i} width={26} />)}
                </div>
              )}
              {result?.shown[s] && <span className="tag">{handName(result.shown[s]![1])}</span>}
            </div>
            {(Number(p.bet) > 0 || label) && (
              <div className="act-bubble col" style={{ left: `${betPos.x}%`, top: `${betPos.y}%`, alignItems: 'center', gap: 3 }}>
                {Number(p.bet) > 0 && <Chips amount={Number(p.bet)} />}
                {label && <span className="tag">{label}</span>}
              </div>
            )}
          </div>
        )
      })}

      {!readOnly && <EmoteBubbles pos={(s) => (s === me && !spectator ? { x: 50, y: 74 } : seatPos((s - me + n) % n, n))} />}

      {!spectator && (
        <div className="bottom" style={{ alignItems: 'center' }}>
          {replay?.overlay}
          {Number(v.players[me].bet) > 0 && <Chips amount={Number(v.players[me].bet)} />}
          <div className="row" style={{ gap: 14, alignItems: 'flex-end' }}>
            <div className="col" style={{ alignItems: 'center', gap: 2 }}>
              <div style={{ position: 'relative' }}>
                <Avatar name={seatName(room, me)} emoji={seatAvatar(room, me)} seat={me} turn={v.turn === me} ring={winners.has(me) ? 'var(--gold)' : undefined} />
                {v.button === me && (
                  <span className="badge" style={{ left: -10, right: 'auto' }}>
                    D
                  </span>
                )}
              </div>
              <b style={{ fontSize: 14 }}>{fmt(Number(v.players[me].stack))}</b>
            </div>
            <div className="row" style={{ gap: 6 }}>
              {hole(me).map((c, i) => (
                <motion.div key={c} initial={{ y: 30, opacity: 0, rotate: i ? 6 : -6 }} animate={{ y: 0, opacity: v.players[me].folded ? 0.45 : 1, rotate: i ? 4 : -4 }}>
                  <Card code={c} width="calc(var(--card-w) * 1.15)" />
                </motion.div>
              ))}
            </div>
            {result?.shown[me] && <span className="tag">{handName(result.shown[me]![1])}</span>}
          </div>
          <CoachHint game="texas-holdem" view={v} seat={me} active={Boolean(legal)} onAdopt={(a) => act(a)} />
          {legal ? (
            <div className="panel col" style={{ padding: 10, gap: 8, width: 'min(640px, 100%)' }}>
              {minTo != null && (
                <div className="row" style={{ gap: 8 }}>
                  <input
                    type="range"
                    min={minTo}
                    max={maxTo}
                    step={Math.max(1, Number(v.blinds[0]))}
                    value={raiseTo}
                    onChange={(e) => setRaiseTo(Number(e.target.value))}
                    className="grow"
                    style={{ padding: 0, minHeight: 28, accentColor: 'var(--accent)' }}
                  />
                  {(
                    [
                      ['½池', 0.5],
                      ['¾池', 0.75],
                      ['满池', 1],
                    ] as const
                  ).map(([l, f]) => (
                    <button key={l} className="btn small" onClick={() => setRaiseTo(potBet(f))}>
                      {t(l)}
                    </button>
                  ))}
                </div>
              )}
              <div className="action-bar">
                <button className="btn danger" onClick={() => act({ type: 'fold' })}>
                  {t('弃牌')}
                </button>
                {legal.canCheck ? (
                  <button className="btn" onClick={() => act({ type: 'check' })}>
                    {t('过牌')}
                  </button>
                ) : (
                  <button className="btn" onClick={() => act({ type: 'call' })}>
                    {t('跟注 {n}', { n: fmt(Number(legal.toCall)) })}
                  </button>
                )}
                {minTo != null && (
                  <button className="btn primary" onClick={() => act(raiseTo >= maxTo ? { type: 'allIn' } : { type: 'raise', to: raiseTo })}>
                    {raiseTo >= maxTo
                      ? t('全下')
                      : t(Number(v.currentBet) > 0 ? '加注到 {n}' : '下注 {n}', { n: fmt(raiseTo) })}
                  </button>
                )}
              </div>
            </div>
          ) : (
            !readOnly &&
            phase === 'betting' && (
              <span className="chip muted">
                {t(v.players[me].busted ? '你已出局，可继续观战' : v.players[me].folded ? '已弃牌' : '等待其他玩家…')}
              </span>
            )
          )}
        </div>
      )}

      {result && phase === 'handOver' && (
        <HandSummary
          v={v}
          room={room}
          me={spectator ? null : me}
          footer={
            needNext ? (
              <div className="row" style={{ justifyContent: 'flex-end', gap: 10 }}>
                <span className="muted" style={{ fontSize: 13 }}>
                  {paused ? t('已暂停自动继续') : t('{n} 秒后自动进入下一手（动一下鼠标即可暂停）', { n: left })}
                </span>
                <button className="btn small primary" onClick={() => act({ type: 'next' })}>
                  {t('下一手')}
                </button>
              </div>
            ) : null
          }
        />
      )}

      {showRankings && (
        <Modal onClose={() => setShowRankings(false)}>
          <h3 style={{ marginBottom: 10 }}>{t('牌型大小')}</h3>
          <HandRankings />
          <div className="row" style={{ justifyContent: 'flex-end', marginTop: 12 }}>
            <button className="btn" onClick={() => setShowRankings(false)}>
              {t('好的')}
            </button>
          </div>
        </Modal>
      )}

      {!readOnly && update.outcome && (
        <Modal>
          <div style={{ fontSize: 44, textAlign: 'center' }}>{update.outcome.ranking[0] === me ? '🏆' : '♠'}</div>
          <h2 style={{ textAlign: 'center' }}>{t('比赛结束 · 共 {n} 手', { n: v.handNo })}</h2>
          <div className="col" style={{ marginTop: 12 }}>
            {update.outcome.ranking.map((s, i) => (
              <div key={s} className="row" style={{ justifyContent: 'space-between' }}>
                <span>
                  {i + 1}. {seatName(room, s)}
                </span>
                <b style={{ color: Number(update.outcome!.scores[s]) >= 0 ? 'var(--ok)' : 'var(--danger)' }}>
                  {Number(update.outcome!.scores[s]) > 0 ? '+' : ''}
                  {fmt(Number(update.outcome!.scores[s]))}
                </b>
              </div>
            ))}
          </div>
          <MatchOverActions isHost={isHost} send={send} />
        </Modal>
      )}
    </div>
  )
}

/** End-of-hand summary: who won what and why, every shown hand with its best five. */
function HandSummary({ v, room, me, footer }: { v: HoldemView; room: RoomInfo; me: number | null; footer: ReactNode }) {
  const t = useT()
  const r = v.lastResult!
  const handName = (zh: string) => (HAND_NAMES.includes(zh) ? t(zh) : zh)
  const showdown = r.shown.some(Boolean)
  const won = (s: number) => r.pots.some((p) => p.winners.includes(s))
  const mainWinners = r.pots[0]?.winners ?? []

  let verdict = ''
  if (me !== null && me < r.net.length) {
    const net = Number(r.net[me])
    const mine = r.shown[me]
    const foldEntry = v.log.find((e) => e.seat === me && e.action.type === 'fold')
    if (foldEntry) verdict = t('你在{street}弃牌（{net}）', { street: t(STREET[foldEntry.street]), net: fmt(net) })
    else if (!showdown && won(me)) verdict = t('其他人都弃牌了，你赢得底池 +{n}', { n: fmt(net) })
    else if (mine && won(me)) verdict = t('你以{hand}赢下 +{n}', { hand: handName(mine[1]), n: fmt(net) })
    else if (mine && mainWinners.length) {
      const w = mainWinners[0]
      verdict = t('你的{mine}输给了{who}的{theirs}（{net}）', {
        mine: handName(mine[1]),
        who: seatName(room, w),
        theirs: handName(r.shown[w]?.[1] ?? ''),
        net: fmt(net),
      })
    }
  }
  if (!verdict && !showdown && mainWinners.length) verdict = t('{who} 在其他人弃牌后赢得底池', { who: seatName(room, mainWinners[0]) })

  return (
    <div className="panel col hand-summary" style={{ position: 'absolute', top: 'calc(56px + var(--safe-t))', left: '50%', transform: 'translateX(-50%)', padding: '12px 16px', zIndex: 50, width: 'min(560px, 94vw)', maxHeight: '64vh', overflow: 'auto', gap: 8 }}>
      {verdict && <b style={{ fontSize: 16 }}>{verdict}</b>}
      {r.pots.map((p, i) => (
        <div key={i} className="row" style={{ justifyContent: 'space-between', gap: 12, fontSize: 14 }}>
          <span>
            {r.pots.length > 1 ? t(i === 0 ? '主池' : '边池 {n}', { n: i }) + ' · ' : ''}
            {t('{who} 赢得 {n}', { who: p.winners.map((w) => seatName(room, w)).join(', '), n: fmt(Number(p.amount)) })}
          </span>
          {p.handName && <span className="tag">{handName(p.handName)}</span>}
        </div>
      ))}
      {showdown && (
        <div className="col" style={{ gap: 6, marginTop: 4 }}>
          {r.shown.map((sh, s) => {
            if (!sh) return null
            const best = new Set(r.best?.[s] ?? [])
            const net = Number(r.net[s])
            return (
              <div key={s} className="row wrap" style={{ gap: 8, padding: '6px 8px', borderRadius: 10, background: won(s) ? 'rgba(242,193,78,.14)' : 'transparent' }}>
                <b style={{ minWidth: 70 }}>{seatName(room, s)}</b>
                <div className="row" style={{ gap: 2 }}>
                  {sh[0].map((c) => (
                    <div key={c} style={{ opacity: best.size && !best.has(c) ? 0.3 : 1 }}>
                      <Card code={c} width={30} />
                    </div>
                  ))}
                </div>
                <span className="muted">+</span>
                <div className="row" style={{ gap: 2 }}>
                  {r.board.map((c) => (
                    <div key={c} style={{ opacity: best.has(c) ? 1 : 0.3 }}>
                      <Card code={c} width={26} />
                    </div>
                  ))}
                </div>
                <span className="tag">{handName(sh[1])}</span>
                <span style={{ marginLeft: 'auto', fontWeight: 700, color: net >= 0 ? 'var(--ok)' : 'var(--danger)' }}>
                  {net > 0 ? '+' : ''}
                  {fmt(net)}
                </span>
              </div>
            )
          })}
          <div className="muted" style={{ fontSize: 12 }}>
            {t('半透明的牌不在该玩家的最佳五张里。')}
          </div>
        </div>
      )}
      {footer}
    </div>
  )
}
