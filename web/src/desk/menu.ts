import { icon, type IconName } from "./icons";
import { el, esc, type Kit } from "./kit";

// Small things that open on top of the window: menus, dialogs and the line that says what just happened.

export interface Item {
  icon?: IconName;
  label: string;
  key?: string;
  tone?: "red" | "amber" | "blue";
  on?: boolean;
  run(): void;
}

export interface Open {
  close(): void;
}

/** A menu under the button that asked for it. A null item draws a line. In a show it leaves the keyboard where it is. */
export function openMenu(kit: Kit, anchor: Element, items: (Item | null)[], onClose: () => void, byHand = true): Open {
  const list = el(`<div class="d-menu" role="menu"></div>`);
  items.forEach((item) => {
    if (!item) {
      list.append(document.createElement("hr"));
      return;
    }
    const b = el<HTMLButtonElement>(
      `<button type="button" role="menuitem" class="${item.tone ?? ""}">${item.icon ? icon(item.icon, 15) : ""}<span>${esc(item.label)}</span>${item.on ? icon("check", 14) : item.key ? `<kbd>${item.key}</kbd>` : ""}</button>`,
    );
    b.addEventListener("click", () => {
      close();
      item.run();
    });
    list.append(b);
  });
  kit.layer.append(list);

  // Under the button where it fits, over it where it does not; never past the window's edge.
  const room = kit.layer.getBoundingClientRect();
  const at = anchor.getBoundingClientRect();
  const w = list.offsetWidth;
  const h = list.offsetHeight;
  const under = at.bottom - room.top + 6;
  const fits = under + h <= room.height - 8;
  const top = fits ? under : Math.max(8, at.top - room.top - h - 6);
  const wanted = at.left - room.left + (at.left - room.left > room.width * 0.55 ? at.width - w : 0);
  const left = Math.min(Math.max(8, wanted), room.width - w - 8);
  list.style.top = `${top}px`;
  list.style.left = `${left}px`;
  list.style.transformOrigin = `${at.left - room.left + at.width / 2 - left}px ${fits ? 0 : h}px`;

  const buttons = Array.from(list.querySelectorAll<HTMLButtonElement>("button"));
  function onKey(e: KeyboardEvent) {
    const n = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const step = e.key === "ArrowDown" ? 1 : -1;
      buttons[(n + step + buttons.length) % buttons.length].focus();
    } else if (e.key === "Tab") {
      close();
    } else {
      const i = items.filter(Boolean).findIndex((item) => item!.key?.toLowerCase() === e.key.toLowerCase());
      if (i < 0 || e.metaKey || e.ctrlKey || e.altKey) return;
      e.preventDefault();
      e.stopPropagation();
      buttons[i].click();
    }
  }
  function onPress(e: PointerEvent) {
    const target = e.target as Element;
    if (list.contains(target)) return;
    // The press on its own button only closes it; that button must not open it again.
    if (anchor.contains(target)) anchor.addEventListener("click", (c) => c.stopPropagation(), { capture: true, once: true });
    close();
  }
  list.addEventListener("keydown", onKey);
  document.addEventListener("pointerdown", onPress, true);
  anchor.setAttribute("aria-expanded", "true");

  let gone = false;
  function close() {
    if (gone) return;
    gone = true;
    document.removeEventListener("pointerdown", onPress, true);
    anchor.setAttribute("aria-expanded", "false");
    if (list.contains(document.activeElement)) (anchor as HTMLElement).focus?.({ preventScroll: true });
    list.classList.add("out");
    window.setTimeout(() => list.remove(), kit.reduced ? 0 : 120);
    onClose();
  }
  if (byHand) buttons[0]?.focus({ preventScroll: true });
  return { close };
}

/** A dialog inside the window. Everything it needs is in the markup it is given. */
export function openDialog(kit: Kit, title: string, html: string, onClose: () => void): Open & { box: HTMLElement } {
  const box = el(
    `<div class="d-over d-dialog-over"><div class="d-dialog" role="dialog" aria-label="${esc(title)}"><header><b>${esc(title)}</b><button type="button" class="d-tool" data-x aria-label="${kit.w("close")}">${icon("x", 16)}</button></header>${html}</div></div>`,
  );
  let gone = false;
  function close() {
    if (gone) return;
    gone = true;
    box.classList.add("out");
    window.setTimeout(() => box.remove(), kit.reduced ? 0 : 150);
    onClose();
  }
  box.addEventListener("click", (e) => {
    if (e.target === box || (e.target as Element).closest("[data-x]")) close();
  });
  kit.layer.append(box);
  box.querySelector<HTMLElement>("[data-x]")?.focus({ preventScroll: true });
  return { close, box };
}

/** One line at a time, at the foot of the window, with a way back where there is one. */
export function createToast(layer: HTMLElement, undoWord: () => string) {
  let now: HTMLElement | null = null;
  let timer = 0;
  return (text: string, undo?: () => void) => {
    window.clearTimeout(timer);
    now?.remove();
    const line = el(`<div class="d-toast" role="status"><span>${esc(text)}</span>${undo ? `<button type="button">${undoWord()}</button>` : ""}</div>`);
    const go = () => {
      line.classList.add("out");
      window.setTimeout(() => line.remove(), 200);
    };
    line.querySelector("button")?.addEventListener("click", () => {
      window.clearTimeout(timer);
      go();
      undo?.();
    });
    layer.append(line);
    now = line;
    timer = window.setTimeout(go, undo ? 5200 : 2800);
  };
}
