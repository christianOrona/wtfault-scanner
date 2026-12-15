package com.wtfault.scanner

import android.graphics.Color
import android.os.Bundle
import android.view.View
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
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
