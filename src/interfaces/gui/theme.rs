use eframe::egui::{self, Color32};

/// 统一圆角阶梯：弹窗 16（同心苹果圆角），卡片 10，胶囊 11，按钮/悬停 6，标签 4
pub const R_MODAL: u8 = 16;
pub const R_CARD: u8 = 10;
pub const R_PILL: u8 = 11;
pub const R_BTN: u8 = 6;
pub const R_CHIP: u8 = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeId {
    DaylightGlass,
    WarmPaperGlass,
    FluentMica,
    ObsidianGlass,
    NordicFrost,
    RetroPixel,
}

/// 声明式主题规格表：新增主题只需追加一条记录，无需改动视图与分支逻辑
struct ThemeSpec {
    id: ThemeId,
    key: &'static str,
    short_name: &'static str,
    label: &'static str,
    bg: [u8; 3],
    panel: [u8; 3],
    card: [u8; 3],
    hover: [u8; 4],
    line: [u8; 4],
    text: [u8; 3],
    muted: [u8; 3],
    primary: [u8; 3],
    on_primary: [u8; 3],
    focus: [u8; 3],
    ok: [u8; 3],
    bad: [u8; 3],
    term_bg: &'static str,
    term_fg: &'static str,
    term_muted: &'static str,
    dwm_border_bgr: u32,
    is_dark: bool,
    is_glass: bool,
    radii: [u8; 5], // [modal, card, pill, btn, chip]
    border_width: f32,
    hard_shadow: bool,
}

const GLASS_RADII: [u8; 5] = [R_MODAL, R_CARD, R_PILL, R_BTN, R_CHIP];

