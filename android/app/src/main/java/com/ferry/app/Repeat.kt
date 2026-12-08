package com.ferry.app

import android.app.KeyguardManager
import android.os.PowerManager
import android.os.SystemClock
import kotlin.random.Random

/**
 * Taps one spot again and again, fast, on the phone itself (a computer over Wi-Fi cannot keep up). One run at a time,
 * always with an end time. It stops when you press Stop, or a protected or different app or the screen goes off, or the
 * computer drops; Pause makes it wait.
 */
object Repeat {
    private class Run(val agent: String) {
        @Volatile var stop = ""
        @Volatile var taps = 0
        @Volatile var running = true
        @Volatile var leftMs = 0L
    }

    @Volatile private var run: Run? = null

    /** When you last touched the phone, with a finger or from the computer (elapsedRealtime). Agents' gestures never count. */
    @Volatile var touchedAt = SystemClock.elapsedRealtime()

    /** When that touch was on the pill (same clock): those are for Pause and Stop, not a reason to end the run. */
    @Volatile var pillAt = 0L

    /** Mean colour difference under 20 of 255. ponytail: one fixed threshold; tune it if a pulsing button reads as changed. */
    private fun alike(a: IntArray, b: IntArray): Boolean =
        a.indices.sumOf { i -> listOf(0, 8, 16).sumOf { kotlin.math.abs((a[i] shr it and 255) - (b[i] shr it and 255)) } } < 20 * 3 * a.size

    /** For phone_idle. Only reads: unlike finish() it never ends a run. */
    fun status(): String {
        val r = run
        val end = when {
            r == null -> ""
            r.running -> "; taps: ${r.taps}; left_ms: ${r.leftMs}"
            else -> "; stopped: ${r.stop}; taps: ${r.taps}; left_ms: ${r.leftMs}"
        }
        return "idle_ms: ${SystemClock.elapsedRealtime() - touchedAt}; repeating: ${if (r?.running == true) "yes" else "no"}${if (Agents.held) "; paused: yes" else ""}$end"
    }

    /** Stops whatever is running, saying why. */
    fun halt(why: String) {
        run?.takeIf { it.running }?.stop = why
    }

    /** The result of the latest run, waiting a moment for it to end. */
    fun finish(): String {
        val r = run ?: return "nothing was repeating"
        if (r.running && r.stop.isEmpty()) r.stop = "stopped by the agent"
        val until = SystemClock.uptimeMillis() + 1000
        while (r.running && SystemClock.uptimeMillis() < until) Thread.sleep(10)
        return "stopped: ${r.stop}; ${r.taps} taps; ${r.leftMs} ms of the run were left"
    }

    /**
     * `gone` says why the computer side wants it over (link lost, agent stopped), or null. The guards for tapping have
     * already passed when this is called.
     */
    @Synchronized
    fun start(svc: FerryService, agent: String, x: Int, y: Int, minGap: Long, maxGap: Long, maxMs: Long, gone: () -> String?): String {
        if (run?.running == true) throw Exception("something is already repeating; call phone_repeat_stop first")
        val low = minGap.coerceIn(30, 5000)
        val high = maxGap.coerceIn(low, 5000)
        val length = maxMs.coerceIn(100, 600_000)
        val app = svc.frontPackage()
        if (app.isEmpty()) throw Exception("Ferry cannot tell which app is in front, so it will not repeat taps")
        val r = Run(agent)
        run = r
        val power = svc.getSystemService(PowerManager::class.java)
        val keyguard = svc.getSystemService(KeyguardManager::class.java)
        Thread {
            var end = SystemClock.uptimeMillis() + length
            var waited = 0L
            var check = false // set by any wait: look at the screen again before the next tap
            val before = svc.patch(x, y) // what you were tapping on
            var shown = 0L
            var cancelled = 0
            try {
                while (r.stop.isEmpty()) {
                    val now = SystemClock.uptimeMillis()
                    // These end it even while it waits.
                    var why = when {
                        FerryService.instance !== svc -> "Ferry was switched off in Accessibility"
                        Store.prefs(svc).getBoolean("paused", false) -> "Pause all agents is on"
                        Store.prefs(svc).getBoolean("readonly", false) -> "read-only mode is on"
                        else -> gone()
                    }
                    // Paused, or your finger is on the pill: wait, without using up the run's time (an hour at most).
                    // The app in front is only looked at again once it goes on.
                    r.leftMs = (end - now).coerceAtLeast(0)
                    if (why == null && (Agents.held || svc.pillBusy())) {
                        check = true
                        if (waited < 3_600_000) {
                            Thread.sleep(100)
                            val step = SystemClock.uptimeMillis() - now
                            waited += step
                            end += step
                            continue
                        }
                        why = "waited for over an hour (paused)"
                    }
                    if (why == null) why = when {
                        now >= end -> "time is up"
                        !power.isInteractive || keyguard.isKeyguardLocked -> "the screen is off or locked"
                        FerryService.protectedApp != null -> "a protected app is on screen"
                        svc.frontPackage().let { it.isNotEmpty() && it != app } -> "another app came to the front"
                        else -> null
                    }
                    // Same app is not enough after a wait: you may be on another screen of it, with another button here.
                    if (why == null && check) {
                        Thread.sleep(500) // let the pill close
                        val after = svc.patch(x, y)
                        if (before == null || after == null || !alike(before, after)) why = "the screen changed while it waited, so nothing was tapped"
                        check = false
                        if (why == null) continue // look at everything else once more, the picture took a moment
                    }
                    if (why != null) {
                        r.stop = why
                        break
                    }
                    if (now - shown > 1000) { // keeps the pill with its Stop button on screen
                        shown = now
                        Agents.begin(r.agent, "Repeat tapping: ${r.taps} taps")
                    }
                    // A cancelled tap means something else touched the screen, a finger included. You stay in charge with
                    // Pause and Stop on the pill, so a touch does not end the run; only taps that keep failing do.
                    if (!svc.quickTap(x, y)) {
                        Thread.sleep(300)
                        if (++cancelled > 20) {
                            r.stop = "the taps keep being cancelled by something else"
                            break
                        }
                        continue
                    }
                    cancelled = 0
                    r.taps++
                    Thread.sleep(Random.nextLong(low, high + 1))
                }
            } catch (e: Exception) {
                r.stop = e.message ?: "failed"
            }
            r.running = false
            android.util.Log.d("Ferry", "repeat tapping ended: ${r.stop}, ${r.taps} taps")
        }.start()
        return "repeating at $x, $y every $low-$high ms for at most $length ms; call phone_repeat_stop to end it"
    }
}
