//! The menu a secondary click opens on a text field, as the desktop app shows it.
//!
//! The desktop leaves editable targets to WebKit (desktopContextMenu.ts lets the `contextmenu`
//! event through for text, search, url, email, tel, password and number inputs, textareas and
//! contentEditable; src-tauri/src/context_menu.rs hands such clicks back to the web view), and
//! wry doesn't touch WebKit's menu. So on the Mac a field's menu is WKWebView's own editing
//! menu, in English (the app bundle has no localizations). [`entries`] builds it item for item
//! as WebKit 2 on macOS builds it (read from a WKWebView with `willOpenMenu:withEvent:`):
//!
//! - With a selection that isn't only white space (and not in a password field): Look Up “…”,
//!   Translate “…” (the selection trimmed, cut to 24 characters and …), a line, Search with
//!   <the system's search engine>, a line.
//! - Cut and Copy, enabled with a selection outside a password field; Paste, always enabled.
//! - Outside a password field: Spelling and Grammar ▸, Substitutions ▸, Transformations ▸ (when
//!   the selection holds something other than spaces, punctuation and control characters),
//!   Font ▸ (Bold, Italic and Underline only enabled in rich text), Speech ▸, Paragraph
//!   Direction ▸ and, once the field holds text, Selection Direction ▸ (enabled in rich text).
//! - Share… with a selection that isn't only white space (a password field's too).
//!
//! The secondary click first selects what WebKit selects (`selectClosestContextualWord…`): in
//! a text field the word (or run of spaces, or punctuation mark) under the pointer, the last
//! one past the end, the whole of a password; in rich text the word under the pointer, or
//! just the caret past the end. A click inside the selection keeps it.
//!
//! - On a misspelt word, in a field WebKit checks: the spelling checker's guesses (or No
//!   Guesses Found), a line, Ignore Spelling, Learn Spelling and a line, before the rest.
//!
//! On the Mac the menu is AppKit's NSMenu (text_menu.m); Look Up, Translate, Search, Share and
//! Speech go to the same system services WebKit uses. The checks under Spelling and Grammar and
//! Substitutions are kept in the app's defaults under WebKit's keys and do what WebKit does
//! with them (spelling.rs).
//!
//! On Windows and Linux the desktop's fields get WebView2's and WebKitGTK's own menus
//! (desktopContextMenu.ts and context_menu.rs leave editable targets to them), so there the
//! menu is [`webview2_entries`] in a Win32 popup menu (text_menu/win32.rs) and [`gtk_entries`]
//! in a GTK menu (text_menu/gtk_menu.rs), and a secondary press only moves the caret
//! ([`press_selection`]).
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::ops::Range;

#[cfg(target_os = "windows")]
mod win32;
#[cfg(target_os = "linux")]
mod gtk_menu;
#[cfg(target_os = "macos")]
mod services;

use unicode_segmentation::UnicodeSegmentation;

/// What kind of field was clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// `<input>` (text, search, url, email, tel, number) or `<textarea>`.
    Text,
    /// `<input type=password>`.
    Password,
    /// contentEditable (the compose body, the signature).
    Rich,
    /// Selected text outside any field (the AI polish preview): WebKit's menu for a
    /// selection in the page.
    ReadOnly,
}

/// The field as the menu opens: its text, the selection (byte offsets), its kind.
pub struct Target<'a> {
    pub text: &'a str,
    pub selected: Range<usize>,
    pub kind: FieldKind,
}

/// What an item does. The numbers are the NSMenuItem tags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Command {
    LookUp = 1,
    Translate,
    SearchWeb,
    Cut,
    Copy,
    Paste,
    ShowSpelling,
    CheckDocument,
    CheckWhileTyping,
    GrammarWithSpelling,
    CorrectAutomatically,
    ShowSubstitutions,
    SmartCopyPaste,
    SmartQuotes,
    SmartDashes,
    SmartLinks,
    TextReplacement,
    UpperCase,
    LowerCase,
    Capitalize,
    ShowFonts,
    Bold,
    Italic,
    Underline,
    Outline,
    Styles,
    ShowColors,
    StartSpeaking,
    StopSpeaking,
    ParagraphDefault,
    ParagraphLeftToRight,
    ParagraphRightToLeft,
    SelectionDefault,
    SelectionLeftToRight,
    SelectionRightToLeft,
    Share,
    IgnoreSpelling,
    LearnSpelling,
    NoGuesses,
    // WebView2's and WebKitGTK's own items (`webview2_entries`, `gtk_entries`).
    Undo,
    Redo,
    Delete,
    PasteAsPlainText,
    SelectAll,
    Emoji,
    InsertLrm,
    InsertRlm,
    InsertLre,
    InsertRle,
    InsertLro,
    InsertRlo,
    InsertPdf,
    InsertZws,
    InsertZwj,
    InsertZwnj,
    /// WebKit's Copy Link with Highlight, disabled where the app shows it.
    CopyLinkWithHighlight,
}

impl Command {
    const ALL: [Command; 56] = [
        Command::LookUp,
        Command::Translate,
        Command::SearchWeb,
        Command::Cut,
        Command::Copy,
        Command::Paste,
        Command::ShowSpelling,
        Command::CheckDocument,
        Command::CheckWhileTyping,
        Command::GrammarWithSpelling,
        Command::CorrectAutomatically,
        Command::ShowSubstitutions,
        Command::SmartCopyPaste,
        Command::SmartQuotes,
        Command::SmartDashes,
        Command::SmartLinks,
        Command::TextReplacement,
        Command::UpperCase,
        Command::LowerCase,
        Command::Capitalize,
        Command::ShowFonts,
        Command::Bold,
        Command::Italic,
        Command::Underline,
        Command::Outline,
        Command::Styles,
        Command::ShowColors,
        Command::StartSpeaking,
        Command::StopSpeaking,
        Command::ParagraphDefault,
        Command::ParagraphLeftToRight,
        Command::ParagraphRightToLeft,
        Command::SelectionDefault,
        Command::SelectionLeftToRight,
        Command::SelectionRightToLeft,
        Command::Share,
        Command::IgnoreSpelling,
        Command::LearnSpelling,
        Command::NoGuesses,
        Command::Undo,
        Command::Redo,
        Command::Delete,
        Command::PasteAsPlainText,
        Command::SelectAll,
        Command::Emoji,
        Command::InsertLrm,
        Command::InsertRlm,
        Command::InsertLre,
        Command::InsertRle,
        Command::InsertLro,
        Command::InsertRlo,
        Command::InsertPdf,
        Command::InsertZws,
        Command::InsertZwj,
        Command::InsertZwnj,
        Command::CopyLinkWithHighlight,
    ];

    pub fn from_tag(tag: i32) -> Option<Command> {
        Command::ALL.into_iter().find(|c| *c as i32 == tag)
    }

    /// The character an Insert Unicode Control Character item types (WebKitGTK's
    /// `insertUnicodeCharacter`).
    pub fn control_char(self) -> Option<char> {
        Some(match self {
            Command::InsertLrm => '\u{200E}',
            Command::InsertRlm => '\u{200F}',
            Command::InsertLre => '\u{202A}',
            Command::InsertRle => '\u{202B}',
            Command::InsertLro => '\u{202D}',
            Command::InsertRlo => '\u{202E}',
            Command::InsertPdf => '\u{202C}',
            Command::InsertZws => '\u{200B}',
            Command::InsertZwj => '\u{200D}',
            Command::InsertZwnj => '\u{200C}',
            _ => return None,
        })
    }
}

/// The first guess's tag; the others follow it.
pub const GUESS_TAG: i32 = 100;

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Item { title: String, command: Command, enabled: bool, on: bool },
    /// A guess for a misspelt word, the `index`th.
    Guess { title: String, index: usize },
    Separator,
    Menu { title: String, entries: Vec<Entry> },
}

/// The checks WebKit keeps for the window (TextChecker): spelling and substitutions while
/// typing. Smart quotes, dashes, text replacement and automatic correction start as the
/// system's Keyboard settings have them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Checks {
    pub while_typing: bool,
    pub grammar: bool,
    pub autocorrect: bool,
    pub smart_copy_paste: bool,
    pub quotes: bool,
    pub dashes: bool,
    pub links: bool,
    pub replacement: bool,
}

impl Default for Checks {
    fn default() -> Self {
        Checks {
            while_typing: false,
            grammar: true,
            autocorrect: true,
            smart_copy_paste: true,
            quotes: true,
            dashes: true,
            links: false,
            replacement: true,
        }
    }
}

