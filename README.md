# PlayCard 牌局

跨端纸牌游戏平台，首批支持 **掼蛋**、**争上游**、**德州扑克**。每个座位都可以选人类、本地 AI（简单 / 普通 / 困难 / 大师）或大模型（Claude、DeepSeek、OpenAI 兼容服务）。支持局域网联机，任何装了 App 的设备都可以当主机，其他人用 App 自动发现，或用浏览器扫码加入。

## 架构

绝大部分逻辑在 Rust 中实现。前端（React）只负责渲染和交互。

```
crates/
  pc-core               Game trait、牌、种子随机数、类型擦除的 GamePlugin / GameSession
  pc-climbing           出牌类游戏的公共层：牌型、出牌回合（含接风）、拆牌规划、启发式 AI、ISMCTS 适配
  pc-game-zhengshangyou 争上游（各类地方规则可配置）
  pc-game-guandan       掼蛋（逢人配、炸弹层级、进贡/还贡/抗贡、升级、过 A）
  pc-game-holdem        无限注德州（7 张牌评估器、边池、锦标赛升盲、蒙特卡洛胜率 AI）
  pc-ai                 通用 ISMCTS（信息集蒙特卡洛树搜索）
  pc-games              游戏注册表 + arena 擂台工具
  pc-protocol           线协议（ts-rs 导出 TS 类型）
  pc-room               sans-IO 权威房间：座位、开局、AI 调度、断线托管、重连
  pc-llm                大模型玩家：Claude Messages API / OpenAI 兼容 /chat/completions
  pc-net                原生主机：axum WebSocket、mDNS 发现、托管网页客户端
  pc-server             无界面主机 `playcard-server`
  pc-wasm               浏览器绑定：规则辅助、本地房间、AI、大模型
apps/client             React + Vite UI；src-tauri 是 Tauri 2 外壳（桌面 + iOS/Android）
```

各端运行方式：

- **单机**：房间（`pc-room`，编译为 WASM）跑在 Web Worker 中，网页、桌面、手机通用。
- **局域网主机**：Tauri App 或 `playcard-server` 在本机运行 `pc-net`。客人可以用 App，也可以直接用浏览器打开 `http://主机IP:7878`，主机会把网页客户端发给客人的浏览器。
- **防作弊**：主机只给每个连接发送该座位自己的视角，提示、牌型匹配等辅助都根据这个视角计算。

### 添加新游戏

1. 新建 `crates/pc-game-xxx`，实现 `pc_core::Game`。需要实现：`setup`、`to_act`、`view`、`apply`、`outcome`、`bot`，可选实现 `query` 和 `llm_context`。
2. 在 `crates/pc-games/src/lib.rs` 的 `plugins()` 中加一行注册。
3. 在 `apps/client/src/games/` 中添加牌桌组件，并在 `App.tsx` 中按 `update.game` 分发。出牌类游戏可以直接复用 `ClimbingTable`。

房间、联机、AI 调度和大模型都不需要改动。

## 开发

需要：Rust（stable）、`wasm32-unknown-unknown` target、`wasm-pack`、Node 20+、pnpm。Android 还需要 Android SDK 37 / NDK 29、JDK 21，并设置 `ANDROID_HOME`、`NDK_HOME`、`JAVA_HOME`。

```bash
pnpm install
pnpm wasm          # 构建 crates/pc-wasm → apps/client/src/wasm/pkg
pnpm types         # 从 Rust 重新生成 apps/client/src/generated/*.ts
pnpm dev           # 浏览器打开 http://localhost:5173
pnpm tauri dev     # 桌面 App
pnpm tauri android init && pnpm tauri android dev   # Android
pnpm tauri android build --apk --target aarch64     # Android arm64 Release APK
pnpm ios init && pnpm ios dev                       # iOS 模拟器调试（需 Xcode）
pnpm ios build --target aarch64-sim                 # iOS 模拟器 Release 包
APPLE_DEVELOPMENT_TEAM=<team> pnpm ios build --target aarch64  # iOS 真机 IPA
```

Android Release 包要使用局域网联机时，需在 `src-tauri/gen/android/app/build.gradle.kts` 的 release 构建类型中把 `usesCleartextTraffic` 设为 `true`，否则 `ws://` 连接会被系统拦截（`gen/` 不提交，重新 init 后需要再设一次）。

无界面主机：

```bash
pnpm build
cargo run --release -p pc-server -- --port 7878 --web apps/client/dist
# 打印「加入」链接和带 host token 的「房主」链接
```

测试：

```bash
cargo test                                   # Rust：规则、AI、房间、联机、大模型（含随机对局压力测试）
cargo llvm-cov --summary-only                # Rust 覆盖率（需 cargo install cargo-llvm-cov）
pnpm --filter client test                    # 前端单元/整页测试（jsdom，内嵌真实的 Rust WASM 引擎）
pnpm --filter client test:coverage           # 前端覆盖率
pnpm --filter client test:e2e                # Playwright：Chromium / WebKit / 手机，生产构建 + 局域网主机
```

- **前端整页测试**：直接在测试进程里运行 Rust 房间和 AI，像用户一样点完整局。
- **E2E 测试**：任何页面报错、控制台错误或后台线程报错都会让测试失败；并检查离开牌桌后不再有声音。

