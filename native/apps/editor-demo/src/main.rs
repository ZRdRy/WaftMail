//! Try the native compose editor: the editor in a scrolling body with the compose window's
//! five-button format toolbar (bold, italic, underline, bullet list, ordered list), and the
//! document's HTML (`getHTML()`) underneath as it changes.
//!
//! ```text
//! cargo run -p waftmail-editor-demo -- [--html FILE] [--sample] [--theme light|dark] [--trace]
//! ```
//!
//! Command-Enter prints the HTML and plain text bodies to stdout, as Send would hand them over;
//! `--trace` logs every editor event with the selection and HTML to stderr.

use std::borrow::Cow;

use gpui::{
    div, point, prelude::*, px, Focusable, rgb, rgba, size, svg, App, AssetSource, Bounds, Context, Entity, Hsla, MouseButton, ScrollHandle,
    SharedString, Subscription, TitlebarOptions, Window, WindowBounds, WindowOptions,
};
use gpui_platform::application;
use waftmail_rich_text::{EditorTheme, Format, PastedImage, RichTextEditor, RichTextEvent};

const ICONS: &[(&str, &[u8])] = &[
    ("icons/bold.svg", include_bytes!("../assets/icons/bold.svg")),
    ("icons/italic.svg", include_bytes!("../assets/icons/italic.svg")),
    ("icons/underline.svg", include_bytes!("../assets/icons/underline.svg")),
    ("icons/list.svg", include_bytes!("../assets/icons/list.svg")),
    ("icons/list-ordered.svg", include_bytes!("../assets/icons/list-ordered.svg")),
];

struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS.iter().find(|(p, _)| *p == path).map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(ICONS.iter().filter(|(p, _)| p.starts_with(path)).map(|(p, _)| SharedString::from(*p)).collect())
    }
}

/// A synthetic reply: a short answer above the quoted message, as `quoteToInlineEditorHtml`
/// builds it.
const SAMPLE: &str = "<p>你好 Alex，</p><p>周四下午三点可以，我会带上 <strong>Q3 预算</strong>的草稿。议程：</p>\
<ol><li><p>回顾上次的 <em>行动项</em></p></li><li><p>预算分配</p><ul><li><p>市场</p></li><li><p>研发</p></li></ul></li></ol>\
<p style=\"text-align: center\">— 居中的一行 —</p><p>链接：<a target=\"_blank\" rel=\"noopener noreferrer nofollow\" href=\"https://example.com\">example.com</a>，\
<span style=\"color: #d97706\">彩色文字</span>，<code>inline code</code>，<s>删除线</s>，<u>下划线</u>。</p>\
<pre><code>fn main() {\n    println!(\"hi\");\n}</code></pre><hr>\
<p>在 2026年12月1日 10:00，Alex &lt;alex@example.com&gt; 写道：</p>\
<blockquote><p>周四有空开个会吗？想过一下预算。</p><p>Alex</p></blockquote>";

#[derive(Clone, Copy)]
struct Palette {
    paper: Hsla,
    list_bg: Hsla,
    border_subtle: Hsla,
    ink: Hsla,
    ink_2: Hsla,
    ink_3: Hsla,
    wash: Hsla,
    wash_strong: Hsla,
}

fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            paper: rgb(0x17181c).into(),
            list_bg: rgb(0x121316).into(),
            border_subtle: rgba(0xffffff0a).into(),
            ink: rgb(0xeceef2).into(),
            ink_2: rgb(0x9a9da8).into(),
            ink_3: rgb(0x636773).into(),
            wash: rgba(0xffffff0d).into(),
            wash_strong: rgba(0xffffff16).into(),
        }
    } else {
        Palette {
            paper: rgb(0xffffff).into(),
            list_bg: rgb(0xf6f7f9).into(),
            border_subtle: rgba(0x0f121c0a).into(),
            ink: rgb(0x18181c).into(),
            ink_2: rgb(0x585963).into(),
            ink_3: rgb(0x8c8d96).into(),
            wash: rgba(0x0f121c0b).into(),
            wash_strong: rgba(0x0f121c12).into(),
        }
    }
}

struct Demo {
    editor: Entity<RichTextEditor>,
    scroll: ScrollHandle,
    dark: Option<bool>,
    trace: bool,
    status: SharedString,
    _subscriptions: Vec<Subscription>,
}

