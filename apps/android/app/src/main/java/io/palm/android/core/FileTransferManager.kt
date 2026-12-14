package io.palm.android.core

import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import okhttp3.Call
import okhttp3.MediaType.Companion.toMediaTypeOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okio.BufferedSink
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.util.concurrent.TimeUnit

data class SharedFileMeta(
    val uri: Uri,
    val name: String,
    val size: Long,
    val mime: String,
)

enum class TransferDirection { UPLOAD, DOWNLOAD }

data class ActiveTransferProgress(
    val direction: TransferDirection,
    val fileName: String,
    val currentIndex: Int,
    val totalCount: Int,
    val bytesTransferred: Long,
    val totalBytes: Long,
    val bytesPerSec: Long,
) {
    val fraction: Float
        get() = if (totalBytes > 0L) (bytesTransferred.toFloat() / totalBytes.toFloat()).coerceIn(0f, 1f) else -1f
}

sealed interface OfferTransferState {
    data object Pending : OfferTransferState
    data class Downloading(val progress: Float) : OfferTransferState
    data class Saved(val savedUri: Uri, val locationLabel: String) : OfferTransferState
    data class Failed(val reason: String) : OfferTransferState
}

data class HostFileOfferItem(
    val id: String,
    val name: String,
    val size: Long,
    val mime: String,
    val createdAtSec: Long,
    val remoteStatus: String = "pending",
    val state: OfferTransferState = OfferTransferState.Pending,
)

data class SentFileRecord(
    val id: String,
    val name: String,
    val size: Long,
    val mime: String,
    val sentAtMs: Long,
)

data class FileTransferUiState(
    val offers: List<HostFileOfferItem> = emptyList(),
    val sentHistory: List<SentFileRecord> = emptyList(),
    val activeTransfer: ActiveTransferProgress? = null,
    val bannerOffer: HostFileOfferItem? = null,
    val refreshing: Boolean = false,
) {
    val pendingOfferCount: Int
        get() = offers.count { it.state is OfferTransferState.Pending && it.remoteStatus != "downloaded" }
}

/**
 * Authenticated streaming LAN file transfer manager (Phone <-> Computer).
 *
 * Uses a dedicated OkHttpClient separate from PalmConnection's low-latency WebSocket
 * so multi-hundred-MB transfers never impact touchpad latency or buffer whole files in RAM.
 */
