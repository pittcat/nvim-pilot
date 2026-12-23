//! Minimal Unix PTY target helper for live-capture tests.
//!
//! The production terminal backend was retired; this test helper allocates a
//! real pseudo-terminal with libc so typed keys reach a disposable Neovim.

#![cfg(unix)]

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::find_binary;

pub struct PtyTarget {
    writer: Arc<Mutex<File>>,
    child: Child,
    pub socket: String,
}

impl Drop for PtyTarget {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn start_pty_target(
    dir: &Path,
    name: &str,
) -> Result<PtyTarget, Box<dyn std::error::Error>> {
    let socket = dir.join(format!("{name}.sock"));
    let socket_text = socket.display().to_string();
    let repo = env!("CARGO_MANIFEST_DIR");
    let rtp = format!("lua vim.opt.rtp:append('{repo}')");
    let mut master: RawFd = 0;
    let mut slave: RawFd = 0;
    let size = libc::winsize {
        ws_row: 24,
        ws_col: 80,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let result = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &size,
        )
    };
    if result != 0 {
        return Err(format!("openpty failed: {}", std::io::Error::last_os_error()).into());
    }
    let duplicate = |fd: RawFd| -> Result<Stdio, std::io::Error> {
        let copy = unsafe { libc::dup(fd) };
        if copy < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Stdio::from(unsafe { File::from_raw_fd(copy) }))
    };
    let stdin = duplicate(slave)?;
    let stdout = duplicate(slave)?;
    let stderr = duplicate(slave)?;
    let mut command = Command::new(find_binary("nvim"));
    command
        .args([
            "--clean",
            "-u",
            "NONE",
            "--listen",
            &socket_text,
            "--cmd",
            &rtp,
        ])
        .env("TERM", "xterm-256color")
        .stdin(stdin)
        .stdout(stdout)
        .stderr(stderr);
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            #[allow(clippy::cast_lossless)]
            if libc::ioctl(0, libc::TIOCSCTTY as libc::c_ulong, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = command.spawn()?;
    unsafe {
        libc::close(slave);
    }
    let master_file = unsafe { File::from_raw_fd(master) };
    let mut reader = master_file.try_clone()?;
    std::thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        while let Ok(read) = reader.read(&mut buffer) {
            if read == 0 {
                break;
            }
        }
    });
    let started = Instant::now();
    loop {
        if std::os::unix::net::UnixStream::connect(&socket).is_ok() {
            break;
        }
        if started.elapsed() > Duration::from_secs(10) {
            return Err(format!("pty nvim did not listen on {socket_text}").into());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    std::thread::sleep(Duration::from_millis(250));
    Ok(PtyTarget {
        writer: Arc::new(Mutex::new(master_file)),
        child,
        socket: socket_text,
    })
}

impl PtyTarget {
    pub fn type_bytes(&mut self, bytes: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
        let mut writer = self
            .writer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        writer.write_all(bytes)?;
        writer.flush()?;
        Ok(())
    }

    pub fn key(&mut self, key: &str) -> Result<(), Box<dyn std::error::Error>> {
        let bytes: Vec<u8> = match key {
            "<C-x>" => vec![0x18],
            "<C-y>" => vec![0x19],
            "<Esc>" => vec![0x1b],
            "<CR>" => vec![0x0d],
            other => other.as_bytes().to_vec(),
        };
        self.type_bytes(&bytes)
    }
}