impl Checks {
    /// Flips the check `command` stands for; false for other commands.
    pub fn flip(&mut self, command: Command) -> bool {
        let check = match command {
            Command::CheckWhileTyping => &mut self.while_typing,
            Command::GrammarWithSpelling => &mut self.grammar,
            Command::CorrectAutomatically => &mut self.autocorrect,
            Command::SmartCopyPaste => &mut self.smart_copy_paste,
            Command::SmartQuotes => &mut self.quotes,
            Command::SmartDashes => &mut self.dashes,
            Command::SmartLinks => &mut self.links,
            Command::TextReplacement => &mut self.replacement,
            _ => return false,
        };
        *check = !*check;
        true
    }
}

/// What else the menu shows: the search engine's name, whether speech is under way, the
/// checks, and the rich text's marks at the selection (bold, italic, underline).
pub struct Situation<'a> {
    pub search_engine: &'a str,
    pub speaking: bool,
    pub checks: Checks,
    pub marks: [bool; 3],
    /// The guesses when the selection is a misspelt word in a field WebKit checks.
    pub guesses: Option<Vec<String>>,
}

/// `truncatedStringForMenuItem`: trimmed, and cut to 24 characters with an ellipsis.
pub fn menu_title_text(selection: &str) -> String {
    let trimmed = selection.trim();
    let clusters: Vec<&str> = trimmed.graphemes(true).collect();
    if clusters.len() <= 24 {
        trimmed.to_owned()
    } else {
        format!("{}…", clusters[..24].concat())
    }
}

/// `selectionContainsPossibleWord`: a character that isn't a separator, punctuation or a
/// control character.
fn possible_word(text: &str) -> bool {
    text.chars().any(|c| !(c.is_whitespace() || c.is_control() || is_punctuation(c)))
}

fn is_punctuation(c: char) -> bool {
    // Unicode's P categories: ASCII punctuation (less the symbols $+<=>^`|~, which are S),
    // and the general and CJK punctuation blocks and full-width forms.
    (c.is_ascii_punctuation() && !"$+<=>^`|~".contains(c))
        || matches!(c as u32, 0x00A1 | 0x00A7 | 0x00AB | 0x00B6 | 0x00B7 | 0x00BB | 0x00BF)
        || matches!(c as u32, 0x2010..=0x2027 | 0x2030..=0x205E | 0x3001..=0x3003 | 0x3008..=0x3011 | 0x3014..=0x301F)
        || matches!(c as u32, 0xFF01..=0xFF0F | 0xFF1A | 0xFF1B | 0xFF1F | 0xFF20 | 0xFF3B..=0xFF3D | 0xFF3F | 0xFF5B | 0xFF5D)
        || matches!(c as u32, 0xFF0C | 0xFF0E)
}

fn item(title: impl Into<String>, command: Command, enabled: bool, on: bool) -> Entry {
    Entry::Item { title: title.into(), command, enabled, on }
}

fn menu(title: &str, entries: Vec<Entry>) -> Entry {
    Entry::Menu { title: title.into(), entries }
}

/// The menu for `target`, item for item as WebKit shows it.
pub fn entries(target: &Target, situation: &Situation) -> Vec<Entry> {
    if target.kind == FieldKind::ReadOnly {
        return read_only_entries(target, situation);
    }
    let selection = target.text.get(target.selected.clone()).unwrap_or("");
    let password = target.kind == FieldKind::Password;
    let rich = target.kind == FieldKind::Rich;
    let has_text = !selection.trim().is_empty();
    let mut out = Vec::new();
    if let Some(guesses) = situation.guesses.as_ref().filter(|_| !password) {
        if guesses.is_empty() {
            out.push(item("No Guesses Found", Command::NoGuesses, false, false));
        }
        for (index, guess) in guesses.iter().enumerate() {
            out.push(Entry::Guess { title: guess.clone(), index });
        }
        out.push(Entry::Separator);
        out.push(item("Ignore Spelling", Command::IgnoreSpelling, true, false));
        out.push(item("Learn Spelling", Command::LearnSpelling, true, false));
        out.push(Entry::Separator);
    }
    if has_text && !password {
        let shown = menu_title_text(selection);
        out.push(item(format!("Look Up “{shown}”"), Command::LookUp, true, false));
        out.push(item(format!("Translate “{shown}”"), Command::Translate, true, false));
        out.push(Entry::Separator);
        out.push(item(format!("Search with {}", situation.search_engine), Command::SearchWeb, true, false));
        out.push(Entry::Separator);
    }
    let can_copy = !selection.is_empty() && !password;
    out.push(item("Cut", Command::Cut, can_copy, false));
    out.push(item("Copy", Command::Copy, can_copy, false));
    out.push(item("Paste", Command::Paste, true, false));
    out.push(Entry::Separator);
    if !password {
        let c = situation.checks;
        out.push(menu(
            "Spelling and Grammar",
            vec![
                item("Show Spelling and Grammar", Command::ShowSpelling, true, false),
                item("Check Document Now", Command::CheckDocument, true, false),
                Entry::Separator,
                item("Check Spelling While Typing", Command::CheckWhileTyping, true, c.while_typing),
                item("Check Grammar With Spelling", Command::GrammarWithSpelling, true, c.grammar),
                item("Correct Spelling Automatically", Command::CorrectAutomatically, true, c.autocorrect),
            ],
        ));
        out.push(menu(
            "Substitutions",
            vec![
                item("Show Substitutions", Command::ShowSubstitutions, true, false),
                Entry::Separator,
                item("Smart Copy/Paste", Command::SmartCopyPaste, true, c.smart_copy_paste),
                item("Smart Quotes", Command::SmartQuotes, true, c.quotes),
                item("Smart Dashes", Command::SmartDashes, true, c.dashes),
                item("Smart Links", Command::SmartLinks, true, c.links),
                item("Text Replacement", Command::TextReplacement, true, c.replacement),
            ],
        ));
        if possible_word(selection) {
            out.push(menu(
                "Transformations",
                vec![
                    item("Make Upper Case", Command::UpperCase, true, false),
                    item("Make Lower Case", Command::LowerCase, true, false),
                    item("Capitalize", Command::Capitalize, true, false),
                ],
            ));
        }
        let [bold, italic, underline] = situation.marks;
        out.push(menu(
            "Font",
            vec![
                item("Show Fonts", Command::ShowFonts, true, false),
                Entry::Separator,
                item("Bold", Command::Bold, rich, rich && bold),
                item("Italic", Command::Italic, rich, rich && italic),
                item("Underline", Command::Underline, rich, rich && underline),
                Entry::Separator,
                item("Outline", Command::Outline, false, false),
                item("Styles…", Command::Styles, true, false),
                item("Show Colors", Command::ShowColors, true, false),
            ],
        ));
        out.push(menu(
            "Speech",
            vec![
                item("Start Speaking", Command::StartSpeaking, true, false),
                item("Stop Speaking", Command::StopSpeaking, situation.speaking, false),
            ],
        ));
        out.push(menu(
            "Paragraph Direction",
            vec![
                item("Default", Command::ParagraphDefault, false, false),
                item("Left to Right", Command::ParagraphLeftToRight, true, true),
                item("Right to Left", Command::ParagraphRightToLeft, true, false),
            ],
        ));
        if !target.text.is_empty() {
            out.push(menu(
                "Selection Direction",
                vec![
                    item("Default", Command::SelectionDefault, rich, true),
                    item("Left to Right", Command::SelectionLeftToRight, rich, false),
                    item("Right to Left", Command::SelectionRightToLeft, rich, false),
                ],
            ));
        }
        out.push(Entry::Separator);
    }
    if has_text {
        out.push(item("Share…", Command::Share, true, false));
    }
    out
}

/// WebKit's menu for selected text in the page, as `willOpenMenu:withEvent:` sees it in a
/// WKWebView (macOS 27): Look Up, Translate, a line, Search with …, a line, Copy, Copy Link
/// with Highlight (disabled), a line, Share…, a line, Speech ▸. (WebKit's two empty lines
/// after Share… show as one; AppKit adds Services ▸ at the end, as in a field's menu.)
fn read_only_entries(target: &Target, situation: &Situation) -> Vec<Entry> {
    let selection = target.text.get(target.selected.clone()).unwrap_or("");
    let mut out = Vec::new();
    if !selection.trim().is_empty() {
        let shown = menu_title_text(selection);
        out.push(item(format!("Look Up “{shown}”"), Command::LookUp, true, false));
        out.push(item(format!("Translate “{shown}”"), Command::Translate, true, false));
        out.push(Entry::Separator);
        out.push(item(format!("Search with {}", situation.search_engine), Command::SearchWeb, true, false));
        out.push(Entry::Separator);
    }
    out.push(item("Copy", Command::Copy, !selection.is_empty(), false));
    out.push(item("Copy Link with Highlight", Command::CopyLinkWithHighlight, false, false));
    out.push(Entry::Separator);
    if !selection.trim().is_empty() {
        out.push(item("Share…", Command::Share, true, false));
        out.push(Entry::Separator);
    }
    out.push(menu(
        "Speech",
        vec![
            item("Start Speaking", Command::StartSpeaking, true, false),
            item("Stop Speaking", Command::StopSpeaking, situation.speaking, false),
        ],
    ));
    out
}

