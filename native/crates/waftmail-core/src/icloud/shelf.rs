//! Shelves: what the devices keep in iCloud, and how their copies become one.
//!
//! A shelf is a map of entries, and an entry is one thing that changes by itself: a setting, a
//! mailbox's colour, a template. Every device has its own copy of every shelf and writes whole
//! shelves back, so two devices can overwrite each other. Nothing is lost by that: each device
//! joins what it finds with its own copy, entry by entry, and writes the result again if it is
//! more than what was there. All copies end up the same, whatever the order.
//!
//! For one entry the later change wins ([`Entry::beats`]). What a device had before iCloud sync
//! was turned on is no change by the reader: such an entry carries a time below zero, so that any
//! real change wins over it, and among devices that joined, the one that joined first.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How long a removal is remembered, so that a device that was away does not bring it back.
const REMOVALS_KEPT_MS: i64 = 180 * 86_400_000;
/// The longest entry that goes to iCloud (a signature or template with a picture in it can be
/// longer). iCloud takes 1 MB of all of an app's data.
const ENTRY_MAX: usize = 64 * 1024;

/// The values of a shelf as one device has them, without times.
pub(crate) type Values = BTreeMap<String, Value>;
pub(crate) type Shelf = BTreeMap<String, Entry>;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct Entry {
    /// When it was changed, in milliseconds since 1970; below zero for what a device brought
    /// along when it joined.
    #[serde(rename = "t")]
    pub at: i64,
    /// The device that changed it.
    #[serde(rename = "d")]
    pub device: String,
    /// `None`: it was removed.
    #[serde(rename = "v", default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

impl Entry {
    fn beats(&self, other: &Entry) -> bool {
        let text = |entry: &Entry| entry.value.as_ref().map(Value::to_string);
        (self.at, &self.device, text(self)) > (other.at, &other.device, text(other))
    }
}

/// Takes over from `other` every entry that is newer than ours.
pub(crate) fn merge(ours: &mut Shelf, other: &Shelf) {
    for (key, entry) in other {
        if ours.get(key).is_none_or(|own| entry.beats(own)) {
            ours.insert(key.clone(), entry.clone());
        }
    }
}

/// The live value of an entry.
pub(crate) fn value<'a>(shelf: &'a Shelf, key: &str) -> Option<&'a Value> {
    shelf.get(key)?.value.as_ref()
}

/// Who changes entries, and when.
pub(crate) struct Pen<'a> {
    pub device: &'a str,
    pub now: i64,
    /// This is the device's first round: what it has was there before.
    pub joining: bool,
}

impl Pen<'_> {
    /// A change made now. It comes after what this device last knew of the entry, even if the
    /// clock of the device that wrote that is ahead.
    pub fn change(&self, shelf: &mut Shelf, key: &str, value: Option<Value>) {
        let after = shelf.get(key).map_or(i64::MIN, |old| old.at.saturating_add(1));
        let entry = Entry { at: self.now.max(after), device: self.device.to_owned(), value };
        shelf.insert(key.to_owned(), entry);
    }

    /// Something that was already there, or that Waft worked out by itself: any change by the
    /// reader wins over it.
    pub fn bring(&self, shelf: &mut Shelf, key: &str, value: Value) {
        let entry = Entry { at: -self.now, device: self.device.to_owned(), value: Some(value) };
        merge(shelf, &Shelf::from([(key.to_owned(), entry)]));
    }

    /// Notes in `shelf` what changed on this device since the last round: `seen` is what it had
    /// then, `local` what it has now. `origin` says where a value comes from, `removed` whether
    /// one that is gone was taken away by the reader (or just isn't here any more).
    pub fn note(
        &self,
        shelf: &mut Shelf,
        seen: &Values,
        local: &Values,
        origin: impl Fn(&str, &Value) -> Origin,
        removed: impl Fn(&str, &Value) -> bool,
    ) {
        for (key, now) in local {
            if self.joining {
                if origin(key, now) != Origin::Default {
                    self.bring(shelf, key, now.clone());
                }
            } else if seen.get(key) != Some(now) && value(shelf, key) != Some(now) {
                if origin(key, now) == Origin::Found && !seen.contains_key(key) {
                    self.bring(shelf, key, now.clone());
                } else {
                    self.change(shelf, key, Some(now.clone()));
                }
            }
        }
        for (key, before) in seen {
            if !local.contains_key(key) && value(shelf, key).is_some() && removed(key, before) {
                self.change(shelf, key, None);
            }
        }
    }
}

