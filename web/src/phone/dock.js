// Mails put down at the bottom of the lists while writing.

import { Compose } from "./compose.js";
import { $, esc, icon } from "./dom.js";
import { Menu } from "./menu.js";
import { Toast } from "./notices.js";
import { Nav } from "./pages.js";

export const Dock = {
  list: [],
  sync() {
    const d = this.list[this.list.length - 1];
    const host = $("#dock");
    const ok = d && (["inbox", "boxes"].includes(Nav.top?.name) || Nav.top?.name.startsWith("box:"));
    host.innerHTML = ok
      ? `<div class="dock glass"><button class="dk-m">${icon("square-pen")}<span class="ell">${esc(d.subject || "新邮件")}</span><small class="ell">${d.to[0] ? "给 " + esc(d.to[0].name || d.to[0].email) : ""}</small></button>${this.list.length > 1 ? `<em>${this.list.length}</em>` : ""}<button class="dk-x" aria-label="收起">${icon("x")}</button></div>`
      : "";
    if (!ok) return;
    $(".dk-m", host).onclick = () => {
      if (this.list.length > 1)
        return Menu.open(
          $(".dock", host),
          this.list.map((x) => ({
            label: esc(x.subject || "新邮件"),
            sub: x.to[0] ? "给 " + esc(x.to[0].name || x.to[0].email) : "",
            icon: "square-pen",
            run: () => Compose.show(x),
          })),
        );
      Compose.show(d);
    };
    $(".dk-x", host).onclick = () => {
      this.list = this.list.filter((x) => x !== d);
      this.sync();
      Toast.show("已收进草稿箱", { icon: "file-pen-line" });
    };
  },
};
