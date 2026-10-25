# PlayCard 牌局

| macOS | iPhone |
| :---: | :---: |
| <img src="docs/images/home-macos.png" width="640" alt="macOS 版首页"> | <img src="docs/images/home.png" width="220" alt="iPhone 版首页"> |

<p align="center"><sub>桌面和手机的界面会随屏幕自动调整，牌桌和规则是同一套。</sub></p>

<p align="center"><b>掼蛋、争上游、斗地主、德州扑克，想打哪一桌就开哪一桌。</b></p>

PlayCard 是一个跨平台的纸牌游戏合集。一个人在家可以和 AI 打，朋友来了就连同一个 Wi-Fi 开房间；手机、平板、电脑都能当牌桌。客人甚至不用装 App，用浏览器扫码就能加入。

## 下载

从 [GitHub Releases](https://github.com/xuhongxu96/playcard/releases/latest) 下载最新版本：

| 平台 | 下载文件 |
| --- | --- |
| macOS | `PlayCard_x.y.z_universal.dmg` |
| Windows | `PlayCard_x.y.z_x64-setup.exe` 或 `.msi` |
| Linux | `PlayCard_x.y.z_amd64.AppImage` 或 `.deb` |
| Android | `PlayCard-android-arm64.apk` |
| iOS | Release 里的 iOS 包只能在模拟器运行；真机安装见 [iOS 安装](docs/install.md#ios) |
| 网页 | [在线版](https://xuhongxu.com/playcard/)（单机）；局域网联机请用 App 或房主提供的网页 |

第一次打开可能遇到系统安全提示，按 [安装说明](docs/install.md) 里的步骤允许即可。

在线版适合单机试玩。因为 GitHub Pages 使用 HTTPS，浏览器会阻止连接局域网房间；局域网联机请用 App，或直接打开房主提供的网页。

想在 NAS、树莓派或服务器上开一个无界面主机？Release 里也提供 macOS / Linux / Windows 的 `playcard-server`，用法见 [发布流程](docs/release.md)。

## 玩起来

打开 App，首页就是牌桌入口。

**一个人玩**：选一个游戏，点「开始单机对战」，再选 AI 难度。AI 出牌速度可以在「设置」里调。

**和朋友联机**：

1. 一个人进「局域网联机」创建房间。
2. 其他人连同一个 Wi-Fi，打开「加入房间」。房间通常几秒内就会出现在列表里。
3. 没看到就点「刷新」，或者输入房主屏幕上的地址；用浏览器的朋友直接扫房主的二维码。
4. 房主点「开始游戏」。

第一次联机时，iOS 会问「本地网络」权限，选允许就好。Android 一般不需要额外授权；如果系统弹出网络或附近设备权限，也选允许。之前拒绝过 iOS 权限的话，去系统设置里重新打开。

## 四个游戏

- **掼蛋**：四人两副牌，对家组队。红桃级牌可以当万能牌，打完一局还要进贡、还贡，先打过 A 的队伍赢。
- **争上游**：2–6 人各自为战，谁先出完谁就是上游。支持一副牌或两副牌，也能调带牌、顺子等地方规则。
- **斗地主**：三人一副牌，叫分抢地主，两个农民一起对付地主。
- **德州扑克**：无限注，支持锦标赛和现金局，带边池、升盲和胜率 AI。

具体的牌型和大小可以在 App 的「规则」页看，也可以读 [游戏规则](docs/rules.md)。

## 牌桌上有什么

- 四档本地 AI：简单、普通、困难、大师。
- 局域网联机，手机、平板、电脑可以混着玩。
- 记牌器、出牌提示和练习模式。
- 回放与复盘：牌局结束后可以看每一手，还能对照大师 AI 的选择。
- 战绩统计，看看自己最近赢得怎么样。
- 中英双语，深色、浅色、午夜蓝三种主题。
- 可以让 Claude、DeepSeek 或任意 OpenAI 兼容服务入座，也可以请 AI 教练讲牌。

## 遇到问题

**搜不到房间？**
确认大家在同一个 Wi-Fi，允许本地网络权限，然后在「加入房间」页等几秒或点刷新。还不行就手动输入房主显示的地址。更多排查在 [联机与网络](docs/networking.md)。

**iPhone 怎么装？**
Release 里的 iOS 包是模拟器版。要在真机上玩，需要用 Xcode 和你的 Apple ID 自己签名安装，步骤在 [iOS 安装](docs/install.md#ios)。

**Android 提示不能安装？**
在系统里允许「安装未知来源应用」即可。这个包是 arm64 版本，比较老的 32 位手机装不了。

**大模型玩家不工作？**
检查 API Key、Base URL 和模型名，或者先换成本地 AI。说明在 [AI 玩家与教练](docs/ai.md)。

## 更多文档

- [安装说明](docs/install.md)
- [游戏规则](docs/rules.md)
- [联机与网络](docs/networking.md)
- [AI 玩家与教练](docs/ai.md)
- [从源码构建](docs/development.md)
- [项目架构](docs/architecture.md)
- [发布流程](docs/release.md)
- [已知限制](docs/limitations.md)

## 反馈

遇到 bug、有建议，或者想加一种地方玩法，欢迎来 [GitHub Issues](https://github.com/xuhongxu96/playcard/issues) 说一声。

项目使用 MIT 许可证。
