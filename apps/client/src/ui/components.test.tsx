import { act, fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { Hand } from './Hand'
import { Card, CardBack, SuitIcon, parseCard, suitColor } from './Card'
import { sfx, stopAllSounds } from './sfx'
import { sounds } from '../test/setup'
import { useSession } from '../engine/store'
import { useSettings } from '../engine/settings'
import { ClimbingTable } from '../games/ClimbingTable'
import { HoldemTable } from '../games/HoldemTable'
import { room, update, viewAt } from '../test/fixtures'

describe('cards', () => {
  it('render every card, back variants, suit icons and colours', () => {
    const codes = ['2S', 'TH', 'JC', 'QD', 'KS', 'AH', 'AS', 'LJ', 'BJ']
    render(
      <div>
        {codes.map((c) => (
          <Card key={c} code={c} level wild={c === '2S'} dim={c === 'TH'} />
        ))}
        <CardBack variant="jade" />
        <SuitIcon suit="D" />
        <SuitIcon suit="C" color="red" />
      </div>,
    )
    expect(screen.getAllByRole('img')).toHaveLength(codes.length)
    expect(parseCard('LJ')).toEqual({ rank: 'LJ', suit: 'J' })
    expect(suitColor('D', true)).toBe('var(--card-blue)')
    expect(suitColor('C', true)).toBe('var(--card-green)')
    expect(suitColor('J', false, 'LJ')).toBe('var(--card-black)')
  })
})

describe('Hand', () => {
  const cards = Array.from({ length: 27 }, (_, i) => ['2S', '3H', '4C', '5D', '6S', '7H', '8C', '9D', 'TS'][i % 9])

  it('tap, swipe-select, disabled and single mode; two rows when narrow', () => {
    const onChange = vi.fn()
    Object.defineProperty(HTMLElement.prototype, 'clientWidth', { configurable: true, get: () => 300 })
    const { container, rerender } = render(<Hand cards={cards} selected={new Set()} onChange={onChange} disabled={new Set([3])} glow={['2S']} />)
    const handCards = container.querySelectorAll('.hand-card')
    // two rows: 27 cards in 300px
    const tops = new Set([...handCards].map((c) => (c as HTMLElement).style.transform))
    expect(tops.size).toBeGreaterThan(1)
    expect(container.querySelector('.fresh')).not.toBeNull()

    // tap
    act(() => void fireEvent.pointerDown(handCards[0]))
    expect(onChange).toHaveBeenLastCalledWith(new Set([0]))
    // swipe over another card selects it too
    document.elementFromPoint = () => handCards[1]
    act(() => void fireEvent.pointerMove(container.querySelector('.hand')!, { clientX: 1, clientY: 1 }))
    expect(onChange).toHaveBeenLastCalledWith(new Set([1]))
    act(() => void window.dispatchEvent(new Event('pointerup')))
    act(() => void fireEvent.pointerMove(container.querySelector('.hand')!, { clientX: 1, clientY: 1 }))
    expect(onChange).toHaveBeenCalledTimes(2)
    // disabled card ignored
    act(() => void fireEvent.pointerDown(handCards[3]))
    expect(onChange).toHaveBeenCalledTimes(2)
    // deselect a selected card; single mode replaces the selection
    rerender(<Hand cards={cards} selected={new Set([0])} onChange={onChange} single />)
    act(() => void fireEvent.pointerDown(container.querySelectorAll('.hand-card')[0]))
    expect(onChange).toHaveBeenLastCalledWith(new Set())
    act(() => void fireEvent.pointerDown(container.querySelectorAll('.hand-card')[5]))
    expect(onChange).toHaveBeenLastCalledWith(new Set([5]))
    document.elementFromPoint = () => null
  })
})

describe('sounds', () => {
  it('only during a match; dropped while suspended; stopped on leave', async () => {
    sounds.length = 0
    useSettings.getState().set({ sound: true })
    sfx.play()
    expect(sounds).toHaveLength(0) // not in a game
    useSession.setState({ mode: 'local', room: room('zhengshangyou', 3), update: update('zhengshangyou', {}) })
    for (const f of Object.values(sfx)) f()
    expect(sounds.length).toBeGreaterThan(5)
    // A suspended context (WebKit before a gesture) drops sounds instead of queueing.
    stopAllSounds()
    const Running = globalThis.AudioContext
    class Suspended extends (Running as unknown as { new (): { state: string } }) {
      state = 'suspended'
    }
    ;(globalThis as unknown as { AudioContext: unknown }).AudioContext = Suspended
    const n = sounds.length
    sfx.turn()
    expect(sounds.length).toBe(n)
    ;(globalThis as unknown as { AudioContext: unknown }).AudioContext = Running
    // Leaving the table closes the context.
    useSession.setState({ update: null })
    useSettings.getState().set({ sound: false })
    sfx.play()
    expect(sounds.length).toBe(n)
    useSession.setState({ mode: null, room: null })
  })
})

describe('tables', () => {
  it('掼蛋: ambiguous selection asks which combo to play', () => {
    const v = viewAt('guandan', 4, 0) as { view: Record<string, unknown> }
    const view = { ...v.view, phase: { type: 'playing' }, turn: 0, last: null, level: 2, hand: ['TS', 'JS', 'QS', 'KS', 'AS', '3D'] }
    const sendAction = vi.fn()
    useSession.setState({ act: sendAction })
    render(<ClimbingTable update={update('guandan', view)} room={room('guandan', 4)} />)
    const hand = document.querySelectorAll('.hand-card')
    // Displayed strongest first: AS KS QS JS TS 3D. The spades are a straight or a straight flush.
    for (const i of [0, 1, 2, 3, 4]) act(() => void fireEvent.pointerDown(hand[i]))
    fireEvent.click(screen.getByRole('button', { name: '出牌' }))
    expect(screen.getByText('这手牌可以有多种出法')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: /同花顺/ }))
    expect(sendAction).toHaveBeenCalledWith(expect.objectContaining({ type: 'play', combo: expect.objectContaining({ kind: 'straightFlush' }) }))
    fireEvent.click(screen.getByRole('button', { name: '重选' }))
  })

  it('掼蛋: match over, waiting for others, return phase banner', () => {
    const v = viewAt('guandan', 4, 0) as { view: Record<string, unknown> }
    const base = room('guandan', 4)
    const r1 = render(
      <ClimbingTable
        update={update('guandan', { ...v.view, phase: { type: 'matchOver', winner: 0 } }, { toAct: [], outcome: { scores: [1, -1, 1, -1], ranking: [0, 2, 1, 3], summary: '' } })}
        room={base}
      />,
    )
    expect(screen.getByText(/过 A 夺冠/)).toBeTruthy()
    r1.unmount()
    const result = { ranking: [1, 3, 0, 2], winnerTeam: 1, upgrade: 3, levelsBefore: [2, 2], levelsAfter: [2, 5], leftovers: [['3S'], [], ['4D'], []] }
    const r2 = render(<ClimbingTable update={update('guandan', { ...v.view, phase: { type: 'dealOver', ready: [true, false, false, false] }, lastResult: result }, { toAct: [1] })} room={base} />)
    expect(screen.getByText('等待其他玩家…')).toBeTruthy()
    r2.unmount()
    render(<ClimbingTable update={update('guandan', { ...v.view, phase: { type: 'return' }, tributeOptions: [] }, { toAct: [2] })} room={base} />)
    expect(screen.getByText('等待还贡…')).toBeTruthy()
  })

  it('德州: match-over summary and spectating', () => {
    const v = viewAt('texas-holdem', 3, 0) as { view: Record<string, unknown> }
    const send = vi.fn()
    useSession.setState({ isHost: true, send })
    render(
      <HoldemTable
        update={update('texas-holdem', { ...v.view, phase: { type: 'matchOver' }, legal: null }, { toAct: [], outcome: { scores: [4000, -2000, -2000], ranking: [0, 1, 2], summary: '' } })}
        room={room('texas-holdem', 3)}
      />,
    )
    expect(screen.getByText(/比赛结束 · 共/)).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: '返回大厅' }))
    expect(send).toHaveBeenCalledWith({ type: 'stop' })
    const spectator = viewAt('texas-holdem', 3, -1 as never) as { view: Record<string, unknown> }
    render(<HoldemTable update={update('texas-holdem', { ...spectator.view, me: null }, { seat: null })} room={room('texas-holdem', 3)} />)
  })
})
