//! 终端长连接：GUI 接 daemon 里项目的伪控制台。端口 = daemon 端口 + 1，不与 HTTP 混用。
//!
//! 握手：客户端先发一行 `token 项目id 列 行\n`，令牌不对或项目没在运行直接断开。
//! 之后服务端→客户端是原始输出字节（先回放缓冲，再实时）；
//! 客户端→服务端分帧：`类型(1 字节) + 长度(4 字节大端) + 内容`。

use crate::infrastructure::process::Supervisor;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const KIND_INPUT: u8 = 0;
/// 内容 4 字节：列、行各 u16 大端。和输入分开，原始字节流里区分不了
pub const KIND_RESIZE: u8 = 1;
const MAX_FRAME: usize = 64 * 1024;
const MAX_HELLO: u64 = 512;

pub fn port_of(daemon_port: u16) -> u16 {
    daemon_port.wrapping_add(1)
}

pub fn frame(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(5 + payload.len());
    v.push(kind);
    v.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    v.extend_from_slice(payload);
    v
}

pub fn resize_frame(cols: u16, rows: u16) -> Vec<u8> {
    let mut p = cols.to_be_bytes().to_vec();
    p.extend_from_slice(&rows.to_be_bytes());
    frame(KIND_RESIZE, &p)
}

fn parse_hello<'a>(line: &'a str, token: &str) -> Option<(&'a str, u16, u16)> {
    let mut it = line.split_whitespace();
    let (t, id, c, r) = (it.next()?, it.next()?, it.next()?, it.next()?);
    if t != token || it.next().is_some() {
        return None;
    }
    Some((id, c.parse().ok()?, r.parse().ok()?))
}

/// 阻塞跑在 daemon 的一个线程里；端口被占就放弃（终端不可用，HTTP 控制面照常）
pub fn serve(port: u16, token: String, sup: Arc<Supervisor>) {
    let Ok(l) = TcpListener::bind(("127.0.0.1", port)) else { return };
    for s in l.incoming().flatten() {
        let (token, sup) = (token.clone(), sup.clone());
        std::thread::spawn(move || {
            let _ = handle(s, &token, &sup);
        });
    }
}

