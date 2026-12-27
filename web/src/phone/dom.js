// Small helpers: finding and building elements, icons, sender pictures, and word to the page around the phone.

import { ICONS } from "./icons.js";

export const $ = (s, r = document) => r.querySelector(s);
export const $$ = (s, r = document) => [...r.querySelectorAll(s)];
export const esc = (s) =>
  String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
export const el = (html) => {
  const t = document.createElement("template");
  t.innerHTML = html.trim();
  return t.content.firstElementChild;
};
export const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
export const mix = (a, b, t) => a + (b - a) * t;
export const icon = (name, cls = "") =>
  `<svg class="i ${cls}" viewBox="0 0 24 24" aria-hidden="true">${ICONS[name] || ""}</svg>`;

export const app = $("#app");
export const W = () => app.clientWidth;
export const H = () => app.clientHeight;

export const root = document.documentElement;
/** Fills the screen of a real phone and uses that phone's own keyboard. */
export const isPhone = () => root.classList.contains("phone");
/** Inside the main page, which draws the device around it. */
export const isEmbedded = root.classList.contains("embed");

export const tell = (type, more) => {
  if (parent !== window) parent.postMessage({ from: "waft-try", type, ...more }, location.origin);
};

/** One of seven tints for a sender's picture, always the same for one address. */
const toneOf = (key) => Math.abs([...String(key)].reduce((h, c) => (h * 31 + c.charCodeAt(0)) | 0, 0)) % 7;
const initials = (name) =>
  /^[\x20-\x7e\u00c0-\u024f]/.test(name)
    ? name
        .split(/\s+/)
        .slice(0, 2)
        .map((w) => w[0])
        .join("")
        .toUpperCase()
    : [...name][0];
export const avatar = (name, email = name, cls = "") =>
  `<span class="ava t${toneOf(email)} ${cls}" aria-hidden="true">${esc(initials(name || "?"))}</span>`;
