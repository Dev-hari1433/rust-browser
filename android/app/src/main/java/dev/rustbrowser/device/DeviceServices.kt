package dev.rustbrowser.device

import android.Manifest.permission.ACCESS_COARSE_LOCATION
import android.Manifest.permission.ACCESS_FINE_LOCATION
import android.annotation.SuppressLint
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.pm.PackageManager
import android.location.Location
import android.location.LocationManager
import android.net.ConnectivityManager
import android.net.Network
import androidx.core.content.ContextCompat
import androidx.core.location.LocationListenerCompat
import androidx.core.location.LocationManagerCompat
import androidx.core.location.LocationRequestCompat
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.DeviceRequest
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** Lends the clipboard and the location to pages, and watches the network. */
class DeviceServices(private val context: Context, private val engine: BrowserEngine) {
    private val clipboard = context.getSystemService(ClipboardManager::class.java)
    private val locations = context.getSystemService(LocationManager::class.java)

    fun start(scope: CoroutineScope) {
        scope.launch {
            engine.deviceRequests.collect { request ->
                when (request) {
                    is DeviceRequest.WriteClipboard -> copy(request.text)
                    is DeviceRequest.ReadClipboard -> {
                        val text = clipboardText()
                        engine.send { provideClipboard(request.id, text) }
                    }
                    is DeviceRequest.StartLocation -> startLocation(request.highAccuracy)
                    DeviceRequest.StopLocation -> stopLocation()
                }
            }
        }
        context.getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(
            object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) {
                    scope.launch { engine.send { networkChanged() } }
                }
            },
        )
    }

    fun copy(text: String) = clipboard.setPrimaryClip(ClipData.newPlainText(null, text))

    /** Unlike reading it, this does not make Android tell the user about it. */
    fun hasClipboardText(): Boolean =
        clipboard.hasPrimaryClip() && clipboard.primaryClipDescription?.hasMimeType("text/*") == true

    fun clipboardText(): String? =
        clipboard.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(context)?.toString()

    // --- Location ---

    private val listener = LocationListenerCompat(::provide)

    @SuppressLint("MissingPermission") // Checked with canLocate.
    private fun startLocation(highAccuracy: Boolean) {
        stopLocation()
        if (!canLocate(context)) return fail(R.string.location_not_allowed)
        val fine = isGranted(context, ACCESS_FINE_LOCATION)
        val providers = locations.getProviders(true).filter {
            // GPS needs the precise permission, and the passive one may never answer.
            it != LocationManager.PASSIVE_PROVIDER && (fine || it != LocationManager.GPS_PROVIDER)
        }
        if (providers.isEmpty()) return fail(R.string.location_off)

        providers.mapNotNull(locations::getLastKnownLocation)
            .filter { System.currentTimeMillis() - it.time < RECENT_MS }
            .minByOrNull(Location::getAccuracy)
            ?.let(::provide)
        val quality =
            if (highAccuracy) LocationRequestCompat.QUALITY_HIGH_ACCURACY else LocationRequestCompat.QUALITY_LOW_POWER
        val request = LocationRequestCompat.Builder(INTERVAL_MS).setQuality(quality).build()
        val executor = ContextCompat.getMainExecutor(context)
        for (provider in providers) {
            LocationManagerCompat.requestLocationUpdates(locations, provider, request, executor, listener)
        }
    }

    @SuppressLint("MissingPermission") // Needs none to stop.
    private fun stopLocation() = LocationManagerCompat.removeUpdates(locations, listener)

    private fun provide(location: Location) = engine.send {
        provideLocation(location.latitude, location.longitude, location.accuracy.toDouble())
    }

    private fun fail(reason: Int) {
        val text = context.getString(reason)
        engine.showMessage(text)
        engine.send { locationFailed(text) }
    }

    companion object {
        private const val INTERVAL_MS = 5_000L
        private const val RECENT_MS = 60_000L

        fun isGranted(context: Context, permission: String) =
            ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

        fun canLocate(context: Context) =
            isGranted(context, ACCESS_FINE_LOCATION) || isGranted(context, ACCESS_COARSE_LOCATION)
    }
}
