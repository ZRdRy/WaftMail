//! 应用锁 in 通用: the password asked for before Waft shows any mail (`app/lock.rs`). Off, the
//! card is one row with 设置密码. On, it has 立即锁定, 修改密码 and 关闭, and when the window
//! locks by itself: after so long without a key or the pointer, and when it is closed.

use gpui::prelude::*;
use gpui::{div, px, Context, Div, Window};

use super::view::{card, row_text, Press};
use super::WaftApp;
use crate::app::lock::{self, DialogMode};

impl WaftApp {
    pub(super) fn app_lock_card(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let options = lock::options(cx);
        let open = |mode: DialogMode| move |app: &mut WaftApp, _: &gpui::ClickEvent, window: &mut Window, cx: &mut Context<WaftApp>| app.open_lock_dialog(mode, window, cx);
        let mut buttons = div().flex().flex_wrap().justify_end().gap(px(4.));
        buttons = match options {
            None => buttons.child(self.press_button_as("app-lock-set", lang.t("设置密码"), Press::Primary, false, window).on_click(cx.listener(open(DialogMode::Set)))),
            Some(_) => buttons
                .child(self.press_button_as("app-lock-now", lang.t("立即锁定"), Press::Subtle, false, window).on_click(cx.listener(|app, _, _, cx| app.lock_app_now(cx))))
                .child(self.press_button_as("app-lock-change", lang.t("修改密码"), Press::Ghost, false, window).on_click(cx.listener(open(DialogMode::Change))))
                .child(self.press_button_as("app-lock-off", lang.t("关闭"), Press::Ghost, false, window).on_click(cx.listener(open(DialogMode::TurnOff)))),
        };
        let description = if options.is_some() {
            "已开启。打开 Waft 时需要先输入密码，再显示邮件"
        } else {
            "打开 Waft 时先输入密码，再显示邮件。别人用这台电脑时看不到你的邮件"
        };
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .px(px(16.))
            .py(px(10.))
            .min_h(px(46.))
            .child(div().flex_1().min_w_0().child(row_text(t, lang.t("应用锁"), Some(lang.t(description)))))
            .child(buttons)
            .into_any_element();
        let mut rows = vec![Some(head)];
        if let Some(options) = options {
            rows.push(Some(self.select_row(
                "lock-idle",
                "无操作后自动锁定",
                Some("这段时间内没有使用键盘或鼠标，Waft 会自动锁定"),
                lock::idle_choices(),
                &options.idle_minutes.to_string(),
                window,
                cx,
            )));
            rows.push(Some(self.toggle_row(
                "lock-on-hide",
                "关闭窗口时锁定",
                Some("关闭窗口后再次打开，需要重新输入密码"),
                options.lock_on_hide,
                |app, on, cx| app.change_lock_options(|o| o.lock_on_hide = on, cx),
                cx,
            )));
            // What the lock is not, said where it is turned on.
            rows.push(Some(
                div()
                    .px(px(16.))
                    .py(px(10.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(t.ink_3)
                    .child(lang.t("应用锁保护的是 Waft 的窗口，不会加密这台电脑上的邮件文件。密码无法找回，忘记后只能移除本机的所有邮箱来重置。"))
                    .into_any_element(),
            ));
        }
        card(t, p, rows)
    }
}
