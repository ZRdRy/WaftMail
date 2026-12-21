//! Find in the open mail (⌘F). The desktop app has no find in a mail: this is a user-approved
//! new feature (2026-12-13, docs/native-rewrite/01-ui-and-feature-inventory.md), made of the
//! app's existing parts: the palette's search field, and its `mark` colours.
//!
//! - ⌘F (Ctrl+F elsewhere) opens a small find bar at the top right of the reader, under the
//!   toolbar. With the bar open, ⌘F gives it the focus again and selects what was typed.
//! - Matching is `waftmail_mail_html`'s find (document/find.rs): case-, accent- and
//!   width-insensitive, Chinese, Japanese and Korean character by character, over the text the
//!   reader shows (the translation while the mail is translated; quoted history once it is
//!   shown). The subject is not searched.
//! - Every match is marked with the palette's `mark` background (`--waftmail-accent-soft`), the
//!   current one with the body's selection colour; the bar reads "3 / 12", or 无结果.
//! - Enter or ⌘G goes to the next match, Shift+Enter or ⇧⌘G to the previous one (↓ and ↑ as
//!   well), wrapping round. The current match is scrolled into view, sideways too in a body
//!   wider than the column. In a conversation every card is searched: an open card's body as
//!   laid out, a folded card's text (`text_for_find`, read from this computer only, never
//!   downloaded for this); going to a match in a folded card opens it.
//! - Escape closes the bar, clears the marks and gives the focus back to the reader; opening
//!   another mail closes it. Matches follow the bodies as pictures load, the translation is
//!   switched or the window is resized (each relayout finds them again).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{actions, div, prelude::*, px, AnyElement, App, Context, Entity, Focusable, FontWeight, KeyBinding, Role, Subscription, Window};
use waftmail_mail_view::FindMarks;

use crate::app::WaftApp;
use crate::compose::input::{InputEvent, InputStyle, TextInput};
use crate::i18n::Lang;
use crate::theme::shadows;
use crate::widgets::icon;

actions!(reader_find, [FindInMail, FindNext, FindPrevious]);

/// Where the find keys work: the main window, unless a dialog, the palette or Settings has them.
const WHERE: &str = "(MailWindow || ReaderWindow) && !Confirm && !Palette && !Settings";

/// The find field's key context.
const FIELD: &str = "ReaderFind";

/// How long a match waits for its body to be laid out and painted to be scrolled into view.
const REVEAL_WAIT: Duration = Duration::from_secs(5);

pub(crate) fn bind_keys(cx: &mut App) {
    let mac = cfg!(target_os = "macos");
    cx.bind_keys([
        KeyBinding::new(if mac { "cmd-f" } else { "ctrl-f" }, FindInMail, Some(WHERE)),
        KeyBinding::new(if mac { "cmd-g" } else { "ctrl-g" }, FindNext, Some(WHERE)),
        KeyBinding::new(if mac { "cmd-shift-g" } else { "ctrl-shift-g" }, FindPrevious, Some(WHERE)),
        // In the field, ⇧↩ goes back. A binding, not the input's Enter event and the window's
        // modifiers: a key sent to the window (tests, assistive tools) doesn't change those.
        KeyBinding::new("shift-enter", FindPrevious, Some(FIELD)),
    ]);
}

/// The bar's words, in the app's six languages (the desktop catalogs have none for it).
struct Words {
    field: &'static str,
    none: &'static str,
    previous: &'static str,
    next: &'static str,
}

fn words(lang: Lang) -> Words {
    let (field, none, previous, next) = match lang {
        Lang::ZhCn => ("在邮件中查找", "无结果", "上一个", "下一个"),
        Lang::ZhHant => ("在郵件中尋找", "無結果", "上一個", "下一個"),
        Lang::En => ("Find in Mail", "No results", "Previous", "Next"),
        Lang::Ja => ("メール内を検索", "一致なし", "前へ", "次へ"),
        Lang::Fr => ("Rechercher dans le message", "Aucun résultat", "Précédent", "Suivant"),
        Lang::Es => ("Buscar en el mensaje", "Sin resultados", "Anterior", "Siguiente"),
    };
    Words { field, none, previous, next }
}

/// The open find bar.
pub(crate) struct FindBar {
    pub(super) input: Entity<TextInput>,
    _events: Subscription,
    /// The conversation it was opened on.
    thread_id: String,
    /// What is looked for.
    pub(super) query: String,
    /// The current match: its card (message id) and its index among the card's matches.
    pub(super) current: Option<(String, usize)>,
    /// Folded cards' text, by message id, read when the bar opened.
    folded: HashMap<String, String>,
}

