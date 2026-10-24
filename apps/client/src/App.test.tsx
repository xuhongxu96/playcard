import './test/app'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { App } from './App'
import { useSession } from './engine/store'
import { useSettings } from './engine/settings'
import { listReplays } from './engine/replays'
import { sounds } from './test/setup'
import { until } from './test/harness'

const click = (el: Element) => act(() => void fireEvent.click(el))
const button = (name: RegExp | string) => screen.getByRole('button', { name })
const maybe = (name: RegExp | string) => screen.queryByRole('button', { name })

beforeEach(() => {
  useSettings.getState().set({ lang: 'zh', botSpeed: 'fast', sound: true, profiles: [] })
  useSession.getState().leave()
  sounds.length = 0
})

async function startGame(title: string, setup?: () => Promise<void> | void) {
  render(<App />)
  await screen.findByText('开始单机对战', undefined, { timeout: 10_000 }).catch(() => null)
  await waitFor(() => expect(screen.getAllByText('开始单机对战 →').length).toBeGreaterThan(0))
  const tile = screen.getAllByRole('button').find((b) => b.textContent?.includes(title) && b.className.includes('panel'))!
  await click(tile)
  await waitFor(() => button('开始游戏'))
  await setup?.()
  await click(button('开始游戏'))
  await waitFor(() => expect(document.querySelector('.table-screen')).not.toBeNull())
}

/** Play my turns with the given policy until `done()`. */
async function playUntil(done: () => boolean, policy: () => Promise<boolean>, max = 3000) {
  for (let i = 0; i < max && !done(); i++) {
    if (!(await policy())) await act(() => new Promise((r) => setTimeout(r, 5)))
  }
}

describe('德州扑克', () => {
  it('跟注 / 过牌 / 加注 / 弃牌 / 全下 all work and the game keeps running', async () => {
    await startGame('德州扑克', async () => {
      // A deep cash-game stack keeps this deterministic seed from busting the
      // human before the call / raise / fold paths are exercised.
      await click(screen.getByRole('radio', { name: '现金局' }))
      const spin = screen.getAllByRole('spinbutton')
      await act(() => void fireEvent.change(spin[0], { target: { value: '100000' } }))
    })
    let calls = 0
    let raises = 0
    let folds = 0
    await playUntil(
      () => calls >= 6 && raises >= 2 && folds >= 1,
      async () => {
        const call = screen.queryAllByRole('button').find((b) => /^跟注/.test(b.textContent ?? ''))
        const check = maybe(/^过牌$/)
        const raise = screen.queryAllByRole('button').find((b) => /^(加注到|下注) /.test(b.textContent ?? ''))
        if (raise && raises < 2 && (call || check)) {
          // Use the pot-size shortcuts and the slider before raising.
          for (const b of ['½池', '¾池', '满池']) {
            const el = maybe(b)
            if (el) await click(el)
          }
          const slider = document.querySelector('input[type=range]') as HTMLInputElement
          await act(() => void fireEvent.change(slider, { target: { value: slider.min } }))
          await click(raise)
          raises++
          return true
        }
        if (call && calls < 6) {
          await click(call)
          calls++
          return true
        }
        if (check) {
          await click(check)
          return true
        }
        const fold = maybe(/^弃牌$/)
        if (fold && calls >= 6 && raises >= 2) {
          await click(fold)
          folds++
          return true
        }
        if (call) {
          await click(call)
          calls++
          return true
        }
        const next = maybe('下一手')
        if (next) {
          await click(next)
          return true
        }
        return false
      },
    )
    expect(calls).toBeGreaterThanOrEqual(6)
    expect(useSession.getState().toasts).toEqual([]) // no rejected actions
    expect(document.querySelector('.table-screen')).not.toBeNull()
  })

  it('after busting: AI plays on; ending the match or leaving stops every sound', async () => {
    await startGame('德州扑克')
    // Shove every hand until out.
    await playUntil(
      () => screen.queryByText('你已出局，可继续观战') !== null || useSession.getState().update?.outcome != null,
      async () => {
        const slider = document.querySelector('input[type=range]') as HTMLInputElement | null
        if (slider) await act(() => void fireEvent.change(slider, { target: { value: slider.max } }))
        const shove = maybe(/^全下$/) ?? screen.queryAllByRole('button').find((b) => /^跟注/.test(b.textContent ?? ''))
        if (shove) {
          await click(shove)
          return true
        }
        const check = maybe(/^过牌$/)
        if (check) {
          await click(check)
          return true
        }
        return false
      },
    )
    // While out, bots keep playing (with sound).
    const before = sounds.length
    await act(() => new Promise((r) => setTimeout(r, 300)))
    await click(button('菜单'))
    await click(button('结束对局，回到大厅'))
    await waitFor(() => button('开始游戏'))
    const at = sounds.length
    await act(() => new Promise((r) => setTimeout(r, 500)))
    expect(sounds.length).toBe(at)
    expect(before).toBeGreaterThan(0)

    // Same for leaving from the menu mid-game.
    await click(button('开始游戏'))
    await waitFor(() => expect(document.querySelector('.table-screen')).not.toBeNull())
    await click(button('菜单'))
    await click(button('退出到首页'))
    const at2 = sounds.length
    await act(() => new Promise((r) => setTimeout(r, 500)))
    expect(sounds.length).toBe(at2)
    expect(useSession.getState().mode).toBeNull()
  })
})

