// Part of the page script (see mail-page.js): fits a mail to the width of the phone. A mail made for
// a phone as well is left as its sender laid it out. Any other was designed about 600 points wide.
// Of that, what stands on a drawing is drawn smaller as a whole, or the words would be beside their
// places. Else boxes and columns give way first, so that text keeps its size; what is still too wide
// is drawn smaller, and only a table no phone could hold scrolls sideways.

/** Drawn smaller than this, text can no longer be read. */
const SMALLEST = 0.55;

/** What needs no more than this is drawn smaller, and stays as it is but for that. */
const NEARLY = 0.85;

/** The width the page was fitted to. */
let width = 0;

// What was changed to fit, so that it can be taken back before the page is measured again.
const adjusted = new Map();

function adjust(element, styles) {
  if (!adjusted.has(element)) adjusted.set(element, element.getAttribute("style"));
  set(element, styles);
}

/** The frames that tables got while the mail was laid out. */
const ownFrames = new Set();

/** Undoes the changes to an element and all in it. */
function takeBack(part) {
  if (part === mail) {
    clearRooms();
    ownFrames.forEach((frame) => frame.replaceWith(...frame.childNodes));
    ownFrames.clear();
    places.forEach((coords, area) => (area.coords = coords));
    places.clear();
  }
  const resized = [...adjusted.keys()].filter((element) => part.contains(element) && element.style.zoom);
  adjusted.forEach((style, element) => {
    if (!part.contains(element)) return;
    restyle(element, style);
    adjusted.delete(element);
  });
  measureAnew(resized.includes(mail) ? [mail] : resized);
}

/** The box whose lines an element is in. */
function holderOf(element) {
  let box = element;
  while (box !== mail && /^(inline|contents)$/.test(getComputedStyle(box).display)) box = box.parentElement;
  return box;
}

const restyle = (element, style) => (style === null ? element.removeAttribute("style") : element.setAttribute("style", style));

/** Remembers how a part is laid out now. What this returns brings that back. */
function keepState(part) {
  const states = [part, ...part.querySelectorAll("*")].map((element) => [element, element.getAttribute("style"), adjusted.get(element)]);
  return () => {
    states.forEach(([element, style, written]) => {
      if (element.getAttribute("style") !== style) restyle(element, style);
      if (written !== undefined) adjusted.set(element, written);
    });
    measureAnew([part]);
  };
}

/** The columns of a table that was drawn in another size may keep the widths they had there, until it is
    taken out of the page for a moment. */
function measureAnew(parts) {
  if (!parts.length) return;
  const before = parts.map((part) => [part, part.getAttribute("style")]);
  parts.forEach((part) => set(part, { display: "none" }));
  void mail.offsetHeight;
  before.forEach(([part, style]) => restyle(part, style));
}

/** What a reader can move sideways, with the frame it moves in. */
const movable = () => new Map([[mail, mail], ...Array.from(mail.querySelectorAll(".waft-table > table"), (table) => [table, table.parentElement])]);

/** Changes the page itself, rather than how it fits. Other words may touch its edge then. What the reader
    moved sideways stays there. So does the page of a mail too long for its view, which an older web view
    takes to its top while the mail is shorter for a moment. */
function change(run) {
  const top = scrollY;
  const moved = [...movable()].map(([part, { scrollLeft }]) => [part, scrollLeft]).filter(([, left]) => left);
  takeBack(mail);
  insets.forEach((before, box) => before.forEach((written) => box.style.setProperty(...written)));
  insets.clear();
  try {
    run();
  } finally {
    fit();
    [insetSheet, fetchPictures, fetchGrounds, app.findAgain].forEach(attempt);
    const now = moved.length ? movable() : null;
    moved.forEach(([part, left]) => now.has(part) && (now.get(part).scrollLeft = left));
    if (scrollY !== top) scrollTo(0, top);
  }
}

/** Fits the page once more, when its width is another one or something on it has come. */
const fitAnew = () => change(() => {});

/** The parts that are drawn smaller as a whole. Nothing in them moves. */
let drawings = [];
const isKept = (element) => drawings.some((part) => part.contains(element));

/** What was too wide at the end and is drawn smaller for that, the mail or parts of it, and how much smaller. */
let smaller = [];
let drawnAt = 1;

/** How many letters the mail has, for steps that would count them over and over. */
let allLetters = 0;

/** Fits the mail to the width of its page. Should that fail, it is as its sender wrote it, only smaller. */
function fit() {
  try {
    layOut();
  } catch (error) {
    console.error(error);
    takeBack(mail);
    [drawings, smaller, drawnAt] = [[], [], 1];
    attempt(() => enlarge(readerScale));
    const room = mail.clientWidth;
    shrinkParts([mail], room);
    mail.classList.toggle("waft-wide", isTooWide(mail, room));
  }
  if (beside) level();
}

/** Lays the mail out with text as large as the reader wants it. In a mail that has no room for that, all
    else would only get smaller: then it is as large as it can be. */
function layOut() {
  const given = scaleGiven();
  const scale = given * wish;
  const isWide = () => mail.classList.contains("waft-wide");
  const isDone = () => textScale <= 1 || (!isWide() && drawnAt > 0.92);
  const isKnown = width === root.clientWidth && scale === readerScale;
  [width, viewScale, readerScale] = [root.clientWidth, given, scale];
  if (isKnown) arrange(textScale);
  if (isKnown && isDone()) return;
  const tries = [];
  for (let next = scale; ; next = Math.max(1, next * 0.87)) {
    arrange(next);
    tries.push({ scale: next, seen: isWide() ? 0 : next * drawnAt });
    if (isDone()) break;
  }
  const most = Math.max(...tries.map(({ seen }) => seen));
  const best = most ? tries.filter(({ seen }) => seen > most * 0.95).pop() : tries[0];
  if (best.scale !== textScale) arrange(best.scale);
}

function arrange(scale) {
  takeBack(mail);
  mail.classList.remove("waft-wide");
  [drawings, smaller, drawnAt] = [[], [], 1];
  allLetters = letters(mail);
  enlarge(scale);
  keepWhole();
  const room = mail.clientWidth;
  narrowQuotes(room);
  narrowFields(room);
  if (isTooWide(mail, room)) freeGaps();
  easeColumns();
  if (isOver(room)) settleBoxes();
  if (isSheet && rulesForPhones().length && isOver(room)) easePictures(room);
  if (isSheet && isOver(room)) drawings = drawingsOver(room);
  // The places of words on a drawing do not grow with them: `enlargeWords` finds which have room.
  if (scale > 1) drawings.forEach(asDesigned);
  drawings.forEach((part) => shrink(part, room, 0));
  const isNew = isOver(room) && !(isSheet && fitsNearly(room));
  if (isNew) reflow(room);
  useRoom(room);
  liftPictures();
  moveWords();
  // Larger words than it was designed for need more room, also in a mail that fits.
  if (scale > 1) {
    if (!isNew) easeTables(new Set(), new Set());
    fitWords();
    holdInCells();
    tablesWithin(mail).forEach(partCells);
    keepRoom(buttonsOf());
  } else if (!isNew && isSheet) {
    fitWords();
  }
  // The lines of a large heading may well be closer than its letters are high.
  loosenLines(0.7);
  settleTables();
  freeHeights(scale <= 1 && isSheet);
  closeBlank();
  shrinkToFit(room);
  // Parts of it may be as small as they can be, and a little is still missing: all of the mail gives way.
  if (!smaller.includes(mail) && isTooWide(mail, room) && mail.scrollWidth * NEARLY < room) shrinkParts([mail], room);
  widenDrawings(room);
  mail.classList.toggle("waft-wide", isTooWide(mail, room));
  keepProportions();
  placeLinks();
  smaller.forEach((part) => isKept(part) || enlargeWords(part));
  drawings.forEach((part) => enlargeWords(part, Math.max(1, scale)));
  closeSeams();
  keepEnd();
}

/** Lays out anew what was designed for a wider page. */
function reflow(room) {
  const labels = isSheet ? labelsOf(mail) : new Set();
  const close = new Set(tablesWithin(mail).filter(isTight));
  if (isSheet) {
    setType(room / mail.scrollWidth);
    widenDrawings(room);
    narrowMargins();
  }
  const shapes = shapesOf();
  const buttons = buttonsOf();
  const gaps = gapsBeside();
  const columns = columnsOf();
  relax(room / mail.scrollWidth);
  stackColumns(columns);
  keepDates();
  keepSigns();
  keepShapes(shapes);
  keepMargins(room);
  showCutOff(room);
  if (isTooWide(mail, room)) {
    each("table", (table) => table.offsetWidth * scaleOf(table) > room * 0.6 && isGrid(table) && !isKept(table) && opened(table));
  }
  tablesWithin(mail).filter(isGrid).forEach(partCells);
  easeTables(labels, close);
  easeColumns();
  partPictures(gaps);
  fitWords();
  loosenLines(1);
  keepRoom(buttons);
  freeHeights();
}

/** A mail may take a share of its page, with room beside it that is wide on a desk and precious here. Then it
    gets that, but for a margin, and so does all that stands above and below it. */
function useRoom(room) {
  const { left: start } = seen(mail);
  const spaces = (box) => [seen(box).left - start, start + room - seen(box).right];
  const [most, narrow] = [allLetters / 2, room - 56];
  let box = mail;
  while (box && seen(box).width > narrow) box = [...box.children].find((inner) => letters(inner) > most);
  const { value, unit } = box?.computedStyleMap().get("width") ?? {};
  if (unit !== "percent" || value > 90 || seen(box).height < seen(mail).height / 2 || isKept(box)) return;
  const [left, right] = spaces(box);
  if (Math.abs(left - right) > 3 || left > room * 0.3) return;
  const beside = [...box.parentElement.children].filter((other) => spaces(other).every((space) => Math.abs(space - left) < 3));
  // A letter has the margins of the reader's page already.
  const gain = (left - (isSheet ? MARGIN : 0)) / scaleOf(box);
  const widths = beside.map((one) => widthOf(one) + gain * 2);
  beside.forEach((one, n) => adjust(one, { width: `${widths[n]}px`, "max-width": "none", "box-sizing": "border-box" }));
}

/** Boxes that are lower than their words now get the height these need, or they would stand on what
    follows. In a mail that is as it was designed, only those get it whose words do stand on others. */
function freeHeights(isAsDesigned = false) {
  let boxes = [...mail.querySelectorAll("*")].filter(
    (box) =>
      box.scrollHeight > box.clientHeight + 2 &&
      box.clientHeight > 8 &&
      !isKept(box) &&
      letters(box) &&
      !/^(inline$|table)/.test(getComputedStyle(box).display),
  );
  if (isAsDesigned && boxes.length) {
    const range = document.createRange();
    const places = seenTexts(mail).map((text) => {
      range.selectNodeContents(text);
      return { text, place: seen(text.parentElement, range) };
    });
    const isOn = (one, other) => one.top < other.bottom - 4 && one.bottom > other.top + 4 && one.left < other.right - 3 && one.right > other.left + 3;
    boxes = boxes.filter((box) => {
      const end = seen(box).bottom;
      const over = places.filter(({ text, place }) => place.bottom > end + 4 && box.contains(text));
      return over.length > 0 && places.some(({ text, place }) => !box.contains(text) && over.some((other) => isOn(place, other.place)));
    });
  }
  const changes = boxes.map((box) => [box, asked(box, "height"), asked(box, "max-height")]).filter(([, height, most]) => height || most);
  changes.forEach(([box, height]) => adjust(box, { height: "auto", "max-height": "none", ...(height ? { "min-height": `${height}px` } : {}) }));
}

/** What the margins and lines inside of a box add to the width that was written for it. */
function edgesOf(element) {
  const { boxSizing, paddingLeft, paddingRight, borderLeftWidth, borderRightWidth } = getComputedStyle(element);
  return boxSizing === "border-box" ? 0 : [paddingLeft, paddingRight, borderLeftWidth, borderRightWidth].reduce((sum, width) => sum + parseFloat(width), 0);
}

/** A box that wants all the width there is has its margins inside of that. */
function settleBoxes() {
  const changes = [];
  each("*", (element) => {
    if (/^(inline|contents|none|table-cell)$/.test(getComputedStyle(element).display) || !edgesOf(element)) return;
    const { value, unit } = element.computedStyleMap().get("width") ?? {};
    if (unit === "percent" && value === 100) changes.push(element);
  });
  changes.forEach((element) => adjust(element, { "box-sizing": "border-box" }));
}

/** Whether something of the mail is beside the page, or cut off at its edge. */
const isOver = (room) =>
  isTooWide(mail, room) ||
  framesOver().length > 0 ||
  cutOff(room).length > 0 ||
  [...mail.querySelectorAll("img")].some((image) => image.offsetWidth * scaleOf(image) > room + 1);

/** Draws what is too wide smaller. What is always as wide as its page and a few points, though, only needs
    one that is as much narrower. */
function shrinkToFit(room) {
  const over = mail.scrollWidth * zoomOf(mail) - room;
  if (over > 0 && over < 8 && isTooWide(mail, room)) {
    adjust(mail, { "padding-right": `${Math.ceil(over) / zoomOf(mail)}px` });
    if (!isTooWide(mail, room)) return;
    adjust(mail, { "padding-right": "0" });
  }
  if (!isTooWide(mail, room)) return;
  const parts = widePartsOf(room);
  const before = [smaller, drawnAt];
  const zooms = parts.map((part) => part.style.zoom);
  if (parts.length && (shrinkParts(parts, room) || parts.some((part) => zoomOf(part) <= SMALLEST))) return;
  // It is not they that are too wide, or not they alone.
  parts.forEach((part, n) => adjust(part, { zoom: zooms[n] || "1" }));
  measureAnew(parts);
  [smaller, drawnAt] = before;
  shrinkParts([mail], room);
}

