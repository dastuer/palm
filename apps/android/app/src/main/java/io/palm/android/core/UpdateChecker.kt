package io.palm.android.core

import android.content.Context
import android.content.Intent
import androidx.core.content.FileProvider
import io.palm.android.BuildConfig
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import okhttp3.Call
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.util.concurrent.TimeUnit

/**
 * SemVer 2.0.0 version comparator (`[v]major.minor[.patch][-prerelease][+build]`).
 */
data class SemVer(
    val major: Long,
    val minor: Long,
    val patch: Long,
    val pre: List<PreIdent> = emptyList(),
) : Comparable<SemVer> {
    sealed interface PreIdent : Comparable<PreIdent> {
        data class Num(val value: Long) : PreIdent
        data class Alpha(val value: String) : PreIdent

        override fun compareTo(other: PreIdent): Int = when {
            this is Num && other is Num -> this.value.compareTo(other.value)
            this is Num && other is Alpha -> -1
            this is Alpha && other is Num -> 1
            this is Alpha && other is Alpha -> this.value.compareTo(other.value)
            else -> 0
        }
    }

    val isPrerelease: Boolean get() = pre.isNotEmpty()

    override fun compareTo(other: SemVer): Int {
        if (major != other.major) return major.compareTo(other.major)
        if (minor != other.minor) return minor.compareTo(other.minor)
        if (patch != other.patch) return patch.compareTo(other.patch)
        return when {
            pre.isEmpty() && other.pre.isEmpty() -> 0
            pre.isEmpty() -> 1
            other.pre.isEmpty() -> -1
            else -> {
                val n = minOf(pre.size, other.pre.size)
                for (i in 0 until n) {
                    val c = pre[i].compareTo(other.pre[i])
                    if (c != 0) return c
                }
                pre.size.compareTo(other.pre.size)
            }
        }
    }

    companion object {
        fun parse(raw: String): SemVer? {
            var s = raw.trim()
            if (s.startsWith('v') || s.startsWith('V')) {
                s = s.substring(1)
            }
            if (s.isEmpty()) return null
            val withoutBuild = s.substringBefore('+')
            val dashIdx = withoutBuild.indexOf('-')
            val coreStr = if (dashIdx >= 0) withoutBuild.substring(0, dashIdx) else withoutBuild
            val preStr = if (dashIdx >= 0) withoutBuild.substring(dashIdx + 1) else ""

            val parts = coreStr.split('.')
            if (parts.size !in 2..3) return null
            val major = parts[0].toLongOrNull() ?: return null
            val minor = parts[1].toLongOrNull() ?: return null
            val patch = if (parts.size == 3) (parts[2].toLongOrNull() ?: return null) else 0L

            val pre = if (preStr.isEmpty()) {
                emptyList()
            } else {
                preStr.split('.').map { ident ->
                    if (ident.isNotEmpty() && ident.all { it in '0'..'9' }) {
                        ident.toLongOrNull()?.let { PreIdent.Num(it) } ?: PreIdent.Alpha(ident.lowercase())
                    } else {
                        PreIdent.Alpha(ident.lowercase())
                    }
                }
            }
            return SemVer(major, minor, patch, pre)
        }
    }
}

data class ReleaseInfo(
    val version: String,
    val tag: String,
    val isPrerelease: Boolean,
    val publishedAt: String,
    val notes: String,
    val htmlUrl: String,
    val assetName: String?,
    val downloadUrl: String?,
    val assetSize: Long?,
)

data class ResolvedUpdateSource(
    val primaryUrl: String,
    val fallbackUrl: String?,
    val mirrorPrefix: String?,
)

/**
 * Pure JVM-testable release source resolution, JSON parsing, and channel filtering logic.
 */
object UpdateLogic {
    const val GITHUB_LATEST_URL = "https://api.github.com/repos/dastuer/palm/releases/latest"
    const val GITHUB_RELEASES_URL = "https://api.github.com/repos/dastuer/palm/releases?per_page=20"
    const val RELEASES_PAGE_URL = "https://github.com/dastuer/palm/releases"

