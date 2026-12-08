package com.ferry.app

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.Color
import android.graphics.Rect
import android.view.Gravity
import android.view.View
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.media.AudioManager
import android.os.Bundle
import android.view.Display
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityWindowInfo
import java.io.ByteArrayOutputStream
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * The hands of Ferry. Android lets an Accessibility service read the screen and perform gestures,
 * so this is how agents see and touch the phone without adb.
 */
class FerryService : AccessibilityService() {

    companion object {
        @Volatile
        var running = false

        @Volatile
        var instance: FerryService? = null

        /** True on a thread that is doing something for the person at the paired computer. Their own actions skip the agent guards. */
        val human = ThreadLocal<Boolean>()

        /** Which agent the command on this thread comes from, for the rules, the approval question and the activity list. */
        val agent = ThreadLocal<String>()

        /** What is protected on screen right now, or null. While set, no picture or sound leaves and no input is accepted. */
        @Volatile
        var protectedApp: String? = null
    }

    override fun onServiceConnected() {
        running = true
        Agents.init(this)
        Agents.listen(onAgents)
        instance = this
        watchTouches()
        (getSystemService(CLIPBOARD_SERVICE) as android.content.ClipboardManager).addPrimaryClipChangedListener(clipListener)
        updateOverlay()
        updateProtected()
        Session.startListener(this) // so a paired computer can find this phone even when the app screen is closed
        Tunnel.start(this) // Ferry anywhere: paired computers can reach this phone over any network
        Session.autoConnect(this) // and this phone looks for the computer by itself (the notification service did this before)
        ListenerService.sync(this) // this service keeps the app alive, so the "Ferry is ready" notification goes away
        try { Talk.watchCalls(this) } catch (_: Exception) { } // incoming calls show on the computer; nothing else depends on it
    }

    override fun onUnbind(intent: Intent?): Boolean {
        running = false
        protectedApp = null // without the service Ferry cannot know; turning it off is your choice
        Agents.unlisten(onAgents)
        hideOverlay()
        (getSystemService(CLIPBOARD_SERVICE) as android.content.ClipboardManager).removePrimaryClipChangedListener(clipListener)
        touchWatcher?.let { try { (getSystemService(WINDOW_SERVICE) as WindowManager).removeView(it) } catch (e: Exception) { } }
        touchWatcher = null
        instance = null
        ListenerService.sync(this) // Accessibility turned off: the notification service keeps Ferry reachable instead
        return super.onUnbind(intent)
    }

    // ---- Noticing your touches ----
    // A one-pixel window is told when a touch starts anywhere outside it (never where, in other apps). Only the start of
    // a touch: a finger held down or dragging looks idle after that, and the hardware buttons are not seen at all.

    private var touchWatcher: View? = null
    private val clipListener = android.content.ClipboardManager.OnPrimaryClipChangedListener { Transfers.clipChanged(this) }

    /**
     * A gesture made by an Accessibility service (Ferry's, or another tool's): no input device, plus Android's
     * accessibility mark. The mark alone is not enough: a real finger on a Redmi Note 9S carries it too (device 5).
     */
    private fun isGesture(e: android.view.MotionEvent) = e.deviceId <= 0 && e.flags and 0x800 != 0

    private fun watchTouches() {
        if (touchWatcher != null) return
        val v = object : View(this) {
            override fun onTouchEvent(e: android.view.MotionEvent): Boolean {
                if (e.actionMasked == android.view.MotionEvent.ACTION_OUTSIDE) {
                    if (!isGesture(e)) Repeat.touchedAt = android.os.SystemClock.elapsedRealtime()
                }
                return false
            }
        }
        val lp = WindowManager.LayoutParams(
            1, 1, WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or WindowManager.LayoutParams.FLAG_WATCH_OUTSIDE_TOUCH,
            PixelFormat.TRANSLUCENT,
        ).apply { gravity = Gravity.TOP or Gravity.START }
        try {
            (getSystemService(WINDOW_SERVICE) as WindowManager).addView(v, lp)
            touchWatcher = v
        } catch (e: Exception) {
            android.util.Log.w("Ferry", "could not watch for touches", e)
        }
    }

    // ---- The agent pill over every app, below the status bar and camera ----
    // An Accessibility service may draw its own overlay window, so this needs no "Display over other apps" permission.

    // Two windows, so the pill you see is never resized (a window that changes size jumps sideways for a moment on this phone):
    // `closedPill` is always there, small, and never changes size. When it opens, `openPill` appears exactly over it at its
    // final size, the closed pill hides under it, and only the body inside `openPill` grows. Closing reverses that.
    private var closedPill: Pill? = null
    private var openPill: Pill? = null
    private var pillAnim: android.animation.ValueAnimator? = null
    @Volatile private var pillOpen = false
    @Volatile private var pillDown = false // a finger is on the pill
    @Volatile private var pillTouchedAt = 0L

