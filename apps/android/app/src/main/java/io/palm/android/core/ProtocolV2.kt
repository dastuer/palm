package io.palm.android.core

import org.json.JSONArray
import org.json.JSONObject
import java.net.URI
import java.net.URLDecoder
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.roundToInt

/**
 * Palm Protocol v2 wire codec (matches `spec/protocol-v2.md` & `crates/palm-protocol`).
 *
 * All binary frames are little-endian with Q4 fixed-point (1/16 logical px) sub-pixel deltas.
 */
object ProtocolV2 {
    const val VERSION = 2
    const val Q4_SCALE = 16f

    const val FRAME_MOVE: Byte = 0x01
    const val FRAME_SCROLL: Byte = 0x02
    const val FRAME_BUTTON: Byte = 0x03
    const val FRAME_PINCH: Byte = 0x04
    const val FRAME_GESTURE: Byte = 0x05

    const val UDP_OP_MOVE: Byte = 0x01
    const val UDP_OP_PING: Byte = 0x02
    const val UDP_OP_STOP: Byte = 0x03
    const val UDP_OP_PONG: Byte = 0x82.toByte()
    const val UDP_PING_LEN = 9
    const val UDP_STOP_LEN = 9
    const val UDP_MOVE_LEN = 21

    const val BTN_LEFT: Byte = 0
    const val BTN_RIGHT: Byte = 1
    const val BTN_MIDDLE: Byte = 2

    const val ACTION_UP: Byte = 0
    const val ACTION_DOWN: Byte = 1
    const val ACTION_CLICK: Byte = 2

    const val DIR_UP: Byte = 0
    const val DIR_DOWN: Byte = 1
    const val DIR_LEFT: Byte = 2
    const val DIR_RIGHT: Byte = 3

    enum class ScrollPhase(val code: Byte) {
        MayBegin(0),
        Began(1),
        Changed(2),
        Ended(3),
        MomentumBegin(4),
        MomentumChanged(5),
        MomentumEnd(6),
        Cancelled(7),
    }

    fun toQ4(px: Float): Short {
        val scaled = (px * Q4_SCALE).roundToInt()
        return scaled.coerceIn(Short.MIN_VALUE.toInt(), Short.MAX_VALUE.toInt()).toShort()
    }

    fun moveFrame(dx: Float, dy: Float): ByteArray =
        moveFrameQ4(toQ4(dx).toInt(), toQ4(dy).toInt())

    fun moveFrameQ4(dxQ4: Int, dyQ4: Int): ByteArray =
        ByteBuffer.allocate(5).order(ByteOrder.LITTLE_ENDIAN)
            .put(FRAME_MOVE)
            .putShort(dxQ4.coerceIn(Short.MIN_VALUE.toInt(), Short.MAX_VALUE.toInt()).toShort())
            .putShort(dyQ4.coerceIn(Short.MIN_VALUE.toInt(), Short.MAX_VALUE.toInt()).toShort())
            .array()

    fun parseUdpTokenHex(hex: String?): Long? {
        val clean = hex?.trim().orEmpty()
        if (clean.isEmpty()) return null
        return runCatching { java.lang.Long.parseUnsignedLong(clean, 16) }.getOrNull()
    }

    fun udpPingPacket(token: Long): ByteArray =
        ByteBuffer.allocate(UDP_PING_LEN).order(ByteOrder.LITTLE_ENDIAN)
            .put(UDP_OP_PING)
            .putLong(token)
            .array()

    fun udpStopPacket(token: Long): ByteArray =
        ByteBuffer.allocate(UDP_STOP_LEN).order(ByteOrder.LITTLE_ENDIAN)
            .put(UDP_OP_STOP)
            .putLong(token)
            .array()

    fun udpMovePacket(token: Long, seq: Int, cumXQ4: Int, cumYQ4: Int): ByteArray {
        val out = ByteArray(UDP_MOVE_LEN)
        writeUdpMovePacket(out, token, seq, cumXQ4, cumYQ4)
        return out
    }

    fun writeUdpMovePacket(buf: ByteArray, token: Long, seq: Int, cumXQ4: Int, cumYQ4: Int) {
        buf[0] = UDP_OP_MOVE
        for (i in 0 until 8) buf[1 + i] = ((token ushr (i * 8)) and 0xFF).toByte()
        for (i in 0 until 4) buf[9 + i] = ((seq ushr (i * 8)) and 0xFF).toByte()
        for (i in 0 until 4) buf[13 + i] = ((cumXQ4 ushr (i * 8)) and 0xFF).toByte()
        for (i in 0 until 4) buf[17 + i] = ((cumYQ4 ushr (i * 8)) and 0xFF).toByte()
    }

