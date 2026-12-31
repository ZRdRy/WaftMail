// Finds words in the mail and marks them, without changing the page.
(() => {
  const MOST = 999;

  /** Letters compare by what they are: no matter the case, or the width in East Asian text. */
  function plain(letter) {
    const code = letter.charCodeAt(0);
    const narrow = code >= 0xff01 && code <= 0xff5e ? String.fromCharCode(code - 0xfee0) : letter;
    const lower = narrow.toLowerCase();
    return lower.length === 1 ? lower : letter;
  }

  /** The words of the mail as they read, and where in the page each letter stands. */
  function read() {
    const letters = [];
    const nodes = [];
    const offsets = [];
    const put = (letter, node, offset) => {
      if (letter === " " && letters[letters.length - 1] === " ") return;
      letters.push(letter);
      nodes.push(node);
      offsets.push(offset);
    };
    const blocks = new Map([[mail, mail]]);
    const blockOf = (element) => {
      if (!blocks.has(element)) {
        blocks.set(element, /^(inline|contents)/.test(getComputedStyle(element).display) ? blockOf(element.parentElement) : element);
      }
      return blocks.get(element);
    };
    const walker = document.createTreeWalker(mail, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
    let block = mail;
    while (walker.nextNode()) {
      const node = walker.currentNode;
      if (node.nodeType !== Node.TEXT_NODE) {
        if (node.tagName === "BR") put("\n", node, 0);
        continue;
      }
      if (node.parentElement.matches(".waft-more")) continue;
      if (blockOf(node.parentElement) !== block) put("\n", node, 0);
      block = blockOf(node.parentElement);
      for (let n = 0; n < node.data.length; n += 1) {
        const letter = node.data[n];
        if (/[\u00ad\u200b-\u200f\u2060\ufeff]/.test(letter)) continue;
        put(/\s/.test(letter) ? " " : plain(letter), node, n);
      }
    }
    return { text: letters.join(""), nodes, offsets };
  }

  /** What is looked for, where it is, and which one of these places is the current one. */
  let [wanted, hits, current] = ["", [], -1];

  function mark(name, ranges) {
    // Emptying a highlight repaints what it marked; only taking it away would leave that on the screen.
    CSS.highlights.get(name)?.clear();
    if (ranges.length) CSS.highlights.set(name, new Highlight(...ranges));
  }

  function search() {
    hits = [];
    if (wanted) {
      const { text, nodes, offsets } = read();
      for (let at = text.indexOf(wanted); at >= 0 && hits.length < MOST; at = text.indexOf(wanted, at + wanted.length)) {
        const end = at + wanted.length - 1;
        const range = document.createRange();
        range.setStart(nodes[at], offsets[at]);
        range.setEnd(nodes[end], offsets[end] + 1);
        hits.push(range);
      }
    }
    mark("waft-found", hits);
    mark("waft-current", hits[current] ? [hits[current]] : []);
  }

  /** Marks every place with these words, and returns how many there are. */
  app.find = (words) => {
    wanted = [...words.replace(/\s+/g, " ").trim()].map(plain).join("");
    current = -1;
    search();
    return hits.length;
  };

  /** A page that was laid out anew has them elsewhere. */
  app.findAgain = () => wanted && search();

  /** Marks one of them as the current one, or none, and returns where it stands. */
  app.goTo = (n) => {
    current = n;
    const quote = hits[n]?.startContainer.parentElement.closest(`${QUOTE}:not(.waft-open)`);
    if (quote) openQuote(quote, true);
    const hit = hits[n];
    mark("waft-current", hit ? [hit] : []);
    if (!hit) return null;
    const element = hit.startContainer.parentElement;
    // The page itself never scrolls, only a table too wide for it.
    const frame = element.closest(".waft-table, .waft-wide");
    if (frame) {
      const [inner, outer] = [seen(element, hit), seen(frame)];
      if (inner.left < outer.left || inner.right > outer.right) frame.scrollLeft += (inner.left - outer.left - outer.width / 3) / zoomOf(frame);
    }
    const { top, height } = seen(element, hit);
    return { top: top + scrollY, height };
  };
})();
