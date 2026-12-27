// For people who use the keyboard: focus goes into whatever opens and back to where it was when that closes,
// Tab stays in the layer on top, and Escape takes one step back.

import { $, $$ } from "./dom.js";
import { Kbd } from "./keyboard.js";
import { Nav } from "./pages.js";

const CAN = "button:not([disabled]):not([tabindex='-1']),a[href],input,textarea,[contenteditable=true],[tabindex='0']";
const reachable = (r) =>
  $$(CAN, r).filter(
    (n) => !n.closest("[aria-hidden=true]") && n.checkVisibility({ visibilityProperty: true, opacityProperty: true }),
  );

export const Focus = {
  /** The last thing used was the keyboard. */
  keys: false,
  from: new WeakMap(),
  into(node) {
    this.from.set(node, document.activeElement);
    if (!this.keys) return;
    requestAnimationFrame(() => {
      if (!node.contains(document.activeElement)) reachable(node)[0]?.focus({ preventScroll: true });
    });
  },
  /** `node` is on its way out. */
  back(node) {
    if (!this.keys) return;
    const was = this.from.get(node);
    const next = was?.isConnected && was !== document.body ? was : reachable(topLayer() || Nav.top.el)[0];
    next?.focus({ preventScroll: true });
  },
};

/** What covers the page right now, if anything. A layer that can be left has a `_close`. */
export const topLayer = () =>
  [...$("#over").children].reverse().find((n) => n._close && n.style.pointerEvents !== "none");

function stepBack() {
  const layer = topLayer();
  if (layer) layer._close();
  else if ($(".findbar")) $(".findbar [data-x]").click();
  else if (Kbd.h > 40) Kbd.hide();
  else if (Nav.stack.length > 1) Nav.pop();
  else return false;
  return true;
}

addEventListener("pointerdown", () => (Focus.keys = false), true);
addEventListener(
  "keydown",
  (e) => {
    if (e.isComposing) return;
    if (e.key === "Tab" || e.key === "Enter" || e.key === " " || e.key.startsWith("Arrow")) Focus.keys = true;
    if (e.key === "Escape") {
      if (stepBack()) e.preventDefault();
      return;
    }
    const layer = topLayer();
    if (!layer) return;
    const list = reachable(layer);
    const at = list.indexOf(document.activeElement);
    const go = (i) => {
      e.preventDefault();
      list[(i + list.length) % list.length]?.focus({ preventScroll: true });
    };
    if (e.key === "Tab") {
      if (at < 0) go(e.shiftKey ? -1 : 0);
      else if (e.shiftKey ? at === 0 : at === list.length - 1) go(e.shiftKey ? -1 : 0);
    } else if (layer.classList.contains("menu-layer")) {
      if (e.key === "ArrowDown") go(at + 1);
      if (e.key === "ArrowUp") go(at < 0 ? -1 : at - 1);
    }
  },
  true,
);
