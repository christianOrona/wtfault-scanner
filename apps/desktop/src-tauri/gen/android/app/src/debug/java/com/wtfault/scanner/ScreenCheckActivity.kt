package com.wtfault.scanner

import android.app.Activity

/**
 * An empty window for `KeepScreenOnTest`, in debug builds only.
 *
 * The test cannot use [MainActivity]: when its window goes, Tauri ends the
 * whole process, and the test runner closes every window after each test, so
 * the run would end in "Process crashed" whatever the result. The flag belongs
 * to whichever window [KeepScreenOn] is given, so a bare one checks the same
 * thing.
 */
class ScreenCheckActivity : Activity()
