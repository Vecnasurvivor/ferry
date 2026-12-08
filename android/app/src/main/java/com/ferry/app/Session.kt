package com.ferry.app

import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Handler
import android.util.Log
import android.os.Looper
import org.json.JSONObject
import java.net.ServerSocket
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.Executors
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

/**
 * The phone's connection to one computer. It dials out (after a QR scan, or by itself later with the saved secret),
 * asks its owner to Allow, then carries video up and commands down, all over the encrypted [Link].
 * The Accessibility service ([FerryService]) does the actual tapping, and still has the last word through [Guard].
 */
object Session {
    enum class State { IDLE, CONNECTING, ASKING, CONNECTED, FAILED }

    @Volatile var state = State.IDLE
        private set
    @Volatile var computer = ""
        private set
    @Volatile var message = ""
        private set
    @Volatile var link: Link? = null
        private set
    /** The computer's address, shown on the Allow screen. */
    @Volatile var peer = ""
        private set

    /** True while the computer is connected through Ferry anywhere (the tunnel hands the link over on 127.0.0.1). */
    val viaInternet: Boolean get() = peer == "127.0.0.1"

    private val main = Handler(Looper.getMainLooper())
    private val listeners = CopyOnWriteArrayList<() -> Unit>()
    private val answers = LinkedBlockingQueue<Boolean>()
    private val commands = Executors.newSingleThreadExecutor() // gestures take time, so do them one after another
    /** Agents get their own line: an approval can take 30 seconds, and your own taps from the computer must not wait for it. */
    private val agentCommands = Executors.newSingleThreadExecutor()
    /** Agent name ("" for all) to command number: that agent's commands numbered below it were stopped at the computer. */
    private val cancelled = ConcurrentHashMap<String, Long>()
    @Volatile private var generation = 0
    @Volatile private var server: ServerSocket? = null
    /** Held by the one thread that is looking for a computer, so an older thread cannot clear a newer one's claim. */
    private val reconnecting = AtomicReference<Any?>(null)

    /** Called on the main thread whenever the state changes. */
    fun listen(f: () -> Unit) { listeners.add(f) }
    fun unlisten(f: () -> Unit) { listeners.remove(f) }

    private fun set(s: State, computer: String = this.computer, message: String = "") {
        this.state = s
        this.computer = computer
        this.message = message
        main.post { listeners.forEach { it() } }
    }

    /** The person tapped Allow (true) or Don't allow (false). */
    fun answer(allow: Boolean) { answers.offer(allow) }

    // ---- Starting a connection ----

    fun connect(ctx: Context, invite: Invite) {
        val app = ctx.applicationContext
        val gen = restart("Connecting to ${invite.name}…", invite.name)
        // If this phone cannot reach the computer (a firewall there often drops it), the computer finds this phone on the
        // network and connects the other way, proving it with the QR code's secret. So listen for that while we try.
        codeKey = Pair(invite.id, invite.secret)
        startListener(app)
        main.postDelayed({ if (codeKey?.first?.contentEquals(invite.id) == true) codeKey = null }, 5 * 60 * 1000L)
        Thread {
            try {
                val link = dialAny(invite.addrs, invite.id, invite.secret) ?: throw Exception("Could not reach ${invite.name} directly. Keep this screen open: the computer will look for this phone on the Wi-Fi.")
                run(app, gen, link, invite.name, invite.addrs)
            } catch (e: Exception) {
                Log.w("Ferry", "connect failed", e)
                if (gen == generation) set(State.FAILED, message = e.message ?: "Could not connect.")
            }
        }.start()
    }

    // ---- Being found: the phone listens on one port, for the typed code and for computers it is already paired with ----

    @Volatile private var codeKey: Pair<ByteArray, ByteArray>? = null
    @Volatile private var listening = false

    /** Starts listening for computers (safe to call again). A paired computer can then reach this phone by itself, even past its own firewall. */
    @Synchronized
    fun startListener(ctx: Context) {
        if (listening) return
        listening = true
        val app = ctx.applicationContext
        Thread {
            try {
                ServerSocket(Wire.PHONE_PORT).use { ss ->
                    Log.d("Ferry", "listening for computers on ${Wire.PHONE_PORT}")
                    server = ss
                    while (true) {
                        val s = ss.accept()
                        Thread { handleIncoming(app, s) }.start()
                    }
                }
            } catch (e: Exception) {
                Log.w("Ferry", "listener stopped", e)
            } finally {
                listening = false
                server = null
            }
        }.start()
    }

