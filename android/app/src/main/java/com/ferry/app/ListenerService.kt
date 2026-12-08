package com.ferry.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder

/**
 * Keeps Ferry alive in the background, with a small quiet notification, so a paired computer can find this phone and this
 * phone can find the computer again. Without it, phone makers (Xiaomi especially) close the app a few minutes after you leave it.
 */
class ListenerService : Service() {

    companion object {
        /**
         * Runs the service while at least one computer is paired and Ferry's Accessibility service is off, and removes it
         * (and its "Ferry is ready" notification) otherwise: Android keeps an Accessibility service alive by itself.
         */
        fun sync(ctx: Context) {
            val intent = Intent(ctx, ListenerService::class.java)
            if (Store.computers(ctx).isEmpty() || FerryService.running) {
                ctx.stopService(intent)
                return
            }
            try {
                ctx.startForegroundService(intent)
            } catch (e: Exception) {
                android.util.Log.w("Ferry", "could not start the keep-alive service from the background", e) // opening Ferry once does it
            }
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        nm.createNotificationChannel(NotificationChannel("ready", "Ferry is ready", NotificationManager.IMPORTANCE_MIN))
        val n = Notification.Builder(this, "ready")
            .setContentTitle("Ferry is ready")
            .setContentText("Your paired computer can find this phone.")
            .setSmallIcon(android.R.drawable.presence_online)
            .setOngoing(true)
            .build()
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(2, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        } else {
            startForeground(2, n)
        }
        Session.startListener(this)
        Tunnel.start(this) // Ferry anywhere: paired computers can reach this phone over any network
        Session.autoConnect(this)
        return START_STICKY
    }
}
