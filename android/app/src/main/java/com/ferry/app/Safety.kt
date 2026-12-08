package com.ferry.app

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.os.Bundle
import android.provider.Settings
import org.json.JSONArray
import org.json.JSONObject

/** The guard said no (kill switch, read-only, sensitive app, a rule set to Block, or you denied it). */
class Refused(msg: String) : Exception(msg)

/**
 * The accessibility settings, jumping straight to Ferry's own toggle where the OS lets an app ask for that
 * (stock Android's fragment-args deep link; harmless if ignored, since MIUI's own Settings app falls back to its list).
 */
fun accessibilityIntent(ctx: Context): Intent {
    val name = ComponentName(ctx, FerryService::class.java).flattenToString()
    return Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        .putExtra(":settings:fragment_args_key", name)
        .putExtra(":settings:show_fragment_args", Bundle().apply { putString(":settings:fragment_args_key", name) })
}

/**
 * Safety rules, enforced on the phone itself so nobody on the network can skip them.
 * Best effort, NOT a security boundary: they stop honest mistakes, not a determined attacker.
 */
object Guard {
    // Matched as substrings of the package name. Keep in sync with engine/src/guard.rs.
    private val SENSITIVE = listOf(
        "bank", "wallet", "paypal", "payment", "easypaisa", "jazzcash", "sadapay", "nayapay", "phonepe", "paytm",
        "venmo", "binance", "coinbase", "metamask", "trustwallet", "keepass", "bitwarden", "1password", "lastpass",
        "dashlane", "authenticator", "authy",
    )

    /**
     * Is this app protected from agents? Your choice wins: `blocked` apps always are, `allow` apps never are.
     * For an app you have not chosen about, the name hints above decide.
     */
    fun isSensitive(pkg: String?, allow: Set<String>, blocked: Set<String> = emptySet()): Boolean {
        val p = pkg.orEmpty().lowercase()
        if (p.isEmpty()) return false
        if (blocked.any { it.lowercase() == p }) return true
        if (allow.any { it.lowercase() == p }) return false
        return SENSITIVE.any { p.contains(it) }
    }
}

/** Settings kept on the phone: paired computers, kill switch, read-only mode, allowed apps. */
object Store {
    fun prefs(c: Context): SharedPreferences = c.getSharedPreferences("ferry", Context.MODE_PRIVATE)

    fun allow(c: Context): Set<String> = names(c, "allow")

    /** Apps you chose to protect yourself, whatever their name. */
    fun blocked(c: Context): Set<String> = names(c, "protect")

    private fun names(c: Context, key: String): Set<String> =
        prefs(c).getString(key, "").orEmpty().split(",").map { it.trim() }.filter { it.isNotEmpty() }.toSet()

    fun setProtected(c: Context, pkg: String, on: Boolean) {
        val allow = if (on) allow(c) - pkg else allow(c) + pkg
        val blocked = if (on) blocked(c) + pkg else blocked(c) - pkg
        prefs(c).edit().putString("allow", allow.joinToString(",")).putString("protect", blocked.joinToString(",")).apply()
    }

    // ---- Computers this phone is paired with. Each has a long-term secret the computer handed out after Allow. ----

    class Computer(val id: String, val secret: String, val name: String, val addrs: List<String>)

    fun computers(c: Context): List<Computer> {
        val arr = try { JSONArray(prefs(c).getString("computers", "[]")) } catch (e: Exception) { JSONArray() }
        return (0 until arr.length()).map { arr.getJSONObject(it) }.map { o ->
            Computer(o.getString("id"), o.getString("secret"), o.getString("name"), o.getJSONArray("addrs").let { a -> (0 until a.length()).map { a.getString(it) } })
        }
    }

    fun saveComputer(c: Context, comp: Computer) {
        val all = computers(c).filter { it.id != comp.id && it.name != comp.name } + comp // one entry per computer name
        val arr = JSONArray()
        all.forEach { arr.put(JSONObject().put("id", it.id).put("secret", it.secret).put("name", it.name).put("addrs", JSONArray(it.addrs))) }
        prefs(c).edit().putString("computers", arr.toString()).apply()
    }

    fun forget(c: Context, id: String) {
        val keep = computers(c).filter { it.id != id }
        val arr = JSONArray()
        keep.forEach { arr.put(JSONObject().put("id", it.id).put("secret", it.secret).put("name", it.name).put("addrs", JSONArray(it.addrs))) }
        prefs(c).edit().putString("computers", arr.toString()).apply()
        Tunnel.allow(c) // a forgotten computer can no longer come in from anywhere
    }
}
