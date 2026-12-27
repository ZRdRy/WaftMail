// Things to do with words in a mail: copy, translate, ask about them.

import { copied } from "./acts.js";
import { Answers, Lines, Tongue } from "./ai.zh.js";
import { Compose } from "./compose.js";
import { $, $$, clamp, el, esc, icon, W } from "./dom.js";
import { rectOf } from "./gestures.js";
import { Kbd } from "./keyboard.js";
import { strip } from "./message.js";
import { Motion } from "./motion.js";
import { Toast } from "./notices.js";
import { Reader } from "./reader.js";
import { engineName } from "./settings-pages.js";
import { Sheet, sheetHead } from "./sheets.js";

let picked = null;

export function clearPick() {
  if (picked === null) return;
  const m = picked;
  picked = null;
  $$("mark.pick").forEach((x) => {
    const p = x.parentNode;
    if (!p) return;
    p.replaceChild(document.createTextNode(x.textContent), x);
    p.normalize();
  });
  $(".selbar")?.remove();
  return m;
}

/** A long press takes the whole sentence under the finger. */
export function pickSentence(b, e) {
  clearPick();
  let r = document.caretRangeFromPoint?.(e.clientX, e.clientY);
  if (!r && document.caretPositionFromPoint) {
    const c = document.caretPositionFromPoint(e.clientX, e.clientY);
    r = c && { startContainer: c.offsetNode, startOffset: c.offset };
  }
  const n = r?.startContainer;
  if (!n || n.nodeType !== 3 || !b.contains(n) || !n.data.trim()) return;
  const s = n.data;
  const i = Math.min(r.startOffset, s.length - 1);
  const end = (k) => /[。！？!?\n]/.test(s[k]) || (s[k] === "." && /\s|^$/.test(s[k + 1] ?? ""));
  let a = i;
  let z = i;
  while (z < s.length - 1 && !end(z)) z++;
  while (a > 0 && !end(a - 1)) a--;
  while (a < z && /\s/.test(s[a])) a++;
  z++;
  const g = document.createRange();
  g.setStart(n, a);
  g.setEnd(n, z);
  const mk = document.createElement("mark");
  mk.className = "pick";
  g.surroundContents(mk);
  picked = mk.textContent.trim();
  const q = rectOf(mk);
  const bar = el(
    `<div class="selbar glass">${[
      ["copy", "拷贝"],
      ["tr", "翻译"],
      ["ai", "问 AI"],
      ["all", "全选"],
      ["share", "共享…"],
    ]
      .map(([k, l]) => `<button data-k="${k}">${l}</button>`)
      .join("")}</div>`,
  );
  $("#over").append(bar);
  bar._close = clearPick;
  const bw = bar.offsetWidth;
  const top = q.y > 130 ? q.y - 54 : q.y + q.h + 12;
  bar.style.left = clamp(q.x + q.w / 2 - bw / 2, 12, W() - bw - 12) + "px";
  bar.style.top = top + "px";
  bar.onclick = (ev) => {
    const k = ev.target.dataset.k;
    const t = Reader.t;
    const txt = picked;
    if (!k) return;
    if (k === "share") {
      clearPick();
      shareNote();
    }
    if (k === "copy") {
      copied();
      clearPick();
      Toast.show("已拷贝", { icon: "copy" });
    }
    if (k === "all") {
      picked = strip(b.innerHTML);
      b.classList.add("all-pick");
    }
    if (k === "ai") {
      b.classList.remove("all-pick");
      clearPick();
      askAI(t, txt);
    }
    if (k === "tr") {
      clearPick();
      miniTranslate(txt);
    }
  };
  setTimeout(
    () =>
      addEventListener(
        "pointerdown",
        function f(ev) {
          if (ev.target.closest?.(".selbar")) return;
          removeEventListener("pointerdown", f, true);
          b.classList.remove("all-pick");
          clearPick();
        },
        true,
      ),
    0,
  );
}

/** What would leave the app only says where it would go. */
export const shareNote = () => Toast.show("在 App 里，这里会打开系统的共享面板", { icon: "share" });

/** The demo knows a few mails by heart. For anything else it says who would do the work. */
function translateLine(txt) {
  const home = Tongue.isHome(txt);
  const hits = [];
  let rest = txt;
  for (const [a, b] of home ? Lines.away : Lines.home) {
    if (!rest.includes(a)) continue;
    hits.push([txt.indexOf(a), b]);
    rest = rest.replace(a, "");
  }
  const left = rest.replace(/[^\p{L}]/gu, "").length;
  const known = hits.length && left < txt.length * 0.25;
  return {
    from: home ? Tongue.home : Reader.t?.lang || Tongue.away,
    to: home ? Tongue.away : Tongue.home,
    text: known
      ? hits
          .sort((x, y) => x[0] - y[0])
          .map((x) => x[1])
          .join(" ")
      : "演示里只准备了几封往来邮件的译文。在 App 里，这一段会由你选的翻译服务翻译。",
  };
}