fn handle(s: TcpStream, token: &str, sup: &Supervisor) -> std::io::Result<()> {
    s.set_nodelay(true)?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut rd = BufReader::new(s.try_clone()?);
    let mut line = String::new();
    (&mut rd).take(MAX_HELLO).read_line(&mut line)?;
    let Some((id, cols, rows)) = parse_hello(&line, token) else { return Ok(()) };
    let Some(sess) = sup.session(id) else { return Ok(()) };
    let Some((replay, rx)) = sess.subscribe() else { return Ok(()) };
    sess.resize(cols, rows);
    s.set_read_timeout(None)?;

    // 输出方向单独一个线程：会话结束（rx 断开）就关连接，客户端据此重连或显示已停止
    let mut w = s.try_clone()?;
    // 写超时：客户端卡死不再读时，别让回放/订阅缓冲无限增长，超时即断开促其重连
    let _ = w.set_write_timeout(Some(Duration::from_secs(5)));
    let closed = Arc::new(AtomicBool::new(false));
    let closed_w = closed.clone();
    std::thread::spawn(move || {
        if w.write_all(&replay).is_err() {
            let _ = w.shutdown(Shutdown::Both);
            return;
        }
        // 用超时 recv 轮询关闭标志：客户端断开后读线程会置位，静默项目也不会让本线程永久阻塞
        while !closed_w.load(Ordering::Relaxed) {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(chunk) => {
                    if w.write_all(&chunk).is_err() {
                        break;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        let _ = w.shutdown(Shutdown::Both);
    });

    loop {
        let mut head = [0u8; 5];
        if rd.read_exact(&mut head).is_err() {
            break;
        }
        let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
        if len > MAX_FRAME {
            break;
        }
        let mut body = vec![0u8; len];
        if rd.read_exact(&mut body).is_err() {
            break;
        }
        match (head[0], body.as_slice()) {
            (KIND_INPUT, b) => sess.write(b),
            (KIND_RESIZE, [c0, c1, r0, r1]) => {
                sess.resize(u16::from_be_bytes([*c0, *c1]), u16::from_be_bytes([*r0, *r1]))
            }
            _ => break,
        }
    }
    closed.store(true, Ordering::Relaxed);
    let _ = s.shutdown(Shutdown::Both);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_needs_exact_token_and_numeric_size() {
        assert_eq!(parse_hello("tok p1 120 30\n", "tok"), Some(("p1", 120, 30)));
        assert_eq!(parse_hello("bad p1 120 30\n", "tok"), None);
        assert_eq!(parse_hello("tok p1 120\n", "tok"), None);
        assert_eq!(parse_hello("tok p1 x 30\n", "tok"), None);
        assert_eq!(parse_hello("tok p1 1 2 extra\n", "tok"), None);
    }

    #[test]
    fn frames_are_kind_len_payload() {
        assert_eq!(frame(KIND_INPUT, b"ab"), vec![0, 0, 0, 0, 2, b'a', b'b']);
        assert_eq!(resize_frame(0x0102, 0x0304), vec![1, 0, 0, 0, 4, 1, 2, 3, 4]);
    }

    /// 端到端：daemon 起项目 → 长连接拿到回放 → 发输入/调整大小 → 停止后连接被关
    #[test]
    fn stream_replays_accepts_input_and_closes_when_project_stops() {
        use crate::domain::config::Project;
        let sup = Supervisor::new();
        let id = format!("zj-stream-test-{}", std::process::id());
        let p = Project {
            id: id.clone(),
            name: "stream".into(),
            dir: "C:\\".into(),
            cmd: "echo fir^st-zj".into(),
            port: None,
            group: None,
        };
        sup.start(&p).unwrap();
        let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        {
            let sup = sup.clone();
            std::thread::spawn(move || serve(port, "tok".into(), sup));
        }
        std::thread::sleep(Duration::from_millis(300));

        // 错令牌直接断开
        let mut bad = TcpStream::connect(("127.0.0.1", port)).unwrap();
        bad.write_all(format!("nope {id} 80 24\n").as_bytes()).unwrap();
        bad.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        assert_eq!(bad.read(&mut [0u8; 16]).unwrap_or(0), 0);

        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(format!("tok {id} 100 30\n").as_bytes()).unwrap();
        s.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
        let mut acc = String::new();
        let mut read_until = |s: &mut TcpStream, needle: &str| {
            let end = std::time::Instant::now() + Duration::from_secs(10);
            let mut buf = [0u8; 4096];
            while !acc.contains(needle) && std::time::Instant::now() < end {
                match s.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => acc.push_str(&String::from_utf8_lossy(&buf[..n])),
                    Err(_) => {}
                }
            }
            acc.contains(needle)
        };
        assert!(read_until(&mut s, "first-zj"), "没收到回放");
        s.write_all(&resize_frame(90, 20)).unwrap();
        s.write_all(&frame(KIND_INPUT, b"echo sec^ond-zj\r")).unwrap();
        assert!(read_until(&mut s, "second-zj"), "输入没进 shell");

        assert!(sup.stop(&id));
        let end = std::time::Instant::now() + Duration::from_secs(10);
        let mut buf = [0u8; 4096];
        loop {
            match s.read(&mut buf) {
                Ok(0) => break,
                Err(e) if e.kind() != std::io::ErrorKind::WouldBlock && e.kind() != std::io::ErrorKind::TimedOut => break,
                _ if std::time::Instant::now() > end => panic!("停止后连接没关"),
                _ => {}
            }
        }
        let _ = std::fs::remove_file(crate::domain::config::Config::log_file(&id));
    }
}
