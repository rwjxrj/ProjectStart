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
    /// daemon 端口约束：终端长连接固定使用端口 + 1，0 不能监听，65535 加一溢出
    pub fn check_daemon_port(port: u16) -> Result<(), String> {
        if port == 0 || port == u16::MAX {
            Err("daemon 端口必须在 1..=65534（终端端口 = daemon 端口 + 1）".into())
        } else {
            Ok(())
        }
    }

    /// 纯规则校验：目录是否存在由调用方注入，domain 不碰文件系统。
    /// 校验顺序与错误文案是兼容契约，不要顺手调整。
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn validate_with(&self, dir_exists: impl Fn(&str) -> bool) -> Result<(), String> {
        self.validate_inner(Some(&dir_exists))
    }

    /// 仅校验字段与引用关系，不要求项目目录存在；启动加载用它拦截非法 id/重复端口等，
    /// 同时允许用户先启动再修正示例配置里尚不存在的目录。
    pub fn validate_shape(&self) -> Result<(), String> {
        self.validate_inner(None)
    }

    fn validate_inner(&self, dir_exists: Option<&dyn Fn(&str) -> bool>) -> Result<(), String> {
        Self::check_daemon_port(self.daemon.port)?;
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
            if let Some(check) = dir_exists && !check(&p.dir) {
                return Err(format!("项目「{}」的目录不存在: {}", p.name, p.dir));
            }
            if p.id.trim().is_empty() {
                return Err("项目 id 不能为空".into());
            }
            if p.id.chars().any(|c| {
                c.is_whitespace()
                    || c.is_control()
                    || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            }) {
                return Err(format!(
                    "项目 id 含非法字符（不能空白/控制字符或 <>:\"/\\|?*）: {}",
                    p.id
                ));
            }
            if p.cmd.trim().is_empty() {
                return Err(format!("项目「{}」的命令不能为空", p.name));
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
                if let Some(port) = p.port && !seen.insert(port) {
                    return Err(format!("组「{}」里端口 {} 重复", g.name, port));
                }
            }
        }
        for p in &self.project {
            if let Some(g) = &p.group && !self.group.iter().any(|x| &x.name == g) {
                return Err(format!("项目「{}」指向不存在的组: {g}", p.name));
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

    fn data_dir() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("zj")
    }

    pub fn log_dir() -> PathBuf {
        Self::data_dir().join("logs")
    }

    /// 控制面令牌文件；端口区分同一用户下的多个 daemon
    pub fn token_file(port: u16) -> PathBuf {
        Self::data_dir().join(format!("daemon-{port}.token"))
    }

    /// GUI / daemon 自身的本地诊断日志（与受管项目日志分开）
    pub fn app_log_file() -> PathBuf {
        Self::data_dir().join("app.log")
    }

    /// 日志文件名：非法字符替换为 `_`，防止手动编辑的 id 通过 `..\` / 绝对路径写出日志目录
    fn log_stem(id: &str) -> String {
        let mut s: String = id
            .chars()
            .map(|c| {
                if c.is_control() || c.is_whitespace() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        let base = s.split('.').next().unwrap_or("").to_ascii_uppercase();
        let digits = base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.as_bytes()[3].is_ascii_digit()
            && base.as_bytes()[3] != b'0';
        if matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL") || digits {
            s.insert(0, '_');
        }
        s
    }

    pub fn log_file(id: &str) -> PathBuf {
        Config::log_dir().join(format!("{}.log", Config::log_stem(id)))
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
        c.daemon.port = 0;
        assert!(c.validate_with(is_dir).unwrap_err().contains("daemon 端口"));
        c.daemon.port = u16::MAX;
        assert!(c.validate_with(is_dir).unwrap_err().contains("daemon 端口"));
        c.daemon.port = 17891;
        c.project[0].dir = d.join("nope").display().to_string();
        let dir_err = c.validate_with(is_dir).unwrap_err();
        assert!(dir_err.contains("目录不存在"), "{dir_err}");
        assert!(dir_err.contains("后端"), "{dir_err}");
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

    #[test]
    fn rejects_unsafe_project_ids() {
        let d = tmpdir("badid");
        let mut c = empty(&d);
        c.project.push(proj(r"..\evil", "甲", &d, None));
        c.project[0].group = None;
        assert!(c.validate_with(is_dir).unwrap_err().contains("id 含非法字符"));
        c.project[0].id = "a b".into();
        assert!(c.validate_with(is_dir).unwrap_err().contains("id 含非法字符"));
        c.project[0].id = String::new();
        assert!(c.validate_with(is_dir).unwrap_err().contains("id 不能为空"));
        c.project[0].id = "demo_web".into();
        assert!(c.validate_with(is_dir).is_ok());
        c.project[0].cmd = "  ".into();
        assert!(c.validate_with(is_dir).unwrap_err().contains("命令不能为空"));
        c.project[0].cmd = "echo hi".into();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn log_stem_stays_inside_log_dir() {
        assert_eq!(Config::log_stem("proj_1"), "proj_1");
        assert_eq!(Config::log_stem(r"..\evil"), ".._evil");
        assert_eq!(Config::log_stem(r"C:\x"), "C__x");
        assert_eq!(Config::log_stem("a b"), "a_b");
        assert_eq!(Config::log_stem("CON"), "_CON");
        assert_eq!(Config::log_stem("com1.txt"), "_com1.txt");
        let path = Config::log_file(r"..\evil");
        assert_eq!(path.parent().map(|p| p.to_path_buf()), Some(Config::log_dir()));
    }
}