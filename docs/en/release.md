# Release Process

[中文](../release.md) | English

## Version

The app version lives in the `version` field of `apps/client/src-tauri/tauri.conf.json`. Keep `apps/client/package.json` in sync for convenience.

Update the version before a release, for example `0.2.0` → `0.2.1`.

## CI

`.github/workflows/ci.yml` builds five targets on pushes to `main`, pull requests and manual runs:

- macOS: universal DMG
- Windows: MSI / NSIS installers
- Linux: deb / AppImage
- iOS: Simulator app (device IPAs need Apple signing; CI does not sign)
- Android: arm64 APK (release when signing secrets are configured, otherwise debug)

Normal runs upload the artifacts to the workflow so they can be downloaded and inspected.

## Automatic release

When a push to `main` has a commit message that **starts with `release:`**, the five platform builds run and a GitHub Release is created after they succeed.

For example:

```bash
git add -A
git commit -m "release: v0.2.1"
git push
```

The release tag is `v<version from tauri.conf.json>`, for example `v0.2.1`. Bump the version first, or an existing release with the same tag will be updated.

A release contains:

- `PlayCard_<version>_universal.dmg`
- `PlayCard_<version>_x64-setup.exe`
- `PlayCard_<version>_x64_en-US.msi`
- `PlayCard_<version>_amd64.AppImage`
- `PlayCard_<version>_amd64.deb`
- `PlayCard-ios-simulator.zip`
- `PlayCard-android-arm64.apk`
- `playcard-server-macos-universal`
- `playcard-server-linux-x86_64`
- `playcard-server-windows-x86_64.exe`

## Server CLI

The release includes the headless server:

- macOS: `playcard-server-macos-universal` (Apple Silicon + Intel)
- Linux: `playcard-server-linux-x86_64`
- Windows: `playcard-server-windows-x86_64.exe`

Usage:

```bash
./playcard-server --port 7878 --web <built web client directory>
```

Without `--web`, the server still hosts a room and app clients can connect, but browser guests cannot load the web client. Raw macOS/Linux binaries may need `chmod +x` after download:

```bash
chmod +x playcard-server-macos-universal
```

## Web build (GitHub Pages)

`.github/workflows/pages.yml` publishes the browser build to GitHub Pages:

- URL: https://xuhongxu.com/playcard/
- Trigger: pushes to `main` that touch `apps/client`, `crates`, or dependencies/build files; also manual runs
- Build: Vite uses `VITE_BASE=/playcard/` for the project path

GitHub Pages is HTTPS, so browsers block LAN `ws://` rooms. The online build is for single-player; use the app or the host's HTTP page for multiplayer.

## Android signing

CI signs release APKs with repository secrets:

- `ANDROID_KEYSTORE_BASE64`: base64 of the keystore file (single line)
- `ANDROID_KEYSTORE_PASSWORD`
- `ANDROID_KEY_ALIAS`
- `ANDROID_KEY_PASSWORD`

Without these secrets the Android job falls back to a debug APK. It is still installable, but uses a different signature and cannot upgrade a release build.

Keep the signing key long-term. Changing it means users must uninstall the old app before installing the new one.

## iOS signing

The iOS artifact in CI is a **Simulator build**, because there is no Apple signing certificate. Device IPAs are built locally with Xcode:

```bash
APPLE_DEVELOPMENT_TEAM=<TEAM_ID> pnpm ios build --target aarch64
```

Free Personal Team builds expire after 7 days and only install on registered devices. Public distribution requires the Apple Developer Program and TestFlight or App Store certificates.

## Manual builds

See [Building from source](development.md) for local build commands.

## Pre-release checks

```bash
cargo test
pnpm --filter client test
pnpm --filter client test:e2e
```

CI runs the builds independently; tests are currently not part of CI, so run them locally before a release.