/// Whose menu a field shows: WebKit's on the Mac, WebView2's on Windows, WebKitGTK's on Linux.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    WebKitMac,
    WebView2,
    WebKitGtk,
}

/// The engine whose menu the fields show: the system's, or the one `WAFT_TEXT_MENU_ENGINE`
/// names (`webview2`, `gtk`) for an e2e run, whose menus are then made and chosen in without
/// being shown.
pub fn engine() -> Engine {
    static ENGINE: std::sync::OnceLock<Engine> = std::sync::OnceLock::new();
    *ENGINE.get_or_init(|| match std::env::var("WAFT_TEXT_MENU_ENGINE").as_deref() {
        Ok("webview2") => Engine::WebView2,
        Ok("gtk") => Engine::WebKitGtk,
        _ if cfg!(target_os = "windows") => Engine::WebView2,
        _ if cfg!(target_os = "linux") => Engine::WebKitGtk,
        _ => Engine::WebKitMac,
    })
}

/// What the Windows and Linux menus also go by: the field's undo history, whether the
/// clipboard holds text, and the language the engine speaks (WebView2 follows the system's
/// display language, WebKitGTK the locale's messages; Simplified Chinese or else English).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EditState {
    pub can_undo: bool,
    pub can_redo: bool,
    pub can_paste: bool,
    pub chinese: bool,
}

/// WebView2's menu for a field on Windows (Chromium's `RenderViewContextMenu` for an editable
/// target, with no misspelling under the pointer): Emoji, a line, Undo and Redo (shown because
/// Emoji is the only item before them), a line, Cut, Copy, Paste, Paste as plain text and
/// Select all, each with its shortcut (`GetAcceleratorForCommandId`) and Chromium's mnemonic.
/// Enabled as Blink's edit flags have them: Undo and Redo by the field's history, Cut and Copy
/// with a selection outside a password field, the pastes with text on the clipboard, Select
/// all once a text field holds text (`EnabledSelectAll`: always in rich text, whose empty
/// paragraph is not an empty editable).
pub fn webview2_entries(target: &Target, state: &EditState) -> Vec<Entry> {
    let password = target.kind == FieldKind::Password;
    let selected = !target.selected.is_empty();
    let zh = state.chinese;
    let t = |en: &str, cn: &str, key: &str| format!("{}\t{key}", if zh { cn } else { en });
    // Selected page text: only Copy here (WebView2's own page menu not yet read).
    if target.kind == FieldKind::ReadOnly {
        return vec![item(t("&Copy", "复制(&C)", "Ctrl+C"), Command::Copy, selected, false)];
    }
    vec![
        item(t("Emoji", "表情符号", "Win+."), Command::Emoji, true, false),
        Entry::Separator,
        item(t("&Undo", "撤消(&U)", "Ctrl+Z"), Command::Undo, state.can_undo, false),
        item(t("&Redo", "重做(&R)", "Ctrl+Shift+Z"), Command::Redo, state.can_redo, false),
        Entry::Separator,
        item(t("Cu&t", "剪切(&T)", "Ctrl+X"), Command::Cut, selected && !password, false),
        item(t("&Copy", "复制(&C)", "Ctrl+C"), Command::Copy, selected && !password, false),
        item(t("&Paste", "粘贴(&P)", "Ctrl+V"), Command::Paste, state.can_paste, false),
        item(t("Paste as plain text", "粘贴为纯文本", "Ctrl+Shift+V"), Command::PasteAsPlainText, state.can_paste, false),
        item(t("Select &all", "全选(&A)", "Ctrl+A"), Command::SelectAll, target.kind == FieldKind::Rich || !target.text.is_empty(), false),
    ]
}

/// WebKitGTK's menu for a field on Linux (`ContextMenuController`, GTK): Cut, Copy, Paste,
/// Paste As Plain Text (rich text only), Delete, a line, Select All, Insert Emoji, then, outside
/// a password field, Font ▸ (rich text only: Bold, Italic, Underline, a line, Outline) and,
/// after a line, Insert Unicode Control Character ▸. Its labels carry GTK's mnemonics, in the
/// locale's language (WebKitGTK's zh_CN.po). No spelling items: WebKitGTK checks no spelling
/// unless the app turns it on, and wry doesn't. Enabled as WebKit enables them: Cut and Copy
/// with a selection outside a password field, Delete with a selection, the rest always but
/// Outline, never.
pub fn gtk_entries(target: &Target, state: &EditState, marks: [bool; 3]) -> Vec<Entry> {
    let password = target.kind == FieldKind::Password;
    let rich = target.kind == FieldKind::Rich;
    let selected = !target.selected.is_empty();
    let zh = state.chinese;
    let t = |en: &str, cn: &str| if zh { cn.to_owned() } else { en.to_owned() };
    // Selected page text: only Copy here (WebKitGTK's own page menu not yet read).
    if target.kind == FieldKind::ReadOnly {
        return vec![item(t("_Copy", "复制(_C)"), Command::Copy, selected, false)];
    }
    let mut out = vec![
        item(t("Cu_t", "剪切(_T)"), Command::Cut, selected && !password, false),
        item(t("_Copy", "复制(_C)"), Command::Copy, selected && !password, false),
        item(t("_Paste", "粘贴(_P)"), Command::Paste, true, false),
    ];
    if rich {
        out.push(item(t("Paste As Plain _Text", "粘贴为纯文本(_T)"), Command::PasteAsPlainText, true, false));
    }
    out.push(item(t("_Delete", "删除(_D)"), Command::Delete, selected, false));
    out.push(Entry::Separator);
    out.push(item(t("Select _All", "全选(_A)"), Command::SelectAll, true, false));
    out.push(item(t("Insert _Emoji", "插入表情符号(_E)"), Command::Emoji, true, false));
    if !password {
        if rich {
            let [bold, italic, underline] = marks;
            out.push(menu(
                &t("_Font", "字体(_F)"),
                vec![
                    item(t("_Bold", "粗体(_B)"), Command::Bold, true, bold),
                    item(t("_Italic", "斜体(_I)"), Command::Italic, true, italic),
                    item(t("_Underline", "下划线(_U)"), Command::Underline, true, underline),
                    Entry::Separator,
                    item(t("_Outline", "边框(_O)"), Command::Outline, false, false),
                ],
            ));
        }
        out.push(Entry::Separator);
        out.push(menu(
            &t("_Insert Unicode Control Character", "插入 Unicode 控制字符(_I)"),
            vec![
                item(t("LRM _Left-to-right mark", "_LRM 从左至右标志"), Command::InsertLrm, true, false),
                item(t("RLM _Right-to-left mark", "_RLM 从左至右标志"), Command::InsertRlm, true, false),
                item(t("LRE Left-to-right _embedding", "LR_E 从左至右嵌入"), Command::InsertLre, true, false),
                item(t("RLE Right-to-left e_mbedding", "RL_E 从右至左嵌入"), Command::InsertRle, true, false),
                item(t("LRO Left-to-right _override", "LR_O 从左至右强制"), Command::InsertLro, true, false),
                item(t("RLO Right-to-left o_verride", "RL_O 从右至左强制"), Command::InsertRlo, true, false),
                item(t("PDF _Pop directional formatting", "_PDF 退出方向性格式化"), Command::InsertPdf, true, false),
                item(t("ZWS _Zero width space", "_ZWS 零宽间隔"), Command::InsertZws, true, false),
                item(t("ZWJ Zero width _joiner", "ZW_J 零宽连接符"), Command::InsertZwj, true, false),
                item(t("ZWNJ Zero width _non-joiner", "ZW_NJ 零宽无连接符"), Command::InsertZwnj, true, false),
            ],
        ));
    }
    out
}

