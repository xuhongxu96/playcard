// Real views produced by the Rust engine, for rendering components in tests.
import type { GameUpdate } from '../generated/GameUpdate'
import type { RoomInfo } from '../generated/RoomInfo'
import { catalog, createReplayer } from '../engine/wasm'

export function viewAt(game: string, players: number, viewer: number, options: unknown = null) {
  const r = createReplayer({ game, options, players, seed: '11', actions: [] })
  const f = r.frame(0, viewer)
  r.free()
  return f
}

export function room(game: string, players: number): RoomInfo {
  return {
    name: 't',
    game: catalog().find((g) => g.id === game)!,
    options: {},
    seats: Array.from({ length: players }, (_, i) => ({ kind: { type: 'human' }, occupant: i === 0 ? 1 : null, name: `P${i}`, connected: true })),
    started: true,
    host: 1,
    clients: [{ id: 1, name: 'P0', connected: true, avatar: '' }],
  }
}

export function update(game: string, view: unknown, extra: Partial<GameUpdate> = {}): GameUpdate {
  return { seq: 1, game, seat: 0, view: view as never, events: [], toAct: [0], outcome: null, actor: null, replay: null, ...extra }
}
