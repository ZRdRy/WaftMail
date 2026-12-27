//! Every method Swift can call, one module per area. A method has the name of the Rust one it
//! runs (documented in `native/crates/waftmail-core`), reads its parameters by their names in
//! camelCase and returns what that method returns.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde::Serialize;
use waftmail_core::Core;

use crate::bridge::Bridge;
use crate::params::{json, Answer, Failure, Params};

mod accounts;
pub mod assistant;
pub mod compose;
mod contacts;
mod files;
mod icloud;
mod mail;
mod reader;
mod security;
mod settings;
pub mod todos;
mod triage;
pub mod webdav;

pub type Pending = Pin<Box<dyn Future<Output = Answer> + Send>>;
/// Takes each new piece of an answer that is written bit by bit.
pub type OnText = Arc<dyn Fn(&str) + Send + Sync>;

/// How a method runs.
#[derive(Clone, Copy)]
pub enum Work {
    /// Works on the database or the disk, on a thread that may wait.
    Now(fn(&Core, &Params) -> Answer),
    /// Talks to servers.
    Later(fn(&Core, &Params) -> Result<Pending, Failure>),
    /// Talks to an AI service and shows its answer as it is written.
    Written(fn(&Core, &Params, OnText) -> Result<Pending, Failure>),
}

pub type Methods = &'static [(&'static str, Work)];

pub const AREAS: &[Methods] = &[
    accounts::METHODS,
    assistant::METHODS,
    compose::METHODS,
    contacts::METHODS,
    files::METHODS,
    icloud::METHODS,
    mail::METHODS,
    reader::METHODS,
    security::METHODS,
    settings::METHODS,
    todos::METHODS,
    triage::METHODS,
    webdav::METHODS,
];

/// The names of every method, for the test that compares them with the Swift side.
pub fn names() -> Vec<&'static str> {
    let areas = AREAS.iter();
    #[cfg(feature = "demo")]
    let areas = areas.chain(crate::demo::AREAS);
    areas.flat_map(|area| area.iter()).map(|(name, _)| *name).collect()
}

pub fn find(method: &str, bridge: &Bridge) -> Option<Work> {
    #[cfg(feature = "demo")]
    if bridge.demo.is_some() {
        if let Some(work) = look_up(crate::demo::AREAS, method) {
            return Some(work);
        }
    }
    let _ = bridge;
    look_up(AREAS, method)
}

fn look_up(areas: &[Methods], method: &str) -> Option<Work> {
    areas.iter().flat_map(|area| area.iter()).find(|(name, _)| *name == method).map(|(_, work)| *work)
}

/// The answer of work that has already started.
pub fn later<T, E>(work: impl Future<Output = Result<T, E>> + Send + 'static) -> Result<Pending, Failure>
where
    T: Serialize + Send + 'static,
    E: Into<Failure> + Send + 'static,
{
    later_as(work, json)
}

/// Like [`later`], for a result that needs turning into JSON by hand.
fn later_as<T, E>(
    work: impl Future<Output = Result<T, E>> + Send + 'static,
    encode: impl FnOnce(T) -> Answer + Send + 'static,
) -> Result<Pending, Failure>
where
    T: Send + 'static,
    E: Into<Failure> + Send + 'static,
{
    Ok(Box::pin(async move { encode(work.await.map_err(Into::into)?) }))
}
