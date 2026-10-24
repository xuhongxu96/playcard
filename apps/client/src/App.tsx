import { Component, useEffect, useState, type ReactNode } from 'react'
import { useSession } from './engine/store'
import { useSettings } from './engine/settings'
import { servedByHost } from './engine/connection'
import { wasmReady } from './engine/wasm'
import { Home } from './screens/Home'
import { Lobby } from './screens/Lobby'
import { Join } from './screens/Join'
import { Settings } from './screens/Settings'
import { ClimbingTable } from './games/ClimbingTable'
import { HoldemTable } from './games/HoldemTable'
import { Toasts } from './ui/common'
import { Replay } from './screens/Replay'
import { Rules } from './screens/Rules'
import { Stats } from './screens/Stats'
import { latest, listReplays, type SavedReplay } from './engine/replays'
import { useT } from './engine/i18n'

/** Last line of defence: a rendering bug shows a way back instead of a blank window. */
export class ErrorBoundary extends Component<{ children: ReactNode; onReset: () => void; label: (k: string) => string }, { error: boolean }> {
  state = { error: false }
  static getDerivedStateFromError() {
    return { error: true }
  }
  componentDidCatch(e: unknown) {
    console.warn('render error', e)
  }
  render() {
    if (!this.state.error) return this.props.children
    const t = this.props.label
    return (
      <div className="screen" style={{ display: 'grid', placeItems: 'center' }}>
        <div className="panel col" style={{ padding: 20, alignItems: 'center' }}>
          <div>{t('出了点问题，这个页面无法显示。')}</div>
          <button
            className="btn primary"
            onClick={() => {
              this.setState({ error: false })
              this.props.onReset()
            }}
          >
            {t('回到首页')}
          </button>
        </div>
      </div>
    )
  }
}

type Page = 'home' | 'join' | 'settings' | 'host' | 'rules' | 'stats'

function HostSetup({ onBack }: { onBack: () => void }) {
  const t = useT()
  const hostLan = useSession((s) => s.hostLan)
  const name = useSettings((s) => s.name)
  const [room, setRoom] = useState(t('{name} 的牌桌', { name: name || t('玩家') }))
  return (
    <div className="screen">
      <div style={{ maxWidth: 520, margin: '0 auto' }} className="col">
        <div className="row">
          <button className="btn ghost" onClick={onBack}>
            ← {t('返回')}
          </button>
          <h2 style={{ fontSize: 20 }}>{t('创建局域网房间')}</h2>
        </div>
        <div className="panel col" style={{ padding: 18 }}>
          <input value={room} onChange={(e) => setRoom(e.target.value)} maxLength={30} />
          <button className="btn primary" onClick={() => void hostLan(room)}>
            {t('创建并邀请')}
          </button>
        </div>
      </div>
    </div>
  )
}

export function App() {
  const t = useT()
  const [ready, setReady] = useState(false)
  const [replay, setReplay] = useState<SavedReplay | null>(null)
  const [replayError, setReplayError] = useState<string | null>(null)
  const [page, setPage] = useState<Page>('home')
  const mode = useSession((s) => s.mode)
  const status = useSession((s) => s.status)
  const room = useSession((s) => s.room)
  const update = useSession((s) => s.update)
  const joinRemote = useSession((s) => s.joinRemote)
  const theme = useSettings((s) => s.theme)

  useEffect(() => {
    document.documentElement.dataset.theme = theme
  }, [theme])

  useEffect(() => {
    void wasmReady()
      .then(() => setReady(true))
      .catch((error: unknown) => {
        console.error('game engine failed to load', error)
        setReplayError(error instanceof Error ? error.message : String(error))
      })
    // A page served by a LAN host joins that host directly.
    void servedByHost().then((info) => {
      if (info) joinRemote(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/ws`)
    })
  }, [joinRemote])

  useEffect(() => {
    if (!mode) setPage('home')
  }, [mode])

  // "回放与复盘" from the match-over dialog.
  useEffect(() => {
    const open = () => setReplay(latest ?? listReplays()[0] ?? null)
    window.addEventListener('playcard:replay', open)
    return () => window.removeEventListener('playcard:replay', open)
  }, [])

  let body
  if (ready && replay) {
    body = <Replay saved={replay} onBack={() => setReplay(null)} />
  } else if (!ready) {
    body = (
      <div className="screen col" style={{ display: 'grid', placeItems: 'center', gap: 12 }}>
        <div className="muted">{t('加载中…')}</div>
        {replayError && <div role="alert">{t('游戏引擎加载失败')}: {replayError}</div>}
      </div>
    )
  } else if (mode && room?.started && update) {
    body = update.game === 'texas-holdem' ? <HoldemTable update={update} room={room} /> : <ClimbingTable update={update} room={room} />
  } else if (mode && room) {
    body = <Lobby />
  } else if (mode) {
    body = (
      <div className="screen" style={{ display: 'grid', placeItems: 'center' }}>
        <div className="col" style={{ alignItems: 'center' }}>
          <div className="muted">{t(status === 'reconnecting' ? '连接中断，正在重连…' : status === 'closed' ? '无法连接到房间' : '正在连接…')}</div>
          <button className="btn" onClick={() => useSession.getState().leave()}>
            {t('返回')}
          </button>
        </div>
      </div>
    )
  } else if (page === 'join') body = <Join onBack={() => setPage('home')} />
  else if (page === 'settings') body = <Settings onBack={() => setPage('home')} />
  else if (page === 'host') body = <HostSetup onBack={() => setPage('home')} />
  else if (page === 'rules') body = <Rules onBack={() => setPage('home')} />
  else if (page === 'stats') body = <Stats onBack={() => setPage('home')} />
  else body = <Home onJoin={() => setPage('join')} onSettings={() => setPage('settings')} onHost={() => setPage('host')} onReplay={setReplay} onRules={() => setPage('rules')} onStats={() => setPage('stats')} />

  const reset = () => {
    setReplay(null)
    setPage('home')
    if (mode) useSession.getState().leave()
  }
  return (
    <>
      <ErrorBoundary key={replay?.id ?? page} onReset={reset} label={t}>
        {body}
      </ErrorBoundary>
      {mode && status === 'reconnecting' && room && (
        <div className="chip" style={{ position: 'fixed', bottom: 12, left: 12, zIndex: 999 }}>
          {t('正在重连…')}
        </div>
      )}
      <Toasts />
    </>
  )
}
