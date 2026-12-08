package com.ferry.app

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout

/** "Allow Work laptop to control this phone?" Nothing is saved until the person taps Allow (board: android-allow). */
class AllowActivity : Activity() {

    private val onState: () -> Unit = {
        // Allowed, denied, or the computer went away: this question is over.
        if (Session.state != Session.State.ASKING) goHome()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val (page, col) = Ui.page(this)
        val name = Session.computer.ifEmpty { "this computer" }

        // Phone, "Code matched", computer.
        col.addView(LinearLayout(this).apply {
            gravity = Gravity.CENTER
            orientation = LinearLayout.HORIZONTAL
            addView(Ui.tile(this@AllowActivity, R.drawable.ic_phone, Ui.BLUE, 58, 18))
            addView(Ui.chip(this@AllowActivity, "Code matched", Ui.GREEN), LinearLayout.LayoutParams(-2, -2).apply { setMargins(Ui.dp(12), 0, Ui.dp(12), 0) })
            addView(Ui.tile(this@AllowActivity, R.drawable.ic_monitor, Ui.BLUE, 58, 18))
        }, LinearLayout.LayoutParams(-1, -2).apply { topMargin = Ui.dp(28) })

        col.addView(Ui.space(this, 22))
        col.addView(Ui.text(this, "Allow “$name” to control this phone?", 27f, Ui.INK, weight = 700).apply { gravity = Gravity.CENTER })
        col.addView(Ui.space(this, 10))
        col.addView(Ui.text(this, "Once allowed, agents on this computer can use your phone within the permissions you set. You can remove it any time.", 14.5f, Ui.INK3).apply { gravity = Gravity.CENTER })

        col.addView(Ui.card(this).apply {
            addView(Ui.row(this@AllowActivity, R.drawable.ic_monitor, Ui.INK3, name, "Computer"))
            addView(Ui.divider(this@AllowActivity))
            addView(Ui.row(this@AllowActivity, R.drawable.ic_wifi, Ui.INK3, Session.peer.ifEmpty { "On your Wi-Fi" }, "Address"))
        })

        // Push the buttons to the bottom of the screen.
        col.addView(View(this), LinearLayout.LayoutParams(1, 0, 1f))
        col.addView(Ui.button(this, "Allow", Ui.Kind.PRIMARY) { Session.answer(true) })
        col.addView(Ui.button(this, "Don’t allow", Ui.Kind.SECONDARY) { Session.answer(false) })
        setContentView(page)
    }

    override fun onResume() {
        super.onResume()
        Session.listen(onState)
        onState()
    }

    override fun onPause() {
        super.onPause()
        Session.unlisten(onState)
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        Session.answer(false)
    }

    private fun goHome() {
        startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP))
        finish()
    }
}
