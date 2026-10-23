import { spawn, type ChildProcess } from 'node:child_process'
import { resolve } from 'node:path'
import { expect, step, test } from './fixtures'

// Two browsers on a headless LAN host. Each test runs its own playcard-server
// (projects run in parallel; a shared room would mix their games up).
const ROOT = resolve(process.cwd(), '../..')
let server: ChildProcess
let base = ''

test.beforeEach(async ({}, info) => {
  const port = 7900 + info.parallelIndex * 7 + (info.repeatEachIndex % 7)
  base = `http://localhost:${port}`
  server = spawn(resolve(ROOT, 'target/release/playcard-server'), ['--port', String(port), '--web', 'apps/client/dist', '--no-mdns', '--token', 'e2e-host'], {
    cwd: ROOT,
    stdio: 'ignore',
  })
  for (let i = 0; i < 100; i++) {
    try {
      if ((await fetch(`${base}/api/info`)).ok) return
    } catch {
      /* not up yet */
    }
    await new Promise((r) => setTimeout(r, 100))
  }
  throw new Error('playcard-server did not start')
})

test.afterEach(() => {
  server.kill()
})
test('host and guest play together; the guest reconnects after a reload', async ({ browser }) => {
  test.setTimeout(300_000) // two browsers + a native host: slow on a busy machine
  const host = await (await browser.newContext({ locale: 'zh-CN' })).newPage()
  const guest = await (await browser.newContext({ locale: 'zh-CN' })).newPage()
  const errors: string[] = []
  for (const p of [host, guest]) {
    p.on('pageerror', (e) => errors.push(e.message))
    await p.addInitScript(() => localStorage.setItem('playcard.settings.v1', JSON.stringify({ lang: 'zh', botSpeed: 'fast' })))
  }
  await host.goto(`${base}/?host=e2e-host`)
  await host.getByRole('button', { name: '开始游戏' }).waitFor()
  await host.getByRole('radio', { name: '争上游' }).click()
  await host.getByRole('combobox').nth(2).selectOption('human')
  await guest.goto(`${base}/`)
  await guest.getByRole('button', { name: '坐这里' }).click()
  await host.waitForTimeout(300)
  await host.getByRole('button', { name: '开始游戏' }).click()
  await guest.locator('.table-screen').waitFor()
  for (let i = 0; i < 40; i++) {
    await step(host)
    await step(guest)
  }
  await guest.reload()
  await guest.locator('.table-screen').waitFor()
  await expect(guest.locator('.hand-card').first()).toBeVisible()
  await host.getByRole('button', { name: '菜单' }).click()
  await host.getByRole('button', { name: '结束对局，回到大厅' }).click()
  await guest.getByText('局域网 · 等待房主开始').waitFor()
  expect(errors).toEqual([])
})
