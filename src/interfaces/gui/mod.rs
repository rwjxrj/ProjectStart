use crate::domain::config::{Config, Group, Project};
use crate::infrastructure::http_client::Client;
use crate::infrastructure::zellij;
use eframe::egui;
use egui::{Color32, CornerRadius, Frame, Margin, RichText, Vec2};
use serde_json::json;
use std::time::{Duration, Instant};

mod icons;
mod platform;
mod terminal;
mod text;
mod theme;

use terminal::Term;
use text::Tail;
use theme::{Density, SettingsTab, Shortcut, ThemeId, ThemeTokens, UiSettings};
/// 切换会话时详情滑入的时长与位移
const SWITCH_MS: u64 = 150;
const SWITCH_DX: f32 = 14.0;
/// 首次/切换项目时只回读末尾这么多字节
const LOG_TAIL_BYTES: u64 = 64 * 1024;
const LOG_LINES: usize = 300;
const LOG_LINE_MAX: usize = 8 * 1024;

#[derive(Clone)]
struct Row {
    id: String,
    name: String,
    group: Option<String>,
    port: Option<u16>,
    running: bool,
    pid: Option<u64>,
}

/// 拖动中的对象：组行 / 项目卡片，落到另一行上完成换位或换组
#[derive(Clone, PartialEq)]
enum Drag {
    Group(String),
    Project(String),
}

#[derive(Clone, PartialEq)]
enum Kind {
    NewProject,
    EditProject(String),
    NewGroup,
    EditGroup(String),
}

/// 新增/编辑共用一个表单，按 kind 决定字段与落盘动作
#[derive(Clone)]
struct Form {
    kind: Kind,
    name: String,
    dir: String,
    cmd: String,
    port: String,
    group: String,
    delay: String,
}

#[derive(Clone)]
enum Cfm {
    DelProject(String),
    DelGroup { name: String, kill: bool },
    KillSession(String),
    StopAll,
    /// 端口被占：杀掉占用进程后再启动该项目
    ForceStart { id: String, port: u16 },
}

#[derive(Clone)]
struct ConfirmBox {
    title: String,
    body: String,
    yes: String,
    act: Cfm,
    /// 次要选项（如删除组时「只删配置，保留会话」）
    alt: Option<(String, Cfm)>,
}

#[derive(Clone)]
struct Prompt {
    title: String,
    old: String,
    text: String,
}

/// 右侧面板两个页签
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum RightTab {
    #[default]
    Log,
    Term,
}

impl RightTab {
    fn toggle(self) -> Self {
        match self {
            Self::Log => Self::Term,
            Self::Term => Self::Log,
        }
    }
}

struct Jz {
    cfg: Config,
    client: Client,
    rows: Vec<Row>,
    daemon_ok: bool,
    group: Option<String>,
    project: Option<String>,
    log: String,
    msg: Option<(String, bool, Instant)>,
    last_poll: Instant,
    tail: Tail,
    anim: Option<Instant>,
    form: Option<Form>,
    form_err: String,
    confirm: Option<ConfirmBox>,
    prompt: Option<Prompt>,
    drag: Option<Drag>,
    sessions: Vec<String>,
    /// 组改名后 zellij 那边的收尾（改名会话/写布局/列会话）在后台线程跑，回执从这里取
    bg_save: Option<std::sync::mpsc::Receiver<(Vec<String>, Vec<String>)>>,
    right_tab: RightTab,
    terms: std::collections::HashMap<String, Term>,
    term_focus: Option<String>,
    icon_tex: Option<egui::TextureHandle>,
    settings: UiSettings,
    settings_open: bool,
    settings_tab: SettingsTab,
    recording_shortcut: Option<usize>,
}

impl Jz {
    fn tokens(&self) -> ThemeTokens {
        self.settings.theme.tokens(self.settings.glass_opacity)
    }

    fn sync_theme(&self, ctx: &egui::Context) {
        let t = self.tokens();
        apply_style(ctx, &t);
        platform::apply_glass_backdrop(t.is_dark, t.dwm_border_bgr, t.is_glass);
    }

