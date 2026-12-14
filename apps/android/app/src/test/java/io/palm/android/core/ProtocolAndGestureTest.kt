package io.palm.android.core

import io.palm.android.ui.classifyRailSwipe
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
    fun twoFingerScrollDoesNotFalseTriggerPinch() {
        // 1. Parallel vertical scroll
        assertEquals(
            TwoFingerIntent.Scroll,
            GestureMath.classifyTwoFinger(
                startAX = 100f, startAY = 200f,
                startBX = 140f, startBY = 200f,
                curAX = 100f, curAY = 208f,
                curBX = 140f, curBY = 208f,
            ),
        )

        // 2. Staggered vertical scroll: fingers stacked 40dp apart, one finger still, other slides 14dp
        // (Previously crossed both 22% ratio and 12dp delta before scroll dead zone and locked into Pinch!)
        assertEquals(
            TwoFingerIntent.Scroll,
            GestureMath.classifyTwoFinger(
                startAX = 100f, startAY = 200f,
                startBX = 100f, startBY = 240f,
                curAX = 100f, curAY = 200f,
                curBX = 100f, curBY = 254f,
            ),
        )

        // 3. Staggered scroll even before center reaches 7dp must stay Undecided, never Pinch
        assertEquals(
            TwoFingerIntent.Undecided,
            GestureMath.classifyTwoFinger(
                startAX = 100f, startAY = 200f,
                startBX = 100f, startBY = 240f,
                curAX = 100f, curAY = 200f,
                curBX = 100f, curBY = 253f,
            ),
        )

        // 4. Uneven-speed same-direction scroll (both move down, one much faster than the other)
        assertEquals(
            TwoFingerIntent.Scroll,
            GestureMath.classifyTwoFinger(
                startAX = 100f, startAY = 200f,
                startBX = 100f, startBY = 240f,
                curAX = 100f, curAY = 204f,
                curBX = 100f, curBY = 260f,
            ),
        )

        // 5. Side-by-side scroll with accidental outward finger splay
        assertEquals(
            TwoFingerIntent.Scroll,
            GestureMath.classifyTwoFinger(
                startAX = 100f, startAY = 200f,
                startBX = 135f, startBY = 200f,
                curAX = 93f, curAY = 212f,
                curBX = 142f, curBY = 212f,
            ),
        )

        // 6. Pure two-finger rotation without zoom must not trigger Pinch
        assertEquals(
            TwoFingerIntent.Undecided,
            GestureMath.classifyTwoFinger(
                startAX = 100f, startAY = 200f,
                startBX = 160f, startBY = 200f,
                curAX = 104f, curAY = 185f,
                curBX = 156f, curBY = 215f,
            ),
        )
    }

    @Test
    fun intentionalTwoFingerPinchStillRecognizesReliably() {
        // 1. Symmetric spread (zoom in)
        assertEquals(
            TwoFingerIntent.Pinch,
            GestureMath.classifyTwoFinger(
                startAX = 100f, startAY = 200f,
                startBX = 150f, startBY = 200f,
                curAX = 92f, curAY = 200f,
                curBX = 158f, curBY = 200f,
            ),
        )

        // 2. Wide-start pinch in (zoom out) capped cleanly without requiring huge travel
        assertEquals(
            TwoFingerIntent.Pinch,
            GestureMath.classifyTwoFinger(
                startAX = 60f, startAY = 200f,
                startBX = 240f, startBY = 200f,
                curAX = 74f, curAY = 200f,
                curBX = 226f, curBY = 200f,
            ),
        )

        // 3. Diagonal asymmetric zoom-in with mild hand drift
        assertEquals(
            TwoFingerIntent.Pinch,
            GestureMath.classifyTwoFinger(
                startAX = 100f, startAY = 242f,
                startBX = 142f, startBY = 200f,
                curAX = 94f, curAY = 247f,
                curBX = 153f, curBY = 197f,
            ),
        )

        // 4. Disabled pinch setting never locks into Pinch
        assertEquals(
            TwoFingerIntent.Undecided,
            GestureMath.classifyTwoFinger(
                startAX = 100f, startAY = 200f,
                startBX = 150f, startBY = 200f,
                curAX = 80f, curAY = 200f,
                curBX = 170f, curBY = 200f,
                pinchEnabled = false,
            ),
        )
    }

    @Test
    fun pinchDeltaPermilleClampsSmallSpacingFloor() {
        // Normal spacing (~100dp): +10dp -> +100 permille
        assertEquals(100f, GestureMath.pinchDeltaPermille(100f, 110f), 0.1f)
        // Close spacing (15dp -> 10dp): clamped by 48dp floor so jitter doesn't explode zoom-out steps
        val closeDelta = GestureMath.pinchDeltaPermille(15f, 10f)
        assertTrue("expected bounded delta, got $closeDelta", closeDelta > -120f && closeDelta < -90f)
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

    @Test
    fun semVerOrderingFollowsSemVer2() {
        fun v(s: String) = SemVer.parse(s)!!
        assertTrue(v("v2.1.0") > v("2.0.1"))
        assertTrue(v("2.2.0") > v("2.2.0-rc.1"))
        assertTrue(v("2.2.0-rc.1") > v("2.2.0-beta.10"))
        assertTrue(v("2.2.0-beta.10") > v("2.2.0-beta.2"))
        assertTrue(v("2.2.0-beta.2") > v("2.2.0-alpha.9"))
        assertTrue(v("2.2.0-alpha.1") > v("2.1.9"))
        assertEquals(0, v("v2.1.0+build.42").compareTo(v("2.1.0")))
        assertEquals(null, SemVer.parse("invalid-tag"))
    }

    @Test
    fun updateChannelSelectionAndMirrorRewritingWork() {
        val githubJson = """
            [
              {
                "tag_name": "v2.2.0-beta.1",
                "draft": false,
                "prerelease": true,
                "body": "Beta notes",
                "html_url": "https://github.com/dastuer/palm/releases/tag/v2.2.0-beta.1",
                "assets": [
                  {
                    "name": "palm-v2.2.0-beta.1-android.apk",
                    "browser_download_url": "https://github.com/dastuer/palm/releases/download/v2.2.0-beta.1/palm-v2.2.0-beta.1-android.apk",
                    "size": 2100000
                  }
                ]
              },
              {
                "tag_name": "v2.1.0",
                "draft": false,
                "prerelease": false,
                "body": "Stable notes",
                "html_url": "https://github.com/dastuer/palm/releases/tag/v2.1.0",
                "assets": [
                  {
                    "name": "palm-v2.1.0-android.apk",
                    "browser_download_url": "https://github.com/dastuer/palm/releases/download/v2.1.0/palm-v2.1.0-android.apk",
                    "size": 2000000
                  }
                ]
              }
            ]
        """.trimIndent()

        val stable = UpdateLogic.selectBestRelease(githubJson, UpdateChannel.STABLE, null)
        assertNotNull(stable)
        assertEquals("2.1.0", stable!!.version)
        assertEquals(false, stable.isPrerelease)

        val mirror = UpdateLogic.resolveSource(UpdateChannel.BETA, "https://ghfast.top")
        assertEquals("https://ghfast.top/", mirror.mirrorPrefix)

        val beta = UpdateLogic.selectBestRelease(githubJson, UpdateChannel.BETA, mirror.mirrorPrefix)
        assertNotNull(beta)
        assertEquals("2.2.0-beta.1", beta!!.version)
        assertTrue(beta.isPrerelease)
        assertEquals(
            "https://ghfast.top/https://github.com/dastuer/palm/releases/download/v2.2.0-beta.1/palm-v2.2.0-beta.1-android.apk",
            beta.downloadUrl,
        )

        val manifestJson = """
            {
              "stable": {
                "version": "2.2.0",
                "notes": "Custom stable",
                "url": "https://example.com/2.2.0",
                "assets": { "android": "https://cdn.example.com/palm-v2.2.0-android.apk" }
              },
              "beta": {
                "version": "2.3.0-beta.1",
                "notes": "Custom beta",
                "url": "https://example.com/2.3.0-beta.1",
                "assets": { "android": "https://cdn.example.com/palm-v2.3.0-beta.1-android.apk" }
              }
            }
        """.trimIndent()

        val customStable = UpdateLogic.selectBestRelease(manifestJson, UpdateChannel.STABLE, null)
        assertEquals("2.2.0", customStable!!.version)
        assertEquals("https://cdn.example.com/palm-v2.2.0-android.apk", customStable.downloadUrl)

        val customBeta = UpdateLogic.selectBestRelease(manifestJson, UpdateChannel.BETA, null)
        assertEquals("2.3.0-beta.1", customBeta!!.version)
    }

    @Test
    fun multiFingerSwipeDirectionClassificationWorks() {
        assertEquals(null, GestureMath.classifySwipeDirection(10f, 10f, 34f))
        assertEquals(ProtocolV2.DIR_RIGHT, GestureMath.classifySwipeDirection(40f, 5f, 34f))
        assertEquals(ProtocolV2.DIR_LEFT, GestureMath.classifySwipeDirection(-40f, -8f, 34f))
        assertEquals(ProtocolV2.DIR_UP, GestureMath.classifySwipeDirection(4f, -38f, 34f))
        assertEquals(ProtocolV2.DIR_DOWN, GestureMath.classifySwipeDirection(-6f, 42f, 34f))

        // Anti-conflict single-finger gesture rail classification
        assertEquals(null, classifyRailSwipe(12f, 8f))
        assertEquals(ProtocolV2.DIR_LEFT, classifyRailSwipe(-32f, 6f))
        assertEquals(ProtocolV2.DIR_RIGHT, classifyRailSwipe(34f, -4f))
        assertEquals(ProtocolV2.DIR_UP, classifyRailSwipe(5f, -25f))
        assertEquals(ProtocolV2.DIR_DOWN, classifyRailSwipe(-4f, 24f))
    }

    @Test
    fun shareLinkExtractorHandlesChineseAppSharesAndRejectsUnsafeSchemes() {
        assertEquals(
            "https://b23.tv/abc123",
            ShareLinkExtractor.extractFirstHttpUrl("【超好用工具】 https://b23.tv/abc123。复制打开"),
        )
        assertEquals(
            "https://zh.wikipedia.org/wiki/触控板",
            ShareLinkExtractor.extractFirstHttpUrl("词条：https://zh.wikipedia.org/wiki/触控板，很好看"),
        )
        assertEquals(
            "https://en.wikipedia.org/wiki/Rust_(programming_language)",
            ShareLinkExtractor.extractFirstHttpUrl("看看这个 https://en.wikipedia.org/wiki/Rust_(programming_language))"),
        )
        assertEquals(
            "http://192.168.1.5:8080/a?x=1&y=2",
            ShareLinkExtractor.extractFirstHttpUrl("http://192.168.1.5:8080/a?x=1&y=2"),
        )
        assertEquals(null, ShareLinkExtractor.extractFirstHttpUrl("file:///etc/passwd"))
        assertEquals(null, ShareLinkExtractor.extractFirstHttpUrl("javascript:alert(1)"))
        assertEquals(null, ShareLinkExtractor.extractFirstHttpUrl("这是一段普通纯文本"))
    }

    @Test
    fun protocolV2BuildersEncodeNewControlMessages() {
        val pasteClip = ProtocolV2.clipboardSet("654321", paste = true)
        assertEquals("clipboard_set", pasteClip.getString("type"))
        assertEquals("654321", pasteClip.getString("text"))
        assertEquals(true, pasteClip.getBoolean("paste"))

        val imgClip = ProtocolV2.clipboardSetImage("image/png", "iVBORw0KGgo=", paste = true)
        assertEquals("clipboard_set_image", imgClip.getString("type"))
        assertEquals("image/png", imgClip.getString("mime"))
        assertEquals("iVBORw0KGgo=", imgClip.getString("data_b64"))
        assertEquals(true, imgClip.getBoolean("paste"))

        val openUrl = ProtocolV2.openUrl("https://example.com")
        assertEquals("open_url", openUrl.getString("type"))
        assertEquals("https://example.com", openUrl.getString("url"))

        val prefs = ProtocolV2.updatePrefs(g4Up = "show_desktop", g4Right = "space_right")
        assertEquals("update_prefs", prefs.getString("type"))
        assertEquals("show_desktop", prefs.getString("g4_up"))
        assertEquals("space_right", prefs.getString("g4_right"))
        assertTrue(!prefs.has("g3_up"))

        val ack = ProtocolV2.fileAck("abc123", "downloaded")
        assertEquals("file_ack", ack.getString("type"))
        assertEquals("abc123", ack.getString("id"))
        assertEquals("downloaded", ack.getString("status"))
    }

    @Test
    fun fileTransferEncodingAndFormattingWork() {
        val encoded = ProtocolV2.percentEncodeFilename("项目报告 2026.pdf")
        assertEquals("%E9%A1%B9%E7%9B%AE%E6%8A%A5%E5%91%8A%202026.pdf", encoded)
        assertEquals("plain_file-1.txt", ProtocolV2.percentEncodeFilename("plain_file-1.txt"))

        assertEquals("512 B", FileTransferManager.formatBytes(512))
        assertEquals("2.0 KB", FileTransferManager.formatBytes(2048))
        assertEquals("1.5 MB", FileTransferManager.formatBytes(1572864))
        assertEquals("1.00 GB", FileTransferManager.formatBytes(1073741824))
    }
}
