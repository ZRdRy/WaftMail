// Translates the mail where it stands, paragraph by paragraph. The app gets each paragraph as
// text with numbered marks for the links, pictures and styles in it, and hands back the same in
// another language; the marks say which of the mail's own elements go where. Nothing else of an
// answer reaches the page.
(() => {
  const PIECES = /^(IMG|CODE|KBD|SAMP|TT|VAR|INPUT|BUTTON)$/;
  const MARKS = { A: "a", B: "b", STRONG: "b", I: "i", EM: "i" };

  // ---- What needs translating

  const SCRIPTS = {
    zh: /\p{Script=Han}/gu,
    ja: /[\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Han}]/gu,
    ko: /\p{Script=Hangul}/gu,
    ru: /\p{Script=Cyrillic}/gu,
    uk: /\p{Script=Cyrillic}/gu,
    ar: /\p{Script=Arabic}/gu,
  };
  const NOT_LATIN = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}\p{Script=Cyrillic}\p{Script=Arabic}]/gu;
  const count = (text, pattern) => text.match(pattern)?.length ?? 0;

  /** Whether the text has words to translate, and they are not in the wanted script already. */
  function isForeign(text, target) {
    const letters = count(text, /\p{L}/gu);
    if (letters < 2) return false;
    const script = SCRIPTS[target.toLowerCase().split("-")[0]];
    return script ? count(text, script) / letters <= 0.4 : count(text, NOT_LATIN) / letters >= 0.15;
  }

  /** Lines broken at a fixed width, as old mail programs do, are one paragraph. */
  function isWrappedByHand(run) {
    const lines = [""];
    run.forEach((node) => (isBreak(node) ? lines.push("") : (lines[lines.length - 1] += node.textContent)));
    const full = lines.slice(0, -1).filter((line) => line.trim());
    return full.length >= 2 && full.filter((line) => line.trim().length >= 50).length >= full.length * 0.6;
  }

  // ---- To text and back

  const escaped = (text) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

  /** Goes into a paragraph as one piece, untouched. */
  const isPiece = (element) => PIECES.test(element.tagName) || element.matches(SKIPPED);

  /** Fills `parts` with the elements the numbers in the text stand for. */
  function toText(nodes, parts, joinsLines) {
    let text = "";
    for (const node of nodes) {
      if (node.nodeType === Node.TEXT_NODE) text += escaped(node.data);
      if (!isElement(node) || node.tagName === "WBR") continue;
      // Words that only had to stay on one line in this language, and what is between those of a menu.
      if (node.matches("waft-whole")) {
        text += toText(node.childNodes, parts, joinsLines);
        continue;
      }
      if (node.matches("waft-gap")) {
        text += "\u00a0".repeat(3);
        continue;
      }
      if (isBreak(node) && joinsLines) {
        text += " ";
        continue;
      }
      const number = parts.push(node) - 1;
      const mark = node.tagName === "IMG" ? "img" : MARKS[node.tagName] ?? "span";
      if (isBreak(node)) text += `<br i="${number}">`;
      else if (isPiece(node)) text += ` <${mark} i="${number}"></${mark}> `;
      else text += `<${mark} i="${number}">${toText(node.childNodes, parts, joinsLines)}</${mark}>`;
    }
    return text;
  }

  /** A copy of one of the mail's own elements, which is painted along with it from now on. */
  function copyOf(part, withContent) {
    const copy = part.cloneNode(withContent);
    const originals = [part, ...part.querySelectorAll("*")];
    [copy, ...copy.querySelectorAll("*")].forEach((one, n) => copies.set(originals[n], [...(copies.get(originals[n]) ?? []), one]));
    return copy;
  }

  function fromText(text, parts) {
    const answer = new DOMParser().parseFromString(`<!doctype html><body>${text}`, "text/html").body;
    const fragment = document.createDocumentFragment();
    const used = new Set();
    const build = (source, place) => {
      for (const node of source.childNodes) {
        if (node.nodeType === Node.TEXT_NODE) place.append(node.data);
        if (!isElement(node)) continue;
        const part = parts[Number(node.getAttribute("i") ?? NaN)];
        if (!part) {
          build(node, place);
        } else if (!isBreak(part) && !isPiece(part)) {
          const copy = copyOf(part, false);
          build(node, copy);
          place.append(copy);
        } else if (!used.has(part)) {
          used.add(part);
          place.append(copyOf(part, true));
        }
      }
    };
    build(answer, fragment);
    // A translator may lose a picture; the reader should not.
    const lost = parts.filter((part) => part.tagName === "IMG" && !used.has(part));
    fragment.append(...lost.map((part) => copyOf(part, true)));
    return fragment;
  }

  // ---- For the app

  let paragraphs = [];

  /** Marks the paragraphs that are not in the target language, and returns their texts. */
  app.paragraphs = (target) => {
    app.original();
    change(() => {
      for (const run of paragraphRuns()) {
        const words = run.map((node) => node.textContent).join("");
        if (!isForeign(words, target)) continue;
        const parts = [];
        const text = toText(run, parts, isWrappedByHand(run)).trim();
        const frame = document.createElement("font");
        frame.className = "waft-tr waiting";
        run[0].before(frame);
        frame.append(...run);
        const [before, after] = [/^\s/, /\s$/].map((space) => (space.test(words) ? " " : ""));
        paragraphs.push({ frame, run, written: run.map(({ data }) => data), parts, text, before, after });
      }
    });
    return paragraphs.map((paragraph) => paragraph.text);
  };

  /** Puts translations in place, one for each paragraph: `null` is still to come, and what stays
      as it was has an empty one. */
  app.translated = (texts) =>
    change(() => {
      texts.forEach((text, n) => {
        const paragraph = paragraphs[n];
        if (!paragraph || text === null) return;
        paragraph.frame.classList.remove("waiting");
        if (!text) return;
        paragraph.frame.replaceChildren(paragraph.before, fromText(text, paragraph.parts), paragraph.after);
        paragraph.frame.classList.add("arrived");
      });
    });

  /** The mail as it was written. */
  app.original = () => {
    if (!paragraphs.length) return;
    change(() =>
      paragraphs.reverse().forEach(({ frame, run, written }) => {
        // While it stood there, a text may have been divided to keep its words whole.
        run.forEach((node, n) => node.nodeType === Node.TEXT_NODE && (node.data = written[n]));
        frame.replaceWith(...run);
      }),
    );
    paragraphs = [];
    copies.clear();
  };
})();
