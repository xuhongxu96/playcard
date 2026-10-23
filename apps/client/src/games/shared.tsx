import { t as tr, useT } from '../engine/i18n'
import { useState } from 'react'
import type { RoomInfo } from '../generated/RoomInfo'
import { useSession } from '../engine/store'
import { useSettings } from '../engine/settings'
import { invoke, isTauri } from '../engine/platform'
import { llmExplain } from '../engine/wasm'
import { Modal } from '../ui/common'
import { LEVEL_NAME } from './labels'

export function seatName(room: RoomInfo, s: number): string {
  const t = tr
  const seat = room.seats[s]
  if (!seat) return t('座位{n}', { n: s + 1 })
  if (seat.kind.type === 'bot') return `AI·${t(LEVEL_NAME[seat.kind.level])}`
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
  const [answer, setAnswer] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const profile = profiles.find((p) => p.apiKey && p.model)
  if (!profile || disabled) return null
  const ask = async () => {
    setBusy(true)
    setAnswer(t('思考中…'))
    const question = t('现在这手该怎么打？请给出建议和理由。')
    try {
      const text = isTauri
        ? await invoke<string>('llm_explain', { profile, game, view, seat, question })
        : await llmExplain(profile, game, view, seat, question)
      setAnswer(text)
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
