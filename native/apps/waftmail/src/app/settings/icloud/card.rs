//! How the iCloud card is drawn, in the shapes of the WebDAV card below it (webdav/card.rs).

use gpui::{canvas, div, prelude::*, px, AnyElement, Context, Div, FontWeight};
use waftmail_core::icloud::{ICloudAccess, ICloudDevice, ICloudHold, ICloudStatus};

use super::super::webdav::card::{card, note_text, small_button, switch, BUTTONS_GAP};
use super::super::webdav::dates;
use super::super::WaftApp;
use super::{ICloudState, Question, Work};
use crate::app::mail::controls::{press_button, spinner, Size, Variant};
use crate::app::mail::probe::probe;
use crate::i18n::Lang;
use crate::theme::Theme;
use crate::widgets::icon;

const DAY: i64 = 86_400_000;
const MINUTE: i64 = 60_000;
const ABOUT: &str =
    "你的 iPhone、iPad 和 Mac 会用同一套邮箱、签名、模板、待办和 AI 设置，新设备不用再登录一遍。内容加密后才存进你的 iCloud，邮件本身不会存进去。";

/// The card from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Row {
    Switch,
    TurnOff,
    SignedOut,
    Hold(ICloudHold),
    Issue(String),
    Devices,
    TooLong,
    Erase,
}

fn rows(state: &ICloudState) -> Vec<Row> {
    let status = &state.status;
    let mut rows = vec![Row::Switch];
    if status.access == ICloudAccess::SignedOut {
        rows.push(Row::SignedOut);
        return rows;
    }
    if state.on() {
        if state.asking == Some(Question::TurnOff) {
            rows.push(Row::TurnOff);
        }
        rows.extend(status.hold.map(Row::Hold));
    }
    rows.extend(state.error.clone().or_else(|| status.issue.clone()).map(Row::Issue));
    if state.on() && status.on && status.hold.is_none() {
        if !status.devices.is_empty() {
            rows.push(Row::Devices);
        }
        if !(status.long_templates.is_empty() && status.long_signatures.is_empty()) {
            rows.push(Row::TooLong);
        }
    }
    let something_there = match status.hold {
        Some(ICloudHold::Emptied) => false,
        Some(ICloudHold::Key) => true,
        None => status.on || !status.mailboxes.is_empty(),
    };
    if something_there {
        rows.push(Row::Erase);
    }
    rows
}

/// The line under the switch's title; none where a row of its own says more.
fn note(state: &ICloudState, now: i64, lang: Lang) -> Option<String> {
    let status = &state.status;
    if state.working == Some(Work::TurnOn) {
        return Some(lang.t("正在开启…"));
    }
    if !state.on() {
        return Some(lang.t(ABOUT));
    }
    if status.hold.is_some() {
        return None;
    }
    let count = status.mailboxes.len().to_string();
    Some(match status.last_synced_at {
        Some(at) if now - at < MINUTE => lang.tf("{0} 个邮箱 · 刚刚同步", &[&count]),
        Some(at) => lang.tf("{0} 个邮箱 · 同步于 {1}", &[&count, &dates::short(at, lang)]),
        None => lang.t(ABOUT),
    })
}

/// This Mac, then the devices that synced last. A device takes part in a round a day at least while
/// it is used, so the day says whether it still does.
fn in_order(devices: &[ICloudDevice]) -> Vec<&ICloudDevice> {
    let mut devices: Vec<&ICloudDevice> = devices.iter().collect();
    devices.sort_by_key(|device| (!device.this_device, std::cmp::Reverse(device.last_seen)));
    devices
}

/// The day a device last synced. It is one of UTC's, the same for every device.
fn day(last_seen: i64, now: i64, lang: Lang) -> String {
    match now.div_euclid(DAY) - last_seen.div_euclid(DAY) {
        ..=0 => lang.t("今天"),
        1 => lang.t("昨天"),
        _ => dates::utc_day(last_seen, lang),
    }
}

