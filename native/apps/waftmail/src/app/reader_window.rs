//! A conversation in a window of its own: a double click on its row in the list, or 在新窗口打开
//! in the row's menu, as a double click opens a message in Outlook. The window is the reader
//! and nothing else: the subject, who it is from and to, the bodies and their attachments,
//! with 回复, 全部回复 and 转发 above them. Text is selected, copied, translated and searched
//! as in the main window's reader.
//!
//! The window shows a [`WaftApp`] of its own, made for the one conversation
//! ([`WaftApp::own_window`]). It reads through the same mail core, but the mail code, its
//! events, the Agent bridge, the decision model and the updater belong to the main window
//! alone and are not started again. Whatever writes a message is handed to the main window:
//! a compose window reports back to the app that opened it when the message is sent or saved
//! (撤销发送, the drafts' reload), and that app must still be there when this window has been
//! closed. So the main window stays while one of these is open (src/system/release.rs).
//!
//! Locked, the window is the lock screen, as every window is (app/lock.rs).

use gpui::{
    div, point, prelude::*, px, size, AnyElement, App, Bounds, Context, Div, Global, MouseButton, SharedString, TitlebarOptions, Window, WindowBounds,
    WindowHandle, WindowOptions,
};

use super::{reader, title_tip, Options, WaftApp};
use crate::compose::{ForwardMail, ReplyAllMail, ReplyMail, ReplyMode};
use crate::model::Mailbox;
use crate::widgets::{icon, liquid_pill, seg, seg_divider, Hairline};

/// The window's key context. The main window's single keys (`MailWindow`) don't apply here:
/// there is no list to move in, and nothing to archive or file from this window.
pub(crate) const KEY_CONTEXT: &str = "ReaderWindow";
/// Where R, ⇧R and F answer the conversation: not while a menu or dialog is open, nor in the
/// body, which keeps its keys.
pub(crate) const KEYS: &str = "ReaderWindow && !Menu && !Confirm && !MailBody";

const WIDTH: f32 = 860.;
const HEIGHT: f32 = 760.;
const MIN_WIDTH: f32 = 480.;
const MIN_HEIGHT: f32 = 360.;
/// Each further window opens this much down and right of the one before.
const CASCADE: f32 = 28.;

/// The conversations open in a window of their own, and those whose window is being opened.
#[derive(Default)]
struct ReaderWindows {
    open: Vec<(String, WindowHandle<WaftApp>)>,
    pending: Vec<String>,
}

impl Global for ReaderWindows {}

/// How many of these windows are open or opening. The hidden main window is kept while there
/// is one (src/system/release.rs).
pub(crate) fn open_count(cx: &App) -> usize {
    let Some(windows) = cx.try_global::<ReaderWindows>() else { return 0 };
    let live: Vec<_> = cx.windows().into_iter().map(|w| w.window_id()).collect();
    windows.pending.len() + windows.open.iter().filter(|(_, handle)| live.contains(&handle.window_id())).count()
}

/// Whether a click on a row opens the conversation in a window of its own: the second click
/// of a plain double click. With Shift, ⌘ or Ctrl the clicks pick rows (app/multiselect.rs).
pub(super) fn opens_own_window(click_count: usize, m: gpui::Modifiers) -> bool {
    click_count >= 2 && !m.shift && !m.platform && !m.control && !m.alt
}

/// The window's title: the subject, as the system's window list and the title bar show it.
fn window_title(subject: &str, no_subject: String) -> String {
    let subject = subject.split_whitespace().collect::<Vec<_>>().join(" ");
    if subject.is_empty() { no_subject } else { subject }
}

/// Where the next window opens: down and right of the main window's corner, a step further
/// for each one already open.
fn window_bounds(main: Bounds<gpui::Pixels>, others: usize) -> Bounds<gpui::Pixels> {
    let step = 40. + (others % 8) as f32 * CASCADE;
    Bounds::new(point(main.origin.x + px(step), main.origin.y + px(step)), size(px(WIDTH), px(HEIGHT)))
}

