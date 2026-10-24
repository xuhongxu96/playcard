import { useT } from '../engine/i18n'
// Table setup: game, player count, rules, and who sits where (human / AI / LLM).
import { useEffect, useState } from 'react'
import QRCode from 'qrcode'
import { useSession } from '../engine/store'
import { useSettings } from '../engine/settings'
import type { SeatKind } from '../generated/SeatKind'
import type { RoomInfo } from '../generated/RoomInfo'
import type { Level } from '../generated/Level'
import { GAME_BLURB, LEVEL_NAME } from '../games/labels'
import { Field, Seg, Toggle } from '../ui/common'
import { Avatar } from '../ui/common'
import { catalog, defaultOptions, isWasmLoaded } from '../engine/wasm'

type Opts = Record<string, unknown>

const LEVELS: Level[] = ['easy', 'normal', 'hard', 'master']

function kindValue(k: SeatKind): string {
  if (k.type === 'human') return 'human'
  if (k.type === 'bot') return `bot:${k.level}`
  return `llm:${k.profile}`
}

function parseKind(v: string): SeatKind {
  if (v === 'human') return { type: 'human' }
  const [t, rest] = v.split(':')
  if (t === 'bot') return { type: 'bot', level: rest as Level }
  return { type: 'llm', profile: rest, fallback: 'hard' }
}

function seatLabel(t: (s: string, v?: Record<string, string | number>) => string, game: string, seat: number) {
  if (game === 'guandan') return [t('南'), t('东'), t('北'), t('西')][seat] + (seat % 2 === 0 ? t(' · 南北队') : t(' · 东西队'))
  return t('{n} 号位', { n: seat + 1 })
}

function OptionsForm({ room, editable }: { room: RoomInfo; editable: boolean }) {
  const t = useT()
  const send = useSession((s) => s.send)
  const game = room.game.id
  const opts = (room.options ?? {}) as Opts
  const set = (patch: Opts) =>
    send({ type: 'configure', game, options: { ...opts, ...patch } as never, players: room.seats.length })
  const num = (k: string) => Number(opts[k] ?? 0)

  if (game === 'guandan') {
    const ranks = [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]
    return (
      <div className="col" style={{ gap: 14 }}>
        <Field label={t('起始级牌')}>
          <select disabled={!editable} value={num('startLevel')} onChange={(e) => set({ startLevel: Number(e.target.value) })}>
            {ranks.map((r) => (
              <option key={r} value={r}>
                {({ 11: 'J', 12: 'Q', 13: 'K', 14: 'A' } as Record<number, string>)[r] ?? r}
              </option>
            ))}
          </select>
        </Field>
        <Field label={t('打 A 失败次数上限')} hint={t('打 A 连续失败达到次数后退回 2；0 表示不限')}>
          <Seg disabled={!editable} value={num('aFailLimit')} onChange={(v) => set({ aFailLimit: v })} options={[0, 1, 2, 3].map((v) => ({ value: v, label: String(v) }))} />
        </Field>
        <Toggle value={Boolean(opts.tribute)} onChange={(v) => editable && set({ tribute: v })} label={t('进贡 / 还贡 / 抗贡')} />
      </div>
    )
  }
  if (game === 'doudizhu') {
    return (
      <div className="col" style={{ gap: 14 }}>
        <Field label={t('局数')}>
          <Seg disabled={!editable} value={num('rounds')} onChange={(v) => set({ rounds: v })} options={[1, 3, 5, 10].map((v) => ({ value: v, label: `${v}` }))} />
        </Field>
        <div className="muted" style={{ fontSize: 13 }}>
          {t('叫分 1–3 分，炸弹和王炸翻倍，春天 / 反春再翻倍。')}
        </div>
      </div>
    )
  }
  if (game === 'zhengshangyou') {
    return (
      <div className="col" style={{ gap: 14 }}>
        <div className="row wrap" style={{ gap: 18 }}>
          <Field label={t('牌副数')}>
            <Seg disabled={!editable} value={num('decks')} onChange={(v) => set({ decks: v })} options={[1, 2].map((v) => ({ value: v, label: t('{n} 副', { n: v }) }))} />
          </Field>
          <Field label={t('局数')}>
            <Seg disabled={!editable} value={num('rounds')} onChange={(v) => set({ rounds: v })} options={[1, 3, 5, 10].map((v) => ({ value: v, label: `${v}` }))} />
          </Field>
        </div>
        <Field label={t('三张 / 飞机可带')}>
          <Seg
            disabled={!editable}
            value={String(opts.kicker)}
            onChange={(v) => set({ kicker: v })}
            options={[
              { value: 'none', label: t('不带') },
              { value: 'single', label: t('带单') },
              { value: 'pair', label: t('带对') },
              { value: 'any', label: t('都可') },
            ]}
          />
        </Field>
        <Field label={t('顺子最少张数')}>
          <Seg disabled={!editable} value={num('minStraight')} onChange={(v) => set({ minStraight: v })} options={[3, 4, 5].map((v) => ({ value: v, label: `${v}` }))} />
        </Field>
        <Toggle value={Boolean(opts.twoInStraight)} onChange={(v) => editable && set({ twoInStraight: v })} label={t('2 可以进顺子')} />
        <Toggle value={Boolean(opts.heartThreeLeads)} onChange={(v) => editable && set({ heartThreeLeads: v })} label={t('首局由红桃 3 先出')} />
      </div>
    )
  }
  // texas-holdem
  return (
    <div className="col" style={{ gap: 14 }}>
      <Field label={t('模式')}>
        <Seg
          disabled={!editable}
          value={String(opts.mode)}
          onChange={(v) => set({ mode: v })}
          options={[
            { value: 'tournament', label: t('锦标赛（盲注递增）') },
            { value: 'cash', label: t('现金局') },
          ]}
        />
      </Field>
      <div className="row wrap" style={{ gap: 12 }}>
        {(
          [
            ['startingStack', t('起始筹码')],
            ['smallBlind', t('小盲')],
            ['bigBlind', t('大盲')],
            ['ante', t('前注')],
          ] as const
        ).map(([k, label]) => (
          <Field key={k} label={label}>
            <input
              type="number"
              disabled={!editable}
              value={num(k)}
              min={0}
              style={{ width: 110 }}
              onChange={(e) => set({ [k]: Math.max(0, Number(e.target.value)) })}
            />
          </Field>
        ))}
        {opts.mode === 'tournament' ? (
          <Field label={t('每几手升盲')}>
            <input type="number" disabled={!editable} value={num('blindUpEvery')} min={1} style={{ width: 110 }} onChange={(e) => set({ blindUpEvery: Math.max(1, Number(e.target.value)) })} />
          </Field>
        ) : (
          <Field label={t('总手数')}>
            <input type="number" disabled={!editable} value={num('maxHands')} min={1} style={{ width: 110 }} onChange={(e) => set({ maxHands: Math.max(1, Number(e.target.value)) })} />
          </Field>
        )}
      </div>
    </div>
  )
}

