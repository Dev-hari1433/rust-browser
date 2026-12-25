package dev.rustbrowser.engine

import dev.rustbrowser.ffi.LoadError
import org.mozilla.geckoview.WebRequestError

/** GeckoView's number for an error, as one of ours and with the name from its documentation. */
data class EngineError(val error: LoadError, val name: String) {
    companion object {
        fun of(code: Int): EngineError = when (code) {
            WebRequestError.ERROR_SECURITY_SSL -> EngineError(LoadError.TLS, "ERROR_SECURITY_SSL")
            WebRequestError.ERROR_SECURITY_BAD_CERT -> EngineError(LoadError.BAD_CERTIFICATE, "ERROR_SECURITY_BAD_CERT")
            WebRequestError.ERROR_BAD_HSTS_CERT -> EngineError(LoadError.BAD_CERTIFICATE, "ERROR_BAD_HSTS_CERT")
            WebRequestError.ERROR_HTTPS_ONLY -> EngineError(LoadError.TLS, "ERROR_HTTPS_ONLY")
            WebRequestError.ERROR_NET_INTERRUPT -> EngineError(LoadError.CONNECTION_LOST, "ERROR_NET_INTERRUPT")
            WebRequestError.ERROR_NET_RESET -> EngineError(LoadError.CONNECTION_LOST, "ERROR_NET_RESET")
            WebRequestError.ERROR_NET_TIMEOUT -> EngineError(LoadError.TIMEOUT, "ERROR_NET_TIMEOUT")
            WebRequestError.ERROR_CONNECTION_REFUSED -> EngineError(LoadError.CONNECTION_REFUSED, "ERROR_CONNECTION_REFUSED")
            WebRequestError.ERROR_OFFLINE -> EngineError(LoadError.OFFLINE, "ERROR_OFFLINE")
            WebRequestError.ERROR_REDIRECT_LOOP -> EngineError(LoadError.REDIRECT_LOOP, "ERROR_REDIRECT_LOOP")
            WebRequestError.ERROR_PORT_BLOCKED -> EngineError(LoadError.PORT_BLOCKED, "ERROR_PORT_BLOCKED")
            WebRequestError.ERROR_LOCAL_NETWORK_ACCESS_DENIED ->
                EngineError(LoadError.LOCAL_NETWORK_DENIED, "ERROR_LOCAL_NETWORK_ACCESS_DENIED")
            WebRequestError.ERROR_UNKNOWN_HOST -> EngineError(LoadError.UNKNOWN_HOST, "ERROR_UNKNOWN_HOST")
            WebRequestError.ERROR_MALFORMED_URI -> EngineError(LoadError.BAD_ADDRESS, "ERROR_MALFORMED_URI")
            WebRequestError.ERROR_UNKNOWN_PROTOCOL -> EngineError(LoadError.BAD_ADDRESS, "ERROR_UNKNOWN_PROTOCOL")
            WebRequestError.ERROR_FILE_NOT_FOUND -> EngineError(LoadError.BAD_ADDRESS, "ERROR_FILE_NOT_FOUND")
            WebRequestError.ERROR_FILE_ACCESS_DENIED -> EngineError(LoadError.BAD_ADDRESS, "ERROR_FILE_ACCESS_DENIED")
            WebRequestError.ERROR_DATA_URI_TOO_LONG -> EngineError(LoadError.BAD_ADDRESS, "ERROR_DATA_URI_TOO_LONG")
            WebRequestError.ERROR_UNSAFE_CONTENT_TYPE -> EngineError(LoadError.BAD_CONTENT, "ERROR_UNSAFE_CONTENT_TYPE")
            WebRequestError.ERROR_CORRUPTED_CONTENT -> EngineError(LoadError.BAD_CONTENT, "ERROR_CORRUPTED_CONTENT")
            WebRequestError.ERROR_INVALID_CONTENT_ENCODING ->
                EngineError(LoadError.BAD_CONTENT, "ERROR_INVALID_CONTENT_ENCODING")
            WebRequestError.ERROR_CONTENT_CRASHED -> EngineError(LoadError.PAGE_CRASHED, "ERROR_CONTENT_CRASHED")
            WebRequestError.ERROR_PROXY_CONNECTION_REFUSED -> EngineError(LoadError.PROXY, "ERROR_PROXY_CONNECTION_REFUSED")
            WebRequestError.ERROR_UNKNOWN_PROXY_HOST -> EngineError(LoadError.PROXY, "ERROR_UNKNOWN_PROXY_HOST")
            WebRequestError.ERROR_SAFEBROWSING_MALWARE_URI -> EngineError(LoadError.UNSAFE, "ERROR_SAFEBROWSING_MALWARE_URI")
            WebRequestError.ERROR_SAFEBROWSING_UNWANTED_URI -> EngineError(LoadError.UNSAFE, "ERROR_SAFEBROWSING_UNWANTED_URI")
            WebRequestError.ERROR_SAFEBROWSING_HARMFUL_URI -> EngineError(LoadError.UNSAFE, "ERROR_SAFEBROWSING_HARMFUL_URI")
            WebRequestError.ERROR_SAFEBROWSING_PHISHING_URI -> EngineError(LoadError.UNSAFE, "ERROR_SAFEBROWSING_PHISHING_URI")
            WebRequestError.ERROR_HARMFULADDON_URI -> EngineError(LoadError.UNSAFE, "ERROR_HARMFULADDON_URI")
            else -> EngineError(LoadError.UNKNOWN, "error $code")
        }
    }
}
