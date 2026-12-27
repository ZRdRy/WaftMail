import type { Mail } from "./data";
import { icon, type IconName } from "./icons";
import { el, esc, pause, plain, type Kit } from "./kit";

// Search and commands in one box, over the whole made-up mailbox.

export interface Command {
  icon: IconName;
  label: string;
  hint?: string;
  run(): void;
}

interface PaletteOptions {
  kit: Kit;
  mails(): Mail[];
  commands(): Command[];
  open(mail: Mail): void;
  onClose(): void;
}

export interface Palette {
  close(): void;
  /** Types a word in a show, one letter at a time. */
  type(text: string, alive: () => boolean): Promise<void>;
}

export function openPalette({ kit, mails, commands, open, onClose }: PaletteOptions): Palette {
  const { w, two } = kit;
  const box = el(`
    <div class="d-over d-palette-over">
      <div class="d-palette" role="dialog" aria-label="${w("search")}">
        <label class="d-palette-top">${icon("search", 18)}<input type="text" placeholder="${w("searchHint")}" aria-label="${w("searchHint")}" autocomplete="off" spellcheck="false" /></label>
        <div class="d-palette-list" role="listbox"></div>
        <footer><span>${w("searchFoot")}</span><span class="keys">${w("keysHint")}</span></footer>
      </div>
    </div>`);
  const input = box.querySelector("input")!;
  const list = box.querySelector<HTMLElement>(".d-palette-list")!;
  let runs: (() => void)[] = [];
  let at = 0;

  const mark = (text: string, query: string) => {
    if (!query) return esc(text);
    const i = text.toLowerCase().indexOf(query.toLowerCase());
    if (i < 0) return esc(text);
    return `${esc(text.slice(0, i))}<mark>${esc(text.slice(i, i + query.length))}</mark>${esc(text.slice(i + query.length))}`;
  };

  /** The stretch of the body around the first hit, so a match deep in a mail can be seen. */
  function snippet(mail: Mail, query: string) {
    const bodies = mail.parts.map((part) => plain(two(part.body))).join(" ");
    const i = query ? bodies.toLowerCase().indexOf(query.toLowerCase()) : -1;
    if (i < 24) return i < 0 ? two(mail.preview) : bodies;
    return `…${bodies.slice(i - 16)}`;
  }

  function paint() {
    const query = input.value.trim();
    const q = query.toLowerCase();
    const found = commands().filter((c) => !q || c.label.toLowerCase().includes(q)).slice(0, q ? 3 : 4);
    const hits = mails()
      .filter((m) => m.box !== "trash" && (!q || [two(m.subject), two(m.from), two(m.preview), ...m.parts.map((part) => plain(two(part.body)))].join(" ").toLowerCase().includes(q)))
      .slice(0, 6);
    runs = [...found.map((c) => c.run), ...hits.map((m) => () => open(m))];
    at = q && hits.length ? found.length : 0;
    let n = 0;
    const row = (html: string, cls: string) => `<button type="button" role="option" class="d-hit ${cls}" data-n="${n++}">${html}</button>`;
    list.innerHTML = [
      found.length ? `<p>${w("commands")}</p>` : "",
      ...found.map((c) => row(`${icon(c.icon, 16)}<b>${esc(c.label)}</b><small>${esc(c.hint ?? "")}</small>`, "cmd")),
      hits.length ? `<p>${w("results")}${q ? ` (${hits.length})` : ""}</p>` : "",
      ...hits.map((m) => row(`<i class="${m.unread ? "on" : ""}"></i><b>${mark(two(m.subject), query)}</b><small>${mark(two(m.from), query)}</small><span>${mark(snippet(m, query), query)}</span>`, "mail")),
      runs.length ? "" : `<div class="d-none">${w("noResults")}</div>`,
    ].join("");
    light();
  }

  function light(scroll = false) {
    list.querySelectorAll<HTMLElement>(".d-hit").forEach((b, i) => {
      b.setAttribute("aria-selected", String(i === at));
      if (i !== at || !scroll) return;
      // Only the list moves: scrollIntoView would take the page along.
      const top = b.offsetTop;
      if (top < list.scrollTop) list.scrollTop = top - 28;
      else if (top + b.offsetHeight > list.scrollTop + list.clientHeight) list.scrollTop = top + b.offsetHeight - list.clientHeight + 8;
    });
  }

  function run(i: number) {
    const go = runs[i];
    if (!go) return;
    close();
    go();
  }

  function close() {
    if (!box.isConnected || box.classList.contains("out")) return;
    box.classList.add("out");
    window.setTimeout(() => box.remove(), kit.reduced ? 0 : 130);
    onClose();
  }

  input.addEventListener("input", paint);
  input.addEventListener("keydown", (e) => {
    if (e.isComposing) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (runs.length) at = (at + (e.key === "ArrowDown" ? 1 : runs.length - 1)) % runs.length;
      light(true);
    } else if (e.key === "Enter") {
      e.preventDefault();
      run(at);
    }
  });
  list.addEventListener("click", (e) => {
    const hit = (e.target as Element).closest<HTMLElement>(".d-hit");
    if (hit) run(Number(hit.dataset.n));
  });
  list.addEventListener("pointermove", (e) => {
    const hit = (e.target as Element).closest<HTMLElement>(".d-hit");
    if (!hit || Number(hit.dataset.n) === at) return;
    at = Number(hit.dataset.n);
    light();
  });
  box.addEventListener("pointerdown", (e) => {
    if (e.target === box) close();
  });

  kit.layer.append(box);
  paint();

  return {
    close,
    async type(text, alive) {
      if (kit.reduced) {
        input.value = text;
        paint();
        return;
      }
      for (let i = 1; i <= text.length; i++) {
        await pause(text.length > 4 ? 90 : 210);
        if (!box.isConnected || (!alive() && input.value !== text.slice(0, i - 1))) return;
        input.value = alive() ? text.slice(0, i) : text;
        paint();
        if (!alive()) return;
      }
    },
  };
}

/** Puts the caret in the search box when a person, not a show, opened it. */
export const focusPalette = (layer: HTMLElement) => layer.querySelector<HTMLInputElement>(".d-palette input")?.focus({ preventScroll: true });
