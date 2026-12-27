//! The body's command menu: `/` typed at the start of a line or after a space opens a list
//! under the caret, ↑ ↓ move, Return or Tab runs the row, Escape puts the list away and leaves
//! the text. `、` and `／` open it too: a Chinese input method types them with the same key.
//!
//! The list is short: what is used most (AI 帮我写, 润色优化, an attachment, the signature),
//! and one row for each family of commands (改写, 翻译, 模板, 标题, 列表), which opens the
//! family's own list in the menu's place (Return, Tab, → or a click; ← or Escape comes back).
//! What is typed after the trigger searches every command, whichever list it is in, so
//! `/h2` and `/简洁` are still one step.
//!
//! The rows are fixed, so a keystroke only compares a few short strings; the menu's elements
//! exist only while it shows; saved templates are read from the database once for the whole
//! app (`ui.composeTemplates.v1`, a JSON list) and kept by every compose window together, until
//! iCloud sync brings others.

use std::cell::RefCell;

use gpui::{anchored, deferred, div, point, prelude::*, px, AnyElement, Context, FontWeight, KeyDownEvent, MouseButton, Pixels, Point, ScrollHandle, Window};
use serde::{Deserialize, Serialize};
use waftmail_rich_text::Format;

use super::super::reply::escape_text;
use super::super::toast::ToastKind;
use super::super::DraftStore;
use super::ComposeWindow;
use crate::i18n::Lang;
use crate::theme::{shadows, Theme};
use crate::widgets::icon;

/// What opens the menu: `/`, and what its key gives under a Chinese input method.
const TRIGGERS: [char; 3] = ['/', '／', '、'];
/// A command's name is short; anything longer after the trigger is ordinary text.
const QUERY_MAX: usize = 24;
const WIDTH: f32 = 292.;
const ROW: f32 = 32.;
const HEADING: f32 = 26.;
const FOOTER: f32 = 29.;
/// AI and 插入, the first two groups, show whole, and enough of the next to say there is more.
const LIST_MAX: f32 = 356.;
const TEMPLATES_KEY: &str = "composeTemplates.v1";
/// A template saved beyond this many takes the place of the oldest.
const TEMPLATES_MAX: usize = 30;
const TEMPLATE_BYTES_MAX: usize = 200_000;
const TEMPLATE_NAME_MAX: usize = 24;

/// A reply the user saved to use again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Template {
    pub id: String,
    pub name: String,
    pub html: String,
}

thread_local! {
    /// The saved templates, read once; every compose window is on this thread.
    static TEMPLATES: RefCell<Option<Vec<Template>>> = const { RefCell::new(None) };
}

fn read_templates(json: Option<String>) -> Vec<Template> {
    let mut list: Vec<Template> = json.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default();
    list.retain(|t| !t.id.is_empty() && !t.name.trim().is_empty() && !t.html.is_empty());
    list
}

/// `list` with `new` first, in the place of an earlier one of its name. A list that is longer than
/// one device fills it holds what several of them saved, and loses nothing.
fn with_template(mut list: Vec<Template>, new: Template) -> Vec<Template> {
    let shared = list.len() > TEMPLATES_MAX;
    list.retain(|t| t.name != new.name);
    list.insert(0, new);
    if !shared {
        list.truncate(TEMPLATES_MAX);
    }
    list
}

/// The names of the saved templates, for the end-to-end runs.
pub(crate) fn template_names(store: &DraftStore) -> Vec<String> {
    templates(store).into_iter().map(|template| template.name).collect()
}

/// Another device changed the saved templates: they are read again when next needed.
pub(crate) fn forget_templates() {
    TEMPLATES.with(|cell| *cell.borrow_mut() = None);
}

fn templates(store: &DraftStore) -> Vec<Template> {
    TEMPLATES.with(|cell| {
        cell.borrow_mut()
            .get_or_insert_with(|| match store {
                DraftStore::Core(core) => read_templates(core.ui_value(TEMPLATES_KEY).ok().flatten()),
                // The sample mailbox keeps them while it runs.
                DraftStore::Memory(_) => Vec::new(),
            })
            .clone()
    })
}

fn keep_templates(store: &DraftStore, list: Vec<Template>) {
    if let DraftStore::Core(core) = store {
        if let Ok(json) = serde_json::to_string(&list) {
            core.save_ui_value(TEMPLATES_KEY, &json);
        }
    }
    TEMPLATES.with(|cell| *cell.borrow_mut() = Some(list));
}

/// The templates the app comes with: a name and its paragraphs (`true`: a list item), each
/// in the interface language.
const BUILT_IN: [(&str, &[(bool, &str)]); 3] = [
    (
        "跟进提醒",
        &[
            (false, "你好，"),
            (false, "想跟进一下我之前的邮件，不知你是否方便看一下？如需我补充任何信息，请随时告诉我。"),
            (false, "谢谢！"),
        ],
    ),
    (
        "会议邀请",
        &[
            (false, "你好，"),
            (false, "想约个时间沟通一下［主题］，下面的时间你看是否方便："),
            (true, "［时间一］"),
            (true, "［时间二］"),
            (false, "如果都不合适，也请告诉我你方便的时间。"),
            (false, "谢谢！"),
        ],
    ),
    (
        "感谢回复",
        &[(false, "你好，"), (false, "已收到，非常感谢你的帮助！有进展我会及时同步。"), (false, "祝好")],
    ),
];

fn built_in_html(lang: Lang, lines: &[(bool, &str)]) -> String {
    let mut html = String::new();
    let mut in_list = false;
    for (item, text) in lines {
        if *item != in_list {
            html.push_str(if *item { "<ul>" } else { "</ul>" });
            in_list = *item;
        }
        let text = escape_text(&lang.t(text));
        html.push_str(&if *item { format!("<li><p>{text}</p></li>") } else { format!("<p>{text}</p>") });
    }
    if in_list {
        html.push_str("</ul>");
    }
    html
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    Ai,
    Insert,
    Format,
    Mail,
}

impl Group {
    fn title(self) -> &'static str {
        match self {
            Group::Ai => "AI",
            Group::Insert => "插入",
            Group::Format => "格式",
            Group::Mail => "邮件",
        }
    }
}

/// A family of commands behind one row of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sub {
    Rewrite,
    Translate,
    Templates,
    Heading,
    List,
}

impl Sub {
    fn title(self) -> &'static str {
        match self {
            Sub::Rewrite => "改写",
            Sub::Translate => "翻译",
            Sub::Templates => "模板",
            Sub::Heading => "标题",
            Sub::List => "列表",
        }
    }
}