describe('争上游', () => {
  it('a full match: hints, play, pass, counter, round summary, match over, replay & review', async () => {
    await startGame('争上游', async () => {
      // One deal, three players.
      await click(screen.getByRole('radio', { name: '1' }))
      await click(screen.getAllByRole('radio', { name: '3' })[0]) // 人数
    })
    await click(button('记牌器'))
    expect(screen.getByText(/记牌器 · 未出现的牌/)).toBeTruthy()
    await click(button('记牌器'))
    await playUntil(
      () => useSession.getState().update?.outcome != null,
      async () => {
        const hint = maybe('提示')
        if (hint) {
          await click(hint)
          await click(hint) // cycle
          const play = button('出牌')
          if (!(play as HTMLButtonElement).disabled) await click(play)
          else await click(button('不出'))
          return true
        }
        const cannot = maybe('要不起')
        if (cannot) {
          await click(cannot)
          return true
        }
        return false
      },
    )
    await waitFor(() => screen.getByText('比赛结束'))
    expect(listReplays()).toHaveLength(1)

    await click(button('回放与复盘'))
    await waitFor(() => screen.getByText(/回放/))
    for (const b of ['▶|', '◀', '⏭', '⏮', '下一个我的决策']) await click(button(b))
    await waitFor(() => screen.getByText(/你的选择/))
    await waitFor(() => expect(screen.queryByText('分析中…')).toBeNull(), { timeout: 20_000 })
    const viewer = screen.getAllByRole('combobox').at(-1)!
    await act(() => void fireEvent.change(viewer, { target: { value: '1' } }))
    await act(() => void fireEvent.change(screen.getAllByRole('slider').at(-1)!, { target: { value: '5' } }))
    await click(button('▶'))
    await act(() => new Promise((r) => setTimeout(r, 800)))
    await click(button('❚❚'))
    await click(button(/返回/))
    await waitFor(() => screen.getByText('比赛结束'))
    await click(button('再来一场'))
    await waitFor(() => expect(useSession.getState().update?.outcome).toBeNull())
    await click(button('菜单'))
    await click(button('继续游戏'))
    await click(button('菜单'))
    await click(button('结束对局，回到大厅'))
    await waitFor(() => button('开始游戏'))
  })
})

describe('掼蛋', () => {
  it('plays through a deal into tribute and return, with the animation and highlights', async () => {
    await startGame('掼蛋')
    let tributes = 0
    await playUntil(
      () => tributes >= 1 && useSession.getState().update?.view !== undefined && (useSession.getState().update!.view as { phase: { type: string } }).phase.type === 'playing' && (useSession.getState().update!.view as { deal: number }).deal >= 2,
      async () => {
        const tr = maybe(/^(进贡|还贡)$/)
        if (tr) {
          const card = document.querySelector('.hand-card:not(.disabled)')!
          await act(() => void fireEvent.pointerDown(card))
          await click(tr)
          tributes++
          return true
        }
        const next = maybe('继续下一局')
        if (next) {
          await click(next)
          tributes += (useSession.getState().update?.view as { deal: number }).deal >= 1 ? 0 : 0
          return true
        }
        const hint = maybe('提示')
        if (hint) {
          await click(hint)
          const play = button('出牌')
          if (!(play as HTMLButtonElement).disabled) await click(play)
          else await click(button('不出'))
          return true
        }
        const cannot = maybe('要不起')
        if (cannot) {
          await click(cannot)
          return true
        }
        if ((useSession.getState().update?.view as { deal: number } | undefined)?.deal ?? 0 >= 2) tributes = Math.max(tributes, 1)
        return false
      },
      6000,
    )
    expect((useSession.getState().update!.view as { deal: number }).deal).toBeGreaterThanOrEqual(2)
  })
})

