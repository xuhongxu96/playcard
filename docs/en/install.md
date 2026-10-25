# Installation

[中文](../install.md) | English

## macOS

1. Download `PlayCard_x.y.z_universal.dmg`.
2. Open the DMG and drag **PlayCard** into Applications.
3. If macOS says the developer cannot be verified, right-click the app and choose **Open**, or go to **System Settings → Privacy & Security → Open Anyway**.

The build is universal: it runs on Apple Silicon and Intel Macs, macOS 11 or later.

## Windows

Download `PlayCard_x.y.z_x64-setup.exe` (installer) or `.msi` and run it.

If SmartScreen shows "Windows protected your PC", choose **More info → Run anyway**. Windows 10 or later is required. If WebView2 Runtime is missing, the installer will offer to install it.

## Linux

**AppImage**:

```bash
chmod +x PlayCard_x.y.z_amd64.AppImage
./PlayCard_x.y.z_amd64.AppImage
```

**deb**:

```bash
sudo apt install ./PlayCard_x.y.z_amd64.deb
```

WebKitGTK 4.1 is required. Ubuntu 22.04 and later work out of the box; older distributions may need `libwebkit2gtk-4.1-0`. AppImage uses FUSE, which may require installing `libfuse2`.

## Android

Download `PlayCard-android-arm64.apk` and open it on the phone.

- When Android asks about unknown sources, allow the browser or file manager to install apps.
- Android 7.0 or later, arm64 devices.
- Upgrades must use the same signing key. If you installed an older build from another source, uninstall it first.
- LAN multiplayer needs no extra permission, but the phone and the host must be on the same Wi-Fi.

## iOS

### Simulator (the build in Releases)

`PlayCard-ios-simulator.zip` from Releases runs only in the iOS Simulator on a Mac; it cannot be installed on an iPhone.

```bash
unzip PlayCard-ios-simulator.zip
open -a Simulator
xcrun simctl install booted PlayCard.app
xcrun simctl launch booted app.playcard.cards
```

You need macOS, Xcode and an iOS Simulator runtime.

### iPhone / iPad

The app is not on the App Store yet. A device build must be signed with Xcode and an Apple ID. A free Personal Team works.

1. Install Xcode and sign in under **Xcode → Settings → Accounts**.
2. Create an **Apple Development** certificate under **Manage Certificates**.
3. Prepare the source:

   ```bash
   git clone https://github.com/xuhongxu96/playcard.git
   cd playcard
   pnpm install
   pnpm wasm
   pnpm ios init
   ```

4. Build a device IPA, replacing `YOUR_TEAM_ID` with your team ID:

   ```bash
   APPLE_DEVELOPMENT_TEAM=YOUR_TEAM_ID pnpm ios build --target aarch64
   ```

   The IPA is written to `apps/client/src-tauri/gen/apple/build/arm64/PlayCard.ipa`.

5. Before installing, enable **Settings → Privacy & Security → Developer Mode** on the iPhone and restart it.

6. Install:

   ```bash
   unzip -q apps/client/src-tauri/gen/apple/build/arm64/PlayCard.ipa -d /tmp/playcard-ios
   xcrun devicectl list devices
   xcrun devicectl device install app --device <DEVICE_ID> /tmp/playcard-ios/Payload/PlayCard.app
   ```

   You can also open `apps/client/src-tauri/gen/apple/playcard-app.xcodeproj` in Xcode and run it from there.

7. If iOS reports an untrusted developer, go to **Settings → General → VPN & Device Management** and trust your Apple Development certificate.
8. Allow **Local Network** access when playing over LAN.

Free Personal Team builds expire after **7 days** and must be reinstalled. Wider testing requires the Apple Developer Program and TestFlight or App Store distribution.

For development, you can also run:

```bash
pnpm ios dev "Your iPhone name"
```

See [Building from source](development.md) for the full source build.

## Web

There is no standalone web download.

- **Online build**: open https://xuhongxu.com/playcard/ for single-player games.
- **LAN multiplayer**: the host starts a room and serves the web client to guests. Scan the QR code on the host screen, or open `http://<host-ip>:7878/` in a browser.

The online build uses HTTPS, so browsers block `ws://` LAN rooms. Use the app or the host's HTTP page for multiplayer. LLM calls from the web build may also be limited by CORS; use the desktop or mobile app if that happens.
