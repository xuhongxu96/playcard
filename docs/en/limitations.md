# Known Limitations

[中文](../limitations.md) | English

- **iOS devices**: The app is not on the App Store yet. The iOS artifact in Releases is a Simulator build; a device install requires signing with Xcode and an Apple ID. Free Personal Team builds expire after 7 days and only install on registered devices. See [Installation](install.md#ios).
- **Android**: The arm64 APK builds successfully in CI and locally, but it has not been fully play-tested on a physical Android device. The multicast-lock plugin is compiled into the APK; LAN multiplayer should work, and feedback is welcome.
- **Bluetooth**: Not supported. iOS does not expose Bluetooth Classic to normal apps, and a cross-platform solution would require a BLE GATT transport. A phone hotspot is the recommended fallback without a Wi-Fi router.
- **Guandan AI**: Master is only slightly stronger than Normal, and the difference is not yet statistically significant. Further work would need deeper inference, such as reading opponents from pass behaviour or a learned evaluation function.
- **Web LLM calls**: Claude usually works directly from the browser; other OpenAI-compatible providers may be limited by CORS. Use the desktop or mobile app in that case.
- **iOS Local Network**: LAN discovery depends on iOS Local Network permission and system Bonjour. If access was denied, re-enable it under Settings → Privacy & Security → Local Network.
- **Port**: The host listens on 7878 by default and picks a free port if it is busy; use the address shown on the host screen. The computer firewall must allow incoming connections.
- **Web build**: There is no standalone public web download; the browser client is served by a LAN host, and the online build at https://xuhongxu.com/playcard/ is for single player. You can also run `pnpm dev` locally.
