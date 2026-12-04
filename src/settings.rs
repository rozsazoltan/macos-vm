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
    let mut settings = settings.clone();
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
    if !settings.vm_root.trim().is_empty() && !settings.runtime.trim().is_empty() {
        settings.runtime =
            copy_runtime(Path::new(&settings.runtime), Path::new(&settings.vm_root))?
                .display()
                .to_string();
    }
    if !settings.runtime.trim().is_empty() {
        save_engine(
            root,
            &Path::new(&settings.runtime).join("qemu-system-x86_64.exe"),
            Path::new(&settings.runtime),
            &Path::new(&settings.runtime).join("pc-bios"),
        )?;
    }
    write_json(&path(root), &settings)?;
    Ok(())
}
pub fn engine_path(root: &Path) -> PathBuf {
    root.join("engine.json")
}
fn read_engine(root: &Path) -> Result<Option<serde_json::Map<String, serde_json::Value>>> {
    let path = engine_path(root);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let value: serde_json::Value = serde_json::from_str(&text)
        .with_context(|| format!("invalid engine config {}", path.display()))?;
    Ok(Some(
        value
            .as_object()
            .context("engine config must be an object")?
            .clone(),
    ))
}
fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Ok(metadata) = fs::symlink_metadata(path) {
        if metadata.file_type().is_symlink() {
            bail!("refusing to overwrite symbolic link {}", path.display());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                bail!("refusing to overwrite reparse point {}", path.display());
            }
        }
    }
    fs::write(path, serde_json::to_vec_pretty(value)?)?;
    Ok(())
}
pub fn save_engine(root: &Path, qemu: &Path, runtime_bin: &Path, bios: &Path) -> Result<()> {
    let path = engine_path(root);
    let mut engine = read_engine(root)?.unwrap_or_default();
    engine.insert("Qemu".into(), qemu.display().to_string().into());
    engine.insert(
        "RuntimeBin".into(),
        runtime_bin.display().to_string().into(),
    );
    engine.insert("Bios".into(), bios.display().to_string().into());
    engine.entry("PowerShell").or_insert("pwsh.exe".into());
    write_json(&path, &engine)
}
pub fn engine(root: &Path) -> Result<Option<(PathBuf, PathBuf, PathBuf)>> {
    let Some(value) = read_engine(root)? else {
        return Ok(None);
    };
    let get = |key| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(PathBuf::from)
            .with_context(|| format!("engine.json missing {key}"))
    };
    let resolve = |path: PathBuf| {
        if path.is_absolute() {
            path
        } else {
            root.join(path)
        }
    };
    Ok(Some((
        resolve(get("Qemu")?),
        resolve(get("RuntimeBin")?),
        resolve(get("Bios")?),
    )))
}
pub fn profile_root() -> PathBuf {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let marker = exe.join("profile-directory.txt");
    if let Ok(value) = fs::read_to_string(marker) {
        let path = PathBuf::from(value.trim());
        if path.is_absolute() && path.is_dir() {
            return path;
        }
    }
    let root = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("Weims");
    let preview = root.join("Manager-Preview");
    if preview.is_dir() {
        preview
    } else {
        root.join("Manager")
    }
}
pub fn apply_engine(cfg: &mut crate::config::Config, root: &Path) -> Result<()> {
    let selected = load(root).runtime;
    let paths = if !selected.trim().is_empty() {
        let runtime = PathBuf::from(selected);
        Some((
            runtime.join("qemu-system-x86_64.exe"),
            runtime.clone(),
            runtime.join("pc-bios"),
        ))
    } else if let Some(paths) = engine(root)? {
        Some(paths)
    } else if let Some(paths) = engine(&std::env::current_dir()?)? {
        Some(paths)
    } else {
        engine(&profile_root())?
    };
    if let Some((qemu, runtime, bios)) = paths {
        if cfg.qemu.as_os_str().is_empty() {
            cfg.qemu = qemu;
        }
        if cfg.runtime_bin.as_os_str().is_empty() {
            cfg.runtime_bin = runtime;
        }
        if cfg.bios.as_os_str().is_empty() {
            cfg.bios = bios;
        }
    }
    Ok(())
}
/// Copy once into the VM root, without changing the source or an existing runtime.
fn copy_runtime(source: &Path, vm_root: &Path) -> Result<PathBuf> {
    runtime(&source.display().to_string())?;
    let source = source.canonicalize()?;
    let vm_root = vm_root.canonicalize()?;
    let destination = vm_root.join(".runtime");
    if destination.exists() {
        if destination.canonicalize()? != source {
            bail!(
                "{} already exists; select that runtime or use another VM folder",
                destination.display()
            );
        }
        return Ok(crate::config::clean_path(destination));
    }
    if vm_root.starts_with(&source) {
        bail!("VM folder cannot be inside the source runtime");
    }
    let stage = vm_root.join(format!(".runtime.preparing-{}", std::process::id()));
    fs::create_dir(&stage).context("cannot create runtime staging folder")?;
    let result = copy_tree(&source, &stage).and_then(|()| {
        runtime(&stage.display().to_string())?;
        fs::rename(&stage, &destination).context("cannot publish runtime")
    });
    if result.is_err() {
        let _ = fs::remove_dir_all(&stage);
    }
    result?;
    Ok(crate::config::clean_path(destination))
}

fn copy_tree(source: &Path, destination: &Path) -> Result<()> {
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let metadata = fs::symlink_metadata(entry.path())?;
        // Do not follow links or Windows junctions outside the chosen runtime.
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                bail!(
                    "runtime contains a reparse point: {}",
                    entry.path().display()
                );
            }
        }
        if metadata.file_type().is_symlink() {
            bail!(
                "runtime contains a symbolic link: {}",
                entry.path().display()
            );
        }
        let target = destination.join(entry.file_name());
        if metadata.is_dir() {
            fs::create_dir(&target)?;
            copy_tree(&entry.path(), &target)?;
        } else if metadata.is_file() {
            fs::copy(entry.path(), target)?;
        } else {
            bail!("unsupported runtime entry: {}", entry.path().display());
        }
    }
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
