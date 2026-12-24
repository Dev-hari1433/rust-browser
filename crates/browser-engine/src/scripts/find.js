// Finds text in the page and marks it. Called as (query, step): a step of 0 starts a new
// search, 1 and -1 move on from the current match, and an empty query ends the search.
// Returns "current total". Marks are boxes above the page, so its own elements stay
// untouched, and only the CSSOM is used, which content security policies allow.
//
// Servo cannot tell where a part of a text is. So while this runs, copies stand in for the
// texts with matches, with elements around the matches that can be measured.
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
      return low;
    };
    const matches = [];
    for (let found; matches.length < LIMIT && (found = pattern.exec(text)); ) {
      const end = found.index + found[0].length;
      const parts = [];
      for (let index = position(found.index); index < nodes.length && starts[index] < end; index++) {
        const part = {
          node: nodes[index],
          start: Math.max(found.index - starts[index], 0),
          end: Math.min(end - starts[index], nodes[index].length),
        };
        if (part.start < part.end) parts.push(part);
      }
      matches.push(parts);
    }
    return matches;
  };

  // Calls `use` with the elements that stand for each match.
  const withElements = (matches, use) => {
    const copies = new Map();
    const elements = matches.map((parts) =>
      parts.map(({ node, start, end }) => {
        if (!copies.has(node)) copies.set(node, { pieces: [], used: 0 });
        const copy = copies.get(node);
        const element = document.createElement('browser-match');
        element.append(node.data.slice(start, end));
        copy.pieces.push(node.data.slice(copy.used, start), element);
        copy.used = end;
        return element;
      }),
    );
    for (const [node, copy] of copies) {
      copy.pieces = copy.pieces
        .concat(node.data.slice(copy.used))
        .filter((piece) => piece !== '')
        .map((piece) => (typeof piece === 'string' ? document.createTextNode(piece) : piece));
      node.replaceWith(...copy.pieces);
    }
    try {
      return use(elements);
    } finally {
      for (const [node, { pieces }] of copies) {
        pieces[0].before(node);
        pieces.forEach((piece) => piece.remove());
      }
    }
  };
  const boxes = (elements) => elements.flatMap((element) => [...element.getClientRects()]);
  const isShown = (elements) =>
    elements.some(
      (element) => element.getClientRects().length && getComputedStyle(element).visibility !== 'hidden',
    );

  const isCurrent = ({ node, end }) => node.isConnected && node.length >= end;
  let state = old;
  if (!state || step === 0 || state.query !== query || !state.matches.flat().every(isCurrent)) {
    const matches = search();
    const shown = withElements(matches, (elements) => elements.map(isShown));
    state = { query, matches: matches.filter((_, index) => shown[index]), current: -1 };
  } else if (state.matches.length) {
    state.current = (state.current + step + state.matches.length) % state.matches.length;
  }
  document[KEY] = state;

  const layer = document.createElement('div');
  layer.setAttribute('aria-hidden', 'true');
  layer.style.cssText = 'all:initial;position:absolute;left:0;top:0;width:0;height:0;pointer-events:none;z-index:2147483647';
  state.layer = layer;
  if (state.matches.length) {
    const found = withElements(state.matches, (elements) => {
      if (state.current < 0) {
        // Start with what the user is looking at.
        const visible = elements.findIndex(([first]) => first.getBoundingClientRect().bottom >= 0);
        state.current = Math.max(visible, 0);
      }
      const [current] = elements[state.current];
      const box = current.getBoundingClientRect();
      if (box.top < 0 || box.bottom > innerHeight * 0.8 || box.left < 0 || box.right > innerWidth) {
        current.scrollIntoView({ block: 'center', inline: 'nearest' });
      }
      // Marking thousands would make scrolling slow.
      return elements.map((each, index) => (Math.abs(index - state.current) > 100 ? [] : boxes(each)));
    });
    document.documentElement.appendChild(layer);
    const origin = layer.getBoundingClientRect();
    found.forEach((rects, index) => {
      const color = index === state.current ? 'rgba(255,110,0,.55)' : 'rgba(255,214,0,.4)';
      for (const rect of rects) {
        const mark = document.createElement('div');
        mark.style.cssText = `all:initial;position:absolute;left:${rect.left - origin.left}px;top:${rect.top - origin.top}px;width:${rect.width}px;height:${rect.height}px;background:${color}`;
        layer.appendChild(mark);
      }
    });
  }
  return `${state.matches.length ? state.current + 1 : 0} ${state.matches.length}`;
}
