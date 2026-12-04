// SPDX-License-Identifier: AGPL-3.0-or-later
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::path::Path;

fn reject_link(path: &Path) -> Result<()> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).context("cannot verify VM state path"),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            bail!("VM state paths must not be reparse points");
        }
    }
    if metadata.file_type().is_symlink() {
        bail!("VM state paths must not be symbolic links");
    }
    Ok(())
}

/// Shares the original manager's startup lock, including Windows sharing rules.
pub fn lock(directory: &Path) -> Result<File> {
    let state = directory.join("state");
    reject_link(&state)?;
    fs::create_dir_all(&state)?;
    let expected = directory.canonicalize()?.join("state");
    if state.canonicalize()? != expected {
        bail!("VM state directory must not redirect outside the VM folder");
    }
    let path = state.join("manager-launch.lock");
    reject_link(&path)?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    let file = options
        .open(&path)
        .context("VM launch lock is held or unavailable")?;
    #[cfg(not(windows))]
    file.try_lock()
        .context("VM launch lock is held or unavailable")?;
    Ok(file)
}

/// Failed QMP access does not prove that the process released its writable disks.
pub fn require_stopped(directory: &Path) -> Result<()> {
    for path in [
        directory.join("state/runtime.json"),
        directory.join("state/run.json"),
        directory.join("run.json"),
    ] {
        reject_link(&path)?;
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(error).context("cannot verify VM runtime; operations locked"),
        };
        let record: Value =
            serde_json::from_str(&text).context("invalid VM runtime; operations locked")?;
        let pid = record
            .get("pid")
            .and_then(Value::as_u64)
            .and_then(|pid| u32::try_from(pid).ok())
            .filter(|pid| *pid != 0)
            .context("invalid VM runtime process; operations locked")?;
        if process_alive(pid)? {
            bail!(
                "VM process is still running; stop it in its owning manager before editing or starting"
            );
        }
    }
    Ok(())
}

#[cfg(windows)]
pub fn process_alive(pid: u32) -> Result<bool> {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn GetExitCodeProcess(process: *mut c_void, code: *mut u32) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    // A reused PID is deliberately treated as busy rather than risking a second disk writer.
    unsafe {
        let process = OpenProcess(0x1000, 0, pid);
        if process.is_null() {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(87) {
                return Ok(false);
            }
            return Err(error).context("cannot inspect VM process; operations locked");
        }
        let mut code = 0;
        let result = GetExitCodeProcess(process, &mut code);
        let error = std::io::Error::last_os_error();
        CloseHandle(process);
        if result == 0 {
            return Err(error).context("cannot inspect VM process; operations locked");
        }
        Ok(code == 259)
    }
}

#[cfg(not(windows))]
pub fn process_alive(_pid: u32) -> Result<bool> {
    bail!("cannot inspect recorded VM processes on this platform; operations locked")
}
