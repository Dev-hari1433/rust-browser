package dev.rustbrowser.ui

/** Names of parts of the UI that tests cannot find by their text. */
const val ADDRESS_BAR = "address-bar"
const val PROGRESS = "progress"
const val TABS_BUTTON = "tabs-button"
const val FIND_FIELD = "find-field"
const val PROMPT_FIELD = "prompt-field"
const val MENU = "menu"
const val START_PAGE = "start-page"
const val PRIVATE_START_PAGE = "private-start-page"
const val START_SEARCH = "start-search"
const val SEARCH_CHIPS = "search-chips"
const val SHORTCUT = "shortcut"
const val ADD_SHORTCUT = "add-shortcut"
const val QUICK_ACTION = "quick-action"
const val SHIELD_CARD = "shield-card"
const val NAME_FIELD = "name-field"
const val URL_FIELD = "url-field"
const val SHIELD_INDICATOR = "shield-indicator"
const val FRAME_HISTOGRAM = "frame-histogram"
const val SOURCE_FIELD = "source-field"

fun tabTag(index: Int) = "tab-$index"
