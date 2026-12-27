//! What a mail looks like in the dark reader: its words can be read whatever lies behind them, its
//! logos and lines can be seen, its light boxes are dark, and what was dark or colourful is as its
//! sender made it. Each test looks at what was painted, and at what was painted under it.

use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyrender::{recording::RenderCommand, Paint};
use image::{ImageFormat, Rgba, RgbaImage};
use kurbo::{Affine, Point, Rect, Shape};
use waftmail_mail_html::peniko::color::Srgb;
use waftmail_mail_html::{
    mail_frame_document, sanitize_email_html, FrameTheme, MailDocument, MailDocumentOptions, RemoteFetcher, RemoteRequest, ResourcePolicy,
    SanitizeOptions,
};

type Colour = [f64; 4];

const PAPER: Colour = [23.0 / 255.0, 24.0 / 255.0, 28.0 / 255.0, 1.0];
const WHITE: Colour = [1.0; 4];

/// The pictures of `https://news.example.com`.
fn picture(name: &str) -> Vec<u8> {
    const CLEAR: [u8; 4] = [0; 4];
    let is_tree = |x: u32, y: u32| (x / 3 + y / 2).is_multiple_of(5);
    let paint: &dyn Fn(u32, u32) -> [u8; 4] = match name {
        "white.png" => &|_, _| [255, 255, 255, 255],
        "cream.png" => &|_, _| [250, 243, 226, 255],
        "snow.png" => &|x, y| if is_tree(x, y) { [120, 140, 150, 255] } else { [240, 244, 248, 255] },
        "beach.png" => &|_, y| if y < 20 { [240, 214, 170, 255] } else { [140, 190, 195, 255] },
        "night.png" => &|x, y| if (x * 7 + y * 13) % 41 == 0 { [230, 230, 200, 255] } else { [14, 20, 48, 255] },
        // A dark wood on the left, a snowy field on the right.
        "edge.png" => &|x, _| if x < 30 { [16, 28, 24, 255] } else { [240, 244, 248, 255] },
        // An ornament, mostly holes.
        "twigs.png" => &|x, y| if (x + y) % 6 == 0 { [190, 160, 90, 255] } else { CLEAR },
        // A green mark and dark letters.
        "logo.png" => &|x, y| match x {
            0..14 if (8..32).contains(&y) => [16, 163, 127, 255],
            20.. if x / 5 % 2 == 0 && (8..32).contains(&y) => [17, 24, 39, 255],
            _ => CLEAR,
        },
        "white-logo.png" => &|x, y| if x / 5 % 2 == 0 && (8..32).contains(&y) { [255, 255, 255, 255] } else { CLEAR },
        "icon.png" => &|x, y| if (12..48).contains(&x) && y / 6 % 2 == 0 { [20, 20, 20, 255] } else { CLEAR },
        "code.png" => &|x, y| if (x / 4 + y / 4) % 2 == 0 { [0, 0, 0, 255] } else { CLEAR },
        _ => panic!("no picture {name}"),
    };
    let mut bytes = Cursor::new(Vec::new());
    RgbaImage::from_fn(60, 40, |x, y| Rgba(paint(x, y))).write_to(&mut bytes, ImageFormat::Png).unwrap();
    bytes.into_inner()
}

// ----- the reader ----------------------------------------------------------------------------------

/// Pictures that were asked for, until somebody answers.
type Waiting = Arc<Mutex<VecDeque<RemoteRequest>>>;

fn answer(request: RemoteRequest) {
    let name = request.url.path().trim_start_matches('/').to_owned();
    request.finish(Ok(picture(&name).into()));
}

/// The mail as it first shows, with its pictures still to come.
fn opened(html: &str, theme: FrameTheme) -> (MailDocument, Waiting) {
    let clean = sanitize_email_html(html, &SanitizeOptions { allow_remote_images: true, block_trackers: true, attachments: &[] });
    let waiting = Waiting::default();
    let asked = waiting.clone();
    let fetcher: RemoteFetcher = Arc::new(move |request: RemoteRequest| asked.lock().unwrap().push_back(request));
    let mut doc = MailDocument::new(
        &mail_frame_document(&clean, theme, 1.0, true),
        MailDocumentOptions {
            appearance: theme.into(),
            policy: ResourcePolicy { allow_remote: true, ..Default::default() },
            fetcher: Some(fetcher),
            on_resource: Arc::new(|| {}),
        },
    );
    if theme == FrameTheme::DarkDimmed {
        doc.darken();
    }
    doc.layout(600.0);
    (doc, waiting)
}

