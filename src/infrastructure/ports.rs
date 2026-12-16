use std::process::Command;

/// 查系统 TCP 监听表：端口是否出现在 LISTENING 行。失败返回 None 交给 connect 兜底。
fn listening_ipv4(port: u16) -> Option<bool> {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
    };
    const AF_INET: u32 = 2;
    let mut size = 0u32;
    let probe = unsafe {
        GetExtendedTcpTable(None, &mut size, false, AF_INET, TCP_TABLE_OWNER_PID_LISTENER, 0)
    };
    if probe != 122 || size == 0 {
        return None;
    }
    let mut buf: Vec<u64> = vec![0; (size as usize).div_ceil(8)];
    for _ in 0..3 {
        let mut sz = (buf.len() * 8) as u32;
        // saf: GetExtendedTcpTable 只向 pdwsize 指定字节数的缓冲区写入 LISTEN 表；
        // buf 按 8 字节对齐且实际容量不小于 sz，行数取系统返回的 dwNumEntries，切片不越界。
        let rc = unsafe {
            GetExtendedTcpTable(
                Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
                &mut sz,
                false,
                AF_INET,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if rc == 0 {
            let table = buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID;
            // saf: 上一步已校验返回码 0，系统已把完整表写进 buf；计数与行数组同属该表。
            let rows = unsafe {
                let n = (*table).dwNumEntries as usize;
                std::slice::from_raw_parts((*table).table.as_ptr(), n)
            };
            return Some(
                rows.iter()
                    .any(|r| u16::from_be(r.dwLocalPort as u16) == port),
            );
        }
        if rc == 122 && sz as usize > buf.len() * 8 {
            buf = vec![0; (sz as usize).div_ceil(8)];
            continue;
        }
        return None;
    }
    None
}

/// 端口是否已被监听。
/// 直接读系统监听表（微秒级、覆盖所有 IPv4 地址）；API 不可用时退回 connect 探测。
pub fn occupied(port: u16) -> bool {
    if let Some(v) = listening_ipv4(port) {
        return v;
    }
    std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        std::time::Duration::from_millis(300),
    )
    .is_ok()
}

fn pids_on(port: u16) -> Vec<u32> {
    let Ok(out) = Command::new("netstat").args(["-ano"]).output() else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut pids: Vec<u32> = text
        .lines()
        .filter(|l| l.contains("LISTENING"))
        .filter_map(|l| {
            let cols: Vec<&str> = l.split_whitespace().collect();
            let local = cols.get(1)?;
            let p = local.rsplit(':').next()?.parse::<u16>().ok()?;
            if p != port {
                return None;
            }
            cols.last()?.parse::<u32>().ok()
        })
        .collect();
    pids.sort_unstable();
    pids.dedup();
    pids
}

/// 监听该端口的进程：(PID, 进程名)，供强制启动的确认窗展示，避免误杀不明进程
pub fn holders(port: u16) -> Vec<(u32, String)> {
    pids_on(port)
        .into_iter()
        .map(|pid| (pid, process_name(pid)))
        .collect()
}

fn process_name(pid: u32) -> String {
    use std::os::windows::process::CommandExt;
    let out = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .creation_flags(0x0800_0000)
        .output();
    let Ok(out) = out else { return "未知".into() };
    let text = String::from_utf8_lossy(&out.stdout);
    // CSV 首列是映像名，形如 "node.exe","1234",...
    text.lines()
        .next()
        .and_then(|l| l.split(',').next())
        .map(|s| s.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty() && !s.starts_with("INFO"))
        .unwrap_or_else(|| "未知".into())
}

/// 杀掉监听该端口的进程树。返回被杀的 PID。
pub fn kill(port: u16) -> Result<Vec<u32>, String> {
    let pids = pids_on(port);
    if pids.is_empty() {
        return Err(format!("端口 {port} 没有监听进程"));
    }
    for pid in &pids {
        let out = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
    }
    Ok(pids)
}

#[cfg(test)]
mod tests {
    use super::occupied;
    use std::net::TcpListener;

    #[test]
    fn detects_listening_and_free_loopback_ports() {
        let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(occupied(port), "监听中的端口应判为占用");
        drop(l);
        assert!(!occupied(port), "释放后的端口应判为空闲");
    }

    #[test]
    fn detects_wildcard_listener() {
        let l = TcpListener::bind(("0.0.0.0", 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(occupied(port), "0.0.0.0 监听应覆盖 127.0.0.1 探测");
    }
}