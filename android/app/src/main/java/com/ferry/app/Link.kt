package com.ferry.app

import android.net.Uri
import android.util.Base64
import java.io.DataInputStream
import java.net.InetSocketAddress
import java.net.Socket
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.Mac
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * The encrypted link to the computer. The same wire format as `engine/src/link.rs`, read that file's header first.
 * Frames are a u32 length, then ChaCha20-Poly1305 of [type byte, payload] with a per-direction counter as the nonce.
 */
object Wire {
    const val HELLO = 1
    const val WELCOME = 2
    const val ALLOW = 3
    const val DENY = 4
    const val PAIRED = 5
    const val VIDEO_INFO = 6
    const val VIDEO = 7
    const val CMD = 8
    const val REPLY = 9
    const val PING = 10
    const val PONG = 11
    const val BYE = 12
    const val AUDIO = 13 // phone -> computer: 48 kHz stereo 16-bit PCM
    const val EVENT = 14 // phone -> computer: {"e":"ask"|"ask_done"|"rules", ...}
    const val ANSWER = 15 // computer -> phone: {"id","allow"}
    const val FILE = 16 // either way: file transfer control, JSON (see Transfers.kt and engine/src/transfer.rs)
    const val FILE_DATA = 17 // either way: 4-byte transfer id, then file bytes
    const val CLIP = 18 // either way: {"text","paste"} sets the clipboard, {"get":true} asks for it

    const val COMPUTER_PORT = 8767 // where the computer listens
    const val PHONE_PORT = 8768 // where this phone listens while it shows a pairing code

    private val MAGIC = "FRY1".toByteArray()
    private val random = SecureRandom()

    fun hmac(key: ByteArray, vararg parts: ByteArray): ByteArray {
        val m = Mac.getInstance("HmacSHA256")
        m.init(SecretKeySpec(key, "HmacSHA256"))
        parts.forEach { m.update(it) }
        return m.doFinal()
    }

    fun randomBytes(n: Int) = ByteArray(n).also { random.nextBytes(it) }

    fun hex(b: ByteArray) = b.joinToString("") { "%02x".format(it) }

    fun unhex(s: String) = ByteArray(s.length / 2) { s.substring(it * 2, it * 2 + 2).toInt(16).toByte() }

    fun unb64(s: String): ByteArray = Base64.decode(s, Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP)

    /** The 16-character code the phone shows (dashes and case do not matter) as a key id and a secret. */
    fun fromCode(code: String): Pair<ByteArray, ByteArray> {
        val clean = code.filter { it.isLetterOrDigit() }.uppercase().toByteArray()
        return hmac("ferry code id".toByteArray(), clean).copyOf(8) to hmac("ferry code secret".toByteArray(), clean)
    }

    /** 16 characters from a 32-symbol alphabet (80 random bits). No look-alike characters (0/O, 1/I). */
    fun newCode(): String {
        val chars = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789"
        return (1..16).map { chars[random.nextInt(chars.length)] }.joinToString("")
    }

    /** We dial the computer. */
    fun dial(host: String, port: Int, id: ByteArray, secret: ByteArray, timeoutMs: Int): Link {
        val s = Socket()
        try {
            s.connect(InetSocketAddress(host, port), timeoutMs)
            s.soTimeout = timeoutMs
            val nd = randomBytes(16)
            s.getOutputStream().apply { write(MAGIC + id + nd); flush() }
            val nl = ByteArray(16)
            DataInputStream(s.getInputStream()).readFully(nl)
            return Link(s, id, secret, nd, nl, asPhone = true)
        } catch (e: Exception) {
            try { s.close() } catch (_: Exception) { }
            throw e
        }
    }

    /** The computer connected to us. `secretFor` returns the secret for a key id, or null to hang up. */
    fun accept(s: Socket, secretFor: (ByteArray) -> ByteArray?): Link {
        try {
            s.soTimeout = 5000
            val head = ByteArray(28)
            DataInputStream(s.getInputStream()).readFully(head)
            if (!head.copyOf(4).contentEquals(MAGIC)) throw Exception("not a Ferry connection")
            val id = head.copyOfRange(4, 12)
            val nd = head.copyOfRange(12, 28)
            val secret = secretFor(id) ?: throw Exception("unknown pairing")
            val nl = randomBytes(16)
            s.getOutputStream().apply { write(nl); flush() }
            return Link(s, id, secret, nd, nl, asPhone = true)
        } catch (e: Exception) {
            try { s.close() } catch (_: Exception) { }
            throw e
        }
    }
}