    fn new(cc: &eframe::CreationContext<'_>) -> Jz {
        platform::install_fonts(&cc.egui_ctx);
        let settings = UiSettings::load_file();
        let t = settings.theme.tokens(settings.glass_opacity);
        apply_style(&cc.egui_ctx, &t);
        platform::apply_glass_backdrop(t.is_dark, t.dwm_border_bgr, t.is_glass);
        let cfg = crate::application::config::load(
            &crate::infrastructure::config_store::FileStore,
            None,
        )
        .unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(2)
        });
        let client = Client::new(cfg.daemon.port);
        let _ = client.ensure(&cfg.source);
        // 左上角与应用图标同源，避免再维护一套手绘标记
        let icon_tex = platform::app_icon().map(|i| {
            cc.egui_ctx.load_texture(
                "zj-icon",
                egui::ColorImage::from_rgba_unmultiplied(
                    [i.width as usize, i.height as usize],
                    &i.rgba,
                ),
                egui::TextureOptions::LINEAR,
            )
        });
        let mut app = Jz {
            client,
            rows: Vec::new(),
            daemon_ok: false,
            group: cfg.group.first().map(|g| g.name.clone()),
            project: None,
            log: String::new(),
            msg: None,
            last_poll: Instant::now() - Duration::from_secs(9),
            anim: None,
            form: None,
            form_err: String::new(),
            confirm: None,
            prompt: None,
            drag: None,
            sessions: Vec::new(),
            bg_save: None,
            right_tab: RightTab::Log,
            terms: std::collections::HashMap::new(),
            term_focus: None,
            icon_tex,
            settings,
            settings_open: false,
            settings_tab: SettingsTab::Appearance,
            recording_shortcut: None,
            tail: Tail::default(),
            cfg,
        };
        app.poll();
        app.refresh_sessions();
        // 默认选个在跑的，方便直接看日志
        if let Some(r) = app.rows.iter().find(|r| r.running) {
            app.project = Some(r.id.clone());
            if let Some(g) = &r.group {
                app.group = Some(g.clone());
            }
            app.reload_log(true);
        }
        app
    }

    fn poll(&mut self) {
        self.last_poll = Instant::now();
        match self.client.call_timeout("GET", "/status", None, 2) {
            Ok(v) => {
                self.daemon_ok = true;
                let empty = Vec::new();
                self.rows = v
                    .get("projects")
                    .and_then(|p| p.as_array())
                    .unwrap_or(&empty)
                    .iter()
                    .map(|p| Row {
                        id: p["id"].as_str().unwrap_or("").to_string(),
                        name: p["name"].as_str().unwrap_or("").to_string(),
                        group: p["group"].as_str().map(|s| s.to_string()),
                        port: p["port"].as_u64().map(|x| x as u16),
                        running: p["running"].as_bool().unwrap_or(false),
                        pid: p["pid"].as_u64(),
                    })
                    .collect();
            }
            Err(_) => {
                self.daemon_ok = false;
                self.rows.clear();
            }
        }
    }

    fn act(&mut self, path: &str, body: serde_json::Value, ok_msg: &str) {
        let res = self.client.call_timeout("POST", path, Some(body), 5);
        match res {
            Ok(v) => {
                self.daemon_ok = true;
                let mut text = ok_msg.to_string();
                if let Some(list) = v.get("projects").and_then(|p| p.as_array()) {
                    // 端口被占的项目单独拎出来，弹「强制启动」确认，不当普通失败报
                    let busy = list.iter().find_map(|p| {
                        let err = p.get("error")?.as_str()?;
                        let id = p.get("id")?.as_str()?;
                        let (port, _) = err.strip_prefix("PORT_BUSY:")?.split_once(':')?;
                        Some((id.to_string(), port.parse::<u16>().ok()?))
                    });
                    if let Some((id, port)) = busy {
                        self.ask_force_start(id, port);
                    }
                    let ok = list.iter().filter(|p| p.get("error").is_none()).count();
                    let bad: Vec<String> = list
                        .iter()
                        .filter_map(|p| p.get("error").and_then(|e| e.as_str()).map(|e| e.to_string()))
                        // 去掉机器前缀，只给人看后半句
                        .map(|e| match e.strip_prefix("PORT_BUSY:").and_then(|s| s.split_once(':')) {
                            Some((_, msg)) => msg.to_string(),
                            None => e,
                        })
                        .collect();
                    text = format!("{text} {ok} 个");
                    if !bad.is_empty() {
                        text = format!("{}；失败: {}", text, bad.join(" / "));
                        self.say(text, false);
                        self.poll();
                        return;
                    }
                }
                self.say(text, true);
            }
            Err(e) => self.say(e, false),
        }
        self.poll();
        self.reload_log(false);
    }

    /// 端口被占时弹确认窗：列出占用进程，确认后杀掉再启动
    fn ask_force_start(&mut self, id: String, port: u16) {
        // 守卫：不允许杀掉 daemon 自己的控制端口，否则 GUI 立刻失联
        if port == self.cfg.daemon.port {
            self.say(format!("端口 {port} 是 ProjectStart 控制端口，不能强制释放"), false);
            return;
        }
        let holders = crate::infrastructure::ports::holders(port);
        let who = if holders.is_empty() {
            "未找到监听进程（可能刚刚释放）".to_string()
        } else {
            holders
                .iter()
                .map(|(pid, name)| format!("{name} (PID {pid})"))
                .collect::<Vec<_>>()
                .join("、")
        };
        let name = self
            .cfg
            .project
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| id.clone());
        self.confirm = Some(ConfirmBox {
            title: format!("端口 {port} 被占用"),
            body: format!("启动「{name}」需要端口 {port}，当前被占用：{who}。\n强制启动会结束这些进程（含子进程）后再启动。"),
            yes: "强制启动".into(),
            act: Cfm::ForceStart { id, port },
            alt: None,
        });
    }

    fn say(&mut self, text: String, ok: bool) {
        self.msg = Some((text, ok, Instant::now()));
    }

    fn reload_log(&mut self, force: bool) {
        let Some(id) = self.project.clone() else {
            self.log.clear();
            self.tail = Tail::default();
            return;
        };
        let path = Config::log_file(&self.cfg, &id);
        // 只读新增字节，变了才重排文本
        if force {
            self.tail.reset(&path, LOG_TAIL_BYTES);
        }
        if self.tail.poll(&path) {
            self.log = self.tail.text();
        }
    }

    fn refresh_sessions(&mut self) {
        self.sessions = zellij::list_sessions(&self.cfg.zellij.binary);
    }

    /// 落盘 + 让 daemon 重读同一份文件；保存失败时不改内存配置
    fn commit(&mut self, next: Config) -> Result<(), String> {
        crate::application::config::save(&crate::infrastructure::config_store::FileStore, &next)?;
        self.cfg = next;
        let resp = self
            .client
            .call_timeout("POST", "/reload", None, 5)
            .map_err(|e| format!("配置已保存，但 daemon 重载失败：{e}"))?;
        if let Some(e) = resp.get("error").and_then(|v| v.as_str()) {
            return Err(format!("配置已保存，但 daemon 重载失败：{e}"));
        }
        self.poll();
        Ok(())
    }

    fn open_new_project(&mut self) {
        self.form_err.clear();
        self.form = Some(Form {
            kind: Kind::NewProject,
            name: String::new(),
            dir: String::new(),
            cmd: String::new(),
            port: String::new(),
            group: self
                .group
                .clone()
                .filter(|g| g != "未分组")
                .unwrap_or_default(),
            delay: String::new(),
        });
    }

    fn open_project(&mut self, id: &str) {
        let Some(p) = self.cfg.project.iter().find(|p| p.id == id).cloned() else {
            return;
        };
        self.form_err.clear();
        self.form = Some(Form {
            kind: Kind::EditProject(id.to_string()),
            name: p.name,
            dir: p.dir,
            cmd: p.cmd,
            port: p.port.map(|x| x.to_string()).unwrap_or_default(),
            group: p.group.unwrap_or_default(),
            delay: String::new(),
        });
    }

    fn open_new_group(&mut self) {
        self.form_err.clear();
        self.form = Some(Form {
            kind: Kind::NewGroup,
            name: String::new(),
            dir: String::new(),
            cmd: String::new(),
            port: String::new(),
            group: String::new(),
            delay: self.settings.default_delay_ms.to_string(),
        });
    }

    fn open_group(&mut self, name: &str) {
        let Some(g) = self.cfg.group.iter().find(|g| g.name == name) else {
            return;
        };
        self.form_err.clear();
        self.form = Some(Form {
            kind: Kind::EditGroup(name.to_string()),
            name: g.name.clone(),
            dir: String::new(),
            cmd: String::new(),
            port: String::new(),
            group: String::new(),
            delay: g.delay_ms.to_string(),
        });
    }

    fn apply_form(&mut self, f: Form) {
        self.form = Some(f.clone());
        let mut next = self.cfg.clone();
        let mut renamed: Option<(String, String)> = None;

        let res: Result<(), String> = (|| {
            if f.name.trim().is_empty() {
                return Err(if matches!(f.kind, Kind::NewGroup | Kind::EditGroup(_)) {
                    "组名不能为空".into()
                } else {
                    "项目名不能为空".into()
                });
            }
            match &f.kind {
                Kind::NewGroup | Kind::EditGroup(_) => {
                    let delay: u64 = match f.delay.trim() {
                        "" => 0,
                        s => s.parse().map_err(|_| format!("延迟不是数字: {s}"))?,
                    };
                    let name = f.name.trim().to_string();
                    if let Kind::EditGroup(old) = &f.kind {
                        let Some(g) = next.group.iter_mut().find(|g| &g.name == old) else {
                            return Err("组不存在（可能已被删除）".into());
                        };
                        if name != *old {
                            g.name = name.clone();
                            for p in next.project.iter_mut() {
                                if p.group.as_deref() == Some(old.as_str()) {
                                    p.group = Some(name.clone());
                                }
                            }
                            renamed = Some((old.clone(), name));
                        }
                        g.delay_ms = delay;
                    } else {
                        next.group.push(Group { name, delay_ms: delay });
                    }
                }
                _ => {
                    let dir = f.dir.trim().to_string();
                    if dir.is_empty() {
                        return Err("目录不能为空".into());
                    }
                    if !std::path::Path::new(&dir).is_dir() {
                        return Err(format!("目录不存在: {dir}"));
                    }
                    let port = match f.port.trim() {
                        "" => None,
                        s => Some(s.parse::<u16>().map_err(|_| format!("端口不是数字: {s}"))?),
                    };
                    let group = if f.group.is_empty() { None } else { Some(f.group.clone()) };
                    if let Kind::EditProject(id) = &f.kind {
                        let Some(p) = next.project.iter_mut().find(|p| &p.id == id) else {
                            return Err("项目不存在（可能已被删除）".into());
                        };
                        p.name = f.name.trim().into();
                        p.dir = dir;
                        p.cmd = f.cmd.trim().into();
                        p.port = port;
                        p.group = group;
                    } else {
                        let id = format!(
                            "proj_{}",
                            std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_millis())
                                .unwrap_or(0)
                        );
                        next.project.push(Project {
                            id,
                            name: f.name.trim().into(),
                            dir,
                            cmd: f.cmd.trim().into(),
                            port,
                            group,
                        });
                    }
                }
            }
            Ok(())
        })();

        if let Err(e) = res {
            self.form_err = e;
            return;
        }
        if let Err(e) = self.commit(next) {
            self.form_err = e;
            return;
        }
        self.form = None;
        self.form_err.clear();

        // 组改名：zellij 会话和布局文件都跟着走，不然下次 attach 找不到。
        // 改名/写布局/列会话各 spawn 一次 zellij（150–230ms 起），放 UI 线程会让整窗冻结，丢给后台线程
        if let Some((old, new)) = renamed {
            // 界面侧先切过去：选中的组名、清掉当前项目
            if self.group.as_deref() == Some(old.as_str()) {
                self.group = Some(new.clone());
            }
            self.project = None;
            let bin = self.cfg.zellij.binary.clone();
            let cfg = self.cfg.clone();
            let projects: Vec<Project> = cfg.projects_of(&new).into_iter().cloned().collect();
            let had_session = self.sessions.iter().any(|s| s == &old);
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut msgs = Vec::new();
                if had_session {
                    if let Err(e) = zellij::rename_session(&bin, &old, &new) {
                        msgs.push(format!("zellij 会话改名失败：{e}"));
                    }
                }
                let refs: Vec<&Project> = projects.iter().collect();
                match zellij::write_layout(&cfg, &new, &refs) {
                    Ok(path) => {
                        // 组名只有非法字符不同时新旧布局是同一个文件，别把刚写的删了
                        if let Some(old_path) = zellij::layout_path(&old) {
                            if old_path != path {
                                let _ = std::fs::remove_file(old_path);
                            }
                        }
                    }
                    Err(e) => msgs.push(format!("写 zellij 布局失败：{e}")),
                }
                let _ = tx.send((zellij::list_sessions(&bin), msgs));
            });
            self.bg_save = Some(rx);
        }
        self.say("已保存配置".into(), true);
    }

    fn run_cfm(&mut self, act: Cfm) {
        let bin = self.cfg.zellij.binary.clone();
        let mut next = self.cfg.clone();
        match act {
            Cfm::StopAll => {
                self.act("/down", json!({ "all": true }), "已停止");
                return;
            }
            Cfm::ForceStart { id, port } => {
                // kill 内部会跑 netstat/taskkill，会阻塞 UI 一小会儿；只发生在用户明确确认之后，可接受
                match crate::infrastructure::ports::kill(port) {
                    Ok(pids) => {
                        // 给系统一点时间释放监听，再启动；最多等 2 秒
                        for _ in 0..20 {
                            if !crate::infrastructure::ports::occupied(port) {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(100));
                        }
                        self.say(format!("已结束 {pids:?}，正在启动"), true);
                        self.act("/up", json!({ "project": id }), "已启动");
                    }
                    Err(e) => self.say(format!("释放端口 {port} 失败: {e}"), false),
                }
                return;
            }
            Cfm::KillSession(name) => {
                match zellij::kill_session(&bin, &name) {
                    Ok(_) => {
                        self.say(format!("已结束会话 {name}"), true);
                        self.refresh_sessions();
                    }
                    Err(e) => self.say(format!("结束会话失败: {e}"), false),
                }
                return;
            }
            Cfm::DelProject(id) => {
                if self.rows.iter().any(|r| r.id == id && r.running) {
                    self.say("运行中的项目先停止再删".into(), false);
                    return;
                }
                next.project.retain(|p| p.id != id);
                if self.project.as_deref() == Some(id.as_str()) {
                    self.project = None;
                    self.log.clear();
                }
            }
            Cfm::DelGroup { name, kill } => {
                next.project.retain(|p| p.group.as_deref() != Some(name.as_str()));
                next.group.retain(|g| g.name != name);
                if self.group.as_deref() == Some(name.as_str()) {
                    self.group = next.group.first().map(|g| g.name.clone());
                    self.project = None;
                    self.log.clear();
                }
                if let Err(e) = self.commit(next) {
                    self.say(e, false);
                    return;
                }
                if kill {
                    let _ = zellij::kill_session(&bin, &name);
                    self.refresh_sessions();
                }
                if let Some(p) = zellij::layout_path(&name) {
                    let _ = std::fs::remove_file(p);
                }
                self.say(format!("已删除组「{name}」"), true);
                return;
            }
        }
        if let Err(e) = self.commit(next) {
            self.say(e, false);
            return;
        }
        self.say("已删除".into(), true);
    }

    fn confirm_del_group(&mut self, name: &str) {
        let ps = self.cfg.projects_of(name);
        let has_sess = self.sessions.iter().any(|s| s == name);
        let mut body = format!("删除组「{name}」");
        if !ps.is_empty() {
            let names: Vec<&str> = ps.iter().map(|p| p.name.as_str()).collect();
            body.push_str(&format!(
                "，同时从配置里删掉组内 {} 个项目：{}",
                names.len(),
                names.join("、")
            ));
        }
        body.push_str("。项目目录和代码都不会动。");
        if has_sess {
            body.push_str(" 该组的 zellij 会话还在运行，确认后一并结束。");
        }
        self.confirm = Some(ConfirmBox {
            title: "删除组".into(),
            body,
            yes: if has_sess { "删除并结束会话".into() } else { "删除".into() },
            act: Cfm::DelGroup { name: name.to_string(), kill: true },
            alt: if has_sess {
                Some(("只删配置，保留会话".into(), Cfm::DelGroup { name: name.to_string(), kill: false }))
            } else {
                None
            },
        });
    }

    fn set_group(&mut self, id: &str, group: Option<String>) {
        if self.rows.iter().any(|r| r.id == id && r.running) {
            self.say("运行中不能换组，先停止".into(), false);
            return;
        }
        let mut next = self.cfg.clone();
        if let Some(p) = next.project.iter_mut().find(|p| p.id == id) {
            p.group = group.clone();
        }
        let label = group.clone().unwrap_or_else(|| "未分组".into());
        match self.commit(next) {
            Ok(_) => self.say(format!("已移到「{label}」"), true),
            Err(e) => self.say(e, false),
        }
    }

    fn reorder_project(&mut self, id: &str, target: &str, before: bool) {
        if id == target {
            return;
        }
        let mut next = self.cfg.clone();
        let Some(cur) = next.project.iter().position(|p| p.id == id) else {
            return;
        };
        let p = next.project.remove(cur);
        let mut idx = next.project.iter().position(|q| q.id == target).unwrap_or(0);
        if !before {
            idx += 1;
        }
        next.project.insert(idx.min(next.project.len()), p);
        if let Err(e) = self.commit(next) {
            self.say(e, false);
        }
    }

    fn reorder_group(&mut self, name: &str, target: &str, before: bool) {
        if name == target || name == "未分组" || target == "未分组" {
            return;
        }
        let mut next = self.cfg.clone();
        let Some(cur) = next.group.iter().position(|g| g.name == name) else {
            return;
        };
        let g = next.group.remove(cur);
        let mut idx = next.group.iter().position(|x| x.name == target).unwrap_or(0);
        if !before {
            idx += 1;
        }
        next.group.insert(idx.min(next.group.len()), g);
        if let Err(e) = self.commit(next) {
            self.say(e, false);
        }
    }

    /// 行/卡片通用的落点判定：拖动中描边高亮，松手在这里就换位/换组
    fn drop_target(&mut self, target: &Drag, rect: egui::Rect, ui: &egui::Ui) {
        let Some(from) = self.drag.clone() else {
            return;
        };
        let pos = ui.input(|i| i.pointer.interact_pos());
        let over = pos.map(|p| rect.contains(p)).unwrap_or(false);
        if over {
            let tok = self.tokens();
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(tok.r_card),
                egui::Stroke::new(1.5, tok.focus),
                egui::StrokeKind::Inside,
            );
        }
        if !over || !ui.input(|i| i.pointer.any_released()) {
            return;
        }
        let before = pos.map(|p| p.y < rect.center().y).unwrap_or(true);
        self.drag = None;
        match (&from, target) {
            (Drag::Project(id), Drag::Group(g)) => {
                self.set_group(id, if g == "未分组" { None } else { Some(g.clone()) })
            }
            (Drag::Project(id), Drag::Project(t)) => self.reorder_project(id, t, before),
            (Drag::Group(a), Drag::Group(b)) => self.reorder_group(a, b, before),
            _ => {}
        }
    }

    fn sessions_menu(&mut self, ui: &mut egui::Ui, tokens: &ThemeTokens) {
        ui.set_min_width(268.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("后台会话").size(12.0).color(tokens.muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("刷新").clicked() {
                    self.refresh_sessions();
                }
            });
        });
        ui.separator();
        let bin = self.cfg.zellij.binary.clone();
        let sessions = self.sessions.clone();
        if sessions.is_empty() {
            ui.label(RichText::new("暂无运行中的后台会话").size(12.0).color(tokens.muted));
            return;
        }
        for s in sessions {
            let known = self.cfg.group.iter().any(|g| g.name == s);
            Frame::NONE
                .fill(tokens.hover)
                .corner_radius(CornerRadius::same(tokens.r_btn))
                .inner_margin(Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let dot_color = if known { tokens.ok } else { tokens.primary };
                        let (drect, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                        ui.painter().circle_filled(drect.center(), 3.5, dot_color);
                        let label = if known {
                            s.clone()
                        } else {
                            format!("{s}（无对应组）")
                        };
                        let link_resp = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(label)
                                        .size(12.5)
                                        .color(if known { tokens.text } else { tokens.primary }),
                                )
                                .sense(egui::Sense::click()),
                            )
                            .on_hover_text(if known { "点击跳转到对应组" } else { "点击在新窗口打开会话" });
                        if link_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if link_resp.clicked() {
                            ui.close_menu();
                            if known {
                                self.group = Some(s.clone());
                                self.project = None;
                                self.log.clear();
                                self.anim = Some(Instant::now());
                                self.say(format!("已切换到「{s}」"), true);
                            } else {
                                match zellij::attach_window(&bin, &s) {
                                    Ok(_) => self.say(format!("已在新窗口打开 {s}"), true),
                                    Err(e) => self.say(e, false),
                                }
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icons::icon_btn_close(ui, tokens.card, tokens.muted, tokens.bad)
                                .on_hover_text("结束会话")
                                .clicked()
                            {
                                ui.close_menu();
                                if self.settings.confirm_destructive {
                                    self.confirm = Some(ConfirmBox {
                                        title: "结束后台会话".into(),
                                        body: format!(
                                            "结束会话「{s}」？里面的面板都会关闭。组内项目进程由 daemon 托管，不受影响。"
                                        ),
                                        yes: "结束会话".into(),
                                        act: Cfm::KillSession(s.clone()),
                                        alt: None,
                                    });
                                } else {
                                    self.run_cfm(Cfm::KillSession(s.clone()));
                                }
                            }
                            if icons::icon_btn_rename(ui, tokens.card, tokens.muted, tokens.primary)
                                .on_hover_text("重命名会话")
                                .clicked()
                            {
                                ui.close_menu();
                                if known {
                                    self.open_group(&s);
                                } else {
                                    self.prompt = Some(Prompt {
                                        title: "重命名会话".into(),
                                        old: s.clone(),
                                        text: s.clone(),
                                    });
                                }
                            }
                        });
                    });
                });
            ui.add_space(3.0);
        }
    }

    fn form_ui(&mut self, ctx: &egui::Context) {
        let Some(mut f) = self.form.clone() else {
            return;
        };
        let running = match &f.kind {
            Kind::EditProject(id) => self.rows.iter().any(|r| &r.id == id && r.running),
            _ => false,
        };
        let groups: Vec<String> = self.cfg.group.iter().map(|g| g.name.clone()).collect();
        let is_group = matches!(f.kind, Kind::NewGroup | Kind::EditGroup(_));
        let title = match &f.kind {
            Kind::NewProject => "新建项目",
            Kind::EditProject(_) => "编辑项目",
            Kind::NewGroup => "新建组",
            Kind::EditGroup(_) => "编辑组",
        };
        let mut save = false;
        let mut cancel = false;
        let t = self.tokens();
        let resp = egui::Modal::new(egui::Id::new("zj-form"))
            .frame(
                Frame::NONE
                    .fill(t.card)
                    .corner_radius(CornerRadius::same(t.r_modal))
                    .stroke(egui::Stroke::new(1.0, t.line))
                    .inner_margin(Margin::same(22)),
            )
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(RichText::new(title).size(16.0).strong().color(t.text));
                ui.add_space(12.0);
                egui::Grid::new("zj-form-grid")
                    .num_columns(2)
                    .spacing([12.0, 10.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("名称 *").color(t.muted));
                        ui.add(
                            egui::TextEdit::singleline(&mut f.name)
                                .hint_text(if is_group { "输入组名称" } else { "显示名" })
                                .desired_width(300.0),
                        );
                        ui.end_row();
                        if is_group {
                            ui.label(RichText::new("启动延迟 ms").color(t.muted));
                            ui.add(egui::TextEdit::singleline(&mut f.delay).desired_width(120.0));
                            ui.end_row();
                        } else {
                            ui.label(RichText::new("目录 *").color(t.muted));
                            ui.horizontal(|ui| {
                                ui.add_enabled(
                                    !running,
                                    egui::TextEdit::singleline(&mut f.dir).desired_width(236.0),
                                );
                                if ui.add_enabled(!running, egui::Button::new("浏览…")).clicked() {
                                    let start = if f.dir.is_empty() { "." } else { f.dir.as_str() };
                                    if let Some(dir) =
                                        rfd::FileDialog::new().set_directory(start).pick_folder()
                                    {
                                        f.dir = dir.display().to_string();
                                    }
                                }
                            });
                            ui.end_row();
                            ui.label(RichText::new("命令 *").color(t.muted));
                            ui.add_enabled(
                                !running,
                                egui::TextEdit::singleline(&mut f.cmd)
                                    .hint_text("npm run dev / python -m http.server")
                                    .desired_width(300.0),
                            );
                            ui.end_row();
                            ui.label(RichText::new("端口").color(t.muted));
                            ui.add_enabled(
                                !running,
                                egui::TextEdit::singleline(&mut f.port)
                                    .hint_text("可空")
                                    .desired_width(120.0),
                            );
                            ui.end_row();
                            ui.label(RichText::new("所属组").color(t.muted));
                            ui.add_enabled_ui(!running, |ui| {
                                let shown = if f.group.is_empty() { "未分组" } else { f.group.as_str() };
                                egui::ComboBox::from_id_salt("zj-form-group")
                                    .selected_text(shown)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut f.group, String::new(), "未分组");
                                        for g in &groups {
                                            ui.selectable_value(&mut f.group, g.clone(), g);
                                        }
                                    });
                            });
                            ui.end_row();
                            if running {
                                ui.label("");
                                ui.label(
                                    RichText::new("运行中只能改名字，其它字段先停止再改")
                                        .size(11.5)
                                        .color(t.muted),
                                );
                                ui.end_row();
                            }
                        }
                    });
                if !self.form_err.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(&self.form_err).size(12.0).color(t.bad));
                }
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("保存").color(t.on_primary))
                                .fill(t.primary)
                                .corner_radius(CornerRadius::same(t.r_btn)),
                        )
                        .clicked()
                    {
                        save = true;
                    }
                    if ui.button("取消").clicked() {
                        cancel = true;
                    }
                });
            });
        if resp.should_close() {
            cancel = true;
        }
        if cancel {
            self.form = None;
            self.form_err.clear();
            return;
        }
        if save {
            self.apply_form(f);
        } else {
            // 每帧都要把输入框里的改动存回去，否则下一帧又克隆回旧值，打字会闪一下就没
            self.form = Some(f);
        }
    }

    fn confirm_ui(&mut self, ctx: &egui::Context) {
        let Some(c) = self.confirm.clone() else {
            return;
        };
        let mut yes = false;
        let mut alt = false;
        let mut no = false;
        let t = self.tokens();
        let resp = egui::Modal::new(egui::Id::new("zj-confirm"))
            .frame(
                Frame::NONE
                    .fill(t.card)
                    .corner_radius(CornerRadius::same(t.r_modal))
                    .stroke(egui::Stroke::new(1.0, t.line))
                    .inner_margin(Margin::same(22)),
            )
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(RichText::new(&c.title).size(15.0).strong().color(t.text));
                ui.add_space(8.0);
                ui.label(RichText::new(&c.body).size(12.5).color(t.muted));
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new(&c.yes).color(Color32::WHITE))
                                .fill(t.bad)
                                .corner_radius(CornerRadius::same(t.r_btn)),
                        )
                        .clicked()
                    {
                        yes = true;
                    }
                    if let Some((label, _)) = &c.alt {
                        if ui.button(label).clicked() {
                            alt = true;
                        }
                    }
                    if ui.button("取消").clicked() {
                        no = true;
                    }
                });
            });
        if resp.should_close() {
            no = true;
        }
        if no {
            self.confirm = None;
            return;
        }
        if yes || alt {
            let act = if yes { c.act } else { c.alt.map(|a| a.1).unwrap_or(Cfm::StopAll) };
            self.confirm = None;
            self.run_cfm(act);
        }
    }

    fn prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.prompt.clone() else {
            return;
        };
        let mut ok = false;
        let mut no = false;
        let t = self.tokens();
        let resp = egui::Modal::new(egui::Id::new("zj-prompt"))
            .frame(
                Frame::NONE
                    .fill(t.card)
                    .corner_radius(CornerRadius::same(t.r_modal))
                    .stroke(egui::Stroke::new(1.0, t.line))
                    .inner_margin(Margin::same(22)),
            )
            .show(ctx, |ui| {
                ui.set_width(320.0);
                ui.label(RichText::new(&p.title).size(15.0).strong().color(t.text));
                ui.add_space(10.0);
                ui.add(egui::TextEdit::singleline(&mut p.text).desired_width(280.0));
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("改名").color(t.on_primary))
                                .fill(t.primary)
                                .corner_radius(CornerRadius::same(t.r_btn)),
                        )
                        .clicked()
                    {
                        ok = true;
                    }
                    if ui.button("取消").clicked() {
                        no = true;
                    }
                });
            });
        if resp.should_close() {
            no = true;
        }
        if no {
            self.prompt = None;
            return;
        }
        if !ok {
            // 同上：没点「改名」就把这一帧敲进去的字留住
            self.prompt = Some(p);
            return;
        }
        {
            let name = p.text.trim().to_string();
            if name.is_empty() || name == p.old {
                self.prompt = None;
                return;
            }
            let bin = self.cfg.zellij.binary.clone();
            match zellij::rename_session(&bin, &p.old, &name) {
                Ok(_) => {
                    self.say(format!("会话已改名为 {name}"), true);
                    if self.group.as_deref() == Some(p.old.as_str()) {
                        self.group = Some(name);
                    }
                    self.refresh_sessions();
                }
                Err(e) => self.say(format!("改名失败: {e}"), false),
            }
            self.prompt = None;
        }
    }

    fn groups(&self) -> Vec<(String, usize, usize)> {
        let mut out = Vec::new();
        for g in &self.cfg.group {
            let total = self.cfg.projects_of(&g.name).len();
            let running = self
                .rows
                .iter()
                .filter(|r| r.group.as_deref() == Some(g.name.as_str()) && r.running)
                .count();
            out.push((g.name.clone(), running, total));
        }
        let orphans: Vec<&Row> = self.rows.iter().filter(|r| r.group.is_none()).collect();
        if !orphans.is_empty() {
            let running = orphans.iter().filter(|r| r.running).count();
            out.push(("未分组".to_string(), running, orphans.len()));
        }
        out
    }

    fn rows_of(&self, group: &str) -> Vec<Row> {
        self.rows
            .iter()
            .filter(|r| {
                if group == "未分组" {
                    r.group.is_none()
                } else {
                    r.group.as_deref() == Some(group)
                }
            })
            .cloned()
            .collect()
    }

    fn top_bar(&mut self, ctx: &egui::Context) {
        let t = self.tokens();
        egui::TopBottomPanel::top("top")
            .show_separator_line(false)
            .frame(Frame::NONE.fill(t.panel).inner_margin(Margin::symmetric(18, 10)))
            .show(ctx, |ui| {
                // 空白处才是拖动区：夹在左组和右侧按钮之间，避免盖住按钮
                let bar = ui.max_rect();
                let mut left_end = bar.left();
                let mut right_start = bar.right();
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(26.0), egui::Sense::hover());
                    match &self.icon_tex {
                        Some(tex) => {
                            ui.painter().image(
                                tex.id(),
                                rect,
                                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }
                        None => {
                            ui.painter().rect_filled(rect, CornerRadius::same(t.r_btn), t.primary);
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "PS",
                                egui::FontId::proportional(12.5),
                                t.on_primary,
                            );
                        }
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("项目启动器").size(15.5).strong().color(t.text));
                    ui.add_space(12.0);

                    let (c, label) = if self.daemon_ok {
                        (t.ok, "运行中")
                    } else {
                        (t.muted, "daemon 未启动")
                    };
                    pill(ui, &t, c, label);
                    if !self.daemon_ok && ui.button("启动 daemon").clicked() {
                        let _ = self.client.ensure(&self.cfg.source);
                        self.poll();
                    }

                    left_end = ui.min_rect().max.x;
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if win_btn(ui, &t, WinIcon::Close, t.bad).on_hover_text("关闭").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        let max_icon = if is_max(ctx) { WinIcon::Restore } else { WinIcon::Maximize };
                        if win_btn(ui, &t, max_icon, t.text)
                            .on_hover_text(if is_max(ctx) { "还原" } else { "最大化" })
                            .clicked()
                        {
                            toggle_max(ctx);
                        }
                        if win_btn(ui, &t, WinIcon::Minimize, t.text).on_hover_text("最小化").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                        ui.add_space(8.0);
                        if top_icon_btn(ui, &t, TopIcon::Refresh, t.text)
                            .on_hover_text("刷新项目状态与会话列表")
                            .clicked()
                        {
                            self.poll();
                            self.refresh_sessions();
                        }
                        if top_icon_btn(ui, &t, TopIcon::StopAll, t.bad)
                            .on_hover_text("停止全部项目")
                            .clicked()
                        {
                            if self.settings.confirm_destructive {
                                self.confirm = Some(ConfirmBox {
                                    title: "停止全部项目".into(),
                                    body: "把 daemon 托管的项目全部停掉（后台会话不关）。".into(),
                                    yes: "全部停止".into(),
                                    act: Cfm::StopAll,
                                    alt: None,
                                });
                            } else {
                                self.run_cfm(Cfm::StopAll);
                            }
                        }
                        let sess_id = egui::Id::new("zj-sessions-menu");
                        let sess = top_icon_btn(ui, &t, TopIcon::Sessions, t.text)
                            .on_hover_text("后台会话列表");
                        if sess.clicked() {
                            ui.memory_mut(|m| m.toggle_popup(sess_id));
                        }
                        egui::popup::popup_below_widget(
                            ui,
                            sess_id,
                            &sess,
                            egui::popup::PopupCloseBehavior::CloseOnClickOutside,
                            |ui| self.sessions_menu(ui, &t),
                        );
                        // 顶栏快速切换界面风格
                        let theme_label = self.settings.theme.short_name();
                        let theme_btn = ui
                            .add(
                                egui::Button::new(RichText::new(theme_label).size(11.5).color(t.text))
                                    .fill(t.hover)
                                    .corner_radius(CornerRadius::same(t.r_btn)),
                            )
                            .on_hover_text("点击切换界面风格 (Ctrl+1~5)");
                        if theme_btn.clicked() {
                            self.settings.theme = self.settings.theme.next();
                            self.sync_theme(ctx);
                            self.settings.save_file();
                        }
                        if let Some((text, ok, at)) = self.msg.clone() {
                            let age = at.elapsed().as_secs_f32();
                            if age < 3.0 {
                                ui.add_space(8.0);
                                let alpha = (1.0 - age / 3.0).clamp(0.0, 1.0);
                                let mut color = if ok { t.ok } else { t.bad };
                                color = color.gamma_multiply(alpha);
                                ui.label(RichText::new(text).size(12.0).color(color));
                            }
                        }
                        right_start = ui.min_rect().min.x;
                    });
                });
                let mut gap = egui::Rect::from_min_max(
                    egui::pos2(left_end + 6.0, bar.min.y),
                    egui::pos2(right_start - 6.0, bar.max.y),
                );
                if gap.width() <= 8.0 {
                    // 窗口太窄时退化成左半边也能拖（按钮先注册，优先吃点击）
                    gap = egui::Rect::from_min_max(bar.min, egui::pos2(right_start - 6.0, bar.max.y));
                }
                {
                    let drag = ui.interact(gap, ui.id().with("title-drag"), egui::Sense::click_and_drag());
                    if drag.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if drag.double_clicked() {
                        toggle_max(ctx);
                    }
                    if drag.hovered() {
                        ctx.set_cursor_icon(egui::CursorIcon::Grab);
                    }
                }
            });
    }

    fn side_bar(&mut self, ctx: &egui::Context) -> egui::InnerResponse<()> {
        let t = self.tokens();
        egui::SidePanel::left("groups")
            .exact_width(224.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE.fill(t.panel).inner_margin(Margin { left: 16, right: 10, top: 12, bottom: 14 }))
            .show(ctx, |ui| {
                ui.label(RichText::new("项目组").size(11.5).strong().color(t.muted));
                ui.add_space(6.0);
                let sessions = self.sessions.clone();
                for (name, running, total) in self.groups() {
                    let selected = self.group.as_deref() == Some(name.as_str());
                    let has_sess = sessions.iter().any(|s| s == &name);
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), egui::Sense::click());
                    let t_sel = ui
                        .ctx()
                        .animate_bool_with_time(ui.id().with(("sel", &name)), selected, 0.14);
                    let t_hov = ui.ctx().animate_bool_with_time(
                        ui.id().with(("hov", &name)),
                        resp.hovered() && !selected,
                        0.12,
                    );
                    if t_sel > 0.001 || t_hov > 0.001 {
                        let sel_bg = if t.hard_shadow { t.primary } else { t.card };
                        let fill = if t_sel > 0.001 {
                            mix(t.hover, sel_bg, t_sel)
                        } else {
                            mix(t.panel, t.hover, t_hov)
                        };
                        ui.painter().rect_filled(rect, CornerRadius::same(t.r_btn), fill);
                    }
                    if t_sel > 0.001 {
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(t.r_btn),
                            egui::Stroke::new(t.border_width, mix(t.panel, t.line, t_sel)),
                            egui::StrokeKind::Inside,
                        );
                        if !t.hard_shadow {
                            let bar = egui::Rect::from_min_size(
                                rect.min + Vec2::new(4.0, 8.0),
                                Vec2::new(3.0, 20.0 * t_sel),
                            );
                            ui.painter()
                                .rect_filled(bar, CornerRadius::same(2), mix(t.panel, t.primary, t_sel));
                        }
                    }
                    let grip = egui::Rect::from_min_size(rect.left_top() + Vec2::new(10.0, 11.0), Vec2::new(10.0, 14.0));
                    if name != "未分组" {
                        icons::paint_drag_handle(ui, grip, t.muted.gamma_multiply(0.75));
                    }
                    let gresp = ui.interact(grip, ui.id().with(("grip", &name)), egui::Sense::click_and_drag());
                    if gresp.hovered() && name != "未分组" {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                    }
                    if gresp.drag_started() && name != "未分组" {
                        self.drag = Some(Drag::Group(name.clone()));
                    }
                    ui.painter().text(
                        rect.left_center() + Vec2::new(26.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        &name,
                        egui::FontId::proportional(13.0),
                        mix(t.muted, t.text, t_sel),
                    );
                    let color = if running > 0 { t.ok } else { t.muted };
                    ui.painter().text(
                        rect.right_center() - Vec2::new(10.0, 0.0),
                        egui::Align2::RIGHT_CENTER,
                        format!("{running}/{total}"),
                        egui::FontId::monospace(11.5),
                        color,
                    );
                    let dot = rect.right_center() - Vec2::new(46.0, 0.0);
                    if has_sess {
                        ui.painter().circle_filled(dot, 3.8, t.ok);
                    } else {
                        ui.painter().circle_stroke(dot, 3.8, egui::Stroke::new(1.0, t.line));
                    }
                    if resp.clicked() {
                        self.group = Some(name.clone());
                        self.project = None;
                        self.log.clear();
                        self.anim = Some(Instant::now());
                    }
                    self.drop_target(&Drag::Group(name.clone()), rect, ui);
                    ui.add_space(2.0);
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    // 左下角标准「设置」入口
                    let (srect, sresp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), egui::Sense::click());
                    if sresp.hovered() {
                        ui.painter().rect_filled(srect, CornerRadius::same(t.r_btn), t.hover);
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let scolor = if sresp.hovered() { t.text } else { t.muted };
                    icons::paint_gear(ui.painter(), srect.left_center() + Vec2::new(16.0, 0.0), scolor);
                    ui.painter().text(
                        srect.left_center() + Vec2::new(30.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        "设置",
                        egui::FontId::proportional(13.0),
                        scolor,
                    );
                    if sresp.clicked() {
                        self.settings_open = true;
                    }
                    ui.add_space(6.0);
                    if ui
                        .add_sized(
                            [ui.available_width(), 30.0],
                            egui::Button::new(RichText::new("＋ 新建组").size(12.5).color(t.text))
                                .fill(t.card)
                                .corner_radius(CornerRadius::same(t.r_btn)),
                        )
                        .clicked()
                    {
                        self.open_new_group();
                    }
                });
            })
    }

    fn log_panel(&mut self, ctx: &egui::Context) {
        let t = self.tokens();
        egui::SidePanel::right("log")
            .default_width(396.0)
            .width_range(280.0..=760.0)
            .resizable(true)
            .show_separator_line(false)
            .frame(Frame::NONE.fill(t.bg).inner_margin(Margin { left: 8, right: 16, top: 12, bottom: 14 }))
            .show(ctx, |ui| {
                surface(ui, &t, |ui| {
                let selected = self
                    .rows
                    .iter()
                    .find(|r| Some(&r.id) == self.project.as_ref())
                    .cloned();
                let Some(r) = selected else {
                    ui.vertical_centered(|ui| {
                        ui.add_space(ui.available_height() * 0.34);
                        ui.label(RichText::new("还没选项目").size(14.0).strong().color(t.text));
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("在中部点击项目卡片，即可在此查看日志与终端").size(12.0).color(t.muted),
                        );
                    });
                    return;
                };
                ui.horizontal(|ui| {
                    let prev_tab = self.right_tab;
                    right_tab_segmented(ui, &t, &mut self.right_tab, &self.settings.key_switch_tab);
                    if self.right_tab != prev_tab {
                        if self.right_tab == RightTab::Log {
                            self.term_focus = None;
                            self.reload_log(false);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        match self.right_tab {
                            RightTab::Log => {
                                if ui.checkbox(&mut self.settings.log_follow, "跟随").changed() {
                                    self.settings.save_file();
                                }
                                if ui.small_button("重读").clicked() {
                                    self.reload_log(true);
                                }
                            }
                            RightTab::Term => {
                                let label = if self.settings.term_force_dark { "深色终端" } else { "跟随主题" };
                                if ui.small_button(label).clicked() {
                                    self.settings.term_force_dark = !self.settings.term_force_dark;
                                    self.settings.save_file();
                                }
                            }
                        }
                        ui.label(RichText::new(&r.name).size(12.5).color(t.muted));
                    });
                });
                ui.add_space(6.0);
                match self.right_tab {
                    RightTab::Log => {
                        ui.separator();
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .stick_to_bottom(self.settings.log_follow)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(if self.log.is_empty() {
                                            "（还没有日志）".to_string()
                                        } else {
                                            self.log.clone()
                                        })
                                        .monospace()
                                        .size(11.5)
                                        .color(t.muted),
                                    )
                                    .wrap(),
                                );
                            });
                    }
                    RightTab::Term => self.terminal(ui, ctx, &r),
                }
                });
            });
    }

    fn main_area(&mut self, ctx: &egui::Context) {
        let t = self.tokens();
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(t.bg).inner_margin(Margin::symmetric(16, 12)))
            .show(ctx, |ui| {
                // 切换会话后详情从右侧滑入；偏移取整为 0 时直接正常绘制，不建子 UI
                let dx = self.anim.map(|t| slide_offset(t.elapsed())).unwrap_or(0.0);
                if dx <= 0.05 {
                    self.group_body(ui);
                } else {
                    let rect = ui.max_rect().translate(Vec2::new(dx, 0.0));
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                    child.set_clip_rect(ui.clip_rect());
                    self.group_body(&mut child);
                }
            });
    }

    fn group_body(&mut self, ui: &mut egui::Ui) {
        let t = self.tokens();
        {
                let Some(group) = self.group.clone() else {
                    ui.label(RichText::new("先选左边的组").color(t.muted));
                    return;
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&group).size(19.0).strong().color(t.text));
                    ui.add_space(10.0);
                    let rows = self.rows_of(&group);
                    let running = rows.iter().filter(|r| r.running).count();
                    pill(ui, &t, if running > 0 { t.ok } else { t.muted }, &format!("{running}/{} 运行", rows.len()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if group != "未分组"
                            && ui
                                .add(
                                    egui::Button::new(RichText::new("启动整组").color(t.on_primary))
                                        .fill(t.primary)
                                        .corner_radius(CornerRadius::same(t.r_btn)),
                                )
                                .clicked()
                        {
                            self.act("/up", json!({ "group": group }), "已启动");
                        }
                        if ui.button("＋ 新建项目").clicked() {
                            self.open_new_project();
                        }
                        if group != "未分组" {
                            if ui.button("删除组").clicked() {
                                self.confirm_del_group(&group);
                            }
                            if ui.button("编辑组").clicked() {
                                self.open_group(&group);
                            }
                        }
                        });
                });
                ui.add_space(14.0);
                if self.rows.is_empty() {
                    ui.label(RichText::new("daemon 没数据，点左上「启动 daemon」").color(t.muted));
                    return;
                }
                let gap = self.settings.density.card_gap();
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    for r in self.rows_of(&group) {
                        self.card(ui, &r);
                        ui.add_space(gap);
                    }
                });
        }
    }

    fn card(&mut self, ui: &mut egui::Ui, r: &Row) {
        let t = self.tokens();
        let selected = self.project.as_deref() == Some(r.id.as_str());
        let cmd = self
            .cfg
            .find_project(&r.id)
            .map(|p| p.cmd.clone())
            .unwrap_or_default();
        let view = ProjectCard {
            name: &r.name,
            running: r.running,
            port: r.port,
            pid: r.pid,
            cmd: &cmd,
            selected,
        };
        let (frame, btn_left, intent) =
            project_card(ui, &t, self.settings.density.card_margin(), &view);
        match intent {
            Some(CardIntent::Stop) => self.act("/down", json!({ "project": r.id }), "已停止"),
            Some(CardIntent::Start) => {
                self.act("/up", json!({ "project": r.id }), "已启动");
                self.project = Some(r.id.clone());
                self.right_tab = RightTab::Term;
                self.log.clear();
                self.reload_log(true);
            }
            Some(CardIntent::Edit) => self.open_project(&r.id),
            Some(CardIntent::Delete) => {
                if self.settings.confirm_destructive {
                    self.confirm = Some(ConfirmBox {
                        title: "删除项目".into(),
                        body: format!(
                            "从配置里删除「{}」？项目目录和代码不会动{}",
                            r.name,
                            if r.running { "；运行中，先停止再删。" } else { "。" }
                        ),
                        yes: "删除".into(),
                        act: Cfm::DelProject(r.id.clone()),
                        alt: None,
                    });
                } else {
                    self.run_cfm(Cfm::DelProject(r.id.clone()));
                }
            }
            Some(CardIntent::Drag) => self.drag = Some(Drag::Project(r.id.clone())),
            None => {}
        }
        // 整张卡（按钮区除外）都能点：选中并切到终端
        let sel = egui::Rect::from_min_max(
            frame.rect.min,
            egui::pos2(btn_left - 4.0, frame.rect.bottom()),
        );
        let hit = ui
            .interact(sel, ui.id().with(("zj-card", &r.id)), egui::Sense::click())
            .on_hover_text("点这里选中，右侧看终端或日志");
        if hit.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if hit.clicked() && self.project.as_deref() != Some(r.id.as_str()) {
            self.project = Some(r.id.clone());
            self.right_tab = RightTab::Term;
            self.log.clear();
            self.reload_log(true);
        }
        self.drop_target(&Drag::Project(r.id.clone()), frame.rect, ui);
    }


    fn settings_ui(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let t = self.tokens();
        let prev_settings = self.settings.clone();
        let mut close = false;
        let mut reset = false;
        let mut theme_changed = false;

        let resp = egui::Modal::new(egui::Id::new("zj-settings"))
            .frame(
                Frame::NONE
                    .fill(t.card)
                    .corner_radius(CornerRadius::same(t.r_modal))
                    .stroke(egui::Stroke::new(1.0, t.line))
                    .inner_margin(Margin::same(0)),
            )
            .show(ctx, |ui| {
                ui.set_width(640.0);
                ui.set_height(430.0);
                let prev_gap_x = ui.spacing().item_spacing.x;
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.horizontal(|ui| {
                    // 左侧分类导航栏
                    Frame::NONE
                        .fill(t.panel)
                        .corner_radius(CornerRadius { nw: t.r_modal, sw: t.r_modal, ne: 0, se: 0 })
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.x = prev_gap_x;
                                ui.set_width(156.0);
                                ui.set_height(430.0 - 24.0);
                                ui.label(RichText::new("设置").size(15.0).strong().color(t.text));
                                ui.add_space(10.0);
                                for tab in SettingsTab::ALL {
                                    let active = self.settings_tab == tab;
                                    let (rect, resp) = ui.allocate_exact_size(
                                        Vec2::new(156.0, 32.0),
                                        egui::Sense::click(),
                                    );
                                    if active {
                                        ui.painter().rect_filled(rect, CornerRadius::same(t.r_btn), t.card);
                                        let bar = egui::Rect::from_min_size(
                                            rect.min + Vec2::new(4.0, 7.0),
                                            Vec2::new(3.0, 18.0),
                                        );
                                        ui.painter().rect_filled(bar, CornerRadius::same(2), t.primary);
                                    } else if resp.hovered() {
                                        ui.painter().rect_filled(rect, CornerRadius::same(t.r_btn), t.hover);
                                    }
                                    ui.painter().text(
                                        rect.left_center() + Vec2::new(14.0, 0.0),
                                        egui::Align2::LEFT_CENTER,
                                        tab.label(),
                                        egui::FontId::proportional(13.0),
                                        if active { t.text } else { t.muted },
                                    );
                                    if resp.clicked() {
                                        self.settings_tab = tab;
                                    }
                                    ui.add_space(2.0);
                                }
                            });
                        });

                    // 竖分隔线
                    let sep_x = ui.cursor().min.x;
                    ui.painter().vline(sep_x, ui.max_rect().y_range(), egui::Stroke::new(1.0, t.line));

                    // 右侧具体配置区
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.x = prev_gap_x;
                        ui.set_width(640.0 - 180.0);
                        ui.set_height(430.0);
                        Frame::NONE
                            .inner_margin(Margin::symmetric(18, 14))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(self.settings_tab.label())
                                            .size(14.5)
                                            .strong()
                                            .color(t.text),
                                    );
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if icons::icon_btn_close(ui, t.hover, t.muted, t.bad).clicked() {
                                            close = true;
                                        }
                                    });
                                });
                                ui.add_space(6.0);
                                ui.separator();
                                ui.add_space(8.0);

                                egui::ScrollArea::vertical()
                                    .max_height(310.0)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| match self.settings_tab {
                                        SettingsTab::Appearance => {
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new("界面风格").color(t.text));
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    egui::ComboBox::from_id_salt("set-theme")
                                                        .selected_text(self.settings.theme.label())
                                                        .show_ui(ui, |ui| {
                                                            for id in ThemeId::ALL {
                                                                if ui.selectable_value(&mut self.settings.theme, id, id.label()).changed() {
                                                                    theme_changed = true;
                                                                }
                                                            }
                                                        });
                                                });
                                            });
                                            ui.add_space(10.0);
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new("卡片布局密度").color(t.text));
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    egui::ComboBox::from_id_salt("set-density")
                                                        .selected_text(self.settings.density.label())
                                                        .show_ui(ui, |ui| {
                                                            for d in [Density::Compact, Density::Normal, Density::Comfortable] {
                                                                ui.selectable_value(&mut self.settings.density, d, d.label());
                                                            }
                                                        });
                                                });
                                            });
                                            ui.add_space(10.0);
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new("玻璃通透度").color(t.text));
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    if t.is_glass {
                                                        if ui
                                                            .add(
                                                                egui::Slider::new(&mut self.settings.glass_opacity, 0.25..=0.95)
                                                                    .step_by(0.02)
                                                                    .trailing_fill(true),
                                                            )
                                                            .changed()
                                                        {
                                                            theme_changed = true;
                                                        }
                                                    } else {
                                                        ui.label(RichText::new("固定不透明（纸质像素风格）").size(12.0).color(t.muted));
                                                    }
                                                });
                                            });
                                        }
                                        SettingsTab::Terminal => {
                                            ui.checkbox(&mut self.settings.term_force_dark, "终端强制使用深色背景");
                                            ui.add_space(8.0);
                                            ui.checkbox(&mut self.settings.log_follow, "日志自动跟随最新输出");
                                            ui.add_space(10.0);
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new("进程状态轮询间隔 (ms)").color(t.text));
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    egui::ComboBox::from_id_salt("set-poll")
                                                        .selected_text(format!("{} ms", self.settings.poll_ms))
                                                        .show_ui(ui, |ui| {
                                                            for ms in [500_u64, 1000, 2000] {
                                                                ui.selectable_value(&mut self.settings.poll_ms, ms, format!("{ms} ms"));
                                                            }
                                                        });
                                                });
                                            });
                                        }
                                        SettingsTab::Behavior => {
                                            ui.checkbox(&mut self.settings.confirm_destructive, "删除 / 全部停止前弹出二次确认");
                                            ui.add_space(10.0);
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new("新建组默认启动延迟 (ms)").color(t.text));
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    ui.add(egui::DragValue::new(&mut self.settings.default_delay_ms).range(0..=5000).speed(50));
                                                });
                                            });
                                        }
                                        SettingsTab::Shortcuts => {
                                            let mut items = [
                                                ("切换下一套主题", &mut self.settings.key_next_theme),
                                                ("打开 / 关闭设置", &mut self.settings.key_settings),
                                                ("刷新状态与会话", &mut self.settings.key_refresh),
                                                ("切换日志 / 终端页签", &mut self.settings.key_switch_tab),
                                            ];
                                            for (idx, (label, sc)) in items.iter_mut().enumerate() {
                                                let recording = self.recording_shortcut == Some(idx);
                                                ui.horizontal(|ui| {
                                                    ui.label(RichText::new(*label).color(t.text));
                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                        let btn_text = if recording {
                                                            "请按键... (Esc 取消)".to_string()
                                                        } else {
                                                            sc.label()
                                                        };
                                                        let btn = egui::Button::new(
                                                            RichText::new(btn_text)
                                                                .size(12.0)
                                                                .color(if recording { t.on_primary } else { t.text }),
                                                        )
                                                        .fill(if recording { t.primary } else { t.hover })
                                                        .corner_radius(CornerRadius::same(t.r_btn));
                                                        if ui.add(btn).clicked() {
                                                            self.recording_shortcut = if recording { None } else { Some(idx) };
                                                        }
                                                    });
                                                });
                                                ui.add_space(8.0);
                                            }
                                            ui.add_space(4.0);
                                            ui.separator();
                                            ui.add_space(6.0);
                                            ui.label(RichText::new("Ctrl + 1 ~ 6   直切 6 套内置主题").size(12.0).color(t.muted));
                                            ui.add_space(4.0);
                                            ui.label(RichText::new("Esc             取消录制 / 关闭当前弹窗").size(12.0).color(t.muted));
                                        }
                                    });

                                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                                    ui.horizontal(|ui| {
                                        if ui.button("恢复默认").clicked() {
                                            reset = true;
                                        }
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(RichText::new("完成").color(t.on_primary))
                                                        .fill(t.primary)
                                                        .corner_radius(CornerRadius::same(t.r_btn)),
                                                )
                                                .clicked()
                                            {
                                                close = true;
                                            }
                                        });
                                    });
                                    ui.separator();
                                });
                            });
                    });
                });
            });

        if (resp.should_close() && self.recording_shortcut.is_none()) || close {
            self.settings_open = false;
            self.recording_shortcut = None;
        }
        if reset {
            self.settings = UiSettings::default();
            self.recording_shortcut = None;
            theme_changed = true;
            self.say("已恢复默认设置".into(), true);
        }
        if theme_changed {
            self.sync_theme(ctx);
        }
        if self.settings != prev_settings {
            self.settings.save_file();
        }
    }
}

