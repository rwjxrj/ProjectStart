use super::*;

impl Jz {
    pub(super) fn settings_ui(&mut self, ctx: &egui::Context) {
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
                    .stroke(egui::Stroke::new(1.0_f32, t.line))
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
                    ui.painter().vline(sep_x, ui.max_rect().y_range(), egui::Stroke::new(1.0_f32, t.line));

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
