import type { Desk } from "./desk/desk";
import type { Os } from "./download";
import type { Lang } from "./i18n";
import { createTries } from "./tries";

// The desktop window on the page. The window is a small app of its own in src/desk; this file
// fetches it, tells it when it can be seen, and passes the page's “show me” buttons on to it.

interface DeskStageOptions {
  lang(): Lang;
  reducedMotion: boolean;
  os: Os;
  onMove(kind: "sent" | "moved", at: DOMRect): void;
}

export function createDeskStage({ lang, reducedMotion, os, onMove }: DeskStageOptions) {
  const box = document.querySelector<HTMLElement>("[data-desk]");
  const section = box?.closest("section");
  if (!box || !section) return null;

  let desk: Desk | null = null;
  let coming: Promise<void> | null = null;
  let inView = false;
  /** Pressed before the window was there. */
  let asked: [string, Element] | null = null;

  const tries = createTries("desk", (name, button) => {
    void load();
    if (desk) desk.play(name, button);
    else asked = [name, button];
    bringUp(button);
  });

  /** Brings the whole window up when much of it is still out of sight, with its buttons beside or above it. */
  function bringUp(button: Element) {
    const r = box!.getBoundingClientRect();
    if (Math.min(r.bottom, window.innerHeight) - Math.max(r.top, 0) > r.height * 0.8) return;
    const above = button.getBoundingClientRect().bottom <= r.top;
    ((above && tries.list) || section!).scrollIntoView({ behavior: reducedMotion ? "auto" : "smooth", block: "start" });
  }

  /** It sits a screen further down, so the opening does not wait for it. */
  const load = () =>
    (coming ??= import("./desk/desk")
      .then(({ createDesk }) => {
        desk = createDesk(box, {
          lang,
          reducedMotion,
          os,
          onMove: (kind) => onMove(kind, box.getBoundingClientRect()),
          onTaken: () => tries.light(null),
        });
        if (inView) desk.arrive();
        if (asked) desk.play(...asked);
      })
      .catch(() => void (coming = null)));

  new IntersectionObserver(
    ([entry]) => {
      inView = entry.isIntersecting;
      if (!inView) return;
      void load();
      desk?.arrive();
    },
    { threshold: 0.45 },
  ).observe(box);

  document.querySelector("[data-desk-big]")?.addEventListener("click", () => desk?.enlarge());

  return { load, refresh: () => desk?.refresh() };
}
