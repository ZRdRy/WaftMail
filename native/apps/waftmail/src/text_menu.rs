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
//! On the Mac the menu is AppKit's NSMenu (text_menu.m); Look Up, Translate, Search, Share and
//! Speech go to the same system services WebKit uses. The checks under Spelling and Grammar and
//! Substitutions are kept and flipped as WebKit keeps them, but the native fields don't check
//! spelling or substitute while typing. Windows and Linux have no menu here (WebView2's and
//! WebKitGTK's would need their own).
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::ops::Range;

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
}

impl Command {
    const ALL: [Command; 36] = [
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
    ];

    pub fn from_tag(tag: i32) -> Option<Command> {
        Command::ALL.into_iter().find(|c| *c as i32 == tag)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Item { title: String, command: Command, enabled: bool, on: bool },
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
    let selection = target.text.get(target.selected.clone()).unwrap_or("");
    let password = target.kind == FieldKind::Password;
    let rich = target.kind == FieldKind::Rich;
    let has_text = !selection.trim().is_empty();
    let mut out = Vec::new();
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
    }

    thread_local! {
        /// Where the open menu's choice goes (one menu at a time, on the main thread).
        pub static CHOSEN: RefCell<Option<UnboundedSender<i32>>> = const { RefCell::new(None) };
    }

    extern "C" fn chosen(tag: i32) {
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
}

thread_local! {
    /// The e2e demo's choice for the next menu: the title path of the item to choose, made
    /// without showing the menu; the menu as made is kept in `LAST_MENU`.
    pub static CHOOSE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    pub static LAST_MENU: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Opens the menu for a field; the field's own commands (Cut, Copy, Paste, the
/// transformations, Bold, Italic, Underline) come back to `apply`, the rest are handled here.
/// Nothing opens outside the Mac.
#[allow(unused_variables)]
pub fn open<V: 'static>(
    request: Request,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<V>,
    apply: impl FnOnce(&mut V, Command, &mut gpui::Window, &mut gpui::Context<V>) + 'static,
) {
    #[cfg(target_os = "macos")]
    {
        use futures::StreamExt;
        let view = crate::system::window::native_view(window) as *mut std::ffi::c_void;
        if view.is_null() {
            return;
        }
        let engine = mac::search_engine();
        let target = Target { text: &request.text, selected: request.selected.clone(), kind: request.kind };
        let situation = Situation { search_engine: &engine, speaking: mac::speaking(), checks: checks(), marks: request.marks };
        let entries = entries(&target, &situation);
        let selection = request.text.get(request.selected.clone()).unwrap_or("").to_owned();
        let (sender, mut receiver) = futures::channel::mpsc::unbounded();
        let choose = CHOOSE.with(|c| c.borrow_mut().take());
        let shown = mac::show(view, f32::from(request.at.x), f32::from(request.at.y), &spec(&entries), &selection, choose.as_deref(), sender);
        if choose.is_some() {
            LAST_MENU.with(|m| *m.borrow_mut() = shown);
        }
        let b = request.selection_bounds;
        let rect = [f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height)];
        let whole = request.text.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Some(command) = receiver.next().await.and_then(Command::from_tag) else { return };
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
                | Command::Bold | Command::Italic | Command::Underline => {
                    let _ = this.update_in(cx, |view, window, cx| apply(view, command, window, cx));
                }
                // Checked in the menu; the native fields don't check while typing. The
                // directions and Check Document Now change nothing in these left-to-right
                // fields without spelling marks.
                other => {
                    flip(other);
                }
            }
        })
        .detach();
    }
}

thread_local! {
    /// The checks as the menus have left them (WebKit keeps them for the app).
    static CHECKS: std::cell::Cell<Option<Checks>> = const { std::cell::Cell::new(None) };
}

/// The checks now: as the system starts them, then as the menu flipped them.
pub fn checks() -> Checks {
    CHECKS.with(|cell| {
        cell.get().unwrap_or_else(|| {
            #[cfg(target_os = "macos")]
            let start = mac::initial_checks();
            #[cfg(not(target_os = "macos"))]
            let start = Checks::default();
            cell.set(Some(start));
            start
        })
    })
}

/// Flips a check the menu chose.
pub fn flip(command: Command) -> bool {
    let mut now = checks();
    let flipped = now.flip(command);
    CHECKS.with(|cell| cell.set(Some(now)));
    flipped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn situation() -> Situation<'static> {
        Situation { search_engine: "Google", speaking: false, checks: Checks::default(), marks: [false; 3] }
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
