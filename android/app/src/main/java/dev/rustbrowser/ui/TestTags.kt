package dev.rustbrowser.ui

/** Names of parts of the UI that tests cannot find by their text. */
const val ADDRESS_BAR = "address-bar"
const val PROGRESS = "progress"
const val TABS_BUTTON = "tabs-button"
const val FIND_FIELD = "find-field"
const val PROMPT_FIELD = "prompt-field"

fun tabTag(index: Int) = "tab-$index"
