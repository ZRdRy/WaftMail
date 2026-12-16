//! `--demo custom-snooze-calendar-e2e`, driven by tests/calendar_e2e.rs: 自定义提醒时间 on the
//! sample mailbox (its clock at 2026-12-10 09:30, so the field holds 10:30 and nothing before
//! 09:30 can be chosen), the field clicked, then AppKit's calendar clicked as a person clicks it:
//!
//! 1. the calendar is on screen over the window, showing the field's date;
//! 2. a click on the 22nd: the field reads 2026-12-22 10:30 (the date chosen, the time kept);
//! 3. a click on the 8th, before the limit: the field reads the limit, 2026-12-10 09:30;
//! 4. → to the year if needed, then ↑: the field reads 2027 and the calendar follows it;
//! 5. Tab out of the field to 取消: the calendar closes.
//!
//! Each day is clicked where AppKit draws it, found from the month the calendar shows and its
//! first weekday (Sunday or Monday by the machine's region); a click that chooses another day
//! says which. Prints `[calendar-e2e] PASS` and quits.

use std::time::{Duration, Instant};

use chrono::NaiveDateTime;
use gpui::{AsyncWindowContext, Context, Keystroke, WeakEntity, Window};

use crate::app::WaftApp;
use crate::datetime_field::{Format, Kind, Part};

type Step<T> = Result<T, String>;

fn gone<E>(_: E) -> String {
    "the window closed".to_owned()
}

fn at(s: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap_or_default()
}

