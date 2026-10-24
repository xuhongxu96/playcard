import { readFileSync } from 'node:fs'
import { test } from '@playwright/test'
const DIR = '/private/tmp/claude-502/-Users-xhx-repo-playcard/23f1f6d3-c5b3-44cc-a4a7-a824f8c07ca4/scratchpad/shots'
const data = readFileSync('/private/tmp/claude-502/-Users-xhx-repo-playcard/23f1f6d3-c5b3-44cc-a4a7-a824f8c07ca4/scratchpad/ls/replays.json', 'utf8')
for (const k of [0, 1, 2]) {
  test(`user replay ${k}`, async ({ page }) => {
    page.on('pageerror', (e) => console.log(k, 'pageerror', e.message))
    page.on('console', (m) => m.type() === 'error' && console.log(k, 'console', m.text().slice(0, 200)))
    await page.addInitScript((d) => {
      localStorage.setItem('playcard.replays.v1', d)
      localStorage.setItem('playcard.settings.v1', JSON.stringify({ lang: 'zh' }))
    }, data)
    await page.goto('/')
    await page.locator('button', { hasText: /步/ }).nth(k).click()
    await page.waitForTimeout(1500)
    await page.screenshot({ path: `${DIR}/u${k}-0.png` })
    const nx = page.getByRole('button', { name: '▶|' })
    if (await nx.count()) {
      for (let i = 0; i < 8; i++) await nx.click()
      await page.waitForTimeout(800)
      await page.screenshot({ path: `${DIR}/u${k}-8.png` })
      await page.getByRole('button', { name: '下一个我的决策' }).click()
      await page.waitForTimeout(2000)
      await page.screenshot({ path: `${DIR}/u${k}-mine.png` })
    }
  })
}
