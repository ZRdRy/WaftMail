// The AI reply sheet.

import { Acts } from "./acts.js";
import { Drafts } from "./ai.zh.js";
import { Compose } from "./compose.js";
import { $, $$, esc, icon } from "./dom.js";
import { Haptic } from "./gestures.js";
import { Prefs } from "./mailbox.js";
import { Toast } from "./notices.js";
import { openSettings } from "./settings.js";
import { Sheet, sheetHead, topSheet } from "./sheets.js";

export const aiPick = (t, k) =>
  Drafts[t?.id]?.[k] || (t?.lang ? Drafts.lars.confirm : Drafts.any[k]) || Drafts.any.confirm;

const Tones = ["专业得体", "简明扼要", "亲切自然"];

/** What should the reply say? Pick an intent or describe it; the draft is written in the compose page. */
export function aiReplySheet(t) {
  let tone = Prefs.tone ?? 0;
  let all = false;
  const many = t.msgs.some((m) => m.to.length + (m.cc?.length || 0) > 1);
  const setup = `<div class="ai-set"><p>先选一个 AI 服务，填好密钥就能用。也可以连自己电脑上的模型。</p><div class="grp" style="margin:0"><div class="cell-list"><div class="cell"><span class="tx">服务商</span><span class="val">你自己配置的服务</span></div><div class="cell"><input placeholder="粘贴 API 密钥" aria-label="API 密钥" type="password" autocomplete="off"></div></div></div><button class="btn prom" data-setup>测试并保存</button></div>`;
  const form =
    () => `<div class="ai-to"><span>回复给</span><b>${esc(t.from)}</b>${many ? `<label>回复全部<button class="sw" data-all role="switch" aria-checked="false" aria-label="回复全部"></button></label>` : ""}</div><div class="seg" data-tone>${Tones.map((x, i) => `<button data-i="${i}" class="${i === tone ? "on" : ""}">${x}</button>`).join("")}</div>
    <div class="ai-opts">${[
      ["confirm", "circle-check", "礼貌确认"],
      ["ask", "circle-help", "追问细节"],
      ["thanks", "heart", "真诚致谢"],
      ["decline", "hand", "委婉拒绝"],
    ]
      .map(([k, i, n]) => `<button data-k="${k}">${icon(i)}<b>${n}</b></button>`)
      .join(
        "",
      )}</div><div class="ai-in"><input placeholder="或者说说你的意思：周四上午给他" aria-label="说说你的意思"><button class="gbtn prom" data-send aria-label="生成">${icon("arrow-up")}</button></div>`;
  new Sheet({
    name: "ai-reply",
    cls: "ai-sheet",
    html: `${sheetHead("AI 回复", { right: `<button class="gbtn glass" data-act="ai-conf" aria-label="设置">${icon("settings-2")}</button>` })}<div class="ai-form">${Prefs.ai ? form() : setup}</div>`,
    init(n, s) {
      const go = (k) => {
        Prefs.tone = tone;
        s.close();
        setTimeout(() => Compose.reply(t, all ? "all" : "one", { ai: k, tone }), 180);
      };
      n.addEventListener("click", (e) => {
        const k = e.target.closest("[data-k]");
        const i = e.target.closest("[data-tone] [data-i]");
        const a = e.target.closest("[data-all]");
        if (e.target.closest("[data-setup]")) {
          Prefs.ai = true;
          $(".ai-form", n).innerHTML = form();
          s.refit();
          return Toast.show("AI 已可用");
        }
        if (i) {
          tone = +i.dataset.i;
          $$("[data-tone] button", n).forEach((b) => b.classList.toggle("on", b === i));
          Haptic.tick();
        }
        if (a) {
          all = !all;
          a.classList.toggle("on", all);
          a.setAttribute("aria-checked", all);
        }
        if (k) go(k.dataset.k);
        if (e.target.closest("[data-send]")) go("confirm");
      });
      $("input", n)?.addEventListener("keydown", (e) => e.key === "Enter" && go("confirm"));
    },
  });
}

Acts["ai-conf"] = () => {
  topSheet()?.close();
  setTimeout(() => openSettings("ai-reply"), 200);
};
