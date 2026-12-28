//! Keeps something on screen up to date while the server is still working on it.
use std::future::Future;

use dioxus::prelude::*;

use crate::api_client::DraftError;

#[cfg(target_arch = "wasm32")]
const POLL_EVERY_MS: u32 = 2000;

#[derive(PartialEq)]
pub struct Polled<T: 'static> {
    pub loaded: Signal<Option<Result<T, DraftError>>>,
    /// Why what was loaded can no longer be used, if someone has handled it since.
    pub gone: Signal<Option<String>>,
    restarts: Signal<u32>,
}

impl<T> Clone for Polled<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Polled<T> {}

impl<T> Polled<T> {
    /// Reloads now, and keeps reloading while unfinished, after something changed on the server.
    pub fn restart(mut self) {
        self.restarts += 1;
    }
}

/// Loads something, then keeps reloading it while `unfinished`. Starts again when a signal that
/// `load` reads changes, and stops when the component unmounts. A failed reload keeps what was
/// loaded, so a brief outage does not take away what someone is working on.
pub fn use_polled<T, F>(
    load: impl Fn() -> F + Copy + 'static,
    unfinished: impl Fn(&T) -> bool + Copy + 'static,
) -> Polled<T>
where
    T: PartialEq + 'static,
    F: Future<Output = Result<T, DraftError>> + 'static,
{
    let mut loaded = use_signal(|| None);
    let mut gone = use_signal(|| None);
    let restarts = use_signal(|| 0);
    let mut restarts_seen = use_signal(|| 0);

    use_resource(move || async move {
        let restarted = restarts() != *restarts_seen.peek();
        restarts_seen.set(restarts());
        let first = load().await;
        gone.set(None);
        let mut again = match &first {
            Ok(first) => unfinished(first),
            Err(_) => restarted,
        };
        if first.is_ok() || !restarted {
            loaded.set(Some(first));
        }
        while again {
            pause().await;
            match load().await {
                Ok(newer) => {
                    again = unfinished(&newer);
                    let newer = Some(Ok(newer));
                    if *loaded.peek() != newer {
                        loaded.set(newer);
                    }
                }
                Err(DraftError::AlreadyHandled(message)) => {
                    again = false;
                    gone.set(Some(message));
                }
                Err(DraftError::Other(_)) => {}
            }
        }
    });

    Polled {
        loaded,
        gone,
        restarts,
    }
}

async fn pause() {
    #[cfg(target_arch = "wasm32")]
    gloo_timers::future::TimeoutFuture::new(POLL_EVERY_MS).await;
    #[cfg(not(target_arch = "wasm32"))]
    std::future::pending::<()>().await;
}
