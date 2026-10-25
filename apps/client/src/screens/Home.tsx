import { motion } from 'framer-motion'
import { useSession } from '../engine/store'
import { isTauri } from '../engine/platform'
import { useT } from '../engine/i18n'
import { listReplays, type SavedReplay } from '../engine/replays'
import { GAME_BLURB } from '../games/labels'
import { Card } from '../ui/Card'
import type { Card as CardCode } from '../generated/Card'

const FANS: Record<string, CardCode[]> = {
  guandan: ['2H', 'LJ', 'BJ', 'AS'],
  doudizhu: ['LJ', 'BJ', '2S', '2H'],
  zhengshangyou: ['3S', '3H', '3D', '3C'],
  'texas-holdem': ['AS', 'KS', 'QS', 'JS', 'TS'],
}

const RELEASES_URL = 'https://github.com/xuhongxu96/playcard/releases/latest'

export function Home({
  onJoin,
  onSettings,
  onHost,
  onReplay,
  onRules,
  onStats,
}: {
  onJoin: () => void
  onSettings: () => void
  onHost: () => void
  onReplay: (r: SavedReplay) => void
  onRules: () => void
  onStats: () => void
}) {
  const t = useT()
  const startLocal = useSession((s) => s.startLocal)
  const send = useSession((s) => s.send)
  const recent = listReplays().slice(0, 6)

  const play = (game: string) => {
    startLocal()
    const players = game === 'texas-holdem' ? 6 : game === 'doudizhu' ? 3 : 4
    send({ type: 'configure', game, options: null, players })
  }

  return (
    <div className="screen">
      <div style={{ maxWidth: 1080, margin: '0 auto' }} className="col">
        <div className="row wrap" style={{ justifyContent: 'space-between', marginBottom: 6 }}>
          <div className="row" style={{ gap: 12 }}>
            <img src={`${import.meta.env.BASE_URL}icon.svg`} width={44} height={44} alt="" />
            <div>
              <h1 style={{ fontSize: 26, letterSpacing: '0.04em' }}>{t('PlayCard 牌局')}</h1>
              <div className="muted" style={{ fontSize: 13 }}>
                {t('单机对战高手 AI · 局域网联机 · 桌面 / 网页 / 手机')}
              </div>
            </div>
          </div>
          <div className="row wrap" style={{ gap: 4 }}>
            <button className="btn ghost" onClick={onRules}>
              📖 {t('规则')}
            </button>
            <button className="btn ghost" onClick={onStats}>
              📊 {t('战绩')}
            </button>
            <button className="btn ghost" onClick={onSettings}>
              ⚙ {t('设置')}
            </button>
          </div>
        </div>

        {!isTauri && (
          <div className="panel row wrap" style={{ padding: '10px 14px', gap: 10, justifyContent: 'space-between' }}>
            <span>{t('网页版适合快速试玩；下载 App 可局域网联机，体验更完整。')}</span>
            <a className="btn small primary" href={RELEASES_URL} target="_blank" rel="noopener noreferrer">
              ⬇ {t('下载 App')}
            </a>
          </div>
        )}

        {recent.length === 0 && (
          <div className="panel row wrap" style={{ padding: '12px 16px', gap: 10, justifyContent: 'space-between' }}>
            <span>👋 {t('第一次玩？先看看规则，或者打开练习模式，让 AI 在你出牌时给建议。')}</span>
            <button className="btn small primary" onClick={onRules}>
              {t('看规则')}
            </button>
          </div>
        )}
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(240px, 1fr))', gap: 16, marginTop: 12 }}>
          {Object.entries(GAME_BLURB).map(([id, g], i) => (
            <motion.button
              key={id}
              className="panel"
              onClick={() => play(id)}
              initial={{ opacity: 0, y: 16 }}
              animate={{ opacity: 1, y: 0 }}
              transition={{ delay: i * 0.06 }}
              whileHover={{ y: -4 }}
              whileTap={{ scale: 0.98 }}
              style={{ padding: 20, textAlign: 'left', cursor: 'pointer', overflow: 'hidden', position: 'relative' }}
            >
              <div style={{ height: 130, position: 'relative', marginBottom: 12 }}>
                {FANS[id].map((c, k, arr) => {
                  const mid = (arr.length - 1) / 2
                  return (
                    <div
                      key={c + k}
                      style={{
                        position: 'absolute',
                        left: '50%',
                        bottom: 0,
                        transformOrigin: '50% 120%',
                        transform: `translateX(-50%) rotate(${(k - mid) * 11}deg)`,
                      }}
                    >
                      <Card code={c} width={74} wild={id === 'guandan' && c === '2H'} />
                    </div>
                  )
                })}
              </div>
              <div className="row" style={{ justifyContent: 'space-between' }}>
                <h2 style={{ fontSize: 22 }}>{t(g.title)}</h2>
                <span className="tag" style={{ background: g.accent, color: '#1b1b1b' }}>
                  {t(g.players)}
                </span>
              </div>
              <div className="muted" style={{ marginTop: 6, fontSize: 14 }}>
                {t(g.tagline)}
              </div>
              <div style={{ marginTop: 14, fontWeight: 700, color: 'var(--accent)' }}>{t('开始单机对战')} →</div>
            </motion.button>
          ))}
        </div>

        <div className="panel" style={{ padding: 18, marginTop: 8 }}>
          <div className="row wrap" style={{ justifyContent: 'space-between' }}>
            <div>
              <h3 style={{ fontSize: 17 }}>{t('局域网联机')}</h3>
              <div className="muted" style={{ fontSize: 13, marginTop: 4 }}>
                {isTauri
                  ? t('任何设备都可以建房当主机；其他人自动发现房间或扫码加入（无需安装 App，浏览器即可）。')
                  : location.protocol === 'https:'
                    ? t('在线版使用 HTTPS，浏览器会阻止连接局域网 ws:// 房间；联机请使用 App，或让房主直接提供网页地址。')
                    : t('网页版可加入局域网房间；建房请使用桌面或手机 App，或运行 playcard-server。')}
              </div>
            </div>
            <div className="row">
              {isTauri && (
                <button className="btn primary" onClick={onHost}>
                  {t('创建房间')}
                </button>
              )}
              <button className="btn" onClick={onJoin}>
                {t('加入房间')}
              </button>
            </div>
          </div>
        </div>

        {recent.length > 0 && (
          <div className="panel col" style={{ padding: 18 }}>
            <h3 style={{ fontSize: 17 }}>{t('最近对局 · 回放与复盘')}</h3>
            {recent.map((r) => (
              <button key={r.id} className="btn" style={{ justifyContent: 'space-between' }} onClick={() => onReplay(r)}>
                <span>{t(GAME_BLURB[r.data.game]?.title ?? r.data.game)}</span>
                <span className="muted" style={{ fontSize: 13 }}>
                  {new Date(r.at).toLocaleString()} · {t('{n} 步', { n: r.data.actions.length })}
                </span>
              </button>
            ))}
          </div>
        )}
      </div>
    </div>
  )
}
