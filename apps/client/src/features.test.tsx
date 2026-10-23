import './test/app'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { App } from './App'
import { useSession } from './engine/store'
import { useSettings } from './engine/settings'
import { listMatches, recordMatch, setAgreement, summarize } from './engine/stats'
import { HoldemTable } from './games/HoldemTable'
import { CoachHint, EmoteBubbles, EmoteButton } from './games/shared'
import { sfx } from './ui/sfx'
import { sounds } from './test/setup'
import { room, update, viewAt } from './test/fixtures'
import type { GameUpdate } from './generated/GameUpdate'

const click = (el: Element) => act(() => void fireEvent.click(el))
const button = (name: RegExp | string) => screen.getByRole('button', { name })
const maybe = (name: RegExp | string) => screen.queryByRole('button', { name })

beforeEach(() => {
  useSettings.getState().set({ lang: 'zh', botSpeed: 'fast', sound: true, coach: false, avatar: '' })
  useSession.getState().leave()
})

async function openGame(title: string) {
  render(<App />)
  await waitFor(() => screen.getAllByText('开始单机对战 →'))
  const tile = screen.getAllByRole('button').find((b) => b.textContent?.includes(title) && b.className.includes('panel'))!
  await click(tile)
  await waitFor(() => button('开始游戏'))
}

describe('斗地主', () => {
  it('bid, play a full deal with practice hints, see the result', async () => {
    useSettings.getState().set({ coach: true, avatar: '🐼' })
    await openGame('斗地主')
    await click(screen.getByRole('radio', { name: '1' }))
    await click(button('开始游戏'))
    await waitFor(() => expect(document.querySelector('.table-screen')).not.toBeNull())
    let bids = 0
    let adopted = 0
    for (let i = 0; i < 3000 && !useSession.getState().update?.outcome; i++) {
      const bid = maybe('3 分') ?? maybe('不叫')
      if (bid) {
        await click(bid)
        bids++
        continue
      }
      const use = maybe('采用')
      if (use && adopted < 3) {
        await click(use)
        adopted++
        const play = maybe('出牌')
        if (play && !(play as HTMLButtonElement).disabled) await click(play)
        continue
      }
      const hint = maybe('提示')
      if (hint) {
        await click(hint)
        const play = button('出牌')
        if (!(play as HTMLButtonElement).disabled) await click(play)
        else await click(button('不出'))
        continue
      }
      const cannot = maybe('要不起')
      if (cannot) {
        await click(cannot)
        continue
      }
      await act(() => new Promise((r) => setTimeout(r, 5)))
    }
    expect(bids).toBeGreaterThan(0)
    await waitFor(() => screen.getByText('比赛结束'))
    // The deal summary names landlord and farmers; stats were recorded.
    expect(document.body.textContent).toMatch(/地主/)
    expect(listMatches()[0].game).toBe('doudizhu')
  })
})

describe('德州 hand summary', () => {
  function handOver(me = 0): GameUpdate {
    const v = viewAt('texas-holdem', 3, me) as { view: Record<string, unknown> }
    const board = ['AH', 'KH', '3C', '8S', '9D']
    const lastResult = {
      handNo: 1,
      pots: [
        { amount: 300, winners: [1], handName: '两对' },
        { amount: 100, winners: [2], handName: '一对' },
      ],
      net: [-150, 150, 0],
      board,
      shown: [[['KS', '2D'], '一对'], [['AS', '9C'], '两对'], [['QS', 'QD'], '一对']],
      best: [['KS', 'KH', 'AH', '9D', '8S'], ['AS', 'AH', '9C', '9D', 'KH'], ['QS', 'QD', 'AH', 'KH', '9D']],
    }
    return update('texas-holdem', { ...v.view, phase: { type: 'handOver', ready: [false, false, false] }, board, lastResult, legal: null, handNo: 1 }, { seat: me, toAct: [0, 1, 2] })
  }

  it('explains the result, highlights the best five, pauses on mouse move', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    const act_ = vi.fn()
    useSession.setState({ act: act_ })
    render(<HoldemTable update={handOver()} room={room('texas-holdem', 3)} />)
    expect(screen.getByText(/你的一对输给了P1的两对/)).toBeTruthy()
    expect(screen.getByText(/主池/)).toBeTruthy()
    expect(screen.getByText(/边池 1/)).toBeTruthy()
    expect(screen.getByText(/秒后自动进入下一手/)).toBeTruthy()
    // Moving the mouse cancels the countdown.
    await act(async () => {
      vi.advanceTimersByTime(500)
      fireEvent.pointerMove(window)
    })
    expect(screen.getByText('已暂停自动继续')).toBeTruthy()
    await act(async () => void vi.advanceTimersByTime(15_000))
    expect(act_).not.toHaveBeenCalled()
    await click(button('下一手'))
    expect(act_).toHaveBeenCalledWith({ type: 'next' })
    // Hand rankings gallery.
    await click(button('牌型'))
    expect(screen.getByText('皇家同花顺')).toBeTruthy()
    await click(button('好的'))
  })

  it('auto-continues when untouched; other verdicts', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    const act_ = vi.fn()
    useSession.setState({ act: act_ })
    const u = handOver(1)
    render(<HoldemTable update={u} room={room('texas-holdem', 3)} />)
    expect(screen.getByText(/你以两对赢下/)).toBeTruthy()
    await act(async () => void vi.advanceTimersByTime(13_000))
    expect(act_).toHaveBeenCalledWith({ type: 'next' })
  })
})

