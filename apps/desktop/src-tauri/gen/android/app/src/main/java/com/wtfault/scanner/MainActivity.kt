package com.wtfault.scanner

import android.graphics.Color
import android.os.Bundle
import android.os.Environment
import android.view.View
import android.webkit.WebView
import java.lang.ref.WeakReference
import org.json.JSONObject
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  // The projected UI can only ask to review a module. No approval or write
  // crosses this bridge. Never launch an activity over the driver's screen.
  companion object {
    private var page = WeakReference<WebView>(null)
    private const val PAGE_CHECK_MS = 3000L

    fun requestReview(module: String, session: String): Boolean {
      val view = page.get() ?: return false
      val url = android.net.Uri.parse(view.url ?: return false)
      if (url.scheme != "http" || url.host != "127.0.0.1") return false
      val detail = JSONObject().put("module", module).put("session", session)
      view.evaluateJavascript(
        "window.dispatchEvent(new CustomEvent('wtfault-review',{detail:$detail}))", null
      )
      return true
    }
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    page = WeakReference(webView)
    // The first time, it is made after the app has come to the front.
    webView.removeCallbacks(checkPage)
    webView.postDelayed(checkPage, PAGE_CHECK_MS)
  }

  // Opened as the phone falls asleep, the app is stopped before the page has
  // loaded, and the WebView gives up and keeps Android's own error page, for
  // good. The core behind it is fine, so ask it again, until the page is there.
  private val checkPage = object : Runnable {
    override fun run() {
      val view = page.get() ?: return
      val url = view.url
      // Still on its way, or not asked for yet.
      if (view.progress < 100 || url?.startsWith("http://127.0.0.1:") != true) {
        view.postDelayed(this, PAGE_CHECK_MS)
        return
      }
      view.evaluateJavascript("!!document.getElementById('root')") { there ->
        if (there != "true" && !isDestroyed) {
          view.loadUrl(url)
          view.postDelayed(this, PAGE_CHECK_MS)
        }
      }
    }
  }

  override fun onResume() {
    super.onResume()
    page.get()?.postDelayed(checkPage, PAGE_CHECK_MS)
  }

  override fun onPause() {
    page.get()?.removeCallbacks(checkPage)
    super.onPause()
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // Photos taken for Ask are written here by the camera app, full size and
    // with where they were taken. The page keeps its own small copy, so these
    // are finished with. Not when the activity is being restored: Android may
    // have closed the app to make room for the camera that is writing one.
    if (savedInstanceState == null) {
      getExternalFilesDir(Environment.DIRECTORY_PICTURES)
        ?.listFiles { f -> f.name.startsWith("JPEG_") && f.name.endsWith(".jpg") }
        ?.forEach { it.delete() }
    }
    // Edge to edge, the page is drawn under the status bar, the gesture bar
    // and the keyboard, and the WebView on most phones reports none of them
    // to CSS (env(safe-area-inset-*) reads 0). So the page is kept inside
    // them here instead: the top bar starts below the clock, the bottom bar
    // above the gesture bar, and the Ask box stays above the keyboard. The
    // bars themselves show the app's background colour behind them.
    val content = findViewById<View>(android.R.id.content)
    content.setBackgroundColor(Color.parseColor("#080b11"))
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val keep = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or
          WindowInsetsCompat.Type.displayCutout() or
          WindowInsetsCompat.Type.ime()
      )
      view.setPadding(keep.left, keep.top, keep.right, keep.bottom)
      WindowInsetsCompat.CONSUMED
    }
  }
}
