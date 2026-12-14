//! `--demo spelling-e2e` (tests/spelling_e2e.rs): spelling and substitutions as WebKit applies
//! them (src/spelling.rs) in a compose window's subject (an `<input>`) and body (TipTap's
//! contenteditable), with the checks set rather than read from the system: Check Spelling
//! While Typing on, grammar off, smart quotes and dashes on, text replacement and correction
//! off. Typing goes through the window's text input, a character at a time, as the system's
//! does:
//!
//! 1. the subject: `say "hi" -- it's x--y wrold ` gets curly quotes and dashes, and "wrold"
//!    its underline once the space has left it;
//! 2. a secondary click on "wrold": the menu starts with the checker's guesses; Ignore
//!    Spelling takes the underline away;
//! 3. the body: `"so" xyzzq ` gets curly quotes and the underline;
//! 4. Spelling and Grammar › Check Spelling While Typing from the body's menu, off: the
//!    underline goes, and new typing is not checked (its quotes still change);
//! 5. on again: nothing is underlined until a word is left, then it is.
//!
//! Ignore Spelling lasts as long as the window's spelling document; nothing is learnt and the
//! checks aren't stored. Prints `[spelling] …` lines and PASS or FAIL: …, then exits. macOS
//! only.

use std::ops::Range;
use std::time::Duration;

use gpui::{
    AsyncWindowContext, Entity, EntityInputHandler, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PlatformInput, Pixels, Point, WeakEntity, Window, WindowHandle,
};
use waftmail_rich_text::RichTextEditor;

use crate::app::WaftApp;
use crate::compose::input::TextInput;
use crate::compose::ComposeWindow;
use crate::text_menu::Checks;

type Step<T> = Result<T, String>;

fn closed<E>(_: E) -> String {
    "the compose window closed".to_owned()
}

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// UTF-16 offsets of a byte range in `text`.
fn utf16(text: &str, range: Range<usize>) -> Range<usize> {
    text[..range.start].encode_utf16().count()..text[..range.end].encode_utf16().count()
}

/// Types `text` into the subject a character at a time.
fn type_subject(cx: &mut AsyncWindowContext, handle: WindowHandle<ComposeWindow>, input: &Entity<TextInput>, text: &str) -> Step<()> {
    handle
        .update(cx, |_, window, cx| {
            for c in text.chars() {
                input.update(cx, |input, cx| input.replace_text_in_range(None, &c.to_string(), window, cx));
            }
        })
        .map_err(closed)
}

/// Types `text` into the body a character at a time, each in an update of its own as each key
/// is (the window hears of the change after each).
fn type_body(cx: &mut AsyncWindowContext, handle: WindowHandle<ComposeWindow>, editor: &Entity<RichTextEditor>, text: &str) -> Step<()> {
    for c in text.chars() {
        handle
            .update(cx, |_, window, cx| editor.update(cx, |editor, cx| editor.replace_text_in_range(None, &c.to_string(), window, cx)))
            .map_err(closed)?;
    }
    Ok(())
}

/// A secondary click at `at` in the window, choosing `choose` (a title path) in the menu it
/// opens; the menu as made comes back (text_menu_e2e.rs).
async fn menu(cx: &mut AsyncWindowContext, handle: WindowHandle<ComposeWindow>, at: Point<Pixels>, choose: &str) -> Step<String> {
    println!("[spelling] opening a menu to choose {choose}");
    crate::text_menu::CHOOSE.with(|c| *c.borrow_mut() = Some(choose.to_owned()));
    crate::text_menu::LAST_MENU.with(|m| *m.borrow_mut() = None);
    handle
        .update(cx, |_, window, cx| {
            let modifiers = Modifiers::default();
            window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx);
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Right, position: at, modifiers, click_count: 1, first_mouse: false }),
                cx,
            );
            window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Right, position: at, modifiers, click_count: 1 }), cx);
        })
        .map_err(closed)?;
    pause(cx, 250).await;
    let made = crate::text_menu::LAST_MENU.with(|m| m.borrow_mut().take()).ok_or_else(|| format!("no menu opened to choose {choose}"))?;
    println!("[spelling] menu for {choose}:");
    for line in made.lines().filter(|line| !line.starts_with("(not chosen")) {
        println!("[spelling] | {line}");
    }
    Ok(made)
}

fn subject_state(cx: &mut AsyncWindowContext, handle: WindowHandle<ComposeWindow>, input: &Entity<TextInput>, step: &str) -> Step<(String, Vec<Range<usize>>)> {
    let got = handle.update(cx, |_, _, cx| (input.read(cx).text().to_owned(), input.read(cx).spelling_marks())).map_err(closed)?;
    println!("[spelling] subject {step}: {:?} {:?}", got.0, got.1);
    Ok(got)
}

