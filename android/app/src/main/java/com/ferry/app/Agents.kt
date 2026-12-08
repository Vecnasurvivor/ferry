package com.ferry.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import org.json.JSONObject
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong

/** The six kinds of thing an agent can do, each with a rule: Allow, Ask or Block (board: android-permissions). */
enum class Cat(val key: String, val title: String, val askTitle: String, val default: Rule) {
    READ("rule_read", "Read the screen", "Read the screen?", Rule.ALLOW),
    ACT("rule_act", "Tap, swipe and type", "Tap, swipe or type?", Rule.ALLOW),
    NOTIF("rule_notif", "Read notifications", "Read your notifications?", Rule.ASK),
    SEND("rule_send", "Send messages and calls", "Send a message or make a call?", Rule.ASK),
    TALK("rule_talk", "Read texts and call history", "Read your texts or call history?", Rule.ASK),
    FILES("rule_files", "Files and photos", "Use files and photos?", Rule.BLOCK),
}

enum class Rule(val label: String) { ALLOW("Allow"), ASK("Ask"), BLOCK("Block") }

/**
 * Everything about agents on the phone: the rules, the approvals, what is happening right now (for the Live screen and
 * its Stop button) and the activity list. The phone is the authority: these rules are checked here, whatever the computer says.
 */
object Agents {
    private val main = Handler(Looper.getMainLooper())
    private val listeners = CopyOnWriteArrayList<() -> Unit>()
    private lateinit var app: Context

    fun init(ctx: Context) { app = ctx.applicationContext }
    fun listen(f: () -> Unit) { listeners.add(f) }
    fun unlisten(f: () -> Unit) { listeners.remove(f) }
    private fun changed() { main.post { listeners.forEach { it() } } }

    // ---- Rules ----

    fun rule(c: Context, cat: Cat): Rule =
        Rule.values().firstOrNull { it.name == Store.prefs(c).getString(cat.key, cat.default.name) } ?: cat.default

    fun setRule(c: Context, cat: Cat, r: Rule) {
        init(c)
        Store.prefs(c).edit().putString(cat.key, r.name).apply()
        pushRules()
    }

    fun setFlag(c: Context, key: String, on: Boolean) {
        init(c)
        Store.prefs(c).edit().putBoolean(key, on).apply()
        if (key == "paused" && on) denyAll()
        pushRules()
        changed()
    }

    /** A human command from the computer ("set"): the same switches the phone's own screens use. */
    fun applyFromComputer(c: Context, key: String, value: Any?) {
        when {
            key == "paused" || key == "readonly" -> setFlag(c, key, value == true)
            Cat.values().any { it.key == key } -> setRule(c, Cat.values().first { it.key == key }, Rule.values().firstOrNull { it.name == value.toString().uppercase() } ?: return)
        }
    }

    /** Tells the computer what the rules are now, so its Agent tab can show them. */
    fun pushRules() {
        if (!::app.isInitialized) return
        val p = Store.prefs(app)
        val rules = JSONObject().also { r -> Cat.values().forEach { r.put(it.key, rule(app, it).name.lowercase()) } }
        Session.sendEvent(JSONObject().put("e", "rules").put("paused", p.getBoolean("paused", false)).put("readonly", p.getBoolean("readonly", false)).put("rules", rules))
    }

    // ---- What is happening now (the Live screen) ----

    @Volatile var agent = ""
        private set
    @Volatile var what = ""
        private set
    @Volatile private var actingUntil = 0L
    /** The description of the latest action, read by Session to write the activity line. */
    @Volatile var lastWhat = ""
    /** True when you said Allow once to something during the command that is running. */
    @Volatile var lastApproved = false

    val acting: Boolean get() = System.currentTimeMillis() < actingUntil

    @Volatile private var lastActAt = 0L

    /** An agent did something in the last 30 seconds: the pill stays on screen between its steps, then goes away. */
    val recent: Boolean get() = System.currentTimeMillis() - lastActAt < 30_000

    fun begin(who: String, text: String) {
        agent = who
        what = text
        lastWhat = text
        actingUntil = System.currentTimeMillis() + 6000
        lastActAt = System.currentTimeMillis()
        showNotification()
        changed()
        main.postDelayed({ if (!acting) { hideNotification(); changed() } }, 6100)
        main.postDelayed({ if (!recent) changed() }, 30_100) // then the pill goes
    }

    /** Pause on the pill: agents are refused and repeat tapping waits, until Resume. */
    @Volatile var held = false
        private set

    fun hold(on: Boolean) {
        held = on
        if (!on) begin(agent, "Resumed") else changed()
    }

    /** The big red button: everything stops until the person turns agents back on. */
    fun stop(c: Context) {
        actingUntil = 0
        held = false
        Repeat.halt("you pressed Stop on the phone")
        setFlag(c, "paused", true)
        hideNotification()
    }

