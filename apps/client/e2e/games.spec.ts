import { expect, soundsSince, startLocal, step, test } from './fixtures'

test('德州: 跟注 repeatedly, raise, fold — the game keeps going without errors', async ({ page, errors }) => {
  await startLocal(page, '德州扑克')
  let calls = 0
  for (let i = 0; i < 400 && calls < 12; i++) {
    // Calling everything busts quickly: start a new match and keep going.
    if (await page.getByText('你已出局，可继续观战').count()) {
      await page.getByRole('button', { name: '菜单' }).click()
      await page.getByRole('button', { name: '结束对局，回到大厅' }).click()
      await page.getByRole('button', { name: '开始游戏' }).click()
      continue
    }
    const call = page.getByRole('button', { name: /^跟注/ })
    if (await call.count()) {
      await call.click({ timeout: 2000 }).catch(() => {})
      calls++
    } else if (!(await step(page))) await page.waitForTimeout(100)
  }
  expect(calls).toBeGreaterThanOrEqual(12)
  // Raise via pot shortcut, then fold a later hand.
  for (let i = 0; i < 200; i++) {
    if (await page.getByRole('button', { name: '½池' }).count()) {
      await page.getByRole('button', { name: '½池' }).click()
      await page.getByRole('button', { name: /^(加注到|下注) / }).click()
      break
    }
    if (!(await step(page))) await page.waitForTimeout(100)
  }
  for (let i = 0; i < 200; i++) {
    if (await page.getByRole('button', { name: '弃牌' }).count()) {
      await page.getByRole('button', { name: '弃牌' }).click()
      break
    }
    if (!(await step(page))) await page.waitForTimeout(100)
  }
  await expect(page.locator('.table-screen')).toBeVisible()
  expect(errors).toEqual([])
})

test('德州: bust out, AI plays on; ending the match or leaving silences everything', async ({ page }) => {
  await startLocal(page, '德州扑克')
  for (let i = 0; i < 600; i++) {
    if (await page.getByText('你已出局，可继续观战').count()) break
    if (!(await step(page, 'shove'))) await page.waitForTimeout(100)
  }
  await expect(page.getByText('你已出局，可继续观战')).toBeVisible()
  await page.getByRole('button', { name: '菜单' }).click()
  await page.getByRole('button', { name: '结束对局，回到大厅' }).click()
  let t = await page.evaluate(() => performance.now())
  await page.waitForTimeout(3000)
  expect(await soundsSince(page, t + 200)).toBe(0)

  await page.getByRole('button', { name: '开始游戏' }).click()
  await page.locator('.table-screen').waitFor()
  await page.waitForTimeout(1500)
  await page.getByRole('button', { name: '菜单' }).click()
  await page.getByRole('button', { name: '退出到首页' }).click()
  t = await page.evaluate(() => performance.now())
  await page.waitForTimeout(3000)
  expect(await soundsSince(page, t + 200)).toBe(0)
})

test('争上游: full match, counter, replay & review', async ({ page }) => {
  await startLocal(page, '争上游', async () => {
    await page.getByRole('radio', { name: '1', exact: true }).first().click()
  })
  await page.getByRole('button', { name: '记牌器' }).click()
  await expect(page.getByText(/记牌器 · 未出现的牌/)).toBeVisible()
  await page.getByRole('button', { name: '记牌器' }).click()
  for (let i = 0; i < 600; i++) {
    if (await page.getByText('比赛结束').count()) break
    if (!(await step(page))) await page.waitForTimeout(100)
  }
  await page.getByRole('button', { name: '回放与复盘' }).click()
  await page.getByRole('button', { name: '下一个我的决策' }).click()
  await expect(page.getByText(/大师 AI/)).toBeVisible()
  await expect(page.getByText(/一致|有分歧/)).toBeVisible({ timeout: 30_000 })
  await page.getByRole('button', { name: '⏭' }).click()
  await page.getByRole('button', { name: /返回/ }).click()
  await page.getByRole('button', { name: '再来一场' }).click()
  await page.locator('.table-screen').waitFor()
})

