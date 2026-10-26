// Main-thread instance of the Rust engine compiled to WASM: rules helpers
// (hints, selection matching, hand arrangement) and LLM calls in the browser.
import init, * as w from '../wasm/pkg/pc_wasm.js'
import type { GameMeta } from '../generated/GameMeta'
import type { LlmProfile } from '../generated/LlmProfile'
import type { LlmTurn } from '../generated/LlmTurn'

let ready: Promise<void> | null = null
let loaded = false

/** Load the engine once. `input` (bytes / module) is for non-browser hosts such as tests. */
export function wasmReady(input?: BufferSource | WebAssembly.Module): Promise<void> {
  ready ??= init(input ? { module_or_path: input } : undefined).then(() => {
    loaded = true
  })
  return ready
}

export const isWasmLoaded = () => loaded

export function query<T>(game: string, view: unknown, q: unknown): T | null {
  if (!loaded) return null
  try {
    return JSON.parse(w.query(game, JSON.stringify(view), JSON.stringify(q))) as T
  } catch (e) {
    console.warn('query failed', e)
    return null
  }
}

export const catalog = (): GameMeta[] => JSON.parse(w.catalog())
export const defaultOptions = (game: string): Record<string, unknown> => JSON.parse(w.default_options(game))
export const llmPresets = (): LlmProfile[] => JSON.parse(w.llm_presets())
export interface LlmDecision {
  action: unknown
  summary: string | null
}

export const runBot = (job: unknown): unknown => JSON.parse(w.run_bot(JSON.stringify(job)))
export const llmDecide = async (profile: LlmProfile, job: unknown): Promise<LlmDecision> =>
  JSON.parse(await w.llm_decide(JSON.stringify(profile), JSON.stringify(job)))
export const llmExplain = (
  profile: LlmProfile,
  game: string,
  view: unknown,
  seat: number,
  question: string,
  history: LlmTurn[],
  session: string | null,
) =>
  w.llm_explain(JSON.stringify(profile), game, JSON.stringify(view), seat, question, JSON.stringify(history), session ?? undefined)
export const llmListModels = async (profile: LlmProfile): Promise<string[]> =>
  JSON.parse(await w.llm_list_models(JSON.stringify(profile)))

export interface Frame {
  step: number
  view: unknown
  hands: string[][]
  toAct: number[]
  next: { seat: number; action: unknown } | null
}

export function createReplayer(data: unknown) {
  const r = new w.Replayer(JSON.stringify(data))
  return {
    len: r.len(),
    /** Recorded actions that could not be replayed under the current engine. */
    dropped: r.dropped(),
    markers: JSON.parse(r.markers()) as number[],
    frame: (pos: number, viewer: number | null): Frame => JSON.parse(r.frame(pos, viewer ?? -1)),
    free: () => r.free(),
  }
}

export const botSuggest = (game: string, view: unknown, seat: number, level = 'master'): unknown =>
  JSON.parse(w.bot_suggest(game, JSON.stringify(view), seat, level))
