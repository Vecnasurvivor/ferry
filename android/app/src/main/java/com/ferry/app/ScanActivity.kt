package com.ferry.app

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.view.Gravity
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import com.journeyapps.barcodescanner.BarcodeCallback
import com.journeyapps.barcodescanner.BarcodeResult
import com.google.zxing.BarcodeFormat
import com.journeyapps.barcodescanner.DecoratedBarcodeView
import com.journeyapps.barcodescanner.DefaultDecoderFactory

/** Scan the QR code shown on the computer. The camera is used only to read this code. */
class ScanActivity : Activity() {

    private lateinit var scanner: DecoratedBarcodeView
    private lateinit var info: TextView
    private var busy = false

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
            Session.State.FAILED -> {
                // Keep the camera off and stay here: the computer is looking for this phone and will connect to it.
                info.text = Session.message
            }
            Session.State.IDLE -> {
                info.text = Session.message.ifEmpty { "On your computer, open Ferry and choose Pair a phone." }
                busy = false
                scanner.resume()
            }
            else -> {}
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        scanner = DecoratedBarcodeView(this)
        scanner.setStatusText("")
        // Only QR codes, tried both ways round: faster and fewer misses on cheap cameras.
        scanner.barcodeView.decoderFactory = DefaultDecoderFactory(listOf(BarcodeFormat.QR_CODE), null, null, 2)
        info = Ui.text(this, "On your computer, open Ferry and choose Pair a phone.", 15f, Ui.INK2)

        val top = Ui.card(this).apply {
            addView(Ui.text(this@ScanActivity, "Scan the QR code", 22f, Ui.INK, bold = true))
            addView(info)
        }
        val bottom = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(Ui.dp(20), 0, Ui.dp(20), Ui.dp(28))
            addView(Ui.text(this@ScanActivity, "The camera is used only to read this code.", 13f, 0xFFFFFFFF.toInt()).apply { gravity = Gravity.CENTER })
            addView(Ui.button(this@ScanActivity, "Enter a code instead", Ui.Kind.SECONDARY) {
                startActivity(Intent(this@ScanActivity, CodeActivity::class.java))
                finish()
            }.apply { background = Ui.shape(0xFFFFFFFF.toInt(), 14) })
        }
        val root = FrameLayout(this)
        root.addView(scanner, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        root.addView(top, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP).apply { setMargins(Ui.dp(16), Ui.dp(40), Ui.dp(16), 0) })
        root.addView(bottom, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM))
        setContentView(root)

        scanner.decodeContinuous(object : BarcodeCallback {
            override fun barcodeResult(result: BarcodeResult) {
                if (busy) return
                val invite = Invite.parse(result.text ?: "")
                if (invite == null) {
                    info.text = "That is not a Ferry code. Open Ferry on your computer and choose Pair a phone."
                    return
                }
                busy = true
                scanner.pause()
                info.text = "Code matched. Connecting to ${invite.name}…"
                Session.connect(this@ScanActivity, invite)
            }
        })
    }

    override fun onResume() {
        super.onResume()
        Session.listen(onState)
        if (checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
            if (!busy) scanner.resume()
        } else {
            requestPermissions(arrayOf(Manifest.permission.CAMERA), 1)
        }
    }

    override fun onPause() {
        super.onPause()
        Session.unlisten(onState)
        scanner.pause()
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (grantResults.firstOrNull() != PackageManager.PERMISSION_GRANTED) {
            info.text = "Ferry needs the camera to read the code. You can also enter a code instead."
        } else if (!busy) {
            scanner.resume()
        }
    }
}