    private inner class Pill(val withMore: Boolean) {
        lateinit var title: TextView
        var what: TextView? = null
        var pause: TextView? = null
        var stop: View? = null
        var more: View? = null
        val content: LinearLayout
        val card = FrameLayout(this@FerryService)
        val island: FrameLayout = makeIsland()
        val lp: WindowManager.LayoutParams

        init {
            fun button(text: String, color: Int, fill: Int, onClick: () -> Unit) = Ui.text(this@FerryService, text, 14f, color, weight = 700).apply {
                gravity = Gravity.CENTER
                background = Ui.shape(fill, 20)
                setPadding(Ui.dp(16), 0, Ui.dp(16), 0)
                setOnClickListener { onClick() }
            }
            content = LinearLayout(this@FerryService).apply {
                orientation = LinearLayout.VERTICAL
                gravity = Gravity.CENTER_HORIZONTAL
                setPadding(Ui.dp(20), Ui.dp(12), Ui.dp(20), Ui.dp(12))
                // a dot and who is acting, centred, the same in both windows so the swap is not seen
                addView(LinearLayout(context).apply {
                    gravity = Gravity.CENTER_VERTICAL
                    addView(View(context).apply { background = Ui.shape(Ui.AGENT, 5) }, LinearLayout.LayoutParams(Ui.dp(11), Ui.dp(11)).apply { rightMargin = Ui.dp(10) })
                    title = Ui.text(context, "Ferry", 16f, Color.WHITE, weight = 700).also {
                        it.setSingleLine()
                        it.maxWidth = Ui.dp(200)
                        it.ellipsize = android.text.TextUtils.TruncateAt.END
                        addView(it)
                    }
                }, LinearLayout.LayoutParams(-2, -2))
                if (withMore) {
                    more = LinearLayout(context).apply {
                        orientation = LinearLayout.VERTICAL
                        gravity = Gravity.CENTER_HORIZONTAL
                        what = Ui.text(context, "", 13f, 0xFFB8C0CC.toInt()).also {
                            it.gravity = Gravity.CENTER
                            it.maxWidth = Ui.dp(260)
                            it.maxLines = 2
                            addView(it, LinearLayout.LayoutParams(-2, -2).apply { topMargin = Ui.dp(6); bottomMargin = Ui.dp(10) })
                        }
                        addView(LinearLayout(context).apply {
                            pause = button("Pause", Color.WHITE, 0x33FFFFFF) {
                                if (Store.prefs(this@FerryService).getBoolean("paused", false)) {
                                    Agents.setFlag(this@FerryService, "paused", false) // after Stop: agents may act again
                                    openIsland(false)
                                } else {
                                    val resume = Agents.held
                                    Agents.hold(!resume)
                                    if (resume) openIsland(false) // out of the way, and repeat tapping goes on at once
                                }
                            }
                            addView(pause, LinearLayout.LayoutParams(Ui.dp(104), Ui.dp(44)))
                            stop = button("Stop", Color.WHITE, Ui.RED) { Agents.stop(this@FerryService) }
                            addView(stop, LinearLayout.LayoutParams(Ui.dp(104), Ui.dp(44)).apply { leftMargin = Ui.dp(10) })
                        }, LinearLayout.LayoutParams(-2, -2)) // its own width: the title's width would squeeze the second button out
                    }
                    addView(more, LinearLayout.LayoutParams(-2, -2))
                }
            }
            card.background = Ui.shape(0xF2101216.toInt(), 24, 0x55FF8A1F, 1)
            card.clipToOutline = true
            card.addView(content, FrameLayout.LayoutParams(-2, -2, Gravity.TOP or Gravity.CENTER_HORIZONTAL))
            val (w, h) = size()
            island.addView(card, FrameLayout.LayoutParams(w, h, Gravity.TOP or Gravity.CENTER_HORIZONTAL))
            island.setOnClickListener { openIsland(false) }
            val bar = resources.getIdentifier("status_bar_height", "dimen", "android")
            val place = Store.prefs(this@FerryService)
            lp = WindowManager.LayoutParams(
                w, h,
                WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
                PixelFormat.TRANSLUCENT,
            ).apply {
                gravity = Gravity.TOP or Gravity.CENTER_HORIZONTAL
                // y counts from the very top of the screen, so go past the status bar, which covers the camera.
                x = place.getInt("pill_x", 0)
                y = place.getInt("pill_y", (if (bar > 0) resources.getDimensionPixelSize(bar) else Ui.dp(32)) + Ui.dp(6))
                layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
            }
        }

        /** The size the content needs, measured as it is, never squeezed by the window. */
        fun size(): Pair<Int, Int> {
            val screen = resources.displayMetrics
            content.measure(View.MeasureSpec.makeMeasureSpec(screen.widthPixels, View.MeasureSpec.AT_MOST), View.MeasureSpec.makeMeasureSpec(screen.heightPixels, View.MeasureSpec.AT_MOST))
            return content.measuredWidth to content.measuredHeight
        }

        fun setCard(w: Int, h: Int) {
            val cl = card.layoutParams as? FrameLayout.LayoutParams ?: return
            if (cl.width != w || cl.height != h) {
                cl.width = w
                cl.height = h
                card.layoutParams = cl
            }
        }

        fun setWindow(w: Int, h: Int) {
            if (lp.width == w && lp.height == h) return
            lp.width = w
            lp.height = h
            try { (getSystemService(WINDOW_SERVICE) as WindowManager).updateViewLayout(island, lp) } catch (e: Exception) { }
        }
    }

    /** True while you are using the pill, so repeat tapping waits instead of fighting your finger. */
    fun pillBusy() = pillOpen || pillDown || android.os.SystemClock.uptimeMillis() - pillTouchedAt < 600
    private val onAgents: () -> Unit = { updateOverlay() } // called on the main thread
    private val closeIsland = Runnable { openIsland(false) }

    private fun updateOverlay() {
        // On screen while an agent works (and for 30 s after its last step), while paused, and after Stop: that is when
        // Pause and Stop matter. Nobody working, nothing on screen.
        val off = Store.prefs(this).getBoolean("paused", false)
        val show = off || Agents.held || Agents.recent || pillOpen || pillDown
        if (!show) {
            if (closedPill != null) hideOverlay()
            return
        }
        if (closedPill == null) {
            showOverlay()
            closedPill?.island?.apply { alpha = 0f; animate().alpha(1f).setDuration(200).start() }
        }
        for (p in listOfNotNull(closedPill, openPill)) {
            p.title.text = when {
                off -> "Agents off"
                Agents.held -> "Paused"
                else -> Agents.agent.ifEmpty { "An agent" }
            }
            p.pause?.text = if (off) "Turn on" else if (Agents.held) "Resume" else "Pause"
            p.stop?.visibility = if (off) View.GONE else View.VISIBLE
            p.what?.text = when {
                off -> "Agents cannot act until you turn them on."
                else -> Agents.what.ifEmpty { "Working" }
            }
        }
        if (pillAnim != null) return
        closedPill?.let { val (w, h) = it.size(); it.setCard(w, h); it.setWindow(w, h) }
        openPill?.let { val (w, h) = it.size(); it.setCard(w, h); it.setWindow(w, h) }
    }

    /** A touch on the closed pill opens it; Pause and Stop are only there when open, so they are not hit by accident. */
    private fun openIsland(open: Boolean) {
        val a = closedPill ?: return
        a.island.removeCallbacks(closeIsland)
        if (open == pillOpen && pillAnim == null) {
            if (open) a.island.postDelayed(closeIsland, 6000)
            return
        }
        pillAnim?.cancel()
        pillOpen = open
        if (open) {
            val b = openPill ?: Pill(true).also { p ->
                openPill = p
                p.title.text = a.title.text
                p.pause?.text = if (Store.prefs(this).getBoolean("paused", false)) "Turn on" else if (Agents.held) "Resume" else "Pause"
                p.stop?.visibility = if (Store.prefs(this).getBoolean("paused", false)) View.GONE else View.VISIBLE
                p.what?.text = if (Store.prefs(this).getBoolean("paused", false)) "Agents cannot act until you turn them on." else Agents.what.ifEmpty { "Working" }
                val (cw, ch) = a.size()
                val (ow, oh) = p.size()
                p.setCard(cw, ch) // it starts as exactly the closed pill, right over it
                p.more?.alpha = 0f
                p.lp.width = ow
                p.lp.height = oh
                p.lp.x = a.lp.x
                p.lp.y = a.lp.y
                try {
                    (getSystemService(WINDOW_SERVICE) as WindowManager).addView(p.island, p.lp)
                } catch (e: Exception) {
                    android.util.Log.w("Ferry", "could not draw the open pill", e)
                }
                p.island.post { a.island.alpha = 0f } // once the open one is drawn over it
            }
            growCard(b, true)
            a.island.postDelayed(closeIsland, 6000)
        } else {
            growCard(openPill ?: return, false)
        }
    }

