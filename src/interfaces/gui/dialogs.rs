use super::*;

impl Jz {
    pub(super) fn form_ui(&mut self, ctx: &egui::Context) {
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
                    .stroke(egui::Stroke::new(1.0_f32, t.line))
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

    pub(super) fn confirm_ui(&mut self, ctx: &egui::Context) {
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
                    .stroke(egui::Stroke::new(1.0_f32, t.line))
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
                    if let Some((label, _)) = &c.alt && ui.button(label).clicked() {
                        alt = true;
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

    pub(super) fn prompt_ui(&mut self, ctx: &egui::Context) {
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
                    .stroke(egui::Stroke::new(1.0_f32, t.line))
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
}
