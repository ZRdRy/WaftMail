// Part of the page script (see mail-page.js): fits a mail to the width of the phone. Mail is
// designed about 600 points wide. Boxes and columns give way first, so that text keeps its size;
// what is still too wide is drawn smaller, and only a table no phone could hold scrolls sideways.

/** Drawn smaller than this, text can no longer be read. */
const SMALLEST = 0.55;

/** The width the page was fitted to. */
let width = 0;

// What was changed to fit, so that it can be taken back before the page is measured again.
const adjusted = new Map();

function adjust(element, styles) {
  if (!adjusted.has(element)) adjusted.set(element, element.getAttribute("style"));
  set(element, styles);
}

/** Undoes the changes to an element and all in it. */
function takeBack(part) {
  if (part === mail) clearRooms();
  adjusted.forEach((style, element) => {
    if (!part.contains(element)) return;
    if (style === null) element.removeAttribute("style");
    else element.setAttribute("style", style);
    adjusted.delete(element);
  });
}

/** Changes the page itself, rather than how it fits. */
function change(run) {
  takeBack(mail);
  run();
  fit();
}

function fit() {
  takeBack(mail);
  mail.classList.remove("waft-wide");
  width = root.clientWidth;
  if (isSheet) narrowMargins();
  const room = mail.clientWidth;
  if (mail.scrollWidth > room + 1 || [...mail.querySelectorAll(".waft-table > table")].some(isTooWide)) relax();
  if (mail.scrollWidth > room + 1) {
    each("table", (table) => table.offsetWidth > room * 0.6 && isGrid(table) && !table.querySelector("table") && framed(table));
  }
  easeTables();
  // Drawn smaller, the page is laid out anew and may need a little more.
  for (let n = 0; n < 2 && mail.scrollWidth > room / zoomOf(mail) + 1; n += 1) shrink(mail, room);
  mail.classList.toggle("waft-wide", mail.scrollWidth > room / zoomOf(mail) + 1);
  keepProportions();
  if (beside) level();
}

// ---- Widths

const UNITS = { px: 1, pt: 96 / 72, pc: 16, in: 96, cm: 37.8, mm: 3.78, em: 16, rem: 16 };

/** A length written in a style or an attribute, in points; 0 for a share of something else. */
function points(written) {
  const [, size, unit] = /^\s*([\d.]+)\s*([a-z]*)\s*$/i.exec(written ?? "") ?? [];
  return size ? size * (UNITS[unit.toLowerCase() || "px"] ?? 0) : 0;
}

/** The width in points an element asks for, if it does. */
const wanted = (element) => points(element.style.width || element.style.minWidth || element.getAttribute("width"));

/** Boxes may be narrower than they were designed, and columns keep their shares of the width. */
function relax() {
  const changes = [];
  each("tr", (row) => {
    const cells = [...row.cells];
    const widths = cells.map((cell) => cell.offsetWidth);
    const whole = widths.reduce((sum, width) => sum + width, 0);
    cells.forEach((cell, n) => {
      if (wanted(cell)) changes.push([cell, { width: cells.length === 1 ? "auto" : `${(widths[n] / whole) * 100}%`, "min-width": "0" }]);
    });
  });
  each("[width], [style*=width]", (element) => {
    const width = wanted(element);
    if (element.tagName === "COL") changes.push([element, { width: "auto" }]);
    if (width <= 160 || /^(TD|TH|IMG|COL)$/.test(element.tagName)) return;
    changes.push([element, { width: "100%", "max-width": `${width}px`, "min-width": "0", "box-sizing": "border-box" }]);
    if (element.tagName !== "TABLE" && element.style.height && letters(element)) changes.push([element, { height: "auto" }]);
  });
  each("table", (table) => table.style.tableLayout === "fixed" && changes.push([table, { "table-layout": "auto" }]));
  each("[nowrap], [style*=nowrap]", (element) => changes.push([element, { "white-space": "normal" }]));
  each("pre", (element) => changes.push([element, { "white-space": "pre-wrap" }]));
  // Only a word nobody could fit is broken; amounts and dates stay whole.
  each("td, th", (cell) => {
    if (cell.querySelector("table") || !/[^\s\u2e80-\uffff-]{16}/.test(cell.textContent)) return;
    allowBreaks(cell);
    if (/[^\s\u2e80-\uffff@/._-]{25}/.test(cell.textContent)) changes.push([cell, { "overflow-wrap": "anywhere" }]);
  });
  changes.forEach(([element, styles]) => adjust(element, styles));
}