/** Drawn smaller, a page is laid out anew and may need a little more. Returns whether it fits now. */
function shrinkParts(parts, room) {
  const before = parts.map(zoomOf);
  for (let n = 0; n < 4 && isTooWide(mail, room); n += 1) parts.forEach((part) => shrink(part, part === mail ? room : roomFor(part)));
  smaller = [...new Set([...smaller, ...parts])];
  drawnAt *= Math.min(...parts.map((part, n) => zoomOf(part) / before[n]));
  return !isTooWide(mail, room);
}

/** The room a part has in the box around it, between its margins, which get smaller along with it. */
function roomFor(part) {
  const box = holderOf(part.parentElement);
  const { marginLeft, marginRight } = getComputedStyle(part);
  const width = Math.max(part.scrollWidth, part.offsetWidth);
  const margins = [marginLeft, marginRight].reduce((sum, margin) => sum + Math.max(0, parseFloat(margin) || 0), 0);
  return ((box.clientWidth - edgesInside(box)) * width) / (width + margins || 1);
}

/** The parts that are too wide in a mail with other words, which are in no box with a width of its own: what
    someone wrote above a mail that was passed on, for one. These go on in the next line, and need not be small
    for the sake of a table below them. Empty when there are none, and the mail is one. */
function widePartsOf(room) {
  const end = seen(mail).left + room + 1;
  const plain = new Map([[mail, true]]);
  const isPlain = (box) => {
    if (!plain.has(box)) {
      const { display, float, position } = getComputedStyle(box);
      const isLine = /^(inline|block|flow-root|list-item)$/.test(display) && float === "none" && /static|relative/.test(position);
      plain.set(box, isLine && !asked(box, "width") && seen(box).right <= end && isPlain(box.parentElement));
    }
    return plain.get(box);
  };
  const range = document.createRange();
  const around = new Set();
  for (const text of seenTexts(mail)) {
    if (!/[\p{L}\p{N}]{2}/u.test(text.data) || !isPlain(text.parentElement) || placeOf(text, range).right > end) continue;
    for (let box = text.parentElement; !around.has(box); box = box.parentElement) {
      around.add(box);
      if (box === mail) break;
    }
  }
  const widthIn = (part) => (getComputedStyle(part).overflowX === "visible" ? Math.max(part.scrollWidth, part.offsetWidth) : part.offsetWidth);
  return [...around].flatMap((box) => [...box.children]).filter((part) => !around.has(part) && widthIn(part) * zoomOf(part) > roomFor(part) + 1);
}

/** In a mail made for a phone as well, some pictures may be all that is wider than the page. They give way by
    themselves then, and nothing else changes, if the words have most of the page. */
function easePictures(room) {
  const wide = [...mail.querySelectorAll("img")].filter((image) => image.offsetWidth * scaleOf(image) > room + 1);
  if (!wide.length) return;
  const changes = wide.map((image) => [image, givingWay(image)]);
  const undo = keepState(mail);
  changes.forEach(([image, styles]) => adjust(image, styles));
  const [longest] = seenTexts(mail).sort((one, other) => other.data.length - one.data.length);
  if (isOver(room) || !longest || placeOf(longest).width < room * 0.8) undo();
}

/** Tries whether the mail only has to be drawn a little smaller. One that was made for a phone as well, only a
    wider one, may be so by somewhat more, as long as it can be read with ease. */
function fitsNearly(room) {
  const least = rulesForPhones().length ? 0.8 : NEARLY;
  if (mail.scrollWidth * least > room) return false;
  const undo = keepState(mail);
  shrinkToFit(room);
  const isReadable = drawnAt >= NEARLY || usualSize(seenTexts(mail), sizeSeen) >= LEGIBLE + 1;
  if (drawnAt >= least && isReadable && !isOver(room)) return true;
  undo();
  [smaller, drawnAt] = [[], 1];
  return false;
}

/** The parts of the mail, wider than the page, that are drawings: whose words or pictures stand on one
    that was made for a box of just this size, or that are put together from nothing but pictures. */
function drawingsOver(room) {
  const found = [];
  const isFound = (element) => element.offsetWidth <= room + 1 || found.some((other) => other.contains(element));
  for (const { element: made, layers } of painted) {
    const element = onPage(made);
    if (isFound(element) || !layers.some((layer) => layer.address && isDrawing(element, layer))) continue;
    if (!letters(element) && !element.querySelector("img")) continue;
    // With all that is laid out along with it.
    let part = element.closest("table") ?? element;
    for (let outer = part.parentElement; outer !== mail && outer.offsetWidth <= element.offsetWidth * 1.1; outer = outer.parentElement) {
      if (outer.tagName === "TABLE") part = outer;
    }
    found.push(part);
  }
  each("table", (table) => !isFound(table) && isPuzzle(table) && found.push(table));
  // What has its place in a box by numbers stays there.
  each("*", (element) => {
    if (getComputedStyle(element).position !== "absolute" || !(letters(element) || element.tagName === "IMG" || element.querySelector("img"))) return;
    const box = element.offsetParent;
    if (box && box !== mail && mail.contains(box) && !isFound(box)) found.push(box);
  });
  return found.filter((one) => !found.some((other) => other !== one && other.contains(one)));
}

/** Whether a table holds the pieces of one picture, or pictures beside each other, and no words. */
function isPuzzle(table) {
  if (letters(table)) return false;
  return [...table.querySelectorAll("tr")].some((row) => {
    const widths = Array.from(row.querySelectorAll("img"), (image) => image.offsetWidth).filter((width) => width > 8);
    return widths.length > 1 && widths.reduce((sum, width) => sum + width, 0) > row.offsetWidth * 0.8;
  });
}

/** They were made to fit before the rest was. Where that made what is around them smaller, they are so twice, and
    end far from the edge of the page. */
function widenDrawings(room) {
  for (const part of drawings) {
    const around = scaleOf(part.parentElement);
    if (around === 1) continue;
    const { zoom } = part.style;
    adjust(part, { zoom: "1" });
    shrink(part, room / around, 0);
    if (zoomOf(part) <= Number(zoom) || isTooWide(mail, room)) adjust(part, { zoom });
  }
}

function isDrawing(box, { address, size }) {
  const height = wanted(box, "height");
  // The mail may also say in points how large it is.
  const [, wide, high] = /^([\d.]+)px(?: ([\d.]+)px)?$/.exec(size) ?? [];
  if ((size !== "auto" && !wide) || height < 24) return false;
  const look = looks.get(address);
  // Until it is there: what else would have a box of its own height?
  if (!look) return !wide || Math.abs(wide / box.offsetWidth - 1) < 0.1;
  const drawn = { width: Number(wide ?? look.width), height: Number(high ?? (look.height * (wide ?? look.width)) / look.width) };
  return !look.isPlain && Math.abs(drawn.width / box.offsetWidth - 1) < 0.1 && drawn.height > height * 0.6;
}

/** On a phone, no word is smaller than this when it was not designed to be. */
const LEGIBLE = 11;

/** Words that got too small in a part drawn smaller are written larger, as far as they have room where
    they stand: nothing moves for them. On a drawing, all of them are, as much as the reader wishes. */
function enlargeWords(part, wish = 1) {
  const walker = document.createTreeWalker(part, NodeFilter.SHOW_TEXT);
  const found = new Map();
  while (walker.nextNode()) {
    const element = walker.currentNode.parentElement;
    if (found.has(element) || !hasText(walker.currentNode.data)) continue;
    const [type, scale] = [typeOf(element), scaleOf(element)];
    const size = type.size * textScale;
    const most = Math.max(Math.min(LEGIBLE / size, 1) / scale, 1) * wish;
    if (size > 4 && most > 1.02) found.set(element, { type, most, style: element.getAttribute("style") });
  }
  if (!found.size) return;
  const BOX = "td, th, div, p, li, table";
  const isDrawn = drawings.includes(part);
  const boxes = new Map([...found.keys()].map((element) => [element, [element.closest(BOX), outermost(element.closest(BOX), part, BOX)]]));
  const measured = (element) => {
    const [[box, outer], range] = [boxes.get(element), document.createRange()];
    range.selectNodeContents(element);
    const lines = new Set(Array.from(range.getClientRects(), ({ bottom }) => Math.round(bottom / 4))).size;
    const [words, place] = [seen(element, range), seen(box)];
    return {
      sizes: [lines, outer.offsetHeight, outer.scrollWidth, outer.scrollHeight, outer.closest("table")?.offsetHeight ?? 0],
      room: [words.left - place.left, place.right - words.right],
    };
  };
  const before = new Map([...found.keys()].map((element) => [element, measured(element)]));
  const isTight = (element) => {
    const [now, then] = [measured(element), before.get(element)];
    if (now.sizes.some((value, n) => value > then.sizes[n] + (n ? 1 : 0))) return true;
    // Where a drawing ends that a line stands on, its box does not tell: some of the room beside it is left.
    return isDrawn && then.sizes[0] === 1 && then.room.some((room, side) => room > 4 && now.room[side] < room / 2);
  };
  const [height, width] = [part.offsetHeight, part.scrollWidth];
  const isMoved = () => part.offsetHeight > height + 1 || part.scrollWidth > width + 1;
  const write = (element, share) => adjust(element, typeAt(found.get(element).type, 1 + (found.get(element).most - 1) * share));
  const undo = (elements) => elements.forEach((element) => restyle(element, found.get(element).style));
  const shares = new Map();
  let open = [...found.keys()];
  for (let share = 1; share > 0.2 && open.length; share -= 0.25) {
    open.forEach((element) => write(element, share));
    const tight = new Set(open.filter(isTight));
    // What has room stays large. The others try again with less.
    open.forEach((element) => tight.has(element) || shares.set(element, share));
    open = [...tight];
  }
  undo(open);
  for (let most = 0.75; isMoved() && most > 0.2; most -= 0.25) shares.forEach((share, element) => share > most && write(element, most));
  if (isMoved()) undo([...shares.keys()]);
}

/** The largest box around a box that has nothing else in it to be seen. */
function outermost(box, part, kinds) {
  const isSeen = (node) =>
    node.nodeType !== Node.COMMENT_NODE &&
    (hasText(node.textContent) || (node.nodeType === Node.ELEMENT_NODE && (node.matches("img") || !!node.querySelector("img"))));
  const hasSeen = (inner, side) => {
    let node = inner[side];
    while (node && !isSeen(node)) node = node[side];
    return !!node;
  };
  let found = box;
  for (let inner = box; inner !== part && inner.parentElement !== part; inner = inner.parentElement) {
    if (hasSeen(inner, "previousSibling") || hasSeen(inner, "nextSibling")) break;
    if (inner.parentElement.matches(kinds)) found = inner.parentElement;
  }
  return found;
}

// ---- Type

/** The size of the text on a phone, and the largest that headings keep in any case. */
const [TEXT, HEADING] = [16, 28];

/** What the reader wishes and the web view does not do itself: on Android it does. On an iPhone it would have a way
    to, but from iOS 27.3 on that enlarges a part in another font than the text around it once more, and so on inwards. */
let wish = (setup.textSize ?? 100) / 100;

/** How much larger than written, or smaller, text is by the web view alone, for this reader, and in this mail. */
let [viewScale, readerScale, textScale] = [1, 1, 1];

function scaleGiven() {
  const probe = root.appendChild(document.createElement("div"));
  probe.style.cssText = "position: absolute; font-size: 100px";
  const scale = parseFloat(getComputedStyle(probe).fontSize) / 100 || 1;
  probe.remove();
  return scale;
}

/** The type of every part as it was designed, where it is not drawn in that. */
const designs = new Map();

/** Gives the whole mail text of this scale. */
function enlarge(scale) {
  textScale = scale;
  designs.clear();
  if (scale === viewScale) return;
  [mail, ...mail.querySelectorAll("*:not(.waft-more)")].forEach((element) => designs.set(element, typeOf(element, viewScale)));
  enlargeAnew(mail);
}

/** Does so for a part that was taken back. */
function enlargeAnew(part) {
  [part, ...part.querySelectorAll("*")].forEach((element) => designs.has(element) && adjust(element, typeAt(designs.get(element), 1)));
}

/** How large the words of an element were designed, and how high their lines, if that is said. What a page tells
    of its text has the scale of the web view in it, and what is written there gets that once more. */
function typeOf(element, scale = textScale) {
  const { fontSize, lineHeight } = getComputedStyle(element);
  return { size: parseFloat(fontSize) / scale, line: (parseFloat(lineHeight) || 0) / scale };
}

/** The same words in another size. */
function typeAt({ size, line }, share, scale = textScale) {
  const [words, lines] = [size, line].map((designed) => `${(designed * share * scale) / viewScale}px`);
  return { "font-size": words, ...(line ? { "line-height": lines } : {}) };
}

/** Gives the words of a part the size they were designed in. */
function asDesigned(part) {
  const types = [part, ...part.querySelectorAll("*:not(.waft-more)")].map((element) => [element, typeOf(element)]);
  types.forEach(([element, type]) => adjust(element, typeAt(type, 1, 1)));
}

/** The size of most of the words in these texts. */
function usualSize(texts, sizeOf) {
  const sizes = texts.map((text) => [sizeOf(text), letters(text)]).sort(([one], [other]) => one - other);
  let half = sizes.reduce((sum, [, count]) => sum + count, 0) / 2;
  return sizes.find(([, count]) => (half -= count) <= 0)?.[0] ?? TEXT;
}