impl WaftApp {
    pub(in crate::app) fn custom_snooze_calendar_e2e(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.custom_snooze_calendar_demo(ids, window, cx);
        cx.spawn_in(window, async move |this, cx| match run(&this, cx).await {
            Ok(()) => {
                println!("[calendar-e2e] PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                println!("[calendar-e2e] FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}

async fn wait_until(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, what: &str, mut check: impl FnMut(&WaftApp) -> bool) -> Step<()> {
    let started = Instant::now();
    loop {
        if this
            .update(cx, |app, cx| {
                cx.notify();
                check(app)
            })
            .map_err(gone)?
        {
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(20) {
            let (field, picker) = this.update(cx, |app, _| (value(app), calendar(app, |c| (c.shown_value(), c.describe())))).map_err(gone)?;
            return Err(format!("timed out waiting for {what}, field {field:?}, picker {picker:?}"));
        }
        cx.background_executor().timer(Duration::from_millis(30)).await;
    }
}

fn value(app: &WaftApp) -> Option<NaiveDateTime> {
    app.custom_snooze.as_ref().and_then(|s| s.field.value())
}

fn calendar<T>(app: &WaftApp, f: impl FnOnce(&crate::datetime_popover::Calendar) -> T) -> Option<T> {
    let state = app.custom_snooze.as_ref()?;
    let open = state.calendar.borrow();
    open.as_ref().map(f)
}

/// Sample the field, the live picker and the AppKit events in a single update.
/// Require agreement on the first changed field value, without forcing a redraw.
async fn click_day(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, day: &str) -> Step<Option<NaiveDateTime>> {
    let date = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").map_err(|e| format!("{day}: {e}"))?;
    let before = this.update(cx, |app, _| value(app)).map_err(gone)?;
    let point = this
        .update(cx, |app, _| calendar(app, |c| c.day_point(date)))
        .map_err(gone)?
        .ok_or("the calendar closed")?
        .ok_or_else(|| format!("the calendar doesn't show {day}"))?;
    let hit = this
        .update(cx, |app, _| {
            calendar(app, |c| {
                if c.shown_value() != before || value(app) != before {
                    return Err(format!("selection changed while locating {day}"));
                }
                Ok(c.click(point.0, point.1))
            })
        })
        .map_err(gone)?
        .ok_or("the calendar closed")??;
    println!("[calendar-e2e] queued click on {hit}");
    let started = Instant::now();
    loop {
        cx.background_executor().timer(Duration::from_millis(50)).await;
        let (now, picked, completed, state) = this
            .update(cx, |app, _| {
                calendar(app, |c| {
                    #[cfg(feature = "e2e-drivers")]
                    let completed = c.click_completed();
                    #[cfg(not(feature = "e2e-drivers"))]
                    let completed = true;
                    (value(app), c.shown_value(), completed, c.describe())
                })
            })
            .map_err(gone)?
            .ok_or("the calendar closed during the click")?;
        if now != before || started.elapsed() > Duration::from_secs(3) {
            println!("[calendar-e2e] click on {day} at {:.0},{:.0}: {now:?}, picker {picked:?}, {state}", point.0, point.1);
            if !completed {
                return Err(format!("missing window or picker mouseDown or action for {day}: {state}"));
            }
            if picked != now {
                return Err(format!("picker {picked:?} and field {now:?} disagree after clicking {day}"));
            }
            if now == before {
                return Err(format!("field unchanged at {now:?} after clicking {day}"));
            }
            return Ok(now);
        }
    }
}

async fn key(cx: &mut AsyncWindowContext, key: &'static str) -> Step<()> {
    let stroke = Keystroke::parse(key).map_err(|e| format!("{key}: {e}"))?;
    cx.update(|window, cx| {
        window.dispatch_keystroke(stroke, cx);
    })
    .map_err(gone)?;
    cx.background_executor().timer(Duration::from_millis(80)).await;
    Ok(())
}

fn date_order(format: &Format) -> String {
    format.parts.iter().filter_map(|part| match part {
        Part::Field(Kind::Year) => Some('Y'),
        Part::Field(Kind::Month) => Some('M'),
        Part::Field(Kind::Day) => Some('D'),
        _ => None,
    }).collect()
}

// The first field uses the Mac's date order even when the app runs with --lang zh-CN.
// One right arrow advances by one editable field, skipping separators.
fn path_to_year(format: &Format) -> Step<Vec<usize>> {
    let mut path = Vec::new();
    for (index, part) in format.parts.iter().enumerate() {
        if let Part::Field(kind) = part {
            path.push(index);
            if *kind == Kind::Year {
                return Ok(path);
            }
        }
    }
    Err("no year field in the system date format".to_owned())
}

async fn run(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    let start = at("2026-12-10 10:30");
    wait_until(this, cx, "the calendar", |app| calendar(app, |c| c.on_screen()).unwrap_or(false)).await?;
    let shown = this.update(cx, |app, _| calendar(app, |c| c.shown_value())).map_err(gone)?.flatten();
    if shown != Some(start) || this.update(cx, |app, _| value(app)).map_err(gone)? != Some(start) {
        return Err(format!("opened at {shown:?}, expected {start}"));
    }
    println!("[calendar-e2e] open at {start}");

    let described = this.update(cx, |app, _| calendar(app, |c| c.describe())).map_err(gone)?.unwrap_or_default();
    println!("[calendar-e2e] calendar: {described}");

    // The 22nd: chosen, with the field's time.
    let got = click_day(this, cx, "2026-12-22").await?;
    if got != Some(at("2026-12-22 10:30")) {
        return Err(format!("a click on the 22nd gave {got:?}, expected 2026-12-22 10:30"));
    }
    println!("[calendar-e2e] 22nd chosen");

    // The 8th, before the limit: the limit.
    let got = click_day(this, cx, "2026-12-08").await?;
    if got != Some(at("2026-12-10 09:30")) {
        return Err(format!("a click on the 8th gave {got:?}, expected the limit 2026-12-10 09:30"));
    }
    println!("[calendar-e2e] 8th gives the limit");

    // Keep the system's field order. Check the focus after each actual keystroke.
    let (path, order) = this
        .update(cx, |app, _| app.custom_snooze.as_ref().map(|s| {
            path_to_year(&s.field.format).map(|path| (path, date_order(&s.field.format)))
        }))
        .map_err(gone)?
        .ok_or("the dialog closed before choosing the year")??;
    println!("[calendar-e2e] date order {order}");
    for (step, &expected) in path.iter().enumerate() {
        if step > 0 {
            key(cx, "right").await?;
        }
        let (focus, date) = this
            .update(cx, |app, _| (app.custom_snooze.as_ref().map(|s| (s.focused, s.field.focused)), value(app)))
            .map_err(gone)?;
        if focus != Some((0, expected)) || date != got {
            return Err(format!("after {step} right arrows, expected field part {expected} at {got:?}, got {focus:?} at {date:?}"));
        }
    }
    println!("[calendar-e2e] year focused after {} right arrows", path.len() - 1);
    key(cx, "up").await?;
    wait_until(this, cx, "the calendar in 2027", |app| {
        value(app) == Some(at("2027-12-10 09:30")) && calendar(app, |c| c.shown_value()).flatten() == Some(at("2027-12-10 09:30"))
    })
    .await?;
    println!("[calendar-e2e] follows the field");

    // Out of the field: the calendar closes.
    for _ in 0..8 {
        if this.update(cx, |app, _| app.custom_snooze.as_ref().is_some_and(|s| s.focused != 0)).map_err(gone)? {
            break;
        }
        key(cx, "tab").await?;
    }
    wait_until(this, cx, "the calendar closed", |app| app.custom_snooze.as_ref().is_some_and(|s| s.calendar.borrow().is_none())).await?;
    println!("[calendar-e2e] closed with the focus");
    Ok(())
}

#[cfg(test)]
#[test]
fn calendar_steps_the_year_in_system_date_order() {
    use crate::datetime_field::DateTimeField;

    for (pattern, arrows, order) in [("y/M/d HH:mm", 0, "YMD"), ("M/d/yy, h:mm a", 2, "MDY"), ("dd.MM.yy, HH:mm", 2, "DMY")] {
        let mut field = DateTimeField::new(Format::parse(pattern, "AM", "PM"), at("2026-12-10 10:30"));
        field.set_value(at("2026-12-10 09:30"));
        assert_eq!(date_order(&field.format), order);
        let path = path_to_year(&field.format).unwrap();
        assert_eq!(path.len(), arrows + 1, "{pattern}");
        assert_eq!(field.focused, path[0]);
        for &expected in &path[1..] {
            assert!(field.move_focus(true));
            assert_eq!(field.focused, expected);
        }
        field.step(1);
        assert_eq!(field.value(), Some(at("2027-12-10 09:30")), "{pattern}");
    }
}
