//! 自写 ConPTY 封装：阻塞管道读写 + 挂起创建（先进 Job 再恢复运行，子进程不会漏出 Job）。
//!
//! 关闭顺序要点（参照 alacritty）：读线程必须一直读到 EOF；进程退出后调 `close()`
//! 关掉伪控制台，输出管道才会 EOF。读线程停读时 ClosePseudoConsole 可能阻塞。

use std::ffi::{c_void, OsStr, OsString};
use std::fs::File;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::FromRawHandle;
use std::path::Path;
use std::sync::Mutex;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Console::{
    ClosePseudoConsole, CreatePseudoConsole, ResizePseudoConsole, SetConsoleCtrlHandler, COORD,
    HPCON,
};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
    InitializeProcThreadAttributeList, ResumeThread, TerminateProcess, UpdateProcThreadAttribute,
    WaitForSingleObject, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
    EXTENDED_STARTUPINFO_PRESENT, INFINITE, LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION,
    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, STARTF_USESTDHANDLES, STARTUPINFOEXW,
};

/// 一个跑在伪控制台里的进程。读写端在 `spawn` 时单独交出去，各自放线程里阻塞用。
pub struct ConPty {
    hpc: Mutex<Option<HPCON>>,
    process: HANDLE,
    pid: u32,
}
// saf: HPCON/HANDLE 是内核句柄，跨线程使用安全；hpc 的关闭由 Mutex 保证只做一次
unsafe impl Send for ConPty {}
unsafe impl Sync for ConPty {}

pub struct PtySpec<'a> {
    /// 完整命令行，如 `cmd.exe /s /k "<cmd>"`
    pub cmdline: String,
    pub dir: &'a Path,
    /// 覆盖/追加到继承环境上的变量
    pub env: &'a [(&'a str, &'a str)],
    pub cols: u16,
    pub rows: u16,
}

/// 项目命令的标准包装：`/s` 让 cmd 只剥最外层引号，命令里的引号原样保留；`/k` 跑完不退出
pub fn shell_cmdline(cmd: &str) -> String {
    format!("cmd.exe /s /k \"{cmd}\"")
}

