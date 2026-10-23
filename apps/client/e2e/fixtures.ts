import { test as base, expect, type Page } from '@playwright/test'

/** Every test fails on page errors / console errors, and counts sounds. */
export const test = base.extend<{ errors: string[] }>({
  errors: [
    async ({ page }, use) => {
    const errors: string[] = []
    page.on('pageerror', (e) => errors.push(`pageerror: ${e.message}`))
    page.on('console', (m) => m.type() === 'error' && errors.push(`console: ${m.text()}`))
    page.on('crash', () => errors.push('page crashed'))
    page.on('worker', (w) => w.on('console', (m) => m.type() === 'error' && errors.push(`worker: ${m.text()}`)))
    await page.addInitScript(() => {
      const w = window as unknown as { __sounds: number[]; AudioContext: typeof AudioContext }
      w.__sounds = []
      const Orig = w.AudioContext
      if (!Orig) return
      w.AudioContext = class extends Orig {
        createOscillator() {
          const o = super.createOscillator()
          const start = o.start.bind(o)
          o.start = (...a: Parameters<OscillatorNode['start']>) => {
            w.__sounds.push(performance.now())
            return start(...a)
          }
          return o
        }
      } as typeof AudioContext
      localStorage.setItem('playcard.settings.v1', JSON.stringify({ lang: 'zh', botSpeed: 'fast' }))
    })
    await use(errors)
    expect(errors).toEqual([])
    },
    { auto: true },
  ],
})
export { expect }

export async function startLocal(page: Page, game: string, setup?: () => Promise<void>) {
  await page.goto('/')
  await page.locator('button.panel', { hasText: game }).click()
  await page.getByRole('button', { name: '开始游戏' }).waitFor()
  await setup?.()
  await page.getByRole('button', { name: '开始游戏' }).click()
  await page.locator('.table-screen').waitFor()
}

const tap = async (page: Page, name: RegExp | string) => {
  const b = page.getByRole('button', { name, exact: typeof name === 'string' })
  // The button may vanish between checks (the game moves on): never wait long.
  if ((await b.count()) && (await b.first().isEnabled({ timeout: 1000 }).catch(() => false))) {
    await b.first().click({ timeout: 2000 }).catch(() => {})
    return true
  }
  return false
}

/** Take one sensible action if it is my turn; false when there is nothing to do. */
export async function step(page: Page, holdem: 'call' | 'shove' = 'call'): Promise<boolean> {
  if (await page.getByRole('button', { name: /^(进贡|还贡)$/ }).count()) {
    await page.locator('.hand-card:not(.disabled)').last().dispatchEvent('pointerdown').catch(() => {})
    return tap(page, /^(进贡|还贡)$/)
  }
  // 斗地主 bidding: always bid the most, else pass.
  if (await tap(page, '3 分')) return true
  if (await tap(page, '不叫')) return true
  if (await tap(page, '提示')) {
    if (!(await tap(page, '出牌'))) await tap(page, '不出')
    return true
  }
  if (await tap(page, '要不起')) return true
  if (holdem === 'shove') {
    const slider = page.locator('input[type=range]')
    if (await slider.count()) {
      await slider.evaluate((el: HTMLInputElement) => {
        const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!
        set.call(el, el.max)
        el.dispatchEvent(new Event('input', { bubbles: true }))
      })
      if (await tap(page, '全下')) return true
    }
  }
  if (await tap(page, /^跟注/)) return true
  if (await tap(page, '过牌')) return true
  if (await tap(page, '继续下一局')) return true
  if (await tap(page, '下一手')) return true
  // A match can end before the test is done with it: play another.
  return tap(page, '再来一场')
}

export async function soundsSince(page: Page, t: number) {
  return page.evaluate((t) => (window as unknown as { __sounds: number[] }).__sounds.filter((x) => x > t).length, t)
}
