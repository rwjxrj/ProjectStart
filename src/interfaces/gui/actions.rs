use super::*;

impl Jz {
    pub(super) fn apply_form(&mut self, f: Form) {
        self.form = Some(f.clone());
        let mut next = self.cfg.clone();
        let mut renamed: Option<(String, String)> = None;

        let res: Result<(), String> = (|| {
            if f.name.trim().is_empty() {
                return Err(if matches!(f.kind, Kind::NewGroup | Kind::EditGroup(_)) {
                    "组名不能为空".into()
                } else {
                    "项目名不能为空".into()
                });
            }
            match &f.kind {
                Kind::NewGroup | Kind::EditGroup(_) => {
                    let delay: u64 = match f.delay.trim() {
                        "" => 0,
                        s => s.parse().map_err(|_| format!("延迟不是数字: {s}"))?,
                    };
                    let name = f.name.trim().to_string();
                    if let Kind::EditGroup(old) = &f.kind {
                        let Some(g) = next.group.iter_mut().find(|g| &g.name == old) else {
                            return Err("组不存在（可能已被删除）".into());
                        };
                        if name != *old {
                            g.name = name.clone();
                            for p in next.project.iter_mut() {
                                if p.group.as_deref() == Some(old.as_str()) {
                                    p.group = Some(name.clone());
                                }
                            }
                            renamed = Some((old.clone(), name));
                        }
                        g.delay_ms = delay;
                    } else {
                        next.group.push(Group { name, delay_ms: delay });
                    }
                }
                _ => {
                    let dir = f.dir.trim().to_string();
                    if dir.is_empty() {
                        return Err("目录不能为空".into());
                    }
                    if !std::path::Path::new(&dir).is_dir() {
                        return Err(format!("目录不存在: {dir}"));
                    }
                    let port = match f.port.trim() {
                        "" => None,
                        s => Some(s.parse::<u16>().map_err(|_| format!("端口不是数字: {s}"))?),
                    };
                    let group = if f.group.is_empty() { None } else { Some(f.group.clone()) };
                    if let Kind::EditProject(id) = &f.kind {
                        let Some(p) = next.project.iter_mut().find(|p| &p.id == id) else {
                            return Err("项目不存在（可能已被删除）".into());
                        };
                        p.name = f.name.trim().into();
                        p.dir = dir;
                        p.cmd = f.cmd.trim().into();
                        p.port = port;
                        p.group = group;
                    } else {
                        let id = format!(
                            "proj_{}",
                            std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_millis())
                                .unwrap_or(0)
                        );
                        next.project.push(Project {
                            id,
                            name: f.name.trim().into(),
                            dir,
                            cmd: f.cmd.trim().into(),
                            port,
                            group,
                        });
                    }
                }
            }
            Ok(())
        })();

        if let Err(e) = res {
            crate::infrastructure::logs::app_error("gui", &e);
            self.form_err = e;
            return;
        }
        if let Err(e) = self.commit(next) {
            crate::infrastructure::logs::app_error("gui", &e);
            self.form_err = e;
            return;
        }
        self.form = None;
        self.form_err.clear();

        // 组改名：zellij 会话和布局文件都跟着走，不然下次 attach 找不到。
        // 改名/写布局/列会话各 spawn 一次 zellij（150–230ms 起），放 UI 线程会让整窗冻结，丢给后台线程
        if let Some((old, new)) = renamed {
            // 界面侧先切过去：选中的组名、清掉当前项目
            if self.group.as_deref() == Some(old.as_str()) {
                self.group = Some(new.clone());
            }
            self.project = None;
            let bin = self.cfg.zellij.binary.clone();
            let cfg = self.cfg.clone();
            let projects: Vec<Project> = cfg.projects_of(&new).into_iter().cloned().collect();
            let had_session = self.sessions.iter().any(|s| s == &old);
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut msgs = Vec::new();
                if had_session && let Err(e) = zellij::rename_session(&bin, &old, &new) {
                    msgs.push(format!("zellij 会话改名失败：{e}"));
                }
                let refs: Vec<&Project> = projects.iter().collect();
                match zellij::write_layout(&cfg, &new, &refs) {
                    Ok(path) => {
                        // 组名只有非法字符不同时新旧布局是同一个文件，别把刚写的删了
                        if let Some(old_path) = zellij::layout_path(&old) && old_path != path {
                            let _ = std::fs::remove_file(old_path);
                        }
                    }
                    Err(e) => msgs.push(format!("写 zellij 布局失败：{e}")),
                }
                let _ = tx.send((zellij::list_sessions(&bin), msgs));
            });
            self.bg_save = Some(rx);
        }
        self.say("已保存配置".into(), true);
    }

    pub(super) fn run_cfm(&mut self, act: Cfm) {
        let bin = self.cfg.zellij.binary.clone();
        let mut next = self.cfg.clone();
        match act {
            Cfm::StopAll => {
                self.act("/down", json!({ "all": true }), "已停止");
                return;
            }
            Cfm::ForceStart { id, port } => {
                // kill 内部会跑 netstat/taskkill，会阻塞 UI 一小会儿；只发生在用户明确确认之后，可接受
                match crate::infrastructure::ports::kill(port) {
                    Ok(pids) => {
                        // 给系统一点时间释放监听，再启动；最多等 2 秒
                        for _ in 0..20 {
                            if !crate::infrastructure::ports::occupied(port) {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(100));
                        }
                        self.say(format!("已结束 {pids:?}，正在启动"), true);
                        self.act("/up", json!({ "project": id }), "已启动");
                    }
                    Err(e) => self.say(format!("释放端口 {port} 失败: {e}"), false),
                }
                return;
            }
            Cfm::KillSession(name) => {
                match zellij::kill_session(&bin, &name) {
                    Ok(_) => {
                        self.say(format!("已结束会话 {name}"), true);
                        self.refresh_sessions();
                    }
                    Err(e) => self.say(format!("结束会话失败: {e}"), false),
                }
                return;
            }
            Cfm::DelProject(id) => {
                if self.rows.iter().any(|r| r.id == id && r.running) {
                    self.say("运行中的项目先停止再删".into(), false);
                    return;
                }
                next.project.retain(|p| p.id != id);
                if self.project.as_deref() == Some(id.as_str()) {
                    self.project = None;
                    self.log.clear();
                }
            }
            Cfm::DelGroup { name, kill } => {
                next.project.retain(|p| p.group.as_deref() != Some(name.as_str()));
                next.group.retain(|g| g.name != name);
                if self.group.as_deref() == Some(name.as_str()) {
                    self.group = next.group.first().map(|g| g.name.clone());
                    self.project = None;
                    self.log.clear();
                }
                if let Err(e) = self.commit(next) {
                    self.say(e, false);
                    return;
                }
                if kill {
                    let _ = zellij::kill_session(&bin, &name);
                    self.refresh_sessions();
                }
                if let Some(p) = zellij::layout_path(&name) {
                    let _ = std::fs::remove_file(p);
                }
                self.say(format!("已删除组「{name}」"), true);
                return;
            }
        }
        if let Err(e) = self.commit(next) {
            self.say(e, false);
            return;
        }
        self.say("已删除".into(), true);
    }
}
