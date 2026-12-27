//! Startup states for screenshots (`--demo compose…:<part>`, with `+min` for the smallest
//! window), the same states ui-reference/compose-window.tsx puts the React window in, and the
//! hooks the end-to-end runs (app/mail.rs, app/compose_e2e.rs) drive the window with. Synthetic
//! addresses only; a demo window never sends (see `queue_send`).

use base64::Engine as _;
use gpui::{Context, Focusable, Window};
use waftmail_core::models::ComposeAttachment;

use super::super::ComposePartial;
use super::ComposeWindow;

/// The demo's part without its `+…` options.
fn part_of(demo: &str) -> &str {
    demo.split('+').next().unwrap_or_default()
}

/// A small inline attachment (the screenshot states never stage).
fn inline(filename: &str, mime: &str, bytes: &[u8]) -> ComposeAttachment {
    ComposeAttachment {
        filename: filename.into(),
        mime_type: mime.into(),
        data_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
        staged_id: None,
        size: Some(bytes.len() as i64),
    }
}

/// What a new message's window opens with for the screenshot states that start from a draft
/// (ui-reference/compose-window.tsx `draftFor`, the same values): written to two people with
/// one in Cc, with a subject and a line of text; `attachments` adds two files, `check-subject`
/// leaves the subject empty, `check-attachment` speaks of an attachment without one.
pub(crate) fn demo_partial(part: Option<&str>) -> ComposePartial {
    let part = part.map(part_of).unwrap_or_default();
    let filled = ComposePartial {
        to: Some(vec!["xiaowen.lin@lumen.example".into(), "priya@lumen.example".into()]),
        cc: Some(vec!["ops-bot@lumen.example".into()]),
        subject: Some("Q1 发布计划 / Q1 launch plan".into()),
        html_body: Some("<p>晓雯、Priya：评审时间定在周四下午三点。</p><p>The review is on Thursday at 3 pm.</p>".into()),
        ..ComposePartial::default()
    };
    match part {
        "filled" => filled,
        "attachments" => ComposePartial {
            attachments: Some(vec![
                inline("Q1-launch-plan.pdf", "application/pdf", b"%PDF-1.4 synthetic\n"),
                inline("review-agenda.xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", b"synthetic"),
            ]),
            ..filled
        },
        "check-subject" => ComposePartial { subject: Some(String::new()), ..filled },
        "check-attachment" => ComposePartial {
            html_body: Some("<p>评审材料见附件。</p><p>The review notes are attached.</p>".into()),
            ..filled
        },
        _ => ComposePartial::default(),
    }
}

