package com.ferry.app

import android.Manifest
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.CallLog
import android.provider.ContactsContract
import android.provider.Telephony
import android.telecom.TelecomManager
import android.telephony.PhoneNumberUtils
import android.telephony.SmsManager
import android.telephony.TelephonyManager
import org.json.JSONArray
import org.json.JSONObject

/** Text messages and calls from the computer. The call's sound stays on the phone. */
object Talk {
    val PERMISSIONS = arrayOf(
        Manifest.permission.READ_SMS, Manifest.permission.SEND_SMS, Manifest.permission.READ_CALL_LOG,
        Manifest.permission.CALL_PHONE, Manifest.permission.ANSWER_PHONE_CALLS, Manifest.permission.READ_PHONE_STATE,
        Manifest.permission.READ_CONTACTS, Manifest.permission.BLUETOOTH_CONNECT,
    )

    fun allowed(ctx: Context) = PERMISSIONS.all { ctx.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }

    private fun need(ctx: Context, vararg perms: String) {
        if (perms.any { ctx.checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }) {
            throw Exception("Messages and calls are not allowed yet. Open Ferry on the phone and tap Allow messages and calls.")
        }
    }

    /** The contact's name for a number, or "" (and "" without the contacts permission). */
    private fun name(ctx: Context, number: String, seen: HashMap<String, String>): String = seen.getOrPut(number) {
        if (number.isBlank() || ctx.checkSelfPermission(Manifest.permission.READ_CONTACTS) != PackageManager.PERMISSION_GRANTED) return@getOrPut ""
        val uri = Uri.withAppendedPath(ContactsContract.PhoneLookup.CONTENT_FILTER_URI, Uri.encode(number))
        try {
            ctx.contentResolver.query(uri, arrayOf(ContactsContract.PhoneLookup.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null }
        } catch (_: Exception) { null }.orEmpty()
    }

    /** The phone's own clock words for a moment: "14:05", and "Today", "Yesterday", "Monday" or "7 Dec 2026". */
    private fun stamp(ctx: Context, j: JSONObject, at: Long): JSONObject {
        val days = (java.time.LocalDate.now().toEpochDay() - java.time.Instant.ofEpochMilli(at).atZone(java.time.ZoneId.systemDefault()).toLocalDate().toEpochDay())
        val day = when {
            days <= 0L -> "Today"
            days == 1L -> "Yesterday"
            days < 7 -> java.text.SimpleDateFormat("EEEE", java.util.Locale.getDefault()).format(at)
            else -> java.text.SimpleDateFormat("d MMM yyyy", java.util.Locale.getDefault()).format(at)
        }
        return j.put("clock", android.text.format.DateFormat.getTimeFormat(ctx).format(at)).put("day", day)
    }

    /** The newest conversations: who, the last message, when, and how many are unread. */
    fun threads(ctx: Context): JSONObject {
        need(ctx, Manifest.permission.READ_SMS)
        val last = LinkedHashMap<Long, JSONObject>()
        val unread = HashMap<Long, Int>()
        val names = HashMap<String, String>()
        val cols = arrayOf(Telephony.Sms.THREAD_ID, Telephony.Sms.ADDRESS, Telephony.Sms.BODY, Telephony.Sms.DATE, Telephony.Sms.TYPE, Telephony.Sms.READ)
        ctx.contentResolver.query(Telephony.Sms.CONTENT_URI, cols, null, null, "${Telephony.Sms.DATE} DESC")?.use { c ->
            var rows = 0
            while (c.moveToNext() && rows++ < 4000) { // ponytail: scans the newest 4000 texts, enough for the list
                val t = c.getLong(0)
                if (c.getInt(5) == 0 && c.getInt(4) == Telephony.Sms.MESSAGE_TYPE_INBOX) unread[t] = (unread[t] ?: 0) + 1
                if (t in last || last.size == 60) continue
                val address = c.getString(1).orEmpty()
                last[t] = stamp(ctx, JSONObject(), c.getLong(3)).put("thread", t).put("address", address).put("name", name(ctx, address, names))
                    .put("text", c.getString(2).orEmpty()).put("at", c.getLong(3)).put("mine", c.getInt(4) != Telephony.Sms.MESSAGE_TYPE_INBOX)
            }
        }
        val items = JSONArray()
        last.forEach { (t, j) -> items.put(j.put("unread", unread[t] ?: 0)) }
        return JSONObject().put("items", items)
    }

    /** One conversation, newest first: by its thread number, or by a phone number (for agents, who know numbers). */
    fun thread(ctx: Context, thread: Long, address: String): JSONObject {
        need(ctx, Manifest.permission.READ_SMS)
        val items = JSONArray()
        val cols = arrayOf(Telephony.Sms.BODY, Telephony.Sms.DATE, Telephony.Sms.TYPE, Telephony.Sms.ADDRESS)
        val where = if (thread > 0) "${Telephony.Sms.THREAD_ID} = ?" else null
        if (where == null && address.isBlank()) throw Exception("Say whose messages: a number.")
        ctx.contentResolver.query(Telephony.Sms.CONTENT_URI, cols, where, if (where == null) null else arrayOf(thread.toString()), "${Telephony.Sms.DATE} DESC")?.use { c ->
            var rows = 0
            while (c.moveToNext() && items.length() < 80 && rows++ < 20_000) {
                if (where == null && !PhoneNumberUtils.compare(c.getString(3).orEmpty(), address)) continue
                val type = c.getInt(2)
                val state = when (type) { Telephony.Sms.MESSAGE_TYPE_FAILED -> "failed"; Telephony.Sms.MESSAGE_TYPE_OUTBOX, Telephony.Sms.MESSAGE_TYPE_QUEUED -> "sending"; else -> "" }
                items.put(stamp(ctx, JSONObject(), c.getLong(1)).put("text", c.getString(0).orEmpty()).put("at", c.getLong(1)).put("mine", type != Telephony.Sms.MESSAGE_TYPE_INBOX).put("state", state))
            }
        }
        return JSONObject().put("items", items)
    }

    /** A number to text or call: digits and + only for agents; you may also use * and # (codes such as *#06#). */
    fun number(raw: String, human: Boolean): String {
        val n = raw.filter { !it.isWhitespace() && it !in "-()." }
        val ok = n.isNotEmpty() && n.length <= 20 && n.withIndex().all { (i, ch) -> ch.isDigit() || (ch == '+' && i == 0) || (human && ch in "*#") }
        if (!ok) throw Exception(if (human) "That is not a phone number." else "Agents may only use plain phone numbers (digits and a leading +), never codes with * or #.")
        return n
    }

    /** Sends a text from the phone's default SIM and waits (up to 20 s) for the network's answer. Android then files it under Sent. */
    fun send(ctx: Context, to: String, text: String, human: Boolean): String {
        need(ctx, Manifest.permission.SEND_SMS)
        if (text.isBlank()) throw Exception("The message is empty.")
        val n = number(to, human)
        @Suppress("DEPRECATION")
        val sms = if (android.os.Build.VERSION.SDK_INT >= 31) ctx.getSystemService(SmsManager::class.java) else SmsManager.getDefault()
        val parts = sms.divideMessage(text)
        val app = ctx.applicationContext
        val action = "com.ferry.app.SENT." + System.nanoTime()
        val done = java.util.concurrent.CountDownLatch(parts.size)
        var failed = 0
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) {
                if (resultCode != android.app.Activity.RESULT_OK) failed = resultCode
                done.countDown()
            }
        }
        val flags = if (android.os.Build.VERSION.SDK_INT >= 33) Context.RECEIVER_NOT_EXPORTED else 0
        @Suppress("UnspecifiedRegisterReceiverFlag")
        if (android.os.Build.VERSION.SDK_INT >= 33) app.registerReceiver(receiver, IntentFilter(action), flags) else app.registerReceiver(receiver, IntentFilter(action))
        try {
            val sent = ArrayList(parts.indices.map {
                android.app.PendingIntent.getBroadcast(app, it, Intent(action).setPackage(app.packageName), android.app.PendingIntent.FLAG_IMMUTABLE or android.app.PendingIntent.FLAG_ONE_SHOT)
            })
            sms.sendMultipartTextMessage(n, null, parts, sent, null)
            if (!done.await(20, java.util.concurrent.TimeUnit.SECONDS)) return "handed to the phone for $n; no answer from the network yet (it may still go)"
            if (failed != 0) throw Exception("The text to $n was not sent (no signal, no credit or no SIM?). Error $failed.")
            return "sent to $n"
        } finally {
            app.unregisterReceiver(receiver)
        }
    }

    /** The newest calls: number, name, in, out or missed, when, and how long. */
    fun calls(ctx: Context): JSONObject {
        need(ctx, Manifest.permission.READ_CALL_LOG)
        val items = JSONArray()
        val names = HashMap<String, String>()
        val cols = arrayOf(CallLog.Calls.NUMBER, CallLog.Calls.CACHED_NAME, CallLog.Calls.TYPE, CallLog.Calls.DATE, CallLog.Calls.DURATION)
        ctx.contentResolver.query(CallLog.Calls.CONTENT_URI, cols, null, null, "${CallLog.Calls.DATE} DESC")?.use { c ->
            while (c.moveToNext() && items.length() < 80) {
                val number = c.getString(0).orEmpty()
                val kind = when (c.getInt(2)) {
                    CallLog.Calls.INCOMING_TYPE -> "in"
                    CallLog.Calls.OUTGOING_TYPE -> "out"
                    CallLog.Calls.MISSED_TYPE -> "missed"
                    CallLog.Calls.REJECTED_TYPE -> "declined"
                    CallLog.Calls.BLOCKED_TYPE -> "blocked"
                    else -> "other"
                }
                items.put(stamp(ctx, JSONObject(), c.getLong(3)).put("number", number).put("name", c.getString(1)?.ifEmpty { null } ?: name(ctx, number, names))
                    .put("kind", kind).put("at", c.getLong(3)).put("secs", c.getLong(4)))
            }
        }
        return JSONObject().put("items", items)
    }

    private fun telecom(ctx: Context) = ctx.getSystemService(TelecomManager::class.java)

    fun dial(ctx: Context, to: String, human: Boolean): String {
        need(ctx, Manifest.permission.CALL_PHONE)
        val n = number(to, human)
        telecom(ctx).placeCall(Uri.fromParts("tel", n, null), android.os.Bundle())
        return "calling $n (talk on the phone)"
    }

    @Suppress("DEPRECATION")
    fun answer(ctx: Context): String {
        need(ctx, Manifest.permission.ANSWER_PHONE_CALLS)
        telecom(ctx).acceptRingingCall()
        return "answered (talk on the phone)"
    }

    @Suppress("DEPRECATION")
    fun hangUp(ctx: Context): String {
        need(ctx, Manifest.permission.ANSWER_PHONE_CALLS)
        if (!telecom(ctx).endCall()) throw Exception("There is no call to end.")
        return "ended"
    }

    /**
     * Call sound on the computer goes over Bluetooth, as with a car kit. Switches Bluetooth on (Android 12 and older allow
     * that without a tap), and says the phone's Bluetooth name and whether it is paired with `computer` (its address).
     * With `pair`, starts the one-time pairing: both screens then ask you to confirm the same code.
     */
    @Suppress("DEPRECATION", "MissingPermission")
    fun bluetooth(ctx: Context, computer: String, pair: Boolean): JSONObject {
        need(ctx, Manifest.permission.BLUETOOTH_CONNECT)
        val bt = ctx.getSystemService(android.bluetooth.BluetoothManager::class.java)?.adapter ?: throw Exception("This phone has no Bluetooth.")
        if (!bt.isEnabled) {
            if (!bt.enable()) throw Exception("Android did not let Ferry switch Bluetooth on. Switch it on on the phone.")
            repeat(30) { if (!bt.isEnabled) Thread.sleep(100) }
        }
        val mac = computer.uppercase()
        val paired = bt.bondedDevices.any { it.address.equals(mac, ignoreCase = true) }
        if (pair && !paired) bt.getRemoteDevice(mac).createBond()
        return JSONObject().put("on", bt.isEnabled).put("name", bt.name.orEmpty()).put("paired", paired)
    }

    private var watching = false
    /** The latest call state, sent again to a computer that connects during a call. */
    @Volatile private var lastEvent: JSONObject? = null

    fun resend() { lastEvent?.let { e -> Thread { Session.sendEvent(e) }.start() } }

    /** Tells the computer when a call rings, is answered, or ends, so it can show Answer and Decline. */
    fun watchCalls(ctx: Context) {
        if (watching) return
        watching = true
        val app = ctx.applicationContext
        val names = HashMap<String, String>()
        var number = ""
        app.registerReceiver(object : BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) {
                // Android sends each change twice, once with the number (with the call-log permission) and once without.
                @Suppress("DEPRECATION")
                i.getStringExtra(TelephonyManager.EXTRA_INCOMING_NUMBER)?.let { number = it }
                val state = when (i.getStringExtra(TelephonyManager.EXTRA_STATE)) {
                    TelephonyManager.EXTRA_STATE_RINGING -> "ringing"
                    TelephonyManager.EXTRA_STATE_OFFHOOK -> "on"
                    else -> "idle"
                }
                val event = JSONObject().put("e", "call").put("state", state).put("number", number).put("name", name(app, number, names))
                lastEvent = if (state == "idle") null else event
                if (state == "idle") number = ""
                Thread { Session.sendEvent(event) }.start() // no network on the main thread
            }
        }, IntentFilter(TelephonyManager.ACTION_PHONE_STATE_CHANGED))
    }
}
