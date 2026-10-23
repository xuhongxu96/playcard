import { readFileSync, readdirSync, statSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { describe, expect, it } from 'vitest'
import { renderHook } from '@testing-library/react'
import { EN } from './i18n.en'
import { t, translate, useT } from './i18n'
import { useSettings } from './settings'

const SRC = resolve(process.cwd(), 'src')
const CJK = /[一-鿿]/

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((f) => {
    const p = join(dir, f)
    if (statSync(p).isDirectory()) return ['generated', 'wasm', 'test'].includes(f) ? [] : files(p)
    return /\.(ts|tsx)$/.test(f) && !/(\.test\.|i18n\.en)/.test(f) ? [p] : []
  })
}

describe('i18n', () => {
  it('every Chinese UI string has an English translation', () => {
    // Intentionally untranslated: avatar initial, and the language picker label.
    const allowed = new Set(['智', '中文'])
    const missing: string[] = []
    for (const f of files(SRC)) {
      for (const line of readFileSync(f, 'utf8').split('\n')) {
        if (/^\s*(\/\/|\*)/.test(line)) continue
        for (const m of line.matchAll(/'([^'\n]*)'/g)) {
          if (CJK.test(m[1]) && !(m[1] in EN) && !allowed.has(m[1])) missing.push(`${f}: ${m[1]}`)
        }
      }
    }
    expect(missing).toEqual([])
  })

  it('no orphan translations', () => {
    const all = files(SRC).map((f) => readFileSync(f, 'utf8')).join('\n')
    const orphans = Object.keys(EN).filter((k) => !all.includes(`'${k}'`) && !all.includes(k))
    expect(orphans).toEqual([])
  })

  it('fills placeholders and falls back to the key', () => {
    expect(translate('zh', '第 {r}/{n} 局', { r: 1, n: 3 })).toBe('第 1/3 局')
    expect(translate('en', '第 {r}/{n} 局', { r: 1, n: 3 })).toBe('Deal 1/3')
    expect(translate('en', '没有这个词')).toBe('没有这个词')
    expect(translate('zh', '{x} 缺', {})).toBe('{x} 缺')
  })

  it('t and useT follow the language setting', () => {
    useSettings.getState().set({ lang: 'en' })
    expect(t('出牌')).toBe('Play')
    const { result, rerender } = renderHook(() => useT())
    expect(result.current('出牌')).toBe('Play')
    useSettings.getState().set({ lang: 'zh' })
    rerender()
    expect(result.current('出牌')).toBe('出牌')
  })
})