/// What a row does.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Command {
    /// The family's list in the menu's place.
    Open(Sub),
    /// The AI drawer with its instruction field ready.
    AiWrite,
    /// One of `POLISH_ACTIONS`.
    AiPolish(&'static str),
    BuiltIn(usize),
    Saved(String),
    SaveTemplate,
    Block(Format),
    Divider,
    Attach,
    Date,
    Signature,
    Cc,
    Bcc,
}

/// What a row's tile shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Glyph {
    Icon(&'static str),
    Text(&'static str),
}

#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub group: Group,
    /// The family whose list it is in; none for the rows of the menu itself.
    pub sub: Option<Sub>,
    pub command: Command,
    /// In the interface language.
    pub label: String,
    /// To the right, quieter: what the row does, or the keys that do the same.
    pub hint: String,
    glyph: Glyph,
    /// Matched with the label: the Chinese name, English and pinyin.
    keywords: String,
}

/// (group, family, command, name, tile, hint in the catalog, hint as written, other words to
/// find it by). A family's rows follow the row that opens it.
type Fixed = (Group, Option<Sub>, Command, &'static str, Glyph, &'static str, &'static str, &'static str);

fn fixed_rows() -> Vec<Fixed> {
    use Command::*;
    use Glyph::{Icon, Text};
    let open = |group, sub: Sub, glyph, hint, keys| (group, None, Open(sub), sub.title(), glyph, hint, keys, "");
    let ai = |sub, action, name, glyph, words| (Group::Ai, sub, AiPolish(action), name, glyph, "", "", words);
    let block = |sub, format, name, glyph, keys, words| (Group::Format, sub, Block(format), name, glyph, "", keys, words);
    let (rewrite, translate, heading, list) = (Some(Sub::Rewrite), Some(Sub::Translate), Some(Sub::Heading), Some(Sub::List));
    vec![
        (Group::Ai, None, AiWrite, "AI 帮我写", Icon("sparkles"), "描述需求，生成正文", "", "ai write draft help xie bangwoxie"),
        ai(None, "polish", "润色优化", Icon("wand2"), "ai polish improve runse youhua"),
        open(Group::Ai, Sub::Rewrite, Icon("square-pen"), "语气、长短、结构", ""),
        ai(rewrite, "shorter", "更简洁", Icon("arrow-down-to-line"), "ai shorter concise jianjie duan 改写 rewrite gaixie"),
        ai(rewrite, "longer", "更详尽", Icon("rows3"), "ai longer detailed xiangjin chang 改写 rewrite gaixie"),
        ai(rewrite, "formal", "更专业", Icon("pen-line"), "ai formal professional zhuanye zhengshi 改写 rewrite gaixie"),
        ai(rewrite, "friendly", "更友好", Icon("sun"), "ai friendly warm youhao 改写 rewrite gaixie"),
        ai(rewrite, "organize", "整理结构", Icon("layout-list"), "ai organize structure zhengli jiegou 改写 rewrite gaixie"),
        ai(rewrite, "grammar", "纠错排版", Icon("check-check"), "ai grammar fix proofread jiucuo paiban 改写 rewrite gaixie"),
        open(Group::Ai, Sub::Translate, Icon("languages"), "英文、中文", ""),
        ai(translate, "translate_en", "译英文", Icon("languages-latin"), "ai translate english fanyi yingwen 翻译"),
        ai(translate, "translate_zh", "译中文", Icon("languages-han"), "ai translate chinese fanyi zhongwen 翻译"),
        // The templates themselves come after this row (`all_entries`).
        open(Group::Insert, Sub::Templates, Icon("layers"), "常用回复", ""),
        (Group::Insert, None, Attach, "添加附件", Icon("paperclip"), "", "", "attach file attachment fujian wenjian"),
        (Group::Insert, None, Signature, "签名", Icon("pencil"), "", "", "signature qianming"),
        (Group::Insert, None, Date, "今天的日期", Icon("calendar"), "", "", "date today riqi jintian"),
        open(Group::Format, Sub::Heading, Text("H"), "", "H1 – H3"),
        block(heading, Format::Heading(1), "标题 1", Text("H1"), "#", "heading h1 title biaoti"),
        block(heading, Format::Heading(2), "标题 2", Text("H2"), "##", "heading h2 title biaoti"),
        block(heading, Format::Heading(3), "标题 3", Text("H3"), "###", "heading h3 title biaoti"),
        block(heading, Format::Paragraph, "正文", Text("T"), "", "text paragraph zhengwen duanluo"),
        open(Group::Format, Sub::List, Icon("list"), "", ""),
        block(list, Format::BulletList, "无序列表", Icon("list"), "-", "bullet list ul wuxu liebiao"),
        block(list, Format::OrderedList, "有序列表", Icon("list-ordered"), "1.", "ordered numbered list ol youxu liebiao"),
        block(None, Format::Blockquote, "引用", Text("”"), ">", "quote blockquote yinyong"),
        block(None, Format::CodeBlock, "代码块", Icon("terminal"), "```", "code block daima"),
        (Group::Format, None, Divider, "分隔线", Text("—"), "", "---", "divider rule line hr fengexian"),
        (Group::Mail, None, Cc, "添加抄送", Icon("users"), "", "", "cc chaosong"),
        (Group::Mail, None, Bcc, "添加密送", Icon("eye-off"), "", "", "bcc misong"),
    ]
}

/// Today as the interface language writes a date in a letter.
fn today(lang: Lang) -> String {
    use chrono::Datelike;
    written_date(lang, chrono::Local::now().date_naive().year(), chrono::Local::now().month(), chrono::Local::now().day())
}

fn written_date(lang: Lang, year: i32, month: u32, day: u32) -> String {
    let at = (month.clamp(1, 12) - 1) as usize;
    match lang {
        Lang::ZhCn | Lang::ZhHant | Lang::Ja => format!("{year}年{month}月{day}日"),
        Lang::En => {
            const MONTHS: [&str; 12] =
                ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
            format!("{} {day}, {year}", MONTHS[at])
        }
        Lang::Fr => {
            const MONTHS: [&str; 12] =
                ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
            format!("{}{} {} {year}", day, if day == 1 { "er" } else { "" }, MONTHS[at])
        }
        Lang::Es => {
            const MONTHS: [&str; 12] =
                ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
            format!("{day} de {} de {year}", MONTHS[at])
        }
    }
}

