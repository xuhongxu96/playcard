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

/** The running audio context, or null (sound off, not in a game, suspended). */
function audio(): AudioContext | null {
  if (!useSettings.getState().sound || !inGame()) return null
  try {
    ctx ??= new AudioContext()
    if (ctx.state !== 'running') {
      // Ask to resume for next time, but don't queue this sound.
      void ctx.resume().catch(() => {})
      return null
    }
    return ctx
  } catch {
    return null
  }
}

function tone(freq: number, dur: number, type: OscillatorType = 'sine', gain = 0.08, delay = 0) {
  const c = audio()
  if (!c) return
  try {
    const t = c.currentTime + delay
    const o = c.createOscillator()
    const g = c.createGain()
    o.type = type
    o.frequency.setValueAtTime(freq, t)
    g.gain.setValueAtTime(gain, t)
    g.gain.exponentialRampToValueAtTime(0.0001, t + dur)
    o.connect(g).connect(c.destination)
    o.start(t)
    o.stop(t + dur)
  } catch {
    /* audio unavailable */
  }
}

/** A short burst of filtered noise: card flicks and slaps. */
function noise(dur: number, freq: number, gain: number, delay = 0, q = 0.8) {
  const c = audio()
  if (!c || typeof c.createBuffer !== 'function') return
  try {
    const t = c.currentTime + delay
    const len = Math.max(1, Math.floor(c.sampleRate * dur))
    const buf = c.createBuffer(1, len, c.sampleRate)
    const data = buf.getChannelData(0)
    for (let i = 0; i < len; i++) data[i] = (Math.random() * 2 - 1) * (1 - i / len) ** 2
    const src = c.createBufferSource()
    src.buffer = buf
    const filter = c.createBiquadFilter()
    filter.type = 'bandpass'
    filter.frequency.setValueAtTime(freq, t)
    filter.Q.setValueAtTime(q, t)
    const g = c.createGain()
    g.gain.setValueAtTime(gain, t)
    src.connect(filter).connect(g).connect(c.destination)
    src.start(t)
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
  /** A card slapped on the table. */
  play: () => {
    noise(0.06, 2400, 0.5)
    tone(180, 0.05, 'sine', 0.05)
  },
  pass: () => noise(0.04, 900, 0.15),
  bomb: () => {
    noise(0.5, 120, 0.9, 0, 0.5)
    tone(70, 0.6, 'sine', 0.18)
    tone(48, 0.7, 'triangle', 0.1, 0.04)
  },
  turn: () => tone(880, 0.08, 'sine', 0.04),
  win: () => [523, 659, 784, 1046].forEach((f, i) => tone(f, 0.2, 'triangle', 0.07, i * 0.11)),
  /** Two chips clicking together. */
  chip: () => {
    tone(2600, 0.04, 'sine', 0.05)
    tone(3400, 0.05, 'sine', 0.035, 0.03)
    noise(0.03, 5000, 0.12, 0.01)
  },
  /** A riffle of cards being dealt. */
  deal: () => {
    for (let i = 0; i < 10; i++) noise(0.03, 3000 + (i % 3) * 400, 0.25, i * 0.045)
  },
}
