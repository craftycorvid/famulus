// SPDX-License-Identifier: GPL-3.0-or-later
//! The local-socket transport: Unix sockets, or named pipes on Windows.

use crate::endpoint::Endpoint;
use interprocess::local_socket::{GenericFilePath, ListenerOptions, ToFsName, traits::Stream as _};
use std::io::{self, ErrorKind, Read, Write};
use std::sync::Arc;

pub use interprocess::local_socket::{Listener, Stream};

/// A connection that one thread can read while another writes.
///
/// `&Stream` implements `Read` and `Write`; Windows pipes are opened in
/// overlapped mode, so a blocked read doesn't stall a write on the same pipe.
#[derive(Clone)]
pub struct Connection(Arc<Stream>);

impl Connection {
    pub fn new(stream: Stream) -> Self {
        Self(Arc::new(stream))
    }
}

impl Read for Connection {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (&*self.0).read(buf)
    }
}

impl Write for Connection {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (&*self.0).write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        (&*self.0).flush()
    }
}

/// Connects to the daemon at `endpoint`.
pub fn connect(endpoint: &Endpoint) -> io::Result<Stream> {
    Stream::connect(endpoint.path().to_fs_name::<GenericFilePath>()?)
}

/// Starts listening at `endpoint`.
///
/// Fails with [`ErrorKind::AddrInUse`] if a daemon already answers there. A
/// stale Unix socket file left by a crashed daemon is replaced.
pub fn listen(endpoint: &Endpoint) -> io::Result<Listener> {
    if connect(endpoint).is_ok() {
        return Err(io::Error::new(
            ErrorKind::AddrInUse,
            format!("famulusd is already running at {endpoint}"),
        ));
    }
    #[cfg(unix)]
    if let Some(dir) = endpoint.private_dir() {
        ensure_private_dir(dir)?;
    }
    let options = ListenerOptions::new()
        .name(endpoint.path().to_fs_name::<GenericFilePath>()?)
        .try_overwrite(true)
        .reclaim_name(true);
    #[cfg(windows)]
    let options = {
        use interprocess::os::windows::local_socket::ListenerOptionsExt;
        options.security_descriptor(owner_only_descriptor()?)
    };
    options.create_sync()
}

/// Creates `dir` with mode 0700, or checks that an existing one belongs to us
/// and tightens its mode.
#[cfg(unix)]
fn ensure_private_dir(dir: &std::path::Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let meta = std::fs::symlink_metadata(dir)?;
    // SAFETY: getuid has no preconditions and cannot fail.
    let uid = unsafe { libc::getuid() };
    if !meta.is_dir() || meta.uid() != uid {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            format!(
                "{} is not a directory owned by the current user",
                dir.display()
            ),
        ));
    }
    if meta.mode() & 0o077 != 0 {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// A descriptor whose DACL lets only the current user open the pipe.
#[cfg(windows)]
fn owner_only_descriptor()
-> io::Result<interprocess::os::windows::security_descriptor::SecurityDescriptor> {
    use interprocess::os::windows::security_descriptor::SecurityDescriptor;
    let sddl = format!("D:P(A;;GA;;;{})", current_user_sid()?);
    let wide = widestring::U16CString::from_str(&sddl)
        .map_err(|e| io::Error::new(ErrorKind::InvalidInput, e))?;
    SecurityDescriptor::deserialize(&wide)
}

/// The current user's SID in string form (`S-1-5-21-…`).
#[cfg(windows)]
pub(crate) fn current_user_sid() -> io::Result<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no closing;
    // `token` is a valid out-pointer.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // TOKEN_USER holds pointers, so the buffer must be pointer-aligned: use u64s.
    let mut buf = vec![0u64; 64];
    let mut len = 0u32;
    // SAFETY: `token` is open with TOKEN_QUERY; the buffer is writable for the
    // size we pass, and `len` is a valid out-pointer.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast(),
            (buf.len() * 8) as u32,
            &mut len,
        )
    };
    // SAFETY: `token` came from OpenProcessToken and is closed exactly once.
    unsafe { CloseHandle(token) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: on success the buffer starts with a TOKEN_USER, suitably aligned.
    let sid = unsafe { (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let mut wide: *mut u16 = std::ptr::null_mut();
    // SAFETY: `sid` points into `buf`, which is alive; `wide` is a valid out-pointer.
    if unsafe { ConvertSidToStringSidW(sid, &mut wide) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: ConvertSidToStringSidW returned a NUL-terminated string that we
    // own until LocalFree, which is called exactly once after copying it.
    let text = unsafe {
        let len = (0..).take_while(|&i| *wide.add(i) != 0).count();
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(wide, len));
        LocalFree(wide.cast());
        text
    };
    Ok(text)
}
