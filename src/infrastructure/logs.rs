use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::WriteFile;
use windows::Win32::System::Console::{GetStdHandle, STD_OUTPUT_HANDLE};

/// 直接写控制台句柄：日志里可能是 GBK，走 Rust 的 stdout 会做 UTF-8 转换并以
/// os error 87 失败（表现为日志面板启动即退出）。原样字节交给控制台按当前代码页渲染。
fn write_bytes(mut b: &[u8]) -> bool {
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE).unwrap_or(HANDLE::default());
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