    /** Animates the body of the open window to its open size, or back to the closed pill's size. */
    private fun growCard(b: Pill, open: Boolean) {
        val cl = b.card.layoutParams as FrameLayout.LayoutParams
        val (fromW, fromH) = cl.width to cl.height
        val (toW, toH) = if (open) b.size() else (closedPill ?: return).size()
        val anim = android.animation.ValueAnimator.ofFloat(0f, 1f)
        pillAnim = anim
        anim.duration = if (open) 380 else 300
        anim.interpolator = if (open) android.view.animation.PathInterpolator(0.22f, 1f, 0.36f, 1f) else android.view.animation.PathInterpolator(0.4f, 0f, 0.2f, 1f)
        anim.addUpdateListener {
            val f = it.animatedValue as Float
            b.setCard((fromW + (toW - fromW) * f).toInt(), (fromH + (toH - fromH) * f).toInt())
            b.more?.alpha = if (open) ((f - 0.25f) / 0.75f).coerceIn(0f, 1f) else (1f - f * 2f).coerceIn(0f, 1f) // the buttons follow the body
        }
        var cancelled = false
        anim.addListener(object : android.animation.AnimatorListenerAdapter() {
            override fun onAnimationCancel(a: android.animation.Animator) { cancelled = true }
            override fun onAnimationEnd(a: android.animation.Animator) {
                if (cancelled) return
                pillAnim = null
                if (!open) {
                    closedPill?.island?.alpha = 1f
                    b.island.post { // after the closed pill is back on screen
                        try { (getSystemService(WINDOW_SERVICE) as WindowManager).removeView(b.island) } catch (e: Exception) { }
                        if (openPill === b) openPill = null
                    }
                }
            }
        })
        anim.start()
    }

    /** Moves the pill by dragging it; the place is remembered. x counts from the middle of the screen, y from the top. */
    private fun movePill(source: View, x: Int, y: Int, save: Boolean) {
        val screen = resources.displayMetrics
        val nx = x.coerceIn(-(screen.widthPixels - source.width) / 2, (screen.widthPixels - source.width) / 2)
        val ny = y.coerceIn(0, (screen.heightPixels - source.height).coerceAtLeast(0))
        for (p in listOfNotNull(closedPill, openPill)) {
            p.lp.x = nx
            p.lp.y = ny
            try { (getSystemService(WINDOW_SERVICE) as WindowManager).updateViewLayout(p.island, p.lp) } catch (e: Exception) { }
        }
        if (save) Store.prefs(this).edit().putInt("pill_x", nx).putInt("pill_y", ny).apply()
    }

    /**
     * The window root of a pill. A touch on the closed pill opens it; dragging moves it. The moment a finger lands, repeat
     * tapping waits (`pillDown`), because Ferry's own taps would cancel the finger. Ferry's own gestures pass through the
     * pill: what arrives here is a real finger.
     */
    private fun makeIsland(): FrameLayout = object : FrameLayout(this) {
        private var downX = 0f
        private var downY = 0f
        private var startX = 0
        private var startY = 0
        private var dragging = false

        override fun dispatchTouchEvent(e: android.view.MotionEvent): Boolean {
            if (isGesture(e)) return true // another tool's gesture is not you
            val lp = layoutParams as? WindowManager.LayoutParams
            when (e.actionMasked) {
                android.view.MotionEvent.ACTION_DOWN -> {
                    pillDown = true
                    pillTouchedAt = android.os.SystemClock.uptimeMillis()
                    Repeat.pillAt = android.os.SystemClock.elapsedRealtime()
                    Repeat.touchedAt = Repeat.pillAt
                    downX = e.rawX; downY = e.rawY
                    startX = lp?.x ?: 0; startY = lp?.y ?: 0
                    dragging = false
                }
                android.view.MotionEvent.ACTION_MOVE -> {
                    if (!dragging && Math.hypot((e.rawX - downX).toDouble(), (e.rawY - downY).toDouble()) > Ui.dp(10)) {
                        dragging = true
                        if (pillOpen) { // a button was being pressed: let go of it
                            val c = android.view.MotionEvent.obtain(e)
                            c.action = android.view.MotionEvent.ACTION_CANCEL
                            super.dispatchTouchEvent(c)
                            c.recycle()
                        }
                    }
                    if (dragging) {
                        movePill(this, startX + (e.rawX - downX).toInt(), startY + (e.rawY - downY).toInt(), false)
                        return true
                    }
                }
                android.view.MotionEvent.ACTION_UP, android.view.MotionEvent.ACTION_CANCEL -> {
                    pillDown = false
                    if (dragging) {
                        dragging = false
                        movePill(this, lp?.x ?: 0, lp?.y ?: 0, true)
                        return true
                    }
                    if (!pillOpen) {
                        openIsland(true)
                        return true
                    }
                }
            }
            if (!pillOpen) return true // closed: nothing to press, only to open or drag
            super.dispatchTouchEvent(e)
            return true
        }
    }

    private fun showOverlay() {
        val p = Pill(false)
        try {
            (getSystemService(WINDOW_SERVICE) as WindowManager).addView(p.island, p.lp)
            closedPill = p
        } catch (e: Exception) {
            android.util.Log.w("Ferry", "could not draw the agent pill", e)
        }
    }

    /**
     * Lets one of Ferry's own gestures through the pill to the app under it. Without this an agent's tap on a button
     * behind the pill would hit the pill instead (and could never be meant for its Stop button). Returns the undo.
     */
    private fun passThrough(x: Float, y: Float): () -> Unit {
        val v = (openPill?.island ?: closedPill?.island) ?: return {}
        val at = IntArray(2).also { v.getLocationOnScreen(it) }
        if (x < at[0] || x > at[0] + v.width || y < at[1] || y > at[1] + v.height) return {}
        fun touchable(on: Boolean) = v.post {
            val lp = v.layoutParams as? WindowManager.LayoutParams ?: return@post
            lp.flags = if (on) lp.flags and WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE.inv() else lp.flags or WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
            try { (getSystemService(WINDOW_SERVICE) as WindowManager).updateViewLayout(v, lp) } catch (e: Exception) { }
        }
        touchable(false)
        Thread.sleep(80) // the window system needs a moment to take the change
        return { touchable(true) }
    }

