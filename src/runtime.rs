//! The Tokio runtimes started by `#[elephant::main]` and `#[elephant::test]`.
//!
//! Elephant runs on Tokio; these functions let an application start the
//! runtime through Elephant instead of depending on Tokio directly.

use std::future::Future;

/// Runs the program's `async fn main` on a multi-threaded runtime with I/O
/// and timers enabled, the configuration of `#[tokio::main]`.
///
/// # Panics
///
/// When the operating system refuses the runtime's threads or I/O driver.
/// The program cannot run without them, as with `#[tokio::main]`.
pub fn block_on_main<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap_or_else(|error| {
            panic!("#[elephant::main] could not start the Tokio runtime: {error}")
        })
        .block_on(future)
}

/// Runs one `async` test on its own single-threaded runtime, the
/// configuration of `#[tokio::test]`.
///
/// # Panics
///
/// When the runtime cannot start, which fails the test.
pub fn block_on_test<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap_or_else(|error| {
            panic!("#[elephant::test] could not start the Tokio runtime: {error}")
        })
        .block_on(future)
}
