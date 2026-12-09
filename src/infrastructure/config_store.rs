use crate::application::config::ConfigStore;
use crate::domain::config::Config;
use std::path::Path;

/// TOML 文件存储适配器：TOML 编解码、临时文件、`.bak` 备份和 rename 都在这一层
pub struct FileStore;

impl ConfigStore for FileStore {
    fn read_text(&self, path: &Path) -> std::io::Result<String> {
        std::fs::read_to_string(path)
    }

    fn parse(&self, raw: &str) -> Result<Config, String> {
        toml::from_str(raw).map_err(|e| e.to_string())
    }

    /// 先备份成 projectstart.toml.bak，再同目录临时文件 rename 覆盖（不会留下半截文件）
    fn write(&self, cfg: &Config) -> Result<(), String> {
        let text = toml::to_string(cfg).map_err(|e| format!("序列化配置失败: {e}"))?;
        let tmp = cfg.source.with_extension("toml.tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("写 {}: {e}", tmp.display()))?;
        if cfg.source.exists() {
            let bak = cfg.source.with_extension("toml.bak");
            if let Err(e) = std::fs::copy(&cfg.source, &bak) {
                let _ = std::fs::remove_file(&tmp);
                return Err(format!("备份配置 {}: {e}", bak.display()));
            }
        }
        std::fs::rename(&tmp, &cfg.source)
            .map_err(|e| format!("替换 {}: {e}", cfg.source.display()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::FileStore;
    use crate::application::config::ConfigStore;
    use crate::domain::config::{Config, Group, Project};

    fn tmpdir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("zj-cfg-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn empty(dir: &std::path::Path) -> Config {
        Config {
            daemon: Default::default(),
            zellij: Default::default(),
            project: Vec::new(),
            group: Vec::new(),
            source: dir.join("projectstart.toml"),
        }
    }

    fn proj(id: &str, name: &str, dir: &std::path::Path, port: Option<u16>) -> Project {
        Project {
            id: id.into(),
            name: name.into(),
            dir: dir.display().to_string(),
            cmd: "echo hi".into(),
            port,
            group: Some("A".into()),
        }
    }

    #[test]
    fn save_writes_atomically_and_keeps_backup() {
        let d = tmpdir("save");
        let mut c = empty(&d);
        c.group.push(Group { name: "demo".into(), delay_ms: 300 });
        c.project.push(proj("p1", "后端", &d, Some(8088)));
        FileStore.write(&c).unwrap();
        let text = std::fs::read_to_string(&c.source).unwrap();
        assert!(text.contains("demo") && text.contains("8088"));
        // 第一次没有旧文件，不该有备份
        assert!(!c.source.with_extension("toml.bak").exists());
        c.project[0].name = "后端2".into();
        FileStore.write(&c).unwrap();
        let bak = std::fs::read_to_string(c.source.with_extension("toml.bak")).unwrap();
        assert!(bak.contains("后端") && !bak.contains("后端2"));
        let back: Config = toml::from_str(&std::fs::read_to_string(&c.source).unwrap()).unwrap();
        assert_eq!(back.group[0].delay_ms, 300);
        assert_eq!(back.project[0].port, Some(8088));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn failed_backup_leaves_config_and_no_temp_file() {
        let d = tmpdir("bakfail");
        let mut c = empty(&d);
        FileStore.write(&c).unwrap();
        let before = std::fs::read_to_string(&c.source).unwrap();
        // 目录占住备份路径，copy 必然失败
        std::fs::create_dir(c.source.with_extension("toml.bak")).unwrap();
        c.group.push(Group { name: "A".into(), delay_ms: 1 });
        let err = FileStore.write(&c).unwrap_err();
        assert!(err.contains("备份"));
        assert_eq!(std::fs::read_to_string(&c.source).unwrap(), before);
        assert!(!c.source.with_extension("toml.tmp").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}