// Lays a mail body out for the phone. Runs in a world of its own inside the mail's web view: the
// mail itself has no scripts, and nothing in it can reach these.
//
// The app says what it wants in <html data-setup> (MailPage.swift) and hears back through `send`:
// how tall the page is, and which link was tapped. The files mail-*.js are the parts of one
// script and share its names; `start` runs when all of them are there.

const root = document.documentElement;
const mail = document.getElementById("mail");
const setup = JSON.parse(root.dataset.setup);

/** What the app calls. */
const app = (globalThis.waft = {});
const send = (message) => webkit.messageHandlers.waft.postMessage({ ...message, page: setup.id });

const QUOTE = ".waftmail-quote-block";
const each = (selector, run) => mail.querySelectorAll(selector).forEach(run);
const set = (element, styles) => {
  for (const name in styles) element.style.setProperty(name, styles[name], "important");
};
// Much mail begins with a row of marks nobody sees, for the preview in a list of mail.
const hasText = (text) => /[^\s\u00ad\u034f\u200b-\u200f\u2060\ufeff]/.test(text);
/** Chinese signs are twice as wide as letters. */
const WIDE = /[\u2e80-\uffff]/g;
const columnsIn = (words) => words.replace(WIDE, "xx").length;
const letters = (element) => element.textContent.replace(/[\s\u00ad\u034f\u200b-\u200f\u2060\ufeff]+/g, "").length;

/** Whether the page is in view yet; until then nothing on it moves. */
let isShown = false;
const isStill = matchMedia("(prefers-reduced-motion: reduce)").matches;
const appear = (element, duration) => isShown && !isStill && element.animate([{ opacity: 0.1 }, { opacity: 1 }], duration);

// ---- What kind of mail it is

/** A designed mail stands on a sheet of its own; a letter is text on the reader's background. */
let isSheet = false;

/** Whether a box was drawn on purpose; the plain white one many programs put around text was not. */
function isPainted(box) {
  const style = getComputedStyle(box);
  if (style.backgroundImage !== "none" || style.boxShadow !== "none") return true;
  const color = parse(style.backgroundColor);
  if (color.a < 0.05) return false;
  if (parseFloat(style.borderTopLeftRadius) > 3) return true;
  return brightness(color) < 250 || parseFloat(style.paddingLeft) >= 8 || style.borderTopStyle !== "none";
}

/** The texts of a part that a reader sees, without those that are only for the preview in a list of mail. */
function seenTexts(part) {
  const known = new Map();
  const isHidden = (element) => {
    if (element === root) return false;
    if (!known.has(element)) {
      const { display, visibility, opacity, overflowY } = getComputedStyle(element);
      const isClosed = overflowY !== "visible" && display !== "inline" && element.offsetHeight < 3;
      known.set(element, display === "none" || visibility === "hidden" || opacity === "0" || isClosed || isHidden(element.parentElement));
    }
    return known.get(element);
  };
  const walker = document.createTreeWalker(part, NodeFilter.SHOW_TEXT);
  const texts = [];
  while (walker.nextNode()) {
    const element = walker.currentNode.parentElement;
    if (hasText(walker.currentNode.data) && !isHidden(element) && parseFloat(getComputedStyle(element).fontSize) >= 3) texts.push(walker.currentNode);
  }
  return texts;
}

/** Whether most of the mail stands in tables or on painted boxes: a page, rather than a letter. So is one
    whose page has a colour, which its words were chosen for, and one that says how it looks on a phone. */
function isDesigned() {
  if (hasNight || (origin.ground && brightness(origin.ground) < 240)) return true;
  const boxes = [];
  for (const box of mail.querySelectorAll("table, div, section, article, center")) {
    if (box.offsetWidth < root.clientWidth * 0.6 || boxes.some((other) => other.contains(box))) continue;
    if (box.tagName === "TABLE" || isPainted(box)) boxes.push(box);
  }
  const phones = rulesForPhones().join(", ");
  let [whole, boxed, known] = [0, 0, 0];
  for (const text of seenTexts(mail)) {
    if (!opensQuotes && text.parentElement.closest(QUOTE)) continue;
    whole += letters(text);
    if (boxes.some((box) => box.contains(text))) boxed += letters(text);
    if (phones && text.parentElement.closest(phones)) known += letters(text);
  }
  return whole > 0 ? Math.max(boxed, known) > whole / 2 : boxes.length > 0;
}

