// Finding words in the open mail.

import { $, $$, el, icon } from "./dom.js";
import { rectOf } from "./gestures.js";
import { Kbd } from "./keyboard.js";
import { Spring } from "./motion.js";

export function findIn(p) {
  const bar = el(
    `<div class="findbar glass"><span>${icon("search")}</span><input placeholder="在这封邮件里查找" aria-label="在这封邮件里查找"><em class="num"></em><button data-d="-1" aria-label="上一处">${icon("chevron-up")}</button><button data-d="1" aria-label="下一处">${icon("chevron-down")}</button><button data-x>完成</button></div>`,
  );
  const box = $(".rd-wrap", p.el);
  p.el.append(bar);
  p.el.classList.add("finding");
  let hits = [];
  let cur = 0;
  const wipe = () => {
    $$("mark.hit", box).forEach((m) => {
      const q = m.parentNode;
      q.replaceChild(document.createTextNode(m.textContent), m);
      q.normalize();
    });
    hits = [];
  };
  const go = (d) => {
    if (!hits.length) return;
    hits[cur]?.classList.remove("cur");
    cur = (cur + d + hits.length) % hits.length;
    hits[cur].classList.add("cur");
    const r = rectOf(hits[cur]);
    new Spring((y) => (p.sc.scrollTop = y), p.sc.scrollTop).to(Math.max(0, p.sc.scrollTop + r.y - 220));
    $("em", bar).textContent = `${cur + 1}/${hits.length}`;
  };
  const run = () => {
    wipe();
    const q = $("input", bar).value.trim();
    if (!q) return ($("em", bar).textContent = "");
    const wk = document.createTreeWalker(box, NodeFilter.SHOW_TEXT);
    const ns = [];
    while (wk.nextNode()) if (wk.currentNode.data.toLowerCase().includes(q.toLowerCase())) ns.push(wk.currentNode);
    ns.forEach((n) => {
      let i;
      while ((i = n.data.toLowerCase().indexOf(q.toLowerCase())) >= 0) {
        const r = document.createRange();
        r.setStart(n, i);
        r.setEnd(n, i + q.length);
        const m = document.createElement("mark");
        m.className = "hit";
        r.surroundContents(m);
        hits.push(m);
        n = m.nextSibling;
        if (!n) break;
      }
    });
    cur = 0;
    hits.length ? go(0) : ($("em", bar).textContent = "没有");
  };
  $("input", bar).addEventListener("input", run);
  $("input", bar).addEventListener("keydown", (e) => e.key === "Enter" && go(e.shiftKey ? -1 : 1));
  $("input", bar).focus();
  bar.addEventListener("click", (e) => {
    const d = e.target.closest("[data-d]");
    if (d) go(+d.dataset.d);
    if (!e.target.closest("[data-x]")) return;
    wipe();
    Kbd.hide();
    bar.remove();
    p.el.classList.remove("finding");
  });
}