function Invite({ urls }: { urls: string[] }) {
  const t = useT()
  const [qr, setQr] = useState<string>('')
  useEffect(() => {
    if (urls[0]) void QRCode.toDataURL(urls[0], { margin: 1, width: 320 }).then(setQr)
  }, [urls])
  if (!urls.length) return null
  return (
    <div className="panel row wrap" style={{ padding: 16, gap: 16 }}>
      {qr && <img src={qr} alt={t('加入二维码')} width={128} height={128} style={{ borderRadius: 10, background: '#fff' }} />}
      <div className="col" style={{ gap: 6 }}>
        <h3 style={{ fontSize: 16 }}>{t('邀请同一 Wi-Fi 下的朋友')}</h3>
        <div className="muted" style={{ fontSize: 13 }}>
          {t('扫码或在浏览器打开下面的地址即可加入；装有 App 的设备会自动发现本房间。')}
        </div>
        {urls.map((u) => (
          <code key={u} style={{ fontSize: 14, userSelect: 'text' }}>
            {u}
          </code>
        ))}
      </div>
    </div>
  )
}

export function Lobby() {
  const t = useT()
  const room = useSession((s) => s.room)
  const isHost = useSession((s) => s.isHost)
  const client = useSession((s) => s.client)
  const mode = useSession((s) => s.mode)
  const hostInfo = useSession((s) => s.hostInfo)
  const send = useSession((s) => s.send)
  const leave = useSession((s) => s.leave)
  const profiles = useSettings((s) => s.profiles)
  if (!room) return null
  const games = isWasmLoaded() ? catalog() : []
  const meta = room.game
  const counts = Array.from({ length: meta.maxPlayers - meta.minPlayers + 1 }, (_, i) => meta.minPlayers + i)
  const mySeat = room.seats.findIndex((s) => s.occupant !== null && Number(s.occupant) === client)

  const switchGame = (id: string) => {
    const m = games.find((g) => g.id === id)
    if (!m) return
    send({ type: 'configure', game: id, options: defaultOptions(id) as never, players: m.defaultPlayers })
  }

  return (
    <div className="screen">
      <div style={{ maxWidth: 1080, margin: '0 auto' }} className="col">
        <div className="row" style={{ justifyContent: 'space-between' }}>
          <div className="row">
            <button className="btn ghost" onClick={leave}>
              {t('← 返回')}
            </button>
            <div>
              <h2 style={{ fontSize: 20 }}>{room.name}</h2>
              <div className="muted" style={{ fontSize: 12 }}>
                {mode === 'local' ? t('单机对战') : mode === 'host' ? t('局域网 · 我是房主') : isHost ? t('局域网 · 房主') : t('局域网 · 等待房主开始')}
              </div>
            </div>
          </div>
          {isHost && (
            <button className="btn primary" onClick={() => send({ type: 'start' })} style={{ minWidth: 120 }}>
              {t('开始游戏')}
            </button>
          )}
        </div>

        {mode === 'host' && hostInfo && <Invite urls={hostInfo.urls} />}

        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(320px, 1fr))', gap: 16 }}>
          <div className="panel col" style={{ padding: 18, gap: 16 }}>
            <Field label={t('游戏')}>
              <Seg
                disabled={!isHost}
                value={meta.id}
                onChange={switchGame}
                options={(games.length ? games : [meta]).map((g) => ({ value: g.id, label: t(GAME_BLURB[g.id]?.title ?? g.nameZh) }))}
              />
            </Field>
            {counts.length > 1 && (
              <Field label={t('人数')}>
                <Seg
                  disabled={!isHost}
                  value={room.seats.length}
                  onChange={(n) => send({ type: 'configure', game: meta.id, options: room.options, players: n })}
                  options={counts.map((n) => ({ value: n, label: `${n}` }))}
                />
              </Field>
            )}
            <OptionsForm room={room} editable={isHost} />
          </div>

          <div className="panel col" style={{ padding: 18, gap: 10 }}>
            <div className="row" style={{ justifyContent: 'space-between' }}>
              <h3 style={{ fontSize: 16 }}>{t('座位')}</h3>
              {mySeat >= 0 && !isHost && (
                <button className="btn small" onClick={() => send({ type: 'leaveSeat' })}>
                  {t('离座')}
                </button>
              )}
            </div>
            {room.seats.map((s, i) => {
              const occupant = s.occupant !== null ? room.clients.find((c) => Number(c.id) === Number(s.occupant)) : undefined
              const name =
                s.kind.type === 'human'
                  ? occupant?.name ?? t('空位（等待玩家）')
                  : s.kind.type === 'bot'
                    ? `AI · ${t(LEVEL_NAME[s.kind.level])}`
                    : `${t('大模型')} · ${profiles.find((p) => p.id === (s.kind as { profile: string }).profile)?.name ?? (s.kind as { profile: string }).profile}`
              return (
                <div key={i} className="row" style={{ padding: '8px 4px', borderBottom: '1px solid var(--panel-border)' }}>
                  <Avatar name={s.kind.type === 'human' ? occupant?.name ?? '?' : s.kind.type === 'bot' ? 'AI' : 'L'} seat={i} />
                  <div className="col grow" style={{ gap: 2 }}>
                    <div style={{ fontWeight: 700 }}>
                      {name}
                      {i === mySeat && <span className="tag" style={{ marginLeft: 8 }}>{t('我')}</span>}
                      {s.kind.type === 'human' && occupant && !occupant.connected && <span className="tag" style={{ marginLeft: 8 }}>{t('离线')}</span>}
                    </div>
                    <div className="muted" style={{ fontSize: 12 }}>
                      {seatLabel(t, meta.id, i)}
                    </div>
                  </div>
                  {isHost ? (
                    <select value={kindValue(s.kind)} onChange={(e) => send({ type: 'setSeat', seat: i, kind: parseKind(e.target.value) })} style={{ maxWidth: 170 }}>
                      <option value="human">{t('玩家')}</option>
                      {LEVELS.map((l) => (
                        <option key={l} value={`bot:${l}`}>
                          AI · {t(LEVEL_NAME[l])}
                        </option>
                      ))}
                      {profiles.map((p) => (
                        <option key={p.id} value={`llm:${p.id}`}>
                          {t('大模型')} · {p.name}
                        </option>
                      ))}
                    </select>
                  ) : (
                    s.kind.type === 'human' &&
                    s.occupant === null && (
                      <button className="btn small primary" onClick={() => send({ type: 'takeSeat', seat: i })}>
                        {t('坐这里')}
                      </button>
                    )
                  )}
                  {isHost && s.kind.type === 'human' && s.occupant === null && (
                    <button className="btn small" onClick={() => send({ type: 'takeSeat', seat: i })}>
                      {t('坐')}
                    </button>
                  )}
                </div>
              )
            })}
            {isHost && profiles.length === 0 && (
              <div className="muted" style={{ fontSize: 12 }}>
                {t('在「设置 → 大模型」中添加 Claude / DeepSeek / OpenAI 兼容服务后，即可让大模型入座。')}
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  )
}