    fun resolveSource(channel: UpdateChannel, customSource: String): ResolvedUpdateSource {
        val trimmed = customSource.trim()
        val defaultPrimary = if (channel == UpdateChannel.STABLE) GITHUB_LATEST_URL else GITHUB_RELEASES_URL
        val defaultFallback = if (channel == UpdateChannel.STABLE) GITHUB_RELEASES_URL else null

        if (trimmed.isEmpty()) {
            return ResolvedUpdateSource(defaultPrimary, defaultFallback, null)
        }

        val lower = trimmed.lowercase()
        require(lower.startsWith("https://") || lower.startsWith("http://")) {
            "自定义更新源必须以 https:// 或 http:// 开头"
        }

        if (lower.endsWith(".json") || lower.contains("/releases")) {
            return ResolvedUpdateSource(trimmed, null, null)
        }

        val prefix = if (trimmed.endsWith('/')) trimmed else "$trimmed/"
        return ResolvedUpdateSource(defaultPrimary, defaultFallback, prefix)
    }

    private fun rewriteDownloadUrl(raw: String, mirrorPrefix: String?): String {
        if (!mirrorPrefix.isNullOrEmpty() &&
            (raw.startsWith("https://github.com/") || raw.startsWith("https://raw.githubusercontent.com/"))
        ) {
            return mirrorPrefix + raw
        }
        return raw
    }

    private fun JSONObject.optCleanString(key: String): String? {
        if (!has(key) || isNull(key)) return null
        return optString(key).takeIf { it.isNotBlank() }
    }

    private fun parseReleaseObject(
        obj: JSONObject,
        channel: UpdateChannel,
        mirrorPrefix: String?,
    ): Pair<SemVer, ReleaseInfo>? {
        if (obj.optBoolean("draft", false)) return null
        val tag = (obj.optCleanString("tag_name") ?: obj.optCleanString("version"))?.trim() ?: return null
        val sv = SemVer.parse(tag) ?: return null
        val prerelease = obj.optBoolean("prerelease", false) || sv.isPrerelease
        if (channel == UpdateChannel.STABLE && prerelease) return null

        val cleanVersion = tag.removePrefix("v").removePrefix("V")
        val htmlUrl = obj.optCleanString("html_url") ?: obj.optCleanString("url") ?: RELEASES_PAGE_URL
        val notes = (obj.optCleanString("body") ?: obj.optCleanString("notes") ?: "").trim()
        val publishedAt = obj.optCleanString("published_at") ?: ""

        var assetName: String? = null
        var downloadUrl: String? = null
        var assetSize: Long? = null

        val assetsVal = if (obj.has("assets") && !obj.isNull("assets")) obj.opt("assets") else null
        when (assetsVal) {
            is JSONArray -> {
                for (i in 0 until assetsVal.length()) {
                    val asset = assetsVal.optJSONObject(i) ?: continue
                    val name = asset.optCleanString("name") ?: continue
                    if (name.lowercase().endsWith(".apk")) {
                        val dl = asset.optCleanString("browser_download_url") ?: continue
                        assetName = name
                        downloadUrl = rewriteDownloadUrl(dl, mirrorPrefix)
                        assetSize = asset.optLong("size", -1L).takeIf { it > 0 }
                        break
                    }
                }
            }
            is JSONObject -> {
                val dl = assetsVal.optCleanString("android")
                if (dl != null) {
                    downloadUrl = rewriteDownloadUrl(dl, mirrorPrefix)
                    assetName = dl.substringAfterLast('/').takeIf { it.isNotBlank() }
                }
            }
        }

        return sv to ReleaseInfo(
            version = cleanVersion,
            tag = tag,
            isPrerelease = prerelease,
            publishedAt = publishedAt,
            notes = notes,
            htmlUrl = htmlUrl,
            assetName = assetName,
            downloadUrl = downloadUrl,
            assetSize = assetSize,
        )
    }

