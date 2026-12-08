// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

fn private_endpoint() -> Endpoint {
    static N: AtomicU32 = AtomicU32::new(0);
    let tag = format!(
        "famulus-instance-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    );
    Endpoint::new(if cfg!(windows) {
        format!(r"\\.\pipe\{tag}")
    } else {
        std::env::temp_dir()
            .join(format!("{tag}.sock"))
            .to_string_lossy()
            .into_owned()
    })
}

/// The endpoint claimed and served, and where its show requests arrive.
fn served() -> (Endpoint, Receiver<()>) {
    let endpoint = private_endpoint();
    let Claim::First(listener) = claim(&endpoint).unwrap() else {
        panic!("nothing else holds a fresh endpoint");
    };
    let (tx, shows) = channel();
    serve(listener, move || {
        let _ = tx.send(());
    })
    .unwrap();
    (endpoint, shows)
}

fn send(endpoint: &Endpoint, text: &str) {
    let mut stream = famulus_ipc::connect(endpoint).unwrap();
    stream.write_all(text.as_bytes()).unwrap();
}

fn shown(shows: &Receiver<()>) -> bool {
    shows.recv_timeout(Duration::from_secs(2)).is_ok()
}

fn quiet(shows: &Receiver<()>) -> bool {
    shows.recv_timeout(Duration::from_millis(300)).is_err()
}

#[test]
fn the_first_claim_listens_and_a_second_asks_it_to_show() {
    let (endpoint, shows) = served();
    assert!(matches!(claim(&endpoint).unwrap(), Claim::Shown));
    assert!(shown(&shows));
    assert!(quiet(&shows), "asked once, shown once");
    assert!(matches!(claim(&endpoint).unwrap(), Claim::Shown));
    assert!(shown(&shows), "and again");
}

#[test]
fn connections_that_dont_ask_to_show_show_nothing() {
    let (endpoint, shows) = served();
    // listen()'s own check that nothing answers: a connection that says nothing.
    drop(famulus_ipc::connect(&endpoint).unwrap());
    send(&endpoint, "not json\n");
    send(
        &endpoint,
        "{\"jsonrpc\":\"2.0\",\"method\":\"window.hide\"}\n",
    );
    assert!(quiet(&shows));
    send(
        &endpoint,
        "{\"jsonrpc\":\"2.0\",\"method\":\"window.show\"}\n",
    );
    assert!(shown(&shows), "still answering");
}

#[test]
fn a_connection_that_hangs_doesnt_hold_up_the_next() {
    let (endpoint, shows) = served();
    let _held = famulus_ipc::connect(&endpoint).unwrap();
    assert!(matches!(claim(&endpoint).unwrap(), Claim::Shown));
    assert!(shown(&shows));
}
