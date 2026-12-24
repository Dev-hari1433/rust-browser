package dev.rustbrowser.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.BrowserException
import dev.rustbrowser.ffi.CertificateInfo
import dev.rustbrowser.ffi.Security
import dev.rustbrowser.ffi.SitePermission
import dev.rustbrowser.ffi.TabInfo
import java.text.DateFormat
import java.util.Date

/** Behind the padlock: the connection, the shield and what the site may do. */
@Composable
fun SiteInfoSheet(engine: BrowserEngine, tab: TabInfo, onDismiss: () -> Unit) {
    val url = tab.url ?: return onDismiss()
    val host = shortAddress(url)
    var showCertificate by remember { mutableStateOf(false) }
    var permissions by remember { mutableStateOf(emptyList<SitePermission>()) }
    LaunchedEffect(host) {
        permissions = engine.query { sitePermissions() }.filter { it.host.removePrefix("www.") == host }
    }
    BottomSheet(onDismiss) {
        Column(Modifier.padding(horizontal = 16.dp)) {
            Text(host, style = MaterialTheme.typography.titleLarge)
            Text(stringResource(explanation(tab.security)), Modifier.padding(top = 8.dp))
        }
        if (url.startsWith("https:")) {
            if (showCertificate) Certificate(engine, url) else SheetItem(stringResource(R.string.show_certificate)) {
                showCertificate = true
            }
        }
        HorizontalDivider()
        val blocked = tab.blockedOnPage.toInt()
        SwitchItem(
            stringResource(R.string.shield), tab.shieldEnabled,
            { enabled -> engine.send { setShield(enabled) } },
            details = pluralStringResource(R.plurals.blocked_on_page, blocked, blocked),
        )
        permissions.forEach { permission ->
            SwitchItem(stringResource(permission.permission.label), permission.allowed, {
                // The site asks again the next time.
                permissions = permissions - permission
                engine.change { forgetSitePermission(permission.host, permission.permission) }
            }, details = stringResource(R.string.tap_to_forget))
        }
    }
}

private fun explanation(security: Security) = when (security) {
    Security.SECURE -> R.string.secure_explanation
    Security.INSECURE -> R.string.not_secure_explanation
    Security.CERTIFICATE_ERROR -> R.string.certificate_error_explanation
    Security.CERTIFICATE_BYPASSED -> R.string.certificate_bypassed_explanation
    Security.NONE -> R.string.security_unknown
}

@Composable
private fun Certificate(engine: BrowserEngine, url: String) {
    var certificate by remember { mutableStateOf<CertificateInfo?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(url) {
        try {
            certificate = engine.query { this.certificate(url) }
        } catch (error: BrowserException) {
            problem = error.message
        }
    }
    Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
        val info = certificate
        if (info == null) {
            Text(problem ?: stringResource(R.string.loading))
            return@Column
        }
        info.problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        val date = remember { DateFormat.getDateInstance() }
        SelectionContainer {
            Column {
                Field(R.string.certificate_subject, info.subject)
                Field(R.string.certificate_issuer, info.issuer)
                Field(
                    R.string.certificate_validity,
                    "${date.format(Date(info.validFromMillis))} – ${date.format(Date(info.validUntilMillis))}",
                )
                Field(R.string.certificate_names, info.dnsNames.joinToString())
                Field(R.string.certificate_fingerprint, info.sha256)
            }
        }
    }
}

@Composable
private fun Field(label: Int, value: String) {
    Text(stringResource(label), Modifier.padding(top = 8.dp), style = MaterialTheme.typography.labelMedium)
    Text(value, style = MaterialTheme.typography.bodyMedium)
}
