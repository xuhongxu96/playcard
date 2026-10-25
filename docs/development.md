# 从源码构建

[English](en/development.md) | 中文

只想玩的话，直接看 [安装说明](install.md)。这里写给想改代码或自己打包的人。

## 环境要求

- Rust（stable）、`wasm32-unknown-unknown` target
- `wasm-pack`
- Node.js 20+、pnpm
- 桌面端：对应平台的 Tauri 依赖（macOS 用 Xcode，Linux 需要 WebKitGTK 4.1，Windows 需要 WebView2）
- Android：Android SDK 37、NDK 29、JDK 21，并设置 `ANDROID_HOME`、`NDK_HOME`、`JAVA_HOME`
- iOS：Xcode、xcodegen、CocoaPods

## 第一次运行

```bash
pnpm install
pnpm wasm          # 构建 crates/pc-wasm → apps/client/src/wasm/pkg
pnpm types         # 从 Rust 重新生成 apps/client/src/generated/*.ts
pnpm dev           # 浏览器打开 http://localhost:5173
```

`pnpm wasm` 生成的前端 WASM 包不提交到仓库，所以每次全新 clone 之后要先跑一次。

## 桌面 App

```bash
pnpm tauri dev
pnpm tauri build
```

桌面端用 Tauri 2。macOS 会打出 DMG；Windows 会打 NSIS/MSI；Linux 默认打出 deb/AppImage 等（具体取决于本机工具）。

macOS 构建时 `bonjour-sys` 会用 bindgen 生成 DNS-SD 绑定。如果报找不到 libclang，设置：

```bash
export LIBCLANG_PATH="$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain/usr/lib"
```

iOS 的 `pnpm ios` 脚本已经自动处理这一项。

## Android

```bash
pnpm tauri android init
pnpm tauri android dev

# Release APK
pnpm tauri android build --apk --target aarch64
```

Android Release 包要使用局域网联机时，需要在生成出来的 `src-tauri/gen/android/app/build.gradle.kts` 的 release 构建类型中把 `usesCleartextTraffic` 设为 `true`，否则 `ws://` 连接会被系统拦截。`gen/` 不提交，重新 init 后需要再设一次。

## iOS

iOS 用 `pnpm ios` 包装脚本构建。它会为 `bonjour-sys` 的 bindgen 设置 macOS SDK 头文件和 Xcode 的 libclang；直接跑 `pnpm tauri ios` 在部分机器上会因为找不到 `dns_sd.h` / `dispatch.h` 失败。

```bash
pnpm ios init
pnpm ios dev "iPhone 名称"

# 模拟器 Release 包
pnpm ios build --target aarch64-sim

# 真机 IPA（需要 Apple 开发团队和证书）
APPLE_DEVELOPMENT_TEAM=<TEAM_ID> pnpm ios build --target aarch64
```

真机安装、开发者模式和免费团队的限制见 [安装说明](install.md#ios)。

Apple 平台的局域网发现使用系统 Bonjour/DNS-SD，而不是原始组播，所以不需要 Apple 的 Multicast Networking entitlement。Windows/Linux/Android 仍然使用 `mdns-sd`。

## 无界面主机

```bash
pnpm build
cargo run --release -p pc-server -- --port 7878 --web apps/client/dist
```

启动后会打印「加入」链接和带 host token 的「房主」链接。手机或浏览器可以直接打开加入链接。

Release 里也会附带各平台的 `playcard-server` 二进制，可以直接在 NAS、树莓派或服务器上运行，不需要安装 Rust/Node。`--web` 指向构建好的 `apps/client/dist`；不传则只提供 WebSocket，App 可以加入，但浏览器客人拿不到网页客户端。

## 测试

```bash
cargo test                                   # Rust：规则、AI、房间、联机、大模型（含随机对局压力测试）
cargo llvm-cov --summary-only                # Rust 覆盖率（需 cargo install cargo-llvm-cov）
pnpm --filter client test                    # 前端单元/整页测试（jsdom，内嵌真实的 Rust WASM 引擎）
pnpm --filter client test:coverage           # 前端覆盖率
pnpm --filter client test:e2e                # Playwright：Chromium / WebKit / 手机，生产构建 + 局域网主机
```

- 前端整页测试直接在测试进程里运行 Rust 房间和 AI，像用户一样点完整局。
- E2E 测试会在页面报错、控制台错误或后台线程报错时失败；并检查离开牌桌后不再有声音。

## 代码生成

- `pnpm wasm`：构建 `crates/pc-wasm` 到 `apps/client/src/wasm/pkg`。
- `pnpm types`：运行 Rust 的 `export_bindings`，把 `pc-protocol` 等类型导出到 `apps/client/src/generated`。

## 目录结构

各 crate 的职责见 [项目架构](architecture.md)。改游戏规则、添加新游戏、协议和房间调度的说明也在那里。

## 发布

CI、版本号、签名和 GitHub Release 的流程见 [发布流程](release.md)。
