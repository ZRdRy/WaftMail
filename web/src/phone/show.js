// "Show me": the phone performs one of its features by itself, with a fingertip to follow. Whoever touches
// the phone meanwhile takes over at once.

import { boxesPage } from "./boxes.js";
import { Compose } from "./compose.js";
import { Accounts } from "./data.zh.js";
import { $, $$, app, clamp, el, H, isEmbedded, mix, tell } from "./dom.js";
import { topLayer } from "./focus.js";
import { rectOf, Stage } from "./gestures.js";
import { FIELD, Kbd } from "./keyboard.js";
import { goHome, Launch } from "./launch.js";
import { codeArrives, listPage } from "./list.js";
import { barLight, Theme } from "./look.js";
import { Bus, restore, Scope, setThreads, Threads } from "./mailbox.js";
import { Menu } from "./menu.js";
import { Motion, Spring, wait } from "./motion.js";
import { Island, Toast } from "./notices.js";
import { Nav } from "./pages.js";
import { Sheets } from "./sheets.js";
import { clearPick } from "./words.js";

/** Changes when a new show begins or somebody takes over; whatever still runs for an older one stops. */
let run = 0;
const Stopped = Symbol();
const go = async (n, ms = 0) => {
  await wait(ms);
  if (n !== run) throw Stopped;
};

const point = (n, kx = 0.5, ky = 0.5) => {
  const r = rectOf(n);
  return [r.x + r.w * kx, r.y + r.h * ky];
};
/** From the phone's own points to the browser window. */
const toWindow = (x, y) => {
  const r = app.getBoundingClientRect();
  return [r.left + x * Stage.scale, r.top + y * Stage.scale];
};

/** What `find` finds in front, once it is there: it may still be on its way in. */
async function seen(n, find) {
  for (let i = 0; i < 20; i++) {
    const node = $(find, topLayer() || Nav.top.el);
    if (node) return node;
    await go(n, 50);
  }
  throw Stopped;
}

const Finger = {
  node: null,
  x: 0,
  y: 0,
  /** What a drag is holding right now. */
  held: null,
  make() {
    if (this.node) return;
    this.node = el(`<span class="finger" aria-hidden="true"><i></i></span>`);
    app.append(this.node);
  },
  place(x, y) {
    this.x = x;
    this.y = y;
    this.node.style.transform = `translate3d(${x}px,${y}px,0)`;
  },
  send(type, node = this.held) {
    const [clientX, clientY] = toWindow(this.x, this.y);
    node.dispatchEvent(
      new PointerEvent(type, {
        bubbles: true,
        cancelable: true,
        isPrimary: true,
        pointerId: 77,
        pointerType: "touch",
        clientX,
        clientY,
      }),
    );
  },
  /** Glides to a point; the first time it comes in from a little below. */
  async to(n, x, y, ms = 320) {
    this.make();
    if (!this.node.classList.contains("here")) {
      this.place(x + 26, y + 60);
      this.node.classList.add("here");
    }
    await this.glide(n, x, y, ms);
  },
  glide(n, x, y, ms) {
    if (Motion.reduced) ms = 0;
    const x0 = this.x;
    const y0 = this.y;
    const t0 = performance.now();
    return new Promise((done, stop) => {
      const step = (now) => {
        if (n !== run) return stop(Stopped);
        const k = ms ? clamp((now - t0) / ms, 0, 1) : 1;
        const e = k < 0.5 ? 4 * k ** 3 : 1 - (-2 * k + 2) ** 3 / 2;
        this.place(mix(x0, x, e), mix(y0, y, e));
        if (this.held) this.send("pointermove");
        k < 1 ? requestAnimationFrame(step) : done();
      };
      requestAnimationFrame(step);
    });
  },
  /** Goes to what `find` finds in front and presses it, the way a visitor would. */
  async tap(n, find) {
    await this.to(n, ...point(await seen(n, find)));
    this.node.classList.add("down");
    await go(n, 110);
    this.node.classList.remove("down");
    $(find, topLayer() || Nav.top.el)?.click();
  },
  press(node) {
    this.node.classList.add("down");
    this.held = node;
    this.send("pointerdown");
  },
  lift() {
    if (!this.held) return;
    this.send("pointerup");
    this.held = null;
    this.node.classList.remove("down");
  },
  off() {
    this.lift();
    this.node?.classList.remove("here", "down");
  },
};