describe('screens', () => {
  it('rules for every game and the practice toggle', async () => {
    render(<App />)
    await waitFor(() => screen.getAllByText('开始单机对战 →'))
    await click(button(/📖/))
    for (const g of ['斗地主', '争上游', '德州扑克', '掼蛋']) {
      await click(screen.getByRole('radio', { name: g }))
      expect(document.querySelectorAll('.panel').length).toBeGreaterThan(1)
    }
    await click(screen.getByText(/练习模式/))
    expect(useSettings.getState().coach).toBe(true)
    await click(button(/返回/))
  })

  it('stats: empty, then with matches and agreement', async () => {
    render(<App />)
    await waitFor(() => screen.getAllByText('开始单机对战 →'))
    await click(button(/战绩/))
    expect(screen.getByText(/还没有对局记录/)).toBeTruthy()
    await click(button(/返回/))
    const r = room('zhengshangyou', 3)
    r.seats[1].kind = { type: 'bot', level: 'master' }
    r.seats[2].kind = { type: 'llm', profile: 'x', fallback: 'easy' }
    for (let i = 0; i < 5; i++) {
      const u = update('zhengshangyou', {}, {
        outcome: { scores: [i % 2 ? 3 : -3, 0, 0], ranking: i % 2 ? [0, 1, 2] : [1, 0, 2], summary: '' },
        replay: { game: 'zhengshangyou', options: {}, players: 3, seed: '1', actions: [{ seat: 0, action: { type: 'play', combo: { kind: 'pair', key: 5, len: 1, cards: ['5S', '5H'] } } }] },
      })
      recordMatch(`m${i}`, u, r)
    }
    setAgreement('m1', 0.75)
    await click(button(/战绩/))
    expect(screen.getAllByText('40%').length).toBeGreaterThan(0)
    expect(screen.getByText('对子')).toBeTruthy()
    expect(screen.getByText('75%')).toBeTruthy()
    await click(screen.getByRole('radio', { name: '争上游' }))
    expect(screen.getByText('总得分')).toBeTruthy()
    const s = summarize(listMatches(), null)
    expect(s.byLevel.llm.matches).toBe(5) // an LLM opponent counts as the strongest
    expect(recordMatch('x', update('zhengshangyou', {}, { seat: null }), r)).toBeNull()
  })

  it('settings: avatar and practice mode', async () => {
    render(<App />)
    await waitFor(() => screen.getAllByText('开始单机对战 →'))
    await click(button(/设置/))
    await click(button('🦊'))
    expect(useSettings.getState().avatar).toBe('🦊')
    await click(screen.getByText('练习模式：轮到我时显示 AI 建议'))
    expect(useSettings.getState().coach).toBe(true)
  })
})

describe('emotes, coach hint, sounds', () => {
  it('sends emotes and shows them at the seat', async () => {
    const emote = vi.fn()
    useSession.setState({ emote, chat: [{ from: 'a', seat: 1, text: 'emote:👍', at: Date.now() }, { from: 'a', seat: 1, text: 'hi', at: Date.now() }] })
    render(
      <div>
        <EmoteButton />
        <EmoteBubbles pos={() => ({ x: 10, y: 10 })} />
      </div>,
    )
    expect(document.querySelector('.emote-bubble')?.textContent).toBe('👍')
    await click(button('表情'))
    await click(screen.getAllByRole('button', { name: '😂' })[0])
    expect(emote).toHaveBeenCalledWith('😂')
    await click(button('表情'))
    await click(button('好牌！'))
    expect(emote).toHaveBeenCalledWith('好牌！')
  })

  it('coach hint suggests and adopts', async () => {
    useSettings.getState().set({ coach: true })
    const v = viewAt('zhengshangyou', 3, 0) as { view: unknown; toAct: number[] }
    const seat = v.toAct[0]
    const mine = viewAt('zhengshangyou', 3, seat) as { view: unknown }
    const onAdopt = vi.fn()
    render(<CoachHint game="zhengshangyou" view={mine.view} seat={seat} active onAdopt={onAdopt} />)
    await waitFor(() => button('采用'))
    await click(button('采用'))
    expect(onAdopt).toHaveBeenCalled()
  })

  it('new sound effects play only in a game', () => {
    sounds.length = 0
    useSession.setState({ mode: 'local', room: room('zhengshangyou', 3), update: update('zhengshangyou', {}) })
    sfx.deal()
    sfx.chip()
    sfx.play()
    expect(sounds.length).toBeGreaterThan(0)
    useSession.setState({ mode: null, room: null, update: null })
  })
})