impl ComposeWindow {
    /// Startup states for screenshots (`--demo compose-…`).
    pub(super) fn run_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        // The AI states (window/ai.rs), after any other part: `filled+ai-drawer`.
        if let Some(ai) = demo.split('+').find(|p| p.starts_with("ai-")) {
            self.run_ai_demo(ai, window, cx);
        }
        // A folder from another start being packed, after any other part: `attachments+packing`.
        if demo.split('+').any(|p| p == "packing") {
            self.show_packing("项目资料.zip");
        }
        match part_of(demo) {
            #[cfg(all(target_os = "windows", feature = "e2e-drivers"))]
            "explorer-files" => self.watch_explorer_files(window, cx),
            #[cfg(all(target_os = "windows", feature = "e2e-drivers"))]
            "ime-keys" => self.check_ime_keys(window, cx),
            "quote" => self.quote_expanded = true,
            "cc" => {
                self.show_field(1, window, cx);
                self.show_field(2, window, cx);
            }
            "from" => self.open_from(window, cx),
            "ai" => self.ai_open = true,
            // Recipient suggestions open under To: `lumen` typed (the sample mailbox's
            // correspondents, as the reference's `suggest_contacts` answers).
            "suggest" => {
                self.focus_field(0, window, cx);
                self.fields[0].input.update(cx, |i, cx| i.set_text("lumen", cx));
                self.fields[0].focused = true;
                self.lookup(0, cx);
            }
            // An address left incomplete: typed, then the field left (RecipientField's error).
            "invalid" => {
                self.focus_field(0, window, cx);
                self.fields[0].input.update(cx, |i, cx| i.set_text("xiaowen.lin@", cx));
                self.finish_input(0, cx);
                let subject = self.subject.read(cx).focus_handle(cx);
                window.focus(&subject, cx);
            }
            // The checks before sending, each in its dialog: Send pressed on the opened draft.
            "check-subject" | "check-attachment" | "check-reply" | "receive-only" | "receive-only-all" => self.send(window, cx),
            // Checks of the draft and send paths: `type` fills the window as typing would (the
            // autosave then stores it), `send` also presses Send, `send-empty` presses Send on
            // an empty window. Synthetic addresses only; nothing is ever sent.
            "type" | "send" => {
                self.fields[0].input.update(cx, |i, cx| i.set_text("draft-check@example.test", cx));
                self.subject.update(cx, |i, cx| i.set_text("Native draft check", cx));
                self.editor.update(cx, |e, cx| e.set_html("<p>Saved by the native compose window.</p>", window, cx));
                self.changed(cx);
                if demo == "send" {
                    self.send(window, cx);
                }
            }
            "send-empty" => self.send(window, cx),
            // The body's / menu (window/slash.rs): `/` typed on the empty body, and `ai` typed
            // after it, a key at a time as typing arrives; `slash-e2e` is its end-to-end run.
            // The pointer resting on 存草稿 (`tip`) or on 舍弃 (`tip-discard`), by the window's
            // right edge, until its tooltip shows: one line, in Chinese too.
            "tip" | "tip-discard" => {
                let x = if part_of(demo) == "tip" { 547. } else { 470. };
                cx.spawn_in(window, async move |_, cx| {
                    for nudge in [0., 1.] {
                        cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                        let position = gpui::point(gpui::px(x + nudge), gpui::px(616.));
                        let moved = gpui::MouseMoveEvent { position, pressed_button: None, modifiers: gpui::Modifiers::default() };
                        let _ = cx.update(|window, cx| _ = window.dispatch_event(gpui::PlatformInput::MouseMove(moved), cx));
                    }
                })
                .detach();
            }
            "slash-e2e" => self.run_slash_e2e(window, cx),
            // The body's `/` menu: itself, with `ai` typed, or with a family's list open.
            "slash" | "slash-ai" | "slash-rewrite" | "slash-templates" => {
                self.type_body("/", window, cx);
                let part = part_of(demo).to_owned();
                cx.defer_in(window, move |this, window, cx| match part.as_str() {
                    "slash-ai" => this.type_body("ai", window, cx),
                    "slash-rewrite" => this.slash_open(super::slash::Sub::Rewrite, window, cx),
                    "slash-templates" => this.slash_open(super::slash::Sub::Templates, window, cx),
                    _ => {}
                });
            }
            // The app's end-to-end run (app/mail.rs `mail-e2e`): a reply with Cc, Bcc and an
            // attachment, sent with any warning accepted; `send-as-is` sends what the window
            // opened with (a draft back from 撤销发送).
            "e2e-reply" => {
                self.show_field(1, window, cx);
                self.show_field(2, window, cx);
                self.fields[1].input.update(cx, |i, cx| i.set_text("carol@example.test", cx));
                self.fields[2].input.update(cx, |i, cx| i.set_text("dave@example.test", cx));
                self.editor.update(cx, |e, cx| e.set_html("<p>Thanks, the figures are attached.</p>", window, cx));
                self.attachments.push(inline("figures.csv", "text/csv", b"year,total\n2024,42\n"));
                self.changed(cx);
                self.send_accepting(window, cx);
            }
            // The same run's forward: the original's attachment came with the window.
            "e2e-forward" => {
                self.fields[0].input.update(cx, |i, cx| i.set_text("erin@example.test", cx));
                self.editor.update(cx, |e, cx| e.set_html("<p>Forwarding the budget.</p>", window, cx));
                self.changed(cx);
                self.send_accepting(window, cx);
            }
            "send-as-is" => self.send_accepting(window, cx),
            _ => {}
        }
    }

    /// The messages an input method's composition comes with, posted to the window's queue as
    /// Windows posts them, and the keys that choose a word in it (#142): Enter and Backspace
    /// change the body before and after, and not while a word is being composed.
    #[cfg(all(target_os = "windows", feature = "e2e-drivers"))]
    fn check_ime_keys(&self, window: &mut Window, cx: &mut Context<Self>) {
        use std::time::Duration;
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CHAR, WM_IME_ENDCOMPOSITION, WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_KEYUP};

        const BACKSPACE: (usize, isize) = (0x08, 0x0e);
        const ENTER: (usize, isize) = (0x0d, 0x1c);
        const DOWN: (usize, isize) = (0x28, 0x150);
        /// `VK_PROCESSKEY`: a key an input method has taken.
        const TAKEN: (usize, isize) = (0xe5, 0x1c);

        self.focus_body(window, cx);
        let hwnd = crate::system::window::native_hwnd(window);
        let post = move |message: u32, wparam: usize, lparam: isize| unsafe {
            PostMessageW(Some(HWND(hwnd as *mut _)), message, WPARAM(wparam), LPARAM(lparam)).expect("post a message");
        };
        let press = move |(key, scan): (usize, isize)| {
            post(WM_KEYDOWN, key, 1 | (scan << 16));
            post(WM_KEYUP, key, 1 | (scan << 16) | (0b11 << 30));
        };
        cx.spawn_in(window, async move |this, cx| {
            let mut body = async |cx: &mut gpui::AsyncWindowContext| {
                cx.background_executor().timer(Duration::from_millis(300)).await;
                this.read_with(cx, |view, cx| view.editor.read(cx).html()).expect("compose window closed")
            };
            body(cx).await;
            post(WM_CHAR, 'a' as usize, 1);
            post(WM_CHAR, 'b' as usize, 1);
            let typed = body(cx).await;
            press(ENTER);
            let entered = body(cx).await;
            press(BACKSPACE);
            let back = body(cx).await;
            println!("[ime-e2e] keys reach the body {}", typed.contains("ab") && entered != typed && back == typed);
            post(WM_IME_STARTCOMPOSITION, 0, 0);
            for key in [ENTER, BACKSPACE, DOWN, TAKEN] {
                press(key);
            }
            println!("[ime-e2e] composing keeps them from it {}", body(cx).await == typed);
            post(WM_IME_ENDCOMPOSITION, 0, 0);
            press(BACKSPACE);
            let after = body(cx).await;
            println!("[ime-e2e] then they reach it again {}", !after.contains("ab") && after.contains('a'));
            println!("[ime-e2e] done");
            std::process::exit(0);
        })
        .detach();
    }

    /// Observe the actual editor and in-memory draft while scripts/ci/explorer-files.ps1
    /// drives Windows Explorer. Do not construct clipboard items or inject GPUI events.
    #[cfg(all(target_os = "windows", feature = "e2e-drivers"))]
    fn watch_explorer_files(&self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::compose::DraftStore;
        use std::time::Duration;

        let DraftStore::Memory(store) = self.env.store.clone() else {
            panic!("the Explorer check requires the in-memory mailbox");
        };
        self.focus_body(window, cx);
        let original = self.editor.read(cx).html();
        let hwnd = crate::system::window::native_hwnd(window);
        assert_ne!(hwnd, 0);
        cx.spawn_in(window, async move |this, cx| {
            let mut ready = false;
            let mut pasted = false;
            let mut complete = 0;
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                this.update(cx, |view, cx| {
                    if !ready && view.editor.read(cx).bounds().is_some() {
                        println!("[explorer-e2e] ready {hwnd}");
                        ready = true;
                    }
                    if view.files_being_read() != 0 || view.attachment_list().is_empty() {
                        return;
                    }
                    assert_eq!(view.editor.read(cx).html(), original, "Explorer files changed the body");
                    let memory = store.borrow();
                    let files = view.attachment_list();
                    assert!(files.len() <= 2 && files.len() == memory.staged.len());
                    let expected = [("copy 文件.txt", b"waft-clipboard".as_slice()), ("drop 文件.bin", b"waft-drop\x00\xff".as_slice())];
                    for (file, (name, bytes)) in files.iter().zip(expected) {
                        assert_eq!(file.filename, name);
                        let id = file.staged_id.as_ref().expect("file was not staged");
                        assert_eq!(memory.staged[id].as_slice(), bytes);
                    }
                    if !pasted {
                        assert_eq!(files.len(), 1);
                        println!("[explorer-e2e] paste verified");
                        pasted = true;
                    } else if files.len() == 2 {
                        // Leave time for any duplicate attachment event before declaring success.
                        complete += 1;
                        if complete == 5 {
                            println!("[explorer-e2e] PASS paste=1 drop=1 names=2 contents=2 body=unchanged");
                            std::process::exit(0);
                        }
                    }
                })
                .expect("compose window closed");
            }
        })
        .detach();
    }

    /// Send, with the confirmation (if one comes up) accepted.
    fn send_accepting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send(window, cx);
        if self.confirm.is_some() {
            self.finish_confirm(true, window, cx);
        }
    }

    // ------------------------------------------------------------------ end-to-end hooks

    pub(crate) fn dark_theme(&self) -> bool {
        self.theme().dark
    }

    /// The draft's id (the window's `compose.draftId`).
    pub(crate) fn draft_id(&self) -> &str {
        &self.compose.draft_id
    }

    /// Types into To (committed as chips), the subject and the body, as a person would.
    pub(crate) fn type_message(&mut self, to: &[&str], subject: &str, html: &str, window: &mut Window, cx: &mut Context<Self>) {
        for address in to {
            self.fields[0].input.update(cx, |i, cx| i.set_text(address, cx));
            self.finish_input(0, cx);
        }
        self.subject.update(cx, |i, cx| i.set_text(subject, cx));
        self.schedule_title(window, cx);
        self.set_body(html, window, cx);
    }

    /// Replace the To, Cc and Bcc chips through the same controls used for typing.
    pub(crate) fn replace_recipients(&mut self, addresses: [&str; 3], window: &mut Window, cx: &mut Context<Self>) {
        for (ix, address) in addresses.into_iter().enumerate() {
            if (ix == 1 && !self.show_cc) || (ix == 2 && !self.show_bcc) {
                self.show_field(ix, window, cx);
            }
            while !self.fields[ix].list.is_empty() {
                self.remove_chip(ix, 0, window, cx);
            }
            if !address.is_empty() {
                self.fields[ix].input.update(cx, |input, cx| input.set_text(address, cx));
                self.finish_input(ix, cx);
            }
        }
    }

    /// What 发送 or the autosave would store now (`buildRequest`).
    pub(crate) fn current_request(&self, cx: &gpui::App) -> waftmail_core::models::ComposeRequest {
        self.build_request(cx)
    }

    /// Replaces what the body says (an edit to the draft).
    pub(crate) fn set_body(&mut self, html: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, cx| e.set_html(html, window, cx));
        self.revision += 1;
        self.changed(cx);
    }

    /// 发送 pressed.
    pub(crate) fn press_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send(window, cx);
    }

    /// 存草稿 pressed.
    pub(crate) fn press_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_and_close(window, cx);
    }

    /// 舍弃 pressed.
    pub(crate) fn press_discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.discard(window, cx);
    }

    /// The confirmation's title, while one is open.
    pub(crate) fn confirm_title(&self) -> Option<String> {
        self.confirm.as_ref().map(|c| c.title.clone())
    }

    /// The confirmation's reason lines, while one is open.
    pub(crate) fn confirm_reason(&self) -> Option<String> {
        self.confirm.as_ref().map(|c| c.reason.clone())
    }

    /// 确认发送 (or 返回编辑) in the open confirmation.
    pub(crate) fn answer_confirm(&mut self, accept: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_confirm(accept, window, cx);
    }

    /// The attached files (staged or inline).
    pub(crate) fn attachment_list(&self) -> &[ComposeAttachment] {
        &self.attachments
    }

    /// Files picked, pasted or dropped that are still being read.
    pub(crate) fn files_being_read(&self) -> usize {
        self.reading_files
    }

    /// Send pressed and not yet in the outbox (or refused).
    pub(crate) fn is_submitting(&self) -> bool {
        self.submitting
    }

    /// Send pressed and its decision-model check (`decision_check_draft`) not answered yet;
    /// the confirmation or the outbox comes after.
    pub(crate) fn is_checking(&self) -> bool {
        self.checking
    }

    /// The window's own toasts, oldest first.
    pub(crate) fn toast_list(&self) -> Vec<String> {
        self.toasts.titles()
    }

    /// The account the message is sent from (`accountId`).
    pub(crate) fn sender_id(&self) -> &str {
        &self.account_id
    }

    /// The account picker opened, as a click on the From row opens it.
    pub(crate) fn open_from_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_from(window, cx);
    }

    /// The account the open picker's focus is on.
    pub(crate) fn from_picker_focus(&self) -> Option<String> {
        self.from_open.then(|| self.env.accounts.get(self.from_key.0).map(|a| a.id.clone())).flatten()
    }

    /// The subject field focused, as a click in it would.
    pub(crate) fn focus_subject(&self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.subject.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    /// Types into the body as the platform's text input does.
    pub(crate) fn type_body(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        use gpui::EntityInputHandler;
        self.editor.update(cx, |editor, cx| {
            editor.focus(window, cx);
            editor.replace_text_in_range(None, text, window, cx);
        });
    }

    /// Simulate a platform input method marking, then cancelling, a Chinese candidate.
    pub(crate) fn mark_subject_candidate(&self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        use gpui::EntityInputHandler;
        self.subject.update(cx, |input, cx| {
            if active {
                input.replace_and_mark_text_in_range(None, "草稿", None, window, cx);
            } else {
                input.replace_text_in_range(None, "", window, cx);
            }
        });
    }

    /// The To field while composing a Chinese contact name, as platform text input reports it.
    pub(crate) fn type_contact(&mut self, marked: bool, window: &mut Window, cx: &mut Context<Self>) {
        use gpui::EntityInputHandler;
        self.focus_field(0, window, cx);
        self.fields[0].input.update(cx, |input, cx| {
            if marked {
                input.replace_and_mark_text_in_range(None, "linxiao", None, window, cx);
            } else {
                input.replace_text_in_range(None, "林晓", window, cx);
            }
        });
    }

    pub(crate) fn contact_ime_active(&self, cx: &gpui::App) -> bool {
        let field = &self.fields[0];
        field.input.read(cx).composing() && !field.needs_address && field.list.is_empty() && self.toast_list().is_empty()
    }

    pub(crate) fn contact_choices(&self, cx: &gpui::App) -> Vec<String> {
        self.fields[0].suggestions(cx).into_iter().map(|s| s.email).collect()
    }

    pub(crate) fn paste_addresses(&self, cx: &mut Context<Self>) {
        self.fields[0].input.update(cx, |input, cx| {
            input.set_text("替换", cx);
            input.select_all(cx);
            input.paste_text("kim@example.test，ops@example.test；KIM@example.test\nops@example.test".into(), cx);
        });
    }

    pub(crate) fn remove_to(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.remove_chip(0, at, window, cx);
    }

    /// The middles of the To field and of the body as last drawn, in the window: where a file
    /// dragged from the Finder or Explorer is dropped on them.
    pub(crate) fn drop_points(&self, cx: &gpui::App) -> Option<[gpui::Point<gpui::Pixels>; 2]> {
        let to = self.fields[0].input.read(cx).bounds()?;
        let body = self.editor.read(cx).bounds()?;
        Some([to.center(), body.center()])
    }
}
