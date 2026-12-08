package com.ferry.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.StatFs
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import org.json.JSONObject
import java.io.OutputStream
import java.security.MessageDigest
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/**
 * Clipboard text and files between this phone and the computer, over the encrypted link (frames FILE, FILE_DATA, CLIP).
 * The protocol is written down at the top of `engine/src/transfer.rs`. Ids are odd when this phone starts a transfer.
 * Only a person at the computer (or on this phone) can start any of this: agents have no tool for it.
 */
object Transfers {
    const val CHUNK = 48 * 1024
    const val MAX_FILE = 2L shl 30

    enum class State { ASKING, ACTIVE, DONE, FAILED }

    class Row(val id: Int, val name: String, val size: Long, val toComputer: Boolean) {
        @Volatile var done = 0L
        @Volatile var state = State.ACTIVE
        @Volatile var why = ""
        var source: Uri? = null // a file we send, kept to retry it
        var target: Uri? = null // where a received file is being saved
        var out: OutputStream? = null
        var rx: Receiving? = null
    }

    val rows = CopyOnWriteArrayList<Row>()
    @Volatile var lastFromComputer = ""
    @Volatile var auto = false
    private var lastAuto = ""
    @Volatile var lastFromComputerAt = 0L

    private lateinit var app: Context
    private val main = Handler(Looper.getMainLooper())
    private val listeners = CopyOnWriteArrayList<() -> Unit>()
    private val answers = ConcurrentHashMap<Int, LinkedBlockingQueue<JSONObject>>()
    private var nextId = 1
    private var lastPing = 0L

    fun init(ctx: Context) { app = ctx.applicationContext }
    fun listen(f: () -> Unit) { listeners.add(f) }
    fun unlisten(f: () -> Unit) { listeners.remove(f) }

    /** Tells the screen something changed, at most about three times a second so a fast transfer does not flood it. */
    private fun changed(force: Boolean = false) {
        val t = System.currentTimeMillis()
        if (!force && t - lastPing < 300) return
        lastPing = t
        main.post { listeners.forEach { it() } }
    }

    fun autoAccept(ctx: Context) = Store.prefs(ctx).getBoolean("auto_accept", true)

    // ---- The checking logic, the same as `Receiving` in transfer.rs (no Android needed, so it has a plain unit test) ----

    class Receiving(private val size: Long) {
        private val hash = MessageDigest.getInstance("SHA-256")
        var written = 0L
            private set

        fun push(chunk: ByteArray, off: Int, len: Int, out: OutputStream) {
            if (written + len > size) throw Exception("More data arrived than the file said.")
            out.write(chunk, off, len)
            hash.update(chunk, off, len)
            written += len
        }

        fun check(sha256Hex: String) {
            if (written != size) throw Exception("The file is incomplete.")
            val got = Wire.hex(hash.digest())
            if (!got.equals(sha256Hex, ignoreCase = true)) throw Exception("The file arrived damaged (checksum differs).")
        }
    }

    fun sizeText(n: Long) = when {
        n < 1024 -> "$n B"
        n < 1048576 -> "${n / 1024} KB"
        n < 1073741824 -> "%.1f MB".format(n / 1048576.0)
        else -> "%.1f GB".format(n / 1073741824.0)
    }

    private fun ctl(v: JSONObject) { Session.link?.send(Wire.FILE, v.toString().toByteArray()) }

    // ---- A file from the computer ----

