use super::*;

impl Jz {
    pub(super) fn card(&mut self, ui: &mut egui::Ui, r: &Row) {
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
