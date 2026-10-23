// The app's screens that only exist on desktop/mobile (hosting, discovery).
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

const invoke = vi.fn(async (cmd: string, _args?: unknown) => {
  if (cmd === 'host_start') return { port: 7878, token: 'tok', urls: ['http://192.168.1.5:7878/'] }
  if (cmd === 'discover_rooms') return [{ name: '客厅', addrs: ['192.168.1.9'], port: 7878 }]
  return []
})
let hostMsg: ((m: unknown) => void) | null = null
vi.mock('./engine/platform', () => ({
  isTauri: true,
  isTouch: false,
  invoke: (cmd: string, args?: unknown) => invoke(cmd, args),
  listen: async (_e: string, cb: (m: unknown) => void) => {
    hostMsg = cb
    return () => (hostMsg = null)
  },
}))

describe('desktop / mobile app', () => {
  it('creates a LAN room and shows the invite QR code', async () => {
    const { App } = await import('./App')
    render(<App />)
    await waitFor(() => screen.getAllByText('开始单机对战 →'))
    fireEvent.click(screen.getByRole('button', { name: '创建房间' }))
    fireEvent.change(screen.getByDisplayValue(/的牌桌/), { target: { value: '客厅' } })
    await act(async () => void fireEvent.click(screen.getByRole('button', { name: '创建并邀请' })))
    expect(invoke).toHaveBeenCalledWith('host_start', { name: '客厅' })
    // The native room answers through host-msg events.
    const { catalog } = await import('./engine/wasm')
    await act(async () => {
      hostMsg!({ type: 'welcome', client: 1, token: 'tok', host: true, version: 1 })
      hostMsg!({
        type: 'room',
        room: { name: '客厅', game: catalog()[0], options: {}, seats: [], started: false, host: 1, clients: [] },
      })
    })
    await waitFor(() => screen.getByText('邀请同一 Wi-Fi 下的朋友'))
    await waitFor(() => expect(screen.getByAltText('加入二维码')).toBeTruthy())
    expect(screen.getByText('http://192.168.1.5:7878/')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: '← 返回' }))
    expect(invoke).toHaveBeenCalledWith('host_stop', undefined)
  })

  it('discovers rooms nearby and joins one', async () => {
    const opened: string[] = []
    vi.stubGlobal(
      'WebSocket',
      class {
        static OPEN = 1
        constructor(url: string) {
          opened.push(url)
        }
        send() {}
        close() {}
      },
    )
    const { App } = await import('./App')
    render(<App />)
    await waitFor(() => screen.getAllByText('开始单机对战 →'))
    fireEvent.click(screen.getByRole('button', { name: '加入房间' }))
    await waitFor(() => screen.getByText('客厅'))
    fireEvent.click(screen.getByRole('button', { name: '刷新' }))
    await waitFor(() => screen.getByText('客厅'))
    fireEvent.click(screen.getByText('客厅'))
    expect(opened).toEqual(['ws://192.168.1.9:7878/ws'])
    vi.unstubAllGlobals()
  })
})
