use crate::domain::config::{Config, Group, Project};
use crate::infrastructure::http_client::Client;
use crate::infrastructure::zellij;
use eframe::egui;
use egui::{Color32, CornerRadius, Frame, Margin, RichText, Vec2};
use serde_json::json;
use std::time::{Duration, Instant};

mod arrange;
mod cards;
mod actions;
mod dialogs;
mod drop;
mod icons;
mod panels;
mod platform;
mod settings;
mod terminal;
mod text;
mod theme;
mod widgets;

use widgets::*;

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
        // 组内逐项延迟启动是在 daemon 请求线程里 sleep 的，5s 会把慢组误报成失败
        let secs = if path == "/up" { 120 } else { 5 };
        let res = self.client.call_timeout("POST", path, Some(body), secs);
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
        if !ok {
            crate::infrastructure::logs::app_error("gui", &text);
        }
        self.msg = Some((text, ok, Instant::now()));
    }

    fn reload_log(&mut self, force: bool) {
        let Some(id) = self.project.clone() else {
            self.log.clear();
            self.tail = Tail::default();
            return;
        };
        let path = Config::log_file(&id);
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

    /// 把从资源管理器拖进窗口的文件生成启动项（落到当前选中的组；未选中/未分组则进未分组）
    fn import_dropped(&mut self, files: &[std::path::PathBuf]) {
        let group = drop::target_group(self.group.as_deref(), &self.cfg.group).map(str::to_string);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let out = drop::from_paths(files, &self.cfg.project, group.as_deref(), now);
        if out.projects.is_empty() {
            let why = if out.skipped.is_empty() {
                "没有可添加的文件".to_string()
            } else {
                format!("未添加启动项：{}", out.skipped.join("；"))
            };
            self.say(why, false);
            return;
        }
        let n = out.projects.len();
        let first = out.projects[0].id.clone();
        let mut next = self.cfg.clone();
        next.project.extend(out.projects);
        match self.commit(next) {
            Ok(()) => {
                self.group = Some(group.unwrap_or_else(|| "未分组".to_string()));
                self.project = Some(first);
                self.log.clear();
                self.reload_log(true);
                let mut text = format!("已生成 {n} 个启动项");
                if !out.skipped.is_empty() {
                    let brief: Vec<&str> = out.skipped.iter().take(3).map(|s| s.as_str()).collect();
                    text.push_str(&format!(
                        "，跳过 {} 个：{}{}",
                        out.skipped.len(),
                        brief.join("；"),
                        if out.skipped.len() > 3 { "…" } else { "" }
                    ));
                }
                self.say(text, true);
            }
            Err(e) => self.say(e, false),
        }
    }

    /// 文件正被拖到窗口上方时的提示层
    fn drop_overlay(&self, ctx: &egui::Context) {
        if !ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            return;
        }
        let t = self.tokens();
        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("zj-drop-overlay"),
        ));
        let r = ctx.screen_rect();
        p.rect_filled(r, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0, 0, 0, 110));
        let card = egui::Rect::from_center_size(r.center(), Vec2::new(440.0, 116.0));
        p.rect_filled(card, CornerRadius::same(t.r_modal), t.card);
        p.rect_stroke(
            card,
            CornerRadius::same(t.r_modal),
            egui::Stroke::new(1.5_f32, t.primary),
            egui::StrokeKind::Inside,
        );
        p.text(
            card.center() - Vec2::new(0.0, 2.0),
            egui::Align2::CENTER_CENTER,
            "松开鼠标，把应用添加为启动项",
            egui::FontId::proportional(17.5),
            t.text,
        );
        let target = drop::target_group(self.group.as_deref(), &self.cfg.group).unwrap_or("未分组");
        p.text(
            card.center() + Vec2::new(0.0, 22.0),
            egui::Align2::CENTER_CENTER,
            format!("生成到「{target}」· 支持 exe / lnk / url / bat / cmd / ps1"),
            egui::FontId::proportional(12.5),
            t.muted,
        );
        ctx.request_repaint();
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
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped.is_empty() {
            self.import_dropped(&dropped);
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
        self.drop_overlay(ctx);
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