/// Every row, in the menu's order, each family's rows after the row that opens it (the
/// templates: saved ones first, then the app's own, then saving one).
pub(crate) fn all_entries(lang: Lang, saved: &[Template]) -> Vec<Entry> {
    let mut entries = Vec::with_capacity(40 + saved.len());
    for (group, sub, command, name, glyph, hint, keys, words) in fixed_rows() {
        let hint = match &command {
            Command::Date => today(lang),
            _ if !hint.is_empty() => lang.t(hint),
            _ => keys.to_owned(),
        };
        let templates = command == Command::Open(Sub::Templates);
        entries.push(Entry { group, sub, command, label: lang.t(name), hint, glyph, keywords: format!("{name} {words}").to_lowercase() });
        if templates {
            let template = |command, label: String, words: &str| Entry {
                group,
                sub: Some(Sub::Templates),
                command,
                keywords: format!("{label} {words} 模板 template muban").to_lowercase(),
                label,
                hint: String::new(),
                glyph: Glyph::Icon("file-text"),
            };
            entries.extend(saved.iter().map(|t| template(Command::Saved(t.id.clone()), t.name.clone(), "")));
            entries.extend(BUILT_IN.iter().enumerate().map(|(i, (name, _))| template(Command::BuiltIn(i), lang.t(name), name)));
            entries.push(Entry { glyph: Glyph::Icon("save"), ..template(Command::SaveTemplate, lang.t("把正文存为模板"), "save cun 把正文存为模板") });
        }
    }
    entries
}

/// The commands `query` finds, whatever the case and whichever list they are in: those whose
/// name has it, or one of whose other words starts with it (inside a word, pinyin letters
/// match by chance: `ai` in `daima`). The rows that only open a list aren't commands.
pub(crate) fn matching(entries: &[Entry], query: &str) -> Vec<Entry> {
    let query = query.trim().to_lowercase();
    let found = |e: &&Entry| {
        !matches!(e.command, Command::Open(_))
            && (query.is_empty() || e.label.to_lowercase().contains(&query) || e.keywords.split_whitespace().any(|w| w.starts_with(&query)))
    };
    entries.iter().filter(found).cloned().collect()
}

/// What the menu lists: the menu's own rows or those of the family opened, and once
/// something is typed, every command it finds.
pub(crate) fn visible(entries: &[Entry], query: &str, sub: Option<Sub>) -> Vec<Entry> {
    if query.trim().is_empty() {
        entries.iter().filter(|e| e.sub == sub).cloned().collect()
    } else {
        matching(entries, query)
    }
}

/// Whether row `ix` starts a group: the list's first, or the first of another group or family.
fn heads(shown: &[Entry], ix: usize) -> bool {
    ix == 0 || (shown[ix].group, shown[ix].sub) != (shown[ix - 1].group, shown[ix - 1].sub)
}

/// The command being typed at the end of `line` (the caret's line up to the caret): where its
/// trigger is, in bytes, how long the trigger is, and what follows it. The trigger starts the
/// line or follows a space, so a date, a path's inside or a list of names opens nothing.
pub(crate) fn typed_command(line: &str) -> Option<(usize, usize, &str)> {
    let mut count = 0;
    for (at, c) in line.char_indices().rev() {
        if c.is_whitespace() {
            return None;
        }
        if TRIGGERS.contains(&c) {
            let starts = line[..at].chars().next_back().is_none_or(char::is_whitespace);
            return starts.then(|| (at, c.len_utf8(), &line[at + c.len_utf8()..]));
        }
        count += 1;
        if count > QUERY_MAX {
            return None;
        }
    }
    None
}

/// The name a template gets: the subject, or the body's first words.
pub(crate) fn template_name(subject: &str, body: &str) -> String {
    let source = Some(subject.trim()).filter(|s| !s.is_empty()).or_else(|| body.lines().map(str::trim).find(|l| !l.is_empty())).unwrap_or("");
    let mut name: String = source.chars().take(TEMPLATE_NAME_MAX).collect();
    if source.chars().count() > TEMPLATE_NAME_MAX {
        name.push('…');
    }
    name
}

/// The menu while it shows.
pub(super) struct Slash {
    /// Where the trigger is in the body's text (`RichTextEditor::input_text`, bytes), and its
    /// length.
    at: usize,
    trigger: usize,
    query: String,
    /// The family whose list shows in the menu's place, while nothing is typed.
    sub: Option<Sub>,
    /// Every row, and those listed now.
    all: Vec<Entry>,
    shown: Vec<Entry>,
    on: usize,
    scroll: ScrollHandle,
}

impl Slash {
    /// The place of row `ix` among the list's children (the groups' headings are children too).
    fn child_of(&self, ix: usize) -> usize {
        ix + (0..=ix).filter(|&i| heads(&self.shown, i)).count()
    }

    fn list_height(&self) -> f32 {
        let headings = (0..self.shown.len()).filter(|&i| heads(&self.shown, i)).count();
        (self.shown.len() as f32 * ROW + headings as f32 * HEADING + 8.).min(LIST_MAX)
    }
}

impl ComposeWindow {
    /// After the body changed or its caret moved: opens the menu when its trigger was just
    /// typed, keeps its list to what follows the trigger, and puts it away once the caret
    /// has left the command.
    pub(super) fn slash_update(&mut self, typed: Option<&str>, cx: &mut Context<Self>) {
        // Closed, only a trigger just typed can open it: other typing and every move of the
        // caret cost nothing here.
        let opens = typed.is_some_and(|t| t.chars().count() == 1 && t.starts_with(TRIGGERS));
        if self.slash.is_none() && !opens {
            return;
        }
        let line = self.editor.update(cx, |editor, _| if editor.is_composing() { None } else { Some(editor.line_before_caret()) });
        // An input method is composing: what it shows isn't the text yet.
        let Some(line) = line else { return };
        let found = line.as_ref().and_then(|(text, start)| typed_command(text).map(|(at, len, query)| (start + at, len, query.to_owned())));
        match (found, self.slash.as_mut()) {
            (Some((at, _, query)), Some(menu)) if menu.at == at => {
                if menu.query != query {
                    menu.sub = None;
                    menu.shown = visible(&menu.all, &query, None);
                    menu.query = query;
                    menu.on = 0;
                    menu.scroll.set_offset(point(px(0.), px(0.)));
                    if menu.shown.is_empty() {
                        self.slash = None;
                    }
                    cx.notify();
                }
            }
            (Some((at, trigger, query)), None) if query.is_empty() && opens => {
                let all = all_entries(self.lang(), &templates(&self.env.store));
                self.slash = Some(Slash { at, trigger, query, sub: None, shown: visible(&all, "", None), all, on: 0, scroll: ScrollHandle::new() });
                cx.notify();
            }
            (_, Some(_)) => {
                self.slash = None;
                cx.notify();
            }
            _ => {}
        }
    }