    private fun hideOverlay() {
        pillAnim?.cancel()
        val wm = getSystemService(WINDOW_SERVICE) as WindowManager
        for (p in listOfNotNull(closedPill, openPill)) try { wm.removeView(p.island) } catch (e: Exception) { }
        closedPill = null
        openPill = null
        pillOpen = false
    }

    // Ferry never turns itself off, whatever app is in front: only you do that. Protected apps are refused per action in `check`.
    /** When the screen last changed, so a waiting agent knows when it has settled. */
    @Volatile private var changedAt = 0L

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        changedAt = android.os.SystemClock.uptimeMillis()
        // Text and scrolling events come by the dozen: only a change of windows can change what is protected.
        val type = event?.eventType
        // Android does not tell a background app that the clipboard changed, but it does show a tap on "Copy": read it then.
        if (type == AccessibilityEvent.TYPE_VIEW_CLICKED) {
            val said = (event.text.joinToString(" ") + " " + event.contentDescription).lowercase()
            if (!Transfers.auto) return
            if (Regex("\\bcopy\\b").containsMatchIn(said)) {
                android.os.Handler(mainLooper).postDelayed({ Transfers.clipChanged(this) }, 400) // after the app has put it on the clipboard
            }
            return
        }
        if (type != AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED && type != AccessibilityEvent.TYPE_VIEW_SCROLLED) updateProtected()
    }

    /**
     * Waits for the screen to stop changing, or for `text` to show, from the phone's own change events; then reads it. The
     * first line says what happened. The guards run when it starts and again for the reading it returns.
     */
    fun waitFor(text: String, timeout: Long): String {
        check(Kind.READ, what = "Watching the screen")
        val want = text.lowercase()
        val start = android.os.SystemClock.uptimeMillis()
        var looked = 0L
        var how = if (want.isEmpty()) "still changing" else "not found"
        while (true) {
            val now = android.os.SystemClock.uptimeMillis()
            if (Store.prefs(this).getBoolean("paused", false)) break // the read below says why
            if (want.isNotEmpty() && (looked == 0L || changedAt > looked) && now - looked >= 100) {
                looked = now
                val rows = mutableListOf<String>()
                if (protectedNow() == null) rootInActiveWindow?.let { walk(it, rows, false) }
                if (rows.any { it.lowercase().contains(want) }) { how = "found"; break }
            }
            if (want.isEmpty() && now - maxOf(changedAt, start) >= 300) { how = "settled"; break }
            if (now - start >= timeout) break
            Thread.sleep(30)
        }
        val took = android.os.SystemClock.uptimeMillis() - start
        return "$how after $took ms\n${ui(true)}"
    }

    /** The apps last seen on screen: something floating over them (a shortcut menu, a bubble) does not change them. */
    @Volatile private var lastApps = emptyList<String>()

    /**
     * Every app that is, or may be, on screen. When all app windows can be read, that is them; when something covers one,
     * the ones seen just before count too.
     */
    private fun onScreenApps(): List<String> {
        val windowList = windows
        val apps = windowList.filter { it.type == AccessibilityWindowInfo.TYPE_APPLICATION }.map { it.root?.packageName?.toString().orEmpty() }
        val seen = (listOf(currentPackage()) + windowList.mapNotNull { it.root?.packageName?.toString() }).filter { it.isNotEmpty() }
        if (apps.isNotEmpty() && "" !in apps) {
            lastApps = apps
            return seen.distinct()
        }
        // The lock screen and the notification shade are Android's own: what was open before them is not on screen, and
        // counting it would stop you unlocking from the computer after leaving a protected app open.
        val locked = getSystemService(android.app.KeyguardManager::class.java).isKeyguardLocked
        return if (locked || currentPackage() == "com.android.systemui") seen.distinct() else (seen + lastApps).distinct()
    }

    /** The app on screen that is on your protected list, or null. Nothing else is held back. */
    private fun protectedNow(): String? = try {
        val allow = Store.allow(this)
        val blocked = Store.blocked(this)
        onScreenApps().firstOrNull { Guard.isSensitive(it, allow, blocked) }
    } catch (e: Exception) {
        "an unreadable screen"
    }

    fun updateProtected() {
        val now = protectedNow()
        if (now == protectedApp) return
        protectedApp = now
        if (now == null) ScreenShareService.resume() // the computer needs a full picture to start from again (the still view sends only full ones)
        Thread { Session.sendProtected() }.start() // network work may not run on the main thread
    }

    override fun onInterrupt() {}

    // ---- Safety: runs before every action ----

    private enum class Kind { READ, ACT, EXIT, OFFSCREEN }

    /**
     * Runs before every agent action. In order: Pause all, Read-only, sensitive apps, then your rule for each kind of thing the
     * action touches (Allow, Ask or Block). `what` says what the agent is doing, in words, for you to read. Your own
     * actions from the computer skip all of this.
     */
    private fun check(kind: Kind, target: String? = null, what: String = "", extra: Set<Cat> = emptySet()) {
        if (human.get() == true) return // you at the keyboard: the guards are for agents
        Agents.lastWhat = what
        val who = agent.get().orEmpty().ifEmpty { "An agent" }
        val p = Store.prefs(this)
        if (p.getBoolean("paused", false)) throw Refused("Kill switch is on: tap Resume in the Ferry app.")
        if (Agents.held) throw Refused("The person paused you on the phone. This is temporary: wait about 30 seconds and try again.")
        if (kind == Kind.ACT && p.getBoolean("readonly", false)) throw Refused("Read-only mode is on in the Ferry app.")
        if (what.isNotEmpty()) Agents.begin(who, what)
        if (kind == Kind.EXIT) return // leaving an app is always safe
        if (kind == Kind.OFFSCREEN) return askRules(extra, who, what) // texts and calls: no app on screen is touched
        // A floating menu or split screen can sit over a protected app and a screenshot would show it, so every app that is
        // or may be on screen counts, unless the action only opens another app.
        val onScreen = if (target != null) emptyList() else onScreenApps()
        val pkg = target ?: currentPackage().ifEmpty { onScreen.firstOrNull().orEmpty() }
        if (pkg.isEmpty()) throw Refused("Ferry cannot tell which app is on screen, so it will not look or touch. Unlock the phone, or press HOME.")
        val allow = Store.allow(this)
        val blocked = Store.blocked(this)
        val protectedApp = (listOf(pkg) + onScreen).firstOrNull { Guard.isSensitive(it, allow, blocked) }
        if (protectedApp != null) {
            throw Refused("protected_application_active: Blocked: $protectedApp is a protected app. Only you can change that, under Protected apps in the Ferry app.")
        }
        val cats = linkedSetOf(if (kind == Kind.READ) Cat.READ else Cat.ACT)
        if (kind == Kind.READ && pkg == "com.android.systemui") cats += Cat.NOTIF // the notification shade
        if (FILES_APPS.any { pkg.contains(it) }) cats += Cat.FILES
        cats += extra
        askRules(cats, who, what)
    }

    /** Your rule for each kind of thing: Allow, Ask (waits for your answer) or Block. */
    private fun askRules(cats: Set<Cat>, who: String, what: String) {
        for (c in cats) {
            when (Agents.rule(this, c)) {
                Rule.ALLOW -> {}
                Rule.BLOCK -> throw Refused("Blocked by your rule “${c.title}” in the Ferry app.")
                Rule.ASK -> if (!Agents.ask(who, c.askTitle, what.ifEmpty { c.title })) throw Refused("You denied this: ${c.askTitle}")
            }
        }
    }

    /** Guards for an agent reading texts or calls (`acts` false) or texting and calling (true): the same order as every action. */
    fun checkTalk(cat: Cat, what: String, acts: Boolean) {
        // A code from your bank arrives while its app is open: no agent reads or sends texts then.
        if (protectedApp != null && human.get() != true) throw Refused("protected_application_active: texts and calls wait until you leave $protectedApp.")
        if (acts && Store.prefs(this).getBoolean("readonly", false) && human.get() != true) throw Refused("Read-only mode is on in the Ferry app.")
        check(Kind.OFFSCREEN, what = what, extra = setOf(cat))
    }

    // Best effort, by package and button names. Matched as substrings of the package name.
    private val FILES_APPS = listOf("gallery", "photos", "documentsui", "fileexplorer", "filemanager", "files")
    private val CHAT_APPS = listOf("dialer", "incallui", "messaging", "mms", "whatsapp", "telegram", "signal", "messenger", "sms")
    private val SEND_LABELS = setOf("send", "send message", "call", "dial", "voice call", "video call", "audio call", "post", "reply")

    /** The smallest visible thing on screen that holds the point, with its text or description. */
    private fun labelAt(x: Int, y: Int): String {
        var best: AccessibilityNodeInfo? = null
        var area = Long.MAX_VALUE
        val r = Rect()
        val todo = ArrayDeque<AccessibilityNodeInfo>().apply { rootInActiveWindow?.let { add(it) } }
        while (todo.isNotEmpty()) {
            val n = todo.removeFirst()
            n.getBoundsInScreen(r)
            if (n.isVisibleToUser && r.contains(x, y) && (n.text != null || n.contentDescription != null)) {
                val a = r.width().toLong() * r.height()
                if (a < area) { area = a; best = n }
            }
            for (i in 0 until n.childCount) n.getChild(i)?.let { todo.add(it) }
        }
        return (best?.text ?: best?.contentDescription)?.toString().orEmpty()
    }

    private fun appName(pkg: String): String = try { packageManager.getApplicationLabel(packageManager.getApplicationInfo(pkg, 0)).toString() } catch (e: Exception) { pkg }

    private fun currentPackage(): String = rootInActiveWindow?.packageName?.toString().orEmpty()

    // ---- What agents can do ----

    fun foregroundApp(): String {
        check(Kind.EXIT)
        return currentPackage()
    }

    /** Lines like `Wi-Fi [clickable] @ 262,1446`, the same format as the adb version. */
    fun ui(bounds: Boolean = false): String {
        check(Kind.READ, what = "Reading the screen")
        val root = rootInActiveWindow ?: return "(nothing readable on screen)"
        val rows = mutableListOf<String>()
        walk(root, rows, bounds)
        // A game draws its own pictures: the list is empty or one big "view". Say so, or an agent trusts it and taps blind.
        val hint = "\n(Almost nothing here is readable: this looks like a game or a drawn screen. Use phone_screenshot to see it before tapping.)"
        return when {
            rows.isEmpty() -> "(nothing readable on screen)$hint"
            rows.size <= 2 -> rows.joinToString("\n") + hint
            else -> rows.joinToString("\n")
        }
    }

    /** With `bounds`, each line ends in ` #left,top,right,bottom` so the computer can outline the element (it removes that before an agent sees it). */
    private fun walk(n: AccessibilityNodeInfo, rows: MutableList<String>, bounds: Boolean) {
        val r = Rect()
        n.getBoundsInScreen(r)
        var label = when {
            n.isPassword -> "(password field, hidden)" // never reveal what is typed in a password field
            else -> n.text?.toString().orEmpty().ifEmpty { n.contentDescription?.toString().orEmpty() }
        }
        if (label.isEmpty() && n.isClickable) label = n.viewIdResourceName.orEmpty()
        if (label.isNotEmpty() && n.isVisibleToUser && !r.isEmpty) {
            rows += "$label${if (n.isClickable) " [clickable]" else ""} @ ${r.centerX()},${r.centerY()}${if (bounds) " #${r.left},${r.top},${r.right},${r.bottom}" else ""}"
        }
        for (i in 0 until n.childCount) n.getChild(i)?.let { walk(it, rows, bounds) }
    }

    /** PNG bytes. Android allows about one screenshot per second, and refuses protected screens. */
    private var grabbedAt = 0L

    /** The screen as a picture. No guards here: callers decide who may look. One at a time, at the rate Android allows. */
    @Synchronized
    fun grab(): Bitmap {
        for (retry in 0..1) {
            try { return capture() } catch (e: TooSoon) { Thread.sleep(700) } // this phone allows fewer a second than expected
        }
        return capture()
    }

    /**
     * What is around a spot, shrunk to 8 by 8 colours: enough to tell whether the same button is still there.
     * null when the picture cannot be taken.
     */
    fun patch(x: Int, y: Int): IntArray? = try {
        val shot = grab()
        val side = 96.coerceAtMost(minOf(shot.width, shot.height))
        val left = (x - side / 2).coerceIn(0, shot.width - side)
        val top = (y - side / 2).coerceIn(0, shot.height - side)
        val small = Bitmap.createScaledBitmap(Bitmap.createBitmap(shot, left, top, side, side), 8, 8, true)
        IntArray(64).also { small.getPixels(it, 0, 8, 0, 0, 8, 8) }
    } catch (e: Exception) {
        null
    }

    private class TooSoon(message: String) : Exception(message)

    private fun capture(): Bitmap {
        val gap = if (android.os.Build.VERSION.SDK_INT >= 31) 400L else 1050L // Android 11: one a second
        val wait = grabbedAt + gap - android.os.SystemClock.uptimeMillis()
        if (wait > 0) Thread.sleep(wait)
        grabbedAt = android.os.SystemClock.uptimeMillis()
        val latch = CountDownLatch(1)
        var result: ScreenshotResult? = null
        var code = -1
        takeScreenshot(Display.DEFAULT_DISPLAY, mainExecutor, object : TakeScreenshotCallback {
            override fun onSuccess(r: ScreenshotResult) { result = r; latch.countDown() }
            override fun onFailure(errorCode: Int) { code = errorCode; latch.countDown() }
        })
        if (!latch.await(10, TimeUnit.SECONDS)) throw Exception("screenshot timed out")
        val r = result ?: "screenshot failed (code $code). Android allows about one per second, and protected screens are refused.".let {
            throw if (code == ERROR_TAKE_SCREENSHOT_INTERVAL_TIME_SHORT) TooSoon(it) else Exception(it)
        }
        val hw = r.hardwareBuffer
        val bmp = Bitmap.wrapHardwareBuffer(hw, r.colorSpace) ?: throw Exception("could not read the screenshot")
        val soft = bmp.copy(Bitmap.Config.ARGB_8888, false)
        hw.close()
        return soft
    }

    fun screenshot(): ByteArray {
        check(Kind.READ, what = "Taking a screenshot")
        val soft = grab()
        val out = ByteArrayOutputStream()
        // JPEG, not PNG: packing a full-screen PNG took most of a second and made about 1 MB. Same size in pixels, so tap
        // coordinates read from the picture still match.
        soft.compress(Bitmap.CompressFormat.JPEG, 80, out)
        soft.recycle()
        return out.toByteArray()
    }

    fun tap(x: Int, y: Int): String {
        val label = if (human.get() == true) "" else labelAt(x, y)
        val sends = label.lowercase().trim() in SEND_LABELS
        check(Kind.ACT, what = if (label.isNotEmpty()) "Tapping “$label”" else "Tapping at $x, $y", extra = if (sends) setOf(Cat.SEND) else emptySet())
        gesture(x, y, 50)
        return "ok"
    }

    fun swipe(x1: Int, y1: Int, x2: Int, y2: Int, ms: Long): String {
        // A swipe that barely moves is a tap or a long press, so a Send button under it meets the same rule as a tap.
        val still = kotlin.math.abs(x2 - x1) < 24 && kotlin.math.abs(y2 - y1) < 24
        val label = if (still && human.get() != true) labelAt(x1, y1) else ""
        val sends = label.lowercase().trim() in SEND_LABELS
        check(Kind.ACT, what = if (!still) "Swiping" else if (label.isNotEmpty()) "Pressing “$label”" else "Pressing at $x1, $y1", extra = if (sends) setOf(Cat.SEND) else emptySet())
        gesture(x1, y1, ms.coerceIn(1, 5000)) { lineTo(x2.toFloat(), y2.toFloat()) }
        return "ok"
    }

    /** Press, hold until the item lifts, move, let go. */
    fun drag(x1: Int, y1: Int, x2: Int, y2: Int, ms: Long): String {
        check(Kind.ACT, what = "Dragging")
        val hold = GestureDescription.StrokeDescription(Path().apply { moveTo(x1.toFloat(), y1.toFloat()) }, 0, 600, true)
        val restore = passThrough(x1.toFloat(), y1.toFloat())
        try {
            play(hold, 600)
            val move = ms.coerceIn(100, 5000)
            play(hold.continueStroke(Path().apply { moveTo(x1.toFloat(), y1.toFloat()); lineTo(x2.toFloat(), y2.toFloat()) }, 0, move, false), move)
        } finally { restore() }
        return "ok"
    }

    /** The app in front, "" when it cannot be told. */
    fun frontPackage(): String = try { currentPackage() } catch (e: Exception) { "" }

    /** One short tap for repeat tapping; false when it did not go through (something else touched the screen). */
    fun quickTap(x: Int, y: Int): Boolean = try {
        gesture(x, y, 8)
        true
    } catch (e: Exception) {
        false
    }

    /** Starts fast repeat tapping for an agent, behind the same guards as a tap (asked once, at the start). */
    fun repeatTap(x: Int, y: Int, minGap: Long, maxGap: Long, maxMs: Long, gone: () -> String?): String {
        if (labelAt(x, y).lowercase().trim() in SEND_LABELS) throw Refused("Ferry will not repeat taps on a Send or Call button.")
        check(Kind.ACT, what = "Repeat tapping at $x, $y")
        if (protectedApp != null) throw Refused("protected_application_active: $protectedApp is a protected app.")
        return Repeat.start(this, agent.get().orEmpty().ifEmpty { "An agent" }, x, y, minGap, maxGap, maxMs, gone)
    }

    private fun gesture(x: Int, y: Int, ms: Long, rest: Path.() -> Unit = {}) {
        val path = Path().apply { moveTo(x.toFloat(), y.toFloat()); rest() }
        val restore = passThrough(x.toFloat(), y.toFloat())
        try { play(GestureDescription.StrokeDescription(path, 0, ms), ms) } finally { restore() }
    }

    private fun play(stroke: GestureDescription.StrokeDescription, ms: Long) {
        val latch = CountDownLatch(1)
        var done = false
        val g = GestureDescription.Builder().addStroke(stroke).build()
        val accepted = dispatchGesture(g, object : GestureResultCallback() {
            override fun onCompleted(d: GestureDescription?) { done = true; latch.countDown() }
            override fun onCancelled(d: GestureDescription?) { latch.countDown() }
        }, null)
        if (!accepted) throw Exception("the phone rejected the gesture")
        latch.await(ms + 3000, TimeUnit.MILLISECONDS)
        if (!done) throw Exception("the gesture was cancelled")
    }

    // ---- Live touch: finger down, move, up, as they happen (what makes dragging feel instant) ----
    // Android only lets an Accessibility service draw one stroke at a time, so a drag is a chain of short strokes:
    // each continues the one before (StrokeDescription.continueStroke) and the next is sent when the last finished.

    private val touchLock = Any()
    private var stroke: GestureDescription.StrokeDescription? = null
    private var touchBusy = false
    private var lastPoint = Pair(0f, 0f)
    private var waitingMove: Pair<Float, Float>? = null
    private var waitingUp: Pair<Float, Float>? = null
    private var lastStrokeAt = 0L

    fun touchDown(x: Int, y: Int) {
        check(Kind.ACT)
        synchronized(touchLock) {
            lastPoint = Pair(x.toFloat(), y.toFloat())
            waitingMove = null
            waitingUp = null
            val path = Path().apply { moveTo(lastPoint.first, lastPoint.second) }
            stroke = GestureDescription.StrokeDescription(path, 0, 10, true)
            lastStrokeAt = android.os.SystemClock.uptimeMillis()
            sendStroke()
        }
    }

    fun touchMove(x: Int, y: Int) {
        synchronized(touchLock) {
            if (stroke == null) return
            waitingMove = Pair(x.toFloat(), y.toFloat()) // only the newest position matters
            if (!touchBusy) sendNext()
        }
    }

    fun touchUp(x: Int, y: Int) {
        synchronized(touchLock) {
            if (stroke == null) return
            waitingUp = Pair(x.toFloat(), y.toFloat())
            if (!touchBusy) sendNext()
        }
    }

    /** Sends the next piece of the finger's path. Call with touchLock held. */
    private fun sendNext() {
        val current = stroke ?: return
        val up = waitingUp
        val target = up ?: waitingMove ?: return
        waitingMove = null
        val path = Path().apply { moveTo(lastPoint.first, lastPoint.second); lineTo(target.first, target.second) }
        lastPoint = target
        // A stroke should last as long as the real time since the last one, or the finger would stop and wait between pieces.
        val now = android.os.SystemClock.uptimeMillis()
        val ms = (now - lastStrokeAt).coerceIn(12L, 80L)
        lastStrokeAt = now
        stroke = current.continueStroke(path, 0, if (up != null) 10 else ms, up == null)
        if (up != null) waitingUp = null
        sendStroke(finished = up != null)
    }

    private fun sendStroke(finished: Boolean = false) {
        val s = stroke ?: return
        touchBusy = true
        val ok = dispatchGesture(GestureDescription.Builder().addStroke(s).build(), object : GestureResultCallback() {
            override fun onCompleted(d: GestureDescription?) = next()
            override fun onCancelled(d: GestureDescription?) {
                synchronized(touchLock) { stroke = null; touchBusy = false; waitingMove = null; waitingUp = null }
            }

            private fun next() {
                synchronized(touchLock) {
                    touchBusy = false
                    if (finished) stroke = null else if (waitingMove != null || waitingUp != null) sendNext()
                }
            }
        }, null)
        if (!ok) {
            stroke = null
            touchBusy = false
        }
    }

    /** The text field you are typing into, or an error that says what to do. */
    private fun inputField(): AccessibilityNodeInfo {
        val field = rootInActiveWindow?.findFocus(AccessibilityNodeInfo.FOCUS_INPUT) ?: throw Exception("no text field is focused. Tap a text field first.")
        if (field.isPassword && human.get() != true) throw Refused("Refusing to type into a password field.") // agents never; you may
        return field
    }

    /** What you have typed into a password field from the computer: the field only ever shows dots, so it cannot be read back. Memory only. */
    private var secret = ""

    /**
     * Your typing in a password field. Characters are added or removed at the end. If the field holds a different number
     * of characters than were typed here (you cleared it, or used the phone's keys), it starts afresh.
     */
    private fun typeSecret(field: AccessibilityNodeInfo, add: String, erase: Boolean) {
        val shown = if (field.isShowingHintText) 0 else field.text?.length ?: 0
        if (shown != secret.length) secret = ""
        secret = if (erase) secret.dropLast(1) else secret + add
        val args = Bundle().apply { putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, secret) }
        if (!field.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, args)) throw Exception("the field did not accept the text")
    }

    private fun lockedForYou() = human.get() == true && getSystemService(android.app.KeyguardManager::class.java).isKeyguardLocked

    /** Every button on screen that can be pressed, keyboard included, by what is written or said on it. */
    private fun buttons(): List<Pair<String, AccessibilityNodeInfo>> {
        val found = mutableListOf<Pair<String, AccessibilityNodeInfo>>()
        val todo = ArrayDeque<AccessibilityNodeInfo>()
        windows.forEach { w -> w.root?.let { todo.add(it) } }
        rootInActiveWindow?.let { todo.add(it) }
        var seen = 0
        while (todo.isNotEmpty() && seen++ < 2000) {
            val n = todo.removeFirst()
            val label = (n.text ?: n.contentDescription)?.toString()?.trim().orEmpty()
            if (n.isVisibleToUser && label.isNotEmpty()) {
                var tap: AccessibilityNodeInfo? = n
                while (tap != null && !tap.isClickable) tap = tap.parent
                if (tap != null) found.add(label to tap)
            }
            for (i in 0 until n.childCount) n.getChild(i)?.let { todo.add(it) }
        }
        return found
    }

    /**
     * The lock screen refuses text put into its box, so what you type presses its own buttons: the number pad, or the
     * keyboard's keys. Only if every character has a button with exactly that label (so never the wrong case), or nothing
     * is pressed at all.
     */
    private fun pressKeys(text: String): Boolean {
        if (!lockedForYou() || text.isEmpty()) return false
        for (character in text) {
            val want = character.toString()
            val key = buttons().firstOrNull { (label, _) ->
                label == want || (character == ' ' && label.equals("space", true)) ||
                    (character.isDigit() && (label.startsWith("$want,") || label.startsWith("$want ")))
            } ?: run {
                // Never the characters themselves: only how much there was to choose from.
                android.util.Log.w("Ferry", "lock screen: no button for a typed character; ${buttons().size} buttons, ${windows.size} windows")
                return false
            }
            if (!key.second.performAction(AccessibilityNodeInfo.ACTION_CLICK)) return false
        }
        return true
    }

    /** Enter and Backspace on the lock screen: its own OK and delete buttons. */
    private fun pressNamed(vararg names: String): Boolean {
        if (!lockedForYou()) return false
        val key = buttons().firstOrNull { (label, _) -> names.any { label.equals(it, true) } } ?: return false
        return key.second.performAction(AccessibilityNodeInfo.ACTION_CLICK)
    }

    /** Replaces text from `start` to `end` in the field with `with`, and puts the cursor after it. */
    private fun editField(field: AccessibilityNodeInfo, start: Int, end: Int, with: String, cursor: Int) {
        val current = if (field.isShowingHintText) "" else field.text?.toString().orEmpty()
        val s = start.coerceIn(0, current.length)
        val e = end.coerceIn(s, current.length)
        val args = Bundle().apply { putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, current.replaceRange(s, e, with)) }
        if (!field.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, args)) throw Exception("the field did not accept the text")
        val place = Bundle().apply {
            putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, cursor)
            putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, cursor)
        }
        field.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, place)
    }

    /** Types any text, including non-English, where the cursor is (or over the selected text). */
    fun type(text: String): String {
        check(Kind.ACT, what = "Typing “${text.take(40)}”")
        if (pressKeys(text)) return "ok"
        val field = inputField()
        if (field.isPassword) { // only you get here
            typeSecret(field, text, erase = false)
            return "ok"
        }
        val length = if (field.isShowingHintText) 0 else field.text?.length ?: 0
        val a = field.textSelectionStart.takeIf { it >= 0 } ?: length
        val b = field.textSelectionEnd.takeIf { it >= 0 } ?: length
        val start = minOf(a, b)
        editField(field, start, maxOf(a, b), text, start + text.length)
        return "ok"
    }

    /**
     * Enter, the way chat apps want it: send. A visible "Send" button is tapped if there is one; otherwise the keyboard's
     * Enter action (search, go, done) runs, and as a last resort a new line is typed.
     */
    private fun pressEnter(): String {
        val field = inputField()
        if (field.isPassword) secret = ""
        findSendButton(rootInActiveWindow)?.let { if (it.performAction(AccessibilityNodeInfo.ACTION_CLICK)) return "ok" }
        if (field.performAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER.id)) return "ok"
        return type("\n")
    }

    /** A visible, tappable button named Send (or the like), found by its text or description. */
    private fun findSendButton(root: AccessibilityNodeInfo?): AccessibilityNodeInfo? {
        if (root == null) return null
        val names = setOf("send", "send message", "send comment", "post", "reply")
        val todo = ArrayDeque<AccessibilityNodeInfo>().apply { add(root) }
        while (todo.isNotEmpty()) {
            val n = todo.removeFirst()
            val label = (n.text?.toString() ?: n.contentDescription?.toString() ?: "").trim().lowercase()
            if (label in names && n.isVisibleToUser) {
                var tap: AccessibilityNodeInfo? = n
                while (tap != null && !tap.isClickable) tap = tap.parent
                if (tap != null) return tap
            }
            for (i in 0 until n.childCount) n.getChild(i)?.let { todo.add(it) }
        }
        return null
    }

    /** Editing keys from the computer's keyboard: backspace, delete, left, right, enter. */
    fun edit(action: String): String {
        check(Kind.ACT, what = "Editing text")
        if (action == "enter" && pressNamed("OK", "Enter", "Done", "Confirm", "Next")) return "ok"
        if (action == "backspace" && pressNamed("Delete", "Backspace", "Delete text")) return "ok"
        if (action == "enter") return pressEnter()
        if (action == "newline") return type("\n")
        val field = inputField()
        if (field.isPassword) {
            if (action == "backspace") typeSecret(field, "", erase = true)
            return "ok" // the cursor stays at the end of a password
        }
        val length = if (field.isShowingHintText) 0 else field.text?.length ?: 0
        val a = field.textSelectionStart.takeIf { it >= 0 } ?: length
        val b = field.textSelectionEnd.takeIf { it >= 0 } ?: length
        val (start, end) = minOf(a, b) to maxOf(a, b)
        when (action) {
            "backspace" -> if (end > start) editField(field, start, end, "", start) else if (start > 0) editField(field, start - 1, start, "", start - 1)
            "delete" -> if (end > start) editField(field, start, end, "", start) else if (start < length) editField(field, start, start + 1, "", start)
            "left" -> field.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, Bundle().apply {
                val p = if (end > start) start else maxOf(0, start - 1)
                putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, p); putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, p)
            })
            "right" -> field.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, Bundle().apply {
                val p = if (end > start) end else minOf(length, end + 1)
                putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, p); putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, p)
            })
            else -> throw Exception("unknown edit $action")
        }
        return "ok"
    }

    fun key(key: String): String {
        if (key.isEmpty() || !key.all { it in 'A'..'Z' || it in '0'..'9' || it == '_' }) throw Exception("key must look like HOME, BACK, ENTER")
        if (key == "WAKE") { // lights the screen so you can unlock it from the computer; agents may not
            if (human.get() != true) throw Refused("Only you can wake the phone.")
            @Suppress("DEPRECATION")
            getSystemService(android.os.PowerManager::class.java)
                .newWakeLock(android.os.PowerManager.SCREEN_BRIGHT_WAKE_LOCK or android.os.PowerManager.ACQUIRE_CAUSES_WAKEUP, "ferry:wake")
                .acquire(10_000)
            return "ok"
        }
        val chat = key == "ENTER" && CHAT_APPS.any { currentPackage().contains(it) } // Enter in a chat app sends
        check(if (key in setOf("HOME", "BACK", "APP_SWITCH")) Kind.EXIT else Kind.ACT, what = "Pressing $key", extra = (if (chat) setOf(Cat.SEND) else emptySet<Cat>()) + (if (key == "NOTIFICATIONS") setOf(Cat.NOTIF) else emptySet()))
        val audio = getSystemService(AUDIO_SERVICE) as AudioManager
        val ok = when (key) {
            "HOME" -> performGlobalAction(GLOBAL_ACTION_HOME)
            "BACK" -> performGlobalAction(GLOBAL_ACTION_BACK)
            "APP_SWITCH" -> performGlobalAction(GLOBAL_ACTION_RECENTS)
            "NOTIFICATIONS" -> performGlobalAction(GLOBAL_ACTION_NOTIFICATIONS)
            "QUICK_SETTINGS" -> performGlobalAction(GLOBAL_ACTION_QUICK_SETTINGS)
            "LOCK" -> performGlobalAction(GLOBAL_ACTION_LOCK_SCREEN)
            "POWER" -> performGlobalAction(GLOBAL_ACTION_POWER_DIALOG)
            "ENTER" -> rootInActiveWindow?.findFocus(AccessibilityNodeInfo.FOCUS_INPUT)
                ?.performAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER.id) ?: false
            "VOLUME_UP" -> { audio.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_RAISE, AudioManager.FLAG_SHOW_UI); true }
            "VOLUME_DOWN" -> { audio.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_LOWER, AudioManager.FLAG_SHOW_UI); true }
            else -> throw Exception("key $key is not supported by the app. Supported: HOME BACK APP_SWITCH NOTIFICATIONS QUICK_SETTINGS LOCK POWER ENTER VOLUME_UP VOLUME_DOWN")
        }
        if (!ok) throw Exception("the phone did not accept $key")
        return "ok"
    }

    fun open(pkg: String): String {
        if (pkg.isEmpty() || !pkg.all { it.isLetterOrDigit() || it == '_' || it == '.' }) throw Exception("package must look like com.android.chrome")
        check(Kind.ACT, pkg, "Opening ${appName(pkg)}")
        val intent = packageManager.getLaunchIntentForPackage(pkg) ?: throw Exception("$pkg is not installed or cannot be opened")
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        startActivity(intent)
        return "ok"
    }
}