const SPECS: &[ThemeSpec] = &[
    ThemeSpec {
        id: ThemeId::DaylightGlass,
        key: "daylight-glass",
        short_name: "Daylight Glass",
        label: "Daylight Glass (推荐)",
        bg: [241, 245, 249],
        panel: [255, 255, 255],
        card: [255, 255, 255],
        hover: [226, 232, 240, 210],
        line: [15, 23, 42, 28],
        text: [15, 23, 42],
        muted: [71, 85, 105],
        primary: [2, 132, 199],
        on_primary: [255, 255, 255],
        focus: [2, 132, 199],
        ok: [22, 163, 74],
        bad: [220, 38, 38],
        term_bg: "#F8FAFC",
        term_fg: "#1E293B",
        term_muted: "#64748B",
        dwm_border_bgr: 0x00E1_D5_CB,
        is_dark: false,
        is_glass: true,
        radii: GLASS_RADII,
        border_width: 1.0,
        hard_shadow: false,
    },
    ThemeSpec {
        id: ThemeId::WarmPaperGlass,
        key: "warm-paper-glass",
        short_name: "暖白磨砂",
        label: "暖白磨砂 (原版升级)",
        bg: [248, 245, 238],
        panel: [255, 253, 248],
        card: [255, 254, 250],
        hover: [235, 229, 216, 210],
        line: [28, 25, 23, 30],
        text: [28, 25, 23],
        muted: [87, 83, 78],
        primary: [28, 25, 23],
        on_primary: [255, 255, 255],
        focus: [5, 150, 105],
        ok: [5, 150, 105],
        bad: [194, 65, 12],
        term_bg: "#FCFAF5",
        term_fg: "#292524",
        term_muted: "#78716C",
        dwm_border_bgr: 0x00CD_DB_E2,
        is_dark: false,
        is_glass: true,
        radii: GLASS_RADII,
        border_width: 1.0,
        hard_shadow: false,
    },
    ThemeSpec {
        id: ThemeId::FluentMica,
        key: "fluent-mica",
        short_name: "Fluent 2 云母",
        label: "Fluent 2 (Win11 云母)",
        bg: [243, 243, 243],
        panel: [251, 251, 251],
        card: [255, 255, 255],
        hover: [232, 234, 237, 215],
        line: [0, 0, 0, 24],
        text: [26, 26, 26],
        muted: [92, 92, 92],
        primary: [0, 103, 192],
        on_primary: [255, 255, 255],
        focus: [0, 103, 192],
        ok: [16, 124, 16],
        bad: [196, 43, 28],
        term_bg: "#FAFAFA",
        term_fg: "#1F2937",
        term_muted: "#6B7280",
        dwm_border_bgr: 0x00E0_E0_E0,
        is_dark: false,
        is_glass: true,
        radii: GLASS_RADII,
        border_width: 1.0,
        hard_shadow: false,
    },
    ThemeSpec {
        id: ThemeId::ObsidianGlass,
        key: "obsidian-glass",
        short_name: "烟熏深灰玻璃",
        label: "烟熏深灰玻璃 (纯暗)",
        bg: [28, 28, 32],
        panel: [36, 36, 40],
        card: [46, 46, 52],
        hover: [63, 63, 70, 220],
        line: [255, 255, 255, 32],
        text: [244, 244, 245],
        muted: [161, 161, 170],
        primary: [228, 228, 231],
        on_primary: [24, 24, 27],
        focus: [228, 228, 231],
        ok: [34, 197, 94],
        bad: [239, 68, 68],
        term_bg: "#141417",
        term_fg: "#E4E4E7",
        term_muted: "#71717A",
        dwm_border_bgr: 0x003F_3F_3F,
        is_dark: true,
        is_glass: true,
        radii: GLASS_RADII,
        border_width: 1.0,
        hard_shadow: false,
    },
    ThemeSpec {
        id: ThemeId::NordicFrost,
        key: "nordic-frost",
        short_name: "北欧冷灰磨砂",
        label: "北欧冷灰磨砂",
        bg: [236, 239, 244],
        panel: [245, 247, 250],
        card: [255, 255, 255],
        hover: [216, 222, 233, 210],
        line: [46, 52, 64, 30],
        text: [46, 52, 64],
        muted: [76, 86, 106],
        primary: [94, 129, 172],
        on_primary: [255, 255, 255],
        focus: [94, 129, 172],
        ok: [77, 124, 91],
        bad: [191, 97, 106],
        term_bg: "#F8FAFC",
        term_fg: "#2E3440",
        term_muted: "#64748B",
        dwm_border_bgr: 0x00D9_CE_C5,
        is_dark: false,
        is_glass: true,
        radii: GLASS_RADII,
        border_width: 1.0,
        hard_shadow: false,
    },
    ThemeSpec {
        id: ThemeId::RetroPixel,
        key: "retro-pixel",
        short_name: "复古像素纸",
        label: "复古像素纸 (Neo-Pixel)",
        bg: [250, 246, 233],
        panel: [243, 230, 195],
        card: [255, 253, 247],
        hover: [239, 225, 186, 255],
        line: [28, 25, 23, 255],
        text: [28, 25, 23],
        muted: [107, 101, 86],
        primary: [245, 196, 81],
        on_primary: [28, 25, 23],
        focus: [217, 119, 6],
        ok: [21, 128, 61],
        bad: [220, 38, 38],
        term_bg: "#FFFDF7",
        term_fg: "#1C1917",
        term_muted: "#6B6556",
        dwm_border_bgr: 0x0017_191C,
        is_dark: false,
        is_glass: false,
        radii: GLASS_RADII,
        border_width: 1.5,
        hard_shadow: true,
    },
];

impl ThemeId {
    pub const ALL: [ThemeId; 6] = [
        ThemeId::DaylightGlass,
        ThemeId::WarmPaperGlass,
        ThemeId::FluentMica,
        ThemeId::ObsidianGlass,
        ThemeId::NordicFrost,
        ThemeId::RetroPixel,
    ];

