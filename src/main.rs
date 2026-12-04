// SPDX-License-Identifier: AGPL-3.0-or-later
mod app;
mod config;
mod install;
mod qemu;
mod qmp;
mod runner;
mod runtime_guard;
mod server;
mod settings;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use config::Config;
use runner::Mode;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Parser)]
#[command(
    name = "macos-vm",
    version,
    about = "Manage macOS virtual machines on Windows"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
#[allow(clippy::large_enum_variant)]
enum Command {
    /// Write a VM profile with default paths
    Init {
        #[arg(long)]
        dir: PathBuf,
        #[arg(long, default_value = "macOS")]
        name: String,
        #[arg(long)]
        qemu: Option<PathBuf>,
        #[arg(long)]
        bios: Option<PathBuf>,
        #[arg(long)]
        runtime_bin: Option<PathBuf>,
        #[arg(long)]
        disk: Option<PathBuf>,
        #[arg(long)]
        opencore: Option<PathBuf>,
        #[arg(long)]
        firmware_code: Option<PathBuf>,
        #[arg(long)]
        firmware_vars: Option<PathBuf>,
        #[arg(long)]
        rom: Option<PathBuf>,
        #[arg(long)]
        recovery: Option<PathBuf>,
        #[arg(long)]
        ssh_user: Option<String>,
        #[arg(long)]
        ssh_key: Option<PathBuf>,
        #[arg(long)]
        guest_shell: Option<String>,
        #[arg(long)]
        ssh_port: Option<u16>,
    },
    /// Check that every runtime file a profile needs exists
    Doctor {
        #[arg(long)]
        config: PathBuf,
    },
    /// Start the VM window
    Start {
        #[arg(long)]
        config: PathBuf,
    },
    /// Ask macOS to shut down, or quit QEMU with --force
    Stop {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        force: bool,
    },
    /// Print whether the VM is running
    Status {
        #[arg(long)]
        config: PathBuf,
    },
    /// Inject a project over SSH and run a command inside the guest
    Test {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        project: PathBuf,
        #[arg(long)]
        command: String,
        #[arg(long, default_value_t = 900)]
        timeout: u64,
    },
    /// Open the desktop app
    Ui {
        #[arg(long, default_value = ".")]
        dir: PathBuf,
        #[arg(long, default_value_t = 0)]
        port: u16,
    },
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let command = cli.command.unwrap_or(Command::Ui {
        dir: PathBuf::from("."),
        port: 0,
    });
    match command {
        Command::Init {
            dir,
            name,
            qemu,
            bios,
            runtime_bin,
            disk,
            opencore,
            firmware_code,
            firmware_vars,
            rom,
            recovery,
            ssh_user,
            ssh_key,
            guest_shell,
            ssh_port,
        } => {
            std::fs::create_dir_all(&dir)?;
            let dir = config::clean_path(dir.canonicalize()?);
            let path = dir.join("state").join("config.json");
            if config::profile_path(&dir).exists() {
                bail!("{} already exists", path.display());
            }
            let library = dir
                .parent()
                .context("VM folder must have a library parent")?;
            let mut cfg = config::template(&dir, &name);
            let fallback = (cfg.qemu.clone(), cfg.bios.clone(), cfg.runtime_bin.clone());
            cfg.qemu = PathBuf::new();
            cfg.bios = PathBuf::new();
            cfg.runtime_bin = PathBuf::new();
            settings::apply_engine(&mut cfg, library)?;
            settings::apply_engine(&mut cfg, &std::env::current_dir()?)?;
            if cfg.qemu.as_os_str().is_empty() {
                cfg.qemu = fallback.0;
            }
            if cfg.bios.as_os_str().is_empty() {
                cfg.bios = fallback.1;
            }
            if cfg.runtime_bin.as_os_str().is_empty() {
                cfg.runtime_bin = fallback.2;
            }
            if let Some(value) = qemu {
                cfg.qemu = absolute(value)?;
            }
            if let Some(value) = bios {
                cfg.bios = absolute(value)?;
            }
            if let Some(value) = runtime_bin {
                cfg.runtime_bin = absolute(value)?;
            }
            if let Some(value) = disk {
                cfg.disk = absolute(value)?;
            }
            if let Some(value) = opencore {
                cfg.opencore = absolute(value)?;
            }
            if let Some(value) = firmware_code {
                cfg.firmware_code = absolute(value)?;
            }
            if let Some(value) = firmware_vars {
                cfg.firmware_vars = absolute(value)?;
            }
            if let Some(value) = rom {
                cfg.rom = absolute(value)?;
            }
            if let Some(value) = recovery {
                cfg.recovery = Some(absolute(value)?);
            }
            if let Some(value) = ssh_user {
                cfg.ssh_user = value;
            }
            if let Some(value) = ssh_key {
                cfg.ssh_key = Some(absolute(value)?);
            }
            if let Some(value) = guest_shell {
                cfg.guest_shell = value;
            }
            if let Some(value) = ssh_port {
                cfg.ssh_port = value;
            }
            cfg.validate(false)?;
            cfg.save_new(&path)?;
            settings::save_engine(library, &cfg.qemu, &cfg.runtime_bin, &cfg.bios)?;
            println!("Profile: {}", path.display());
            println!("Next: macos-vm doctor --config {}", path.display());
            Ok(())
        }
        Command::Doctor { config } => {
            let (mut cfg, path) = Config::load(&config)?;
            apply_config_engine(&mut cfg, &path)?;
            cfg.validate(false)?;
            let mut missing = 0;
            for (label, path) in [
                ("qemu", &cfg.qemu),
                ("bios", &cfg.bios),
                ("runtime_bin", &cfg.runtime_bin),
                ("disk", &cfg.disk),
                ("opencore", &cfg.opencore),
                ("firmware_code", &cfg.firmware_code),
                ("firmware_vars", &cfg.firmware_vars),
                ("rom", &cfg.rom),
            ] {
                let exists = path.exists();
                if !exists {
                    missing += 1;
                }
                println!(
                    "{:<14} {} {}",
                    label,
                    if exists { "ok" } else { "missing" },
                    path.display()
                );
            }
            if cfg.recovery_attached {
                let path = cfg.recovery.as_ref().context("recovery missing")?;
                let exists = path.exists();
                if !exists {
                    missing += 1;
                }
                println!(
                    "{:<14} {} {}",
                    "recovery",
                    if exists { "ok" } else { "missing" },
                    path.display()
                );
            }
            if missing > 0 {
                bail!(
                    "{missing} file(s) missing; fix the paths in {}",
                    config.display()
                );
            }
            println!("Runtime ready.");
            Ok(())
        }
        Command::Start { config } => {
            let (mut cfg, path) = Config::load(&config)?;
            apply_config_engine(&mut cfg, &path)?;
            let state = qemu::start(&path, &cfg)?;
            println!(
                "Started. QMP 127.0.0.1:{}; SSH forwarded to 127.0.0.1:{}",
                state.qmp_port, state.ssh_port
            );
            Ok(())
        }
        Command::Stop { config, force } => {
            let (_, path) = Config::load(&config)?;
            println!("{}", qemu::stop(&path, force)?);
            Ok(())
        }
        Command::Status { config } => {
            let (_, path) = Config::load(&config)?;
            match qemu::status(&path) {
                Some((state, status)) => println!(
                    "running ({status}); QMP 127.0.0.1:{}; SSH 127.0.0.1:{}",
                    state.qmp_port, state.ssh_port
                ),
                None => println!("stopped"),
            }
            Ok(())
        }
        Command::Test {
            config,
            project,
            command,
            timeout,
        } => {
            let (mut cfg, path) = Config::load(&config)?;
            apply_config_engine(&mut cfg, &path)?;
            let state = match qemu::status(&path) {
                Some((state, _)) => state,
                None => {
                    println!("Starting VM...");
                    qemu::start(&path, &cfg)?
                }
            };
            println!("VM running. Injecting {} ...", project.display());
            let outcome = runner::run_test(
                &cfg,
                &state,
                &config::directory_for_path(&path),
                &project,
                &command,
                Duration::from_secs(timeout),
                Mode::Live,
            )?;
            println!("Exit code: {}", outcome.code);
            if outcome.code != 0 {
                std::process::exit(outcome.code);
            }
            Ok(())
        }
        Command::Ui { dir, port } => {
            let dir = if dir.is_absolute() {
                dir
            } else {
                std::env::current_dir()?.join(dir)
            };
            let (url, _server) = server::spawn(dir, port)?;
            println!("macos-vm app: {url}");
            app::run(&url)
        }
    }
}

fn apply_config_engine(cfg: &mut Config, path: &Path) -> Result<()> {
    let library = config::directory_for_path(path)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    settings::apply_engine(cfg, &library)
}

fn absolute(path: PathBuf) -> Result<PathBuf> {
    if path.is_absolute() {
        Ok(config::clean_path(path))
    } else {
        Ok(config::clean_path(std::env::current_dir()?.join(path)))
    }
}
