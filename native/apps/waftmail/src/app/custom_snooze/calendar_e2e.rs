//! `--demo custom-snooze-calendar-e2e`, driven by tests/calendar_e2e.rs: 自定义提醒时间 on the
//! sample mailbox (its clock at 2026-12-10 09:30, so the field holds 10:30 and nothing before
//! 09:30 can be chosen), the field clicked, then AppKit's calendar clicked as a person clicks it:
//!
//! 1. the calendar is on screen over the window, showing the field's date;
//! 2. a click on the 22nd: the field reads 2026-12-22 10:30 (the date chosen, the time kept);
//! 3. a click on the 8th, before the limit: the field reads the limit, 2026-12-10 09:30;
//! 4. ↑ on the year: the field reads 2027 and the calendar follows it;
//! 5. Tab out of the field to 取消: the calendar closes.
//!
//! Each day is clicked where AppKit draws it, found from the month the calendar shows and its
//! first weekday (Sunday or Monday by the machine's region); a click that chooses another day
//! says which. Prints `[calendar-e2e] PASS` and quits.

use std::time::{Duration, Instant};

use chrono::NaiveDateTime;
use gpui::{AsyncWindowContext, Context, Keystroke, WeakEntity, Window};

use crate::app::WaftApp;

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
            return Err(format!("timed out waiting for {what}"));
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

/// A click on `day` of the shown month, then the field's value once it has changed (or after
/// 3s, unchanged).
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
        let now = this.update(cx, |app, cx| {
            cx.notify();
            value(app)
        })
        .map_err(gone)?;
        if now != before || started.elapsed() > Duration::from_secs(3) {
            let (picked, state) = this
                .update(cx, |app, _| calendar(app, |c| (c.shown_value(), c.describe())))
                .map_err(gone)?
                .ok_or("the calendar closed during the click")?;
            println!("[calendar-e2e] click on {day} at {:.0},{:.0}: {now:?}, picker {picked:?}, {state}", point.0, point.1);
            if picked != now {
                return Err(format!("picker {picked:?} and field {now:?} disagree after clicking {day}"));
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

    // ↑ on the year (the field's first number has the focus): the calendar follows.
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
