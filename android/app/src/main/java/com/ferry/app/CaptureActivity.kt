package com.ferry.app

import android.app.Activity
import android.app.AppOpsManager
import android.content.Context
import android.content.Intent
import android.media.projection.MediaProjectionManager
import android.os.Bundle
import android.os.Process

/**
 * Starts smooth screen video when you open the screen from your computer. It only works after you gave Ferry the
 * one-time "record the screen without asking" permission (over a cable: `appops set com.ferry.app PROJECT_MEDIA allow`);
 * then Android answers its own question at once. Without that permission this screen is never opened.
 */
class CaptureActivity : Activity() {

    companion object {
        /** The video now running was started from the computer, so leaving the view there stops it. */
        @Volatile var auto = false

        fun allowed(ctx: Context): Boolean = ctx.getSystemService(AppOpsManager::class.java)
            .unsafeCheckOpNoThrow("android:project_media", Process.myUid(), ctx.packageName) == AppOpsManager.MODE_ALLOWED

        /**
         * The capture permission Android handed over last time. Before Android 14 it can be used again, so the video can
         * start without opening this screen, which makes the app in front react as if you left it (YouTube jumps into
         * its small floating player). Kept in memory only.
         */
        @Volatile var token: Intent? = null
        private var prefetched = false

        /** Starts smooth video: straight from the kept permission when possible, otherwise through this screen. */
        fun start(ctx: Context) {
            val t = token
            if (t != null && android.os.Build.VERSION.SDK_INT < 34) {
                try {
                    auto = true
                    ctx.startForegroundService(Intent(ctx, ScreenShareService::class.java).putExtra("code", RESULT_OK).putExtra("data", t).putExtra("kept", true))
                    return
                } catch (e: Exception) {
                    android.util.Log.w("Ferry", "kept capture permission not usable", e)
                    token = null
                }
            }
            ctx.startActivity(Intent(ctx, CaptureActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION))
        }

        /** While you are in the Ferry app anyway, fetch the permission once, so later starts disturb nothing. */
        fun prefetch(ctx: Context) {
            if (token != null || prefetched || android.os.Build.VERSION.SDK_INT >= 34 || !allowed(ctx)) return
            prefetched = true // once per run: if Android says no, opening Ferry must not ask again and again
            ctx.startActivity(Intent(ctx, CaptureActivity::class.java).putExtra("prefetch", true).addFlags(Intent.FLAG_ACTIVITY_NO_ANIMATION))
        }

        fun stop(ctx: Context) {
            if (!auto) return
            auto = false
            ctx.stopService(Intent(ctx, ScreenShareService::class.java))
            ScreenShareService.running = false
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (!allowed(this)) return finish()
        startActivityForResult(getSystemService(MediaProjectionManager::class.java).createScreenCaptureIntent(), 1)
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == 1 && resultCode == RESULT_OK && data != null) {
            token = data
            if (intent.getBooleanExtra("prefetch", false)) return finish()
            auto = true
            startForegroundService(Intent(this, ScreenShareService::class.java).putExtra("code", resultCode).putExtra("data", data))
        }
        finish()
    }
}