/// Lets the pictures come in, one after the other, each with a layout of its own.
fn load(doc: &mut MailDocument, waiting: &Waiting, mut after_each: impl FnMut(&mut MailDocument)) {
    let started = Instant::now();
    let mut answered = doc.remote_image_answers();
    loop {
        let request = waiting.lock().unwrap().pop_front();
        let Some(request) = request else { break };
        answer(request);
        answered += 1;
        while doc.remote_image_answers() < answered {
            assert!(started.elapsed() < Duration::from_secs(10), "a picture never came");
            std::thread::sleep(Duration::from_millis(1));
        }
        doc.poll_resources();
        doc.layout(600.0);
        after_each(doc);
    }
}

/// The mail in a reader, with its pictures.
fn read(html: &str, theme: FrameTheme) -> MailDocument {
    let (mut doc, waiting) = opened(html, theme);
    load(&mut doc, &waiting, |_| {});
    doc
}

fn shown(html: &str) -> Shown {
    in_the_dark(&mut read(html, FrameTheme::DarkDimmed))
}

fn shown_by_day(html: &str) -> Shown {
    Shown::on_paper(WHITE, &mut read(html, FrameTheme::Light))
}

fn in_the_dark(doc: &mut MailDocument) -> Shown {
    Shown::on_paper(PAPER, doc)
}

/// A mail with its colours, as they are painted.
struct Shown {
    /// The colour of each run of letters, and what was painted under it.
    words: Vec<(Colour, Colour)>,
    pictures: Vec<Seen>,
    /// The gradients, each as one colour.
    gradients: Vec<Colour>,
    /// The computed colours of its elements.
    colours: Vec<(String, [String; 6])>,
}

/// A picture on the page.
#[derive(Debug, PartialEq)]
struct Seen {
    ground: Colour,
    /// The colour of what is drawn in it.
    drawn: Colour,
    /// How much of that cannot be told from the ground.
    lost: f64,
}

impl Shown {
    fn on_paper(paper: Colour, doc: &mut MailDocument) -> Self {
        let scene = doc.scene();
        let mut shown = Shown { words: Vec::new(), pictures: Vec::new(), gradients: Vec::new(), colours: doc.element_colors() };
        let mut painted: Vec<(Rect, Affine, &Paint)> = Vec::new();
        let under = |painted: &[(Rect, Affine, &Paint)], place: Rect| {
            let below = painted.iter().filter(|(box_below, ..)| box_below.contains(place.center()));
            below.fold(paper, |ground, (_, placed, brush)| over(mean(&sampled(brush, *placed, place)), ground))
        };
        for command in &scene.commands {
            match command {
                RenderCommand::Fill(fill) => {
                    let place = fill.transform.transform_rect_bbox(fill.shape.bounding_box());
                    let colours = sampled(&fill.brush, fill.transform, place);
                    match &fill.brush {
                        Paint::Image(_) => {
                            let ground = under(&painted, place);
                            let drawn: Vec<Colour> = colours.into_iter().filter(|colour| colour[3] > 0.5).collect();
                            let lost = drawn.iter().filter(|colour| contrast(over(**colour, ground), ground) < 2.0).count();
                            shown.pictures.push(Seen { ground, lost: lost as f64 / drawn.len() as f64, drawn: mean(&drawn) });
                        }
                        Paint::Gradient(_) => shown.gradients.push(mean(&colours)),
                        _ => {}
                    }
                    painted.push((place, fill.transform, &fill.brush));
                }
                RenderCommand::GlyphRun(run) => {
                    let [first, last] = [run.glyphs.first(), run.glyphs.last()].map(|glyph| glyph.unwrap());
                    let size = f64::from(run.font_size);
                    let letters = Rect::new(first.x.into(), f64::from(first.y) - size * 0.6, f64::from(last.x) + size * 0.4, first.y.into());
                    let letters = run.transform.transform_rect_bbox(letters);
                    shown.words.push((mean(&sampled(&run.brush, run.transform, letters)), under(&painted, letters)));
                }
                _ => {}
            }
        }
        shown
    }

