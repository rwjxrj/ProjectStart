use super::theme::ThemeTokens;
use super::{Jz, Row};
use crate::domain::config::Config;
use crate::interfaces::stream;
use eframe::egui;
use egui_term::{FontSettings, RemoteOut, TerminalBackend, TerminalFont, TerminalTheme, TerminalView};
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// 断线后多久重连一次
const RETRY: Duration = Duration::from_secs(1);

/// 每个项目一个终端：接 daemon 里该项目的伪控制台，GUI 自己不开 PTY。
/// 切走不断开；断线（daemon 重启/项目重启）后自动重连，重连时整块重建以免回放重复。
pub(super) struct Term {
    conn: Option<Conn>,
    last_try: Option<Instant>,
    err: Option<String>,
}

struct Conn {
    backend: TerminalBackend,
    /// 终端产生的输入/调整大小，发往 daemon
    out: Receiver<RemoteOut>,
    /// daemon 发来的输出；读线程结束（连接断了）时发送端随之销毁
    data: Receiver<Vec<u8>>,
    sock: Option<TcpStream>,
}

impl Conn {
    fn live(&self) -> bool {
        self.sock.is_some()
    }

    fn pump(&mut self) {
        loop {
            match self.data.try_recv() {
                Ok(b) => self.backend.feed(&b),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.sock = None;
                    break;
                }
            }
        }
        while let Ok(o) = self.out.try_recv() {
            let f = match o {
                RemoteOut::Input(b) => stream::frame(stream::KIND_INPUT, &b),
                RemoteOut::Resize { cols, rows } => stream::resize_frame(cols, rows),
            };
            if let Some(s) = self.sock.as_mut() {
                if s.write_all(&f).is_err() {
                    self.sock = None;
                }
            }
        }
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        // 读线程阻塞在 clone 出来的句柄上，得 shutdown 才会醒
        if let Some(s) = &self.sock {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
}

fn connect(daemon_port: u16, id: &str, ctx: &egui::Context) -> Result<Conn, String> {
    let token = std::fs::read_to_string(Config::token_file(daemon_port)).map_err(|e| format!("读控制面令牌: {e}"))?;
    let addr = SocketAddr::from(([127, 0, 0, 1], stream::port_of(daemon_port)));
    let mut sock = TcpStream::connect_timeout(&addr, Duration::from_millis(300)).map_err(|e| format!("连终端服务: {e}"))?;
    let _ = sock.set_nodelay(true);
    // 尺寸先随便报一个，终端第一次布局就会发真实大小
    sock.write_all(format!("{} {id} 120 30\n", token.trim()).as_bytes())
        .map_err(|e| format!("握手: {e}"))?;
    let mut rd = sock.try_clone().map_err(|e| e.to_string())?;
    let (tx, data) = channel();
    let c = ctx.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 16 * 1024];
        while let Ok(n) = rd.read(&mut buf) {
            if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
            c.request_repaint();
        }
        c.request_repaint();
    });
    let (otx, out) = channel();
    let backend = TerminalBackend::new_remote(term_key(id), ctx.clone(), otx);
    Ok(Conn { backend, out, data, sock: Some(sock) })
}

impl Jz {
    /// 项目终端页签：运行中就接 daemon 的伪控制台（可打字、Ctrl+C、跑完留在 shell）；
    /// 停止后保留最后一屏，下次启动自动重连成新会话
    pub(super) fn terminal(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, r: &Row) {
        let id = r.id.clone();
        // 点进终端区域拿焦点，点别处让出去；否则打字/输入法会抢不到目标控件
        let area = ui.available_rect_before_wrap();
        if ctx.input(|i| i.pointer.any_pressed()) {
            let inside = ctx
                .input(|i| i.pointer.interact_pos().map(|p| area.contains(p)).unwrap_or(false));
            self.term_focus = inside.then(|| id.clone());
        }
        let focus = self.term_focus.as_deref() == Some(id.as_str());
        let tokens = self.tokens();
        let theme = term_theme(&tokens, self.settings.term_force_dark);
        let port = self.cfg.daemon.port;
        let t = self.terms.entry(id.clone()).or_insert(Term { conn: None, last_try: None, err: None });

        let live = t.conn.as_ref().is_some_and(Conn::live);
        if r.running && !live && t.last_try.is_none_or(|i| i.elapsed() >= RETRY) {
            t.last_try = Some(Instant::now());
            match connect(port, &id, ctx) {
                Ok(c) => {
                    t.conn = Some(c);
                    t.err = None;
                }
                Err(e) => t.err = Some(e),
            }
        }
        if let Some(c) = t.conn.as_mut() {
            c.pump();
        }
        let live = t.conn.as_ref().is_some_and(Conn::live);

        let note = if !r.running {
            Some(if t.conn.is_some() {
                "项目已停止，下面是最后一屏；点「启动」开新会话".to_string()
            } else {
                "项目未运行，点「启动」后这里就是它的终端".to_string()
            })
        } else if !live {
            Some(match &t.err {
                Some(e) => format!("正在连接终端…（{e}）"),
                None => "正在连接终端…".to_string(),
            })
        } else {
            None
        };
        if let Some(n) = note {
            ui.label(egui::RichText::new(n).size(12.0).color(tokens.muted));
            // 连上前仍按帧轮询，好及时重连
            ctx.request_repaint_after(RETRY);
        }
        if let Some(c) = t.conn.as_mut() {
            let view = TerminalView::new(ui, &mut c.backend)
                .set_focus(focus && live)
                .set_size(ui.available_size())
                .set_theme(theme)
                .set_font(TerminalFont::new(FontSettings {
                    font_type: egui::FontId::monospace(13.0),
                }));
            ui.add(view);
        }
    }
}

/// 项目 id 转成 egui_term 要的 widget 序号
fn term_key(id: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut h);
    h.finish()
}

/// 终端配色：支持跟随当前 UI 主题，或强制独立深色背景
fn term_theme(tokens: &ThemeTokens, force_dark: bool) -> TerminalTheme {
    if force_dark {
        return TerminalTheme::new(Box::new(egui_term::ColorPalette {
            foreground: "#E4E4E7".into(),
            background: "#141417".into(),
            black: "#18181B".into(),
            bright_black: "#71717A".into(),
            ..Default::default()
        }));
    }
    TerminalTheme::new(Box::new(egui_term::ColorPalette {
        foreground: tokens.term_fg.into(),
        background: tokens.term_bg.into(),
        black: tokens.term_fg.into(),
        bright_black: tokens.term_muted.into(),
        ..Default::default()
    }))
}