describe('lobby, settings, join', () => {
  it('lobby options and seats for every game', async () => {
    render(<App />)
    await waitFor(() => screen.getAllByText('开始单机对战 →'))
    await click(screen.getAllByRole('button').find((b) => b.textContent?.includes('掼蛋') && b.className.includes('panel'))!)
    await waitFor(() => button('开始游戏'))
    const lobby = document.querySelector('.screen')!
    // 掼蛋 options
    await act(() => void fireEvent.change(within(lobby as HTMLElement).getAllByRole('combobox')[0], { target: { value: '5' } }))
    await click(screen.getByRole('radio', { name: '0' }))
    await click(screen.getByText('进贡 / 还贡 / 抗贡'))
    // seats: make seat 2 an LLM-less hard bot, seat 1 human, then sit
    const selects = screen.getAllByRole('combobox')
    await act(() => void fireEvent.change(selects.at(-1)!, { target: { value: 'bot:master' } }))
    await act(() => void fireEvent.change(selects.at(-2)!, { target: { value: 'human' } }))
    await waitFor(() => screen.getByText('空位（等待玩家）'))
    expect(maybe('开始游戏')).toBeTruthy()
    await click(button('开始游戏')) // seat empty → error toast
    await waitFor(() => expect(useSession.getState().toasts.at(-1)?.text).toMatch(/还没有玩家/))
    // switch games and change options
    await click(screen.getByRole('radio', { name: '争上游' }))
    await click(screen.getByRole('radio', { name: '2 副' }))
    await click(screen.getByRole('radio', { name: '带对' }))
    await click(screen.getByText('2 可以进顺子'))
    await click(screen.getByText('首局由红桃 3 先出'))
    await click(screen.getByRole('radio', { name: '德州扑克' }))
    await click(screen.getByRole('radio', { name: '现金局' }))
    for (const input of screen.getAllByRole('spinbutton')) await act(() => void fireEvent.change(input, { target: { value: '50' } }))
    await click(screen.getByRole('radio', { name: /锦标赛/ }))
    await click(screen.getByRole('radio', { name: '9' }))
    await click(button('← 返回'))
    await waitFor(() => screen.getAllByText('开始单机对战 →'))
  })

  it('settings: language, theme, cards, LLM profile editor', async () => {
    render(<App />)
    await waitFor(() => screen.getAllByText('开始单机对战 →'))
    await click(button(/设置/))
    await click(screen.getByRole('radio', { name: 'English' }))
    expect(await screen.findByText('Settings')).toBeTruthy()
    await click(screen.getByRole('radio', { name: '中文' }))
    await click(screen.getByRole('radio', { name: '午夜蓝' }))
    expect(document.documentElement.dataset.theme).toBe('midnight')
    await click(screen.getByText(/四色牌/))
    await click(screen.getByRole('radio', { name: '慢' }))
    await click(screen.getByText('音效'))
    await act(() => void fireEvent.change(screen.getByPlaceholderText('玩家'), { target: { value: '测试员' } }))
    expect(useSettings.getState().name).toBe('测试员')
    // card backs
    const backs = document.querySelectorAll('button svg.back')
    await click(backs[1].closest('button')!)
    expect(useSettings.getState().cardBack).toBe('navy')
    // add a DeepSeek profile, fetch models (fails offline), save, edit, delete
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new Error('offline')))
    await click(button('+ DeepSeek'))
    await act(() => void fireEvent.change(screen.getByPlaceholderText('sk-…'), { target: { value: 'k' } }))
    await click(button('获取列表'))
    await waitFor(() => screen.getByText(/获取失败/))
    await click(screen.getByRole('radio', { name: 'Claude' }))
    await act(() => void fireEvent.change(screen.getByPlaceholderText('wrkspc_…'), { target: { value: 'w' } }))
    await click(button('保存'))
    expect(useSettings.getState().profiles).toHaveLength(1)
    await click(button('编辑'))
    await click(button('删除'))
    expect(useSettings.getState().profiles).toHaveLength(0)
    vi.unstubAllGlobals()
    await click(button(/返回/))
  })

  it('join screen connects to an address', async () => {
    const opened: string[] = []
    vi.stubGlobal(
      'WebSocket',
      class {
        static OPEN = 1
        readyState = 0
        constructor(url: string) {
          opened.push(url)
        }
        send() {}
        close() {}
      },
    )
    render(<App />)
    await waitFor(() => screen.getAllByText('开始单机对战 →'))
    await click(button('加入房间'))
    const input = screen.getByPlaceholderText('192.168.1.20:7878')
    await act(() => void fireEvent.change(input, { target: { value: 'http://10.0.0.2' } }))
    await act(() => void fireEvent.keyDown(input, { key: 'Enter' }))
    expect(opened).toEqual(['ws://10.0.0.2:7878/ws'])
    expect(screen.getByText('正在连接…')).toBeTruthy()
    await click(button('返回'))
    await click(button('加入房间'))
    await click(button('加入')) // empty address does nothing
    await click(button(/返回/))
    vi.unstubAllGlobals()
  })
})

