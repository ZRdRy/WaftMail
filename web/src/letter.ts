import { SHEET_RATIO, type LetterCopy, type ScreenRect, type SheetLine } from "./scene";

// The letter itself, as a page you can read. The scene draws a sheet out of the
// envelope; this takes over from exactly where that sheet is and unfolds it, the words
// never leaving the paper. Putting it away runs the same thing backwards.

interface ReaderOptions {
  /** Where the sheet is on screen right now, or null when there is no scene. */
  from(): ScreenRect | null;
  /** The page letter is showing: the sheet in the scene can be hidden. */
  onShown(): void;
  /** The page letter is gone: the sheet goes back into its envelope. */
  onHidden(): void;
}

export interface LetterReader {
  open(): void;
  close(): Promise<void>;
  isOpen(): boolean;
  copy(): LetterCopy | null;
  /** Its stamp has arrived, or is not going to. */
  stamped: Promise<unknown>;
}

const UNFOLD = 720;

export function createLetterReader(options: ReaderOptions): LetterReader {
  const layer = document.querySelector<HTMLElement>("[data-letter-layer]");
  const room = layer?.querySelector<HTMLElement>("[data-letter-room]");
  const sheet = room?.querySelector<HTMLElement>("[data-letter]");
  const written = sheet?.querySelector<HTMLElement>(".letter-lines");
  if (!layer || !room || !sheet || !written) {
    return { open() {}, close: () => Promise.resolve(), isOpen: () => false, copy: () => null, stamped: Promise.resolve() };
  }
  const stamp = sheet.querySelector<HTMLImageElement>("[data-letter-stamp]");
  const day = sheet.querySelector("[data-letter-day]");
  const stamped = stamp?.decode().catch(() => undefined) ?? Promise.resolve();

  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  let state: "closed" | "opening" | "open" | "closing" = "closed";
  let motions: Animation[] = [];
  let fold: HTMLElement | null = null;
  let returnFocus: HTMLElement | null = null;

  /**
   * The top of the letter exactly as the page sets it, so the sheet in the envelope carries
   * the same words in the same places.
   */
  function copy(): LetterCopy | null {
    const wasHidden = layer!.hidden;
    if (wasHidden) {
      layer!.style.visibility = "hidden";
      layer!.hidden = false;
    }
    const page = sheet!.getBoundingClientRect();
    const lines: SheetLine[] = [];
    const range = document.createRange();
    const ruler = document.createElement("canvas").getContext("2d");
    for (const el of sheet!.querySelectorAll<HTMLElement>(".letter-hi, .letter-lines p")) {
      const node = el.firstChild;
      if (!(node instanceof Text)) continue;
      if (el.getBoundingClientRect().top - page.top > page.width * SHEET_RATIO + 40) break;
      const style = getComputedStyle(el);
      const text = node.data;
      const size = parseFloat(style.fontSize);
      const face = `${style.fontStyle} ${style.fontWeight}`;
      // From the top of a character's box down to the baseline it stands on.
      let up = size;
      let down = size * 0.4;
      if (ruler) {
        ruler.font = `${face} ${size}px ${style.fontFamily}`;
        const box = ruler.measureText("x");
        up = box.fontBoundingBoxAscent ?? up;
        down = box.fontBoundingBoxDescent ?? down;
      }
      let start = 0;
      let box: DOMRect | null = null;
      const push = (end: number) => {
        const words = text.slice(start, end).replace(/\s+/g, " ").trim();
        if (!box || !words) return;
        lines.push({
          text: words,
          x: box.left - page.left,
          y: box.top - page.top + (box.height - up - down) / 2 + up,
          face,
          family: style.fontFamily,
          size,
          track: parseFloat(style.letterSpacing) || 0,
          color: style.color,
        });
      };
      for (let i = 0; i < text.length; i++) {
        if (/\s/.test(text[i])) continue;
        range.setStart(node, i);
        range.setEnd(node, i + 1);
        // For the first character of a line Safari has an empty box as well, at the end of the line before.
        const glyph = Array.from(range.getClientRects()).pop();
        if (!glyph) continue;
        if (box && glyph.top > (box as DOMRect).top + (box as DOMRect).height * 0.6) {
          push(i);
          box = null;
        }
        if (!box) {
          box = glyph;
          start = i;
        }
      }
      push(text.length);
    }
    const ruled = written!.getBoundingClientRect();
    const paper = getComputedStyle(written!);
    const step = parseFloat(getComputedStyle(written!.firstElementChild!).lineHeight);
    const rules = {
      left: ruled.left - page.left,
      right: ruled.right - page.left,
      first: ruled.top - page.top + step - 1 + parseFloat(paper.backgroundPositionY),
      step,
      color: paper.getPropertyValue("--letter-rule").trim(),
    };
    const at = stamp?.getBoundingClientRect();
    const placed = stamp && at && stamp.naturalWidth > 0 && {
      image: stamp,
      x: at.left + at.width / 2 - page.left,
      y: at.top + at.height / 2 - page.top,
      width: stamp.offsetWidth,
      height: stamp.offsetHeight,
      angle: (parseFloat(getComputedStyle(stamp).rotate) * Math.PI) / 180 || 0,
    };
    if (wasHidden) {
      layer!.hidden = true;
      layer!.style.visibility = "";
    }
    return page.width && step ? { width: page.width, height: page.height, lines, rules, stamp: placed || null } : null;
  }

  /** The transform that lays the page over the small sheet in the scene. */
  function over(rect: ScreenRect, page: DOMRect) {
    // Pinned by the top edge, so the page unfolds downward from the fold.
    const topX = rect.cx + (Math.sin(rect.angle) * rect.height) / 2;
    const topY = rect.cy - (Math.cos(rect.angle) * rect.height) / 2;
    const dx = topX - (page.left + page.width / 2);
    const dy = topY - page.top;
    return `translate(${dx}px, ${dy}px) rotate(${rect.angle}rad) scale(${rect.width / page.width})`;
  }

  /** The lower half of the letter, folded behind the upper one while it is in the envelope. */
  function makeFold(page: DOMRect) {
    const top = Math.min(page.height, page.width * SHEET_RATIO);
    const rest = page.height - top;
    const twin = sheet!.cloneNode(true) as HTMLElement;
    twin.removeAttribute("data-letter");
    twin.querySelectorAll("[id]").forEach((n) => n.removeAttribute("id"));
    twin.inert = true;
    Object.assign(twin.style, {
      width: `${page.width}px`,
      height: `${page.height}px`,
      margin: `${-top}px 0 0`,
      overflow: "hidden",
    });
    const half = document.createElement("div");
    half.className = "letter-half";
    Object.assign(half.style, { top: `${top}px`, height: `${rest}px` });
    half.append(twin);
    fold = document.createElement("div");
    fold.className = "letter-fold";
    fold.setAttribute("aria-hidden", "true");
    Object.assign(fold.style, {
      left: `${page.left}px`,
      top: `${page.top}px`,
      width: `${page.width}px`,
      height: `${page.height}px`,
    });
    fold.append(half);
    layer!.append(fold);
    sheet!.style.clipPath = `inset(0 0 ${rest}px 0 round 5px 5px 0 0)`;
    return { fold, half };
  }

  function flatten() {
    sheet!.style.clipPath = "";
    fold?.remove();
    fold = null;
  }

  function open() {
    if (state !== "closed") return;
    state = "opening";
    returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (day) day.textContent = today();
    layer!.hidden = false;
    room!.scrollTop = 0;
    document.documentElement.style.overflow = "hidden";

    const rect = options.from();
    if (rect && !reduced) {
      const page = sheet!.getBoundingClientRect();
      const lower = makeFold(page);
      const travel: Keyframe[] = [{ transform: over(rect, page) }, { transform: "none" }];
      const timing: KeyframeAnimationOptions = { duration: UNFOLD, easing: "cubic-bezier(0.3, 0.9, 0.25, 1)", fill: "backwards" };
      motions = [
        sheet!.animate(travel, timing),
        lower.fold.animate(travel, timing),
        lower.half.animate(
          [
            { transform: "perspective(1400px) rotateX(-90deg)", filter: "brightness(0.78)", offset: 0 },
            { transform: "perspective(1400px) rotateX(7deg)", filter: "brightness(1)", offset: 0.78 },
            { transform: "perspective(1400px) rotateX(0deg)", filter: "brightness(1)", offset: 1 },
          ],
          { duration: UNFOLD - 20, delay: 110, easing: "cubic-bezier(0.4, 0.1, 0.3, 1)", fill: "both" },
        ),
      ];
    } else {
      motions = [
        sheet!.animate(
          [
            { opacity: 0, transform: "translateY(14px)" },
            { opacity: 1, transform: "none" },
          ],
          { duration: reduced ? 1 : 420, easing: "cubic-bezier(0.3, 0.9, 0.25, 1)", fill: "backwards" },
        ),
      ];
    }
    requestAnimationFrame(() => {
      if (state === "closed" || state === "closing") return;
      layer!.classList.add("on");
      options.onShown();
    });
    Promise.all(motions.map((m) => m.finished))
      .then(() => {
        if (state !== "opening") return;
        state = "open";
        flatten();
        layer!.classList.add("flat", "signed");
        sheet!.focus({ preventScroll: true });
      })
      .catch(() => undefined);
  }

  function close(): Promise<void> {
    if (state !== "open" && state !== "opening") return Promise.resolve();
    const halfway = state === "opening";
    // A letter scrolled halfway down cannot fold back in place: it simply fades.
    const inPlace = room!.scrollTop < 4;
    state = "closing";
    layer!.classList.remove("on", "flat");

    const rect = options.from();
    if (halfway) {
      // Not yet unfolded: it turns round where it is.
      motions.forEach((m) => m.reverse());
    } else if (rect && !reduced && inPlace) {
      const page = sheet!.getBoundingClientRect();
      const lower = makeFold(page);
      const travel: Keyframe[] = [{ transform: "none" }, { transform: over(rect, page) }];
      const timing: KeyframeAnimationOptions = { duration: 540, delay: 130, easing: "cubic-bezier(0.5, 0, 0.25, 1)", fill: "forwards" };
      motions = [
        sheet!.animate(travel, timing),
        lower.fold.animate(travel, timing),
        lower.half.animate(
          [
            { transform: "perspective(1400px) rotateX(0deg)", filter: "brightness(1)" },
            { transform: "perspective(1400px) rotateX(-90deg)", filter: "brightness(0.78)" },
          ],
          { duration: 330, easing: "cubic-bezier(0.5, 0, 0.7, 0.6)", fill: "forwards" },
        ),
      ];
    } else {
      motions = [sheet!.animate([{ opacity: 1 }, { opacity: 0 }], { duration: reduced ? 1 : 260, fill: "forwards" })];
    }
    return Promise.all(motions.map((m) => m.finished))
      .catch(() => undefined)
      .then(() => {
        layer!.hidden = true;
        layer!.classList.remove("signed", "read-on");
        motions.forEach((m) => m.cancel());
        motions = [];
        flatten();
        document.documentElement.style.overflow = "";
        state = "closed";
        options.onHidden();
        returnFocus?.focus({ preventScroll: true });
      });
  }

  room.addEventListener("scroll", () => layer.classList.toggle("read-on", room.scrollTop > 8), { passive: true });

  layer.addEventListener("click", (e) => {
    if ((e.target as Element).closest("[data-letter-close]")) void close();
    // A press anywhere else while it is still unfolding skips to the end.
    else if (state === "opening") motions.forEach((m) => m.finish());
    // After that, beside the paper is a way out as well.
    else if (e.target === room) void close();
  });

  document.addEventListener("keydown", (e) => {
    if (state === "closed") return;
    if (e.key === "Escape") {
      e.preventDefault();
      void close();
      return;
    }
    if (e.key !== "Tab") return;
    // Keep the keyboard inside the letter while it is open.
    const stops = Array.from(sheet!.querySelectorAll<HTMLElement>("a[href], button"));
    if (!stops.length) return;
    const first = stops[0];
    const last = stops[stops.length - 1];
    const active = document.activeElement;
    if (e.shiftKey && (active === first || active === sheet)) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && active === last) {
      e.preventDefault();
      first.focus();
    }
  });

  return { open, close, isOpen: () => state !== "closed", copy, stamped };
}

/** The day as a postmark has it: 2026.12.26. */
function today() {
  const now = new Date();
  return [now.getFullYear(), now.getMonth() + 1, now.getDate()].map((n) => String(n).padStart(2, "0")).join(".");
}
