# PlayCard

[中文](README.zh.md) | English

| macOS | iPhone |
| :---: | :---: |
| <img src="docs/images/home-macos-en.png" width="640" alt="PlayCard on macOS"> | <img src="docs/images/home-en.png" width="220" alt="PlayCard on iPhone"> |

PlayCard is a cross-platform card game collection featuring Guandan, Zheng Shang You, Dou Dizhu and Texas Hold'em.

It supports single-player games against AI and LAN multiplayer on phones, tablets and desktops. Guests can join from a browser without installing the app.

## Download

Get the latest version from [GitHub Releases](https://github.com/xuhongxu96/playcard/releases/latest):

| Platform | File |
| --- | --- |
| macOS | `PlayCard_x.y.z_universal.dmg` |
| Windows | `PlayCard_x.y.z_x64-setup.exe` or `.msi` |
| Linux | `PlayCard_x.y.z_amd64.AppImage` or `.deb` |
| Android | `PlayCard-android-arm64.apk` |
| iOS | The iOS build in Releases is for the Simulator; see [iOS installation](docs/en/install.md#ios) for a device |
| Web | [Play online](https://xuhongxu.com/playcard/) (single player) |

If macOS or Windows shows a security warning on first launch, follow the steps in [Installation](docs/en/install.md).

The online build is single-player only. Browsers block LAN `ws://` connections from HTTPS pages, so use the app or the host's web page for multiplayer.

A headless `playcard-server` is also available for macOS, Linux and Windows; see [Release](docs/en/release.md).

## Getting started

Choose a game on the home screen.

**Single player**: pick a game and an AI level. You can change the AI speed in Settings.

**LAN multiplayer**:

1. The host creates a room under LAN multiplayer.
2. Other players join the same Wi-Fi and open Join room. The room appears automatically.
3. If it does not appear, refresh or enter the address shown on the host screen; browser guests can scan the host's QR code.
4. The host starts the game.

On first multiplayer use, iOS asks for Local Network access. Allow it. If you declined earlier, re-enable it in system settings.

## Games

- **Guandan**: four players, two decks, partners. Heart level cards are wild; the game includes tribute, return tribute and anti-tribute. The first team to pass A wins.
- **Zheng Shang You**: 2–6 players, each playing for themselves; the first to empty their hand wins. One or two decks, with configurable kickers, straights and other local rules.
- **Dou Dizhu**: three players, one deck, bidding for the landlord; two farmers team up against the landlord.
- **Texas Hold'em**: no-limit, with tournament and cash-game modes, side pots, escalating blinds and equity-based AI.

Card combinations and full rules are available in the in-app Rules page and in [Game rules](docs/en/rules.md).

## Features

- Four local AI levels: Easy, Normal, Hard and Master.
- LAN multiplayer across phones, tablets and desktops.
- Card counter, play hints and practice mode.
- Replays and review, including a comparison with the Master AI's choices.
- Player statistics.
- Chinese and English UI, with dark, light and midnight themes.
- LLM players and an AI coach (Claude, DeepSeek and OpenAI-compatible services).

## FAQ

**Can't find a room?**
Make sure every player is on the same Wi-Fi and has allowed Local Network access. Refresh the Join room screen or enter the host address manually. See [Networking](docs/en/networking.md) for more.

**How do I install the iOS version?**
The iOS build in Releases is for the Simulator. A device install requires Xcode and an Apple ID to sign the app; see [iOS installation](docs/en/install.md#ios).

**Android won't install the APK?**
Allow "install unknown apps" for your browser or file manager. The APK is arm64-only.

**The LLM player doesn't work?**
Check the API key, base URL and model name, or switch to a local AI. See [AI players and coach](docs/en/ai.md).

## Documentation

- [Installation](docs/en/install.md)
- [Game rules](docs/en/rules.md)
- [Networking](docs/en/networking.md)
- [AI players and coach](docs/en/ai.md)
- [Building from source](docs/en/development.md)
- [Architecture](docs/en/architecture.md)
- [Release process](docs/en/release.md)
- [Known limitations](docs/en/limitations.md)

## Feedback

For bug reports or feature requests, open a [GitHub Issue](https://github.com/xuhongxu96/playcard/issues).

PlayCard is released under the MIT License.