class Link(private val sock: Socket, val keyId: ByteArray, secret: ByteArray, nd: ByteArray, nl: ByteArray, asPhone: Boolean) {
    private val sendKey = SecretKeySpec(Wire.hmac(secret, (if (asPhone) "ferry phone>computer" else "ferry computer>phone").toByteArray(), nd, nl), "ChaCha20")
    private val recvKey = SecretKeySpec(Wire.hmac(secret, (if (asPhone) "ferry computer>phone" else "ferry phone>computer").toByteArray(), nd, nl), "ChaCha20")
    private val input = DataInputStream(sock.getInputStream().buffered(65536))
    private val output = sock.getOutputStream()
    private var sendCount = 0L
    private var recvCount = 0L
    private val sendLock = Any()

    val peerIp: String get() = sock.inetAddress?.hostAddress.orEmpty()

    init {
        sock.tcpNoDelay = true
        sock.sendBufferSize = 96 * 1024 // small on purpose: a slow network should push back to the app, which drops frames, instead of hiding delay in a big buffer
        sock.soTimeout = 0
    }

    private fun nonce(n: Long) = ByteArray(12).also { for (i in 0 until 8) it[11 - i] = (n shr (8 * i)).toByte() }

    fun send(type: Int, payload: ByteArray = ByteArray(0)) {
        synchronized(sendLock) {
            val n = sendCount
            val c = Cipher.getInstance("ChaCha20-Poly1305")
            c.init(Cipher.ENCRYPT_MODE, sendKey, IvParameterSpec(nonce(n)))
            val ct = c.doFinal(byteArrayOf(type.toByte()) + payload)
            val len = ct.size
            output.write(byteArrayOf((len shr 24).toByte(), (len shr 16).toByte(), (len shr 8).toByte(), len.toByte()))
            output.write(ct)
            output.flush()
            sendCount = n + 1 // only a frame that really went out uses up its number, or the computer would reject every later one
        }
    }

    /** Waits for the next frame. Any exception (also a frame that fails the check) means the link is over. */
    fun recv(): Pair<Int, ByteArray> {
        val len = input.readInt()
        if (len < 17 || len > (8 shl 20)) throw Exception("bad frame size")
        val ct = ByteArray(len)
        input.readFully(ct)
        val c = Cipher.getInstance("ChaCha20-Poly1305")
        c.init(Cipher.DECRYPT_MODE, recvKey, IvParameterSpec(nonce(recvCount++)))
        val plain = c.doFinal(ct)
        return (plain[0].toInt() and 0xff) to plain.copyOfRange(1, plain.size)
    }

    /** From now on a link that stays silent this long is dead and `recv` throws. */
    fun deadAfter(ms: Int) {
        if (sock.soTimeout != ms) sock.soTimeout = ms
    }

    fun close() {
        try { sock.close() } catch (_: Exception) { }
    }
}

/** What the QR code on the computer carries. */
class Invite(val name: String, val addrs: List<String>, val id: ByteArray, val secret: ByteArray) {
    companion object {
        fun parse(text: String): Invite? = try {
            val u = Uri.parse(text.trim())
            if (u.scheme != "ferry" || u.host != "pair" || u.getQueryParameter("v") != "1") null
            else Invite(
                u.getQueryParameter("n") ?: "Computer",
                (u.getQueryParameter("a") ?: "").split(",").filter { it.isNotBlank() },
                Wire.unhex(u.getQueryParameter("i")!!),
                Wire.unb64(u.getQueryParameter("k")!!),
            ).takeIf { it.id.size == 8 && it.secret.size == 32 && it.addrs.isNotEmpty() }
        } catch (e: Exception) {
            null
        }
    }
}
