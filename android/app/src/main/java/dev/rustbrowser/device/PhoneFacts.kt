package dev.rustbrowser.device

import android.content.Context
import android.os.Build
import dev.rustbrowser.BuildConfig
import dev.rustbrowser.ffi.AppFacts
import java.io.File
import java.io.IOException
import java.security.MessageDigest
import java.time.OffsetDateTime
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** What an error report says about the app and the phone. */
object PhoneFacts {
    /** Reads the whole APK the first time, so that a report names the exact file. */
    suspend fun collect(context: Context): AppFacts = withContext(Dispatchers.IO) {
        AppFacts(
            version = "${BuildConfig.VERSION_NAME}, commit ${BuildConfig.COMMIT}, ${BuildConfig.BUILD_TYPE}",
            engine = "GeckoView ${BuildConfig.GECKOVIEW_VERSION}",
            apkSha256 = hash(File(context.packageCodePath)),
            android = "${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT})",
            device = "${Build.MANUFACTURER} ${Build.MODEL}, ${Build.SUPPORTED_ABIS.firstOrNull()}",
            time = DateTimeFormatter.ISO_OFFSET_DATE_TIME.format(OffsetDateTime.now().truncatedTo(ChronoUnit.SECONDS)),
        )
    }

    @Volatile private var known: String? = null

    private fun hash(apk: File): String = known ?: try {
        val digest = MessageDigest.getInstance("SHA-256")
        apk.inputStream().use { input ->
            val part = ByteArray(1 shl 16)
            while (true) {
                val length = input.read(part)
                if (length < 0) break
                digest.update(part, 0, length)
            }
        }
        digest.digest().joinToString("") { "%02x".format(it) }.also { known = it }
    } catch (error: IOException) {
        "unknown"
    }
}