fn too_long(status: &ICloudStatus, lang: Lang) -> Vec<String> {
    let templates = status.long_templates.iter().map(|name| lang.tf("模板「{0}」", &[name]));
    templates.chain(status.long_signatures.iter().map(|email| lang.tf("{0} 的签名", &[email]))).collect()
}

fn title(t: &Theme, text: String) -> Div {
    div().text_size(px(12.)).line_height(px(18.)).font_weight(FontWeight::MEDIUM).text_color(t.ink).child(text)
}

fn text(t: &Theme, text: String) -> Div {
    div().text_size(px(12.)).line_height(px(16.5)).text_color(t.ink_2).child(text)
}

fn row() -> Div {
    div().flex().flex_col().gap(px(6.)).px(px(16.)).py(px(12.))
}

impl WaftApp {
    /// The card, where this copy of Waft can use iCloud.
    pub(in crate::app::settings) fn icloud_card(&self, cx: &mut Context<Self>) -> Option<Div> {
        let state = &self.settings.icloud;
        if state.status.access == ICloudAccess::Unsupported {
            return None;
        }
        let drawn = rows(state).into_iter().map(|row| {
            Some(match row {
                Row::Switch => self.icloud_switch_row(cx),
                Row::TurnOff => self.icloud_question(Question::TurnOff, cx).into_any_element(),
                Row::SignedOut => self.icloud_signed_out(cx),
                Row::Hold(ICloudHold::Key) => self.icloud_waits_for_key(cx),
                Row::Hold(ICloudHold::Emptied) => self.icloud_emptied(cx),
                Row::Issue(source) => self.icloud_issue(&source),
                Row::Devices => self.icloud_devices(),
                Row::TooLong => self.icloud_too_long(),
                Row::Erase => self.icloud_erase(cx),
            })
        });
        Some(card(self.theme(), self.settings_palette(), drawn.collect()))
    }