    pub(super) fn slash_close(&mut self, cx: &mut Context<Self>) {
        if self.slash.take().is_some() {
            cx.notify();
        }
    }

    /// The keys the menu takes before the body sees them.
    pub(super) fn slash_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.slash.as_mut() else { return };
        let m = event.keystroke.modifiers;
        if m.platform || m.control || m.alt || self.editor.read(cx).is_composing() {
            return;
        }
        let count = menu.shown.len();
        let opens = menu.shown.get(menu.on).is_some_and(|entry| matches!(entry.command, Command::Open(_)));
        let inside = menu.sub.is_some();
        match event.keystroke.key.as_str() {
            "down" | "up" if count > 0 => {
                menu.on = if event.keystroke.key == "down" { (menu.on + 1) % count } else { (menu.on + count - 1) % count };
                menu.scroll.scroll_to_item(menu.child_of(menu.on));
                cx.notify();
            }
            "enter" | "tab" if !m.shift => self.slash_run(self.slash.as_ref().map_or(0, |menu| menu.on), window, cx),
            "right" if opens && !m.shift => self.slash_run(self.slash.as_ref().map_or(0, |menu| menu.on), window, cx),
            "left" | "escape" if inside && !m.shift => self.slash_back(cx),
            "escape" => self.slash_close(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Runs row `ix`: what was typed for the command goes, then the row does its work.
    pub(super) fn slash_run(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        // A family's row: its list takes the menu's place, and what was typed stays.
        if let Some(menu) = self.slash.as_mut() {
            if let Some(Command::Open(sub)) = menu.shown.get(ix).map(|entry| entry.command.clone()) {
                menu.sub = Some(sub);
                menu.shown = visible(&menu.all, "", Some(sub));
                menu.on = 0;
                menu.scroll.set_offset(point(px(0.), px(0.)));
                return cx.notify();
            }
        }
        let Some(menu) = self.slash.take() else { return };
        cx.notify();
        let Some(entry) = menu.shown.get(ix) else { return };
        let lang = self.lang();
        let typed = menu.at..menu.at + menu.trigger + menu.query.len();
        // The date takes the command's place in one edit.
        let instead = if entry.command == Command::Date { today(lang) } else { String::new() };
        self.editor.update(cx, |editor, cx| {
            editor.focus(window, cx);
            editor.replace_input_range(typed, &instead, window, cx);
        });
        match entry.command.clone() {
            Command::Date | Command::Open(_) => {}
            Command::AiWrite => {
                self.ai_open = true;
                self.ai_focus_prompt();
            }
            Command::AiPolish(action) => {
                self.ai_open = true;
                self.run_ai_polish(action, String::new(), window, cx);
            }
            Command::Block(format) => _ = self.editor.update(cx, |editor, cx| editor.toggle(format, window, cx)),
            Command::Divider => _ = self.editor.update(cx, |editor, cx| editor.insert_html("<hr>", window, cx)),
            Command::BuiltIn(i) => {
                let html = BUILT_IN.get(i).map(|(_, lines)| built_in_html(lang, lines)).unwrap_or_default();
                self.editor.update(cx, |editor, cx| editor.insert_html(&html, window, cx));
            }
            Command::Saved(id) => {
                if let Some(template) = templates(&self.env.store).into_iter().find(|t| t.id == id) {
                    self.editor.update(cx, |editor, cx| editor.insert_html(&template.html, window, cx));
                }
            }
            Command::SaveTemplate => self.save_template(cx),
            Command::Attach => self.pick_files(window, cx),
            Command::Signature => {
                let signature = self.account(&self.account_id).map(|a| a.signature.trim().to_owned()).unwrap_or_default();
                if signature.is_empty() {
                    self.toast(ToastKind::Info, lang.t("这个账号还没有设置签名"), cx);
                } else {
                    let html = format!("<p>{}</p>", escape_text(&signature).replace('\n', "<br>"));
                    self.editor.update(cx, |editor, cx| editor.insert_html(&html, window, cx));
                }
            }
            Command::Cc | Command::Bcc => {
                let ix = if entry.command == Command::Cc { 1 } else { 2 };
                self.show_field(ix, window, cx);
                self.focus_field(ix, window, cx);
            }
        }
    }

    /// Back from a family's list to the menu, on the row that opened it.
    pub(super) fn slash_back(&mut self, cx: &mut Context<Self>) {
        let Some(menu) = self.slash.as_mut() else { return };
        let Some(sub) = menu.sub.take() else { return };
        menu.shown = visible(&menu.all, "", None);
        menu.on = menu.shown.iter().position(|entry| entry.command == Command::Open(sub)).unwrap_or(0);
        menu.scroll.scroll_to_item(menu.child_of(menu.on));
        cx.notify();
    }

    /// 把正文存为模板: the body as it is, named after the subject or its first words, first
    /// in the list.
    fn save_template(&mut self, cx: &mut Context<Self>) {
        let lang = self.lang();
        let (html, text) = {
            let editor = self.editor.read(cx);
            (editor.html(), editor.text())
        };
        if text.trim().is_empty() {
            return self.toast(ToastKind::Info, lang.t("正文还是空的，先写点内容再存为模板"), cx);
        }
        if html.len() > TEMPLATE_BYTES_MAX {
            return self.toast(ToastKind::Error, lang.t("正文太长，无法存为模板"), cx);
        }
        let name = template_name(self.subject.read(cx).text(), &text);
        let template = Template { id: uuid::Uuid::new_v4().to_string(), name: name.clone(), html };
        keep_templates(&self.env.store, with_template(templates(&self.env.store), template));
        self.toast(ToastKind::Success, lang.tf("已存为模板「{0}」，输入 / 可随时插入", &[&name]), cx);
    }

    /// The × of a saved template's row.
    fn remove_template(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut list = templates(&self.env.store);
        let Some(at) = list.iter().position(|t| t.id == id) else { return };
        let name = list.remove(at).name;
        keep_templates(&self.env.store, list);
        let lang = self.lang();
        if let Some(menu) = self.slash.as_mut() {
            let gone = Command::Saved(id.to_owned());
            menu.all.retain(|e| e.command != gone);
            menu.shown.retain(|e| e.command != gone);
            menu.on = menu.on.min(menu.shown.len().saturating_sub(1));
        }
        self.toast(ToastKind::Success, lang.tf("已删除模板「{0}」", &[&name]), cx);
    }

    /// The menu, under the line its command is on (over it where the window ends too soon).
    pub(super) fn render_slash(&mut self, t: &'static Theme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let at = self.slash.as_ref()?.at;
        let anchor = self.editor.update(cx, |editor, _| editor.input_byte_bounds(at, window))?;
        let menu = self.slash.as_ref()?;
        let lang = self.lang();
        let viewport = window.viewport_size();
        let (list_height, on) = (menu.list_height(), menu.on);
        let height = list_height + FOOTER + 2.;
        let width = WIDTH.min(f32::from(viewport.width) - 16.);
        let below = f32::from(anchor.bottom()) + 6.;
        let top = if below + height <= f32::from(viewport.height) - 8. { below } else { (f32::from(anchor.top()) - 6. - height).max(8.) };
        let left = (f32::from(anchor.left()) - 10.).clamp(8., (f32::from(viewport.width) - width - 8.).max(8.));
        let origin: Point<Pixels> = point(px(left.floor()), px(top.floor()));
        let (wash, strong, red) = (t.wash, t.wash_strong, t.red);

        let inside = menu.sub;
        let mut children: Vec<AnyElement> = Vec::with_capacity(menu.shown.len() + 5);
        for (i, entry) in menu.shown.iter().enumerate() {
            if heads(&menu.shown, i) {
                let heading = div().h(px(HEADING)).flex().items_center().text_size(px(11.5)).line_height(px(15.3333)).font_weight(FontWeight::MEDIUM);
                children.push(match inside {
                    // A family's list is headed by the way back to the menu.
                    Some(sub) => div()
                        .h(px(HEADING))
                        .flex()
                        .items_center()
                        .child(
                            heading
                                .id("slash-back")
                                .h(px(22.))
                                .pl(px(4.))
                                .pr(px(8.))
                                .gap(px(2.))
                                .rounded(px(6.))
                                .text_color(t.ink_2)
                                .hover(move |s| s.bg(wash))
                                .child(icon("chevron-left", 13., t.ink_3))
                                .child(lang.t(sub.title()))
                                .on_click(cx.listener(|view, _, _, cx| view.slash_back(cx))),
                        )
                        .into_any_element(),
                    None => heading
                        .px(px(8.))
                        .pt(px(4.))
                        .text_color(t.ink_3)
                        .child(lang.t(entry.sub.map_or(entry.group.title(), Sub::title)))
                        .into_any_element(),
                });
            }
            let ai = entry.group == Group::Ai;
            let (tile, ink) = if ai { (t.accent_soft, t.accent_text) } else { (wash, t.ink_2) };
            let glyph = match entry.glyph {
                Glyph::Icon(name) => icon(name, 14., ink).into_any_element(),
                Glyph::Text(text) => div()
                    .text_size(px(if text.chars().count() > 1 { 10. } else { 12. }))
                    .line_height(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink)
                    .child(text)
                    .into_any_element(),
            };
            let saved = match &entry.command {
                Command::Saved(id) => Some(id.clone()),
                _ => None,
            };
            let group = gpui::SharedString::from(format!("slash-row-{i}"));
            children.push(
                div()
                    .id(("slash-row", i))
                    .group(group.clone())
                    .h(px(ROW))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(8.))
                    .when(i == on, |d| d.bg(wash))
                    .child(div().flex_none().size(px(22.)).rounded(px(6.)).bg(tile).flex().items_center().justify_center().child(glyph))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .line_height(px(18.72))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ink)
                            .child(entry.label.clone()),
                    )
                    .when(!entry.hint.is_empty(), |d| {
                        d.child(div().flex_none().max_w(px(132.)).truncate().text_size(px(12.)).line_height(px(17.4545)).text_color(t.ink_3).child(entry.hint.clone()))
                    })
                    .when(matches!(entry.command, Command::Open(_)), |d| d.child(div().flex_none().ml(px(-4.)).child(icon("chevron-right", 14., t.ink_3))))
                    .when_some(saved, |d, id| {
                        d.child(
                            div()
                                .id(("slash-remove", i))
                                .flex_none()
                                .size(px(20.))
                                .rounded(px(5.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .opacity(0.)
                                .group_hover(group, |s| s.opacity(1.))
                                .hover(move |s| s.bg(strong).text_color(red))
                                .child(icon("x", 12., t.ink_3))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    cx.stop_propagation();
                                    view.remove_template(&id, cx);
                                })),
                        )
                    })
                    // The pointer takes the highlight when it moves, not when a list scrolls under it.
                    .on_mouse_move(cx.listener(move |view, _, _, cx| {
                        if let Some(menu) = view.slash.as_mut().filter(|menu| menu.on != i) {
                            menu.on = i;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |view, _, window, cx| view.slash_run(i, window, cx)))
                    .into_any_element(),
            );
        }
        let key = |text: &'static str| {
            div().px(px(4.)).rounded(px(4.)).bg(wash).text_size(px(11.)).line_height(px(16.5)).font_weight(FontWeight::MEDIUM).text_color(t.ink_2).child(text)
        };
        let footer = div()
            .h(px(FOOTER))
            .px(px(10.))
            .border_t_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(11.5))
            .line_height(px(16.4286))
            .text_color(t.ink_3)
            .child(key("↑↓"))
            .child(lang.t("选择"))
            .child(key("↵"))
            .child(lang.t("确认"))
            .map(|d| if inside.is_some() { d.child(key("←")).child(lang.t("返回")) } else { d.child(key("Esc")).child(lang.t("关闭")) });
        Some(
            deferred(
                anchored().position(origin).child(
                    div()
                        .id("slash-menu")
                        .occlude()
                        .w(px(width))
                        .flex()
                        .flex_col()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(t.border_strong)
                        .bg(t.surface_elevated)
                        .shadow(shadows(&t.modal_shadow))
                        .overflow_hidden()
                        // The body keeps the focus: the menu is typed into from there.
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                        })
                        .child(
                            div()
                                .id("slash-list")
                                .track_scroll(&menu.scroll)
                                .h(px(list_height))
                                .overflow_y_scroll()
                                .p(px(4.))
                                .children(children),
                        )
                        .child(footer),
                ),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }

    /// Opens `sub`'s list as its row does (the demos).
    pub(crate) fn slash_open(&mut self, sub: Sub, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.slash.as_ref().and_then(|menu| menu.shown.iter().position(|entry| entry.command == Command::Open(sub))) {
            self.slash_run(ix, window, cx);
        }
    }

    /// The family whose list the menu shows, for the end-to-end runs.
    pub(crate) fn slash_inside(&self) -> Option<Sub> {
        self.slash.as_ref().and_then(|menu| menu.sub)
    }

    /// What the menu shows, for the end-to-end runs: its rows' names, and the one it is on.
    pub(crate) fn slash_shown(&self) -> Option<(Vec<String>, usize)> {
        self.slash.as_ref().map(|menu| (menu.shown.iter().map(|e| e.label.clone()).collect(), menu.on))
    }
}

