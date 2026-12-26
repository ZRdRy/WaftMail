//! `--demo reader-find-e2e` (tests/reader_find_e2e.rs): find in the open mail (`reader/find.rs`)
//! with real keystrokes, on a conversation of two messages made from the sample mailbox's
//! open mail (sample mode: the translation is the local stand-in, nothing is sent anywhere).
//! The older card starts folded.
//!
//! ⌘F opens the bar with the focus; "lumen" typed into it finds matches in both cards (the
//! folded one by its text); Enter steps through the open card's matches, each scrolled into
//! the reader's view, and on into the folded card, which opens; Shift+Enter and ⌘G step back
//! and forward; translating the mail leaves no match for an English word and some for its
//! translation, and keeps the brand name marked `translate="no"`; Escape closes the bar, clears
//! every mark and gives the focus to the reader.
//!
//! Prints `[reader-find-e2e] <step>: ok` lines, then PASS or `FAIL: …`, and exits.

use std::time::Duration;

use gpui::{AsyncWindowContext, Focusable, Keystroke, Modifiers, WeakEntity, Window};

use super::find::FIND_BAND_TOP as FIND_TEST_BAND;
use crate::app::WaftApp;

type Step<T> = Result<T, String>;

fn gone<E>(_: E) -> String {
    "the window went".to_owned()
}

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

async fn key(cx: &mut AsyncWindowContext, stroke: &'static str) -> Step<()> {
    let stroke = Keystroke::parse(stroke).map_err(|e| format!("{stroke}: {e}"))?;
    cx.update(|window, cx| {
        window.dispatch_keystroke(stroke, cx);
    })
    .map_err(gone)?;
    pause(cx, 150).await;
    Ok(())
}

/// Types `text` a character at a time, as the keyboard does.
async fn type_text(cx: &mut AsyncWindowContext, text: &str) -> Step<()> {
    for c in text.chars() {
        let stroke = Keystroke { modifiers: Modifiers::default(), key: c.to_string(), key_char: Some(c.to_string()) };
        cx.update(|window, cx| {
            window.dispatch_keystroke(stroke, cx);
        })
        .map_err(gone)?;
        pause(cx, 40).await;
    }
    pause(cx, 200).await;
    Ok(())
}

/// How long a step may take on a slow machine (a hosted CI runner): each wait ends as soon as
/// its condition holds, so this only bounds a failing run.
const STEP_MS: u64 = 10_000;

/// Waits (up to `ms`) until `done` holds.
async fn until(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, ms: u64, done: impl Fn(&WaftApp, &Window) -> bool) -> Step<bool> {
    for _ in 0..ms / 50 {
        if this.update_in(cx, |app, window, _| done(app, window)).map_err(gone)? {
            return Ok(true);
        }
        pause(cx, 50).await;
    }
    Ok(false)
}

/// The current match: its card's index, its index there, and its first rect's top and bottom
/// in the window, when its body is painted.
fn current(app: &WaftApp) -> Option<(usize, usize, Option<(f32, f32)>)> {
    let (id, k) = app.reader.find.as_ref()?.current.clone()?;
    let view = app.reader.thread.as_ref()?;
    let ix = view.cards.iter().position(|c| c.msg.id == id)?;
    let at = view.cards[ix].body.as_ref().and_then(|b| {
        let b = b.borrow();
        let r = b.doc.find_matches().get(k)?.rects.first().copied()?;
        let p = b.to_window(0., r.y0)?;
        Some((f32::from(p.y), f32::from(p.y) + r.height()))
    });
    Some((ix, k, at))
}

/// Whether the current match is painted inside the reader, below the toolbar and the bar.
fn in_view(app: &WaftApp) -> bool {
    let bounds = app.reader_scroll.bounds();
    let (top, bottom) = (f32::from(bounds.top()) + FIND_TEST_BAND - 1., f32::from(bounds.bottom()) - 23.);
    current(app).and_then(|c| c.2).is_some_and(|(y0, y1)| y0 >= top && y1 <= bottom)
}

/// Each card: (expanded, made in the background now, body translated, matches) — for failures.
fn cards(app: &WaftApp) -> Vec<(bool, bool, Option<bool>, usize)> {
    let counts = app.find_counts();
    let Some(view) = app.reader.thread.as_ref() else { return Vec::new() };
    view.cards
        .iter()
        .zip(counts.iter().map(|c| c.1).chain(std::iter::repeat(0)))
        .map(|(c, n)| (c.expanded, c.building, c.body.as_ref().map(|b| b.borrow().doc.is_translated()), n))
        .collect()
}

/// Puts `query` in the field as typing does (`set_text` alone tells no one).
fn search(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, query: &str) -> Step<()> {
    this.update_in(cx, |app, window, cx| {
        if let Some(input) = app.reader.find.as_ref().map(|b| b.input.clone()) {
            input.update(cx, |input, cx| input.set_text(query, cx));
        }
        app.find_changed(window, cx);
    })
    .map_err(gone)
}

