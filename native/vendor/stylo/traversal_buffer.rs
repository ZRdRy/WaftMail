/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Scratch storage for traversals on short-lived worker threads.
//! Traversals have exclusive ownership, even when dropped on another thread.
//! Cache only idle buffers, without relying on worker TLS destructors.

use std::ops::{Deref, DerefMut};
use std::sync::Mutex;

const MAX_IDLE: usize = 8;

pub(crate) struct BufferPool<T>(Mutex<Vec<Box<T>>>);

impl<T: Default> BufferPool<T> {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    pub(crate) fn checkout(&'static self) -> Buffer<T> {
        let cached = self.0.try_lock().ok().and_then(|mut pool| pool.pop());
        Buffer {
            value: Some(cached.unwrap_or_default()),
            pool: self,
        }
    }
}

/// The enclosing traversal clears its entries in Drop before releasing this buffer.
pub(crate) struct Buffer<T: 'static> {
    value: Option<Box<T>>,
    pool: &'static BufferPool<T>,
}

impl<T> Deref for Buffer<T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.value.as_deref().expect("live buffer")
    }
}

impl<T> DerefMut for Buffer<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.value.as_deref_mut().expect("live buffer")
    }
}

impl<T> Drop for Buffer<T> {
    fn drop(&mut self) {
        // Never reuse partially cleared storage. Contention just skips caching.
        if std::thread::panicking() {
            return;
        }
        if let Ok(mut pool) = self.pool.0.try_lock() {
            if pool.len() < MAX_IDLE {
                pool.push(self.value.take().expect("live buffer"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ownership_survives_worker_exit_and_idle_storage_is_bounded() {
        static POOL: BufferPool<usize> = BufferPool::new();
        let mut first = std::thread::spawn(|| POOL.checkout()).join().unwrap();
        *first = 42;
        let second = POOL.checkout();
        assert_eq!(*second, 0);
        std::thread::spawn(move || drop(first)).join().unwrap();
        assert_eq!(*POOL.checkout(), 42);
        let burst = (0..MAX_IDLE * 3)
            .map(|_| POOL.checkout())
            .collect::<Vec<_>>();
        drop(burst);
        drop(second);
        assert_eq!(POOL.0.lock().unwrap().len(), MAX_IDLE);
    }

    #[test]
    fn contention_and_unwinding_skip_reuse() {
        static POOL: BufferPool<usize> = BufferPool::new();
        let locked = POOL.0.lock().unwrap();
        drop(POOL.checkout());
        assert!(locked.is_empty());
        drop(locked);
        assert!(
            std::panic::catch_unwind(|| {
                let _partial = POOL.checkout();
                panic!("traversal interrupted");
            })
            .is_err()
        );
        assert!(POOL.0.lock().unwrap().is_empty());
    }
}
