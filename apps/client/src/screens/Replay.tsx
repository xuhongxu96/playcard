// Replay & review of a finished match: step through every action with all
// hands face up; at each of your decisions compare with the Master AI.
import { useEffect, useMemo, useState } from 'react'
import type { Card as CardCode } from '../generated/Card'
import type { Combo } from '../generated/Combo'
import type { GameUpdate } from '../generated/GameUpdate'
import type { RoomInfo } from '../generated/RoomInfo'
import { useT } from '../engine/i18n'
import { deleteReplay, type SavedReplay } from '../engine/replays'
import { botSuggest, catalog, createReplayer, type Frame } from '../engine/wasm'
import { ClimbingTable } from '../games/ClimbingTable'
import { actionText } from '../games/shared'
import { setAgreement } from '../engine/stats'
import { HoldemTable } from '../games/HoldemTable'
import { GAME_BLURB } from '../games/labels'

type T = ReturnType<typeof useT>

const describe = (t: T, game: string, a: unknown) => actionText(t, game, a)

function samePlay(a: unknown, b: unknown): boolean {
  const x = a as { type: string; combo?: Combo }
  const y = b as { type: string; combo?: Combo }
  if (x.combo && y.combo) {
    return x.combo.kind === y.combo.kind && x.combo.key === y.combo.key && x.combo.cards.length === y.combo.cards.length
  }
  return JSON.stringify(a) === JSON.stringify(b)
}

/** Continuing to the next deal / hand is not a decision worth reviewing. */
const isDecision = (next: Frame['next'], seat: number) => next != null && next.seat === seat && (next.action as { type?: string }).type !== 'next'

export function Replay({ saved, onBack }: { saved: SavedReplay; onBack: () => void }) {
  const t = useT()
  // Create and free the WASM replayer in one effect (StrictMode-safe).
  const [replayer, setReplayer] = useState<ReturnType<typeof createReplayer> | null>(null)
  const [failed, setFailed] = useState(false)
  useEffect(() => {
    let r: ReturnType<typeof createReplayer>
    try {
      r = createReplayer(saved.data)
    } catch {
      setFailed(true)
      return
    }
    setReplayer(r)
    return () => {
      setReplayer(null)
      r.free()
    }
  }, [saved])
  if (failed)
    return (
      <div className="screen" style={{ display: 'grid', placeItems: 'center' }}>
        <div className="panel col" style={{ padding: 20, maxWidth: 420, alignItems: 'center', textAlign: 'center' }}>
          <div>{t('这份回放无法打开（数据可能损坏或与当前引擎不兼容）。')}</div>
          <div className="row">
            <button className="btn" onClick={onBack}>
              ← {t('返回')}
            </button>
            <button
              className="btn"
              onClick={() => {
                deleteReplay(saved.id)
                onBack()
              }}
            >
              {t('删除这份回放')}
            </button>
          </div>
        </div>
      </div>
    )
  if (!replayer) return null
  return <ReplayView saved={saved} onBack={onBack} replayer={replayer} />
}

