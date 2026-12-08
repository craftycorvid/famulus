// SPDX-License-Identifier: GPL-3.0-or-later
//! One window per user (spec m2-ui-shell, "One window").
//!
//! The first `famulus` listens on the UI's own endpoint
//! ([`Endpoint::for_ui`]), under the daemon's access rules. A later one finds
//! it taken, asks the first to show itself, and exits, so the tray's "Open
//! Famulus…" and any launcher go through the same path.

use famulus_ipc::{Connection, Endpoint, LineReader, Listener, Message, Stream, parse_line};
use interprocess::local_socket::traits::ListenerExt as _;
use std::io::{self, ErrorKind, Write};
use std::time::Duration;

/// The one notification the UI's endpoint takes.
pub const SHOW: &str = "window.show";

pub enum Claim {
    /// Another famulus holds the endpoint and was asked to show itself.
    Shown,
    /// This one is first: it listens.
    First(Listener),
}

/// Takes the UI's endpoint, or asks the famulus that holds it to show itself.
pub fn claim(endpoint: &Endpoint) -> io::Result<Claim> {
    // Twice: another famulus can start listening between the look and the listen.
    for _ in 0..2 {
        if let Ok(stream) = famulus_ipc::connect(endpoint) {
            ask_to_show(stream)?;
            return Ok(Claim::Shown);
        }
        match famulus_ipc::listen(endpoint) {
            Ok(listener) => return Ok(Claim::First(listener)),
            Err(e) if e.kind() == ErrorKind::AddrInUse => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        ErrorKind::AddrInUse,
        format!("{endpoint} is taken, but doesn't answer"),
    ))
}

fn ask_to_show(stream: Stream) -> io::Result<()> {
    let mut conn = Connection::new(stream);
    let line = serde_json::json!({ "jsonrpc": "2.0", "method": SHOW });
    conn.write_all(format!("{line}\n").as_bytes())?;
    conn.flush()
}

/// Calls `on_show` for each request to show, on a thread of its own, for as
/// long as the process runs. Anything else on the endpoint is ignored,
/// including `listen`'s own check, which connects and says nothing.
pub fn serve(listener: Listener, on_show: impl Fn() + Send + Clone + 'static) -> io::Result<()> {
    std::thread::Builder::new()
        .name("ui-instance".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let stream = match stream {
                    Ok(stream) => stream,
                    Err(e) => {
                        eprintln!("famulus: accept failed: {e}");
                        // Don't spin if the error persists.
                        std::thread::sleep(Duration::from_millis(100));
                        continue;
                    }
                };
                let on_show = on_show.clone();
                // Each on its own thread: one that hangs doesn't hold up the next.
                let spawned = std::thread::Builder::new()
                    .name("ui-instance-client".into())
                    .spawn(move || {
                        let mut lines = LineReader::new(Connection::new(stream));
                        while let Ok(Some(line)) = lines.next_line() {
                            if parse_line(&line).ok().as_ref().and_then(Message::method)
                                == Some(SHOW)
                            {
                                on_show();
                            }
                        }
                    });
                if let Err(e) = spawned {
                    eprintln!("famulus: can't answer a connection: {e}");
                }
            }
        })?;
    Ok(())
}

/// Shows the window, and raises and focuses it where the OS allows. On
/// Wayland, without an activation token, the compositor may only mark it as
/// wanting attention.
pub fn present(window: &slint::Window) {
    use slint::winit_030::{WinitWindowAccessor, winit::window::UserAttentionType};
    if let Err(e) = window.show() {
        eprintln!("famulus: can't show the window: {e}");
        return;
    }
    // None on a backend that isn't winit's, such as the tests'.
    window.with_winit_window(|w| {
        w.set_minimized(false);
        w.focus_window();
        // Ignored where the focus was given.
        w.request_user_attention(Some(UserAttentionType::Informational));
    });
}

#[cfg(test)]
#[path = "instance_tests.rs"]
mod tests;
