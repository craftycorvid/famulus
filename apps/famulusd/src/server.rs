// SPDX-License-Identifier: GPL-3.0-or-later
//! The IPC server: an accept thread, and a reader and a writer thread per client.
//!
//! All of them block; none of them decides anything. Lines go to the core as
//! events, and the core's replies come back through each client's outbox.

use crate::core::{ClientId, CoreEvent};
use famulus_ipc::{Connection, LineReader, Listener};
use interprocess::local_socket::traits::ListenerExt as _;
use std::io::Write;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

pub fn spawn(listener: Listener, core: Sender<CoreEvent>) -> std::io::Result<()> {
    thread::Builder::new()
        .name("ipc-accept".into())
        .spawn(move || {
            crate::priority::for_this_thread();
            let mut next: ClientId = 0;
            for stream in listener.incoming() {
                let stream = match stream {
                    Ok(stream) => stream,
                    Err(e) => {
                        eprintln!("famulusd: accept failed: {e}");
                        // Don't spin if the error persists (out of file descriptors, say).
                        thread::sleep(Duration::from_millis(100));
                        continue;
                    }
                };
                next += 1;
                if serve(Connection::new(stream), next, &core).is_err() {
                    return; // the core is gone
                }
            }
        })?;
    Ok(())
}

fn serve(conn: Connection, client: ClientId, core: &Sender<CoreEvent>) -> Result<(), ()> {
    let (outbox, lines_out) = mpsc::channel::<String>();
    core.send(CoreEvent::Connected { client, outbox })
        .map_err(drop)?;

    let mut writer = conn.clone();
    let spawned = thread::Builder::new()
        .name(format!("ipc-{client}-out"))
        .spawn(move || {
            // Ends when the core drops the outbox (client gone) or the peer stops reading.
            for line in lines_out {
                if writer.write_all(line.as_bytes()).is_err() {
                    break;
                }
            }
        });
    let core = core.clone();
    let spawned = spawned.and_then(|_| {
        thread::Builder::new()
            .name(format!("ipc-{client}-in"))
            .spawn(move || {
                let mut lines = LineReader::new(conn);
                while let Ok(Some(line)) = lines.next_line() {
                    if core.send(CoreEvent::Line { client, line }).is_err() {
                        return;
                    }
                }
                let _ = core.send(CoreEvent::Disconnected { client });
            })
    });
    if let Err(e) = spawned {
        eprintln!("famulusd: can't serve client {client}: {e}");
    }
    Ok(())
}
