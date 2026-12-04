// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::config::{self, Config};
use crate::install;
use crate::qemu;
use crate::runner::{self, Mode};
use crate::settings::{self, Settings};
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tiny_http::{Header, Method, Request, Response, Server};

const INDEX: &str = include_str!("../ui/index.html");
const STYLE: &str = include_str!("../ui/style.css");
const APP: &str = include_str!("../ui/app.js");

/// Bind the dashboard to loopback and serve it on a worker thread.
/// Returns the URL and the worker handle. Port 0 lets the OS choose.
pub fn spawn(root: PathBuf, port: u16) -> Result<(String, std::thread::JoinHandle<()>)> {
    let root = config::clean_path(root.canonicalize().unwrap_or(root));
    fs::create_dir_all(&root)?;
    let server = Server::http(("127.0.0.1", port))
        .map_err(|error| anyhow::anyhow!("cannot listen on 127.0.0.1:{port}: {error}"))?;
    let port = server
        .server_addr()
        .to_ip()
        .map(|address| address.port())
        .unwrap_or(port);
    let url = format!("http://127.0.0.1:{port}");
    let worker = std::thread::spawn(move || {
        for request in server.incoming_requests() {
            handle(request, &root);
        }
    });
    Ok((url, worker))
}

fn handle(mut request: Request, root: &Path) {
    let method = request.method().clone();
    let url = request.url().to_string();
    let result = route(&mut request, root, &method, &url);
    let (status, content_type, body) = match result {
        Ok(response) => response,
        Err(error) => (
            500,
            "application/json",
            json!({ "error": format!("{error:#}") }).to_string(),
        ),
    };
    let header = Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes())
        .expect("valid content type");
    let response = Response::from_string(body)
        .with_status_code(status)
        .with_header(header);
    if let Err(error) = request.respond(response) {
        eprintln!("cannot respond: {error}");
    }
}

