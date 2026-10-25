import { useT } from '../engine/i18n'
import { useEffect, useState } from 'react'
import { discoverRooms, type Discovered } from '../engine/connection'
import { isTauri } from '../engine/platform'
import { useSession } from '../engine/store'

export function Join({ onBack }: { onBack: () => void }) {
  const t = useT()
  const joinRemote = useSession((s) => s.joinRemote)
  const [rooms, setRooms] = useState<Discovered[]>([])
  const [scanning, setScanning] = useState(false)
  const [addr, setAddr] = useState('')

  const scan = async () => {
    setScanning(true)
    try {
      setRooms(await discoverRooms())
    } finally {
      setScanning(false)
    }
  }
  useEffect(() => {
    if (!isTauri) return
    let alive = true
    const run = () => {
      if (alive) void scan()
    }
    run()
    // mDNS/Bonjour answers can arrive after the first scan; keep refreshing
    // while this screen is open (the scan itself takes up to 3s).
    const id = setInterval(run, 6000)
    return () => {
      alive = false
      clearInterval(id)
    }
  }, [isTauri])

  const connect = (hostPort: string) => {
    const hp = hostPort.trim().replace(/^https?:\/\//, '').replace(/\/.*$/, '')
    if (!hp) return
    joinRemote(`ws://${hp.includes(':') ? hp : `${hp}:7878`}/ws`)
  }
  const hostPort = (ip: string, port: number) => `${ip.includes(':') ? `[${ip}]` : ip}:${port}`

  return (
    <div className="screen">
      <div style={{ maxWidth: 640, margin: '0 auto' }} className="col">
        <div className="row">
          <button className="btn ghost" onClick={onBack}>
            {t('← 返回')}
          </button>
          <h2 style={{ fontSize: 20 }}>{t('加入房间')}</h2>
        </div>
        {isTauri && (
          <div className="panel col" style={{ padding: 18 }}>
            <div className="row" style={{ justifyContent: 'space-between' }}>
              <h3 style={{ fontSize: 16 }}>{t('附近的房间')}</h3>
              <button className="btn small" onClick={scan} disabled={scanning}>
                {scanning ? t('搜索中…') : t('刷新')}
              </button>
            </div>
            {rooms.length === 0 && !scanning && <div className="muted">{t('没有发现房间。确认处于同一 Wi-Fi，或手动输入地址。')}</div>}
            {rooms.map((r) => (
              <button
                key={`${r.addrs[0]}:${r.port}`}
                className="btn"
                style={{ justifyContent: 'space-between' }}
                onClick={() => connect(hostPort(r.addrs[0], r.port))}
              >
                <span>{r.name}</span>
                <span className="muted">
                  {hostPort(r.addrs[0], r.port)}
                </span>
              </button>
            ))}
          </div>
        )}
        <div className="panel col" style={{ padding: 18 }}>
          <h3 style={{ fontSize: 16 }}>{t('手动输入')}</h3>
          <div className="row">
            <input
              className="grow"
              placeholder="192.168.1.20:7878"
              value={addr}
              onChange={(e) => setAddr(e.target.value)}
              onKeyDown={(e) => e.key === 'Enter' && connect(addr)}
            />
            <button className="btn primary" onClick={() => connect(addr)}>
              {t('加入')}
            </button>
          </div>
          <div className="muted" style={{ fontSize: 12 }}>
            {t('房主的邀请面板上会显示地址与二维码。')}
          </div>
        </div>
      </div>
    </div>
  )
}
