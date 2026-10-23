// Bots update the UI asynchronously (outside act); that is expected here.
;(globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = false

// Test environment: the Rust engine (WASM) loaded from disk so rules, AI and
// the room run for real inside the tests.
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { afterEach, beforeAll, beforeEach, vi } from 'vitest'
import { cleanup } from '@testing-library/react'
import { wasmReady } from '../engine/wasm'
import { useSettings } from '../engine/settings'

export { sounds } from './polyfills'

beforeAll(async () => {
  const wasm = readFileSync(resolve(process.cwd(), 'src/wasm/pkg/pc_wasm_bg.wasm'))
  await wasmReady(wasm)
})

// Tests are written against the Chinese UI (jsdom reports en-US).
beforeEach(() => {
  useSettings.getState().set({ lang: 'zh' })
})

afterEach(() => {
  cleanup()
  vi.useRealTimers()
  try {
    localStorage.clear()
    sessionStorage.clear()
  } catch {
    /* ignore */
  }
})