    fun scrollFrame(phase: ScrollPhase, dx: Float, dy: Float): ByteArray =
        ByteBuffer.allocate(6).order(ByteOrder.LITTLE_ENDIAN)
            .put(FRAME_SCROLL)
            .put(phase.code)
            .putShort(toQ4(dx))
            .putShort(toQ4(dy))
            .array()

    fun buttonFrame(btn: Byte, action: Byte, count: Int = 0): ByteArray =
        byteArrayOf(FRAME_BUTTON, btn, action, count.coerceIn(0, 3).toByte())

    fun pinchFrame(phase: ScrollPhase, deltaPermille: Int): ByteArray =
        ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN)
            .put(FRAME_PINCH)
            .put(phase.code)
            .putShort(deltaPermille.coerceIn(Short.MIN_VALUE.toInt(), Short.MAX_VALUE.toInt()).toShort())
            .array()

    fun gestureFrame(fingers: Int, dir: Byte): ByteArray =
        byteArrayOf(FRAME_GESTURE, fingers.toByte(), dir)

    // ---- JSON control builders ----

    fun hello(deviceId: String, deviceName: String, appVersion: String): JSONObject =
        JSONObject().apply {
            put("type", "hello")
            put("protocol", VERSION)
            put("device_id", deviceId)
            put("device_name", deviceName)
            put("platform", "android")
            put("app_version", appVersion)
        }

    fun pairCred(cred: String): JSONObject =
        JSONObject().put("type", "pair_cred").put("cred", cred)

    fun pairToken(token: String): JSONObject =
        JSONObject().put("type", "pair_token").put("token", token)

    fun pairRequest(): JSONObject =
        JSONObject().put("type", "pair_request")

    fun pairCode(code: String): JSONObject =
        JSONObject().put("type", "pair_code").put("code", code)

    fun key(key: String, down: Boolean): JSONObject =
        JSONObject().put("type", "key").put("key", key).put("down", down)

    fun keyTap(key: String): JSONObject =
        JSONObject().put("type", "key_tap").put("key", key)

    fun keyCombo(keys: List<String>): JSONObject =
        JSONObject().put("type", "key_combo").put("keys", JSONArray(keys))

    fun modifiers(cmd: Boolean, alt: Boolean, ctrl: Boolean, shift: Boolean): JSONObject =
        JSONObject().apply {
            put("type", "modifiers")
            put("cmd", cmd)
            put("alt", alt)
            put("ctrl", ctrl)
            put("shift", shift)
        }

    fun text(s: String): JSONObject =
        JSONObject().put("type", "text").put("text", s)

    fun backspace(count: Int = 1): JSONObject =
        JSONObject().put("type", "backspace").put("count", count.coerceIn(1, 100))

    fun media(action: String): JSONObject =
        JSONObject().put("type", "media").put("action", action)

    fun clipboardSet(text: String, paste: Boolean = false): JSONObject =
        JSONObject().put("type", "clipboard_set").put("text", text).apply {
            if (paste) put("paste", true)
        }

    fun clipboardSetImage(mime: String, dataB64: String, paste: Boolean = false): JSONObject =
        JSONObject().apply {
            put("type", "clipboard_set_image")
            put("mime", mime)
            put("data_b64", dataB64)
            if (paste) put("paste", true)
        }

    fun clipboardGet(): JSONObject =
        JSONObject().put("type", "clipboard_get")

    fun openUrl(url: String): JSONObject =
        JSONObject().put("type", "open_url").put("url", url)

    fun fileAck(id: String, status: String): JSONObject =
        JSONObject().put("type", "file_ack").put("id", id).put("status", status)

    /**
     * RFC 3986 UTF-8 percent-encoder for `X-Palm-Filename` HTTP header (matches Rust `percent_encode_utf8`).
     */
    fun percentEncodeFilename(name: String): String {
        val bytes = name.toByteArray(Charsets.UTF_8)
        val sb = StringBuilder(bytes.size * 2)
        for (b in bytes) {
            val v = b.toInt() and 0xFF
            val isUnreserved = (v in 'A'.code..'Z'.code) ||
                (v in 'a'.code..'z'.code) ||
                (v in '0'.code..'9'.code) ||
                v == '-'.code || v == '_'.code || v == '.'.code || v == '~'.code
            if (isUnreserved) {
                sb.append(v.toChar())
            } else {
                sb.append('%')
                sb.append("0123456789ABCDEF"[v ushr 4])
                sb.append("0123456789ABCDEF"[v and 0x0F])
            }
        }
        return sb.toString()
    }

    fun updatePrefs(
        naturalScroll: Boolean? = null,
        g3Up: String? = null,
        g3Down: String? = null,
        g3Left: String? = null,
        g3Right: String? = null,
        g4Up: String? = null,
        g4Down: String? = null,
        g4Left: String? = null,
        g4Right: String? = null,
    ): JSONObject = JSONObject().apply {
        put("type", "update_prefs")
        naturalScroll?.let { put("natural_scroll", it) }
        g3Up?.let { put("g3_up", it) }
        g3Down?.let { put("g3_down", it) }
        g3Left?.let { put("g3_left", it) }
        g3Right?.let { put("g3_right", it) }
        g4Up?.let { put("g4_up", it) }
        g4Down?.let { put("g4_down", it) }
        g4Left?.let { put("g4_left", it) }
        g4Right?.let { put("g4_right", it) }
    }

    fun ping(tsMs: Long, rttMs: Int? = null): JSONObject =
        JSONObject().put("type", "ping").put("ts", tsMs).apply {
            if (rttMs != null && rttMs >= 0) put("rtt_ms", rttMs)
        }
}

