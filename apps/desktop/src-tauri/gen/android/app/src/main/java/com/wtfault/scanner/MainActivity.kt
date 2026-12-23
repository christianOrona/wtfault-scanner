package com.wtfault.scanner

import android.graphics.Color
import android.os.Bundle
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
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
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
