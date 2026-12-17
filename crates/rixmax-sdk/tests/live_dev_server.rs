//! Signs in and out of a local dev server. Run with:
//! `scripts/dev-server.sh start && scripts/dev-server.sh user alice secret123`
//! `XDG_DATA_HOME=$(mktemp -d) cargo test -p rixmax-sdk --test live_dev_server -- --ignored`

use rixmax_sdk::{Action, AuthState, Backend, MatrixBackend};
use std::{sync::mpsc, time::Duration};

fn wait(backend: &MatrixBackend, rx: &mpsc::Receiver<()>, want: impl Fn(&AuthState) -> bool) -> AuthState {
    loop {
        let auth = backend.snapshot().auth;
        if want(&auth) {
            return auth;
        }
        rx.recv_timeout(Duration::from_secs(30))
            .unwrap_or_else(|_| panic!("stuck at {auth:?}"));
    }
}

#[test]
#[ignore = "needs scripts/dev-server.sh running with user alice"]
fn password_sign_in_restore_and_out() {
    let start = || {
        let (tx, rx) = mpsc::channel();
        let backend = MatrixBackend::new(move || {
            let _ = tx.send(());
        })
        .unwrap();
        (backend, rx)
    };
    let (mut backend, rx) = start();
    wait(&backend, &rx, |a| matches!(a, AuthState::SignedOut));
    backend.dispatch(Action::SignInPassword {
        homeserver: "http://127.0.0.1:6167".into(),
        username: "alice".into(),
        password: "secret123".into(),
    });
    let auth = wait(&backend, &rx, |a| matches!(a, AuthState::SignedIn | AuthState::Failed(_)));
    assert_eq!(auth, AuthState::SignedIn);
    assert_eq!(backend.snapshot().user_id, "@alice:localhost");

    // A fresh start restores the saved session once the old actor lets go of the store.
    drop(backend);
    std::thread::sleep(Duration::from_secs(2));
    let (mut backend, rx) = start();
    let auth = wait(&backend, &rx, |a| !matches!(a, AuthState::Restoring));
    assert_eq!(auth, AuthState::SignedIn);
    backend.dispatch(Action::SignOut);
    wait(&backend, &rx, |a| matches!(a, AuthState::SignedOut));
}
