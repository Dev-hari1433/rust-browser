package dev.rustbrowser.ui

import androidx.annotation.StringRes
import dev.rustbrowser.R
import dev.rustbrowser.ffi.LoadError

/** What to tell the user about an error, in plain words. */
data class ErrorText(@param:StringRes val title: Int, @param:StringRes val hint: Int)

fun textOf(error: LoadError): ErrorText = when (error) {
    LoadError.OFFLINE -> ErrorText(R.string.error_offline, R.string.error_offline_hint)
    LoadError.UNKNOWN_HOST -> ErrorText(R.string.error_unknown_host, R.string.error_unknown_host_hint)
    LoadError.CONNECTION_REFUSED -> ErrorText(R.string.error_refused, R.string.error_refused_hint)
    LoadError.CONNECTION_LOST -> ErrorText(R.string.error_lost, R.string.error_lost_hint)
    LoadError.TIMEOUT -> ErrorText(R.string.error_timeout, R.string.error_timeout_hint)
    LoadError.BAD_CERTIFICATE -> ErrorText(R.string.error_certificate, R.string.error_certificate_hint)
    LoadError.TLS -> ErrorText(R.string.error_tls, R.string.error_tls_hint)
    LoadError.HTTP -> ErrorText(R.string.error_http, R.string.error_http_hint)
    LoadError.REDIRECT_LOOP -> ErrorText(R.string.error_redirects, R.string.error_redirects_hint)
    LoadError.PORT_BLOCKED -> ErrorText(R.string.error_port, R.string.error_port_hint)
    LoadError.LOCAL_NETWORK_DENIED -> ErrorText(R.string.error_local, R.string.error_local_hint)
    LoadError.BAD_CONTENT -> ErrorText(R.string.error_content, R.string.error_content_hint)
    LoadError.BAD_ADDRESS -> ErrorText(R.string.error_address, R.string.error_address_hint)
    LoadError.PROXY -> ErrorText(R.string.error_proxy, R.string.error_proxy_hint)
    LoadError.UNSAFE -> ErrorText(R.string.error_unsafe, R.string.error_unsafe_hint)
    LoadError.BLOCKED -> ErrorText(R.string.error_blocked, R.string.error_blocked_hint)
    LoadError.INSECURE -> ErrorText(R.string.error_insecure, R.string.error_insecure_hint)
    LoadError.STOPPED -> ErrorText(R.string.error_stopped, R.string.error_stopped_hint)
    LoadError.PAGE_CRASHED -> ErrorText(R.string.error_crashed, R.string.error_crashed_hint)
    LoadError.PAGE_KILLED -> ErrorText(R.string.error_crashed, R.string.error_killed_hint)
    LoadError.UNKNOWN -> ErrorText(R.string.error_unknown, R.string.error_unknown_hint)
}
