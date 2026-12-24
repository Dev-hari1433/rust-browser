// Lists the classes and ids of the page, for the ad rules that go by them.
(() => {
  const classes = new Set();
  const ids = new Set();
  for (const element of document.querySelectorAll('[class],[id]')) {
    for (const name of element.classList) classes.add(name);
    if (element.id) ids.add(element.id);
    if (classes.size + ids.size > 5000) break;
  }
  return JSON.stringify([[...classes], [...ids]]);
})()
