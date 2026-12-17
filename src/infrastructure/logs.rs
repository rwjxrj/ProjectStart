use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;
use windows::Win32::Storage::FileSystem::WriteFile;
use windows::Win32::System::Console::{GetStdHandle, STD_OUTPUT_HANDLE};

/// 直接写控制台句柄：日志里可能是 GBK，走 Rust 的 stdout 会做 UTF-8 转换并以
/// os error 87 失败（表现为日志面板启动即退出）。原样字节交给控制台按当前代码页渲染。
fn write_bytes(mut b: &[u8]) -> bool {
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE).unwrap_or_default();
        while !b.is_empty() {
            let mut written = 0u32;
            if WriteFile(h, Some(b), Some(&mut written), None).is_err() || written == 0 {
                return false;
            }
            b = &b[written as usize..];
        }
        true
    }
}

pub fn follow(path: &Path, follow: bool) -> Result<(), String> {
    let mut pos = 0u64;
    loop {
        match File::open(path) {
            Ok(mut f) => {
                if f.metadata().map(|m| m.len()).unwrap_or(0) < pos {
                    pos = 0; // 日志被截断重写
                }
                let _ = f.seek(SeekFrom::Start(pos));
                let mut buf = [0u8; 8192];
                loop {
                    match f.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            pos += n as u64;
                            if !write_bytes(&buf[..n]) {
                                return Ok(());
                            }
                        }
                        Err(e) => return Err(e.to_string()),
                    }
                }
            }
            Err(e) => {
                if !follow {
                    return Err(format!("读取日志 {}: {e}", path.display()));
                }
            }
        }
        if !follow {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

const APP_LOG_ROTATE_BYTES: u64 = 2 * 1024 * 1024;
static APP_LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 安装 panic hook：进程崩溃前先把 panic 信息写入 `%LOCALAPPDATA%\zj\app.log`，再走默认 hook。
pub fn install_panic_hook(role: &'static str) {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<unknown>".into());
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "panic".into()
        };
        app_log("PANIC", role, &format!("{loc}: {msg}"));
        prev(info);
    }));
}

pub fn app_error(role: &str, msg: &str) {
    app_log("ERROR", role, msg);
}

pub fn app_log(level: &str, role: &str, msg: &str) {
    let path = crate::domain::config::Config::app_log_file();
    let ts = format_local_ts(std::time::SystemTime::now());
    let pid = std::process::id();
    let clean = msg.replace('\r', "").replace('\n', " \\n ");
    let line = format!("[{ts}] [{level}] [{role} pid={pid}] {clean}\n");
    append_app_log(&path, &line, APP_LOG_ROTATE_BYTES);
}

fn append_app_log(path: &Path, line: &str, rotate_bytes: u64) {
    use std::io::Write;
    let Ok(_g) = APP_LOG_LOCK.lock() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() >= rotate_bytes) {
        let backup = path.with_extension("log.1");
        let _ = std::fs::remove_file(&backup);
        let _ = std::fs::rename(path, &backup);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}

/// 以 UTC+8 格式化时间戳为 `YYYY-MM-DD HH:MM:SS`（纯 std 计算，避免引入 chrono/time 依赖）。
fn format_local_ts(now: std::time::SystemTime) -> String {
    let secs = now
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + 8 * 3600;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if mo <= 2 { 1 } else { 0 };
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02}:{s:02}")
}

#[cfg(test)]
mod tests {
    use super::{append_app_log, format_local_ts};
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn format_local_ts_renders_utc8() {
        // 2026-01-01 00:00:00 UTC -> 2026-01-01 08:00:00 UTC+8 (1767225600)
        let ts = format_local_ts(UNIX_EPOCH + Duration::from_secs(1_767_225_600));
        assert_eq!(ts, "2026-01-01 08:00:00");
    }

    #[test]
    fn append_app_log_writes_and_rotates() {
        let dir = std::env::temp_dir().join(format!("zj-applog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app.log");
        append_app_log(&path, "first line\n", 10);
        append_app_log(&path, "second line\n", 10);
        let cur = std::fs::read_to_string(&path).unwrap();
        let bak = std::fs::read_to_string(dir.join("app.log.1")).unwrap();
        assert_eq!(bak, "first line\n");
        assert_eq!(cur, "second line\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}