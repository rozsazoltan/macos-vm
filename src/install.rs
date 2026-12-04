// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::config;
use crate::settings::{self, Settings};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Serialize)]
pub struct Version {
    pub slug: &'static str,
    pub name: &'static str,
    pub number: &'static str,
    pub tested: bool,
}

/// Online installers supported by reims-util. Only Tahoe was exercised by the
/// original manager; the rest use the same verified helper path.
pub const VERSIONS: &[Version] = &[
    Version {
        slug: "tahoe",
        name: "Tahoe",
        number: "26",
        tested: true,
    },
    Version {
        slug: "sequoia",
        name: "Sequoia",
        number: "15",
        tested: false,
    },
    Version {
        slug: "sonoma",
        name: "Sonoma",
        number: "14",
        tested: false,
    },
    Version {
        slug: "ventura",
        name: "Ventura",
        number: "13",
        tested: false,
    },
    Version {
        slug: "monterey",
        name: "Monterey",
        number: "12",
        tested: false,
    },
    Version {
        slug: "big-sur",
        name: "Big Sur",
        number: "11",
        tested: false,
    },
    Version {
        slug: "catalina",
        name: "Catalina",
        number: "10.15",
        tested: false,
    },
    Version {
        slug: "mojave",
        name: "Mojave",
        number: "10.14",
        tested: false,
    },
    Version {
        slug: "high-sierra",
        name: "High Sierra",
        number: "10.13",
        tested: false,
    },
];

#[derive(Deserialize)]
pub struct InstallRequest {
    pub version: String,
    pub name: String,
    pub disk_gib: Option<u32>,
    pub cpus: Option<u32>,
    pub memory_mib: Option<u32>,
    pub resolution: Option<String>,
}

#[derive(Clone, Default, Serialize)]
pub struct InstallState {
    pub running: bool,
    pub done: bool,
    pub phase: String,
    pub log: Vec<String>,
    pub error: Option<String>,
    pub config: Option<String>,
}

static STATE: OnceLock<Mutex<InstallState>> = OnceLock::new();

fn state() -> &'static Mutex<InstallState> {
    STATE.get_or_init(|| Mutex::new(InstallState::default()))
}

pub fn job() -> InstallState {
    state().lock().map(|job| job.clone()).unwrap_or_default()
}

fn update(phase: impl Into<String>) {
    let phase = phase.into();
    if let Ok(mut job) = state().lock() {
        job.phase = phase.clone();
        push(&mut job, phase);
    }
}

fn push(job: &mut InstallState, line: String) {
    job.log.push(line);
    if job.log.len() > 240 {
        job.log.drain(0..job.log.len() - 240);
    }
}

fn fail(message: String) {
    if let Ok(mut job) = state().lock() {
        job.running = false;
        job.done = true;
        job.error = Some(message.clone());
        push(&mut job, message);
    }
}

pub fn start(root: PathBuf, settings: Settings, request: InstallRequest) -> Result<()> {
    if job().running {
        bail!("an installation is already running");
    }
    validate(&settings, &request)?;
    if let Ok(mut job) = state().lock() {
        *job = InstallState {
            running: true,
            phase: "Preparing".into(),
            ..InstallState::default()
        };
    }
    let rx = VERSIONS
        .iter()
        .find(|version| version.slug == request.version)
        .cloned()
        .context("unknown macOS version")?;
    std::thread::spawn(move || match install(&root, &settings, &request, &rx) {
        Ok(config) => {
            if let Ok(mut job) = state().lock() {
                job.running = false;
                job.done = true;
                job.phase = "Ready".into();
                job.config = Some(config);
                push(&mut job, "Installation finished.".into());
            }
        }
        Err(error) => fail(format!("{error:#}")),
    });
    Ok(())
}

fn validate(settings: &Settings, request: &InstallRequest) -> Result<()> {
    if settings.vm_root.trim().is_empty() {
        bail!("set the VM folder in Settings first");
    }
    let name = request.name.trim();
    if name.is_empty() || name.len() > 48 {
        bail!("VM name must be 1-48 characters");
    }
    let mut chars = name.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        || !chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("VM name must start with a letter or digit and use letters, digits, - or _");
    }
    let disk = request.disk_gib.unwrap_or(200);
    if !(64..=2048).contains(&disk) {
        bail!("disk size must be 64-2048 GiB");
    }
    let destination = Path::new(settings.vm_root.trim()).join(name);
    if destination.exists() {
        bail!("{} already exists", destination.display());
    }
    settings::runtime(&settings.runtime)?;
    Ok(())
}

