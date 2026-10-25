# Building from Source

[中文](../development.md) | English

This page is for changing the code or packaging the app yourself. To just play, see [Installation](install.md).

## Requirements

- Rust (stable), the `wasm32-unknown-unknown` target
- `wasm-pack`
- Node.js 20+ and pnpm
- Desktop: platform Tauri dependencies (Xcode on macOS, WebKitGTK 4.1 on Linux, WebView2 on Windows)
- Android: Android SDK 37, NDK 29, JDK 21, with `ANDROID_HOME`, `NDK_HOME` and `JAVA_HOME` set
- iOS: Xcode, xcodegen and CocoaPods

## First run

```bash
pnpm install
pnpm wasm          # crates/pc-wasm → apps/client/src/wasm/pkg
pnpm types         # regenerate apps/client/src/generated/*.ts from Rust
pnpm dev           # open http://localhost:5173
```

The generated WASM package is not committed, so run `pnpm wasm` after a fresh clone.

## Desktop app

```bash
pnpm tauri dev
pnpm tauri build
```

The desktop shell uses Tauri 2. macOS produces a DMG, Windows produces NSIS/MSI installers, and Linux produces deb/AppImage bundles depending on the installed tools.

macOS builds use bindgen for `bonjour-sys`. If the build cannot find libclang:

```bash
export LIBCLANG_PATH="$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain/usr/lib"
```

The iOS `pnpm ios` wrapper sets this automatically.

## Android

```bash
pnpm tauri android init
pnpm tauri android dev

# Release APK
pnpm tauri android build --apk --target aarch64
```

For LAN multiplayer in a release APK, enable `usesCleartextTraffic` in the release build type of the generated `src-tauri/gen/android/app/build.gradle.kts`; otherwise Android blocks `ws://` connections. `gen/` is not committed, so this must be reapplied after a fresh `android init`.

## iOS

Use the `pnpm ios` wrapper. It points `bonjour-sys` bindgen at the macOS SDK headers and Xcode's libclang; running `pnpm tauri ios` directly can fail to find `dns_sd.h` or `dispatch.h` on some machines.

```bash
pnpm ios init
pnpm ios dev "iPhone name"

# Simulator release build
pnpm ios build --target aarch64-sim

# Device IPA (requires an Apple team and certificate)
APPLE_DEVELOPMENT_TEAM=<TEAM_ID> pnpm ios build --target aarch64
```

See [Installation](install.md#ios) for device installation, Developer Mode and free-team limits.

Apple platforms use the system Bonjour/DNS-SD stack for discovery rather than raw multicast, so no Apple Multicast Networking entitlement is needed. Windows, Linux and Android still use `mdns-sd`.

## Headless host

```bash
pnpm build
cargo run --release -p pc-server -- --port 7878 --web apps/client/dist
```

The server prints a join link and a host link with the host token. Phones and browsers can open the join link directly.

Release builds also include `playcard-server` binaries for macOS, Linux and Windows, so a NAS, Raspberry Pi or server can host without installing Rust or Node. Pass `--web` pointing at the built `apps/client/dist`; without it the server still accepts app clients over WebSocket, but browser guests cannot load the web client.

## Tests

```bash
cargo test                                   # Rust: rules, AI, rooms, networking, LLM (including random-match stress tests)
cargo llvm-cov --summary-only                # Rust coverage (requires cargo install cargo-llvm-cov)
pnpm --filter client test                    # Frontend unit/integration tests (jsdom + the real Rust WASM engine)
pnpm --filter client test:coverage           # Frontend coverage
pnpm --filter client test:e2e                # Playwright: Chromium / WebKit / phone, production build + LAN host
```

- Frontend integration tests run the Rust room and AI in-process and click through full matches.
- E2E tests fail on page errors, console errors or background-thread errors, and verify that leaving a table stops all sound.

## Code generation

- `pnpm wasm`: build `crates/pc-wasm` into `apps/client/src/wasm/pkg`.
- `pnpm types`: run Rust's `export_bindings` and copy the exported types into `apps/client/src/generated`.

## Project layout

See [Architecture](architecture.md) for the crate responsibilities, runtime modes, rules additions and protocol/room design.

## Release

See [Release](release.md) for CI, versioning, signing and GitHub Release details.
