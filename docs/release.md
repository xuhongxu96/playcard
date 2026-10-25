# 发布流程

## 版本号

版本号在 `apps/client/src-tauri/tauri.conf.json` 的 `version` 字段。`apps/client/package.json` 也保持一致，方便查看。

发新版前先改版本号，例如 `0.2.0` → `0.2.1`。

## CI

`.github/workflows/ci.yml` 在 push 到 `main`、PR 和手动触发时构建五个平台：

- macOS：universal DMG
- Windows：MSI / NSIS 安装包
- Linux：deb / AppImage
- iOS：模拟器 App（真机 IPA 需要 Apple 签名，CI 不签名）
- Android：arm64 APK（配置了签名 Secrets 时为 release；否则构建 debug APK）

普通运行会把产物上传为 workflow artifacts，方便下载和排查。

## 自动 Release

当 push 到 `main` 的 commit message **以 `release:` 开头**时，五个平台构建成功后会创建 GitHub Release。

例如：

```bash
git add -A
git commit -m "release: v0.2.1"
git push
```

Release 的 tag 是 `v<tauri.conf.json 的 version>`，例如 `v0.2.1`。发布前一定要先更新版本号，否则会更新同名的旧 Release。

Release 会包含：

- `PlayCard_<version>_universal.dmg`
- `PlayCard_<version>_x64-setup.exe`
- `PlayCard_<version>_x64_en-US.msi`
- `PlayCard_<version>_amd64.AppImage`
- `PlayCard_<version>_amd64.deb`
- `PlayCard-ios-simulator.zip`
- `PlayCard-android-arm64.apk`

## Android 签名

CI 用仓库 Secrets 给 release APK 签名：

- `ANDROID_KEYSTORE_BASE64`：keystore 文件的 base64（单行）
- `ANDROID_KEYSTORE_PASSWORD`
- `ANDROID_KEY_ALIAS`
- `ANDROID_KEY_PASSWORD`

没有配置这些 Secrets 时，Android job 会退回构建 debug APK，仍然可以安装，但签名不同，不能覆盖 release 版。

签名 key 必须长期保存；换 key 后旧版本无法直接覆盖安装，只能卸载重装。

## iOS 签名

CI 里的 iOS 产物是 **模拟器包**，因为没有 Apple 开发证书。真机 IPA 需要在本地用 Xcode 签名构建：

```bash
APPLE_DEVELOPMENT_TEAM=<TEAM_ID> pnpm ios build --target aarch64
```

免费个人团队签名的 App 7 天后过期，且只能安装到注册过的设备。公开分发需要 Apple Developer Program 和 TestFlight/App Store 证书。

## 手动构建

各平台的本地构建命令见 [从源码构建](development.md)。

## 发布前检查

```bash
cargo test
pnpm --filter client test
pnpm --filter client test:e2e
```

CI 也会独立跑一遍构建，但测试目前不在 CI 里，发布前最好本地过一遍。
