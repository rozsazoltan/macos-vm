// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::config::{Config, parse_forward};
use crate::qmp::Qmp;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DEFAULT_OSK: &str = "ourhardworkbythesewordsguardedpleasedontsteal(c)AppleComputerInc";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunState {
    pub qmp_port: u16,
    pub ssh_port: u16,
    pub log: PathBuf,
    pub pid: u32,
    pub started_at: u64,
}

pub struct Launch {
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

pub fn run_path(config_path: &Path) -> PathBuf {
    crate::config::directory_for_path(config_path).join("state/runtime.json")
}

fn stored_run_path(config_path: &Path) -> PathBuf {
    let shared = run_path(config_path);
    if shared.exists() {
        shared
    } else {
        config_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("run.json")
    }
}

pub fn read_run(config_path: &Path) -> Option<RunState> {
    let text = fs::read_to_string(stored_run_path(config_path)).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_run(config_path: &Path, state: &RunState, cfg: &Config) -> Result<()> {
    let path = run_path(config_path);
    let mut record = serde_json::to_value(state)?;
    record["executable"] = serde_json::to_value(&cfg.qemu)?;
    record["qmp_name"] = serde_json::to_value(&cfg.name)?;
    fs::write(&path, serde_json::to_string_pretty(&record)?)
        .with_context(|| format!("cannot write {}", path.display()))
}

fn connect_run(config_path: &Path, state: &RunState, timeout: Duration) -> Result<Qmp> {
    if !crate::runtime_guard::process_alive(state.pid)? {
        bail!("VM process has stopped");
    }
    let record: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(stored_run_path(config_path))?)?;
    let mut qmp = Qmp::connect(state.qmp_port, timeout)?;
    if let Some(expected) = record["qmp_name"].as_str() {
        let name = qmp.execute("query-name", None)?;
        if name["name"].as_str() != Some(expected) {
            bail!("QMP belongs to another VM; operations locked");
        }
    }
    Ok(qmp)
}

fn discard_failed_launch(child: &mut Child, config_path: &Path) {
    let stopped = match child.kill() {
        Ok(()) => child.wait().is_ok(),
        Err(_) => matches!(child.try_wait(), Ok(Some(_))),
    };
    if stopped {
        let _ = fs::remove_file(run_path(config_path));
    }
}

pub fn free_port() -> Result<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    Ok(listener.local_addr()?.port())
}

fn q(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").replace(',', ",,")
}