    private fun handleIncoming(app: Context, s: java.net.Socket) {
        val link = try {
            Wire.accept(s) { id ->
                val pairing = codeKey
                if (pairing != null) {
                    // A new pairing (QR or typed code) is in progress: it comes first. A computer we already know must wait,
                    // or two connections would race and the pairing would be left hanging.
                    if (pairing.first.contentEquals(id)) pairing.second else null
                } else {
                    Store.computers(app).firstOrNull { Wire.unhex(it.id).contentEquals(id) }?.let { Wire.unb64(it.secret) }
                }
            }
        } catch (e: Exception) {
            return // not one of ours
        }
        if (this.link != null) { link.close(); return } // already connected to a computer
        val gen = restart("Connecting…", "")
        run(app, gen, link, "Computer", listOf("${link.peerIp}:${Wire.COMPUTER_PORT}"))
    }

    /** The fallback: this phone shows a code and waits for the computer to dial in. Returns the 16-character code. */
    fun serveCode(ctx: Context): String {
        val code = Wire.newCode()
        codeKey = Wire.fromCode(code)
        val mine = codeKey
        main.postDelayed({ if (codeKey === mine) codeKey = null }, 5 * 60 * 1000L) // a code lasts five minutes
        restart("Waiting for your computer…", "")
        startListener(ctx)
        return code
    }

    /** Dials the saved computers again and again until one answers. Safe to call often. */
    fun autoConnect(ctx: Context) {
        val app = ctx.applicationContext
        val me = Any()
        if (Store.computers(app).isEmpty() || !reconnecting.compareAndSet(null, me)) return
        val gen = generation
        Thread {
            try {
                while (gen == generation && link == null && state != State.ASKING) {
                    for (c in Store.computers(app)) {
                        if (gen != generation) return@Thread
                        val l = dialAny(c.addrs, Wire.unhex(c.id), Wire.unb64(c.secret)) ?: continue
                        reconnecting.compareAndSet(me, null)
                        run(app, gen, l, c.name, c.addrs)
                        return@Thread
                    }
                    Thread.sleep(3000)
                }
            } catch (e: Exception) {
                // the next call tries again
            } finally {
                reconnecting.compareAndSet(me, null)
            }
        }.start()
    }

    /** Stop and disconnect, and stop reconnecting by itself until the next scan or app start. */
    fun disconnect() {
        generation++
        try { link?.send(Wire.BYE) } catch (_: Exception) { }
        link?.close()
        link = null
        Transfers.linkLost()
        codeKey = null
        set(State.IDLE)
    }

    private fun restart(message: String, computer: String): Int {
        generation++
        link?.close()
        link = null
        answers.clear()
        set(State.CONNECTING, computer, message)
        return generation
    }

    /** Dials every address at once (a laptop often has several) and returns the first that answers. */
    private fun dialAny(addrs: List<String>, id: ByteArray, secret: ByteArray): Link? {
        // A queue cannot hold null, so each result is a Result: a link or the reason it failed.
        val results = LinkedBlockingQueue<Result<Link>>()
        addrs.forEach { a ->
            Thread {
                Log.d("Ferry", "dialing $a")
                val host = a.substringBeforeLast(':')
                val port = a.substringAfterLast(':', "").toIntOrNull() ?: Wire.COMPUTER_PORT
                val r = runCatching { Wire.dial(host, port, id, secret, 2500) }
                r.exceptionOrNull()?.let { Log.d("Ferry", "dial $a failed: $it") }
                results.put(r)
            }.start()
        }
        var left = addrs.size
        while (left-- > 0) {
            val l = results.take().getOrNull() ?: continue
            Thread { repeat(left) { results.take().getOrNull()?.close() } }.start() // close any slower winners
            return l
        }
        return null
    }

    // ---- The conversation ----

