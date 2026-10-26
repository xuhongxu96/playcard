# AI Players and Coach

[中文](../ai.md) | English

Every seat in PlayCard can be a human, a local AI, or an LLM player.

## Local AI

Choose one of four levels when creating a table or playing solo:

- **Easy**: a gentle introduction; plays fairly loosely.
- **Normal**: the default; follows basic card-play principles.
- **Hard**: presses harder, splits combinations and coordinates with partners more actively.
- **Master**: adds search on top of Normal for players who want a serious game.

The **Hint** button on the table uses Normal-level reasoning. Enable **Practice mode** in Settings to see suggestions automatically on your turn; you can adopt them with one tap.

## LLM players

Open **Settings → LLM players**, add a profile, then set a lobby seat to "LLM".

Built-in presets:

- **Claude**: Messages API, default model `claude-opus-5-5`. Effort is set to `low` for lower latency, with server-side fallback enabled.
- **DeepSeek**: `https://api.deepseek.com`, default model `deepseek-flash`.
- **OpenCode Go**: `https://opencode.ai/zen/go/v1`. Requests carry a stable `x-opencode-session` so the service can optimize routing and prompt caching; `reasoning_effort: low` is sent by default. Choose **Off** in Settings to make models that support it skip thinking.

In both cases you can change **Reasoning effort** per profile: lower values make each move faster, higher values may play better.
- **OpenAI**: `https://api.openai.com/v1`.
- **Custom**: any OpenAI-compatible service. Use **Fetch list** to load models from `/models`.

Each decision keeps the stable rules in the system prompt and only the position and candidate moves in the user prompt, so repeated requests can reuse a prefix cache; Claude also gets an explicit cache breakpoint. OpenCode Go's stable session header helps its routing cache as well.

Each seat carries only its own last 2 decisions (action + one-line reason), not the whole match history, so prompts stay bounded while keeping some continuity. The AI coach keeps the last 3 Q&A turns within the same match and reuses one match-level session ID.

An LLM may only choose from the currently legal actions. If it times out, returns an illegal action or errors, a local AI takes over so the game never stalls; the table shows a warning once, naming the seat that fell back.

The **AI coach** button on the table uses the same model to explain the current position, or answer a specific question.

### Where API keys are stored

- **Desktop**: the system keychain.
- **Mobile**: the app's private data directory.
- **Web**: browser localStorage.

Without a room connection, the web build calls the provider directly; Claude usually works, while other providers may be limited by CORS. When connected to a LAN host, AI coach and model-list requests are proxied through the host, which makes the HTTP request. The profile, including the API key, is sent to the host over the LAN connection; only join hosts you trust.

## AI strength

Arena self-play results, with every opponent on Normal:

| Game | Match | Result |
|---|---|---|
| Zheng Shang You (4 players, 20 matches) | Master vs Normal | 15 wins, 5 losses, +82 total |
| Zheng Shang You (4 players, 20 matches) | Hard vs Normal | +30 total (10 wins, 10 losses) |
| Texas Hold'em (heads-up cash, 30 × 200 hands) | Master vs Normal | 24 wins, 6 losses, +36000 |
| Texas Hold'em (heads-up cash, 30 × 200 hands) | Hard vs Normal | 19 wins, 11 losses |
| Guandan (120 matches, about 1400 deals) | Master vs Normal | 66 wins, 54 losses; +0.090 average level gain per deal, versus +0.070 for Normal vs Normal on the same seeds |

Guandan Master uses ISMCTS search in the late game (hand ≤10 cards and every other player ≤14), simulating with the full heuristic and anchoring on the heuristic choice. Tuning experiments show that changing the heuristic parameters alone makes it weaker; Normal's parameters are already a local optimum. Master's advantage over Normal is therefore small and not yet statistically significant.

## Arena commands (developer)

```bash
cargo run --release -p pc-games --bin arena -- guandan hard normal 20
cargo run --release -p pc-games --bin arena -- zhengshangyou master normal 10
cargo run --release -p pc-games --bin arena -- guandan master normal 120
```

For Guandan, the "average level gain per deal" is more sensitive than match wins alone.
