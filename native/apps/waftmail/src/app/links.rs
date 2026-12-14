//! Links in the mail body, as the WebView reader handles them (`SandboxedEmailFrame.tsx`,
//! `lib/mailConfirmation.ts`):
//! - a click checks the link first with the app's own rules (`open_mail_link` through the mail
//!   core: text naming another site, a brand's action from elsewhere, a message marked
//!   dangerous, unusual addresses) and asks with "打开这个链接？" before opening one of those;
//!   only `https`, `http` and `mailto` links open at all;
//! - the link under the pointer shows where it leads in the bottom-right corner
//!   (`preview_mail_link`);
//! - a right click on a link offers "打开链接" and "复制链接地址".

use gpui::{div, prelude::*, px, ClipboardItem, Context, Window};
use waftmail_core::{LinkPreview, Participant};
use waftmail_mail_html::LinkHit;
use waftmail_mail_view::LinkEvent;

use super::toast::ToastKind;
use super::{ConfirmState, Entry, Item, MenuAction, WaftApp};
use crate::theme::{shadows, Shadow};

/// Tailwind's `shadow`.
const SHADOW: [Shadow; 2] = [
    Shadow(0., 1., 3., 0., gpui::Rgba { r: 0., g: 0., b: 0., a: 0.1 }, false),
    Shadow(0., 1., 2., -1., gpui::Rgba { r: 0., g: 0., b: 0., a: 0.1 }, false),
];

impl WaftApp {
    pub(super) fn on_link_event(&mut self, event: LinkEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            LinkEvent::Hover(href) => {
                let preview = href.and_then(|href| waftmail_core::link_preview(&href).ok().map(|p| (href, p)));
                if preview.as_ref().map(|p| &p.0) != self.link_preview.as_ref().map(|p| &p.0) {
                    self.link_preview = preview;
                    cx.notify();
                }
            }
            LinkEvent::Activate(hit) => self.activate_link(hit, window, cx),
            LinkEvent::Menu(hit, position) => {
                let lang = self.lang;
                let entries = vec![
                    Entry::Item(Item {
                        icon: None,
                        label: lang.t("打开链接"),
                        hint: None,
                        danger: false,
                        action: MenuAction::OpenLink(hit.clone()),
                        submenu: None,
                    }),
                    Entry::Item(Item {
                        icon: None,
                        label: lang.t("复制链接地址"),
                        hint: None,
                        danger: false,
                        action: MenuAction::CopyLink(hit.href),
                        submenu: None,
                    }),
                ];
                self.open_link_menu(position, entries, window, cx);
            }
        }
    }

    /// `openMailLink`: check, then open, or ask first.
    pub(super) fn activate_link(&mut self, hit: LinkHit, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thread) = self.selected_thread() else { return };
        // The message the link is in (the newest shown when it isn't known).
        let message = self.reader.link_source.clone().or_else(|| self.primary_card().map(|c| c.msg.id.clone()));
        let checked = match (&self.mailbox.core, &message) {
            (Some(core), Some(message)) => core.link_warning(message, &hit.href, &hit.label),
            _ => waftmail_core::link_warning_for_sender(
                &hit.href,
                &hit.label,
                &Participant { name: thread.sender_name.clone(), email: thread.sender_email.clone() },
            ),
        };
        // `new URL(href).href`: what is shown and opened is the parsed address.
        let url = match url::Url::parse(hit.href.trim()) {
            Ok(url) => url,
            Err(_) => return self.link_error("链接地址无效", cx),
        };
        let reason = match checked {
            // (End-to-end runs record it instead, app/reader/export.rs.)
            Ok(None) => return super::reader::export::open_url(url.as_str(), cx),
            Ok(Some(reason)) => reason,
            Err(e) => return self.link_error(e.message(), cx),
        };
        let lang = self.lang;
        let mut rows = vec![(lang.t("实际地址"), url.to_string())];
        if url.host_str().is_some_and(|h| !h.is_empty()) {
            let preview = waftmail_core::link_preview(url.as_str()).ok();
            let site = match &preview {
                Some(p) if p.unknown_destination => lang.t("最终网站未知"),
                Some(p) if !p.host.is_empty() => p.host.clone(),
                _ => url.host_str().unwrap_or_default().to_owned(),
            };
            rows.insert(0, (lang.t("目标网站"), site));
            if let Some(via) = preview.and_then(|p| p.via) {
                rows.push((lang.t("中转网站"), via));
            }
        }
        let state = ConfirmState {
            title: lang.t("打开这个链接？"),
            reason: lang.diagnostic(&reason),
            rows,
            cancel: lang.t("返回邮件"),
            accept: lang.t("继续打开"),
            on_accept: MenuAction::OpenUrl(url.to_string()),
            focused: 0,
            keyboard: false,
            focus: cx.focus_handle(),
        };
        self.ask(state, window, cx);
    }

    pub(super) fn copy_link(&mut self, href: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(href));
        let title = self.lang.t("链接地址已复制");
        self.toast(ToastKind::Success, title, None, cx);
    }

    /// `toast.error(uiDiagnostic(e))`.
    fn link_error(&mut self, message: &str, cx: &mut Context<Self>) {
        let title = self.lang.diagnostic(message);
        self.toast(ToastKind::Error, title, None, cx);
    }

    /// The link preview in the bottom-right corner: `fixed bottom-3 right-3 max-w-[min(75vw,40rem)]
    /// break-all rounded-md border px-3 py-1.5 text-xs shadow`.
    pub(super) fn render_link_preview(&self, window: &Window) -> Option<impl IntoElement> {
        let (_, preview) = self.link_preview.as_ref()?;
        let t = self.theme();
        let lang = self.lang;
        let LinkPreview { host, site, via, unknown_destination } = preview;
        let max_w = (f32::from(window.viewport_size().width) * 0.75).min(640.);
        let mut text = div().flex().flex_wrap();
        if let Some(via) = via {
            text = text.child(format!("{} ", lang.tf("经 {0} ·", &[via.as_str()])));
        }
        text = if *unknown_destination {
            text.child(lang.t("最终网站未知"))
        } else {
            let mut t2 = text.child(div().font_weight(gpui::FontWeight::BOLD).child(site.clone()));
            if host != site {
                t2 = t2.child(format!("（{host}）"));
            }
            t2
        };
        Some(
            div()
                .absolute()
                .break_all()
                .bottom(px(12.))
                .right(px(12.))
                .max_w(px(max_w))
                .rounded(px(6.))
                .border(px(1.))
                .border_color(t.border)
                .bg(t.surface)
                .px(px(12.))
                .py(px(6.))
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(t.ink)
                .shadow(shadows(&SHADOW))
                .child(text),
        )
    }
}