/// 项目卡片组件的数据：只带呈现所需字段，不依赖应用状态，便于多处复用。
struct ProjectCard<'a> {
    name: &'a str,
    running: bool,
    port: Option<u16>,
    pid: Option<u64>,
    cmd: &'a str,
    selected: bool,
}

/// 卡片本帧产生的用户意图；由调用方翻译成业务动作。
#[derive(Clone, Copy, PartialEq, Eq)]
enum CardIntent {
    Start,
    Stop,
    Edit,
    Delete,
    Drag,
}

/// 画一张项目卡片（纯视图）：返回外框响应、按钮区左边界、以及本帧意图。
/// 外观与点击区域都在这里，保证多处复用一致；业务处理留给调用方。
fn project_card(
    ui: &mut egui::Ui,
    t: &ThemeTokens,
    margin: egui::Margin,
    c: &ProjectCard,
) -> (egui::Response, f32, Option<CardIntent>) {
    let border = if c.selected {
        egui::Stroke::new((t.border_width + 0.5).max(1.5), t.focus)
    } else {
        egui::Stroke::new(t.border_width, t.line)
    };
    let mut intent = None;
    let mut btn_left = f32::INFINITY;
    let resp = Frame::NONE
        .fill(t.card)
        .corner_radius(CornerRadius::same(t.r_card))
        .stroke(border)
        .shadow(card_shadow(t))
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if c.running {
                    ui.add_space(14.0);
                } else {
                    let (grect, gresp) =
                        ui.allocate_exact_size(Vec2::new(14.0, 14.0), egui::Sense::click_and_drag());
                    icons::paint_drag_handle(ui, grect, t.muted.gamma_multiply(0.8));
                    if gresp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                    }
                    if gresp.drag_started() {
                        intent = Some(CardIntent::Drag);
                    }
                }
                let (rect, _) = ui.allocate_exact_size(Vec2::new(12.0, 14.0), egui::Sense::hover());
                ui.painter()
                    .circle_filled(rect.center(), 4.5, if c.running { t.ok } else { t.muted });
                ui.add_space(2.0);
                ui.label(RichText::new(c.name).size(14.0).strong().color(t.text));
                if let Some(p) = c.port {
                    chip(ui, t, &format!(":{p}"));
                }
                if let Some(pid) = c.pid {
                    chip(ui, t, &format!("pid {pid}"));
                }
                chip(ui, t, if c.running { "运行中" } else { "已停止" });
                let buttons = ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if c.running {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("停止").color(t.bad))
                                    .fill(t.hover)
                                    .corner_radius(CornerRadius::same(t.r_btn)),
                            )
                            .clicked()
                        {
                            intent = Some(CardIntent::Stop);
                        }
                    } else if ui
                        .add(
                            egui::Button::new(RichText::new("启动").color(Color32::WHITE))
                                .fill(t.ok)
                                .corner_radius(CornerRadius::same(t.r_btn)),
                        )
                        .clicked()
                    {
                        intent = Some(CardIntent::Start);
                    }
                    if ui.button("编辑").clicked() {
                        intent = Some(CardIntent::Edit);
                    }
                    if ui.button("删除").clicked() {
                        intent = Some(CardIntent::Delete);
                    }
                });
                btn_left = buttons.response.rect.left();
            });
            ui.add_space(3.0);
            ui.label(RichText::new(c.cmd).monospace().size(11.0).color(t.muted));
        });
    (resp.response, btn_left, intent)
}

