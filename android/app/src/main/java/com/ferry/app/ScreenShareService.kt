package com.ferry.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper

/**
 * Live screen video, like AnyDesk: the screen is recorded with MediaProjection, squeezed by the phone's
 * hardware H.264 encoder, and sent to the paired computer over the encrypted [Link] (see [Session]).
 * The computer gets VIDEO_INFO {vw, vh, sw, sh} first, then raw H.264 in VIDEO frames.
 */
class ScreenShareService : Service() {

    companion object {
        @Volatile
        var running = false

        @Volatile
        private var instance: ScreenShareService? = null

        /** A computer just (re)connected: tell it the video size and give it a full picture to start from. */
        fun resume() { instance?.resume() }
    }

    private var projection: MediaProjection? = null
    @Volatile private var codec: MediaCodec? = null
    private var display: VirtualDisplay? = null

    @Volatile private var dropping = false

    // Video quality follows the network: down when pictures have to be dropped, slowly up again while all of them get
    // through. Over the internet (mobile data, a relay) it starts low; on Wi-Fi it starts at the top.
    private val maxBitrate get() = if (Session.viaInternet) 3_000_000 else 5_000_000
    @Volatile private var bitrate = 5_000_000
    private var lastDrop = 0L
    private var lastRaise = 0L
    private var wifiLock: android.net.wifi.WifiManager.WifiLock? = null
    private var encodeMsSum = 0L
    private var encodeCount = 0
    private var encodeLogAt = 0L
    private val outbox = java.util.concurrent.LinkedBlockingQueue<ByteArray>()
    @Volatile private var config: ByteArray? = null
    @Volatile private var stopping = false
    private var videoW = 0
    private var videoH = 0
    private var screenW = 0
    private var screenH = 0

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val data = intent?.let {
            @Suppress("DEPRECATION")
            it.getParcelableExtra<Intent>("data")
        }
        if (intent == null || data == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        showNotification()
        // Keep the Wi-Fi radio awake and quick while sharing: without it the radio naps between packets and adds delay.
        try {
            val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as android.net.wifi.WifiManager
            wifiLock = wifi.createWifiLock(android.net.wifi.WifiManager.WIFI_MODE_FULL_LOW_LATENCY, "ferry").apply { setReferenceCounted(false); acquire() }
        } catch (e: Exception) {
            android.util.Log.w("Ferry", "no low-latency Wi-Fi lock", e)
        }
        try {
            begin(intent.getIntExtra("code", 0), data)
            running = true
            instance = this
            resume()
        } catch (e: Exception) {
            stopSelf()
            if (intent.getBooleanExtra("kept", false)) {
                // The kept permission did not work (any more): ask through the screen once, which keeps a fresh one.
                android.util.Log.w("Ferry", "kept capture permission failed, asking again", e)
                CaptureActivity.token = null
                CaptureActivity.start(this)
            }
        }
        return START_NOT_STICKY
    }

