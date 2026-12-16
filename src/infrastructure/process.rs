use crate::application::projects::ProcessControl;
use crate::domain::config::Project;
use crate::infrastructure::pty::{self, ConPty, PtySpec};
use std::collections::{HashMap, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
};

/// 伪控制台初始尺寸；GUI 连上后按终端面板大小调整（多个 GUI 时以最后一次为准）
const PTY_COLS: u16 = 120;
const PTY_ROWS: u16 = 30;
/// 单个项目日志上限：启动时若已超过就先轮转成 `<id>.log.1`（只留一代）
const LOG_ROTATE_BYTES: u64 = 2 * 1024 * 1024;
/// 回放缓冲：GUI 连上/重连时先补这么多历史输出
const RING_BYTES: usize = 256 * 1024;

/// 一个 Job 句柄：Drop 时 CloseHandle 触发 KILL_ON_JOB_CLOSE，整棵进程树一起走。
pub struct Job(HANDLE);
unsafe impl Send for Job {}

impl Job {
    fn new() -> Result<Job, String> {
        unsafe {
            let job = CreateJobObjectW(None, None).map_err(|e| format!("CreateJobObject: {e}"))?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .map_err(|e| format!("SetInformationJobObject: {e}"))?;
            Ok(Job(job))
        }
    }

