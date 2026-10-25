# 联机与网络

[English](en/networking.md) | 中文

PlayCard 的局域网联机不需要互联网，也不需要注册账号：一台设备当房主，其他人连同一个网络加入。

## 怎么开一桌

1. 房主打开 **局域网联机 → 创建房间**。
2. 房主屏幕上会出现房间地址和二维码。
3. 其他装了 App 的设备打开 **加入房间**，房间会自动出现在「附近的房间」里。
4. 没有 App 的朋友，直接用手机相机扫二维码，或者用浏览器打开房主显示的 `http://<主机 IP>:7878/`。

房主需要保持 App 运行，不要强制退出；离开房间或结束对局后，主机会关闭。

## 搜不到房间

先确认这几件事：

- 大家在 **同一个 Wi-Fi**，不是一个人连 Wi-Fi、另一个人用蜂窝网络。
- 没有开 **访客网络** 或 **AP 隔离**（有些路由器会阻止设备之间互相访问）。
- iPhone/iPad 允许了 **本地网络** 权限：设置 → 隐私与安全性 → 本地网络 → PlayCard。
- Android 允许了网络相关权限；App 会自动持有 Wi-Fi 组播锁。
- 电脑防火墙允许 PlayCard 接收入站连接（TCP 7878）。
- VPN、代理或安全软件没有拦截局域网流量。

如果还是搜不到，直接用房主屏幕上显示的地址手动加入。手动 IP 能连上、自动搜索不行，通常是路由器屏蔽了 mDNS/Bonjour 组播，或者 iOS 的本地网络权限没有打开。

「加入房间」页面会每隔几秒自动刷新；也可以点「刷新」手动扫描。

## 网络原理（开发向）

- 房主用 `pc-net` 启动一个 axum WebSocket 服务，默认端口 **7878**，同时托管网页客户端。
- 服务通过 mDNS/DNS-SD 广播 `_playcard._tcp`，TXT 里带房间名和协议版本。
- Apple 平台（iOS/macOS）使用系统 **Bonjour/DNS-SD**。iOS 的原始组播 socket 需要 Apple 的 Multicast Networking entitlement，普通签名没有，所以不要改回 `mdns-sd`。
- Windows/Linux/Android 使用 `mdns-sd`；Android 通过多播锁插件持有 `WifiManager.MulticastLock`。
- App 连接时用 `ws://<ip>:<port>/ws`。Android Release 包需要在 `gen/android/app/build.gradle.kts` 的 release 类型里打开 `usesCleartextTraffic`，否则 `ws://` 会被系统拦截。
- 房主只向每个连接发送该座位可见的视角，避免客户端看到别人的手牌。

## 蓝牙与热点

目前 **不支持蓝牙联机**。iOS 不开放普通 Bluetooth Classic，跨平台只能用 BLE；BLE 需要单独做 GATT 传输层，工作量不小。

如果现场没有 Wi-Fi 路由器，比较简单的办法是：

1. 房主手机打开 **个人热点**。
2. 其他人连这个热点。
3. 继续用现有的「加入房间」或手动 IP 加入。

热点模式不需要互联网，房主和客人之间是本地连接；具体能否互相发现取决于手机和系统版本，搜不到时仍然可以手动输入房主地址。

## 在线版（GitHub Pages）

浏览器版会自动部署到 https://xuhongxu.com/playcard/，适合单机试玩和快速体验。

GitHub Pages 使用 HTTPS，浏览器会阻止页面连接局域网的 `ws://` 房间。所以：

- 在线版可以单机玩、看规则、看回放；
- 想联机请用桌面/手机 App，或直接打开房主提供的 HTTP 网页（`http://<主机 IP>:7878/`）。

部署 workflow 在 `.github/workflows/pages.yml`，具体流程见 [发布流程](release.md)。
