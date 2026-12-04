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
            let (cfg, path) = Config::load(&path)?;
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
            let dir = path.parent().unwrap_or(root);
            let mut text = tail(&dir.join("qemu.log"), 160);
            text.push_str(&tail(&dir.join("serial.log"), 60));
            Ok((200, "application/json", json!({ "log": text }).to_string()))
        }
        (&Method::Post, "/api/test") => {
            let body: TestBody = read_body(request)?;
            let path = resolve_config(root, &body.config)?;
            let (cfg, path) = Config::load(&path)?;
            let state = match qemu::status(&path) {
                Some((state, _)) => state,
                None => qemu::start(&path, &cfg)?,
            };
            let dir = path.parent().unwrap_or(root);
            let outcome = runner::run_test(
                &cfg,
                &state,
                dir,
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
            let (mut cfg, path) = Config::load(&path)?;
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
            cfg.save(&path)?;
            Ok((200, "application/json", state(root).to_string()))
        }
        (&Method::Post, "/api/init") => {
            let body: InitBody = read_body(request)?;
            let base = vm_root(root)?;
            let dir = if Path::new(&body.dir).is_absolute() {
                PathBuf::from(&body.dir)
            } else {
                base.join(&body.dir)
            };
            let cfg = config::template(&dir, &body.name);
            let path = dir.join("vm.json");
            if path.exists() {
                bail!("{} already exists", path.display());
            }
            cfg.save(&path)?;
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
    config::list_profiles(Path::new(settings.vm_root.trim()))
        .iter()
        .filter_map(|path| describe(path).ok())
        .collect()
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
    let status = qemu::status(&path);
    Ok(json!({
        "config": path,
        "name": cfg.name,
        "running": status.is_some(),
        "status": status.as_ref().map(|(_, status)| status.clone()).unwrap_or_else(|| "stopped".into()),
        "ssh_port": cfg.ssh_port,
        "resolution": cfg.resolution,
        "cpus": cfg.cpus,
        "memory_mib": cfg.memory_mib,
        "guest_shell": cfg.guest_shell,
        "audio": cfg.audio,
        "hostfwd": cfg.hostfwd,
        "directory": path.parent().map(|p| p.display().to_string()).unwrap_or_default(),
    }))
}

fn resolve_config(root: &Path, raw: &str) -> Result<PathBuf> {
    let base = vm_root(root)?;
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