fn body_state(cx: &mut AsyncWindowContext, handle: WindowHandle<ComposeWindow>, editor: &Entity<RichTextEditor>, step: &str) -> Step<(String, Vec<Range<usize>>)> {
    let got = handle
        .update(cx, |view, _, cx| (editor.update(cx, |editor, _| editor.input_text().0), view.body_spelling_marked()))
        .map_err(closed)?;
    println!("[spelling] body {step}: {:?} {:?}", got.0, got.1);
    Ok(got)
}

/// With `WAFT_SPELL_SHOT` set to a directory, the compose window as the window server shows it
/// (`screencapture -l`) into `<dir>/<name>.png`, and where the misspelt word `word` (UTF-16, in
/// the field's text) is in it, for comparing the underline with WebKit's pixels.
async fn shot(cx: &mut AsyncWindowContext, handle: WindowHandle<ComposeWindow>, name: &str, word: Step<Option<gpui::Bounds<Pixels>>>) -> Step<()> {
    let Some(dir) = std::env::var_os("WAFT_SPELL_SHOT") else { return Ok(()) };
    let word = word?.ok_or("the word wasn't drawn")?;
    pause(cx, 300).await;
    let (view, scale) = handle.update(cx, |_, window, _| (crate::system::window::native_view(window), window.scale_factor())).map_err(closed)?;
    let number = crate::system::macos::window_number(view as *mut _);
    let path = std::path::Path::new(&dir).join(format!("{name}.png"));
    let taken = std::process::Command::new("screencapture").args(["-x", "-o", "-l", &number.to_string()]).arg(&path).status();
    if !taken.is_ok_and(|status| status.success()) {
        return Err(format!("no shot of {name}"));
    }
    println!(
        "[spelling] shot {name}: word {} {} {} {} scale {scale}",
        f32::from(word.origin.x),
        f32::from(word.origin.y),
        f32::from(word.size.width),
        f32::from(word.size.height)
    );
    Ok(())
}

fn expect(step: &str, got: (String, Vec<Range<usize>>), text: &str, marks: &[Range<usize>]) -> Step<()> {
    if got != (text.to_owned(), marks.to_vec()) {
        return Err(format!("{step}: {got:?}, not {:?}", (text, marks)));
    }
    Ok(())
}