// ---- Clean edges

const isBlank = (node) => {
  if (node.nodeType === Node.TEXT_NODE) return !hasText(node.data);
  if (node.nodeType !== Node.ELEMENT_NODE || node.tagName === "BR") return true;
  if (/^(IMG|HR|TABLE)$/.test(node.tagName) || node.matches(QUOTE)) return false;
  return !hasText(node.textContent) && !node.querySelector("img, hr, table") && !/background|border|height/i.test(node.outerHTML);
};

/** Empty lines at the end of a letter, or before its quote, only push away what follows. */
function trimEnd(element) {
  while (element.lastChild && isBlank(element.lastChild)) element.lastChild.remove();
  const last = element.lastChild;
  if (last?.nodeType !== Node.ELEMENT_NODE) return;
  if (last.matches(QUOTE)) {
    while (last.previousSibling && isBlank(last.previousSibling)) last.previousSibling.remove();
  } else if (/^(DIV|P|SPAN|FONT|SECTION|ARTICLE)$/.test(last.tagName)) {
    trimEnd(last);
  }
}

function trimMargins() {
  const edges = [
    ["margin-top", "firstElementChild", "previousSibling"],
    ["margin-bottom", "lastElementChild", "nextSibling"],
  ];
  for (const [margin, child, sibling] of edges) {
    for (let edge = mail[child]; edge && /^(DIV|P|UL|OL|H[1-6]|SECTION|ARTICLE|BLOCKQUOTE)$/.test(edge.tagName); edge = edge[child]) {
      if (edge.matches(QUOTE) || (edge[sibling] && !isBlank(edge[sibling]))) break;
      set(edge, { [margin]: "0" });
    }
  }
}

/** The paragraphs whose lines were ended one by one, each with its lines and the `<br>` after them. */
function brokenParagraphs() {
  const found = [];
  const blocks = new Map();
  const blockOf = (element) => {
    if (!blocks.has(element))
      blocks.set(element, element !== mail && /^(inline|contents)$/.test(getComputedStyle(element).display) ? blockOf(element.parentElement) : element);
    return blocks.get(element);
  };
  let [lines, words, block] = [[], "", null];
  const endLine = (end) => {
    lines.push({ words: words.replace(/\s+/g, " ").trim(), end });
    words = "";
  };
  const endParagraph = () => {
    endLine(null);
    if (lines.length > 1) found.push(lines);
    lines = [];
  };
  const walker = document.createTreeWalker(mail, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const node = walker.currentNode;
    if (node.tagName === "IMG" || !isInline(node)) endParagraph();
    else if (node.tagName === "BR") hasText(words) && blockOf(node.parentElement) === block ? endLine(node) : endParagraph();
    else if (node.nodeType === Node.TEXT_NODE && hasText(node.data)) {
      const now = blockOf(node.parentElement);
      if (now !== block) endParagraph();
      block = now;
      words += node.data;
    }
  }
  endParagraph();
  return found;
}

/** Some programs end their lines at the width of a desk. A phone would break each once more, so there
    the text runs on. The end is one of those if what follows would not have fitted, and is no address
    or point of a list. */