/** Puts away whatever stands in front, and goes back to the inbox. */
async function toInbox(n) {
  if (!Accounts.length || Launch.welcome) goHome();
  Menu.close(true);
  clearPick();
  Toast.hide();
  Island.hide();
  const busy = Sheets.length > 0 || !!topLayer();
  Compose.cur?.byShow && Compose.cur.forget();
  [...Sheets].reverse().forEach((s) => s.close({ force: true }));
  $$("#over > .layer").forEach((l) => l._close && l.style.pointerEvents !== "none" && l._close());
  Kbd.hide();
  if (busy) await go(n, 260);
  if (Scope.acct !== "all") Scope.acct = "all";
  if (Nav.top.name !== "inbox") {
    if (Nav.stack.some((p) => p.name === "inbox")) Nav.popTo("inbox");
    else if (Nav.top.name === "boxes") Nav.push(listPage("inbox"));
    else Nav.reset([boxesPage(), listPage("inbox")]);
    await go(n, 400);
  }
  const p = Nav.top;
  p.setPicking(false);
  p.scope.cat = "all";
  p.scope.only = "all";
  if (p.sc.scrollTop > 2) {
    new Spring((y) => (p.sc.scrollTop = y), p.sc.scrollTop).to(0, { response: 0.4 });
    await go(n, 300);
  }
  p.refresh();
  return p;
}

const rowOf = (id) => $(`.row[data-id="${id}"]`, Nav.top.el);

/** Makes sure a mail is there, then opens it from its row. */
async function openRow(n, id) {
  restore(id);
  await toInbox(n);
  Bus.emit();
  const row = rowOf(id);
  const { y, h } = rectOf(row);
  const low = H() - 150;
  if (y + h > low) {
    const sc = Nav.top.sc;
    new Spring((v) => (sc.scrollTop = v), sc.scrollTop).to(sc.scrollTop + y + h - low, { response: 0.4 });
    await go(n, 360);
  }
  await Finger.tap(n, `.row[data-id="${id}"] .row-main`);
  await go(n, 480);
  return Nav.top;
}

const Shows = {
  inbox: toInbox,
  async swipe(n) {
    restore("review");
    await toInbox(n);
    Bus.emit();
    const row = rowOf("review");
    const { x, y, w, h } = rectOf(row);
    await Finger.to(n, x + w * 0.76, y + h * 0.5, 360);
    Finger.press($(".row-main", row));
    await go(n, 90);
    await Finger.glide(n, x + w * 0.76 - 236, y + h * 0.5 + 3, 620);
    await go(n, 160);
    Finger.lift();
  },
  async code(n) {
    const p = await toInbox(n);
    setThreads(Threads.filter((t) => t.id !== "otp"));
    p.refresh();
    await go(n, 260);
    codeArrives(true);
    await go(n, 620);
    const copy = $(".is-copy", Island.node);
    await Finger.to(n, ...point(copy, 0.5, 0.62), 420);
    await go(n, 1500);
  },
  async translate(n) {
    await openRow(n, "lars");
    await Finger.tap(n, ".tr-bar button");
  },
  async flow(n) {
    restore("review");
    await toInbox(n);
    await Finger.tap(n, '[data-act="flow"]');
    await go(n, 520);
    // Half a drag and back: enough to see what right and left mean, and nothing is filed away.
    const { x, y, w, h } = rectOf(await seen(n, ".deck"));
    await Finger.to(n, x + w * 0.4, y + h * 0.62, 300);
    Finger.press($(".fcard.top .fc-b", app));
    await Finger.glide(n, x + w * 0.4 + 108, y + h * 0.6, 420);
    await go(n, 260);
    await Finger.glide(n, x + w * 0.4, y + h * 0.62, 360);
    Finger.lift();
  },
  async compose(n) {
    await openRow(n, "review");
    await Finger.tap(n, '[data-act="ai-reply"]');
    await go(n, 420);
    await Finger.tap(n, '.ai-opts [data-k="confirm"]');
    Finger.off();
    await go(n, 260);
    if (Compose.cur) Compose.cur.byShow = true;
  },
  async phish(n) {
    const p = await openRow(n, "phish");
    const card = $(".risk-card", p.el);
    await Finger.to(n, ...point(card, 0.86, 0.3), 360);
    card.animate([{ transform: "none" }, { transform: "scale(1.025)" }, { transform: "none" }], {
      duration: Motion.reduced ? 0 : 520,
      easing: "ease-in-out",
    });
    await go(n, 900);
  },
  async search(n) {
    await toInbox(n);
    await Finger.tap(n, '[data-act="search"]');
    Finger.off();
    await go(n, 240);
    const field = $(".sr-in input", Nav.top.el);
    for (const c of [..."发票"]) {
      field.value += c;
      field.dispatchEvent(new Event("input", { bubbles: true }));
      await go(n, 120);
    }
  },
  async dark() {
    switchTheme(Theme.dark ? "light" : "dark");
  },
};