async fn run(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    crate::text_menu::set_checks_for_demo(Checks {
        while_typing: true,
        grammar: false,
        autocorrect: false,
        smart_copy_paste: true,
        quotes: true,
        dashes: true,
        links: false,
        replacement: false,
    });
    pause(cx, 600).await;
    let gone = |_| "the main window closed".to_owned();
    let before = cx.update(|_, cx| crate::compose::open_windows(cx)).map_err(gone)?;
    this.update_in(cx, |app, window, cx| app.open_compose(crate::compose::demo_partial(None), None, window, cx)).map_err(gone)?;
    let mut opened = None;
    for _ in 0..100 {
        pause(cx, 100).await;
        let now = cx.update(|_, cx| crate::compose::open_windows(cx)).map_err(gone)?;
        opened = now.into_iter().find(|h| !before.iter().any(|b| b.window_id() == h.window_id()));
        if opened.is_some() {
            break;
        }
    }
    let handle = opened.ok_or("no compose window opened")?;
    pause(cx, 600).await;
    let (input, editor) = handle
        .update(cx, |view, window, cx| {
            let input = view.subject_input();
            input.update(cx, |input, cx| input.set_text("", cx));
            let focus = gpui::Focusable::focus_handle(input.read(cx), cx);
            window.focus(&focus, cx);
            (input, view.body_editor())
        })
        .map_err(closed)?;
    pause(cx, 300).await;

    // 1. The subject.
    type_subject(cx, handle, &input, "say \"hi\" -- it's x--y wrold ")?;
    pause(cx, 200).await;
    let subject = "say “hi” — it’s x—y wrold ";
    let wrold = subject.find("wrold").ok_or("no wrold")?;
    expect("typed", subject_state(cx, handle, &input, "typed")?, subject, &[wrold..wrold + 5])?;
    let word = handle
        .update(cx, |_, window, cx| input.update(cx, |input, cx| input.bounds().and_then(|drawn| input.bounds_for_range(utf16(subject, wrold..wrold + 5), drawn, window, cx))))
        .map_err(closed);
    shot(cx, handle, "subject", word).await?;

    // 2. Its menu on the word: the guesses first; Ignore Spelling.
    let at = handle
        .update(cx, |_, window, cx| {
            input.update(cx, |input, cx| {
                let drawn = input.bounds()?;
                input.bounds_for_range(utf16(subject, wrold + 1..wrold + 2), drawn, window, cx)
            })
        })
        .map_err(closed)?
        .ok_or("the subject wasn't drawn")?;
    let made = menu(cx, handle, at.center(), "Ignore Spelling").await?;
    let first: Vec<&str> = made.lines().take_while(|l| *l != "----").collect();
    if !first.contains(&"world") {
        return Err(format!("the guesses for wrold are {first:?}"));
    }
    if !made.contains("----\nIgnore Spelling\nLearn Spelling\n----\n") {
        return Err("no Ignore Spelling and Learn Spelling after the guesses".into());
    }
    pause(cx, 200).await;
    expect("ignored", subject_state(cx, handle, &input, "ignored")?, subject, &[])?;

    // 3. The body, with a word of its own: Ignore Spelling took "wrold" off the window's
    // spelling document, as it does for the whole page in WebKit.
    handle
        .update(cx, |_, window, cx| {
            editor.update(cx, |editor, cx| {
                editor.set_html("<p></p>", window, cx);
                editor.focus(window, cx);
            })
        })
        .map_err(closed)?;
    pause(cx, 300).await;
    type_body(cx, handle, &editor, "\"so\" xyzzq ")?;
    pause(cx, 200).await;
    let body = "“so” xyzzq ";
    let word = body.find("xyzzq").ok_or("no xyzzq")?;
    expect("body typed", body_state(cx, handle, &editor, "typed")?, body, &[word..word + 5])?;
    let drawn = handle
        .update(cx, |_, window, cx| editor.update(cx, |e, cx| e.bounds().and_then(|drawn| e.bounds_for_range(utf16(body, word..word + 5), drawn, window, cx))))
        .map_err(closed);
    shot(cx, handle, "body", drawn).await?;

    // 4. Check Spelling While Typing off, from the body's menu.
    let on_word = |cx: &mut AsyncWindowContext, text: &str, at: usize| {
        let range = utf16(text, at + 1..at + 2);
        handle
            .update(cx, |_, window, cx| {
                editor.update(cx, |editor, cx| {
                    let drawn = editor.bounds()?;
                    editor.bounds_for_range(range, drawn, window, cx)
                })
            })
            .map_err(closed)?
            .ok_or_else(|| "the body wasn't drawn".to_owned())
    };
    let at = on_word(cx, body, word)?;
    menu(cx, handle, at.center(), "Spelling and Grammar/Check Spelling While Typing").await?;
    pause(cx, 200).await;
    if crate::text_menu::checks().while_typing {
        return Err("Check Spelling While Typing is still on".into());
    }
    // The caret to the end, then more typing: nothing is underlined, quotes still curl.
    handle
        .update(cx, |_, window, cx| {
            editor.update(cx, |editor, cx| {
                let end = editor.input_text().0.len();
                editor.select_input_range(end..end, window, cx);
            })
        })
        .map_err(closed)?;
    type_body(cx, handle, &editor, "\"teh\" xyzzq ")?;
    pause(cx, 200).await;
    let body = "“so” xyzzq “teh” xyzzq ";
    expect("body unchecked", body_state(cx, handle, &editor, "unchecked")?, body, &[])?;

    // 5. On again: nothing until a word is left.
    let at = on_word(cx, body, body.rfind("xyzzq").ok_or("no xyzzq")?)?;
    menu(cx, handle, at.center(), "Spelling and Grammar/Check Spelling While Typing").await?;
    pause(cx, 200).await;
    if !crate::text_menu::checks().while_typing {
        return Err("Check Spelling While Typing is still off".into());
    }
    handle
        .update(cx, |_, window, cx| {
            editor.update(cx, |editor, cx| {
                let end = editor.input_text().0.len();
                editor.select_input_range(end..end, window, cx);
            })
        })
        .map_err(closed)?;
    pause(cx, 200).await;
    let (text, marks) = body_state(cx, handle, &editor, "on again")?;
    // The click selected the last "xyzzq", and the caret leaving it checked it.
    let last = body.rfind("xyzzq").ok_or("no xyzzq")?;
    expect("on again", (text, marks), body, &[last..last + 5])?;
    type_body(cx, handle, &editor, "xyzzq ")?;
    pause(cx, 200).await;
    let body = "“so” xyzzq “teh” xyzzq xyzzq ";
    let newest = body.rfind("xyzzq").ok_or("no xyzzq")?;
    expect("typed again", body_state(cx, handle, &editor, "typed again")?, body, &[last..last + 5, newest..newest + 5])?;

    handle.update(cx, |_, window, _| window.remove_window()).map_err(closed)?;
    Ok(())
}

impl WaftApp {
    pub(super) fn spelling_demo(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        cx.spawn_in(window, async move |this, cx| match run(&this, cx).await {
            Ok(()) => {
                println!("[spelling] PASS");
                std::process::exit(0);
            }
            Err(e) => {
                println!("[spelling] FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}
