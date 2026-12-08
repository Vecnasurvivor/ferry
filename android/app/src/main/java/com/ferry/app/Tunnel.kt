package com.ferry.app

import android.content.Context
import android.util.Log

/**
 * Ferry anywhere (the Rust library in tunnel/, built with iroh): paired computers reach this phone by its key over any
 * network, mobile data included. Only computers whose key this phone learned over an already-trusted link get in, and
 * what they reach is the normal Ferry listener, so the usual encrypted link and its secret still apply on top.
 */
object Tunnel {
    @Volatile var id: String? = null
        private set

    @JvmStatic private external fun nativeStart(ctx: Context, secretHex: String, port: Int): String
    @JvmStatic private external fun nativeId(secretHex: String): String
    @JvmStatic private external fun nativeAllow(idsCsv: String)
    @JvmStatic private external fun nativeNetworkChanged()

    @Volatile private var started = false

    /**
     * Learns this phone's id at once (it comes from the saved key, no network needed, so the very next greeting can carry
     * it), then starts the endpoint in the background. Safe to call often.
     */
    fun start(ctx: Context) {
        val app = ctx.applicationContext
        val key = synchronized(this) {
            if (id != null) return
            try {
                System.loadLibrary("ferry_tunnel")
                val prefs = Store.prefs(app)
                val key = prefs.getString("iroh_key", null) ?: Wire.hex(Wire.randomBytes(32)).also { prefs.edit().putString("iroh_key", it).apply() }
                id = nativeId(key).ifEmpty { null }
                key
            } catch (e: Throwable) {
                Log.w("Ferry", "anywhere is not available", e)
                return
            }
        }
        Thread {
            try {
                nativeStart(app, key, Wire.PHONE_PORT)
                started = true
                Log.d("Ferry", "anywhere: ready")
                allow(app)
                watchNetwork(app)
            } catch (e: Throwable) {
                Log.w("Ferry", "anywhere could not start", e)
            }
        }.start()
    }

    /**
     * iroh cannot see Android's network changes itself (its own docs say so): tell it whenever the network the phone
     * uses appears, goes or changes, or after switching Wi-Fi off it keeps talking through a network that is gone.
     */
    private fun watchNetwork(app: Context) {
        val cm = app.getSystemService(android.net.ConnectivityManager::class.java) ?: return
        cm.registerDefaultNetworkCallback(object : android.net.ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: android.net.Network) = changed()
            override fun onLost(network: android.net.Network) = changed()
            override fun onLinkPropertiesChanged(network: android.net.Network, lp: android.net.LinkProperties) = changed()
            private fun changed() {
                Log.d("Ferry", "anywhere: network changed")
                nativeNetworkChanged()
            }
        })
    }

    /** Remember the key of the computer with this pairing id (learned over the trusted link) and let it in. */
    fun remember(ctx: Context, computerId: String, key: String) {
        if (key.length != 64) return
        Store.prefs(ctx).edit().putString("iroh_$computerId", key).apply()
        Log.d("Ferry", "anywhere: saved the computer's key")
        allow(ctx)
    }

    /** Lets in exactly the computers this phone is still paired with. */
    fun allow(ctx: Context) {
        if (!started) return // start() lets them in once the endpoint is up
        val prefs = Store.prefs(ctx)
        nativeAllow(Store.computers(ctx).mapNotNull { prefs.getString("iroh_${it.id}", null) }.joinToString(","))
    }
}