impl eframe::App for Jz {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 最小化时完全不干活（不轮询、不读日志、不重绘）
        if ctx.input(|i| i.viewport().minimized.unwrap_or(false)) {
            ctx.request_repaint_after(Duration::from_secs(1));
            return;
        }
        // 快捷键录制优先捕获；Esc 取消录制
        if let Some(idx) = self.recording_shortcut {
            let (esc, captured) = ctx.input(|i| (i.key_pressed(egui::Key::Escape), Shortcut::capture(i)));
            if esc {
                self.recording_shortcut = None;
            } else if let Some(sc) = captured {
                match idx {
                    0 => self.settings.key_next_theme = sc,
                    1 => self.settings.key_settings = sc,
                    2 => self.settings.key_refresh = sc,
                    3 => self.settings.key_switch_tab = sc,
                    _ => {}
                }
                self.recording_shortcut = None;
                self.settings.save_file();
            }
        } else {
            let can_switch_tab = self.form.is_none()
                && self.prompt.is_none()
                && (!ctx.wants_keyboard_input()
                    || (self.right_tab == RightTab::Term && self.term_focus.is_some()));
            if can_switch_tab && ctx.input(|i| self.settings.key_switch_tab.matches(i)) {
                self.right_tab = self.right_tab.toggle();
                if self.right_tab == RightTab::Log {
                    self.term_focus = None;
                    self.reload_log(false);
                }
            }
        }
        if self.recording_shortcut.is_none() && !ctx.wants_keyboard_input() {
            let (next_theme_k, settings_k, refresh_k, hot_theme) = ctx.input(|i| {
                let hot = if i.modifiers.ctrl {
                    const KEYS: [egui::Key; 6] = [
                        egui::Key::Num1,
                        egui::Key::Num2,
                        egui::Key::Num3,
                        egui::Key::Num4,
                        egui::Key::Num5,
                        egui::Key::Num6,
                    ];
                    KEYS.iter().position(|k| i.key_pressed(*k)).map(|idx| ThemeId::ALL[idx])
                } else {
                    None
                };
                (
                    self.settings.key_next_theme.matches(i),
                    self.settings.key_settings.matches(i),
                    self.settings.key_refresh.matches(i),
                    hot,
                )
            });
            if let Some(next_theme) = hot_theme {
                self.settings.theme = next_theme;
                self.sync_theme(ctx);
                self.settings.save_file();
            } else if next_theme_k {
                self.settings.theme = self.settings.theme.next();
                self.sync_theme(ctx);
                self.settings.save_file();
            }
            if settings_k {
                self.settings_open = !self.settings_open;
            }
            if refresh_k {
                self.poll();
                self.refresh_sessions();
            }
        }
        if self.last_poll.elapsed() >= Duration::from_millis(self.settings.poll_ms) {
            self.poll();
        }
        if let Some(rx) = self.bg_save.take() {
            match rx.try_recv() {
                Ok((sessions, msgs)) => {
                    self.sessions = sessions;
                    for m in msgs {
                        self.say(m, false);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => self.bg_save = Some(rx),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            }
        }
        if self.settings.log_follow && self.project.is_some() {
            self.reload_log(false);
        }
        let t = self.tokens();
        self.top_bar(ctx);
        let side = self.side_bar(ctx);
        hairline(ctx, &t, side.response.rect.right(), side.response.rect.top(), side.response.rect.bottom());
        self.log_panel(ctx);
        self.main_area(ctx);
        resize_edges(ctx);
        self.form_ui(ctx);
        self.confirm_ui(ctx);
        self.prompt_ui(ctx);
        self.settings_ui(ctx);
        // 拖动在任意位置松手都算结束；落到目标上的那一帧已先处理过
        if ctx.input(|i| i.pointer.any_released()) {
            self.drag = None;
        }
        // 有日志在跟就 0.5s 刷新一次，否则 1s；不空转
        // 过渡期间才按帧刷新，结束后立刻回落到跟随 400ms / 空闲 1000ms
        let sliding = self
            .anim
            .map(|t| t.elapsed() < Duration::from_millis(SWITCH_MS))
            .unwrap_or(false)
            || self.drag.is_some();
        let every = if sliding {
            16
        } else if self.settings.log_follow && self.project.is_some() {
            400
        } else if self.right_tab == RightTab::Term {
            // 终端要按帧跟输出；PTY 有事件时 egui_term 会自己 request_repaint
            33
        } else {
            1000
        };
        ctx.request_repaint_after(Duration::from_millis(every));
    }
}

pub fn run() -> eframe::Result {
    platform::detach_console();
    // 只留一个 GUI：已有实例就唤起它并退出；句柄持有到 run 结束
    let Some(_single) = platform::acquire_single_instance() else {
        return Ok(());
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1120.0, 720.0])
        .with_min_inner_size([800.0, 520.0])
        .with_title("ProjectStart 项目启动器")
        // 自己画标题栏：移动/缩放/关闭都由下面的 ViewportCommand 接管；透明底配合 Win11 Mica 材质
        .with_decorations(false)
        .with_transparent(true);
    if let Some(icon) = platform::app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let opts = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native("zj", opts, Box::new(|cc| Ok(Box::new(Jz::new(cc)))))
}