fn total(app: &WaftApp) -> usize {
    app.find_counts().iter().map(|c| c.1).sum()
}

async fn run(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    // Two messages from the open one: the older folded, the newer open.
    this.update_in(cx, |app, _, cx| {
        let thread = app.selected_thread().cloned().ok_or("no mail is open")?;
        let newer = app.mailbox.sample_message(&thread).ok_or("no sample message")?;
        let mut older = newer.clone();
        older.id = format!("{}-m0", thread.id);
        older.date -= 3_600_000;
        older.is_unread = false;
        let mut newer = newer;
        newer.is_unread = false;
        app.show_messages(thread, None, vec![older, newer]);
        cx.notify();
        Ok::<_, String>(())
    })
    .map_err(gone)??;
    let painted = until(this, cx, 3 * STEP_MS, |app, _| {
        app.reader.thread.as_ref().is_some_and(|v| {
            v.cards.len() == 2 && !v.cards[0].expanded && v.cards[1].body.as_ref().is_some_and(|b| b.borrow().first_painted().is_some())
        })
    })
    .await?;
    if !painted {
        return Err("the conversation of two (the older folded) was not shown".into());
    }
    // The window the run got (a small screen gives a smaller one than the 1280×820 asked for).
    let reader = this.update_in(cx, |app, window, _| (window.viewport_size(), app.reader_scroll.bounds().size)).map_err(gone)?;
    println!("[reader-find-e2e] conversation: ok (window {:?}, reader {:?})", reader.0, reader.1);

    key(cx, if cfg!(target_os = "macos") { "cmd-f" } else { "ctrl-f" }).await?;
    let focused = this.update_in(cx, |app, window, cx| app.reader.find.as_ref().map(|b| b.input.read(cx).focus_handle(cx).is_focused(window))).map_err(gone)?;
    if focused != Some(true) {
        return Err(format!("⌘F: the bar is {focused:?} (open with the focus)"));
    }
    println!("[reader-find-e2e] cmd-f: ok");

    type_text(cx, "lumenx").await?;
    key(cx, if cfg!(target_os = "macos") { "cmd-z" } else { "ctrl-z" }).await?;
    // The folded card's text is read off the UI thread.
    until(this, cx, STEP_MS, |app, _| app.find_counts().first().is_some_and(|c| c.1 > 0)).await?;
    let (typed, counts, position) = this
        .update_in(cx, |app, _, cx| {
            let bar = app.reader.find.as_ref();
            (bar.map(|b| b.input.read(cx).text().to_owned()), app.find_counts(), app.find_position())
        })
        .map_err(gone)?;
    if typed.as_deref() != Some("lumen") {
        return Err(format!("typing: the field reads {typed:?}"));
    }
    let (folded, open) = (counts[0].1, counts[1].1);
    if folded == 0 || open < 2 || position.1 != folded + open || position.0.is_none() {
        return Err(format!("typing: counts {counts:?}, position {position:?}"));
    }
    if !until(this, cx, STEP_MS, |app, _| current(app).is_some_and(|c| c.0 == 1) && in_view(app)).await? {
        return Err(format!("typing: the first match is not in view: {:?}", this.update_in(cx, |app, _, _| current(app)).map_err(gone)?));
    }
    println!("[reader-find-e2e] typing: ok ({folded} in the folded card, {open} in the open one, at {:?})", position.0);

    // Enter through the open card's matches, each in view, then on into the folded card.
    let start = this.update_in(cx, |app, _, _| current(app).map(|c| c.1)).map_err(gone)?.unwrap_or(0);
    let mut seen_scroll = Vec::new();
    for k in start + 1..open {
        key(cx, "enter").await?;
        if !until(this, cx, STEP_MS, |app, _| current(app).is_some_and(|c| c.0 == 1 && c.1 == k) && in_view(app)).await? {
            return Err(format!("enter to match {k}: {:?}", this.update_in(cx, |app, _, _| current(app)).map_err(gone)?));
        }
        seen_scroll.push(this.update_in(cx, |app, _, _| f32::from(app.reader_scroll.offset().y)).map_err(gone)?);
    }
    println!("[reader-find-e2e] enter through the open card: ok (reader scrolled to {seen_scroll:?})");
    key(cx, "enter").await?;
    let opened = until(this, cx, STEP_MS, |app, _| {
        app.reader.thread.as_ref().is_some_and(|v| v.cards[0].expanded) && current(app).is_some_and(|c| c.0 == 0 && c.1 == 0) && in_view(app)
    })
    .await?;
    if !opened {
        return Err(format!("enter into the folded card: {:?}", this.update_in(cx, |app, _, _| current(app)).map_err(gone)?));
    }
    println!("[reader-find-e2e] enter opens the folded card: ok");

    key(cx, "shift-enter").await?;
    let last = open - 1;
    if !until(this, cx, STEP_MS, |app, _| current(app).is_some_and(|c| c.0 == 1 && c.1 == last) && in_view(app)).await? {
        return Err(format!("shift-enter: {:?}", this.update_in(cx, |app, _, _| current(app)).map_err(gone)?));
    }
    println!("[reader-find-e2e] shift-enter: ok");
    key(cx, if cfg!(target_os = "macos") { "cmd-g" } else { "ctrl-g" }).await?;
    if !until(this, cx, STEP_MS, |app, _| current(app).is_some_and(|c| c.0 == 0 && c.1 == 0) && in_view(app)).await? {
        return Err(format!("cmd-g: {:?}", this.update_in(cx, |app, _, _| current(app)).map_err(gone)?));
    }
    println!("[reader-find-e2e] cmd-g: ok");

    // Translated, the English word is gone and its translation is found. The mail keeps its
    // brand name untranslated (`<span translate="no">Lumen Cloud</span>`, as the translator
    // does in the app), so "lumen" stays in part; "backups" is only in translated text.
    let before = this.update_in(cx, |app, _, _| total(app)).map_err(gone)?;
    let english = "backups";
    search(this, cx, english)?;
    let english_before = this.update_in(cx, |app, _, _| total(app)).map_err(gone)?;
    if english_before == 0 {
        return Err(format!("translation: {english} not found before translating"));
    }
    this.update_in(cx, |app, window, cx| app.toggle_translate(window, cx)).map_err(gone)?;
    let translated = until(this, cx, STEP_MS, |app, _| {
        app.reader.thread.as_ref().is_some_and(|v| v.cards.iter().all(|c| c.body.as_ref().is_some_and(|b| b.borrow().doc.is_translated()))) && total(app) == 0
    })
    .await?;
    if !translated {
        return Err(format!("translated: {} matches for {english} left; cards {:?}", this.update_in(cx, |app, _, _| total(app)).map_err(gone)?, this.update_in(cx, |app, _, _| cards(app)).map_err(gone)?));
    }
    let shown_translated = waftmail_mail_html::pseudo_translate(english);
    search(this, cx, &shown_translated)?;
    let found = this.update_in(cx, |app, _, _| total(app)).map_err(gone)?;
    if found == 0 {
        return Err(format!("translated: {shown_translated} found nothing"));
    }
    search(this, cx, "lumen")?;
    let kept = this.update_in(cx, |app, _, _| total(app)).map_err(gone)?;
    if kept == 0 || kept >= before {
        return Err(format!("translated: lumen found {kept} times, {before} before (the brand name is kept, the rest translated)"));
    }
    this.update_in(cx, |app, window, cx| app.toggle_translate(window, cx)).map_err(gone)?;
    if !until(this, cx, STEP_MS, |app, _| total(app) == before).await? {
        return Err(format!("back from the translation: {} matches, {before} before", this.update_in(cx, |app, _, _| total(app)).map_err(gone)?));
    }
    println!("[reader-find-e2e] translation: ok ({english} {english_before} → 0, {shown_translated} {found}, lumen {before} → {kept} → {before})");

    // Escape from the field: no bar, no marks, the reader has the focus.
    this.update_in(cx, |app, window, cx| {
        if let Some(input) = app.reader.find.as_ref().map(|b| b.input.clone()) {
            window.focus(&input.read(cx).focus_handle(cx), cx);
        }
    })
    .map_err(gone)?;
    key(cx, "escape").await?;
    let cleared = this
        .update_in(cx, |app, window, _| {
            let marks = app.reader.thread.as_ref().is_some_and(|v| {
                v.cards.iter().filter_map(|c| c.body.as_ref()).any(|b| {
                    let b = b.borrow();
                    b.find_marks.is_some() || !b.doc.find_matches().is_empty()
                })
            });
            (app.reader.find.is_none(), !marks, app.focus.is_focused(window))
        })
        .map_err(gone)?;
    if cleared != (true, true, true) {
        return Err(format!("escape: (bar closed, marks cleared, reader focused) = {cleared:?}"));
    }
    println!("[reader-find-e2e] escape: ok");
    Ok(())
}

impl WaftApp {
    pub(super) fn reader_find_e2e(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.mailbox.core.is_some() {
            println!("[reader-find-e2e] FAIL: sample mode only (no --data-dir)");
            std::process::exit(1);
        }
        cx.spawn_in(window, async move |this, cx| {
            pause(cx, 1500).await;
            match run(&this, cx).await {
                Ok(()) => {
                    println!("[reader-find-e2e] PASS");
                    std::process::exit(0);
                }
                Err(e) => {
                    println!("[reader-find-e2e] FAIL: {e}");
                    std::process::exit(1);
                }
            }
        })
        .detach();
    }
}
