//! 应用锁: a password asked for before the window shows any mail.
//!
//! - **When it locks.** When Waft starts; when its window is closed (it hides and keeps
//!   receiving mail) if 关闭窗口时锁定 is on; after 无操作后自动锁定's minutes without a key or
//!   the pointer; and with 立即锁定.
//! - **What a locked window is.** Only the lock screen: the mailbox is not drawn under it, so
//!   there is nothing for a key, the pointer or a screenshot to reach. Compose windows draw a
//!   notice in place of their draft (`compose/window.rs`), and the sign-in notch stays away
//!   (`system/mod.rs`).
//! - **Where the state is.** In a GPUI global, not in the view: a window hidden long enough is
//!   let go and built again (`system/release.rs`), and comes back as locked as it was.
//! - **The password.** Kept as a salted Argon2id hash with the mail data
//!   (`waftmail_core::app_lock`); checked off the window's thread. After five wrong tries
//!   the next has to wait, longer each time.
//! - **Forgotten.** There is no way round the password. 忘记密码 removes every mailbox from
//!   this computer (mail on the servers is untouched) and then the lock.
//!
//! The lock is the window's. It does not encrypt the mail database on disk.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::{canvas, div, prelude::*, px, AnyElement, App, Context, Entity, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton, Subscription, Window};
use waftmail_core::app_lock::{AppLockOptions, AppLockRecord, MIN_PASSWORD_CHARS};

use super::mail::controls::{field_style, press_button, spinner, Size, Variant};
use super::toast::ToastKind;
use super::WaftApp;
use crate::compose::input::{InputEvent, TextInput};
use crate::theme::Theme;
use crate::widgets::icon;

/// Wrong tries before the next one has to wait.
const FREE_TRIES: u32 = 5;
/// The first wait, doubled with each further wrong try, and the longest.
const FIRST_WAIT: Duration = Duration::from_secs(30);
const LONGEST_WAIT: Duration = Duration::from_secs(15 * 60);
/// How often the idle time is looked at.
const IDLE_CHECK: Duration = Duration::from_secs(5);

/// When a key or the pointer was last used in a Waft window, in milliseconds since the first
/// call. An atomic, so the pointer moving costs a store and wakes nothing.
static LAST_INPUT: AtomicU64 = AtomicU64::new(0);

fn clock_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// A key or the pointer was used.
pub(crate) fn note_input() {
    LAST_INPUT.store(clock_ms(), Ordering::Relaxed);
}

/// The lock, for every window of the app.
pub(crate) struct AppLock {
    core: Option<waftmail_core::Core>,
    record: Option<AppLockRecord>,
    /// A lock is stored but can't be read: the window stays shut, and no password opens it.
    unreadable: bool,
    locked: bool,
    failures: u32,
    retry_at: Option<Instant>,
}

impl gpui::Global for AppLock {}

/// How long the try after `failures` wrong ones has to wait.
fn wait_after(failures: u32) -> Option<Duration> {
    if failures < FREE_TRIES {
        return None;
    }
    let doubled = FIRST_WAIT.saturating_mul(1u32.checked_shl(failures - FREE_TRIES).unwrap_or(u32::MAX));
    Some(doubled.min(LONGEST_WAIT))
}

/// Reads the lock and, when one is set, starts locked. Called once, before the first window.
pub(crate) fn start(core: Option<&waftmail_core::Core>, cx: &mut App) {
    let (record, unreadable) = match core.map(|core| core.app_lock()) {
        Some(Ok(record)) => (record, false),
        Some(Err(e)) => {
            eprintln!("[waftmail-native] the app lock can't be read: {}", e.message());
            (None, true)
        }
        None => (None, false),
    };
    let locked = record.is_some() || unreadable;
    cx.set_global(AppLock { core: core.cloned(), record, unreadable, locked, failures: 0, retry_at: None });
    note_input();
    // Keys in any window count as use; nothing is taken from them.
    cx.intercept_keystrokes(|_, _, _| note_input()).detach();
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(IDLE_CHECK).await;
        cx.update(lock_if_idle);
    })
    .detach();
}

/// Whether the windows are locked.
pub(crate) fn locked(cx: &App) -> bool {
    cx.try_global::<AppLock>().is_some_and(|lock| lock.locked)
}