test('掼蛋: deal → tribute/return animation → next deal; menu works', async ({ page }) => {
  await startLocal(page, '掼蛋')
  let sawFlight = false
  for (let i = 0; i < 2500 && !sawFlight; i++) {
    if (await page.locator('.tribute-flight').count()) sawFlight = true
    else if (!(await step(page))) await page.waitForTimeout(80)
  }
  expect(sawFlight || (await page.getByText('抗贡!').count()) > 0).toBe(true)
  await page.getByRole('button', { name: '菜单' }).click()
  await page.getByRole('button', { name: '继续游戏' }).click()
  await expect(page.getByRole('button', { name: '继续游戏' })).toHaveCount(0)
})

test('English UI', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('playcard.settings.v1', JSON.stringify({ lang: 'en', botSpeed: 'fast' })))
  await page.goto('/')
  await expect(page.getByText('Play vs AI').first()).toBeVisible()
  await page.locator('button.panel', { hasText: 'Guan Dan' }).click()
  await page.getByRole('button', { name: 'Start' }).click()
  await expect(page.getByRole('button', { name: 'Card counter' })).toBeVisible()
})

test('斗地主: bid, play a match with practice hints, rules & stats afterwards', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('playcard.settings.v1', JSON.stringify({ lang: 'zh', botSpeed: 'fast', coach: true })))
  await startLocal(page, '斗地主', async () => {
    await page.getByRole('radio', { name: '1', exact: true }).first().click()
  })
  for (let i = 0; i < 600; i++) {
    if (await page.getByText('比赛结束').count()) break
    if (!(await step(page))) await page.waitForTimeout(100)
  }
  await expect(page.getByText('比赛结束')).toBeVisible()
  await page.getByRole('button', { name: '回放与复盘' }).click()
  await page.getByRole('button', { name: '分析本局' }).click()
  await expect(page.getByText(/与大师一致/)).toBeVisible({ timeout: 60_000 })
  await page.getByRole('button', { name: /返回/ }).click()
  // The match-over dialog offers the way home directly.
  await page.getByRole('button', { name: '退出到首页' }).click()
  await page.getByRole('button', { name: /战绩/ }).click()
  await expect(page.getByText('场次').first()).toBeVisible()
  await page.getByRole('button', { name: /返回/ }).click()
  await page.getByRole('button', { name: /📖/ }).click()
  await page.getByRole('radio', { name: '德州扑克' }).click()
  await expect(page.getByText('皇家同花顺')).toBeVisible()
})

test('德州: the hand summary waits once the mouse moves', async ({ page }) => {
  await startLocal(page, '德州扑克')
  // Play (call / check only — never "next hand") until a summary counts down for me.
  for (let i = 0; i < 600; i++) {
    if (await page.getByText(/秒后自动进入下一手/).count()) break
    if (await page.getByText('你已出局，可继续观战').count()) {
      await page.getByRole('button', { name: '菜单' }).click()
      await page.getByRole('button', { name: '结束对局，回到大厅' }).click()
      await page.getByRole('button', { name: '开始游戏' }).click()
      continue
    }
    const act = page.getByRole('button', { name: /^跟注|^过牌$/ })
    if (await act.count()) await act.first().click({ timeout: 1000 }).catch(() => {})
    else await page.waitForTimeout(100)
  }
  await expect(page.getByText(/秒后自动进入下一手/)).toBeVisible()
  await page.waitForTimeout(600)
  await page.mouse.move(40, 40)
  await page.mouse.move(80, 90)
  await expect(page.getByText('已暂停自动继续')).toBeVisible()
  await page.waitForTimeout(13_000)
  await expect(page.locator('.hand-summary')).toBeVisible()
  await page.getByRole('button', { name: '下一手' }).click()
})
