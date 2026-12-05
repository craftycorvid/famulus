// SPDX-License-Identifier: GPL-3.0-or-later
//! famulus, the Famulus window: the daemon's status and the supported interfaces it sees.
//!
//! A background thread holds the connection and posts each change to the UI
//! thread. Nothing polls; when the daemon is down, "Try again" retries.
//! The software renderer is the default; `SLINT_BACKEND=winit-femtovg` picks the other.

mod renderer;
mod session;
mod view;

use famulus_ipc::Endpoint;
use slint::{ComponentHandle, ModelRc, VecModel, Weak};
use view::View;

// The 1.19 edition only changes how fixed-width cells are measured; nothing here has one.
slint::slint! {
    #[edition = "1.19"]
    import { Button, ListView, VerticalBox, HorizontalBox } from "std-widgets.slint";

    export struct Row {
        name: string,
        detail: string,
    }

    export component MainWindow inherits Window {
        title: "Famulus";
        preferred-width: 560px;
        preferred-height: 380px;
        min-width: 420px;
        min-height: 260px;

        in property <string> status;
        in property <bool> connected;
        in property <bool> can-retry;
        in property <[Row]> devices;
        callback try-again();

        VerticalBox {
            HorizontalBox {
                padding: 0;
                Text {
                    text: root.status;
                    vertical-alignment: center;
                    horizontal-stretch: 1;
                }
                if root.can-retry: Button {
                    text: "Try again";
                    clicked => { root.try-again(); }
                }
            }
            if root.connected && root.devices.length == 0: Text {
                text: "No supported devices.";
                opacity: 0.7;
            }
            ListView {
                vertical-stretch: 1;
                for row in root.devices: VerticalLayout {
                    padding: 6px;
                    Text {
                        text: row.name;
                        font-weight: 600;
                    }
                    Text {
                        text: row.detail;
                        opacity: 0.7;
                    }
                }
            }
        }
    }
}

fn main() -> Result<(), slint::PlatformError> {
    if let Some(backend) = renderer::default_backend(std::env::var_os("SLINT_BACKEND").as_deref()) {
        slint::BackendSelector::new()
            .backend_name(backend.into())
            .select()?;
    }
    let window = MainWindow::new()?;
    match Endpoint::from_env() {
        Ok(endpoint) => {
            let weak = window.as_weak();
            let retry_endpoint = endpoint.clone();
            window.on_try_again(move || start_session(weak.clone(), retry_endpoint.clone()));
            start_session(window.as_weak(), endpoint);
        }
        Err(e) => {
            let mut view = View::default();
            view.apply(session::Update::Disconnected(format!("No endpoint: {e}")));
            view.can_retry = false;
            render(&window, &view);
        }
    }
    // Returns when the window closes, which ends the process.
    window.run()
}

/// Runs one session on a background thread, showing each change.
fn start_session(window: Weak<MainWindow>, endpoint: Endpoint) {
    let spawned = std::thread::Builder::new()
        .name("session".into())
        .spawn(move || {
            let mut view = View::default();
            view.retrying();
            show(&window, &view);
            session::run(&endpoint, &mut |update| {
                view.apply(update);
                show(&window, &view);
            });
        });
    if let Err(e) = spawned {
        eprintln!("famulus: can't start a session: {e}");
    }
}

/// Hands a snapshot of the view to the UI thread.
fn show(window: &Weak<MainWindow>, view: &View) {
    let view = view.clone();
    // Fails only once the window is gone, when there's nothing left to show.
    let _ = window.upgrade_in_event_loop(move |window| render(&window, &view));
}

fn render(window: &MainWindow, view: &View) {
    window.set_status(view.status.clone().into());
    window.set_connected(view.connected);
    window.set_can_retry(view.can_retry);
    let rows: Vec<Row> = view
        .devices
        .iter()
        .map(|d| {
            let (name, detail) = view::row_text(d);
            Row {
                name: name.into(),
                detail: detail.into(),
            }
        })
        .collect();
    window.set_devices(ModelRc::new(VecModel::from(rows)));
}
