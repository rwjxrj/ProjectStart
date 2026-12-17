use crate::application::projects;
use crate::domain::config::Config;
use crate::domain::process::{DownOutcome, DownRequest, StartOutcome, UpTarget};
use crate::infrastructure::process::Supervisor;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

const MAX_HEAD: usize = 16 * 1024;
const MAX_BODY: usize = 64 * 1024;
/// 拒绝超大请求体前最多丢弃这么多入站字节，避免带未读数据的 close 发 RST 吞掉 413
const MAX_DRAIN: usize = 1024 * 1024;

pub fn run(cfg: Config, sup: Arc<Supervisor>) -> std::io::Result<()> {
    let addr = format!("127.0.0.1:{}", cfg.daemon.port);
    // bind 即单例锁：端口被占说明已有 daemon，直接退出
    let listener = match TcpListener::bind(&addr) {
        Ok(l) => l,
        Err(_) => return Ok(()),
    };
    let token = new_token()?;
    let token_path = Config::token_file(cfg.daemon.port);
    if let Some(dir) = token_path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&token_path, &token)?;
    // 终端长连接单独一个端口：GUI 通过它接项目的伪控制台
    {
        let (port, token, sup) = (super::stream::port_of(cfg.daemon.port), token.clone(), sup.clone());
        std::thread::spawn(move || super::stream::serve(port, token, sup));
    }
    // 可写：/reload 会把 GUI 存盘后的配置读回来，运行中的进程不受影响
    let cfg = Arc::new(std::sync::RwLock::new(cfg));
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let cfg = cfg.clone();
        let sup = sup.clone();
        let token = token.clone();
        std::thread::spawn(move || {
            let _ = handle(stream, &cfg, &sup, &token);
        });
    }
    Ok(())
}

/// 控制面令牌用系统 CSPRNG（32 字节 → 64 位十六进制）；失败则不启动 daemon，不回退弱随机。
fn new_token() -> std::io::Result<String> {
    use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    let mut bytes = [0u8; 32];
    // SAFETY: 缓冲区是本函数独占的 32 字节栈数组，长度参数由 &mut [u8] 保证；系统首选 RNG 不涉及句柄生命周期。
    let status = unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status.is_err() {
        return Err(std::io::Error::other(format!("生成控制面令牌失败: BCryptGenRandom 0x{:08X}", status.0)));
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn authorized(head: &str, token: &str) -> bool {
    head.lines().any(|line| {
        let Some((name, value)) = line.split_once(':') else { return false };
        name.eq_ignore_ascii_case("authorization")
            && value.trim().split_once(' ').is_some_and(|(scheme, v)| {
                scheme.eq_ignore_ascii_case("bearer") && v == token
            })
    })
}

fn reply(s: &mut TcpStream, code: u16, resp: &Value) -> std::io::Result<()> {
    let payload = serde_json::to_vec(resp).unwrap_or_default();
    let reason = match code {
        401 => "Unauthorized",
        404 => "Not Found",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        _ => "OK",
    };
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    s.write_all(head.as_bytes())?;
    s.write_all(&payload)?;
    Ok(())
}

/// 请求头结束位置（含 `\r\n\r\n`）；没有该标记返回 None
fn head_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

fn handle(
    mut s: TcpStream,
    cfg: &std::sync::RwLock<Config>,
    sup: &Supervisor,
    token: &str,
) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    s.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut buf = Vec::new();
    let mut tmp = [0u8; 8192];
    loop {
        let n = s.read(&mut tmp)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(end) = head_end(&buf) {
            // 超限判断必须基于实际头长：完整头可能和 terminator 落在同一批读取里
            if end > MAX_HEAD {
                return reply(&mut s, 431, &json!({ "error": "请求头过大" }));
            }
            break;
        }
        if buf.len() >= MAX_HEAD {
            return reply(&mut s, 431, &json!({ "error": "请求头过大" }));
        }
    }
    let head = String::from_utf8_lossy(&buf).to_string();
    let mut parts = head.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("/").to_string();
    let content_len = head
        .lines()
        .find_map(|l| {
            let l = l.to_ascii_lowercase();
            l.strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))
        })
        .unwrap_or(0);
    let body_start = head.find("\r\n\r\n").map(|i| i + 4).unwrap_or(buf.len());
    if content_len > MAX_BODY {
        // 直接 close 会让带未读数据的 TCP 连接发 RST，curl/浏览器可能收不到 413。
        // 有界读掉已发送的余量再回复；读超时或过大时仍回复，只是无法保证对端看到。
        let mut left = content_len.saturating_sub(buf.len() - body_start);
        let mut budget = MAX_DRAIN;
        while left > 0 && budget > 0 {
            let want = left.min(tmp.len()).min(budget);
            match s.read(&mut tmp[..want]) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    left -= n;
                    budget -= n;
                }
            }
        }
        return reply(&mut s, 413, &json!({ "error": "请求体过大" }));
    }
    if !authorized(&head, token) {
        return reply(&mut s, 401, &json!({ "error": "缺少或错误的控制面令牌" }));
    }
    let mut body = buf[body_start.min(buf.len())..].to_vec();
    // 只按 Content-Length 取字节：同包带来的多余字节不能算进 JSON，也不能误触发 413
    body.truncate(content_len);
    while body.len() < content_len {
        let want = (content_len - body.len()).min(tmp.len());
        let n = s.read(&mut tmp[..want])?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let (code, resp) = dispatch(&method, &path, &req, cfg, sup);
    if let Some(e) = resp.get("error").and_then(|v| v.as_str()) {
        crate::infrastructure::logs::app_error("daemon", &format!("{method} {path}: {e}"));
    }
    reply(&mut s, code, &resp)
}