impl WaftApp {
    /// Opens the conversation in a window of its own, or brings the one it has to the front.
    pub(super) fn open_in_window(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // From the main window only: a window of this kind has no list to open another from.
        if self.own_window {
            return;
        }
        let Some(thread) = self.mailbox.thread(id).cloned() else { return };
        if !cx.has_global::<ReaderWindows>() {
            cx.set_global(ReaderWindows::default());
        }
        // Forget windows that are gone.
        let live: Vec<_> = cx.windows().into_iter().map(|w| w.window_id()).collect();
        cx.global_mut::<ReaderWindows>().open.retain(|(_, handle)| live.contains(&handle.window_id()));
        let windows = cx.global::<ReaderWindows>();
        if let Some(handle) = windows.open.iter().find(|(open, _)| open == id).map(|(_, handle)| *handle) {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
            return;
        }
        // Opening is asynchronous: a second request for the same conversation meanwhile does nothing.
        if windows.pending.iter().any(|pending| pending == id) {
            return;
        }
        let bounds = window_bounds(window.bounds(), windows.open.len() + windows.pending.len());
        // What the window knows of the mailbox: the mailboxes and folders as they are now, and
        // this conversation as the one open outside a list (`Mailbox::detached`). It has no list.
        let mailbox = Mailbox {
            core: self.mailbox.core.clone(),
            now_ms: self.mailbox.now_ms,
            accounts: self.mailbox.accounts.clone(),
            folders: self.mailbox.folders.clone(),
            threads: Vec::new(),
            detached: Some(thread.clone()),
            sample: Vec::new(),
            first_page_more: false,
            bodies: Default::default(),
        };
        let options = Options { lang: self.lang, theme: self.theme_choice, backdrop: false, select: Some(thread.id.clone()), demo: None, mail: None };
        let window_options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // The main window's screen: GPUI would put the frame on the main screen.
            display_id: window.display(cx).map(|d| d.id()),
            // The system's own title bar on Windows and Linux, as for the main window (main.rs).
            titlebar: Some(TitlebarOptions {
                title: Some(window_title(&thread.subject, self.lang.t("(无主题)")).into()),
                appears_transparent: cfg!(target_os = "macos"),
                traffic_light_position: Some(point(px(16.), px(19.))),
            }),
            window_min_size: Some(size(px(MIN_WIDTH), px(MIN_HEIGHT))),
            app_id: Some(crate::identity::IDENTIFIER.into()),
            ..Default::default()
        };
        let id = thread.id;
        cx.global_mut::<ReaderWindows>().pending.push(id.clone());
        let opening = cx.open_window(window_options, move |window, cx| {
            let view = cx.new(|cx| WaftApp::build(mailbox, options, true, window, cx));
            window.focus(&view.read(cx).focus.clone(), cx);
            view
        });
        let app: &mut App = cx;
        app.spawn(async move |cx| {
            let opened = opening.await;
            cx.update(|cx| {
                cx.global_mut::<ReaderWindows>().pending.retain(|pending| *pending != id);
                match opened {
                    Ok(handle) => {
                        cx.global_mut::<ReaderWindows>().open.push((id, handle));
                        let _ = handle.update(cx, |_, window, _| window.activate_window());
                    }
                    Err(e) => eprintln!("[waftmail-native] 无法在新窗口打开邮件: {e:#}"),
                }
            })
        })
        .detach();
    }

    /// Runs `f` in the main window, once the current update is over. What opens a compose
    /// window goes this way from a window of its own (see the module's note).
    pub(super) fn in_main_window(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut WaftApp, &mut Window, &mut Context<WaftApp>) + 'static) {
        let Some(main) = crate::system::main_window(cx) else {
            eprintln!("[waftmail-native] no main window to write the message in");
            return;
        };
        cx.defer(move |cx| {
            let _ = main.handle.update(cx, |app, window, cx| f(app, window, cx));
        });
    }

    /// The toolbar of a window of its own: 回复, 全部回复 and 转发. It sits in the window's
    /// drag region on the Mac, right of the window buttons.
    pub(super) fn own_window_toolbar(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let lang = self.lang;
        let press = |_: &gpui::MouseDownEvent, _: &mut Window, cx: &mut App| cx.stop_propagation();
        let answers = self.selected_thread().is_some() && !self.reader_waits();
        let button = |id: &'static str, name: &'static str, label: &'static str, mode: ReplyMode, cx: &mut Context<Self>| {
            let label: SharedString = lang.t(label).into();
            seg(t, id, icon(name, 15., t.ink_2))
                .w(px(38.))
                .px(px(0.))
                .role(gpui::Role::Button)
                .aria_label(label.clone())
                .on_mouse_down(MouseButton::Left, press)
                .on_click(cx.listener(move |app, _, window, cx| app.reply_to_selected(mode, window, cx)))
                .map(|d| title_tip::title(d, label, t))
        };
        div()
            .h(px(52.))
            .flex_none()
            .pr(px(16.))
            // The window buttons are over the toolbar's left on the Mac.
            .pl(px(if cfg!(target_os = "macos") { 84. } else { 16. }))
            .flex()
            .items_center()
            .gap(px(8.))
            .border_b_w(1.)
            .on_mouse_down(MouseButton::Left, |e, window, _| {
                if e.click_count >= 2 { window.titlebar_double_click() } else { window.start_window_move() }
            })
            .when(answers, |d| {
                d.child(
                    liquid_pill(t, t.paper)
                        .px(px(2.))
                        .child(button("reply", "reply", "回复", ReplyMode::Reply, cx))
                        .child(seg_divider(t))
                        .child(button("reply-all", "reply-all", "全部回复", ReplyMode::ReplyAll, cx))
                        .child(seg_divider(t))
                        .child(button("forward", "forward", "转发", ReplyMode::Forward, cx)),
                )
            })
    }

    /// The window of one conversation: the reader, and the layers its mail can open.
    pub(super) fn render_own_window(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.detail.painted = true;
        self.note_viewport(window);
        // The link Tab is on in a body, and its ring (app/link_focus.rs).
        self.note_link_focus(window);
        // Whether the subject's or a recipient's selection is the active one (reader/header_text.rs).
        self.reader.header.note(window);
        self.prepare_reader(cx);
        self.prepare_security(cx);
        let t = self.theme();
        let menu = self.render_menu(window, cx);
        let text_menu = self.render_text_menu(window, cx);
        let ai_reply = self.render_ai_reply(window, cx);
        let confirm = self.render_confirm(window, cx);
        let security_modal = self.render_security_modal(window, cx);
        let reader_files = self.render_reader_files(window, cx);
        div()
            .relative()
            .size_full()
            .flex()
            .font_family(".SystemUIFont")
            .text_color(t.ink)
            .bg(t.paper)
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(|app, _: &reader::ToggleTranslate, window, cx| app.toggle_translate(window, cx)))
            // Find in the open mail (app/reader/find.rs).
            .on_action(cx.listener(|app, _: &reader::find::FindInMail, window, cx| app.open_find(window, cx)))
            .on_action(cx.listener(|app, _: &reader::find::FindNext, window, cx| app.find_step(true, window, cx)))
            .on_action(cx.listener(|app, _: &reader::find::FindPrevious, window, cx| app.find_step(false, window, cx)))
            .on_action(cx.listener(|app, _: &ReplyMail, window, cx| app.reply_to_selected(ReplyMode::Reply, window, cx)))
            .on_action(cx.listener(|app, _: &ReplyAllMail, window, cx| app.reply_to_selected(ReplyMode::ReplyAll, window, cx)))
            .on_action(cx.listener(|app, _: &ForwardMail, window, cx| app.reply_to_selected(ReplyMode::Forward, window, cx)))
            .child(self.render_reader(cx))
            .children(security_modal)
            .children(reader_files)
            .children(self.render_link_preview(window))
            .children(self.render_toasts(window, cx))
            .children(menu)
            .children(text_menu)
            .children(ai_reply)
            .children(confirm)
            // The pointer counted as use, for the lock's wait (app/lock.rs).
            .child(super::lock::activity_probe())
            // Last: the `title`s drawn this frame to the system's tool tips (app/title_tip.rs).
            .child(title_tip::apply())
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_titled_with_the_subject_on_one_line() {
        assert_eq!(window_title("  Quarterly\n review  notes ", "(无主题)".into()), "Quarterly review notes");
        assert_eq!(window_title(" \n ", "(无主题)".into()), "(无主题)");
    }

    #[test]
    fn only_a_plain_double_click_opens_the_window() {
        let plain = gpui::Modifiers::default();
        assert!(!opens_own_window(1, plain));
        assert!(opens_own_window(2, plain));
        assert!(opens_own_window(3, plain));
        // A range or ticks picked quickly are not a double click.
        assert!(!opens_own_window(2, gpui::Modifiers { shift: true, ..plain }));
        assert!(!opens_own_window(2, gpui::Modifiers { platform: true, ..plain }));
        assert!(!opens_own_window(2, gpui::Modifiers { control: true, ..plain }));
    }

    #[test]
    fn each_window_opens_a_step_from_the_one_before_and_starts_over_after_eight() {
        let main = Bounds::new(point(px(100.), px(60.)), size(px(1200.), px(800.)));
        let at = |others| {
            let b = window_bounds(main, others);
            (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height))
        };
        assert_eq!(at(0), (140., 100., WIDTH, HEIGHT));
        assert_eq!(at(1), (168., 128., WIDTH, HEIGHT));
        assert_eq!(at(8), at(0));
    }
}
