// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::config::{self, Config};
use crate::qemu;
use crate::runner::{self, Mode};
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use tiny_http::{Header, Method, Request, Response, Server};

const INDEX: &str = include_str!("../ui/index.html");
const STYLE: &str = include_str!("../ui/style.css");
const APP: &str = include_str!("../ui/app.js");

pub fn serve(root: PathBuf, port: u16, open: bool) -> Result<()> {
    let root = config::clean_path(root.canonicalize().unwrap_or(root));
    fs::create_dir_all(&root)?;
    let server = Server::http(("127.0.0.1", port))
        .map_err(|error| anyhow::anyhow!("cannot listen on 127.0.0.1:{port}: {error}"))?;
    let url = format!("http://127.0.0.1:{port}");
    println!("macos-vm UI: {url}");
    if open {
        open_browser(&url);
    }
    for request in server.incoming_requests() {
        handle(request, &root);
    }
    Ok(())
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
        (&Method::Get, "/api/vms") => {
            let vms: Vec<Value> = config::list_profiles(root)
                .iter()
                .filter_map(|path| describe(path).ok())
                .collect();
            Ok((200, "application/json", json!({ "vms": vms }).to_string()))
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
        (&Method::Post, "/api/init") => {
            let body: InitBody = read_body(request)?;
            let dir = if Path::new(&body.dir).is_absolute() {
                PathBuf::from(&body.dir)
            } else {
                root.join(&body.dir)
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
        "directory": path.parent().map(|p| p.display().to_string()).unwrap_or_default(),
    }))
}

fn resolve_config(root: &Path, raw: &str) -> Result<PathBuf> {
    let path = config::clean_path(
        Path::new(raw)
            .canonicalize()
            .with_context(|| format!("config does not exist: {raw}"))?,
    );
    if !path.starts_with(root) {
        bail!("config is outside this profile folder");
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

fn open_browser(url: &str) {
    #[cfg(windows)]
    let mut command = {
        let mut command = Command::new("cmd");
        command.args(["/C", "start", "", url]);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("open");
        command.arg(url);
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = Command::new("xdg-open");
        command.arg(url);
        command
    };
    let _ = command.stdout(std::process::Stdio::null()).status();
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