/// Whether a password is set.
pub(crate) fn enabled(cx: &App) -> bool {
    cx.try_global::<AppLock>().is_some_and(|lock| lock.record.is_some())
}

/// 无操作后自动锁定 and 关闭窗口时锁定 as they are set, with a password set.
pub(crate) fn options(cx: &App) -> Option<AppLockOptions> {
    cx.try_global::<AppLock>().and_then(|lock| lock.record.as_ref().map(|r| r.options))
}

/// 立即锁定, and what the timers do: every window shows the lock from its next frame.
pub(crate) fn lock_now(cx: &mut App) {
    if !enabled(cx) || locked(cx) {
        return;
    }
    cx.global_mut::<AppLock>().locked = true;
    cx.refresh_windows();
}

/// Locked and unlocked for a demo with no password set (src/system/demo.rs).
#[cfg(feature = "e2e-drivers")]
pub(crate) fn pretend_locked(on: bool, cx: &mut App) {
    cx.global_mut::<AppLock>().locked = on;
    if !on {
        crate::system::open_waiting_files(cx);
    }
    cx.refresh_windows();
}

/// The main window was closed to the background (`system/window.rs`).
pub(crate) fn window_hidden(cx: &mut App) {
    if options(cx).is_some_and(|o| o.lock_on_hide) {
        lock_now(cx);
    }
}

fn lock_if_idle(cx: &mut App) {
    let Some(minutes) = options(cx).map(|o| o.idle_minutes).filter(|m| *m > 0) else { return };
    let idle = clock_ms().saturating_sub(LAST_INPUT.load(Ordering::Relaxed));
    if idle >= u64::from(minutes) * 60_000 {
        lock_now(cx);
    }
}

/// Counts the pointer as use wherever it is in the window, under a dialog or not: a canvas
/// that draws nothing and listens to the window's pointer events.
pub(crate) fn activity_probe() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |_, _, window, _| {
            window.on_mouse_event(|_: &gpui::MouseMoveEvent, _, _, _| note_input());
            window.on_mouse_event(|_: &gpui::MouseDownEvent, _, _, _| note_input());
            window.on_mouse_event(|_: &gpui::ScrollWheelEvent, _, _, _| note_input());
        },
    )
    .absolute()
    .size_0()
}

/// What 无操作后自动锁定 offers: minutes, and the words for them.
pub(crate) fn idle_choices() -> Vec<(String, String)> {
    [(0, "从不"), (1, "1 分钟"), (5, "5 分钟"), (15, "15 分钟"), (30, "30 分钟"), (60, "1 小时")]
        .into_iter()
        .map(|(minutes, words)| (minutes.to_string(), words.to_owned()))
        .collect()
}

/// The lock screen's own state, made when the window locks.
pub(crate) struct Screen {
    input: Entity<TextInput>,
    focus: FocusHandle,
    focused: bool,
    checking: bool,
    error: Option<String>,
    forgot: Forgot,
    _events: Subscription,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Forgot {
    /// The password field.
    No,
    /// What forgetting costs, and the two buttons.
    Asked,
    /// The mailboxes are being removed.
    Removing,
}

/// What Settings' dialog is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DialogMode {
    Set,
    Change,
    TurnOff,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Slot {
    Current,
    New,
    Confirm,
}

/// 设置应用锁密码 / 修改密码 / 关闭应用锁.
pub(crate) struct Dialog {
    mode: DialogMode,
    fields: Vec<(Slot, Entity<TextInput>)>,
    focused: Option<Slot>,
    error: Option<String>,
    saving: bool,
    focus: FocusHandle,
    _events: Vec<Subscription>,
}

impl Dialog {
    fn text(&self, slot: Slot, cx: &App) -> String {
        self.fields.iter().find(|(s, _)| *s == slot).map(|(_, input)| input.read(cx).text().to_owned()).unwrap_or_default()
    }
}

#[derive(Default)]
pub(crate) struct LockState {
    screen: Option<Screen>,
    pub(crate) dialog: Option<Dialog>,
    /// A notification clicked while locked: its conversation opens once the window is.
    pub(crate) pending_conversation: Option<String>,
}

fn password_input(placeholder: String, t: &Theme, window: &mut Window, cx: &mut Context<WaftApp>) -> Entity<TextInput> {
    let style = field_style(t, 13., 19.5);
    cx.new(|cx| {
        let mut input = TextInput::new(placeholder, style, window, cx);
        input.secret = true;
        input.spellcheck = false;
        input
    })
}

impl WaftApp {
    // ------------------------------------------------------------------ the lock screen

