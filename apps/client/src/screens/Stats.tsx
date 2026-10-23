// 战绩: per-game totals, win rate by opponent level, a win-rate trend,
// most-played combos and agreement with the Master AI (from replay reviews).
import { useState } from 'react'
import { useT } from '../engine/i18n'
import { listMatches, summarize } from '../engine/stats'
import { COMBO_NAME, GAME_BLURB, LEVEL_NAME } from '../games/labels'
import { Seg } from '../ui/common'

const pct = (n: number) => `${Math.round(n * 100)}%`

/** Running win rate over the last matches (one series: no legend, the title names it). */
function Trend({ results }: { results: number[] }) {
  const t = useT()
  const recent = results.slice(-30)
  if (recent.length < 2) return <div className="muted">{t('再打几场就能看到走势。')}</div>
  const W = 320
  const H = 90
  let wins = 0
  const pts = recent.map((r, i) => {
    wins += r
    return { i, rate: wins / (i + 1) }
  })
  const x = (i: number) => 8 + (i / (recent.length - 1)) * (W - 16)
  const y = (r: number) => H - 8 - r * (H - 16)
  const d = pts.map((p, k) => `${k ? 'L' : 'M'}${x(p.i).toFixed(1)},${y(p.rate).toFixed(1)}`).join(' ')
  return (
    <svg viewBox={`0 0 ${W} ${H}`} style={{ width: '100%', maxWidth: 520, height: 'auto' }} role="img" aria-label={t('胜率走势')}>
      {[0, 0.5, 1].map((g) => (
        <g key={g}>
          <line x1={8} x2={W - 8} y1={y(g)} y2={y(g)} stroke="var(--panel-border)" strokeWidth={1} />
          <text x={W - 6} y={y(g) - 3} textAnchor="end" fontSize={9} fill="var(--text-dim)">
            {pct(g)}
          </text>
        </g>
      ))}
      <path d={d} fill="none" stroke="var(--accent)" strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" />
      {pts.map((p) => (
        <circle key={p.i} cx={x(p.i)} cy={y(p.rate)} r={4} fill="var(--accent)" stroke="var(--panel-solid)" strokeWidth={2}>
          <title>{t('第 {n} 场后胜率 {p}', { n: p.i + 1, p: pct(p.rate) })}</title>
        </circle>
      ))}
    </svg>
  )
}

function Bars({ rows }: { rows: Array<[string, number]> }) {
  const t = useT()
  const max = Math.max(1, ...rows.map((r) => r[1]))
  return (
    <div className="col" style={{ gap: 6 }}>
      {rows.slice(0, 8).map(([kind, n]) => (
        <div key={kind} className="row" style={{ gap: 8 }} title={`${t(COMBO_NAME[kind as keyof typeof COMBO_NAME] ?? kind)}: ${n}`}>
          <span style={{ width: 84, fontSize: 13 }}>{t(COMBO_NAME[kind as keyof typeof COMBO_NAME] ?? kind)}</span>
          <div className="grow" style={{ height: 12 }}>
            <div style={{ width: `${(n / max) * 100}%`, height: '100%', background: 'var(--accent)', borderRadius: '0 4px 4px 0' }} />
          </div>
          <span style={{ width: 34, textAlign: 'right', fontSize: 13 }}>{n}</span>
        </div>
      ))}
    </div>
  )
}

function Tile({ label, value }: { label: string; value: string }) {
  return (
    <div className="panel col" style={{ padding: '12px 16px', gap: 2, minWidth: 110 }}>
      <span className="muted" style={{ fontSize: 12 }}>
        {label}
      </span>
      <b style={{ fontSize: 24 }}>{value}</b>
    </div>
  )
}

export function Stats({ onBack }: { onBack: () => void }) {
  const t = useT()
  const [game, setGame] = useState<string>('all')
  const all = listMatches()
  const s = summarize(all, game === 'all' ? null : game)
  const levels = ['easy', 'normal', 'hard', 'master', 'llm', 'human'].filter((l) => s.byLevel[l])
  return (
    <div className="screen">
      <div style={{ maxWidth: 820, margin: '0 auto' }} className="col">
        <div className="row">
          <button className="btn ghost" onClick={onBack}>
            ← {t('返回')}
          </button>
          <h2 style={{ fontSize: 20 }}>{t('战绩')}</h2>
        </div>
        <Seg
          value={game}
          onChange={setGame}
          options={[{ value: 'all', label: t('全部') }, ...Object.entries(GAME_BLURB).map(([id, g]) => ({ value: id, label: t(g.title) }))]}
        />
        {s.matches === 0 ? (
          <div className="panel" style={{ padding: 18 }}>
            {t('还没有对局记录。打完一场后这里会显示你的战绩。')}
          </div>
        ) : (
          <>
            <div className="row wrap" style={{ gap: 10 }}>
              <Tile label={t('场次')} value={String(s.matches)} />
              <Tile label={t('胜场')} value={String(s.wins)} />
              <Tile label={t('胜率')} value={pct(s.wins / s.matches)} />
              {game !== 'all' && <Tile label={t('总得分')} value={String(s.score)} />}
            </div>
            <div className="panel col" style={{ padding: 18, gap: 8 }}>
              <h3 style={{ fontSize: 16 }}>{t('胜率走势（最近 30 场）')}</h3>
              <Trend results={s.results} />
            </div>
            <div className="panel col" style={{ padding: 18, gap: 8 }}>
              <h3 style={{ fontSize: 16 }}>{t('对手难度')}</h3>
              <table style={{ borderCollapse: 'collapse', fontSize: 14 }}>
                <thead>
                  <tr className="muted" style={{ textAlign: 'left' }}>
                    <th style={{ padding: 4 }}>{t('最强对手')}</th>
                    <th style={{ padding: 4 }}>{t('场次')}</th>
                    <th style={{ padding: 4 }}>{t('胜率')}</th>
                  </tr>
                </thead>
                <tbody>
                  {levels.map((l) => (
                    <tr key={l}>
                      <td style={{ padding: 4 }}>{l === 'llm' ? t('大模型') : l === 'human' ? t('玩家') : `AI · ${t(LEVEL_NAME[l as keyof typeof LEVEL_NAME])}`}</td>
                      <td style={{ padding: 4 }}>{s.byLevel[l].matches}</td>
                      <td style={{ padding: 4 }}>{pct(s.byLevel[l].wins / s.byLevel[l].matches)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            {s.plays.length > 0 && (
              <div className="panel col" style={{ padding: 18, gap: 8 }}>
                <h3 style={{ fontSize: 16 }}>{t('常用牌型')}</h3>
                <Bars rows={s.plays} />
              </div>
            )}
            <div className="panel col" style={{ padding: 18, gap: 6 }}>
              <h3 style={{ fontSize: 16 }}>{t('与大师 AI 的一致率')}</h3>
              {s.agreement.length ? (
                <div className="row wrap" style={{ gap: 8 }}>
                  {s.agreement.slice(-12).map((a, i) => (
                    <span key={i} className="tag">
                      {pct(a)}
                    </span>
                  ))}
                </div>
              ) : (
                <div className="muted" style={{ fontSize: 13 }}>
                  {t('在「回放与复盘」里点「分析本局」，就能算出你和大师 AI 选择一致的比例。')}
                </div>
              )}
            </div>
          </>
        )}
      </div>
    </div>
  )
}
