// Many phones keep the web view they came with. What it lacks of what the other parts of the script use is
// made up for here, as far back as version 80. MailPage.kt does the same for the way they are written.

if (!window.OffscreenCanvas) {
  window.OffscreenCanvas = function (width, height) {
    return Object.assign(document.createElement("canvas"), { width, height });
  };
}

if (!Element.prototype.replaceChildren) {
  Element.prototype.replaceChildren = function (...parts) {
    this.textContent = "";
    this.append(...parts);
  };
}

// Colouring words: boxes that lie on them do it. They move along when the page is laid out anew.
if (!CSS.highlights) {
  const marked = new Map();
  let board = null;
  const draw = () => {
    if (!board) {
      board = document.body.appendChild(document.createElement("div"));
      new ResizeObserver(draw).observe(mail);
    }
    board.textContent = "";
    marked.forEach(({ ranges }, name) => {
      for (const range of ranges) {
        const { x, y, width, height } = seen(range.startContainer.parentElement, range);
        const box = board.appendChild(document.createElement("div"));
        box.className = `waft-mark ${name}`;
        box.style.cssText = `left: ${x + scrollX}px; top: ${y + scrollY}px; width: ${width}px; height: ${height}px`;
      }
    });
  };
  window.Highlight = class {
    constructor(...ranges) {
      this.ranges = ranges;
    }
    clear() {
      this.ranges = [];
      draw();
    }
  };
  CSS.highlights = {
    get: (name) => marked.get(name),
    set(name, highlight) {
      marked.set(name, highlight);
      draw();
    },
  };
}