    fn spec(self) -> &'static ThemeSpec {
        SPECS.iter().find(|s| s.id == self).unwrap_or(&SPECS[0])
    }

    pub fn as_str(self) -> &'static str {
        self.spec().key
    }

    pub fn from_str(s: &str) -> Self {
        SPECS.iter().find(|sp| sp.key == s).map(|sp| sp.id).unwrap_or(ThemeId::DaylightGlass)
    }

    pub fn short_name(self) -> &'static str {
        self.spec().short_name
    }

    pub fn label(self) -> &'static str {
        self.spec().label
    }

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|&t| t == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn tokens(self, glass_opacity: f32) -> ThemeTokens {
        let sp = self.spec();
        let (bg_a, panel_a, card_a) = if sp.is_glass {
            let g = glass_opacity.clamp(0.25, 0.95);
            (
                (g * 255.0).round() as u8,
                (g * 0.85 * 255.0).round() as u8,
                ((g + 0.12).clamp(0.32, 1.0) * 255.0).round() as u8,
            )
        } else {
            (255, 255, 255)
        };
        ThemeTokens {
            bg: Color32::from_rgba_unmultiplied(sp.bg[0], sp.bg[1], sp.bg[2], bg_a),
            panel: Color32::from_rgba_unmultiplied(sp.panel[0], sp.panel[1], sp.panel[2], panel_a),
            card: Color32::from_rgba_unmultiplied(sp.card[0], sp.card[1], sp.card[2], card_a),
            hover: Color32::from_rgba_unmultiplied(sp.hover[0], sp.hover[1], sp.hover[2], sp.hover[3]),
            line: Color32::from_rgba_unmultiplied(sp.line[0], sp.line[1], sp.line[2], sp.line[3]),
            text: Color32::from_rgb(sp.text[0], sp.text[1], sp.text[2]),
            muted: Color32::from_rgb(sp.muted[0], sp.muted[1], sp.muted[2]),
            primary: Color32::from_rgb(sp.primary[0], sp.primary[1], sp.primary[2]),
            on_primary: Color32::from_rgb(sp.on_primary[0], sp.on_primary[1], sp.on_primary[2]),
            focus: Color32::from_rgb(sp.focus[0], sp.focus[1], sp.focus[2]),
            ok: Color32::from_rgb(sp.ok[0], sp.ok[1], sp.ok[2]),
            bad: Color32::from_rgb(sp.bad[0], sp.bad[1], sp.bad[2]),
            term_bg: sp.term_bg,
            term_fg: sp.term_fg,
            term_muted: sp.term_muted,
            dwm_border_bgr: sp.dwm_border_bgr,
            is_dark: sp.is_dark,
            is_glass: sp.is_glass,
            r_modal: sp.radii[0],
            r_card: sp.radii[1],
            r_pill: sp.radii[2],
            r_btn: sp.radii[3],
            r_chip: sp.radii[4],
            border_width: sp.border_width,
            hard_shadow: sp.hard_shadow,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Density {
    Compact,
    Normal,
    Comfortable,
}

impl Density {
    pub fn as_str(self) -> &'static str {
        match self {
            Density::Compact => "compact",
            Density::Normal => "normal",
            Density::Comfortable => "comfortable",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "compact" => Density::Compact,
            "comfortable" => Density::Comfortable,
            _ => Density::Normal,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Density::Compact => "紧凑",
            Density::Normal => "标准",
            Density::Comfortable => "宽松",
        }
    }

    pub fn card_margin(self) -> egui::Margin {
        match self {
            Density::Compact => egui::Margin::symmetric(12, 8),
            Density::Normal => egui::Margin::symmetric(16, 12),
            Density::Comfortable => egui::Margin::symmetric(20, 15),
        }
    }

    pub fn card_gap(self) -> f32 {
        match self {
            Density::Compact => 6.0,
            Density::Normal => 10.0,
            Density::Comfortable => 14.0,
        }
    }
}

#[derive(Clone)]
pub struct ThemeTokens {
    pub bg: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub hover: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub primary: Color32,
    pub on_primary: Color32,
    pub focus: Color32,
    pub ok: Color32,
    pub bad: Color32,
    pub term_bg: &'static str,
    pub term_fg: &'static str,
    pub term_muted: &'static str,
    pub dwm_border_bgr: u32,
    pub is_dark: bool,
    pub is_glass: bool,
    pub r_modal: u8,
    pub r_card: u8,
    pub r_pill: u8,
    pub r_btn: u8,
    pub r_chip: u8,
    pub border_width: f32,
    pub hard_shadow: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shortcut {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: egui::Key,
}

impl Shortcut {
    pub const fn new(ctrl: bool, alt: bool, shift: bool, key: egui::Key) -> Self {
        Self { ctrl, alt, shift, key }
    }

    pub fn label(self) -> String {
        let mut parts = Vec::new();
        if self.ctrl { parts.push("Ctrl"); }
        if self.alt { parts.push("Alt"); }
        if self.shift { parts.push("Shift"); }
        let k = match self.key {
            egui::Key::Comma => ",",
            egui::Key::Period => ".",
            egui::Key::Slash => "/",
            egui::Key::Backslash => "\\",
            egui::Key::Minus => "-",
            egui::Key::Plus => "+",
            _ => self.key.name(),
        };
        parts.push(k);
        parts.join(" + ")
    }

    pub fn to_str(self) -> String {
        let mut parts = Vec::new();
        if self.ctrl { parts.push("Ctrl"); }
        if self.alt { parts.push("Alt"); }
        if self.shift { parts.push("Shift"); }
        parts.push(self.key.name());
        parts.join("+")
    }

    pub fn from_str(s: &str) -> Option<Self> {
        let (mut ctrl, mut alt, mut shift) = (false, false, false);
        let mut key = None;
        for part in s.split('+') {
            let p = part.trim();
            match p {
                "Ctrl" => ctrl = true,
                "Alt" => alt = true,
                "Shift" => shift = true,
                _ => key = egui::Key::from_name(p),
            }
        }
        key.map(|k| Self { ctrl, alt, shift, key: k })
    }

    pub fn matches(self, i: &egui::InputState) -> bool {
        i.modifiers.ctrl == self.ctrl
            && i.modifiers.alt == self.alt
            && i.modifiers.shift == self.shift
            && i.key_pressed(self.key)
    }

    pub fn capture(i: &egui::InputState) -> Option<Self> {
        for ev in &i.events {
            if let egui::Event::Key { key, pressed: true, modifiers, repeat: false, .. } = ev {
                if *key != egui::Key::Escape {
                    return Some(Self {
                        ctrl: modifiers.ctrl,
                        alt: modifiers.alt,
                        shift: modifiers.shift,
                        key: *key,
                    });
                }
            }
        }
        None
    }
}

#[derive(Clone, PartialEq)]
pub struct UiSettings {
    pub theme: ThemeId,
    pub density: Density,
    pub glass_opacity: f32,
    pub term_force_dark: bool,
    pub log_follow: bool,
    pub poll_ms: u64,
    pub default_delay_ms: u64,
    pub confirm_destructive: bool,
    pub key_next_theme: Shortcut,
    pub key_settings: Shortcut,
    pub key_refresh: Shortcut,
    pub key_switch_tab: Shortcut,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            theme: ThemeId::DaylightGlass,
            density: Density::Normal,
            glass_opacity: 0.72,
            term_force_dark: false,
            log_follow: true,
            poll_ms: 1000,
            default_delay_ms: 300,
            confirm_destructive: true,
            key_next_theme: Shortcut::new(true, false, false, egui::Key::T),
            key_settings: Shortcut::new(true, false, false, egui::Key::Comma),
            key_refresh: Shortcut::new(false, false, false, egui::Key::F5),
            key_switch_tab: Shortcut::new(true, false, false, egui::Key::Tab),
        }
    }
}

