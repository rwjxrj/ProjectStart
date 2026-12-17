# ProjectStart 架构

面向改代码的人的详细说明。项目规则与不变量见 `AGENTS.md`；本文件记录当前**实际**的模块职责、依赖方向、数据流、状态所有权、线程模型、unsafe 位置和已知偏差。

> 事实来源是源码与实机行为。发现不一致时改本文件，不拿过期文档倒逼代码。

## 1. 总览

单 crate、无异步运行时。四个 Rust 模块目录 + 一个最小组合根：

```text
src/main.rs                     组合根：只调用 interfaces::cli::run() 并把返回码交给 process::exit
src/domain/                    配置模型与纯规则、进程领域类型（无 IO、无 crate:: 引用）
src/application/               配置与项目生命周期用例，定义两个窄端口
src/infrastructure/            TOML 文件、Win32 进程、HTTP client、日志、端口、zellij 适配器
src/interfaces/                CLI、daemon HTTP 控制面、egui GUI
```

依赖方向（箭头是「可以 import」）：

```text
main ──► interfaces ──► application ──► domain
  │           │
  │           └──► infrastructure（仅用适配器：FileStore / Supervisor / Client / logs / ports / zellij）
  └──► infrastructure（装配 daemon 用的 Supervisor）

infrastructure ──► application 定义的端口（ConfigStore、ProcessControl）+ domain 模型
```

可检查的约束：

- `domain` 不出现任何 `crate::` 引用，也不依赖 GUI、HTTP、Win32、TOML 文件或 zellij。
- `application` 只 `use crate::domain::...`；不碰 egui、`TcpStream`、`Command`、Win32。
- `interfaces` 只做协议/表现/输入校验与错误映射，不复制项目组解析、顺序或结果汇总规则。
- `infrastructure` 不 import `crate::interfaces`；不认识 CLI、daemon 或 GUI 语义。
- GUI 与 CLI 访问项目生命周期一律经 daemon HTTP，不得直接 spawn 项目命令。

## 2. 模块职责

### domain

| 文件 | 内容 |
| --- | --- |
| `domain/config.rs` | `Config` / `DaemonCfg` / `ZellijCfg` / `Project` / `Group` 模型（serde derive，`source` 为 `#[serde(skip)]` 内存字段）；`validate_shape()` / `validate_with(dir_exists)` 纯校验；`projects_of` / `group_names` / `delay_of` / `find_project` 查询；`log_dir` / `token_file` / `app_log_file` / `log_file` 路径约定（`log_stem` 将非法 id 字符替换为 `_` 并避开 Windows 保留名，防路径穿越） |
| `domain/process.rs` | `StartOk` / `StartFail` / `StartOutcome` / `UpTarget` / `DownRequest` / `DownOutcome` / `StatusRow` |

`validate_shape` 只校验字段/引用关系，不要求项目目录存在（保存与 `/reload` 用它）；`validate_with` 把「目录是否存在」作为闭包注入（仅测试用），领域层不读文件系统，规则顺序和错误文案保持不变；项目 id 另校验不能含空白/控制字符或 `<>:"/\|?*`（终端握手以空白分隔，日志名以 id 命名）。

### application

| 文件 | 内容 |
| --- | --- |
| `application/config.rs` | `ConfigStore` 端口（`read_text` / `parse` / `write`）；`load` / `save` / `reload` / `default_path` |
| `application/projects.rs` | `ProcessControl` 端口（`start` / `stop` / `stop_all` / `snapshot`）；`resolve` / `up` / `down` / `status` |

- `load`：`读取配置失败 <path>: <e>`、`解析配置失败 <path>: <e>`，随后调用 `validate_shape` 完整校验字段与引用关系（不要求项目目录存在，避免示例配置/离线盘阻断启动），最后写入 `source`。
- `save`：先 `validate_shape` 再落盘（顺序不可换）。
- `reload`：重读 + 解析后调用 `validate_shape` 校验字段与引用关系（与保存同一套规则；不要求项目目录存在），失败则不替换内存配置；错误文案不含路径：`读取配置失败: <e>` / `解析配置失败: <e>`（含字段校验失败与 daemon 端口 0/65535）。
- `resolve`：组名优先于项目 id/name，与旧 CLI 判定一致。
- `up`：按配置顺序、组内第 2 项起 `sleep(delay_ms)`、单项失败不中断。
- `down`：`All` → `stop_all`；`Group` → 收集真正停掉的 id；`Project` → 单个 bool。
- `status`：配置里的项目 × 进程表快照。

