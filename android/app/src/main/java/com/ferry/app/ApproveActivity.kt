package com.ferry.app

import android.app.Activity
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.widget.FrameLayout
import android.widget.LinearLayout

/**
 * "Claude Code asks: Send a message?" A sheet with Deny and Allow once, denied by itself after 30 seconds
 * (board: android-approve). The same question shows on the computer; the first answer wins.
 */
class ApproveActivity : Activity() {
    private val handler = Handler(Looper.getMainLooper())
    private var id = 0L
    private lateinit var countdown: android.widget.TextView

    private val onChange: () -> Unit = { if (Agents.pendingById(id) == null) finish() } // answered on the computer, or timed out

    private val tick = object : Runnable {
        override fun run() {
            val p = Agents.pendingById(id) ?: return finish()
            val left = ((p.deadline - System.currentTimeMillis()) / 1000).coerceAtLeast(0)
            countdown.text = "Denied automatically in 0:%02d".format(left)
            handler.postDelayed(this, 500)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        id = intent.getLongExtra("id", 0)
        val p = Agents.pendingById(id)
        if (p == null) { finish(); return }

        val sheet = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(Ui.dp(20), Ui.dp(14), Ui.dp(20), Ui.dp(24))
            background = GradientDrawable().apply {
                setColor(Color.WHITE)
                val r = Ui.dp(28).toFloat()
                cornerRadii = floatArrayOf(r, r, r, r, 0f, 0f, 0f, 0f)
            }
            addView(android.view.View(this@ApproveActivity).apply { background = Ui.shape(0x2211151C, 3) }, LinearLayout.LayoutParams(Ui.dp(40), Ui.dp(5)).apply { gravity = Gravity.CENTER_HORIZONTAL })
            addView(Ui.space(this@ApproveActivity, 14))
            addView(LinearLayout(this@ApproveActivity).apply {
                gravity = Gravity.CENTER_VERTICAL
                addView(Ui.tile(this@ApproveActivity, R.drawable.ic_send, Ui.AGENT, 52, 16))
                addView(LinearLayout(this@ApproveActivity).apply {
                    orientation = LinearLayout.VERTICAL
                    setPadding(Ui.dp(14), 0, 0, 0)
                    addView(Ui.text(this@ApproveActivity, "${p.agent} asks", 13f, 0xFFB35A00.toInt(), weight = 600))
                    addView(Ui.text(this@ApproveActivity, p.title, 21f, Ui.INK, weight = 700))
                }, LinearLayout.LayoutParams(0, -2, 1f))
            })
            addView(LinearLayout(this@ApproveActivity).apply {
                orientation = LinearLayout.VERTICAL
                background = Ui.shape(0xFFF3F5F9.toInt(), 18)
                setPadding(Ui.dp(16), Ui.dp(14), Ui.dp(16), Ui.dp(14))
                addView(Ui.text(this@ApproveActivity, "WHAT IT WANTS TO DO", 11.5f, Ui.INK3, weight = 600))
                addView(Ui.text(this@ApproveActivity, p.detail, 17f, Ui.INK, weight = 500))
            }, LinearLayout.LayoutParams(-1, -2).apply { topMargin = Ui.dp(16) })
            countdown = Ui.text(this@ApproveActivity, "Denied automatically in 0:30", 13.5f, Ui.INK3)
            addView(countdown, LinearLayout.LayoutParams(-2, -2).apply { topMargin = Ui.dp(14) })
            addView(LinearLayout(this@ApproveActivity).apply {
                addView(Ui.button(this@ApproveActivity, "Deny", Ui.Kind.SECONDARY) { answer(false) }, LinearLayout.LayoutParams(0, -2, 1f).apply { rightMargin = Ui.dp(5) })
                addView(Ui.button(this@ApproveActivity, "Allow once", Ui.Kind.PRIMARY) { answer(true) }, LinearLayout.LayoutParams(0, -2, 1.5f).apply { leftMargin = Ui.dp(5) })
            })
        }
        val root = FrameLayout(this).apply { setBackgroundColor(0x99111620.toInt()) }
        root.addView(sheet, FrameLayout.LayoutParams(-1, -2, Gravity.BOTTOM))
        setContentView(root)
    }

    private fun answer(allow: Boolean) {
        Agents.resolve(id, allow)
        finish()
    }

    override fun onResume() {
        super.onResume()
        Agents.listen(onChange)
        handler.post(tick)
    }

    override fun onPause() {
        super.onPause()
        Agents.unlisten(onChange)
        handler.removeCallbacks(tick)
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() = answer(false)
}
