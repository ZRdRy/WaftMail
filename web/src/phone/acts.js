// Anything with data-act runs the action of that name; each part of the app adds its own.

import { $, app, tell } from "./dom.js";
import { Spring } from "./motion.js";
import { Nav } from "./pages.js";
import { Sheets, topSheet } from "./sheets.js";

export const Acts = {
  back: () => Nav.pop(),
  "sheet-close": (b) => {
    (Sheets.find((x) => x.el.contains(b)) || topSheet())?.close();
  },
};

app.addEventListener("click", (e) => {
  const b = e.target.closest("[data-act]");
  if (!b || b.disabled) return;
  Acts[b.dataset.act]?.(b, e);
});

// Things that can be pressed but aren't buttons answer the keyboard too.
app.addEventListener("keydown", (e) => {
  if ((e.key !== "Enter" && e.key !== " ") || !e.target.matches("[role=button]")) return;
  e.preventDefault();
  e.target.click();
});

// The top of the screen scrolls back up.
$(".sb-hit").addEventListener("click", () => {
  const sc = Sheets.length ? $(".s-scroll", topSheet().el) : Nav.top?.sc;
  if (!sc) return;
  new Spring((y) => (sc.scrollTop = y), sc.scrollTop).to(0, { response: 0.5 });
});

/** Only says so: the visitor's own clipboard is left alone. */
export const copied = () => tell("copied");