    // ---- Approvals ----

    class Pending(val id: Long, val agent: String, val title: String, val detail: String) {
        val latch = CountDownLatch(1)
        @Volatile var allow = false
        val deadline = System.currentTimeMillis() + 30_000
    }

    private val ids = AtomicLong(1)
    private val pending = ConcurrentHashMap<Long, Pending>()

    fun waiting(): Pending? = pending.values.minByOrNull { it.id }
    fun pendingById(id: Long): Pending? = pending[id]

    /** Shows the approval on the phone and on the computer, and waits up to 30 seconds. No answer means no. */
    fun ask(who: String, title: String, detail: String): Boolean {
        val p = Pending(ids.getAndIncrement(), who, title, detail)
        pending[p.id] = p
        Session.sendEvent(JSONObject().put("e", "ask").put("id", p.id).put("agent", who).put("title", title).put("detail", detail))
        try {
            app.startActivity(Intent(app, ApproveActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK).putExtra("id", p.id))
        } catch (e: Exception) {
            android.util.Log.w("Ferry", "could not open the approval screen", e)
        }
        showApprovalNotification(p)
        changed()
        p.latch.await(30, TimeUnit.SECONDS)
        pending.remove(p.id)
        cancelApprovalNotification()
        Session.sendEvent(JSONObject().put("e", "ask_done").put("id", p.id).put("allow", p.allow))
        changed()
        if (p.allow) lastApproved = true
        return p.allow
    }

    /** The person answered, on the phone or on the computer. The first answer counts. */
    fun resolve(id: Long, allow: Boolean) {
        val p = pending[id] ?: return
        p.allow = allow
        p.latch.countDown()
    }

    private fun denyAll() { pending.values.forEach { resolve(it.id, false) } }

    // ---- Activity ----

    class Entry(val t: Long, val agent: String, val text: String, val outcome: String, val detail: String)

    private val logLock = Any()

    fun log(who: String, text: String, outcome: String, detail: String = "") {
        if (!::app.isInitialized || text.isEmpty()) return
        synchronized(logLock) {
            val f = File(app.filesDir, "activity.log")
            f.appendText(JSONObject().put("t", System.currentTimeMillis()).put("agent", who).put("text", text).put("outcome", outcome).put("detail", detail).toString() + "\n")
            val lines = f.readLines()
            if (lines.size > 400) f.writeText(lines.takeLast(300).joinToString("\n") + "\n")
        }
        changed()
    }

    fun recent(c: Context, n: Int = 60): List<Entry> = synchronized(logLock) {
        val f = File(c.filesDir, "activity.log")
        if (!f.exists()) return emptyList()
        f.readLines().takeLast(n).reversed().mapNotNull {
            try { JSONObject(it).let { j -> Entry(j.getLong("t"), j.getString("agent"), j.getString("text"), j.getString("outcome"), j.optString("detail")) } } catch (e: Exception) { null }
        }
    }

    // ---- Notifications: the Stop button that is always in reach, without any special permission ----

    private fun nm() = app.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager

    private fun showNotification() {
        nm().createNotificationChannel(NotificationChannel("agent", "An agent is acting", NotificationManager.IMPORTANCE_LOW))
        val stop = PendingIntent.getBroadcast(app, 1, Intent(app, StopReceiver::class.java), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val open = PendingIntent.getActivity(app, 2, Intent(app, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val n = Notification.Builder(app, "agent")
            .setContentTitle("${agent.ifEmpty { "An agent" }} is acting")
            .setContentText(what)
            .setSmallIcon(android.R.drawable.ic_media_pause)
            .setColor(Ui.AGENT)
            .setOngoing(true)
            .setContentIntent(open)
            .addAction(Notification.Action.Builder(null, "Stop", stop).build())
            .build()
        nm().notify(3, n)
    }

    private fun hideNotification() = nm().cancel(3)

    private fun showApprovalNotification(p: Pending) {
        nm().createNotificationChannel(NotificationChannel("approve", "Approvals", NotificationManager.IMPORTANCE_HIGH))
        val open = PendingIntent.getActivity(app, 4, Intent(app, ApproveActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK).putExtra("id", p.id), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val n = Notification.Builder(app, "approve")
            .setContentTitle("${p.agent} asks: ${p.title}")
            .setContentText(p.detail)
            .setSmallIcon(android.R.drawable.ic_dialog_info)
            .setColor(Ui.AGENT)
            .setContentIntent(open)
            .setFullScreenIntent(open, true)
            .setTimeoutAfter(30_000)
            .build()
        nm().notify(4, n)
    }

    private fun cancelApprovalNotification() = nm().cancel(4)
}

/** The Stop button in the notification. */
class StopReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        Agents.init(context)
        Agents.stop(context)
    }
}
