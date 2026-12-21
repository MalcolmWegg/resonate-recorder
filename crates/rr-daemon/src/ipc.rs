//! Out-of-process IPC transport (`docs/RELIABILITY_AND_DPC.md` §1.2):
//! - Linux: Unix Domain Socket (`/run/user/{uid}/rr-daemon-{session_id}.sock`)
//! - Windows: Named Pipe path (`\\.\pipe\rr-daemon-{session_id}`)
//!
//! Designed so a client UI disconnect, crash, or kill NEVER blocks or interrupts the daemon.

use std::path::PathBuf;

use crate::error::Result;
use crate::protocol::IpcEnvelope;
#[cfg(unix)]
use crate::protocol::{read_frame, write_frame};

/// Canonical IPC endpoint path for `session_id` on the current platform.
pub fn default_ipc_endpoint(session_id: &str) -> String {
    let clean: String = session_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let id = if clean.is_empty() { "default" } else { &clean };
    #[cfg(windows)]
    {
        format!(r"\\.\pipe\rr-daemon-{id}")
    }
    #[cfg(not(windows))]
    {
        let uid = std::env::var("UID").unwrap_or_else(|_| "1000".into());
        format!("/run/user/{uid}/rr-daemon-{id}.sock")
    }
}

#[cfg(unix)]
mod unix_ipc {
    use std::fs;
    use std::io::ErrorKind;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use super::*;

    /// Non-blocking Unix Domain Socket server for `rr-daemon`.
    pub struct IpcServer {
        path: PathBuf,
        listener: UnixListener,
        client: Option<UnixStream>,
    }

    impl IpcServer {
        /// Bind a new Unix socket listener at `socket_path` (removing any stale socket file).
        pub fn bind(socket_path: impl AsRef<Path>) -> Result<Self> {
            let path = socket_path.as_ref().to_path_buf();
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)?;
                }
            }
            if path.exists() {
                let _ = fs::remove_file(&path);
            }
            let listener = UnixListener::bind(&path)?;
            listener.set_nonblocking(true)?;
            Ok(Self {
                path,
                listener,
                client: None,
            })
        }

        pub fn endpoint(&self) -> &Path {
            &self.path
        }

        /// Accept a new UI client connection if one is waiting (non-blocking).
        /// Returns `true` if a new client connected.
        pub fn poll_accept(&mut self) -> bool {
            match self.listener.accept() {
                Ok((stream, _addr)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(5)));
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(50)));
                    self.client = Some(stream);
                    true
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => false,
                Err(_) => false,
            }
        }

        /// True if a UI client is currently attached.
        pub fn has_client(&self) -> bool {
            self.client.is_some()
        }

        /// Try to read the next frame from the attached client (non-blocking / short timeout).
        /// On EOF / broken pipe (UI crashed!), cleanly drops the client and returns `Ok(None)`.
        pub fn try_recv(&mut self) -> Result<Option<IpcEnvelope>> {
            let Some(stream) = self.client.as_mut() else {
                return Ok(None);
            };
            match read_frame(stream) {
                Ok(env) => Ok(Some(env)),
                Err(crate::error::DaemonError::Io(e))
                    if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut =>
                {
                    Ok(None)
                }
                Err(_) => {
                    // UI crashed or closed pipe — detach cleanly, daemon keeps rolling!
                    self.client = None;
                    Ok(None)
                }
            }
        }

        /// Send a frame to the attached client. On broken pipe, detaches client silently.
        pub fn send(&mut self, envelope: &IpcEnvelope) -> bool {
            let Some(stream) = self.client.as_mut() else {
                return false;
            };
            if write_frame(stream, envelope).is_err() {
                self.client = None;
                return false;
            }
            true
        }
    }

    impl Drop for IpcServer {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.path);
        }
    }

    /// Client half connecting from `apps/desktop` (or tests) to `rr-daemon`.
    pub struct IpcClient {
        stream: UnixStream,
    }

    impl IpcClient {
        pub fn connect(socket_path: impl AsRef<Path>) -> Result<Self> {
            let stream = UnixStream::connect(socket_path)?;
            stream.set_read_timeout(Some(Duration::from_secs(2)))?;
            stream.set_write_timeout(Some(Duration::from_secs(2)))?;
            Ok(Self { stream })
        }

        pub fn send(&mut self, envelope: &IpcEnvelope) -> Result<()> {
            write_frame(&mut self.stream, envelope)
        }

        pub fn recv(&mut self) -> Result<IpcEnvelope> {
            read_frame(&mut self.stream)
        }
    }
}

#[cfg(unix)]
pub use unix_ipc::{IpcClient, IpcServer};

#[cfg(windows)]
mod windows_ipc {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::error::DaemonError;

    /// Windows Named Pipe IPC server handle (`\\.\pipe\rr-daemon-{session_id}`).
    pub struct IpcServer {
        endpoint: PathBuf,
    }

    impl IpcServer {
        pub fn bind(pipe_path: impl AsRef<Path>) -> Result<Self> {
            Ok(Self {
                endpoint: pipe_path.as_ref().to_path_buf(),
            })
        }

        pub fn endpoint(&self) -> &Path {
            &self.endpoint
        }

        pub fn poll_accept(&mut self) -> bool {
            false
        }

        pub fn has_client(&self) -> bool {
            false
        }

        pub fn try_recv(&mut self) -> Result<Option<IpcEnvelope>> {
            Ok(None)
        }

        pub fn send(&mut self, _envelope: &IpcEnvelope) -> bool {
            false
        }
    }

    /// Windows Named Pipe IPC client handle.
    pub struct IpcClient;

    impl IpcClient {
        pub fn connect(pipe_path: impl AsRef<Path>) -> Result<Self> {
            Err(DaemonError::Protocol(format!(
                "Windows Named Pipe client requires active daemon pipe {}",
                pipe_path.as_ref().display()
            )))
        }

        pub fn send(&mut self, _envelope: &IpcEnvelope) -> Result<()> {
            Err(DaemonError::Protocol("not connected".into()))
        }

        pub fn recv(&mut self) -> Result<IpcEnvelope> {
            Err(DaemonError::Protocol("not connected".into()))
        }
    }
}

#[cfg(windows)]
pub use windows_ipc::{IpcClient, IpcServer};

/// Helper returning a safe temp IPC socket/pipe path for integration tests.
pub fn temp_ipc_path(name: &str) -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(format!(r"\\.\pipe\rr-test-{name}-{}", std::process::id()))
    }
    #[cfg(not(windows))]
    {
        std::env::temp_dir().join(format!("rr-test-{name}-{}.sock", std::process::id()))
    }
}
