import { expect, startLocal, step, test } from './fixtures'

const profile = { id: 'ds', name: 'DeepSeek', kind: 'openAiCompatible', baseUrl: 'https://llm.test/v1', model: 'deepseek-flash', apiKey: 'k', effort: null, workspaceId: null, timeoutSecs: 10 }

test('an LLM seat plays through the OpenAI-compatible API; the coach answers', async ({ page }) => {
  let calls = 0
  await page.route('https://llm.test/**', async (route) => {
    const url = route.request().url()
    calls++
    const body = url.endsWith('/models')
      ? { data: [{ id: 'deepseek-flash' }] }
      : { choices: [{ message: { content: url.includes('chat') && calls % 7 === 0 ? 'not json at all' : '{"choice": 0, "reason": "先出小牌"}' } }] }
    await route.fulfill({ status: 200, contentType: 'application/json', headers: { 'access-control-allow-origin': '*' }, body: JSON.stringify(body) })
  })
  await page.addInitScript((p) => {
    localStorage.setItem('playcard.settings.v1', JSON.stringify({ lang: 'zh', botSpeed: 'fast', profiles: [p] }))
  }, profile)
  await startLocal(page, '争上游', async () => {
    await page.getByRole('radio', { name: '1', exact: true }).first().click()
    await page.getByRole('combobox').nth(2).selectOption('llm:ds')
  })
  for (let i = 0; i < 600; i++) {
    if (await page.getByText('比赛结束').count()) break
    if (!(await step(page))) await page.waitForTimeout(100)
  }
  expect(calls).toBeGreaterThan(0)
  await page.getByRole('button', { name: '再来一场' }).click()
  await page.getByRole('button', { name: /AI 教练/ }).click()
  await expect(page.getByRole('dialog').or(page.locator('.modal'))).toBeVisible()
})

test('settings: fetch the model list', async ({ page }) => {
  await page.route('https://api.deepseek.com/**', (route) =>
    route.fulfill({ status: 200, contentType: 'application/json', headers: { 'access-control-allow-origin': '*' }, body: JSON.stringify({ data: [{ id: 'deepseek-flash' }, { id: 'deepseek-v4-pro' }] }) }),
  )
  await page.goto('/')
  await page.getByRole('button', { name: /设置/ }).click()
  await page.getByRole('button', { name: '+ DeepSeek' }).click()
  await page.getByPlaceholder('sk-…').fill('k')
  await page.getByRole('button', { name: '获取列表' }).click()
  await expect(page.getByText('共 2 个模型')).toBeVisible()
})