/// `--demo compose:slash-e2e` (tests/slash_e2e.rs): the menu through the window's own text
/// input and keys, a character and a key at a time as they arrive. Prints `[slash-e2e] …`
/// lines, then PASS or FAIL: …, and quits. Synthetic text only; nothing is sent. Reached from
/// `run_demo` alone, which packaged builds never call (the `e2e-drivers` feature).
impl ComposeWindow {
    pub(super) fn run_slash_e2e(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui::{AsyncWindowContext, Keystroke, WeakEntity};

        type Step<T> = Result<T, String>;
        fn gone<E>(_: E) -> String {
            "the compose window closed".to_owned()
        }
        fn typed(this: &WeakEntity<ComposeWindow>, cx: &mut AsyncWindowContext, text: &str) -> Step<()> {
            for c in text.chars() {
                this.update_in(cx, |view, window, cx| view.type_body(&c.to_string(), window, cx)).map_err(gone)?;
            }
            Ok(())
        }
        fn key(cx: &mut AsyncWindowContext, key: &'static str) -> Step<()> {
            let stroke = Keystroke::parse(key).map_err(|_| format!("{key} is no key"))?;
            cx.update(|window, cx| _ = window.dispatch_keystroke(stroke, cx)).map_err(gone)
        }
        /// The step's line: the menu's rows and the one it is on, then the body's text.
        fn state(this: &WeakEntity<ComposeWindow>, cx: &mut AsyncWindowContext, step: &str) -> Step<(Option<(Vec<String>, usize)>, String)> {
            let got = this.update(cx, |view, cx| (view.slash_shown(), view.editor.read(cx).text())).map_err(gone)?;
            let menu = match &got.0 {
                Some((rows, on)) if rows.len() > 6 => format!("{} rows from {:?} on {on}", rows.len(), rows[0]),
                Some((rows, on)) => format!("{rows:?} on {on}"),
                None => "closed".to_owned(),
            };
            println!("[slash-e2e] {step}: menu {menu} | body {:?}", got.1);
            Ok(got)
        }
        async fn run(this: &WeakEntity<ComposeWindow>, cx: &mut AsyncWindowContext) -> Step<()> {
            let expect = |ok: bool, what: &str| if ok { Ok(()) } else { Err(what.to_owned()) };
            let lang = this.update(cx, |view, _| view.lang()).map_err(gone)?;

            // `/` on the empty body opens the menu's own rows, AI first; ↓ and ↑ move and wrap.
            typed(this, cx, "/")?;
            let (menu, _) = state(this, cx, "opened")?;
            let (rows, on) = menu.ok_or("/ opened nothing")?;
            let all = rows.len();
            expect(on == 0 && rows[0] == lang.t("AI 帮我写"), "the menu starts on AI 帮我写")?;
            expect(all == 15 && !rows.contains(&lang.t("更简洁")) && !rows.contains(&lang.t("标题 2")), "a family is one row of the menu")?;
            key(cx, "down")?;
            key(cx, "up")?;
            key(cx, "up")?;
            let (menu, _) = state(this, cx, "moved")?;
            expect(menu.is_some_and(|(_, on)| on == all - 1), "↑ from the first row is the last")?;

            // A family's row opens its list in the menu's place (Return, →); ← and Escape
            // come back to that row, and the `/` typed stays.
            for _ in 0..3 {
                key(cx, "down")?;
            }
            let (menu, _) = state(this, cx, "on 改写")?;
            expect(menu.is_some_and(|(rows, on)| on == 2 && rows[2] == lang.t("改写")), "the third row is 改写")?;
            key(cx, "enter")?;
            let (menu, body) = state(this, cx, "改写 opened")?;
            let rewrite = ["更简洁", "更详尽", "更专业", "更友好", "整理结构", "纠错排版"].map(|name| lang.t(name));
            let inside = this.update(cx, |view, _| view.slash_inside()).map_err(gone)?;
            expect(menu.is_some_and(|(rows, on)| on == 0 && rows == rewrite) && inside == Some(Sub::Rewrite) && body.trim() == "/", "Return opened 改写's six rows")?;
            key(cx, "left")?;
            let (menu, _) = state(this, cx, "back")?;
            expect(menu.is_some_and(|(rows, on)| rows.len() == all && on == 2), "← is back on 改写")?;
            key(cx, "down")?;
            key(cx, "right")?;
            let (menu, _) = state(this, cx, "翻译 opened")?;
            expect(menu.is_some_and(|(rows, _)| rows == [lang.t("译英文"), lang.t("译中文")]), "→ opened 翻译's two rows")?;
            key(cx, "escape")?;
            let (menu, body) = state(this, cx, "escaped back")?;
            expect(menu.is_some_and(|(rows, on)| rows.len() == all && on == 3) && body.trim() == "/", "Escape is back on 翻译, the menu still open")?;

            // Typing narrows; Enter runs the row and takes the command's text away.
            typed(this, cx, "h2")?;
            let (menu, _) = state(this, cx, "narrowed")?;
            expect(menu.is_some_and(|(rows, _)| rows == [lang.t("标题 2")]), "h2 leaves 标题 2")?;
            key(cx, "enter")?;
            let (menu, body) = state(this, cx, "heading")?;
            let heading = this.update(cx, |view, cx| view.editor.read(cx).is_active(Format::Heading(2))).map_err(gone)?;
            expect(menu.is_none() && body.trim().is_empty() && heading, "Enter made the line a heading and left no /h2")?;
            typed(this, cx, "Plan")?;
            key(cx, "enter")?;

            // A template goes in where the command was.
            typed(this, cx, "/模板")?;
            let (menu, _) = state(this, cx, "templates")?;
            let (rows, _) = menu.ok_or("/模板 found nothing")?;
            expect(rows.first() == Some(&lang.t("跟进提醒")) && rows.last() == Some(&lang.t("把正文存为模板")), "the templates, then saving one")?;
            key(cx, "enter")?;
            let (menu, body) = state(this, cx, "template")?;
            expect(menu.is_none() && body.contains(&lang.t("谢谢！")) && !body.contains('/'), "the template replaced the command")?;

            // The date takes the command's place; a space before it is enough to start one.
            typed(this, cx, " /riqi")?;
            key(cx, "enter")?;
            let (_, body) = state(this, cx, "date")?;
            expect(body.contains(&today(lang)) && !body.contains("riqi"), "today's date went in")?;

            // Inside a word nothing opens; Esc closes and leaves what was typed.
            typed(this, cx, "a/")?;
            let (menu, _) = state(this, cx, "inside a word")?;
            expect(menu.is_none(), "a/ opens nothing")?;
            typed(this, cx, " /")?;
            key(cx, "escape")?;
            let (menu, body) = state(this, cx, "escaped")?;
            expect(menu.is_none() && body.trim_end().ends_with("a/ /"), "Esc closed the menu and kept the text")?;

            // Saved, the body is a template of its own, first in 模板's list, and can go.
            typed(this, cx, " /cun")?;
            key(cx, "enter")?;
            let kept = this.update(cx, |view, _| templates(&view.env.store)).map_err(gone)?;
            expect(kept.len() == 1 && kept[0].html.contains("<h2>"), "the body was kept with its heading")?;
            println!("[slash-e2e] kept: {:?}", kept[0].name);
            typed(this, cx, " /")?;
            let (menu, _) = state(this, cx, "saved")?;
            let at = menu.and_then(|(rows, _)| rows.iter().position(|row| *row == lang.t("模板"))).ok_or("no 模板 row")?;
            for _ in 0..at {
                key(cx, "down")?;
            }
            key(cx, "tab")?;
            let (menu, _) = state(this, cx, "模板 opened")?;
            expect(menu.is_some_and(|(rows, _)| rows.len() == 5 && rows[0] == kept[0].name), "the saved template is first of five")?;
            this.update(cx, |view, cx| view.remove_template(&kept[0].id, cx)).map_err(gone)?;
            let (menu, _) = state(this, cx, "removed")?;
            expect(menu.is_some_and(|(rows, _)| rows.len() == 4 && rows[0] == lang.t("跟进提醒")), "removed, its row goes")?;
            Ok(())
        }

        cx.spawn_in(window, async move |this, cx| {
            match run(&this, cx).await {
                Ok(()) => println!("[slash-e2e] PASS"),
                Err(why) => println!("[slash-e2e] FAIL: {why}"),
            }
            let _ = cx.update(|_, cx| cx.quit());
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_starts_a_line_or_follows_a_space() {
        assert_eq!(typed_command("/"), Some((0, 1, "")));
        assert_eq!(typed_command("/h1"), Some((0, 1, "h1")));
        assert_eq!(typed_command("Dear Ann, /润色"), Some((10, 1, "润色")));
        // What a Chinese input method types with the same key.
        assert_eq!(typed_command("、模板"), Some((0, 3, "模板")));
        assert_eq!(typed_command("好的 ／ai"), Some((7, 3, "ai")));
        // Inside other text it is punctuation: a date, a path, an address, a list of names.
        for line in ["12/19", "https://example.test/a", "and/or", "苹果、香蕉", "/usr/bin", "see /a b", "", "plain"] {
            assert_eq!(typed_command(line), None, "{line}");
        }
        // Longer than any command's name.
        assert_eq!(typed_command(&format!("/{}", "a".repeat(QUERY_MAX))), Some((0, 1, "a".repeat(QUERY_MAX).as_str())));
        assert_eq!(typed_command(&format!("/{}", "a".repeat(QUERY_MAX + 1))), None);
    }

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.label.as_str()).collect()
    }

    #[test]
    fn the_menu_is_short_and_each_family_has_its_own_list() {
        let saved = vec![Template { id: "t1".into(), name: "周报".into(), html: "<p>本周</p>".into() }];
        let all = all_entries(Lang::ZhCn, &saved);
        // The menu itself: four groups, a family one row of it.
        let menu = visible(&all, "", None);
        assert_eq!(
            names(&menu),
            [
                "AI 帮我写", "润色优化", "改写", "翻译", "模板", "添加附件", "签名", "今天的日期", "标题", "列表", "引用", "代码块", "分隔线",
                "添加抄送", "添加密送",
            ]
        );
        let groups: Vec<Group> = (0..menu.len()).filter(|&i| heads(&menu, i)).map(|i| menu[i].group).collect();
        assert_eq!(groups, [Group::Ai, Group::Insert, Group::Format, Group::Mail]);
        let opens: Vec<&str> = menu.iter().filter(|e| matches!(e.command, Command::Open(_))).map(|e| e.label.as_str()).collect();
        assert_eq!(opens, ["改写", "翻译", "模板", "标题", "列表"]);

        // A family's list, under one heading. Saved templates come before the app's own,
        // and saving one closes the list.
        assert_eq!(names(&visible(&all, "", Some(Sub::Rewrite))), ["更简洁", "更详尽", "更专业", "更友好", "整理结构", "纠错排版"]);
        assert_eq!(names(&visible(&all, "", Some(Sub::Translate))), ["译英文", "译中文"]);
        assert_eq!(names(&visible(&all, "", Some(Sub::Heading))), ["标题 1", "标题 2", "标题 3", "正文"]);
        assert_eq!(names(&visible(&all, "", Some(Sub::List))), ["无序列表", "有序列表"]);
        let templates = visible(&all, "", Some(Sub::Templates));
        assert_eq!(names(&templates), ["周报", "跟进提醒", "会议邀请", "感谢回复", "把正文存为模板"]);
        assert_eq!((0..templates.len()).filter(|&i| heads(&templates, i)).count(), 1);
        // Every command is in the menu or in one family's list.
        let listed = menu.len() - opens.len() + [Sub::Rewrite, Sub::Translate, Sub::Templates, Sub::Heading, Sub::List].map(|sub| visible(&all, "", Some(sub)).len()).iter().sum::<usize>();
        assert_eq!(listed, matching(&all, "").len());
    }

    #[test]
    fn typing_finds_a_command_in_any_list_by_name_english_or_pinyin() {
        let saved = vec![Template { id: "t1".into(), name: "周报".into(), html: "<p>本周</p>".into() }];
        let all = all_entries(Lang::ZhCn, &saved);
        let found = |query: &str| visible(&all, query, None);
        // The AI commands, under the menu's heading and then each family's.
        let ai = found("ai");
        assert_eq!(names(&ai).len(), 10);
        assert_eq!((0..ai.len()).filter(|&i| heads(&ai, i)).map(|i| ai[i].sub).collect::<Vec<_>>(), [None, Some(Sub::Rewrite), Some(Sub::Translate)]);
        assert_eq!(names(&found("润色")), ["润色优化"]);
        assert_eq!(names(&found("RunSe")), ["润色优化"]);
        assert_eq!(names(&found("简洁")), ["更简洁"]);
        assert_eq!(names(&found("h2")), ["标题 2"]);
        assert_eq!(names(&found("cc")), ["添加抄送"]);
        // A family's name finds its commands, never the row that opens it.
        assert_eq!(names(&found("改写")).len(), 6);
        assert_eq!(names(&found("翻译")), ["译英文", "译中文"]);
        assert_eq!(names(&found("模板")), ["周报", "跟进提醒", "会议邀请", "感谢回复", "把正文存为模板"]);
        assert_eq!(names(&found("列表")), ["无序列表", "有序列表"]);
        assert_eq!(names(&found("标题")), ["标题 1", "标题 2", "标题 3"]);
        assert!(found("usr").is_empty());

        // In another language the rows are found by its words and still by the Chinese ones.
        let english = all_entries(Lang::En, &[]);
        assert!(english.iter().all(|e| e.label != "润色优化"));
        assert_eq!(matching(&english, "polish").len(), 1);
        assert_eq!(matching(&english, "润色").len(), 1);
    }

    #[test]
    fn templates_are_named_kept_and_read_back() {
        assert_eq!(template_name("  Weekly report ", "Hi"), "Weekly report");
        assert_eq!(template_name("", "\n  你好，\n正文"), "你好，");
        assert_eq!(template_name("", &"字".repeat(40)), format!("{}…", "字".repeat(TEMPLATE_NAME_MAX)));

        let list = vec![Template { id: "a".into(), name: "A".into(), html: "<p>a</p>".into() }];
        let json = serde_json::to_string(&list).unwrap();
        assert_eq!(read_templates(Some(json)), list);
        // What can't be read, or names nothing, is left out.
        assert!(read_templates(Some("not json".into())).is_empty());
        assert!(read_templates(Some(r#"[{"id":"","name":"x","html":"<p>x</p>"},{"id":"b","name":" ","html":"<p>x</p>"}]"#.into())).is_empty());
        assert!(read_templates(None).is_empty());

        assert_eq!(
            built_in_html(Lang::ZhCn, BUILT_IN[1].1),
            "<p>你好，</p><p>想约个时间沟通一下［主题］，下面的时间你看是否方便：</p><ul><li><p>［时间一］</p></li><li><p>［时间二］</p></li></ul>\
             <p>如果都不合适，也请告诉我你方便的时间。</p><p>谢谢！</p>"
        );
    }

    #[test]
    fn saving_a_template_makes_room_among_ones_own_only() {
        let template = |name: &str| Template { id: format!("id of {name}"), name: name.into(), html: "<p>x</p>".into() };
        let list = |count: usize| (0..count).map(|n| template(&n.to_string())).collect::<Vec<_>>();
        let names = |list: Vec<Template>| list.into_iter().map(|t| t.name).collect::<Vec<_>>();

        assert_eq!(names(with_template(list(3), template("new"))), ["new", "0", "1", "2"]);
        // Saved again under the same name, it takes the earlier one's place.
        assert_eq!(names(with_template(list(3), template("1"))), ["1", "0", "2"]);
        let full = names(with_template(list(TEMPLATES_MAX), template("new")));
        assert_eq!((full.len(), full.first().unwrap().as_str(), full.last().unwrap().as_str()), (TEMPLATES_MAX, "new", "28"));

        // Several devices filled this one: all of it is read, and saving one more drops nothing.
        let shared = list(TEMPLATES_MAX + 5);
        assert_eq!(read_templates(Some(serde_json::to_string(&shared).unwrap())), shared);
        assert_eq!(with_template(shared.clone(), template("new")).len(), TEMPLATES_MAX + 6);
        assert_eq!(with_template(shared, template("3")).len(), TEMPLATES_MAX + 5);
    }

    #[test]
    fn templates_from_another_device_are_read_again() {
        let dir = std::env::temp_dir().join(format!("waft-templates-{}", uuid::Uuid::new_v4()));
        let core = waftmail_core::Core::open(&dir).unwrap();
        let store = DraftStore::Core(core.clone());
        forget_templates();
        assert!(template_names(&store).is_empty());
        // As sync stores them, under the compose window.
        core.set_ui_value(TEMPLATES_KEY, r#"[{"id":"t1","name":"Thanks","html":"<p>Thank you!</p>"}]"#).unwrap();
        assert!(template_names(&store).is_empty(), "kept while nobody says they changed");
        forget_templates();
        assert_eq!(template_names(&store), ["Thanks"]);
        forget_templates();
        drop((store, core));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_date_is_written_as_the_language_writes_it() {
        assert_eq!(written_date(Lang::ZhCn, 2026, 12, 19), "2026年12月19日");
        assert_eq!(written_date(Lang::En, 2026, 12, 19), "December 19, 2026");
        assert_eq!(written_date(Lang::Fr, 2026, 3, 1), "1er mars 2026");
        assert_eq!(written_date(Lang::Es, 2026, 1, 5), "5 de enero de 2026");
    }

    #[test]
    fn every_row_and_template_has_its_words_in_each_language() {
        let catalogs = [
            ("en", include_str!("../../../../../../src/i18n/messages/en.json")),
            ("zh-Hant", include_str!("../../../../../../src/i18n/messages/zh-Hant.json")),
            ("ja", include_str!("../../../../../../src/i18n/messages/ja.json")),
            ("fr", include_str!("../../../../../../src/i18n/messages/fr.json")),
            ("es", include_str!("../../../../../../src/i18n/messages/es.json")),
        ];
        let mut texts: Vec<&str> = vec![
            "格式", "插入", "邮件", "选择", "确认", "关闭", "返回", "把正文存为模板",
            "这个账号还没有设置签名", "正文还是空的，先写点内容再存为模板", "正文太长，无法存为模板",
            "已存为模板「{0}」，输入 / 可随时插入", "已删除模板「{0}」", "输入正文，或输入 / 唤出命令…（支持 {0} 发送）",
        ];
        let rows = fixed_rows();
        texts.extend(rows.iter().flat_map(|row| [row.3, row.5]).filter(|text| !text.is_empty()));
        for (name, lines) in BUILT_IN {
            texts.push(name);
            texts.extend(lines.iter().map(|(_, text)| *text));
        }
        for (tag, json) in catalogs {
            let catalog: std::collections::HashMap<String, String> = serde_json::from_str(json).unwrap();
            for text in &texts {
                assert!(catalog.get(*text).is_some_and(|t| !t.trim().is_empty()), "{text} in {tag}");
            }
        }
    }
}
