package dev.rustbrowser.engine

import android.content.Context
import android.os.Bundle
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeProvider
import org.mozilla.geckoview.GeckoView

/** The view that pages are in. */
class PageView(context: Context) : GeckoView(context) {
    private var gecko: AccessibilityNodeProvider? = null
    private var named: AccessibilityNodeProvider? = null

    override fun getAccessibilityNodeProvider(): AccessibilityNodeProvider? {
        val provider = super.getAccessibilityNodeProvider()
        if (provider !== gecko) {
            gecko = provider
            named = provider?.let { NamedNodes(it, context.packageName) }
        }
        return named
    }
}

/**
 * Asked for something that just left the page, Gecko answers with an empty node that belongs
 * to no app. On Android 8 that crashes whoever asked, such as a screen reader.
 */
private class NamedNodes(private val nodes: AccessibilityNodeProvider, private val app: String) :
    AccessibilityNodeProvider() {

    override fun createAccessibilityNodeInfo(virtualViewId: Int): AccessibilityNodeInfo? =
        named(nodes.createAccessibilityNodeInfo(virtualViewId))

    override fun findFocus(focus: Int): AccessibilityNodeInfo? = named(nodes.findFocus(focus))

    override fun findAccessibilityNodeInfosByText(text: String, virtualViewId: Int): List<AccessibilityNodeInfo>? =
        nodes.findAccessibilityNodeInfosByText(text, virtualViewId)

    override fun addExtraDataToAccessibilityNodeInfo(
        virtualViewId: Int, info: AccessibilityNodeInfo, extraDataKey: String, arguments: Bundle?,
    ) = nodes.addExtraDataToAccessibilityNodeInfo(virtualViewId, info, extraDataKey, arguments)

    override fun performAction(virtualViewId: Int, action: Int, arguments: Bundle?): Boolean =
        nodes.performAction(virtualViewId, action, arguments)

    private fun named(node: AccessibilityNodeInfo?) = node?.apply { if (packageName == null) packageName = app }
}