    fn attach(&self, pid: u32) -> Result<(), String> {
        unsafe {
            // saf: 需要 SET_QUOTA 才能加入 Job，TERMINATE 供兜底强杀
            let h = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid)
                .map_err(|e| format!("OpenProcess({pid}): {e}"))?;
            let r = AssignProcessToJobObject(self.0, h);
            let _ = CloseHandle(h);
            r.map_err(|e| format!("AssignProcessToJobObject: {e}"))
        }
    }

    fn kill(&self) {
        unsafe {
            let _ = TerminateJobObject(self.0, 1);
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// 一段输出：广播给多个 GUI 时共享同一份字节
pub type Chunk = Arc<[u8]>;

/// 输出分发：回放环形缓冲 + 已连接的订阅者。回放与订阅在同一把锁里拿，不丢也不重。
#[derive(Default)]
struct Hub {
    ring: VecDeque<u8>,
    subs: Vec<Sender<Chunk>>,
    closed: bool,
}

impl Hub {
    fn publish(&mut self, b: &[u8]) {
        self.ring.extend(b);
        let over = self.ring.len().saturating_sub(RING_BYTES);
        self.ring.drain(..over);
        let chunk: Chunk = b.into();
        // 断开的 GUI 在这里顺手剔掉
        self.subs.retain(|s| s.send(chunk.clone()).is_ok());
    }

    fn subscribe(&mut self) -> Option<(Vec<u8>, Receiver<Chunk>)> {
        if self.closed {
            return None;
        }
        let (tx, rx) = channel();
        self.subs.push(tx);
        Some((self.ring.iter().copied().collect(), rx))
    }

    /// 会话结束：丢掉发送端，订阅者的 Receiver 随之结束，长连接据此断开
    fn close(&mut self) {
        self.closed = true;
        self.subs.clear();
    }
}

/// 一个项目的终端会话：伪控制台里跑 `cmd.exe /k <cmd>`，命令结束后 shell 仍在，可继续输入
pub struct Session {
    pty: ConPty,
    input: Mutex<File>,
    hub: Mutex<Hub>,
}

impl Session {
    pub fn write(&self, b: &[u8]) {
        if let Ok(mut f) = self.input.lock() {
            let _ = f.write_all(b);
        }
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        self.pty.resize(cols, rows);
    }

    /// 先拿回放，之后的实时输出从 Receiver 来；会话已结束返回 None
    pub fn subscribe(&self) -> Option<(Vec<u8>, Receiver<Chunk>)> {
        self.hub.lock().unwrap().subscribe()
    }
}

struct Running {
    pid: u32,
    started: u64,
    job: Job,
    session: Arc<Session>,
}

pub struct Supervisor {
    procs: Mutex<HashMap<String, Running>>,
    /// 让后台 wait 线程能安全拿回自身，避免把 &self 逃逸成裸指针
    me: Weak<Supervisor>,
}

impl Supervisor {
    pub fn new() -> Arc<Supervisor> {
        Arc::new_cyclic(|me| Supervisor {
            procs: Mutex::new(HashMap::new()),
            me: me.clone(),
        })
    }

    /// 运行中项目的终端会话，供长连接服务接入
    pub fn session(&self, id: &str) -> Option<Arc<Session>> {
        self.procs.lock().unwrap().get(id).map(|r| r.session.clone())
    }

    /// 启动单个项目；已在运行则跳过。返回 (pid, 是否新启动)。
    pub fn start(&self, p: &Project) -> Result<(u32, bool), String> {
        // 端口探测可能等几百毫秒，不能占着全局锁挡住 /status、/down 和其它项目启动
        {
            let procs = self.procs.lock().unwrap();
            if let Some(r) = procs.get(&p.id) {
                return Ok((r.pid, false));
            }
        }
        if let Some(port) = p.port && crate::infrastructure::ports::occupied(port) {
            // PORT_BUSY 前缀供 GUI 识别并弹出「强制启动」确认；CLI 用户仍能读到后半句提示
            return Err(format!("PORT_BUSY:{port}:端口 {port} 已被占用，先 projectstart kill-port {port}"));
        }
        // 查重与登记必须同锁：探测期间别人可能已启动同一项目，否则会各启动一份，后 insert 丢掉前一个 Job
        let mut procs = self.procs.lock().unwrap();
        if let Some(r) = procs.get(&p.id) {
            return Ok((r.pid, false));
        }
        let job = Job::new()?;
        let log_path = crate::domain::config::Config::log_file(&p.id);
        if let Some(dir) = log_path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("建日志目录: {e}"))?;
        }
        rotate_if_large(&log_path, LOG_ROTATE_BYTES);
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .map_err(|e| format!("打开日志 {}: {e}", log_path.display()))?;
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let _ = writeln!(log, "\n=== [zj] start {} @{stamp} : {} ===", p.name, p.cmd);

        // Python 不认 ConPTY 时也可能退化成 GBK/locale 编码，强制 UTF-8
        let env = [("PYTHONIOENCODING", "utf-8"), ("PYTHONUTF8", "1")];
        let spec = PtySpec {
            cmdline: pty::shell_cmdline(&p.cmd),
            dir: Path::new(&p.dir),
            env: &env,
            cols: PTY_COLS,
            rows: PTY_ROWS,
        };
        // 挂起创建 → 进 Job → 再恢复：子进程跑起来之前就在 Job 里，fork 出的孙进程也逃不掉
        let (conpty, mut out, input) = pty::spawn(&spec, |pid| job.attach(pid))
            .map_err(|e| format!("启动 {} 失败: {e}", p.name))?;
        let pid = conpty.pid();
        let session = Arc::new(Session {
            pty: conpty,
            input: Mutex::new(input),
            hub: Mutex::new(Hub::default()),
        });

        // 先登记再起线程：命令瞬间退出时 wait 线程要能按 pid 摘掉这一项，否则会留下僵尸「运行中」
        procs.insert(p.id.clone(), Running { pid, started: stamp, job, session: session.clone() });
        // 读线程必须一直读到 EOF，否则 close 会卡住
        let s = session.clone();
        std::thread::spawn(move || pump(&mut out, log, &s));

        let id = p.id.clone();
        let name = p.name.clone();
        let weak = self.me.clone();
        let s = session.clone();
        std::thread::spawn(move || {
            let code = s.pty.wait();
            // shell 没了才关伪控制台，输出管道随之 EOF，读线程退出（stop 杀 Job 后也走这里）
            s.pty.close();
            // 拿回 Arc 再操作 procs；Supervisor 已被释放（正常不会发生）就直接退出，避免悬垂
            let Some(sup) = weak.upgrade() else { return };
            // 按 pid 核对：停止后立刻重启时，别把新起的那份摘掉
            let removed = {
                let mut m = sup.procs.lock().unwrap();
                m.get(&id).is_some_and(|r| r.pid == pid) && m.remove(&id).is_some()
            };
            if removed {
                let line = format!("\n=== [zj] {name} 已退出, code={code} ===\n");
                if let Ok(mut f) = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(crate::domain::config::Config::log_file(&id))
                {
                    let _ = f.write_all(line.as_bytes());
                }
            }
        });

        Ok((pid, true))
    }

    pub fn stop(&self, id: &str) -> bool {
        let mut map = self.procs.lock().unwrap();
        match map.remove(id) {
            Some(r) => {
                r.job.kill();
                true
            }
            None => false,
        }
    }

    pub fn snapshot(&self) -> Vec<(String, u32, u64)> {
        self.procs
            .lock()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.pid, v.started))
            .collect()
    }

    pub fn stop_all(&self) {
        let ids: Vec<String> = self.procs.lock().unwrap().keys().cloned().collect();
        for id in ids {
            self.stop(&id);
        }
    }
}

