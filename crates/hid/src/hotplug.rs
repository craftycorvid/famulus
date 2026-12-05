// SPDX-License-Identifier: GPL-3.0-or-later
//! Event-driven hotplug: one watcher per OS, none of which polls.
//!
//! Each calls `notify` when a HID device may have arrived or left. Watchers
//! live for the rest of the process.

use std::io;

/// Called from the watcher's thread (or, on Windows, a thread-pool thread).
pub type Notify = Box<dyn Fn() + Send + Sync>;

/// Starts watching for HID devices arriving and leaving.
pub fn watch_hotplug(notify: Notify) -> io::Result<()> {
    imp::watch(notify)
}

#[cfg(target_os = "linux")]
mod imp {
    use super::Notify;
    use std::io;
    use std::os::fd::AsRawFd;
    use std::sync::mpsc;

    /// A udev monitor on the `hidraw` subsystem, on its own thread, blocked in
    /// `poll(2)` until the kernel has something to say.
    pub fn watch(notify: Notify) -> io::Result<()> {
        let (ready_tx, ready_rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("hotplug".into())
            .spawn(move || {
                // The udev socket isn't Send, so it is created on the thread that uses it.
                let socket = match udev::MonitorBuilder::new()
                    .and_then(|b| b.match_subsystem("hidraw"))
                    .and_then(|b| b.listen())
                {
                    Ok(socket) => {
                        let _ = ready_tx.send(Ok(()));
                        socket
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                let mut pollfd = libc::pollfd {
                    fd: socket.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                loop {
                    // SAFETY: `pollfd` is a valid, initialized pollfd and we pass a count of 1.
                    let ready = unsafe { libc::poll(&mut pollfd, 1, -1) };
                    if ready < 0 {
                        if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                            continue;
                        }
                        return;
                    }
                    // libudev's monitor socket is non-blocking: drain everything queued.
                    if socket.iter().count() > 0 {
                        notify();
                    }
                }
            })?;
        ready_rx
            .recv()
            .map_err(|_| io::Error::other("hotplug thread exited"))?
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::Notify;
    use objc2_core_foundation::{CFDictionary, CFRetained, CFRunLoop, kCFRunLoopDefaultMode};
    use objc2_io_kit::{
        IOIteratorNext, IONotificationPort, IOObjectRelease, IOServiceAddMatchingNotification,
        IOServiceMatching, io_iterator_t, kIOFirstMatchNotification, kIOMainPortDefault,
        kIOTerminatedNotification,
    };
    use std::ffi::c_void;
    use std::io;
    use std::sync::mpsc;

    /// IOKit service-matching notifications for `IOHIDDevice`, delivered on a
    /// dedicated thread's run loop. Unlike `IOHIDManagerOpen`, this opens no
    /// device, so it can't trigger the Input Monitoring prompt.
    pub fn watch(notify: Notify) -> io::Result<()> {
        let (ready_tx, ready_rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("hotplug".into())
            .spawn(move || match install(notify) {
                Ok(()) => {
                    let _ = ready_tx.send(Ok(()));
                    CFRunLoop::run();
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })?;
        ready_rx
            .recv()
            .map_err(|_| io::Error::other("hotplug thread exited"))?
    }

    fn install(notify: Notify) -> io::Result<()> {
        // SAFETY: kIOMainPortDefault is a constant provided by IOKit.
        let port = IONotificationPort::create(unsafe { kIOMainPortDefault });
        if port.is_null() {
            return Err(io::Error::other("IONotificationPortCreate failed"));
        }
        // SAFETY: `port` is a live notification port that we never destroy.
        let source = unsafe { IONotificationPort::run_loop_source(port) }
            .ok_or_else(|| io::Error::other("no run loop source"))?;
        let run_loop = CFRunLoop::current().ok_or_else(|| io::Error::other("no run loop"))?;
        // SAFETY: kCFRunLoopDefaultMode is a constant provided by CoreFoundation.
        run_loop.add_source(Some(&source), unsafe { kCFRunLoopDefaultMode });

        // Leaked on purpose: the watcher lives as long as the process.
        let context: *mut Notify = Box::into_raw(Box::new(notify));
        for kind in [kIOFirstMatchNotification, kIOTerminatedNotification] {
            // SAFETY: the class name is a NUL-terminated C string.
            let matching = unsafe { IOServiceMatching(c"IOHIDDevice".as_ptr()) }
                .ok_or_else(|| io::Error::other("IOServiceMatching failed"))?;
            // SAFETY: a mutable dictionary is a dictionary; this only changes the static type.
            let matching: CFRetained<CFDictionary> =
                unsafe { CFRetained::cast_unchecked(matching) };
            let mut iterator: io_iterator_t = 0;
            // SAFETY: `port` is live, `kind` is a NUL-terminated notification name,
            // `matching` is consumed by the call, `context` outlives the
            // registration, and `iterator` is a valid out-pointer.
            let result = unsafe {
                IOServiceAddMatchingNotification(
                    port,
                    kind.as_ptr().cast_mut().cast(),
                    Some(matching),
                    Some(on_match),
                    context.cast(),
                    &mut iterator,
                )
            };
            if result != 0 {
                return Err(io::Error::other(format!(
                    "IOServiceAddMatchingNotification: {result:#x}"
                )));
            }
            // The notification is only armed once its iterator has been drained.
            drain(iterator);
        }
        Ok(())
    }

    fn drain(iterator: io_iterator_t) {
        loop {
            let service = IOIteratorNext(iterator);
            if service == 0 {
                break;
            }
            IOObjectRelease(service);
        }
    }

    unsafe extern "C-unwind" fn on_match(context: *mut c_void, iterator: io_iterator_t) {
        drain(iterator);
        // SAFETY: `context` is the leaked `Notify` installed above; it is never freed.
        let notify = unsafe { &*context.cast::<Notify>() };
        notify();
    }
}

#[cfg(windows)]
mod imp {
    use super::Notify;
    use std::ffi::c_void;
    use std::io;
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_NOTIFY_ACTION, CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL,
        CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER,
        CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, CM_Register_Notification, CR_SUCCESS,
        HCMNOTIFICATION,
    };
    use windows_sys::Win32::Devices::HumanInterfaceDevice::GUID_DEVINTERFACE_HID;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;

    /// `CM_Register_Notification` for HID device interfaces. Windows calls back
    /// on a thread-pool thread; no thread of ours waits.
    pub fn watch(notify: Notify) -> io::Result<()> {
        // SAFETY: CM_NOTIFY_FILTER is plain data; all-zero is a valid starting value.
        let mut filter: CM_NOTIFY_FILTER = unsafe { std::mem::zeroed() };
        filter.cbSize = size_of::<CM_NOTIFY_FILTER>() as u32;
        filter.FilterType = CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE;
        filter.u.DeviceInterface.ClassGuid = GUID_DEVINTERFACE_HID;

        // Leaked on purpose, like the registration: both live as long as the process.
        let context: *mut Notify = Box::into_raw(Box::new(notify));
        let mut handle: HCMNOTIFICATION = std::ptr::null_mut();
        // SAFETY: `filter` is initialized, `context` outlives the registration,
        // and `handle` is a valid out-pointer.
        let result = unsafe {
            CM_Register_Notification(&filter, context.cast(), Some(on_change), &mut handle)
        };
        if result != CR_SUCCESS {
            // SAFETY: registration failed, so nothing else refers to `context`.
            drop(unsafe { Box::from_raw(context) });
            return Err(io::Error::other(format!(
                "CM_Register_Notification failed: {result}"
            )));
        }
        Ok(())
    }

    unsafe extern "system" fn on_change(
        _handle: HCMNOTIFICATION,
        context: *const c_void,
        action: CM_NOTIFY_ACTION,
        _data: *const CM_NOTIFY_EVENT_DATA,
        _size: u32,
    ) -> u32 {
        if action == CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL
            || action == CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL
        {
            // SAFETY: `context` is the leaked `Notify` registered above; it is never freed.
            let notify = unsafe { &*context.cast::<Notify>() };
            notify();
        }
        ERROR_SUCCESS
    }
}
