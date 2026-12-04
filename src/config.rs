// SPDX-License-Identifier: AGPL-3.0-or-later
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DEFAULT_CPU: &str = "Skylake-Client-noTSX-IBRS,kvm=on,vendor=GenuineIntel,+invtsc,vmware-cpuid-freq=on,+ssse3,+sse4.2,+popcnt,+avx,+aes,+xsave,+xsaveopt,check";
const EARLIER_CPU: &str = "Haswell-noTSX,stepping=3,vendor=GenuineIntel,+ssse3,+sse4.2,+popcnt,+avx,+avx2,+aes,+xsave,+xsaveopt,-arat,enforce";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub name: String,
    #[serde(default = "default_cpus")]
    pub cpus: u32,
    #[serde(default = "default_memory")]
    pub memory_mib: u32,
    #[serde(default = "default_resolution")]
    pub resolution: String,
    #[serde(default = "default_cpu")]
    pub cpu: String,
    #[serde(default)]
    pub mac: String,
    #[serde(default = "default_ssh_port")]
    pub ssh_port: u16,
    #[serde(default = "default_ssh_user")]
    pub ssh_user: String,
    #[serde(default)]
    pub ssh_key: Option<PathBuf>,
    #[serde(default = "default_guest_shell")]
    pub guest_shell: String,
    #[serde(default)]
    pub qemu: PathBuf,
    #[serde(default)]
    pub bios: PathBuf,
    #[serde(default)]
    pub runtime_bin: PathBuf,
    #[serde(default)]
    pub disk: PathBuf,
    #[serde(default)]
    pub opencore: PathBuf,
    #[serde(default)]
    pub firmware_code: PathBuf,
    #[serde(default)]
    pub firmware_vars: PathBuf,
    #[serde(default)]
    pub rom: PathBuf,
    #[serde(default)]
    pub recovery: Option<PathBuf>,
    #[serde(default)]
    pub recovery_attached: bool,
    #[serde(default)]
    pub borderless: bool,
    #[serde(default = "default_true")]
    pub free_pointer: bool,
    #[serde(default = "default_true")]
    pub audio: bool,
    #[serde(default)]
    pub hostfwd: Vec<String>,
}
fn default_cpus() -> u32 {
    8
}
fn default_memory() -> u32 {
    8192
}
fn default_resolution() -> String {
    "1920x1080".into()
}
fn default_cpu() -> String {
    DEFAULT_CPU.into()
}
fn default_ssh_port() -> u16 {
    2222
}
fn default_ssh_user() -> String {
    "macos".into()
}
fn default_guest_shell() -> String {
    "posix".into()
}
fn default_true() -> bool {
    true
}

