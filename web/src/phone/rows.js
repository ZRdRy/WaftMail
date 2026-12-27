// Rows of a mail list, and lists that change in place: new rows open up, old ones fold away.

import { futureTime, shortTime } from "./dates.zh.js";
import { $, $$, avatar, clamp, el, esc, icon } from "./dom.js";
import { attOf, label } from "./mailbox.js";
import { Spring } from "./motion.js";

/** Waft's envelope, for empty lists and for fetching mail. */
export const waftArt = (cls = "") =>
  `<svg class="waft ${cls}" viewBox="0 0 120 96"><g class="env"><path class="p" d="M18 31c1-7 5-11 12-12l58-8c8-1 14 4 14 12l-1 38c0 7-5 12-12 13l-60 7c-7 1-13-4-13-11z"/><path class="f" d="M19 28 53 51c5 4 10 3 14-1L101 19"/></g><path class="w w1" d="M16 88c13 5 25 3 38-4"/><path class="w w2" d="M4 44h9M0 58h13"/></svg>`;

export const blank = ([a, b], ic = "") =>
  `<div class="blank">${ic || waftArt()}<b>${a}</b>${b ? `<p>${b}</p>` : ""}</div>`;

export function rowParts(t, scope = {}) {
  const outbox = t.box === "sent" || t.box === "drafts";
  const who = outbox ? (t.box === "drafts" ? t.draftTo.join("、") || "还没有收件人" : `发给 ${t.from}`) : t.from;
  const marks = `${t.risk === "high" ? `<span class="risk">${icon("shield-alert")}</span>` : ""}${t.replied ? icon("reply") : ""}`;
  const atts = attOf(t);
  const photos = t.msgs.find((m) => m.photos);
  const chips = [];
  if (t.otp)
    chips.push(
      `<span class="chip code num">${t.otp.slice(0, 3)} ${t.otp.slice(3)}<button data-act="copy-otp" data-id="${t.id}">复制</button></span>`,
    );
  if (t.failed)
    chips.push(`<span class="chip lab" style="--c:#dc2626">${icon("circle-alert")}投递失败，已存草稿</span>`);
  if (t.wake) chips.push(`<span class="chip lab" style="--c:#d97706">${icon("clock")}${futureTime(t.wake)}</span>`);
  if (atts[0])
    chips.push(
      `<span class="chip">${icon("paperclip")}<span class="ell">${esc(atts[0].n)}</span></span>${atts.length > 1 ? `<span class="chip">+${atts.length - 1}</span>` : ""}`,
    );
  if (photos) chips.push(`<span class="chip">${icon("image")}${photos.photos} 张照片</span>`);
  t.labels.forEach(
    (l) =>
      scope.box !== `l:${l}` &&
      chips.push(`<span class="chip lab" style="--c:${label(l).color}">${label(l).name}</span>`),
  );
  return {
    cls: `row ${t.unread ? "unread" : ""}`,
    say: `${t.unread ? "未读，" : ""}${who}，${t.subject || "（无主题）"}，${shortTime(t.at)}`,
    inner: `<span class="check">${icon("check")}</span><span class="udot"></span><div class="row-in">${avatar(t.from, t.email)}<div class="row-main">
      <div class="l1"><span class="from ell">${esc(who)}</span>${t.msgs.length > 1 && !outbox ? `<span class="cnt num">${t.msgs.length}</span>` : ""}<span class="marks">${marks}${t.star ? `<span class="star">${icon("star", "fill")}</span>` : ""}</span><span class="time num">${shortTime(t.at)}</span></div>
      <div class="l2 ell">${esc(t.subject || "（无主题）")}</div><div class="l3" data-sub="${esc(t.subject)}">${esc(t.preview)}</div>${chips.length ? `<div class="chips">${chips.join("")}</div>` : ""}</div></div>`,
  };
}

export class LiveList {
  constructor(node, page) {
    this.node = node;
    this.page = page;
  }
  render(items, animate = true) {
    const old = new Map([...this.node.children].filter((n) => !n._dying).map((n) => [n.dataset.key, n]));
    const next = new Set(items.map((i) => i.key));
    animate = animate && old.size > 0;
    for (const [k, n] of old) if (!next.has(k)) animate ? this.collapse(n) : n.remove();
    let ref = this.node.firstElementChild;
    const skip = () => {
      while (ref && ref._dying) ref = ref.nextElementSibling;
    };
    skip();
    for (const it of items) {
      let n = old.get(it.key);
      if (!n) {
        n = it.html
          ? el(it.html)
          : el(
              `<div class="${it.cls}" data-id="${it.key}"${it.say ? ` role="listitem" tabindex="0"` : ""}><div class="acts"></div><div class="row-fg">${it.inner}</div></div>`,
            );
        n.dataset.key = it.key;
        n._sig = it.inner || it.html;
        this.node.insertBefore(n, ref);
        if (animate) this.expand(n);
      } else {
        if (n === ref) ref = ref.nextElementSibling;
        else this.node.insertBefore(n, ref);
        if (it.html) {
          if (n._sig !== it.html) {
            n.innerHTML = el(it.html).innerHTML;
            n._sig = it.html;
          }
        } else {
          const keep = n.classList.contains("sel") ? " sel" : "";
          n.className = it.cls + keep;
          if (n._sig !== it.inner) {
            $(".row-fg", n).innerHTML = it.inner;
            n._sig = it.inner;
          }
        }
      }
      if (it.say) n.setAttribute("aria-label", it.say);
      skip();
    }
    $$(".row", this.node).forEach((r) => {
      const nx = r.nextElementSibling;
      r.classList.toggle("last", !nx || !nx.classList.contains("row"));
    });
  }
  collapse(n) {
    n._dying = true;
    const h = n.offsetHeight;
    n.style.pointerEvents = "none";
    n.style.overflow = "hidden";
    new Spring((v) => {
      n.style.height = v + "px";
      n.style.opacity = v / h;
    }, h).to(0, { response: 0.32, done: () => n.remove() });
  }
  expand(n) {
    const h = n.offsetHeight;
    n.style.overflow = "hidden";
    new Spring((v) => {
      n.style.height = v + "px";
      n.style.opacity = clamp(v / h, 0, 1);
    }, 0)
      .set(0)
      .to(h, {
        response: 0.36,
        done: () => {
          n.style.height = n.style.opacity = n.style.overflow = "";
        },
      });
  }
}
