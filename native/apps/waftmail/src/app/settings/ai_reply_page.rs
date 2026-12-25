//! AI 与安全 → AI 功能 → AI 回复 (AiReplySettings.tsx): the quick replies and tones AI 智能回复
//! offers, and what every reply follows. As in the app, typing saves 400 ms after the last
//! change (`change`), and adding, removing and choosing the default tone save at once; a
//! removal and 恢复默认 say so in a toast with 撤销. Changes made elsewhere (the popover
//! remembers the last tone, the interface language) show unless a save from here is waiting.
//!
//! Approximate: an item's fields appear without the 160 ms height animation, and text past a
//! field's `maxLength` is cut after it is typed or pasted (the caret then goes to the end).

use std::time::Duration;

use gpui::{div, prelude::*, px, AnimationExt, AnyElement, Context, Div, Entity, Focusable, FontWeight, Rgba, SharedString, Subscription, Task, Window};
use waftmail_core::models::{AiReplyPreset, AiReplySettings};

use super::field::{Field, FieldEvent, FieldStyle};
use super::values::Change;
use super::view::{card, field_style};
use crate::app::ai_reply::default_ai_reply;
use crate::app::toast::ToastKind;
use crate::app::{MenuAction, WaftApp};
use crate::i18n::Lang;
use crate::theme::Theme;
use crate::widgets::icon;

/// `PRESET_LABEL_LIMIT`, `PRESET_PROMPT_LIMIT`, `GUIDANCE_LIMIT` (src/lib/aiReplyPresets.ts).
const LABEL_LIMIT: usize = 16;
const PROMPT_LIMIT: usize = 500;
const GUIDANCE_LIMIT: usize = 1000;
/// `#007AFF`: 添加…, and the default tone's dot.
/// A `<textarea>` is inline: its baseline is its bottom edge, so the line it sits on goes on
/// below it by the strut's descent. Measured in WebKit under both text areas' boxes (zh-CN and
/// en alike): the divider after an open item is 6 px lower than its padding alone puts it.
const TEXTAREA_LINE_DESCENT: f32 = 6.;
const SYSTEM_BLUE: Rgba = Rgba { r: 0., g: 122. / 255., b: 1., a: 1. };

/// Which list an item is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetList {
    QuickReplies,
    Tones,
}

impl PresetList {
    fn of(self, prefs: &AiReplySettings) -> &Vec<AiReplyPreset> {
        match self {
            PresetList::QuickReplies => &prefs.quick_replies,
            PresetList::Tones => &prefs.tones,
        }
    }

    fn of_mut(self, prefs: &mut AiReplySettings) -> &mut Vec<AiReplyPreset> {
        match self {
            PresetList::QuickReplies => &mut prefs.quick_replies,
            PresetList::Tones => &mut prefs.tones,
        }
    }

    fn key(self) -> &'static str {
        match self {
            PresetList::QuickReplies => "reply",
            PresetList::Tones => "tone",
        }
    }
}

/// The item being edited and its two fields.
struct Editing {
    id: String,
    list: PresetList,
    label: Entity<Field>,
    prompt: Entity<Field>,
    _subscriptions: [Subscription; 2],
}

/// The page while it is shown.
pub struct AiReplyPage {
    /// `prefs`: what the page shows.
    prefs: AiReplySettings,
    /// `pending`: a change not saved yet, and its 400 ms timer.
    pending: Option<AiReplySettings>,
    timer: Option<Task<()>>,
    /// What `prefs` was last taken from (`aiReply` and the language), to follow changes made
    /// elsewhere.
    source: (Option<AiReplySettings>, Lang),
    editing: Option<Editing>,
    /// The item's fields unfolding since (`initial={{ opacity: 0, height: 0 }}`), and the
    /// item's whose fields fold away (`exit`), each over [`FOLD`].
    opened: Option<std::time::Instant>,
    closing: Option<(Editing, std::time::Instant)>,
    guidance: Entity<Field>,
    _guidance_subscription: Subscription,
}

/// `aiReplyOf`.
fn prefs_of(saved: Option<&AiReplySettings>, lang: Lang) -> AiReplySettings {
    saved.cloned().unwrap_or_else(|| default_ai_reply(lang))
}

