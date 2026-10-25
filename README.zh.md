# PlayCard 牌局

[English](README.md) | 中文

| macOS | iPhone |
| :---: | :---: |
| <img src="docs/images/home-macos.png" width="640" alt="macOS 版首页"> | <img src="docs/images/home.png" width="220" alt="iPhone 版首页"> |

PlayCard 是一款跨平台纸牌游戏合集，包含掼蛋、争上游、斗地主和德州扑克。

支持单机 AI 对战与局域网多人联机，手机、平板和桌面端均可运行；访客无需安装客户端，可通过浏览器直接加入。

## 下载

从 [GitHub Releases](https://github.com/xuhongxu96/playcard/releases/latest) 获取最新版本：

| 平台 | 文件 |
| --- | --- |
| macOS | `PlayCard_x.y.z_universal.dmg` |
| Windows | `PlayCard_x.y.z_x64-setup.exe` 或 `.msi` |
| Linux | `PlayCard_x.y.z_amd64.AppImage` 或 `.deb` |
| Android | `PlayCard-android-arm64.apk` |
| iOS | Release 中的 iOS 包用于模拟器；真机安装见 [iOS 安装](docs/install.md#ios) |
| 网页 | [在线版](https://xuhongxu.com/playcard/)（单机） |

安装或首次启动如遇系统安全提示，请参考 [安装说明](docs/install.md)。

在线版为单机模式；受 HTTPS 限制，浏览器无法连接局域网房间。局域网联机请使用 App，或打开房主提供的网页。

另提供无界面主机 `playcard-server`（macOS / Linux / Windows），详见 [发布流程](docs/release.md)。

## 开始游戏

启动后，在首页选择游戏。

**单机对战**：选择游戏和 AI 难度即可开始。AI 出牌速度可在「设置」中调整。

**局域网联机**：

1. 房主在「局域网联机」中创建房间。
2. 其他玩家连接同一 Wi-Fi，打开「加入房间」。房间会自动显示在列表中。
3. 若未发现房间，可刷新或输入房主屏幕上的地址；浏览器玩家可扫描房主二维码。
4. 房主开始游戏。

首次联机时，iOS 会请求「本地网络」权限，请选择允许。若此前拒绝，可在系统设置中重新开启。

## 游戏

- **掼蛋**：四人两副牌，对家组队。红桃级牌可作万能牌，包含进贡、还贡与抗贡，先打过 A 的队伍获胜。
- **争上游**：2–6 人各自为战，先出完手牌者获胜。支持一副牌或两副牌，并可调整带牌、顺子等地方规则。
- **斗地主**：三人一副牌，叫分抢地主，两名农民合作对抗地主。
- **德州扑克**：无限注，支持锦标赛与现金局，包含边池、升盲和胜率 AI。

牌型与详细规则可在 App 的「规则」页查看，或参阅 [游戏规则](docs/rules.md)。

## 功能

- 四档本地 AI：简单、普通、困难、大师。
- 局域网多人联机，支持手机、平板与桌面端混合对局。
- 记牌器、出牌提示与练习模式。
- 回放与复盘：查看每一手出牌，并对照大师 AI 的选择。
- 战绩统计。
- 中英双语，提供深色、浅色与午夜蓝三种主题。
- 支持大模型玩家与 AI 教练（Claude、DeepSeek、OpenAI 兼容服务）。

## 常见问题

**无法发现房间？**
确认所有玩家处于同一 Wi-Fi，并允许本地网络权限。可在「加入房间」页刷新或手动输入房主地址。更多排查见 [联机与网络](docs/networking.md)。

**如何安装 iOS 版？**
Release 中的 iOS 包为模拟器版本。真机安装需要使用 Xcode 和 Apple ID 自行签名，步骤见 [iOS 安装](docs/install.md#ios)。

**Android 无法安装？**
请在系统中允许「安装未知来源应用」。当前 APK 仅支持 arm64 设备。

**大模型玩家不可用？**
请检查 API Key、Base URL 与模型名，或改用本地 AI。说明见 [AI 玩家与教练](docs/ai.md)。

## 文档

- [安装说明](docs/install.md)
- [游戏规则](docs/rules.md)
- [联机与网络](docs/networking.md)
- [AI 玩家与教练](docs/ai.md)
- [从源码构建](docs/development.md)
- [项目架构](docs/architecture.md)
- [发布流程](docs/release.md)
- [已知限制](docs/limitations.md)

## 反馈

如遇问题或有功能建议，欢迎提交 [GitHub Issue](https://github.com/xuhongxu96/playcard/issues)。

项目使用 MIT 许可证。