## CI 与发布

`.github/workflows/ci.yml` 在 push 到 `main`、PR 和手动触发时构建五个平台：

- macOS：universal DMG
- Windows：MSI / NSIS 安装包
- Linux：deb / AppImage
- iOS：模拟器 App（真机 IPA 需要 Apple 签名，CI 不签名）
- Android：arm64 APK（配置了签名 Secrets 时为 release；否则构建 debug APK）

commit message 以 `release:` 开头时，五个平台构建成功后会创建 GitHub Release，tag 为 `v<tauri.conf.json 里的 version>`。发布前记得先更新版本号。

Android release 签名使用仓库 Secrets：`ANDROID_KEYSTORE_BASE64`、`ANDROID_KEYSTORE_PASSWORD`、`ANDROID_KEY_ALIAS`、`ANDROID_KEY_PASSWORD`。

AI 擂台：

```bash
cargo run --release -p pc-games --bin arena -- guandan hard normal 20
cargo run --release -p pc-games --bin arena -- zhengshangyou master normal 10
```

## 大模型

在 App 中进入「设置 → 大模型玩家」添加配置：

- **Claude**：使用 Messages API，默认模型 `claude-opus-5-5`，effort 设为 `low` 以降低每步出牌的延迟，并开启 server-side fallback。
- **DeepSeek**：`https://api.deepseek.com`，模型 `deepseek-flash`。
- **OpenCode Go**：`https://opencode.ai/zen/go/v1`。
- **OpenAI**：`https://api.openai.com/v1`。
- **自定义**：任意 OpenAI 兼容服务。可以点「获取列表」，通过 `/models` 拉取可用模型。

大模型从编号列出的合法动作中选择。如果超时、返回非法动作或出错，会自动改由本地 AI 出牌。牌桌上的「AI 教练」按钮会用同一个大模型讲解当前局面。

API Key 的存放位置：

- 桌面端：系统钥匙串。
- 手机端：App 私有目录。
- 网页端：localStorage。网页端调用 Claude 时可以直接从浏览器发起请求；其他服务商可能有 CORS 限制，这种情况下请使用 App。

## 功能速览

- **记牌器**：牌桌右上角的按钮，按点数显示还没出现的牌（由 Rust 根据出牌记录计算）。
- **回放与复盘**：对局结束后可以从结果窗口或首页的「最近对局」进入。回放时所有人的手牌都明牌显示；轮到你决策的那一步，会同时显示大师 AI 的选择，并标出「一致」或「有分歧」。回放数据只在整场比赛结束后才发给客户端，对局中无法借此作弊。
- **中英双语**：在「设置 → 语言」切换。房间返回的错误使用稳定的错误码，客户端负责翻译。
- **德州规则**：有人全下但不足一次完整加注时，已经行动过的玩家只能跟注或弃牌，不能再加注。

## AI 强度（arena 自对弈，对手均为 Normal）

| 游戏 | 对战 | 结果 |
|---|---|---|
| 争上游（4 人，20 场） | 大师 vs 普通 | 胜 15 负 5，总分 +82 |
| 争上游（4 人，20 场） | 困难 vs 普通 | 总分 +30（胜场 10 比 10） |
| 德州（单挑现金局，30 场 × 200 手） | 大师 vs 普通 | 胜 24 负 6，+36000 |
| 德州（单挑现金局，30 场 × 200 手） | 困难 vs 普通 | 胜 19 负 11 |
| 掼蛋（120 场，约 1400 局） | 大师 vs 普通 | 胜 66 负 54；每局平均升级 +0.090，同种子的普通对普通为 +0.070 |

掼蛋的高难度目前的做法：牌局后段（手牌 ≤10 张且其他人 ≤14 张）启用 ISMCTS 搜索，模拟时用完整的启发式出牌，并以启发式的选择为锚点。调参实验表明，单纯改动启发式的参数都会变弱，普通难度的参数已经处于局部最优。所以大师相对普通只有小幅优势，统计上还不显著。

`cargo run --release -p pc-games --bin arena -- guandan master normal 120` 会输出「每局升级差」，这个指标比只看整场胜负灵敏得多。

## 已知限制

- **Android**：已在本机安装 Android SDK 37 / NDK 29，并成功构建 arm64 Release APK（`pnpm tauri android build --apk --target aarch64`）；尚未在真机或模拟器上运行验证（当前没有连接的 Android 设备）。多播锁插件已随 APK 编译通过。
- **iOS**：已在 Xcode 26.2 / iOS 26.2 模拟器上构建并运行验证（`pnpm tauri ios build --target aarch64-sim`）。真机安装需要 Apple 开发团队和签名证书（`bundle.iOS.developmentTeam` 或 `APPLE_DEVELOPMENT_TEAM`）。需要 xcodegen、CocoaPods 和 iOS 模拟器运行时。Tauri 2.12 在 iOS 上按安全区尺寸创建 WebView，`src-tauri/src/lib.rs` 的启动修正让它铺满窗口，安全区由 CSS `env(safe-area-inset-*)` 处理。
- **掼蛋 AI**：大师相对普通只有小幅优势，统计上还不显著。要进一步提升，需要更深的改进，例如根据对手「不出」等行为推断手牌、学习型评估函数。
