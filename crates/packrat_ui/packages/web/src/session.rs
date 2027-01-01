//! Ends the session in the app, whether someone signs out or the server stops accepting it.
use dioxus::prelude::*;

use crate::draft_edits::DraftEdits;
use crate::uploads::Uploads;

static REJECTED: GlobalSignal<Option<String>> = Signal::global(|| None);

/// Records that the server no longer accepts this session.
pub fn reject(token: &str) {
    *REJECTED.write() = Some(token.to_string());
}

/// Why someone has to sign in again.
#[derive(Clone, Copy, PartialEq)]
pub struct Expired {
    pub lost_changes: bool,
}

#[derive(Clone, Copy)]
pub struct Session {
    pub auth_token: Signal<Option<String>>,
    pub active_tenant: Signal<Option<i64>>,
    pub uploads: Uploads,
}

impl Session {
    /// Drops what the next person to sign in should not see.
    pub fn end(mut self) {
        crate::api_base::clear_auth_token();
        crate::api_base::clear_tenant_id();
        self.auth_token.set(None);
        self.active_tenant.set(None);
        self.uploads.forget();
    }
}

/// Ends the session once the server rejects it. Gives the reason, for the sign-in page to show.
pub fn use_expiry(session: Session, edits: DraftEdits) -> Signal<Option<Expired>> {
    let mut expired = use_signal(|| None);
    use_effect(move || {
        let Some(rejected) = REJECTED() else {
            return;
        };
        // A late answer about an old session must not end the one that replaced it.
        if session.auth_token.peek().as_ref() != Some(&rejected) {
            return;
        }
        expired.set(Some(Expired {
            lost_changes: edits.would_lose_edits() || session.uploads.would_lose_photos(),
        }));
        edits.forget(&rejected);
        session.end();
    });
    expired
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Waker};

    use super::*;
    use crate::api_client::DraftChanges;
    use crate::draft_edits::SaveTo;

    #[derive(Clone, Copy)]
    struct App {
        session: Session,
        edits: DraftEdits,
        expired: Signal<Option<Expired>>,
    }

    struct SignedIn {
        dom: VirtualDom,
        app: App,
    }

    impl SignedIn {
        fn new() -> Self {
            fn root() -> Element {
                let session = Session {
                    auth_token: use_signal(|| Some("current".to_string())),
                    active_tenant: use_signal(|| Some(1)),
                    uploads: use_hook(Uploads::new),
                };
                let edits = use_hook(DraftEdits::new);
                let expired = use_expiry(session, edits);
                use_context_provider(|| App {
                    session,
                    edits,
                    expired,
                });
                rsx! {}
            }
            let mut dom = VirtualDom::new(root);
            dom.rebuild_in_place();
            let app = dom.in_scope(ScopeId::APP, consume_context::<App>);
            let mut signed_in = Self { dom, app };
            signed_in.settle();
            signed_in
        }

        fn run<T>(&mut self, act: impl FnOnce(App) -> T) -> T {
            let app = self.app;
            let result = self.dom.in_scope(ScopeId::APP, || act(app));
            self.settle();
            result
        }

        fn settle(&mut self) {
            let mut cx = Context::from_waker(Waker::noop());
            for _ in 0..3 {
                let _ = pin!(self.dom.wait_for_work()).poll(&mut cx);
                self.dom.render_immediate(&mut dioxus::core::NoOpMutations);
            }
        }
    }

    #[test]
    fn a_rejected_session_ends_and_says_why() {
        let mut signed_in = SignedIn::new();

        signed_in.run(|_| reject("current"));

        signed_in.run(|app| {
            assert_eq!(*app.session.auth_token.peek(), None);
            assert_eq!(*app.session.active_tenant.peek(), None);
            let expired = Expired {
                lost_changes: false,
            };
            assert!(*app.expired.peek() == Some(expired));
        });
    }

    #[test]
    fn a_late_answer_about_an_old_session_leaves_the_new_one_alone() {
        let mut signed_in = SignedIn::new();

        signed_in.run(|_| reject("old"));

        signed_in.run(|app| {
            assert_eq!(app.session.auth_token.peek().as_deref(), Some("current"));
            assert_eq!(*app.session.active_tenant.peek(), Some(1));
            assert!(app.expired.peek().is_none());
        });
    }

    #[test]
    fn unsaved_edits_are_dropped_and_mentioned() {
        let mut signed_in = SignedIn::new();
        signed_in.run(|app| {
            let to = SaveTo {
                api_base: "http://127.0.0.1:9".into(),
                token: Some("current".into()),
                tenant_id: 1,
                draft_id: 1,
            };
            app.edits.add_unsaved(
                to,
                DraftChanges {
                    name: Some("Spanner".into()),
                    ..Default::default()
                },
            );
            reject("current");
        });

        signed_in.run(|app| {
            assert!(app.expired.peek().is_some_and(|e| e.lost_changes));
            assert!(!app.edits.would_lose_edits());
        });
    }
}