    /// Whether the window is locked, with the lock screen's field made (and focused) or
    /// dropped to match. Called as the window is drawn.
    pub(super) fn sync_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let locked = locked(cx);
        if locked && self.lock.screen.is_none() {
            let t = self.theme();
            let input = password_input(self.lang.t("应用锁密码"), t, window, cx);
            let events = cx.subscribe_in(&input, window, |app, _, event: &InputEvent, window, cx| app.lock_screen_event(event, window, cx));
            window.focus(&input.read(cx).focus_handle(cx), cx);
            // Nothing that was open stays open behind the lock.
            self.lock.dialog = None;
            self.lock.screen = Some(Screen {
                input,
                focus: cx.focus_handle(),
                focused: true,
                checking: false,
                error: None,
                forgot: Forgot::No,
                _events: events,
            });
        } else if !locked && self.lock.screen.take().is_some() {
            window.focus(&self.focus, cx);
        }
        locked
    }

    fn lock_screen_event(&mut self, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            InputEvent::Changed => {
                if let Some(screen) = self.lock.screen.as_mut() {
                    screen.error = None;
                }
            }
            InputEvent::Focused | InputEvent::Blurred => {
                if let Some(screen) = self.lock.screen.as_mut() {
                    screen.focused = *event == InputEvent::Focused;
                }
            }
            InputEvent::Enter => self.submit_unlock(window, cx),
            _ => {}
        }
        cx.notify();
    }

    /// How long the next try still has to wait.
    fn unlock_wait(cx: &App) -> Option<Duration> {
        let at = cx.try_global::<AppLock>()?.retry_at?;
        at.checked_duration_since(Instant::now()).filter(|left| !left.is_zero())
    }

    /// 解锁: the password checked against the hash, off the window's thread.
    fn submit_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if Self::unlock_wait(cx).is_some() {
            return;
        }
        let Some(screen) = self.lock.screen.as_mut().filter(|s| !s.checking && s.forgot == Forgot::No) else { return };
        let password = screen.input.read(cx).text().to_owned();
        if password.is_empty() {
            return;
        }
        // The field is emptied at once: nothing typed is left in it, right or wrong.
        screen.input.update(cx, |input, cx| input.set_text("", cx));
        screen.checking = true;
        screen.error = None;
        cx.notify();
        let record = cx.try_global::<AppLock>().and_then(|lock| lock.record.clone());
        let check = cx.background_spawn(async move { record.is_some_and(|record| record.verify(&password)) });
        cx.spawn_in(window, async move |this, cx| {
            let right = check.await;
            let _ = this.update_in(cx, |app, window, cx| app.unlock_checked(right, window, cx));
        })
        .detach();
    }

    fn unlock_checked(&mut self, right: bool, window: &mut Window, cx: &mut Context<Self>) {
        let lang = self.lang;
        if right {
            let lock = cx.global_mut::<AppLock>();
            lock.locked = false;
            lock.failures = 0;
            lock.retry_at = None;
            note_input();
            self.lock.screen = None;
            window.focus(&self.focus, cx);
            if let Some(id) = self.lock.pending_conversation.take() {
                self.show_conversation(&id, window, cx);
            }
            crate::system::open_waiting_files(cx);
            cx.refresh_windows();
            return;
        }
        let lock = cx.global_mut::<AppLock>();
        lock.failures += 1;
        let wait = wait_after(lock.failures);
        lock.retry_at = wait.map(|wait| Instant::now() + wait);
        if let Some(screen) = self.lock.screen.as_mut() {
            screen.checking = false;
            screen.error = Some(lang.t("密码不正确"));
        }
        if wait.is_some() {
            self.tick_unlock_wait(cx);
        }
        cx.notify();
    }

    /// Redraws the seconds left once a second until the wait is over.
    fn tick_unlock_wait(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let waiting = this.update(cx, |_, cx| {
                cx.notify();
                Self::unlock_wait(cx).is_some()
            });
            if !matches!(waiting, Ok(true)) {
                break;
            }
        })
        .detach();
    }

    /// 忘记密码's last button: every mailbox removed from this computer, then the lock.
    fn reset_forgotten_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(screen) = self.lock.screen.as_mut().filter(|s| s.forgot == Forgot::Asked) else { return };
        screen.forgot = Forgot::Removing;
        screen.error = None;
        cx.notify();
        // The mailboxes go first and the lock last, in the core (`Core::forget_app_lock`).
        let core = self.mailbox.core.clone();
        let work = cx.background_spawn(async move {
            match core {
                Some(core) => core.forget_app_lock().await.map_err(|e| e.message().to_owned()),
                None => Ok(()),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let done = work.await;
            let _ = this.update_in(cx, |app, window, cx| {
                let lang = app.lang;
                match done {
                    Ok(()) => {
                        let lock = cx.global_mut::<AppLock>();
                        lock.record = None;
                        lock.unreadable = false;
                        lock.locked = false;
                        lock.failures = 0;
                        lock.retry_at = None;
                        app.lock.screen = None;
                        app.lock.pending_conversation = None;
                        crate::system::forget_waiting_files(cx);
                        window.focus(&app.focus, cx);
                        app.refresh_mailbox(None, window, cx);
                        app.toast(ToastKind::Success, lang.t("已移除本机的邮箱，应用锁已关闭"), None, cx);
                        cx.refresh_windows();
                    }
                    Err(message) => {
                        if let Some(screen) = app.lock.screen.as_mut() {
                            screen.forgot = Forgot::Asked;
                            screen.error = Some(lang.diagnostic(&message));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The locked window: the lock, the field and 解锁, or what forgetting the password costs.
    pub(super) fn render_lock_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // A dialog open when the window locked does not hold it once hidden (app/released.rs).
        super::released::note_layers(false);
        let t = self.theme();
        let lang = self.lang;
        let Some(screen) = self.lock.screen.as_ref() else { return div().size_full().bg(t.list_bg).into_any_element() };
        let unreadable = cx.try_global::<AppLock>().is_some_and(|lock| lock.unreadable);
        let wait = Self::unlock_wait(cx);
        let forgot = screen.forgot;
        let typed = !screen.input.read(cx).text().is_empty();
        let ready = typed && !screen.checking && wait.is_none();
        let input_focus = screen.input.read(cx).focus_handle(cx);
        let width = (f32::from(window.viewport_size().width) - 48.).min(340.);

        let field = div()
            .id("app-lock-field")
            .min_w_0()
            .flex_1()
            .h(px(36.))
            .rounded(px(10.))
            .border_1()
            .border_color(if screen.focused { t.accent } else { t.border })
            .bg(t.surface)
            .px(px(12.))
            .flex()
            .items_center()
            .when(screen.checking || wait.is_some(), |d| d.opacity(0.6))
            .child(div().flex_1().min_w_0().child(screen.input.clone()));
        let leading = screen.checking.then(|| spinner("app-lock-spin", 14., gpui::white().into()));
        let unlock = press_button(t, "app-lock-unlock", lang.t(if screen.checking { "验证中…" } else { "解锁" }), leading, Variant::Primary, Size::Md, false, Some(16.), !ready)
            .h(px(36.))
            .when(ready, |d| d.on_click(cx.listener(|app, _, window, cx| app.submit_unlock(window, cx))));

        let note = |text: String, color| div().text_size(px(13.)).line_height(px(19.5)).text_color(color).text_center().child(text);
        let message = if let Some(wait) = wait {
            let seconds = wait.as_secs() + 1;
            let words = if seconds >= 60 {
                lang.tf("输错次数过多，请在 {0} 分钟后重试", &[&seconds.div_ceil(60).to_string()])
            } else {
                lang.tf("输错次数过多，请在 {0} 秒后重试", &[&seconds.to_string()])
            };
            Some(note(words, t.red))
        } else {
            screen.error.clone().map(|error| note(error, t.red))
        };

        let link = |id: &'static str, words: String| {
            div()
                .id(id)
                .text_size(px(13.))
                .line_height(px(19.5))
                .text_color(t.ink_3)
                .hover(|s| s.text_color(t.ink))
                .child(words)
        };

        let body: AnyElement = match forgot {
            Forgot::No if !unreadable => div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.))
                .child(div().w_full().flex().items_center().gap(px(8.)).child(field).child(unlock))
                .children(message)
                .child(link("app-lock-forgot", lang.t("忘记密码？")).on_click(cx.listener(|app, _, window, cx| {
                    if let Some(screen) = app.lock.screen.as_mut() {
                        screen.forgot = Forgot::Asked;
                        screen.error = None;
                        // The field is not drawn now: the keys (Escape) go to the screen.
                        window.focus(&screen.focus, cx);
                    }
                    cx.notify();
                })))
                .into_any_element(),
            _ => {
                let removing = forgot == Forgot::Removing;
                let leading = removing.then(|| spinner("app-lock-reset-spin", 14., t.red));
                let reset = press_button(
                    t,
                    "app-lock-reset",
                    lang.t(if removing { "正在移除…" } else { "移除本机所有邮箱并关闭应用锁" }),
                    leading,
                    Variant::Danger,
                    Size::Md,
                    false,
                    None,
                    removing,
                )
                .border_1()
                .border_color(t.border)
                .when(!removing, |d| d.on_click(cx.listener(|app, _, window, cx| app.reset_forgotten_lock(window, cx))));
                let back = press_button(t, "app-lock-back", lang.t("返回"), None, Variant::Subtle, Size::Md, false, None, removing)
                    .when(!removing && !unreadable, |d| {
                        d.on_click(cx.listener(|app, _, window, cx| {
                            if let Some(screen) = app.lock.screen.as_mut() {
                                screen.forgot = Forgot::No;
                                screen.error = None;
                                let focus = screen.input.read(cx).focus_handle(cx);
                                window.focus(&focus, cx);
                            }
                            cx.notify();
                        }))
                    });
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .w_full()
                            .rounded(px(10.))
                            .bg(t.wash)
                            .p(px(12.))
                            .text_size(px(13.))
                            .line_height(px(20.5833))
                            .text_color(t.ink_2)
                            .child(lang.t(if unreadable {
                                "应用锁的数据无法读取，密码无法验证。只能移除这台电脑上的所有邮箱来关闭应用锁。"
                            } else {
                                "应用锁密码无法找回。要重新进入 Waft，只能移除这台电脑上的所有邮箱账号，连同本机的邮件、草稿和附件缓存。"
                            }))
                            .child(div().mt(px(6.)).child(lang.t("邮件服务器上的邮件不受影响，之后可以重新添加邮箱。"))),
                    )
                    .children(screen.error.clone().map(|error| note(error, t.red)))
                    .child(div().flex().flex_wrap().justify_center().gap(px(8.)).when(!unreadable, |d| d.child(back)).child(reset))
                    .into_any_element()
            }
        };

        div()
            .id("app-lock")
            .relative()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.list_bg)
            .text_color(t.ink)
            .key_context("AppLock")
            .track_focus(&screen.focus)
            // The mailbox is not drawn, so its shortcuts have nothing to act on. Only Escape
            // is taken here: a key stopped on its way up would not reach the field as text.
            .on_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" {
                    cx.stop_propagation();
                    if let Some(screen) = app.lock.screen.as_mut().filter(|s| s.forgot == Forgot::Asked) {
                        screen.forgot = Forgot::No;
                        screen.error = None;
                        let focus = screen.input.read(cx).focus_handle(cx);
                        window.focus(&focus, cx);
                        cx.notify();
                    }
                }
            }))
            .on_action(|_: &super::Copy, _, cx| cx.stop_propagation())
            .on_action(|_: &super::ToggleSidebar, _, cx| cx.stop_propagation())
            // A click anywhere puts the keys back in the field.
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if forgot == Forgot::No {
                    window.focus(&input_focus, cx);
                }
            })
            // The title-bar strip still moves the window.
            .child(div().absolute().top_0().left_0().right_0().h(px(52.)).on_mouse_down(MouseButton::Left, |e, window, cx| {
                cx.stop_propagation();
                super::flow::drag(e, window, cx);
            }))
            .child(
                div()
                    .w(px(width))
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .size(px(56.))
                            .rounded_full()
                            .bg(t.accent_soft)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("lock", 24., t.accent)),
                    )
                    .child(div().mt(px(16.)).text_size(px(18.)).line_height(px(26.)).font_weight(FontWeight::SEMIBOLD).child(lang.t("Waft 已锁定")))
                    .child(
                        div()
                            .mt(px(4.))
                            .mb(px(20.))
                            .text_size(px(13.))
                            .line_height(px(19.5))
                            .text_color(t.ink_3)
                            .text_center()
                            .child(lang.t(if forgot == Forgot::No && !unreadable { "输入应用锁密码后查看邮件" } else { "忘记应用锁密码" })),
                    )
                    .child(body),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------------ Settings

    /// 立即锁定.
    pub(crate) fn lock_app_now(&mut self, cx: &mut Context<Self>) {
        lock_now(cx);
        cx.notify();
    }

    /// 无操作后自动锁定 / 关闭窗口时锁定: saved with the password's hash.
    pub(crate) fn change_lock_options(&mut self, change: impl FnOnce(&mut AppLockOptions), cx: &mut Context<Self>) {
        let lock = cx.global_mut::<AppLock>();
        let Some(record) = lock.record.as_mut() else { return };
        change(&mut record.options);
        let (record, core) = (record.clone(), lock.core.clone());
        note_input();
        if let Some(core) = core {
            cx.background_spawn(async move {
                if let Err(e) = core.save_app_lock(&record) {
                    eprintln!("[waftmail-native] could not save the app lock's options: {}", e.message());
                }
            })
            .detach();
        }
        cx.notify();
    }

    /// 设置密码 / 修改密码 / 关闭应用锁: the dialog over Settings, its first field focused.
    pub(crate) fn open_lock_dialog(&mut self, mode: DialogMode, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.theme();
        let lang = self.lang;
        let slots: &[(Slot, &str)] = match mode {
            DialogMode::Set => &[(Slot::New, "新密码（至少 4 个字符）"), (Slot::Confirm, "再输入一次新密码")],
            DialogMode::Change => &[(Slot::Current, "当前密码"), (Slot::New, "新密码（至少 4 个字符）"), (Slot::Confirm, "再输入一次新密码")],
            DialogMode::TurnOff => &[(Slot::Current, "当前密码")],
        };
        let mut fields = Vec::new();
        let mut events = Vec::new();
        for (slot, placeholder) in slots.iter().copied() {
            let input = password_input(lang.t(placeholder), t, window, cx);
            events.push(cx.subscribe_in(&input, window, move |app, _, event: &InputEvent, window, cx| app.lock_dialog_event(slot, event, window, cx)));
            fields.push((slot, input));
        }
        window.focus(&fields[0].1.read(cx).focus_handle(cx), cx);
        self.lock.dialog = Some(Dialog { mode, focused: Some(fields[0].0), fields, error: None, saving: false, focus: cx.focus_handle(), _events: events });
        cx.notify();
    }

    fn close_lock_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lock.dialog.take().is_none() {
            return;
        }
        match &self.settings.focus {
            Some(focus) => window.focus(focus, cx),
            None => window.focus(&self.focus, cx),
        }
        cx.notify();
    }

    fn lock_dialog_event(&mut self, slot: Slot, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.lock.dialog.as_mut() else { return };
        match event {
            InputEvent::Changed => dialog.error = None,
            InputEvent::Focused => dialog.focused = Some(slot),
            InputEvent::Blurred => {
                if dialog.focused == Some(slot) {
                    dialog.focused = None;
                }
            }
            InputEvent::Escape => return self.close_lock_dialog(window, cx),
            // Return and Tab go to the next field; Return in the last one saves.
            InputEvent::Enter | InputEvent::Tab(_) => {
                let at = dialog.fields.iter().position(|(s, _)| *s == slot).unwrap_or(0);
                let back = matches!(event, InputEvent::Tab(true));
                let last = at + 1 == dialog.fields.len();
                if *event == InputEvent::Enter && last {
                    return self.submit_lock_dialog(window, cx);
                }
                let count = dialog.fields.len();
                let next = if back { (at + count - 1) % count } else { (at + 1) % count };
                let focus = dialog.fields[next].1.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    /// 保存 / 关闭应用锁: the current password checked, the new one hashed and saved.
    fn submit_lock_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lang = self.lang;
        let Some(dialog) = self.lock.dialog.as_mut().filter(|d| !d.saving) else { return };
        let mode = dialog.mode;
        let (current, new, confirm) = (dialog.text(Slot::Current, cx), dialog.text(Slot::New, cx), dialog.text(Slot::Confirm, cx));
        let problem = if mode != DialogMode::Set && current.is_empty() {
            Some("请输入当前密码")
        } else if mode == DialogMode::TurnOff {
            None
        } else if new.chars().count() < MIN_PASSWORD_CHARS {
            Some("应用锁密码至少需要 4 个字符")
        } else if new != confirm {
            Some("两次输入的新密码不一致")
        } else {
            None
        };
        if let Some(problem) = problem {
            dialog.error = Some(lang.t(problem));
            return cx.notify();
        }
        dialog.saving = true;
        dialog.error = None;
        cx.notify();
        let (stored, core) = cx.try_global::<AppLock>().map(|lock| (lock.record.clone(), lock.core.clone())).unwrap_or_default();
        let work = cx.background_spawn(async move {
            if mode != DialogMode::Set && !stored.as_ref().is_some_and(|record| record.verify(&current)) {
                return Err("当前密码不正确".to_owned());
            }
            let record = match mode {
                DialogMode::TurnOff => None,
                // The options stay as they are set when only the password changes.
                _ => Some(AppLockRecord::new(&new, stored.map(|r| r.options).unwrap_or_default()).map_err(|e| e.message().to_owned())?),
            };
            if let Some(core) = core {
                match &record {
                    Some(record) => core.save_app_lock(record),
                    None => core.clear_app_lock(),
                }
                .map_err(|e| e.message().to_owned())?;
            }
            Ok(record)
        });
        cx.spawn_in(window, async move |this, cx| {
            let done = work.await;
            let _ = this.update_in(cx, |app, window, cx| {
                let lang = app.lang;
                match done {
                    Ok(record) => {
                        let on = record.is_some();
                        cx.global_mut::<AppLock>().record = record;
                        note_input();
                        app.close_lock_dialog(window, cx);
                        let words = match mode {
                            DialogMode::Set => "应用锁已开启",
                            DialogMode::Change => "应用锁密码已修改",
                            DialogMode::TurnOff => "应用锁已关闭",
                        };
                        debug_assert_eq!(on, mode != DialogMode::TurnOff);
                        app.toast(ToastKind::Success, lang.t(words), None, cx);
                    }
                    Err(message) => {
                        if let Some(dialog) = app.lock.dialog.as_mut() {
                            dialog.saving = false;
                            dialog.error = Some(lang.diagnostic(&message));
                            // The current password is the one to type again.
                            if let Some((_, input)) = dialog.fields.first() {
                                let input = input.clone();
                                window.focus(&input.read(cx).focus_handle(cx), cx);
                                input.update(cx, |input, cx| input.select_all(cx));
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The dialog, over Settings.
    pub(super) fn render_lock_dialog(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.lock.dialog.as_ref()?;
        let t = self.theme();
        let lang = self.lang;
        let width = (f32::from(window.viewport_size().width) * 0.92).min(380.);
        let (title, hint, action) = match dialog.mode {
            DialogMode::Set => ("设置应用锁密码", Some("打开 Waft 时需要输入这个密码。密码只保存在这台电脑上，无法找回：忘记后只能移除本机的所有邮箱来重置。"), "开启应用锁"),
            DialogMode::Change => ("修改应用锁密码", None, "保存"),
            DialogMode::TurnOff => ("关闭应用锁", Some("关闭后，打开 Waft 不再需要输入密码。"), "关闭应用锁"),
        };
        let saving = dialog.saving;
        let fields = dialog.fields.iter().map(|(slot, input)| {
            div()
                .h(px(34.))
                .rounded(px(8.))
                .border_1()
                .border_color(if dialog.focused == Some(*slot) { t.accent } else { t.border })
                .bg(t.surface)
                .px(px(10.))
                .flex()
                .items_center()
                .when(saving, |d| d.opacity(0.6))
                .child(div().flex_1().min_w_0().child(input.clone()))
        });
        let leading = saving.then(|| spinner("app-lock-save-spin", 14., gpui::white().into()));
        let variant = if dialog.mode == DialogMode::TurnOff { Variant::Subtle } else { Variant::Primary };
        let save = press_button(t, "app-lock-save", lang.t(action), leading.filter(|_| variant == Variant::Primary), variant, Size::Md, false, None, saving)
            .when(!saving, |d| d.on_click(cx.listener(|app, _, window, cx| app.submit_lock_dialog(window, cx))));
        let cancel = press_button(t, "app-lock-cancel", lang.t("取消"), None, Variant::Ghost, Size::Md, false, None, saving)
            .when(!saving, |d| d.on_click(cx.listener(|app, _, window, cx| app.close_lock_dialog(window, cx))));
        Some(
            gpui::deferred(
                div()
                    .id("app-lock-dialog")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui::rgba(0x00000059))
                    .occlude()
                    // `Confirm` keeps the window's own shortcuts out, as the confirmation does.
                    .key_context("Confirm")
                    .track_focus(&dialog.focus)
                    .on_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| {
                        if e.keystroke.key == "escape" {
                            cx.stop_propagation();
                            app.close_lock_dialog(window, cx);
                        }
                    }))
                    .on_action(|_: &super::Copy, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .w(px(width))
                            .rounded(px(16.))
                            .border_1()
                            .border_color(t.border)
                            .bg(t.surface_elevated)
                            .p(px(20.))
                            .text_color(t.ink)
                            .shadow(crate::theme::shadows(&t.modal_shadow))
                            .child(div().text_size(px(16.)).line_height(px(24.)).font_weight(FontWeight::SEMIBOLD).child(lang.t(title)))
                            .children(hint.map(|hint| div().mt(px(6.)).text_size(px(13.)).line_height(px(20.5833)).text_color(t.ink_3).child(lang.t(hint))))
                            .child(div().mt(px(14.)).flex().flex_col().gap(px(8.)).children(fields))
                            .children(dialog.error.clone().map(|error| div().mt(px(8.)).text_size(px(13.)).line_height(px(19.5)).text_color(t.red).child(error)))
                            .child(div().mt(px(16.)).flex().justify_end().gap(px(8.)).child(cancel).child(save)),
                    ),
            )
            .with_priority(8)
            .into_any_element(),
        )
    }
}

/// What a compose window shows in place of its draft while the app is locked: the lock and
/// 解锁, which brings the main window (and its password field) forward.
pub(crate) fn compose_notice(t: &'static Theme, lang: crate::i18n::Lang) -> AnyElement {
    div()
        .id("app-lock-compose")
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.))
        .bg(t.list_bg)
        .text_color(t.ink)
        .occlude()
        .child(div().size(px(48.)).rounded_full().bg(t.accent_soft).flex().items_center().justify_center().child(icon("lock", 20., t.accent)))
        .child(div().text_size(px(15.)).line_height(px(22.)).font_weight(FontWeight::SEMIBOLD).child(lang.t("Waft 已锁定")))
        .child(div().text_size(px(13.)).line_height(px(19.5)).text_color(t.ink_3).child(lang.t("解锁后继续写这封邮件")))
        .child(
            press_button(t, "app-lock-compose-unlock", lang.t("解锁"), None, Variant::Primary, Size::Md, false, Some(16.), false)
                .on_click(|_, _, cx| crate::system::show_main(cx)),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_tries_are_free_and_the_wait_doubles_to_its_limit() {
        for failures in 0..FREE_TRIES {
            assert_eq!(wait_after(failures), None, "{failures}");
        }
        assert_eq!(wait_after(5), Some(Duration::from_secs(30)));
        assert_eq!(wait_after(6), Some(Duration::from_secs(60)));
        assert_eq!(wait_after(7), Some(Duration::from_secs(120)));
        assert_eq!(wait_after(9), Some(Duration::from_secs(480)));
        assert_eq!(wait_after(10), Some(LONGEST_WAIT));
        assert_eq!(wait_after(64), Some(LONGEST_WAIT));
        assert_eq!(wait_after(u32::MAX), Some(LONGEST_WAIT));
    }

    #[test]
    fn the_idle_choices_are_minutes_with_never_first() {
        let choices = idle_choices();
        assert_eq!(choices[0], ("0".to_owned(), "从不".to_owned()));
        assert!(choices.iter().all(|(minutes, _)| minutes.parse::<u32>().is_ok()));
        assert!(choices.iter().any(|(minutes, _)| minutes == &AppLockOptions::default().idle_minutes.to_string()));
    }
}