    private fun run(app: Context, gen: Int, link: Link, savedName: String, addrs: List<String>) {
        var name = savedName
        var computerId = Wire.hex(link.keyId) // a known computer's pairing id; a new pairing gets its id below
        try {
            link.send(Wire.HELLO, JSONObject().put("name", Build.MODEL).put("model", "${Build.MANUFACTURER} ${Build.MODEL}").put("iroh", Tunnel.id ?: "").toString().toByteArray())
            val (t, body) = link.recv()
            if (t != Wire.WELCOME) throw Exception("The computer did not say welcome.")
            val welcome = JSONObject(String(body))
            name = welcome.getString("name")
            peer = link.peerIp
            if (!welcome.getBoolean("trusted")) {
                set(State.ASKING, name)
                answers.clear()
                val allowed = answers.poll(120, TimeUnit.SECONDS) ?: false
                if (gen != generation) { link.close(); return }
                if (!allowed) {
                    link.send(Wire.DENY)
                    link.close()
                    set(State.IDLE, message = "You did not allow $name.")
                    return
                }
                link.send(Wire.ALLOW)
                val (t2, b2) = link.recv()
                if (t2 != Wire.PAIRED) throw Exception("The computer did not finish pairing.")
                val p = JSONObject(String(b2))
                computerId = p.getString("id")
                Store.saveComputer(app, Store.Computer(computerId, p.getString("secret"), name, addrs))
                ListenerService.sync(app)
            }
            Tunnel.remember(app, computerId, welcome.optString("iroh")) // the computer's key for Ferry anywhere, learned over this trusted link
            if (gen != generation) { link.close(); return }
            cancelled.clear() // command numbers start again with each computer session
            StillView.stop() // a new connection starts unwatched
            CaptureActivity.stop(app)
            this.link = link
            codeKey = null // the QR code or typed code has done its job
            set(State.CONNECTED, name)
            Agents.init(app)
            Transfers.init(app)
            Agents.pushRules()
            sendProtected()
            ScreenShareService.resume()
            Mirror.reset()
            Talk.resend()
            Notes.sendAll()
            listenToComputer(app, gen, link)
        } catch (e: Exception) {
            Log.w("Ferry", "session ended", e)
            link.close()
            if (gen == generation && state != State.IDLE) set(State.FAILED, name, "Lost the computer.")
        }
        // The link is over. If it was not on purpose, go and find the computer again.
        if (this.link === link) { this.link = null; Transfers.linkLost(); CaptureActivity.stop(app) } // nobody watching: stop recording
        if (gen == generation && state != State.IDLE) {
            set(State.CONNECTING, name, "Lost $name. Reconnecting…")
            autoConnect(app)
        }
    }

    private fun listenToComputer(app: Context, gen: Int, link: Link) {
        while (gen == generation) {
            val (t, body) = link.recv()
            when (t) {
                Wire.PING -> {
                    // Only a computer that pings gets a deadline, so an older Ferry on the computer keeps working.
                    link.deadAfter(30_000)
                    link.send(Wire.PONG, body)
                    Mirror.battery(app)
                }
                Wire.CMD -> {
                    val j = JSONObject(String(body))
                    val human = j.optString("who") == "you"
                    // A cancel is handled at once, not queued: it is about the commands ahead of it in the queue.
                    if (human && j.optString("op") == "cancel") cancelled[j.optString("agent")] = j.optLong("id")
                    // Photos, texts and calls take a moment: on their own thread, so your taps do not queue behind them.
                    else if (human && j.optString("op").let { it.startsWith("photo") || it.startsWith("sms_") || it.startsWith("call") || it == "bluetooth" }) Thread { runCommand(link, j, app) }.start()
                    else (if (human) commands else agentCommands).execute { runCommand(link, j, app) }
                }
                Wire.ANSWER -> JSONObject(String(body)).let { Agents.resolve(it.optLong("id"), it.optBoolean("allow")) } // you answered on the computer
                Wire.FILE -> Transfers.onFile(JSONObject(String(body)))
                Wire.FILE_DATA -> Transfers.onData(body)
                Wire.CLIP -> Transfers.onClip(JSONObject(String(body)))
                Wire.BYE -> return
            }
        }
    }

    /** One command from the computer, such as {"id":7,"op":"tap","x":100,"y":200,"who":"you"}. Without "who":"you" it is an agent's. */
    /** Smooth video if Ferry may start it without asking you; pictures otherwise, or if the video does not come up. */
    private fun openView(svc: FerryService) {
        if (ScreenShareService.running) return
        if (!CaptureActivity.allowed(svc)) return StillView.start(svc)
        try {
            CaptureActivity.start(svc)
        } catch (e: Exception) {
            Log.w("Ferry", "could not start smooth video", e)
        }
        android.os.Handler(svc.mainLooper).postDelayed({ if (!ScreenShareService.running) StillView.start(svc) }, 2500)
    }

