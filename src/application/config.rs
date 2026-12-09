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
    cfg.source = path;
    Ok(cfg)
}

/// 合并「完整校验 + 原子落盘」：顺序必须是先校验再备份再 rename。
pub fn save(store: &dyn ConfigStore, cfg: &Config) -> Result<(), String> {
    validate(cfg)?;
    store.write(cfg)
}

pub fn validate(cfg: &Config) -> Result<(), String> {
    cfg.validate_with(|d| Path::new(d).is_dir())
}

/// `/reload` 用例：只重读文件、不校验（与旧行为一致），返回新配置和项目数。
pub fn reload(store: &dyn ConfigStore, path: &Path) -> Result<(Config, usize), String> {
    let raw = store.read_text(path).map_err(|e| format!("读取配置失败: {e}"))?;
    let mut next = store.parse(&raw).map_err(|e| format!("解析配置失败: {e}"))?;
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