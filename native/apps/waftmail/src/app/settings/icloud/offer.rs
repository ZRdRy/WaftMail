//! 添加邮箱账号 on a Mac without a mailbox, when another device of the reader has put its mailboxes
//! into iCloud: one press brings all of them, above the services to add one from by hand.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, Window};
use waftmail_core::icloud::{ICloudAccess, ICloudHold, ICloudStatus};

use super::super::WaftApp;
use super::card::KEY_HELP;
use super::{ICloudState, Work};
use crate::app::mail::add_account::{gallery_card, provider_icon};
use crate::app::mail::controls::spinner;
use crate::app::mail::probe::probe;
use crate::app::toast::ToastKind;
use crate::theme::Theme;
use crate::widgets::icon;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Offer {
    /// This many mailboxes.
    Bring(usize),
    Bringing,
    /// They are there, but the key to them hasn't come.
    Waits,
}

fn offer(state: &ICloudState, own_mailbox: bool) -> Option<Offer> {
    let status = &state.status;
    if state.working == Some(Work::TurnOn) {
        return Some(Offer::Bringing);
    }
    if own_mailbox || status.access != ICloudAccess::Ready {
        return None;
    }
    if status.hold == Some(ICloudHold::Key) {
        return Some(Offer::Waits);
    }
    (!status.on && !status.mailboxes.is_empty()).then_some(Offer::Bring(status.mailboxes.len()))
}

/// This Mac has what was in iCloud.
pub(super) fn arrived(status: &ICloudStatus) -> bool {
    status.on && status.hold.is_none() && !status.mailboxes.is_empty()
}

impl WaftApp {
    fn icloud_offer(&self) -> Option<Offer> {
        self.add_account_gallery_shows().then(|| offer(&self.settings.icloud, self.own_account())).flatten()
    }

    /// 添加邮箱账号 says that the key is awaited.
    pub(super) fn waits_for_icloud(&self) -> bool {
        self.icloud_offer() == Some(Offer::Waits)
    }

    /// The offer can be pressed.
    pub(crate) fn icloud_offers(&self) -> bool {
        matches!(self.icloud_offer(), Some(Offer::Bring(_)))
    }

    pub(crate) fn bring_icloud_mailboxes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.icloud_offers() {
            return;
        }
        let done = |app: &mut WaftApp, window: &mut Window, cx: &mut Context<WaftApp>| {
            if let Some(error) = app.settings.icloud.error.take() {
                let error = app.lang.diagnostic(&error);
                app.toast(ToastKind::Error, error, None, cx);
            } else if arrived(&app.settings.icloud.status) {
                app.show_brought_mailboxes(window, cx);
            }
        };
        self.icloud_work(Work::TurnOn, done, window, cx);
    }

    /// The inbox in the place of 添加邮箱账号, as after adding a mailbox by hand.
    pub(super) fn show_brought_mailboxes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.settings.icloud.status.mailboxes.len().to_string();
        self.refresh_mailbox(None, window, cx);
        self.reload_account_details(cx);
        self.toast(ToastKind::Success, self.lang.tf("已从 iCloud 带回 {0} 个邮箱", &[&count]), None, cx);
        self.close_add_account(window, cx);
    }

    pub(crate) fn icloud_offer_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme();
        let lang = self.lang;
        let offer = self.icloud_offer()?;
        let addresses = self.settings.icloud.status.mailboxes.join(if lang.is_cjk() { "、" } else { ", " });
        let (heading, detail, mark) = match offer {
            Offer::Bring(count) => {
                (lang.tf("从 iCloud 带回 {0} 个邮箱", &[&count.to_string()]), addresses, icon("chevron-right", 16., t.accent).into_any_element())
            }
            Offer::Bringing => (lang.t("正在从 iCloud 带回…"), addresses, spinner("icloud-bring", 16., t.accent)),
            Offer::Waits => (lang.t("正在等 iCloud 钥匙串"), lang.t(KEY_HELP), spinner("icloud-offer-key", 16., t.accent)),
        };
        let waits = offer == Offer::Waits;
        let words = div()
            .flex_1()
            .min_w_0()
            .child(div().text_size(px(13.5)).line_height(px(16.875)).font_weight(FontWeight::SEMIBOLD).text_color(t.ink).child(heading))
            .child(div().mt(px(2.)).text_size(px(12.)).line_height(px(18.)).text_color(if waits { t.ink_2 } else { t.ink_3 }).when(!waits, |d| d.truncate()).child(detail))
            .when(waits, |d| d.child(div().mt(px(4.)).ml(px(-8.)).flex().child(self.apple_account_button("icloud-offer-settings", cx))));
        let pressed = matches!(offer, Offer::Bring(_));
        let card = gallery_card(t, "icloud-offer", pressed)
            .w_full()
            .flex()
            .map(|d| if waits { d.items_start() } else { d.items_center() })
            .gap(px(12.))
            .px(px(14.))
            .py(px(12.))
            .border_1()
            .border_color(Theme::alpha(t.accent, if waits { 0. } else { 0.45 }))
            .child(div().size(px(36.)).flex_none().rounded(px(8.)).bg(t.wash).flex().items_center().justify_center().child(provider_icon("icloud", 22., t)))
            .child(words)
            .child(div().flex_none().child(mark))
            .children(probe("icloud-offer"));
        let focus = self.icloud_offer_focus().filter(|_| pressed);
        Some(match focus {
            Some(focus) => card
                .track_focus(focus)
                .focus_visible(|s| s.border_color(t.accent))
                .on_click(cx.listener(|app, _, window, cx| app.bring_icloud_mailboxes(window, cx)))
                .into_any_element(),
            None => card.into_any_element(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_someone_without_a_mailbox_is_offered_those_in_icloud() {
        let mut state = ICloudState::default();
        assert_eq!(offer(&state, false), None);
        state.status.access = ICloudAccess::Ready;
        assert_eq!(offer(&state, false), None, "nothing there");
        state.status.mailboxes = vec!["alex@lumen.example".into(), "mara@example.test".into()];
        assert_eq!(offer(&state, false), Some(Offer::Bring(2)));
        assert_eq!(offer(&state, true), None);
        // The first mailbox shows a moment before the core is done.
        state.working = Some(Work::TurnOn);
        assert_eq!(offer(&state, true), Some(Offer::Bringing));
        state.working = None;
        state.status.on = true;
        assert_eq!(offer(&state, false), None);
        state.status.access = ICloudAccess::SignedOut;
        state.status.on = false;
        assert_eq!(offer(&state, false), None);
    }

    /// Whether sync was turned on before or not, a key that hasn't come is no error.
    #[test]
    fn a_missing_key_is_awaited() {
        let mut state = ICloudState::default();
        state.status = ICloudStatus { access: ICloudAccess::Ready, hold: Some(ICloudHold::Key), ..Default::default() };
        assert_eq!(offer(&state, false), Some(Offer::Waits));
        state.status.on = true;
        assert_eq!(offer(&state, false), Some(Offer::Waits));
        assert!(!arrived(&state.status));
        state.status.hold = None;
        state.status.mailboxes = vec!["alex@lumen.example".into()];
        assert!(arrived(&state.status));
    }
}
