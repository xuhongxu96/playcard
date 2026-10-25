# 项目架构

[English](en/architecture.md) | 中文

PlayCard 把绝大部分规则、AI 和房间逻辑放在 Rust 里，React 前端只负责渲染和交互。这样同一套规则可以跑在浏览器（WASM）、桌面和手机 App 上。

## 目录

```
crates/
  pc-core               Game trait、牌、种子随机数、类型擦除的 GamePlugin / GameSession
  pc-climbing           出牌类游戏公共层：牌型、出牌回合（含接风）、拆牌规划、启发式 AI、ISMCTS 适配
  pc-game-zhengshangyou 争上游（地方规则可配置）
  pc-game-guandan       掼蛋（逢人配、炸弹层级、进贡/还贡/抗贡、升级、过 A）
  pc-game-doudizhu      斗地主（叫分、炸弹/王炸翻倍、春天）
  pc-game-holdem        无限注德州（7 张牌评估器、边池、锦标赛升盲、蒙特卡洛胜率 AI）
  pc-ai                 通用 ISMCTS（信息集蒙特卡洛树搜索）
  pc-games              游戏注册表 + arena 擂台工具
  pc-protocol           线协议（ts-rs 导出 TS 类型）
  pc-room               sans-IO 权威房间：座位、开局、AI 调度、断线托管、重连
  pc-llm                大模型玩家：Claude Messages API / OpenAI 兼容 /chat/completions
  pc-net                原生主机：axum WebSocket、mDNS/Bonjour 发现、托管网页客户端
  pc-server             无界面主机 playcard-server
  pc-wasm               浏览器绑定：规则辅助、本地房间、AI、大模型
apps/client             React + Vite UI；src-tauri 是 Tauri 2 外壳（桌面 + iOS/Android）
```

## 三种运行方式

### 单机

房间（`pc-room`，编译成 WASM）跑在 Web Worker 里。网页、桌面和手机共用同一套本地房间逻辑，AI 也在 Worker 里运行，不会阻塞界面。

### 局域网主机

Tauri App 或 `playcard-server` 在本机启动 `pc-net`：

- 客人用 App 连接 WebSocket；
- 也可以直接用浏览器打开 `http://主机IP:7878`，主机会把网页客户端发给客人；
- 自动发现走 mDNS/DNS-SD，搜不到时可以扫码或输入 IP。

### 防作弊

主机只给每个连接发送该座位自己的视角。提示、牌型匹配、AI 建议都基于这个视角计算，客户端拿不到别人的手牌。

对局结束前，回放数据不会发给客户端；比赛结束后才下发完整回放，所以不能通过回放提前知道别人的牌。

## 添加新游戏

1. 新建 `crates/pc-game-xxx`，实现 `pc_core::Game`：
   - 必须：`setup`、`to_act`、`view`、`apply`、`outcome`、`bot`
   - 可选：`query`、`llm_context`
2. 在 `crates/pc-games/src/lib.rs` 的 `plugins()` 里注册。
3. 在 `apps/client/src/games/` 添加牌桌组件，并在 `App.tsx` 里按 `update.game` 分发。出牌类游戏可以直接复用 `ClimbingTable`。

房间、联机、AI 调度和大模型接入不需要改动。

## 前端

- `apps/client/src/engine/`：连接、WASM 桥、设置、i18n、回放。
- `apps/client/src/games/`：各游戏的牌桌。
- `apps/client/src/screens/`：首页、大厅、加入、规则、战绩等页面。
- `apps/client/src-tauri/`：Tauri 命令、LAN 主机、模型调用和移动端外壳。

构建和测试命令见 [从源码构建](development.md)。