fn dispatch(method: &str, path: &str, req: &Value, cfg: &std::sync::RwLock<Config>, sup: &Supervisor) -> (u16, Value) {
    if method == "POST" && path == "/reload" {
        let src = cfg.read().map(|c| c.source.clone()).unwrap_or_default();
        let (next, n) = match crate::application::config::reload(
            &crate::infrastructure::config_store::FileStore,
            &src,
        ) {
            Ok(v) => v,
            Err(e) => return (200, json!({ "error": e })),
        };
        if let Ok(mut w) = cfg.write() {
            *w = next;
        }
        return (200, json!({ "ok": true, "projects": n }));
    }
    let Ok(cfg) = cfg.read() else {
        return (503, json!({ "error": "配置锁定失败" }));
    };
    match (method, path) {
        ("GET", "/health") => (200, json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") })),
        ("GET", "/status") => {
            let rows: Vec<Value> = projects::status(&cfg, sup)
                .into_iter()
                .map(|r| {
                    json!({
                        "id": r.id,
                        "name": r.name,
                        "group": r.group,
                        "port": r.port,
                        "running": r.running,
                        "pid": r.pid,
                        "started": r.started,
                    })
                })
                .collect();
            (200, json!({ "projects": rows }))
        }
        ("POST", "/up") => {
            let target = if let Some(g) = req.get("group").and_then(|v| v.as_str()) {
                UpTarget::Group(g.to_string())
            } else if let Some(p) = req.get("project").and_then(|v| v.as_str()) {
                UpTarget::Project(p.to_string())
            } else {
                return (200, json!({ "error": "需要 group 或 project" }));
            };
            let items = match projects::up(&cfg, sup, &target) {
                Ok(v) => v,
                Err(e) => return (200, json!({ "error": e })),
            };
            let rows: Vec<Value> = items
                .into_iter()
                .map(|it| match it {
                    StartOutcome::Started(s) => {
                        json!({ "id": s.id, "name": s.name, "pid": s.pid, "started": s.fresh })
                    }
                    StartOutcome::Failed(f) => {
                        crate::infrastructure::logs::app_error(
                            "daemon",
                            &format!("启动「{}」({}) 失败: {}", f.name, f.id, f.error),
                        );
                        json!({ "id": f.id, "name": f.name, "error": f.error })
                    }
                })
                .collect();
            (200, json!({ "projects": rows }))
        }
        ("POST", "/down") => {
            let req_down = if req.get("all").and_then(|v| v.as_bool()).unwrap_or(false) {
                DownRequest::All
            } else if let Some(g) = req.get("group").and_then(|v| v.as_str()) {
                DownRequest::Group(g.to_string())
            } else if let Some(p) = req.get("project").and_then(|v| v.as_str()) {
                DownRequest::Project(p.to_string())
            } else {
                return (200, json!({ "error": "需要 group / project / all" }));
            };
            let out = match projects::down(&cfg, sup, &req_down) {
                DownOutcome::All => json!({ "stopped": "all" }),
                DownOutcome::Group(ids) => json!({ "stopped": ids }),
                DownOutcome::Project(ok) => json!({ "stopped": ok }),
            };
            (200, out)
        }
        ("POST", "/shutdown") => {
            sup.stop_all();
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(200));
                std::process::exit(0);
            });
            (200, json!({ "ok": true }))
        }
        _ => (404, json!({ "error": "not found" })),
    }
}

#[cfg(test)]
mod tests {
    use super::{authorized, head_end, new_token};

    #[test]
    fn tokens_are_64_hex_chars_and_distinct() {
        let a = new_token().unwrap();
        let b = new_token().unwrap();
        assert_eq!(a.len(), 64);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn finds_header_terminator_and_handles_missing() {
        assert_eq!(head_end(b"GET / HTTP/1.1\r\nHost: x\r\n\r\nbody"), Some(27));
        assert_eq!(head_end(b"GET / HTTP/1.1\r\nHost: x\r\n"), None);
    }

    #[test]
    fn accepts_only_exact_bearer_token() {
        let head = "POST /shutdown HTTP/1.1\r\nAuthorization: Bearer abc123\r\n\r\n";
        assert!(authorized(head, "abc123"));
        assert!(!authorized(head, "abc"));
        assert!(!authorized("POST /shutdown HTTP/1.1\r\n\r\n", "abc123"));
        assert!(authorized("authorization: bearer abc123\r\n", "abc123"));
    }
}