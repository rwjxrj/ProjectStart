use crate::domain::config::{Config, Project};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

// GUI 启动时 FreeConsole 了，无控制台的父进程 spawn 控制台程序会让系统新建一个控制台窗口
// （黑窗一闪、可能抢焦点），所以统一不带窗口；对照 infrastructure/process.rs 的 CREATE_NO_WINDOW
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn quiet(bin: &str) -> Command {
    let mut c = Command::new(bin);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

fn raw(s: &str) -> String {
    // KDL 原始字符串：配置里的路径/命令按字面量写，避免反斜杠转义。
    // 长度按内容里最长的 `"#...` 递增，避免名称含 `"#` 时提前闭合（注入/坏布局）。
    let mut hashes = 1;
    while s.contains(&format!("\"{}", "#".repeat(hashes))) {
        hashes += 1;
    }
    let h = "#".repeat(hashes);
    format!("r{h}\"{s}\"{h}")
}

/// 仅含空白时加引号，保持现有无空格路径的布局原样（cmd/zellij 嵌套引号行为未在实机验证）
fn quote_if_needed(s: &str) -> String {
    if s.chars().any(char::is_whitespace) { format!("\"{s}\"") } else { s.to_string() }
}

fn sanitize(name: &str) -> String {
    name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

/// 生成一组项目的布局：每个项目一个 tab，左日志面板、右同目录 shell。
pub fn write_layout(cfg: &Config, group: &str, projects: &[&Project]) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.display().to_string();
    let cfg_path = cfg.source.display().to_string();
    let exe = quote_if_needed(&exe);
    let cfg_path = quote_if_needed(&cfg_path);
    let ratio = cfg.zellij.log_ratio.clamp(20, 90);
    let mut tabs = String::new();
    for (i, p) in projects.iter().enumerate() {
        let focus = if i == 0 { " focus=true" } else { "" };
        // zellij 的 pane command 只可靠地跑 PATH 里的名字（绝对路径的 exe 会静默不启动），
        // 所以统一用 cmd /k 包一层；/k 还能让命令出错时面板不自动关闭。
        tabs.push_str(&format!(
            "    tab name={name} split_direction=\"vertical\"{focus} {{\n\
             \x20       pane command=\"cmd.exe\" cwd={dir} size=\"{ratio}%\" {{\n\
             \x20           args \"/k\" {cmd}\n\
             \x20       }}\n\
             \x20       pane cwd={dir}\n\
             \x20   }}\n",
            name = raw(&p.name),
            dir = raw(&p.dir),
            cmd = raw(&format!("{exe} --config {cfg_path} logs {} -f", p.id)),
        ));
    }
    let kdl = format!("layout {{\n{tabs}}}\n");
    let dir = layouts_dir().ok_or("找不到 %APPDATA%")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("zj-{}.kdl", sanitize(group)));
    std::fs::write(&path, kdl).map_err(|e| format!("写布局 {}: {e}", path.display()))?;
    Ok(path)
}

fn layouts_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Zellij").join("config").join("layouts"))
}

pub fn layout_path(group: &str) -> Option<PathBuf> {
    Some(layouts_dir()?.join(format!("zj-{}.kdl", sanitize(group))))
}

pub fn session_exists(bin: &str, session: &str) -> bool {
    list_sessions(bin).iter().any(|s| s == session)
}

pub fn list_sessions(bin: &str) -> Vec<String> {
    quiet(bin)
        .args(["list-sessions", "--short"])
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// zellij --session <old> action rename-session <new>
pub fn rename_session(bin: &str, old: &str, new: &str) -> Result<(), String> {
    let out = quiet(bin)
        .args(["--session", old, "action", "rename-session", new])
        .output()
        .map_err(|e| format!("调用 zellij 失败: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn kill_session(bin: &str, name: &str) -> Result<(), String> {
    let out = quiet(bin)
        .args(["kill-session", name])
        .output()
        .map_err(|e| format!("调用 zellij 失败: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    // 已经 EXITED 的会话 kill 不掉，用 delete 清掉
    let out = quiet(bin)
        .args(["delete-session", "--force", name])
        .output()
        .map_err(|e| format!("调用 zellij 失败: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// 在新的 Windows Terminal 窗口里 attach，GUI 自己不占终端
pub fn attach_window(bin: &str, session: &str) -> Result<(), String> {
    Command::new("wt.exe")
        .args([bin, "attach", session])
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("启动 wt.exe 失败: {e}"))
}

/// 会话不存在就用布局新建；已存在就直接挂进去。
pub fn enter(bin: &str, group: &str, layout: &std::path::Path) -> Result<(), String> {
    let mut cmd = Command::new(bin);
    if session_exists(bin, group) {
        cmd.args(["attach", group]);
    } else {
        cmd.arg("--layout")
            .arg(layout.as_os_str())
            .args(["attach", "-c", group]);
    }
    let status = cmd.status().map_err(|e| format!("调用 zellij 失败: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("zellij 退出码 {status}"))
    }
}

#[cfg(test)]
mod tests {
    use super::{quote_if_needed, raw};

    #[test]
    fn raw_string_grows_delimiter_when_content_has_quotes_hash() {
        assert_eq!(raw(r"C:\app"), "r#\"C:\\app\"#");
        assert_eq!(raw(r##"a"#b"##), "r##\"a\"#b\"##");
        assert_eq!(raw(r###"x"##y"###), "r###\"x\"##y\"###");
    }

    #[test]
    fn quotes_only_paths_with_whitespace() {
        assert_eq!(quote_if_needed(r"C:\tools\projectstart.exe"), r"C:\tools\projectstart.exe");
        assert_eq!(
            quote_if_needed(r"C:\Program Files\projectstart.exe"),
            "\"C:\\Program Files\\projectstart.exe\""
        );
    }
}