fn install(
    root: &Path,
    settings: &Settings,
    request: &InstallRequest,
    version: &Version,
) -> Result<String> {
    let runtime = settings::runtime(&settings.runtime)?;
    let destination = Path::new(settings.vm_root.trim()).join(request.name.trim());
    let staging = destination.with_extension(format!("preparing-{}-{}", std::process::id(), now()));
    fs::create_dir_all(staging.join("disks"))?;
    fs::create_dir_all(staging.join("firmware"))?;
    fs::create_dir_all(staging.join("state"))?;
    let cache = root.join("cache");
    fs::create_dir_all(&cache)?;
    let env = [
        (
            "PATH".to_string(),
            format!(
                "{};{}",
                runtime.folder.display(),
                std::env::var("PATH").unwrap_or_default()
            ),
        ),
        ("XDG_CACHE_HOME".to_string(), cache.display().to_string()),
    ];

    let result = (|| -> Result<String> {
        update("Creating the Mac identity and OpenCore image");
        let opencore = staging.join("firmware").join("OpenCore.img");
        let mut args = vec![
            "--json".to_string(),
            "opencore".to_string(),
            "-o".to_string(),
            opencore.display().to_string(),
            "--show-picker".to_string(),
            "--text-picker".to_string(),
            "--disable-sip".to_string(),
        ];
        for kext in ["Graft.kext", "ReimsGraphics.kext", "RgfxGate.kext"] {
            args.push("--add-kext".to_string());
            args.push(format!("{},20.0.0", runtime.boot.join(kext).display()));
        }
        run_helper(&runtime.helper, &args, &env)?;

        update(format!(
            "Downloading macOS {} recovery from Apple",
            version.name
        ));
        let recovery_dir = staging.join("recovery");
        fs::create_dir_all(&recovery_dir)?;
        let output = run_helper(
            &runtime.helper,
            &[
                "--json".to_string(),
                "online-installer".to_string(),
                version.slug.to_string(),
                "-o".to_string(),
                recovery_dir.display().to_string(),
            ],
            &env,
        )?;
        let image = image_from_output(&output).context("reims-util returned no recovery image")?;
        let image = PathBuf::from(image);
        if !image.is_file() {
            bail!("recovery image is missing: {}", image.display());
        }

        update("Expanding the recovery image");
        let base = staging.join("disks").join("BaseSystem.img");
        let partial = base.with_extension("img.partial");
        let format = if image
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("dmg"))
        {
            "dmg"
        } else {
            "raw"
        };
        run_tool(
            &runtime.image_tool,
            &[
                "convert".to_string(),
                "-f".to_string(),
                format.to_string(),
                "-O".to_string(),
                "raw".to_string(),
                image.display().to_string(),
                partial.display().to_string(),
            ],
            &env,
        )?;
        validate_boot_image(&partial)?;
        fs::rename(&partial, &base)?;

        update("Creating the system disk");
        let disk = staging.join("disks").join("current.qcow2");
        let size = format!("{}G", request.disk_gib.unwrap_or(200));
        run_tool(
            &runtime.image_tool,
            &[
                "create".to_string(),
                "-f".to_string(),
                "qcow2".to_string(),
                disk.display().to_string(),
                size,
            ],
            &env,
        )?;

        update("Writing the VM profile");
        let rom = staging.join("firmware").join("ReimsGraphics.rom");
        fs::copy(&runtime.rom, &rom)?;
        for name in ["OVMF_CODE.fd", "OVMF_VARS.fd"] {
            if !staging.join("firmware").join(name).is_file() {
                bail!("reims-util did not create {name}");
            }
        }
        let mut cfg = config::template(&staging, request.name.trim());
        cfg.cpus = request.cpus.unwrap_or(8);
        cfg.memory_mib = request.memory_mib.unwrap_or(8192);
        cfg.resolution = request
            .resolution
            .clone()
            .unwrap_or_else(|| "1920x1080".into());
        cfg.qemu = runtime.qemu.clone();
        cfg.bios = runtime.bios.clone();
        cfg.runtime_bin = runtime.folder.clone();
        cfg.disk = destination.join("disks").join("current.qcow2");
        cfg.opencore = destination.join("firmware").join("OpenCore.img");
        cfg.firmware_code = destination.join("firmware").join("OVMF_CODE.fd");
        cfg.firmware_vars = destination.join("firmware").join("OVMF_VARS.fd");
        cfg.rom = destination.join("firmware").join("ReimsGraphics.rom");
        cfg.recovery = Some(destination.join("disks").join("BaseSystem.img"));
        cfg.recovery_attached = true;
        cfg.ssh_port = free_port();
        cfg.mac = config::generate_mac();
        cfg.validate(false)?;
        cfg.save_new(&staging.join("state").join("config.json"))?;
        fs::rename(&staging, &destination)?;
        settings::save_engine(root, &runtime.qemu, &runtime.folder, &runtime.bios)?;
        Ok(destination
            .join("state")
            .join("config.json")
            .display()
            .to_string())
    })();

    if result.is_err() {
        let _ = fs::write(
            staging.join("PREPARATION-INCOMPLETE.txt"),
            "Preparation did not complete. Inspect this folder before removing it.",
        );
    }
    result
}

