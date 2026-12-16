use super::*;

impl Jz {
    pub(super) fn confirm_del_group(&mut self, name: &str) {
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

    pub(super) fn set_group(&mut self, id: &str, group: Option<String>) {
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

    pub(super) fn reorder_project(&mut self, id: &str, target: &str, before: bool) {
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

    pub(super) fn reorder_group(&mut self, name: &str, target: &str, before: bool) {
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
    pub(super) fn drop_target(&mut self, target: &Drag, rect: egui::Rect, ui: &egui::Ui) {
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
                egui::Stroke::new(1.5_f32, tok.focus),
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

    pub(super) fn sessions_menu(&mut self, ui: &mut egui::Ui, tokens: &ThemeTokens) {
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


    pub(super) fn groups(&self) -> Vec<(String, usize, usize)> {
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

    pub(super) fn rows_of(&self, group: &str) -> Vec<Row> {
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
}