data class ParsedPairTarget(
    val host: String,
    val port: Int,
    val token: String?,
    val serverId: String?,
    val serverName: String?,
) {
    val address: String get() = "$host:$port"
}

object PairUriParser {
    /**
     * Parses `palm://pair?h=<ip>&p=<port>&t=<token>&id=<id>&n=<name>`, `http://ip:port`, or `ip:port`.
     */
    fun parse(rawInput: String): ParsedPairTarget? {
        val raw = rawInput.trim()
        if (raw.isEmpty()) return null

        if (raw.startsWith("palm://", ignoreCase = true)) {
            return runCatching {
                val uri = URI(raw)
                val params = parseQuery(uri.rawQuery.orEmpty())
                val host = params["h"]?.takeIf { it.isNotBlank() } ?: return null
                val port = params["p"]?.toIntOrNull()?.takeIf { it in 1..65535 } ?: 8787
                val token = params["t"]?.takeIf { it.isNotBlank() }
                val id = params["id"]?.takeIf { it.isNotBlank() }
                val name = params["n"]?.takeIf { it.isNotBlank() }
                ParsedPairTarget(host, port, token, id, name)
            }.getOrNull()
        }

        val cleaned = raw.removePrefix("http://").removePrefix("https://").substringBefore("/")
        val parts = cleaned.split(":")
        val host = parts[0].trim()
        if (host.isEmpty()) return null
        val port = parts.getOrNull(1)?.toIntOrNull()?.takeIf { it in 1..65535 } ?: 8787
        return ParsedPairTarget(host, port, token = null, serverId = null, serverName = null)
    }

    private fun parseQuery(query: String): Map<String, String> {
        if (query.isEmpty()) return emptyMap()
        val out = LinkedHashMap<String, String>()
        for (pair in query.split("&")) {
            val eq = pair.indexOf('=')
            if (eq <= 0) continue
            val k = URLDecoder.decode(pair.substring(0, eq), "UTF-8")
            val v = URLDecoder.decode(pair.substring(eq + 1), "UTF-8")
            out[k] = v
        }
        return out
    }
}

object ShareLinkExtractor {
    // Stop at whitespace, unsafe delimiters, CJK symbols/punctuation, fullwidth punctuation, or curly quotes.
    private val URL_REGEX = Regex(
        """https?://[^\s<>"'{}|\\^`\[\]\u2018-\u201F\u3000-\u303F\uFF00-\uFFEF]+""",
        RegexOption.IGNORE_CASE,
    )
    private const val TRAILING_PUNCT = ".,;:!?)]}>"

    /**
     * Extracts the first valid http/https URL from shared text (e.g. "【标题】 https://b23.tv/xxx 复制打开").
     */
    fun extractFirstHttpUrl(raw: String?): String? {
        val text = raw?.trim().orEmpty()
        if (text.isEmpty()) return null
        val match = URL_REGEX.find(text)?.value ?: return null
        var candidate = match
        while (candidate.isNotEmpty() && candidate.last() in TRAILING_PUNCT) {
            // Keep balanced closing parenthesis when URL itself contains '(' (e.g. Wikipedia links).
            if (candidate.last() == ')' && candidate.count { it == '(' } >= candidate.count { it == ')' }) {
                break
            }
            candidate = candidate.dropLast(1)
        }
        val lower = candidate.lowercase()
        val afterScheme = when {
            lower.startsWith("https://") -> candidate.substring(8)
            lower.startsWith("http://") -> candidate.substring(7)
            else -> return null
        }
        val host = afterScheme.substringBefore('/').substringBefore('?').substringBefore('#')
        return if (host.isNotBlank() && !host.startsWith("-")) candidate else null
    }
}
