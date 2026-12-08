package com.ferry.app

import android.Manifest
import android.content.ContentUris
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.os.BatteryManager
import android.os.Build
import android.provider.MediaStore
import android.util.Base64
import android.util.Size
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream

/** What your computer shows about this phone: battery, new notifications and photos. For you only, never for agents. */
object Mirror {
    val PHOTOS: String get() = if (Build.VERSION.SDK_INT >= 33) Manifest.permission.READ_MEDIA_IMAGES else Manifest.permission.READ_EXTERNAL_STORAGE

    private var batteryAt = 0L

    /** Called on every ping from the computer; tells it the battery twice a minute. */
    fun battery(ctx: Context) {
        val now = android.os.SystemClock.elapsedRealtime()
        if (now - batteryAt < 30_000) return
        batteryAt = now
        val b = ctx.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED)) ?: return
        val level = b.getIntExtra(BatteryManager.EXTRA_LEVEL, -1) * 100 / b.getIntExtra(BatteryManager.EXTRA_SCALE, 100)
        send(JSONObject().put("e", "battery").put("level", level).put("charging", b.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) != 0).put("notes", Notes.allowed(ctx)))
    }

    /** A new connection hears the battery at once. */
    fun reset() { batteryAt = 0 }

    private fun send(event: JSONObject) {
        Thread { try { Session.sendEvent(event) } catch (_: Exception) { } }.start() // no network on the main thread
    }

    private fun allowed(ctx: Context) {
        if (ctx.checkSelfPermission(PHOTOS) != PackageManager.PERMISSION_GRANTED) {
            throw Exception("Photos are not allowed yet. Open Ferry on the phone and tap Allow photos (you can do that from the screen view).")
        }
    }

    private val images = MediaStore.Images.Media.EXTERNAL_CONTENT_URI

    /** One page of the newest pictures, with small previews. */
    fun photos(ctx: Context, offset: Int, album: String = ""): JSONObject {
        allowed(ctx)
        val items = JSONArray()
        var more = false
        val columns = arrayOf(MediaStore.Images.Media._ID, MediaStore.Images.Media.DISPLAY_NAME)
        val only = if (album.isEmpty()) null else "${MediaStore.Images.Media.BUCKET_ID} = ?"
        ctx.contentResolver.query(images, columns, only, if (only == null) null else arrayOf(album), "${MediaStore.Images.Media.DATE_ADDED} DESC")?.use { c ->
            var row = offset
            while (items.length() < 24 && c.moveToPosition(row++)) {
                val id = c.getLong(0)
                val thumb = try { ctx.contentResolver.loadThumbnail(ContentUris.withAppendedId(images, id), Size(192, 192), null) } catch (e: Exception) { continue }
                val png = ByteArrayOutputStream().also { thumb.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
                thumb.recycle()
                items.put(JSONObject().put("id", id).put("name", c.getString(1).orEmpty()).put("thumb", Base64.encodeToString(png, Base64.NO_WRAP)))
            }
            more = row < c.count
            return JSONObject().put("items", items).put("next", row).put("more", more)
        }
        return JSONObject().put("items", items).put("next", 0).put("more", more)
    }

    /** The phone's picture folders (Camera, Screenshots, WhatsApp Images …) with how many each holds, Camera first. */
    fun albums(ctx: Context): JSONObject {
        allowed(ctx)
        val names = LinkedHashMap<String, String>()
        val counts = HashMap<String, Int>()
        val columns = arrayOf(MediaStore.Images.Media.BUCKET_ID, MediaStore.Images.Media.BUCKET_DISPLAY_NAME)
        ctx.contentResolver.query(images, columns, null, null, null)?.use { c ->
            while (c.moveToNext()) {
                val id = c.getString(0) ?: continue
                names[id] = c.getString(1) ?: "Other"
                counts[id] = (counts[id] ?: 0) + 1
            }
        }
        val items = JSONArray()
        names.keys.sortedWith(compareBy<String> { names[it] != "Camera" }.thenByDescending { counts[it] })
            .forEach { items.put(JSONObject().put("album", it).put("name", names[it]).put("count", counts[it])) }
        return JSONObject().put("items", items)
    }

    /** Moves one picture to Android's trash, where it stays about 30 days before it is gone for good. */
    fun delete(ctx: Context, id: Long) {
        if (!android.os.Environment.isExternalStorageManager()) {
            throw Exception("Deleting is not allowed yet. Open Ferry on the phone and tap Allow deleting.")
        }
        val trashed = android.content.ContentValues().apply { put(MediaStore.MediaColumns.IS_TRASHED, 1) }
        if (ctx.contentResolver.update(ContentUris.withAppendedId(images, id), trashed, null, null) == 0) throw Exception("The phone could not delete that photo.")
    }

    /** Sends one picture, full size, the same way as any file you send: it lands in Downloads/Ferry on the computer. */
    fun photo(ctx: Context, id: Long) {
        allowed(ctx)
        val app = ctx.applicationContext
        val uri = ContentUris.withAppendedId(images, id)
        val there = app.contentResolver.query(uri, arrayOf(MediaStore.MediaColumns._ID), null, null, null)?.use { it.moveToFirst() } == true
        if (!there) throw Exception("That photo is no longer on the phone.")
        android.os.Handler(app.mainLooper).post { Transfers.send(app, uri) } // the transfer list lives on the main thread
    }
}
