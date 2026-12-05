// SPDX-License-Identifier: GPL-3.0-or-later
//! The main thread: the platform loop that owns the tray icon.
//!
//! The tray's menu items aren't `Send`, so they live on the main thread. Other
//! threads post [`ToUi`] messages to it through a [`Mailbox`], whose wake-up is
//! platform-specific: a plain channel on Linux, `PostThreadMessageW` on
//! Windows, the main dispatch queue on macOS.

use crate::core::CoreEvent;
use std::sync::mpsc::{self, Receiver, Sender};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

pub enum ToUi {
    /// The number of supported interfaces changed.
    Count(usize),
    /// A tray menu item was chosen.
    Menu(MenuId),
}

/// Posts messages to the main thread from any thread.
#[derive(Clone)]
pub struct Mailbox {
    tx: Sender<ToUi>,
    wake: imp::Waker,
}

impl Mailbox {
    pub fn post(&self, message: ToUi) {
        if self.tx.send(message).is_ok() {
            self.wake.wake();
        }
    }
}

/// Creates the mailbox. Call on the main thread.
pub fn mailbox() -> (Mailbox, Receiver<ToUi>) {
    let (tx, rx) = mpsc::channel();
    (
        Mailbox {
            tx,
            wake: imp::Waker::for_this_thread(),
        },
        rx,
    )
}

/// Runs the main thread's loop for the rest of the process. The process ends
/// when the core finishes; "Quit" asks it to.
pub fn run(mailbox: Mailbox, inbox: Receiver<ToUi>, with_tray: bool, core: Sender<CoreEvent>) -> ! {
    let forward = mailbox.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
        forward.post(ToUi::Menu(event.id));
    })));
    imp::run(Ui {
        tray: None,
        with_tray,
        inbox,
        core,
    })
}

struct Ui {
    tray: Option<Tray>,
    with_tray: bool,
    inbox: Receiver<ToUi>,
    core: Sender<CoreEvent>,
}

impl Ui {
    /// Creates the tray, if wanted. Failure is one line on stderr, not fatal.
    fn start(&mut self) {
        if !self.with_tray {
            eprintln!("famulusd: running without a tray icon (--no-tray)");
            return;
        }
        match Tray::new() {
            Ok(tray) => self.tray = Some(tray),
            Err(e) => eprintln!("famulusd: no tray icon ({e}); running without one"),
        }
    }

    /// Handles everything posted so far.
    fn drain(&mut self) {
        while let Ok(message) = self.inbox.try_recv() {
            self.handle(message);
        }
    }

    fn handle(&mut self, message: ToUi) {
        match message {
            ToUi::Count(n) => {
                if let Some(tray) = &self.tray {
                    tray.set_count(n);
                }
            }
            ToUi::Menu(id) => {
                let Some(tray) = &self.tray else { return };
                if id == *tray.open.id() {
                    open_ui();
                } else if id == *tray.quit.id() {
                    // The core closes every device, then ends the process.
                    let _ = self.core.send(CoreEvent::Quit);
                }
            }
        }
    }
}

struct Tray {
    icon: TrayIcon,
    count: MenuItem,
    open: MenuItem,
    quit: MenuItem,
}

impl Tray {
    fn new() -> Result<Self, String> {
        let title = MenuItem::new("Famulus", false, None);
        let count = MenuItem::new(count_label(0), false, None);
        let open = MenuItem::new("Open Famulus…", true, None);
        let quit = MenuItem::new("Quit", true, None);
        let separator = PredefinedMenuItem::separator();
        let menu = Menu::with_items(&[&title, &count, &separator, &open, &quit])
            .map_err(|e| e.to_string())?;
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(tooltip(0))
            .with_icon(placeholder_icon())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            icon,
            count,
            open,
            quit,
        })
    }

    fn set_count(&self, n: usize) {
        self.count.set_text(count_label(n));
        let _ = self.icon.set_tooltip(Some(tooltip(n)));
    }
}

fn count_label(n: usize) -> String {
    match n {
        0 => "No devices".into(),
        1 => "1 device".into(),
        n => format!("{n} devices"),
    }
}

fn tooltip(n: usize) -> String {
    format!("Famulus: {}", count_label(n).to_lowercase())
}

