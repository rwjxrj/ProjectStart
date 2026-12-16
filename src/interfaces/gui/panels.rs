use super::*;

impl Jz {
    pub(super) fn top_bar(&mut self, ctx: &egui::Context) {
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

    pub(super) fn side_bar(&mut self, ctx: &egui::Context) -> egui::InnerResponse<()> {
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
                        ui.painter().circle_stroke(dot, 3.8, egui::Stroke::new(1.0_f32, t.line));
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

    pub(super) fn log_panel(&mut self, ctx: &egui::Context) {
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
                    if self.right_tab != prev_tab && self.right_tab == RightTab::Log {
                        self.term_focus = None;
                        self.reload_log(false);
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

    pub(super) fn main_area(&mut self, ctx: &egui::Context) {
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

    pub(super) fn group_body(&mut self, ui: &mut egui::Ui) {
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
}