/// A title as shown: without its shortcut (after a tab) and mnemonic marks (`&` on Windows,
/// `_` in GTK; doubled, the character itself).
pub fn shown_title(title: &str) -> String {
    let title = title.split('\t').next().unwrap_or("");
    let mut out = String::new();
    let mut chars = title.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' || c == '_' {
            if chars.peek() == Some(&c) {
                out.push(c);
                chars.next();
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// The item at a title path (`Font/Bold`), titles as shown.
pub fn command_at(entries: &[Entry], path: &str) -> Option<Command> {
    let (head, rest) = match path.split_once('/') {
        Some((head, rest)) => (head, Some(rest)),
        None => (path, None),
    };
    entries.iter().find_map(|entry| match (entry, rest) {
        (Entry::Item { title, command, enabled: true, .. }, None) if shown_title(title) == head => Some(*command),
        (Entry::Menu { title, entries }, Some(rest)) if shown_title(title) == head => command_at(entries, rest),
        _ => None,
    })
}

/// What a secondary press leaves selected in WebView2 and WebKitGTK, which select no word for
/// the menu (`ShouldSelectOnContextualMenuClick` is the Mac's): the caret moves to `nearest`
/// (the caret position nearest the pointer), unless the press is on the selection (`under`, the
/// character under the pointer, is in it), which stays.
pub fn press_selection(selected: &Range<usize>, under: Option<usize>, nearest: usize) -> Option<Range<usize>> {
    if !selected.is_empty() && under.is_some_and(|at| selected.contains(&at)) {
        return None;
    }
    Some(nearest..nearest)
}

/// What a secondary click at the character `at` (None past the end of the text) selects, as
/// WebKit selects it before showing the menu; None to keep the selection (a click inside it)
/// or to leave just the caret. Words are ICU's, with its dictionaries, as WebKit finds them
/// (the compose editor's `words`): "你好世界" is 你好 and 世界.
pub fn contextual_selection(text: &str, selected: &Range<usize>, at: Option<usize>, kind: FieldKind) -> Option<Range<usize>> {
    if let Some(at) = at {
        if !selected.is_empty() && selected.contains(&at) {
            return None;
        }
    }
    if text.is_empty() {
        return Some(0..0);
    }
    if kind == FieldKind::Password {
        return Some(0..text.len());
    }
    let segments = waftmail_rich_text::words::segments(text);
    match at {
        Some(at) => segments.iter().find(|s| at >= s.start && at < s.end).map(|s| s.start..s.end),
        // Past the end: a text field takes the last word; rich text just puts the caret there.
        None if kind == FieldKind::Rich => Some(text.len()..text.len()),
        None => segments.last().map(|s| s.start..s.end),
    }
}

/// Make Upper Case, Make Lower Case and Capitalize (`uppercaseString`, `lowercaseString`,
/// `capitalizedString`: each word's first letter up, the rest down).
pub fn transform(command: Command, text: &str) -> Option<String> {
    match command {
        Command::UpperCase => Some(text.to_uppercase()),
        Command::LowerCase => Some(text.to_lowercase()),
        Command::Capitalize => Some(
            text.split_word_bounds()
                .map(|word| {
                    let mut chars = word.chars();
                    match chars.next() {
                        Some(first) if first.is_alphanumeric() => first.to_uppercase().chain(chars.flat_map(char::to_lowercase)).collect(),
                        _ => word.to_owned(),
                    }
                })
                .collect(),
        ),
        _ => None,
    }
}

/// The menu written out as the probe of WebKit's menu writes it (tests and the e2e demo):
/// one line per item, two spaces per level, `----` for a line, ` [disabled]` and ` [on]`.
pub fn describe(entries: &[Entry]) -> String {
    fn walk(entries: &[Entry], depth: usize, out: &mut String) {
        for entry in entries {
            out.push_str(&"  ".repeat(depth));
            match entry {
                Entry::Separator => out.push_str("----"),
                Entry::Guess { title, .. } => out.push_str(title),
                Entry::Item { title, enabled, on, .. } => {
                    out.push_str(title);
                    if !enabled {
                        out.push_str(" [disabled]");
                    }
                    if *on {
                        out.push_str(" [on]");
                    }
                }
                Entry::Menu { title, entries } => {
                    out.push_str(title);
                    out.push('\n');
                    walk(entries, depth + 1, out);
                    continue;
                }
            }
            out.push('\n');
        }
    }
    let mut out = String::new();
    walk(entries, 0, &mut out);
    out
}

/// The spec text_menu.m builds the NSMenu from: `I<tab>tag<tab>enabled<tab>on<tab>title`,
/// `S` for a line, `M<tab>title` … `E` for a submenu.
pub fn spec(entries: &[Entry]) -> String {
    let mut out = String::new();
    for entry in entries {
        match entry {
            Entry::Separator => out.push_str("S\n"),
            Entry::Guess { title, index } => out.push_str(&format!("I\t{}\t1\t0\t{}\n", GUESS_TAG + *index as i32, title.replace(['\t', '\n'], " "))),
            Entry::Item { title, command, enabled, on } => {
                out.push_str(&format!("I\t{}\t{}\t{}\t{}\n", *command as i32, *enabled as u8, *on as u8, title.replace(['\t', '\n'], " ")))
            }
            Entry::Menu { title, entries } => {
                out.push_str(&format!("M\t{title}\n"));
                out.push_str(&spec(entries));
                out.push_str("E\n");
            }
        }
    }
    out
}

#[cfg(target_os = "macos")]
pub mod mac {
    //! text_menu.m: the NSMenu, and the services its items call.
    use std::cell::RefCell;
    use std::ffi::{c_char, c_void, CStr, CString};

    use futures::channel::mpsc::UnboundedSender;

    unsafe extern "C" {
        fn waft_text_menu_show(
            view: *mut c_void,
            x: f64,
            y: f64,
            spec: *const c_char,
            share: *const c_char,
            choose: *const c_char,
            chosen: extern "C" fn(i32),
        ) -> *mut c_char;
        fn waft_text_menu_free(text: *mut c_char);
        fn waft_text_menu_search_engine() -> *mut c_char;
        fn waft_text_menu_speaking() -> bool;
        fn waft_text_menu_look_up(view: *mut c_void, x: f64, y: f64, w: f64, h: f64, size: f64, text: *const c_char, translate: bool) -> bool;
        fn waft_text_menu_search(text: *const c_char) -> bool;
        fn waft_text_menu_share(view: *mut c_void, x: f64, y: f64, w: f64, h: f64, text: *const c_char);
        fn waft_text_menu_speak(text: *const c_char);
        fn waft_text_menu_stop_speaking();
        fn waft_text_menu_panel(which: i32);
        fn waft_text_menu_initial_checks(out: *mut bool);
        fn waft_text_menu_popovers(close: i32) -> i32;
        fn waft_text_menu_share_service_answers(seconds: f64) -> bool;
    }

    thread_local! {
        /// Where the open menu's choice goes (one menu at a time, on the main thread).
        pub static CHOSEN: RefCell<Option<UnboundedSender<i32>>> = const { RefCell::new(None) };
    }

    pub(super) extern "C" fn chosen(tag: i32) {
        CHOSEN.with(|sender| {
            if let Some(sender) = sender.borrow_mut().take() {
                let _ = sender.unbounded_send(tag);
            }
        });
    }

    fn take(text: *mut c_char) -> Option<String> {
        if text.is_null() {
            return None;
        }
        // SAFETY: a string text_menu.m made with strdup, freed here once.
        let out = unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned();
        unsafe { waft_text_menu_free(text) };
        Some(out)
    }

    fn c(text: &str) -> CString {
        CString::new(text.replace('\0', "")).unwrap_or_default()
    }

    /// Opens the menu at `(x, y)` in `view` (window points from the top left); Share… shares
    /// `share`. With `choose` (the e2e demo), the menu is made but not shown: the item with
    /// that title path (`Transformations/Make Upper Case`) is chosen and the menu as made comes
    /// back written out (choosing Share…, AppKit's own item, opens the menu for a moment and
    /// performs it from there). The choice goes to `sender`.
    pub fn show(view: *mut c_void, x: f32, y: f32, spec: &str, share: &str, choose: Option<&str>, sender: UnboundedSender<i32>) -> Option<String> {
        CHOSEN.with(|slot| *slot.borrow_mut() = Some(sender));
        let (spec, share) = (c(spec), c(share));
        let choose = choose.map(c);
        let choose = choose.as_ref().map_or(std::ptr::null(), |c| c.as_ptr());
        // SAFETY: the window's own NSView on the main thread; the strings outlive the call.
        let out = unsafe { waft_text_menu_show(view, x as f64, y as f64, spec.as_ptr(), share.as_ptr(), choose, chosen) };
        take(out)
    }

    /// The system's web search engine, as WebKit names it in Search with ….
    pub fn search_engine() -> String {
        // SAFETY: no arguments; the result is ours to free.
        take(unsafe { waft_text_menu_search_engine() }).unwrap_or_else(|| "Google".into())
    }

    /// Whether the system's sharing service answers within `seconds` (e2e drivers, before
    /// they perform Share…).
    #[allow(dead_code)]
    pub fn share_service_answers(seconds: f64) -> bool {
        // SAFETY: no pointers.
        unsafe { waft_text_menu_share_service_answers(seconds) }
    }

    /// How many popovers the app shows (the share picker is one); with `close`, closes them.
    pub fn popovers(close: bool) -> i32 {
        // SAFETY: no pointers.
        unsafe { waft_text_menu_popovers(close as i32) }
    }

    pub fn speaking() -> bool {
        // SAFETY: no arguments.
        unsafe { waft_text_menu_speaking() }
    }

    /// The checks as WebKit starts them, from the system's settings.
    pub fn initial_checks() -> super::Checks {
        let mut out = [false; 4];
        // SAFETY: four bools to write.
        unsafe { waft_text_menu_initial_checks(out.as_mut_ptr()) };
        super::Checks { quotes: out[0], dashes: out[1], replacement: out[2], autocorrect: out[3], ..Default::default() }
    }

    /// Look Up or Translate the selection drawn at `rect` (window points) in text `size` high.
    pub fn look_up(view: *mut c_void, rect: [f32; 4], size: f32, text: &str, translate: bool) -> bool {
        let [x, y, w, h] = rect.map(f64::from);
        let text = c(text);
        // SAFETY: as in `show`.
        unsafe { waft_text_menu_look_up(view, x, y, w, h, size as f64, text.as_ptr(), translate) }
    }

    pub fn search(text: &str) -> bool {
        let text = c(text);
        // SAFETY: a C string for the call.
        unsafe { waft_text_menu_search(text.as_ptr()) }
    }

    pub fn share(view: *mut c_void, rect: [f32; 4], text: &str) {
        let [x, y, w, h] = rect.map(f64::from);
        let text = c(text);
        // SAFETY: as in `show`.
        unsafe { waft_text_menu_share(view, x, y, w, h, text.as_ptr()) }
    }

    pub fn speak(text: &str) {
        let text = c(text);
        // SAFETY: a C string for the call.
        unsafe { waft_text_menu_speak(text.as_ptr()) }
    }

    pub fn stop_speaking() {
        // SAFETY: no arguments.
        unsafe { waft_text_menu_stop_speaking() }
    }

    /// 0 the spelling panel, 1 substitutions, 2 fonts, 3 styles, 4 colours.
    pub fn panel(which: i32) {
        // SAFETY: an index the .m checks.
        unsafe { waft_text_menu_panel(which) }
    }

}

/// A field's menu being opened: where, and the field as it is once the click has selected.
pub struct Request {
    /// The pointer, in the window.
    pub at: gpui::Point<gpui::Pixels>,
    pub text: String,
    pub selected: Range<usize>,
    pub kind: FieldKind,
    /// Where the selection is drawn (Look Up, Translate and Share point at it).
    pub selection_bounds: gpui::Bounds<gpui::Pixels>,
    pub font_size: f32,
    /// Bold, italic and underline at the selection (rich text).
    pub marks: [bool; 3],
    /// Whether WebKit checks spelling in the field (spellcheck isn't off, not a password).
    pub spellcheck: bool,
    /// Whether the field has something to undo and to redo (WebView2's Undo and Redo).
    pub can_undo: bool,
    pub can_redo: bool,
}

/// What was chosen that the field does: one of its commands, or a guess to put in place of
/// the selection.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    Command(Command),
    Guess(String),
}

thread_local! {
    /// The e2e demo's choice for the next menu: the title path of the item to choose, made
    /// without showing the menu; the menu as made is kept in `LAST_MENU`.
    pub static CHOOSE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    pub static LAST_MENU: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Opens the menu for a field; the field's own commands (Cut, Copy, Paste, the
/// transformations, Bold, Italic, Underline, and on Windows and Linux Undo, Redo, Delete,
/// Paste as plain text, Select all and the control characters) come back to `apply`, the rest
/// are handled here.
#[allow(unused_variables)]
pub fn open<V: 'static>(
    request: Request,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<V>,
    apply: impl FnOnce(&mut V, Choice, &mut gpui::Window, &mut gpui::Context<V>) + 'static,
) {
    if engine() != Engine::WebKitMac {
        return open_elsewhere(request, window, cx, apply);
    }
    #[cfg(target_os = "macos")]
    {
        use futures::StreamExt;
        let view = crate::system::window::native_view(window) as *mut std::ffi::c_void;
        if view.is_null() {
            return;
        }
        let engine = mac::search_engine();
        let target = Target { text: &request.text, selected: request.selected.clone(), kind: request.kind };
        let selection = request.text.get(request.selected.clone()).unwrap_or("").to_owned();
        let window_id = window.window_handle().window_id();
        let guesses = (request.spellcheck && request.kind != FieldKind::Password)
            .then(|| crate::spelling::guesses(window_id, &selection, &request.text))
            .flatten();
        let situation = Situation { search_engine: &engine, speaking: mac::speaking(), checks: checks(), marks: request.marks, guesses: guesses.clone() };
        let entries = entries(&target, &situation);
        let (sender, mut receiver) = futures::channel::mpsc::unbounded();
        let choose = CHOOSE.with(|c| c.borrow_mut().take());
        services::offer(view, &selection, request.kind, mac::chosen);
        let shown = mac::show(view, f32::from(request.at.x), f32::from(request.at.y), &spec(&entries), &selection, choose.as_deref(), sender);
        if choose.is_some() {
            LAST_MENU.with(|m| *m.borrow_mut() = shown);
        }
        let b = request.selection_bounds;
        let rect = [f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height)];
        let whole = request.text.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Some(tag) = receiver.next().await else { return };
            // A service's text in place of the selection (services.rs).
            if let Some(text) = (tag == services::RETURNED_TAG).then(services::returned).flatten() {
                let _ = this.update_in(cx, |view, window, cx| apply(view, Choice::Guess(text), window, cx));
                return;
            }
            if let Some(guess) = tag.checked_sub(GUESS_TAG).and_then(|i| guesses.as_ref()?.get(i as usize)).cloned() {
                let _ = this.update_in(cx, |view, window, cx| apply(view, Choice::Guess(guess), window, cx));
                return;
            }
            let Some(command) = Command::from_tag(tag) else { return };
            match command {
                Command::LookUp | Command::Translate => {
                    mac::look_up(view, rect, request.font_size, &selection, command == Command::Translate);
                }
                Command::SearchWeb => {
                    mac::search(&selection);
                }
                Command::Share => mac::share(view, rect, &selection),
                Command::StartSpeaking => mac::speak(if selection.is_empty() { &whole } else { &selection }),
                Command::StopSpeaking => mac::stop_speaking(),
                Command::ShowSpelling => mac::panel(0),
                Command::ShowSubstitutions => mac::panel(1),
                Command::ShowFonts => mac::panel(2),
                Command::Styles => mac::panel(3),
                Command::ShowColors => mac::panel(4),
                Command::Cut | Command::Copy | Command::Paste | Command::UpperCase | Command::LowerCase | Command::Capitalize
                | Command::Bold | Command::Italic | Command::Underline | Command::IgnoreSpelling | Command::LearnSpelling
                | Command::CheckDocument => {
                    let _ = this.update_in(cx, |view, window, cx| apply(view, Choice::Command(command), window, cx));
                }
                // The checks flip (and the fields follow them: spelling.rs); the directions
                // change nothing in these left-to-right fields.
                other => {
                    if flip(other) {
                        let _ = this.update_in(cx, |_, window, _| window.refresh());
                    }
                }
            }
        })
        .detach();
    }
}

