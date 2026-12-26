package dev.rustbrowser.device

import android.app.Notification
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.util.Log
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat

/**
 * Services that keep the app alive. Android ends the whole app for small mistakes with them,
 * so all of them go through here:
 *
 * - Whoever calls [begin] has to end up in [stay] within seconds, even if there is nothing left
 *   to do. Android waits for that and throws from its own code, where nobody can catch it.
 * - A service that ends while another start of it is on its way counts as one that never did, so
 *   services end with `stopSelfResult` and the number of the latest start, and nobody else stops
 *   them.
 * - Both can be refused: in the background, or because the hours of the day are used up.
 */
object ForegroundWork {
    private const val TAG = "RustBrowser"

    /** Returns whether Android will start it. The work goes on without, while the app lives. */
    fun begin(context: Context, service: Class<out Service>): Boolean = try {
        ContextCompat.startForegroundService(context, Intent(context, service))
        true
    } catch (error: RuntimeException) {
        Log.w(TAG, "${service.simpleName} may not start now: ${error.javaClass.simpleName}")
        false
    }

    /** Returns whether Android lets the app live for the sake of this [type] of work. */
    fun stay(service: Service, id: Int, notification: Notification, type: Int): Boolean {
        if (attempt(service, id, notification, type)) return true
        // Without this second try, Android would end the app for the promise it did not keep.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            attempt(service, id, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SHORT_SERVICE)
        }
        return false
    }

    private fun attempt(service: Service, id: Int, notification: Notification, type: Int): Boolean = try {
        ServiceCompat.startForeground(service, id, notification, type)
        true
    } catch (error: RuntimeException) {
        // Not allowed at the moment, or a permission that a phone maker's Android misses.
        Log.w(TAG, "${service.javaClass.simpleName} may not stay: ${error.javaClass.simpleName}")
        false
    }
}
