use crate::domain::config::Config;
use std::path::Path;

/// 配置存储端口：应用层只定义「读文本 / 解析 / 落盘」三件事，具体文件格式和原子写回在基础设施。
pub trait ConfigStore {
    fn read_text(&self, path: &Path) -> std::io::Result<String>;
    fn parse(&self, raw: &str) -> Result<Config, String>;
    fn write(&self, cfg: &Config) -> Result<(), String>;
}

/// 读配置：错误文案保留原有「读取/解析配置失败」前缀，退出码由调用方（CLI/组合根）决定。
pub fn load(store: &dyn ConfigStore, path: Option<std::path::PathBuf>) -> Result<Config, String> {
    let path = path.unwrap_or_else(default_path);
    let raw = store
        .read_text(&path)
        .map_err(|e| format!("读取配置失败 {}: {e}", path.display()))?;
    let mut cfg = store
        .parse(&raw)
        .map_err(|e| format!("解析配置失败 {}: {e}", path.display()))?;
    cfg.validate_shape().map_err(|e| format!("解析配置失败 {}: {e}", path.display()))?;
    cfg.source = path;
    Ok(cfg)
}

/// 合并「结构校验 + 原子落盘」：仅校验字段/id/端口/引用，允许已有项目目录失效（由启动或表单单独检查）。
pub fn save(store: &dyn ConfigStore, cfg: &Config) -> Result<(), String> {
    cfg.validate_shape()?;
    store.write(cfg)
}

/// `/reload` 用例：重读并校验结构，失败时不替换内存配置。
pub fn reload(store: &dyn ConfigStore, path: &Path) -> Result<(Config, usize), String> {
    let raw = store.read_text(path).map_err(|e| format!("读取配置失败: {e}"))?;
    let mut next = store.parse(&raw).map_err(|e| format!("解析配置失败: {e}"))?;
    next.validate_shape().map_err(|e| format!("解析配置失败: {e}"))?;
    next.source = path.to_path_buf();
    let n = next.project.len();
    Ok((next, n))
}

/// 默认配置文件在 exe 同目录
pub fn default_path() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("projectstart.toml")))
        .unwrap_or_else(|| std::path::Path::new("projectstart.toml").to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::{ConfigStore, load, reload};
    use crate::domain::config::{Config, Project};
    use crate::infrastructure::config_store::FileStore;

    #[test]
    fn reload_validates_full_config_and_accepts_valid() {
        let dir = std::env::temp_dir().join(format!("zj-reload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("projectstart.toml");
        let mut cfg = Config {
            daemon: Default::default(),
            zellij: Default::default(),
            project: vec![Project {
                id: "..\\evil".into(),
                name: "bad".into(),
                dir: dir.display().to_string(),
                cmd: "echo x".into(),
                port: None,
                group: None,
            }],
            group: Vec::new(),
            source: path.clone(),
        };
        FileStore.write(&cfg).unwrap();
        let err = reload(&FileStore, &path).unwrap_err();
        assert!(err.contains("解析配置失败"), "{err}");
        assert!(err.contains("非法字符"), "{err}");
        cfg.project[0].id = "ok".into();
        FileStore.write(&cfg).unwrap();
        let (next, n) = reload(&FileStore, &path).unwrap();
        assert_eq!(n, 1);
        assert_eq!(next.source, path);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_checks_shape_but_tolerates_missing_dirs() {
        let dir = std::env::temp_dir().join(format!("zj-load-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("projectstart.toml");
        let mut cfg = Config {
            daemon: Default::default(),
            zellij: Default::default(),
            project: vec![Project {
                id: "..\\evil".into(),
                name: "bad".into(),
                dir: dir.join("not-yet").display().to_string(),
                cmd: "echo x".into(),
                port: None,
                group: None,
            }],
            group: Vec::new(),
            source: path.clone(),
        };
        FileStore.write(&cfg).unwrap();
        let err = load(&FileStore, Some(path.clone())).unwrap_err();
        assert!(err.contains("解析配置失败"), "{err}");
        assert!(err.contains("非法字符"), "{err}");
        cfg.project[0].id = "ok".into();
        FileStore.write(&cfg).unwrap();
        let loaded = load(&FileStore, Some(path)).unwrap();
        assert_eq!(loaded.project.len(), 1);
        assert_eq!(loaded.project[0].id, "ok");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_and_reload_tolerate_missing_project_dirs() {
        let dir = std::env::temp_dir().join(format!("zj-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("projectstart.toml");
        let cfg = Config {
            daemon: Default::default(),
            zellij: Default::default(),
            project: vec![Project {
                id: "stale".into(),
                name: "旧项目".into(),
                dir: dir.join("gone").display().to_string(),
                cmd: "echo hi".into(),
                port: None,
                group: None,
            }],
            group: Vec::new(),
            source: path.clone(),
        };
        super::save(&FileStore, &cfg).unwrap();
        let (reloaded, n) = reload(&FileStore, &path).unwrap();
        assert_eq!(n, 1);
        assert_eq!(reloaded.project[0].name, "旧项目");
        let _ = std::fs::remove_dir_all(&dir);
    }
}