pub fn build_launch(cfg: &Config, qmp_port: u16, log: &Path) -> Result<Launch> {
    cfg.validate(false)?;
    let mut args: Vec<String> = vec![
        "-L".into(),
        q(&cfg.bios),
        "-name".into(),
        cfg.name.clone(),
        "-machine".into(),
        "q35,memory-backend=ram,max-ram-below-4g=1G".into(),
        "-object".into(),
        format!(
            "memory-backend-ram,id=ram,size={}M,share=on",
            cfg.memory_mib
        ),
        "-accel".into(),
        "whpx".into(),
        "-m".into(),
        format!("{}M", cfg.memory_mib),
        "-cpu".into(),
        cfg.cpu.clone(),
        "-smp".into(),
        format!("{},sockets=1,cores={},threads=1", cfg.cpus, cfg.cpus),
        "-global".into(),
        "ICH9-LPC.acpi-pci-hotplug-with-bridge-support=off".into(),
        "-global".into(),
        "ICH9-LPC.disable_s3=1".into(),
        "-global".into(),
        "ICH9-LPC.disable_s4=1".into(),
        "-device".into(),
        "pcie-root-port,bus=pcie.0,addr=0x1,slot=1,speed=16,width=32".into(),
        "-device".into(),
        format!("isa-applesmc,osk={DEFAULT_OSK}"),
        "-drive".into(),
        format!(
            "if=pflash,format=raw,readonly=on,file={}",
            q(&cfg.firmware_code)
        ),
        "-drive".into(),
        format!("if=pflash,format=raw,file={}", q(&cfg.firmware_vars)),
        "-smbios".into(),
        "type=2".into(),
        "-device".into(),
        "ich9-ahci,id=sata,addr=0x2".into(),
        "-drive".into(),
        format!(
            "id=opencore,if=none,format=raw,snapshot=on,file={}",
            q(&cfg.opencore)
        ),
        "-device".into(),
        "ide-hd,bus=sata.2,drive=opencore,bootindex=1".into(),
        "-drive".into(),
        format!("id=disk,if=none,format=qcow2,file={}", q(&cfg.disk)),
        "-device".into(),
        "ide-hd,bus=sata.3,drive=disk,rotation_rate=1".into(),
    ];

    let mut netdev = format!(
        "user,id=net0,ipv6=off,hostfwd=tcp:127.0.0.1:{}-:22",
        cfg.ssh_port
    );
    for forward in &cfg.hostfwd {
        let (host, guest) = parse_forward(forward)?;
        netdev.push_str(&format!(",hostfwd=tcp:127.0.0.1:{host}-:{guest}"));
    }
    args.extend([
        "-netdev".into(),
        netdev,
        "-device".into(),
        format!(
            "virtio-net-pci,netdev=net0,id=net0,mac={},addr=0x3",
            cfg.mac
        ),
        "-vga".into(),
        "none".into(),
        "-device".into(),
        format!(
            "reims-graphics-pci,id=gfx,bus=pcie.0,addr=0x4,romfile={},resolution={}",
            q(&cfg.rom),
            cfg.resolution
        ),
        "-device".into(),
        "qemu-xhci,id=xhci,addr=0x5,conditional-intr-mapping=on,p2=7,p3=7".into(),
        "-device".into(),
        "usb-kbd,id=kbd,bus=xhci.0".into(),
        "-device".into(),
        "usb-tablet,id=tablet,bus=xhci.0".into(),
    ]);

    let audio_backend = if cfg.audio && cfg!(windows) {
        "dsound"
    } else {
        "none"
    };
    args.extend([
        "-audiodev".into(),
        format!("{audio_backend},id=snd0"),
        "-audiodev".into(),
        "none,id=sndin".into(),
        "-device".into(),
        "virtio-sound-pci,id=audio,audiodev=snd0,addr=0x7,streams=1".into(),
        "-device".into(),
        "virtio-sound-pci,id=audioin,audiodev=sndin,addr=0x8,streams=1,input-streams=1".into(),
        "-device".into(),
        "ich9-intel-hda,id=hda,addr=0x1b".into(),
        "-device".into(),
        "hda-output,bus=hda.0,audiodev=snd0".into(),
    ]);

    if cfg.recovery_attached {
        let recovery = cfg
            .recovery
            .as_ref()
            .context("recovery_attached requires recovery")?;
        args.extend([
            "-drive".into(),
            format!(
                "id=recovery,if=none,format=raw,snapshot=on,file={}",
                q(recovery)
            ),
            "-device".into(),
            "ide-hd,bus=sata.4,drive=recovery".into(),
        ]);
    }

    args.extend([
        "-display".into(),
        "none".into(),
        "-monitor".into(),
        "none".into(),
        "-serial".into(),
        format!("file:{}", q(log)),
        "-msg".into(),
        "timestamp=on".into(),
        "-qmp".into(),
        format!("tcp:127.0.0.1:{qmp_port},server=on,wait=off"),
    ]);

    let host_path = std::env::var("PATH").unwrap_or_default();
    let mut env = vec![
        (
            "PATH".to_string(),
            format!(
                "{};{};{host_path}",
                cfg.qemu.parent().unwrap_or(Path::new(".")).display(),
                cfg.runtime_bin.display()
            ),
        ),
        ("VK_LOADER_LAYERS_DISABLE".into(), "~implicit~".into()),
        ("REIMS_VGPU_LOG".into(), "info".into()),
        (
            "REIMS_VGPU_WINDOW_BORDERLESS".into(),
            if cfg.borderless { "1" } else { "0" }.into(),
        ),
        (
            "REIMS_VGPU_WINDOW_FREE_POINTER".into(),
            if cfg.free_pointer { "1" } else { "0" }.into(),
        ),
    ];
    for layer in [
        "DISABLE_RTSS_LAYER",
        "DISABLE_VULKAN_OW_OVERLAY_LAYER",
        "DISABLE_VULKAN_OW_OBS_CAPTURE",
        "DISABLE_VK_LAYER_VALVE_steam_overlay_1",
        "DISABLE_VK_LAYER_VALVE_steam_fossilize_1",
        "DISABLE_VULKAN_OBS_CAPTURE",
    ] {
        env.push((layer.into(), "1".into()));
    }

    Ok(Launch { args, env })
}

