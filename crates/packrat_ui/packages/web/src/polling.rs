//! Keeps something on screen up to date while the server is still working on it.
use std::future::Future;

use dioxus::prelude::*;

use crate::api_client::DraftError;
use crate::timer::pause;

/// How soon to look again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pace {
    Fast,
    /// For something that may be hours away.
    Slow,
}

impl Pace {
    fn millis(self) -> u32 {
        match self {
            Self::Fast => 2_000,
            Self::Slow => 30_000,
        }
    }
}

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

/// Loads something, then keeps reloading it while it has a `pace`. Starts again when a signal that
/// `load` reads changes, and stops when the component unmounts. A failed reload keeps what was
/// loaded, so a brief outage does not take away what someone is working on.
pub fn use_polled<T, F>(
    load: impl Fn() -> F + Copy + 'static,
    pace: impl Fn(&T) -> Option<Pace> + Copy + 'static,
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
            Ok(first) => pace(first),
            Err(_) => restarted.then_some(Pace::Fast),
        };
        if first.is_ok() || !restarted {
            loaded.set(Some(first));
        }
        while let Some(pace_now) = again {
            pause(pace_now.millis()).await;
            match load().await {
                Ok(newer) => {
                    again = pace(&newer);
                    let newer = Some(Ok(newer));
                    if *loaded.peek() != newer {
                        loaded.set(newer);
                    }
                }
                Err(DraftError::AlreadyHandled(message)) => {
                    again = None;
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
