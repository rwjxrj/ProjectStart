use crate::application;
use crate::domain::config::Config;
use crate::infrastructure::config_store::FileStore;
use crate::infrastructure::http_client::Client;
use crate::infrastructure::{logs, ports, zellij};
use clap::{Parser, Subcommand};
use serde_json::json;
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "projectstart", version, about = "项目启动器 + zellij 分屏管理")]
struct Cli {
    /// 配置文件（默认 projectstart.exe 同目录的 projectstart.toml）
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// 不带子命令时直接开图形界面（双击 exe 即可）
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// 前台跑守护进程（由 up 自动拉起，一般不用手动）
    Daemon,
    /// 启动一组项目并进入 zellij 会话
    Up {
        /// 组名，或单个项目 id/name
        target: String,
        /// 只起进程，不进 zellij
        #[arg(long)]
        no_zellij: bool,
    },
    /// 停止一组项目或 --all
    Down {
        target: Option<String>,
        #[arg(long)]
        all: bool,
    },
    /// 运行状态
    Status,
    /// 列出配置里的组与项目
    Ls,
    /// 看日志，-f 跟随（zellij 面板用的就是它）
    Logs {
        project: String,
        #[arg(short, long)]
        follow: bool,
    },
    /// 进入某组的 zellij 会话
    Attach { group: String },
    /// 杀掉占用端口的进程树
    KillPort { port: u16 },
    /// 打开图形界面（进程控制面板）
    Gui,
}

/// CLI 入口：参数解析、输出与退出码映射都在这一层，main 只把码交给 process::exit。
pub fn run() -> i32 {
    let cli = Cli::parse();
    let cfg = load_or_exit(cli.config.clone());
    match cli.cmd {
        None => gui_start(),
        Some(Cmd::Daemon) => {
            crate::infrastructure::logs::install_panic_hook("daemon");
            let cfg = load_or_exit(cli.config);
            let sup = crate::infrastructure::process::Supervisor::new();
            crate::interfaces::daemon::run(cfg, sup).map(|_| 0).unwrap_or_else(|e| {
                let msg = format!("daemon 启动失败: {e}");
                crate::infrastructure::logs::app_error("daemon", &msg);
                eprintln!("{msg}");
                1
            })
        }
        Some(Cmd::Up { target, no_zellij }) => cmd_up(&cfg, &target, no_zellij),
        Some(Cmd::Down { target, all }) => cmd_down(&cfg, target, all),
        Some(Cmd::Status) => cmd_status(&cfg),
        Some(Cmd::Ls) => cmd_ls(&cfg),
        Some(Cmd::Gui) => gui_start(),
        Some(Cmd::KillPort { port }) => match ports::kill(port) {
            Ok(pids) => {
                println!("已终止端口 {port} 上的进程: {pids:?}");
                0
            }
            Err(e) => {
                eprintln!("{e}");
                1
            }
        },
        Some(Cmd::Logs { project, follow }) => {
            let Some(p) = cfg.find_project(&project) else {
                eprintln!("没有该项目: {project}");
                std::process::exit(1);
            };
            logs::follow(&Config::log_file(&p.id), follow).map(|_| 0).unwrap_or_else(|e| {
                eprintln!("{e}");
                1
            })
        }
        Some(Cmd::Attach { group }) => {
            let bin = cfg.zellij.binary.clone();
            if !zellij::session_exists(&bin, &group) {
                eprintln!("会话 {group} 不存在，先 projectstart up {group}");
                std::process::exit(1);
            }
            std::process::exit(match zellij::enter(&bin, &group, &PathBuf::new()) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            })
        }
    }
}

/// 配置读取/解析失败退 2：这是 CLI 契约，由组合根统一映射，配置层不再自己 exit。
fn load_or_exit(path: Option<PathBuf>) -> Config {
    application::config::load(&FileStore, path).unwrap_or_else(|e| {
        crate::infrastructure::logs::app_error("cli", &e);
        eprintln!("{e}");
        std::process::exit(2)
    })
}

fn gui_start() -> i32 {
    crate::infrastructure::logs::install_panic_hook("gui");
    crate::interfaces::gui::run()
        .map(|_| 0)
        .unwrap_or_else(|e| {
            let msg = format!("GUI 启动失败: {e}");
            crate::infrastructure::logs::app_error("gui", &msg);
            eprintln!("{msg}");
            1
        })
}