pub fn start(config_path: &Path, cfg: &Config) -> Result<RunState> {
    cfg.validate(true)?;
    let dir = cfg.directory(config_path);
    let _lock = crate::runtime_guard::lock(&dir)?;
    crate::runtime_guard::require_stopped(&dir)?;
    if let Some(state) = read_run(config_path)
        && Qmp::connect(state.qmp_port, Duration::from_millis(300)).is_ok()
    {
        bail!("this VM is already running");
    }
    fs::create_dir_all(&dir)?;
    let qmp_port = free_port()?;
    let log = dir.join("serial.log");
    let launch = build_launch(cfg, qmp_port, &log)?;

    let qemu_log = dir.join("qemu.log");
    let stdout = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&qemu_log)?;
    let stderr = stdout.try_clone()?;

    let mut command = Command::new(&cfg.qemu);
    command
        .args(&launch.args)
        .env("PATH", launch.env[0].1.clone())
        .env_remove("REIMS_VGPU_WINDOW")
        .env_remove("WEIMS_OSK")
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr));
    for (key, value) in launch.env.iter().skip(1) {
        command.env(key, value);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }

    // Both managers fail closed on an incomplete record if publication fails after spawn.
    fs::write(run_path(config_path), r#"{"launch_pending":true}"#)?;
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = fs::remove_file(run_path(config_path));
            return Err(error).with_context(|| format!("cannot start {}", cfg.qemu.display()));
        }
    };
    let started_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let state = RunState {
        qmp_port,
        ssh_port: cfg.ssh_port,
        log: qemu_log.clone(),
        pid: child.id(),
        started_at,
    };
    if let Err(error) = write_run(config_path, &state, cfg) {
        discard_failed_launch(&mut child, config_path);
        return Err(error);
    }

    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Ok(mut qmp) = connect_run(config_path, &state, Duration::from_millis(300)) {
            let status = qmp.status().unwrap_or_else(|_| "unknown".into());
            if status == "running" || status == "prelaunch" {
                return Ok(state);
            }
        }
        if Instant::now() > deadline {
            let tail = tail_file(&qemu_log, 20);
            discard_failed_launch(&mut child, config_path);
            bail!("QEMU did not answer on QMP. Last log lines:\n{tail}");
        }
        sleep(Duration::from_millis(200));
    }
}

pub fn status(config_path: &Path) -> Option<(RunState, String)> {
    let state = read_run(config_path)?;
    let mut qmp = connect_run(config_path, &state, Duration::from_millis(300)).ok()?;
    let status = qmp.status().ok()?;
    Some((state, status))
}

pub fn stop(config_path: &Path, force: bool) -> Result<String> {
    let _lock = crate::runtime_guard::lock(&crate::config::directory_for_path(config_path))?;
    let state = read_run(config_path)
        .with_context(|| format!("no run state in {}", run_path(config_path).display()))?;
    let mut qmp = connect_run(config_path, &state, Duration::from_secs(2))?;
    if !force {
        qmp.powerdown()?;
        return Ok("shutdown requested; the VM is still running".into());
    }
    qmp.quit()?;

    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if !crate::runtime_guard::process_alive(state.pid)? {
            let _ = fs::remove_file(stored_run_path(config_path));
            return Ok("stopped".into());
        }
        sleep(Duration::from_millis(500));
    }
    bail!("QEMU did not stop")
}

fn tail_file(path: &Path, lines: usize) -> String {
    let Ok(text) = fs::read_to_string(path) else {
        return String::new();
    };
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, DEFAULT_CPU};
    use std::path::PathBuf;

    fn cfg() -> Config {
        Config {
            name: "Test VM".into(),
            cpus: 8,
            memory_mib: 8192,
            resolution: "1920x1080".into(),
            cpu: DEFAULT_CPU.into(),
            mac: "52:54:00:12:34:56".into(),
            ssh_port: 2222,
            ssh_user: "macos".into(),
            ssh_key: None,
            guest_shell: "posix".into(),
            qemu: PathBuf::from(r"C:\vm\qemu.exe"),
            bios: PathBuf::from(r"C:\vm\bios"),
            runtime_bin: PathBuf::from(r"C:\vm\bin"),
            disk: PathBuf::from(r"C:\vm\disk.qcow2"),
            opencore: PathBuf::from(r"C:\vm\OpenCore.img"),
            firmware_code: PathBuf::from(r"C:\vm\code.fd"),
            firmware_vars: PathBuf::from(r"C:\vm\vars.fd"),
            rom: PathBuf::from(r"C:\vm\reims.rom"),
            recovery: None,
            recovery_attached: false,
            borderless: false,
            free_pointer: true,
            audio: false,
            hostfwd: vec!["3000:3000".into()],
        }
    }

    #[test]
    fn launch_contains_required_devices() {
        let launch = build_launch(&cfg(), 4444, Path::new(r"C:\vm\serial.log")).unwrap();
        let line = launch.args.join(" ");
        assert!(line.contains("-accel whpx"));
        assert!(line.contains("isa-applesmc,osk="));
        assert!(line.contains("reims-graphics-pci"));
        assert!(line.contains("resolution=1920x1080"));
        assert!(line.contains("hostfwd=tcp:127.0.0.1:2222-:22"));
        assert!(line.contains("hostfwd=tcp:127.0.0.1:3000-:3000"));
        assert!(line.contains("-qmp tcp:127.0.0.1:4444,server=on,wait=off"));
    }

    #[test]
    fn qemu_paths_are_forward_slashed() {
        assert_eq!(q(Path::new(r"C:\a,b\c")), "C:/a,,b/c");
    }
}