    fn icloud_switch_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let state = &self.settings.icloud;
        let still = state.working.is_some() || state.status.access != ICloudAccess::Ready;
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .px(px(16.))
            .py(px(12.))
            .child(
                div()
                    .id("icloud-title")
                    .min_w_0()
                    .flex_1()
                    .child(div().text_size(px(13.)).line_height(px(17.875)).font_weight(FontWeight::MEDIUM).text_color(t.ink).child(lang.t("用 iCloud 同步")))
                    .children(note(state, chrono::Utc::now().timestamp_millis(), lang).map(|note| text(t, note).mt(px(2.)).text_color(t.ink_3)))
                    .when(!still, |d| d.on_click(cx.listener(|app, _, window, cx| app.icloud_switch(window, cx)))),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .children((state.working == Some(Work::TurnOn)).then(|| spinner("icloud-turn-on", 14., t.ink_2)))
                    .child(
                        switch(self.settings_palette(), "icloud-switch", state.on())
                            .role(gpui::Role::Switch)
                            .aria_label(lang.t("用 iCloud 同步"))
                            .children(probe("icloud-switch"))
                            .aria_toggled(if state.on() { gpui::Toggled::True } else { gpui::Toggled::False })
                            .when(state.status.access != ICloudAccess::Ready, |d| d.opacity(0.5))
                            .when(!still, |d| d.on_click(cx.listener(|app, _, window, cx| app.icloud_switch(window, cx)))),
                    ),
            )
            .into_any_element()
    }

    /// What is asked before `question`'s answer is carried out, in the place of what asked for it.
    fn icloud_question(&self, question: Question, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let lang = self.lang;
        let (heading, what, yes) = match question {
            Question::TurnOff => (Some("停止用 iCloud 同步？"), "这台 Mac 上的邮箱和设置都会保留，其他设备照常同步。", "停止同步"),
            Question::Erase => (Some("删除 iCloud 里的数据？"), "所有设备都会停止同步，各自的邮箱和设置都会保留。", "删除"),
            Question::StartOver => (None, "iCloud 里现有的内容会被换掉。", "重新开始"),
        };
        let place = self.settings.icloud.buttons.clone();
        row()
            .child(div().flex().flex_col().children(heading.map(|heading| title(t, lang.t(heading)))).child(note_text(t, lang.t(what))))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(BUTTONS_GAP))
                    .child(canvas(move |bounds, _, _| place.set(Some(bounds)), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                    .child(
                        press_button(t, "icloud-keep", lang.t("取消"), None, Variant::Ghost, Size::Sm, false, None, false)
                            .children(probe("icloud-keep"))
                            .on_click(cx.listener(|app, _, window, cx| app.icloud_ask(None, window, cx))),
                    )
                    .child(
                        press_button(t, "icloud-confirm", lang.t(yes), None, Variant::Danger, Size::Sm, false, None, false)
                            .children(probe("icloud-confirm"))
                            .on_click(cx.listener(move |app, _, window, cx| app.icloud_answer(question, window, cx))),
                    ),
            )
    }

    pub(super) fn apple_account_button(&self, id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        small_button(self.theme(), id, self.lang.t("打开系统设置"), Variant::Ghost, Some("external-link"), false)
            .on_click(cx.listener(|app, _, _, cx| app.open_apple_account(cx)))
            .into_any_element()
    }

    fn icloud_signed_out(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .py(px(8.))
            .child(note_text(self.theme(), self.lang.t("请先在系统设置里登录 iCloud。")).flex_1().min_w_0())
            .child(div().flex_none().mr(px(-8.)).child(self.apple_account_button("icloud-sign-in", cx)))
            .into_any_element()
    }

    /// 正在等 iCloud 钥匙串, with the way out for someone whose key never comes.
    fn icloud_waits_for_key(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let state = &self.settings.icloud;
        if state.asking == Some(Question::StartOver) {
            return self.icloud_question(Question::StartOver, cx).into_any_element();
        }
        let working = state.working.is_some();
        let mark = div().flex_none().mt(px(2.)).child(spinner("icloud-key", 14., t.accent));
        let ways = div()
            .ml(px(-8.))
            .flex()
            .flex_wrap()
            .gap(px(4.))
            .child(self.apple_account_button("icloud-passwords", cx))
            .child(
                small_button(t, "icloud-start-over", lang.t("用这台 Mac 上的内容重新开始"), Variant::Ghost, None, working)
                    .children(probe("icloud-start-over"))
                    .when(!working, |d| d.on_click(cx.listener(|app, _, window, cx| app.icloud_ask(Some(Question::StartOver), window, cx)))),
            );
        self.icloud_wait(mark.into_any_element(), "正在等 iCloud 钥匙串", KEY_HELP, ways.into_any_element())
    }

    fn icloud_emptied(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let working = self.settings.icloud.working.is_some();
        let mark = div().flex_none().mt(px(2.)).child(icon("alert-triangle", 14., t.amber));
        let again = press_button(
            t,
            "icloud-upload",
            self.lang.t("重新存入 iCloud"),
            working.then(|| spinner("icloud-upload-spin", 14., t.ink)),
            Variant::Subtle,
            Size::Sm,
            true,
            None,
            working,
        )
        .when(!working, |d| d.on_click(cx.listener(|app, _, window, cx| app.icloud_work(Work::Upload, |_, _, _| {}, window, cx))));
        self.icloud_wait(
            mark.into_any_element(),
            "iCloud 里的数据不见了",
            "可能是在系统设置里删除了，或者换了 Apple 账户。这台 Mac 上的邮箱和设置都还在。",
            div().mt(px(2.)).flex().child(again).into_any_element(),
        )
    }

    /// Why sync waits, and what the reader can do.
    fn icloud_wait(&self, mark: AnyElement, heading: &str, what: &str, ways: AnyElement) -> AnyElement {
        let t = self.theme();
        div()
            .flex()
            .items_start()
            .gap(px(8.))
            .px(px(16.))
            .py(px(12.))
            .child(mark)
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(title(t, self.lang.t(heading)))
                    .child(text(t, self.lang.t(what)))
                    .child(ways),
            )
            .into_any_element()
    }

    fn icloud_issue(&self, source: &str) -> AnyElement {
        let t = self.theme();
        div().px(px(16.)).py(px(10.)).break_words().text_size(px(12.)).line_height(px(18.)).text_color(t.amber).child(self.lang.diagnostic(source)).into_any_element()
    }

    fn icloud_devices(&self) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let now = chrono::Utc::now().timestamp_millis();
        let devices = in_order(&self.settings.icloud.status.devices).into_iter().map(|device| {
            let glyph = match device.kind.as_str() {
                "iphone" => "smartphone",
                "ipad" => "tablet",
                _ => "laptop",
            };
            let when = if device.this_device { lang.t("这台 Mac") } else { day(device.last_seen, now, lang) };
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(icon(glyph, 14., t.ink_2))
                .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).line_height(px(19.5)).text_color(t.ink).child(device.name.clone()))
                .child(div().flex_none().text_size(px(12.)).line_height(px(18.)).text_color(t.ink_3).child(when))
        });
        row().child(title(t, lang.t("正在同步的设备"))).children(devices).into_any_element()
    }

    fn icloud_too_long(&self) -> AnyElement {
        let separator = if self.lang.is_cjk() { "、" } else { ", " };
        let names = too_long(&self.settings.icloud.status, self.lang).join(separator);
        let said = note_text(self.theme(), self.lang.tf("太长，没有同步：{0}", &[&names]));
        said.px(px(16.)).py(px(10.)).break_words().into_any_element()
    }

    fn icloud_erase(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let state = &self.settings.icloud;
        if state.asking == Some(Question::Erase) {
            return self.icloud_question(Question::Erase, cx).into_any_element();
        }
        let working = state.working.is_some();
        let erasing = (state.working == Some(Work::Erase)).then(|| spinner("icloud-erase-spin", 14., t.red));
        let label = self.lang.t("删除 iCloud 里的数据");
        div()
            .flex()
            .px(px(6.))
            .py(px(6.))
            .child(
                press_button(t, "icloud-erase", label, erasing, Variant::Danger, Size::Sm, false, None, working)
                    .children(probe("icloud-erase"))
                    .when(!working, |d| d.on_click(cx.listener(|app, _, window, cx| app.icloud_ask(Some(Question::Erase), window, cx)))),
            )
            .into_any_element()
    }
}

