// The blue page Waft opens on. With mail in the mailbox the envelope flies off and the page follows it;
// without a mailbox the page stays and offers the way in.

import { addMailbox } from "./accounts.js";
import { boxesPage } from "./boxes.js";
import { Accounts, Labels, Letters, Tasks } from "./data.zh.js";
import { Dock } from "./dock.js";
import { $, el, H } from "./dom.js";
import { listPage } from "./list.js";
import { barLight } from "./look.js";
import { Scope, Seed, setThreads, setTodos } from "./mailbox.js";
import { Motion, Spring, wait } from "./motion.js";
import { Toast } from "./notices.js";
import { Nav } from "./pages.js";
import { waftArt } from "./rows.js";

const winds = [
  "M-20 210C70 170 160 178 240 196s120 10 190-20",
  "M-30 300c80-22 150-14 214-2",
  "M190 640c80-26 150-22 232-46",
  "M-20 720c120 30 220 8 300-14",
  "M250 120c60-18 110-12 170-24",
];

export const Launch = {
  /** The page brings it along, so it is there before this script is. */
  el: $(".welcome"),
  /** `welcome` adds the words and the buttons; `down` brings the page in from above. */
  show({ welcome = false, down = false } = {}) {
    this.el?.remove();
    const l = el(
      `<div class="layer welcome ${welcome ? "way" : ""}"><svg class="wl" viewBox="0 0 402 874" preserveAspectRatio="none" aria-hidden="true">${winds.map((d) => `<path d="${d}"/>`).join("")}</svg><div class="w-c"><div class="w-e">${waftArt("hero")}</div><b>Waft</b>${welcome ? `<p>让邮件轻一点</p>` : ""}</div>${welcome ? `<div class="w-b"><button class="btn" data-go>开始使用</button><button class="w-l" data-re>从备份恢复</button></div>` : ""}</div>`,
    );
    this.el = l;
    this.welcome = welcome;
    $("#over").append(l);
    Nav.root.inert = true;
    barLight(true);
    if (down)
      new Spring((y) => (l.style.transform = y ? `translate3d(0,${y}px,0)` : ""), -H())
        .set(-H() * 1.2)
        .to(0, { response: 0.6 });
    if (!welcome) return;
    $("[data-go]", l).onclick = () => addMailbox({ first: true });
    $("[data-re]", l).onclick = bringBack;
  },
  off() {
    const l = this.el;
    this.el = null;
    this.welcome = false;
    Nav.root.inert = false;
    l.style.pointerEvents = "none";
    return l;
  },
  /** Resolves when the inbox is in sight. */
  async fly() {
    if (!this.el) return;
    if (Motion.reduced) return this.fade();
    const l = this.off();
    $(".w-e", l).animate([{ transform: "none" }, { transform: "translate(330px,-300px) rotate(-20deg) scale(.6)" }], {
      duration: 450,
      easing: "cubic-bezier(.3,0,.8,.5)",
      fill: "forwards",
    });
    await wait(120);
    new Spring((y) => (l.style.transform = `translate3d(0,${y}px,0)`), 0).to(-H() * 1.2, {
      response: 0.6,
      done: () => l.remove(),
    });
    await wait(180);
    barLight(false);
    await wait(240);
  },
  async fade() {
    if (!this.el) return;
    const l = this.off();
    barLight(false);
    l.style.transition = "opacity .25s";
    l.style.opacity = 0;
    await wait(250);
    l.remove();
  },
};

/** The mailbox as it was when the demo opened. */
export function goHome() {
  Accounts.splice(0, Accounts.length, ...structuredClone(Seed.accts));
  Labels.splice(0, Labels.length, ...structuredClone(Seed.labels));
  setThreads(structuredClone(Letters));
  setTodos(structuredClone(Tasks));
  Scope.acct = "all";
  Dock.list = [];
  Nav.reset([boxesPage(), listPage("inbox")]);
  Launch.fade();
}

/** Restoring from a backup, when there is no mailbox left. */
export function bringBack() {
  goHome();
  Toast.show(`已恢复 ${Accounts.length} 个邮箱`, { icon: "cloud-download" });
}

/** The last mailbox is gone: back to where one begins. */
export const startOver = () => Launch.show({ welcome: true, down: true });
