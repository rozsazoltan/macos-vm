// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::config::Config;
use crate::qemu::RunState;
use anyhow::{Context, Result, bail};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Live,
    Capture,
}

pub struct Outcome {
    pub code: i32,
    pub output: String,
}

pub fn wait_for_ssh(port: u16, timeout: Duration) -> Result<()> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_ok() {
            return Ok(());
        }
        sleep(Duration::from_millis(500));
    }
    bail!("SSH did not answer on 127.0.0.1:{port} within {timeout:?}")
}

fn ssh_options(cfg: &Config, state: &RunState, vm_dir: &Path, port_flag: &str) -> Vec<String> {
    let known_hosts = vm_dir.join("known_hosts");
    let mut args = vec![
        port_flag.to_string(),
        state.ssh_port.to_string(),
        "-o".into(),
        "StrictHostKeyChecking=accept-new".into(),
        "-o".into(),
        format!("UserKnownHostsFile={}", known_hosts.display()),
        "-o".into(),
        "ConnectTimeout=10".into(),
        "-o".into(),
        "BatchMode=yes".into(),
    ];
    if let Some(key) = &cfg.ssh_key {
        args.push("-i".into());
        args.push(key.display().to_string());
    }
    args
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GuestShell {
    Posix,
    Cmd,
}

impl GuestShell {
    fn from_config(cfg: &Config) -> Self {
        if cfg.guest_shell == "cmd" {
            Self::Cmd
        } else {
            Self::Posix
        }
    }
}

/// The folder is relative to the guest user's home. `scp` puts it there and
/// both shells can `cd` into it without knowing the user name.
fn remote_dir(cfg: &Config) -> String {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let name: String = cfg
        .name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '-'
            }
        })
        .collect();
    format!("macos-vm/{name}-{stamp}")
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn setup_command(shell: GuestShell, remote: &str) -> String {
    match shell {
        GuestShell::Posix => format!("mkdir -p {}", shell_quote(remote)),
        GuestShell::Cmd => {
            let path = format!("%USERPROFILE%\\{}", remote.replace('/', "\\"));
            format!("if not exist \"{path}\" mkdir \"{path}\"")
        }
    }
}

fn run_command(shell: GuestShell, remote: &str, command: &str) -> String {
    match shell {
        GuestShell::Posix => format!("cd {} && {}", shell_quote(remote), command),
        GuestShell::Cmd => {
            let path = format!("%USERPROFILE%\\{}", remote.replace('/', "\\"));
            format!("cd /d \"{path}\" && {command}")
        }
    }
}

fn finish(mut command: Command, mode: Mode, timeout: Duration) -> Result<Outcome> {
    match mode {
        Mode::Capture => {
            let output = command.output().context("cannot run command")?;
            let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&output.stderr));
            Ok(Outcome {
                code: output.status.code().unwrap_or(1),
                output: text,
            })
        }
        Mode::Live => {
            command
                .stdin(Stdio::null())
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit());
            let mut child = command.spawn().context("cannot run command")?;
            let start = Instant::now();
            loop {
                if let Some(status) = child.try_wait()? {
                    return Ok(Outcome {
                        code: status.code().unwrap_or(1),
                        output: String::new(),
                    });
                }
                if start.elapsed() > timeout {
                    let _ = child.kill();
                    bail!("command timed out after {timeout:?}");
                }
                sleep(Duration::from_millis(200));
            }
        }
    }
}

pub fn run_test(
    cfg: &Config,
    state: &RunState,
    vm_dir: &Path,
    project: &Path,
    command: &str,
    timeout: Duration,
    mode: Mode,
) -> Result<Outcome> {
    if !project.is_dir() {
        bail!("project directory does not exist: {}", project.display());
    }
    if command.trim().is_empty() {
        bail!("test command must not be empty");
    }

    wait_for_ssh(state.ssh_port, Duration::from_secs(600))?;
    let shell = GuestShell::from_config(cfg);
    let remote = remote_dir(cfg);
    let target = format!("{}@127.0.0.1", cfg.ssh_user);
    let options = ssh_options(cfg, state, vm_dir, "-p");

    let mut mkdir = Command::new("ssh");
    mkdir
        .args(&options)
        .arg(&target)
        .arg(setup_command(shell, &remote));
    let made = finish(mkdir, mode, timeout)?;
    if made.code != 0 {
        bail!("cannot create {} on the guest\n{}", remote, made.output);
    }

    let mut scp = Command::new("scp");
    scp.args(ssh_options(cfg, state, vm_dir, "-P"))
        .args(["-r", "-q", "."])
        .arg(format!("{target}:{remote}/"));
    scp.current_dir(project);
    let copied = finish(scp, mode, timeout)?;
    if copied.code != 0 {
        bail!("project injection failed\n{}", copied.output);
    }

    let mut run = Command::new("ssh");
    run.args(&options)
        .arg(&target)
        .arg(run_command(shell, &remote, command));
    finish(run, mode, timeout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posix_commands() {
        assert_eq!(
            setup_command(GuestShell::Posix, "macos-vm/x"),
            "mkdir -p 'macos-vm/x'"
        );
        assert_eq!(
            run_command(GuestShell::Posix, "macos-vm/x", "npm test"),
            "cd 'macos-vm/x' && npm test"
        );
    }

    #[test]
    fn cmd_commands() {
        assert_eq!(
            setup_command(GuestShell::Cmd, "macos-vm/x"),
            "if not exist \"%USERPROFILE%\\macos-vm\\x\" mkdir \"%USERPROFILE%\\macos-vm\\x\""
        );
        assert_eq!(
            run_command(GuestShell::Cmd, "macos-vm/x", "npm test"),
            "cd /d \"%USERPROFILE%\\macos-vm\\x\" && npm test"
        );
    }
}
