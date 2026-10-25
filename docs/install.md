# 安装说明

[English](en/install.md) | 中文

## macOS

1. 下载 `PlayCard_x.y.z_universal.dmg`。
2. 打开 DMG，把 **PlayCard** 拖进「应用程序」。
3. 第一次打开如果提示「无法验证开发者」，在 App 上右键 → **打开**，或者到 **系统设置 → 隐私与安全性 → 仍要打开**。

安装包是 universal 版本，Apple Silicon 和 Intel Mac 都能用，需要 macOS 11 或更高版本。

## Windows

下载 `PlayCard_x.y.z_x64-setup.exe`（安装版）或 `.msi`，双击运行。

如果 SmartScreen 提示「Windows 已保护你的电脑」，点 **更多信息 → 仍要运行**。需要 Windows 10 或更高版本；如果系统没有 WebView2 Runtime，安装程序会提示安装。

## Linux

**AppImage**：

```bash
chmod +x PlayCard_x.y.z_amd64.AppImage
./PlayCard_x.y.z_amd64.AppImage
```

**deb**：

```bash
sudo apt install ./PlayCard_x.y.z_amd64.deb
```

需要 WebKitGTK 4.1。Ubuntu 22.04 及以上可以直接运行；较老的发行版如果缺库，先安装 `libwebkit2gtk-4.1-0`。AppImage 需要 FUSE，部分系统要额外安装 `libfuse2`。

## Android

下载 `PlayCard-android-arm64.apk`，在手机上打开。

- 系统提示「未知来源」时，允许当前文件管理器或浏览器安装应用。
- 支持 Android 7.0 及以上，arm64 手机。
- 如果是覆盖安装，签名必须一致；从别的渠道装过旧版本的话，先卸载再装。
- 局域网联机不需要额外权限，但手机和房主必须在同一个 Wi-Fi。

## iOS

### 模拟器（Release 里的包）

Release 中的 `PlayCard-ios-simulator.zip` 只能在 Mac 的 iOS Simulator 里运行，不能装到 iPhone。

```bash
unzip PlayCard-ios-simulator.zip
open -a Simulator
xcrun simctl install booted PlayCard.app
xcrun simctl launch booted app.playcard.cards
```

需要 macOS、Xcode 和 iOS Simulator 运行时。

### 真机 iPhone / iPad

目前还没有上架 App Store，真机需要自己用 Xcode 签名安装。需要一个 Apple ID（免费的个人团队也可以），以及一台 Mac。

1. 安装 Xcode，并在 **Xcode → Settings → Accounts** 登录 Apple ID。
2. 在 Xcode 的 **Manage Certificates** 里创建一个 **Apple Development** 证书。
3. 准备源码环境：

   ```bash
   git clone https://github.com/xuhongxu96/playcard.git
   cd playcard
   pnpm install
   pnpm wasm
   pnpm ios init
   ```

4. 构建真机 IPA（把 `YOUR_TEAM_ID` 换成你的 Team ID）：

   ```bash
   APPLE_DEVELOPMENT_TEAM=YOUR_TEAM_ID pnpm ios build --target aarch64
   ```

   产物在 `apps/client/src-tauri/gen/apple/build/arm64/PlayCard.ipa`。

5. 第一次安装前，在 iPhone 上开启 **设置 → 隐私与安全性 → 开发者模式**，重启后确认。

6. 安装到手机：

   ```bash
   unzip -q apps/client/src-tauri/gen/apple/build/arm64/PlayCard.ipa -d /tmp/playcard-ios
   xcrun devicectl list devices
   xcrun devicectl device install app --device <设备 ID> /tmp/playcard-ios/Payload/PlayCard.app
   ```

   也可以直接在 Xcode 里打开 `apps/client/src-tauri/gen/apple/playcard-app.xcodeproj` 运行。

7. 如果提示「不受信任的开发者」，到 **设置 → 通用 → VPN 与设备管理** 信任你的 Apple Development 证书。
8. 联机时允许 **本地网络** 权限。

免费个人团队的签名 **7 天后过期**，到期需要重新安装。想让更多人测试，需要加入 Apple Developer Program 后用 TestFlight 或 App Store 分发。

开发时也可以直接跑：

```bash
pnpm ios dev "你的 iPhone 名称"
```

更多源码构建说明见 [从源码构建](development.md)。

## 网页

PlayCard 没有独立的网页下载。

- **在线版**：打开 https://xuhongxu.com/playcard/，可以直接玩单机。
- **局域网联机**：由房主启动房间后，把网页客户端发给客人——扫房主屏幕上的二维码，或在浏览器打开 `http://<主机 IP>:7878/`。

在线版使用 HTTPS，浏览器会阻止连接局域网的 `ws://` 房间，所以联机请用 App，或直接打开房主提供的 HTTP 网页。网页版调用大模型也可能受浏览器 CORS 限制，遇到问题请使用桌面或手机 App。