/** One sentence, translated on the spot. */
export const miniTranslate = (txt) => {
  const { from, to, text } = translateLine(txt);
  new Sheet({
    name: "tr",
    html: `${sheetHead("翻译")}<div class="s-scroll mini-tr"><small>${from}</small><p class="src">${esc(txt)}</p><small>${to} · ${engineName()}</small><p class="out"></p></div><div class="s-foot"><button class="btn soft" data-c>${icon("copy")}拷贝译文</button></div>`,
    init(n, s) {
      const box = $(".mini-tr", n);
      const tick = () => {
        s.refit();
        box.scrollTop = box.scrollHeight;
      };
      stream($(".out", n), text, { speed: 60, tick });
      $("[data-c]", n).onclick = () => {
        copied();
        s.close();
        Toast.show("已拷贝译文", { icon: "copy" });
      };
    },
  });
};

/** Writes a text out bit by bit, the way an AI model answers. */
export function stream(node, text, { speed = 34, tick, done } = {}) {
  let i = 0;
  let stop = false;
  const chars = [...text];
  // Letters go by faster than characters that are whole words.
  const step = Math.max(1, Math.round(speed / 26)) * (/[\u3400-\u9fff]/.test(text) ? 1 : 3);
  node.classList.add("streaming");
  node.textContent = "";
  const end = () => {
    node.classList.remove("streaming");
    tick?.();
    done?.(stop);
  };
  const next = () => {
    if (stop || !node.isConnected) return end();
    i = Math.min(chars.length, i + (Motion.reduced ? 999 : step));
    node.innerText = chars.slice(0, i).join("");
    if (i % 12 < 2) tick?.();
    i < chars.length ? setTimeout(next, 40) : end();
  };
  next();
  return {
    stop: () => {
      stop = true;
    },
  };
}

function askAI(t, quoteText) {
  let job;
  new Sheet({
    name: "ask",
    cls: "ask-ai",
    html: `${sheetHead("问 AI")}<blockquote class="ai-q"><p>${esc(quoteText || t.subject)}</p></blockquote><div class="ai-out" hidden></div><div class="ai-chips"><button data-q="explain">${icon("circle-help")}解释</button><button data-q="points">${icon("list")}提炼要点</button></div><div class="ai-in"><input placeholder="或者直接问…" aria-label="或者直接问…"><button class="gbtn prom" data-send aria-label="发送">${icon("arrow-up")}</button></div><div class="ai-opt"><span>附上整封邮件</span><button class="sw on" data-sw role="switch" aria-checked="true" aria-label="附上整封邮件"></button></div>`,
    init(n, s) {
      const run = (q) => {
        const o = $(".ai-out", n);
        o.hidden = false;
        $(".ai-chips", n).hidden = false;
        const txt = Answers[q][t.id] || Answers[q].other;
        o.innerHTML = `<div class="ai-a"></div><div class="ai-a-b"><button data-stop>${icon("square", "fill")}停止</button></div>`;
        Kbd.hide();
        job?.stop();
        job = stream($(".ai-a", n), txt, {
          tick: () => s.refit(),
          done: () => {
            $(".ai-a-b", n).innerHTML =
              `<button data-copy>${icon("copy")}拷贝</button><button data-ins>${icon("reply")}写进回复</button>`;
            s.refit();
          },
        });
        s.refit();
        s._txt = txt;
      };
      n.addEventListener("click", (e) => {
        const q = e.target.closest("[data-q]");
        const w = e.target.closest("[data-sw]");
        if (q) run(q.dataset.q);
        if (w) w.setAttribute("aria-checked", w.classList.toggle("on"));
        if (e.target.closest("[data-stop]")) job.stop();
        if (e.target.closest("[data-copy]")) {
          copied();
          Toast.show("已拷贝", { icon: "copy" });
        }
        if (e.target.closest("[data-ins]")) s.close({ then: () => Compose.reply(t, "one", { text: s._txt }) });
        if (e.target.closest("[data-send]") && $("input", n).value.trim()) run("ask");
      });
      $("input", n).addEventListener("keydown", (e) => e.key === "Enter" && e.target.value.trim() && run("ask"));
    },
    onClose: () => job?.stop(),
  });
}
