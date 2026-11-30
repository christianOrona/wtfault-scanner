package com.wtfault.scanner

import android.content.Context
import android.os.ParcelFileDescriptor
import android.os.PowerManager
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.webkit.WebView
import androidx.core.content.FileProvider
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONObject
import org.junit.AfterClass
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.BeforeClass
import org.junit.FixMethodOrder
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.MethodSorters
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.atomic.AtomicReference

/**
 * What a drive needs from the phone, checked on Android itself, minus the
 * adapter: an export leaving through the share sheet, and the screen staying
 * on. The Bluetooth link needs the truck (#64).
 *
 * One app launch for the whole class, in a fixed order: the share sheet tests
 * put the chooser in front of the app and take it away again, and the screen
 * tests need the app in front.
 *
 * Run by the `android-emulator` job in `.github/workflows/check.yml`, or on a
 * running emulator with
 * `./gradlew :app:connectedX86_64DebugAndroidTest -x rustBuildX86_64Debug`
 * after `npx tauri android build --debug --apk --target x86_64`.
 */
@RunWith(AndroidJUnit4::class)
@FixMethodOrder(MethodSorters.NAME_ASCENDING)
class EmulatorChecks {

    @Test
    fun a_only_the_export_folder_can_be_handed_to_another_app() {
        val exports = File(context.cacheDir, "exports").apply { mkdirs() }
        val staged = File(exports, "check.txt").apply { writeText("staged") }

        val uri = FileProvider.getUriForFile(context, authority, staged)
        assertEquals("content", uri.scheme)
        // The provider serves the file it named.
        val served = context.contentResolver.openInputStream(uri)!!.use { it.readBytes().decodeToString() }
        assertEquals("staged", served)

        // The database is in the data folder; nothing else in the cache is
        // meant to leave either.
        for (outside in listOf(
            File(context.dataDir, "aim.sqlite"),
            File(context.filesDir, "anything"),
            File(context.cacheDir, "elsewhere.txt"),
        )) {
            try {
                FileProvider.getUriForFile(context, authority, outside)
                fail("$outside could be handed to another app")
            } catch (_: IllegalArgumentException) {
                // Refused, as it should be.
            }
        }
        staged.delete()
    }

    @Test
    fun b_exporting_the_database_opens_the_share_sheet_with_a_copy() {
        val reply = post("/api/v1/export/database", """{"filename":"emulator-check.sqlite"}""")

        assertTrue("not offered to the share sheet: $reply", reply.getBoolean("shared"))
        val file = File(reply.getString("path"))
        assertEquals(exportsDir(), file.parentFile!!.canonicalPath)
        val head = ByteArray(15)
        file.inputStream().use { assertEquals(15, it.read(head)) }
        assertEquals("not a SQLite database", "SQLite format 3", head.decodeToString())

        awaitInFront("ChooserActivity")
        dismissChooser()
    }

    @Test
    fun c_a_text_export_opens_the_share_sheet_with_that_text() {
        val csv = "code,status\r\nP0269,confirmed\r\n"
        val body = JSONObject().put("filename", "emulator-check.csv").put("content", csv)
        val reply = post("/api/v1/export", body.toString())

        assertTrue("not offered to the share sheet: $reply", reply.getBoolean("shared"))
        val file = File(reply.getString("path"))
        assertEquals(exportsDir(), file.parentFile!!.canonicalPath)
        assertEquals(csv, file.readText())

        awaitInFront("ChooserActivity")
        dismissChooser()
    }

    @Test
    fun d_the_screen_flag_follows_what_it_is_told() {
        scenario.onActivity { KeepScreenOn(it).update { true } }
        assertTrue("flag not set", keepScreenOnFlag())
        scenario.onActivity { KeepScreenOn(it).update { false } }
        assertFalse("flag not cleared", keepScreenOnFlag())
    }

    @Test
    fun e_the_screen_stays_on_past_its_timeout_and_sleeps_once_let_go() {
        val timeout = shell("settings get system screen_off_timeout").trim()
        val stayOn = shell("settings get global stay_on_while_plugged_in").trim()
        val power = context.getSystemService(PowerManager::class.java)
        try {
            // The shortest timeout Android allows, and no "stay awake while
            // charging": an emulator always reports it is plugged in.
            shell("settings put global stay_on_while_plugged_in 0")
            shell("settings put system screen_off_timeout 10000")
            wake()
            awaitInFront("com.wtfault.scanner/.MainActivity")

            scenario.onActivity { KeepScreenOn(it).update { true } }
            Thread.sleep(25_000)
            assertTrue("the screen went off with the flag set", power.isInteractive)

            scenario.onActivity { KeepScreenOn(it).update { false } }
            val deadline = System.currentTimeMillis() + 45_000
            while (power.isInteractive && System.currentTimeMillis() < deadline) Thread.sleep(500)
            assertFalse(
                "the screen stayed on after the flag was cleared: something else is holding it",
                power.isInteractive,
            )
        } finally {
            shell("settings put system screen_off_timeout ${timeout.ifEmpty { "60000" }}")
            if (stayOn.isNotEmpty() && stayOn != "null") shell("settings put global stay_on_while_plugged_in $stayOn")
            wake()
        }
    }

