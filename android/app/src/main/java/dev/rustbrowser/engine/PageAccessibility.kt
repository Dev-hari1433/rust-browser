package dev.rustbrowser.engine

import android.graphics.Rect
import android.os.Bundle
import android.view.accessibility.AccessibilityEvent
import androidx.core.view.accessibility.AccessibilityNodeInfoCompat
import androidx.core.view.accessibility.AccessibilityNodeInfoCompat.AccessibilityActionCompat
import androidx.customview.widget.ExploreByTouchHelper
import dev.rustbrowser.ffi.AccessibilityAction
import dev.rustbrowser.ffi.AccessibleNode
import dev.rustbrowser.ffi.AccessibleRole

/** Lets TalkBack explore the page, which Android only knows as a picture. */
internal class PageAccessibility(private val view: BrowserSurfaceView, private val engine: BrowserEngine) :
    ExploreByTouchHelper(view) {

    private var nodes: Map<Int, AccessibleNode> = emptyMap()

    fun update(nodes: List<AccessibleNode>) {
        this.nodes = nodes.associateBy { it.id.toInt() }
        invalidateRoot()
    }

    override fun getVirtualViewAt(x: Float, y: Float): Int =
        // The smallest one, because links can be inside of headings, for example.
        nodes.entries
            .filter { (_, node) -> node.bounds().contains(x.toInt(), y.toInt()) }
            .minByOrNull { (_, node) -> node.bounds().run { width().toLong() * height() } }
            ?.key ?: HOST_ID

    override fun getVisibleVirtualViews(ids: MutableList<Int>) {
        ids += nodes.keys
    }

    override fun onPopulateNodeForHost(host: AccessibilityNodeInfoCompat) {
        host.isScrollable = true
        host.addAction(AccessibilityActionCompat.ACTION_SCROLL_FORWARD)
        host.addAction(AccessibilityActionCompat.ACTION_SCROLL_BACKWARD)
    }

    @Suppress("DEPRECATION") // The helper turns these bounds into those on the screen.
    override fun onPopulateNodeForVirtualView(id: Int, info: AccessibilityNodeInfoCompat) {
        val node = nodes[id]
        if (node == null) {
            // It has just gone; the helper insists on a description and a size.
            info.contentDescription = ""
            info.setBoundsInParent(Rect(0, 0, 1, 1))
            return
        }
        info.setBoundsInParent(node.bounds())
        info.className = when (node.role) {
            AccessibleRole.BUTTON -> "android.widget.Button"
            AccessibleRole.CHECK_BOX -> "android.widget.CheckBox"
            AccessibleRole.RADIO_BUTTON -> "android.widget.RadioButton"
            AccessibleRole.TEXT_FIELD -> "android.widget.EditText"
            AccessibleRole.COMBO_BOX -> "android.widget.Spinner"
            AccessibleRole.IMAGE -> "android.widget.ImageView"
            AccessibleRole.TEXT, AccessibleRole.HEADING, AccessibleRole.LINK -> "android.widget.TextView"
        }
        info.isHeading = node.role == AccessibleRole.HEADING
        if (node.role == AccessibleRole.LINK) info.roleDescription = view.linkDescription
        info.isEnabled = !node.disabled
        node.checked?.let {
            info.isCheckable = true
            info.isChecked = it
        }
        if (node.role == AccessibleRole.TEXT_FIELD) {
            info.text = node.value.orEmpty()
            info.hintText = node.label
            info.isEditable = true
            info.addAction(AccessibilityActionCompat.ACTION_SET_TEXT)
        } else {
            info.contentDescription = listOfNotNull(node.label, node.value)
                .filter(String::isNotEmpty).joinToString()
        }
        if (node.clickable && !node.disabled) {
            info.isClickable = true
            info.addAction(AccessibilityActionCompat.ACTION_CLICK)
        }
    }

    override fun onPerformActionForVirtualView(id: Int, action: Int, arguments: Bundle?): Boolean {
        val node = nodes[id] ?: return false
        val request = when (action) {
            AccessibilityNodeInfoCompat.ACTION_CLICK -> AccessibilityAction.Click
            AccessibilityNodeInfoCompat.ACTION_SET_TEXT -> AccessibilityAction.SetText(
                arguments?.getCharSequence(
                    AccessibilityNodeInfoCompat.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE,
                )?.toString().orEmpty(),
            )
            else -> return false
        }
        engine.send { accessibilityAction(node.id, request) }
        if (request is AccessibilityAction.Click) {
            sendEventForVirtualView(id, AccessibilityEvent.TYPE_VIEW_CLICKED)
        }
        return true
    }

    /** Scrolls the page by about a screen, from the node in its middle. */
    fun scroll(forward: Boolean): Boolean {
        val node = nodes.values.minByOrNull { kotlin.math.abs(it.bounds().centerY() - view.height / 2) } ?: return false
        engine.send {
            accessibilityAction(
                node.id,
                if (forward) AccessibilityAction.ScrollForward else AccessibilityAction.ScrollBackward,
            )
        }
        return true
    }

    private fun AccessibleNode.bounds() = Rect(left, top, right, bottom)
}
