//! The async runtime the dashboard link, transfers and update checks run on. Started on first use.
use std::{future::Future, sync::OnceLock};

pub use tokio::task::JoinHandle;

fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("Remote Connect could not start its runtime"))
}

pub fn spawn<F>(future: F) -> JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    runtime().spawn(future)
}

pub fn spawn_blocking<F, R>(f: F) -> JoinHandle<R>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    runtime().spawn_blocking(f)
}

/// Runs a future to completion on this thread, which must not be one of the runtime's own.
pub fn block_on<F: Future>(future: F) -> F::Output {
    runtime().block_on(future)
}
