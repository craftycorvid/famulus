// SPDX-License-Identifier: GPL-3.0-or-later
//! The Famulus window: the daemon's status and the devices it sees.
//!
//! A background thread holds the connection and posts each change to the UI
//! thread. Nothing polls; when the daemon is down, "Try again" retries.
//! The software renderer is the default; `SLINT_BACKEND=winit-femtovg` picks the other.

pub mod page;
pub mod renderer;
pub mod session;
pub mod view;

use famulus_ipc::Endpoint;
use slint::{ComponentHandle, ModelRc, VecModel, Weak};
use std::cell::RefCell;
use view::View;

slint::include_modules!();

/// Opens the window and runs until it closes.
pub fn run() -> Result<(), slint::PlatformError> {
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

thread_local! {
    /// The window's state. It lives on the UI thread, where the user's edits
    /// and the session's updates both arrive.
    static APP: RefCell<App> = RefCell::new(App::default());
}

#[derive(Default)]
struct App {
    view: View,
    /// Where the current session takes requests; replaced by "Try again".
    requests: Option<session::Requests>,
}

impl App {
    fn send(&self, requests: Vec<session::Request>) {
        if let Some(session) = &self.requests {
            for request in requests {
                session.send(request);
            }
        }
    }
}

/// Runs one session on a background thread; its updates are applied on the
/// UI thread. Call on the UI thread.
fn start_session(window: Weak<MainWindow>, endpoint: Endpoint) {
    let (requests, inbox) = session::channel();
    APP.with_borrow_mut(|app| {
        app.view.retrying();
        app.requests = Some(requests);
    });
    if let Some(shown) = window.upgrade() {
        APP.with_borrow(|app| render(&shown, &app.view));
    }
    let spawned = std::thread::Builder::new()
        .name("session".into())
        .spawn(move || {
            session::run(&endpoint, inbox, &mut |update| {
                // Fails only once the window is gone, when there's nothing left to show.
                let _ = window.upgrade_in_event_loop(move |window| {
                    APP.with_borrow_mut(|app| {
                        let asked = app.view.apply(update);
                        app.send(asked);
                        render(&window, &app.view);
                    });
                });
            });
        });
    if let Err(e) = spawned {
        eprintln!("famulus: can't start a session: {e}");
    }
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
