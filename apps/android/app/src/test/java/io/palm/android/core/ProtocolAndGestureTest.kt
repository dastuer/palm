package io.palm.android.core

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import kotlin.math.abs

/**
 * Verifies Android ProtocolV2 codec and GestureMath against `spec/gesture-vectors.json`
 * (the exact same golden vector suite tested by Rust `palm-protocol`).
 */
class ProtocolAndGestureTest {

    private fun ByteArray.toHex(): String = joinToString("") { "%02x".format(it) }

    private fun loadGoldenJson(): JSONObject {
        val candidates = listOf(
            File("../../spec/gesture-vectors.json"),
            File("../../../spec/gesture-vectors.json"),
            File("spec/gesture-vectors.json"),
        )
        val file = candidates.firstOrNull { it.exists() }
            ?: error("gesture-vectors.json not found from ${File(".").absolutePath}")
        return JSONObject(file.readText())
    }

    @Test
    fun binaryFramesMatchGoldenVectorsByteForByte() {
        val doc = loadGoldenJson()

        val moves = doc.getJSONArray("move_frames")
        for (i in 0 until moves.length()) {
            val item = moves.getJSONObject(i)
            val bytes = ProtocolV2.moveFrame(
                item.getDouble("dx").toFloat(),
                item.getDouble("dy").toFloat(),
            )
            assertEquals(item.getString("bytes_hex"), bytes.toHex())
        }

        val scrolls = doc.getJSONArray("scroll_frames")
        for (i in 0 until scrolls.length()) {
            val item = scrolls.getJSONObject(i)
            val phase = ProtocolV2.ScrollPhase.entries.first { it.code.toInt() == item.getInt("phase") }
            val bytes = ProtocolV2.scrollFrame(
                phase,
                item.getDouble("dx").toFloat(),
                item.getDouble("dy").toFloat(),
            )
            assertEquals(item.getString("bytes_hex"), bytes.toHex())
        }

        val buttons = doc.getJSONArray("button_frames")
        for (i in 0 until buttons.length()) {
            val item = buttons.getJSONObject(i)
            val bytes = ProtocolV2.buttonFrame(
                item.getInt("btn").toByte(),
                item.getInt("action").toByte(),
                item.getInt("count"),
            )
            assertEquals(item.getString("bytes_hex"), bytes.toHex())
        }

        val pinches = doc.getJSONArray("pinch_frames")
        for (i in 0 until pinches.length()) {
            val item = pinches.getJSONObject(i)
            val phase = ProtocolV2.ScrollPhase.entries.first { it.code.toInt() == item.getInt("phase") }
            val bytes = ProtocolV2.pinchFrame(phase, item.getInt("delta_permille"))
            assertEquals(item.getString("bytes_hex"), bytes.toHex())
        }

        val gestures = doc.getJSONArray("gesture_frames")
        for (i in 0 until gestures.length()) {
            val item = gestures.getJSONObject(i)
            val bytes = ProtocolV2.gestureFrame(item.getInt("fingers"), item.getInt("direction").toByte())
            assertEquals(item.getString("bytes_hex"), bytes.toHex())
        }

        val udpMoves = doc.getJSONArray("udp_move_packets")
        for (i in 0 until udpMoves.length()) {
            val item = udpMoves.getJSONObject(i)
            val token = ProtocolV2.parseUdpTokenHex(item.getString("token_hex"))!!
            val bytes = ProtocolV2.udpMovePacket(
                token = token,
                seq = item.getInt("seq"),
                cumXQ4 = item.getInt("cum_x_q4"),
                cumYQ4 = item.getInt("cum_y_q4"),
            )
            assertEquals(item.getString("bytes_hex"), bytes.toHex())
        }
    }

    @Test
    fun accelerationCurveMatchesGoldenVectors() {
        val doc = loadGoldenJson().getJSONObject("acceleration_curve")
        val sens = doc.getDouble("sens").toFloat()
        val samples = doc.getJSONArray("samples")
        for (i in 0 until samples.length()) {
            val s = samples.getJSONObject(i)
            val speed = s.getDouble("speed_dp_per_sec").toFloat()
            val expected = s.getDouble("expected_gain").toFloat()
            val tol = s.getDouble("tolerance").toFloat()
            val actual = GestureMath.accelerationGain(speed, sens, accelerated = true)
            assertTrue(
                "speed=$speed expected=$expected actual=$actual",
                abs(actual - expected) <= tol,
            )
        }
    }

    @Test
    fun scrollAxisBiasSuppressesMicroDriftWithoutBlockingDiagonal() {
        val (dx1, dy1) = GestureMath.applyScrollAxisBias(0.6f, 10f)
        assertTrue(abs(dx1) < 0.15f)
        assertEquals(10f, dy1, 0.001f)

        val (dx2, dy2) = GestureMath.applyScrollAxisBias(6f, 8f)
        assertEquals(6f, dx2, 0.001f)
        assertEquals(8f, dy2, 0.001f)
    }

    @Test
    fun pairUriParserHandlesPalmDeepLinkAndBareAddress() {
        val parsed = PairUriParser.parse(
            "palm://pair?h=192.168.10.100&p=8787&t=abcdef123456&id=srv1&n=Huah%20Mac",
        )
        assertNotNull(parsed)
        assertEquals("192.168.10.100", parsed!!.host)
        assertEquals(8787, parsed.port)
        assertEquals("abcdef123456", parsed.token)
        assertEquals("srv1", parsed.serverId)
        assertEquals("Huah Mac", parsed.serverName)

        val bare = PairUriParser.parse("192.168.1.8:9000")
        assertNotNull(bare)
        assertEquals("192.168.1.8:9000", bare!!.address)
    }
}
