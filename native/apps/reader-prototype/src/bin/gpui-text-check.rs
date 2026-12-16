//! Minimal GPUI window with text, to check the platform text path on this machine.
use gpui::{div, prelude::*, px, rgb, size, App, Bounds, Context, Window, WindowBounds, WindowOptions};
use gpui_platform::application;

struct Hello;
impl Render for Hello {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(0xffffff)).p_4().flex().flex_col().gap_2().text_color(rgb(0x111111))
            .child("Hello GPUI text — 中文 显示 测试 🎉")
            .child(div().text_xl().child("Larger text"))
            .child(div().font_family("PingFang SC").child("PingFang SC 苹方"))
            .child(div().font_family("Helvetica").child("Helvetica family"))
    }
}

fn main() {
    application().run(|cx: &mut App| {
        let names = cx.text_system().all_font_names();
        eprintln!("font families: {} (has PingFang SC: {}, .SystemUIFont resolves: {:?})",
            names.len(), names.iter().any(|n| n == "PingFang SC"),
            cx.text_system().resolve_font(&gpui::font(".SystemUIFont")));
        let bounds = Bounds::centered(None, size(px(520.), px(240.)), cx);
        cx.open_window(WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() },
            |_, cx| cx.new(|_| Hello)).detach();
        cx.activate(true);
    });
}