/// The highlight of the current match: the body's `::selection` colour (frame.rs).
fn current_colour(dark: bool) -> gpui::Rgba {
    let theme = if dark { waftmail_mail_html::FrameTheme::DarkDimmed } else { waftmail_mail_html::FrameTheme::Light };
    let (r, g, b, a) = theme.selection_rgba();
    gpui::Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a }
}

impl WaftApp {
    /// ⌘F: opens the bar on the open mail, or gives the open bar the focus and selects its text.
    pub(crate) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thread_id) = self.reader.thread.as_ref().map(|v| v.thread_id.clone()) else { return };
        if let Some(bar) = self.reader.find.as_ref().filter(|b| b.thread_id == thread_id) {
            let input = bar.input.clone();
            input.update(cx, |input, cx| input.select_all(cx));
            window.focus(&input.read(cx).focus_handle(cx), cx);
            return;
        }
        let t = self.theme();
        let style = InputStyle {
            size: 13.,
            line_height: 20.,
            weight: FontWeight::NORMAL,
            color: t.ink,
            placeholder: t.ink_3,
            selection: t.accent_soft,
            selection_inactive: t.wash_strong,
        };
        // The palette's search field, spellcheck off as cmdk's.
        let input = cx.new(|cx| {
            let mut input = TextInput::new(words(self.lang).field, style, window, cx);
            input.spellcheck = false;
            input
        });
        let events = cx.subscribe_in(&input, window, |app, _, event: &InputEvent, window, cx| match event {
            InputEvent::Changed => app.find_changed(window, cx),
            InputEvent::Enter => app.find_step(true, window, cx),
            InputEvent::Down => app.find_step(true, window, cx),
            InputEvent::Up => app.find_step(false, window, cx),
            InputEvent::Escape => app.close_find(true, window, cx),
            _ => {}
        });
        window.focus(&input.read(cx).focus_handle(cx), cx);
        self.reader.find = Some(FindBar { input, _events: events, thread_id: thread_id.clone(), query: String::new(), current: None, folded: HashMap::new() });
        self.read_folded_text(thread_id, cx);
        cx.notify();
    }

    /// Reads the folded cards' bodies (stored here only) and their text, off the UI thread.
    fn read_folded_text(&mut self, thread_id: String, cx: &mut Context<Self>) {
        let Some(thread) = self.selected_thread().cloned() else { return };
        let Some(view) = self.reader.thread.as_ref() else { return };
        let mut bodies = Vec::new();
        for card in view.cards.iter().filter(|c| c.body.is_none()) {
            let html = match &card.html {
                Some(html) => Some(html.clone()),
                None => match self.mailbox.read_message_body(&thread, &card.msg) {
                    crate::model::BodyRead::Ready(html) => Some(html),
                    // Not stored here: not downloaded for find; it counts once opened.
                    _ => None,
                },
            };
            if let Some(html) = html {
                bodies.push((card.msg.id.clone(), html));
            }
        }
        if bodies.is_empty() {
            return;
        }
        let texts = cx.background_spawn(async move {
            bodies.into_iter().map(|(id, html)| (id, waftmail_mail_html::text_for_find(&html))).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let texts = texts.await;
            let _ = this.update(cx, |app, cx| {
                if let Some(bar) = app.reader.find.as_mut().filter(|b| b.thread_id == thread_id) {
                    bar.folded.extend(texts);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Each card's matches, in order: (message id, count, whether its body is laid out).
    pub(super) fn find_counts(&self) -> Vec<(String, usize, bool)> {
        let (Some(bar), Some(view)) = (self.reader.find.as_ref(), self.reader.thread.as_ref()) else { return Vec::new() };
        view.cards
            .iter()
            .map(|card| match &card.body {
                Some(body) => {
                    let body = body.borrow();
                    (card.msg.id.clone(), body.doc.find_matches().len(), body.first_painted().is_some())
                }
                None => {
                    let count = bar.folded.get(&card.msg.id).map_or(0, |text| waftmail_mail_html::count_in_text(text, &bar.query));
                    (card.msg.id.clone(), count, false)
                }
            })
            .collect()
    }

    /// The bar's "3 / 12": the current match's place among all, and how many there are.
    pub(super) fn find_position(&self) -> (Option<usize>, usize) {
        let counts = self.find_counts();
        let total = counts.iter().map(|c| c.1).sum();
        let Some((id, k)) = self.reader.find.as_ref().and_then(|b| b.current.clone()) else { return (None, total) };
        let mut before = 0;
        for (card, count, _) in &counts {
            if *card == id {
                return (if *count > 0 { Some(before + k.min(count - 1) + 1) } else { None }, total);
            }
            before += count;
        }
        (None, total)
    }

    /// What is typed changed: the bodies look for it, and the current match is the first one
    /// from the top of the reader down (or the first of all).
    pub(super) fn find_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = self.reader.find.as_mut() else { return };
        bar.query = bar.input.read(cx).text().to_owned();
        bar.current = None;
        self.sync_find();
        let top = f32::from(self.reader_scroll.bounds().top());
        let counts = self.find_counts();
        let mut first = None;
        if let Some(view) = self.reader.thread.as_ref() {
            for card in &view.cards {
                let Some(body) = card.body.as_ref() else { continue };
                let body = body.borrow();
                let matches = body.doc.find_matches();
                let below = matches.iter().position(|m| body.to_window(m.rects[0].x0, m.rects[0].y1).is_some_and(|p| f32::from(p.y) >= top));
                if let Some(k) = below {
                    first = Some((card.msg.id.clone(), k));
                    break;
                }
            }
        }
        let first = first.or_else(|| counts.iter().find(|c| c.1 > 0 && c.2).map(|c| (c.0.clone(), 0))).or_else(|| counts.iter().find(|c| c.1 > 0).map(|c| (c.0.clone(), 0)));
        if let Some(bar) = self.reader.find.as_mut() {
            bar.current = first;
        }
        self.sync_find();
        self.reveal_find(Instant::now() + REVEAL_WAIT, window, cx);
        cx.notify();
    }

    /// Next (or previous) match, wrapping round; a match in a folded card opens the card.
    pub(crate) fn find_step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = self.reader.find.as_ref() else { return };
        let counts = self.find_counts();
        let total: usize = counts.iter().map(|c| c.1).sum();
        if total == 0 {
            return;
        }
        let flat: Vec<(usize, usize)> = counts.iter().enumerate().flat_map(|(ix, c)| (0..c.1).map(move |k| (ix, k))).collect();
        let at = bar.current.as_ref().and_then(|(id, k)| {
            let ix = counts.iter().position(|c| c.0 == *id)?;
            flat.iter().position(|&(i, j)| i == ix && j == (*k).min(counts[ix].1.saturating_sub(1)))
        });
        let next = match (at, forward) {
            (None, true) => 0,
            (None, false) => total - 1,
            (Some(i), true) => (i + 1) % total,
            (Some(i), false) => (i + total - 1) % total,
        };
        let (ix, k) = flat[next];
        let id = counts[ix].0.clone();
        let folded = self.reader.thread.as_ref().and_then(|v| v.cards.get(ix)).is_some_and(|c| !c.expanded);
        if folded {
            self.toggle_card(ix, window, cx);
        }
        if let Some(bar) = self.reader.find.as_mut() {
            bar.current = Some((id, k));
        }
        self.sync_find();
        self.reveal_find(Instant::now() + REVEAL_WAIT, window, cx);
        cx.notify();
    }

    /// Escape: the bar closes, the marks go, and the focus goes back to the reader when asked.
    pub(crate) fn close_find(&mut self, refocus: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.reader.find.take().is_none() {
            return;
        }
        self.sync_find();
        if refocus {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// Keeps every body's query and marks in step with the bar (each render, and after a change):
    /// a body made since (a card opened, the body made again) is searched too. Another mail
    /// closes the bar.
    pub(crate) fn sync_find(&mut self) {
        let open = self.reader.thread.as_ref().map(|v| v.thread_id.clone());
        if self.reader.find.as_ref().is_some_and(|b| Some(&b.thread_id) != open.as_ref()) {
            self.reader.find = None;
        }
        let t = self.theme();
        let Some(view) = self.reader.thread.as_ref() else { return };
        let bar = self.reader.find.as_ref();
        for card in &view.cards {
            let Some(body) = card.body.as_ref() else { continue };
            let mut body = body.borrow_mut();
            let marks = bar.map(|bar| FindMarks {
                current: bar.current.as_ref().filter(|(id, _)| *id == card.msg.id).map(|(_, k)| *k),
                mark: t.accent_soft,
                current_mark: current_colour(t.dark),
            });
            body.doc.set_find_query(bar.map_or("", |b| b.query.as_str()));
            if body.find_marks != marks {
                body.find_marks = marks;
            }
        }
    }

    /// Brings the current match into view once its body is laid out and painted, trying again
    /// each frame until `until`: a card just opened has its body made off the UI thread, which
    /// takes longer on a slow machine than any fixed number of frames.
    fn reveal_find(&mut self, until: Instant, window: &mut Window, cx: &mut Context<Self>) {
        cx.on_next_frame(window, move |app, window, cx| {
            if !app.reveal_find_now(cx) && Instant::now() < until {
                app.reveal_find(until, window, cx);
                window.refresh();
            }
        });
        window.refresh();
    }

    /// The current match in view now. Returns whether there was nothing left to wait for.
    fn reveal_find_now(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((id, k)) = self.reader.find.as_ref().and_then(|b| b.current.clone()) else { return true };
        let Some(body) = self.reader.thread.as_ref().and_then(|v| v.cards.iter().find(|c| c.msg.id == id)).and_then(|c| c.body.clone()) else {
            return false;
        };
        let (rect, painted, count) = {
            let body = body.borrow();
            let matches = body.doc.find_matches();
            (matches.get(k.min(matches.len().saturating_sub(1))).and_then(|m| m.rects.first().copied()), body.first_painted().is_some(), matches.len())
        };
        let Some(rect) = rect else { return painted };
        if k >= count {
            // A folded card's text counted more than its laid-out body has: its last match.
            if let Some(bar) = self.reader.find.as_mut() {
                bar.current = Some((id, count - 1));
            }
            self.sync_find();
        }
        let moved_sideways = body.borrow_mut().reveal_x(rect.x0, rect.x1);
        let Some(at) = body.borrow().to_window(0., rect.y0) else { return false };
        let bounds = self.reader_scroll.bounds();
        let (top, bottom) = (f32::from(bounds.top()) + FIND_BAND_TOP, f32::from(bounds.bottom()) - 24.);
        let (y0, y1) = (f32::from(at.y), f32::from(at.y) + rect.height());
        if y0 < top || y1 > bottom {
            let offset = self.reader_scroll.offset();
            let target = f32::from(bounds.top()) + f32::from(bounds.size.height) * 0.35;
            let max = f32::from(self.reader_scroll.max_offset().y);
            let y = (f32::from(offset.y) + target - y0).clamp(-max, 0.);
            self.reader_scroll.set_offset(gpui::point(offset.x, px(y)));
            cx.notify();
        } else if moved_sideways {
            cx.notify();
        }
        true
    }

    /// The bar, over the top right of the reader.
    pub(crate) fn find_bar_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let bar = self.reader.find.as_ref()?;
        let t = self.theme();
        let w = words(self.lang);
        let (at, total) = self.find_position();
        let count = if bar.query.trim().is_empty() {
            String::new()
        } else if total == 0 {
            w.none.to_owned()
        } else {
            format!("{} / {}", at.map_or("0".to_owned(), |n| n.to_string()), total)
        };
        let button = |id: &'static str, glyph: &'static str, label: String| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .size(px(24.))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .hover(|s| s.bg(t.wash_strong))
                .child(icon(glyph, 14., t.ink_2))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        Some(
            div()
                .absolute()
                .top(px(52. + 8.))
                .right(px(16.))
                .h(px(36.))
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(10.))
                .pr(px(4.))
                .border_1()
                .border_color(t.border)
                .rounded(px(8.))
                .bg(t.surface_elevated)
                .shadow(shadows(&t.menu_shadow))
                .text_color(t.ink)
                .child(icon("search", 14., t.ink_3))
                .child(div().id("reader-find-field").key_context(FIELD).role(Role::SearchInput).aria_label(w.field).w(px(180.)).child(bar.input.clone()))
                .child(div().min_w(px(44.)).flex_none().text_size(px(12.)).text_color(t.ink_3).whitespace_nowrap().child(count))
                .child(div().w(px(1.)).h(px(16.)).bg(t.border))
                .child(button("reader-find-previous", "chevron-up", w.previous.to_owned()).on_click(cx.listener(|app, _, window, cx| app.find_step(false, window, cx))))
                .child(button("reader-find-next", "chevron-down", w.next.to_owned()).on_click(cx.listener(|app, _, window, cx| app.find_step(true, window, cx))))
                .child(button("reader-find-close", "x", self.lang.t("关闭")).on_click(cx.listener(|app, _, window, cx| app.close_find(true, window, cx))))
                .into_any_element(),
        )
    }
}

/// How far below the reader's top a match must be to count as in view: under the toolbar
/// (52px) and the bar (8px down, 36px tall), with some room.
pub(super) const FIND_BAND_TOP: f32 = 52. + 8. + 36. + 12.;
