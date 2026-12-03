//! Single-instance guard using a per-user Unix domain socket.
//!
//! When a second `rustfx` process starts, it signals the running instance to
//! show/focus its window and exits immediately instead of creating duplicate
//! PipeWire sinks and tray icons.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crate::presets::config_dir;

const SHOW_CMD: &[u8] = b"SHOW\n";

pub struct SingleInstance {
    socket_path: PathBuf,
    rx: mpsc::Receiver<()>,
}

impl SingleInstance {
    /// Attempts to claim the single-instance socket.
    ///
    /// Returns `Ok(Some(guard))` if this process is the primary instance,
    /// `Ok(None)` if an existing instance was already running and has been
    /// signaled to show its window, or `Err` if binding failed unexpectedly.
    pub fn acquire() -> Result<Option<Self>, String> {
        let socket_path = instance_socket_path();
        Self::acquire_at(socket_path)
    }

    pub(crate) fn acquire_at(socket_path: PathBuf) -> Result<Option<Self>, String> {
        if let Some(parent) = socket_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("IPC dir error: {e}"))?;
        }

        if let Ok(mut stream) = UnixStream::connect(&socket_path) {
            let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
            let _ = stream.write_all(SHOW_CMD);
            let _ = stream.flush();
            return Ok(None);
        }

        // Remove stale socket left behind by an unclean exit (e.g. SIGKILL).
        let _ = fs::remove_file(&socket_path);

        let listener = match UnixListener::bind(&socket_path) {
            Ok(l) => l,
            Err(err) => {
                // Race with another process starting at the exact same moment: try signaling it.
                if let Ok(mut stream) = UnixStream::connect(&socket_path) {
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                    let _ = stream.write_all(SHOW_CMD);
                    return Ok(None);
                }
                return Err(format!("Failed to bind instance socket: {err}"));
            }
        };

        let (tx, rx) = mpsc::channel();
        let _ = thread::Builder::new()
            .name("rustfx-ipc".into())
            .spawn(move || {
                for conn in listener.incoming().flatten() {
                    let mut conn = conn;
                    let _ = conn.set_read_timeout(Some(Duration::from_millis(200)));
                    let mut buf = [0u8; 16];
                    if let Ok(n) = conn.read(&mut buf)
                        && buf[..n].starts_with(b"SHOW")
                        && tx.send(()).is_err()
                    {
                        break;
                    }
                }
            });

        Ok(Some(Self { socket_path, rx }))
    }

    pub fn try_recv_show(&self) -> bool {
        let mut received = false;
        while self.rx.try_recv().is_ok() {
            received = true;
        }
        received
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket_path);
    }
}

fn instance_socket_path() -> PathBuf {
    if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR")
        && !runtime_dir.is_empty()
    {
        return PathBuf::from(runtime_dir).join("rustfx.sock");
    }
    config_dir().join("rustfx.sock")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_instance_signals_primary_and_exits() {
        let path =
            std::env::temp_dir().join(format!("rustfx-ipc-test-{}.sock", std::process::id()));
        let _ = fs::remove_file(&path);

        let primary = SingleInstance::acquire_at(path.clone())
            .expect("primary bind")
            .expect("should become primary");

        let secondary = SingleInstance::acquire_at(path.clone()).expect("secondary check");
        assert!(secondary.is_none(), "second instance must not start");

        // Wait briefly for the IPC thread to deliver the SHOW notification.
        let mut got_show = false;
        for _ in 0..20 {
            if primary.try_recv_show() {
                got_show = true;
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(got_show, "primary must receive SHOW signal from secondary");

        drop(primary);
        assert!(!path.exists(), "socket file should be removed on Drop");
    }
}