    private fun runCommand(link: Link, j: JSONObject, app: Context) {
        val reply = JSONObject().put("id", j.optLong("id"))
        val human = j.optString("who") == "you" // someone sitting at the computer is you; agents meet every guard and rule
        if (human) StillView.usedAt = android.os.SystemClock.elapsedRealtime()
        if (human && j.optString("op") in setOf("down", "tap", "swipe", "drag", "type", "edit", "key")) {
            Repeat.touchedAt = android.os.SystemClock.elapsedRealtime()
            Repeat.halt("you used the phone from the computer")
        }
        val agent = j.optString("agent").ifEmpty { "An agent" }
        if (!human) { // only an agent's command may touch these, or your own live touches would wipe its activity line
            Agents.lastWhat = ""
            Agents.lastApproved = false
        }
        if (!human && link !== this.link) return // queued on a connection that is gone: nobody is waiting for it
        try {
            val stoppedBefore = maxOf(cancelled[j.optString("agent")] ?: 0L, cancelled[""] ?: 0L)
            if (!human && j.optLong("id") < stoppedBefore) throw Refused("Stopped by the user in Ferry before it ran.")
            val svc = FerryService.instance ?: throw Exception("Ferry is not turned on in Accessibility settings.")
            FerryService.human.set(human)
            FerryService.agent.set(agent)
            // While a protected app is in front your own remote input stops too. Leaving it, and letting a finger go, still work.
            if (human && FerryService.protectedApp != null) {
                val op = j.getString("op")
                val leaving = op == "key" && j.optString("key") in setOf("HOME", "BACK", "APP_SWITCH", "VOLUME_UP", "VOLUME_DOWN", "LOCK", "POWER", "WAKE")
                if (!leaving && op !in setOf("up", "set", "foreground", "watch", "photos", "photo", "photo_delete", "photo_albums", "note_reply", "note_dismiss", "sms_threads", "sms_thread", "sms_send", "calls", "call_dial", "call_answer", "call_end", "bluetooth")) throw Refused("protected_application_active: use the phone itself, or press Home.")
            }
            val result = when (val op = j.getString("op")) {
                "down" -> { svc.touchDown(j.getInt("x"), j.getInt("y")); return } // live touch: no reply, it would only add traffic
                "move" -> { svc.touchMove(j.getInt("x"), j.getInt("y")); return }
                "up" -> { svc.touchUp(j.getInt("x"), j.getInt("y")); return }
                "tap" -> svc.tap(j.getInt("x"), j.getInt("y"))
                "repeat" -> {
                    val mine = j.optLong("id")
                    val who = j.optString("agent")
                    svc.repeatTap(j.getInt("x"), j.getInt("y"), j.optLong("min_gap_ms", 50), j.optLong("max_gap_ms", 60), j.optLong("max_ms", 30_000)) {
                        when {
                            link !== this.link -> "the link to the computer was lost"
                            maxOf(cancelled[who] ?: 0L, cancelled[""] ?: 0L) > mine -> "the agent was stopped, paused or taken over on the computer"
                            else -> null
                        }
                    }
                }
                "repeat_stop" -> Repeat.finish()
                "idle" -> Repeat.status()
                "swipe" -> svc.swipe(j.getInt("x1"), j.getInt("y1"), j.getInt("x2"), j.getInt("y2"), j.optLong("ms", 300))
                "drag" -> svc.drag(j.getInt("x1"), j.getInt("y1"), j.getInt("x2"), j.getInt("y2"), j.optLong("ms", 500))
                "type" -> svc.type(j.getString("text"))
                "edit" -> svc.edit(j.getString("action"))
                "key" -> svc.key(j.getString("key"))
                "open" -> svc.open(j.getString("package"))
                "ui" -> svc.ui(j.optBoolean("bounds"))
                "wait" -> svc.waitFor(j.optString("text"), j.optLong("timeout_ms", 5000).coerceIn(300, 20_000))
                "screenshot" -> android.util.Base64.encodeToString(svc.screenshot(), android.util.Base64.NO_WRAP)
                "foreground" -> svc.foregroundApp()
                "watch" -> { // you opening the phone's screen from the computer
                    if (!human) throw Refused("Only you can open the screen view.")
                    if (j.optBoolean("on", true)) openView(svc) else {
                        StillView.stop()
                        CaptureActivity.stop(svc)
                    }
                    "ok"
                }
                "photos", "photo", "photo_delete", "photo_albums" -> { // your gallery on your computer
                    if (!human) throw Refused("Only you can use photos this way.")
                    when (op) {
                        "photos" -> Mirror.photos(app, j.optInt("offset"), j.optString("album"))
                        "photo_albums" -> Mirror.albums(app)
                        "photo" -> { Mirror.photo(app, j.getLong("photo")); "ok" } // "id" is the command's own number
                        else -> { Mirror.delete(app, j.getLong("photo")); "ok" }
                    }
                }
                "bluetooth" -> { // call sound through your computer
                    if (!human) throw Refused("Only you can use Bluetooth this way.")
                    Talk.bluetooth(app, j.getString("computer"), j.optBoolean("pair"))
                }
                "sms_threads", "sms_thread", "calls" -> { // your texts and call history
                    if (!human) svc.checkTalk(Cat.TALK, if (op == "calls") "Reading your call history" else "Reading your texts", acts = false)
                    when (op) {
                        "sms_threads" -> Talk.threads(app)
                        "sms_thread" -> Talk.thread(app, j.optLong("thread"), j.optString("address"))
                        else -> Talk.calls(app)
                    }
                }
                "sms_send", "call_dial", "call_answer", "call_end" -> { // texting and calling
                    if (!human) {
                        val to = j.optString("address")
                        val what = when (op) {
                            "sms_send" -> "Texting $to: “${j.optString("text")}”" // all of it: you approve exactly what goes out
                            "call_dial" -> "Calling $to"
                            "call_answer" -> "Answering the call"
                            else -> "Hanging up"
                        }
                        Talk.number(to.ifEmpty { "0" }, human = false) // refuse codes before asking you about them
                        svc.checkTalk(Cat.SEND, what, acts = true)
                    }
                    when (op) {
                        "sms_send" -> Talk.send(app, j.getString("address"), j.getString("text"), human)
                        "call_dial" -> Talk.dial(app, j.getString("address"), human)
                        "call_answer" -> Talk.answer(app)
                        else -> Talk.hangUp(app)
                    }
                }
                "note_reply", "note_dismiss" -> { // you answering a notification from the computer
                    if (!human) throw Refused("Only you can answer notifications.")
                    if (op == "note_reply") Notes.reply(j.getString("key"), j.getString("text")) else Notes.dismiss(j.getString("key"))
                    "ok"
                }
                "set" -> { // you changing a rule from the computer
                    if (!human) throw Refused("Only you can change rules.")
                    Agents.applyFromComputer(svc, j.getString("key"), j.opt("value"))
                    "ok"
                }
                else -> throw Exception("unknown command $op")
            }
            reply.put("ok", true).put("result", result)
            if (!human) Agents.log(agent, Agents.lastWhat, "done", if (Agents.lastApproved) "You approved" else "")
        } catch (e: Exception) {
            reply.put("ok", false).put("error", e.message ?: e.toString())
            if (!human) {
                val msg = e.message ?: ""
                Agents.log(agent, Agents.lastWhat, if (e !is Refused) "failed" else if (msg.startsWith("You denied")) "denied" else "refused", msg)
            }
        }
        try { link.send(Wire.REPLY, reply.toString().toByteArray()) } catch (_: Exception) { }
    }

    /** Tells the computer something that happened on the phone (an approval is needed, the rules changed). */
    fun sendEvent(event: JSONObject) {
        try { link?.send(Wire.EVENT, event.toString().toByteArray()) } catch (_: Exception) { }
    }

    /** Tells the computer whether a protected app is in front. */
    fun sendProtected() {
        val app = FerryService.protectedApp
        sendEvent(JSONObject().put("e", "protected").put("on", app != null).put("app", app ?: ""))
    }

    /** Video goes up on the same link. Called by the screen-sharing service for every encoded frame. */
    fun sendVideo(bytes: ByteArray) {
        if (FerryService.protectedApp != null) return // a protected app is never filmed
        link?.send(Wire.VIDEO, bytes)
    }

    fun sendAudio(bytes: ByteArray) {
        if (FerryService.protectedApp != null) return
        link?.send(Wire.AUDIO, bytes)
    }

    fun sendVideoInfo(vw: Int, vh: Int, sw: Int, sh: Int) {
        link?.send(Wire.VIDEO_INFO, JSONObject().put("vw", vw).put("vh", vh).put("sw", sw).put("sh", sh).toString().toByteArray())
    }
}
