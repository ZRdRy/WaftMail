// The app lock, and what notifications look like on the lock screen.

import { NOW } from "./clock.js";
import { CodeMail, Letters } from "./data.zh.js";
import { dayLine, shortTime } from "./dates.zh.js";
import { $, $$, avatar, el, H, icon } from "./dom.js";
import { Focus } from "./focus.js";
import { Haptic, pan } from "./gestures.js";
import { APP_ICON } from "./logos.js";
import { barLight } from "./look.js";
import { Prefs } from "./mailbox.js";
import { ask } from "./menu.js";
import { project, Spring, wait } from "./motion.js";
import { scene } from "./scenes.js";

export function faceLock() {
  const l = el(
    `<div class="layer lockv"><div class="lk-c"><img src="${APP_ICON}" width="84" height="84" alt=""><h2>Waft 已锁定</h2><button class="fid" aria-label="面容 ID">${icon("scan-face")}</button><p>点一下，用面容 ID 解锁</p></div><button class="lk-f">忘了怎么解锁？</button></div>`,
  );
  $("#over").append(l);
  Focus.into(l);
  const sp = new Spring((k) => (l.style.opacity = k), 0, 0.004).set(0).to(1, { response: 0.26 });
  const b = $(".fid", l);
  const open = async () => {
    b.classList.add("scan");
    $("p", l).textContent = "正在识别…";
    await wait(800);
    b.classList.add("ok");
    b.innerHTML = icon("check");
    Haptic.ok();
    await wait(260);
    l.style.pointerEvents = "none";
    sp.to(0, {
      response: 0.3,
      done: () => l.remove(),
    });
  };
  b.onclick = open;
  $(".lk-f", l).onclick = () =>
    ask({
      title: "用手机密码解锁",
      text: "面容 ID 识别不了时，可以改用这台 iPhone 的锁屏密码。",
      buttons: [{ label: "输入手机密码", kind: "prom", run: open }, { label: "取消" }],
    });
}

export function lockScreen() {
  const [review, ship] = ["review", "ship"].map((id) => Letters.find((t) => t.id === id));
  const note = (who, mail, t, a, b, acts, cls = "") =>
    `<div class="nt ${cls}"><div class="nt-m"><span class="nt-a">${avatar(who, mail)}<img src="${APP_ICON}" alt=""></span><div><div class="nt-h"><b>${who}</b><time>${t}</time></div><p class="nt-s">${a}</p><p>${b}</p></div></div><div class="nt-x">${acts.map(([i, n]) => `<button data-n="${i}">${icon(i)}${n}</button>`).join("")}</div></div>`;
  const l = el(
    `<div class="layer locks"><div class="wp">${scene(1)}</div><div class="ls-t"><span>${dayLine(NOW)}</span><b>9:41</b></div><div class="ls-n">${note(CodeMail.from, CodeMail.email, "现在", CodeMail.subject, `验证码 ${CodeMail.otp}，10 分钟内有效。`, [["copy", `拷贝 ${CodeMail.otp}`]], "open")}${note(
      review.from,
      review.email,
      shortTime(review.at),
      review.subject,
      Prefs.notifyDetail ? review.preview : "有一封新邮件",
      [
        ["reply", "回复"],
        ["archive", "归档"],
        ["clock", "稍后"],
      ],
    )}${note(ship.from, ship.email, shortTime(ship.at), ship.subject, ship.preview, [
      ["archive", "归档"],
      ["mail-open", "已读"],
    ])}</div><button class="ls-x">上滑或点这里回到 Waft</button></div>`,
  );
  $("#over").append(l);
  barLight(true);
  const sp = new Spring((y) => (l.style.transform = `translate3d(0,${y}px,0)`), 0).set(-H()).to(0, { response: 0.44 });
  const close = (v = 0) => {
    barLight(false);
    l.style.pointerEvents = "none";
    sp.to(-H() - 40, {
      v,
      response: 0.4,
      done: () => l.remove(),
    });
  };
  $(".ls-x", l).onclick = l._close = () => close();
  l.addEventListener("click", (e) => {
    const b = e.target.closest(".nt-x button");
    const n = e.target.closest(".nt");
    if (b) {
      b.innerHTML = `${icon("check")}${b.dataset.n === "copy" ? "已拷贝" : "好了"}`;
      Haptic.ok();
      const h = n.offsetHeight;
      setTimeout(
        () =>
          new Spring((v) => {
            n.style.height = v + "px";
            n.style.opacity = v / h;
            n.style.marginBottom = (v / h) * 8 + "px";
          }, h).to(0, { done: () => n.remove() }),
        500,
      );
      return;
    }
    if (n) {
      $$(".nt.open", l).forEach((x) => x !== n && x.classList.remove("open"));
      n.classList.toggle("open");
    }
  });
  pan(l, {
    axis: "y",
    accept: (x, y) => y < 0,
    start: () => sp.halt(),
    move: (g) => sp.set(Math.min(0, g.dy)),
    end: (g) => (sp.x + project(g.vy, 0.99) < -260 ? close(g.vy) : sp.to(0, { v: g.vy })),
  });
}