### infrastructure

| 文件 | 内容 |
| --- | --- |
| `config_store.rs` | `FileStore` 实现 `ConfigStore`：TOML 编解码、`toml.tmp` → `.bak` → rename 原子写回、全部文件错误文案 |
| `process.rs` | `Job(HANDLE)`（`KILL_ON_JOB_CLOSE`，Drop 关闭句柄）、`Hub`（256 KB 回放环 + 订阅者广播）、`Session`（`write` / `resize` / `subscribe`）、`Supervisor`（`procs`）、`start` / `stop` / `snapshot` / `stop_all` / `session`、日志 pump、wait 线程；`impl ProcessControl for Supervisor` |
| `pty.rs` | 自写 ConPTY：`spawn(spec, before_resume)` 挂起创建→回调→恢复，返回 `(ConPty, 输出读端, 输入写端)`；`shell_cmdline`（`cmd.exe /s /k`）、`ConPty::{pid, resize, wait, close}` |
| `http_client.rs` | `Client::new` / `call`(30s) / `call_timeout` / `health` / `ensure`（`DETACHED_PROCESS` 拉起 daemon，5s 内等 `/health`） |
| `logs.rs` | `follow(path, follow)`：`GetStdHandle` + `WriteFile` 原样字节写控制台，300ms 轮询；`app_log` / `app_error` / `install_panic_hook` 写 `%LOCALAPPDATA%\zj\app.log`（UTC+8 时间戳，2 MB 轮转为 `app.log.1`） |
| `ports.rs` | `occupied(port)`（`GetExtendedTcpTable` 查 IPv4 LISTEN 表，API 失败回退 connect 300ms）、`kill(port)`（netstat `-ano` 含 IPv4/IPv6 + taskkill `/T /F`） |
| `zellij.rs` | 布局 KDL 生成、`layout_path`、会话列举/存在/改名/结束、`wt.exe` 打开会话、`enter` |

### interfaces

| 文件 | 内容 |
| --- | --- |
| `cli.rs` | clap 定义与全部子命令；`pub fn run() -> i32` 负责退出码；`load_or_exit` 把配置错误 `eprintln` + `exit(2)` |
| `daemon.rs` | `run(cfg, sup)`：bind 即单例、令牌生成落盘、每连接一线程；认证、`MAX_HEAD` / `MAX_BODY` / `MAX_DRAIN`、5s 读写超时、路由与 JSON 映射 |
| `gui/mod.rs` | eframe 状态与视图：顶栏、侧栏、项目卡片、日志面板、`poll` / `act` / `commit` / `apply_form` |
| `gui/settings.rs` | `Jz::settings_ui`：设置弹窗（主题/外观/快捷键/行为页签、`UiSettings` 保存） |
| `gui/actions.rs` | `impl Jz::{apply_form,run_cfm}`：表单校验与提交、改名后的 zellij 收尾、删除/强制启动等确认动作 |
| `gui/panels.rs` | `Jz::{top_bar,side_bar,log_panel,main_area,group_body}`：顶栏、项目侧栏、日志面板、右侧主区与分组滚动区 |
| `gui/cards.rs` | `Jz::card` 项目卡片及 `ProjectCard` / `CardIntent` / `project_card`：卡片渲染与悬停按钮（启动/停止/编辑/删除/拖拽） |
| `gui/arrange.rs` | `Jz::{confirm_del_group,set_group,reorder_project,reorder_group,drop_target,sessions_menu,groups,rows_of}`：项目/组排序、拖拽落点、删除确认、zellij 后台会话菜单 |
| `gui/dialogs.rs` | `Jz::{form_ui,confirm_ui,prompt_ui}`：新建/编辑项目与组、确认框、输入提示弹窗 |
| `gui/widgets.rs` | 无状态控件与绘制：`slide_offset`、`hairline`、`apply_style`、`mix`、`surface`、窗口/顶栏按钮、`resize_edges`、`pill`/`chip`、`right_tab_segmented` |
| `gui/theme.rs` | 6 套主题（5 套玻璃拟态 + 复古像素）、`ThemeTokens`、卡片密度 `Density`、UI 偏好 `UiSettings`（`ps_ui_settings_v1` 持久化） |
| `gui/icons.rs` | `egui::Painter` 矢量自绘图标（拖拽把手、重命名、关闭、齿轮、主题太阳图标） |
| `stream.rs` | 终端长连接：`serve(port, token, sup)`、`port_of`（daemon 端口 + 1）、握手 `token 项目id 列 行`、帧 `frame` / `resize_frame`（`KIND_INPUT` / `KIND_RESIZE`，单帧 ≤ 64 KiB） |
| `gui/terminal.rs` | `Term` / `Conn`、`connect`（读令牌、握手、读线程）、`Jz::terminal`（运行中自动连/每秒重连、停止后保留最后一屏）、`term_key` / `term_theme`（联动 `ThemeTokens`） |
| `gui/text.rs` | `Tail`（增量读取日志末尾、行切分）、私有 `strip_ansi` |
| `gui/drop.rs` | `from_paths`：把拖入窗口的文件转成 `Project` 启动项（exe/lnk/url/bat/cmd/ps1 命令映射、目录/不存在/不支持/重复跳过、重名加序号、ID 批量唯一） |
| `gui/platform.rs` | `detach_console`（FreeConsole）、`app_icon`（内嵌 png）、`install_fonts`、`apply_glass_backdrop`（DWM 圆角/Mica/暗色边框）、`decode_line`（GBK 936） |