    #[track_caller]
    fn assert_readable(&self) {
        assert!(!self.words.is_empty());
        for (ink, ground) in &self.words {
            let contrast = contrast(over(*ink, *ground), *ground);
            assert!(contrast >= 4.4, "{contrast:.1} : 1, {ink:?} on {ground:?}");
        }
    }

    #[track_caller]
    fn assert_dark(&self) {
        for (_, ground) in &self.words {
            assert!(brightness(*ground) < 0.4, "words on {ground:?}");
        }
    }

    /// A computed colour of the first element of its kind.
    #[track_caller]
    fn colour_of(&self, tag: &str, property: &str) -> Colour {
        let at = ["color", "background-color", "border-top-color"].iter().position(|name| *name == property).unwrap();
        let (_, colours) = self.colours.iter().find(|(name, _)| name == tag).expect("such an element");
        let mut parts = colours[at].split(['(', ')', ',']).filter_map(|part| part.trim().parse::<f64>().ok());
        let mut part = || parts.next().unwrap();
        [part() / 255.0, part() / 255.0, part() / 255.0, parts.next().unwrap_or(1.0)]
    }
}

/// The colours of a brush in one place.
fn sampled(brush: &Paint, placed: Affine, place: Rect) -> Vec<Colour> {
    match brush {
        Paint::Solid(color) => vec![color.components.map(f64::from)],
        Paint::Gradient(gradient) => gradient.stops.iter().map(|stop| stop.color.to_alpha_color::<Srgb>().components.map(f64::from)).collect(),
        Paint::Image(brush) => {
            let (width, height) = (brush.image.width, brush.image.height);
            let pixel = |n: u32| {
                let share = |n: u32| (f64::from(n) + 0.5) / 20.0;
                let at = Point::new(place.x0 + place.width() * share(n % 20), place.y0 + place.height() * share(n / 20));
                let at = placed.inverse() * at;
                let [x, y] = [(at.x, width), (at.y, height)].map(|(at, count)| at.rem_euclid(f64::from(count)) as usize);
                [0, 1, 2, 3].map(|part| f64::from(brush.image.data.data()[(y * width as usize + x) * 4 + part]) / 255.0)
            };
            (0..400).map(pixel).collect()
        }
        _ => panic!("another brush"),
    }
}

fn mean(colours: &[Colour]) -> Colour {
    [0, 1, 2, 3].map(|part| colours.iter().map(|colour| colour[part]).sum::<f64>() / colours.len() as f64)
}

fn over(top: Colour, below: Colour) -> Colour {
    let mixed = |n: usize| top[n] * top[3] + below[n] * (1.0 - top[3]);
    [mixed(0), mixed(1), mixed(2), 1.0]
}

fn contrast(one: Colour, other: Colour) -> f64 {
    let light = |c: Colour| {
        let part = |v: f64| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * part(c[0]) + 0.7152 * part(c[1]) + 0.0722 * part(c[2]) + 0.05
    };
    light(one).max(light(other)) / light(one).min(light(other))
}

fn brightness([r, g, b, _]: Colour) -> f64 {
    0.299 * r + 0.587 * g + 0.114 * b
}

/// The mail is painted as its sender made it, as by day.
#[track_caller]
fn assert_untouched(html: &str) {
    let (by_day, dark) = (shown_by_day(html), shown(html));
    let drawn = |shown: &Shown| shown.pictures.iter().map(|picture| picture.drawn).collect::<Vec<_>>();
    assert_eq!(by_day.words, dark.words);
    assert_eq!(drawn(&by_day), drawn(&dark));
    assert_eq!(by_day.gradients, dark.gradients);
}

// ----- words ---------------------------------------------------------------------------------------

