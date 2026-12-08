package com.ferry.app

import android.app.Notification
import android.app.NotificationManager
import android.app.RemoteInput
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Bundle
import android.util.Base64
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.util.concurrent.Executors

/**
 * Your phone's notifications on your computer, through Android's own Notification access (you allow it once). It sees
 * every one, also with Do Not Disturb on, including updates to a chat. Protected apps, secret and ongoing ones stay here.
 */
class Notes : NotificationListenerService() {

    companion object {
        @Volatile private var instance: Notes? = null
        private val out = Executors.newSingleThreadExecutor() // in order, and no network on the main thread

        /** A computer just connected: show it what is in the shade now, without popping any of it up. */
        fun sendAll() {
            val me = instance ?: return
            out.execute {
                try { me.activeNotifications.orEmpty().sortedBy { it.postTime }.takeLast(20).forEach { me.forward(it, quiet = true) } } catch (_: Exception) { }
            }
        }

        private fun running() = instance ?: throw Exception("Notification access is off. Open Ferry on the phone and tap Allow notifications.")

        fun reply(key: String, text: String) = running().answer(key, text)

        fun dismiss(key: String) = running().let { it.find(key); it.cancelNotification(key) }

        fun allowed(ctx: Context): Boolean =
            ctx.getSystemService(NotificationManager::class.java).isNotificationListenerAccessGranted(ComponentName(ctx, Notes::class.java))
    }

    override fun onListenerConnected() {
        instance = this
        sendAll()
    }

    override fun onListenerDisconnected() {
        instance = null
    }

    override fun onNotificationPosted(sbn: StatusBarNotification) {
        out.execute { forward(sbn, quiet = false) }
    }

    override fun onNotificationRemoved(sbn: StatusBarNotification) {
        out.execute { send(JSONObject().put("e", "note_gone").put("key", sbn.key)) }
    }

    private fun forward(sbn: StatusBarNotification, quiet: Boolean) {
        val n = sbn.notification
        val pkg = sbn.packageName
        if (pkg == packageName || n.flags and (Notification.FLAG_ONGOING_EVENT or Notification.FLAG_GROUP_SUMMARY) != 0 || n.visibility == Notification.VISIBILITY_SECRET) return
        if (Guard.isSensitive(pkg, Store.allow(this), Store.blocked(this))) return
        val title = n.extras.getCharSequence(Notification.EXTRA_TITLE)?.toString().orEmpty()
        val text = (n.extras.getCharSequence(Notification.EXTRA_BIG_TEXT) ?: n.extras.getCharSequence(Notification.EXTRA_TEXT))?.toString().orEmpty()
        if (title.isEmpty() && text.isEmpty()) return
        val app = try { packageManager.getApplicationLabel(packageManager.getApplicationInfo(pkg, 0)).toString() } catch (e: Exception) { pkg }
        send(JSONObject().put("e", "note").put("key", sbn.key).put("app", app).put("title", title.take(120)).put("text", text.take(2000)).put("quiet", quiet).put("reply", replyAction(n) != null)
            .put("icon", icon(pkg)).put("at", sbn.postTime / 1000))
    }

    /** The notification's own "Reply" button: the one that takes typed text. */
    private fun replyAction(n: Notification): Notification.Action? = n.actions?.firstOrNull { a -> a.remoteInputs?.any { it.allowFreeFormInput } == true }

    private fun find(key: String): StatusBarNotification {
        val sbn = activeNotifications.orEmpty().firstOrNull { it.key == key } ?: throw Exception("That notification is gone from the phone.")
        if (Guard.isSensitive(sbn.packageName, Store.allow(this), Store.blocked(this))) throw Exception("That app is on your protected list.")
        return sbn
    }

    /** Types your words into the notification's reply box, exactly as if you had replied on the phone. */
    private fun answer(key: String, text: String) {
        val action = replyAction(find(key).notification) ?: throw Exception("This one cannot be replied to.")
        val inputs = action.remoteInputs ?: throw Exception("This one cannot be replied to.")
        val typed = Bundle()
        inputs.filter { it.allowFreeFormInput }.forEach { typed.putCharSequence(it.resultKey, text) }
        val fill = Intent()
        RemoteInput.addResultsToIntent(inputs, fill, typed)
        action.actionIntent.send(this, 0, fill)
    }

    private val icons = HashMap<String, String>()

    /** The app's logo, small, as a PNG in base64. Empty if Android will not give it. */
    private fun icon(pkg: String): String = icons.getOrPut(pkg) {
        try {
            val picture = Bitmap.createBitmap(48, 48, Bitmap.Config.ARGB_8888)
            packageManager.getApplicationIcon(pkg).apply { setBounds(0, 0, 48, 48) }.draw(Canvas(picture))
            val out = ByteArrayOutputStream()
            picture.compress(Bitmap.CompressFormat.PNG, 100, out)
            picture.recycle()
            Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP)
        } catch (e: Exception) {
            ""
        }
    }

    private fun send(event: JSONObject) {
        try { Session.sendEvent(event) } catch (_: Exception) { }
    }
}
