use eframe::egui::{self, Color32, Vec2};

/// 6 点拖拽把手（Painter 矢量自绘，避免字体缺失显示为方框 □）
pub fn paint_drag_handle(ui: &mut egui::Ui, rect: egui::Rect, color: Color32) {
    let p = ui.painter();
    let c = rect.center();
    for dx in [-2.2_f32, 2.2] {
        for dy in [-3.8_f32, 0.0, 3.8] {
            p.circle_filled(egui::pos2(c.x + dx, c.y + dy), 1.15, color);
        }
    }
}

/// 矢量重命名图标按钮（替代 ✎）
pub fn icon_btn_rename(
    ui: &mut egui::Ui,
    hover_bg: Color32,
    muted: Color32,
    active_color: Color32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 22.0), egui::Sense::click());
    if resp.hovered() {
        let r = ui.style().visuals.widgets.inactive.corner_radius;
        ui.painter().rect_filled(rect, r, hover_bg);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let color = if resp.hovered() { active_color } else { muted };
    let stroke = egui::Stroke::new(1.35_f32, color);
    let c = rect.center();
    let p = ui.painter();
    // 铅笔斜杆 + 笔尖
    p.line_segment([c + Vec2::new(-4.0, 4.0), c + Vec2::new(3.5, -3.5)], stroke);
    p.line_segment([c + Vec2::new(-4.5, 4.5), c + Vec2::new(-2.0, 4.5)], stroke);
    p.line_segment([c + Vec2::new(2.0, -4.5), c + Vec2::new(4.5, -2.0)], stroke);
    resp
}

/// 矢量关闭/结束图标按钮（替代 ✕）
pub fn icon_btn_close(
    ui: &mut egui::Ui,
    hover_bg: Color32,
    muted: Color32,
    danger_color: Color32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 22.0), egui::Sense::click());
    if resp.hovered() {
        let r = ui.style().visuals.widgets.inactive.corner_radius;
        ui.painter().rect_filled(rect, r, hover_bg);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let color = if resp.hovered() { danger_color } else { muted };
    let stroke = egui::Stroke::new(1.4_f32, color);
    let c = rect.center();
    let p = ui.painter();
    p.line_segment([c + Vec2::new(-3.8, -3.8), c + Vec2::new(3.8, 3.8)], stroke);
    p.line_segment([c + Vec2::new(-3.8, 3.8), c + Vec2::new(3.8, -3.8)], stroke);
    resp
}

/// 绘制齿轮图标（用于左下角设置按钮）
pub fn paint_gear(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    let stroke = egui::Stroke::new(1.35_f32, color);
    painter.circle_stroke(center, 2.2, stroke);
    painter.circle_stroke(center, 4.8, egui::Stroke::new(1.1_f32, color));
    for i in 0..6 {
        let a = (i as f32) * std::f32::consts::TAU / 6.0;
        let dir = Vec2::new(a.cos(), a.sin());
        painter.line_segment([center + dir * 4.5, center + dir * 6.5], stroke);
    }
}


