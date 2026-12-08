package com.ferry.app

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.widget.TextView
import java.net.Inet4Address
import java.net.NetworkInterface

/**
 * The fallback when scanning is not possible: this phone shows its address and a 16-character code,
 * and you type both into Ferry on the computer. The code is 80 random bits, used as the key itself.
 */
class CodeActivity : Activity() {

    private val handler = Handler(Looper.getMainLooper())
    private lateinit var countdown: TextView
    private var left = 5 * 60
    private var code = ""

    private val tick = object : Runnable {
        override fun run() {
            left--
            countdown.text = if (left > 0) "Expires in %d:%02d".format(left / 60, left % 60) else "Expired. Tap New code."
            handler.postDelayed(this, 1000)
        }
    }

    private val onState: () -> Unit = {
        when (Session.state) {
            Session.State.ASKING -> {
                startActivity(Intent(this, AllowActivity::class.java))
                finish()
            }
            Session.State.CONNECTED -> {
                startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP))
                finish()
            }
            else -> {}
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        render()
    }

    private fun render() {
        code = Session.serveCode(this)
        left = 5 * 60
        val addresses = NetworkInterface.getNetworkInterfaces().toList()
            .filter { it.isUp && !it.isLoopback }
            .flatMap { it.inetAddresses.toList() }
            .filterIsInstance<Inet4Address>()
            .joinToString("\n") { "${it.hostAddress}:${Wire.PHONE_PORT}" }
            .ifEmpty { "No Wi-Fi address found" }
        val (page, col) = Ui.page(this)
        col.addView(Ui.chip(this, "Waiting for computer", Ui.BLUE), android.widget.LinearLayout.LayoutParams(-2, -2))
        col.addView(Ui.space(this, 12))
        col.addView(Ui.text(this, "Pair with your computer", 26f, Ui.INK, bold = true))
        col.addView(Ui.space(this, 6))
        col.addView(Ui.text(this, "On your computer, open Ferry, choose Pair a phone, then Enter code, and type these two things.", 15f, Ui.INK3))
        col.addView(Ui.card(this).apply {
            addView(Ui.text(this@CodeActivity, "Phone address", 13f, Ui.INK3))
            addView(Ui.text(this@CodeActivity, addresses, 20f, Ui.INK, bold = true, mono = true))
        })
        col.addView(Ui.card(this).apply {
            addView(Ui.text(this@CodeActivity, "Pairing code", 13f, Ui.INK3))
            addView(Ui.text(this@CodeActivity, code.chunked(4).joinToString("  "), 24f, Ui.INK, bold = true, mono = true))
            countdown = Ui.text(this@CodeActivity, "Expires in 5:00", 13f, Ui.INK3)
            addView(countdown)
        })
        col.addView(Ui.space(this, 14))
        col.addView(Ui.button(this, "New code", Ui.Kind.SECONDARY) { handler.removeCallbacks(tick); render() })
        col.addView(Ui.button(this, "Cancel", Ui.Kind.SECONDARY) {
            Session.disconnect()
            finish()
        })
        setContentView(page)
        handler.removeCallbacks(tick)
        handler.postDelayed(tick, 1000)
    }

    override fun onResume() {
        super.onResume()
        Session.listen(onState)
    }

    override fun onPause() {
        super.onPause()
        Session.unlisten(onState)
    }

    override fun onDestroy() {
        handler.removeCallbacks(tick)
        super.onDestroy()
    }
}