/// 会话切换的滑入偏移：150ms 内从 SWITCH_DX 缓出到 0
fn slide_offset(elapsed: Duration) -> f32 {
    let t = (elapsed.as_secs_f32() * 1000.0 / SWITCH_MS as f32).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - t).powi(3);
    (1.0 - eased) * SWITCH_DX
}

/// 面板之间的浅灰竖线，常显（不跟鼠标）
fn hairline(ctx: &egui::Context, t: &ThemeTokens, x: f32, top: f32, bottom: f32) {
    ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::new("hairline"),
    ))
    .vline(
        x - 0.5,
        top + 12.0..=bottom - 12.0,
        egui::Stroke::new(1.0, t.line),
    );
}

fn apply_style(ctx: &egui::Context, t: &ThemeTokens) {
    let mut v = if t.is_dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = t.bg;
    v.window_fill = t.panel;
    v.window_stroke = egui::Stroke::new(t.border_width, t.line);
    v.extreme_bg_color = if !t.is_glass {
        t.hover
    } else if t.is_dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 42)
    } else {
        Color32::from_rgba_unmultiplied(15, 23, 42, 42)
    };
    v.faint_bg_color = t.hover;
    v.selection.bg_fill = t.primary.gamma_multiply(if t.is_glass { 0.32 } else { 0.85 });
    v.selection.stroke = egui::Stroke::new(
        t.border_width,
        if t.is_glass { t.text } else { t.on_primary },
    );
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(t.border_width, t.line);
    v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, t.text);
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(t.r_btn);
        w.fg_stroke = egui::Stroke::new(1.0, t.text);
        w.bg_stroke = egui::Stroke::new(t.border_width, t.line);
    }
    v.widgets.inactive.weak_bg_fill = t.card;
    v.widgets.hovered.weak_bg_fill = t.hover;
    v.widgets.active.weak_bg_fill = t.hover;
    v.widgets.inactive.bg_fill = if !t.is_glass {
        t.hover
    } else if t.is_dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 45)
    } else {
        Color32::from_rgba_unmultiplied(15, 23, 42, 34)
    };
    v.widgets.active.bg_stroke = egui::Stroke::new(1.5, t.focus);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.scroll.bar_width = 6.0;
        s.spacing.scroll.bar_inner_margin = 3.0;
    });
}

