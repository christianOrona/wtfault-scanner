package com.wtfault.scanner

import android.content.Intent
import android.os.Environment
import android.provider.MediaStore
import androidx.core.content.FileProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/**
 * What another app may be handed: the folder the core stages an export in, the
 * folder a photo for Ask is taken into, and nothing else. `scripts/android-device-tests.sh` checks the
 * export itself, end to end, on the running app.
 */
@RunWith(AndroidJUnit4::class)
class FileProviderTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val authority = "${context.packageName}.fileprovider"

    @Test
    fun a_staged_export_can_be_handed_over() {
        val staged = File(File(context.cacheDir, "exports").apply { mkdirs() }, "check.txt")
        staged.writeText("staged")
        try {
            val uri = FileProvider.getUriForFile(context, authority, staged)
            assertEquals("content", uri.scheme)
            val served = context.contentResolver.openInputStream(uri)!!.use { it.readBytes().decodeToString() }
            assertEquals("staged", served)
        } finally {
            staged.delete()
        }
    }

    /** The two things the WebView needs before it opens the camera at all. */
    @Test
    fun the_camera_can_be_found_and_given_somewhere_to_write() {
        for (action in listOf(MediaStore.ACTION_IMAGE_CAPTURE, MediaStore.ACTION_VIDEO_CAPTURE)) {
            assertNotNull(action, Intent(action).resolveActivity(context.packageManager))
        }
        val photo = File.createTempFile("JPEG_test_", ".jpg", context.getExternalFilesDir(Environment.DIRECTORY_PICTURES))
        try {
            assertEquals("content", FileProvider.getUriForFile(context, authority, photo).scheme)
        } finally {
            photo.delete()
        }
    }

    @Test
    fun the_database_and_the_rest_of_the_app_cannot() {
        for (outside in listOf(
            File(context.dataDir, "sessions.sqlite"), // where the core keeps the database
            File(context.filesDir, "anything"),
            File(context.cacheDir, "elsewhere.txt"),
            File(context.getExternalFilesDir(null), "elsewhere.txt"),
        )) {
            try {
                FileProvider.getUriForFile(context, authority, outside)
                fail("$outside could be handed to another app")
            } catch (_: IllegalArgumentException) {
                // Refused, as it should be.
            }
        }
    }
}
