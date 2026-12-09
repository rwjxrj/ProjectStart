use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub struct Client {
    port: u16,
}

impl Client {
    pub fn new(port: u16) -> Client {
        Client { port }
    }

    pub fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        self.call_timeout(method, path, body, 30)
    }

    pub fn call_timeout(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        secs: u64,
    ) -> Result<Value, String> {
        let mut s = TcpStream::connect(("127.0.0.1", self.port))
            .map_err(|e| format!("连接 daemon 失败: {e}"))?;
        s.set_read_timeout(Some(Duration::from_secs(secs))).ok();
        let token = std::fs::read_to_string(crate::domain::config::Config::token_file(self.port))
            .map_err(|e| format!("读取控制面令牌失败（请重启 daemon）: {e}"))?;
        let payload = body.map(|b| b.to_string()).unwrap_or_default().into_bytes();
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            token.trim(),
            payload.len()
        );
        s.write_all(head.as_bytes()).map_err(|e| e.to_string())?;
        s.write_all(&payload).map_err(|e| e.to_string())?;
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&raw).to_string();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        let code = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|c| c.parse::<u16>().ok())
            .ok_or_else(|| format!("daemon 返回格式异常: {head}"))?;
        if !(200..300).contains(&code) {
            let msg = serde_json::from_str::<Value>(body)
                .ok()
                .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
                .unwrap_or_else(|| body.trim().to_string());
            return Err(format!("daemon 返回 HTTP {code}: {msg}"));
        }
        serde_json::from_str(body).map_err(|e| format!("daemon 返回无法解析: {e} ({body})"))
    }

    pub fn health(&self) -> bool {
        self.call("GET", "/health", None).is_ok()
    }

    /// 确保 daemon 在跑：不存在就以脱管进程拉起并等它 bind 端口。
    pub fn ensure(&self, config_path: &std::path::Path) -> Result<(), String> {
        if self.health() {
            return Ok(());
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        Command::new(exe)
            .arg("--config")
            .arg(config_path)
            .arg("daemon")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0000_0008) // DETACHED_PROCESS：不占当前控制台
            .spawn()
            .map_err(|e| format!("拉起 daemon 失败: {e}"))?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if self.health() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err("daemon 5 秒内未就绪（端口可能被占）".into())
    }
}