// The check behind the badge next to a sender: a score, what was found, and the records of the domain.

import { $, esc, icon } from "./dom.js";
import { Mail } from "./mail.js";
import { Reader } from "./reader.js";
import { Sheet, sheetHead } from "./sheets.js";
import { stream } from "./words.js";

export function securitySheet(t) {
  const bad = t.risk === "high";
  const mid = t.risk === "mid";
  const sc = t.score ?? 4;
  const c = bad ? "var(--red)" : mid ? "var(--amber)" : "var(--green)";
  const dns = t.dns || { MX: ["正常", 1], SPF: ["通过", 1], DMARC: ["通过", 1] };
  const m = t.msgs[t.msgs.length - 1];
  new Sheet({
    name: "security",
    cls: "sec-s",
    medium: t.finds ? 610 : undefined,
    html: `${sheetHead("发件人安全检查")}<div class="s-scroll"><div class="gauge" style="--c:${c}"><svg viewBox="0 0 120 70"><path d="M12 62a48 48 0 0 1 96 0" pathLength="100"/><path class="v" d="M12 62a48 48 0 0 1 96 0" pathLength="100" stroke-dasharray="${sc} 100"/></svg><b class="num">${sc}</b><span>风险分 / 100</span></div><h2 class="sec-h" style="color:${c}">${bad ? "高危钓鱼风险" : mid ? "需谨慎核实" : "未发现明显风险"}</h2><p class="sec-p">${bad ? "切勿点击链接，或输入密码与付款信息。建议直接移入垃圾邮件。" : mid ? "发件人身份没有得到验证，请不要提供个人信息。" : `${esc(t.from)} 的发件域已通过验证。`}</p>
      ${t.finds ? `<div class="grp"><h3>发现了什么</h3><div class="cell-list">${t.finds.map(([a, b]) => `<div class="cell"><span class="gi" style="color:${c}">${icon("circle-alert")}</span><span class="tx">${a}<small>${b}</small></span></div>`).join("")}</div></div>` : ""}
      <div class="grp"><h3>发件域 ${esc(t.email.split("@")[1])}</h3><div class="dns">${Object.entries(dns)
        .map(
          ([k, [v, ok]]) =>
            `<div class="${ok ? "ok" : "no"}">${icon(ok ? "circle-check" : "circle-x")}<b>${k}</b><span>${v}</span></div>`,
        )
        .join("")}</div></div>
      <div class="grp"><div class="cell-list"><div class="cell"><span class="tx">隐私追踪<small>${m.track ? `已拦截 ${m.track} 个追踪像素` : "这封邮件里没有追踪像素"}</small></span><span class="gi" style="color:var(--green)">${icon("shield-check")}</span></div></div></div>
      <div class="grp"><div class="cell-list ai-rv"><button class="cell blue" data-rv><span class="gi">${icon("sparkles")}</span><span class="tx">让 AI 再复核一遍</span></button></div><p class="foot">只会发送发件域名、脱敏摘录和链接域名。风险等级始终由本机规则判断。</p></div></div>
      ${bad || mid ? (t.box === "junk" ? "" : `<div class="s-foot"><button class="btn warn" data-junk>移入垃圾邮件</button></div>`) : ""}`,
    init(n, s) {
      n.addEventListener("click", (e) => {
        if (e.target.closest("[data-rv]")) {
          $(".ai-rv", n).innerHTML =
            `<div class="cell"><span class="gi">${icon("sparkles")}</span><span class="tx rv-t"></span></div>`;
          stream(
            $(".rv-t", n),
            bad
              ? "同意高危判断。发件域注册不到一个月，链接指向裸 IP，并以“永久停用”催促你填写密码，这是典型的钓鱼写法。"
              : "没有发现异常。发件域、链接和措辞都与过往来信一致。",
            { speed: 60 },
          );
        }
        if (e.target.closest("[data-junk]")) {
          s.close();
          setTimeout(() => Reader.after(t.id, () => Mail.move(t.id, "junk")), 160);
        }
      });
    },
  });
}