impl Config {
    pub fn load(path: &Path) -> Result<(Self, PathBuf)> {
        Self::load_preserving(path).map(|(cfg, path, _)| (cfg, path))
    }
    pub fn load_preserving(path: &Path) -> Result<(Self, PathBuf, Map<String, Value>)> {
        let selected = if path.is_dir() {
            profile_path(path)
        } else {
            path.to_path_buf()
        };
        let is_original = is_original_path(&selected);
        if is_original {
            let state = selected.parent().context("missing VM state directory")?;
            let vm = state.parent().context("missing VM directory")?;
            let state_meta = fs::symlink_metadata(state)?;
            let file_meta = fs::symlink_metadata(&selected)?;
            if state_meta.file_type().is_symlink()
                || file_meta.file_type().is_symlink()
                || state.canonicalize()?.parent() != Some(vm.canonicalize()?.as_path())
                || selected.canonicalize()?.parent() != Some(state.canonicalize()?.as_path())
            {
                bail!("VM config or state directory must not redirect outside its profile");
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if state_meta.file_attributes() & 0x400 != 0
                    || file_meta.file_attributes() & 0x400 != 0
                {
                    bail!("VM config or state directory must not be a reparse point");
                }
            }
        }
        let text = fs::read_to_string(&selected)
            .with_context(|| format!("cannot read config {}", selected.display()))?;
        let mut value: Value = serde_json::from_str(&text)
            .with_context(|| format!("invalid config {}", selected.display()))?;
        let raw_original = value.as_object().cloned().unwrap_or_default();
        let object = value.as_object_mut().context("config must be an object")?;
        let is_original = selected
            .file_name()
            .is_some_and(|name| name == "config.json")
            && selected
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|name| name == "state");
        if is_original {
            let disk = object.remove("active_disk").unwrap_or(Value::Null);
            let name = object.remove("display_name").unwrap_or(Value::Null);
            let recovery = object.remove("recovery_image").unwrap_or(Value::Null);
            object.insert("disk".into(), disk);
            let missing_name = name.as_str().is_none_or(str::is_empty);
            object.insert("name".into(), name);
            object.insert("recovery".into(), recovery);
            if missing_name {
                let fallback = selected
                    .parent()
                    .and_then(Path::parent)
                    .and_then(Path::file_name)
                    .map(|value| value.to_string_lossy().to_string())
                    .unwrap_or_default();
                object.insert("name".into(), Value::String(fallback));
            }
            object.entry("free_pointer").or_insert(Value::Bool(false));
            if object
                .get("cpu")
                .and_then(Value::as_str)
                .is_some_and(|cpu| cpu == EARLIER_CPU)
            {
                object.insert("cpu".into(), Value::String(DEFAULT_CPU.into()));
            }
        }
        let original = raw_original;
        let cfg: Config = serde_json::from_value(value)
            .with_context(|| format!("invalid config {}", selected.display()))?;
        if original
            .get("lane")
            .and_then(Value::as_str)
            .is_some_and(|lane| lane != "reims-graphics-pci")
        {
            bail!("unsupported VM lane");
        }
        Ok((cfg, selected, original))
    }
    pub fn save_new(&self, path: &Path) -> Result<()> {
        let value = self.serialized(path, &Map::new())?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
            if parent.file_name().is_some_and(|name| name == "state") {
                let expected = parent
                    .parent()
                    .context("missing VM directory")?
                    .canonicalize()?;
                let metadata = fs::symlink_metadata(parent)?;
                if metadata.file_type().is_symlink()
                    || parent.canonicalize()?.parent() != Some(expected.as_path())
                {
                    bail!("VM state directory must not redirect outside the VM folder");
                }
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if metadata.file_attributes() & 0x400 != 0 {
                        bail!("VM state directory must not be a reparse point");
                    }
                }
            }
        }
        use std::io::Write;
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .with_context(|| {
                format!(
                    "configuration already exists or cannot be created: {}",
                    path.display()
                )
            })?
            .write_all(&serde_json::to_vec_pretty(&value)?)?;
        Ok(())
    }
    pub fn save_preserving(&self, path: &Path, original: &Map<String, Value>) -> Result<()> {
        let value = self.serialized(path, original)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, serde_json::to_string_pretty(&value)?)?;
        Ok(())
    }
    fn serialized(&self, path: &Path, original: &Map<String, Value>) -> Result<Value> {
        let mut value = serde_json::to_value(self)?;
        let object = value.as_object_mut().context("config must be an object")?;
        for (key, value) in original {
            object.entry(key.clone()).or_insert(value.clone());
        }
        if is_original_path(path) {
            let name = object.remove("name").unwrap_or(Value::Null);
            let disk = object.remove("disk").unwrap_or(Value::Null);
            let recovery = object.remove("recovery").unwrap_or(Value::Null);
            for key in ["qemu", "bios", "runtime_bin"] {
                object.remove(key);
            }
            object.entry("schema").or_insert(1.into());
            object.entry("lane").or_insert("reims-graphics-pci".into());
            object.entry("display_mode").or_insert("auto".into());
            object.entry("qmp_port").or_insert(4444.into());
            object.insert("display_name".into(), name);
            object.insert("active_disk".into(), disk);
            object.insert("recovery_image".into(), recovery);
            object.remove("name");
            object.remove("recovery");
        }
        Ok(value)
    }
    pub fn directory(&self, config_path: &Path) -> PathBuf {
        directory_for_path(config_path)
    }
    pub fn validate(&self, files: bool) -> Result<()> {
        if self.name.trim().is_empty() {
            bail!("name must not be empty");
        }
        if !(2..=64).contains(&self.cpus) {
            bail!("cpus must be between 2 and 64");
        }
        if !(4096..=262144).contains(&self.memory_mib) || !self.memory_mib.is_multiple_of(1024) {
            bail!("memory_mib must be 4096-262144 in multiples of 1024");
        }
        if !valid_resolution(&self.resolution) {
            bail!("resolution must be WIDTHxHEIGHT, width 800-4096, height 600-2160");
        }
        if !(1024..=65535).contains(&self.ssh_port) {
            bail!("ssh_port must be between 1024 and 65535");
        }
        if self.guest_shell != "posix" && self.guest_shell != "cmd" {
            bail!("guest_shell must be posix or cmd");
        }
        if !valid_mac(&self.mac) {
            bail!("mac must look like 52:54:00:12:34:56");
        }
        for forward in &self.hostfwd {
            parse_forward(forward)?;
        }
        let required: [(&str, &Path); 6] = [
            ("qemu", &self.qemu),
            ("bios", &self.bios),
            ("runtime_bin", &self.runtime_bin),
            ("disk", &self.disk),
            ("opencore", &self.opencore),
            ("firmware_code", &self.firmware_code),
        ];
        for (label, path) in required {
            if !path.is_absolute() {
                bail!("{label} must be an absolute path: {}", path.display());
            }
        }
        if !self.firmware_vars.is_absolute() {
            bail!(
                "firmware_vars must be an absolute path: {}",
                self.firmware_vars.display()
            );
        }
        if !self.rom.is_absolute() {
            bail!("rom must be an absolute path: {}", self.rom.display());
        }
        if self.recovery_attached {
            let recovery = self
                .recovery
                .as_ref()
                .context("recovery_attached requires recovery")?;
            if !recovery.is_absolute() {
                bail!("recovery must be an absolute path: {}", recovery.display());
            }
        }
        if files {
            for (label, path) in [
                ("qemu", &self.qemu),
                ("bios", &self.bios),
                ("runtime_bin", &self.runtime_bin),
                ("disk", &self.disk),
                ("opencore", &self.opencore),
                ("firmware_code", &self.firmware_code),
                ("firmware_vars", &self.firmware_vars),
                ("rom", &self.rom),
            ] {
                if !path.exists() {
                    bail!("missing {label}: {}", path.display());
                }
            }
            if self.recovery_attached && !self.recovery.as_ref().unwrap().exists() {
                bail!(
                    "missing recovery: {}",
                    self.recovery.as_ref().unwrap().display()
                );
            }
        }
        Ok(())
    }
}