struct Owned(HANDLE);
impl Owned {
    fn into_file(self) -> File {
        let h = self.0;
        std::mem::forget(self);
        // saf: 句柄所有权转给 File，由它负责关闭
        unsafe { File::from_raw_handle(h.0 as _) }
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn coord(cols: u16, rows: u16) -> COORD {
    COORD { X: cols.max(1) as i16, Y: rows.max(1) as i16 }
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// 继承当前环境 + 覆盖项，按 Windows 要求（键名不区分大小写排序）拼成 UTF-16 环境块
fn env_block(extra: &[(&str, &str)]) -> Vec<u16> {
    let mut vars: Vec<(OsString, OsString)> = std::env::vars_os()
        .filter(|(k, _)| !extra.iter().any(|(e, _)| OsStr::new(e).eq_ignore_ascii_case(k)))
        .collect();
    vars.extend(extra.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))));
    vars.sort_by_cached_key(|(k, _)| k.to_string_lossy().to_uppercase());
    let mut block = Vec::new();
    for (k, v) in vars {
        block.extend(k.encode_wide());
        block.push('=' as u16);
        block.extend(v.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

/// 起一个挂起的伪控制台进程，调 `before_resume(pid)`（用来挂进 Job），成功后再恢复运行。
/// 返回 (控制句柄, 输出读端, 输入写端)。
pub fn spawn(
    spec: &PtySpec,
    before_resume: impl FnOnce(u32) -> Result<(), String>,
) -> Result<(ConPty, File, File), String> {
    unsafe {
        let (mut in_r, mut in_w, mut out_r, mut out_w) =
            (HANDLE::default(), HANDLE::default(), HANDLE::default(), HANDLE::default());
        CreatePipe(&mut in_r, &mut in_w, None, 0).map_err(|e| format!("CreatePipe(in): {e}"))?;
        let (in_r, in_w) = (Owned(in_r), Owned(in_w));
        CreatePipe(&mut out_r, &mut out_w, None, 0).map_err(|e| format!("CreatePipe(out): {e}"))?;
        let (out_r, out_w) = (Owned(out_r), Owned(out_w));

        let hpc = CreatePseudoConsole(coord(spec.cols, spec.rows), in_r.0, out_w.0, 0)
            .map_err(|e| format!("CreatePseudoConsole: {e}"))?;

        // 属性表：第一次调用只为拿大小，必然"失败"
        let mut size = 0usize;
        let _ = InitializeProcThreadAttributeList(None, 1, None, &mut size);
        let mut buf = vec![0u8; size];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(buf.as_mut_ptr() as *mut c_void);
        let fail = |msg: String| {
            ClosePseudoConsole(hpc);
            msg
        };
        InitializeProcThreadAttributeList(Some(list), 1, None, &mut size)
            .map_err(|e| fail(format!("InitializeProcThreadAttributeList: {e}")))?;
        if let Err(e) = UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            Some(hpc.0 as *const c_void),
            std::mem::size_of::<HPCON>(),
            None,
            None,
        ) {
            DeleteProcThreadAttributeList(list);
            return Err(fail(format!("UpdateProcThreadAttribute: {e}")));
        }

        let mut si = STARTUPINFOEXW::default();
        si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        // daemon 自己的 std 句柄可能被重定向；不显式置空的话子进程会继承它们而不走伪控制台
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        si.lpAttributeList = list;

        let mut cmd = wide(OsStr::new(&spec.cmdline));
        let dir = wide(spec.dir.as_os_str());
        let env = env_block(spec.env);
        let mut pi = PROCESS_INFORMATION::default();
        // 子进程会继承父进程的"忽略 Ctrl+C"标记（cargo、被 Ctrl+C 处理过的启动器都可能设过），
        // 继承到了 ConPTY 里的 ^C 就失效。创建前把本进程恢复为默认处理。
        let _ = SetConsoleCtrlHandler(None, false);
        let r = CreateProcessW(
            PCWSTR::null(),
            Some(PWSTR(cmd.as_mut_ptr())),
            None,
            None,
            false,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
            Some(env.as_ptr() as *const c_void),
            PCWSTR(dir.as_ptr()),
            &si.StartupInfo,
            &mut pi,
        );
        DeleteProcThreadAttributeList(list);
        drop(buf);
        if let Err(e) = r {
            return Err(fail(format!("CreateProcess `{}`: {e}", spec.cmdline)));
        }
        // 伪控制台已复制了这两端，父进程这边关掉，否则输出管道永远不会 EOF
        drop(in_r);
        drop(out_w);

        let thread = Owned(pi.hThread);
        if let Err(e) = before_resume(pi.dwProcessId) {
            let _ = TerminateProcess(pi.hProcess, 1);
            let _ = CloseHandle(pi.hProcess);
            ClosePseudoConsole(hpc);
            return Err(e);
        }
        ResumeThread(thread.0);
        drop(thread);

        let pty = ConPty { hpc: Mutex::new(Some(hpc)), process: pi.hProcess, pid: pi.dwProcessId };
        Ok((pty, out_r.into_file(), in_w.into_file()))
    }
}

impl ConPty {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        if let Some(h) = *self.hpc.lock().unwrap() {
            unsafe {
                let _ = ResizePseudoConsole(h, coord(cols, rows));
            }
        }
    }

    /// 阻塞到进程退出，返回退出码
    pub fn wait(&self) -> u32 {
        unsafe {
            WaitForSingleObject(self.process, INFINITE);
            let mut code = 0u32;
            let _ = GetExitCodeProcess(self.process, &mut code);
            code
        }
    }

    /// 关伪控制台：之后输出读端会读到 EOF。重复调用无副作用。
    pub fn close(&self) {
        if let Some(h) = self.hpc.lock().unwrap().take() {
            unsafe { ClosePseudoConsole(h) };
        }
    }
}

impl Drop for ConPty {
    fn drop(&mut self) {
        self.close();
        unsafe {
            let _ = CloseHandle(self.process);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::mpsc::{channel, Receiver};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn reader_thread(mut out: File) -> Receiver<Vec<u8>> {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                match out.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if tx.send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        rx
    }

    /// 累积输出直到出现 needle；ConPTY 会插控制序列，所以只做子串匹配
    fn wait_for(rx: &Receiver<Vec<u8>>, acc: &mut String, needle: &str, secs: u64) -> bool {
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            if acc.contains(needle) {
                return true;
            }
            if let Ok(b) = rx.recv_timeout(Duration::from_millis(200)) {
                acc.push_str(&String::from_utf8_lossy(&b));
            }
        }
        acc.contains(needle)
    }

    fn spec(cmd: &str) -> PtySpec<'static> {
        PtySpec {
            cmdline: shell_cmdline(cmd),
            dir: Path::new("C:\\"),
            env: &[("ZJ_PTY_TEST", "zj-env-ok")],
            cols: 120,
            rows: 30,
        }
    }

