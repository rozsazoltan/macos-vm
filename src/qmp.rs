// SPDX-License-Identifier: AGPL-3.0-or-later
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

/// Minimal QMP client. QEMU listens on loopback only; the guest can reach it
/// through user-mode networking, so the port is chosen per launch and never shared.
pub struct Qmp {
    stream: TcpStream,
    reader: BufReader<TcpStream>,
    next_id: u64,
}

impl Qmp {
    pub fn connect(port: u16, timeout: Duration) -> Result<Self> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let stream = TcpStream::connect_timeout(&addr, timeout)
            .with_context(|| format!("cannot connect to QMP on 127.0.0.1:{port}"))?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        let reader = BufReader::new(stream.try_clone()?);
        let mut client = Self {
            stream,
            reader,
            next_id: 0,
        };
        client.handshake()?;
        Ok(client)
    }

    fn handshake(&mut self) -> Result<()> {
        let greeting = self.read_line()?;
        if greeting.get("QMP").is_none() {
            bail!("invalid QMP greeting");
        }
        self.execute("qmp_capabilities", None)?;
        Ok(())
    }

    fn read_line(&mut self) -> Result<Value> {
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            bail!("QMP disconnected");
        }
        serde_json::from_str(line.trim()).context("invalid QMP response")
    }

    pub fn execute(&mut self, command: &str, arguments: Option<Value>) -> Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        let mut request = json!({ "execute": command, "id": id });
        if let Some(arguments) = arguments {
            request["arguments"] = arguments;
        }
        let mut line = serde_json::to_vec(&request)?;
        line.push(b'\n');
        self.stream.write_all(&line)?;
        self.stream.flush()?;
        loop {
            let response = self.read_line()?;
            if response.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = response.get("error") {
                let desc = error
                    .get("desc")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown QMP error");
                bail!("QMP {command}: {desc}");
            }
            return Ok(response.get("return").cloned().unwrap_or(Value::Null));
        }
    }

    pub fn status(&mut self) -> Result<String> {
        let value = self.execute("query-status", None)?;
        Ok(value
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string())
    }

    pub fn powerdown(&mut self) -> Result<()> {
        self.execute("system_powerdown", None)?;
        Ok(())
    }

    pub fn quit(&mut self) -> Result<()> {
        self.execute("quit", None)?;
        Ok(())
    }
}
