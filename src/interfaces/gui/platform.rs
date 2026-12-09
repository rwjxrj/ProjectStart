use eframe::egui;
use std::path::PathBuf;

/// 双击 exe 会附一个控制台窗口，进来先摘掉，只留 GUI
pub(super) fn detach_console() {
    // saf: FreeConsole 只分离当前进程的控制台，不影响其它进程；失败（本来就没有）忽略即可
    unsafe {
        let _ = windows::Win32::System::Console::FreeConsole();
    }
}

/// 单实例守卫：抢到命名互斥体返回 Some(句柄，需持有到进程结束)；
/// 已有实例在跑则把旧窗口唤到前台并返回 None。
pub(super) fn acquire_single_instance() -> Option<windows::Win32::Foundation::HANDLE> {
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };
    use windows::core::w;
    // saf: 名字固定、Local\ 按登录会话隔离；创建失败时放行，不能因守卫坏了就打不开 GUI
    let handle = match unsafe { CreateMutexW(None, false, w!("Local\\ProjectStart.GUI.SingleInstance")) } {
        Ok(h) => h,
        Err(_) => return Some(windows::Win32::Foundation::HANDLE::default()),
    };
    if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        return Some(handle);
    }
    // 已有实例：唤起旧窗口
    if let Ok(hwnd) = unsafe { FindWindowW(None, w!("ProjectStart 项目启动器")) } {
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }
    None
}

/// 窗口/任务栏图标；资源在编译期嵌入，解码失败时退回系统默认图标
pub(super) fn app_icon() -> Option<egui::IconData> {
    let image = image::load_from_memory(include_bytes!("../../../assets/app.png")).ok()?.to_rgba8();
    let (width, height) = image.dimensions();
    Some(egui::IconData { rgba: image.into_raw(), width, height })
}

pub(super) fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let system = |name: &str| -> Option<std::sync::Arc<egui::FontData>> {
        let path = PathBuf::from("C:\\Windows\\Fonts").join(name);
        std::fs::read(path)
            .ok()
            .map(|bytes| std::sync::Arc::new(egui::FontData::from_owned(bytes)))
    };
    // 拉丁优先系统的 Segoe UI / Consolas：egui 自带的 Ubuntu/Noto 在 11~13px 下偏糊
    if let Some(data) = system("segoeui.ttf") {
        fonts.font_data.insert("latin".to_string(), data);
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "latin".to_string());
    }
    if let Some(data) = system("consola.ttf") {
        fonts.font_data.insert("latin-mono".to_string(), data);
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, "latin-mono".to_string());
    }
    // 中文回退到系统黑体；两个 family 都放末尾，只有缺字形时才命中
    for name in ["msyh.ttc", "simhei.ttf", "msyh.ttf"] {
        let path = PathBuf::from("C:\\Windows\\Fonts").join(name);
        if let Ok(bytes) = std::fs::read(path) {
            let mut data = egui::FontData::from_owned(bytes);
            data.index = 0;
            fonts.font_data.insert("cjk".to_string(), std::sync::Arc::new(data));
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .push("cjk".to_string());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("cjk".to_string());
            break;
        }
    }
    ctx.set_fonts(fonts);
}

/// 根据当前主题动态设置 Windows 11 圆角、暗色模式属性、Acrylic 系统材质与边框色
pub(super) fn apply_glass_backdrop(is_dark: bool, border_bgr: u32, is_glass: bool) {
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWINDOWATTRIBUTE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    };
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    use windows::core::w;
    let Ok(hwnd) = (unsafe { FindWindowW(None, w!("ProjectStart 项目启动器")) }) else {
        return;
    };
    let pref = DWMWCP_ROUND;
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&pref) as u32,
        )
    };
    // DWMWA_USE_IMMERSIVE_DARK_MODE (20)
    let dark_val: i32 = if is_dark { 1 } else { 0 };
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(20),
            &dark_val as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&dark_val) as u32,
        )
    };
    // DWMWA_SYSTEMBACKDROP_TYPE (38)：3 = Acrylic（透出下方图层），1 = None（实底纸质/像素）
    let backdrop: i32 = if is_glass { 3 } else { 1 };
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(38),
            &backdrop as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&backdrop) as u32,
        )
    };
    // DWMWA_BORDER_COLOR (34)
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(34),
            &border_bgr as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&border_bgr) as u32,
        )
    };
}

/// UTF-8 坏了就按 GBK 解；Windows 中文工具的输出基本是 GBK
pub(super) fn decode_line(bytes: &[u8]) -> String {
    let lossy = String::from_utf8_lossy(bytes);
    if !lossy.contains('\u{fffd}') {
        return lossy.into_owned();
    }
    use windows::Win32::Globalization::{MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
    let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
    // saf: 先问长度再按长度分配，两句调用参数一致；936 = GBK 代码页
    let n = unsafe { MultiByteToWideChar(936, flags, bytes, None) };
    if n <= 0 {
        return lossy.into_owned();
    }
    let mut wide = vec![0u16; n as usize];
    unsafe { MultiByteToWideChar(936, flags, bytes, Some(&mut wide)) };
    String::from_utf16_lossy(&wide)
}

#[cfg(test)]
mod tests {
    use super::{app_icon, decode_line};

    #[test]
    fn embeds_square_icon() {
        let icon = app_icon().expect("图标应可解码");
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }

    #[test]
    fn decodes_gbk_and_utf8_lines() {
        assert_eq!(decode_line(b"vite ready"), "vite ready");
        // “中文” 的 GBK 字节
        assert_eq!(decode_line(b"\xd6\xd0\xce\xc4"), "中文");
        assert_eq!(decode_line("中文".as_bytes()), "中文");
    }
}
