package com.wtfault.scanner

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

/**
 * What a sync between devices needs to ask Android: what this phone is called,
 * whether the connection in use is metered, and to open a page in the browser.
 *
 * See `src/android_device.rs` for the other half.
 */
@TauriPlugin
class DevicePlugin(private val activity: Activity) : Plugin(activity) {

    @InvokeArg
    class OpenArgs {
        lateinit var url: String
    }

    @Command
    fun about(invoke: Invoke) {
        val answer = JSObject()
        answer.put("name", name())
        answer.put("metered", metered())
        invoke.resolve(answer)
    }

    /** The name in the phone's own settings, or its model where there is none. */
    private fun name(): String {
        val given = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N_MR1) {
            Settings.Global.getString(activity.contentResolver, Settings.Global.DEVICE_NAME)
        } else {
            null
        }
        return given?.trim()?.takeIf { it.isNotEmpty() } ?: Build.MODEL
    }

    /** Yes when it cannot be told: waiting costs less than somebody's data. */
    private fun metered(): Boolean {
        val network = activity.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
        return network?.isActiveNetworkMetered ?: true
    }

    /**
     * Open an address the core has already checked against its own short list.
     * Checked for its scheme again here, because an intent can start more than
     * a browser.
     */
    @Command
    fun open(invoke: Invoke) {
        val url = Uri.parse(invoke.parseArgs(OpenArgs::class.java).url)
        if (url.scheme != "https") {
            invoke.reject("only https addresses are opened")
            return
        }
        try {
            activity.startActivity(Intent(Intent.ACTION_VIEW, url).addCategory(Intent.CATEGORY_BROWSABLE))
            invoke.resolve(JSObject())
        } catch (e: ActivityNotFoundException) {
            invoke.reject("there is no browser on this phone")
        }
    }
}
