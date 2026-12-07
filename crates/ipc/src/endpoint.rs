// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the daemon listens.

use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// A local socket address: a Unix socket path, or a named pipe path (`\\.\pipe\…`) on Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    path: PathBuf,
    /// The directory Famulus owns and keeps at mode 0700, for default Unix endpoints only.
    private_dir: Option<PathBuf>,
}

impl Endpoint {
    /// Environment variable that overrides the endpoint, for tests and measurements.
    pub const ENV: &'static str = "FAMULUS_SOCKET";

    /// An explicit endpoint. Its directory is used as is.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            private_dir: None,
        }
    }

    /// `$FAMULUS_SOCKET` if set, otherwise the current user's default.
    pub fn from_env() -> io::Result<Self> {
        Self::resolve(std::env::var_os(Self::ENV))
    }

    /// `override_` if it is set and non-empty, otherwise the current user's default.
    pub fn resolve(override_: Option<OsString>) -> io::Result<Self> {
        match override_ {
            Some(path) if !path.is_empty() => Ok(Self::new(path)),
            _ => Self::default_for_user(),
        }
    }

    /// The current user's endpoint:
    /// - Linux: `$XDG_RUNTIME_DIR/famulus/famulusd.sock`
    /// - macOS: `$TMPDIR/famulus/famulusd.sock` (`$TMPDIR` is per user)
    /// - Windows: `\\.\pipe\famulusd-<user SID>`
    pub fn default_for_user() -> io::Result<Self> {
        #[cfg(windows)]
        {
            let sid = crate::transport::current_user_sid()?;
            Ok(Self::new(format!(r"\\.\pipe\famulusd-{sid}")))
        }
        #[cfg(not(windows))]
        {
            let dir = user_base_dir().join("famulus");
            Ok(Self {
                path: dir.join("famulusd.sock"),
                private_dir: Some(dir),
            })
        }
    }

    /// Where the window listens, so a second `famulus` can find the first: this
    /// endpoint with `-ui` appended, under the same rules (the same 0700
    /// directory, or a pipe only this user can open).
    pub fn for_ui(&self) -> Self {
        let mut path = self.path.clone().into_os_string();
        path.push("-ui");
        Self {
            path: PathBuf::from(path),
            private_dir: self.private_dir.clone(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn private_dir(&self) -> Option<&Path> {
        self.private_dir.as_deref()
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn user_base_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        // No runtime dir (rare: no logind session). Fall back to a per-user
        // directory in the shared temp dir; `listen` checks its owner and mode.
        _ => {
            // SAFETY: getuid has no preconditions and cannot fail.
            let uid = unsafe { libc::getuid() };
            std::env::temp_dir().join(format!("famulus-{uid}"))
        }
    }
}

#[cfg(target_os = "macos")]
fn user_base_dir() -> PathBuf {
    std::env::temp_dir()
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.path.display().fmt(f)
    }
}