function joinLines() {
  if (!mail.querySelector("br")) return;
  for (const lines of brokenParagraphs()) {
    const width = Math.max(...lines.map(({ words }) => columnsIn(words)));
    if (width < 45 || width > 110) continue;
    const ends = lines.slice(0, -1).flatMap(({ words, end }, n) => {
      const [next] = /^[\u2e80-\uffff]|^\S*/.exec(lines[n + 1].words);
      const isWide = next.search(WIDE) === 0;
      if (columnsIn(words) < 40 || columnsIn(words) + columnsIn(next) + (isWide ? 0 : 1) <= width * 0.95 || /[=_*~#.-]{5}$/.test(words)) return [];
      if (isWide) return [{ end, isWide, goesOn: !/[。！？：；…!?:;]$/.test(words) }];
      return /^\p{L}(?!\S*(@|\/|\.\w))/u.test(next) && next !== "o" ? [{ end, goesOn: /^\p{Ll}/u.test(next) }] : [];
    });
    // One that goes on in small letters is text, and so are the others with it. Chinese has none:
    // there, more than one line has to be full.
    const isText = ends.filter(({ goesOn }) => goesOn).length >= ends.length / 2;
    for (const { end, isWide, goesOn } of ends) {
      if (isWide ? isText && ends.length > 1 : isText || goesOn) end.replaceWith(isWide ? "" : " ");
    }
  }
}

/** What the mail says about single elements, under the same rules as its sheets. */
function settle() {
  set(root, { "color-scheme": "only light" });
  const names = ["vh", "vb", "vm", "cq", "fixed", "sticky", "size-adjust", "user-select", "content", "transition"];
  each(names.map((name) => `[style*="${name}"]`).join(", "), ({ style }) => settleStyle(style));
  if (mentions("absolute")) holdPage();
}

/** A box with a place of its own on the page takes up none of it. Were all of the mail in one, its page would
    end before it began. */
function holdPage() {
  const whole = letters(mail);
  each("div, section, main, article, center, table", (box) => {
    const { position, marginLeft } = getComputedStyle(box);
    if (position !== "absolute" || box.offsetParent !== mail || letters(box) <= whole / 2) return;
    set(box, { position: "static", ...(parseFloat(marginLeft) < 0 ? { "margin-left": "auto", "margin-right": "auto" } : {}) });
  });
}

/** Where a mail keeps all its spaces, those that only set in the lines of its source would be as wide as words. */
function dropIndents() {
  if (!mentions("pre-wrap") && !mentions("break-spaces")) return;
  const walker = document.createTreeWalker(mail, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const { data, parentElement } = walker.currentNode;
    if (data.length > 8 && !hasText(data) && /^(pre-wrap|break-spaces)$/.test(getComputedStyle(parentElement).whiteSpace) && !parentElement.closest("pre"))
      walker.currentNode.data = " ";
  }
}

/** Addresses written out in the text work as links. */
function linkAddresses() {
  const address = /\b(?:https?:\/\/|www\.)[^\s<>"'“”‘’\u2e80-\uffef]+|\b[\w.+-]+@[\w-]+(?:\.[\w-]+)+/gi;
  const trimmed = (words) => {
    const less = words.replace(/[.,;:!?*\]}]+$/, "").replace(/^([^(]*)\)$/, "$1");
    return less === words ? words : trimmed(less);
  };
  const walker = document.createTreeWalker(mail, NodeFilter.SHOW_TEXT);
  const found = [];
  while (walker.nextNode()) {
    const text = walker.currentNode;
    if (/:\/\/|@|www\./i.test(text.data) && !text.parentElement.closest("a")) found.push(text);
  }
  const links = [];
  for (const text of found) {
    const pieces = [];
    let end = 0;
    for (const match of text.data.matchAll(address)) {
      const words = trimmed(match[0]);
      const link = document.createElement("a");
      link.setAttribute("href", /^http/i.test(words) ? words : /^www\./i.test(words) ? `https://${words}` : `mailto:${words}`);
      link.textContent = words;
      pieces.push(text.data.slice(end, match.index), link);
      links.push(link);
      end = match.index + words.length;
    }
    if (pieces.length) text.replaceWith(...pieces, text.data.slice(end));
  }
  links.filter(isLost).forEach((link) => set(link, { color: "inherit" }));
}

/** Whether a link is harder to see than the words around it. A mail may have its links white, for a dark part
    of its page, and an address that is only written somewhere else is none of them. */
function isLost(link) {
  const { color } = getComputedStyle(link);
  // On a dark page, ours get another colour yet.
  if (hasNight && css(parse(color)) === css(parse(getComputedStyle(root).getPropertyValue("--waft-link").trim()))) return false;
  let ground = (isSheet && origin.ground) || WHITE;
  for (let box = link; box !== document.body; box = box.parentElement) {
    const { backgroundColor, backgroundImage } = getComputedStyle(box);
    if (backgroundImage !== "none") return false;
    if (parse(backgroundColor).a < 0.95) continue;
    ground = parse(backgroundColor);
    break;
  }
  const own = legibility(parse(color), ground);
  return own < 3 && legibility(parse(getComputedStyle(link.parentElement).color), ground) > own;
}

// ---- Pictures

// The page loads nothing itself. Pictures come from the app: those attached to the mail at
// once, those on the network when the reader wants them. Until then a grey box stands in.
const ATTACHED = "waft-picture://attached/?";
const REMOTE = "waft-picture://remote/?";
const isRemote = (source) => /^\s*(https?:)?\/\//i.test(source);
/** Those that are not asked for yet. */
const waiting = [];

/** Where the app answers for a picture; `undefined` for what cannot be one. */
function pictureAddress(source) {
  if (/^\s*data:image\//i.test(source)) return source;
  if (/^\s*cid:/i.test(source)) return ATTACHED + encodeURIComponent(source.trim().slice(4));
  if (isRemote(source)) return REMOTE + encodeURIComponent(source.trim().replace(/^\/\//, "https://"));
}

/** Nothing plays here. Where a film would be stands the picture that the mail has for those who cannot see
    it, or the one it begins with. */
function stopFilms() {
  each("video, audio", (film) => {
    const [link, poster] = [film.querySelector("a[href]"), film.getAttribute("poster")];
    if (film.querySelector("img") || !poster) return film.replaceWith(...(link || film.querySelector("img") ? film.childNodes : []));
    const picture = document.createElement("img");
    for (const name of ["class", "id", "style", "width", "height"]) if (film.hasAttribute(name)) picture.setAttribute(name, film.getAttribute(name));
    picture.setAttribute("src", poster);
    film.replaceWith(link ?? picture);
    link?.replaceChildren(picture);
  });
}

function standIn(image) {
  let [width, height] = ["width", "height"].map((side) => points(image.style[side]) || points(image.getAttribute(side)));
  if (!width && !height) [width, height] = [160, 72];
  if (!height) height = Math.max(24, Math.round(width * 0.45));
  if (!width) width = Math.round(height * 2.2);
  const [fill, ink] = root.classList.contains("dark") ? ["#25272c", "#777b86"] : ["#eef1f5", "#98a0b0"];
  const box =
    `<rect width="100%" height="100%" rx="10" fill="${fill}"/><text x="50%" y="50%" dy=".35em" text-anchor="middle" ` +
    `font-family="-apple-system" font-size="13" fill="${ink}">${setup.pictureLabel}</text>`;
  const drawing = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}">${Math.min(width, height) < 48 ? "" : box}</svg>`;
  return "data:image/svg+xml;charset=utf-8," + encodeURIComponent(drawing);
}

function load(image, address) {
  const box = image.src;
  const finish = ({ type }) => {
    image.removeEventListener("load", finish);
    image.removeEventListener("error", finish);
    if (type === "error") {
      image.src = box;
    } else {
      if (isDark) study(address, image);
      appear(image, 280);
    }
  };
  image.addEventListener("load", finish);
  image.addEventListener("error", finish);
  // Or nobody could look at it.
  if (isDark) image.crossOrigin = "anonymous";
  image.src = address;
}

/** The pictures of a mail that has others in place of them on some screens, with their own address and the
    one they have now. */
const exchanges = new Map();

function placePictures() {
  const mayExchange = mentions(EXCHANGED);
  each("source", (source) => source.remove());
  each("img", (image) => {
    const own = image.getAttribute("src") || (image.getAttribute("srcset") ?? "").trim().split(/\s/)[0];
    const source = exchanged(image) || own;
    if (mayExchange) exchanges.set(image, { own, now: source });
    image.removeAttribute("srcset");
    image.removeAttribute("sizes");
    // Where there never was a picture, none is missing.
    if (!source.trim()) return image.removeAttribute("src");
    const address = pictureAddress(source);
    if (address === source) {
      if (image.getAttribute("src") !== source) image.src = source;
      return isDark && study(address, image);
    }
    image.src = standIn(image);
    if (isRemote(source)) waiting.push({ image, address });
    else if (address) load(image, address);
  });
}

/** Until these pictures and those behind words are there, or for as long as it is worth waiting for them. */
const loaded = (images, patience) => {
  const each = images.filter((image) => !image.complete);
  const loads = each.map((image) => new Promise((done) => ["load", "error"].forEach((event) => image.addEventListener(event, done, { once: true }))));
  return Promise.race([Promise.all(loads).then(() => Promise.all(looking)), new Promise((done) => setTimeout(done, patience))]);
};
app.pictures = async () => {
  await loaded([...mail.querySelectorAll("img")], 8000);
  if (painting) paintNow();
  return true;
};

app.showPictures = () => {
  showsRemote = true;
  fitAnew();
};

/** Asks for the pictures that may load. One that nobody can see would only tell its sender that the mail was
    read; it may be seen later, on a page that was turned or when the quote it is in is open. */
function fetchPictures() {
  attempt(exchangePictures);
  if (!showsRemote) return;
  for (const { image, address } of waiting.splice(0)) {
    if (attempt(() => isToSee(onPage(image))) ?? true) [image, ...(copies.get(image) ?? [])].forEach((one) => load(one, address));
    else waiting.push({ image, address });
  }
}

/** Whether there is, or will be, more of a picture on the page than a point or two. */
function isToSee(image) {
  if (!image.getClientRects().length || getComputedStyle(image).visibility === "hidden") return false;
  // A box that is only as high as what is in it may be low for as long as that is not there.
  const isLow = (box) => box.offsetHeight < 3 && ["height", "max-height"].some((side) => !/^(auto|none)$/.test(box.computedStyleMap().get(side)));
  const isShut = (box) => {
    const { opacity, overflowY, display } = getComputedStyle(box);
    return opacity === "0" || (box !== image && overflowY !== "visible" && display !== "inline" && isLow(box));
  };
  for (let box = image; box !== mail; box = box.parentElement) if (isShut(box)) return false;
  const { offsetWidth: width, offsetHeight: height } = image;
  // As long as its box is not there, one that is as large as its picture has no size.
  return width * height >= 9 || (!image.complete && !(width && height));
}

/** A page that was turned may want another picture in the same place. */
function exchangePictures() {
  exchanges.forEach((addresses, image) => {
    const source = exchanged(onPage(image)) || addresses.own;
    if (source === addresses.now) return;
    addresses.now = source;
    const known = waiting.findIndex((one) => one.image === image);
    if (known >= 0) waiting.splice(known, 1);
    const address = pictureAddress(source);
    if (isRemote(source)) waiting.push({ image, address });
    else if (address) load(image, address);
  });
}

// ---- Quoted text

/** Whether quoted mail is open from the start. */
let opensQuotes = setup.opensQuotes;

/** What some programs write above a mail that is sent on. */
const SENT_ON = /(begin forwarded message|转发的邮件|轉寄的?郵件)\s*[:：]/gi;

/** Mail that was sent on without a word is nothing but a quote, and would look empty with that folded away. */
function openQuotes() {
  if (!mail.querySelector(QUOTE)) return;
  const words = seenTexts(mail).map(({ data }) => data).join(" ");
  opensQuotes ||= !hasText(words.replace(SENT_ON, "")) && ![...mail.querySelectorAll("img")].some((image) => !image.closest(QUOTE));
  if (opensQuotes) each(QUOTE, (quote) => quote.classList.add("waft-open"));
}

function foldQuotes() {
  each(QUOTE, (quote) => {
    if (opensQuotes || quote.parentElement.closest(QUOTE)) return quote.classList.add("waft-open");
    const more = document.createElement("button");
    more.className = "waft-more";
    more.textContent = "···";
    more.setAttribute("aria-label", setup.quoteLabel);
    more.setAttribute("aria-expanded", "false");
    more.addEventListener("click", () => openQuote(quote, !quote.classList.contains("waft-open")));
    quote.before(more);
  });
  // Drawn anew, the page keeps open what the reader opened.
  each(".waft-more", (more, n) => setup.openQuotes.includes(n) && showQuote(more.nextElementSibling, true));
}

function showQuote(quote, open) {
  quote.classList.toggle("waft-open", open);
  quote.previousElementSibling?.setAttribute("aria-expanded", String(open));
}

function openQuote(quote, open) {
  change(() => showQuote(quote, open));
  if (open) appear(quote, 220);
  const buttons = [...mail.querySelectorAll(".waft-more")];
  send({ openQuotes: buttons.flatMap((more, n) => (more.getAttribute("aria-expanded") === "true" ? [n] : [])) });
}

// ---- Putting it together

app.setTextSize = (percent) => change(() => (wish = percent / 100));
app.selection = () => String(getSelection()).trim();

const height = () => Math.ceil(document.body.getBoundingClientRect().height);

/** A designed mail stands on its sheet. A letter is on the reader's own page, in the type of that and with
    clean edges. */
function choosePage() {
  isSheet = isDesigned() || !takesOurType();
  root.classList.toggle("beside", setup.isBeside);
  root.classList.add(isSheet ? "sheet" : "letter");
  settlePage();
  if (isSheet) return;
  set(document.body, { padding: `0 ${setup.bleed}px` });
  trimEnd(mail);
  trimMargins();
  // One that stands beside another would go below it in a frame.
  each("table", (table) => table.parentElement.closest("table") || getComputedStyle(table).float !== "none" || framed(table));
}

/** Mail can be written in any way. Where a step meets what nobody thought of, the others still do theirs. */
function attempt(step) {
  try {
    return step();
  } catch (error) {
    console.error(error);
  }
}

function start() {
  const steps = [adoptSheets, settle, stopFilms, readPage, openQuotes, choosePage, dropIndents, joinLines, linkAddresses, colour, placePictures, foldQuotes];
  steps.forEach(attempt);
  // A quote that nothing opens would be lost.
  each(`${QUOTE}:not(.waft-open)`, (quote) => quote.previousElementSibling?.matches(".waft-more") || quote.classList.add("waft-open"));
  attempt(setup.showsRemote ? app.showPictures : fitAnew);

  // The first the reader sees of the page is what stays: small pictures from the app are waited for.
  const pictures = [...mail.querySelectorAll("img")].slice(0, 40);
  loaded(pictures, 160).then(() => {
    attempt(() => (painting ? paintNow() : pictures.length && fitAnew()));
    send({ ready: true, height: height(), isSheet, hasQuotes: !!mail.querySelector(QUOTE) });
    isShown = true;
    new ResizeObserver(() => send({ height: height() })).observe(document.body);
    new ResizeObserver(() => root.clientWidth !== width && fitAnew()).observe(root);
    // Pictures come one by one. A very large mail would be busy with nothing else than to be laid out for them.
    let [refit, pause] = [0, 60];
    const fitLater = () => {
      const began = performance.now();
      refit = 0;
      attempt(fitAnew);
      const took = performance.now() - began;
      pause = took > 40 ? took * 4 : 60;
    };
    document.addEventListener("load", () => (refit ||= setTimeout(fitLater, pause)), true);
  });

  document.addEventListener(
    "click",
    (event) => {
      const link = event.target.closest?.("a[href], area[href]");
      if (!link) return;
      event.preventDefault();
      send({ link: link.getAttribute("href"), text: link.textContent.trim() });
    },
    true,
  );
}
