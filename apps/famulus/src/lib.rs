// SPDX-License-Identifier: GPL-3.0-or-later
//! The Famulus window: the devices the daemon sees, and a page per device to
//! show and change its settings (spec m2-ui-shell).
//!
//! A background thread holds the connection (`session`), and the view
//! (`view`, `page`) is plain data on the UI thread, where both the session's
//! updates and the user's edits arrive. Nothing polls; when the daemon is
//! down, "Try again" retries. The software renderer is the default;
//! `SLINT_BACKEND=winit-femtovg` picks the other.

pub mod instance;
pub mod page;
pub mod render;
pub mod renderer;
pub mod session;
pub mod view;

use famulus_ipc::Endpoint;
use famulus_model::{DeviceStatus, Group};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use std::cell::RefCell;
use std::rc::Rc;
use view::{Input, Row, View};

slint::include_modules!();

/// Opens the window and runs until it closes; or, when a famulus window is
/// already open, asks it to show itself and returns.
pub fn run() -> Result<(), slint::PlatformError> {
    let endpoint = Endpoint::from_env();
    let ui = endpoint.as_ref().ok().map(Endpoint::for_ui);
    let listener = match ui.as_ref().map(instance::claim) {
        Some(Ok(instance::Claim::Shown)) => return Ok(()),
        Some(Ok(instance::Claim::First(listener))) => Some(listener),
        Some(Err(e)) => {
            eprintln!("famulus: can't listen for other windows, so they'll open too: {e}");
            None
        }
        None => None,
    };
    if let Some(backend) = renderer::default_backend(std::env::var_os("SLINT_BACKEND").as_deref()) {
        slint::BackendSelector::new()
            .backend_name(backend.into())
            .select()?;
    }
    let window = MainWindow::new()?;
    APP.with_borrow(|app| app.models.attach(&window));
    connect_callbacks(&window);
    let listening = listener.is_some();
    if let Some(listener) = listener {
        let weak = window.as_weak();
        let served = instance::serve(listener, move || {
            // Fails only once the window is gone.
            let _ = weak.upgrade_in_event_loop(|window| instance::present(window.window()));
        });
        if let Err(e) = served {
            eprintln!("famulus: can't answer other windows: {e}");
        }
    }
    match endpoint {
        Ok(endpoint) => {
            let weak = window.as_weak();
            let retry_endpoint = endpoint.clone();
            window.on_try_again(move || start_session(weak.clone(), retry_endpoint.clone()));
            start_session(window.as_weak(), endpoint);
        }
        Err(e) => APP.with_borrow_mut(|app| {
            app.view
                .apply(session::Update::Disconnected(format!("No endpoint: {e}")));
            app.view.can_retry = false;
            app.render(&window);
        }),
    }
    // Returns when the window closes, which ends the process.
    let result = window.run();
    // The socket file goes with the window, as famulusd's goes with it.
    #[cfg(unix)]
    if let (true, Some(ui)) = (listening, &ui) {
        let _ = std::fs::remove_file(ui.path());
    }
    #[cfg(not(unix))]
    let _ = (listening, &ui);
    result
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
    models: Models,
}

/// The window's list models, kept for its whole life so that rendering
/// changes only the rows that changed.
#[derive(Default)]
struct Models {
    devices: Rc<VecModel<DeviceRowData>>,
    last_devices: Vec<(DeviceStatus, bool)>,
    tabs: Rc<VecModel<SharedString>>,
    last_tabs: Vec<String>,
    rows: Rc<VecModel<SettingRowData>>,
    last_rows: Vec<Row>,
    /// The device and tab the rows were rendered for.
    last_page: Option<(String, Option<Group>)>,
}

impl Models {
    fn attach(&self, window: &MainWindow) {
        window.set_devices(ModelRc::from(self.devices.clone()));
        window.set_tabs(ModelRc::from(self.tabs.clone()));
        window.set_rows(ModelRc::from(self.rows.clone()));
    }
}

impl App {
    fn send(&self, requests: Vec<session::Request>) {
        if let Some(session) = &self.requests {
            for request in requests {
                session.send(request);
            }
        }
    }

