# Networking

[中文](../networking.md) | English

PlayCard LAN multiplayer does not need the internet or an account. One device hosts the room; everyone else joins over the same network.

## Starting a room

1. The host opens **LAN multiplayer → Create room**.
2. The host screen shows the room address and a QR code.
3. Other devices with the app open **Join room**; the room appears under nearby rooms.
4. Guests without the app can scan the QR code or open `http://<host-ip>:7878/` in a browser.

Keep the host app running; the room closes when the host leaves the room or ends the match.

## If the room does not appear

Check the following:

- Everyone is on the **same Wi-Fi**, not one device on Wi-Fi and another on cellular.
- The network does not use a **guest network** or **AP isolation** that blocks device-to-device traffic.
- iPhone/iPad has allowed **Local Network** access: Settings → Privacy & Security → Local Network → PlayCard.
- Android has granted network permissions; the app holds a Wi-Fi multicast lock automatically.
- The computer firewall allows incoming connections to PlayCard (TCP 7878).
- A VPN, proxy or security tool is not blocking LAN traffic.

If discovery still fails, enter the address shown on the host screen manually. If manual IP works but discovery does not, the router is probably blocking mDNS/Bonjour multicast, or iOS Local Network access is disabled.

The Join room screen refreshes automatically; you can also tap Refresh.

## How it works (developer notes)

- The host runs an axum WebSocket server from `pc-net` on port **7878** and serves the web client.
- The room is advertised over mDNS/DNS-SD as `_playcard._tcp`, with the room name and protocol version in TXT records.
- Apple platforms (iOS/macOS) use the system **Bonjour/DNS-SD** stack. Raw multicast sockets on iOS require Apple's Multicast Networking entitlement, which normal signing does not have, so do not switch Apple builds back to `mdns-sd`.
- Windows, Linux and Android use `mdns-sd`. Android holds a `WifiManager.MulticastLock` through the multicast plugin.
- Clients connect with `ws://<ip>:<port>/ws`. The Android release manifest must enable `usesCleartextTraffic`, otherwise `ws://` is blocked.
- The host sends each connection only that seat's view, so clients cannot see other players' hands.

## Bluetooth and hotspots

**Bluetooth multiplayer is not supported.** iOS does not expose Bluetooth Classic to normal apps; a cross-platform solution would need a BLE GATT transport layer, which is a separate project.

If there is no Wi-Fi router:

1. The host enables **Personal Hotspot**.
2. Other players join the hotspot.
3. Use Join room or enter the host address manually.

A hotspot has no internet requirement; discovery depends on the phone and OS version, so manual IP remains the fallback.

## Online build (GitHub Pages)

The browser build is deployed to https://xuhongxu.com/playcard/ for quick single-player games.

GitHub Pages uses HTTPS, so browsers block connections to LAN `ws://` rooms:

- The online build is suitable for single-player, rules and replays.
- For multiplayer, use the desktop/mobile app or open the host's HTTP web page (`http://<host-ip>:7878/`).

The deployment workflow is `.github/workflows/pages.yml`; see [Release](release.md).
