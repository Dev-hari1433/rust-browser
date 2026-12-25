package dev.rustbrowser.device

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import android.os.Build
import android.util.Log
import dev.rustbrowser.ffi.CrashReport
import dev.rustbrowser.ffi.recordCrash
import java.io.File

/**
 * Writes reports about crashes that Rust cannot notice itself. Rust removes addresses and
 * other personal things from them. They stay on the device unless the user shares them.
 */
class Crashes(private val context: Context, private val directory: File) {
    private val seen = context.getSharedPreferences("crashes", Context.MODE_PRIVATE)

    /** Notices exceptions that nobody caught, before they end the app. */
    fun watch() {
        val system = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, error ->
            try {
                recordCrash(directory.path, "android", error.toString(), error.stackTraceToString())
            } catch (problem: Throwable) {
                // Whatever is wrong here must not hide the original error.
                Log.e(TAG, "Could not write a crash report", problem)
            }
            system?.uncaughtException(thread, error)
        }
    }

    /** Asks Android how the app ended before: crashes in native code leave no other trace. */
    fun collect() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        val last = seen.getLong(COLLECTED, 0)
        val exits = context.getSystemService(ActivityManager::class.java)
            .getHistoricalProcessExitReasons(null, 0, MAX_EXITS)
            .filter { it.timestamp > last }
        for (exit in exits) {
            val source = when (exit.reason) {
                ApplicationExitInfo.REASON_CRASH_NATIVE -> "native"
                ApplicationExitInfo.REASON_ANR -> "not responding"
                else -> continue
            }
            recordCrash(directory.path, source, exit.description.orEmpty(), "")
        }
        exits.maxOfOrNull { it.timestamp }?.let { seen.edit().putLong(COLLECTED, it).apply() }
    }

    /** Whether to tell the user about a crash. Crashed pages were already on screen. */
    fun isNews(reports: List<CrashReport>): Boolean =
        reports.any { it.source != "page" && it.atMillis > seen.getLong(OFFERED, 0) }

    fun markSeen(reports: List<CrashReport>) {
        val latest = reports.maxOfOrNull { it.atMillis } ?: return
        seen.edit().putLong(OFFERED, latest).apply()
    }

    private companion object {
        const val TAG = "RustBrowser"
        const val COLLECTED = "collected"
        const val OFFERED = "offered"
        const val MAX_EXITS = 5
    }
}
