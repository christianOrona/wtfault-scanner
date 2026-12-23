package com.wtfault.scanner

import android.app.Activity
import android.view.WindowManager

/**
 * Stops the screen locking while [update] says it should.
 *
 * A phone left alone locks its screen, and Android then stops the app: a scan
 * or a recording simply ends, with nothing on screen to say so when the phone
 * is next picked up. A drive is exactly when nobody is touching it. The flag
 * belongs to the window, so it lapses by itself when the app is closed or sent
 * to the background.
 *
 * Its own class so the window half can be checked in an emulator, which has no
 * adapter to connect to (`KeepScreenOnTest` in `src/androidTest`).
 */
internal class KeepScreenOn(private val activity: Activity) {

    /**
     * Set or clear the flag from [wanted], read on the UI thread. Read there,
     * not by the caller: more than one thread reports changes, and the last
     * one to run has to be the one that is right.
     */
    fun update(wanted: () -> Boolean) {
        activity.runOnUiThread {
            if (wanted()) {
                activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            } else {
                activity.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            }
        }
    }
}
