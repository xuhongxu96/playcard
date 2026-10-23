// Per-device preferences. Kept in localStorage (wrapped: storage may be
// unavailable); on the desktop/mobile app LLM profiles are also pushed to the
// native side, which keeps API keys in the OS keychain.
import { create } from 'zustand'
import type { LlmProfile } from '../generated/LlmProfile'
import { invoke, isTauri } from './platform'

export type Theme = 'felt' | 'midnight' | 'light'
export type CardBack = 'ruby' | 'navy' | 'jade'

export interface Settings {
  lang: 'zh' | 'en'
  name: string
  /** Emoji avatar shown to other players ('' = initial of the name). */
  avatar: string
  /** Practice mode: show the AI's suggestion on your turn. */
  coach: boolean
  theme: Theme
  fourColor: boolean
  cardBack: CardBack
  sound: boolean
  botSpeed: 'fast' | 'normal' | 'slow'
  profiles: LlmProfile[]
}

const KEY = 'playcard.settings.v1'

const defaults: Settings = {
  lang: typeof navigator !== 'undefined' && !navigator.language.startsWith('zh') ? 'en' : 'zh',
  name: '',
  avatar: '',
  coach: false,
  theme: 'felt',
  fourColor: false,
  cardBack: 'ruby',
  sound: true,
  botSpeed: 'normal',
  profiles: [],
}

function load(): Settings {
  try {
    const raw = localStorage.getItem(KEY)
    if (raw) return { ...defaults, ...JSON.parse(raw) }
  } catch {
    /* storage unavailable */
  }
  return { ...defaults }
}

function save(s: Settings) {
  try {
    // On the native app keys live in the keychain, not in web storage.
    const stored = isTauri ? { ...s, profiles: s.profiles.map((p) => ({ ...p, apiKey: '' })) } : s
    localStorage.setItem(KEY, JSON.stringify(stored))
  } catch {
    /* ignore */
  }
}

interface SettingsStore extends Settings {
  set: (patch: Partial<Settings>) => void
  upsertProfile: (p: LlmProfile) => void
  removeProfile: (id: string) => void
}

export const useSettings = create<SettingsStore>((set, get) => ({
  ...load(),
  set: (patch) => {
    set(patch)
    save(get())
    if (patch.profiles && isTauri) void invoke('llm_set_profiles', { profiles: get().profiles }).catch(console.warn)
  },
  upsertProfile: (p) => {
    const profiles = [...get().profiles.filter((x) => x.id !== p.id), p]
    get().set({ profiles })
  },
  removeProfile: (id) => get().set({ profiles: get().profiles.filter((x) => x.id !== id) }),
}))

// On the app, merge in the keys held natively.
if (isTauri) {
  void invoke<LlmProfile[]>('llm_get_profiles')
    .then((native) => {
      if (native.length) useSettings.setState({ profiles: native })
    })
    .catch(() => {})
}

export const botDelayMs = (speed: Settings['botSpeed']) => ({ fast: 250, normal: 650, slow: 1200 })[speed]

export function displayName(): string {
  const s = useSettings.getState()
  return s.name.trim() || (s.lang === 'en' ? 'Player' : '玩家')
}
