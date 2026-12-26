package dev.rustbrowser.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.BlockedHost
import dev.rustbrowser.ffi.Blocking
import dev.rustbrowser.ffi.CertificateInfo
import dev.rustbrowser.ffi.Security
import dev.rustbrowser.ffi.ShieldChoices
import dev.rustbrowser.ffi.SitePermission
import dev.rustbrowser.ffi.TabInfo
import java.text.DateFormat
import java.util.Date

/** Behind the padlock: the connection, and what the site may do. */
@Composable
fun SiteInfoSheet(engine: BrowserEngine, tab: TabInfo, onDismiss: () -> Unit, onShields: () -> Unit) {
    val url = tab.url ?: return onDismiss()
    val host = shortAddress(url)
    var showCertificate by remember { mutableStateOf(false) }
    var permissions by remember { mutableStateOf(emptyList<SitePermission>()) }
    LaunchedEffect(host) {
        permissions = engine.ask(emptyList()) { sitePermissions() }.filter { it.host.removePrefix("www.") == host }
    }
    BottomSheet(onDismiss) {
        SiteTitle(tab, url)
        Text(stringResource(explanation(tab.security)), Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
        if (url.startsWith("https:")) {
            if (showCertificate) Certificate(engine, url) else SheetItem(stringResource(R.string.show_certificate)) {
                showCertificate = true
            }
        }
        permissions.forEach { permission ->
            SwitchItem(stringResource(permission.permission.label), permission.allowed, {
                // The site asks again the next time.
                permissions = permissions - permission
                engine.change { forgetSitePermission(permission.host, permission.permission) }
            }, details = stringResource(R.string.tap_to_forget))
        }
        SheetItem(stringResource(R.string.shields)) {
            onDismiss()
            onShields()
        }
    }
}

@Composable
private fun SiteTitle(tab: TabInfo, url: String) = Row(
    Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically,
) {
    SiteIcon(url, tab.title.orEmpty(), 32.dp)
    val host = shortAddress(url)
    // Who the site belongs to is never cut off: long names of hosts are made to hide it.
    val isPart = host != tab.domain && tab.domain.isNotEmpty() && host.endsWith("." + tab.domain)
    Column(Modifier.padding(start = 12.dp)) {
        Text(if (isPart) tab.domain else host, style = MaterialTheme.typography.titleLarge)
        if (isPart) Text(host, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** What is blocked on this site, and how much of it there was. */
@Composable
fun ShieldsSheet(engine: BrowserEngine, tab: TabInfo, onDismiss: () -> Unit) {
    val url = tab.url ?: return onDismiss()
    val choices = tab.shields
    fun change(edit: ShieldChoices.() -> ShieldChoices) = engine.send { setShields(choices.edit()) }

    BottomSheet(onDismiss, Modifier.testTag(SHIELDS)) {
        SiteTitle(tab, url)
        MasterSwitch(choices.up, tab.blockedOnPage.toInt()) { up -> change { copy(up = up) } }
        if (choices.up) {
            BlockedItems(engine, tab)
            BlockingChoice(choices.blocking) { change { copy(blocking = it) } }
        }
        SwitchItem(stringResource(R.string.https_upgrade), choices.httpsUpgrade, { on -> change { copy(httpsUpgrade = on) } })
        if (choices.up) {
            SwitchItem(
                stringResource(R.string.block_scripts), choices.blockScripts, { on -> change { copy(blockScripts = on) } },
                details = stringResource(R.string.block_scripts_details),
            )
            SwitchItem(stringResource(R.string.block_fingerprinting), choices.blockFingerprinting, { on -> change { copy(blockFingerprinting = on) } })
            SwitchItem(stringResource(R.string.block_annoyances), choices.blockNotices, { on -> change { copy(blockNotices = on) } })
        }
        ListItem(
            headlineContent = { Text(stringResource(R.string.reset_shields)) },
            supportingContent = { Text(stringResource(R.string.reset_shields_details)) },
            leadingContent = { Icon(Icons.Default.Refresh, null) },
            modifier = Modifier.clickable(role = Role.Button) { engine.send { resetShields() } },
            colors = ListItemDefaults.colors(containerColor = Color.Transparent),
        )
        Text(
            stringResource(R.string.only_this_site), Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

/** The one large thing in the panel. It glows while it protects. */
@Composable
private fun MasterSwitch(up: Boolean, blocked: Int, onChange: (Boolean) -> Unit) {
    val brand = MaterialTheme.brand
    val glow by animateFloatAsState(if (up) 1f else 0f, tween(300), label = "glow")
    Column(
        Modifier.padding(horizontal = 16.dp, vertical = 12.dp).fillMaxWidth().clip(MaterialTheme.shapes.large)
            .background(MaterialTheme.colorScheme.surfaceContainerHigh)
            .drawBehind {
                val centre = Offset(size.width / 2, 74.dp.toPx())
                val radius = 190.dp.toPx()
                drawRect(
                    Brush.radialGradient(
                        listOf(brand.ember.last().copy(alpha = 0.34f * glow), Color.Transparent), centre, radius,
                    ),
                )
            }
            .padding(vertical = 24.dp, horizontal = 16.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        BigSwitch(up, glow, onChange)
        Text(
            stringResource(if (up) R.string.shields_up else R.string.shields_down), Modifier.padding(top = 16.dp),
            style = MaterialTheme.typography.titleLarge,
        )
        Text(
            if (up) pluralStringResource(R.plurals.blocked_on_site, blocked, blocked) else stringResource(R.string.shield_down),
            Modifier.padding(top = 2.dp), color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center,
        )
    }
}

@Composable
private fun BigSwitch(up: Boolean, on: Float, onChange: (Boolean) -> Unit) {
    val label = stringResource(R.string.shield)
    val brand = MaterialTheme.brand
    val off = MaterialTheme.colorScheme.outlineVariant
    Box(
        Modifier.size(width = 104.dp, height = 56.dp).clip(CircleShape).background(off)
            .drawBehind { drawRect(Brush.linearGradient(brand.ember), alpha = on) }
            .toggleable(up, role = Role.Switch, onValueChange = onChange).semantics { contentDescription = label },
    ) {
        Surface(
            Modifier.padding(5.dp).offset { IntOffset((48.dp.toPx() * on).toInt(), 0) }.size(46.dp),
            shape = CircleShape, color = Color.White, contentColor = if (on > 0.5f) brand.ember.first() else Color(0xFF5A6078),
            shadowElevation = 2.dp,
        ) {
            Box(contentAlignment = Alignment.Center) {
                Icon(painterResource(if (on > 0.5f) R.drawable.ic_shield else R.drawable.ic_shield_off), null, Modifier.size(26.dp))
            }
        }
    }
}

@Composable
private fun BlockedItems(engine: BrowserEngine, tab: TabInfo) {
    var open by rememberSaveable { mutableStateOf(false) }
    var hosts by remember { mutableStateOf(emptyList<BlockedHost>()) }
    if (open) LaunchedEffect(tab.id, tab.blockedOnPage) { hosts = engine.ask(emptyList()) { blockedOnPage() } }
    val turn by animateFloatAsState(if (open) 180f else 0f, label = "arrow")
    ListItem(
        headlineContent = { Text(stringResource(R.string.blocked_items)) },
        supportingContent = if (tab.blockedOnPage == 0u) ({ Text(stringResource(R.string.nothing_blocked)) }) else null,
        trailingContent = { Icon(Icons.Default.KeyboardArrowDown, null, Modifier.rotate(turn)) },
        modifier = Modifier.toggleable(open, enabled = tab.blockedOnPage > 0u, role = Role.Button) { open = it },
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    )
    AnimatedVisibility(open && tab.blockedOnPage > 0u) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 8.dp), Arrangement.spacedBy(10.dp)) {
            hosts.forEach { (host, count) ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(host, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
                    Text(
                        "$count", Modifier.padding(start = 12.dp),
                        style = MaterialTheme.typography.labelLarge.counting, color = MaterialTheme.colorScheme.primary,
                    )
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun BlockingChoice(value: Blocking, onChange: (Blocking) -> Unit) = Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
    Text(stringResource(R.string.block_ads), style = MaterialTheme.typography.bodyLarge)
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(top = 8.dp)) {
        BLOCKING.forEachIndexed { index, (choice, label) ->
            SegmentedButton(
                selected = choice == value, onClick = { onChange(choice) },
                shape = SegmentedButtonDefaults.itemShape(index, BLOCKING.size), icon = {},
            ) { Text(stringResource(label), maxLines = 1) }
        }
    }
    Text(
        stringResource(
            when (value) {
                Blocking.OFF -> R.string.blocking_off_details
                Blocking.STANDARD -> R.string.blocking_standard_details
                Blocking.AGGRESSIVE -> R.string.blocking_aggressive_details
            },
        ),
        Modifier.padding(top = 6.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

val BLOCKING = listOf(
    Blocking.AGGRESSIVE to R.string.blocking_aggressive,
    Blocking.STANDARD to R.string.blocking_standard,
    Blocking.OFF to R.string.blocking_off,
)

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
        engine.attempt(onFailure = { problem = it }) { certificate = this.certificate(url) }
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
