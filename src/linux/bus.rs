//! D-Bus for threads that may wait: zbus has nothing but an async API.
//!
//! None of this may be called from a callback that zbus runs, as those of
//! the tray icon: [`block_on`] panics there.

use std::future::poll_fn;
use std::io;
use std::pin::Pin;

pub use zbus::block_on;
use zbus::connection::Builder;
use zbus::export::futures_core::Stream;
use zbus::{Connection, Result};

/// Connects as `builder` says. A connection is driven by the thread that
/// made it while that one waits here, and by a helper otherwise. This one is
/// made by a thread that ends right after, so the helper has it from then on
/// and no other connection can hold it up.
pub fn open(builder: Builder<'_>) -> Result<Connection> {
    std::thread::scope(|scope| {
        let opened = scope.spawn(|| block_on(builder.build())).join();
        opened.unwrap_or_else(|_| Err(io::Error::other("connecting panicked").into()))
    })
}

/// What a stream brings, waited for one by one.
pub struct Each<S>(pub S);

impl<S: Stream + Unpin> Iterator for Each<S> {
    type Item = S::Item;

    fn next(&mut self) -> Option<S::Item> {
        block_on(poll_fn(|cx| Pin::new(&mut self.0).poll_next(cx)))
    }
}