    fun onFile(j: JSONObject) {
        val id = j.optInt("id")
        when (j.optString("t")) {
            "offer" -> {
                val name = j.optString("name", "file").substringAfterLast('/').ifEmpty { "file" }
                val size = j.optLong("size")
                val row = Row(id, name, size, false).apply { state = State.ASKING }
                rows.add(0, row)
                if (size > MAX_FILE) return refuse(row, "Too big: Ferry moves files up to ${sizeText(MAX_FILE)}.")
                if (autoAccept(app)) accept(row) else { notifyAsk(row); changed(true) }
            }
            "end" -> rows.firstOrNull { it.id == id && !it.toComputer }?.let { row ->
                try {
                    row.rx!!.check(j.optString("sha256"))
                    row.out?.close()
                    app.contentResolver.update(row.target!!, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
                    row.state = State.DONE
                    row.done = row.size
                    ctl(JSONObject().put("t", "done").put("id", id).put("ok", true))
                } catch (e: Exception) {
                    discard(row)
                    row.state = State.FAILED
                    row.why = e.message ?: "Could not save the file"
                    ctl(JSONObject().put("t", "done").put("id", id).put("ok", false).put("why", row.why))
                }
                changed(true)
            }
            "cancel" -> rows.firstOrNull { it.id == id && it.state != State.DONE }?.let { discard(it); it.state = State.FAILED; it.why = "Cancelled"; changed(true) }
            else -> answers[id]?.offer(j) // accept / reject / done for a file we send
        }
    }

    /** You tapped Accept or Decline on a file the computer wants to send. */
    fun answer(row: Row, allow: Boolean) {
        Thread {
            if (allow) accept(row) else refuse(row, "You declined it on the phone", failedText = "You declined it")
        }.start()
    }

    private fun refuse(row: Row, why: String, failedText: String = why) {
        row.state = State.FAILED
        row.why = failedText
        try { ctl(JSONObject().put("t", "reject").put("id", row.id).put("why", why)) } catch (_: Exception) { }
        changed(true)
    }

    /** Opens the file in Downloads/Ferry (MediaStore, so no storage permission is needed) and tells the computer to go ahead. */
    private fun accept(row: Row) {
        try {
            val free = StatFs(Environment.getExternalStorageDirectory().path).availableBytes
            if (row.size + 50_000_000 > free) return refuse(row, "Not enough space on this phone")
            val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(row.name.substringAfterLast('.', "").lowercase()) ?: "application/octet-stream"
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, row.name)
                put(MediaStore.MediaColumns.MIME_TYPE, type)
                put(MediaStore.MediaColumns.RELATIVE_PATH, "Download/Ferry")
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
            val uri = app.contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values) ?: throw Exception("The phone would not create the file")
            row.target = uri
            row.out = app.contentResolver.openOutputStream(uri)!!.buffered(CHUNK)
            row.rx = Receiving(row.size)
            row.state = State.ACTIVE
            ctl(JSONObject().put("t", "accept").put("id", row.id))
            changed(true)
        } catch (e: Exception) {
            refuse(row, if (e.message?.contains("ENOSPC") == true) "Not enough space on this phone" else "Could not save the file (${e.message})")
        }
    }

    fun onData(body: ByteArray) {
        if (body.size < 4) return
        val id = ((body[0].toInt() and 0xff) shl 24) or ((body[1].toInt() and 0xff) shl 16) or ((body[2].toInt() and 0xff) shl 8) or (body[3].toInt() and 0xff)
        val row = rows.firstOrNull { it.id == id && !it.toComputer && it.state == State.ACTIVE } ?: return
        try {
            row.rx!!.push(body, 4, body.size - 4, row.out!!)
            row.done = row.rx!!.written
            changed()
        } catch (e: Exception) {
            discard(row)
            row.state = State.FAILED
            row.why = if (e.message?.contains("ENOSPC") == true) "Not enough space on this phone" else e.message ?: "Could not save the file"
            try { ctl(JSONObject().put("t", "done").put("id", id).put("ok", false).put("why", row.why)) } catch (_: Exception) { }
            changed(true)
        }
    }

    private fun discard(row: Row) {
        try { row.out?.close() } catch (_: Exception) { }
        row.target?.let { try { app.contentResolver.delete(it, null, null) } catch (_: Exception) { } }
        row.out = null
    }

    // ---- A file to the computer ----

    /** Sends a file picked with the system file picker. Streams it in chunks, so a big file never sits in memory. */
    fun send(ctx: Context, uri: Uri, retryOf: Row? = null) {
        retryOf?.let { rows.remove(it) }
        var name = "file"
        var size = -1L
        ctx.contentResolver.query(uri, null, null, null, null)?.use { c ->
            if (c.moveToFirst()) {
                c.getColumnIndex(OpenableColumns.DISPLAY_NAME).takeIf { it >= 0 }?.let { name = c.getString(it) ?: name }
                c.getColumnIndex(OpenableColumns.SIZE).takeIf { it >= 0 }?.let { size = c.getLong(it) }
            }
        }
        val row = Row(nextId, name, size.coerceAtLeast(0), true).apply { source = uri }
        nextId += 2
        rows.add(0, row)
        changed(true)
        if (Session.link == null) { row.state = State.FAILED; row.why = "Not connected to your computer"; return changed(true) }
        // Without its size the file cannot be sent: say so now, before the computer starts an empty one.
        if (size < 0) { row.state = State.FAILED; row.why = "Ferry could not read that file"; return changed(true) }
        if (size > MAX_FILE) { row.state = State.FAILED; row.why = "Too big: Ferry moves files up to ${sizeText(MAX_FILE)}."; return changed(true) }
        val inbox = LinkedBlockingQueue<JSONObject>()
        answers[row.id] = inbox
        Thread {
            try {
                ctl(JSONObject().put("t", "offer").put("id", row.id).put("name", name).put("size", row.size))
                val reply = inbox.poll(120, TimeUnit.SECONDS) ?: throw Exception("The computer did not answer")
                if (reply.optString("t") == "reject") throw Exception(reply.optString("why", "The computer said no"))
                val hash = MessageDigest.getInstance("SHA-256")
                var total = 0L
                ctx.contentResolver.openInputStream(uri)!!.use { input ->
                    val buf = ByteArray(4 + CHUNK)
                    for (i in 0..3) buf[i] = (row.id shr (24 - 8 * i)).toByte()
                    while (row.state == State.ACTIVE) {
                        val n = input.read(buf, 4, CHUNK)
                        if (n <= 0) break
                        hash.update(buf, 4, n)
                        total += n
                        if (total > row.size) throw Exception("The file grew while sending")
                        Session.link?.send(Wire.FILE_DATA, buf.copyOf(4 + n)) ?: throw Exception("Lost the computer")
                        row.done = total
                        changed()
                    }
                }
                if (row.state != State.ACTIVE) return@Thread // cancelled
                ctl(JSONObject().put("t", "end").put("id", row.id).put("sha256", Wire.hex(hash.digest())))
                val done = inbox.poll(60, TimeUnit.SECONDS) ?: throw Exception("The computer did not confirm")
                if (!done.optBoolean("ok")) throw Exception(done.optString("why", "The computer could not save it"))
                row.done = row.size
                row.state = State.DONE
            } catch (e: Exception) {
                if (row.state == State.ACTIVE) {
                    row.state = State.FAILED
                    row.why = e.message ?: "Failed"
                    try { ctl(JSONObject().put("t", "cancel").put("id", row.id)) } catch (_: Exception) { } // so the computer does not wait for ever
                }
            } finally {
                answers.remove(row.id)
                changed(true)
            }
        }.start()
    }

    fun cancel(row: Row) {
        if (row.state == State.DONE) return
        val was = row.state
        row.state = State.FAILED
        row.why = "Cancelled"
        if (!row.toComputer) discard(row)
        if (was == State.ACTIVE) try { ctl(JSONObject().put("t", "cancel").put("id", row.id)) } catch (_: Exception) { }
        changed(true)
    }

    fun clearFinished() {
        rows.removeAll { it.state == State.DONE || it.state == State.FAILED }
        changed(true)
    }

    /** The link to the computer ended: whatever was running has failed, and partial files are removed. */
    fun linkLost() {
        rows.filter { it.state == State.ACTIVE || it.state == State.ASKING }.forEach {
            if (!it.toComputer) discard(it)
            it.state = State.FAILED
            it.why = "Lost the computer"
        }
        answers.values.forEach { it.offer(JSONObject().put("t", "reject").put("why", "Lost the computer")) }
        changed(true)
    }

    // ---- Clipboard ----

    private fun clipboard(ctx: Context) = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager

    /**
     * From the computer: {"text","paste"} sets this phone's clipboard (allowed in the background) and, with paste, types it into
     * the field that has the cursor. {"get":true} asks for this phone's clipboard, which Android only lets an app in front read.
     */
    fun onClip(j: JSONObject) {
        if (j.has("auto")) { // the computer's "Send what I copy" switch: while on, this phone's own copies go over too
            auto = j.optBoolean("auto")
            return
        }
        if (j.optBoolean("get")) {
            main.post {
                try {
                    app.startActivity(Intent(app, ClipActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION))
                } catch (_: Exception) { }
                notifyClipRequest()
            }
            return
        }
        val text = j.optString("text")
        if (text.isEmpty()) return
        lastFromComputer = text
        lastFromComputerAt = System.currentTimeMillis()
        main.post { clipboard(app).setPrimaryClip(ClipData.newPlainText("Ferry", text)) }
        if (j.optBoolean("paste") && FerryService.protectedApp == null) {
            // You asked for this from the computer, so it is typed like your own keyboard (the agent guards do not apply).
            try {
                FerryService.human.set(true)
                FerryService.instance?.type(text)
            } catch (_: Exception) { // no text field has the cursor: the text is still on the clipboard
            } finally {
                FerryService.human.set(false)
            }
        }
        changed(true)
    }

    /** Reads the clipboard (only works while Ferry is in front) and sends it. Returns false when there is nothing to send. */
    fun sendClipboard(ctx: Context, auto: Boolean = false): Boolean {
        val text = readClip(ctx)
        if (text.isEmpty() || Session.link == null) return false
        if (auto) lastAuto = text
        Thread { try { Session.link?.send(Wire.CLIP, JSONObject().put("text", text).put("auto", auto).toString().toByteArray()) } catch (_: Exception) { } }.start()
        return true
    }

    private fun readClip(ctx: Context) = clipboard(ctx).primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(ctx)?.toString().orEmpty()

    /**
     * Something was copied on this phone. While the computer's "Send what I copy" is on, it goes over: read it now if Android
     * allows (it usually does not, in the background), else a see-through screen takes focus for a moment to read it.
     */
    fun clipChanged(ctx: Context) {
        init(ctx)
        val skip = !auto || Session.link == null || FerryService.protectedApp != null
        if (skip) return // never from a protected app: it may be a password
        val text = try { readClip(ctx) } catch (_: Exception) { "" }
        if (text.isNotEmpty()) {
            if (text != lastFromComputer && text != lastAuto) sendClipboard(ctx, true)
            return
        }
        try {
            app.startActivity(Intent(app, ClipActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION).putExtra("auto", true))
        } catch (_: Exception) { }
    }

    // ---- Notifications (a question you can answer from anywhere) ----

    private fun nm() = app.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager

    private fun open() = PendingIntent.getActivity(app, 7, Intent(app, MainActivity::class.java).putExtra("share", true).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)

    private fun notifyAsk(row: Row) {
        nm().createNotificationChannel(NotificationChannel("files", "Files from your computer", NotificationManager.IMPORTANCE_HIGH))
        nm().notify(5, Notification.Builder(app, "files").setSmallIcon(R.drawable.ic_file).setContentTitle("Your computer wants to send a file")
            .setContentText("${row.name} · ${sizeText(row.size)}. Open Ferry to accept.").setContentIntent(open()).setAutoCancel(true).build())
    }

    private fun notifyClipRequest() {
        nm().createNotificationChannel(NotificationChannel("files", "Files from your computer", NotificationManager.IMPORTANCE_HIGH))
        nm().notify(6, Notification.Builder(app, "files").setSmallIcon(R.drawable.ic_copy).setContentTitle("Your computer asked for the clipboard")
            .setContentText("Android only lets Ferry read it while Ferry is open. Tap here, then Send clipboard to computer.").setContentIntent(open()).setAutoCancel(true).build())
    }
}
