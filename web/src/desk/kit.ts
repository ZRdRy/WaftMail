import type { Lang } from "../i18n";
import { NOW, when, type Two } from "./data";
import { icon, type IconName } from "./icons";
import type { Word } from "./words";

/** What the window lends to the panels that open inside it. */
export interface Kit {
  /** Panels are added here, above the three panes. */
  layer: HTMLElement;
  reduced: boolean;
  lang(): Lang;
  two(text: Two): string;
  w(word: Word): string;
  toast(text: string, undo?: () => void): void;
  /** Tells whether the visitor has taken over, or another show begun, since it was asked for. */
  alive(): () => boolean;
}

export const esc = (s: string) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
export const plain = (html: string) => html.replace(/<style[\s\S]*?<\/style>/g, "").replace(/<[^>]+>/g, " ").replace(/\s+/g, " ").trim();
export const pause = (ms: number) => new Promise<void>((done) => window.setTimeout(done, ms));

/** Text with line breaks, as paragraphs. */
export const paragraphs = (text: string) =>
  text
    .split(/\n{2,}/)
    .map((p) => `<p>${esc(p).replace(/\n/g, "<br>")}</p>`)
    .join("");

/** Parses one element out of a string of our own markup. */
export function el<T extends HTMLElement = HTMLElement>(html: string): T {
  const box = document.createElement("template");
  box.innerHTML = html.trim();
  return box.content.firstElementChild as T;
}

// The same seven quiet tints the app gives its avatars, picked by name.
const TINTS = 7;
export function avatar(name: string) {
  let sum = 0;
  for (const c of name) sum = (sum * 31 + c.codePointAt(0)!) >>> 0;
  return `<span class="d-ava t${sum % TINTS}" aria-hidden="true">${esc([...name][0].toUpperCase())}</span>`;
}

export const tool = (name: IconName, act: string, label: string, extra = "") =>
  `<button type="button" class="d-tool" data-do="${act}" aria-label="${esc(label)}" title="${esc(label)}" ${extra}>${icon(name, 16)}</button>`;

const pad = (n: number) => String(n).padStart(2, "0");
const daysAgo = (d: Date) =>
  Math.round((new Date(NOW.getFullYear(), NOW.getMonth(), NOW.getDate()).getTime() - new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()) / 864e5);

export function group(at: string): "today" | "yesterday" | "earlier" {
  const n = daysAgo(when(at));
  return n <= 0 ? "today" : n === 1 ? "yesterday" : "earlier";
}

const day = (d: Date, lang: Lang) =>
  lang === "zh" ? `${d.getMonth() + 1}月${d.getDate()}日` : d.toLocaleDateString("en-GB", { day: "numeric", month: "short" });

export function shortTime(at: string, lang: Lang) {
  const d = when(at);
  const n = daysAgo(d);
  if (n <= 0) return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  if (n === 1) return lang === "zh" ? "昨天" : "Yesterday";
  return day(d, lang);
}

export function fullTime(at: string, lang: Lang) {
  const d = when(at);
  return `${day(d, lang)} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}
