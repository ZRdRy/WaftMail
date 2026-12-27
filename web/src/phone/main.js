// Starts the demo: a made-up mailbox in the app's own look. Nothing in here talks to a server.

import { boxesPage } from "./boxes.js";
import { $, isEmbedded, root, tell } from "./dom.js";
import { Stage } from "./gestures.js";
import { Kbd } from "./keyboard.js";
import { listPage } from "./list.js";
import { barLight, Theme } from "./look.js";
import { wait } from "./motion.js";
import { Island } from "./notices.js";
import { Nav } from "./pages.js";
import { setLang, setTheme, show, skipOpening, start, tap } from "./show.js";
import "./reader-acts.js";

const asked = new URLSearchParams(location.search);

/** On a computer the device shrinks until it fits the window. */
function fit() {
  if (!root.classList.contains("desk")) return;
  const link = innerWidth < 760 ? 44 : 0;
  const k = Math.min(1, (innerHeight - link - 48) / 898);
  Stage.scale = k;
  const d = $(".device");
  d.style.transform = k === 1 ? "" : `scale(${k})`;
  d.style.margin = k === 1 ? "" : `${(898 * (k - 1)) / 2}px ${(426 * (k - 1)) / 2}px`;
}

fit();
addEventListener("resize", fit);
Theme.mode = asked.get("theme") || (isEmbedded ? "light" : "auto");
Theme.init();
Island.init();
Kbd.init();
Nav.init();
Nav.reset([boxesPage(), listPage("inbox")]);

window.waftTry = { start, show, tap, setLang, setTheme };

if (asked.has("on")) skipOpening();
else {
  barLight(true);
  if (!isEmbedded) wait(700).then(start);
}
tell("ready");