    private fun showNotification() {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        nm.createNotificationChannel(NotificationChannel("share", "Screen sharing", NotificationManager.IMPORTANCE_LOW))
        val n = Notification.Builder(this, "share")
            .setContentTitle("Ferry is sharing your screen")
            .setContentText("Open the app to stop.")
            .setSmallIcon(android.R.drawable.presence_video_online)
            .setOngoing(true)
            .build()
        startForeground(1, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
    }

    private fun begin(code: Int, data: Intent) {
        val manager = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        val p = manager.getMediaProjection(code, data)
        projection = p
        // Android 14 requires a callback to be registered before the screen is captured.
        p.registerCallback(object : MediaProjection.Callback() {
            override fun onStop() {
                stopSelf()
            }
        }, Handler(Looper.getMainLooper()))

        val bounds = (getSystemService(Context.WINDOW_SERVICE) as android.view.WindowManager).maximumWindowMetrics.bounds
        val surface = newEncoder(bounds.width(), bounds.height())
        display = p.createVirtualDisplay("ferry", videoW, videoH, resources.displayMetrics.densityDpi, DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, surface, null, null)
        Thread { sendLoop() }.start()
        startAudio(p)
    }

    private var drainThread: Thread? = null

    /** An encoder for a screen of this size (the whole display, navigation bar included), already draining. */
    private fun newEncoder(width: Int, height: Int): android.view.Surface {
        screenW = width
        screenH = height
        val scale = 1280f / maxOf(screenW, screenH)
        videoW = (screenW * scale).toInt() / 16 * 16
        videoH = (screenH * scale).toInt() / 16 * 16

        val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, videoW, videoH).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            bitrate = if (Session.viaInternet) 1_200_000 else 5_000_000
            setInteger(MediaFormat.KEY_BIT_RATE, bitrate)
            // Constant bit rate: a full picture cannot swell into one huge burst that stalls the frames behind it.
            setInteger(MediaFormat.KEY_BITRATE_MODE, MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR)
            setInteger(MediaFormat.KEY_FRAME_RATE, 60)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 10) // full pictures are only needed at the start and after a dropped frame, and those are asked for
            setInteger(MediaFormat.KEY_PRIORITY, 0) // real time
            setInteger(MediaFormat.KEY_OPERATING_RATE, 120) // tell the chip to run at its fastest, which cuts the time a picture waits
            setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0) // a B-frame would wait for a later picture
            setInteger(MediaFormat.KEY_LATENCY, 1) // ask for the lowest delay the chip can do
            setInteger("prepend-sps-pps-to-idr-frames", 1) // a new viewer can join at any keyframe
            setLong("repeat-previous-frame-after", 50_000) // still send something when the screen is still
        }
        val c = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
        c.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        val surface = c.createInputSurface()
        c.start()
        codec = c
        drainThread = Thread { drain(c) }.also { it.start() }
        return surface
    }

    /** The phone turned: the same recording goes on into an encoder of the new shape, and the computer is told. */
    override fun onConfigurationChanged(newConfig: android.content.res.Configuration) {
        super.onConfigurationChanged(newConfig)
        val d = display ?: return
        val wide = newConfig.orientation == android.content.res.Configuration.ORIENTATION_LANDSCAPE
        if (wide == (screenW > screenH)) return
        val long = maxOf(screenW, screenH)
        val short = minOf(screenW, screenH)
        try {
            val old = codec ?: return
            codec = null // the old drain loop stops
            drainThread?.join(500)
            old.stop()
            old.release()
            outbox.clear()
            config = null
            val surface = newEncoder(if (wide) long else short, if (wide) short else long)
            d.resize(videoW, videoH, resources.displayMetrics.densityDpi)
            d.surface = surface
            resume()
        } catch (e: Exception) {
            android.util.Log.w("Ferry", "could not follow the turn", e)
            stopSelf()
        }
    }

    /**
     * Takes finished video from the encoder and hands it to a sender thread through a short queue. If the network
     * cannot keep up the queue fills, and then new picture-to-picture frames are dropped (never key frames) until
     * the next full picture, so the delay stays small instead of growing.
     */
    private fun drain(c: MediaCodec) {
        val info = MediaCodec.BufferInfo()
        var lastSync = 0L
        while (!stopping && codec === c) {
            val i = try { c.dequeueOutputBuffer(info, 100_000) } catch (e: Exception) { break }
            if (i < 0) continue
            val buf = c.getOutputBuffer(i)
            val bytes = ByteArray(info.size)
            buf?.position(info.offset)
            buf?.get(bytes)
            c.releaseOutputBuffer(i, false)
            // How long the picture sat in the encoder: from when the screen showed it to now.
            if (info.presentationTimeUs > 0) {
                encodeMsSum += (System.nanoTime() / 1000 - info.presentationTimeUs) / 1000
                encodeCount++
                if (System.currentTimeMillis() - encodeLogAt > 2000 && encodeCount > 0) {
                    android.util.Log.d("Ferry", "encoder delay ${encodeMsSum / encodeCount} ms, queue ${outbox.size}")
                    encodeMsSum = 0; encodeCount = 0; encodeLogAt = System.currentTimeMillis()
                }
            }
            val isConfig = info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0
            val key = info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
            if (isConfig) config = bytes
            if (key) dropping = false
            val now = System.currentTimeMillis()
            if (now - lastDrop > 3000 && now - lastRaise > 3000 && bitrate < maxBitrate) {
                lastRaise = now
                setBitrate(c, minOf(maxBitrate, bitrate * 5 / 4))
            }
            if (!isConfig && !key) {
                if (dropping) continue // waiting for the next full picture
                if (outbox.size >= 3) {
                    dropping = true
                    lastDrop = now
                    setBitrate(c, maxOf(300_000, bitrate / 2)) // the network cannot keep up: smaller pictures
                    if (now - lastSync > 500) { // ask for a full picture, but not in a flood
                        lastSync = now
                        codec?.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) })
                    }
                    continue
                }
            }
            outbox.offer(bytes)
        }
    }

    private fun setBitrate(c: MediaCodec, bps: Int) {
        if (bps == bitrate) return
        bitrate = bps
        try { c.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, bps) }) } catch (e: Exception) { }
        android.util.Log.d("Ferry", "video bitrate ${bps / 1000} kbit/s")
    }

    /** Sends queued video, one frame at a time. A send that fails means the computer went away: the session reconnects. */
    private fun sendLoop() {
        while (!stopping) {
            val bytes = outbox.poll(100, java.util.concurrent.TimeUnit.MILLISECONDS) ?: continue
            try { Session.sendVideo(bytes) } catch (e: Exception) { outbox.clear() }
        }
    }

    /**
     * The phone's sound (what apps play), captured with Android's own AudioPlaybackCapture and sent as raw 48 kHz stereo
     * in 20 ms pieces. Needs the microphone permission; apps that forbid capture, and phone calls, stay silent.
     */
    private fun startAudio(p: MediaProjection) {
        if (checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) != android.content.pm.PackageManager.PERMISSION_GRANTED) return
        val rec = try {
            val config = android.media.AudioPlaybackCaptureConfiguration.Builder(p)
                .addMatchingUsage(android.media.AudioAttributes.USAGE_MEDIA)
                .addMatchingUsage(android.media.AudioAttributes.USAGE_GAME)
                .addMatchingUsage(android.media.AudioAttributes.USAGE_UNKNOWN)
                .build()
            val format = android.media.AudioFormat.Builder()
                .setEncoding(android.media.AudioFormat.ENCODING_PCM_16BIT)
                .setSampleRate(48000)
                .setChannelMask(android.media.AudioFormat.CHANNEL_IN_STEREO)
                .build()
            android.media.AudioRecord.Builder().setAudioFormat(format).setAudioPlaybackCaptureConfig(config).setBufferSizeInBytes(48000 * 4 / 5).build()
        } catch (e: Exception) {
            return // no audio, the picture still works
        }
        rec.startRecording()
        Thread {
            val buf = ByteArray(3840) // 20 ms
            while (!stopping) {
                val n = rec.read(buf, 0, buf.size)
                if (n <= 0) continue
                if (buf.all { it.toInt() == 0 }) continue // silence costs nothing to skip
                // ponytail: raw sound is 1.5 Mbit/s, more than mobile data and the relays carry next to the video; over the
                // internet there is no sound until it is compressed (Opus or AAC).
                if (Session.viaInternet) continue
                try { Session.sendAudio(buf.copyOf(n)) } catch (e: Exception) { /* the session reconnects */ }
            }
            try { rec.stop(); rec.release() } catch (e: Exception) { }
        }.start()
    }

    fun resume() {
        if (!running && instance == null) return
        // Network work must not run on the main thread (Android refuses it), and this can be called from there.
        Thread { sendStart() }.start()
    }

    private fun sendStart() {
        try {
            outbox.clear()
            Session.sendVideoInfo(videoW, videoH, screenW, screenH)
            config?.let { Session.sendVideo(it) }
            dropping = false
            codec?.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) }) // start with a full picture
        } catch (e: Exception) {
            // no computer connected yet
        }
    }

    override fun onDestroy() {
        stopping = true
        running = false
        instance = null
        try { wifiLock?.release() } catch (e: Exception) { }
        try { display?.release() } catch (e: Exception) { }
        try { codec?.stop(); codec?.release() } catch (e: Exception) { }
        try { projection?.stop() } catch (e: Exception) { }
        super.onDestroy()
    }
}