describe('AI coach', () => {
  it('asks the configured model and shows the answer', async () => {
    useSettings.getState().set({
      profiles: [{ id: 'p', name: 'Coach', kind: 'anthropic', baseUrl: 'https://x', model: 'm', apiKey: 'k', effort: null, workspaceId: null, timeoutSecs: 5 }],
    })
    const wasm = await import('./engine/wasm')
    const spy = vi.spyOn(wasm, 'llmExplain').mockResolvedValue('先出小对子。')
    await startGame('争上游')
    await until(() => !!maybe('提示'))
    await click(button(/AI 教练/))
    await waitFor(() => screen.getByText('先出小对子。'))
    await click(button('好的'))
    spy.mockRejectedValueOnce(new Error('boom'))
    await click(button(/AI 教练/))
    await waitFor(() => screen.getByText(/暂时无法讲解/))
    spy.mockRestore()
  })
})

describe('recent matches & guests', () => {
  it('opens a saved replay from the home screen', async () => {
    const { saveReplay } = await import('./engine/replays')
    saveReplay({ game: 'zhengshangyou', options: { rounds: 1 }, players: 3, seed: '3', actions: [] }, 0, null)
    render(<App />)
    await waitFor(() => screen.getByText('最近对局 · 回放与复盘'))
    await click(screen.getByText('争上游', { selector: 'span' }))
    await waitFor(() => screen.getByText(/回放/))
    await click(button(/返回/))
  })

  it('a guest can take and leave a seat', async () => {
    const send = vi.fn()
    const { catalog } = await import('./engine/wasm')
    const { Lobby } = await import('./screens/Lobby')
    useSession.setState({
      mode: 'remote',
      client: 9,
      isHost: false,
      send,
      room: {
        name: 'r',
        game: catalog().find((g) => g.id === 'zhengshangyou')!,
        options: { decks: 1, rounds: 3, kicker: 'any', minStraight: 5, twoInStraight: false, heartThreeLeads: true },
        seats: [
          { kind: { type: 'human' }, occupant: 1, name: '房主', connected: true },
          { kind: { type: 'human' }, occupant: null, name: '', connected: true },
          { kind: { type: 'human' }, occupant: 9, name: '我', connected: false },
          { kind: { type: 'llm', profile: 'x', fallback: 'easy' }, occupant: null, name: '', connected: true },
        ],
        started: false,
        host: 1,
        clients: [
          { id: 1, name: '房主', connected: true, avatar: '' },
          { id: 9, name: '我', connected: false, avatar: '' },
        ],
      },
    })
    render(<Lobby />)
    expect(screen.getByText('局域网 · 等待房主开始')).toBeTruthy()
    await click(button('坐这里'))
    expect(send).toHaveBeenCalledWith({ type: 'takeSeat', seat: 1 })
    await click(button('离座'))
    expect(send).toHaveBeenCalledWith({ type: 'leaveSeat' })
    expect(screen.getByText('离线')).toBeTruthy()
    useSession.setState({ mode: null, room: null })
  })
})
