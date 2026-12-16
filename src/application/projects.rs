use crate::domain::config::{Config, Project};
use crate::domain::process::{
    DownOutcome, DownRequest, StartFail, StartOk, StartOutcome, StatusRow, UpTarget,
};
use std::time::Duration;

/// 进程副作用的窄端口：应用层只编排顺序、组内延迟和结果汇总，不碰 Win32。
pub trait ProcessControl {
    fn start(&self, p: &Project) -> Result<(u32, bool), String>;
    fn stop(&self, id: &str) -> bool;
    fn stop_all(&self);
    fn snapshot(&self) -> Vec<(String, u32, u64)>;
}

/// 组名或项目 id/name 解析成启动目标（组优先，与旧行为一致）
pub fn resolve(cfg: &Config, target: &str) -> Option<UpTarget> {
    if cfg.group_names().contains(&target) {
        Some(UpTarget::Group(target.to_string()))
    } else if cfg.find_project(target).is_some() {
        Some(UpTarget::Project(target.to_string()))
    } else {
        None
    }
}

/// 按配置顺序启动组内项目，组内逐项延迟；单项失败只记录，不中断后续。
pub fn up(cfg: &Config, pc: &dyn ProcessControl, target: &UpTarget) -> Result<Vec<StartOutcome>, String> {
    let (targets, delay) = match target {
        UpTarget::Group(g) => (cfg.projects_of(g), cfg.delay_of(g)),
        UpTarget::Project(k) => (cfg.find_project(k).into_iter().collect(), 0),
    };
    if targets.is_empty() {
        return Err("没有匹配的项目".into());
    }
    let mut out = Vec::with_capacity(targets.len());
    for (i, p) in targets.iter().enumerate() {
        if i > 0 && delay > 0 {
            std::thread::sleep(Duration::from_millis(delay));
        }
        out.push(match pc.start(p) {
            Ok((pid, fresh)) => StartOutcome::Started(StartOk {
                id: p.id.clone(),
                name: p.name.clone(),
                pid,
                fresh,
            }),
            Err(error) => StartOutcome::Failed(StartFail {
                id: p.id.clone(),
                name: p.name.clone(),
                error,
            }),
        });
    }
    Ok(out)
}

pub fn down(cfg: &Config, pc: &dyn ProcessControl, req: &DownRequest) -> DownOutcome {
    match req {
        DownRequest::All => {
            pc.stop_all();
            DownOutcome::All
        }
        DownRequest::Group(g) => DownOutcome::Group(
            cfg.projects_of(g)
                .into_iter()
                .filter(|p| pc.stop(&p.id))
                .map(|p| p.id.clone())
                .collect(),
        ),
        // CLI/daemon 允许按 id 或项目名指定；进程表以 id 为键，必须解析后再停
        DownRequest::Project(key) => DownOutcome::Project(
            cfg.find_project(key).is_some_and(|p| pc.stop(&p.id)),
        ),
    }
}

/// 配置里的项目 × 进程表快照
pub fn status(cfg: &Config, pc: &dyn ProcessControl) -> Vec<StatusRow> {
    let live = pc.snapshot();
    cfg.project
        .iter()
        .map(|p| {
            let hit = live.iter().find(|(id, _, _)| id == &p.id);
            StatusRow {
                id: p.id.clone(),
                name: p.name.clone(),
                group: p.group.clone(),
                port: p.port,
                running: hit.is_some(),
                pid: hit.map(|h| h.1),
                started: hit.map(|h| h.2),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{down, resolve, status, up, ProcessControl};
    use crate::domain::config::{Config, Group, Project};
    use crate::domain::process::{DownOutcome, DownRequest, StartOutcome, UpTarget};
    use std::cell::RefCell;

    /// 只记录调用顺序的假实现：把编排逻辑和真实 Win32 隔开
    #[derive(Default)]
    struct Fake {
        calls: RefCell<Vec<String>>,
        fail_on: Option<String>,
        stop_ok: bool,
    }

    impl ProcessControl for Fake {
        fn start(&self, p: &Project) -> Result<(u32, bool), String> {
            self.calls.borrow_mut().push(format!("start:{}", p.id));
            if self.fail_on.as_deref() == Some(p.id.as_str()) {
                return Err("端口 1 已被占用".into());
            }
            Ok((p.id.len() as u32, true))
        }
        fn stop(&self, id: &str) -> bool {
            self.calls.borrow_mut().push(format!("stop:{id}"));
            self.stop_ok
        }
        fn stop_all(&self) {
            self.calls.borrow_mut().push("stop_all".into());
        }
        fn snapshot(&self) -> Vec<(String, u32, u64)> {
            vec![("p2".into(), 22, 99)]
        }
    }

    fn cfg() -> Config {
        let proj = |id: &str, name: &str, port: Option<u16>| Project {
            id: id.into(),
            name: name.into(),
            dir: ".".into(),
            cmd: "echo hi".into(),
            port,
            group: Some("A".into()),
        };
        Config {
            daemon: Default::default(),
            zellij: Default::default(),
            project: vec![proj("p1", "后端", Some(1)), proj("p2", "前端", None)],
            group: vec![Group { name: "A".into(), delay_ms: 0 }],
            source: std::path::PathBuf::from("t.toml"),
        }
    }

    #[test]
    fn resolves_group_before_project_and_reports_nothing_for_unknown() {
        let c = cfg();
        assert_eq!(resolve(&c, "A"), Some(UpTarget::Group("A".into())));
        assert_eq!(resolve(&c, "前端"), Some(UpTarget::Project("前端".into())));
        assert_eq!(resolve(&c, "nope"), None);
    }

    #[test]
    fn up_keeps_config_order_and_isolates_failures() {
        let c = cfg();
        let fake = Fake { fail_on: Some("p1".into()), ..Default::default() };
        let out = up(&c, &fake, &UpTarget::Group("A".into())).unwrap();
        assert_eq!(fake.calls.borrow().as_slice(), ["start:p1", "start:p2"]);
        assert!(matches!(&out[0], StartOutcome::Failed(f) if f.id == "p1" && f.error.contains("端口 1")));
        assert!(matches!(&out[1], StartOutcome::Started(s) if s.id == "p2" && s.pid == 2));
        assert!(up(&c, &fake, &UpTarget::Project("nope".into())).unwrap_err().contains("没有匹配"));
    }

    #[test]
    fn down_by_project_name_resolves_to_process_id() {
        let c = cfg();
        let fake = Fake { stop_ok: true, ..Default::default() };
        assert_eq!(
            down(&c, &fake, &DownRequest::Project("前端".into())),
            DownOutcome::Project(true)
        );
        assert_eq!(fake.calls.borrow().as_slice(), ["stop:p2"]);
    }

    #[test]
    fn down_and_status_use_the_same_port() {
        let c = cfg();
        let fake = Fake { stop_ok: true, ..Default::default() };
        assert_eq!(down(&c, &fake, &DownRequest::All), DownOutcome::All);
        assert_eq!(
            down(&c, &fake, &DownRequest::Group("A".into())),
            DownOutcome::Group(vec!["p1".into(), "p2".into()])
        );
        assert_eq!(down(&c, &fake, &DownRequest::Project("p1".into())), DownOutcome::Project(true));
        let rows = status(&c, &fake);
        assert_eq!((rows[0].running, rows[0].pid), (false, None));
        assert_eq!((rows[1].running, rows[1].pid, rows[1].started), (true, Some(22), Some(99)));
    }
}