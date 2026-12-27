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
const hasText = (text) => /[^\s\u00ad\u034f\u200b-\u200f\u2060\ufeff]/.test(text);
const letters = (element) => element.textContent.replace(/\s+/g, "").length;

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
  if (style.backgroundImage !== "none") return true;
  const color = parse(style.backgroundColor);
  if (color.a < 0.05) return false;
  return brightness(color) < 250 || parseFloat(style.paddingLeft) >= 8 || style.borderTopStyle !== "none";
}

/** Whether most of the mail stands in tables or on painted boxes: a page, rather than a letter. */
function isDesigned() {
  if (hasNight) return true;
  let whole = letters(mail);
  let boxed = 0;
  const boxes = [];
  if (!setup.opensQuotes) each(QUOTE, (quote) => !quote.parentElement.closest(QUOTE) && (whole -= letters(quote)));
  for (const box of mail.querySelectorAll("table, div, section, article, center")) {
    if (box.offsetWidth < root.clientWidth * 0.6 || boxes.some((other) => other.contains(box))) continue;
    if (box.tagName !== "TABLE" && !isPainted(box)) continue;
    boxes.push(box);
    boxed += letters(box);
  }
  return whole > 0 ? boxed > whole / 2 : boxes.length > 0;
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

/** Mail as tall as its window would grow with it for ever, and nothing may float over the rest. The
    sender's own rules for the dark do not count: they would mix with what mail-dark.js does. */
function settle() {
  set(root, { "color-scheme": "only light" });
  each("style", (sheet) => {
    const written = sheet.textContent;
    const settled = written.replace(/prefers-color-scheme\s*:\s*dark/gi, "max-width: 0").replace(/prefers-color-scheme\s*:\s*light/gi, "min-width: 0");
    if (settled !== written) sheet.textContent = settled;
  });
  // An address is left alone: letters like these are also in the data of a picture.
  const heights = /url\((?:"[^"]*"|'[^']*'|[^"')]*)\)|([\d.]+)(?:[sld]?vh|vmax|vmin)\b/g;
  each('[style*="vh"], [style*="vm"]', (element) => {
    const written = element.style.cssText;
    const settled = written.replace(heights, (found, size) => (size ? `${size * 8}px` : found));
    if (settled !== written) element.style.cssText = settled;
  });
  each('[style*="fixed"], [style*="sticky"]', (element) => {
    if (/fixed|sticky/.test(element.style.position)) set(element, { position: "static" });
  });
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
  for (const text of found) {
    const pieces = [];
    let end = 0;
    for (const match of text.data.matchAll(address)) {
      const words = trimmed(match[0]);
      const link = document.createElement("a");
      link.setAttribute("href", /^http/i.test(words) ? words : /^www\./i.test(words) ? `https://${words}` : `mailto:${words}`);
      link.textContent = words;
      pieces.push(text.data.slice(end, match.index), link);
      end = match.index + words.length;
    }
    if (pieces.length) text.replaceWith(...pieces, text.data.slice(end));
  }
}

// ---- Pictures

// The page loads nothing itself. Pictures come from the app: those attached to the mail at
// once, those on the network when the reader wants them. Until then a grey box stands in.
const ATTACHED = "waft-picture://attached/?";
const REMOTE = "waft-picture://remote/?";
const isRemote = (source) => /^\s*(https?:)?\/\//i.test(source);
const waiting = [];

/** Where the app answers for a picture; `undefined` for what cannot be one. */
function pictureAddress(source) {
  if (/^\s*data:image\//i.test(source)) return source;
  if (/^\s*cid:/i.test(source)) return ATTACHED + encodeURIComponent(source.trim().slice(4));
  if (isRemote(source)) return REMOTE + encodeURIComponent(source.trim().replace(/^\/\//, "https://"));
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

function placePictures() {
  each("source", (source) => source.remove());
  each("img", (image) => {
    const source = image.getAttribute("src") || (image.getAttribute("srcset") ?? "").trim().split(/\s/)[0];
    image.removeAttribute("srcset");
    image.removeAttribute("sizes");
    const address = pictureAddress(source);
    if (address === source) return isDark && study(address, image);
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
  change(() => waiting.splice(0).forEach(({ image, address }) => [image, ...(copies.get(image) ?? [])].forEach((one) => load(one, address))));
  fetchGrounds();
};

// ---- Quoted text

function foldQuotes() {
  each(QUOTE, (quote) => {
    if (setup.opensQuotes || quote.parentElement.closest(QUOTE)) return quote.classList.add("waft-open");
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
  showQuote(quote, open);
  if (open) appear(quote, 220);
  fit();
  fetchGrounds();
  const buttons = [...mail.querySelectorAll(".waft-more")];
  send({ openQuotes: buttons.flatMap((more, n) => (more.getAttribute("aria-expanded") === "true" ? [n] : [])) });
}

// ---- Putting it together

app.setTextSize = (percent) => change(() => root.style.setProperty("-webkit-text-size-adjust", `${percent}%`));
app.selection = () => String(getSelection()).trim();

const height = () => Math.ceil(document.body.getBoundingClientRect().height);

function start() {
  settle();
  settlePage();
  isSheet = isDesigned();
  root.classList.add(isSheet ? "sheet" : "letter");
  root.classList.toggle("beside", setup.isBeside);
  if (!isSheet) {
    set(document.body, { padding: `0 ${setup.bleed}px` });
    trimEnd(mail);
    trimMargins();
    each("table", (table) => table.parentElement.closest("table") || framed(table));
  }
  linkAddresses();
  colour(setup.isDark && (!isSheet || setup.darkens));
  placePictures();
  foldQuotes();
  if (setup.showsRemote) app.showPictures();
  else fit();
  if (isSheet) insetSheet();

  // The first the reader sees of the page is what stays: small pictures from the app are waited for.
  const pictures = [...mail.querySelectorAll("img")].slice(0, 40);
  loaded(pictures, 160).then(() => {
    if (painting) paintNow();
    else if (pictures.length) fit();
    send({ ready: true, height: height(), isSheet, hasQuotes: !!mail.querySelector(QUOTE) });
    isShown = true;
    new ResizeObserver(() => send({ height: height() })).observe(document.body);
    new ResizeObserver(() => root.clientWidth !== width && fit()).observe(root);
    let refit = 0;
    const later = () => (refit ||= setTimeout(() => ((refit = 0), fit()), 60));
    document.addEventListener("load", later, true);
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
