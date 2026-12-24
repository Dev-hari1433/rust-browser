// Hides elements that match any of the selectors, one by one because some may be invalid.
(selectors) => {
  for (const selector of selectors) {
    try {
      for (const element of document.querySelectorAll(selector)) {
        element.style.setProperty('display', 'none', 'important');
      }
    } catch {}
  }
}
