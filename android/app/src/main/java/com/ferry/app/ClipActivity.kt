package com.ferry.app

import android.app.Activity
import android.app.NotificationManager
import android.os.Bundle

/**
 * A see-through screen that appears for a moment when the computer asks for this phone's clipboard. Android 10 and later only lets
 * an app in front read the clipboard, so this reads it as soon as it has focus, sends it and closes. If the phone refuses to
 * show it (some makers block that), the person gets a notification instead and uses the button in Ferry.
 */
class ClipActivity : Activity() {
    private var done = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.setDimAmount(0f)
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!hasFocus || done) return
        done = true
        val auto = intent.getBooleanExtra("auto", false)
        val text = (getSystemService(CLIPBOARD_SERVICE) as android.content.ClipboardManager).primaryClip?.getItemAt(0)?.coerceToText(this)?.toString().orEmpty()
        if (auto && (text == Transfers.lastFromComputer || text.isEmpty())) { // what the computer just sent, or nothing: not a new copy
            finish()
            return
        }
        if (Transfers.sendClipboard(this, auto)) (getSystemService(NOTIFICATION_SERVICE) as NotificationManager).cancel(6)
        finish()
    }
}