impl ProcessControl for Supervisor {
    fn start(&self, p: &Project) -> Result<(u32, bool), String> {
        Supervisor::start(self, p)
    }
    fn stop(&self, id: &str) -> bool {
        Supervisor::stop(self, id)
    }
    fn stop_all(&self) {
        Supervisor::stop_all(self)
    }
    fn snapshot(&self) -> Vec<(String, u32, u64)> {
        Supervisor::snapshot(self)
    }
}

/// 伪控制台输出写两处：日志文件（重启 daemon 后仍可查）+ 回放缓冲/已连接 GUI
fn pump(r: &mut impl Read, mut log: File, s: &Session) {
    let mut buf = [0u8; 8192];
    loop {
        match r.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let _ = log.write_all(&buf[..n]);
                let _ = log.flush();
                s.hub.lock().unwrap().publish(&buf[..n]);
            }
        }
    }
    s.hub.lock().unwrap().close();
}

/// 文件超过 `limit` 才轮转成 `.log.1`（覆盖上一代）；文件被占用等失败就继续追加，不丢数据
fn rotate_if_large(path: &std::path::Path, limit: u64) -> bool {
    let big = std::fs::metadata(path).map(|m| m.len() > limit).unwrap_or(false);
    big && std::fs::rename(path, path.with_extension("log.1")).is_ok()
}

#[cfg(test)]
mod tests {
    use super::{rotate_if_large, Hub, RING_BYTES};

    #[test]
    fn hub_replays_tail_then_streams_without_gaps_and_ends_on_close() {
        let mut h = Hub::default();
        h.publish(&vec![b'a'; RING_BYTES]);
        h.publish(b"xyz");
        let (replay, rx) = h.subscribe().unwrap();
        // 环形缓冲只留最后 RING_BYTES：最早的 3 个 a 被挤掉
        assert_eq!(replay.len(), RING_BYTES);
        assert!(replay.ends_with(b"xyz"));
        h.publish(b"live");
        assert_eq!(&*rx.recv().unwrap(), b"live");
        h.close();
        assert!(rx.recv().is_err(), "close 后订阅者应结束");
        assert!(h.subscribe().is_none());
    }

    #[test]
    fn hub_drops_disconnected_subscribers() {
        let mut h = Hub::default();
        let (_, rx) = h.subscribe().unwrap();
        drop(rx);
        h.publish(b"x");
        assert!(h.subs.is_empty());
    }

    #[test]
    fn rotates_only_past_the_limit_and_keeps_one_generation() {
        let dir = std::env::temp_dir().join(format!("zj-log-rot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("p.log");
        let limit = 1024;

        std::fs::write(&log, vec![b'x'; 1025]).unwrap();
        assert!(rotate_if_large(&log, limit));
        assert!(!log.exists());
        assert_eq!(std::fs::metadata(dir.join("p.log.1")).unwrap().len(), 1025);

        // 恰好等于上限不轮转；未超限的新文件也不该动上一代
        std::fs::write(&log, vec![b'y'; 1024]).unwrap();
        assert!(!rotate_if_large(&log, limit));
        assert_eq!(std::fs::metadata(&log).unwrap().len(), 1024);
        assert_eq!(std::fs::metadata(dir.join("p.log.1")).unwrap().len(), 1025);

        std::fs::write(&log, vec![b'z'; 2000]).unwrap();
        assert!(rotate_if_large(&log, limit));
        assert_eq!(std::fs::metadata(dir.join("p.log.1")).unwrap().len(), 2000);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