/** Lets long addresses go on in the next line, after a mark that divides them. */
function allowBreaks(part) {
  const walker = document.createTreeWalker(part, NodeFilter.SHOW_TEXT);
  const texts = [];
  while (walker.nextNode()) if (/\S{16}/.test(walker.currentNode.data)) texts.push(walker.currentNode);
  for (const text of texts) {
    const pieces = text.data.split(/(?<=[\w)][@/._?&=])(?=\w{2})/);
    if (pieces.length > 1) text.replaceWith(...pieces.flatMap((piece, n) => (n ? [document.createElement("wbr"), piece] : [piece])));
  }
}

/** Margins made for a desk take too much of a phone. */
function narrowMargins() {
  const changes = [];
  each("[style*=padding]", (element) => {
    const style = getComputedStyle(element);
    for (const side of ["padding-left", "padding-right"]) {
      if (parseFloat(style.getPropertyValue(side)) > 24) changes.push([element, { [side]: "20px" }]);
    }
  });
  changes.forEach(([element, styles]) => adjust(element, styles));
}

/** Text that would touch the edge of its sheet moves in a little. */
function insetSheet() {
  const walker = document.createTreeWalker(mail, NodeFilter.SHOW_TEXT);
  const range = document.createRange();
  let [left, top] = [Infinity, Infinity];
  for (let count = 0; count < 200 && walker.nextNode(); ) {
    if (!hasText(walker.currentNode.data)) continue;
    range.selectNodeContents(walker.currentNode);
    const box = seen(walker.currentNode.parentElement, range);
    if (box.width < 2) continue;
    count += 1;
    left = Math.min(left, box.left);
    top = Math.min(top, box.top);
  }
  if (left < 10) set(document.body, { "padding-left": "16px", "padding-right": "16px" });
  if (top < 10) set(document.body, { "padding-top": "16px", "padding-bottom": "18px" });
  if (left < 10) fit();
}

// ---- Drawing smaller

const zoomOf = (part) => Number(part.style.zoom) || 1;

/** Older systems say where something in a shrunk part stands as if nothing had been shrunk. */
const ignoresZoom = (() => {
  const probe = root.appendChild(document.createElement("div"));
  probe.style.cssText = "position: absolute; width: 100px; zoom: 0.5";
  const { width } = probe.getBoundingClientRect();
  probe.remove();
  return width > 75;
})();

/** How large an element is drawn, compared with its design. */
function scaleOf(element) {
  let scale = 1;
  for (let part = element; part && part !== root; part = part.parentElement) scale *= zoomOf(part);
  return scale;
}

/** Where an element, or a range of the text in it, is seen on the page. */
function seen(element, range = element) {
  const box = range.getBoundingClientRect();
  const scale = ignoresZoom ? scaleOf(element) : 1;
  return new DOMRect(box.x * scale, box.y * scale, box.width * scale, box.height * scale);
}

/** Draws a part smaller until it fits the room it has, within limits. */
function shrink(part, room) {
  const width = Math.max(part.scrollWidth, part.offsetWidth);
  adjust(part, { zoom: String(Math.max(SMALLEST, Math.min(zoomOf(part), room / width))) });
}

/** The frame a table can scroll in. */
function framed(table) {
  if (!table.parentElement.matches(".waft-table")) {
    const frame = document.createElement("div");
    frame.className = "waft-table";
    table.replaceWith(frame);
    frame.append(table);
  }
  return table.parentElement;
}

/** The texts that stand in pieces, or a few letters to a line, because their column is too narrow. */
function crowded(part) {
  const walker = document.createTreeWalker(part, NodeFilter.SHOW_TEXT);
  const range = document.createRange();
  const found = [];
  while (walker.nextNode()) {
    const text = walker.currentNode;
    const words = text.data.trim();
    if (words.length < 2 || !hasText(words) || text.parentElement.closest("pre")) continue;
    range.selectNodeContents(text);
    const lines = new Set(Array.from(range.getClientRects(), (box) => Math.round(box.top))).size;
    if (lines < 2) continue;
    const pieces = words.match(/[\u2e80-\uffff]|[^\s\u2e80-\uffff]+/g) ?? [];
    const most = pieces.reduce((sum, piece) => sum + Math.ceil(piece.length / 20) + (piece.match(/[a-z]-(?=[a-z])/gi)?.length ?? 0), 0);
    if (lines > most || (lines > 2 && words.length / lines < 4)) found.push(text);
  }
  return found;
}

