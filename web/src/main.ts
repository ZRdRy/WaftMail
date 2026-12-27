import "@fontsource/spectral/latin-300.css";
import "@fontsource/spectral/latin-300-italic.css";
import "@fontsource/spectral/latin-400.css";
import "@fontsource/spectral/latin-500.css";
import "@fontsource/spectral/latin-600.css";
import "@fontsource/fragment-mono/latin-400.css";
import "./styles.css";

import { createDeskStage } from "./desk-stage";
import { PHONE_APPS, detectOs, initDownloads, isPhone } from "./download";
import { initI18n, lang, onLang, t } from "./i18n";
import { createLetterReader } from "./letter";
import { createPhoneStage } from "./phone-stage";
import { createScene, type SceneHandle } from "./scene";

const root = document.documentElement;
const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

initI18n();

// ---- Download: one press starts the right installer -------------------------
const os = detectOs();
const paintDownloadLabels = () => {
  const store = isPhone(os) && !!PHONE_APPS[os];
  document.querySelectorAll<HTMLElement>("[data-download-label]").forEach((el) => {
    el.textContent = t(`dl.${store ? "store" : "cta"}.${os}`);
  });
};
paintDownloadLabels();
initDownloads(os);
// On a phone the first button already is the phone app's.
if (isPhone(os)) document.querySelector("[data-phone-link]")?.remove();

// ---- The letter -------------------------------------------------------------
let scene: SceneHandle | null = null;
const reader = createLetterReader({
  from: () => scene?.sheetRect() ?? null,
  onShown: () => scene?.setSheetVisible(false),
  onHidden: () => scene?.closeLetter(),
});

// ---- The sky ----------------------------------------------------------------
const canvas = document.getElementById("sky") as HTMLCanvasElement;
scene = createScene(canvas, {
  reducedMotion,
  onLetterOut: () => reader.open(),
  onReady: () => {
    root.classList.add("sky-on");
    whenIdle(bringRest);
  },
});
if (!scene) {
  root.classList.add("no-webgl");
  whenIdle(bringRest);
}

// The sheet in the scene is drawn on a canvas, which waits for neither a font nor a picture by itself.
function inkSheet() {
  if (!scene || !("fonts" in document)) return;
  const words = ["letter.hi", "letter.p1", "letter.p2", "letter.p3", "letter.p4"].map(t).join("");
  const faces = lang() === "en" ? ['400 18px "Spectral"', '500 18px "Spectral"'] : ['500 18px "Spectral"', '500 18px "Waft Kai"'];
  Promise.all([reader.stamped, ...faces.map((face) => document.fonts.load(face, words))])
    .then(() => {
      const copy = reader.copy();
      if (copy) scene?.setLetter(copy);
    })
    .catch(() => undefined);
}
inkSheet();
if (scene && "fonts" in document) document.fonts.ready.then(() => scene?.relayout());

document.querySelector("[data-open-letter]")?.addEventListener("click", () => {
  // With no scene there is no envelope to draw it from: the letter simply appears.
  if (scene) scene.openLetter();
  else reader.open();
});

// ---- The desktop window ------------------------------------------------------
/** Something was sent or put away in a demo: the sky feels it. */
function stir(kind: "sent" | "moved", at: DOMRect) {
  if (kind === "sent") scene?.sendOff();
  scene?.breeze(at.left + at.width / 2, at.top + at.height / 2, kind === "sent" ? 0.8 : 0.45);
}
const desk = createDeskStage({ lang, reducedMotion, os, onMove: stir });

function whenIdle(run: () => void) {
  if ("requestIdleCallback" in window) window.requestIdleCallback(run, { timeout: 1200 });
  else setTimeout(run, 300);
}
/** What the first screen can do without: fetched once the sky is up and the browser has a moment. */
function bringRest() {
  void desk?.load();
  // Chinese characters that src/fonts/waft-serif.woff2 lacks come from here. None should.
  import("@fontsource-variable/noto-serif-sc/wght.css");
}

// On a narrow screen the lines of the letter break differently, so its sheet is drawn again.
let sheetWidth = window.innerWidth;
window.addEventListener("resize", () => {
  if (window.innerWidth === sheetWidth) return;
  sheetWidth = window.innerWidth;
  inkSheet();
});

// ---- The phone --------------------------------------------------------------
const phone = createPhoneStage({
  lang,
  reducedMotion,
  live: !isPhone(os) && window.matchMedia("(hover: hover) and (pointer: fine)").matches,
  onMove: stir,
});

// ---- Language ---------------------------------------------------------------
onLang((l) => {
  paintDownloadLabels();
  desk?.refresh();
  phone?.setLang(l);
  inkSheet();
  scene?.relayout();
});

// ---- Reveal on scroll -------------------------------------------------------
const reveals = document.querySelectorAll<HTMLElement>(".reveal");
if ("IntersectionObserver" in window && !reducedMotion) {
  const seen = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        entry.target.classList.add("in");
        seen.unobserve(entry.target);
      }
    },
    { rootMargin: "0px 0px -10% 0px", threshold: 0.1 },
  );
  reveals.forEach((el) => seen.observe(el));
} else {
  reveals.forEach((el) => el.classList.add("in"));
}

// ---- In-page links ----------------------------------------------------------
document.addEventListener("click", (e) => {
  const a = (e.target as Element).closest<HTMLAnchorElement>('a[href^="#"]');
  if (!a) return;
  const href = a.getAttribute("href")!;
  const target = document.querySelector<HTMLElement>(href);
  if (!target) return;
  e.preventDefault();
  const go = () => {
    target.scrollIntoView({ behavior: reducedMotion ? "auto" : "smooth", block: "start" });
    history.replaceState(null, "", href);
  };
  // A link inside the open letter puts the letter away first.
  if (reader.isOpen()) void reader.close().then(go);
  else go();
});