fn image_from_output(text: &str) -> Option<String> {
    text.lines().rev().find_map(|line| {
        let value: Value = serde_json::from_str(line).ok()?;
        value
            .get("result")
            .and_then(|result| result.get("image"))
            .and_then(Value::as_str)
            .map(ToString::to_string)
    })
}

fn run_helper(helper: &Path, args: &[String], env: &[(String, String)]) -> Result<String> {
    let output = command(helper, args, env)?;
    if !output.status.success() {
        bail!("reims-util failed: {}", last_lines(&output));
    }
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    for line in text.lines() {
        if let Ok(value) = serde_json::from_str::<Value>(line)
            && let Some(message) = value.get("message").and_then(Value::as_str)
        {
            update(message);
        }
    }
    Ok(text)
}

fn run_tool(tool: &Path, args: &[String], env: &[(String, String)]) -> Result<()> {
    let output = command(tool, args, env)?;
    if !output.status.success() {
        bail!("{} failed: {}", tool.display(), last_lines(&output));
    }
    Ok(())
}

fn command(tool: &Path, args: &[String], env: &[(String, String)]) -> Result<Output> {
    let mut command = Command::new(tool);
    command.args(args);
    for (key, value) in env {
        command.env(key, value);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
        .output()
        .with_context(|| format!("cannot run {}", tool.display()))
}

fn last_lines(output: &Output) -> String {
    let text = String::from_utf8_lossy(&output.stderr);
    let text = if text.trim().is_empty() {
        String::from_utf8_lossy(&output.stdout)
    } else {
        text
    };
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(6)..].join("\n")
}

fn validate_boot_image(path: &Path) -> Result<()> {
    use std::io::Read;
    let mut file = fs::File::open(path)?;
    let mut header = [0u8; 4096];
    let count = file.read(&mut header)?;
    let header = &header[..count];
    let mbr = header.len() > 512 && header[510] == 0x55 && header[511] == 0xaa;
    let apple_map = header.len() > 512 && header[0] == b'E' && header[1] == b'R';
    let hfs = header.len() > 1026
        && header[1024] == b'H'
        && (header[1025] == b'+' || header[1025] == b'X');
    let apfs = header.len() > 36 && &header[32..36] == b"NXSB";
    if !mbr && !apple_map && !hfs && !apfs {
        bail!("the recovery image has no macOS partition table or filesystem header");
    }
    Ok(())
}

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .ok()
        .and_then(|listener| listener.local_addr().ok())
        .map(|address| address.port())
        .unwrap_or(2222)
}

fn now() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_unique() {
        let mut slugs: Vec<&str> = VERSIONS.iter().map(|version| version.slug).collect();
        slugs.sort();
        slugs.dedup();
        assert_eq!(slugs.len(), VERSIONS.len());
    }

    #[test]
    fn validates_names_and_disk() {
        let mut settings = Settings {
            vm_root: std::env::temp_dir().display().to_string(),
            runtime: String::new(),
            animations: true,
        };
        let request = InstallRequest {
            version: "tahoe".into(),
            name: "bad name".into(),
            disk_gib: Some(200),
            cpus: None,
            memory_mib: None,
            resolution: None,
        };
        assert!(validate(&settings, &request).is_err());
        let request = InstallRequest {
            name: "macOS-Test_1".into(),
            disk_gib: Some(32),
            ..request
        };
        assert!(validate(&settings, &request).is_err());
        settings.runtime = String::new();
        let request = InstallRequest {
            disk_gib: Some(200),
            ..request
        };
        assert!(validate(&settings, &request).is_err());
    }

    #[test]
    fn parses_helper_image() {
        let text = "{\"event\":\"progress\",\"message\":\"x\"}\n{\"event\":\"done\",\"result\":{\"image\":\"C:\\\\x\\\\BaseSystem.dmg\"}}";
        assert_eq!(
            image_from_output(text).as_deref(),
            Some(r"C:\x\BaseSystem.dmg")
        );
    }
}