/** Whether it holds figures or the like in columns, rather than the parts of a page. */
const isGrid = (table) => [...table.rows].some((row) => row.cells.length > 3);
const isTooWide = (table) => table.parentElement.matches(".waft-table") && table.offsetWidth * zoomOf(table) > table.parentElement.clientWidth + 1;

/** Tables that are too wide, or whose columns are crowded, are drawn smaller. When that is not
    enough for a table of figures, it gets the width it needs and scrolls sideways. */
function easeTables() {
  const counts = new Map([...mail.querySelectorAll(".waft-table > table")].filter(isTooWide).map((table) => [table, 0]));
  for (const text of crowded(mail)) {
    const table = text.parentElement.closest("table");
    if (table) counts.set(table, (counts.get(table) ?? 0) + 1);
  }
  // From the inside out: a table around one that was eased is left alone.
  const depth = (element) => (element ? 1 + depth(element.parentElement?.closest("table")) : 0);
  const tables = [...counts.keys()].sort((one, other) => depth(other) - depth(one));
  const eased = [];
  for (const table of tables) {
    if (eased.some((inner) => table.contains(inner))) continue;
    const isEased = isGrid(table) ? easeGrid(table, Math.max(1, counts.get(table) / 4)) : easeLayout(table);
    if (isEased) eased.push(table);
  }
}

/** A part of the page's layout: a little smaller, if that is all it needs. */
function easeLayout(table) {
  if (isTooWide(table)) shrink(table, table.parentElement.clientWidth);
  else adjust(table, { zoom: "0.85", width: "100%", "max-width": "none" });
  if (!crowded(table).length || isTooWide(table)) return true;
  takeBack(table);
  return false;
}

/** Tries the sizes at which a table fits until no more than `enough` of its texts are crowded.
    A wide one that stays crowded gets the room its words need, and scrolls. */
function easeGrid(table, enough) {
  const crowd = (styles) => {
    adjust(table, { ...styles, "max-width": "none" });
    return crowded(table).length;
  };
  const fitting = { count: Infinity };
  narrowCells(table);
  for (const zoom of ["1", "0.85", "0.72", "0.62"]) {
    const count = crowd({ zoom, width: "100%" });
    if (isTooWide(table)) continue;
    if (count <= enough) return true;
    if (count < fitting.count) Object.assign(fitting, { count, zoom });
  }
  const isWide = table.offsetWidth * zoomOf(table) > mail.clientWidth * 0.6;
  if (isWide && fitting.count > enough * 2) {
    const room = framed(table).clientWidth;
    takeBack(table);
    const widths = [1.5, 2, 2.6, 3.4, 4.5].map((share) => share * room);
    if (wanted(table) > room) widths.unshift(wanted(table));
    if (widths.some((width) => crowd({ zoom: "0.8", width: `${Math.round(width)}px` }) <= enough) || fitting.count === Infinity) return true;
    takeBack(table);
    narrowCells(table);
  }
  crowd({ zoom: fitting.zoom ?? "0.62", width: "100%" });
  return true;
}

function narrowCells(table) {
  if (table.style.tableLayout === "fixed") adjust(table, { "table-layout": "auto" });
  const cells = [...table.rows].flatMap((row) => [...row.cells]);
  const paddings = cells.map((cell) => parseFloat(getComputedStyle(cell).paddingLeft));
  cells.forEach((cell, n) => paddings[n] > 5 && adjust(cell, { "padding-left": "4px", "padding-right": "4px" }));
}

/** Pictures drawn narrower than they were made keep their proportions. */
function keepProportions() {
  const changes = [];
  each("img", (image) => {
    const height = points(image.style.height) || points(image.getAttribute("height"));
    const made = wanted(image) || (image.naturalHeight ? (image.naturalWidth * height) / image.naturalHeight : 0);
    if (height && image.clientWidth && made > image.clientWidth + 1) changes.push(image);
  });
  changes.forEach((image) => adjust(image, { height: "auto" }));
}