type HttpResult = Result<(u16, &'static str, String)>;

fn route(request: &mut Request, root: &Path, method: &Method, url: &str) -> HttpResult {
    match (method, url) {
        (&Method::Get, "/") => Ok((200, "text/html; charset=utf-8", INDEX.into())),
        (&Method::Get, "/style.css") => Ok((200, "text/css; charset=utf-8", STYLE.into())),
        (&Method::Get, "/app.js") => Ok((200, "text/javascript; charset=utf-8", APP.into())),
        (&Method::Get, "/api/state") => Ok((200, "application/json", state(root).to_string())),
        (&Method::Get, "/api/vms") => {
            let vms = vm_profiles(root);
            Ok((200, "application/json", json!({ "vms": vms }).to_string()))
        }
        (&Method::Post, "/api/settings") => {
            let body: Settings = read_body(request)?;
            settings::save(root, &body)?;
            Ok((200, "application/json", state(root).to_string()))
        }
        (&Method::Post, "/api/register") => {
            let body: RegisterBody = read_body(request)?;
            register(root, body)?;
            Ok((200, "application/json", state(root).to_string()))
        }
        (&Method::Get, "/api/install") => Ok((
            200,
            "application/json",
            serde_json::to_string(&install::job())?,
        )),
        (&Method::Post, "/api/install") => {
            let body: install::InstallRequest = read_body(request)?;
            let settings = settings::load(root);
            install::start(root.to_path_buf(), settings, body)?;
            Ok((
                200,
                "application/json",
                serde_json::to_string(&install::job())?,
            ))
        }
        (&Method::Post, "/api/start") => {
            let body: ConfigBody = read_body(request)?;
            let path = resolve_config(root, &body.config)?;
            let (mut cfg, path) = Config::load(&path)?;
            settings::apply_engine(&mut cfg, root)?;
            qemu::start(&path, &cfg)?;
            Ok((200, "application/json", json!({ "ok": true }).to_string()))
        }
        (&Method::Post, "/api/stop") => {
            let body: StopBody = read_body(request)?;
            let path = resolve_config(root, &body.config)?;
            let message = qemu::stop(&path, body.force.unwrap_or(false))?;
            Ok((
                200,
                "application/json",
                json!({ "ok": true, "message": message }).to_string(),
            ))
        }
        (&Method::Post, "/api/log") => {
            let body: ConfigBody = read_body(request)?;
            let path = resolve_config(root, &body.config)?;
            let dir = config::directory_for_path(&path);
            let mut text = tail(&dir.join("qemu.log"), 160);
            text.push_str(&tail(&dir.join("serial.log"), 60));
            Ok((200, "application/json", json!({ "log": text }).to_string()))
        }
        (&Method::Post, "/api/test") => {
            let body: TestBody = read_body(request)?;
            let path = resolve_config(root, &body.config)?;
            let (mut cfg, path) = Config::load(&path)?;
            settings::apply_engine(&mut cfg, root)?;
            let state = match qemu::status(&path) {
                Some((state, _)) => state,
                None => qemu::start(&path, &cfg)?,
            };
            let dir = config::directory_for_path(&path);
            let outcome = runner::run_test(
                &cfg,
                &state,
                &dir,
                Path::new(&body.project),
                &body.command,
                Duration::from_secs(body.timeout.unwrap_or(900)),
                Mode::Capture,
            )?;
            Ok((
                200,
                "application/json",
                json!({ "ok": outcome.code == 0, "code": outcome.code, "output": outcome.output })
                    .to_string(),
            ))
        }
        (&Method::Post, "/api/config") => {
            let body: UpdateBody = read_body(request)?;
            let path = resolve_config(root, &body.config)?;
            let directory = config::directory_for_path(&path);
            let _lock = crate::runtime_guard::lock(&directory)?;
            crate::runtime_guard::require_stopped(&directory)?;
            let (mut cfg, path, original) = Config::load_preserving(&path)?;
            settings::apply_engine(&mut cfg, root)?;
            if let Some(value) = body.cpus {
                cfg.cpus = value;
            }
            if let Some(value) = body.memory_mib {
                cfg.memory_mib = value;
            }
            if let Some(value) = body.resolution {
                cfg.resolution = value;
            }
            if let Some(value) = body.ssh_port {
                cfg.ssh_port = value;
            }
            if let Some(value) = body.guest_shell {
                cfg.guest_shell = value;
            }
            if let Some(value) = body.audio {
                cfg.audio = value;
            }
            if let Some(value) = body.hostfwd {
                cfg.hostfwd = value;
            }
            cfg.validate(false)?;
            cfg.save_preserving(&path, &original)?;
            Ok((200, "application/json", state(root).to_string()))
        }
        (&Method::Post, "/api/init") => {
            let body: InitBody = read_body(request)?;
            if Path::new(&body.dir)
                .components()
                .any(|component| component == std::path::Component::ParentDir)
            {
                bail!("VM folder path must not contain parent-directory components");
            }
            let base = vm_root(root)?;
            let dir = if Path::new(&body.dir).is_absolute() {
                PathBuf::from(&body.dir)
            } else {
                base.join(&body.dir)
            };
            let base = config::clean_path(base.canonicalize()?);
            let mut ancestor = dir.as_path();
            while !ancestor.exists() {
                ancestor = ancestor.parent().context("invalid VM path")?;
            }
            if !config::clean_path(ancestor.canonicalize()?).starts_with(&base) {
                bail!("new VM folder must be inside the VM folder");
            }
            fs::create_dir_all(&dir)?;
            let dir = config::clean_path(dir.canonicalize()?);
            if !dir.starts_with(&base) || dir == base {
                bail!("new VM folder must be inside the VM folder");
            }
            let mut cfg = config::template(&dir, &body.name);
            let defaults = (cfg.qemu.clone(), cfg.bios.clone(), cfg.runtime_bin.clone());
            cfg.qemu = PathBuf::new();
            cfg.bios = PathBuf::new();
            cfg.runtime_bin = PathBuf::new();
            settings::apply_engine(&mut cfg, root)?;
            if cfg.qemu.as_os_str().is_empty() {
                cfg.qemu = defaults.0;
            }
            if cfg.bios.as_os_str().is_empty() {
                cfg.bios = defaults.1;
            }
            if cfg.runtime_bin.as_os_str().is_empty() {
                cfg.runtime_bin = defaults.2;
            }
            let path = dir.join("state").join("config.json");
            if config::profile_path(&dir).exists() {
                bail!("{} already exists", path.display());
            }
            cfg.validate(false)?;
            cfg.save_new(&path)?;
            settings::save_engine(root, &cfg.qemu, &cfg.runtime_bin, &cfg.bios)?;
            Ok((
                200,
                "application/json",
                json!({ "ok": true, "config": path }).to_string(),
            ))
        }
        _ => Ok((404, "text/plain; charset=utf-8", "not found".into())),
    }
}

fn vm_root(root: &Path) -> Result<PathBuf> {
    let settings = settings::load(root);
    if settings.vm_root.trim().is_empty() {
        bail!("the VM folder is not set");
    }
    Ok(PathBuf::from(settings.vm_root.trim()))
}

fn vm_profiles(root: &Path) -> Vec<Value> {
    let settings = settings::load(root);
    if settings.vm_root.trim().is_empty() {
        return Vec::new();
    }
    let Ok(base) = Path::new(settings.vm_root.trim()).canonicalize() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(&base) else {
        return Vec::new();
    };
    let mut vms = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name.contains(".preparing-") {
            continue;
        }
        let Ok(directory) = entry.path().canonicalize() else {
            continue;
        };
        if !directory.is_dir() || directory.parent() != Some(base.as_path()) {
            continue;
        }
        let directory = config::clean_path(directory);
        let path = config::profile_path(&directory);
        if path.exists() {
            if let Ok(vm) = describe(&path) {
                vms.push(vm);
            }
        } else {
            vms.push(json!({
                "config": directory.join("state/config.json"), "directory": directory, "name": name,
                "configured": false, "running": false, "status": "unconfigured",
            }));
        }
    }
    vms.sort_by_key(|vm| vm["name"].as_str().unwrap_or_default().to_lowercase());
    vms
}