impl UiSettings {
    /// 与 exe 同目录的 settings.json，与 projectstart.toml 保持一致的定位习惯
    pub fn file_path() -> std::path::PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("settings.json")))
            .unwrap_or_else(|| std::path::PathBuf::from("settings.json"))
    }

    pub fn load_file() -> Self {
        Self::load_from_path(&Self::file_path())
    }

    pub fn save_file(&self) {
        self.save_to_path(&Self::file_path());
    }

    pub fn load_from_path(path: &std::path::Path) -> Self {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return Self::default();
        };
        let mut s = Self::default();
        if let Some(t) = v.get("theme").and_then(|x| x.as_str()) {
            s.theme = ThemeId::from_str(t);
        }
        if let Some(d) = v.get("density").and_then(|x| x.as_str()) {
            s.density = Density::from_str(d);
        }
        if let Some(o) = v.get("glass_opacity").and_then(|x| x.as_f64()) {
            s.glass_opacity = (o as f32).clamp(0.25, 0.95);
        }
        if let Some(b) = v.get("term_force_dark").and_then(|x| x.as_bool()) {
            s.term_force_dark = b;
        }
        if let Some(b) = v.get("log_follow").and_then(|x| x.as_bool()) {
            s.log_follow = b;
        }
        if let Some(p) = v.get("poll_ms").and_then(|x| x.as_u64()) {
            s.poll_ms = p.clamp(300, 5000);
        }
        if let Some(d) = v.get("default_delay_ms").and_then(|x| x.as_u64()) {
            s.default_delay_ms = d.min(5000);
        }
        if let Some(b) = v.get("confirm_destructive").and_then(|x| x.as_bool()) {
            s.confirm_destructive = b;
        }
        if let Some(sc) = v.get("shortcuts") {
            if let Some(k) = sc.get("next_theme").and_then(|x| x.as_str()).and_then(Shortcut::from_str) {
                s.key_next_theme = k;
            }
            if let Some(k) = sc.get("settings").and_then(|x| x.as_str()).and_then(Shortcut::from_str) {
                s.key_settings = k;
            }
            if let Some(k) = sc.get("refresh").and_then(|x| x.as_str()).and_then(Shortcut::from_str) {
                s.key_refresh = k;
            }
            if let Some(k) = sc.get("switch_tab").and_then(|x| x.as_str()).and_then(Shortcut::from_str) {
                s.key_switch_tab = k;
            }
        }
        s
    }

    pub fn save_to_path(&self, path: &std::path::Path) {
        let v = serde_json::json!({
            "theme": self.theme.as_str(),
            "density": self.density.as_str(),
            "glass_opacity": self.glass_opacity,
            "term_force_dark": self.term_force_dark,
            "log_follow": self.log_follow,
            "poll_ms": self.poll_ms,
            "default_delay_ms": self.default_delay_ms,
            "confirm_destructive": self.confirm_destructive,
            "shortcuts": {
                "next_theme": self.key_next_theme.to_str(),
                "settings": self.key_settings.to_str(),
                "refresh": self.key_refresh.to_str(),
                "switch_tab": self.key_switch_tab.to_str(),
            }
        });
        if let Ok(text) = serde_json::to_string_pretty(&v) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, path);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Appearance,
    Terminal,
    Behavior,
    Shortcuts,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 4] = [
        SettingsTab::Appearance,
        SettingsTab::Terminal,
        SettingsTab::Behavior,
        SettingsTab::Shortcuts,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SettingsTab::Appearance => "外观与主题",
            SettingsTab::Terminal => "终端与日志",
            SettingsTab::Behavior => "启动与安全",
            SettingsTab::Shortcuts => "快捷键",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_roundtrips_through_string() {
        for s in [
            Shortcut::new(true, false, false, egui::Key::T),
            Shortcut::new(true, false, false, egui::Key::Comma),
            Shortcut::new(false, false, false, egui::Key::F5),
            Shortcut::new(true, true, true, egui::Key::Tab),
        ] {
            assert_eq!(Shortcut::from_str(&s.to_str()), Some(s));
        }
        assert_eq!(Shortcut::from_str("invalid"), None);
    }

    #[test]
    fn glass_opacity_controls_alpha_even_on_obsidian() {
        let low = ThemeId::ObsidianGlass.tokens(0.30);
        let high = ThemeId::ObsidianGlass.tokens(0.90);
        assert!(low.bg.a() < high.bg.a());
        assert!(low.card.a() < high.card.a());
    }

    #[test]
    fn retro_pixel_is_opaque_and_sharp() {
        let px = ThemeId::RetroPixel.tokens(0.30);
        assert!(!px.is_glass);
        assert!(px.hard_shadow);
        assert_eq!(px.bg.a(), 255);
        assert_eq!(px.card.a(), 255);
        assert_eq!([px.r_modal, px.r_card, px.r_pill, px.r_btn, px.r_chip], GLASS_RADII);
        assert_eq!(ThemeId::from_str(ThemeId::RetroPixel.as_str()), ThemeId::RetroPixel);
    }

    #[test]
    fn ui_settings_roundtrips_via_json_file() {
        let path = std::env::temp_dir().join(format!("ps_test_settings_{}.json", std::process::id()));
        let orig = UiSettings {
            theme: ThemeId::RetroPixel,
            density: Density::Compact,
            glass_opacity: 0.55,
            term_force_dark: true,
            log_follow: false,
            poll_ms: 2000,
            default_delay_ms: 600,
            confirm_destructive: false,
            key_next_theme: Shortcut::new(true, true, false, egui::Key::K),
            ..UiSettings::default()
        };
        orig.save_to_path(&path);
        let loaded = UiSettings::load_from_path(&path);
        let _ = std::fs::remove_file(&path);
        assert!(loaded == orig);
    }
}