## 3. 状态所有权

| 状态 | 所有者 | 说明 |
| --- | --- | --- |
| 配置文件文本 | `FileStore`（每次读写即文件） | 唯一事实源；路径默认 `exe 同目录/projectstart.toml` |
| daemon 运行期配置 | `daemon::run` 里的 `Arc<RwLock<Config>>` | 启动时读一次，之后只由 `POST /reload` 替换；运行中的进程不受影响 |
| 受管进程表 | `Supervisor.procs` | daemon 生命周期内唯一所有者；每项含 Job 与 `Arc<Session>`；不进 GUI/CLI |
| 终端回放与订阅者 | `Session.hub` | pump 写入、长连接订阅；回放与订阅同锁取，不丢不重；shell 退出时 close，订阅者随之断开 |
| 远程终端画面 | GUI `Jz.terms` | 每项目一个，只是 daemon 输出的渲染副本；重连时丢弃重建 |
| 控制面令牌 | `%LOCALAPPDATA%\zj\daemon-<port>.token` | daemon 启动时生成并写入；客户端每次请求读文件 |
| 诊断日志 | `%LOCALAPPDATA%\zj\app.log` | GUI / daemon / cli 的错误与 panic（`install_panic_hook`），2 MB 轮转为 `app.log.1`；与受管项目日志分开 |
| GUI 本地配置副本 | `Jz.cfg` | 保存成功后才更新；`/reload` 失败不回滚已落盘的文件 |
| zellij 布局 | `%APPDATA%\Zellij\config\layouts\zj-<组>.kdl` | 由 CLI 在组启动成功后写 |

## 4. 关键数据流