    fun selectBestRelease(
        jsonBody: String,
        channel: UpdateChannel,
        mirrorPrefix: String?,
    ): ReleaseInfo? {
        val parsed = JSONTokener(jsonBody).nextValue()
        val candidates = ArrayList<Pair<SemVer, ReleaseInfo>>()

        when (parsed) {
            is JSONArray -> {
                for (i in 0 until parsed.length()) {
                    val item = parsed.optJSONObject(i) ?: continue
                    parseReleaseObject(item, channel, mirrorPrefix)?.let { candidates.add(it) }
                }
            }
            is JSONObject -> {
                if (parsed.has("stable") || parsed.has("beta")) {
                    parsed.optJSONObject("stable")?.let { s ->
                        parseReleaseObject(s, channel, mirrorPrefix)?.let { candidates.add(it) }
                    }
                    if (channel == UpdateChannel.BETA) {
                        parsed.optJSONObject("beta")?.let { b ->
                            parseReleaseObject(b, channel, mirrorPrefix)?.let { candidates.add(it) }
                        }
                    }
                } else {
                    parseReleaseObject(parsed, channel, mirrorPrefix)?.let { candidates.add(it) }
                }
            }
        }

        return candidates.maxByOrNull { it.first }?.second
    }
}

sealed interface UpdateUiState {
    data object Idle : UpdateUiState
    data object Checking : UpdateUiState
    data class UpToDate(val latestVersion: String, val checkedAtMs: Long) : UpdateUiState
    data class Available(val info: ReleaseInfo) : UpdateUiState
    data class Downloading(
        val info: ReleaseInfo,
        val progress: Float,
        val downloadedBytes: Long,
        val totalBytes: Long,
    ) : UpdateUiState
    data class ReadyToInstall(val info: ReleaseInfo, val apkFile: File) : UpdateUiState
    data class Error(val message: String) : UpdateUiState
}

