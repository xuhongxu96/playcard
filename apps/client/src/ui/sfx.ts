// Tiny synthesized sound effects (no audio assets to ship).
//
// Sounds must never outlive the game: they only play while a match is on
// screen, are dropped (not queued) while the audio context is suspended —
// WebKit suspends it until a user gesture, and queued oscillators would then
// all play at once — and the context is closed when the table goes away.
import { useSettings } from '../engine/settings'
import { useSession } from '../engine/store'

let ctx: AudioContext | null = null

function inGame(): boolean {
  const s = useSession.getState()
  return s.mode !== null && Boolean(s.room?.started) && s.update !== null
}

function tone(freq: number, dur: number, type: OscillatorType = 'sine', gain = 0.08, delay = 0) {
  if (!useSettings.getState().sound || !inGame()) return
  try {
    ctx ??= new AudioContext()
    if (ctx.state !== 'running') {
      // Ask to resume for next time, but don't queue this sound.
      void ctx.resume().catch(() => {})
      return
    }
    const t = ctx.currentTime + delay
    const o = ctx.createOscillator()
    const g = ctx.createGain()
    o.type = type
    o.frequency.setValueAtTime(freq, t)
    g.gain.setValueAtTime(gain, t)
    g.gain.exponentialRampToValueAtTime(0.0001, t + dur)
    o.connect(g).connect(ctx.destination)
    o.start(t)
    o.stop(t + dur)
  } catch {
    /* audio unavailable */
  }
}

/** Silence everything immediately (called when leaving a table). */
export function stopAllSounds() {
  const c = ctx
  ctx = null
  if (c) void c.close().catch(() => {})
}

// Leaving the table (lobby, home, disconnect) cuts any sound still playing.
useSession.subscribe((s, prev) => {
  const was = prev.mode !== null && Boolean(prev.room?.started) && prev.update !== null
  const is = s.mode !== null && Boolean(s.room?.started) && s.update !== null
  if (was && !is) stopAllSounds()
})

export const sfx = {
  play: () => tone(520, 0.09, 'triangle'),
  pass: () => tone(260, 0.12, 'sine', 0.05),
  bomb: () => {
    tone(90, 0.5, 'sawtooth', 0.12)
    tone(60, 0.6, 'square', 0.06, 0.05)
  },
  turn: () => tone(880, 0.08, 'sine', 0.05),
  win: () => [523, 659, 784, 1046].forEach((f, i) => tone(f, 0.18, 'triangle', 0.07, i * 0.11)),
  chip: () => tone(1400, 0.05, 'square', 0.03),
}
