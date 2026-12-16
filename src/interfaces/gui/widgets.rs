use super::*;

/// 会话切换的滑入偏移：150ms 内从 SWITCH_DX 缓出到 0
pub(super) fn slide_offset(elapsed: Duration) -> f32 {
    let t = (elapsed.as_secs_f32() * 1000.0 / SWITCH_MS as f32).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - t).powi(3);
    (1.0 - eased) * SWITCH_DX
}

/// 面板之间的浅灰竖线，常显（不跟鼠标）
pub(super) fn hairline(ctx: &egui::Context, t: &ThemeTokens, x: f32, top: f32, bottom: f32) {
    ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::new("hairline"),
    ))
    .vline(
        x - 0.5,
        top + 12.0..=bottom - 12.0,
        egui::Stroke::new(1.0_f32, t.line),
    );
}

pub(super) fn apply_style(ctx: &egui::Context, t: &ThemeTokens) {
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
    v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, t.text);
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(t.r_btn);
        w.fg_stroke = egui::Stroke::new(1.0_f32, t.text);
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
    v.widgets.active.bg_stroke = egui::Stroke::new(1.5_f32, t.focus);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.scroll.bar_width = 6.0;
        s.spacing.scroll.bar_inner_margin = 3.0;
    });
}

/// 两个颜色按 t 线性混合（只做插值，不是渐变背景）；alpha 一并插值，半透明 token 混出来才不失去玻璃感
pub(super) fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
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
pub(super) fn card_shadow(t: &ThemeTokens) -> egui::epaint::Shadow {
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
pub(super) fn surface(ui: &mut egui::Ui, t: &ThemeTokens, add: impl FnOnce(&mut egui::Ui)) {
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

pub(super) fn is_max(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false))
}

pub(super) fn toggle_max(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max(ctx)));
}

#[derive(Clone, Copy)]
pub(super) enum WinIcon {
    Minimize,
    Maximize,
    Restore,
    Close,
}

#[derive(Clone, Copy)]
pub(super) enum TopIcon {
    Sessions,
    StopAll,
    Refresh,
}

/// 自绘标题栏按钮：不依赖字体里的几何符号，避免不同机器上缺字/变形
pub(super) fn win_btn(ui: &mut egui::Ui, t: &ThemeTokens, icon: WinIcon, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(36.0, 24.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(t.r_btn), t.hover);
    }
    let stroke = egui::Stroke::new(1.4_f32, if resp.hovered() { color } else { t.muted });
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
pub(super) fn top_icon_btn(ui: &mut egui::Ui, t: &ThemeTokens, icon: TopIcon, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(30.0, 24.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(t.r_btn), t.hover);
    }
    let stroke = egui::Stroke::new(1.5_f32, if resp.hovered() { color } else { t.muted });
    let c = rect.center();
    let painter = ui.painter();
    match icon {
        TopIcon::Sessions => {
            for i in -1..=1 {
                let y = c.y + i as f32 * 4.5;
                painter.circle_filled(egui::pos2(c.x - 6.0, y), 1.3, stroke.color);
                painter.line_segment(
                    [egui::pos2(c.x - 2.0, y), egui::pos2(c.x + 6.0, y)],
                    egui::Stroke::new(1.6_f32, stroke.color),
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
pub(super) fn resize_edges(ctx: &egui::Context) {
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

pub(super) fn pill(ui: &mut egui::Ui, t: &ThemeTokens, color: Color32, text: &str) {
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

pub(super) fn chip(ui: &mut egui::Ui, t: &ThemeTokens, text: &str) {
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
            egui::Stroke::new(1.0_f32, t.line),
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
pub(super) fn right_tab_segmented(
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
                    egui::Stroke::new(1.0_f32, t.line),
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
                egui::Stroke::new(1.5_f32, t.focus),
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
