//! `mobile/ios/Fixtures`, compiled into Debug builds.

pub const MAILBOX: &str = include_str!("../../../Fixtures/mailbox.json");
pub const ANSWERS: &str = include_str!("../../../Fixtures/answers.json");

macro_rules! pages {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_str!(concat!("../../../Fixtures/bodies/", $name, ".html")))),*]
    };
}

macro_rules! files {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("../../../Fixtures/files/", $name)))),*]
    };
}

const PAGES: &[(&str, &str)] = pages![
    "bill", "dispatch", "focus", "invoice", "maint", "order", "otp", "phish", "sale", "ship", "signin",
];

const FILES: &[(&str, &[u8])] = files![
    "cold-start.png",
    "edge-cache.png",
    "ember-sweater.png",
    "invoice.pdf",
    "invoice.xml",
    "photo-4012.jpg",
    "photo-4015.jpg",
    "photo-4021.jpg",
    "photo-4033.jpg",
    "photo-4052.jpg",
    "photo-4060.jpg",
    "q1-plan.xlsx",
    "qichuan-invoice.pdf",
    "review-plan.pdf",
    "winter-meetup.png",
];

/// A mail body.
pub fn page(name: &str) -> Option<&'static str> {
    PAGES.iter().find(|(known, _)| *known == name).map(|(_, html)| *html)
}

/// An attachment or a picture.
pub fn file(name: &str) -> Option<&'static [u8]> {
    FILES.iter().find(|(known, _)| *known == name).map(|(_, bytes)| *bytes)
}
