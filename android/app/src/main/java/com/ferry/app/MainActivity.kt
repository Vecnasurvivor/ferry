package com.ferry.app

import android.app.Activity
import android.content.Intent
import android.content.SharedPreferences
import android.graphics.Color
import android.media.projection.MediaProjectionManager
import android.os.Bundle
import android.provider.Settings
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.Switch
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * The app's home, with the board's floating bottom bar: Home, Share, Permissions, Activity (board: android-home,
 * android-share, android-permissions, android-activity). Share is an empty state until Phase 3.
 */
/** Where people get the computer app. */
const val COMPUTER_DOWNLOAD = "github.com/Vecnasurvivor/ferry"

class MainActivity : Activity() {

    private enum class Tab(val label: String, val icon: Int) {
        HOME("Home", R.drawable.ic_home),
        SHARE("Share", R.drawable.ic_share),
        PERMISSIONS("Permissions", R.drawable.ic_shield),
        ACTIVITY("Activity", R.drawable.ic_list),
    }

    private lateinit var body: LinearLayout
    private lateinit var bar: LinearLayout
    private var tab = Tab.HOME

    private val onTransfers: () -> Unit = { if (tab == Tab.SHARE) render() }

    private val onState: () -> Unit = {
        // A computer is asking to pair (it found this phone itself, or a link was opened): ask the person.
        if (Session.state == Session.State.ASKING) startActivity(Intent(this, AllowActivity::class.java)) else render()
    }

    /** Smooth video with sound, if you want it: Android asks every time. Your computer can open the screen without it. */
    private fun shareSmooth() {
        if (checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) != android.content.pm.PackageManager.PERMISSION_GRANTED) {
            requestPermissions(arrayOf(android.Manifest.permission.RECORD_AUDIO), 2)
        } else {
            askForCapture()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val (page, col) = Ui.page(this)
        body = col
        col.setPadding(Ui.dp(18), Ui.dp(46), Ui.dp(18), Ui.dp(120)) // room for the bar
        bar = LinearLayout(this).apply {
            gravity = Gravity.CENTER
            setPadding(Ui.dp(8), Ui.dp(8), Ui.dp(8), Ui.dp(8))
            background = Ui.shape(0xF5FFFFFF.toInt(), 30, 0xFFFFFFFF.toInt(), 1)
            elevation = Ui.dp(8).toFloat()
        }
        val root = FrameLayout(this)
        root.addView(page, FrameLayout.LayoutParams(-1, -1))
        root.addView(bar, FrameLayout.LayoutParams(-1, -2, Gravity.BOTTOM).apply { setMargins(Ui.dp(16), 0, Ui.dp(16), Ui.dp(18)) })
        setContentView(root)
        ListenerService.sync(this) // stay alive in the background while a computer is paired
        Session.startListener(this)
        if (!openLink(intent)) Session.autoConnect(this) // a computer we are paired with: find it again by ourselves
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        openLink(intent)
    }

    /** A ferry://pair link pairs like a scanned QR code. */
    private fun openLink(intent: Intent?): Boolean {
        val invite = intent?.data?.toString()?.let { Invite.parse(it) } ?: return false
        Session.connect(this, invite)
        return true
    }

    override fun onResume() {
        super.onResume()
        CaptureActivity.prefetch(this) // you are in Ferry anyway: later screen views then start without a pop-up
        Session.listen(onState)
        Agents.listen(onState)
        Transfers.listen(onTransfers)
        Agents.init(this)
        Transfers.init(this)
        if (intent.getBooleanExtra("share", false)) { tab = Tab.SHARE; intent.removeExtra("share") }
        render()
    }

    override fun onPause() {
        super.onPause()
        Session.unlisten(onState)
        Agents.unlisten(onState)
        Transfers.unlisten(onTransfers)
    }