    fn render(&mut self, window: &MainWindow) {
        let view = &self.view;
        window.set_status(view.status.as_str().into());
        window.set_connected(view.connected);
        window.set_can_retry(view.can_retry);

        let devices = view
            .devices
            .iter()
            .map(|d| (d.clone(), view.selected.as_ref() == Some(&d.info.id)))
            .collect();
        let m = &mut self.models;
        render::sync(
            &m.devices,
            &mut m.last_devices,
            devices,
            false,
            |(d, selected)| render::device_row(d, *selected),
        );

        let page = view.page.as_ref();
        window.set_has_page(page.is_some());
        if let (Some(page), Some(header)) = (page, view.header()) {
            let device = view.devices.iter().find(|d| d.info.id == page.device);
            window.set_header(render::header_data(&header, device));
        }
        let tabs = view.tabs();
        let labels = tabs.iter().map(|g| g.label().to_string()).collect();
        render::sync(&m.tabs, &mut m.last_tabs, labels, false, |label| {
            label.as_str().into()
        });
        let tab = view.tab().and_then(|t| tabs.iter().position(|g| *g == t));
        window.set_tab(tab.map_or(0, |i| i as i32));
        let message = match page {
            Some(page) if page.snapshot.is_none() => {
                page.failed.clone().unwrap_or_else(|| "Loading…".into())
            }
            _ => String::new(),
        };
        window.set_page_message(message.into());
        let shown = page.map(|p| (p.device.clone(), view.tab()));
        let fresh = shown != m.last_page;
        m.last_page = shown;
        render::sync(
            &m.rows,
            &mut m.last_rows,
            view.rows(),
            fresh,
            render::row_data,
        );
    }
}

/// Runs `f` on the view, sends what it asks for, and redraws.
fn with_view(window: &Weak<MainWindow>, f: impl FnOnce(&mut View) -> Vec<session::Request>) {
    let Some(window) = window.upgrade() else {
        return;
    };
    APP.with_borrow_mut(|app| {
        let asked = f(&mut app.view);
        app.send(asked);
        app.render(&window);
    });
}

/// A control was used: its input becomes a write.
fn edit(window: &Weak<MainWindow>, setting: SharedString, input: Input) {
    with_view(window, |view| match view.input_value(&setting, input) {
        Some(value) => view.edit(&setting, value),
        None => Vec::new(),
    });
}

fn connect_callbacks(window: &MainWindow) {
    let w = window.as_weak();
    window.on_device_chosen(move |id| with_view(&w, |view| view.select(&id)));
    let w = window.as_weak();
    window.on_tab_chosen(move |index| {
        with_view(&w, |view| {
            let tabs = view.tabs();
            if let Some(group) = usize::try_from(index).ok().and_then(|i| tabs.get(i)) {
                view.select_tab(*group);
            }
            Vec::new()
        })
    });
    let w = window.as_weak();
    window.on_toggled(move |id, on| edit(&w, id, Input::Toggle(on)));
    let w = window.as_weak();
    window.on_chose(move |id, index| {
        if let Ok(index) = usize::try_from(index) {
            edit(&w, id, Input::Choice(index));
        }
    });
    let w = window.as_weak();
    window.on_slid(move |id, at| edit(&w, id, Input::Range(at)));
    let w = window.as_weak();
    window.on_entered(move |id, text| edit(&w, id, Input::Text(text.into())));
    let w = window.as_weak();
    window.on_acted(move |id| edit(&w, id, Input::Action));
}

/// Runs one session on a background thread; its updates are applied on the
/// UI thread. Call on the UI thread.
fn start_session(window: Weak<MainWindow>, endpoint: Endpoint) {
    let (requests, inbox) = session::channel();
    APP.with_borrow_mut(|app| {
        app.view.retrying();
        app.requests = Some(requests);
        if let Some(shown) = window.upgrade() {
            app.render(&shown);
        }
    });
    let spawned = std::thread::Builder::new()
        .name("session".into())
        .spawn(move || {
            session::run(&endpoint, inbox, &mut |update| {
                // Fails only once the window is gone, when there's nothing left to show.
                let _ = window.upgrade_in_event_loop(move |window| {
                    APP.with_borrow_mut(|app| {
                        let asked = app.view.apply(update);
                        app.send(asked);
                        app.render(&window);
                    });
                });
            });
        });
    if let Err(e) = spawned {
        eprintln!("famulus: can't start a session: {e}");
    }
}