#[test]
fn the_same_black_on_every_level_turns_light_on_each() {
    let after = shown(
        r#"<div style="background-color:#f5f5f5;color:#00000f"><table style="background-color:#ffffff;color:#00000f"><tr><td style="color:#00000f">
           <p style="color:#00000f">Two <span style="color:#00000f">new <b style="color:#00000f">offers</b></span> until Sunday</p></td></tr></table></div>"#,
    );
    after.assert_readable();
    after.assert_dark();
    assert!(after.words.iter().all(|(ink, _)| *ink == after.words[0].0), "all in the same colour: {:?}", after.words);
}

#[test]
fn colourful_words_keep_their_hue_and_greys_their_rank() {
    let after = shown(
        r##"<h2 style="color:#111111">Order 1042</h2><p style="color:#666666">On its way</p><p style="color:#0b5c2e">Paid</p><a href="https://news.example.com">Track it</a>"##,
    );
    after.assert_readable();
    let [title, note, paid, _] = [0, 1, 2, 3].map(|n| after.words[n].0);
    assert!(contrast(title, PAPER) > contrast(note, PAPER) * 1.3, "{title:?} above {note:?}");
    assert!(paid[1] > paid[0] * 1.5 && paid[1] > paid[2] * 1.2, "green: {paid:?}");
}