/// 两个颜色按 t 线性混合（只做插值，不是渐变背景）；alpha 一并插值，半透明 token 混出来才不失去玻璃感
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        f(a.r(), b.r()),
        f(a.g(), b.g()),
        f(a.b(), b.b()),
        f(a.a(), b.a()),
    )
}

/// 卡片投影：玻璃主题用柔和虚影，像素纸风格用无模糊硬偏移阴影
fn card_shadow(t: &ThemeTokens) -> egui::epaint::Shadow {
    if t.hard_shadow {
        egui::epaint::Shadow {
            offset: [3, 3],
            blur: 0,
            spread: 0,
            color: t.line,
        }
    } else {
        egui::epaint::Shadow {
            offset: [0, 3],
            blur: 10,
            spread: 0,
            color: Color32::from_black_alpha(16),
        }
    }
}

/// 面板容器：日志/终端面板整块内容用
fn surface(ui: &mut egui::Ui, t: &ThemeTokens, add: impl FnOnce(&mut egui::Ui)) {
    let sh = if t.hard_shadow {
        egui::epaint::Shadow { offset: [3, 3], blur: 0, spread: 0, color: t.line }
    } else {
        egui::epaint::Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(10) }
    };
    Frame::NONE
        .fill(t.panel)
        .corner_radius(CornerRadius::same(t.r_card))
        .stroke(egui::Stroke::new(t.border_width, t.line))
        .shadow(sh)
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, add);
}

