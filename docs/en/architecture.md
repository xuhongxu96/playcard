# Architecture

[中文](../architecture.md) | English

PlayCard keeps nearly all rules, AI and room logic in Rust. The React frontend only renders and handles input, so the same engine runs in the browser (WASM), on desktop and on mobile.

## Layout

```
crates/
  pc-core              Game trait, cards, seeded RNG, type-erased GamePlugin / GameSession
  pc-climbing          Shared climbing-game layer: combinations, tricks (including wind passes), hand planning, heuristic AI, ISMCTS adapter
  pc-game-zhengshangyou Zheng Shang You (configurable local rules)
  pc-game-guandan      Guandan (wild hearts, bomb hierarchy, tribute/return/anti-tribute, upgrades, pass A)
  pc-game-doudizhu     Dou Dizhu (bidding, bomb/rocket multipliers, spring)
  pc-game-holdem       No-limit Hold'em (seven-card evaluator, side pots, tournament blinds, Monte Carlo equity AI)
  pc-ai                Generic ISMCTS (information-set Monte Carlo tree search)
  pc-games             Game registry and arena tool
  pc-protocol          Wire protocol (TS types exported with ts-rs)
  pc-room              sans-IO authoritative room: seats, deals, AI scheduling, disconnect takeover, reconnect
  pc-llm               LLM players: Claude Messages API / OpenAI-compatible /chat/completions
  pc-net               Native host: axum WebSocket, mDNS/Bonjour discovery, hosted web client
  pc-server            Headless host: playcard-server
  pc-wasm              Browser bindings: rule helpers, local room, AI, LLM
apps/client            React + Vite UI; src-tauri is the Tauri 2 shell (desktop + iOS/Android)
```

## Runtime modes

### Single player

The room (`pc-room`, compiled to WASM) runs in a Web Worker. Browsers, desktop and mobile share the same local-room logic, and AI runs off the main thread.

### LAN host

The Tauri app or `playcard-server` runs `pc-net` locally:

- App clients connect over WebSocket.
- Browsers can open `http://<host-ip>:7878`; the host serves the web client.
- Discovery uses mDNS/DNS-SD; QR codes and manual IP entry are available when discovery is blocked.

### Anti-cheat

The host sends each connection only that seat's view. Hints, combination matching and AI suggestions are computed from that view, so clients cannot see other players' hands.

Replay data is not sent to clients before the match ends; the full replay is delivered only after the match, so it cannot be used to learn hidden cards during play.

## Adding a game

1. Create `crates/pc-game-xxx` and implement `pc_core::Game`:
   - Required: `setup`, `to_act`, `view`, `apply`, `outcome`, `bot`
   - Optional: `query`, `llm_context`
2. Register it in `plugins()` in `crates/pc-games/src/lib.rs`.
3. Add a table component under `apps/client/src/games/` and dispatch on `update.game` in `App.tsx`. Climbing games can usually reuse `ClimbingTable`.

Rooms, networking, AI scheduling and LLM integration need no changes.

## Frontend

- `apps/client/src/engine/`: connections, the WASM bridge, settings, i18n and replays.
- `apps/client/src/games/`: game tables.
- `apps/client/src/screens/`: home, lobby, join, rules and stats screens.
- `apps/client/src-tauri/`: Tauri commands, LAN host, model calls and the mobile shell.

Build and test commands are in [Building from source](development.md).
