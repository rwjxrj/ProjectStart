use super::platform::decode_line;
use super::{LOG_LINE_MAX, LOG_LINES, LOG_TAIL_BYTES};

/// 日志增量读取：记住偏移，只读新增字节，只解码新行
#[derive(Default)]
pub(super) struct Tail {
    path: Option<std::path::PathBuf>,
    off: u64,
    buf: Vec<u8>,
    skip_partial: bool,
    lines: std::collections::VecDeque<String>,
}

impl Tail {
    pub(super) fn reset(&mut self, path: &std::path::Path, window: u64) {
        self.path = Some(path.to_path_buf());
        self.buf.clear();
        self.lines.clear();
        self.off = std::fs::metadata(path)
            .map(|m| m.len().saturating_sub(window))
            .unwrap_or(0);
        // 从窗口中间开始读，第一行多半是半截，丢掉
        self.skip_partial = self.off > 0;
    }

    /// 返回 true 表示有新内容
    pub(super) fn poll(&mut self, path: &std::path::Path) -> bool {
        use std::io::{Read, Seek, SeekFrom};
        let len = match std::fs::metadata(path) {
            Ok(m) => m.len(),
            Err(_) => {
                // 文件没了/被删后重建：清掉偏移，下次按新路径重新取尾部，避免从旧偏移跳过新文件开头
                let had_lines = !self.lines.is_empty();
                self.path = None;
                self.off = 0;
                self.buf.clear();
                self.lines.clear();
                self.skip_partial = false;
                return had_lines;
            }
        };
        if self.path.as_deref() != Some(path) || len < self.off {
            self.reset(path, LOG_TAIL_BYTES);
        }
        if len <= self.off {
            return false;
        }
        let mut f = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(_) => return false,
        };
        if f.seek(SeekFrom::Start(self.off)).is_err() {
            return false;
        }
        let mut new = Vec::new();
        if f.take(4 << 20).read_to_end(&mut new).is_err() {
            return false;
        }
        self.off += new.len() as u64;
        self.push_bytes(&new);
        true
    }

    fn push_bytes(&mut self, new: &[u8]) {
        let mut data: Vec<u8> = std::mem::take(&mut self.buf);
        data.extend_from_slice(new);
        let mut start = 0;
        for (i, b) in data.iter().enumerate() {
            if *b != b'\n' {
                continue;
            }
            let line = &data[start..i];
            if self.skip_partial {
                self.skip_partial = false;
            } else if line.len() <= LOG_LINE_MAX {
                self.lines.push_back(strip_ansi(&decode_line(line)));
                if self.lines.len() > LOG_LINES {
                    self.lines.pop_front();
                }
            }
            start = i + 1;
        }
        self.buf = data[start..].to_vec();
        // 没有换行的超长流（如进度条）别把缓冲撑爆
        if self.buf.len() > LOG_LINE_MAX {
            self.buf.clear();
            self.skip_partial = true;
        }
    }

    pub(super) fn text(&self) -> String {
        self.lines.iter().cloned().collect::<Vec<_>>().join("\n")
    }

}

/// 日志里的 ANSI 转义（vite/uv 会输出颜色和光标控制）在 GUI 里显示成乱码，直接剥掉
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match it.peek() {
            Some('[') => {
                it.next();
                // CSI 序列：吃到 @-~ 的终止字节
                while let Some(&n) = it.peek() {
                    it.next();
                    if ('\u{40}'..='\u{7e}').contains(&n) {
                        break;
                    }
                }
            }
            Some(']') => {
                it.next();
                // OSC 序列：吃到 BEL 或 ESC \ (ST) 结束符
                while let Some(n) = it.next() {
                    if n == '\u{7}' {
                        break;
                    }
                    if n == '\u{1b}' {
                        if it.peek() == Some(&'\\') {
                            it.next();
                        }
                        break;
                    }
                }
            }
            _ => {
                it.next();
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{strip_ansi, Tail};
    use std::io::Write;

    #[test]
    fn strips_color_sequences() {
        let raw = "\u{1b}[32m\u{1b}[1mVITE\u{1b}[22m v6.4.3\u{1b}[39m\n  \u{1b}[32m\u{279c}\u{1b}[39m Local   \u{1b}[36mhttp://localhost:5173/\u{1b}[39m";
        assert_eq!(
            strip_ansi(raw),
            "VITE v6.4.3\n  \u{279c} Local   http://localhost:5173/"
        );
    }

    #[test]
    fn keeps_plain_text() {
        assert_eq!(strip_ansi("ok 中文"), "ok 中文");
    }

    #[test]
    fn strips_osc_terminated_by_st() {
        // OSC 以 ESC \ (ST) 结束，应整段剥掉且不影响后续文字
        assert_eq!(strip_ansi("a\u{1b}]0;标题\u{1b}\\b"), "ab");
    }

    #[test]
    fn recreated_log_is_read_from_its_start_not_old_offset() {
        let dir = std::env::temp_dir().join(format!("zj-tail-recreate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("r.log");
        std::fs::write(&p, format!("{}\n", "x".repeat(300))).unwrap();
        let mut t = Tail::default();
        t.reset(&p, 1024);
        assert!(t.poll(&p));
        let off_before = 301;
        // 文件被删又新建：新文件比旧偏移更长，旧实现会从 301 开始读，丢掉开头
        std::fs::remove_file(&p).unwrap();
        assert!(t.poll(&p));
        assert_eq!(t.text(), "");
        std::fs::write(&p, format!("brandnew-head\n{}\n", "y".repeat(400))).unwrap();
        assert!(t.poll(&p));
        assert!(t.text().starts_with("brandnew-head"), "新文件开头被跳过: {:?}", t.text());
        assert!(off_before > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_only_appended_lines() {
        let dir = std::env::temp_dir().join("zj-tail-test");
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("a.log");
        std::fs::write(&p, b"one\ntwo\n").unwrap();
        let mut t = Tail::default();
        t.reset(&p, 1024);
        assert!(t.poll(&p));
        assert_eq!(t.text(), "one\ntwo");
        // 没变化就不该报 changed
        assert!(!t.poll(&p));
        std::fs::OpenOptions::new()
            .append(true)
            .open(&p)
            .unwrap()
            .write_all(b"three\n")
            .unwrap();
        assert!(t.poll(&p));
        assert_eq!(t.text(), "one\ntwo\nthree");
        let _ = std::fs::remove_file(&p);
    }
}