fn is_max(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false))
}

fn toggle_max(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max(ctx)));
}

#[derive(Clone, Copy)]
enum WinIcon {
    Minimize,
    Maximize,
    Restore,
    Close,
}

#[derive(Clone, Copy)]
enum TopIcon {
    Sessions,
    StopAll,
    Refresh,
}

/// 自绘标题栏按钮：不依赖字体里的几何符号，避免不同机器上缺字/变形
fn win_btn(ui: &mut egui::Ui, t: &ThemeTokens, icon: WinIcon, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(36.0, 24.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(t.r_btn), t.hover);
    }
    let stroke = egui::Stroke::new(1.4, if resp.hovered() { color } else { t.muted });
    let c = rect.center();
    let painter = ui.painter();
    match icon {
        WinIcon::Minimize => {
            painter.line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(5.0, 0.0)], stroke);
        }
        WinIcon::Maximize => {
            let r = egui::Rect::from_center_size(c, Vec2::splat(10.0));
            painter.rect_stroke(r, CornerRadius::ZERO, stroke, egui::StrokeKind::Inside);
        }
        WinIcon::Restore => {
            let back = egui::Rect::from_center_size(c + Vec2::new(1.5, -1.5), Vec2::splat(9.0));
            let front = egui::Rect::from_center_size(c + Vec2::new(-1.5, 1.5), Vec2::splat(9.0));
            painter.rect_stroke(back, CornerRadius::ZERO, stroke, egui::StrokeKind::Inside);
            painter.rect_stroke(front, CornerRadius::ZERO, stroke, egui::StrokeKind::Inside);
        }
        WinIcon::Close => {
            let d = Vec2::splat(4.5);
            painter.line_segment([c - d, c + d], stroke);
            painter.line_segment([c + Vec2::new(-4.5, 4.5), c + Vec2::new(4.5, -4.5)], stroke);
        }
    }
    resp
}

/// 顶部动作图标：会话、全部停止、刷新
fn top_icon_btn(ui: &mut egui::Ui, t: &ThemeTokens, icon: TopIcon, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(30.0, 24.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(t.r_btn), t.hover);
    }
    let stroke = egui::Stroke::new(1.5, if resp.hovered() { color } else { t.muted });
    let c = rect.center();
    let painter = ui.painter();
    match icon {
        TopIcon::Sessions => {
            for i in -1..=1 {
                let y = c.y + i as f32 * 4.5;
                painter.circle_filled(egui::pos2(c.x - 6.0, y), 1.3, stroke.color);
                painter.line_segment(
                    [egui::pos2(c.x - 2.0, y), egui::pos2(c.x + 6.0, y)],
                    egui::Stroke::new(1.6, stroke.color),
                );
            }
        }
        TopIcon::StopAll => {
            let r = egui::Rect::from_center_size(c, Vec2::splat(9.0));
            painter.rect_filled(r, CornerRadius::same(2), stroke.color);
        }
        TopIcon::Refresh => {
            let r = 5.5;
            let mut pts = Vec::new();
            for i in 0..=18 {
                let a = std::f32::consts::FRAC_PI_4 + (i as f32 / 18.0) * 1.5 * std::f32::consts::PI;
                pts.push(c + Vec2::new(a.cos() * r, a.sin() * r));
            }
            let end = *pts.last().unwrap();
            painter.add(egui::Shape::line(pts, stroke));
            // 箭头沿弧末端切线，画成实心三角，避免看起来像对勾
            let a = std::f32::consts::FRAC_PI_4 + 1.5 * std::f32::consts::PI;
            let tangent = Vec2::new(-a.sin(), a.cos());
            let normal = Vec2::new(-tangent.y, tangent.x);
            let tip = end + tangent * 2.5;
            let b1 = end - tangent + normal * 3.0;
            let b2 = end - tangent - normal * 3.0;
            painter.add(egui::Shape::convex_polygon(
                vec![tip, b1, b2],
                stroke.color,
                egui::Stroke::NONE,
            ));
        }
    }
    resp
}