pub fn is_original_path(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name == "config.json")
        && path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name == "state")
}
pub fn directory_for_path(config_path: &Path) -> PathBuf {
    if is_original_path(config_path) {
        config_path
            .parent()
            .and_then(Path::parent)
            .unwrap_or(Path::new("."))
            .to_path_buf()
    } else {
        config_path.parent().unwrap_or(Path::new(".")).to_path_buf()
    }
}
pub fn profile_path(directory: &Path) -> PathBuf {
    let original = directory.join("state").join("config.json");
    if original.exists() {
        original
    } else {
        directory.join("vm.json")
    }
}
pub fn valid_resolution(value: &str) -> bool {
    let Some((w, h)) = value.split_once('x') else {
        return false;
    };
    let (Ok(w), Ok(h)) = (w.parse::<u32>(), h.parse::<u32>()) else {
        return false;
    };
    (800..=4096).contains(&w) && (600..=2160).contains(&h)
}

pub fn valid_mac(value: &str) -> bool {
    let parts: Vec<&str> = value.split(':').collect();
    parts.len() == 6
        && parts
            .iter()
            .all(|part| part.len() == 2 && part.chars().all(|ch| ch.is_ascii_hexdigit()))
}

pub fn parse_forward(value: &str) -> Result<(u16, u16)> {
    let Some((host, guest)) = value.split_once(':') else {
        bail!("hostfwd must be HOST:GUEST, got {value}");
    };
    let host: u16 = host
        .parse()
        .with_context(|| format!("bad host port in {value}"))?;
    let guest: u16 = guest
        .parse()
        .with_context(|| format!("bad guest port in {value}"))?;
    if host == 0 || guest == 0 {
        bail!("hostfwd ports must be non-zero");
    }
    Ok((host, guest))
}

pub fn generate_mac() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(1);
    let mut x = nanos ^ (std::process::id() as u64) << 32;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x & 0xff) as u8
    };
    format!("52:54:00:{:02x}:{:02x}:{:02x}", next(), next(), next())
}

pub fn template(dir: &Path, name: &str) -> Config {
    let dir = dir.to_path_buf();
    Config {
        name: name.to_string(),
        cpus: default_cpus(),
        memory_mib: default_memory(),
        resolution: default_resolution(),
        cpu: default_cpu(),
        mac: generate_mac(),
        ssh_port: default_ssh_port(),
        ssh_user: default_ssh_user(),
        ssh_key: None,
        guest_shell: "posix".into(),
        qemu: dir.join("runtime/qemu/qemu-system-x86_64.exe"),
        bios: dir.join("runtime/qemu/bios"),
        runtime_bin: dir.join("runtime/bin"),
        disk: dir.join("disks/current.qcow2"),
        opencore: dir.join("firmware/OpenCore.img"),
        firmware_code: dir.join("firmware/OVMF_CODE.fd"),
        firmware_vars: dir.join("firmware/OVMF_VARS.fd"),
        rom: dir.join("firmware/ReimsGraphics.rom"),
        recovery: None,
        recovery_attached: false,
        borderless: false,
        free_pointer: true,
        audio: true,
        hostfwd: Vec::new(),
    }
}

/// Drop the Windows verbatim prefix so paths handed to ssh and shown in the UI
/// read like normal drive paths.
pub fn clean_path(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid() -> Config {
        Config {
            name: "test".into(),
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
            audio: true,
            hostfwd: vec!["3000:3000".into()],
        }
    }

    #[test]
    fn accepts_valid_config() {
        valid().validate(false).unwrap();
    }

    #[test]
    fn rejects_bad_resolution_and_memory() {
        let mut cfg = valid();
        cfg.resolution = "100x100".into();
        assert!(cfg.validate(false).is_err());
        cfg.resolution = "1920x1080".into();
        cfg.memory_mib = 1000;
        assert!(cfg.validate(false).is_err());
    }

    #[test]
    fn parses_host_forwards() {
        assert_eq!(parse_forward("3000:3000").unwrap(), (3000, 3000));
        assert!(parse_forward("3000").is_err());
        assert!(parse_forward("0:3000").is_err());
    }

    #[test]
    fn generated_mac_is_valid() {
        assert!(valid_mac(&generate_mac()));
    }
}
