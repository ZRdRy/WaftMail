// Part of the page script (see mail-page.js): the style sheets of a mail, from its head
// (head_style.rs) and from among its words. They were written for a page of their own. The web view
// reads them as it would there; then each rule is written anew, for the mail and no more.

/** What a part of the mail is called that has the same name as ours. */
const OTHER = "waft-mail";

/** All that the mail says about its looks, as it counts here. */
const adopted = document.createElement("style");

/** The page the mail was written on, for rules that call it by name. */
const written = document.createElement("body");

/** Whether that page has a margin, as any does whose mail says nothing else. */
let hasMargin = true;

/** The picture a rule has in place of the one in the mail, as many do for a phone. The page itself
    loads none, so its address is kept for `placePictures`. */
const EXCHANGED = "--waft-picture";
attempt(() => CSS.registerProperty({ name: EXCHANGED, syntax: "*", inherits: false }));

function exchanged(image) {
  const [, , address] = /url\((["']?)(.*?)\1\)/.exec(getComputedStyle(image).getPropertyValue(EXCHANGED)) ?? [];
  return address;
}

function adoptSheets() {
  each("#mail", (part) => (part.id = OTHER));
  const sheets = [...mail.querySelectorAll("style")];
  for (const { name, value } of sheets.flatMap((one) => [...one.attributes])) {
    const [, known] = /^data-body-(?!on)([a-z][\w-]*)$/.exec(name) ?? [];
    if (known) written.setAttribute(known, value);
  }
  if (/^(rtl|ltr)$/.test(written.dir)) mail.dir = written.dir;
  const margin = written.getAttribute("leftmargin") ?? written.getAttribute("marginwidth");
  if (margin) hasMargin = parseFloat(margin) > 0;
  const rules = sheets.map(({ sheet }) => (sheet ? inMedia(sheet.media.mediaText, rulesOf(sheet.cssRules)) : ""));
  sheets.forEach((one) => one.remove());
  // Names like ours would make its parts look like them. Where both say the same, our own sheet comes last.
  each('[class*="waft-"]', ({ classList }) => classList.remove(...[...classList].filter((name) => name.startsWith("waft-"))));
  adopted.textContent = rules.join("\n");
  document.head.prepend(adopted);
}

/** Rules for some screens only. The mail is as wide as its page, which on a tablet is less than the
    display; and what it wants in the dark would mix with what mail-dark.js does. On paper it is as it was
    laid out here. */
function inMedia(condition, rules) {
  if (!condition || !rules) return rules;
  const settled = condition
    .replace(/\bscreen\b/gi, "all")
    .replace(/\bprint\b/gi, "speech")
    .replace(/device-width/gi, "width")
    .replace(/prefers-color-scheme\s*:\s*dark/gi, "max-width: 0")
    .replace(/prefers-color-scheme\s*:\s*light/gi, "min-width: 0");
  return `@media ${settled}{${rules}}`;
}

function rulesOf(rules) {
  const anew = (rule) => {
    if (rule instanceof CSSStyleRule) return attempt(() => ruleOf(rule)) ?? "";
    if (rule instanceof CSSMediaRule) return inMedia(rule.media.mediaText, rulesOf(rule.cssRules));
    if (rule instanceof CSSSupportsRule) return `@supports ${rule.conditionText}{${rulesOf(rule.cssRules)}}`;
    if (rule instanceof CSSKeyframesRule) return inPoints(rule.cssText);
    // Letters and pictures from elsewhere, and paper: nothing of it is there.
    return "";
  };
  return Array.from(rules, anew).filter(isClosed).join("");
}

/** Whether a rule ends where it seems to. At the end of a sheet, something in one may have been left open, and
    would take in the rules that come after it here. */
function isClosed(rule) {
  const plain = rule.replace(/\\[^]|"(?:[^"\\]|\\[^])*"|'(?:[^'\\]|\\[^])*'/g, "");
  if (/["']|\/\*/.test(plain)) return false;
  const open = [];
  for (const [sign] of plain.matchAll(/[()[\]{}]/g)) {
    if (/[([{]/.test(sign)) open.push({ "(": ")", "[": "]", "{": "}" }[sign]);
    else if (open.pop() !== sign) return false;
  }
  return !open.length;
}

function ruleOf({ selectorText, style }) {
  const selectors = listed(selectorText.replace(/#mail(?![\w-])/g, `#${OTHER}`)).flatMap(within);
  const inside = selectors.filter((selector) => selector !== "#mail");
  settleStyle(style);
  const rules = inside.length ? `${inside.join(", ")}{${style.cssText}}` : "";
  if (inside.length === selectors.length) return rules;
  if (style.marginLeft) hasMargin = parseFloat(style.marginLeft) > 0;
  // The page is ours; of the mail's own one, only what its words look like and stand on.
  for (const name of [...style]) if (!/^(--|color|background|font|letter|line|text|word|white|direction|padding)/.test(name)) style.removeProperty(name);
  return `${rules}#mail{${style.cssText}}`;
}

/** The selectors for the same elements where the mail is only a part of the page. */
function within(selector) {
  let end = 0;
  for (let depth = 0, quoted = false; end < selector.length; end += 1) {
    const letter = selector[end];
    if (letter === "\\") end += 1;
    else if (letter === '"') quoted = !quoted;
    else if (quoted) continue;
    else if (/[([]/.test(letter)) depth += 1;
    else if (/[)\]]/.test(letter)) depth -= 1;
    else if (!depth && /[\s>+~]/.test(letter)) break;
  }
  const [first, rest] = [selector.slice(0, end), selector.slice(end)];
  // Nothing stands beside a page.
  const isBeside = /^\s*[+~]/.test(rest);
  if (isBeside && /^(html|:root|body)(?![\w-])/i.test(first)) return [];
  if (/^(html|:root)$/i.test(first)) {
    const inner = rest.replace(/^[\s>]+/, "");
    return inner ? within(inner) : ["#mail"];
  }
  if (/^(html|:root)(?![\w-])/i.test(first)) return [];
  const found = isPage(first) && !isBeside ? [`#mail${rest}`] : [];
  return /^body(?![\w-])/i.test(first) ? found : [...found, `#mail ${selector}`];
}

/** Whether the page the mail was written on is called like this. */
function isPage(selector) {
  try {
    return written.matches(selector);
  } catch {
    return false;
  }
}

/** Heights of the window, which grows with the mail. An address is left alone: letters like these are
    also in the data of a picture. */
const WINDOW = /url\((?:"[^"]*"|'[^']*'|[^"')]*)\)|([\d.]+)(?:[sld]?v(?:h|b|max|min)|cq(?:h|b|max|min))\b/g;
const inPoints = (styles) => styles.replace(WINDOW, (found, size) => (size ? `${size * 8}px` : found));

/** What moves is where it ends, as some words are only there then. */
const STILL = { "animation-delay": "0s", "animation-duration": "0s", "animation-iteration-count": "1" };

/** Nothing may move, grow with its window for ever, float over the rest, or take from the reader what is
    theirs: the size of the text, and to copy it. Nor may it want a sheet of paper for itself, as all that
    Outlook writes does. What goes over into another size would be measured on its way there. */
function settleStyle(style) {
  if (/[^\s,]/.test(style.animationName.replace(/\bnone\b/g, "")))
    for (const name in STILL) style.setProperty(name, STILL[name], style.getPropertyPriority("animation-name"));
  if (/fixed|sticky/.test(style.position)) style.setProperty("position", "static", style.getPropertyPriority("position"));
  for (const name of ["-webkit-text-size-adjust", "text-size-adjust", "-webkit-user-select", "user-select", "page", "transition"]) style.removeProperty(name);
  if (style.content.includes("url(")) {
    style.setProperty(EXCHANGED, style.content, style.getPropertyPriority("content"));
    style.removeProperty("content");
  }
  const settled = inPoints(style.cssText);
  if (settled !== style.cssText) style.cssText = settled;
}

/** The rules that say how the mail looks on a phone. */
function rulesForPhones(rules = adopted.sheet.cssRules, isForPhones = false) {
  return Array.from(rules).flatMap(({ selectorText, media, cssRules }) => {
    if (selectorText) return isForPhones && selectorText !== "#mail" ? [selectorText] : [];
    return cssRules ? rulesForPhones(cssRules, isForPhones || /(max-width:|width <=?) [3-9]\d\d/.test(media?.mediaText)) : [];
  });
}

/** A letter is set in the reader's own type. How its parts are spaced, framed or hidden is up to the sender. */
function setInOurType(rules = adopted.sheet.cssRules) {
  for (const { style, cssRules, selectorText } of rules) {
    if (!style) setInOurType(cssRules);
    else if (selectorText === "#mail") style.cssText = "";
    else for (const name of [...style]) if (/^(font|line-height|letter|word-spacing)/.test(name)) style.removeProperty(name);
  }
}

/** Does so, unless some of its words have no other size than in its own type, and nobody would see them. */
function takesOurType() {
  const { length } = seenTexts(mail);
  setInOurType();
  if (seenTexts(mail).length >= length) return true;
  adopted.textContent += "";
  return false;
}
