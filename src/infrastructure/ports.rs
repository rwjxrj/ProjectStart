use std::process::Command;

/// 端口是否已被监听（用 connect 试探，避免 bind 与 TIME_WAIT 的歧义）
pub fn occupied(port: u16) -> bool {
    std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        std::time::Duration::from_millis(300),
    )
    .is_ok()
}

fn pids_on(port: u16) -> Vec<u32> {
    let Ok(out) = Command::new("netstat").args(["-ano", "-p", "TCP"]).output() else {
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