// Tiny synthesized sound effects (no audio assets to ship).
import { useSettings } from '../engine/settings'

let ctx: AudioContext | null = null

function tone(freq: number, dur: number, type: OscillatorType = 'sine', gain = 0.08, delay = 0) {
  if (!useSettings.getState().sound) return
  try {
    ctx ??= new AudioContext()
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