fn register(root: &Path, mut body: RegisterBody) -> Result<()> {
    let base = vm_root(root)?.canonicalize()?;
    let directory = Path::new(&body.directory).canonicalize()?;
    if !directory.is_dir() || directory.parent() != Some(base.as_path()) {
        bail!("select a direct child folder of the VM folder");
    }
    let name = directory.file_name().unwrap_or_default().to_string_lossy();
    if name.starts_with('.') || name.contains(".preparing-") {
        bail!("reserved VM folder");
    }
    if body.profile.mac.trim().is_empty() {
        body.profile.mac = config::generate_mac();
    }
    body.profile.validate(true)?;
    if config::profile_path(&directory).exists() {
        bail!("cannot register VM; configuration already exists");
    }
    let path = directory.join("state").join("config.json");
    body.profile.save_new(&path)?;
    settings::save_engine(
        root,
        &body.profile.qemu,
        &body.profile.runtime_bin,
        &body.profile.bios,
    )?;
    Ok(())
}

fn state(root: &Path) -> Value {
    let settings = settings::load(root);
    let onboarded = !settings.vm_root.trim().is_empty();
    json!({
        "settings": settings,
        "onboarded": onboarded,
        "default_vm_root": settings::default_vm_root(),
        "runtimes": settings::detect_runtimes(),
        "versions": install::VERSIONS,
        "vms": vm_profiles(root),
    })
}

fn describe(path: &Path) -> Result<Value> {
    let (cfg, path) = Config::load(path)?;
    let alive = qemu::read_run(&path)
        .is_some_and(|state| crate::runtime_guard::process_alive(state.pid).unwrap_or(true));
    let qmp_status = qemu::status(&path).map(|(_, status)| status);
    let status = if !alive {
        "stopped".to_string()
    } else {
        match qmp_status.as_deref() {
            Some("shutdown") => "stopping".into(),
            Some(value) => value.into(),
            None => "running".into(),
        }
    };
    Ok(json!({
        "config": path,
        "name": cfg.name,
        "configured": true,
        "running": alive,
        "status": status,
        "ssh_port": cfg.ssh_port,
        "resolution": cfg.resolution,
        "cpus": cfg.cpus,
        "memory_mib": cfg.memory_mib,
        "guest_shell": cfg.guest_shell,
        "audio": cfg.audio,
        "hostfwd": cfg.hostfwd,
        "directory": cfg.directory(&path).display().to_string(),
    }))
}

fn resolve_config(root: &Path, raw: &str) -> Result<PathBuf> {
    let base = config::clean_path(vm_root(root)?.canonicalize()?);
    let path = config::clean_path(
        Path::new(raw)
            .canonicalize()
            .with_context(|| format!("config does not exist: {raw}"))?,
    );
    if !path.starts_with(&base) {
        bail!("config is outside the VM folder");
    }
    Ok(path)
}

fn read_body<T: for<'de> Deserialize<'de>>(request: &mut Request) -> Result<T> {
    let mut body = String::new();
    request.as_reader().read_to_string(&mut body)?;
    serde_json::from_str(&body).context("invalid JSON body")
}

fn tail(path: &Path, lines: usize) -> String {
    let Ok(text) = fs::read_to_string(path) else {
        return String::new();
    };
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

#[derive(Deserialize)]
struct ConfigBody {
    config: String,
}

#[derive(Deserialize)]
struct RegisterBody {
    directory: String,
    profile: Config,
}

#[derive(Deserialize)]
struct StopBody {
    config: String,
    force: Option<bool>,
}

#[derive(Deserialize)]
struct TestBody {
    config: String,
    project: String,
    command: String,
    timeout: Option<u64>,
}

#[derive(Deserialize)]
struct InitBody {
    dir: String,
    name: String,
}

#[derive(Deserialize)]
struct UpdateBody {
    config: String,
    cpus: Option<u32>,
    memory_mib: Option<u32>,
    resolution: Option<String>,
    ssh_port: Option<u16>,
    guest_shell: Option<String>,
    audio: Option<bool>,
    hostfwd: Option<Vec<String>>,
}
