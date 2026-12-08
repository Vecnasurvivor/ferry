package com.ferry.app

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.widget.Toast
import org.json.JSONObject

/**
 * "Send to computer": in the menu when you select text, and in every app's share sheet. Text lands on the computer's
 * clipboard, files in Downloads/Ferry there. Any app may open this screen, so nothing goes until you press Send.
 */
class SendActivity : Activity() {
    private var sent: List<Uri> = emptyList()
    private var dialog: AlertDialog? = null

    // The screen stays until the files are through: Android's permission to read them ends when it closes.
    private val onTransfers: () -> Unit = {
        val mine = Transfers.rows.filter { it.source in sent }
        if (mine.size >= sent.size && mine.none { it.state == Transfers.State.ACTIVE || it.state == Transfers.State.ASKING }) {
            val failed = mine.firstOrNull { it.state == Transfers.State.FAILED }
            toast(failed?.why?.ifEmpty { null } ?: "Sent to your computer")
            finish()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Agents.init(this)
        Transfers.init(this)
        val text = (intent.getCharSequenceExtra(Intent.EXTRA_PROCESS_TEXT) ?: intent.getCharSequenceExtra(Intent.EXTRA_TEXT))?.toString().orEmpty()
        // Only content from another app. A file path could point at Ferry's own private files.
        val files = streams().filter { it.scheme == "content" }
        if (Session.link == null) return stop("Ferry is not connected to your computer.")
        if (files.isEmpty() && text.isEmpty()) return stop("There is nothing Ferry can send there.")
        val what = if (files.isEmpty()) "this text:\n\n${text.take(200)}" else "${files.size} file${if (files.size == 1) "" else "s"}"
        dialog = AlertDialog.Builder(this)
            .setTitle("Send to ${Session.computer.ifEmpty { "your computer" }}?")
            .setMessage("Send $what")
            .setPositiveButton("Send") { _, _ -> if (files.isEmpty()) sendText(text) else sendFiles(files) }
            .setNegativeButton("Cancel") { _, _ -> finish() }
            .setOnCancelListener { finish() }
            .show()
    }

    override fun onDestroy() {
        super.onDestroy()
        Transfers.unlisten(onTransfers)
        dialog?.dismiss()
    }

    @Suppress("DEPRECATION")
    private fun streams(): List<Uri> = when (intent.action) {
        Intent.ACTION_SEND -> listOfNotNull(intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM))
        Intent.ACTION_SEND_MULTIPLE -> intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty()
        else -> emptyList()
    }

    private fun sendText(text: String) {
        val link = Session.link ?: return stop("Ferry is not connected to your computer.")
        Thread { try { link.send(Wire.CLIP, JSONObject().put("text", text).toString().toByteArray()) } catch (_: Exception) { } }.start()
        stop("Sent to your computer's clipboard")
    }

    private fun sendFiles(files: List<Uri>) {
        sent = files
        // This screen has to stay for the files to be readable, so it must be seen: an invisible one would eat your touches.
        dialog = AlertDialog.Builder(this)
            .setTitle("Sending to your computer…")
            .setMessage("Keep this open until it is done.")
            .setNegativeButton("Cancel") { _, _ ->
                Transfers.rows.filter { it.source in sent }.forEach { Transfers.cancel(it) }
                finish()
            }
            .setCancelable(false)
            .show()
        Transfers.listen(onTransfers)
        files.forEach { Transfers.send(this, it) }
        onTransfers()
    }

    private fun toast(s: String) = Toast.makeText(applicationContext, s, Toast.LENGTH_SHORT).show()

    private fun stop(why: String) {
        toast(why)
        finish()
    }
}