/** Text that was made large for a wide page is as large as any other here. Headings keep their share of the page;
    what is longer than one is no heading. What someone wrote above such a page is as large as it is. */
function setType(share) {
  const all = seenTexts(mail).filter((text) => !isKept(text.parentElement));
  const sizes = new Map(all.map(({ parentElement }) => [parentElement, typeOf(parentElement)]));
  const usualIn = (texts) => usualSize(texts, (text) => sizes.get(text.parentElement).size);
  const wide = widePartsOf(mail.clientWidth);
  const isWide = (text) => wide.some((part) => part.contains(text));
  const isOne = !wide.length || usualIn(all.filter((text) => !isWide(text))) > TEXT + 1;
  const [parts, texts] = isOne ? [[mail], all] : [wide, all.filter(isWide)];
  const lengths = new Map();
  texts.forEach((text) => lengths.set(text.parentElement, (lengths.get(text.parentElement) ?? 0) + columnsIn(text.data.trim())));
  const usual = usualIn(texts);
  const zoom = usual > TEXT + 1 ? Math.max(TEXT / usual, share) : 1;
  if (zoom < 1) {
    parts.forEach((part) => adjust(part, { zoom: String(zoom) }));
    [smaller, drawnAt] = [parts, zoom];
  }
  const changes = [];
  sizes.forEach((type, element) => {
    if (!lengths.has(element)) return;
    const least = Math.max(lengths.get(element) > 100 ? TEXT + 2 : HEADING, type.size * share) / zoom;
    if (type.size > least) changes.push([element, typeAt(type, least / type.size)]);
  });
  changes.forEach(([element, styles]) => adjust(element, styles));
}

/** Words right after something at which no line may end, such as a space that ties two of them together. */
const TIED = /(?<![^\s\u2e80-\uffff@/_-]|[ \t\n\f\r])[^\s\u2e80-\uffff@/_-]{3,24}(?![^\s\u2e80-\uffff@/_-])/g;

/** Such a word would go on in the next line, though it has room there as a whole. */
function moveWords() {
  const range = document.createRange();
  for (const text of seenTexts(mail)) {
    const { previousSibling, parentElement } = text;
    const box = holderOf(parentElement);
    const isStart = previousSibling ? previousSibling.nodeName === "BR" : box === parentElement;
    const words = [...text.data.matchAll(TIED)].filter(({ index }) => index || !isStart);
    if (!words.length || isKept(parentElement) || linesOf(text) < 2) continue;
    const room = (box.clientWidth - edgesInside(box)) * scaleOf(box);
    const starts = words.filter(({ index, 0: word }) => {
      range.setStart(text, index);
      range.setEnd(text, index + word.length);
      const pieces = [...range.getClientRects()];
      return new Set(pieces.map(({ top }) => Math.round(top))).size > 1 && pieces.reduce((sum, { width }) => sum + width, 0) < room;
    });
    if (!starts.length) continue;
    const ends = [0, ...starts.map(({ index }) => index), text.length];
    text.replaceWith(...ends.slice(1).flatMap((end, n) => [...(n ? [document.createElement("wbr")] : []), text.data.slice(ends[n], end)]));
  }
}

/** Words that are kept apart by a row of spaces at which no line may end, as in a menu, would go on beside the
    page. There, the line may end after such a space, which is not seen then. */
function freeGaps() {
  const walker = document.createTreeWalker(mail, NodeFilter.SHOW_TEXT);
  const texts = [];
  while (walker.nextNode()) {
    const { data, parentElement } = walker.currentNode;
    if (/\u00a0{3}/.test(data) && /^(normal|pre-line)$/.test(getComputedStyle(parentElement).whiteSpace)) texts.push(walker.currentNode);
  }
  for (const text of texts) {
    let first = text;
    while (!first.previousSibling && holderOf(first.parentElement) !== first.parentElement) first = first.parentElement;
    const isStart = !hasText(first.previousSibling?.textContent ?? "");
    let before = "";
    const pieces = text.data.split(/(\u00a0{3,})/).map((piece, n) => {
      before += piece;
      // One that begins a line sets it in.
      if (n % 2 === 0 || (isStart && !hasText(before))) return piece;
      const gap = document.createElement("waft-gap");
      set(gap, { "white-space": "pre-wrap" });
      gap.append(" ".repeat(piece.length));
      return gap;
    });
    if (pieces.some((piece) => piece.nodeType)) text.replaceWith(...pieces.filter((piece) => piece !== ""));
  }
}

/** Large words and amounts that are too long for their column are written smaller, rather than in pieces. */
function fitWords() {
  const changes = [];
  const range = document.createRange();
  for (const text of seenTexts(mail)) {
    const element = text.parentElement;
    const words = [...text.data.matchAll(/(?:￥|[¥￥$€£]\s)?[^\s\u2e80-\uffff]{2,24}/g)];
    if (!words.length || isKept(element)) continue;
    const box = holderOf(element);
    const type = typeOf(element);
    const size = type.size * textScale;
    const room = box.clientWidth - edgesInside(box);
    if (room <= 0) continue;
    // The one with the most letters need not be the widest.
    const long = new Map(words.filter(([word]) => word.length * size * 0.8 >= room).map(({ index, 0: word }) => [word, index]));
    let share = 1;
    long.forEach((start, word) => {
      range.setStart(text, start);
      range.setEnd(text, start + word.length);
      const pieces = [...range.getClientRects()];
      if (new Set(pieces.map(({ top }) => Math.round(top))).size < 2) return;
      share = Math.min(share, (room - 1) / (pieces.reduce((sum, { width }) => sum + width, 0) / (ignoresZoom ? 1 : scaleOf(element))));
    });
    if (share < 1 && size * share * scaleOf(element) >= LEGIBLE) changes.push([element, typeAt(type, share)]);
  }
  changes.forEach(([element, styles]) => adjust(element, styles));
}

/** Lines that were set for a single one would stand on each other. They are too close where the next follows
    after less than this share of the size of their letters. */
function loosenLines(share) {
  const range = document.createRange();
  const tight = new Map();
  for (const text of seenTexts(mail)) {
    const { fontSize, lineHeight } = getComputedStyle(text.parentElement);
    if (!(parseFloat(lineHeight) < parseFloat(fontSize)) || isKept(text.parentElement)) continue;
    let box = holderOf(text.parentElement);
    // A line without a height stands on those of the boxes after its own.
    while (box !== mail && box.clientHeight < parseFloat(fontSize) / 2) box = box.parentElement;
    tight.set(box, tight.get(box) ?? []);
    tight.get(box).push(text);
  }
  const areClose = ([box, texts]) => {
    const isRtl = getComputedStyle(box).direction === "rtl";
    let line = [];
    return texts.some((text) => {
      const element = text.parentElement;
      const size = parseFloat(getComputedStyle(element).fontSize) * (ignoresZoom ? 1 : scaleOf(element));
      range.selectNodeContents(text);
      return Array.from(range.getClientRects()).some(({ left, right, top, bottom }) => {
        const [before, middle] = [line[line.length - 1], (top + bottom) / 2];
        const below = before ? middle - before.middle : 0;
        if (Math.abs(below) > 2) line = [];
        // Without any height, all lines are in the same place.
        const isOnIt = line.some((other) => Math.min(right, other.right) - Math.max(left, other.left) > size / 2);
        line.push({ left, right, size, middle });
        if (isOnIt || !before || (isRtl ? right <= before.left + 1 : left >= before.right - 1)) return isOnIt;
        return below > 2 && below < ((before.size + size) / 2) * share;
      });
    });
  };
  const close = [...tight].filter(areClose).flatMap(([, texts]) => texts.map(({ parentElement }) => parentElement));
  close.forEach((element) => adjust(element, { "line-height": "1.15" }));
}

/** In how many lines a text stands. */
function linesOf(text) {
  const range = document.createRange();
  range.selectNodeContents(text);
  return new Set(Array.from(range.getClientRects(), (box) => Math.round(box.top))).size;
}

/** The short texts beside others that stand on one line: what is in a menu, or on a button. Where that is
    more than one text, it is the box they are in. */
function labelsOf(part) {
  const labels = new Set();
  const known = new Map();
  const isShort = (words) => columnsIn(words.trim()) <= 24;
  const isWhole = (box) => known.get(box) ?? known.set(box, isShort(box.textContent) && isOneLine(box)).get(box);
  for (const text of seenTexts(part)) {
    const cells = text.parentElement.closest("tr")?.cells ?? [];
    if (cells.length < 2 || !isShort(text.data) || linesOf(text) > 1) continue;
    const box = holderOf(text.parentElement);
    if (isAlone(text)) labels.add(text);
    else if (isWhole(box)) labels.add(box);
  }
  return labels;
}

/** The element that has the style of a label. */
const boxOfLabel = (label) => (label.nodeType === Node.TEXT_NODE ? label.parentElement : label);

/** The elements that say whether a label may be divided. */
const partsOf = (label) => (label.nodeType === Node.TEXT_NODE ? [label.parentElement] : [label, ...label.querySelectorAll("*")]);

const isTorn = (label) => (label.nodeType === Node.TEXT_NODE ? linesOf(label) > 1 : !isOneLine(label));

/** Whether a label goes on in the next line within one of its words, rather than between two of them. */
const isDivided = (label) => (label.nodeType === Node.TEXT_NODE ? [label] : seenTexts(label)).some((text) => hasTornWord(text, /[\p{L}\p{N}]{2,}/gu));

/** Whether all in a box stands beside each other, in whatever size it is. Two lines that are close reach a little
    into each other. */
function isOneLine(box) {
  const range = document.createRange();
  range.selectNodeContents(box);
  const lines = [...range.getClientRects()].filter(({ width }) => width > 0);
  const shared = Math.min(...lines.map(({ bottom }) => bottom)) - Math.max(...lines.map(({ top }) => top));
  return shared >= Math.min(...lines.map(({ height }) => height)) * 0.4;
}

// ---- Widths

const UNITS = { px: 1, pt: 96 / 72, pc: 16, in: 96, cm: 37.8, mm: 3.78, em: 16, rem: 16 };

/** A length written in a style or an attribute, in points; 0 for a share of something else. */
function points(written) {
  const [, size, unit] = /^\s*([\d.]+)\s*([a-z]*)\s*$/i.exec(written ?? "") ?? [];
  return size ? size * (UNITS[unit.toLowerCase() || "px"] ?? 0) : 0;
}

/** What an element asks for in points, wherever that is written; 0 for a share of something else. */
function asked(element, name) {
  const { value, unit } = element.computedStyleMap().get(name) ?? {};
  return unit === "px" ? value : 0;
}

/** The width in points an element asks for, if it does; or the height. */
const wanted = (element, side = "width") => asked(element, side) || asked(element, `min-${side}`);

/** Whether a mail wants a line to end in three points where it has no more room. */
function isCutShort(element) {
  const { textOverflow, overflowX, whiteSpace } = getComputedStyle(element);
  return textOverflow === "ellipsis" && overflowX !== "visible" && whiteSpace === "nowrap";
}

/** Whether the columns of a table have set widths, and cut lines short where these end. */
const cutsShort = (table) => getComputedStyle(table).tableLayout === "fixed" && !isGrid(table) && [...table.querySelectorAll("*")].some(isCutShort);