/// WebView2's or WebKitGTK's menu.
fn open_elsewhere<V: 'static>(
    request: Request,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<V>,
    apply: impl FnOnce(&mut V, Choice, &mut gpui::Window, &mut gpui::Context<V>) + 'static,
) {
    let target = Target { text: &request.text, selected: request.selected.clone(), kind: request.kind };
    let can_paste = cx.read_from_clipboard().and_then(|item| item.text()).is_some_and(|text| !text.is_empty());
    let state = EditState { can_undo: request.can_undo, can_redo: request.can_redo, can_paste, chinese: engine::chinese() };
    let entries = match engine() {
        Engine::WebView2 => webview2_entries(&target, &state),
        _ => gtk_entries(&target, &state, request.marks),
    };
    // The e2e runs choose without showing the menu.
    if let Some(choose) = CHOOSE.with(|c| c.borrow_mut().take()) {
        LAST_MENU.with(|m| *m.borrow_mut() = Some(describe(&entries)));
        if let Some(command) = command_at(&entries, &choose).filter(|c| *c != Command::Emoji) {
            cx.spawn_in(window, async move |this, cx| {
                let _ = this.update_in(cx, |view, window, cx| apply(view, Choice::Command(command), window, cx));
            })
            .detach();
        }
        return;
    }
    let scale = window.scale_factor();
    let (x, y) = (f32::from(request.at.x) * scale, f32::from(request.at.y) * scale);
    let handle = engine::handle(window);
    if handle == 0 {
        return;
    }
    // After the press's handling has returned, as WebView2 and WebKitGTK open theirs.
    cx.spawn_in(window, async move |this, cx| {
        let tag = engine::show(handle, x, y, &entries, cx).await;
        let Some(command) = tag.and_then(Command::from_tag) else { return };
        if command == Command::Emoji {
            engine::emoji();
            return;
        }
        let _ = this.update_in(cx, |view, window, cx| apply(view, Choice::Command(command), window, cx));
    })
    .detach();
}

