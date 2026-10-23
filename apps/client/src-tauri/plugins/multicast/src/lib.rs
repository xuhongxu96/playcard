//! Android drops multicast packets unless an app holds a `WifiManager.MulticastLock`;
//! without it mDNS discovery of LAN rooms finds nothing. The Kotlin side
//! acquires the lock when the plugin loads. On other platforms this is a no-op.

use tauri::plugin::{Builder, TauriPlugin};
use tauri::Runtime;

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("multicast")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            _api.register_android_plugin("app.playcard.multicast", "MulticastPlugin")?;
            Ok(())
        })
        .build()
}