fn cmd_up(cfg: &Config, target: &str, no_zellij: bool) -> i32 {
    let c = Client::new(cfg.daemon.port);
    if let Err(e) = c.ensure(&cfg.source) {
        eprintln!("{e}");
        return 1;
    }
    let is_group = matches!(
        application::projects::resolve(cfg, target),
        Some(crate::domain::process::UpTarget::Group(_))
    );
    let body = if is_group {
        json!({ "group": target })
    } else if cfg.find_project(target).is_some() {
        json!({ "project": target })
    } else {
        eprintln!("没有这个组或项目: {target}（projectstart ls 看清单）");
        return 1;
    };
    let resp = match c.call("POST", "/up", Some(body)) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let mut failed = false;
    if let Some(err) = resp.get("error").and_then(|v| v.as_str()) {
        eprintln!("{err}");
        failed = true;
    }
    if let Some(list) = resp.get("projects").and_then(|v| v.as_array()) {
        for p in list {
            let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("?");
            if let Some(err) = p.get("error").and_then(|v| v.as_str()) {
                println!("✗ {name}: {err}");
                failed = true;
            } else {
                let pid = p.get("pid").and_then(|v| v.as_u64()).unwrap_or(0);
                let fresh = p.get("started").and_then(|v| v.as_bool()).unwrap_or(false);
                println!("{} {name} (pid {pid})", if fresh { "▶" } else { "·" });
            }
        }
    }
    if failed || !is_group {
        return if failed { 1 } else { 0 };
    }
    if no_zellij {
        println!("提示: projectstart attach {target}");
        return 0;
    }
    let projects = cfg.projects_of(target);
    let layout = match zellij::write_layout(cfg, target, &projects) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("生成布局失败: {e}");
            return 1;
        }
    };
    match zellij::enter(&cfg.zellij.binary, target, &layout) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

fn cmd_down(cfg: &Config, target: Option<String>, all: bool) -> i32 {
    let c = Client::new(cfg.daemon.port);
    if !c.health() {
        println!("daemon 未运行，没有托管中的进程");
        return 0;
    }
    let body = if all {
        json!({ "all": true })
    } else if let Some(t) = target {
        if cfg.group_names().contains(&t.as_str()) {
            json!({ "group": t })
        } else if cfg.find_project(&t).is_some() {
            json!({ "project": t })
        } else {
            eprintln!("没有这个组或项目: {t}（projectstart ls 看清单）");
            return 1;
        }
    } else {
        eprintln!("需要组名或 --all");
        return 1;
    };
    match c.call("POST", "/down", Some(body)) {
        Ok(v) => {
            println!("{v}");
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

fn cmd_status(cfg: &Config) -> i32 {
    let live = if Client::new(cfg.daemon.port).health() {
        Client::new(cfg.daemon.port)
            .call("GET", "/status", None)
            .ok()
            .and_then(|v| v.get("projects").and_then(|p| p.as_array().cloned()))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    println!("{:<6} {:<16} {:<6} {:<8} PID", "状态", "项目", "端口", "组");
    for p in &cfg.project {
        let row = live.iter().find(|r| r.get("id").and_then(|v| v.as_str()) == Some(&p.id));
        let running = row.and_then(|r| r.get("running")).and_then(|v| v.as_bool()).unwrap_or(false);
        let pid = row.and_then(|r| r.get("pid")).and_then(|v| v.as_u64());
        println!(
            "{:<6} {:<16} {:<6} {:<8} {}",
            if running { "运行中" } else { "已停止" },
            p.name,
            p.port.map(|x| x.to_string()).unwrap_or_else(|| "-".into()),
            p.group.clone().unwrap_or_else(|| "-".into()),
            pid.map(|x| x.to_string()).unwrap_or_default()
        );
    }
    0
}

fn cmd_ls(cfg: &Config) -> i32 {
    for g in &cfg.group {
        let ps = cfg.projects_of(&g.name);
        println!("[{}] {} 个项目 (间隔 {}ms)", g.name, ps.len(), g.delay_ms);
        for p in ps {
            println!(
                "  - {:<16} {}  {}",
                p.name,
                p.port.map(|x| format!(":{x}")).unwrap_or_default(),
                p.cmd
            );
        }
    }
    let orphans: Vec<_> = cfg.project.iter().filter(|p| p.group.is_none()).collect();
    if !orphans.is_empty() {
        println!("[未分组]");
        for p in orphans {
            println!("  - {:<16} {}", p.name, p.cmd);
        }
    }
    0
}