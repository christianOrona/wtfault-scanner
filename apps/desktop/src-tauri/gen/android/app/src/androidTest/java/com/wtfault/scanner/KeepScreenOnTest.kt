package com.wtfault.scanner

import android.os.ParcelFileDescriptor
import android.os.PowerManager
import android.view.WindowManager
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.util.concurrent.atomic.AtomicInteger

/**
 * The screen staying on while an adapter is connected, minus the adapter: an
 * emulator has none, so [KeepScreenOn] is driven directly on a bare window
 * ([ScreenCheckActivity], debug builds only). That the Bluetooth plugin asks
 * for it while a link is open needs the truck (#64).
 */
@RunWith(AndroidJUnit4::class)
class KeepScreenOnTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()

    @Test
    fun the_flag_follows_what_it_is_told() {
        ActivityScenario.launch(ScreenCheckActivity::class.java).use { scenario ->
            fun flagged(): Boolean {
                val flags = AtomicInteger()
                scenario.onActivity { flags.set(it.window.attributes.flags) }
                return flags.get() and WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON != 0
            }
            assertFalse("set before anything asked", flagged())
            scenario.onActivity { KeepScreenOn(it).update { true } }
            assertTrue("not set", flagged())
            scenario.onActivity { KeepScreenOn(it).update { false } }
            assertFalse("not cleared", flagged())
        }
    }

    @Test
    fun the_screen_stays_on_past_its_timeout_and_sleeps_once_let_go() {
        val power = instrumentation.targetContext.getSystemService(PowerManager::class.java)
        val timeout = shell("settings get system screen_off_timeout").trim()
        val stayOn = shell("settings get global stay_on_while_plugged_in").trim()
        try {
            // The shortest timeout Android allows, and no "stay awake while
            // charging": an emulator always says it is plugged in.
            shell("settings put global stay_on_while_plugged_in 0")
            shell("settings put system screen_off_timeout 10000")
            wake()
            ActivityScenario.launch(ScreenCheckActivity::class.java).use { scenario ->
                scenario.onActivity { KeepScreenOn(it).update { true } }
                Thread.sleep(25_000)
                assertTrue("the screen went off with the flag set", power.isInteractive)

                scenario.onActivity { KeepScreenOn(it).update { false } }
                val deadline = System.currentTimeMillis() + 45_000
                while (power.isInteractive && System.currentTimeMillis() < deadline) Thread.sleep(500)
                assertFalse("the screen stayed on after the flag was cleared", power.isInteractive)
            }
        } finally {
            shell("settings put system screen_off_timeout ${timeout.toIntOrNull() ?: 60000}")
            stayOn.toIntOrNull()?.let { shell("settings put global stay_on_while_plugged_in $it") }
            wake()
        }
    }

    private fun wake() {
        shell("input keyevent KEYCODE_WAKEUP")
        shell("wm dismiss-keyguard")
    }

    private fun shell(command: String): String {
        val pfd = instrumentation.uiAutomation.executeShellCommand(command)
        return ParcelFileDescriptor.AutoCloseInputStream(pfd).use { it.readBytes().decodeToString() }
    }
}