1. **CLI 启动组**：`cli::cmd_up` → `Client::ensure` → `POST /up` → daemon `dispatch` → `projects::resolve` → `projects::up` → `Supervisor::start`（逐项）→ JSON `{"projects":[...]}` → CLI 打印 `▶/·`/`✗` → 组且未 `--no-zellij` 时 `zellij::write_layout` + `enter`。
2. **GUI 保存配置**：表单 → `Jz::commit` → `application::config::save(&FileStore, ..)`（校验 → tmp → `.bak` → rename）→ 更新本地 `cfg` → `POST /reload`（5s）→ daemon 读同一份文件替换 `RwLock` → `poll` 刷新状态。
3. **状态/停止**：GUI/CLI → `POST /status` / `POST /down` → `projects::status` / `projects::down` → `ProcessControl`（`Supervisor`）→ 进程表快照或 `TerminateJobObject`。
4. **日志**：`Supervisor::start` 的 pump 线程把子进程伪控制台输出（stdout/stderr 合流，含 VT 序列）原始字节追加到 `%LOCALAPPDATA%\zj\logs\<id>.log`；启动时若已超 `LOG_ROTATE_BYTES`（2 MB）先轮转成 `<id>.log.1`（只留一代，运行中不轮转）；同一份字节进 `Session.hub` 供终端回放/广播；GUI 日志页签 `Tail` 增量读末尾；`logs -f` 用 `WriteFile` 直写控制台。
5. **终端**：`/up` 时 daemon 在 ConPTY 里起 `cmd.exe /s /k "<cmd>"`（cwd = 项目目录），挂起创建 → 进 Job → 恢复。GUI 选中运行中的项目 → `terminal::connect` 连 daemon 端口 + 1 → 发 `token 项目id 列 行` → `stream::handle` 校验令牌、取 `Supervisor::session`、`subscribe`（回放 + Receiver）、按握手尺寸 resize → 发送线程先写回放再转发实时块；收帧循环把 `KIND_INPUT` 写进伪控制台、`KIND_RESIZE` 调尺寸。GUI 侧 `TerminalBackend::new_remote` 不开本地 PTY，`feed` 跨批次保留解析状态；键盘、终端应答（`PtyWrite`）、窗口大小经 `RemoteOut` 发回。shell 退出或 `/down` → pump EOF → `Hub::close` → 连接关闭，GUI 显示已停止并保留最后一屏；再「启动」时自动连新会话。
6. **关闭**：`POST /shutdown` → `stop_all`→ 200ms 后 `process::exit(0)`；Job 句柄 Drop 触发 `KILL_ON_JOB_CLOSE`。
7. **拖入生成启动项**：从资源管理器拖文件进 GUI 窗口 → `update` 读 `raw.dropped_files` → `Jz::import_dropped` → `gui/drop.rs` `from_paths`（按扩展名生成 cmd，跳过目录/不存在/不支持/配置里已有的同一项；名称冲突加 ` (2)`，ID 为 `proj_<毫秒>_<序号>`）→ 以当前选中组（未分组/未选则无组）追加进配置 → 复用 `Jz::commit` 校验、落盘、`POST /reload`。拖入悬停时 `drop_overlay` 用 `raw.hovered_files` 画全屏提示。

## 5. 线程与同步

- daemon：`TcpListener::incoming()` 每连接一个线程；`bind` 失败即静默 `Ok(())` 返回（单例语义）。
- 终端长连接服务：1 条监听线程（与 HTTP 分开端口）+ 每连接 2 条（收帧 / 发输出）。GUI 每个终端连接 1 条读线程，经 `mpsc` 交给 UI 线程 `feed`。
- 每个受管项目：ConPTY 输出 pump + wait 线程，共 2 条。pump 8 KiB 块写日志（`write_all` + `flush`）后 `Hub::publish`；wait 线程在进程退出后 `ConPty::close()`，pump 随之 EOF 退出（`/down` 杀 Job 后同样走这条路）。
- `infrastructure/pty.rs`：自写 ConPTY 封装。`spawn` 以 `CREATE_SUSPENDED` 创建，回调里挂 Job 后再 `ResumeThread`，消除「先启动后入 Job」的窗口期；创建前 `SetConsoleCtrlHandler(None, false)`，防止子进程继承「忽略 Ctrl+C」。
- 共享状态用 `std::sync::Mutex` / `RwLock`，毒化按 `lock().unwrap()` 处理，与迁移前一致。
- `Supervisor.start`：已在运行的项目提前返回；`occupied` 端口探测在 `procs` 锁外做，随后重新拿锁二次查重并完成登记，避免阻塞 `/status`、`/down` 和其它项目启动，也避免并发 `/up` 重复启动。
- wait 线程通过 `Arc::new_cyclic` + `Weak<Supervisor>` 跨线程回到 `Supervisor`。
- GUI：保存组名后 zellij 的收尾（改名会话、写布局、列会话）在一次性后台线程里跑，结果经 `mpsc` 回执由 `update()` 取走写回 `sessions`——这些调用各 spawn 一次 `zellij.exe`（150–230 ms），放 UI 线程会整窗冻结。

## 6. unsafe 位置