    private fun keepScreenOnFlag(): Boolean {
        val flags = AtomicReference<Int>()
        scenario.onActivity { flags.set(it.window.attributes.flags) }
        return flags.get() and WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON != 0
    }

    private fun exportsDir(): String = File(context.cacheDir, "exports").canonicalPath

    /** POST to the core the app is running, the same way its own page does. */
    private fun post(path: String, json: String): JSONObject {
        val conn = URL(origin + path).openConnection() as HttpURLConnection
        conn.requestMethod = "POST"
        conn.connectTimeout = 10_000
        conn.readTimeout = 60_000
        conn.doOutput = true
        conn.setRequestProperty("Content-Type", "application/json")
        conn.outputStream.use { it.write(json.toByteArray()) }
        val code = conn.responseCode
        val text = (if (code < 400) conn.inputStream else conn.errorStream)?.use { it.readBytes().decodeToString() } ?: ""
        assertEquals("POST $path answered $code: $text", 200, code)
        return JSONObject(text)
    }

    private fun awaitInFront(component: String) {
        val deadline = System.currentTimeMillis() + 15_000
        var front = ""
        while (System.currentTimeMillis() < deadline) {
            front = shell("dumpsys activity activities").lines()
                .filter { it.contains("ResumedActivity") }
                .joinToString("\n")
            if (front.contains(component)) return
            Thread.sleep(250)
        }
        fail("$component never came to the front. In front:\n$front")
    }

    private fun dismissChooser() {
        shell("input keyevent KEYCODE_BACK")
        awaitInFront("com.wtfault.scanner/.MainActivity")
    }

    private fun wake() {
        shell("input keyevent KEYCODE_WAKEUP")
        shell("wm dismiss-keyguard")
    }

    companion object {
        private lateinit var scenario: ActivityScenario<MainActivity>
        private lateinit var origin: String

        private val context: Context
            get() = InstrumentationRegistry.getInstrumentation().targetContext
        private val authority: String
            get() = "${context.packageName}.fileprovider"

        @BeforeClass
        @JvmStatic
        fun launch() {
            scenario = ActivityScenario.launch(MainActivity::class.java)
            origin = awaitCore()
        }

        @AfterClass
        @JvmStatic
        fun close() {
            scenario.close()
        }

        /**
         * The core's address, from the page the app loaded rather than the
         * preferred port: it falls back to another port when that one is taken.
         */
        private fun awaitCore(): String {
            val deadline = System.currentTimeMillis() + 90_000
            var last = "no page loaded"
            while (System.currentTimeMillis() < deadline) {
                val url = AtomicReference<String?>()
                scenario.onActivity { url.set(findWebView(it.window.decorView)?.url) }
                val page = url.get()
                if (page != null && page.startsWith("http://127.0.0.1:")) {
                    val origin = page.substring(0, page.indexOf('/', "http://".length).let { if (it < 0) page.length else it })
                    try {
                        val conn = URL("$origin/api/v1/health").openConnection() as HttpURLConnection
                        conn.connectTimeout = 2_000
                        conn.readTimeout = 5_000
                        if (conn.responseCode == 200) return origin
                        last = "health answered ${conn.responseCode}"
                    } catch (e: Exception) {
                        last = "health: $e"
                    }
                } else {
                    last = "page is $page"
                }
                Thread.sleep(500)
            }
            fail("the core never answered ($last)")
            throw IllegalStateException()
        }

        private fun findWebView(view: View): WebView? {
            if (view is WebView) return view
            if (view is ViewGroup) {
                for (i in 0 until view.childCount) findWebView(view.getChildAt(i))?.let { return it }
            }
            return null
        }

        private fun shell(command: String): String {
            val pfd = InstrumentationRegistry.getInstrumentation().uiAutomation.executeShellCommand(command)
            return ParcelFileDescriptor.AutoCloseInputStream(pfd).use { it.readBytes().decodeToString() }
        }
    }
}
