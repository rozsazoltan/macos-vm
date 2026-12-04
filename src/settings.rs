// SPDX-License-Identifier: AGPL-3.0-or-later
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub vm_root: String,
    #[serde(default)]
    pub runtime: String,
    #[serde(default = "default_true")]
    pub animations: bool,
}

fn default_true() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            vm_root: String::new(),
            runtime: String::new(),
            animations: true,
        }
    }
}

pub fn path(root: &Path) -> PathBuf {
    root.join("settings.json")
}

pub fn load(root: &Path) -> Settings {
    let Ok(text) = fs::read_to_string(path(root)) else {
        return Settings::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save(root: &Path, settings: &Settings) -> Result<()> {
    if !settings.vm_root.trim().is_empty() {
        let root_path = Path::new(&settings.vm_root);
        if !root_path.is_absolute() {
            bail!("VM folder must be an absolute path");
        }
        fs::create_dir_all(root_path)
            .with_context(|| format!("cannot create VM folder {}", root_path.display()))?;
    }
    if !settings.runtime.trim().is_empty() && !Path::new(&settings.runtime).is_dir() {
        bail!("runtime folder does not exist: {}", settings.runtime);
    }
    let text = serde_json::to_string_pretty(settings)?;
    fs::write(path(root), text)?;
    Ok(())
}

pub fn default_vm_root() -> String {
    let home = std::env::var("USERPROFILE")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|dir| dir.display().to_string())
        })
        .unwrap_or_else(|| ".".into());
    Path::new(&home).join("macos-vm").display().to_string()
}

/// A runtime is the folder that holds QEMU, reims-util and the boot files.
pub struct Runtime {
    pub folder: PathBuf,
    pub qemu: PathBuf,
    pub image_tool: PathBuf,
    pub helper: PathBuf,
    pub bios: PathBuf,
    pub boot: PathBuf,
    pub rom: PathBuf,
}

pub fn runtime(folder: &str) -> Result<Runtime> {
    if folder.trim().is_empty() {
        bail!("runtime folder is not set");
    }
    let folder = PathBuf::from(folder);
    if !folder.is_dir() {
        bail!("runtime folder does not exist: {}", folder.display());
    }
    let qemu = folder.join("qemu-system-x86_64.exe");
    let image_tool = folder.join("qemu-img.exe");
    let helper = folder.join("reims-util.exe");
    let boot = folder.join("boot");
    let rom = boot.join("ReimsGraphics.rom");
    for (label, path) in [
        ("qemu-system-x86_64.exe", &qemu),
        ("qemu-img.exe", &image_tool),
        ("reims-util.exe", &helper),
        ("boot/ReimsGraphics.rom", &rom),
    ] {
        if !path.is_file() {
            bail!("runtime is missing {label}: {}", path.display());
        }
    }
    Ok(Runtime {
        bios: folder.join("pc-bios"),
        folder,
        qemu,
        image_tool,
        helper,
        boot,
        rom,
    })
}

/// Recognisable runtime folders, newest first. Never downloads anything.
pub fn detect_runtimes() -> Vec<String> {
    let mut candidates = Vec::new();
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        for manager in ["Manager-Preview", "Manager"] {
            let runtimes = Path::new(&local)
                .join("Weims")
                .join(manager)
                .join("runtimes");
            if let Ok(entries) = fs::read_dir(runtimes) {
                candidates.extend(entries.flatten().map(|entry| entry.path()));
            }
        }
    }
    if let Ok(current) = std::env::current_dir() {
        candidates.push(current.join("runtime"));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("runtime"));
    }
    let mut found: Vec<String> = candidates
        .into_iter()
        .filter(|folder| runtime(&folder.display().to_string()).is_ok())
        .map(|folder| folder.display().to_string())
        .collect();
    found.sort();
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_have_no_root() {
        let settings = Settings::default();
        assert!(settings.vm_root.is_empty());
        assert!(settings.runtime.is_empty());
        assert!(settings.animations);
    }

    #[test]
    fn missing_runtime_is_rejected() {
        assert!(runtime("Z:\\does-not-exist").is_err());
    }
}