/// `newPresetId`: `custom-` and eight hex digits.
fn new_preset_id() -> String {
    format!("custom-{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
}

/// `maxLength`: the first `limit` characters (UTF-16 units in WebKit; the same for the BMP).
fn limited(text: &str, limit: usize) -> Option<String> {
    (text.encode_utf16().count() > limit).then(|| super::field::fitting(text, limit))
}

/// A field's text after a change, cut to `limit` in the field too (the field's `max_len`
/// already keeps typing and pasting within it; this catches what came in another way).
fn typed(field: &Entity<Field>, limit: usize, cx: &mut Context<WaftApp>) -> String {
    let text = field.read(cx).text().to_owned();
    match limited(&text, limit) {
        Some(cut) => {
            field.update(cx, |f, cx| {
                f.set_text(&cut, cx);
                f.move_to_end(cx);
            });
            cut
        }
        None => text,
    }
}

/// The fields' fold (`duration: 0.16, ease: EASE_APPLE`).
const FOLD: Duration = Duration::from_millis(160);

/// The open item's fields at their full height: `pt-2.5`, the 32px name, `gap-2`, the
/// three-row text area and what is under it.
const FIELDS_HEIGHT: f32 = 10. + 32. + 8. + 3. * 13. * 1.625 + 16. + 2. + TEXTAREA_LINE_DESCENT;

/// `leading-relaxed` for the 13px text areas.
fn area_style(t: &Theme) -> FieldStyle {
    FieldStyle { line_height: 13. * 1.625, ..field_style(t) }
}

impl WaftApp {
    /// Called as the settings dialog is drawn: the page made when AI 回复 shows, kept in step
    /// with changes made elsewhere, and saved and let go when it is left (`useEffect(() =>
    /// flush, [])`).
    pub(crate) fn sync_ai_reply_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.settings.open
            && self.settings.ai.page.as_ref().is_some_and(|p| p.detail == Some(super::ai::AiDetail::Reply));
        if !shown {
            if self.settings.ai.reply.is_some() {
                self.flush_ai_reply(cx);
                self.settings.ai.reply = None;
            }
            return;
        }
        let lang = self.lang;
        let source = (self.settings.values.ai_reply.clone(), lang);
        let t = self.theme();
        match self.settings.ai.reply.as_mut() {
            None => {
                let prefs = prefs_of(source.0.as_ref(), lang);
                let placeholder = lang.t("例如：落款写「张三」；英文来信也用中文回复；不用感叹号");
                let text = prefs.guidance.clone();
                let guidance = cx.new(|cx| {
                    let mut f = Field::new(placeholder, true, area_style(t), window, cx);
                    f.tab_stop = true;
                    f.max_len = Some(GUIDANCE_LIMIT);
                    f.set_text(&text, cx);
                    f
                });
                let subscription = cx.subscribe(&guidance, |app, field, event: &FieldEvent, cx| {
                    if matches!(event, FieldEvent::Changed | FieldEvent::Pasted) {
                        let text = typed(&field, GUIDANCE_LIMIT, cx);
                        let Some(page) = app.settings.ai.reply.as_ref() else { return };
                        if page.prefs.guidance != text {
                            let next = AiReplySettings { guidance: text, ..page.prefs.clone() };
                            app.change_ai_reply(next, false, cx);
                        }
                    }
                });
                self.settings.ai.reply = Some(AiReplyPage {
                    prefs,
                    pending: None,
                    timer: None,
                    source,
                    editing: None,
                    opened: None,
                    closing: None,
                    guidance,
                    _guidance_subscription: subscription,
                });
            }
            Some(page) => {
                // The fields follow the theme.
                for f in [Some(&page.guidance), page.editing.as_ref().map(|e| &e.prompt)].into_iter().flatten() {
                    if f.read(cx).style != area_style(t) {
                        f.update(cx, |f, _| f.style = area_style(t));
                    }
                }
                if let Some(label) = page.editing.as_ref().map(|e| &e.label) {
                    if label.read(cx).style != field_style(t) {
                        label.update(cx, |f, _| f.style = field_style(t));
                    }
                }
                if page.pending.is_none() && page.source != source {
                    let prefs = prefs_of(source.0.as_ref(), lang);
                    page.source = source;
                    self.show_ai_reply_prefs(prefs, true, cx);
                }
            }
        }
    }

    /// `setPrefs`: the page shows `prefs`; with `fields`, its fields are set to them too (prefs
    /// from elsewhere, or 撤销), else they keep what is typed in them. An item gone is no
    /// longer edited.
    fn show_ai_reply_prefs(&mut self, prefs: AiReplySettings, fields: bool, cx: &mut Context<Self>) {
        let Some(page) = self.settings.ai.reply.as_mut() else { return };
        if fields && page.guidance.read(cx).text() != prefs.guidance {
            let text = prefs.guidance.clone();
            page.guidance.update(cx, |f, cx| f.set_text(&text, cx));
        }
        if let Some(editing) = &page.editing {
            match editing.list.of(&prefs).iter().find(|p| p.id == editing.id) {
                Some(item) if fields => {
                    for (field, text) in [(&editing.label, &item.label), (&editing.prompt, &item.prompt)] {
                        if field.read(cx).text() != text.as_str() {
                            let text = text.clone();
                            field.update(cx, |f, cx| f.set_text(&text, cx));
                        }
                    }
                }
                Some(_) => {}
                None => page.editing = None,
            }
        }
        page.prefs = prefs;
        cx.notify();
    }

    /// `change(next, now)`: shown at once, saved 400 ms after the last change or `now`. The
    /// fields are set to `next` only for 撤销 (`fields`); a change made in them stays as typed.
    fn change_ai_reply(&mut self, next: AiReplySettings, now: bool, cx: &mut Context<Self>) {
        self.change_ai_reply_with(next, now, false, cx)
    }

    fn change_ai_reply_with(&mut self, next: AiReplySettings, now: bool, fields: bool, cx: &mut Context<Self>) {
        let Some(page) = self.settings.ai.reply.as_mut() else {
            // The page is gone (a toast's 撤销 after it was left): saved as it is.
            self.change_setting(Change::AiReply(Some(next)), cx);
            return;
        };
        page.pending = Some(next.clone());
        page.timer = None;
        self.show_ai_reply_prefs(next, fields, cx);
        if now {
            self.flush_ai_reply(cx);
        } else if let Some(page) = self.settings.ai.reply.as_mut() {
            page.timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(400)).await;
                let _ = this.update(cx, |app, cx| app.flush_ai_reply(cx));
            }));
        }
    }

    /// `flush`: a change waiting is saved.
    fn flush_ai_reply(&mut self, cx: &mut Context<Self>) {
        let lang = self.lang;
        let Some(page) = self.settings.ai.reply.as_mut() else { return };
        page.timer = None;
        let Some(next) = page.pending.take() else { return };
        page.source = (Some(next.clone()), lang);
        self.change_setting(Change::AiReply(Some(next)), cx);
    }

    /// The prefs the page shows, or would show.
    fn ai_reply_shown(&self) -> AiReplySettings {
        match &self.settings.ai.reply {
            Some(page) => page.prefs.clone(),
            None => prefs_of(self.settings.values.ai_reply.as_ref(), self.lang),
        }
    }

    /// `remove`: taken out at once, with 撤销 in the toast.
    pub(crate) fn remove_ai_reply_preset(&mut self, list: PresetList, id: &str, cx: &mut Context<Self>) {
        let before = self.ai_reply_shown();
        let Some(item) = list.of(&before).iter().find(|p| p.id == id).cloned() else { return };
        let mut next = before.clone();
        list.of_mut(&mut next).retain(|p| p.id != id);
        self.change_ai_reply(next, true, cx);
        let lang = self.lang;
        let name = if item.label.is_empty() { lang.t("未命名") } else { item.label };
        let undo = Some((lang.t("撤销"), MenuAction::AiReplyPrefs(Some(before), false)));
        self.toast(ToastKind::Normal, lang.tf("已删除「{0}」", &[&name]), undo, cx);
    }

    /// `add`: a new item at the end, opened for editing.
    pub(crate) fn add_ai_reply_preset(&mut self, list: PresetList, window: &mut Window, cx: &mut Context<Self>) {
        let lang = self.lang;
        let label = lang.t(if list == PresetList::Tones { "新的语气" } else { "新的快捷回复" });
        let item = AiReplyPreset { id: new_preset_id(), label, prompt: String::new() };
        let mut next = self.ai_reply_shown();
        list.of_mut(&mut next).push(item.clone());
        self.change_ai_reply(next, true, cx);
        self.edit_ai_reply_preset(Some((list, item.id)), window, cx);
    }

    /// The radio: this tone the default, saved at once.
    pub(crate) fn choose_default_tone(&mut self, id: &str, cx: &mut Context<Self>) {
        let next = AiReplySettings { default_tone: id.to_owned(), ..self.ai_reply_shown() };
        self.change_ai_reply(next, true, cx);
    }

    /// `setEditing`: one item's fields open (the name focused and selected), or none.
    pub(crate) fn edit_ai_reply_preset(&mut self, item: Option<(PresetList, String)>, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.theme();
        let lang = self.lang;
        let Some(page) = self.settings.ai.reply.as_mut() else { return };
        let now = std::time::Instant::now();
        page.closing = page.editing.take().map(|e| (e, now));
        page.opened = None;
        let Some((list, id)) = item else {
            cx.notify();
            return;
        };
        let Some(found) = list.of(&page.prefs).iter().find(|p| p.id == id).cloned() else { return };
        let label = cx.new(|cx| {
            let mut f = Field::new(lang.t("名称"), false, field_style(t), window, cx);
            f.tab_stop = true;
            f.max_len = Some(LABEL_LIMIT);
            f.set_text(&found.label, cx);
            f
        });
        let placeholder = lang.t(match list {
            PresetList::Tones => "例如：轻松一点，可以用口语，但不要用表情",
            PresetList::QuickReplies => "例如：提出下周二或周三下午两个可选时间，请对方选一个",
        });
        let prompt = cx.new(|cx| {
            let mut f = Field::new(placeholder, true, area_style(t), window, cx);
            f.tab_stop = true;
            f.max_len = Some(PROMPT_LIMIT);
            f.set_text(&found.prompt, cx);
            f
        });
        let watch = |which: bool, cx: &mut Context<Self>, field: &Entity<Field>| {
            let id = id.clone();
            cx.subscribe(field, move |app, field, event: &FieldEvent, cx| {
                if !matches!(event, FieldEvent::Changed | FieldEvent::Pasted) {
                    return;
                }
                let text = typed(&field, if which { LABEL_LIMIT } else { PROMPT_LIMIT }, cx);
                let mut next = app.ai_reply_shown();
                let Some(item) = list.of_mut(&mut next).iter_mut().find(|p| p.id == id) else { return };
                let slot = if which { &mut item.label } else { &mut item.prompt };
                if *slot != text {
                    *slot = text;
                    app.change_ai_reply(next, false, cx);
                }
            })
        };
        let subscriptions = [watch(true, cx, &label), watch(false, cx, &prompt)];
        // `autoFocus` and `onFocus={(e) => e.currentTarget.select()}`.
        let handle = label.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        label.update(cx, |f, cx| f.select_all(cx));
        if let Some(page) = self.settings.ai.reply.as_mut() {
            page.editing = Some(Editing { id, list, label, prompt, _subscriptions: subscriptions });
            page.opened = Some(now);
        }
        cx.notify();
    }

    /// 恢复默认: the stored choices dropped (`aiReply: null`), with 撤销 in the toast.
    pub(crate) fn restore_ai_reply_defaults(&mut self, cx: &mut Context<Self>) {
        let before = self.settings.values.ai_reply.clone();
        let lang = self.lang;
        if let Some(page) = self.settings.ai.reply.as_mut() {
            page.timer = None;
            page.pending = None;
            page.editing = None;
        }
        self.change_setting(Change::AiReply(None), cx);
        if let Some(page) = self.settings.ai.reply.as_mut() {
            page.source = (None, lang);
            self.show_ai_reply_prefs(default_ai_reply(lang), true, cx);
        }
        let undo = Some((lang.t("撤销"), MenuAction::AiReplyPrefs(before, true)));
        self.toast(ToastKind::Normal, lang.t("已恢复默认的快捷回复与语气"), undo, cx);
    }

    /// A toast's 撤销: what was there before (`change(before, true)`, or for 恢复默认
    /// `updateSettings({ aiReply: before })`).
    pub(crate) fn undo_ai_reply_prefs(&mut self, before: Option<AiReplySettings>, restored: bool, cx: &mut Context<Self>) {
        match before {
            Some(prefs) if !restored => self.change_ai_reply_with(prefs, true, true, cx),
            before => self.change_setting(Change::AiReply(before), cx),
        }
    }

    /// What the page shows, for the end-to-end run: the quick replies and tones as
    /// `label: prompt`, the default tone, the guidance, the item edited and whether a save
    /// waits.
    pub(crate) fn ai_reply_page_shown(&self, cx: &gpui::App) -> Option<String> {
        let page = self.settings.ai.reply.as_ref()?;
        let list = |l: &[AiReplyPreset]| l.iter().map(|p| format!("{}: {}", p.label, p.prompt)).collect::<Vec<_>>();
        let editing = page.editing.as_ref().map(|e| (e.label.read(cx).text().to_owned(), e.prompt.read(cx).text().to_owned()));
        Some(format!(
            "replies {:?} tones {:?} default {:?} guidance {:?} editing {:?} pending {}",
            list(&page.prefs.quick_replies),
            list(&page.prefs.tones),
            page.prefs.default_tone,
            page.guidance.read(cx).text(),
            editing,
            page.pending.is_some()
        ))
    }

    /// The fields of the page, for the end-to-end run: the guidance and the item edited.
    pub(crate) fn ai_reply_page_fields(&self) -> Option<(Entity<Field>, Option<(Entity<Field>, Entity<Field>)>)> {
        let page = self.settings.ai.reply.as_ref()?;
        Some((page.guidance.clone(), page.editing.as_ref().map(|e| (e.label.clone(), e.prompt.clone()))))
    }

    /// `--demo settings-aiReply-e2e`: AI 回复 used as a person would (tests/ai_reply_settings_e2e.rs):
    /// a quick reply renamed and rewritten (saved 400 ms later), a name past 16 characters, a
    /// tone added and made the default (saved at once, and the reply popover starts with it),
    /// a quick reply removed and brought back with 撤销, the guidance typed and the dialog
    /// closed before it was saved, then 恢复默认 and its 撤销. Prints what is stored (read back
    /// from the core), what the page shows and the toasts after each step, then quits.
    pub(super) fn run_ai_reply_settings_e2e(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(Some("aiReply"), window, cx);
        fn report(app: &WaftApp, step: &str, cx: &gpui::App) {
            let stored = match &app.mailbox.core {
                Some(core) => core.settings().map(|s| s.ai_reply).map_err(|e| e.to_string()),
                None => Ok(app.settings.values.ai_reply.clone()),
            };
            let labels = |l: &[AiReplyPreset]| l.iter().map(|p| format!("{}: {}", p.label, p.prompt)).collect::<Vec<_>>();
            let stored = match stored {
                Ok(Some(p)) => format!(
                    "replies {:?} tones {:?} default {:?} guidance {:?}",
                    labels(&p.quick_replies),
                    labels(&p.tones),
                    p.tones.iter().find(|t| t.id == p.default_tone).map(|t| t.label.clone()),
                    p.guidance
                ),
                Ok(None) => "none".into(),
                Err(e) => format!("error {e}"),
            };
            let prefs = app.ai_reply_prefs();
            let tone = prefs.tones.iter().find(|t| t.id == prefs.default_tone).or(prefs.tones.first()).map(|t| t.label.clone());
            println!(
                "settings-ai-reply-e2e: {step}: stored {stored} | page {} | toasts {:?} | reply popover tone {tone:?}",
                app.ai_reply_page_shown(cx).unwrap_or_else(|| "None".into()),
                app.toast_titles()
            );
        }
        let step = |ms: u64| Duration::from_millis(ms);
        // A field's `Changed` reaches the page when the update it was emitted in ends (as each
        // keystroke is an update of its own), so what follows typing is in the next update.
        let type_in = |field: &Entity<Field>, text: &str, cx: &mut Context<Self>| {
            field.update(cx, |f, cx| {
                f.set_text(text, cx);
                cx.emit(FieldEvent::Changed);
            });
        };
        cx.spawn_in(window, async move |this, cx| {
            let executor = cx.background_executor().clone();
            executor.timer(step(800)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                report(app, "opened", cx);
                app.edit_ai_reply_preset(Some((PresetList::QuickReplies, "confirm".into())), window, cx);
                let Some((_, Some((label, _)))) = app.ai_reply_page_fields() else { return };
                let focused = label.read(cx).is_focused(window);
                println!("settings-ai-reply-e2e: name focused {focused}");
                type_in(&label, "确认收到啦", cx);
            });
            let _ = this.update_in(cx, |app, _, cx| {
                let Some((_, Some((_, prompt)))) = app.ai_reply_page_fields() else { return };
                type_in(&prompt, "确认收到，下周一前回复细节", cx);
            });
            let _ = this.update_in(cx, |app, _, cx| report(app, "typed", cx));
            executor.timer(step(700)).await;
            let _ = this.update_in(cx, |app, _, cx| {
                report(app, "400 ms later", cx);
                let Some((_, Some((label, _)))) = app.ai_reply_page_fields() else { return };
                type_in(&label, "一二三四五六七八九十一二三四五六七八", cx);
            });
            executor.timer(step(700)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                report(app, "a name too long", cx);
                app.add_ai_reply_preset(PresetList::Tones, window, cx);
                report(app, "a tone added", cx);
                let Some((_, Some((label, _)))) = app.ai_reply_page_fields() else { return };
                type_in(&label, "轻松", cx);
            });
            let _ = this.update_in(cx, |app, _, cx| {
                let Some((_, Some((_, prompt)))) = app.ai_reply_page_fields() else { return };
                type_in(&prompt, "轻松一点", cx);
            });
            let _ = this.update_in(cx, |app, _, cx| {
                let id = app.ai_reply_shown().tones.last().map(|t| t.id.clone()).unwrap_or_default();
                app.choose_default_tone(&id, cx);
                report(app, "the new tone the default", cx);
                app.remove_ai_reply_preset(PresetList::QuickReplies, "decline", cx);
                report(app, "委婉拒绝 removed", cx);
            });
            executor.timer(step(300)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                let pressed = app.press_newest_toast_action(window, cx);
                println!("settings-ai-reply-e2e: pressed {pressed:?}");
                report(app, "撤销", cx);
                let Some((guidance, _)) = app.ai_reply_page_fields() else { return };
                type_in(&guidance, "落款写「Alex」", cx);
            });
            // Tab and Shift-Tab between the page's fields: from the open tone's name to its
            // prompt, the 长期要求 box, no further, and back.
            executor.timer(step(150)).await;
            let mut order = Vec::new();
            for (ix, key) in ["", "tab", "tab", "tab", "shift-tab"].into_iter().enumerate() {
                if ix == 0 {
                    let _ = this.update_in(cx, |app, window, cx| {
                        if let Some((_, Some((label, _)))) = app.ai_reply_page_fields() {
                            window.focus(&gpui::Focusable::focus_handle(label.read(cx), cx), cx);
                        }
                    });
                } else if let Ok(keystroke) = gpui::Keystroke::parse(key) {
                    // Through the window, as the system sends it (not inside an update of the
                    // app, whose handlers update it).
                    let _ = cx.update(|window, cx| window.dispatch_keystroke(keystroke, cx));
                }
                executor.timer(step(30)).await;
                let _ = this.update_in(cx, |app, window, cx| {
                    let Some((guidance, editing)) = app.ai_reply_page_fields() else { return };
                    let focused = |f: &Entity<Field>| f.read(cx).is_focused(window);
                    let name = match editing {
                        Some((label, _)) if focused(&label) => "name",
                        Some((_, prompt)) if focused(&prompt) => "prompt",
                        _ if focused(&guidance) => "guidance",
                        _ => "none",
                    };
                    order.push(name);
                });
                executor.timer(step(60)).await;
            }
            println!("settings-ai-reply-e2e: tab order {}", order.join(" "));
            let _ = this.update_in(cx, |app, window, cx| app.close_settings(window, cx));
            executor.timer(step(300)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                report(app, "closed before it was saved", cx);
                app.open_settings(Some("aiReply"), window, cx);
            });
            executor.timer(step(500)).await;
            let _ = this.update_in(cx, |app, _, cx| {
                report(app, "opened again", cx);
                app.restore_ai_reply_defaults(cx);
                report(app, "恢复默认", cx);
            });
            executor.timer(step(300)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                let pressed = app.press_newest_toast_action(window, cx);
                println!("settings-ai-reply-e2e: pressed {pressed:?}");
            });
            executor.timer(step(300)).await;
            let _ = this.update_in(cx, |app, _, cx| {
                report(app, "恢复默认 undone", cx);
                println!("settings-ai-reply-e2e: done");
                cx.quit();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------------ drawing

    /// The page's three cards and 恢复默认.
    pub(super) fn ai_reply_blocks(&self, measuring: bool, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let Some(page) = self.settings.ai.reply.as_ref() else { return Vec::new() };
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let heading = |title: &str, hint: Option<&str>| {
            div()
                .px(px(16.))
                .pt(px(12.))
                .pb(px(4.))
                .child(div().text_size(px(13.)).line_height(px(19.5)).font_weight(FontWeight::MEDIUM).text_color(t.ink).child(lang.t(title)))
                .children(hint.map(|hint| div().mt(px(2.)).text_size(px(12.)).line_height(px(18.)).text_color(t.ink_3).child(lang.t(hint))))
                .into_any_element()
        };
        // FIELD: `rounded-[8px] border bg-settings-bg px-2.5 text-[13px]`, the accent border
        // while focused; a `<textarea rows={3}>` with `py-2 leading-relaxed`.
        let frame = |field: &Entity<Field>, area: bool, cx: &mut Context<Self>| {
            let focused = field.read(cx).is_focused(window);
            div()
                .w_full()
                .rounded(px(8.))
                .border_1()
                .border_color(if focused { t.accent } else { t.border })
                .bg(p.bg)
                .px(px(10.))
                .when(area, |d| d.h(px(3. * 13. * 1.625 + 16. + 2.)).py(px(8.)))
                .when(!area, |d| d.h(px(32.)).flex().items_center())
                .when(!measuring, |d| d.child(field.clone()))
        };

        let list_rows = |list: PresetList, cx: &mut Context<Self>| -> Vec<Option<AnyElement>> {
            let mut rows = Vec::new();
            for (ix, item) in list.of(&page.prefs).iter().enumerate() {
                let open = page.editing.as_ref().filter(|e| e.id == item.id && e.list == list);
                let is_default = list == PresetList::Tones && page.prefs.default_tone == item.id;
                let key = list.key();
                let radio = (list == PresetList::Tones).then(|| {
                    let id = item.id.clone();
                    div()
                        .id(SharedString::from(format!("ai-reply-{key}-{ix}-default")))
                        .size(px(16.))
                        .flex_none()
                        .rounded_full()
                        .border_1()
                        .when(is_default, |d| {
                            // `shadow-[inset_0_0_0_3px_var(--waftmail-settings-card)]` over the blue.
                            d.border_color(SYSTEM_BLUE).bg(SYSTEM_BLUE).flex().items_center().justify_center().child(
                                div()
                                    .size(px(14.))
                                    .rounded_full()
                                    .bg(p.card)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(div().size(px(8.)).rounded_full().bg(SYSTEM_BLUE)),
                            )
                        })
                        .when(!is_default, |d| d.border_color(t.border_strong).hover(|s| s.border_color(t.ink_3)))
                        .on_click(cx.listener(move |app, _, _, cx| app.choose_default_tone(&id, cx)))
                });
                let name = if item.label.is_empty() { lang.t("未命名") } else { item.label.clone() };
                let toggle = {
                    let target = if open.is_some() { None } else { Some((list, item.id.clone())) };
                    div()
                        .id(SharedString::from(format!("ai-reply-{key}-{ix}")))
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .text_size(px(13.))
                                .line_height(px(19.5))
                                .text_color(t.ink)
                                .child(div().min_w_0().truncate().child(name))
                                .when(is_default, |d| {
                                    d.child(div().flex_none().ml(px(6.)).text_size(px(12.)).text_color(t.ink_3).child(lang.t("默认")))
                                }),
                        )
                        .when(open.is_none(), |d| {
                            let hint = if item.prompt.is_empty() { lang.t("点这里写下要 AI 怎么写") } else { item.prompt.clone() };
                            d.child(div().mt(px(2.)).truncate().text_size(px(12.)).line_height(px(18.)).text_color(t.ink_3).child(hint))
                        })
                        .on_click(cx.listener(move |app, _, window, cx| app.edit_ai_reply_preset(target.clone(), window, cx)))
                };
                let remove = {
                    let id = item.id.clone();
                    let (ink3, red) = (t.ink_3, t.red);
                    let group = SharedString::from(format!("ai-reply-{key}-{ix}-remove"));
                    div()
                        .id(group.clone())
                        .group(group.clone())
                        .size(px(28.))
                        .flex_none()
                        .rounded(px(7.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|s| s.bg(t.wash))
                        .child(icon("trash2", 14., ink3).group_hover(group, move |s| s.text_color(red)))
                        .on_click(cx.listener(move |app, _, _, cx| app.remove_ai_reply_preset(list, &id, cx)))
                };
                // The fields unfolding, open, or folding away (`AnimatePresence`).
                let closing = page.closing.as_ref().filter(|(e, since)| e.id == item.id && e.list == list && since.elapsed() < FOLD);
                let fold = match (open, closing) {
                    (Some(e), _) => Some((e, true, page.opened)),
                    (None, Some((e, since))) => Some((e, false, Some(*since))),
                    _ => None,
                };
                let fields = fold.map(|(e, opening, since)| {
                    let fields = div()
                        .pt(px(10.))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .when(list == PresetList::Tones, |d| d.pl(px(26.)))
                        .pb(px(TEXTAREA_LINE_DESCENT))
                        .child(frame(&e.label, false, cx))
                        .child(frame(&e.prompt, true, cx));
                    match since.filter(|s| !measuring && !crate::motion::reduced_motion() && s.elapsed() < FOLD) {
                        None => fields.into_any_element(),
                        Some(since) => {
                            // Each fold its own animation, so opening an item again starts afresh.
                            let key = super::ai::instant_key(since);
                            let shown = move |d: f32| {
                                let k = crate::motion::EASE_APPLE.at(d);
                                if opening { k } else { 1. - k }
                            };
                            // Timed from `since`, with the whole fold (and a frame to draw its
                            // end) as the duration on every render: a duration of the time left
                            // shrinks while the animation's clock runs and ends it early.
                            div()
                                .overflow_hidden()
                                .child(fields)
                                .with_animation(
                                    SharedString::from(format!("ai-reply-fold-{}-{}-{key}", list.key(), item.id)),
                                    gpui::Animation::new(FOLD + std::time::Duration::from_millis(8)),
                                    move |el, _| {
                                        let k = shown((since.elapsed().as_secs_f32() / FOLD.as_secs_f32()).min(1.));
                                        el.h(px(FIELDS_HEIGHT * k)).opacity(k)
                                    },
                                )
                                .into_any_element()
                        }
                    }
                });
                rows.push(Some(
                    div()
                        .px(px(16.))
                        .py(px(10.))
                        .child(div().flex().items_center().gap(px(10.)).children(radio).child(toggle).child(remove))
                        .children(fields)
                        .into_any_element(),
                ));
            }
            let add = div()
                .id(SharedString::from(format!("ai-reply-{}-add", list.key())))
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(16.))
                .py(px(10.))
                .text_size(px(13.))
                .line_height(px(19.5))
                .text_color(SYSTEM_BLUE)
                .hover(|s| s.bg(t.wash))
                .child(icon("plus", 14., SYSTEM_BLUE))
                .child(lang.t(if list == PresetList::Tones { "添加语气" } else { "添加快捷回复" }))
                .on_click(cx.listener(move |app, _, window, cx| app.add_ai_reply_preset(list, window, cx)));
            rows.push(Some(add.into_any_element()));
            rows
        };

        let mut replies = vec![Some(heading("快捷回复", Some("在「AI 回复」里点一下，就按这段要求起草")))];
        replies.extend(list_rows(PresetList::QuickReplies, cx));
        let mut tones = vec![Some(heading("语气", Some("起草时用的语气。圆点选中的是默认，上次用过的会自动成为默认")))];
        tones.extend(list_rows(PresetList::Tones, cx));
        let guidance = div()
            .child(heading("每次回复都遵守", None))
            .child(div().px(px(16.)).pb(px(14. + TEXTAREA_LINE_DESCENT)).pt(px(6.)).child(frame(&page.guidance, true, cx)))
            .into_any_element();
        let mut blocks = vec![card(t, p, replies), card(t, p, tones), card(t, p, vec![Some(guidance)])];
        if self.settings.values.ai_reply.is_some() {
            let (ink3, ink) = (t.ink_3, t.ink);
            blocks.push(
                div().flex().justify_end().child(
                    div()
                        .id("ai-reply-restore")
                        .text_size(px(13.))
                        .line_height(px(19.5))
                        .text_color(ink3)
                        .hover(|s| s.text_color(ink))
                        .child(lang.t("恢复默认"))
                        .on_click(cx.listener(|app, _, _, cx| app.restore_ai_reply_defaults(cx))),
                ),
            );
        }
        blocks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_length_counts_as_webkit_does() {
        assert_eq!(limited("abc", 3), None);
        assert_eq!(limited("abcd", 3).as_deref(), Some("abc"));
        assert_eq!(limited("礼貌确认收到", 4).as_deref(), Some("礼貌确认"));
        // An emoji is two units: it doesn't fit in the one left.
        assert_eq!(limited("ab😀", 3).as_deref(), Some("ab"));
    }

    #[test]
    fn new_ids_look_like_the_apps() {
        let id = new_preset_id();
        assert!(id.starts_with("custom-") && id.len() == 15 && id[7..].chars().all(|c| c.is_ascii_hexdigit()), "{id}");
    }
}