/** Boxes may be narrower than they were designed, and columns keep their shares of the width. */
function relax(share) {
  const changes = [];
  const shared = new Set();
  each("tr", (row) => {
    const cells = [...row.cells];
    const widths = cells.map((cell) => cell.offsetWidth);
    const whole = widths.reduce((sum, width) => sum + width, 0);
    // One without a width only keeps the others in the middle of a page that is wider than they are.
    const isAround = (cell) => !wanted(cell) && !letters(cell) && ![...cell.querySelectorAll("img")].some((image) => image.offsetWidth > 24);
    const filled = widths.reduce((sum, width, n) => sum + (isAround(cells[n]) ? 0 : width), 0);
    // The place of a small sign, or of a face beside the words, has no width to give.
    const places = cells.map((cell, n) => cells.length > 1 && widths[n] <= 100 && cell.querySelector("img") && (widths[n] <= 48 || !letters(cell)));
    const isFew = widths.reduce((sum, width, n) => sum + (places[n] && width > 48 ? width : 0), 0) < whole * 0.2;
    const isSmall = whole < mail.scrollWidth / 2;
    cells.forEach((cell, n) => {
      // The mail itself may lay its cells below each other, or leave some out.
      if (!wanted(cell) || getComputedStyle(cell).display !== "table-cell") return;
      const isPlace = places[n] && (isFew || widths[n] <= 48);
      // A space keeps two things apart, or words from the edge of a button, also in a table that is only as
      // wide as what is in it. One at the edge of the page gives way.
      const isSpace = widths[n] <= 48 && !letters(cell) && !cell.querySelector("img") && (isSmall || (n > 0 && n < cells.length - 1));
      const least = isPlace ? widths[n] : isSpace ? Math.max(widths[n] * share, Math.min(widths[n], 4)) : 0;
      const width = cells.length === 1 ? "auto" : least ? `${least}px` : `${(widths[n] / filled) * 100}%`;
      changes.push([cell, { width, "min-width": width.endsWith("px") ? width : "0" }]);
      if (!least && cells.every((other) => wanted(other) || !letters(other))) shared.add(cell.closest("table"));
    });
  });
  // Shares of a width that is not said would be shares of hardly any.
  shared.forEach((table) => {
    if (table.offsetWidth > 160 && String(table.computedStyleMap().get("width")) === "auto")
      changes.push([table, { width: "100%", "max-width": `${widthOf(table)}px` }]);
  });
  // A picture gives way as well, or its column would take the room of the words beside it.
  each("img", (image) => {
    // The mail may have it larger on a phone than it was designed.
    const width = Math.max(wanted(image), widthOf(image));
    if (width <= 100) return;
    changes.push([image, givingWay(image, width)]);
  });
  each("*", (element) => {
    const width = wanted(element);
    if (element.tagName === "COL") changes.push([element, { width: "auto" }]);
    if (!width || /^(IMG|COL)$/.test(element.tagName)) return;
    const { display, float, position } = getComputedStyle(element);
    if (display === "table-cell") return;
    if (width <= 160) {
      // A button would hold the column open that it stands in.
      const cell = width > 48 && letters(element) && element.parentElement.closest("td, th");
      if (cell && cell.parentElement.cells?.length > 1 && cell.clientWidth * share < width)
        changes.push([element, { width: "auto", "max-width": `${width}px`, "min-width": "0", ...apart(element) }]);
      return;
    }
    // A plain block leaves room for its own margins. One that only says how narrow it may get has no limit.
    const isBlock = display === "block" && float === "none" && /static|relative/.test(position);
    const space = spaceAround(element, share);
    const fills = space ? `calc(100% - ${space * 2}px)` : isBlock ? "auto" : "100%";
    const made = asked(element, "width");
    // A share of the page may be less than what it was drawn with.
    const around = element.parentElement.clientWidth - edgesInside(element.parentElement);
    const drawn = !made && !isBlock && element.offsetWidth < width + 2 ? { width: `${Math.min(100, (element.offsetWidth / around) * 100)}%` } : {};
    changes.push([element, made ? { width: fills, "max-width": `${width}px`, "min-width": "0", "box-sizing": "border-box" } : { ...drawn, "min-width": "0" }]);
    const height = asked(element, "height");
    if (element.tagName !== "TABLE" && height && letters(element))
      changes.push([element, { height: "auto", "min-height": `${height > 100 ? height * share : height}px` }]);
  });
  const short = new Set([...mail.querySelectorAll("table")].filter(cutsShort));
  each("table", (table) => {
    if (getComputedStyle(table).tableLayout === "fixed" && !short.has(table)) changes.push([table, { "table-layout": "auto" }]);
  });
  each("*:not(waft-whole)", (element) => {
    const isWhole = isDate(element) || (isCutShort(element) && short.has(element.closest("table")));
    const { whiteSpace, position } = getComputedStyle(element);
    // A line that has its place by numbers would stand on the next one.
    if (isWhole !== (whiteSpace === "nowrap") && position !== "absolute") changes.push([element, { "white-space": isWhole ? "nowrap" : "normal" }]);
  });
  each("pre", (element) => changes.push([element, { "white-space": "pre-wrap" }]));
  // Only a word nobody could fit is broken; amounts and dates stay whole.
  for (const text of longTexts()) {
    if (/[^\s\u2e80-\uffff@/._-]{25}/.test(text.data)) changes.push([text.parentElement, { "overflow-wrap": "anywhere" }]);
    allowBreaks(text);
  }
  changes.forEach(([element, styles]) => isKept(element) || adjust(element, styles));
}

/** How far a box in the middle of a wider one stays from its edges on a page that is narrower by this share: as
    far as it was designed, when it or a picture in it would touch the edge of the page otherwise. */
function spaceAround(box, share) {
  const around = box.parentElement;
  const [inner, outer, page] = [seen(box), seen(around), seen(mail)];
  const { paddingLeft, paddingRight } = getComputedStyle(around);
  const [left, right] = [inner.left - outer.left - parseFloat(paddingLeft), outer.right - inner.right - parseFloat(paddingRight)];
  if (left < 8 || left > inner.width * 0.15 || Math.abs(left - right) > 2) return 0;
  // What holds most of the mail is its page, and that has all the room there is.
  if (inner.left - left > page.left + 8 || letters(box) > allLetters / 2) return 0;
  const isBlock = getComputedStyle(box).display === "block";
  if (isBlock && ["margin-left", "margin-right"].some((side) => String(box.computedStyleMap().get(side)) !== "auto")) return 0;
  const most = Math.min(left * share, MARGIN);
  if (isMarkedOff(box)) return most;
  // The margins of the boxes around it, a picture has in any case.
  const margins = Array.from(box.querySelectorAll("img"), (image) => {
    const place = seen(image);
    if (place.width <= 24 || (place.left > inner.left + MARGIN && place.right < inner.right - MARGIN)) return MARGIN;
    let margin = 0;
    for (let part = image.parentElement; part !== around; part = part.parentElement) margin += parseFloat(getComputedStyle(part).paddingLeft) || 0;
    return margin;
  });
  return Math.max(0, Math.min(most, MARGIN - Math.min(MARGIN, ...margins)));
}

/** Whether one sees where a box ends: it has a frame, or another ground than what is around it. */
function isMarkedOff(box) {
  const { borderLeftWidth, borderRightWidth, backgroundColor } = getComputedStyle(box);
  if (parseFloat(borderLeftWidth) && parseFloat(borderRightWidth)) return true;
  if (parse(backgroundColor).a < 0.05) return false;
  let around = box.parentElement;
  while (around !== root && parse(getComputedStyle(around).backgroundColor).a < 0.05) around = around.parentElement;
  return getComputedStyle(around).backgroundColor !== backgroundColor;
}

/** The room between the words in a box and its edges. */
function roomBeside(box) {
  const range = document.createRange();
  const { left, right } = seen(box);
  return seenTexts(box).reduce(
    ([before, after], text) => {
      range.selectNodeContents(text);
      const words = seen(text.parentElement, range);
      return [Math.min(before, words.left - left), Math.min(after, right - words.right)];
    },
    [Infinity, Infinity],
  );
}

/** Some of the room beside its words, which a box keeps when it gets only as wide as they are. */
function apart(box) {
  const room = roomBeside(box);
  const style = getComputedStyle(box);
  const sides = ["padding-left", "padding-right"].filter((side, n) => room[n] > 8 && parseFloat(style.getPropertyValue(side)) < 4);
  return Object.fromEntries(sides.map((side) => [side, "4px"]));
}

/** Buttons, and what else has a few words on one line in a ground of its own, with the width and the room
    beside the words that they were designed with. */
function buttonsOf() {
  const buttons = new Map();
  const short = new Map([[mail, false]]);
  const isShort = (box) => short.get(box) ?? short.set(box, columnsIn(box.textContent.trim()) <= 30).get(box);
  for (const text of seenTexts(mail)) {
    let box = holderOf(text.parentElement);
    while (isShort(box) && !isMarkedOff(box)) box = box.parentElement;
    if (!isShort(box) || buttons.has(box) || isKept(box) || !isOneLine(box)) continue;
    // The cells of a table have what room there is.
    if ([...(box.parentElement.cells ?? [])].some((cell) => cell !== box && letters(cell))) continue;
    buttons.set(box, { width: box.offsetWidth, hasRoom: Math.min(...roomBeside(box)) >= 8 });
  }
  return buttons;
}

/** The other cells with something in them, in all the tables around a box. */
function cellsAround(box) {
  const cells = [];
  for (let table = box.closest("table"); table && mail.contains(table); table = table.parentElement.closest("table"))
    cells.push(...[...table.rows].flatMap((row) => [...row.cells]).filter((cell) => !cell.contains(box) && (letters(cell) || cell.querySelector("img"))));
  return cells;
}

/** Buttons are as wide as they were designed where there is room for that. Where there is not, their words
    still do not touch the edge. */
function keepRoom(buttons) {
  const widest = mail.scrollWidth;
  const tableOf = (box) => (/^T[DH]$/.test(box.tagName) ? box.closest("table") : box);
  const giveAll = (boxes, stylesOf) => {
    const before = boxes.map((box) => [box, box.getAttribute("style"), tableOf(box).parentElement.offsetHeight]);
    boxes.map((box) => [box, stylesOf(box)]).forEach(([box, styles]) => adjust(box, styles));
    const isWider = mail.scrollWidth > widest + 1;
    const worse = before.filter(([box, , height]) => isWider || !isOneLine(box) || tableOf(box).parentElement.offsetHeight > height + 2);
    worse.forEach(([box, style]) => restyle(box, style));
  };
  // One whose words were divided gets the room of empty columns beside it, and none that is used.
  for (const box of [...buttons.keys()].filter((box) => !isOneLine(box)).slice(0, 20)) {
    const others = cellsAround(box);
    if (others.length > 400) continue;
    const undo = keepState(box);
    const height = tableOf(box).parentElement.offsetHeight;
    const widths = others.map((cell) => cell.offsetWidth);
    [box, ...box.querySelectorAll("*")].forEach((part) => adjust(part, { "white-space": "nowrap" }));
    const isWider = mail.scrollWidth > widest + 1 || others.some((cell, n) => cell.offsetWidth < widths[n] - 1);
    if (isWider || !isOneLine(box) || tableOf(box).parentElement.offsetHeight > height) undo();
  }
  const whole = [...buttons.keys()].filter(isOneLine);
  const narrow = whole.filter((box) => tableOf(box) !== box && box.offsetWidth < buttons.get(box).width - 1);
  giveAll(narrow, (box) => {
    const table = tableOf(box);
    // One around it that has no width of its own gets as wide as it is.
    let outer = table;
    for (let cell = table.parentElement; cell.parentElement.cells?.length === 1; cell = outer.parentElement) {
      if (String(cell.closest("table").computedStyleMap().get("width")) !== "auto") break;
      outer = cell.closest("table");
    }
    const { parentElement: around } = outer;
    const room = (around.clientWidth - edgesInside(around)) / zoomOf(table) - outer.offsetWidth + box.offsetWidth;
    return { width: `${Math.max(box.offsetWidth, Math.min(buttons.get(box).width, room))}px`, "box-sizing": "border-box" };
  });
  // Larger words may take up what they had.
  const roomy = whole.filter((box) => buttons.get(box).hasRoom || textScale > 1);
  for (const least of [10, 6]) {
    const close = roomy.filter((box) => Math.min(...roomBeside(box)) < 5);
    giveAll(close, (box) => {
      const { paddingLeft, paddingRight } = getComputedStyle(box);
      const [before, after] = roomBeside(box).map((room) => Math.max(0, least - room) / scaleOf(box));
      return { "padding-left": `${parseFloat(paddingLeft) + before}px`, "padding-right": `${parseFloat(paddingRight) + after}px` };
    });
  }
}

/** Words that stay on one line. No style of a mail is meant for such an element. */
function whole(words) {
  const piece = document.createElement("waft-whole");
  set(piece, { "white-space": "nowrap" });
  piece.append(words);
  return piece;
}

/** A date that stands by itself, which would be divided at its hyphens or strokes. */
const isDate = (element) => !element.children.length && /^\s*\d{1,4}([-/]\d{1,4}){1,3}\s*$/.test(element.textContent);

/** Nor is one in a text, where the line would end in it, or an amount after the sign of its currency. */
function keepDates() {
  const date = /(\b\d{4}-\d{1,2}-\d{1,2}\b|[¥￥$€£]\s\d[\d,.]*)/;
  const torn = seenTexts(mail).filter((text) => date.test(text.data) && !isKept(text.parentElement) && hasTornWord(text, new RegExp(date, "g")));
  for (const text of torn) {
    const pieces = text.data.split(date).map((piece, n) => (n % 2 ? whole(piece) : piece));
    text.replaceWith(...pieces.filter((piece) => piece !== ""));
  }
}

/** The signs of Chinese, and of what is written like it: a line may end after each of them. */
const SIGN = /[\u3040-\u30ff\u3400-\u9fff\uac00-\ud7af]/;

/** Words of up to four signs, as they stand in the head of a table. */
function isLabel(text) {
  const words = text.data.trim();
  return SIGN.test(words) && columnsIn(words) <= 24 && words.split(/[^\p{L}\p{N}]+/u).every((word) => columnsIn(word) <= 8);
}

/** Whether nothing stands in the same line as a text, or the line may end there. */
function isAlone(text) {
  const isEmpty = (node) => !hasText(node.textContent) && !(node.nodeType === Node.ELEMENT_NODE && (node.matches("br, wbr, img") || node.querySelector("img")));
  return ["previousSibling", "nextSibling"].every((side) => {
    for (let node = text; ; node = node.parentElement) {
      if (node !== text && holderOf(node) === node) return true;
      let next = node[side];
      while (next && isEmpty(next)) next = next[side];
      if (next) return next.nodeType === Node.ELEMENT_NODE && (next.matches("br, wbr") || !/^(inline|contents)/.test(getComputedStyle(next).display));
    }
  });
}

/** Whether the mail itself wants a text in a box so narrow that its signs stand below each other. */
function isUpright(text) {
  const size = typeOf(text.parentElement).size * textScale;
  const box = text.parentElement.closest("td, th") ?? holderOf(text.parentElement);
  const { value, unit } = box.computedStyleMap().get("width") ?? {};
  const made = unit === "px" ? value : unit === "percent" ? value * 7 : Infinity;
  return made < Math.min(4, letters(text)) * size;
}

/** A narrow column would hold a word of Chinese as signs below each other. Where it does, the short words of
    its table stay whole, and every line of a longer text has some signs. */
