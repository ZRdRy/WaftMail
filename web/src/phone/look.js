// Light and dark.

import { $, app, tell } from "./dom.js";

export const Theme = {
  /** "light", "dark", or "auto" to follow the computer or phone. */
  mode: "auto",
  mq: matchMedia("(prefers-color-scheme: dark)"),
  get dark() {
    return this.mode === "dark" || (this.mode === "auto" && this.mq.matches);
  },
  set(m) {
    this.mode = m;
    this.apply();
  },
  apply() {
    const t = this.dark ? "dark" : "light";
    app.dataset.theme = t;
    $(".stage").dataset.theme = t;
    $('meta[name="theme-color"]').content = this.dark ? "#142c69" : "#cfe9ff";
    tell("theme", { dark: this.dark });
  },
  init() {
    this.mq.addEventListener("change", () => this.apply());
    this.apply();
  },
};

/** White status and home bars, over dark pictures. */
export const barLight = (on) => {
  $(".statusbar").classList.toggle("light", on);
  $(".homebar").classList.toggle("light", on);
};
