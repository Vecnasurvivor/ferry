package com.ferry.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.graphics.Bitmap
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.os.Bundle
import android.view.WindowManager

/**
 * The screen view that needs nothing tapped on the phone: pictures taken with the Accessibility permission you already
 * gave, sent as the same video the computer already plays. About one picture a second, no sound. Only you at the paired
 * computer can start it. "Start now" screen sharing is smoother and takes over when it runs.
 */
object StillView {
    @Volatile private var generation = 0
    @Volatile private var running = -1 // the generation that is capturing

    fun stop() { generation++ }

    /** When you last did something from the computer: the screen is held on for a minute after that, not for ever. */
    @Volatile var usedAt = 0L

    @Synchronized
    fun start(svc: FerryService) {
        if (running == generation || ScreenShareService.running) return
        val mine = ++generation
        running = mine
        Thread {
            try {
                var shape: android.graphics.Point? = null
                while (mine == generation) shape = run(svc, mine, shape) ?: break // the phone turned: again, in its new shape
            } catch (e: Exception) { android.util.Log.w("Ferry", "still view ended", e) }
            if (running == mine) running = -1
        }.start()
    }

    /** Sends pictures of one shape. Returns the new screen size when the phone turns, or null when the view is over. */
    private fun run(svc: FerryService, mine: Int, shape: android.graphics.Point?): android.graphics.Point? {
        // The same sizes as ScreenShareService, so switching to smooth video keeps the picture's shape.
        val bounds = svc.getSystemService(WindowManager::class.java).maximumWindowMetrics.bounds
        val screen = shape ?: android.graphics.Point(bounds.width(), bounds.height())
        val scale = 1280f / maxOf(screen.x, screen.y)
        val w = (screen.x * scale).toInt() / 16 * 16
        val h = (screen.y * scale).toInt() / 16 * 16
        var turned: android.graphics.Point? = null
        val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, w, h).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Flexible)
            setInteger(MediaFormat.KEY_BIT_RATE, 5_000_000)
            setInteger(MediaFormat.KEY_FRAME_RATE, 30)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
            setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0)
            setInteger("prepend-sps-pps-to-idr-frames", 1)
        }
        val codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
        codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        codec.start()
        val pixels = IntArray(w * h)
        val live = { mine == generation && Session.state == Session.State.CONNECTED && !ScreenShareService.running && FerryService.instance === svc }
        @Suppress("LocalVariableName") val done = java.util.concurrent.atomic.AtomicBoolean(false)
        val sender = Thread {
            val info = MediaCodec.BufferInfo()
            try {
                // Keeps taking pictures out of the encoder until drawing has stopped, or the next draw could wait for ever.
                while (!done.get()) {
                    val i = codec.dequeueOutputBuffer(info, 100_000)
                    if (i < 0) continue
                    val bytes = ByteArray(info.size)
                    codec.getOutputBuffer(i)?.apply { position(info.offset) }?.get(bytes)
                    codec.releaseOutputBuffer(i, false)
                    if (live()) Session.sendVideo(bytes)
                }
            } catch (e: Exception) {
                android.util.Log.w("Ferry", "still view stopped sending", e)
                if (mine == generation) generation++
            }
        }
        notify(svc, true)
        usedAt = android.os.SystemClock.elapsedRealtime()
        try {
            Session.sendVideoInfo(w, h, screen.x, screen.y)
            sender.start()
            put(codec, pixels, w, h) // black until the first picture: the phone may be asleep
            while (live()) {
                svc.mainExecutor.execute { svc.updateProtected() } // waking the screen does not always raise an event
                keepOn(svc, android.os.SystemClock.elapsedRealtime() - usedAt < 60_000)
                if (FerryService.protectedApp == null) {
                    val picture = try { svc.grab() } catch (e: Exception) { null }
                    if (picture != null && (picture.width > picture.height) != (screen.x > screen.y)) {
                        turned = android.graphics.Point(picture.width, picture.height)
                        picture.recycle()
                        break
                    }
                    if (picture != null && FerryService.protectedApp == null) {
                        // Every picture is a full one, so a dropped or held-back one never smears the next.
                        codec.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) })
                        val small = Bitmap.createScaledBitmap(picture, w, h, true) // filtered, so text stays readable
                        small.getPixels(pixels, 0, w, 0, 0, w, h)
                        if (small !== picture) small.recycle()
                        put(codec, pixels, w, h)
                    }
                    picture?.recycle()
                }
                Thread.sleep(100) // grab() keeps to the rate Android allows
            }
        } finally {
            done.set(true)
            keepOn(svc, false)
            sender.join(1000)
            try { codec.stop(); codec.release() } catch (e: Exception) { }
            if (running == mine) notify(svc, false) // a newer view owns the notice now
        }
        return turned
    }

    private var clock = 0L

    /** Gives the picture to the encoder, three times: the computer's decoder shows a picture when the next one arrives. */
    private fun put(codec: MediaCodec, argb: IntArray, w: Int, h: Int) {
        repeat(3) {
            val i = codec.dequeueInputBuffer(200_000)
            if (i < 0) return
            val image = codec.getInputImage(i) ?: return
            val (y, u, v) = image.planes
            val line = ByteArray(w)
            for (row in 0 until h) {
                for (col in 0 until w) {
                    val c = argb[row * w + col]
                    val r = c shr 16 and 0xff
                    val g = c shr 8 and 0xff
                    val b = c and 0xff
                    line[col] = (((66 * r + 129 * g + 25 * b + 128) shr 8) + 16).toByte()
                    if (row % 2 == 0 && col % 2 == 0) { // colour at half size, standard for video
                        val at = row / 2 * u.rowStride + col / 2 * u.pixelStride
                        u.buffer.put(at, (((-38 * r - 74 * g + 112 * b + 128) shr 8) + 128).toByte())
                        v.buffer.put(row / 2 * v.rowStride + col / 2 * v.pixelStride, (((112 * r - 94 * g - 18 * b + 128) shr 8) + 128).toByte())
                    }
                }
                y.buffer.position(row * y.rowStride)
                y.buffer.put(line)
            }
            clock += 33_000
            codec.queueInputBuffer(i, 0, w * h * 3 / 2, clock, 0)
        }
    }

    private var holder: android.view.View? = null // touched only on the main thread

    /**
     * The lock screen switches itself off in seconds, too soon to type a PIN with a picture or two a second. A one-pixel
     * unseen window that asks for the screen to stay on holds it (the phone's system ignored a wake lock here).
     */
    private fun keepOn(svc: FerryService, on: Boolean) {
        svc.mainExecutor.execute {
            val windows = svc.getSystemService(WindowManager::class.java)
            try {
                if (on && holder == null) {
                    val params = WindowManager.LayoutParams(
                        1, 1, WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
                        WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON or WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE,
                        android.graphics.PixelFormat.TRANSLUCENT,
                    )
                    holder = android.view.View(svc).also { windows.addView(it, params) }
                } else if (!on) {
                    holder?.let { windows.removeView(it) }
                    holder = null
                }
            } catch (e: Exception) {
                android.util.Log.w("Ferry", "could not hold the screen on", e)
                holder = null
            }
        }
    }

    /** The person holding the phone can see that the computer is looking. */
    private fun notify(svc: FerryService, on: Boolean) {
        val nm = svc.getSystemService(NotificationManager::class.java)
        if (!on) return nm.cancel(20)
        nm.createNotificationChannel(NotificationChannel("share", "Screen sharing", NotificationManager.IMPORTANCE_LOW))
        nm.notify(20, Notification.Builder(svc, "share")
            .setContentTitle("Your computer is viewing this screen")
            .setContentText("To stop it, open Ferry and disconnect.")
            .setSmallIcon(android.R.drawable.presence_video_online)
            .setOngoing(true)
            .build())
    }
}