/// Where a value of this device comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    /// It is what Waft starts with. A device that joins doesn't bring it along.
    Default,
    /// Waft worked it out (the to-dos of a letter). Every device does, so a new one is no
    /// change by the reader.
    Found,
    /// The reader's own.
    Set,
}

/// Drops what needs no keeping: old removals, and what `over` says is over.
pub(crate) fn prune(shelf: &mut Shelf, now: i64, over: impl Fn(&str, &Entry) -> bool) {
    shelf.retain(|key, entry| {
        !over(key, entry) && (entry.value.is_some() || now - entry.at.abs() < REMOVALS_KEPT_MS)
    });
}

/// What of a shelf goes to iCloud: entries that are too long stay behind, and the longest ones
/// too while the shelf is over `limit` bytes. The result depends on the shelf alone, so all
/// devices leave out the same. Returns the keys left out as well.
pub(crate) fn fit(shelf: &Shelf, limit: usize) -> (Shelf, BTreeSet<String>) {
    let mut lengths: Vec<(usize, &String)> = shelf
        .iter()
        .map(|(key, entry)| (key.len() + serde_json::to_string(entry).map_or(0, |text| text.len()) + 4, key))
        .collect();
    lengths.sort_unstable();
    let mut total: usize = lengths.iter().map(|(length, _)| length).sum();
    let mut left_out = BTreeSet::new();
    while let Some((length, key)) = lengths.pop().filter(|(length, _)| *length > ENTRY_MAX || total > limit) {
        total -= length;
        left_out.insert(key.clone());
    }
    let fitting = shelf.iter().filter(|(key, _)| !left_out.contains(*key));
    (fitting.map(|(key, entry)| (key.clone(), entry.clone())).collect(), left_out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(at: i64, device: &str, value: Option<Value>) -> Entry {
        Entry { at, device: device.into(), value }
    }

    fn shelf(entries: &[(&str, Entry)]) -> Shelf {
        entries.iter().map(|(key, entry)| (key.to_string(), entry.clone())).collect()
    }

    #[test]
    fn copies_end_up_the_same_in_any_order() {
        let copies = [
            shelf(&[("a", entry(5, "mac", Some(json!(1)))), ("b", entry(-100, "mac", Some(json!("x"))))]),
            shelf(&[("a", entry(7, "phone", None)), ("c", entry(3, "phone", Some(json!([1, 2]))))]),
            shelf(&[("a", entry(7, "pad", Some(json!(3)))), ("b", entry(-90, "pad", Some(json!("y"))))]),
        ];
        let join = |order: [usize; 3]| {
            let mut all = Shelf::new();
            for i in order {
                merge(&mut all, &copies[i]);
            }
            all
        };
        let all = join([0, 1, 2]);
        for order in [[0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
            assert_eq!(join(order), all);
        }
        // The later change; at the same time, one of the two for everyone; of what devices
        // brought along, the one that joined first.
        assert_eq!(value(&all, "a"), None);
        assert_eq!(value(&all, "b"), Some(&json!("y")));
        assert_eq!(value(&all, "c"), Some(&json!([1, 2])));
        let mut again = all.clone();
        merge(&mut again, &all);
        assert_eq!(again, all);
    }

    #[test]
    fn a_change_wins_over_what_was_brought_along_and_over_a_clock_that_is_ahead() {
        let mac = Pen { device: "mac", now: 1_000, joining: false };
        let mut kept = shelf(&[("colour", entry(9_000, "phone", Some(json!("red")))), ("name", entry(-10, "phone", Some(json!("A"))))]);
        mac.change(&mut kept, "colour", Some(json!("blue")));
        mac.change(&mut kept, "name", None);
        assert_eq!(kept["colour"], entry(9_001, "mac", Some(json!("blue"))));
        assert_eq!(kept["name"], entry(1_000, "mac", None));
        mac.bring(&mut kept, "name", json!("B"));
        assert_eq!(value(&kept, "name"), None);
    }

    #[test]
    fn only_changes_of_this_device_are_noted() {
        let values = |list: &[(&str, Value)]| list.iter().map(|(k, v)| (k.to_string(), v.clone())).collect::<Values>();
        let first = values(&[("zoom", json!(1)), ("delay", json!(0)), ("rules", json!("only mine"))]);
        let mut mine = Shelf::new();
        let joining = Pen { device: "mac", now: 50, joining: true };
        let origin = |_: &str, value: &Value| if value == &json!(0) { Origin::Default } else { Origin::Set };
        joining.note(&mut mine, &Values::new(), &first, origin, |_, _| true);
        assert_eq!(mine, shelf(&[("rules", entry(-50, "mac", Some(json!("only mine")))), ("zoom", entry(-50, "mac", Some(json!(1))))]));

        // Another device's value that arrived meanwhile is no change of ours, nor is one we set
        // to what the shelf already says.
        let next = values(&[("zoom", json!(2)), ("delay", json!(0)), ("sound", json!(true))]);
        merge(&mut mine, &shelf(&[("sound", entry(60, "phone", Some(json!(true))))]));
        let pen = Pen { device: "mac", now: 70, joining: false };
        pen.note(&mut mine, &first, &next, |_, _| Origin::Set, |_, _| true);
        assert_eq!(mine["zoom"], entry(70, "mac", Some(json!(2))));
        assert_eq!(mine["rules"], entry(70, "mac", None));
        assert_eq!(mine["sound"], entry(60, "phone", Some(json!(true))));
        assert!(!mine.contains_key("delay"));

        // Gone from this device without the reader taking it away.
        let mut kept = shelf(&[("a", entry(5, "phone", Some(json!(1))))]);
        pen.note(&mut kept, &values(&[("a", json!(1))]), &Values::new(), |_, _| Origin::Set, |_, _| false);
        assert_eq!(kept, shelf(&[("a", entry(5, "phone", Some(json!(1))))]));

        // What Waft worked out is brought along at any time, until the reader changes it.
        let found = |list: &str| values(&[("to-dos", json!([list]))]);
        let mut kept = Shelf::new();
        pen.note(&mut kept, &Values::new(), &found("Reply"), |_, _| Origin::Found, |_, _| true);
        assert_eq!(kept["to-dos"].at, -70);
        pen.note(&mut kept, &found("Reply"), &found("Reply today"), |_, _| Origin::Found, |_, _| true);
        assert_eq!(kept["to-dos"].at, 70);
    }

    #[test]
    fn a_shelf_that_is_too_big_leaves_out_the_same_everywhere() {
        let long = |n: usize| entry(1, "mac", Some(json!("x".repeat(n))));
        let all = shelf(&[("huge", long(70_000)), ("long", long(9_000)), ("mid", long(4_000)), ("short", long(10))]);
        let (fitting, left_out) = fit(&all, 100_000);
        assert_eq!(left_out, BTreeSet::from(["huge".to_owned()]));
        assert_eq!(fitting.len(), 3);
        let (fitting, left_out) = fit(&all, 5_000);
        assert_eq!(left_out, BTreeSet::from(["huge".to_owned(), "long".to_owned()]));
        assert_eq!(fit(&fitting, 5_000), (fitting, BTreeSet::new()));
    }

    #[test]
    fn old_removals_are_forgotten() {
        let day = 86_400_000;
        let mut kept = shelf(&[
            ("old", entry(day, "mac", None)),
            ("new", entry(150 * day, "mac", None)),
            ("live", entry(day, "mac", Some(json!(1)))),
            ("over", entry(day, "mac", Some(json!(2)))),
        ]);
        prune(&mut kept, 200 * day, |key, _| key == "over");
        assert_eq!(kept.keys().collect::<Vec<_>>(), ["live", "new"]);
    }

    #[test]
    fn an_entry_reads_back_as_it_was_written() {
        for one in [entry(-3, "mac", Some(json!({"until": 5}))), entry(4, "phone", None)] {
            assert_eq!(serde_json::from_str::<Entry>(&serde_json::to_string(&one).unwrap()).unwrap(), one);
        }
    }
}