| 位置 | 用途 |
| --- | --- |
| `infrastructure/process.rs` | `CreateJobObjectW` / `SetInformationJobObject` / `OpenProcess` / `AssignProcessToJobObject` / `TerminateJobObject` / `CloseHandle`；`unsafe impl Send for Job` |
| `infrastructure/pty.rs` | `CreatePipe` / `CreatePseudoConsole` / `ResizePseudoConsole` / `ClosePseudoConsole`、属性表、`CreateProcessW`（挂起）/ `ResumeThread` / `TerminateProcess` / `WaitForSingleObject`、`SetConsoleCtrlHandler`；`File::from_raw_handle` 接管管道句柄；`unsafe impl Send/Sync for ConPty`（内核句柄跨线程安全，`hpc` 关闭由 Mutex 保证只做一次） |
| `infrastructure/logs.rs` | `GetStdHandle` + `WriteFile` 直写控制台字节 |
| `infrastructure/ports.rs` | `GetExtendedTcpTable` 读 IPv4 LISTEN 表，缓冲区按 8 字节对齐、长度取 API 返回的 `dwNumEntries` |
| `interfaces/daemon.rs` | `BCryptGenRandom(None, &mut [u8; 32], BCRYPT_USE_SYSTEM_PREFERRED_RNG)` 生成控制面令牌，缓冲区独占、无需句柄管理 |
| `vendor/egui_term` | 第三方终端组件内部 |

新增 unsafe 必须写明「为什么安全」，并同步本表。

## 7. 兼容性约定（改名即事故）

- `zj-` 布局文件前缀、`%LOCALAPPDATA%\zj\logs`、`daemon-<port>.token`。
- 日志标记 `=== [zj] start ... ===` / `=== [zj] <名字> 已退出, code=<n> ===`。
- egui 内部 Id：`zj-icon`、`zj-form`、`zj-confirm`、`zj-prompt`、`zj-form-group`、`zj-sessions-menu`、`resize-grips`、`hairline`。
- zellij pane 用 `command="cmd.exe"` + `args "/k" "<exe> --config <cfg> logs <id> -f"`（zellij 对绝对路径 exe 作 `command=` 会静默不启动）。
- HTTP 接口与超限码：`/health` `/status` `/up` `/down` `/reload` `/shutdown`；终端长连接端口 = daemon 端口 + 1、握手与帧格式见 `interfaces/stream.rs`；业务错误 HTTP 200 + `{"error":...}`；401 / 431 / 413 / 503。
- 退出码：`0` 成功、`1` 有项目失败或 GUI 启动失败、`2` 配置读取/解析失败。

## 8. 已知偏差（存在但未修）

| 位置 | 现状 | 影响 |
| --- | --- | --- |
| `application/projects.rs` `up` | 组内延迟仍是请求线程里的同步 `sleep` | 项目多或延迟大时超出客户端超时（CLI 30s / GUI `/up` 120s），且期间占用只读配置锁挡住 `/reload` |
| `infrastructure/zellij.rs` `write_layout` | 路径含空白时给 exe/config 加引号 | cmd/zellij 嵌套引号行为尚未实机验证 |
| `infrastructure/ports.rs` `occupied` | 用 `GetExtendedTcpTable` 查 IPv4 TCP LISTEN 表（API 失败退回 connect） | 只认 IPv4 TCP 监听；UDP 服务与仅绑 IPv6 的 TCP 服务会被当成空闲；回退路径仍受防火墙拦 SYN 影响 |

已核实修复的项不要继续留在这里；新增偏差要写清「现状 + 影响」。

## 9. 测试与验证

```powershell
cargo test --release     # 用例数量以输出为准
cargo build --release
```

单元测试内联在各自源文件末尾，跟随职责：

- `domain/config.rs`：校验规则与错误文案
- `infrastructure/config_store.rs`：原子写回、`.bak` 备份、备份失败不覆盖
- `application/projects.rs`：组优先解析、启动顺序与失败隔离、down/status（用假 `ProcessControl`）
- `interfaces/daemon.rs`：Bearer 令牌精确匹配
- `interfaces/gui/{mod,text,platform,drop,settings,dialogs,widgets,arrange,cards,panels,actions}.rs`：动画曲线、ANSI 剥离、GBK/UTF-8 混合解码、日志增量读取、图标解码、拖入文件→启动项（命令映射、去重、重名与 ID）、设置弹窗、表单/确认/提示弹窗、无状态控件与绘制、排序与会话菜单、项目卡片、面板布局

GUI 布局、拖放交互、PTY、DWM、Job Object 和 zellij 需要 Windows 实机验证，见 `AGENTS.md` 第 7 节。