/// A 32×32 placeholder: a teal disc with a light ring, on transparency.
fn placeholder_icon() -> Icon {
    const SIZE: u32 = 32;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (dx, dy) = (x as f32 - 15.5, y as f32 - 15.5);
            let r = (dx * dx + dy * dy).sqrt();
            let pixel = if r > 15.0 {
                [0, 0, 0, 0]
            } else if r > 12.0 {
                [0xe0, 0xf2, 0xf1, 0xff]
            } else {
                [0x00, 0x89, 0x7b, 0xff]
            };
            rgba.extend_from_slice(&pixel);
        }
    }
    Icon::from_rgba(rgba, SIZE, SIZE).expect("a valid 32×32 RGBA icon")
}

/// Starts the `famulus` UI that sits next to this binary.
fn open_ui() {
    let ui = std::env::current_exe().ok().and_then(|exe| {
        Some(
            exe.parent()?
                .join(format!("famulus{}", std::env::consts::EXE_SUFFIX)),
        )
    });
    let Some(ui) = ui else { return };
    match std::process::Command::new(&ui).spawn() {
        // Reap it when it exits, so it doesn't linger as a zombie.
        Ok(mut child) => {
            let _ = std::thread::Builder::new()
                .name("ui-wait".into())
                .spawn(move || child.wait());
        }
        Err(e) => eprintln!("famulusd: can't start {}: {e}", ui.display()),
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use super::Ui;

    /// The ksni backend runs its own D-Bus thread, so the main thread only
    /// waits for messages.
    #[derive(Clone)]
    pub struct Waker;

    impl Waker {
        pub fn for_this_thread() -> Self {
            Waker
        }
        pub fn wake(&self) {}
    }

    pub fn run(mut ui: Ui) -> ! {
        ui.start();
        loop {
            match ui.inbox.recv() {
                Ok(message) => {
                    ui.handle(message);
                    ui.drain();
                }
                // Every sender is gone: nothing can reach us again.
                Err(_) => loop {
                    std::thread::park();
                },
            }
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::Ui;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
        TranslateMessage, WM_APP, WM_USER,
    };

    #[derive(Clone)]
    pub struct Waker {
        thread: u32,
    }

    impl Waker {
        pub fn for_this_thread() -> Self {
            // SAFETY: an all-zero MSG is valid; PeekMessageW only fills it in.
            let mut msg: MSG = unsafe { std::mem::zeroed() };
            // SAFETY: `msg` is a valid out-pointer. This call creates the
            // thread's message queue, so posts can't be lost before the loop starts.
            unsafe {
                PeekMessageW(
                    &mut msg,
                    std::ptr::null_mut(),
                    WM_USER,
                    WM_USER,
                    PM_NOREMOVE,
                )
            };
            // SAFETY: no preconditions.
            Waker {
                thread: unsafe { GetCurrentThreadId() },
            }
        }

        pub fn wake(&self) {
            // SAFETY: posting a message with no pointers in it to a thread id.
            unsafe { PostThreadMessageW(self.thread, WM_APP, 0, 0) };
        }
    }

    pub fn run(mut ui: Ui) -> ! {
        ui.start();
        // SAFETY: an all-zero MSG is valid; GetMessageW fills it in.
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        // SAFETY: `msg` is a valid out-pointer; a null window means "any message for this thread".
        while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
            // SAFETY: `msg` was just filled in by GetMessageW.
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            // Thread messages are dropped while a menu's modal loop runs, so
            // the channel is checked after every message, not only on WM_APP.
            ui.drain();
        }
        loop {
            std::thread::park();
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::Ui;
    use dispatch2::DispatchQueue;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    use std::cell::RefCell;

    thread_local! {
        static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    }

    #[derive(Clone)]
    pub struct Waker;

    impl Waker {
        pub fn for_this_thread() -> Self {
            Waker
        }

        pub fn wake(&self) {
            DispatchQueue::main().exec_async(|| {
                UI.with_borrow_mut(|ui| {
                    if let Some(ui) = ui {
                        ui.drain();
                    }
                });
            });
        }
    }

    pub fn run(ui: Ui) -> ! {
        let mtm = MainThreadMarker::new().expect("famulusd's tray runs on the main thread");
        let app = NSApplication::sharedApplication(mtm);
        // A menu-bar item only: no Dock icon, no menu bar of our own.
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        UI.set(Some(ui));
        // Create the status item once the application is running.
        DispatchQueue::main().exec_async(|| {
            UI.with_borrow_mut(|ui| {
                if let Some(ui) = ui {
                    ui.start();
                    ui.drain();
                }
            });
        });
        app.run();
        loop {
            std::thread::park();
        }
    }
}
