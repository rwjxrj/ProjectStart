use crate::domain::config::{Group, Project};
use std::path::PathBuf;

/// 拖入文件生成启动项的结果：成功的项目 + 每个跳过项的中文原因
pub(super) struct Imported {
    pub(super) projects: Vec<Project>,
    pub(super) skipped: Vec<String>,
}

/// 按扩展名生成能在 `cmd /s /k` 里一直跑下去的命令
fn launch_cmd(path: &str, ext: &str) -> Result<String, String> {
    match ext {
        "exe" => Ok(format!("\"{path}\"")),
        "lnk" | "url" => Ok(format!("start \"\" \"{path}\"")),
        "bat" | "cmd" => Ok(format!("call \"{path}\"")),
        "ps1" => Ok(format!(
            "powershell -NoProfile -ExecutionPolicy Bypass -File \"{path}\""
        )),
        _ => Err(format!(
            "不支持 .{ext}（支持 exe / lnk / url / bat / cmd / ps1）"
        )),
    }
}

fn norm_dir(s: &str) -> String {
    s.trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

/// 拖入落点组：当前选中且仍存在的非「未分组」组才生效，否则落到未分组
pub(super) fn target_group<'a>(selected: Option<&'a str>, groups: &[Group]) -> Option<&'a str> {
    selected.filter(|g| *g != "未分组" && groups.iter().any(|x| x.name == *g))
}

/// 把拖入的文件转成启动项：目录/不存在/不支持/已在配置里的文件跳过并给出原因。
/// id 用 `proj_<毫秒>_<n>`，批量拖入不会撞车；名称重名时自动加 ` (2)`。
pub(super) fn from_paths(
    paths: &[PathBuf],
    existing: &[Project],
    group: Option<&str>,
    now_ms: u128,
) -> Imported {
    let mut projects = Vec::new();
    let mut skipped = Vec::new();
    let mut used_names: Vec<String> = existing.iter().map(|p| p.name.to_lowercase()).collect();
    let mut used_ids: Vec<String> = existing.iter().map(|p| p.id.clone()).collect();
    let mut used_sources: Vec<(String, String)> = existing
        .iter()
        .map(|p| (norm_dir(&p.dir), p.cmd.trim().to_lowercase()))
        .collect();
    let mut seq = 0u32;

    for path in paths {
        let shown = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        if !path.is_file() {
            skipped.push(format!("{shown}：不是文件或不存在"));
            continue;
        }
        let Some(parent) = path.parent() else {
            skipped.push(format!("{shown}：取不到所在目录"));
            continue;
        };
        let dir = parent.to_string_lossy().into_owned();
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let cmd = match launch_cmd(&path.to_string_lossy(), &ext) {
            Ok(c) => c,
            Err(e) => {
                skipped.push(format!("{shown}：{e}"));
                continue;
            }
        };
        let src = (norm_dir(&dir), cmd.trim().to_lowercase());
        if used_sources.contains(&src) {
            skipped.push(format!("{shown}：配置里已有同一启动项"));
            continue;
        }
        let base = path
            .file_stem()
            .map(|s| s.to_string_lossy().trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "应用".into());
        let mut name = base.clone();
        let mut n = 1u32;
        while used_names.contains(&name.to_lowercase()) {
            n += 1;
            name = format!("{base} ({n})");
        }
        let id = loop {
            seq += 1;
            let id = format!("proj_{now_ms}_{seq}");
            if !used_ids.contains(&id) {
                break id;
            }
        };
        used_names.push(name.to_lowercase());
        used_ids.push(id.clone());
        used_sources.push(src);
        projects.push(Project {
            id,
            name,
            dir,
            cmd,
            port: None,
            group: group.map(str::to_string),
        });
    }
    Imported { projects, skipped }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "zj-drop-test-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn imports_apps_into_group_with_unique_names_and_ids() {
        let dir = temp_dir("apps");
        let exe = dir.join("My App.exe");
        let lnk = dir.join("My App.lnk");
        let bat = dir.join("run.bat");
        let ps1 = dir.join("tool.ps1");
        for p in [&exe, &lnk, &bat, &ps1] {
            fs::write(p, b"x").unwrap();
        }
        let existing = vec![Project {
            id: "proj_1".into(),
            name: "my app".into(),
            dir: "C:\\elsewhere".into(),
            cmd: "other".into(),
            port: None,
            group: None,
        }];
        let out = from_paths(&[exe.clone(), lnk, bat.clone(), ps1], &existing, Some("开发"), 42);
        assert!(out.skipped.is_empty(), "{:?}", out.skipped);
        let names: Vec<&str> = out.projects.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["My App (2)", "My App (3)", "run", "tool"]);
        let ids: std::collections::HashSet<&str> = out.projects.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids.len(), 4);
        assert!(out.projects.iter().all(|p| p.group.as_deref() == Some("开发")));
        assert!(out.projects[0].cmd.starts_with('"') && out.projects[0].cmd.ends_with('"'));
        assert!(out.projects[1].cmd.starts_with("start \"\" \""));
        assert_eq!(out.projects[2].cmd, format!("call \"{}\"", bat.display()));
        assert!(out.projects[3].cmd.starts_with("powershell -NoProfile"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn drop_target_falls_back_when_selected_group_is_gone_or_ungrouped() {
        let groups = [
            Group { name: "开发".into(), delay_ms: 0 },
            Group { name: "工具".into(), delay_ms: 0 },
        ];
        assert_eq!(target_group(Some("开发"), &groups), Some("开发"));
        assert_eq!(target_group(Some("已删除"), &groups), None);
        assert_eq!(target_group(Some("未分组"), &groups), None);
        assert_eq!(target_group(None, &groups), None);
    }

    #[test]
    fn skips_dirs_unknown_duplicates_and_missing() {
        let dir = temp_dir("skip");
        let sub = dir.join("folder");
        fs::create_dir_all(&sub).unwrap();
        let exe = dir.join("a.exe");
        let txt = dir.join("readme.txt");
        fs::write(&exe, b"x").unwrap();
        fs::write(&txt, b"x").unwrap();
        let existing = vec![Project {
            id: "p".into(),
            name: "a".into(),
            dir: format!("{}\\", dir.display()),
            cmd: format!("\"{}\"", exe.display()),
            port: None,
            group: None,
        }];
        let missing = dir.join("gone.exe");
        let out = from_paths(&[sub.clone(), txt, exe.clone(), missing], &existing, None, 7);
        assert!(out.projects.is_empty());
        assert_eq!(out.skipped.len(), 4, "{:?}", out.skipped);
        assert!(out.skipped[0].contains("不是文件"));
        assert!(out.skipped[1].contains("不支持 .txt"));
        assert!(out.skipped[2].contains("已有同一启动项"));
        assert!(out.skipped[3].contains("不是文件"));
        let _ = fs::remove_dir_all(&dir);
    }
}