/// WebView2's menu as a Win32 popup menu.
#[cfg(target_os = "windows")]
mod engine {
    use std::time::{Duration, Instant};

    use super::{win32, Entry};

    pub fn chinese() -> bool {
        win32::chinese()
    }

    pub fn handle(window: &gpui::Window) -> usize {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get() as usize,
            _ => 0,
        }
    }

    pub async fn show(handle: usize, x: f32, y: f32, entries: &[Entry], cx: &mut gpui::AsyncWindowContext) -> Option<i32> {
        // Chromium opens it on Windows once the button comes up.
        let since = Instant::now();
        while win32::secondary_down() && since.elapsed() < Duration::from_secs(10) {
            cx.background_executor().timer(Duration::from_millis(10)).await;
        }
        win32::show(handle as isize, x, y, entries)
    }

    /// WebView2 opens the system's emoji panel.
    pub fn emoji() {
        win32::emoji_panel();
    }
}

/// WebKitGTK's menu as a GTK menu.
#[cfg(target_os = "linux")]
mod engine {
    use std::time::{Duration, Instant};

    use super::{gtk_menu, Entry};

    pub fn chinese() -> bool {
        gtk_menu::chinese()
    }

    /// The X11 window GPUI draws in (0 under Wayland).
    pub fn handle(window: &gpui::Window) -> usize {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Xcb(handle)) => handle.window.get() as usize,
            Ok(RawWindowHandle::Xlib(handle)) => handle.window as usize,
            _ => 0,
        }
    }

    pub async fn show(handle: usize, x: f32, y: f32, entries: &[Entry], cx: &mut gpui::AsyncWindowContext) -> Option<i32> {
        let mut open = gtk_menu::popup(handle as std::os::raw::c_ulong, x, y, entries)?;
        let since = Instant::now();
        let (mut shown, mut tag) = (false, None);
        loop {
            gtk_menu::pump();
            let mut closed = false;
            while let Ok(got) = open.chosen.try_recv() {
                if got >= 0 {
                    tag = Some(got);
                }
                closed = true;
            }
            if closed {
                break;
            }
            if open.shown() {
                shown = true;
            } else if shown || since.elapsed() > Duration::from_secs(10) {
                break;
            } else {
                // The button is still down, so GTK's grab failed: again.
                open.again();
            }
            cx.background_executor().timer(Duration::from_millis(8)).await;
        }
        // An item's activation follows the menu's close, in the same round of events.
        gtk_menu::pump();
        while let Ok(got) = open.chosen.try_recv() {
            if got >= 0 {
                tag = Some(got);
            }
        }
        open.close();
        tag
    }

    /// WebKitGTK shows GTK's emoji chooser, which GTK 3 keeps private: nothing opens here.
    pub fn emoji() {}
}

/// On the Mac the other engines' menus are only made for e2e runs (`WAFT_TEXT_MENU_ENGINE`),
/// never shown.
#[cfg(target_os = "macos")]
mod engine {
    use super::Entry;

    pub fn chinese() -> bool {
        false
    }

    pub fn handle(_: &gpui::Window) -> usize {
        0
    }

    pub async fn show(_: usize, _: f32, _: f32, _: &[Entry], _: &mut gpui::AsyncWindowContext) -> Option<i32> {
        None
    }

    pub fn emoji() {}
}

thread_local! {
    /// The checks as the menus have left them (WebKit keeps them for the app).
    static CHECKS: std::cell::Cell<Option<Checks>> = const { std::cell::Cell::new(None) };
}

/// The app defaults' keys WebKit keeps the checks under (TextCheckerMac.mm).
const KEYS: [(Command, &str); 8] = [
    (Command::CheckWhileTyping, "WebContinuousSpellCheckingEnabled"),
    (Command::GrammarWithSpelling, "WebGrammarCheckingEnabled"),
    (Command::CorrectAutomatically, "WebAutomaticSpellingCorrectionEnabled"),
    (Command::SmartCopyPaste, "WebSmartInsertDeleteEnabled"),
    (Command::SmartQuotes, "WebAutomaticQuoteSubstitutionEnabled"),
    (Command::SmartDashes, "WebAutomaticDashSubstitutionEnabled"),
    (Command::SmartLinks, "WebAutomaticLinkDetectionEnabled"),
    (Command::TextReplacement, "WebAutomaticTextReplacementEnabled"),
];

impl Checks {
    fn value(&self, command: Command) -> bool {
        match command {
            Command::CheckWhileTyping => self.while_typing,
            Command::GrammarWithSpelling => self.grammar,
            Command::CorrectAutomatically => self.autocorrect,
            Command::SmartCopyPaste => self.smart_copy_paste,
            Command::SmartQuotes => self.quotes,
            Command::SmartDashes => self.dashes,
            Command::SmartLinks => self.links,
            Command::TextReplacement => self.replacement,
            _ => false,
        }
    }

    /// `start` with the checks `stored` has a value for (the app's defaults) put in.
    fn with_stored(mut self, stored: impl Fn(&str) -> Option<bool>) -> Checks {
        for (command, key) in KEYS {
            if let Some(on) = stored(key) {
                if self.value(command) != on {
                    self.flip(command);
                }
            }
        }
        self
    }
}

/// The checks now: as the app's defaults keep them (once the menu has flipped them), else as
/// WebKit starts them from the system's settings.
pub fn checks() -> Checks {
    CHECKS.with(|cell| {
        cell.get().unwrap_or_else(|| {
            #[cfg(target_os = "macos")]
            let start = mac::initial_checks().with_stored(crate::spelling::mac::stored);
            #[cfg(not(target_os = "macos"))]
            let start = Checks::default();
            cell.set(Some(start));
            start
        })
    })
}

