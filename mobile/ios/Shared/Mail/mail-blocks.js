// Part of the page script (see mail-page.js): the paragraphs of a mail. They are the same ones at
// any width and in any language, so they tell where in the mail somebody is, and what belongs
// beside what when two pages of it are open.

// ---- Finding them

/** Nothing to read, or nothing to translate. */
const SKIPPED =
  "script, style, noscript, template, pre, textarea, svg, math, select, object, video, audio, canvas, " +
  "[translate=no], .notranslate, .waft-more, .waftmail-quote-block:not(.waft-open)";

const isElement = (node) => node.nodeType === Node.ELEMENT_NODE;
const isBreak = (node) => isElement(node) && node.tagName === "BR";
const display = (element) => getComputedStyle(element).display;
const isInline = (node) => !isElement(node) || isBreak(node) || /^(inline|none|contents)/.test(display(node));

/** Much mail has its tables, or even all of it, in an element for words within a line. Those are no part of
    a paragraph: there are paragraphs in them. */
const holdsBlocks = (node) =>
  isElement(node) &&
  Array.from(node.querySelectorAll("table, div, p, ul, ol, li, blockquote, center, section, article, h1, h2, h3, h4, h5, h6")).some((one) => !isInline(one));

/** Two line breaks in a row separate paragraphs. */
function splitAtBlankLines(run) {
  const parts = [[]];
  let breaks = 0;
  for (const node of run) {
    if (isBreak(node)) breaks += 1;
    else if (node.nodeType !== Node.TEXT_NODE || node.data.trim()) breaks = 0;
    if (breaks === 2) parts.push([]);
    if (breaks < 2) parts[parts.length - 1].push(node);
  }
  parts.forEach((part) => {
    while (part.length && isBreak(part[part.length - 1])) part.pop();
  });
  return parts;
}

/** The paragraphs, each as the nodes it is made of; if wanted, with the parts that are skipped. */
function paragraphRuns(withSkipped = false) {
  const runs = [];
  const walk = (container) => {
    let run = [];
    const finish = () => {
      runs.push(...splitAtBlankLines(run));
      run = [];
    };
    for (const node of container.childNodes) {
      if (isElement(node) && display(node) === "none") {
        finish();
      } else if (isInline(node) && !(holdsBlocks(node) && !node.matches(SKIPPED))) {
        run.push(node);
      } else {
        finish();
        if (!node.matches(SKIPPED)) walk(node);
        else if (withSkipped) runs.push([node]);
      }
    }
    finish();
  };
  walk(mail);
  return runs.filter((run) => run.length);
}

/** Whether there is something of it on the page. */
const isSeen = (node) => hasText(node.textContent) || (isElement(node) && (node.matches(`img, ${SKIPPED}`) || !!node.querySelector("img")));
const blocks = () => paragraphRuns(true).filter((run) => run.some(isSeen));

/** Where a paragraph stands on the page. */
function boxOf(run) {
  const range = document.createRange();
  range.setStartBefore(run[0]);
  range.setEndAfter(run[run.length - 1]);
  const box = seen(run[0].parentElement, range);
  box.y += scrollY;
  return box;
}

// ---- The reader's place

/** Which paragraph stands at a height of the page, and how much of it is above that: 1 is its end,
    and more the room below it. Above the first one it is -1, with the height itself. */
app.placeAt = (y) => {
  const boxes = blocks().map(boxOf);
  let at = -1;
  boxes.forEach((box, n) => {
    if (box.height && box.top <= y && (at < 0 || box.top > boxes[at].top)) at = n;
  });
  return at < 0 ? [-1, y] : [at, (y - boxes[at].top) / boxes[at].height];
};

/** The height at which this place is now; `null` when there is no such paragraph. */
app.topOf = (block, share) => {
  if (block < 0) return share;
  const run = blocks()[block];
  if (!run) return null;
  const box = boxOf(run);
  return box.top + share * box.height;
};

// ---- Level with another page

// Two languages need different room for the same words. So that each paragraph stands beside its
// translation, the page that is ahead gets some room above the next one.

/** Where the paragraphs of the page beside this one stand, once there is one. */
let beside = null;

/** What the room was given to: elements with the style they had, or boxes put in for it. */
const rooms = new Map();

function clearRooms() {
  rooms.forEach((style, element) => {
    if (style === undefined) element.remove();
    else if (style === null) element.removeAttribute("style");
    else element.setAttribute("style", style);
  });
  rooms.clear();
}

/** Text that is not shown takes no line of its own. */
const isNothing = (node) =>
  isElement(node) ? display(node) === "none" : node.nodeType !== Node.TEXT_NODE || !/[^ \t\r\n\f]/.test(node.data);

function giveRoom(run, points) {
  const container = run[0].parentElement;
  const size = points / scaleOf(container);
  let before = run[0].previousSibling;
  while (before && isNothing(before)) before = before.previousSibling;
  if (before) {
    const box = document.createElement("div");
    box.className = "waft-room";
    box.style.height = `${size}px`;
    run[0].before(box);
    rooms.set(box, undefined);
  } else {
    // Inside, where it does not come between the margins of paragraphs, and the mark of a list
    // stays with its words.
    const padding = parseFloat(getComputedStyle(container).paddingTop) + size;
    rooms.set(container, container.getAttribute("style"));
    set(container, { "padding-top": `${padding}px` });
  }
}

/** What is kept level: the paragraphs, but a table as a whole. */
function steps() {
  const tables = new Set();
  return blocks().flatMap((run) => {
    let table = run[0].parentElement.closest("table");
    for (let outer = table; outer; outer = outer.parentElement.closest("table")) table = outer;
    if (!table) return [run];
    return tables.has(table) ? [] : (tables.add(table), [[table]]);
  });
}

/** Gives this page the room it needs, and returns where its paragraphs stand without any. */
function level() {
  clearRooms();
  const runs = steps();
  const tops = runs.map((run) => boxOf(run).top);
  if (beside?.length === tops.length) {
    // How much further down than that both pages are by now. The other one does the same sum.
    let [here, there] = [0, 0];
    const wanted = tops.map((top, n) => {
      const behind = beside[n] + there - (top + here);
      if (behind > 0) here += behind;
      else there -= behind;
      return behind;
    });
    wanted.forEach((points, n) => points > 0.1 && giveRoom(runs[n], points));
  }
  return tops;
}

app.tops = level;
app.level = (tops) => {
  beside = tops;
  return level();
};