function keepSigns() {
  if (!SIGN.test(mail.textContent)) return;
  const sizes = new Map();
  const sizeOf = (element) => sizes.get(element) ?? sizes.set(element, parseFloat(getComputedStyle(element).fontSize)).get(element);
  const texts = seenTexts(mail).filter((text) => SIGN.test(text.data) && !isKept(text.parentElement) && !text.parentElement.matches("waft-whole"));
  const isTorn = (text) => {
    const lines = linesOf(text);
    if (lines < 2 || isUpright(text)) return false;
    if (!isLabel(text)) return lines > 2 && columnsIn(text.data.trim()) / lines < 6;
    return hasTornWord(text, /[\p{L}\p{N}]{2,}/gu) && (isAlone(text) || isLink(text));
  };
  // One of several beside each other, as at the end of much mail.
  const isLink = (text) => text.parentElement.tagName === "A" && text.parentElement.childNodes.length === 1;
  const torn = new Set(texts.filter(isTorn));
  // One that is tied to the amount after it would have its last sign go there. The amount does without it.
  const tied = texts.filter(
    (text) => !torn.has(text) && /\u00a0$/.test(text.data) && isLabel(text) && !isAlone(text) && hasTornWord(text, /[\p{L}\p{N}]{2,}/gu),
  );
  for (const text of tied) {
    text.data = text.data.replace(/\u00a0+$/, "");
    text.after(" ");
    keepWords(text);
  }
  if (!torn.size) return;
  const tables = new Set([...torn].filter(isAlone).map((text) => text.parentElement.closest("table")));
  tables.delete(null);
  const changes = [];
  const labels = [];
  for (const text of texts) {
    const element = text.parentElement;
    if (!torn.has(text) && !tables.has(element.closest("table"))) continue;
    if (isLabel(text)) {
      if (isAlone(text)) labels.push(text);
      else if (torn.has(text)) changes.push([element, { "white-space": "nowrap" }]);
    } else {
      const cell = element.closest("td, th");
      const least = Math.min(4, letters(text)) * sizeOf(element);
      if (cell && holderOf(element) === cell && cell.clientWidth - (edgesOf(cell) || 0) < least) changes.push([cell, { "min-width": `${least}px` }]);
    }
  }
  changes.forEach(([element, styles]) => adjust(element, styles));
  labels.forEach(keepWords);
}

/** A line may end between the words of a label, or before a bracket, and nowhere else. `keep-all` would
    do that as well, but on an iPhone it leaves the bracket behind. */
