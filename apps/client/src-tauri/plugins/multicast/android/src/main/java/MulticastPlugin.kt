package app.playcard.multicast

import android.app.Activity
import android.content.Context
import android.net.wifi.WifiManager
import android.webkit.WebView
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Plugin

/** Keeps a Wi-Fi multicast lock for the app's lifetime so mDNS works. */
@TauriPlugin
class MulticastPlugin(private val activity: Activity) : Plugin(activity) {
    private var lock: WifiManager.MulticastLock? = null

    override fun load(webView: WebView) {
        val wifi = activity.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
        lock = wifi.createMulticastLock("playcard-mdns").apply {
            setReferenceCounted(false)
            acquire()
        }
    }
}