pub(super) const KEY_HELP: &str =
    "解密用的钥匙由 iCloud 钥匙串送来，通常只要几分钟。一直没有来的话，请在每台设备的系统设置里打开 iCloud 的“密码”。";

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-24 08:00 UTC.
    const NOW: i64 = 1_798_099_200_000;

    fn on() -> ICloudState {
        let device = |name: &str, kind: &str, days: i64, this_device| ICloudDevice {
            name: name.into(),
            kind: kind.into(),
            last_seen: (NOW / DAY - days) * DAY,
            this_device,
        };
        ICloudState {
            status: ICloudStatus {
                access: ICloudAccess::Ready,
                on: true,
                last_synced_at: Some(NOW - 20_000),
                mailboxes: vec!["alex@lumen.example".into(), "mara@example.test".into()],
                devices: vec![device("iPad", "ipad", 9, false), device("iPhone", "iphone", 1, false), device("MacBook Pro", "mac", 0, true)],
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn the_card_shows_what_the_state_calls_for() {
        use Row::*;
        let mut state = ICloudState::default();
        state.status.access = ICloudAccess::Ready;
        assert_eq!(rows(&state), [Switch], "nothing in iCloud yet");
        state.status.mailboxes = vec!["alex@lumen.example".into()];
        assert_eq!(rows(&state), [Switch, Erase], "another device put something there");

        let mut state = on();
        assert_eq!(rows(&state), [Switch, Devices, Erase]);
        state.asking = Some(Question::TurnOff);
        assert_eq!(rows(&state), [Switch, TurnOff, Devices, Erase]);
        state.asking = None;
        state.working = Some(Work::TurnOff);
        assert_eq!(rows(&state), [Switch, Erase]);
        state.working = None;
        state.status.long_signatures = vec!["alex@lumen.example".into()];
        state.status.issue = Some("无法使用 iCloud 钥匙串（-34018）".into());
        assert_eq!(rows(&state), [Switch, Issue("无法使用 iCloud 钥匙串（-34018）".into()), Devices, TooLong, Erase]);
        // What the reader has just asked for matters more than the last round.
        state.error = Some("无法生成 iCloud 加密密钥".into());
        assert_eq!(rows(&state)[1], Issue("无法生成 iCloud 加密密钥".into()));

        // What the others share is listed once this Mac takes part.
        let mut state = on();
        state.status.on = false;
        state.working = Some(Work::TurnOn);
        assert_eq!(rows(&state), [Switch, Erase]);

        let mut state = on();
        state.status.hold = Some(ICloudHold::Key);
        assert_eq!(rows(&state), [Switch, Hold(ICloudHold::Key), Erase]);
        state.status.hold = Some(ICloudHold::Emptied);
        assert_eq!(rows(&state), [Switch, Hold(ICloudHold::Emptied)], "there is nothing to delete");

        let mut state = on();
        state.status.access = ICloudAccess::SignedOut;
        state.error = Some("这台设备还没有登录 iCloud".into());
        assert_eq!(rows(&state), [Switch, SignedOut]);
    }

    #[test]
    fn the_switch_says_how_sync_stands() {
        let mut state = on();
        assert_eq!(note(&state, NOW, Lang::ZhCn).unwrap(), "2 个邮箱 · 刚刚同步");
        assert_eq!(note(&state, NOW, Lang::En).unwrap(), "Mailboxes: 2 · Synced just now");
        let later = note(&state, NOW + 5 * MINUTE, Lang::ZhCn).unwrap();
        assert_eq!(later, format!("2 个邮箱 · 同步于 {}", dates::short(NOW - 20_000, Lang::ZhCn)));
        state.status.last_synced_at = None;
        assert_eq!(note(&state, NOW, Lang::ZhCn).unwrap(), ABOUT);
        state.status.hold = Some(ICloudHold::Key);
        assert_eq!(note(&state, NOW, Lang::ZhCn), None);
        state.working = Some(Work::TurnOn);
        assert_eq!(note(&state, NOW, Lang::ZhCn).unwrap(), "正在开启…");
        assert_eq!(note(&ICloudState::default(), NOW, Lang::ZhCn).unwrap(), ABOUT);
    }

    #[test]
    fn this_mac_leads_the_devices_and_the_others_have_a_day() {
        let state = on();
        let devices: Vec<_> = in_order(&state.status.devices).into_iter().map(|d| (d.name.as_str(), day(d.last_seen, NOW, Lang::ZhCn))).collect();
        assert_eq!(devices, [("MacBook Pro", "今天".into()), ("iPhone", "昨天".into()), ("iPad", "2026年12月15日".to_owned())]);
        // Late in a western evening it is the next day in UTC, where both days are counted.
        assert_eq!(day(NOW / DAY * DAY, NOW + 15 * 3_600_000, Lang::En), "Today");
        assert_eq!(day((NOW / DAY + 1) * DAY, NOW, Lang::En), "Today", "that device's clock is ahead");
    }

    #[test]
    fn what_is_too_long_is_named() {
        let mut state = on();
        state.status.long_templates = vec!["季度回顾".into()];
        state.status.long_signatures = vec!["alex@lumen.example".into()];
        assert_eq!(too_long(&state.status, Lang::ZhCn), ["模板「季度回顾」", "alex@lumen.example 的签名"]);
    }
}
