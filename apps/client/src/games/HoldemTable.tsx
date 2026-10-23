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
import { CoachButton, seatName, TableMenu } from './shared'

type T = ReturnType<typeof useT>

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

  // Auto-continue between hands.
  const needNext = !readOnly && phase === 'handOver' && update.toAct.includes(me) && !spectator
  useEffect(() => {
    if (!needNext) return
    const timer = setTimeout(() => act({ type: 'next' }), 6000)
    return () => clearTimeout(timer)
  }, [needNext, act, update.seq])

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
                <Avatar name={seatName(room, s)} seat={s} turn={v.turn === s} ring={winners.has(s) ? 'var(--gold)' : undefined} />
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

      {!spectator && (
        <div className="bottom" style={{ alignItems: 'center' }}>
          {replay?.overlay}
          {Number(v.players[me].bet) > 0 && <Chips amount={Number(v.players[me].bet)} />}
          <div className="row" style={{ gap: 14, alignItems: 'flex-end' }}>
            <div className="col" style={{ alignItems: 'center', gap: 2 }}>
              <div style={{ position: 'relative' }}>
                <Avatar name={seatName(room, me)} seat={me} turn={v.turn === me} ring={winners.has(me) ? 'var(--gold)' : undefined} />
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
        <div className="panel" style={{ position: 'absolute', top: '22%', left: '50%', transform: 'translateX(-50%)', padding: '12px 18px', zIndex: 50, minWidth: 260 }}>
          {result.pots.map((p, i) => (
            <div key={i} className="row" style={{ justifyContent: 'space-between', gap: 16 }}>
              <span>
                {t('{who} 赢得 {n}', { who: p.winners.map((w) => seatName(room, w)).join(', '), n: fmt(Number(p.amount)) })}
              </span>
              {p.handName && <span className="tag">{handName(p.handName)}</span>}
            </div>
          ))}
          {needNext && (
            <div className="row" style={{ justifyContent: 'flex-end', marginTop: 8 }}>
              <button className="btn small primary" onClick={() => act({ type: 'next' })}>
                {t('下一手')}
              </button>
            </div>
          )}
        </div>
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