    private fun askForCapture() {
        val manager = getSystemService(MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        startActivityForResult(manager.createScreenCaptureIntent(), 1)
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == 2) askForCapture() // with or without sound, the picture goes ahead
        if (requestCode == 4) render()
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == 3 && resultCode == RESULT_OK && data != null) {
            val uris = data.clipData?.let { c -> (0 until c.itemCount).map { c.getItemAt(it).uri } } ?: listOfNotNull(data.data)
            uris.forEach { u ->
                try { contentResolver.takePersistableUriPermission(u, Intent.FLAG_GRANT_READ_URI_PERMISSION) } catch (_: Exception) { }
                Transfers.send(this, u)
            }
        }
        if (requestCode == 1 && resultCode == RESULT_OK && data != null) {
            startForegroundService(Intent(this, ScreenShareService::class.java).putExtra("code", resultCode).putExtra("data", data))
            body.postDelayed({ render() }, 600)
        }
    }

    private fun render() {
        body.removeAllViews()
        when (tab) {
            Tab.HOME -> home()
            Tab.SHARE -> share()
            Tab.PERMISSIONS -> permissions()
            Tab.ACTIVITY -> activity()
        }
        renderBar()
    }

    private fun renderBar() {
        bar.removeAllViews()
        for (t in Tab.values()) {
            val on = t == tab
            bar.addView(LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                gravity = Gravity.CENTER
                setPadding(0, Ui.dp(8), 0, Ui.dp(8))
                background = if (on) Ui.shape(Color.WHITE, 24, 0x1A11151C, 1) else null
                addView(ImageView(this@MainActivity).apply { setImageResource(t.icon); setColorFilter(if (on) Ui.BLUE else Ui.INK3); layoutParams = LinearLayout.LayoutParams(Ui.dp(24), Ui.dp(24)) })
                addView(Ui.text(this@MainActivity, t.label, 11.5f, if (on) Ui.BLUE else Ui.INK3, weight = 600).apply { gravity = Gravity.CENTER }, LinearLayout.LayoutParams(-1, -2))
                setOnClickListener { tab = t; render() }
            }, LinearLayout.LayoutParams(0, -2, 1f))
        }
    }

    private fun title(text: String, sub: String) {
        body.addView(Ui.text(this, text, 32f, Ui.INK, weight = 700))
        body.addView(Ui.space(this, 4))
        body.addView(Ui.text(this, sub, 14.5f, Ui.INK3))
    }

    private fun sectionLabel(s: String, chip: String? = null) {
        body.addView(Ui.space(this, 18))
        body.addView(LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(Ui.text(this@MainActivity, s, 11.5f, Ui.INK3, weight = 600), LinearLayout.LayoutParams(0, -2, 1f))
            if (chip != null) addView(Ui.chip(this@MainActivity, chip, Ui.BLUE, dot = false))
        })
    }

    private fun switchView(on: Boolean, onChange: (Boolean) -> Unit) = Switch(this).apply {
        isChecked = on
        thumbTintList = Ui.tint(Color.WHITE)
        trackTintList = Ui.tint(Ui.BLUE)
        setOnCheckedChangeListener { _, v -> onChange(v) }
    }

    /** A card row: icon tile, bold title, quiet detail, and a control on the right. */
    private fun controlRow(icon: Int, color: Int, title: String, detail: String, control: View) = LinearLayout(this).apply {
        gravity = Gravity.CENTER_VERTICAL
        addView(Ui.row(this@MainActivity, icon, color, title, "").also { r ->
            // put the detail under the title
            (r.getChildAt(1) as LinearLayout).addView(Ui.text(this@MainActivity, detail, 12.5f, Ui.INK3))
        }, LinearLayout.LayoutParams(0, -2, 1f))
        addView(control)
    }

    // ---- Home ----

    private fun home() {
        val connected = Session.state == Session.State.CONNECTED
        val p = Store.prefs(this)

        body.addView(LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(ImageView(this@MainActivity).apply {
                setImageResource(R.drawable.ferry_mark)
                scaleType = ImageView.ScaleType.FIT_CENTER
                background = Ui.shape(Ui.BLUE, 11)
                layoutParams = LinearLayout.LayoutParams(Ui.dp(36), Ui.dp(36))
                setPadding(Ui.dp(2), Ui.dp(2), Ui.dp(2), Ui.dp(2))
            })
            addView(Ui.text(this@MainActivity, "Ferry", 21f, Ui.INK, weight = 700), LinearLayout.LayoutParams(-2, -2).apply { leftMargin = Ui.dp(10) })
        })

        if (Agents.acting) live()

        body.addView(Ui.card(this).apply {
            val (label, color) = when (Session.state) {
                Session.State.CONNECTED -> "Connected" to Ui.GREEN
                Session.State.CONNECTING -> "Connecting" to Ui.BLUE
                Session.State.ASKING -> "Waiting for you" to Ui.BLUE
                Session.State.FAILED -> "Not connected" to Ui.RED
                Session.State.IDLE -> "Not connected" to Ui.INK3
            }
            addView(Ui.chip(this@MainActivity, label, color), LinearLayout.LayoutParams(-2, -2))
            addView(Ui.space(this@MainActivity, 10))
            val detail = when {
                connected && ScreenShareService.running -> "Your screen is shared · same Wi-Fi"
                connected -> "Connected · your computer can open the screen"
                Session.message.isNotEmpty() -> Session.message
                else -> "Scan the QR code on your computer to connect"
            }
            addView(Ui.row(this@MainActivity, R.drawable.ic_monitor, if (connected) Ui.GREEN else Ui.INK3, if (connected) Session.computer else "No computer yet", detail))
            if (!connected && Store.computers(this@MainActivity).isEmpty()) {
                // No computer app yet: the link to send to yourself, since it is installed on the computer, not here.
                addView(Ui.space(this@MainActivity, 8))
                addView(Ui.text(this@MainActivity, "No Ferry on your computer yet? Open $COMPUTER_DOWNLOAD on the computer, or send yourself the link.", 13.5f, Ui.INK3))
                addView(Ui.button(this@MainActivity, "Send me the computer link", Ui.Kind.SECONDARY) {
                    startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain")
                        .putExtra(Intent.EXTRA_TEXT, "Ferry for your computer (Windows and Linux): https://$COMPUTER_DOWNLOAD"), "Send the link"))
                })
            }
            if (connected) {
                addView(Ui.divider(this@MainActivity))
                addView(controlRow(R.drawable.ic_pause, Ui.RED, "Allow agents to act", "Turn off to pause all control.", switchView(!p.getBoolean("paused", false)) { Agents.setFlag(this@MainActivity, "paused", !it) }))
            }
        })

        if (connected && !ScreenShareService.running) {
            body.addView(Ui.button(this, "Share smooth video", Ui.Kind.SECONDARY) { shareSmooth() })
        }
        if (connected) {
            body.addView(Ui.button(this, "Stop and disconnect", Ui.Kind.DANGER) {
                stopService(Intent(this, ScreenShareService::class.java))
                ScreenShareService.running = false
                Session.disconnect()
            })
        }

        if (FerryService.instance == null) {
            body.addView(Ui.card(this).apply {
                addView(Ui.row(this@MainActivity, R.drawable.ic_shield, Ui.AGENT, "Allow control", "Step 1"))
                addView(Ui.space(this@MainActivity, 8))
                addView(Ui.text(this@MainActivity, "Turn on Ferry under Installed apps in Accessibility settings. Without it, the computer can see your screen but not tap.", 13.5f, Ui.INK3))
                addView(Ui.button(this@MainActivity, "Open Accessibility settings", Ui.Kind.SECONDARY) { startActivity(accessibilityIntent(this@MainActivity)) })
                if (android.os.Build.VERSION.SDK_INT >= 33) { // Android blocks this for apps installed from a download until you allow it
                    addView(Ui.space(this@MainActivity, 8))
                    addView(Ui.text(this@MainActivity, "Greyed out, with \"Restricted setting\"? Open Ferry's App info, tap ⋮ at the top right, then \"Allow restricted settings\", and try again.", 13.5f, Ui.INK3))
                    addView(Ui.button(this@MainActivity, "Open App info", Ui.Kind.SECONDARY) {
                        startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, android.net.Uri.parse("package:$packageName")))
                    })
                }
            })
        }

        if (FerryService.instance != null) {
            body.addView(Ui.card(this).apply {
                addView(Ui.row(this@MainActivity, R.drawable.ic_lock, Ui.INK3, "Using a banking app?", "Turn control off first"))
                addView(Ui.space(this@MainActivity, 8))
                addView(Ui.text(this@MainActivity, "Banking apps refuse to run while any Accessibility service is on, Ferry included. Turn control off, use your bank, then turn it on again here. Ferry does not hide from them.", 13.5f, Ui.INK3))
                addView(Ui.button(this@MainActivity, "Turn control off for now", Ui.Kind.SECONDARY) { FerryService.instance?.disableSelf(); body.postDelayed({ render() }, 400) })
            })
        }

        if (checkSelfPermission(Mirror.PHOTOS) != android.content.pm.PackageManager.PERMISSION_GRANTED) {
            body.addView(Ui.card(this).apply {
                addView(Ui.row(this@MainActivity, R.drawable.ic_file, Ui.BLUE, "Photos on your computer", "Allow once"))
                addView(Ui.space(this@MainActivity, 8))
                addView(Ui.text(this@MainActivity, "Lets you browse your pictures from your paired computer. Agents do not get this.", 13.5f, Ui.INK3))
                addView(Ui.button(this@MainActivity, "Allow photos", Ui.Kind.SECONDARY) { requestPermissions(arrayOf(Mirror.PHOTOS), 4) })
            })
        }

        if (!Talk.allowed(this)) {
            body.addView(Ui.card(this).apply {
                addView(Ui.row(this@MainActivity, R.drawable.ic_phone, Ui.BLUE, "Texts and calls on your computer", "Allow once"))
                addView(Ui.space(this@MainActivity, 8))
                addView(Ui.text(this@MainActivity, "Read and send texts, see your calls, and call, answer or hang up from your paired computer. The call's sound stays on the phone. Agents only get this under your rules below.", 13.5f, Ui.INK3))
                addView(Ui.button(this@MainActivity, "Allow messages and calls", Ui.Kind.SECONDARY) { requestPermissions(Talk.PERMISSIONS, 5) })
            })
        }

        if (!Notes.allowed(this)) {
            body.addView(Ui.card(this).apply {
                addView(Ui.row(this@MainActivity, R.drawable.ic_monitor, Ui.BLUE, "Notifications on your computer", "Allow once"))
                addView(Ui.space(this@MainActivity, 8))
                addView(Ui.text(this@MainActivity, "Turn on Ferry under Notification access. Agents do not get your notifications this way.", 13.5f, Ui.INK3))
                addView(Ui.button(this@MainActivity, "Allow notifications", Ui.Kind.SECONDARY) { startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)) })
            })
        }

        if (!android.os.Environment.isExternalStorageManager()) {
            body.addView(Ui.card(this).apply {
                addView(Ui.row(this@MainActivity, R.drawable.ic_file, Ui.AGENT, "Delete photos from your computer", "Optional"))
                addView(Ui.space(this@MainActivity, 8))
                addView(Ui.text(this@MainActivity, "Android calls this All files access. With it, Ferry can move a photo you choose on your computer to the trash.", 13.5f, Ui.INK3))
                addView(Ui.button(this@MainActivity, "Allow deleting", Ui.Kind.SECONDARY) {
                    startActivity(Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, android.net.Uri.parse("package:$packageName")))
                })
            })
        }

        // Phone makers close apps in the background. Ferry needs to stay alive so the computer can find this phone.
        val power = getSystemService(POWER_SERVICE) as android.os.PowerManager
        if (!power.isIgnoringBatteryOptimizations(packageName)) {
            body.addView(Ui.card(this).apply {
                addView(Ui.row(this@MainActivity, R.drawable.ic_pause, Ui.AGENT, "Keep Ferry running", "Recommended"))
                addView(Ui.space(this@MainActivity, 8))
                addView(Ui.text(this@MainActivity, "Choose No restrictions for Ferry, and allow Autostart. Otherwise the phone may close Ferry and your computer cannot find it.", 13.5f, Ui.INK3))
                addView(Ui.button(this@MainActivity, "Battery settings", Ui.Kind.SECONDARY) {
                    try { startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)) } catch (e: Exception) { startActivity(Intent(Settings.ACTION_SETTINGS)) }
                })
                addView(Ui.button(this@MainActivity, "Autostart (Xiaomi)", Ui.Kind.SECONDARY) {
                    try {
                        startActivity(Intent().setClassName("com.miui.securitycenter", "com.miui.permcenter.autostart.AutoStartManagementActivity"))
                    } catch (e: Exception) {
                        startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, android.net.Uri.parse("package:$packageName")))
                    }
                })
            })
        }

        if (!connected) {
            body.addView(Ui.space(this, 6))
            body.addView(Ui.button(this, "Scan QR code") { startActivity(Intent(this, ScanActivity::class.java)) })
            body.addView(Ui.button(this, "Enter a code instead", Ui.Kind.SECONDARY) { startActivity(Intent(this, CodeActivity::class.java)) })
        }

        val computers = Store.computers(this)
        if (computers.isNotEmpty()) {
            sectionLabel("PAIRED COMPUTERS")
            body.addView(Ui.card(this).apply {
                computers.forEachIndexed { i, c ->
                    if (i > 0) addView(Ui.divider(this@MainActivity))
                    addView(LinearLayout(this@MainActivity).apply {
                        gravity = Gravity.CENTER_VERTICAL
                        addView(Ui.row(this@MainActivity, R.drawable.ic_monitor, Ui.INK3, c.name, "Paired"), LinearLayout.LayoutParams(0, -2, 1f))
                        addView(Ui.tile(this@MainActivity, R.drawable.ic_trash, Ui.RED, 40, 12).apply {
                            setOnClickListener {
                                Store.forget(this@MainActivity, c.id)
                                ListenerService.sync(this@MainActivity)
                                if (Session.computer == c.name) Session.disconnect()
                                render()
                            }
                        })
                    })
                }
            })
        }
    }

    // ---- Share: clipboard and files (board: android-share) ----

    private val clock = SimpleDateFormat("HH:mm", Locale.getDefault())

    private fun share() {
        val connected = Session.state == Session.State.CONNECTED
        title("Share", "Files and text between this phone and your computer.")
        body.addView(Ui.card(this).apply {
            addView(Ui.row(this@MainActivity, R.drawable.ic_copy, Ui.BLUE, "Clipboard", "Copy here, paste on the computer."))
            addView(Ui.button(this@MainActivity, "Send clipboard to computer", Ui.Kind.SECONDARY) {
                if (!Transfers.sendClipboard(this@MainActivity)) toast(if (connected) "The clipboard is empty, or Android did not let Ferry read it." else "Connect to your computer first.") else toast("Sent to your computer.")
            }.apply { isEnabled = connected; alpha = if (connected) 1f else 0.5f })
            if (Transfers.lastFromComputer.isNotEmpty()) {
                addView(Ui.space(this@MainActivity, 10))
                addView(Ui.text(this@MainActivity, "Last from computer · ${clock.format(Date(Transfers.lastFromComputerAt))}", 12.5f, Ui.INK3, weight = 600))
                addView(Ui.text(this@MainActivity, Transfers.lastFromComputer.take(120), 13.5f, Ui.INK2, mono = true))
            }
            addView(Ui.space(this@MainActivity, 8))
            addView(Ui.text(this@MainActivity, "Android only lets an app read the clipboard while it is open, so Ferry cannot copy from this phone by itself. Text from the computer is set on this phone's clipboard directly.", 12f, Ui.INK3))
        })

        val rows = Transfers.rows.toList()
        body.addView(Ui.card(this).apply {
            addView(LinearLayout(this@MainActivity).apply {
                gravity = Gravity.CENTER_VERTICAL
                addView(Ui.text(this@MainActivity, "Transfers", 17f, Ui.INK, weight = 600), LinearLayout.LayoutParams(0, -2, 1f))
                if (rows.any { it.state == Transfers.State.DONE || it.state == Transfers.State.FAILED }) {
                    addView(Ui.text(this@MainActivity, "Clear", 13.5f, Ui.BLUE, weight = 600).apply { setOnClickListener { Transfers.clearFinished(); render() } })
                }
            })
            if (rows.isEmpty()) {
                addView(Ui.space(this@MainActivity, 6))
                addView(Ui.text(this@MainActivity, "No transfers yet. Files you send or receive show up here.", 13.5f, Ui.INK3))
            }
            rows.forEach { r ->
                addView(Ui.divider(this@MainActivity))
                addView(transferRow(r))
            }
        })

        body.addView(Ui.button(this, "Send files to computer") {
            startActivityForResult(Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*").putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true), 3)
        }.apply { isEnabled = connected; alpha = if (connected) 1f else 0.5f })

        val p = Store.prefs(this)
        body.addView(Ui.card(this).apply {
            addView(controlRow(R.drawable.ic_file, Ui.GREEN, "Accept files automatically", "Save files from this computer to Downloads/Ferry without asking.", switchView(Transfers.autoAccept(this@MainActivity)) { p.edit().putBoolean("auto_accept", it).apply() }))
        })
    }

    private fun transferRow(r: Transfers.Row): View = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL
        val pct = if (r.size > 0) (r.done * 100 / r.size).toInt() else 0
        val (word, color) = when (r.state) {
            Transfers.State.ASKING -> "Waiting for you" to Ui.AGENT
            Transfers.State.ACTIVE -> "$pct%" to Ui.BLUE
            Transfers.State.DONE -> (if (r.toComputer) "Sent" else "Received") to Ui.GREEN
            Transfers.State.FAILED -> "Failed" to Ui.RED
        }
        addView(LinearLayout(this@MainActivity).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(LinearLayout(this@MainActivity).apply {
                orientation = LinearLayout.VERTICAL
                addView(Ui.text(this@MainActivity, r.name, 15.5f, Ui.INK, weight = 600))
                val line = if (r.state == Transfers.State.FAILED) r.why else "${if (r.toComputer) "To computer" else "From computer"} · ${Transfers.sizeText(r.size)}"
                addView(Ui.text(this@MainActivity, line, 12.5f, if (r.state == Transfers.State.FAILED) Ui.RED else Ui.INK3))
            }, LinearLayout.LayoutParams(0, -2, 1f))
            addView(Ui.chip(this@MainActivity, word, color, dot = false))
        })
        if (r.state == Transfers.State.ACTIVE) {
            addView(Ui.space(this@MainActivity, 8))
            addView(android.widget.ProgressBar(this@MainActivity, null, android.R.attr.progressBarStyleHorizontal).apply { max = 100; progress = pct; progressTintList = Ui.tint(Ui.BLUE) }, LinearLayout.LayoutParams(-1, Ui.dp(6)))
        }
        val actions = LinearLayout(this@MainActivity).apply { gravity = Gravity.END }
        fun action(label: String, color: Int, f: () -> Unit) = actions.addView(Ui.text(this@MainActivity, label, 14f, color, weight = 600).apply {
            setPadding(Ui.dp(14), Ui.dp(8), 0, Ui.dp(4))
            setOnClickListener { f(); render() }
        })
        when {
            r.state == Transfers.State.ASKING -> { action("Decline", Ui.RED) { Transfers.answer(r, false) }; action("Accept", Ui.BLUE) { Transfers.answer(r, true) } }
            r.state == Transfers.State.ACTIVE -> action("Cancel", Ui.INK3) { Transfers.cancel(r) }
            r.state == Transfers.State.FAILED && r.toComputer && r.source != null -> action("Retry", Ui.BLUE) { Transfers.send(this@MainActivity, r.source!!, r) }
        }
        if (actions.childCount > 0) addView(actions)
    }

    private fun toast(s: String) = android.widget.Toast.makeText(this, s, android.widget.Toast.LENGTH_SHORT).show()

    // ---- Permissions ----

    private fun permissions() {
        val p = Store.prefs(this)
        title("Permissions", "What agents may do on this phone. While a protected app is open, the picture and remote input pause.")
        body.addView(Ui.card(this).apply {
            addView(controlRow(R.drawable.ic_pause, Ui.RED, "Pause all agents", "Every agent tool refuses until you turn this off.", switchView(p.getBoolean("paused", false)) { Agents.setFlag(this@MainActivity, "paused", it) }))
            addView(Ui.divider(this@MainActivity))
            addView(controlRow(R.drawable.ic_eye, Ui.INK3, "Read-only", "Agents can look but not tap, swipe or type.", switchView(p.getBoolean("readonly", false)) { Agents.setFlag(this@MainActivity, "readonly", it) }))
        })

        sectionLabel("PER-ACTION RULES")
        body.addView(Ui.card(this).apply {
            val icons = mapOf(Cat.READ to R.drawable.ic_eye, Cat.ACT to R.drawable.ic_target, Cat.NOTIF to R.drawable.ic_bell, Cat.SEND to R.drawable.ic_send, Cat.TALK to R.drawable.ic_phone, Cat.FILES to R.drawable.ic_file)
            Cat.values().forEachIndexed { i, cat ->
                if (i > 0) addView(Ui.divider(this@MainActivity))
                val rule = Agents.rule(this@MainActivity, cat)
                val color = when (rule) { Rule.ALLOW -> Ui.GREEN; Rule.ASK -> Ui.AGENT; Rule.BLOCK -> Ui.RED }
                addView(controlRow(icons.getValue(cat), color, cat.title, "", Ui.chip(this@MainActivity, rule.label, color, dot = false)).apply {
                    // One tap moves to the next rule: Allow, then Ask, then Block, then Allow again.
                    setOnClickListener { Agents.setRule(this@MainActivity, cat, Rule.values()[(rule.ordinal + 1) % 3]); render() }
                })
            }
            addView(Ui.space(this@MainActivity, 8))
            addView(Ui.text(this@MainActivity, "Tap a rule to change it. Ask shows a question here and on your computer, and says no after 30 seconds.", 12.5f, Ui.INK3))
        })

        sectionLabel("PROTECTED APPS")
        body.addView(Ui.card(this).apply {
            addView(Ui.row(this@MainActivity, R.drawable.ic_lock, Ui.RED, "Protected apps", "Agents cannot see or touch these"))
            addView(Ui.space(this@MainActivity, 8))
            addView(Ui.text(this@MainActivity, "Pick any app on this phone. Banking, wallet and password apps start ticked.", 12.5f, Ui.INK3))
            addView(Ui.button(this@MainActivity, "Choose apps", Ui.Kind.SECONDARY) { chooseProtected() })
        })
    }

    private var picker: android.app.AlertDialog? = null

    /** Every app with an icon in the launcher, ticked when it is protected. A tick is saved at once. */
    private fun chooseProtected() {
        // Listing the apps takes a moment, and a second press meanwhile opened a second list underneath: Done then showed
        // that older one, with the old ticks.
        if (picker?.isShowing == true) return
        val allow = Store.allow(this)
        val blocked = Store.blocked(this)
        val launchable = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        val apps = packageManager.queryIntentActivities(launchable, 0)
            .map { Triple(it.activityInfo.packageName, it.loadLabel(packageManager).toString(), Guard.isSensitive(it.activityInfo.packageName, allow, blocked)) }
            .filter { it.first != packageName }
            .distinctBy { it.first }
            .sortedWith(compareByDescending<Triple<String, String, Boolean>> { it.third }.thenBy { it.second.lowercase() })
        // Two apps can share a name (two "Authenticator"s). Without the package, the other one looks like your tick came back.
        val shared = apps.groupingBy { it.second }.eachCount()
        val names = apps.map { if (shared.getValue(it.second) > 1) "${it.second}\n${it.first}" else it.second }
        picker = android.app.AlertDialog.Builder(this)
            .setTitle("Protected apps")
            .setMultiChoiceItems(names.toTypedArray(), apps.map { it.third }.toBooleanArray()) { _, i, on -> Store.setProtected(this, apps[i].first, on) }
            .setPositiveButton("Done", null)
            .show()
    }

    // ---- Activity ----

    private fun activity() {
        title("Activity", "Everything agents did on this phone, newest first.")
        val entries = Agents.recent(this)
        if (entries.isEmpty()) {
            body.addView(Ui.card(this).apply {
                addView(Ui.row(this@MainActivity, R.drawable.ic_list, Ui.INK3, "Nothing yet", "Agents"))
                addView(Ui.space(this@MainActivity, 8))
                addView(Ui.text(this@MainActivity, "Every action an agent takes shows up here, with what you approved or denied.", 13.5f, Ui.INK3))
            })
            return
        }
        val clock = SimpleDateFormat("HH:mm:ss", Locale.getDefault())
        body.addView(Ui.card(this).apply {
            entries.forEachIndexed { i, e ->
                if (i > 0) addView(Ui.divider(this@MainActivity))
                val (word, color) = when (e.outcome) {
                    "done" -> "Done" to Ui.GREEN
                    "denied" -> "You denied" to Ui.RED
                    "refused" -> "Blocked" to Ui.RED
                    else -> "Failed" to Ui.INK3
                }
                addView(LinearLayout(this@MainActivity).apply {
                    gravity = Gravity.CENTER_VERTICAL
                    addView(LinearLayout(this@MainActivity).apply {
                        orientation = LinearLayout.VERTICAL
                        addView(Ui.text(this@MainActivity, e.text, 15.5f, Ui.INK, weight = 600))
                        addView(Ui.text(this@MainActivity, "${e.agent} · ${clock.format(Date(e.t))}${if (e.detail.isNotEmpty()) " · ${e.detail}" else ""}", 12.5f, Ui.INK3))
                    }, LinearLayout.LayoutParams(0, -2, 1f))
                    addView(Ui.chip(this@MainActivity, word, color, dot = false))
                })
            }
        })
    }

    // ---- Live: an agent is acting (board: android-live) ----

    private fun live() {
        body.addView(Ui.card(this).apply {
            background = Ui.shape(0xF2FFFFFF.toInt(), 20, 0x80FF8A1F.toInt(), 2)
            addView(LinearLayout(this@MainActivity).apply {
                gravity = Gravity.CENTER_VERTICAL
                addView(Ui.tile(this@MainActivity, R.drawable.ic_target, Ui.AGENT, 44, 14, solid = true))
                addView(LinearLayout(this@MainActivity).apply {
                    orientation = LinearLayout.VERTICAL
                    setPadding(Ui.dp(12), 0, 0, 0)
                    addView(Ui.text(this@MainActivity, "${Agents.agent.ifEmpty { "An agent" }} is acting", 17f, Ui.INK, weight = 700))
                    addView(Ui.text(this@MainActivity, Agents.what, 13.5f, Ui.INK3))
                }, LinearLayout.LayoutParams(0, -2, 1f))
            })
            addView(Ui.button(this@MainActivity, "Stop", Ui.Kind.DANGER) { Agents.stop(this@MainActivity); render() })
        })
    }
}