class UpdateManager(
    private val appContext: Context,
    private val store: PrefsStore,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    private val apiClient = OkHttpClient.Builder()
        .connectTimeout(12, TimeUnit.SECONDS)
        .readTimeout(12, TimeUnit.SECONDS)
        .followRedirects(true)
        .build()

    private val downloadClient = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
        .followRedirects(true)
        .build()

    private val _state = MutableStateFlow<UpdateUiState>(UpdateUiState.Idle)
    val state: StateFlow<UpdateUiState> = _state.asStateFlow()

    private val _readyToPrompt = MutableSharedFlow<ReleaseInfo>(extraBufferCapacity = 1)
    val readyToPrompt: SharedFlow<ReleaseInfo> = _readyToPrompt.asSharedFlow()

    @Volatile
    private var activeDownloadCall: Call? = null
    private var activeDownloadJob: Job? = null
    private var hasRunStartupCheck = false
    @Volatile
    private var lastAutoPromptedVersion: String? = null

    fun checkOnStartupIfDue() {
        if (hasRunStartupCheck) return
        hasRunStartupCheck = true
        scope.launch { cleanupObsoleteApks() }
        val prefs = store.prefs.value
        if (!prefs.autoCheckUpdates) return
        val now = System.currentTimeMillis()
        if (prefs.lastUpdateCheckMs > 0L && (now - prefs.lastUpdateCheckMs) < AUTO_CHECK_COOLDOWN_MS) {
            return
        }
        checkForUpdates(manual = false)
    }

    fun checkForUpdates(manual: Boolean, onFoundNew: ((ReleaseInfo) -> Unit)? = null) {
        val cur = _state.value
        if (cur is UpdateUiState.Checking || cur is UpdateUiState.Downloading) return

        val prefs = store.prefs.value
        val channel = prefs.updateChannel
        val customSource = prefs.updateSource
        if (manual) {
            _state.value = UpdateUiState.Checking
        }

        scope.launch {
            try {
                val resolved = UpdateLogic.resolveSource(channel, customSource)
                val body = try {
                    fetchJson(resolved.primaryUrl)
                } catch (primaryErr: Exception) {
                    val fb = resolved.fallbackUrl
                    if (fb != null) fetchJson(fb) else throw primaryErr
                }

                val best = UpdateLogic.selectBestRelease(body, channel, resolved.mirrorPrefix)
                    ?: throw IOException("当前渠道（${channel.label}）暂无可用发布版本")

                val now = System.currentTimeMillis()
                store.updatePrefs { it.copy(lastUpdateCheckMs = now) }

                val currentSV = SemVer.parse(BuildConfig.VERSION_NAME)
                    ?: throw IOException("无法解析当前版本号")
                val bestSV = SemVer.parse(best.version)
                    ?: throw IOException("无法解析远端版本号")

                if (bestSV > currentSV) {
                    if (manual && prefs.ignoredUpdateVersion == best.version) {
                        store.updatePrefs { it.copy(ignoredUpdateVersion = "") }
                    }
                    if (!manual && prefs.ignoredUpdateVersion == best.version) {
                        _state.value = UpdateUiState.Available(best)
                        return@launch
                    }

                    // Automatically download the APK once a newer release is found;
                    // prompt the user to confirm installation when download completes.
                    if (best.downloadUrl != null) {
                        downloadUpdate(best, triggeredManually = manual)
                        if (manual) {
                            onFoundNew?.invoke(best)
                        }
                    } else {
                        _state.value = UpdateUiState.Available(best)
                        onFoundNew?.invoke(best)
                    }
                } else {
                    _state.value = UpdateUiState.UpToDate(best.version, now)
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                if (manual) {
                    _state.value = UpdateUiState.Error(e.message ?: "检查更新失败，请检查网络连接")
                }
            }
        }
    }

    fun downloadUpdate(
        info: ReleaseInfo,
        triggeredManually: Boolean = true,
        onReady: ((File) -> Unit)? = null,
    ) {
        val url = info.downloadUrl ?: return
        cancelDownload()

        val updatesDir = File(appContext.cacheDir, "updates").apply { mkdirs() }
        val rawName = info.assetName?.substringAfterLast('/')?.substringAfterLast('\\')
            ?.replace(Regex("[^A-Za-z0-9._-]"), "_")
            ?.takeIf { it.endsWith(".apk", ignoreCase = true) }
            ?: "palm-v${info.version}-android.apk"
        val partFile = File(updatesDir, "$rawName.part")
        val targetFile = File(updatesDir, rawName)

        // Reuse already downloaded and valid cached APK if present.
        if (isValidCachedApk(targetFile, info.assetSize)) {
            _state.value = UpdateUiState.ReadyToInstall(info, targetFile)
            emitPromptIfNeeded(info, force = triggeredManually)
            onReady?.invoke(targetFile)
            return
        }

        // Clean up any previous cached APKs to avoid filling cache.
        updatesDir.listFiles()?.forEach { it.delete() }

        _state.value = UpdateUiState.Downloading(info, 0f, 0L, info.assetSize ?: -1L)

        activeDownloadJob = scope.launch {
            try {
                val req = Request.Builder()
                    .url(url)
                    .header("User-Agent", "Palm/${BuildConfig.VERSION_NAME}")
                    .build()
                val call = downloadClient.newCall(req)
                activeDownloadCall = call
                call.execute().use { resp ->
                    if (!resp.isSuccessful) {
                        throw IOException("下载服务器返回 HTTP ${resp.code}")
                    }
                    val body = resp.body ?: throw IOException("安装包响应为空")
                    val total = body.contentLength().takeIf { it > 0 } ?: (info.assetSize ?: -1L)
                    var downloaded = 0L
                    var lastEmit = 0L

                    body.byteStream().use { input ->
                        FileOutputStream(partFile).use { output ->
                            val buf = ByteArray(16 * 1024)
                            while (isActive) {
                                val read = input.read(buf)
                                if (read == -1) break
                                output.write(buf, 0, read)
                                downloaded += read
                                val now = System.currentTimeMillis()
                                if (now - lastEmit >= 80L || (total > 0 && downloaded >= total)) {
                                    lastEmit = now
                                    val pct = if (total > 0) (downloaded.toFloat() / total.toFloat()).coerceIn(0f, 1f) else -1f
                                    _state.value = UpdateUiState.Downloading(info, pct, downloaded, total)
                                }
                            }
                        }
                    }

                    if (!isActive) {
                        partFile.delete()
                        _state.value = UpdateUiState.Available(info)
                        return@launch
                    }

                    if (!hasZipHeader(partFile)) {
                        throw IOException("下载的安装包格式无效")
                    }

                    if (targetFile.exists()) targetFile.delete()
                    if (!partFile.renameTo(targetFile)) {
                        throw IOException("保存安装包文件失败")
                    }
                    _state.value = UpdateUiState.ReadyToInstall(info, targetFile)
                    emitPromptIfNeeded(info, force = triggeredManually)
                    onReady?.invoke(targetFile)
                }
            } catch (e: CancellationException) {
                partFile.delete()
                _state.value = UpdateUiState.Available(info)
                throw e
            } catch (e: Exception) {
                partFile.delete()
                if (activeDownloadCall?.isCanceled() == true) {
                    _state.value = UpdateUiState.Available(info)
                } else if (triggeredManually) {
                    _state.value = UpdateUiState.Error("下载失败：${e.message ?: "网络异常"}")
                } else {
                    _state.value = UpdateUiState.Available(info)
                }
            } finally {
                activeDownloadCall = null
            }
        }
    }

    private fun emitPromptIfNeeded(info: ReleaseInfo, force: Boolean) {
        if (!force && store.prefs.value.ignoredUpdateVersion == info.version) return
        if (!force && lastAutoPromptedVersion == info.version) return
        lastAutoPromptedVersion = info.version
        _readyToPrompt.tryEmit(info)
    }

    private fun cleanupObsoleteApks() {
        val updatesDir = File(appContext.cacheDir, "updates")
        val curSV = SemVer.parse(BuildConfig.VERSION_NAME) ?: return
        updatesDir.listFiles()?.forEach { file ->
            if (file.name.endsWith(".part")) {
                file.delete()
                return@forEach
            }
            val verToken = Regex("""v(\d+\.\d+(?:\.\d+)?(?:-[A-Za-z0-9.]+)?)""", RegexOption.IGNORE_CASE)
                .find(file.name)?.groupValues?.getOrNull(1)
            val fileSV = verToken?.let { SemVer.parse(it) }
            if (fileSV == null || fileSV <= curSV) {
                file.delete()
            }
        }
    }

    private fun isValidCachedApk(file: File, expectedSize: Long?): Boolean {
        if (!file.exists() || !file.isFile || file.length() <= 0L) return false
        if (expectedSize != null && expectedSize > 0L && file.length() != expectedSize) return false
        return hasZipHeader(file)
    }

    private fun hasZipHeader(file: File): Boolean {
        if (!file.exists() || file.length() < 4L) return false
        return runCatching {
            FileInputStream(file).use { fis ->
                val header = ByteArray(2)
                fis.read(header) == 2 && header[0] == 0x50.toByte() && header[1] == 0x4B.toByte()
            }
        }.getOrDefault(false)
    }

    fun cancelDownload() {
        activeDownloadCall?.cancel()
        activeDownloadCall = null
        activeDownloadJob?.cancel()
        activeDownloadJob = null
        val cur = _state.value
        if (cur is UpdateUiState.Downloading) {
            _state.value = UpdateUiState.Available(cur.info)
        }
    }

    fun installApk(activityContext: Context, apkFile: File): Boolean {
        return runCatching {
            val uri = FileProvider.getUriForFile(
                activityContext,
                "${activityContext.packageName}.fileprovider",
                apkFile,
            )
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, "application/vnd.android.package-archive")
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            activityContext.startActivity(intent)
            true
        }.getOrDefault(false)
    }

    fun destroy() {
        cancelDownload()
        scope.cancel()
    }

    private fun fetchJson(url: String): String {
        val req = Request.Builder()
            .url(url)
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "Palm/${BuildConfig.VERSION_NAME}")
            .build()
        apiClient.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) {
                throw IOException("更新服务器返回 HTTP ${resp.code}")
            }
            return resp.body?.string() ?: throw IOException("更新信息响应为空")
        }
    }

    companion object {
        private const val AUTO_CHECK_COOLDOWN_MS = 12L * 60L * 60L * 1000L
    }
}
