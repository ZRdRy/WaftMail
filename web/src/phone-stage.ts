import type { Lang } from "./i18n";
import { createTries } from "./tries";

// The phone on the page. What runs behind its glass is the demo at /try/, in a frame of its
// own; this file scales it to fit, starts it when it comes into view, and passes the page's
// "show me" buttons on to it.

const SCREEN = { w: 402, h: 874 };

/** What the demo page offers to the page around it. */
interface PhoneDemo {
  start(): void;
  show(name: string): void;
  tap(x: number, y: number): void;
  setLang(lang: Lang): void;
}

interface PhoneStageOptions {
  lang(): Lang;
  reducedMotion: boolean;
  /** Mouse and keyboard: the phone runs right here. On a touch screen it opens full screen instead. */
  live: boolean;
  onMove(kind: "sent" | "moved", at: DOMRect): void;
}

export function createPhoneStage(options: PhoneStageOptions) {
  const stage = document.querySelector<HTMLElement>("[data-phone]");
  const glass = stage?.querySelector<HTMLElement>(".glass");
  const cover = stage?.querySelector<HTMLAnchorElement>("[data-phone-cover]");
  if (!stage || !glass || !cover) return null;

  let frame: HTMLIFrameElement | null = null;
  let ready = false;
  let started = false;
  let inView = false;
  /** Asked for before the demo was there to be asked. */
  let pending: ((demo: PhoneDemo) => void)[] = [];

  const demo = () => (frame?.contentWindow as (Window & { waftTry?: PhoneDemo }) | null)?.waftTry ?? null;

  function ask(fn: (demo: PhoneDemo) => void) {
    const d = ready ? demo() : null;
    if (d) fn(d);
    else pending.push(fn);
  }

  const fit = () => stage.style.setProperty("--k", String(glass.clientWidth / SCREEN.w));
  fit();
  new ResizeObserver(fit).observe(glass);

  function load() {
    if (frame) return;
    frame = document.createElement("iframe");
    frame.src = `/try/?embed=1&lang=${options.lang()}`;
    frame.width = String(SCREEN.w);
    frame.height = String(SCREEN.h);
    frame.title = cover!.getAttribute("aria-label") ?? "Waft";
    frame.tabIndex = -1;
    glass!.prepend(frame);
  }

  function start() {
    if (started) return;
    started = true;
    ask((d) => d.start());
  }

  window.addEventListener("message", (e) => {
    if (e.origin !== location.origin || !frame || e.source !== frame.contentWindow) return;
    const data = e.data as { from?: string; type?: string };
    if (data?.from !== "waft-try") return;
    if (data.type === "ready") {
      ready = true;
      const d = demo();
      if (!d) return;
      stage.classList.add("on");
      pending.splice(0).forEach((fn) => fn(d));
      return;
    }
    if (data.type === "touched") tries.light(null);
    if (data.type === "sent") options.onMove("sent", stage.getBoundingClientRect());
    if (data.type === "archived" || data.type === "deleted") options.onMove("moved", stage.getBoundingClientRect());
  });

  // Loaded a little before it is needed, started once it can be seen.
  new IntersectionObserver((entries) => entries[0].isIntersecting && load(), { rootMargin: "120% 0px" }).observe(stage);
  new IntersectionObserver(
    (entries) => {
      inView = entries[0].isIntersecting;
      if (inView) start();
    },
    { threshold: 0.45 },
  ).observe(stage);

  // ---- the cover: until it is pressed, the wheel belongs to the page ----------
  let leave = 0;
  cover.addEventListener("click", (e) => {
    if (!options.live || !ready || e.metaKey || e.ctrlKey || e.shiftKey) return;
    e.preventDefault();
    const box = glass.getBoundingClientRect();
    const k = box.width / SCREEN.w;
    // From the keyboard there is no point to press: hand over the focus instead.
    const pressed = e.detail > 0;
    hold();
    if (pressed) ask((d) => d.tap((e.clientX - box.left) / k, (e.clientY - box.top) / k));
    else frame?.contentWindow?.focus();
  });
  function hold() {
    window.clearTimeout(leave);
    stage!.classList.add("held");
    if (frame) frame.tabIndex = 0;
  }
  function letGo() {
    stage!.classList.remove("held");
    if (frame) frame.tabIndex = -1;
  }
  stage.addEventListener("pointerenter", () => window.clearTimeout(leave));
  stage.addEventListener("pointerleave", () => {
    window.clearTimeout(leave);
    leave = window.setTimeout(letGo, 700);
  });
  document.addEventListener("pointerdown", (e) => {
    if (!stage.contains(e.target as Node)) letGo();
  });

  // ---- "show me" -------------------------------------------------------------
  const tries = createTries("phone", (name) => {
    load();
    start();
    ask((d) => d.show(name));
    if (!inView) stage.scrollIntoView({ behavior: options.reducedMotion ? "auto" : "smooth", block: "center" });
  });

  return {
    setLang(lang: Lang) {
      if (frame) frame.title = cover.getAttribute("aria-label") ?? "Waft";
      if (frame) ask((d) => d.setLang(lang));
    },
  };
}
