package dev.rustbrowser.device

import android.content.Context
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import dev.rustbrowser.ffi.NetworkState

/** Follows the phone's connection, for error messages that name the real reason. */
class NetworkMonitor(context: Context, private val onChange: (NetworkState) -> Unit) {
    private val connectivity = context.getSystemService(ConnectivityManager::class.java)
    private var capabilities: NetworkCapabilities? = null
    private var link: LinkProperties? = null

    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onCapabilitiesChanged(network: Network, networkCapabilities: NetworkCapabilities) {
            capabilities = networkCapabilities
            report()
        }

        override fun onLinkPropertiesChanged(network: Network, linkProperties: LinkProperties) {
            link = linkProperties
            report()
        }

        override fun onLost(network: Network) {
            capabilities = null
            link = null
            report()
        }
    }

    fun start() {
        try {
            // The callback stays silent when there is no network to begin with.
            val network = connectivity.activeNetwork
            capabilities = network?.let(connectivity::getNetworkCapabilities)
            link = network?.let(connectivity::getLinkProperties)
            report()
            connectivity.registerDefaultNetworkCallback(callback, Handler(Looper.getMainLooper()))
        } catch (error: RuntimeException) {
            // Some Android 11 devices refuse this at random. Pages load without it.
            Log.w("RustBrowser", "The connection cannot be watched", error)
            onChange(NetworkState(true, "unknown", false, false, false, false, "unknown"))
        }
    }

    private fun report() {
        val capabilities = capabilities
        fun has(capability: Int) = capabilities?.hasCapability(capability) == true
        onChange(
            NetworkState(
                connected = capabilities != null,
                kind = kind(capabilities),
                validated = has(NetworkCapabilities.NET_CAPABILITY_VALIDATED),
                captivePortal = has(NetworkCapabilities.NET_CAPABILITY_CAPTIVE_PORTAL),
                vpn = capabilities?.hasTransport(NetworkCapabilities.TRANSPORT_VPN) == true,
                metered = capabilities != null && !has(NetworkCapabilities.NET_CAPABILITY_NOT_METERED),
                privateDns = privateDns(),
            ),
        )
    }

    private fun kind(capabilities: NetworkCapabilities?): String {
        val kinds = listOf(
            NetworkCapabilities.TRANSPORT_WIFI to "Wi-Fi",
            NetworkCapabilities.TRANSPORT_CELLULAR to "mobile data",
            NetworkCapabilities.TRANSPORT_ETHERNET to "Ethernet",
            NetworkCapabilities.TRANSPORT_BLUETOOTH to "Bluetooth",
        ).filter { (transport, _) -> capabilities?.hasTransport(transport) == true }
        return kinds.joinToString(" and ") { it.second }.ifEmpty { "other" }
    }

    private fun privateDns(): String {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.P) return "not available"
        val link = link ?: return "no connection"
        return when {
            !link.isPrivateDnsActive -> "off"
            link.privateDnsServerName != null -> "own server"
            else -> "automatic"
        }
    }
}