impl Demo {
    fn new(html: &str, dark: Option<bool>, trace: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| RichTextEditor::new(html, "输入正文内容…（支持 ⌘↩ 发送）", window, cx));
        let scroll = ScrollHandle::new();
        editor.update(cx, |e, cx| {
            e.set_scroll_handle(Some(scroll.clone()));
            if let Some(dark) = dark {
                e.set_theme(Some(if dark { EditorTheme::dark() } else { EditorTheme::light() }), cx);
            }
        });
        let subscriptions = vec![
            cx.observe(&editor, |_, _, cx| cx.notify()),
            cx.subscribe(&editor, |this, editor, event: &RichTextEvent, cx| {
                match event {
                    RichTextEvent::Send => {
                        let e = editor.read(cx);
                        println!("--- send: html ---\n{}\n--- send: text ---\n{}", e.html(), e.text());
                        this.status = "已发送（HTML 和纯文本已打印到 stdout）".into();
                    }
                    RichTextEvent::PastedImages(images) => {
                        let names: Vec<String> = images
                            .iter()
                            .map(|i| match i {
                                PastedImage::Data(image) => format!("{:?} {} 字节", image.format, image.bytes.len()),
                                PastedImage::File(path) => path.display().to_string(),
                            })
                            .collect();
                        eprintln!("pasted images: {names:?}");
                        this.status = format!("粘贴的图片会成为附件：{}", names.join("，")).into();
                    }
                    RichTextEvent::Changed => this.status = SharedString::default(),
                    _ => {}
                }
                if this.trace {
                    let e = editor.read(cx);
                    eprintln!("{event:?} selection={:?} html={}", e.editor().selection(), e.html());
                }
                cx.notify();
            }),
        ];
        let focus = editor.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        Demo { editor, scroll, dark, trace, status: SharedString::default(), _subscriptions: subscriptions }
    }

    fn button(&self, id: &'static str, icon: &'static str, format: Format, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.editor.read(cx).is_active(format);
        let editor = self.editor.clone();
        div()
            .id(id)
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .when(active, |d| d.bg(p.wash_strong))
            .hover(|s| s.bg(p.wash))
            // Keep the editor focused while the button is pressed.
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(move |_, window, cx| {
                editor.update(cx, |e, cx| {
                    e.toggle(format, window, cx);
                });
            })
            .child(svg().path(icon).size(px(14.)).text_color(if active { p.ink } else { p.ink_2 }))
    }
}

impl Render for Demo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = self.dark.unwrap_or(matches!(window.appearance(), gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark));
        let p = palette(dark);
        let html = self.editor.read(cx).html();
        let buttons = [
            self.button("bold", "icons/bold.svg", Format::Bold, p, cx).into_any_element(),
            self.button("italic", "icons/italic.svg", Format::Italic, p, cx).into_any_element(),
            self.button("underline", "icons/underline.svg", Format::Underline, p, cx).into_any_element(),
            self.button("bullet", "icons/list.svg", Format::BulletList, p, cx).into_any_element(),
            self.button("ordered", "icons/list-ordered.svg", Format::OrderedList, p, cx).into_any_element(),
        ];
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.paper)
            .text_color(p.ink)
            .font_family(".SystemUIFont")
            .child(div().h(px(28.)).flex_none())
            .child(
                div()
                    .id("body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px_4()
                    .py_3()
                    .bg(p.paper)
                    .child(self.editor.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(p.border_subtle)
                    .bg(p.list_bg)
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .children(buttons)
                    .child(div().ml_3().text_size(px(12.)).text_color(p.ink_3).child(self.status.clone())),
            )
            .child(
                div()
                    .id("html")
                    .flex_none()
                    .h(px(140.))
                    .overflow_y_scroll()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(p.border_subtle)
                    .bg(p.list_bg)
                    .font_family(".AppleSystemUIFontMonospaced")
                    .text_size(px(11.))
                    .text_color(p.ink_2)
                    .child(html),
            )
    }
}

fn main() {
    let mut html = String::new();
    let mut dark = None;
    let mut trace = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--html" => {
                let path = args.next().unwrap_or_default();
                html = std::fs::read_to_string(&path).unwrap_or_else(|e| {
                    eprintln!("could not read {path}: {e}");
                    std::process::exit(1);
                });
            }
            "--sample" => html = SAMPLE.to_string(),
            "--theme" => dark = args.next().map(|t| t == "dark"),
            "--trace" => trace = true,
            other => eprintln!("ignoring argument {other}"),
        }
    }
    // As the app does: the interface stylesheet sets `text-autospace: normal`, and text boxes
    // are laid out as WebKit lays them out.
    gpui::set_text_autospace(true);
    gpui::set_css_text_boxes(true);
    application().with_assets(Assets).run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(720.), px(680.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("WaftMail editor demo".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(12.), px(10.))),
            }),
            ..Default::default()
        };
        cx.open_window(options, move |window, cx| cx.new(|cx| Demo::new(&html, dark, trace, window, cx))).detach();
        cx.activate(true);
    });
}
