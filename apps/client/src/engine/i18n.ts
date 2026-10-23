// Minimal i18n: Chinese source strings are the keys; `en` maps them to English.
// `{name}` placeholders are filled from `vars`.
import { useSettings } from './settings'
import { EN } from './i18n.en'

export type Lang = 'zh' | 'en'

function fill(s: string, vars?: Record<string, string | number>) {
  return vars ? s.replace(/\{(\w+)\}/g, (_, k) => String(vars[k] ?? `{${k}}`)) : s
}

export function translate(lang: Lang, zh: string, vars?: Record<string, string | number>): string {
  const s = lang === 'en' ? EN[zh] ?? zh : zh
  return fill(s, vars)
}

/** Non-hook form for event handlers and stores. */
export function t(zh: string, vars?: Record<string, string | number>): string {
  return translate(useSettings.getState().lang, zh, vars)
}

/** Re-renders when the language changes. */
export function useT() {
  const lang = useSettings((s) => s.lang)
  return (zh: string, vars?: Record<string, string | number>) => translate(lang, zh, vars)
}