thread_local! {
    /// How many times Check Spelling While Typing has been flipped: underlines from before a
    /// flip go (WebKit removes them all when it is turned off, and adds none when it is
    /// turned on until a word is left).
    static TYPING_FLIPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Set by a demo: flipped checks stay out of the app's defaults.
    static DEMO_CHECKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// See `TYPING_FLIPS`.
pub fn typing_flips() -> u64 {
    TYPING_FLIPS.with(|n| n.get())
}

/// The checks a demo runs with, whatever the system and the app's defaults say; the menu's
/// flips aren't stored after this.
#[allow(dead_code)]
pub fn set_checks_for_demo(checks: Checks) {
    CHECKS.with(|cell| cell.set(Some(checks)));
    DEMO_CHECKS.with(|d| d.set(true));
}

/// Flips a check the menu chose, and keeps it in the app's defaults as WebKit does.
pub fn flip(command: Command) -> bool {
    let mut now = checks();
    let flipped = now.flip(command);
    CHECKS.with(|cell| cell.set(Some(now)));
    if flipped && command == Command::CheckWhileTyping {
        TYPING_FLIPS.with(|n| n.set(n.get() + 1));
    }
    #[cfg(target_os = "macos")]
    if let Some((_, key)) = KEYS.iter().find(|(c, _)| *c == command).filter(|_| flipped && !DEMO_CHECKS.with(|d| d.get())) {
        crate::spelling::mac::store(key, now.value(command));
    }
    flipped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn situation() -> Situation<'static> {
        Situation { search_engine: "Google", speaking: false, checks: Checks::default(), marks: [false; 3], guesses: None }
    }

    fn described(text: &str, selected: Range<usize>, kind: FieldKind) -> String {
        describe(&entries(&Target { text, selected, kind }, &situation()))
    }

    // WebKit's menu as `willOpenMenu:withEvent:` saw it in a WKWebView (macOS 27, WebKit's
    // English strings), Search with … aside, for a text field holding "hello world" with
    // "hello" selected.
    const WEBKIT_WORD: &str = "Look Up “hello”
Translate “hello”
----
Search with Google
----
Cut
Copy
Paste
----
Spelling and Grammar
  Show Spelling and Grammar
  Check Document Now
  ----
  Check Spelling While Typing
  Check Grammar With Spelling [on]
  Correct Spelling Automatically [on]
Substitutions
  Show Substitutions
  ----
  Smart Copy/Paste [on]
  Smart Quotes [on]
  Smart Dashes [on]
  Smart Links
  Text Replacement [on]
Transformations
  Make Upper Case
  Make Lower Case
  Capitalize
Font
  Show Fonts
  ----
  Bold [disabled]
  Italic [disabled]
  Underline [disabled]
  ----
  Outline [disabled]
  Styles…
  Show Colors
Speech
  Start Speaking
  Stop Speaking [disabled]
Paragraph Direction
  Default [disabled]
  Left to Right [on]
  Right to Left
Selection Direction
  Default [disabled] [on]
  Left to Right [disabled]
  Right to Left [disabled]
----
Share…
";

    #[test]
    fn selected_page_text_gets_webkits_selection_menu() {
        let expected = "Look Up “Agreed, Bob: sync first,…”
Translate “Agreed, Bob: sync first,…”
----
Search with Google
----
Copy
Copy Link with Highlight [disabled]
----
Share…
----
Speech
  Start Speaking
  Stop Speaking [disabled]
";
        let text = "Agreed, Bob: sync first, then search.";
        assert_eq!(described(text, 0..text.len(), FieldKind::ReadOnly), expected);
    }

    #[test]
    fn a_selected_word_gets_webkits_whole_menu() {
        assert_eq!(described("hello world", 0..5, FieldKind::Text), WEBKIT_WORD);
    }

    #[test]
    fn an_empty_field_has_no_look_up_transformations_selection_direction_or_share() {
        let expected = "Cut [disabled]
Copy [disabled]
Paste
----
Spelling and Grammar
  Show Spelling and Grammar
  Check Document Now
  ----
  Check Spelling While Typing
  Check Grammar With Spelling [on]
  Correct Spelling Automatically [on]
Substitutions
  Show Substitutions
  ----
  Smart Copy/Paste [on]
  Smart Quotes [on]
  Smart Dashes [on]
  Smart Links
  Text Replacement [on]
Font
  Show Fonts
  ----
  Bold [disabled]
  Italic [disabled]
  Underline [disabled]
  ----
  Outline [disabled]
  Styles…
  Show Colors
Speech
  Start Speaking
  Stop Speaking [disabled]
Paragraph Direction
  Default [disabled]
  Left to Right [on]
  Right to Left
----
";
        assert_eq!(described("", 0..0, FieldKind::Text), expected);
    }

    #[test]
    fn a_password_field_offers_paste_and_share() {
        assert_eq!(described("secret", 0..6, FieldKind::Password), "Cut [disabled]\nCopy [disabled]\nPaste\n----\nShare…\n");
        assert_eq!(described("secret", 6..6, FieldKind::Password), "Cut [disabled]\nCopy [disabled]\nPaste\n----\n");
    }

    #[test]
    fn spaces_and_punctuation_as_webkit_treats_them() {
        // A run of spaces: Cut and Copy, no Look Up, Transformations or Share.
        let spaces = described("hello  world", 5..7, FieldKind::Text);
        assert!(spaces.starts_with("Cut\nCopy\nPaste\n----\nSpelling and Grammar\n"), "{spaces}");
        assert!(!spaces.contains("Transformations") && !spaces.contains("Share…") && spaces.contains("Selection Direction"));
        // A comma: Look Up “,” and Share…, but no Transformations.
        let comma = described("hello  world, 你好世界", 12..13, FieldKind::Text);
        assert!(comma.starts_with("Look Up “,”\nTranslate “,”\n----\nSearch with Google\n"), "{comma}");
        assert!(!comma.contains("Transformations") && comma.ends_with("----\nShare…\n"));
    }

    #[test]
    fn rich_text_enables_its_font_and_selection_direction_items() {
        let rich = describe(&entries(
            &Target { text: "hello world", selected: 11..11, kind: FieldKind::Rich },
            &Situation { marks: [true, false, false], ..situation() },
        ));
        assert!(rich.contains("  Bold [on]\n  Italic\n  Underline\n"), "{rich}");
        assert!(rich.contains("Selection Direction\n  Default [on]\n  Left to Right\n  Right to Left\n"), "{rich}");
        assert!(rich.starts_with("Cut [disabled]\nCopy [disabled]\nPaste\n"));
    }

    // WebKit's menu for a text field holding "helo wrold", right-clicked on "wrold" (probed in
    // a WKWebView, with Check Spelling While Typing off and on alike): the guesses, Ignore and
    // Learn, then the menu as for any word. Not in a password field.
    #[test]
    fn a_misspelt_word_starts_with_its_guesses() {
        let menu = describe(&entries(
            &Target { text: "helo wrold", selected: 5..10, kind: FieldKind::Text },
            &Situation { guesses: Some(vec!["world".into(), "wold".into()]), ..situation() },
        ));
        let webkit = "world\nwold\n----\nIgnore Spelling\nLearn Spelling\n----\nLook Up “wrold”\nTranslate “wrold”\n----\nSearch with Google\n----\nCut\nCopy\nPaste\n----\nSpelling and Grammar\n";
        assert!(menu.starts_with(webkit), "{menu}");
        let none = describe(&entries(
            &Target { text: "xyzzqq", selected: 0..6, kind: FieldKind::Rich },
            &Situation { guesses: Some(Vec::new()), ..situation() },
        ));
        assert!(none.starts_with("No Guesses Found [disabled]\n----\nIgnore Spelling\nLearn Spelling\n----\nLook Up"), "{none}");
        let password = describe(&entries(
            &Target { text: "wrold", selected: 0..5, kind: FieldKind::Password },
            &Situation { guesses: Some(vec!["world".into()]), ..situation() },
        ));
        assert!(password.starts_with("Cut [disabled]"), "{password}");
        // The guesses' tags follow GUESS_TAG.
        assert_eq!(spec(&[Entry::Guess { title: "world".into(), index: 1 }]), "I\t101\t1\t0\tworld\n");
    }

    #[test]
    fn stored_checks_override_the_systems_and_others_keep_it() {
        let start = Checks::default();
        let stored = start.with_stored(|key| match key {
            "WebContinuousSpellCheckingEnabled" => Some(true),
            "WebAutomaticQuoteSubstitutionEnabled" => Some(false),
            _ => None,
        });
        assert!(stored.while_typing && !stored.quotes && stored.dashes && stored.grammar);
        assert_eq!(KEYS.len(), 8);
    }

    #[test]
    fn titles_are_trimmed_and_cut_as_webkit_cuts_them() {
        assert_eq!(menu_title_text("  abcdefghij klmnopqrst uvwxyz0123 456789ABCD  "), "abcdefghij klmnopqrst uv…");
        assert_eq!(menu_title_text("abcdefghijklmnopqrstuvwxy"), "abcdefghijklmnopqrstuvwx…");
        assert_eq!(menu_title_text("abcdefghijklmnopqrstuvwx"), "abcdefghijklmnopqrstuvwx");
        assert_eq!(menu_title_text("你好世界的朋友们，欢迎来到这里看一看这个很长的句子吧"), "你好世界的朋友们，欢迎来到这里看一看这个很长的句…");
    }

    #[test]
    fn a_secondary_click_selects_what_webkit_selects() {
        let text = "hello  world, end";
        let pick = |at: Option<usize>, kind| contextual_selection(text, &(2..2), at, kind);
        assert_eq!(pick(Some(0), FieldKind::Text), Some(0..5));
        assert_eq!(pick(Some(2), FieldKind::Text), Some(0..5));
        assert_eq!(pick(Some(5), FieldKind::Text), Some(5..7));
        assert_eq!(pick(Some(6), FieldKind::Text), Some(5..7));
        assert_eq!(pick(Some(7), FieldKind::Text), Some(7..12));
        assert_eq!(pick(Some(12), FieldKind::Text), Some(12..13));
        assert_eq!(pick(None, FieldKind::Text), Some(14..17));
        assert_eq!(pick(None, FieldKind::Rich), Some(17..17));
        assert_eq!(pick(Some(9), FieldKind::Rich), Some(7..12));
        assert_eq!(pick(Some(3), FieldKind::Password), Some(0..17));
        // A click inside the selection keeps it.
        assert_eq!(contextual_selection(text, &(0..5), Some(3), FieldKind::Text), None);
        assert_eq!(contextual_selection(text, &(0..5), Some(8), FieldKind::Text), Some(7..12));
        assert_eq!(contextual_selection("", &(0..0), None, FieldKind::Text), Some(0..0));
        // Chinese by its words, as WebKit's probe selects them in "hello  world, 你好世界":
        // a click on 你 takes 你好, on 世 or 界 世界, past the end 世界.
        let cjk = "hello  world, 你好世界";
        let at = |c: char| cjk.find(c);
        let start = at('你').unwrap();
        assert_eq!(contextual_selection(cjk, &(0..0), at('你'), FieldKind::Text), Some(start..start + 6));
        assert_eq!(contextual_selection(cjk, &(0..0), at('世'), FieldKind::Text), Some(start + 6..start + 12));
        assert_eq!(contextual_selection(cjk, &(0..0), at('界'), FieldKind::Text), Some(start + 6..start + 12));
        assert_eq!(contextual_selection(cjk, &(0..0), at('你'), FieldKind::Rich), Some(start..start + 6));
        assert_eq!(contextual_selection(cjk, &(0..0), None, FieldKind::Text), Some(start + 6..start + 12));
    }

    #[test]
    fn transformations_change_case_as_foundation_does() {
        assert_eq!(transform(Command::UpperCase, "hello World").as_deref(), Some("HELLO WORLD"));
        assert_eq!(transform(Command::LowerCase, "Hello WORLD").as_deref(), Some("hello world"));
        assert_eq!(transform(Command::Capitalize, "hello wORLD, it's").as_deref(), Some("Hello World, It's"));
    }

    fn plain(text: &str, selected: Range<usize>, kind: FieldKind) -> Target<'_> {
        Target { text, selected, kind }
    }

    // Chromium's `RenderViewContextMenu` for an editable target on Windows (WebView2 is built on
    // it): Emoji, then Undo and Redo because Emoji is all there is before them, then the edit
    // items, each with Chromium's mnemonic and shortcut.
    #[test]
    fn webview2s_menu_for_a_text_field() {
        let state = EditState { can_undo: false, can_redo: false, can_paste: true, chinese: false };
        let empty = webview2_entries(&plain("", 0..0, FieldKind::Text), &state);
        assert_eq!(
            describe(&empty),
            "Emoji\tWin+.\n----\n&Undo\tCtrl+Z [disabled]\n&Redo\tCtrl+Shift+Z [disabled]\n----\nCu&t\tCtrl+X [disabled]\n&Copy\tCtrl+C [disabled]\n&Paste\tCtrl+V\nPaste as plain text\tCtrl+Shift+V\nSelect &all\tCtrl+A [disabled]\n"
        );
        let state = EditState { can_undo: true, can_redo: false, can_paste: false, chinese: true };
        let chosen = webview2_entries(&plain("hello world", 6..11, FieldKind::Text), &state);
        assert_eq!(
            describe(&chosen),
            "表情符号\tWin+.\n----\n撤消(&U)\tCtrl+Z\n重做(&R)\tCtrl+Shift+Z [disabled]\n----\n剪切(&T)\tCtrl+X\n复制(&C)\tCtrl+C\n粘贴(&P)\tCtrl+V [disabled]\n粘贴为纯文本\tCtrl+Shift+V [disabled]\n全选(&A)\tCtrl+A\n"
        );
        // A password can't be cut or copied; rich text can always be selected.
        let password = webview2_entries(&plain("secret", 0..6, FieldKind::Password), &state);
        assert!(describe(&password).contains("剪切(&T)\tCtrl+X [disabled]\n复制(&C)\tCtrl+C [disabled]"));
        let rich = webview2_entries(&plain("", 0..0, FieldKind::Rich), &state);
        assert!(describe(&rich).ends_with("全选(&A)\tCtrl+A\n"));
    }

    // WebKitGTK's `ContextMenuController` (GTK) for a text field and a contenteditable, in
    // English and in its zh_CN.po.
    #[test]
    fn webkitgtks_menu_for_a_text_field_and_rich_text() {
        let unicode = "_Insert Unicode Control Character\n  LRM _Left-to-right mark\n  RLM _Right-to-left mark\n  LRE Left-to-right _embedding\n  RLE Right-to-left e_mbedding\n  LRO Left-to-right _override\n  RLO Right-to-left o_verride\n  PDF _Pop directional formatting\n  ZWS _Zero width space\n  ZWJ Zero width _joiner\n  ZWNJ Zero width _non-joiner\n";
        let state = EditState { can_paste: false, ..EditState::default() };
        let text = gtk_entries(&plain("hello", 5..5, FieldKind::Text), &state, [false; 3]);
        assert_eq!(
            describe(&text),
            format!("Cu_t [disabled]\n_Copy [disabled]\n_Paste\n_Delete [disabled]\n----\nSelect _All\nInsert _Emoji\n----\n{unicode}")
        );
        let rich = gtk_entries(&plain("hello", 0..5, FieldKind::Rich), &state, [true, false, true]);
        assert_eq!(
            describe(&rich),
            format!(
                "Cu_t\n_Copy\n_Paste\nPaste As Plain _Text\n_Delete\n----\nSelect _All\nInsert _Emoji\n_Font\n  _Bold [on]\n  _Italic\n  _Underline [on]\n  ----\n  _Outline [disabled]\n----\n{unicode}"
            )
        );
        // A password field: no Font or Unicode menu, and Delete (but not Cut or Copy) works.
        let password = gtk_entries(&plain("secret", 0..6, FieldKind::Password), &state, [false; 3]);
        assert_eq!(describe(&password), "Cu_t [disabled]\n_Copy [disabled]\n_Paste\n_Delete\n----\nSelect _All\nInsert _Emoji\n");
        let zh = gtk_entries(&plain("", 0..0, FieldKind::Text), &EditState { chinese: true, ..state }, [false; 3]);
        let described = describe(&zh);
        assert!(described.starts_with("剪切(_T) [disabled]\n复制(_C) [disabled]\n粘贴(_P)\n删除(_D) [disabled]\n----\n全选(_A)\n插入表情符号(_E)\n----\n插入 Unicode 控制字符(_I)\n  _LRM 从左至右标志\n"), "{described}");
        assert!(described.ends_with("  ZW_NJ 零宽无连接符\n"));
    }

    #[test]
    fn titles_lose_their_marks_and_paths_find_items() {
        assert_eq!(shown_title("Cu&t\tCtrl+X"), "Cut");
        assert_eq!(shown_title("Select _All"), "Select All");
        assert_eq!(shown_title("复制(&C)\tCtrl+C"), "复制(C)");
        assert_eq!(shown_title("R&&D"), "R&D");
        let state = EditState::default();
        let rich = gtk_entries(&plain("ab", 0..2, FieldKind::Rich), &state, [false; 3]);
        assert_eq!(command_at(&rich, "Font/Bold"), Some(Command::Bold));
        assert_eq!(command_at(&rich, "Insert Unicode Control Character/ZWJ Zero width joiner"), Some(Command::InsertZwj));
        // Disabled items can't be chosen.
        assert_eq!(command_at(&rich, "Font/Outline"), None);
        assert_eq!(Command::InsertZwj.control_char(), Some('\u{200D}'));
        assert_eq!(Command::Cut.control_char(), None);
    }

    // Blink and WebKitGTK only move the caret on a secondary press, unless it is on the
    // selection.
    #[test]
    fn a_secondary_press_elsewhere_moves_the_caret() {
        assert_eq!(press_selection(&(2..5), Some(7), 7), Some(7..7));
        assert_eq!(press_selection(&(2..5), Some(3), 4), None);
        assert_eq!(press_selection(&(2..5), Some(4), 5), None);
        // Past the end of the text, beside a selection that runs to it.
        assert_eq!(press_selection(&(2..5), None, 5), Some(5..5));
        assert_eq!(press_selection(&(4..4), Some(4), 4), Some(4..4));
    }

    #[test]
    fn tags_go_both_ways_and_checks_flip() {
        for command in Command::ALL {
            assert_eq!(Command::from_tag(command as i32), Some(command));
        }
        let mut checks = Checks::default();
        assert!(checks.flip(Command::SmartLinks) && checks.links);
        assert!(!checks.flip(Command::Cut));
        let spec = spec(&[item("Cut", Command::Cut, false, false), Entry::Separator, menu("Speech", vec![item("Start Speaking", Command::StartSpeaking, true, false)])]);
        assert_eq!(spec, "I\t4\t0\t0\tCut\nS\nM\tSpeech\nI\t28\t1\t0\tStart Speaking\nE\n");
    }
}
