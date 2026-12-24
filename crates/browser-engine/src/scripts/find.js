// Finds text in the page and marks it. Called as (query, step): a step of 0 starts a new
// search, 1 and -1 move on from the current match, and an empty query ends the search.
// Returns "current total". Marks are boxes above the page, so its own elements stay
// untouched, and only the CSSOM is used, which content security policies allow.
(query, step) => {
  const KEY = Symbol.for('browser.find');
  const old = document[KEY];
  if (old) old.layer.remove();
  if (!query) {
    delete document[KEY];
    return '0 0';
  }

  const search = () => {
    const LIMIT = 1000;
    const blocks = new Map();
    const blockOf = (element) => {
      if (blocks.has(element)) return blocks.get(element);
      const inline = getComputedStyle(element).display.startsWith('inline');
      const block = inline && element.parentElement ? blockOf(element.parentElement) : element;
      blocks.set(element, block);
      return block;
    };
    const nodes = [];
    const starts = [];
    let text = '';
    let block = null;
    const walker = document.createTreeWalker(document.body || document, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node && text.length < 4e6; node = walker.nextNode()) {
      const parent = node.parentElement;
      if (!parent || /^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE|TEXTAREA|SELECT|TITLE)$/i.test(parent.tagName)) continue;
      const own = blockOf(parent);
      // Words in different paragraphs do not belong together.
      if (own !== block) text += '\n';
      block = own;
      nodes.push(node);
      starts.push(text.length);
      text += node.data.replace(/\s/g, ' ');
    }
    const escaped = query.replace(/[.*+?^${}()|[\]\\]/g, '\\$&').replace(/\s+/g, ' +');
    const pattern = new RegExp(escaped, 'giu');
    const position = (offset) => {
      let low = 0;
      let high = starts.length - 1;
      while (low < high) {
        const middle = (low + high + 1) >> 1;
        if (starts[middle] <= offset) low = middle;
        else high = middle - 1;
      }
      return [nodes[low], offset - starts[low]];
    };
    const matches = [];
    for (let found; matches.length < LIMIT && (found = pattern.exec(text)); ) {
      const range = document.createRange();
      range.setStart(...position(found.index));
      // The end belongs to the node of the last character.
      const [node, offset] = position(found.index + found[0].length - 1);
      range.setEnd(node, offset + 1);
      const parent = range.startContainer.parentElement;
      if (range.getClientRects().length && getComputedStyle(parent).visibility !== 'hidden') {
        matches.push(range);
      }
    }
    return matches;
  };

  let state = old;
  if (!state || step === 0 || state.query !== query) {
    const matches = search();
    // Start with what the user is looking at.
    const visible = matches.findIndex((range) => range.getBoundingClientRect().bottom >= 0);
    state = { query, matches, current: Math.max(visible, 0) };
  } else if (state.matches.length) {
    state.current = (state.current + step + state.matches.length) % state.matches.length;
  }
  document[KEY] = state;

  const layer = document.createElement('div');
  layer.setAttribute('aria-hidden', 'true');
  layer.style.cssText = 'all:initial;position:absolute;left:0;top:0;width:0;height:0;pointer-events:none;z-index:2147483647';
  state.layer = layer;
  const current = state.matches[state.current];
  if (current) {
    const box = current.getBoundingClientRect();
    if (box.top < 0 || box.bottom > innerHeight * 0.8 || box.left < 0 || box.right > innerWidth) {
      current.startContainer.parentElement.scrollIntoView({ block: 'center', inline: 'nearest' });
    }
    document.documentElement.appendChild(layer);
    const origin = layer.getBoundingClientRect();
    state.matches.forEach((range, index) => {
      // Marking thousands would make scrolling slow.
      if (Math.abs(index - state.current) > 100) return;
      for (const rect of range.getClientRects()) {
        const mark = document.createElement('div');
        const color = index === state.current ? 'rgba(255,110,0,.55)' : 'rgba(255,214,0,.4)';
        mark.style.cssText = `all:initial;position:absolute;left:${rect.left - origin.left}px;top:${rect.top - origin.top}px;width:${rect.width}px;height:${rect.height}px;background:${color}`;
        layer.appendChild(mark);
      }
    });
  }
  return `${state.matches.length ? state.current + 1 : 0} ${state.matches.length}`;
}