function ReplayView({ saved, onBack, replayer }: { saved: SavedReplay; onBack: () => void; replayer: ReturnType<typeof createReplayer> }) {
  const t = useT()
  const game = saved.data.game
  const [pos, setPos] = useState(0)
  const [viewer, setViewer] = useState<number>(saved.seat ?? 0)
  const [playing, setPlaying] = useState(false)
  const [suggestion, setSuggestion] = useState<unknown | null>(null)
  // 分析本局: compare every decision of mine with the Master AI, a few per tick.
  const [analysis, setAnalysis] = useState<{ done: number; total: number; same: number } | null>(null)
  const analyze = () => {
    const mine: number[] = []
    for (let p = 0; p < replayer.len; p++) if (isDecision(replayer.frame(p, viewer).next, viewer)) mine.push(p)
    let i = 0
    let same = 0
    setAnalysis({ done: 0, total: mine.length, same: 0 })
    const step = () => {
      const end = Math.min(mine.length, i + 2)
      for (; i < end; i++) {
        const f = replayer.frame(mine[i], viewer)
        try {
          if (samePlay(botSuggest(game, f.view, viewer, 'master'), f.next!.action)) same++
        } catch {
          /* skip undecidable positions */
        }
      }
      setAnalysis({ done: i, total: mine.length, same })
      if (i < mine.length) setTimeout(step, 0)
      else if (mine.length) setAgreement(saved.id, same / mine.length)
    }
    setTimeout(step, 0)
  }
  const frame: Frame = useMemo(() => replayer.frame(pos, viewer), [replayer, pos, viewer])

  useEffect(() => {
    if (!playing) return
    if (pos >= replayer.len) {
      setPlaying(false)
      return
    }
    const timer = setTimeout(() => setPos((p) => Math.min(replayer.len, p + 1)), 700)
    return () => clearTimeout(timer)
  }, [playing, pos, replayer.len])

  // Review: what would the Master AI do at my decision?
  const myDecision = isDecision(frame.next, viewer)
  useEffect(() => {
    setSuggestion(null)
    if (!myDecision || playing) return
    const timer = setTimeout(() => {
      try {
        setSuggestion(botSuggest(game, frame.view, viewer, 'master'))
      } catch {
        setSuggestion(null)
      }
    }, 50)
    return () => clearTimeout(timer)
  }, [myDecision, frame, game, viewer, playing])

  const meta = catalog().find((g) => g.id === game)!
  const room: RoomInfo = {
    name: '',
    game: meta,
    options: saved.data.options,
    seats: saved.names.map((name) => ({ kind: { type: 'human' }, occupant: null, name, connected: true })),
    started: true,
    host: 0,
    clients: [],
  }
  const update: GameUpdate = {
    seq: pos,
    game,
    seat: viewer,
    view: frame.view as never,
    events: [],
    toAct: frame.toAct,
    outcome: null,
    actor: null,
    replay: null,
  }
  const prevMarker = [...replayer.markers].reverse().find((m) => m < pos) ?? 0
  const nextMarker = replayer.markers.find((m) => m > pos) ?? replayer.len
  const nextMine = () => {
    for (let p = pos + 1; p < replayer.len; p++) {
      if (isDecision(replayer.frame(p, viewer).next, viewer)) return p
    }
    return replayer.len
  }

  const overlay = myDecision ? (
    <div className="panel row wrap" style={{ padding: '8px 12px', gap: 10, alignSelf: 'center', fontSize: 14 }}>
      <span>
        {t('你的选择')}: <b>{describe(t, game, frame.next!.action)}</b>
      </span>
      <span className="muted">|</span>
      <span>
        {t('大师 AI')}: <b>{suggestion ? describe(t, game, suggestion) : t('分析中…')}</b>
      </span>
      {suggestion != null && (
        <span className="tag" style={{ background: samePlay(suggestion, frame.next!.action) ? 'var(--ok)' : 'var(--accent)', color: '#1b1b1b' }}>
          {samePlay(suggestion, frame.next!.action) ? t('一致') : t('有分歧')}
        </span>
      )}
    </div>
  ) : frame.next ? (
    <div className="chip" style={{ alignSelf: 'center' }}>
      {t('下一步')}: {saved.names[frame.next.seat]} · {describe(t, game, frame.next.action)}
    </div>
  ) : null

  const replay = { hands: frame.hands as CardCode[][], overlay }

  return (
    <div style={{ position: 'absolute', inset: 0, display: 'flex', flexDirection: 'column', background: 'var(--felt-3)' }}>
      <div className="panel row wrap replay-bar" style={{ margin: 'calc(8px + var(--safe-t)) 10px 0', padding: '6px 10px', gap: 6, zIndex: 70 }}>
        <button className="btn small" onClick={onBack}>
          ← {t('返回')}
        </button>
        <b style={{ marginRight: 6 }}>
          {t(GAME_BLURB[game]?.title ?? game)} · {t('回放')}
        </b>
        <button className="btn small" onClick={() => setPos(prevMarker)} title={t('上一局')}>
          ⏮
        </button>
        <button className="btn small" onClick={() => setPos((p) => Math.max(0, p - 1))}>
          ◀
        </button>
        <button className="btn small primary" onClick={() => setPlaying((x) => !x)}>
          {playing ? '❚❚' : '▶'}
        </button>
        <button className="btn small" onClick={() => setPos((p) => Math.min(replayer.len, p + 1))}>
          ▶|
        </button>
        <button className="btn small" onClick={() => setPos(nextMarker)} title={t('下一局')}>
          ⏭
        </button>
        <button className="btn small" onClick={() => setPos(nextMine())}>
          {t('下一个我的决策')}
        </button>
        <input
          type="range"
          className="grow"
          min={0}
          max={replayer.len}
          value={pos}
          onChange={(e) => setPos(Number(e.target.value))}
          style={{ padding: 0, minHeight: 28, minWidth: 120, accentColor: 'var(--accent)' }}
        />
        <span className="muted" style={{ fontSize: 13 }}>
          {pos}/{replayer.len}
        </span>
        {analysis ? (
          <span className="chip">
            {analysis.done < analysis.total
              ? t('分析中 {d}/{n}…', { d: analysis.done, n: analysis.total })
              : t('与大师一致 {p}（{s}/{n}）', { p: `${Math.round((analysis.same / Math.max(1, analysis.total)) * 100)}%`, s: analysis.same, n: analysis.total })}
          </span>
        ) : (
          <button className="btn small" onClick={analyze} disabled={saved.seat === null}>
            {t('分析本局')}
          </button>
        )}
        <select value={viewer} onChange={(e) => setViewer(Number(e.target.value))} style={{ minHeight: 34, padding: '4px 8px' }}>
          {saved.names.map((n, i) => (
            <option key={i} value={i}>
              {t('视角')}: {n}
            </option>
          ))}
        </select>
        {replayer.dropped > 0 && (
          <span className="chip" role="status" style={{ color: 'var(--gold)' }}>
            {t('这份回放与当前规则不兼容，只能播放前 {n} 步', { n: replayer.len })}
          </span>
        )}
      </div>
      {/* The table fills the space below the bar, so the bar never covers a seat. */}
      <div className="replay-stage" style={{ position: 'relative', flex: 1, minHeight: 0 }}>
        {game === 'texas-holdem' ? (
          <HoldemTable update={update} room={room} replay={replay} />
        ) : (
          <ClimbingTable update={update} room={room} replay={replay} />
        )}
      </div>
    </div>
  )
}