/** The old look fades out over the new one. A view transition would do the same, but inside a frame it can
    take the whole tab down. */
function switchTheme(mode) {
  const was = Theme.dark;
  const old = Motion.reduced ? null : app.cloneNode(true);
  Theme.set(mode);
  if (!old || Theme.dark === was) return;
  $(".ghost")?.remove();
  old.classList.add("ghost");
  old.inert = true;
  app.after(old);
  const now = $$("*", app);
  $$("*", old).forEach((n, i) => {
    if (now[i].scrollTop || now[i].scrollLeft) n.scrollTo(now[i].scrollLeft, now[i].scrollTop);
    if (n.matches("input,textarea")) n.value = now[i].value;
  });
  old.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 340, easing: "ease-out", fill: "forwards" }).onfinish =
    () => old.remove();
}

let started = false;
/** Plays the opening once. */
export async function start() {
  if (started) return;
  started = true;
  await Launch.fly();
}

/** Loaded again, for the other language: no second opening. */
export function skipOpening() {
  started = true;
  Launch.off().remove();
  barLight(false);
}

export async function show(name) {
  const act = Shows[name];
  if (!act) return;
  const n = ++run;
  Finger.off();
  fresh = true;
  try {
    if (!started) await start();
    await go(n);
    await act(n);
  } catch (e) {
    if (e !== Stopped) throw e;
  } finally {
    if (n === run) Finger.off();
  }
}

// ---- somebody uses the phone ------------------------------------------------

/** Nobody has touched it since it was last left alone, or since a show. */
let fresh = true;
let used = 0;
function inUse() {
  run++;
  Finger.off();
  const now = performance.now();
  if (fresh || now - used > 20000) tell("touched");
  fresh = false;
  used = now;
}
for (const type of ["pointerdown", "keydown", "wheel"]) {
  addEventListener(type, (e) => e.isTrusted && inUse(), { capture: true, passive: true });
}

/** A press at a point of the glass, handed over by the page around the phone. */
export function tap(x, y) {
  inUse();
  const [clientX, clientY] = toWindow(x, y);
  const node = document.elementFromPoint(clientX, clientY);
  if (!node) return;
  const o = {
    bubbles: true,
    cancelable: true,
    isPrimary: true,
    pointerId: 78,
    pointerType: "mouse",
    clientX,
    clientY,
    detail: 1,
  };
  node.dispatchEvent(new PointerEvent("pointerdown", { ...o, buttons: 1 }));
  node.dispatchEvent(new PointerEvent("pointerup", o));
  const field = node.closest(`${FIELD},label`);
  const f = field?.matches("label") ? $("input,textarea", field) : field;
  if (f) Kbd.take(f);
  node.dispatchEvent(new MouseEvent("click", o));
}

/** The other language is another set of texts and mails: the page loads again, past the opening. */
export function setLang(lang) {
  const q = new URLSearchParams(location.search);
  q.set("lang", lang);
  if (started) q.set("on", "1");
  q.set("theme", Theme.mode);
  if (!isEmbedded) {
    try {
      localStorage.setItem("waft-lang", lang);
    } catch {
      // Private windows may refuse. The address carries the language as well.
    }
  }
  location.replace(`${location.pathname}?${q}`);
}

export const setTheme = (mode) => switchTheme(mode);
