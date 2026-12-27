import "./policy.css";

// The policy reads fully without this script. It adds the switch between the two languages and
// marks the section being read in the contents.

const root = document.documentElement;
const toggle = document.querySelector<HTMLButtonElement>("[data-lang-toggle]")!;
const shown = () => (root.lang.toLowerCase().startsWith("zh") ? "zh" : "en");

function show(next: "zh" | "en") {
  root.lang = next === "zh" ? "zh-CN" : "en";
  document.title = next === "zh" ? "隐私政策 · Waft" : "Privacy Policy · Waft";
  toggle.textContent = next === "zh" ? "EN" : "中文";
  toggle.setAttribute("aria-label", next === "zh" ? "Switch to English" : "切换到中文");
  mark();
}

toggle.addEventListener("click", () => {
  const next = shown() === "zh" ? "en" : "zh";
  // Stay in the section being read: both languages have the same ones.
  const here = reading?.id.replace(/^\w+/, next);
  try {
    localStorage.setItem("waft-lang", next);
  } catch {
    /* private mode: the choice simply does not persist */
  }
  history.replaceState(null, "", location.pathname + location.search);
  show(next);
  if (here && window.scrollY > 300) document.getElementById(here)?.scrollIntoView();
});

window.addEventListener("hashchange", () => {
  const asked = /^#(zh|en)\b/.exec(location.hash)?.[1] as "zh" | "en" | undefined;
  if (asked && asked !== shown()) {
    show(asked);
    document.querySelector(location.hash)?.scrollIntoView();
  }
});

const sections = Array.from(document.querySelectorAll<HTMLElement>("article section"));
let reading: HTMLElement | null = null;

function mark() {
  const mine = sections.filter((el) => el.id.startsWith(shown()));
  const atEnd = window.innerHeight + window.scrollY >= root.scrollHeight - 4;
  reading = atEnd ? mine[mine.length - 1] : mine[0];
  if (!atEnd) for (const el of mine) if (el.getBoundingClientRect().top < window.innerHeight * 0.3) reading = el;
  document.querySelectorAll<HTMLAnchorElement>(".toc a").forEach((link) => {
    if (link.hash === `#${reading?.id}`) link.setAttribute("aria-current", "true");
    else link.removeAttribute("aria-current");
  });
}

let waiting = false;
window.addEventListener(
  "scroll",
  () => {
    if (waiting) return;
    waiting = true;
    requestAnimationFrame(() => {
      waiting = false;
      mark();
    });
  },
  { passive: true },
);

toggle.hidden = false;
show(shown());
