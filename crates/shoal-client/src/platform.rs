//! What differs between a native process, whose tasks move between
//! threads, and a browser's page, whose one thread runs them all.
use std::future::Future;

#[cfg(not(target_arch = "wasm32"))]
mod bounds {
    /// A future an app's callback returns.
    pub type Boxed<'a, T> = futures_util::future::BoxFuture<'a, T>;

    /// `Send` where tasks move between threads.
    pub trait MaybeSend: Send {}
    impl<T: Send + ?Sized> MaybeSend for T {}

    /// `Sync` where tasks move between threads.
    pub trait MaybeSync: Sync {}
    impl<T: Sync + ?Sized> MaybeSync for T {}
}

#[cfg(target_arch = "wasm32")]
mod bounds {
    /// A future an app's callback returns.
    pub type Boxed<'a, T> = futures_util::future::LocalBoxFuture<'a, T>;

    /// `Send` where tasks move between threads.
    pub trait MaybeSend {}
    impl<T: ?Sized> MaybeSend for T {}

    /// `Sync` where tasks move between threads.
    pub trait MaybeSync {}
    impl<T: ?Sized> MaybeSync for T {}
}

pub use bounds::{Boxed, MaybeSend, MaybeSync};

/// Run `task` on its own until it ends.
pub(crate) fn spawn(task: impl Future<Output = ()> + MaybeSend + 'static) {
    #[cfg(not(target_arch = "wasm32"))]
    tokio::spawn(task);
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(task);
}