class FileTransferManager(
    context: Context,
    private val connection: PalmConnection,
) {
    private val appContext = context.applicationContext
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    private val http = OkHttpClient.Builder()
        .connectTimeout(8, TimeUnit.SECONDS)
        .readTimeout(5, TimeUnit.MINUTES)
        .writeTimeout(5, TimeUnit.MINUTES)
        .retryOnConnectionFailure(false)
        .build()

    private val _uiState = MutableStateFlow(FileTransferUiState())
    val uiState: StateFlow<FileTransferUiState> = _uiState.asStateFlow()

    private val _events = MutableSharedFlow<String>(extraBufferCapacity = 16)
    val events: SharedFlow<String> = _events.asSharedFlow()

    @Volatile private var activeJob: Job? = null
    @Volatile private var activeCall: Call? = null

    init {
        // Automatically sync pending host offers whenever a session authenticates with a fileToken.
        scope.launch {
            connection.state
                .map { Pair(it.targetAddress, it.fileToken) }
                .distinctUntilChanged()
                .collect { (addr, token) ->
                    if (!addr.isNullOrBlank() && !token.isNullOrBlank()) {
                        refreshOffersInternal(addr, token)
                    } else {
                        // Clear transient banner when disconnected, keep local history/saved URIs.
                        _uiState.update { it.copy(bannerOffer = null) }
                    }
                }
        }

        // Real-time push when computer sends a new file offer over WS.
        scope.launch {
            connection.fileOfferArrived.collect { offer ->
                val item = HostFileOfferItem(
                    id = offer.id,
                    name = offer.name,
                    size = offer.size,
                    mime = offer.mime,
                    createdAtSec = offer.createdAtSec,
                    remoteStatus = offer.status,
                    state = OfferTransferState.Pending,
                )
                _uiState.update { cur ->
                    val merged = listOf(item) + cur.offers.filterNot { it.id == item.id }
                    cur.copy(
                        offers = merged,
                        bannerOffer = item,
                    )
                }
            }
        }

        // Real-time removal when host cancels or clears an offer.
        scope.launch {
            connection.fileOfferRemoved.collect { removedId ->
                _uiState.update { cur ->
                    cur.copy(
                        offers = cur.offers.filterNot { it.id == removedId && it.state !is OfferTransferState.Saved },
                        bannerOffer = cur.bannerOffer?.takeIf { it.id != removedId },
                    )
                }
            }
        }
    }

    fun dismissBanner() {
        _uiState.update { it.copy(bannerOffer = null) }
    }

    fun dismissOffer(offerId: String) {
        connection.sendFileAck(offerId, "dismissed")
        _uiState.update { cur ->
            cur.copy(
                offers = cur.offers.filterNot { it.id == offerId },
                bannerOffer = cur.bannerOffer?.takeIf { it.id != offerId },
            )
        }
    }

    fun refreshOffers() {
        val st = connection.state.value
        val addr = st.targetAddress
        val token = st.fileToken
        if (st.phase !is ConnPhase.Connected || addr.isNullOrBlank() || token.isNullOrBlank()) {
            return
        }
        scope.launch {
            refreshOffersInternal(addr, token)
        }
    }

    private fun refreshOffersInternal(addr: String, token: String) {
        _uiState.update { it.copy(refreshing = true) }
        try {
            val req = Request.Builder()
                .url("http://$addr/api/files")
                .header("Authorization", "Bearer $token")
                .get()
                .build()
            http.newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) return
                val body = resp.body?.string() ?: return
                val root = JSONObject(body)
                val offersArr = root.optJSONArray("offers")
                val remoteOffers = buildList {
                    if (offersArr != null) {
                        for (i in 0 until offersArr.length()) {
                            val o = offersArr.optJSONObject(i) ?: continue
                            val id = o.optString("id").trim()
                            val name = o.optString("name").trim()
                            if (id.isEmpty() || name.isEmpty()) continue
                            add(
                                HostFileOfferItem(
                                    id = id,
                                    name = name,
                                    size = o.optLong("size", 0L).coerceAtLeast(0L),
                                    mime = o.optString("mime", "application/octet-stream"),
                                    createdAtSec = o.optLong("created_at", 0L),
                                    remoteStatus = o.optString("status", "pending"),
                                ),
                            )
                        }
                    }
                }
                val receivedArr = root.optJSONArray("received")
                val remoteSent = buildList {
                    if (receivedArr != null) {
                        for (i in 0 until receivedArr.length()) {
                            val o = receivedArr.optJSONObject(i) ?: continue
                            val id = o.optString("id").trim()
                            val name = o.optString("name").trim()
                            if (id.isEmpty() || name.isEmpty()) continue
                            add(
                                SentFileRecord(
                                    id = id,
                                    name = name,
                                    size = o.optLong("size", 0L).coerceAtLeast(0L),
                                    mime = o.optString("mime", "application/octet-stream"),
                                    sentAtMs = o.optLong("created_at", 0L) * 1000L,
                                ),
                            )
                        }
                    }
                }

                _uiState.update { cur ->
                    val existingById = cur.offers.associateBy { it.id }
                    val merged = remoteOffers.map { remote ->
                        val prev = existingById[remote.id]
                        if (prev != null && (prev.state is OfferTransferState.Saved || prev.state is OfferTransferState.Downloading)) {
                            remote.copy(state = prev.state)
                        } else {
                            remote
                        }
                    }
                    val firstPending = merged.firstOrNull {
                        it.state is OfferTransferState.Pending && it.remoteStatus == "pending"
                    }
                    val nextBanner = cur.bannerOffer?.let { curB -> merged.firstOrNull { it.id == curB.id } }
                        ?: firstPending
                    val mergedSent = if (cur.sentHistory.isEmpty()) remoteSent else cur.sentHistory
                    cur.copy(
                        offers = merged,
                        sentHistory = mergedSent,
                        bannerOffer = nextBanner,
                    )
                }
            }
        } catch (_: Throwable) {
            // Silent on background refresh; user can retry manually.
        } finally {
            _uiState.update { it.copy(refreshing = false) }
        }
    }

    fun cancelActiveTransfer() {
        activeCall?.cancel()
        activeJob?.cancel()
        activeCall = null
        activeJob = null
        _uiState.update { it.copy(activeTransfer = null) }
    }

    /**
     * Streams one or more Android content URIs directly to the paired computer's download directory.
     */
    fun uploadUris(uris: List<Uri>) {
        if (uris.isEmpty()) return
        val st = connection.state.value
        val addr = st.targetAddress
        val token = st.fileToken
        if (st.phase !is ConnPhase.Connected || addr.isNullOrBlank()) {
            _events.tryEmit("尚未连接到电脑，请先连接")
            return
        }
        if (token.isNullOrBlank()) {
            _events.tryEmit("电脑端版本较旧，请更新电脑端 Palm 以支持文件互传")
            return
        }
        if (activeJob?.isActive == true) {
            _events.tryEmit("当前有文件正在传输，请稍候")
            return
        }

        val metas = uris.map { queryFileMeta(appContext, it) }
        activeJob = scope.launch {
            var successCount = 0
            var lastSavedName = ""
            try {
                metas.forEachIndexed { index, meta ->
                    if (!isActive) return@launch
                    val savedName = uploadSingleFile(
                        addr = addr,
                        token = token,
                        meta = meta,
                        index = index + 1,
                        totalCount = metas.size,
                    )
                    if (savedName != null) {
                        successCount++
                        lastSavedName = savedName
                    }
                }
                if (successCount == 1) {
                    _events.tryEmit("已发送「$lastSavedName」到电脑")
                } else if (successCount > 1) {
                    _events.tryEmit("已发送 $successCount 个文件到电脑下载目录")
                }
            } catch (_: CancellationException) {
                _events.tryEmit("已取消发送")
            } catch (e: Throwable) {
                _events.tryEmit("发送失败：${e.message ?: "网络异常"}")
            } finally {
                activeCall = null
                _uiState.update { it.copy(activeTransfer = null) }
            }
        }
    }

    private fun uploadSingleFile(
        addr: String,
        token: String,
        meta: SharedFileMeta,
        index: Int,
        totalCount: Int,
    ): String? {
        val mediaType = meta.mime.toMediaTypeOrNull() ?: "application/octet-stream".toMediaTypeOrNull()
        val startMs = System.currentTimeMillis()

        _uiState.update {
            it.copy(
                activeTransfer = ActiveTransferProgress(
                    direction = TransferDirection.UPLOAD,
                    fileName = meta.name,
                    currentIndex = index,
                    totalCount = totalCount,
                    bytesTransferred = 0L,
                    totalBytes = meta.size,
                    bytesPerSec = 0L,
                ),
            )
        }

        val streamingBody = object : RequestBody() {
            override fun contentType() = mediaType

            override fun contentLength(): Long = if (meta.size >= 0L) meta.size else -1L

            override fun writeTo(sink: BufferedSink) {
                val input = appContext.contentResolver.openInputStream(meta.uri)
                    ?: throw IOException("无法读取文件「${meta.name}」")
                input.use { stream ->
                    val buf = ByteArray(STREAM_BUFFER_BYTES)
                    var sent = 0L
                    var lastReportMs = 0L
                    while (true) {
                        val read = stream.read(buf)
                        if (read <= 0) break
                        sink.write(buf, 0, read)
                        sent += read
                        val now = System.currentTimeMillis()
                        if (now - lastReportMs >= 100L || (meta.size > 0 && sent >= meta.size)) {
                            lastReportMs = now
                            val elapsedMs = (now - startMs).coerceAtLeast(1L)
                            val speed = (sent * 1000L) / elapsedMs
                            _uiState.update { cur ->
                                cur.copy(
                                    activeTransfer = ActiveTransferProgress(
                                        direction = TransferDirection.UPLOAD,
                                        fileName = meta.name,
                                        currentIndex = index,
                                        totalCount = totalCount,
                                        bytesTransferred = sent,
                                        totalBytes = if (meta.size > 0L) meta.size else sent,
                                        bytesPerSec = speed,
                                    ),
                                )
                            }
                        }
                    }
                    sink.flush()
                }
            }
        }

        val req = Request.Builder()
            .url("http://$addr/api/files/upload")
            .header("Authorization", "Bearer $token")
            .header("X-Palm-Filename", ProtocolV2.percentEncodeFilename(meta.name))
            .header("X-Palm-Mime", meta.mime)
            .post(streamingBody)
            .build()

        val call = http.newCall(req)
        activeCall = call
        call.execute().use { resp ->
            val rawBody = resp.body?.string().orEmpty()
            if (!resp.isSuccessful) {
                val errMsg = runCatching { JSONObject(rawBody).optString("message") }
                    .getOrNull()
                    ?.takeIf { it.isNotBlank() }
                    ?: "HTTP ${resp.code}"
                throw IOException(errMsg)
            }
            val json = runCatching { JSONObject(rawBody) }.getOrNull()
            val savedId = json?.optString("id")?.ifBlank { null } ?: "${System.currentTimeMillis()}"
            val savedName = json?.optString("name")?.ifBlank { null } ?: meta.name
            val savedSize = json?.optLong("size", meta.size)?.coerceAtLeast(0L) ?: meta.size
            val record = SentFileRecord(
                id = savedId,
                name = savedName,
                size = savedSize,
                mime = meta.mime,
                sentAtMs = System.currentTimeMillis(),
            )
            _uiState.update { cur ->
                cur.copy(sentHistory = (listOf(record) + cur.sentHistory).take(30))
            }
            return savedName
        }
    }

    /**
     * Streams a host-offered file directly into Android Downloads/Palm (`MediaStore.Downloads` on API 29+).
     */
    fun downloadOffer(offerId: String) {
        val st = connection.state.value
        val addr = st.targetAddress
        val token = st.fileToken
        if (st.phase !is ConnPhase.Connected || addr.isNullOrBlank() || token.isNullOrBlank()) {
            _events.tryEmit("连接已断开，请重连电脑后下载")
            return
        }
        val offer = _uiState.value.offers.firstOrNull { it.id == offerId } ?: return
        if (activeJob?.isActive == true) {
            _events.tryEmit("当前有文件正在传输，请稍候")
            return
        }

        activeJob = scope.launch {
            updateOfferState(offerId, OfferTransferState.Downloading(0f))
            val startMs = System.currentTimeMillis()
            var pendingMediaUri: Uri? = null
            var legacyTempFile: File? = null

            try {
                val req = Request.Builder()
                    .url("http://$addr/api/files/$offerId")
                    .header("Authorization", "Bearer $token")
                    .get()
                    .build()

                val call = http.newCall(req)
                activeCall = call
                call.execute().use { resp ->
                    if (!resp.isSuccessful) {
                        val errBody = resp.body?.string().orEmpty()
                        val msg = runCatching { JSONObject(errBody).optString("message") }
                            .getOrNull()
                            ?.takeIf { it.isNotBlank() }
                            ?: "HTTP ${resp.code}"
                        throw IOException(msg)
                    }
                    val body = resp.body ?: throw IOException("空响应体")
                    val total = body.contentLength().takeIf { it > 0L } ?: offer.size

                    val (targetUri, outputStream, locationLabel) = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                        val values = ContentValues().apply {
                            put(MediaStore.Downloads.DISPLAY_NAME, offer.name)
                            put(MediaStore.Downloads.MIME_TYPE, offer.mime)
                            put(MediaStore.Downloads.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/Palm")
                            put(MediaStore.Downloads.IS_PENDING, 1)
                        }
                        val resolver = appContext.contentResolver
                        val inserted = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                            ?: throw IOException("无法创建下载文件")
                        pendingMediaUri = inserted
                        val os = resolver.openOutputStream(inserted)
                            ?: throw IOException("无法打开写入流")
                        Triple(inserted, os, "下载/Palm")
                    } else {
                        val dir = File(
                            appContext.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS),
                            "Palm",
                        ).apply { mkdirs() }
                        val dest = uniqueLocalFile(dir, offer.name)
                        legacyTempFile = dest
                        val uri = FileProvider.getUriForFile(
                            appContext,
                            "${appContext.packageName}.fileprovider",
                            dest,
                        )
                        Triple(uri, FileOutputStream(dest), "应用下载目录/Palm")
                    }

                    body.byteStream().use { input ->
                        outputStream.use { out ->
                            val buf = ByteArray(STREAM_BUFFER_BYTES)
                            var received = 0L
                            var lastReportMs = 0L
                            while (true) {
                                if (!isActive) throw CancellationException("cancelled")
                                val n = input.read(buf)
                                if (n <= 0) break
                                out.write(buf, 0, n)
                                received += n
                                val now = System.currentTimeMillis()
                                if (now - lastReportMs >= 100L || (total > 0 && received >= total)) {
                                    lastReportMs = now
                                    val elapsedMs = (now - startMs).coerceAtLeast(1L)
                                    val speed = (received * 1000L) / elapsedMs
                                    val prog = if (total > 0L) (received.toFloat() / total.toFloat()).coerceIn(0f, 1f) else -1f
                                    _uiState.update { cur ->
                                        cur.copy(
                                            activeTransfer = ActiveTransferProgress(
                                                direction = TransferDirection.DOWNLOAD,
                                                fileName = offer.name,
                                                currentIndex = 1,
                                                totalCount = 1,
                                                bytesTransferred = received,
                                                totalBytes = if (total > 0L) total else received,
                                                bytesPerSec = speed,
                                            ),
                                            offers = cur.offers.map { item ->
                                                if (item.id == offerId) item.copy(state = OfferTransferState.Downloading(prog)) else item
                                            },
                                        )
                                    }
                                }
                            }
                            out.flush()
                        }
                    }

                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && pendingMediaUri != null) {
                        val doneValues = ContentValues().apply {
                            put(MediaStore.Downloads.IS_PENDING, 0)
                        }
                        appContext.contentResolver.update(pendingMediaUri!!, doneValues, null, null)
                        pendingMediaUri = null
                    }
                    legacyTempFile = null

                    connection.sendFileAck(offerId, "downloaded")
                    _uiState.update { cur ->
                        cur.copy(
                            offers = cur.offers.map { item ->
                                if (item.id == offerId) {
                                    item.copy(
                                        remoteStatus = "downloaded",
                                        state = OfferTransferState.Saved(targetUri, locationLabel),
                                    )
                                } else {
                                    item
                                }
                            },
                            bannerOffer = cur.bannerOffer?.takeIf { it.id != offerId },
                        )
                    }
                    _events.tryEmit("已保存「${offer.name}」到 $locationLabel")
                }
            } catch (_: CancellationException) {
                cleanupIncomplete(pendingMediaUri, legacyTempFile)
                updateOfferState(offerId, OfferTransferState.Pending)
                _events.tryEmit("已取消下载")
            } catch (e: Throwable) {
                cleanupIncomplete(pendingMediaUri, legacyTempFile)
                val reason = e.message ?: "下载失败"
                updateOfferState(offerId, OfferTransferState.Failed(reason))
                _events.tryEmit("下载失败：$reason")
            } finally {
                activeCall = null
                _uiState.update { it.copy(activeTransfer = null) }
            }
        }
    }

    private fun cleanupIncomplete(mediaUri: Uri?, tempFile: File?) {
        if (mediaUri != null) {
            runCatching { appContext.contentResolver.delete(mediaUri, null, null) }
        }
        if (tempFile != null && tempFile.exists()) {
            runCatching { tempFile.delete() }
        }
    }

    private fun updateOfferState(offerId: String, state: OfferTransferState) {
        _uiState.update { cur ->
            cur.copy(
                offers = cur.offers.map { if (it.id == offerId) it.copy(state = state) else it },
            )
        }
    }

    companion object {
        private const val STREAM_BUFFER_BYTES = 64 * 1024

        @Volatile
        private var instance: FileTransferManager? = null

        fun shared(context: Context, connection: PalmConnection): FileTransferManager =
            instance ?: synchronized(this) {
                instance ?: FileTransferManager(context.applicationContext, connection).also { instance = it }
            }

        fun queryFileMeta(context: Context, uri: Uri): SharedFileMeta {
            val resolver = context.contentResolver
            val mime = resolver.getType(uri)?.takeIf { it.isNotBlank() } ?: "application/octet-stream"
            var name: String? = null
            var size = -1L

            runCatching {
                resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)
                    ?.use { cursor ->
                        if (cursor.moveToFirst()) {
                            val nameIdx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                            if (nameIdx >= 0 && !cursor.isNull(nameIdx)) {
                                name = cursor.getString(nameIdx)?.trim()?.takeIf { it.isNotEmpty() }
                            }
                            val sizeIdx = cursor.getColumnIndex(OpenableColumns.SIZE)
                            if (sizeIdx >= 0 && !cursor.isNull(sizeIdx)) {
                                size = cursor.getLong(sizeIdx)
                            }
                        }
                    }
            }

            if (name == null) {
                val seg = uri.lastPathSegment?.substringAfterLast('/')?.trim()?.takeIf { it.isNotEmpty() }
                val ext = MimeTypeMap.getSingleton().getExtensionFromMimeType(mime)
                name = when {
                    seg != null && '.' in seg -> seg
                    seg != null && !ext.isNullOrBlank() -> "$seg.$ext"
                    !ext.isNullOrBlank() -> "palm_${System.currentTimeMillis()}.$ext"
                    else -> "palm_${System.currentTimeMillis()}.bin"
                }
            }

            return SharedFileMeta(
                uri = uri,
                name = name!!,
                size = size,
                mime = mime,
            )
        }

        fun openSavedFile(context: Context, uri: Uri, mime: String): Boolean {
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, mime.ifBlank { "*/*" })
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            return runCatching {
                context.startActivity(Intent.createChooser(intent, "打开文件").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                true
            }.getOrDefault(false)
        }

        fun shareSavedFile(context: Context, uri: Uri, mime: String): Boolean {
            val intent = Intent(Intent.ACTION_SEND).apply {
                type = mime.ifBlank { "*/*" }
                putExtra(Intent.EXTRA_STREAM, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            return runCatching {
                context.startActivity(Intent.createChooser(intent, "分享文件").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                true
            }.getOrDefault(false)
        }

        fun formatBytes(bytes: Long): String {
            if (bytes < 0L) return "未知大小"
            val kb = 1024.0
            val mb = kb * 1024.0
            val gb = mb * 1024.0
            val v = bytes.toDouble()
            return when {
                v >= gb -> String.format("%.2f GB", v / gb)
                v >= mb -> String.format("%.1f MB", v / mb)
                v >= kb -> String.format("%.1f KB", v / kb)
                else -> "$bytes B"
            }
        }

        fun formatSpeed(bytesPerSec: Long): String {
            if (bytesPerSec <= 0L) return ""
            return "${formatBytes(bytesPerSec)}/s"
        }

        private fun uniqueLocalFile(dir: File, name: String): File {
            val first = File(dir, name)
            if (!first.exists()) return first
            val dot = name.lastIndexOf('.')
            val stem = if (dot > 0) name.substring(0, dot) else name
            val ext = if (dot > 0) name.substring(dot) else ""
            for (i in 1..999) {
                val cand = File(dir, "$stem ($i)$ext")
                if (!cand.exists()) return cand
            }
            return File(dir, "${stem}_${System.currentTimeMillis()}$ext")
        }
    }
}