    // 输出里用 ^ 拆开关键字：cmd 回显的是带 ^ 的输入，只有真正执行后才会出现完整单词
    #[test]
    fn runs_command_then_stays_interactive_and_exits() {
        let mut seen_pid = 0;
        let (pty, out, mut inp) = spawn(&spec("echo hel^lo-zj & echo %ZJ_PTY_TEST%"), |pid| {
            seen_pid = pid;
            Ok(())
        })
        .unwrap();
        assert_eq!(seen_pid, pty.pid());
        let rx = reader_thread(out);
        let mut acc = String::new();
        assert!(wait_for(&rx, &mut acc, "hello-zj", 10), "首条命令没执行: {acc:?}");
        assert!(wait_for(&rx, &mut acc, "zj-env-ok", 5), "环境变量没传进去: {acc:?}");

        inp.write_all(b"echo sec^ond-zj\r").unwrap();
        assert!(wait_for(&rx, &mut acc, "second-zj", 10), "/k 后不能继续输入: {acc:?}");

        pty.resize(80, 20);
        inp.write_all(b"exit 7\r").unwrap();
        let pty = Arc::new(pty);
        let p2 = pty.clone();
        let (tx, done) = channel();
        std::thread::spawn(move || tx.send(p2.wait()).ok());
        let code = done.recv_timeout(Duration::from_secs(10)).expect("exit 后进程没退出");
        assert_eq!(code, 7);
        pty.close();
        // close 后读端必须 EOF，读线程结束 → 发送端断开
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                _ if Instant::now() > end => panic!("close 后输出管道没有 EOF"),
                _ => {}
            }
        }
    }

    #[test]
    fn ctrl_c_stops_foreground_command_but_keeps_shell() {
        let (pty, out, mut inp) = spawn(&spec("ping -t 127.0.0.1"), |_| Ok(())).unwrap();
        let rx = reader_thread(out);
        let mut acc = String::new();
        assert!(wait_for(&rx, &mut acc, "127.0.0.1", 10), "ping 没跑起来: {acc:?}");
        inp.write_all(b"\x03").unwrap();
        std::thread::sleep(Duration::from_millis(800));
        inp.write_all(b"echo aft^er-zj\r").unwrap();
        // 并行跑测试时机器忙，^C 偶尔在 ping 装好处理函数前到达而被吞；没停就再发一次
        for _ in 0..3 {
            if wait_for(&rx, &mut acc, "after-zj", 4) {
                break;
            }
            inp.write_all(b"\x03").unwrap();
            std::thread::sleep(Duration::from_millis(800));
            inp.write_all(b"echo aft^er-zj\r").unwrap();
        }
        assert!(wait_for(&rx, &mut acc, "after-zj", 4), "Ctrl+C 后 shell 不在了: {acc:?}");
        inp.write_all(b"exit\r").unwrap();
        pty.wait();
        pty.close();
    }

    #[test]
    fn before_resume_failure_kills_the_child() {
        let r = spawn(&spec("echo never"), |_| Err("job 失败".to_string()));
        assert_eq!(r.err().as_deref(), Some("job 失败"));
    }
}