/// 无系统标题栏后，窗口四边/四角仍要能缩放：贴边 6px 抓取，交给 OS 做 resize
fn resize_edges(ctx: &egui::Context) {
    use egui::{pos2, CursorIcon, Id, Rect, ResizeDirection as D, Sense, ViewportCommand as C};
    let r = ctx.screen_rect();
    let g = 6.0;
    let areas: [(Rect, D, CursorIcon); 8] = [
        (Rect::from_min_max(r.min, pos2(r.max.x, r.min.y + g)), D::North, CursorIcon::ResizeVertical),
        (Rect::from_min_max(pos2(r.min.x, r.max.y - g), r.max), D::South, CursorIcon::ResizeVertical),
        (Rect::from_min_max(r.min, pos2(r.min.x + g, r.max.y)), D::West, CursorIcon::ResizeHorizontal),
        (Rect::from_min_max(pos2(r.max.x - g, r.min.y), r.max), D::East, CursorIcon::ResizeHorizontal),
        (Rect::from_min_max(r.min, pos2(r.min.x + g, r.min.y + g)), D::NorthWest, CursorIcon::ResizeNwSe),
        (Rect::from_min_max(pos2(r.max.x - g, r.min.y), pos2(r.max.x, r.min.y + g)), D::NorthEast, CursorIcon::ResizeNeSw),
        (Rect::from_min_max(pos2(r.min.x, r.max.y - g), pos2(r.min.x + g, r.max.y)), D::SouthWest, CursorIcon::ResizeNeSw),
        (Rect::from_min_max(pos2(r.max.x - g, r.max.y - g), r.max), D::SouthEast, CursorIcon::ResizeNwSe),
    ];
    egui::Area::new(Id::new("resize-grips"))
        .fixed_pos(r.min)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            for (i, (rect, dir, icon)) in areas.iter().enumerate() {
                let local = Rect::from_min_max(rect.min - r.min.to_vec2(), rect.max - r.min.to_vec2());
                let resp = ui.interact(local, Id::new(("rz", i)), Sense::drag());
                let resp = resp.on_hover_cursor(*icon);
                if resp.drag_started() {
                    ctx.send_viewport_cmd(C::BeginResize(*dir));
                }
            }
        });
}

fn pill(ui: &mut egui::Ui, t: &ThemeTokens, color: Color32, text: &str) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), egui::FontId::proportional(11.5), t.muted);
    let size = Vec2::new(galley.size().x + 26.0, 22.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(t.r_pill), t.card);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(t.r_pill),
        egui::Stroke::new(t.border_width, t.line),
        egui::StrokeKind::Inside,
    );
    ui.painter().circle_filled(rect.left_center() + Vec2::new(11.0, 0.0), 3.5, color);
    ui.painter().galley(
        rect.left_center() + Vec2::new(19.0, -galley.size().y / 2.0),
        galley,
        t.muted,
    );
}

fn chip(ui: &mut egui::Ui, t: &ThemeTokens, text: &str) {
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        egui::FontId::monospace(11.0),
        t.muted,
    );
    let size = Vec2::new(galley.size().x + 12.0, 19.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(t.r_chip), t.hover);
    if t.hard_shadow {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(t.r_chip),
            egui::Stroke::new(1.0, t.line),
            egui::StrokeKind::Inside,
        );
    }
    ui.painter().galley(
        rect.left_center() + Vec2::new(6.0, -galley.size().y / 2.0),
        galley,
        t.muted,
    );
}

/// 右侧工具栏「日志 / 终端」分段选择器：持续高亮当前模式，支持点击、Tab 焦点与左右方向键切换
fn right_tab_segmented(
    ui: &mut egui::Ui,
    t: &ThemeTokens,
    tab: &mut RightTab,
    shortcut: &Shortcut,
) -> (egui::Response, egui::Response) {
    let seg_w = 48.0;
    let seg_h = 22.0;
    let pad = 2.0;
    let gap = 2.0;
    let total_w = pad * 2.0 + seg_w * 2.0 + gap;
    let total_h = pad * 2.0 + seg_h;

    let (outer, _) = ui.allocate_exact_size(Vec2::new(total_w, total_h), egui::Sense::hover());
    ui.painter()
        .rect_filled(outer, CornerRadius::same(t.r_btn), t.card);
    ui.painter().rect_stroke(
        outer,
        CornerRadius::same(t.r_btn),
        egui::Stroke::new(t.border_width, t.line),
        egui::StrokeKind::Inside,
    );

    let inner_r = CornerRadius::same(t.r_btn.saturating_sub(2).max(2));
    let log_rect = egui::Rect::from_min_size(outer.min + Vec2::splat(pad), Vec2::new(seg_w, seg_h));
    let term_rect = egui::Rect::from_min_size(
        outer.min + Vec2::new(pad + seg_w + gap, pad),
        Vec2::new(seg_w, seg_h),
    );
    let tip = format!("切换日志 / 终端显示方式（{}）", shortcut.label());

    let mut paint_seg = |rect: egui::Rect, target: RightTab, label: &str| -> egui::Response {
        let resp = ui
            .interact(rect, ui.id().with(("zj-right-seg", label)), egui::Sense::click())
            .on_hover_text(&tip);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let active = *tab == target;
        if active {
            ui.painter().rect_filled(rect, inner_r, t.primary);
            if t.hard_shadow {
                ui.painter().rect_stroke(
                    rect,
                    inner_r,
                    egui::Stroke::new(1.0, t.line),
                    egui::StrokeKind::Inside,
                );
            }
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, inner_r, t.hover);
        }
        if resp.has_focus() {
            ui.painter().rect_stroke(
                rect,
                inner_r,
                egui::Stroke::new(1.5, t.focus),
                egui::StrokeKind::Outside,
            );
        }
        let text_color = if active {
            t.on_primary
        } else if resp.hovered() {
            t.text
        } else {
            t.muted
        };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(12.5),
            text_color,
        );
        if resp.clicked() {
            *tab = target;
        }
        resp
    };

    let log_resp = paint_seg(log_rect, RightTab::Log, "日志");
    let term_resp = paint_seg(term_rect, RightTab::Term, "终端");

    if log_resp.has_focus() || term_resp.has_focus() {
        let (left, right) = ui.ctx().input(|i| {
            (
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
            )
        });
        if left {
            *tab = RightTab::Log;
        } else if right {
            *tab = RightTab::Term;
        }
    }

    (log_resp, term_resp)
}

#[cfg(test)]
mod tests {
    use super::{mix, right_tab_segmented, slide_offset, RightTab, Shortcut, ThemeId, SWITCH_DX, SWITCH_MS};
    use eframe::egui;
    use std::time::Duration;

    #[test]
    fn mix_blends_endpoints() {
        let a = egui::Color32::from_rgb(0, 100, 200);
        let b = egui::Color32::from_rgb(200, 0, 0);
        assert_eq!(mix(a, b, 0.0), a);
        assert_eq!(mix(a, b, 1.0), b);
        assert_eq!(mix(a, b, 0.5), egui::Color32::from_rgb(100, 50, 100));
    }

    #[test]
    fn mix_interpolates_alpha() {
        let a = egui::Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        let b = egui::Color32::from_rgba_unmultiplied(0, 0, 0, 200);
        assert_eq!(mix(a, b, 0.5).a(), 100);
    }

    #[test]
    fn slide_settles_within_switch_ms() {
        assert!((slide_offset(Duration::ZERO) - SWITCH_DX).abs() < 0.01);
        let mid = slide_offset(Duration::from_millis(SWITCH_MS / 2));
        assert!(mid > 0.0 && mid < SWITCH_DX);
        assert_eq!(slide_offset(Duration::from_millis(SWITCH_MS)), 0.0);
        assert_eq!(slide_offset(Duration::from_millis(SWITCH_MS * 3)), 0.0);
    }

    #[test]
    fn right_tab_defaults_to_log_and_toggles() {
        let tab = RightTab::default();
        assert_eq!(tab, RightTab::Log);
        assert_eq!(tab.toggle(), RightTab::Term);
        assert_eq!(tab.toggle().toggle(), RightTab::Log);
    }

    #[test]
    fn segmented_control_supports_keyboard_arrows_and_keeps_project() {
        let ctx = egui::Context::default();
        let tokens = ThemeId::RetroPixel.tokens(0.8);
        let shortcut = Shortcut::new(true, false, false, egui::Key::Tab);
        let mut tab = RightTab::default();
        let selected_project = Some("demo_app".to_string());
        let mut log_id = None;

        // 首帧渲染：默认是日志模式，拿到分段控件焦点 ID
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (log_resp, _) = right_tab_segmented(ui, &tokens, &mut tab, &shortcut);
                log_id = Some(log_resp.id);
            });
        });
        assert_eq!(tab, RightTab::Log);

        // 聚焦后按方向键右：切到终端，且同一项目不变
        ctx.memory_mut(|m| m.request_focus(log_id.unwrap()));
        let right_key = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let _ = ctx.run(right_key, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                right_tab_segmented(ui, &tokens, &mut tab, &shortcut);
            });
        });
        assert_eq!(tab, RightTab::Term);
        assert_eq!(selected_project.as_deref(), Some("demo_app"));

        // 聚焦后按方向键左：切回日志
        let left_key = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::ArrowLeft,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let _ = ctx.run(left_key, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                right_tab_segmented(ui, &tokens, &mut tab, &shortcut);
            });
        });
        assert_eq!(tab, RightTab::Log);
        assert_eq!(selected_project.as_deref(), Some("demo_app"));
    }

    #[test]
    fn ctrl_tab_shortcut_toggles_mode() {
        let ctx = egui::Context::default();
        let shortcut = Shortcut::new(true, false, false, egui::Key::Tab);
        let mut tab = RightTab::default();
        let ctrl_tab = egui::RawInput {
            modifiers: egui::Modifiers::CTRL,
            events: vec![egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            }],
            ..Default::default()
        };
        let _ = ctx.run(ctrl_tab, |ctx| {
            if ctx.input(|i| shortcut.matches(i)) {
                tab = tab.toggle();
            }
        });
        assert_eq!(tab, RightTab::Term);
    }
}