#[test]
fn colours_written_in_new_ways_are_read() {
    let after = shown(r#"<div style="background-color:oklch(0.98 0.01 90);color:lab(20 10 10)">Written in new colours</div>"#);
    after.assert_readable();
    after.assert_dark();
    shown(r#"<p style="color:#222;-webkit-text-fill-color:#222">Filled words</p>"#).assert_readable();
    // A strong colour stays, and is no dark paper: the reader's own words on it have to suit it.
    shown(r#"<p style="background-color:oklch(0.5 0.12 160)">Renew in January, or <a href="https://news.example.com">now</a></p>"#).assert_readable();
    // Dark words can be read on this one, and stay dark in the middle of others that get light.
    shown(r#"<p style="-webkit-text-fill-color:#111">Filled words, <b style="background:#00a050">some <i>marked</i></b> in green</p>"#)
        .assert_readable();
}

#[test]
fn words_written_in_a_gradient_get_its_colour() {
    let gradient = "background:linear-gradient(90deg,#1e1b4b,#6d28d9);-webkit-background-clip:text;-webkit-text-fill-color:transparent";
    let after = shown(&format!(r#"<h1 style="{gradient}">Written in a gradient</h1>"#));
    after.assert_readable();
    assert!(after.gradients.is_empty(), "no bar behind them");
    let [r, g, b, _] = after.words[0].0;
    assert!(b > g && b > r, "violet: {:?}", after.words[0].0);
}

#[test]
fn words_that_are_lost_by_day_as_well_can_be_read() {
    // The light card they were made for is missing.
    shown(r#"<div style="background:#1f2937"><p style="color:#374151">Your points are about to expire.</p></div>"#).assert_readable();
}

#[test]
fn words_that_are_not_meant_to_be_seen_stay_hidden() {
    let after = shown(r#"<div style="background:#ffffff"><div style="font-size:1px;line-height:1px;color:#ffffff">For the list of mails</div><p>Hello</p></div>"#);
    let (ink, ground) = after.words[0];
    assert!(contrast(ink, ground) < 1.05, "{ink:?} on {ground:?}");
    // At this size it is the dark box that they were made for which is missing.
    shown(r#"<p style="color:#ffffff">Your code is 480 212</p>"#).assert_readable();
}

#[test]
fn a_light_shadow_does_not_stay_around_words_that_turned_light() {
    let html = r#"<p style="color:#222222;text-shadow:0 1px 0 #ffffff">Embossed</p>"#;
    assert_eq!(shown_by_day(html).words.len(), 2, "the words and their shadow");
    let after = shown(html);
    after.assert_readable();
    assert_eq!(after.words.len(), 1);
    assert_untouched(r#"<p style="background:#0b1f3a;color:#ffffff;text-shadow:0 1px 0 #000000">Good evening</p>"#);
}

#[test]
fn colours_that_change_slowly_change_at_once() {
    let after = shown(r#"<style>* { transition: all 3s }</style><div style="background:#fff"><p style="color:#222;transition:color 2s">On its way</p></div>"#);
    after.assert_readable();
    after.assert_dark();
}

// ----- boxes ---------------------------------------------------------------------------------------

#[test]
fn light_boxes_turn_dark_and_strong_ones_stay() {
    for light in ["#ffffff", "#f5f5f5", "#fff8e1", "#e3f2fd", "rgba(0,0,0,.05)", "rgb(255 255 255 / 60%)", "linear-gradient(180deg,#ffffff,#e8eef7)"] {
        let after = shown(&format!(r#"<div style="background:{light};color:#333333">Your statement is ready.</div>"#));
        after.assert_readable();
        after.assert_dark();
    }
    for strong in ["#0b1f3a", "#1d4ed8", "#ff6a00", "#16a34a", "linear-gradient(90deg,#0b3d91,#5b2a86)"] {
        assert_untouched(&format!(r#"<div style="background:{strong};color:#ffffff">Open your account</div>"#));
    }
    let band = r#"<div style="background:#0f172a;border:1px solid #334155"><p style="background:#1e293b;color:#e2e8f0">Your account</p></div>"#;
    assert_untouched(band);
    let [by_day, dark] = [shown_by_day(band), shown(band)].map(|shown| shown.colour_of("div", "border-top-color"));
    assert_eq!(by_day, dark, "the edge of a dark box");
    shown(
        r#"<p>Hello!</p><style>.new { background: radial-gradient(circle at 20% 30%, oklch(0.99 0.01 90) 10%, lab(92 2 8)) }</style>
           <div class="new">New colours</div>"#,
    )
    .assert_readable();
}

#[test]
fn a_button_stays_in_one_piece() {
    // Many programs make the edge of a button from thick borders in its colour.
    let button = |colour: &str, ink: &str| {
        format!(r#"<div style="background:#ffffff"><a style="display:inline-block;background:{colour};border:12px solid {colour};color:{ink}">Go on</a></div>"#)
    };
    assert_untouched(&button("#ff9a00", "#ffffff"));
    for (colour, ink) in [("#ff9a00", "#ffffff"), ("#ffd400", "#000000"), ("#eeeeee", "#222222")] {
        let after = shown(&button(colour, ink));
        assert_eq!(after.colour_of("a", "background-color"), after.colour_of("a", "border-top-color"), "{colour}");
    }
}

#[test]
fn lines_can_still_be_seen() {
    let visible = |line: Colour| contrast(over(line, PAPER), PAPER);
    let outlined = |colour: &str| {
        let after = shown(&format!(r#"<div style="background:#ffffff"><a style="border:2px solid {colour};color:{colour}">Read on</a></div>"#));
        visible(after.colour_of("a", "border-top-color"))
    };
    assert!(outlined("#000000") > 7.0 && outlined("#333333") > 5.0 && outlined("#1d4ed8") > 2.0);
    assert!(outlined("#eeeeee") < 1.6, "a pale line is still pale");
    // A line may be a thin box as well.
    for line in [r##"<hr color="#000000" size="2">"##, r#"<div style="background:#111111;height:1px;font-size:0"></div>"#] {
        let after = shown(&format!("<p>Above</p>{line}<p>Below</p>"));
        let tag = if line.starts_with("<hr") { "hr" } else { "div" };
        assert!(visible(after.colour_of(tag, "background-color")) > 7.0, "{line}");
    }
}

#[test]
fn a_dark_design_of_the_senders_own_stays_and_a_promise_alone_is_not_enough() {
    let own = shown(
        r#"<meta name="color-scheme" content="light dark"><div><style>@media (prefers-color-scheme: dark) { .page { background: #102030 !important; color: #eeeeee !important } }</style>
           <div class="page" style="background:#ffffff;color:#111111">In its own colours<div style="background:linear-gradient(#f0f0f0,#ffffff)"><b>and a box it forgot</b></div></div></div>"#,
    );
    own.assert_readable();
    own.assert_dark();
    let (ink, ground) = own.words[0];
    assert!((brightness(ink) - 238.0 / 255.0).abs() < 0.01 && ground[2] > ground[0] * 2.0, "{ink:?} on its own blue: {ground:?}");

    let promised = shown(
        r#"<meta name="color-scheme" content="light dark"><meta name="supported-color-schemes" content="light dark">
           <div style="background:#ffffff;color:#111111">Only the tag says so</div>"#,
    );
    promised.assert_readable();
    promised.assert_dark();
}

// ----- pictures behind words -----------------------------------------------------------------------

#[test]
fn a_white_picture_under_a_section_turns_dark() {
    let after = shown(
        r#"<div style="background:#ffffff url(https://news.example.com/white.png) center top / auto repeat;padding:20px">
           <p style="color:#00000f">The winter fair opens on Friday.</p><p>From noon to eight.</p></div>"#,
    );
    after.assert_readable();
    after.assert_dark();
    assert!(after.pictures.is_empty(), "its paper gave way to a colour");
}

#[test]
fn so_does_one_that_is_an_attribute_and_keeps_its_hue() {
    let after = shown(r#"<table width="100%"><tr><td background="https://news.example.com/cream.png">Two small gifts</td></tr></table>"#);
    after.assert_readable();
    let [r, _, b, _] = after.words[0].1;
    assert!(r > b && r < 0.25, "a dark cream: {:?}", after.words[0].1);
}

#[test]
fn a_picture_like_paper_is_dimmed_behind_its_words() {
    let html = |more: &str| {
        format!(
            r#"<div style="background-image:url(https://news.example.com/snow.png);background-size:cover;padding:30px">
               <h1 style="color:#223344">Snow until Sunday</h1><a href="https://news.example.com">Read on</a></div>{more}"#
        )
    };
    let after = shown(&html(""));
    after.assert_readable();
    assert_eq!(after.pictures.len(), 1, "it is still there");
    // Every picture that comes in later has the mail laid out again: this one is dimmed no further.
    let again = shown(&html(r#"<div style="background:url(https://news.example.com/night.png)">Stars</div>"#));
    assert_eq!(after.words, again.words[..after.words.len()]);
}

#[test]
fn a_photo_stays_where_its_words_can_be_read() {
    for (name, ink) in [("night.png", "#ffffff"), ("beach.png", "#1a1a1a"), ("beach.png", "#ffffff")] {
        assert_untouched(&format!(
            r#"<div style="background:url(https://news.example.com/{name}) center / cover;color:{ink};padding:60px 20px">Two weeks at the lake</div>"#
        ));
    }
    // The reader's own words take the colour that can be read there.
    let after = shown(r#"<div style="background:url(https://news.example.com/beach.png) center / cover;padding:60px 20px">Two weeks at the lake</div>"#);
    after.assert_readable();
    assert!(brightness(after.words[0].1) > 0.6, "on the photo as it is: {:?}", after.words[0].1);
}

#[test]
fn only_the_part_of_a_photo_under_the_words_counts() {
    assert_untouched(
        r#"<table width="100%" style="background:url(https://news.example.com/edge.png) center / 100% 100%;color:#ffffff"><tr>
           <td width="50%" height="200" valign="bottom">Into the woods</td><td width="50%"></td></tr></table>"#,
    );
    // Beside its words, a picture that fills less than half of the box is left alone.
    let beside = shown(
        r#"<div style="background:#ffffff url(https://news.example.com/snow.png) right center / 40% 100% no-repeat;color:#222222;padding:40px 0">Seven days</div>"#,
    );
    beside.assert_readable();
    beside.assert_dark();
    assert!(beside.gradients.is_empty(), "nothing on top of it");
    // Behind them it is dimmed.
    let behind = shown(
        r#"<table width="100%" style="background:#ffffff url(https://news.example.com/snow.png) top center / 100% 100px no-repeat;color:#222222">
           <tr><td height="100">The mountain is open</td></tr><tr><td height="300">Lifts run from eight to five.</td></tr></table>"#,
    );
    behind.assert_readable();
}

#[test]
fn pictures_side_by_side_keep_their_places() {
    let side_by_side = "url(https://news.example.com/night.png) left / 50% 100% no-repeat, url(https://news.example.com/cream.png) right / 40% 100% no-repeat, url(https://news.example.com/snow.png)";
    let after = shown(&format!(r#"<table width="100%" style="background:{side_by_side}"><tr><td width="50%">Evening</td><td>Morning</td></tr></table>"#));
    after.assert_readable();
    let [evening, morning] = [after.words[0].1, after.words[1].1];
    assert!(evening[0] < morning[0], "{evening:?} beside {morning:?}");
}

#[test]
fn a_gradient_like_milk_glass_and_a_card_take_their_words_along() {
    shown(r#"<div style="background:linear-gradient(rgba(255,255,255,.8),rgba(255,255,255,.8)),url(https://news.example.com/snow.png)">Milk glass</div>"#)
        .assert_readable();
    for card in ["#ffffff", "rgba(255,255,255,.85)"] {
        let after = shown(&format!(
            r#"<div style="background:url(https://news.example.com/snow.png);padding:30px"><div style="background:{card};color:#111">On a card</div></div>"#
        ));
        after.assert_readable();
        assert_eq!(after.pictures.len(), 1, "{card}");
    }
}

#[test]
fn ornaments_and_pictures_without_words_stay() {
    let ornament = shown(r#"<div style="background:url(https://news.example.com/twigs.png)">Holidays</div>"#);
    ornament.assert_readable();
    assert_eq!((ornament.pictures.len(), ornament.gradients.len()), (1, 0));
    let bare = shown(
        r#"<div style="background:url(https://news.example.com/snow.png);height:90px"><div style="display:none">Only for the list</div></div><p>Below the picture</p>"#,
    );
    assert_eq!((bare.pictures.len(), bare.gradients.len()), (1, 0));
    bare.assert_readable();
}

#[test]
fn words_can_be_read_at_every_step_while_pictures_come_in() {
    let html = r#"<div style="background:#ffffff url(https://news.example.com/white.png)"><p style="color:#222222">On white</p></div>
        <div style="background:#0b1f3a url(https://news.example.com/night.png)"><p style="color:#ffffff">On the night</p></div>
        <div style="background:url(https://news.example.com/snow.png) center / cover"><p style="color:#123456">On snow</p></div>
        <img src="https://news.example.com/logo.png" width="120" height="60" alt="Northwind">"#;
    let (mut doc, waiting) = opened(html, FrameTheme::DarkDimmed);
    in_the_dark(&mut doc).assert_readable();
    let mut steps = 0;
    load(&mut doc, &waiting, |doc| {
        in_the_dark(doc).assert_readable();
        steps += 1;
    });
    assert_eq!(steps, 4);
    let logo = in_the_dark(&mut doc).pictures.pop().unwrap();
    assert!(logo.lost < 0.05, "{logo:?}");
}

#[test]
fn what_is_written_for_a_blocked_picture_can_be_read() {
    shown(r#"<div style="background:linear-gradient(#ffffff,#e8eef7)"><img src="cid:logo" alt="The winter fair"></div>"#).assert_readable();
}

// ----- logos, icons and codes ----------------------------------------------------------------------

fn drawing(name: &str, size: (u32, u32), ground: &str) -> Shown {
    let (width, height) = size;
    shown(&format!(
        r#"<table width="100%" style="background:{ground}"><tr><td><img src="https://news.example.com/{name}" width="{width}" height="{height}"></td></tr></table>"#
    ))
}

#[test]
fn a_dark_logo_gets_its_ground_back_where_that_turned_dark() {
    // On paper that is a colour or a picture, or on nothing.
    for ground in ["#ffffff", "#ffffff url(https://news.example.com/white.png)", "none"] {
        let after = drawing("logo.png", (180, 60), ground);
        assert_eq!(after.pictures.len(), 1, "{ground}: the white band gave way");
        let logo = &after.pictures[0];
        assert!(logo.ground == WHITE && logo.lost < 0.05, "{ground}: {logo:?}");
        assert!(brightness(over(after.colour_of("table", "background-color"), PAPER)) < 0.3, "{ground}");
    }
    let on_cream = &drawing("logo.png", (180, 60), "#faf3e2").pictures[0];
    assert!(on_cream.ground[0] > on_cream.ground[2] && on_cream.lost < 0.05, "{on_cream:?}");
    // So does a code, which a camera could not read the other way round.
    let code = &drawing("code.png", (180, 120), "#ffffff").pictures[0];
    assert!(code.ground == WHITE && brightness(code.drawn) < 0.1, "{code:?}");
}

#[test]
fn a_small_icon_turns_light() {
    let icon = &drawing("icon.png", (24, 16), "#ffffff").pictures[0];
    assert!(brightness(icon.ground) < 0.2 && brightness(icon.drawn) > 0.7 && icon.lost == 0.0, "{icon:?}");
}

#[test]
fn drawings_that_can_be_seen_are_left_alone() {
    for (name, ground) in [("white-logo.png", "#0b1f3a"), ("logo.png", "#ffb000"), ("night.png", "#ffffff"), ("twigs.png", "#ffffff")] {
        let html = format!(r#"<table style="background:{ground}"><tr><td><img src="https://news.example.com/{name}" width="180" height="120"></td></tr></table>"#);
        let (by_day, dark) = (shown_by_day(&html), shown(&html));
        assert_eq!(by_day.pictures[0].drawn, dark.pictures[0].drawn, "{name}");
        assert!(ground == "#ffffff" || by_day.pictures[0].ground == dark.pictures[0].ground, "{name} on {ground}");
        assert!(ground != "#ffffff" || brightness(dark.pictures[0].ground) < 0.2, "{name} needs no ground");
    }
}

// ----- what shows up later -------------------------------------------------------------------------

const LETTER: &str = r##"<div style="background:#ffffff;color:#111111"><p style="color:#333333">Your parcel is <b style="color:#0b5c2e">on its way</b> to <a href="https://news.example.com" style="color:#1155cc">the station</a>
    <img src="https://news.example.com/icon.png" width="24" height="16"> and waits there for a week.
    <img src="https://news.example.com/logo.png" width="180" height="60"></p>
    <p style="background:#a9b4c2;color:#1f2937">Please bring <span style="background:#ffee58;color:#111111">your card</span> along with you.</p></div>"##;

#[test]
fn quoted_mail_is_dark_once_it_is_opened() {
    let mut doc = read(&format!(r#"<p>Thank you!</p><div class="gmail_quote">{LETTER}</div>"#), FrameTheme::DarkDimmed);
    let folded = in_the_dark(&mut doc).words.len();
    doc.set_quotes_open(true);
    doc.layout(600.0);
    let open = in_the_dark(&mut doc);
    assert!(open.words.len() > folded + 4);
    open.assert_readable();
    open.assert_dark();
    assert!(open.pictures.iter().all(|picture| picture.lost < 0.05), "{:?}", open.pictures);
}

#[test]
fn a_translated_mail_keeps_the_colours_it_had() {
    let mut doc = read(LETTER, FrameTheme::DarkDimmed);
    let before = in_the_dark(&mut doc);
    before.assert_readable();
    let inks = |shown: &Shown| {
        let mut inks: Vec<String> = shown.words.iter().map(|words| format!("{words:.2?}")).collect();
        inks.sort();
        inks.dedup();
        inks
    };
    // Sent back as they are, the texts stand in copies of their elements.
    let texts = doc.begin_translation("zh-CN");
    assert_eq!(texts.len(), 2);
    for (n, text) in texts.iter().enumerate() {
        assert!(doc.apply_translation(n, text));
    }
    doc.layout(600.0);
    let translated = in_the_dark(&mut doc);
    assert_eq!(inks(&translated), inks(&before));
    assert_eq!(translated.pictures, before.pictures);

    doc.restore_translation();
    doc.layout(600.0);
    let restored = in_the_dark(&mut doc);
    assert_eq!((inks(&restored), &restored.pictures), (inks(&before), &before.pictures));
}
