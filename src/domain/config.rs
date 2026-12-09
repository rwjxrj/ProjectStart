use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Config {
    #[serde(default)]
    pub daemon: DaemonCfg,
    #[serde(default)]
    pub zellij: ZellijCfg,
    #[serde(default)]
    pub project: Vec<Project>,
    #[serde(default)]
    pub group: Vec<Group>,
    /// 配置来源路径（仅内存用，用于把同一份配置传给 daemon）
    #[serde(skip)]
    pub source: PathBuf,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct DaemonCfg {
    #[serde(default = "default_port")]
    pub port: u16,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct ZellijCfg {
    #[serde(default = "default_bin")]
    pub binary: String,
    /// 日志面板占比（百分比），剩下的给 shell
    #[serde(default = "default_ratio")]
    pub log_ratio: u8,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub dir: String,
    pub cmd: String,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub group: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Group {
    pub name: String,
    #[serde(default)]
    pub delay_ms: u64,
}

impl Default for DaemonCfg {
    fn default() -> Self {
        Self { port: default_port() }
    }
}
impl Default for ZellijCfg {
    fn default() -> Self {
        Self { binary: default_bin(), log_ratio: default_ratio() }
    }
}
fn default_port() -> u16 {
    17891
}
fn default_bin() -> String {
    "zellij".into()
}
fn default_ratio() -> u8 {
    65
}

impl Config {
    /// 纯规则校验：目录是否存在由调用方注入，domain 不碰文件系统。
    /// 校验顺序与错误文案是兼容契约，不要顺手调整。
    pub fn validate_with(&self, dir_exists: impl Fn(&str) -> bool) -> Result<(), String> {
        for (i, p) in self.project.iter().enumerate() {
            if p.name.trim().is_empty() {
                return Err("项目名不能为空".into());
            }
            if self.project.iter().skip(i + 1).any(|o| o.name == p.name) {
                return Err(format!("项目名重复: {}", p.name));
            }
            if self.project.iter().skip(i + 1).any(|o| o.id == p.id) {
                return Err(format!("项目 id 重复: {}", p.id));
            }
            if !dir_exists(&p.dir) {
                return Err(format!("目录不存在: {}", p.dir));
            }
        }
        for (i, g) in self.group.iter().enumerate() {
            if g.name.trim().is_empty() {
                return Err("组名不能为空".into());
            }
            if self.group.iter().skip(i + 1).any(|o| o.name == g.name) {
                return Err(format!("组名重复: {}", g.name));
            }
            let mut seen = std::collections::HashSet::new();
            for p in self.project.iter().filter(|p| p.group.as_deref() == Some(g.name.as_str())) {
                if let Some(port) = p.port {
                    if !seen.insert(port) {
                        return Err(format!("组「{}」里端口 {} 重复", g.name, port));
                    }
                }
            }
        }
        for p in &self.project {
            if let Some(g) = &p.group {
                if !self.group.iter().any(|x| &x.name == g) {
                    return Err(format!("项目「{}」指向不存在的组: {g}", p.name));
                }
            }
        }
        Ok(())
    }

    pub fn projects_of(&self, group: &str) -> Vec<&Project> {
        self.project.iter().filter(|p| p.group.as_deref() == Some(group)).collect()
    }

    pub fn group_names(&self) -> Vec<&str> {
        self.group.iter().map(|g| g.name.as_str()).collect()
    }

    pub fn delay_of(&self, group: &str) -> u64 {
        self.group
            .iter()
            .find(|g| g.name == group)
            .map(|g| g.delay_ms)
            .unwrap_or(0)
    }

    pub fn find_project(&self, key: &str) -> Option<&Project> {
        self.project.iter().find(|p| p.id == key || p.name == key)
    }

    pub fn log_dir() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("zj").join("logs")
    }

    /// 控制面令牌文件；端口区分同一用户下的多个 daemon
    pub fn token_file(port: u16) -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("zj").join(format!("daemon-{port}.token"))
    }

    pub fn log_file(&self, id: &str) -> PathBuf {
        Config::log_dir().join(format!("{id}.log"))
    }
}
#[cfg(test)]
mod tests {
    use super::{Config, Group, Project};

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

    fn is_dir(d: &str) -> bool {
        std::path::Path::new(d).is_dir()
    }

    #[test]
    fn validates_names_dirs_and_group_ports() {
        let d = tmpdir("validate");
        let mut c = empty(&d);
        c.group.push(Group { name: "A".into(), delay_ms: 0 });
        c.group.push(Group { name: "A".into(), delay_ms: 0 });
        assert!(c.validate_with(is_dir).unwrap_err().contains("组名重复"));
        c.group.pop();
        c.project.push(proj("p1", "后端", &d, Some(8088)));
        c.project.push(proj("p2", "前端", &d, Some(8088)));
        assert!(c.validate_with(is_dir).unwrap_err().contains("端口 8088 重复"));
        c.project[1].port = Some(5173);
        assert!(c.validate_with(is_dir).is_ok());
        c.project[0].dir = d.join("nope").display().to_string();
        assert!(c.validate_with(is_dir).unwrap_err().contains("目录不存在"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn rejects_duplicate_project_ids() {
        let d = tmpdir("dupid");
        let mut c = empty(&d);
        c.project.push(proj("p1", "甲", &d, None));
        c.project.push(proj("p1", "乙", &d, None));
        assert!(c.validate_with(is_dir).unwrap_err().contains("项目 id 重复"));
        let _ = std::fs::remove_dir_all(&d);
    }
}