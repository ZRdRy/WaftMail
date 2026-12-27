//! The one call the sanitizer makes to the native client's timing marks; nothing is timed here.

pub fn time<T>(_name: &'static str, work: impl FnOnce() -> T) -> T {
    work()
}