function keepWords(text) {
  const [first, ...others] = text.data.split(/(?=[（(【「『《〈“‘[{])|(?<=[：、，；／/|]|\S\s+)(?=\S)/);
  const start = whole("");
  text.replaceWith(start, ...others.flatMap((piece) => [document.createElement("wbr"), whole(piece)]));
  text.data = first;
  start.append(text);
}

/** Also in a mail that fits, the widths written for a wide page may leave a column hardly a letter, divide
    its amounts, or let its words stand on those beside it. Then each has what it needs for them. */
function easeColumns() {
  keepDates();
  keepSigns();
  const isLeft = (cell) =>
    cell.scrollWidth > cell.clientWidth + 3 &&
    getComputedStyle(cell).overflowX === "visible" &&
    getComputedStyle(cell.closest("table")).tableLayout === "fixed";
  const tables = new Set();
  const torn = [];
  each("td, th", (cell) => {
    if (isKept(cell) || !letters(cell) || cell.querySelector("table")) return;
    const isSingle = cell.parentElement.cells?.length === 1;
    const isTorn = !isSingle && cell.offsetWidth < 200 && seenTexts(cell).some((text) => hasTornWord(text));
    if (isTorn) torn.push(cell);
    if (isTorn || isLeft(cell) || (cell.offsetWidth < 72 && cell.offsetHeight > 48 && seenTexts(cell).some((text) => isSqueezed(text, 6))))
      tables.add(cell.closest("table"));
  });
  for (const table of tables) {
    if (cutsShort(table)) continue;
    adjust(table, { "table-layout": "auto" });
    const cells = [...table.rows].flatMap((row) => [...row.cells]);
    [...table.querySelectorAll("col"), ...cells].forEach((part) => wanted(part) && adjust(part, { width: "auto", "min-width": "0" }));
    cells.forEach((cell) => isDate(cell) && adjust(cell, { "white-space": "nowrap" }));
  }
  torn
    .flatMap((cell) => [cell, ...cell.querySelectorAll("*")])
    .forEach((part) => adjust(part, { "word-break": "normal", "line-break": "auto", "overflow-wrap": "break-word" }));
  if (tables.size) keepSigns();
}

/** Whether a text stands in many lines, with fewer signs in each than it should have at least. */
function isSqueezed(text, least) {
  const lines = linesOf(text);
  return lines > 3 && columnsIn(text.data.trim()) / lines < least && !isUpright(text);
}

/** The longer texts of a table that hardly have any room left beside the others. */
const squeezedIn = (table) => seenTexts(table).filter((text) => isSqueezed(text, 10));

/** Whether a word or an amount goes on in the next line. */
function hasTornWord(text, words = /[^\s\u2e80-\uffff@/_-]{3,16}/g) {
  if (linesOf(text) < 2) return false;
  const range = document.createRange();
  return [...text.data.matchAll(words)].some(({ index, 0: word }) => {
    range.setStart(text, index);
    range.setEnd(text, index + word.length);
    return new Set(Array.from(range.getClientRects(), ({ top }) => Math.round(top))).size > 1;
  });
}

/** A picture that has words flow around it gets the lines for itself where it leaves these hardly any room. */
function liftPictures() {
  const changes = [];
  const flows = (part) => part.nodeType !== Node.ELEMENT_NODE || getComputedStyle(part).float === "none";
  each("img, table, div, a, span, figure", (part) => {
    if (flows(part) || part.offsetWidth < 48 || !(part.tagName === "IMG" || part.querySelector("img"))) return;
    const box = holderOf(part.parentElement);
    const room = box.clientWidth - edgesInside(box) - part.offsetWidth;
    // With words of its own, it may as well be a column beside another.
    const isNamed = letters(part) > 0;
    const around = isNamed ? [...box.childNodes].filter(flows).reduce((sum, one) => sum + letters(one), 0) : letters(box);
    const least = parseFloat(getComputedStyle(box).fontSize) * (isNamed ? 6 : 11);
    if (room > 8 && room < least && around > 60) changes.push([part, `calc(50% - ${part.offsetWidth / 2}px)`]);
  });
  changes.forEach(([part, space]) => isKept(part) || adjust(part, { "margin-left": space, "margin-right": space }));
}

/** The styles of a picture that is as wide as it was designed only where there is room for that. */
function givingWay(image, width = widthOf(image)) {
  const share = besideOthers(image);
  const [all, edges] = [share ? `${share}% - 4px` : "100%", edgesOf(image)];
  // Not so narrow that nothing could be made out, least of all one that is small already.
  return { width: `calc(${all} - ${edges}px)`, "max-width": `${width}px`, "min-width": width > 160 ? "40px" : "72px", ...shapeOf(image) };
}

/** The share of its line in percent a picture has that stands on it with others. What is between them
    stays as wide as it is. */
function besideOthers(image) {
  const box = holderOf(image.parentElement);
  const whole = box.clientWidth - edgesInside(box);
  const others = [...box.querySelectorAll("img")].filter(
    (other) => other !== image && other.offsetWidth > 8 && Math.abs(other.offsetTop + other.offsetHeight - image.offsetTop - image.offsetHeight) < 4,
  );
  if (!others.length || !whole || others.some((other) => Math.abs(other.offsetLeft - image.offsetLeft) < 4)) return;
  return (image.offsetWidth / whole) * 100;
}

/** Lower than this, a picture is a line. */
const THIN = 12;

/** What stands beside each other as columns, whether cells of a table or boxes, with what fills each. */
function columnsOf() {
  const found = [];
  const isFull = (part) => part.offsetWidth > 0 && (letters(part) > 0 || part.querySelector("img"));
  const add = (kind, box, cells) => {
    const filling = cells.flatMap((cell) => [...cell.querySelectorAll("table, div, img")].filter((part) => part.offsetWidth > cell.clientWidth * 0.8));
    found.push({ kind, box, cells, filling });
  };
  each("table", (table) => {
    if (isKept(table) || table.querySelector("th")) return;
    const rows = [...table.rows].filter((row) => [...row.cells].filter(isFull).length > 1);
    // What stands in more than one row belongs together from above to below.
    if (rows.length === 1 && [...rows[0].cells].filter(isFull).length <= 4) add("cells", table, [...rows[0].cells]);
  });
  each("div, section, td, center", (box) => {
    if (box.children.length < 2 || isKept(box)) return;
    const { display, flexDirection, gridTemplateColumns } = getComputedStyle(box);
    const isGridBox = /grid/.test(display) && /\S \S/.test(gridTemplateColumns);
    const isRow = isGridBox || (/flex/.test(display) && !/column/.test(flexDirection));
    const parts = [...box.children].filter((part) => {
      if (!isFull(part) || part.tagName === "A") return false;
      const style = getComputedStyle(part);
      return isRow || ((style.float !== "none" || /^inline-(block|table)$/.test(style.display)) && wanted(part) > 100);
    });
    const isBeside = parts.length > 1 && Math.abs(parts[0].offsetTop - parts[1].offsetTop) < parts[0].offsetHeight / 2;
    if (isBeside) add(isGridBox ? "grid" : isRow ? "row" : "boxes", box, parts);
  });
  return found;
}

/** Columns stand below each other where they would get too narrow to be read. */
function stackColumns(columns) {
  const length = (part) => columnsIn(part.textContent.replace(/\s+/g, " "));
  const isNarrow = (text) => {
    const lines = linesOf(text);
    return lines > 3 && columnsIn(text.data.trim()) / lines < 13;
  };
  // Some short texts below each other may take as many lines as a long one.
  const isNarrowInAll = (cell) => {
    const divided = seenTexts(cell)
      .map((text) => [columnsIn(text.data.trim()), linesOf(text)])
      .filter(([, lines]) => lines > 1);
    const [signs, lines] = [0, 1].map((n) => divided.reduce((sum, one) => sum + one[n], 0));
    return signs > 60 && signs / lines < 13;
  };
  const stacked = columns.filter(({ kind, box, cells }) => {
    // Boxes go to the next line by themselves. One that is alone there may have all of it.
    if (kind === "boxes")
      return cells.some((cell) => length(cell) > 40) && cells.every((cell) => points(cell.style.maxWidth) * 2 > box.clientWidth - edgesInside(box));
    // The mail itself may lay its cells below each other, or leave some out.
    if (kind === "cells" && !cells.every((cell) => /table-cell|none/.test(getComputedStyle(cell).display))) return false;
    const long = cells.filter((cell) => length(cell) > 90);
    if (long.length > 1 && long.some((cell) => cell.offsetWidth * scaleOf(cell) < 170)) return true;
    if (long.some((cell) => (cell.clientWidth - edgesInside(cell)) * scaleOf(cell) < 130 || isNarrowInAll(cell))) return true;
    return cells.some((cell) => length(cell) > 24 && seenTexts(cell).some(isNarrow));
  });
  const styles = { display: "block", width: "auto", "max-width": "none", height: "auto", "box-sizing": "border-box" };
  for (const { kind, box, cells, filling } of stacked) {
    if (kind === "grid") adjust(box, { "grid-template-columns": "minmax(0, 1fr)" });
    if (kind === "row") adjust(box, { "flex-direction": "column", "align-items": "stretch" });
    // Its other rows would still have a second column, and hold these to the width of the first.
    const others = kind === "cells" ? [...box.rows].filter((row) => row.cells.length > 1 && !row.contains(cells[0])) : [];
    others.flatMap((row) => [...row.cells]).forEach((cell) => adjust(cell, styles));
    cells.forEach((cell, n) => {
      if (kind === "grid") return;
      const space = n < cells.length - 1 && cell.offsetHeight > 24 ? Math.max(12, parseFloat(getComputedStyle(cell).paddingBottom)) : 0;
      adjust(cell, { ...styles, ...(kind === "boxes" ? { float: "none" } : {}), ...(space ? { "padding-bottom": `${space}px` } : {}) });
    });
    filling.forEach((part) => part.style.maxWidth && adjust(part, { "max-width": "none" }));
  }
}

/** The height that goes with any width of a picture: as the mail has it, which stretches the smallest of
    pictures to a space. A line stays as thick as it is. */
function shapeOf(image) {
  const [width, height] = [asked(image, "width"), asked(image, "height")];
  if (height && height < THIN) return {};
  return { height: "auto", "min-height": "0", ...(width && height ? { "aspect-ratio": `${width} / ${height}` } : {}) };
}

/** Amounts and words stay in one piece, also where the mail would have them broken anywhere. What is
    too long for its line still is. */
function keepWhole() {
  const breaks = /break-all|anywhere/;
  const isInSheet = breaks.test(adopted.textContent);
  const changes = [];
  each(isInSheet ? "*" : '[style*="break-all"], [style*="anywhere"]', (element) => {
    const { wordBreak, lineBreak, overflowWrap } = getComputedStyle(element);
    if (breaks.test(`${wordBreak} ${lineBreak} ${overflowWrap}`)) changes.push(element);
  });
  const isLong = /[^\s\u2e80-\uffff]{25}/;
  changes
    .map((element) => [element, isLong.test(element.textContent) ? "anywhere" : "break-word"])
    .forEach(([element, wrap]) => adjust(element, { "word-break": "normal", "line-break": "auto", "overflow-wrap": wrap }));
}

/** Nobody would look for more below as much of an empty page. */
const BLANK = 800;

/** Mail is designed no wider than this. A picture that is has more pixels than it needs. */
const WIDEST = 900;

/** The boxes that were made as high as what they show, a picture in them or behind them, with their
    sizes as they were designed. */
function shapesOf() {
  const grounds = new Map(painted.map(({ element, layers }) => [onPage(element), layers.some((layer) => layer.address) ? layers : []]));
  const shapes = [];
  each("table, tr, td, th, div, section, center, a", (box) => {
    const layers = grounds.get(box) ?? [];
    const [height, least] = [asked(box, "height"), asked(box, "min-height")];
    const isHigh = Math.max(height, least) > 100;
    if ((!layers.length && !isHigh) || box.offsetWidth <= 160 || isKept(box)) return;
    const pictures = isHigh ? Array.from(box.querySelectorAll("img"), (image) => ({ image, made: wanted(image) || image.naturalWidth })) : [];
    const widest = pictures.reduce((most, one) => (one.made > most.made ? one : most), { made: 160 });
    if (layers.length || widest.image) shapes.push({ box, layers, height, least, widest, width: widthOf(box), tall: box.offsetHeight });
  });
  return shapes;
}

/** How much narrower than it was designed a box is, by itself or by what it shows: one that is as wide
    as the page has no width of its own to tell. */
function shareOf({ box, layers, height, least, widest, width }) {
  const now = widthOf(box);
  const designed = [width];
  const high = height || least;
  for (const { address, size } of high ? layers : []) {
    const look = looks.get(address);
    if (!look) continue;
    // As it is drawn where nothing of it is cut off.
    if (size === "cover") designed.push((high * look.width) / look.height);
    else if (size === "auto" && Math.abs(look.height - high) < high * 0.4) designed.push(look.width);
  }
  const shares = designed.filter((width) => width === designed[0] || width <= WIDEST).map((width) => now / width);
  if (widest.image && widest.made <= WIDEST) shares.push(widthOf(widest.image) / widest.made);
  return Math.min(...shares);
}

/** Boxes that got narrower get lower by as much, so that no picture is cut off or stands in an empty
    space. Words in them still get the height they need. */
function keepShapes(shapes) {
  const changes = [];
  for (const shape of shapes) {
    const { box, layers, height, least, width, tall } = shape;
    const share = shareOf(shape);
    if (!share || share > 0.97) continue;
    const styles = {};
    // Of a cell, the height is the least it has.
    if (height && /^T/.test(box.tagName)) styles.height = `${height * share}px`;
    else if (height) Object.assign(styles, { height: "auto", "min-height": `${height * share}px` });
    if (least) styles["min-height"] = `${least * share}px`;
    if (layers.length) {
      const sizes = listed(getComputedStyle(box).backgroundSize).map((size, n) => {
        const look = looks.get(layers[n]?.address);
        // One that is much smaller than its box is a pattern, or stands beside the words.
        if (size === "auto") return look?.width > (box.offsetWidth / share) * 0.6 ? "cover" : size;
        if (/^100%( auto)?$/.test(size)) return look?.height * width > look?.width * tall * 0.9 ? "cover" : size;
        return size.replace(/([\d.]+)px/g, (_, length) => `${length * share}px`);
      });
      styles["background-size"] = sizes.join(", ");
    }
    changes.push([box, styles]);
  }
  changes.forEach(([box, styles]) => adjust(box, styles));
}

/** A picture that was made to end short of the right edge, as it does on the left, does so still when
    it takes all the width there is. */
function keepMargins(room) {
  const changes = [];
  each("img", (image) => {
    if (image.offsetWidth <= room * 0.6 || isKept(image)) return;
    const { left, right } = seen(image);
    const space = Math.round(left - mail.getBoundingClientRect().left);
    if (space < 8 || space > 48 || Math.abs(right - left + space - room) > 2 || Math.max(wanted(image), points(image.style.maxWidth)) <= image.offsetWidth)
      return;
    changes.push([image, { width: `${image.offsetWidth - space}px`, height: "auto", "min-height": "0" }]);
  });
  changes.forEach(([image, styles]) => adjust(image, styles));
}

/** What a box cuts off at its side is shown, and so counts for how wide the mail is. One that holds much
    more than it shows was made to hide it. */
function showCutOff(room) {
  const changes = cutOff(room).map((box) => [
    box,
    getComputedStyle(box).display === "block" ? { overflow: "visible", display: "flow-root" } : { overflow: "visible" },
  ]);
  changes.forEach(([box, styles]) => adjust(box, styles));
}

/** The boxes that cut off a part of what is in them. */
const cutOff = (room) =>
  [...mail.querySelectorAll("div, table, td, section, center, article, main")].filter((box) => {
    if (
      box.scrollWidth <= box.clientWidth + 1 ||
      box.scrollWidth > box.clientWidth * 1.7 * Math.max(1, textScale) ||
      box.clientWidth * scaleOf(box) < room * 0.6
    )
      return false;
    const { overflowX, textOverflow } = getComputedStyle(box);
    return /hidden|clip/.test(overflowX) && textOverflow !== "ellipsis";
  });

/** The texts in cells with a word so long that it would make its column wide. */
function longTexts() {
  const walker = document.createTreeWalker(mail, NodeFilter.SHOW_TEXT);
  const texts = [];
  while (walker.nextNode()) {
    const text = walker.currentNode;
    if (/[^\s\u2e80-\uffff-]{16}/.test(text.data) && text.parentElement.closest("td, th") && !isKept(text.parentElement)) texts.push(text);
  }
  return texts;
}

/** Lets a long address go on in the next line, after a mark that divides it; the point in an amount does not. */
const allowBreaks = (text) => divide(text, /(?<=[\w)][@/._?&=])(?<!\d\.(?=\d))(?=\w{2})/);

/** Lets a line end where a text is divided. */
function divide(text, marks) {
  const pieces = text.data.split(marks);
  if (pieces.length > 1) text.replaceWith(...pieces.flatMap((piece, n) => (n ? [document.createElement("wbr"), piece] : [piece])));
}

/** Margins made for a desk take too much of a phone. */
function narrowMargins() {
  const changes = [];
  each("*", (element) => {
    if (isKept(element)) return;
    const style = getComputedStyle(element);
    for (const side of ["padding-left", "padding-right"]) {
      if (parseFloat(style.getPropertyValue(side)) > 24) changes.push([element, { [side]: "20px" }]);
    }
  });
  changes.forEach(([element, styles]) => adjust(element, styles));
}

/** The field a report has for its log is as wide as so many letters. What does not fit goes on in its next
    line: all else need not be small for its sake. */
function narrowFields(room) {
  const end = seen(mail).left + room + 1;
  const wide = [...mail.querySelectorAll("textarea")].filter((field) => seen(field).right > end);
  wide.forEach((field) => adjust(field, { width: "100%", "box-sizing": "border-box" }));
}

/** Each reply is set in a little more than the one it answers. After some of them, a phone has no room left:
    those in the first ones are set in by less, and the others not at all. */
function narrowQuotes(room) {
  // Some programs have a line on one side of them, and nothing else that tells what they are.
  const quotes = [...mail.querySelectorAll('blockquote, div[style*="border-left"], div[style*="border-right"]')].filter((box) => {
    const { borderLeftStyle, borderRightStyle } = getComputedStyle(box);
    return box.tagName === "BLOCKQUOTE" || (borderLeftStyle === "none") !== (borderRightStyle === "none");
  });
  const levels = new Map();
  for (const quote of quotes) {
    let outer = quote.parentElement;
    while (outer !== mail && !levels.has(outer)) outer = outer.parentElement;
    levels.set(quote, (levels.get(outer) ?? 0) + 1);
  }
  const { left } = mail.getBoundingClientRect();
  const isFarIn = (quote) => (getComputedStyle(quote).direction === "rtl" ? seen(quote).right < left + room * 0.8 : seen(quote).left > left + room * 0.2);
  if (!quotes.some((quote) => levels.get(quote) > 1 && isFarIn(quote))) return;
  const changes = quotes.map((quote) => {
    const isDeep = levels.get(quote) > 8;
    const style = getComputedStyle(quote);
    const least = (name, most) => (isDeep ? "0" : `${Math.min(most, parseFloat(style.getPropertyValue(name)))}px`);
    const sides = ["left", "right"].map((side) => ({ [`margin-${side}`]: least(`margin-${side}`, 4), [`padding-${side}`]: least(`padding-${side}`, 8) }));
    return [quote, Object.assign({}, ...sides, isDeep && { "border-left": "0", "border-right": "0" })];
  });
  changes.forEach(([quote, styles]) => isKept(quote) || adjust(quote, styles));
}

/** What only some programs show may hold a mail open far below all that is seen of it here. */
function closeBlank() {
  const range = document.createRange();
  const texts = seenTexts(mail);
  const end = seen(mail).bottom - BLANK;
  const isBelow = (text) => placeOf(text, range).bottom > end;
  if (!texts.length || isBelow(texts[texts.length - 1]) || texts.some(isBelow)) return;
  const drawn = painted.filter(({ layers }) => layers.some(({ address }) => address)).map(({ element }) => onPage(element));
  if ([...mail.querySelectorAll("img"), ...drawn].some((picture) => seen(picture).bottom > end)) return;
  const boxes = [...mail.querySelectorAll("*")].filter((box) => Math.max(asked(box, "height"), asked(box, "min-height")) > BLANK);
  boxes.forEach((box) => adjust(box, { height: "auto", "min-height": "0" }));
}

/** What reaches below the end of the mail, as a stamp that lies on it or the edge of a button, is seen as well.
    Of what is far below, that is only so where much of the mail is there. */
function keepEnd() {
  if (mail.scrollHeight <= mail.clientHeight + 1) return;
  const end = mail.getBoundingClientRect().bottom * (ignoresZoom ? zoomOf(mail) : 1);
  const bottoms = new Map();
  let beyond = 0;
  for (const text of seenTexts(mail)) {
    const box = text.parentElement;
    if (!bottoms.has(box)) bottoms.set(box, seen(box).bottom);
    if (bottoms.get(box) > end + 400) beyond += letters(text);
  }
  each("img", (image) => bottoms.set(image, seen(image).bottom));
  const most = beyond > allLetters / 10 ? Infinity : end + 400;
  const lowest = Math.min(most, Math.max(end, ...bottoms.values()));
  if (lowest > end + 1) adjust(mail, { "padding-bottom": `${(lowest - end) / zoomOf(mail)}px` });
}

/** How far from the edge of a sheet its words stand at least. */
const MARGIN = 16;

/** The boxes that were set in, with what they had before. */
const insets = new Map();

function setIn(box, styles) {
  const now = Object.keys(styles).map((name) => [name, box.style.getPropertyValue(name), box.style.getPropertyPriority(name)]);
  insets.set(box, [...now, ...(insets.get(box) ?? [])]);
  set(box, styles);
}

/** How far to the right the lines in a box can go. */
const innerEnd = (box) => seen(box).right - parseFloat(getComputedStyle(box).paddingRight) * scaleOf(box);

/** Whether a picture takes only a part of its line and has it for itself, as the sign of a sender. The
    pieces of a larger one do not. */
function isSign(image, room) {
  const { width } = seen(image);
  if (width < 8 || width > room * 0.6) return false;
  const line = image.closest("tr") ?? holderOf(image.parentElement);
  return [...line.querySelectorAll("img")].every(
    (other) => other === image || other.offsetWidth < 8 || seen(other).top >= seen(image).bottom - 1 || seen(other).bottom <= seen(image).top + 1,
  );
}

/** Whether an element stands on a box that goes from edge to edge in a colour of its own. */
function isOnBar(element, room) {
  const { backgroundColor } = getComputedStyle(document.body);
  const ground = [backgroundColor, getComputedStyle(root).getPropertyValue("--waft-ground").trim()].map(parse).find(({ a }) => a > 0.05);
  for (let box = element; box !== mail; box = box.parentElement) {
    const color = parse(getComputedStyle(box).backgroundColor);
    if (color.a > 0.95 && seen(box).width > room - 2) return contrast(color, ground) > 1.1;
  }
  return false;
}

/** The button that words are on, with the element that moves it. */
function buttonAround(element, room) {
  let found = [];
  for (let box = element; box !== mail && seen(box).width < room * 0.9 && columnsIn(box.textContent.trim()) <= 30; box = box.parentElement) {
    if (!isMarkedOff(box)) continue;
    if ([...(box.parentElement.cells ?? [])].some((cell) => cell !== box && letters(cell))) return [];
    found = [box, /^T[DH]$/.test(box.tagName) ? box.closest("table") : box];
  }
  return found;
}

/** Whether much of the mail goes from edge to edge, and would look lost in a frame: a bar in a colour of its
    own, pictures, or a table that needs all the room there is. */
function isFullWidth(room) {
  const isWide = (element) => seen(element).width > room - 2;
  const pictures = [...mail.querySelectorAll("img")].filter(isWide);
  return (
    pictures.length > 1 ||
    pictures.some((image) => seen(image).top - seen(mail).top < 48) ||
    [...mail.querySelectorAll("table")].some(
      (table) => isWide(table) && isGrid(table) && ((zoomOf(table) < 1 && !smaller.includes(table)) || leavesFrame(table)),
    ) ||
    painted.some(({ element }) => mail.contains(onPage(element)) && isOnBar(onPage(element), room))
  );
}

/** Words that would touch the edge of their sheet move in a little, and with them those that stand
    almost there, a button, and a small picture above or below them. Others may go up to it. With less room,
    columns may go below each other, and have their words elsewhere. */
const insetSheet = () => isSheet && insetWords() && insetWords(2);

/** Whether some of them did. Those that are this much nearer than they should be may stay. */
function insetWords(spare = 0) {
  const room = mail.clientWidth * zoomOf(mail);
  const range = document.createRange();
  const boxes = new Map();
  const buttons = new Map();
  const add = (box, left, right) => {
    const found = boxes.get(box) ?? { left: Infinity, right: 0 };
    boxes.set(box, { left: Math.min(found.left, left), right: Math.max(found.right, right) });
  };
  // What the reader moves sideways has no place that stays.
  const moving = mail.classList.contains("waft-wide") ? [mail] : framesOver();
  let [least, most, top, first] = [Infinity, 0, Infinity, null];
  for (const text of seenTexts(mail).slice(0, 400)) {
    const element = text.parentElement;
    if (isKept(element) || moving.some((part) => part.contains(element))) continue;
    const [button, mover] = buttonAround(element, room);
    const start = button ? seen(button).left : MARGIN;
    if (start < MARGIN - spare) buttons.set(mover, start);
    const box = holderOf(element);
    const { left, right: end, top: height } = placeOf(text, range);
    // More than one line may end as far as their box goes.
    const right = linesOf(text) > 1 ? Math.max(end, innerEnd(box)) : end;
    if (height < top) [top, first] = [height, element];
    [least, most] = [Math.min(least, left), Math.max(most, right)];
    // Beside others, words and pictures of a column stand in one line.
    const isInColumn =
      left >= 4 && [...(element.closest("tr")?.cells ?? [])].filter((cell) => cell.offsetWidth > 24 && (letters(cell) || cell.querySelector("img"))).length > 1;
    if ((left < MARGIN - spare && !isInColumn && !buttons.has(mover)) || right > room - 4) add(box, left, right);
  }
  // Of the longest mail, an Android phone shows only a part, and moves the page for it.
  if (top - document.body.getBoundingClientRect().top < 10 && !isOnBar(first, room)) setIn(document.body, { "padding-top": "16px", "padding-bottom": "18px" });
  if (least >= 8 && most <= room - 4) return false;
  // One that was written for a page with a margin gets it for all that is in it.
  const isWhole = boxes.has(mail) || (hasMargin && !isFullWidth(room));
  if (isWhole) setIn(document.body, { "padding-left": `${MARGIN}px`, "padding-right": `${MARGIN}px` });
  const withWords = [...boxes.keys()];
  each("img", (image) => {
    const [{ left }, box] = [seen(image), holderOf(image.parentElement)];
    if (left < 8 && withWords.some((other) => box.contains(other)) && isSign(image, room)) add(box, left, left);
  });
  const changes = new Map();
  const inOrder = [...boxes.keys()].sort((one, other) => (one.compareDocumentPosition(other) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1));
  for (const box of isWhole ? [] : inOrder) {
    const { left, right } = boxes.get(box);
    const [style, edges, scale, inner] = [getComputedStyle(box), seen(box), scaleOf(box), innerEnd(box)];
    // What is in a box that moves in does so with it.
    const isIn = (side) => [...changes].some(([outer, styles]) => outer.contains(box) && styles[side]);
    const styles = {};
    if (left < MARGIN && edges.left < MARGIN && !isIn("padding-left")) styles["padding-left"] = `${parseFloat(style.paddingLeft) + (MARGIN - left) / scale}px`;
    if (inner > room - MARGIN && (right > room - 4 || styles["padding-left"]) && !isIn("padding-right"))
      styles["padding-right"] = `${parseFloat(style.paddingRight) + (inner - room + MARGIN) / scale}px`;
    if (Object.keys(styles).length) changes.set(box, { ...styles, "box-sizing": "border-box" });
  }
  buttons.forEach((left, button) => {
    if (isWhole || [...changes].some(([outer, styles]) => outer.contains(button) && styles["padding-left"])) return;
    changes.set(button, { "margin-left": `${parseFloat(getComputedStyle(button).marginLeft) + (MARGIN - left) / scaleOf(button)}px` });
  });
  if (spare && !changes.size) return false;
  // The mail as it is, before anything was made to fit.
  takeBack(mail);
  changes.forEach((styles, box) => setIn(box, styles));
  fit();
  return true;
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

/** How wide something is to a part of a point. Heights that follow from a rounded width leave a line open
    between the pieces of a picture. */
const widthOf = (element) => seen(element).width / scaleOf(element);

/** Draws a part smaller until it fits the room it has, within limits. Nobody would look for a few points beside
    the page: for those, it may be a little smaller yet. */
function shrink(part, room, smallest = SMALLEST) {
  const share = room / Math.max(part.scrollWidth, part.offsetWidth);
  adjust(part, { zoom: String(Math.min(zoomOf(part), share > smallest * 0.94 ? share : smallest)) });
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

/** The same, where the mail leaves room for one. A cell that is only as wide as what is in it does not. */
function opened(table) {
  const wasFramed = table.parentElement.matches(".waft-table");
  const frame = framed(table);
  const hasRoom = frame.clientWidth >= mail.clientWidth * 0.4;
  if (!hasRoom && !wasFramed) frame.replaceWith(table);
  if (hasRoom && !wasFramed) ownFrames.add(frame);
  return hasRoom ? frame : null;
}

/** The texts that stand in pieces, or a few letters to a line, because their column is too narrow. */
function crowded(part) {
  const walker = document.createTreeWalker(part, NodeFilter.SHOW_TEXT);
  const found = [];
  while (walker.nextNode()) {
    const text = walker.currentNode;
    const words = text.data.trim();
    if (words.length < 2 || !hasText(words) || text.parentElement.closest("pre")) continue;
    const lines = linesOf(text);
    if (lines < 2) continue;
    const pieces = words.match(/[\u2e80-\uffff]|[^\s\u2e80-\uffff]+/g) ?? [];
    const most = pieces.reduce((sum, piece) => sum + Math.ceil(piece.length / 20) + (piece.match(/[a-z]-(?=[a-z])/gi)?.length ?? 0), 0);
    if ((lines > most || (lines > 2 && words.length / lines < 4)) && !(SIGN.test(words) && isUpright(text))) found.push(text);
  }
  return found;
}

/** Whether it holds figures or the like in columns, rather than the parts of a page. */
const isGrid = (table) => !table.querySelector("table") && table.rows?.length > 1 && [...table.rows].some((row) => row.cells.length > 3);

function isTooWide(part, room) {
  const over = part.scrollWidth * zoomOf(part) - room;
  return over > 1 && (over > 6 || part !== mail || isSeenBeyond(room));
}

/** Where a text is seen on the page. One that its mail cuts short ends where its box does. */
function placeOf(text, range = document.createRange()) {
  range.selectNodeContents(text);
  const place = seen(text.parentElement, range);
  const box = holderOf(text.parentElement);
  if (isCutShort(box)) place.width = Math.min(place.width, Math.max(0, seen(box).right - place.x));
  return place;
}

/** Whether words or pictures go over the edge of the page. The line around a picture may, or a space after it. */
function isSeenBeyond(room) {
  const range = document.createRange();
  const end = mail.getBoundingClientRect().left + room + 1;
  if ([...mail.querySelectorAll("img")].some((image) => image.offsetWidth > 8 && seen(image).right > end + 1)) return true;
  return seenTexts(mail).some((text) => placeOf(text, range).right > end);
}

/** The tables that scroll in their frames. */
const framesOver = () =>
  [...mail.querySelectorAll(".waft-table > table")].filter((table) => table.offsetWidth * zoomOf(table) > table.parentElement.clientWidth + 1);
const leavesFrame = (table) => framesOver().includes(table);

/** Tables that are too wide, or whose columns are crowded, are drawn smaller. When that is not
    enough for a table of figures, it gets the width it needs and scrolls sideways. */
function easeTables(labels, close) {
  const counts = new Map(framesOver().map((table) => [table, 0]));
  labels.forEach((label) => label.isConnected || labels.delete(label));
  for (const text of [...crowded(mail), ...[...labels].filter(isTorn)]) {
    const table = boxOfLabel(text).closest("table");
    if (table) counts.set(table, (counts.get(table) ?? 0) + 1);
  }
  tablesWithin(mail).forEach((table) => ((!close.has(table) && isTight(table)) || needsMore(table)) && counts.set(table, (counts.get(table) ?? 0) + 1));
  // From the inside out: a table around one that was eased is left alone.
  const depth = (element) => (element ? 1 + depth(element.parentElement?.closest("table")) : 0);
  const tables = [...counts.keys()].filter((table) => !isKept(table) && !cutsShort(table)).sort((one, other) => depth(other) - depth(one));
  const eased = [];
  for (const table of tables) {
    if (eased.some((inner) => table.contains(inner))) continue;
    const isEased = isGrid(table) ? easeGrid(table, Math.max(1, counts.get(table) / 4), labels, close) : easeLayout(table, labels, close);
    if (isEased) eased.push(table);
  }
}

/** Whether a table reaches far beyond the edge of the page. The whole mail would get small for it, where it
    gets a little smaller for one that does not reach as far, and all of it stays as it was designed. */
function isBeyond(table) {
  const { left, right } = seen(mail);
  return seen(table).right - left > (right - left) * 1.25;
}

/** Whether it does so for what is in it, however narrow it may get, and not for a wide one around it. */
function needsMore(table) {
  if (!isBeyond(table)) return false;
  const style = table.getAttribute("style");
  set(table, { width: "0", "min-width": "0" });
  const isWider = isBeyond(table);
  restyle(table, style);
  return isWider;
}

/** A part of the page's layout: somewhat smaller, if that is all it needs to have its labels on one line,
    apart from each other, and no word gets hard to read. If not, it is as good as it can be. */
function easeLayout(table, labels, close) {
  const all = [...labels].filter((label) => table.contains(label));
  const torn = all.filter(isTorn);
  // For a few words, no longer text gets hard to read either.
  const wanting = [...new Set([...crowded(table), ...squeezedIn(table), ...torn])].reduce((sum, text) => sum + letters(text), 0);
  const isForFew = !isBeyond(table) && wanting < letters(table) / 10;
  const smallest = Math.min(...torn.map(sizeSeen), isForFew ? usualSize(seenTexts(table), sizeSeen) : Infinity);
  const squeezed = () => squeezedIn(table).length;
  const flaws = () =>
    (crowded(table).length + squeezed()) * 4 + all.filter(isTorn).length + (!close.has(table) && isTight(table) ? 2 : 0) + (isBeyond(table) ? 4 : 0);
  // Below a picture, some words may as well stand on two lines. All would be small for them.
  const isGoodEnough = () => !isBeyond(table) && !crowded(table).length && !squeezed() && !all.some(isDivided) && (close.has(table) || !isTight(table));
  const undo = keepState(table);
  const widest = mail.scrollWidth;
  const draw = (zoom) => {
    if (zoom === 1) return (narrowButtons(torn), partCells(table));
    adjust(table, { zoom: String(zoom), width: "100%", "max-width": "none" });
    measureAnew([table]);
  };
  let best = { count: flaws(), zoom: 0 };
  for (const zoom of [1, 0.92, 0.85, 0.78, 0.7, 0.62]) {
    if (zoom < 0.85 && (zoom * smallest < LEGIBLE - 0.5 || isGoodEnough())) break;
    draw(zoom);
    if (leavesFrame(table) || mail.scrollWidth > widest + 1) continue;
    const count = flaws();
    if (!count) return true;
    if (count < best.count) best = { count, zoom };
  }
  if (leavesFrame(table)) return (shrink(table, table.parentElement.clientWidth), true);
  undo();
  if (all.length && drawnWhole(table, all, close)) return true;
  if (best.zoom) draw(1);
  if (best.zoom && best.zoom < 1) draw(best.zoom);
  return best.zoom > 0;
}

/** In columns of a set width, larger words would reach into the next one. All short ones of their row only
    grow as far as there is room. */
function holdInCells() {
  const rows = new Map();
  each("td, th", (cell) => {
    const row = cell.parentElement;
    if (
      !(row.cells?.length > 1) ||
      cell.scrollWidth <= cell.clientWidth + 1 ||
      !letters(cell) ||
      isKept(cell) ||
      getComputedStyle(cell).overflowX !== "visible"
    )
      return;
    rows.set(row, Math.min(rows.get(row) ?? 1, cell.clientWidth / cell.scrollWidth));
  });
  const changes = new Map();
  rows.forEach((share, row) => {
    for (const cell of row.cells) {
      if (letters(cell) > 24 && cell.scrollWidth <= cell.clientWidth + 1) continue;
      seenTexts(cell).forEach(({ parentElement }) => changes.set(parentElement, typeAt(typeOf(parentElement), Math.max(share, 1 / textScale))));
    }
  });
  changes.forEach((styles, element) => adjust(element, styles));
}

/** Where the words of two columns touch, their cells get a margin. */
function partCells(table) {
  if (!isTight(table)) return;
  [...table.rows]
    .flatMap((row) => [...row.cells])
    .forEach((cell) => {
      const { paddingLeft, paddingRight } = getComputedStyle(cell);
      if (letters(cell))
        adjust(cell, { "padding-left": `${Math.max(4, parseFloat(paddingLeft))}px`, "padding-right": `${Math.max(4, parseFloat(paddingRight))}px` });
    });
}

/** How far the words of a column are from a picture in the one before it, and in the one after it. */
function gapsBeside() {
  const range = document.createRange();
  const gaps = new Map();
  const isBeside = (one, other) => one.top < other.bottom && one.bottom > other.top;
  each("tr", (row) => {
    const cells = [...row.cells].filter((cell) => letters(cell) || cell.querySelector("img"));
    for (let n = 1; n < cells.length; n += 1) {
      const isFirst = letters(cells[n - 1]) > 0;
      if (isFirst === letters(cells[n]) > 0) continue;
      const [words, pictures] = isFirst ? [cells[n - 1], cells[n]] : [cells[n], cells[n - 1]];
      const images = [...pictures.querySelectorAll("img")].filter((image) => image.offsetWidth > 24).map((image) => seen(image));
      const texts = seenTexts(words)
        .map((text) => placeOf(text, range))
        .filter((text) => images.some((image) => isBeside(text, image)));
      if (!texts.length) continue;
      const [before, after] = isFirst ? [texts, images] : [images, texts];
      const gap = Math.min(...after.map(({ left }) => left)) - Math.max(...before.map(({ right }) => right));
      gaps.set(words, { ...gaps.get(words), [isFirst ? "padding-right" : "padding-left"]: gap });
    }
  });
  return gaps;
}

/** Where such words would touch the picture now, and did not before, they keep some room beside it. */
function partPictures(gaps) {
  if (![...gaps.values()].some((sides) => Object.values(sides).some((gap) => gap >= 8))) return;
  const changes = [];
  gapsBeside().forEach((sides, cell) => {
    for (const [side, gap] of Object.entries(sides)) {
      if (gap < 4 && gaps.get(cell)?.[side] >= 8 && !isKept(cell))
        changes.push([cell, { [side]: `${parseFloat(getComputedStyle(cell).getPropertyValue(side)) + (10 - gap) / scaleOf(cell)}px` }]);
    }
  });
  changes.forEach(([cell, styles]) => adjust(cell, styles));
}

/** How large a text is drawn. */
const sizeSeen = (label) => parseFloat(getComputedStyle(boxOfLabel(label)).fontSize) * scaleOf(boxOfLabel(label));

/** Has each label of a table on one line, and draws the table as small as that needs. For those that may as
    well go on in the next line, that is only a little smaller. */
function drawnWhole(table, labels, close) {
  // Where the table reaches beyond the page, so does the box it is in.
  const room = Math.min(
    table.parentElement.clientWidth - edgesInside(table.parentElement),
    (seen(mail).right - seen(table).left) / scaleOf(table.parentElement),
  );
  const smallest = Math.min(...labels.map(sizeSeen));
  // In pieces, or as one word with the next, they would be harder to read than in small letters.
  const least = labels.some(isDivided) || (!close.has(table) && isTight(table)) ? 8 : smallest * NEARLY;
  const undo = keepState(table);
  narrowButtons(labels);
  partCells(table);
  adjust(table, { width: "auto", "max-width": "none" });
  labels.flatMap(partsOf).forEach((part) => adjust(part, { "white-space": "nowrap" }));
  let zoom = room / table.offsetWidth;
  if (zoom >= 1) return true;
  // Small letters stand further apart than large ones, so that once may not be enough.
  for (let n = 0; n < 3 && zoom * smallest >= least; n += 1) {
    adjust(table, { zoom: String(zoom), width: "100%" });
    measureAnew([table]);
    const share = room / (table.offsetWidth * zoom);
    if (share > 0.998 && !labels.some(isTorn) && !squeezedIn(table).length) return true;
    zoom *= Math.min(1, share) - 0.002;
  }
  undo();
  return false;
}

/** The margins inside of a box. */
function edgesInside(box) {
  const { paddingLeft, paddingRight } = getComputedStyle(box);
  return parseFloat(paddingLeft) + parseFloat(paddingRight);
}

/** What stands beside each other in a row of buttons has the same, narrower margins. */
function narrowButtons(labels) {
  const boxes = new Set(labels.flatMap((label) => [...(boxOfLabel(label).closest("tr")?.querySelectorAll("a, button, td, span, div") ?? [])]));
  const wide = [...boxes].filter((box) => {
    const { display, paddingLeft, paddingRight } = getComputedStyle(box);
    return display !== "inline" && parseFloat(paddingLeft) > 10 && parseFloat(paddingRight) > 10 && letters(box) <= 24;
  });
  wide.forEach((box) => adjust(box, { "padding-left": "10px", "padding-right": "10px" }));
}

/** In a table, words as small as this are still read with ease. */
const READABLE = 9.5;

/** Tries the sizes at which a table fits until no more than `enough` of its texts are crowded: first those
    where its short words and amounts are on one line, as they were designed, unless a longer text has to
    pay for that. A wide one that stays crowded gets the room its words need, and scrolls. */
function easeGrid(table, enough, labels, close) {
  const widest = mail.scrollWidth;
  const crowd = (styles) => {
    adjust(table, { ...styles, zoom: String(styles.zoom), "max-width": "none" });
    measureAnew([table]);
    return crowded(table).length;
  };
  narrowCells(table);
  // What was divided at a bracket goes on in the next line well enough.
  const short = [...labels].filter((label) => table.contains(label) && columnsIn(label.textContent.trim()) <= 14 && !boxOfLabel(label).querySelector("wbr"));
  const written = new Map(short.flatMap(partsOf).map((part) => [part, part.getAttribute("style")]));
  const areTorn = short.some(isTorn);
  const least = Math.min(...short.map(sizeSeen));
  const wholes = areTorn ? [1, 0.92, 0.85, 0.8, 0.74, 0.68, 0.62].map((zoom) => [zoom, true]) : [];
  const isClear = ([zoom]) => zoom === 1 || zoom * least >= READABLE;
  // A large picture shows that the table is the page itself. Nobody would look for more of that beside it.
  const isPage = [...table.querySelectorAll("img")].some((image) => image.offsetWidth > table.offsetWidth * 0.5);
  const others = [...wholes.filter((size) => !isClear(size)), [0.72], [0.62], ...(isPage ? [[SMALLEST]] : [])].sort(([one], [other]) => other - one);
  const fitting = { count: Infinity };
  for (const [zoom, isWhole] of [...wholes.filter(isClear), [1], [0.85], ...others]) {
    written.forEach((style, part) => (isWhole ? adjust(part, { "white-space": "nowrap" }) : restyle(part, style)));
    const count = crowd({ zoom, width: "100%" });
    if (leavesFrame(table) || (isWhole && (mail.scrollWidth > widest + 1 || squeezedIn(table).length))) continue;
    if (count <= enough && (zoom === 0.62 || close.has(table) || !isTight(table))) return true;
    if (count < fitting.count) Object.assign(fitting, { count, zoom, isWhole });
  }
  const isWide = table.offsetWidth * zoomOf(table) > mail.clientWidth * 0.6;
  const frame = isWide && (isPage ? fitting.count === Infinity : fitting.count > enough * 2) && opened(table);
  if (frame) {
    const room = frame.clientWidth;
    const undo = keepState(table);
    takeBack(table);
    enlargeAnew(table);
    const widths = (isPage ? [1.5] : [1.5, 2, 2.6, 3.4, 4.5]).map((share) => share * room);
    if (wanted(table) > room) widths.unshift(wanted(table));
    const widen = (width) => crowd({ zoom: 0.8, width: `${Math.round(width)}px` });
    let best = { count: Infinity };
    for (const width of widths) {
      const count = widen(width);
      if (count <= enough) return true;
      if (count < best.count) best = { count, width };
    }
    // Wider than that, it would only move further.
    if (fitting.count === Infinity) return (widen(best.width), true);
    undo();
  }
  if (fitting.isWhole) written.forEach((_, part) => adjust(part, { "white-space": "nowrap" }));
  crowd({ zoom: fitting.zoom ?? 0.62, width: "100%" });
  return true;
}

/** A table that is only a little wider than its frame is drawn smaller by as much. Else its last column
    would be cut off, and nobody would think of moving it. */
function settleTables() {
  // Columns of a set width have to grow with larger text, or they would cut off more of it.
  const fixed = textScale > 1 ? framesOver().filter((table) => getComputedStyle(table).tableLayout === "fixed") : [];
  fixed.forEach((table) => adjust(table, { width: `${table.offsetWidth * textScale}px`, "max-width": "none" }));
  for (const table of framesOver()) {
    const over = () => (table.offsetWidth * zoomOf(table)) / table.parentElement.clientWidth;
    for (let n = 0; n < 3 && leavesFrame(table) && over() < 1.12 && !isKept(table); n += 1) {
      adjust(table, { zoom: String(Math.max(SMALLEST, zoomOf(table) / over() - 0.004)), width: "100%", "max-width": "none" });
      measureAnew([table]);
    }
  }
}

/** Whether words of two columns stand so close that they read as one. */
function isTight(table) {
  const range = document.createRange();
  const reach = (cell) => {
    const walker = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT);
    let [left, right] = [Infinity, -Infinity];
    while (walker.nextNode()) {
      if (!hasText(walker.currentNode.data)) continue;
      const place = placeOf(walker.currentNode, range);
      if (place.width) [left, right] = [Math.min(left, place.left), Math.max(right, place.right)];
    }
    return { left, right };
  };
  return [...table.rows].slice(0, 12).some((row) => {
    const cells = [...row.cells].filter((cell) => letters(cell)).map(reach);
    return cells.some(({ left }, n) => n > 0 && left - cells[n - 1].right < 5 && left > cells[n - 1].left);
  });
}

/** The tables with words beside each other, and no others in them. */
const tablesWithin = (part) =>
  [...part.querySelectorAll("table")].filter((table) => !table.querySelector("table") && !isKept(table) && [...table.rows].some((row) => row.cells.length > 1));

function narrowCells(table) {
  if (table.style.tableLayout === "fixed") adjust(table, { "table-layout": "auto" });
  const cells = [...table.rows].flatMap((row) => [...row.cells]);
  const paddings = cells.map((cell) => parseFloat(getComputedStyle(cell).paddingLeft));
  cells.forEach((cell, n) => paddings[n] > 5 && adjust(cell, { "padding-left": "4px", "padding-right": "4px" }));
}

/** The parts of pictures that have a link of their own, with their places as they were written. */
const places = new Map();

/** These places are those on the picture as it was designed. On one that is drawn smaller, a tap would
    open what belongs to another part. */
function placeLinks() {
  each("img[usemap]", (image) => {
    const map = [...mail.querySelectorAll("map")].find(({ name, id }) => [name, id].includes(image.useMap.replace(/^#/, "")));
    const [width, height] = ["width", "height"].map(
      (side) => image[side] / (points(image.getAttribute(side)) || image[side === "width" ? "naturalWidth" : "naturalHeight"]),
    );
    if (!map || !(width > 0 && height > 0)) return;
    for (const area of map.areas) {
      if (!places.has(area)) places.set(area, area.coords);
      let n = 0;
      area.coords = places.get(area).replace(/[\d.]+/g, (place) => Math.round(place * (n++ % 2 ? height : width)));
    }
  });
}

/** What was painted to touch may end a hair before the next begins, once a page is drawn smaller or its boxes
    got other heights, and what is behind it shines through as a thin line. There, the two reach over each other. */
function closeSeams() {
  const hair = 1 / devicePixelRatio;
  const boxes = painted
    .filter(({ isBox }) => isBox)
    .map(({ element }) => onPage(element))
    .filter((element) => element !== mail && mail.contains(element));
  const isCell = (element) => /^table-/.test(getComputedStyle(element).display);
  const moved = new Map();
  // As much as a pixel of the mail is a line of its own. Older web views draw the rows of a smaller page in
  // whole pixels of the screen, and what follows one that moved may stay where it is.
  const reach = (element) => {
    const scale = scaleOf(element);
    return Math.min(hair * (scale < 1 ? 1.05 : 0.5), scale * 0.9) + (moved.get(element) ?? 0);
  };
  for (let n = 0; n < 12; n += 1) {
    const grounds = boxes.map((element) => ({ element, place: seen(element) })).filter(({ place }) => place.width > 40 && place.height > 4);
    grounds.sort((one, other) => one.place.top - other.place.top);
    const changes = new Map();
    // Those that end no higher than the next one begins, but for a line.
    let near = [];
    for (const ground of grounds) {
      const { element, place } = ground;
      ground.end = place.bottom + reach(element);
      near = near.filter(({ end }) => end > place.top);
      const above = near.find(({ place: other }) => other.bottom < place.top && other.right > place.left && other.left < place.right);
      near.push(ground);
      if (!above) continue;
      const [part, side] = isCell(element) ? [above.element, "margin-bottom"] : [element, "margin-top"];
      // What is in one that moves does so with it.
      let mover = part;
      while (mover && !changes.has(mover)) mover = mover.parentElement;
      if (!mover && !isCell(part)) changes.set(part, { side, gap: place.top - above.place.bottom + hair / 4 });
    }
    if (!changes.size) return;
    changes.forEach(({ side, gap }, part) => {
      if (side === "margin-top") moved.set(part, (moved.get(part) ?? 0) + gap);
      adjust(part, { [side]: `${parseFloat(getComputedStyle(part).getPropertyValue(side)) - gap / scaleOf(part)}px` });
    });
  }
}

/** Photos drawn narrower or wider than the mail has them keep their shape, also where it says only how
    wide they are on a phone. A line or a space may well be drawn from a single point. */
function keepProportions() {
  const changes = [];
  each("img", (image) => {
    const { width, naturalWidth, naturalHeight } = image;
    const height = asked(image, "height");
    // One that is cut to its box, or stands in it as a whole, has its shape in any.
    if (height < THIN || !width || Math.abs(image.height - height) > 2 || getComputedStyle(image).objectFit !== "fill") return;
    const isPhoto = Math.min(naturalWidth, naturalHeight) > 40;
    const natural = isPhoto ? (naturalWidth * height) / naturalHeight : 0;
    // One that may be as wide as its height makes it is not as wide as its element says.
    const isFree = String(image.computedStyleMap().get("width")) === "auto";
    const made = isFree ? natural : asked(image, "width") || points(image.getAttribute("width")) || natural;
    const isWider = isPhoto && !isFree && width > made + 1 && Math.abs(natural / made - 1) < 0.15;
    if (made && (width < made - 1 || isWider)) changes.push([image, { height: "auto", "min-height": "0", "aspect-ratio": `${made} / ${height}` }]);
  });
  changes.forEach(([image, styles]) => adjust(image, styles));
}
