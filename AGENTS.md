# ProjectStart（Rust 版）

Windows 上的本地项目启动器：常驻 daemon 用 Job Object 托管项目进程树，日志落文件，GUI（egui）看状态/翻日志/开真终端，另用 zellij 把一组项目铺成会话。

本文件是 agent 的项目规则入口：速览、目录索引、依赖方向、不变量、编码与验证入口。**详细模块职责、数据流、线程模型和已知偏差在 `docs/architecture.md`。** 与代码不一致时以代码为准，并立即修正本文件。

## 1. 事实基线

| 项 | 值 | 出处 |
| --- | --- | --- |
| 包名/版本 | `projectstart` 0.2.0，`edition = "2024"` | `Cargo.toml` |
| GUI | `eframe = 0.31.1`（`egui` 同版本），`rfd = 0.18.0` | `Cargo.toml` |
| 终端 | `egui_term = { path = "vendor/egui_term" }`（0.1.0，依赖 `alacritty_terminal 0.25.0`、`egui 0.31.0`） | `vendor/egui_term/Cargo.toml` |
| CLI | `clap 4.6.8`（derive） | `Cargo.toml` |
| 配置/序列化 | `toml 1.2.1`、`serde 1.0.229`、`serde_json 1.0.154` | `Cargo.toml` |
| 图标 | `image 0.25.10`（仅 png，解码窗口图标）；`winresource 0.1.34`（build，嵌入 exe 图标） | `Cargo.toml`、`build.rs` |
| Win32 | `windows 0.62.2`，features：`Win32_Foundation`、`Win32_System_JobObjects`、`Win32_System_Threading`、`Win32_Security`、`Win32_Storage_FileSystem`、`Win32_System_Console`、`Win32_System_IO`、`Win32_System_Pipes`、`Win32_Globalization`、`Win32_Graphics_Dwm`、`Win32_UI_WindowsAndMessaging`、`Win32_NetworkManagement_IpHelper`、`Win32_Security_Cryptography` | `Cargo.toml` |
| 外部依赖 | `zellij` 可执行文件（只用于「进会话」路径，路径写在配置 `zellij.binary`） | `infrastructure/zellij.rs`、`domain/config.rs` |
| 工具链 | **仓库未锁定**（无 `rust-toolchain.toml`、无 `.cargo/config.toml`）；本机实测 1.95.0 + MSVC | 仓库根、构建记录 |

平台：Windows（Job Object、ConPTY、DWM、`MultiByteToWideChar` 都是 Windows-only）。非 Web、无远程访问、无多用户概念。

## 2. 目录索引

```
src/main.rs                     组合根：process::exit(interfaces::cli::run())，不做其它事
src/domain/config.rs            配置模型、纯校验、查询、日志/令牌/诊断日志/布局路径约定
src/domain/process.rs           启动/停止/状态领域类型（StartOutcome、UpTarget、DownRequest…）
src/application/config.rs       ConfigStore 端口 + load/save/reload/default_path（结构校验走 domain::config::Config::validate_shape）
src/application/projects.rs     ProcessControl 端口 + resolve/up/down/status 编排
src/infrastructure/config_store.rs  FileStore：TOML、临时文件、.bak、rename
src/infrastructure/process.rs   Job Object、Supervisor、项目终端会话（Session：输入/调大小/回放+广播）、日志 pump、wait
src/infrastructure/pty.rs       自写 ConPTY：挂起创建 → before_resume（进 Job）→ 恢复；resize/wait/close
src/infrastructure/http_client.rs   Client、自动拉起 daemon
src/infrastructure/logs.rs      logs -f：原始字节直写控制台句柄；app.log 诊断日志与 panic hook（app_log/app_error/install_panic_hook）
src/infrastructure/ports.rs     监听表探测端口占用（GetExtendedTcpTable，API 失败回退 connect）与 kill-port
src/infrastructure/zellij.rs    KDL 布局、会话列举/改名/结束、wt.exe attach
src/interfaces/cli.rs           clap 定义、子命令输出、退出码
src/interfaces/daemon.rs        127.0.0.1 HTTP JSON 控制面（认证、限额、路由、JSON 映射）
src/interfaces/gui/mod.rs       egui 状态与视图：面板、拖拽、外观
src/interfaces/gui/dialogs.rs   表单/确认/输入提示弹窗（Jz::form_ui/confirm_ui/prompt_ui）
src/interfaces/gui/settings.rs  设置弹窗（Jz::settings_ui）：主题/外观/快捷键/行为页签
src/interfaces/gui/widgets.rs   无状态控件与绘制：动画曲线、样式、按钮、分隔线、分段控件
src/interfaces/gui/arrange.rs   项目/组排序、拖拽落点、删除确认、会话菜单（impl Jz）
src/interfaces/gui/cards.rs     项目卡片渲染与悬停按钮（impl Jz::card / ProjectCard / CardIntent）
src/interfaces/gui/panels.rs    顶栏、侧栏、日志面板、主区（impl Jz::{top_bar,side_bar,log_panel,main_area,group_body}）
src/interfaces/gui/actions.rs   表单提交与确认动作（impl Jz::{apply_form,run_cfm}）
src/interfaces/gui/theme.rs     声明式主题表（6 套主题：5 玻璃 + 复古像素纸）、ThemeTokens、Density、Shortcut、UiSettings（exe 同目录 `settings.json` 持久化）
src/interfaces/gui/icons.rs     egui::Painter 矢量自绘图标（拖拽把手、重命名/关闭/齿轮/太阳）
src/interfaces/stream.rs        终端长连接服务（daemon 端口 + 1）：握手、回放、输入/调整大小帧
src/interfaces/gui/terminal.rs  接 daemon 伪控制台的远程终端（egui_term 远程模式）、断线重连
src/interfaces/gui/text.rs      日志增量读取、ANSI 剥离
src/interfaces/gui/drop.rs      拖入文件生成启动项：扩展名→命令、重复跳过、名称/ID 去重
src/interfaces/gui/platform.rs  FreeConsole、DWM 圆角与 Acrylic/实底材质（apply_glass_backdrop）、字体、GBK 解码、窗口图标
build.rs                       把 assets/app.ico 嵌进 exe 资源
assets/                        图标源文件：app.svg（细节版）、app-small.svg（16/24/32 简化版）、app.png（256）、app.ico（分级）
tools/make_icon.py             图标生成：n=4 超椭圆（squircle）底板 + Chrome headless 分级光栅化
vendor/egui_term               打补丁的终端组件（路径依赖，必须随仓库提交）
projectstart.toml              本地配置源文件（被 `.gitignore` 忽略）；运行时读 exe 同目录那份，改完要复制过去
projectstart.example.toml      入库的示例配置模板
script/                        构建/维护脚本（`update.ps1`：停 daemon→build→部署→启动；`bench.ps1`：只读性能基线）
tests/                         只有 README（约定）；crate 仅 `src/main.rs` 无 lib 目标，写不了 `tests/*.rs` 集成测试，单测全部内联源文件
AGENTS.md                      本文件：规则入口
docs/architecture.md           详细模块职责、数据流、状态所有权、线程模型、unsafe、已知偏差
prd.md                         本次三层架构迁移的计划与验收（历史决策，不是现状）
docs/audit-and-redesign.md     系统审计结果、已修复/未修复风险与无约束重设计草案
```

运行期数据（不在仓库）：

| 内容 | 位置 | 出处 |
| --- | --- | --- |
| 进程日志 | `%LOCALAPPDATA%\zj\logs\<id>.log`（非法字符替换为 `_`，防路径穿越） | `domain/config.rs` `Config::log_file` / `log_stem` |
| 配置备份 | 配置文件同目录 `projectstart.toml.bak` | `infrastructure/config_store.rs` `FileStore::write` |
| zellij 布局 | `%APPDATA%\Zellij\config\layouts\zj-<组名>.kdl` | `infrastructure/zellij.rs` `layout_path()` |
| 控制面令牌 | `%LOCALAPPDATA%\zj\daemon-<port>.token` | `domain/config.rs` `token_file()`、`interfaces/daemon.rs` |
| 诊断日志 | `%LOCALAPPDATA%\zj\app.log`（GUI/daemon/cli 的 panic 与错误；写入前超 2 MB 轮转为 `app.log.1`，只留一代） | `domain/config.rs` `app_log_file`、`infrastructure/logs.rs` `app_log` / `install_panic_hook` |

根目录若出现旧 Go 版的实现与产物（`cmd/ internal/ web/ *.exe go.mod go.sum build*.cmd projects.json groups.json zj.ps1 codegraph.json`），已被 `.gitignore` 排除，**不属于当前实现**；`.snapshots/`、`projectstart.toml`、`prd.md`、`.comet/` 同样不入库（`projectstart.example.toml` 才是模板）。

## 3. 依赖规则（三层）

```text
main ──► interfaces ──► application ──► domain
  │           └──► infrastructure（FileStore / Supervisor / Client / logs / ports / zellij）
  └──► infrastructure（装配 daemon 的 Supervisor）

infrastructure ──► application 定义的端口（ConfigStore、ProcessControl）+ domain 模型
```

- `domain` 是叶子：无任何 `crate::` 引用，只管模型与纯规则，不读文件、不 spawn、不 exit。
- `application` 只依赖 `domain` 和它自己定义的端口；不碰 egui、`TcpStream`、`Command`、Win32。
- `interfaces` 只做输入校验、调用用例、错误映射和表现；组解析/启动顺序/结果汇总只许有一份（在 application）。
- `infrastructure` 不 import `crate::interfaces`，不认识 CLI/daemon/GUI 语义。
- GUI 与 CLI 只能通过 daemon HTTP 操作项目进程；终端只能经 `interfaces/stream.rs` 长连接接 daemon 的伪控制台，**GUI 不开本地 PTY、不 spawn 项目**。
- 内部端口只允许 `ConfigStore` / `ProcessControl` 这种「有真实实现、有真实调用方、有测试价值」的窄接口。为了「可测试」加 trait、包装层、DTO 拷贝或通用容器一律不做。
- 新增模块必须同时更新本节、第 2 节和 `docs/architecture.md`。

## 4. 关键链路（摘要，详情见 `docs/architecture.md` §4）

1. **启动** — `interfaces/daemon.rs` `/up` → `application/projects.rs` `up` → `ProcessControl::start` → `infrastructure/process.rs` `Supervisor::start`：查重 → 端口检查 → 日志头 → `infrastructure/pty.rs` `spawn`（ConPTY，`cmd.exe /s /k "<cmd>"`，`PYTHONIOENCODING=utf-8`，挂起创建，`before_resume` 里 Job attach 后才恢复）→ 1 pump + 1 wait 线程；pump 写日志 + `Hub`（256 KB 回放 + 广播）；wait 线程等 shell 退出后必须 `ConPty::close()`，否则 pump 读不到 EOF；按 pid 核对后才从 `procs` 摘除。输入写端在 `Session` 里，不能提前关。
2. **停止** — `Supervisor::stop`（摘表 + `TerminateJobObject`）；`stop_all` 逐个 stop。shell 退出 → pump EOF → `Hub::close` → 长连接断开。
3. **日志** — 写侧原始字节进文件；读侧 `infrastructure/logs.rs` 用 `WriteFile` 直写控制台，GUI 日志页签用 `interfaces/gui/text.rs` 的 `Tail`。
4. **终端** — `interfaces/gui/terminal.rs`：项目运行中 → TCP 连 daemon 端口 + 1 → 握手 `token 项目id 列 行` → `interfaces/stream.rs` 取 `Supervisor::session` 订阅（先回放后实时）→ 字节经 `TerminalBackend::feed` 喂给 egui_term 远程模式；键盘/终端应答/窗口大小经 `RemoteOut` 打成帧发回（0 输入、1 调整大小）。断线每秒重连，重连时整块重建避免回放重复。ConPTY 输出已是 UTF-8，不再做 GBK 转换。
5. **配置写回** — `interfaces/gui/mod.rs` `commit` → `application/config.rs` `save`（先校验再落盘）→ `POST /reload` → daemon 用 `reload` 重读替换 `RwLock`。
6. **zellij** — `infrastructure/zellij.rs` `write_layout`：每项目一 tab，左日志面板（`cmd.exe /k "<exe> --config <cfg> logs <id> -f"`），右 shell。
7. **拖入生成启动项** — GUI `Jz::update` 读 `raw.dropped_files` → `Jz::import_dropped` → `interfaces/gui/drop.rs` `from_paths`（按扩展名生成命令，跳过目录/不支持/已有项，重名加序号）→ `commit` 写配置并 `/reload`；拖入悬停时用 `raw.hovered_files` 画提示层。

## 5. 不变量（破坏即事故）

1. **配置唯一源**是配置文件，默认 `exe 同目录/projectstart.toml`（`application::config::default_path()`）；daemon 启动读进 `RwLock<Config>`，之后只由 `POST /reload` 更新。GUI 与 daemon 必须指向同一份文件。
2. **daemon 单例靠 `TcpListener::bind` 保证**（`interfaces/daemon.rs` `run`）：bind 失败即静默 `Ok(())` 退出，不要改成「报错退出」或加重试。
3. **`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` 是语义承诺**：daemon 一退，受管进程树与 GUI 终端里的命令一起死。移除它等于改变产品行为。
4. **日志写原始字节**：GBK/UTF-8 混合、ANSI 转义都原样落盘。解码只发生在显示侧（日志页签：`decode_line` 逐行试探 GBK、`strip_ansi` 剥 CSI/OSC；终端页签直接喂 ConPTY 字节）。单个项目日志在启动时超过 `LOG_ROTATE_BYTES`（2 MB）就先轮转成 `<id>.log.1`（只留一代），运行中不轮转。
5. **zellij 布局里的 pane 用 `cmd.exe` + `args "/k" "<exe> --config <cfg> logs <id> -f"`**：zellij 对绝对路径 exe 作为 `command=` 会静默不启动。路径含空白时给 exe/config 加引号，但 cmd/zellij 嵌套引号行为尚未实机验证；无空格路径保持原样。
6. **兼容命名不要顺手改**：`zj-` 布局前缀、`%LOCALAPPDATA%\zj\logs`、egui Id（`zj-form`/`zj-confirm`/`zj-prompt`/`zj-icon`/`zj-sessions-menu`/`resize-grips`）、日志标记 `=== [zj] start ... ===`。改名不影响用户可见面，只会丢历史日志与布局。
7. **表单每帧必须写回**：`form_ui()` / `prompt_ui()` 都是先 `clone` 再改，未点保存时要 `self.form = Some(f)` 存回，否则输入框打字会「闪一下就没」。
8. **unsafe 只允许出现在已知位置**：`infrastructure/process.rs`（Job/OpenProcess/裸指针）、`infrastructure/pty.rs`（ConPTY/管道/CreateProcessW/句柄转 File）、`infrastructure/logs.rs`（`GetStdHandle`/`WriteFile`）、`infrastructure/ports.rs`（`GetExtendedTcpTable` 读 IPv4 LISTEN 表）、`interfaces/gui/platform.rs`（`FreeConsole`/DWM/`MultiByteToWideChar`）、`interfaces/daemon.rs`（`BCryptGenRandom` 生成控制面令牌）、`egui_term` vendor 内。新增 unsafe 必须注释「为什么安全」并同步 `docs/architecture.md` §6。
9. **线程模型**：daemon 每个 HTTP 连接一个线程；终端长连接服务一条监听线程 + 每连接两条（收帧、发输出）；每个项目一条 pump 线程 + 一条 wait 线程；GUI 每个终端连接一条读线程；GUI 保存组名后的一次性 zellij 收尾线程（`bg_save`，回执在 `update()` 收）。没有异步运行时，不要引入 tokio 等。
10. **用户可见文案是中文**，错误类型统一 `Result<T, String>`，信息直接可展示且写清「哪一步 + 怎么办」。
11. **项目 id 与日志路径安全**：项目 id 不能含空白/控制字符或 Windows 非法文件名符 `<>:"/\|?*`（保存前校验）；`Config::log_file` 仍对非法字符替换为 `_` 并避开保留设备名，所有日志路径（含 Supervisor、CLI、GUI）都经它拼接，避免手改配置导致路径穿越。终端握手用空白分隔字段，id 含空白会连不上。
12. **控制面只接受本机令牌**：daemon 启动生成随机令牌写 `%LOCALAPPDATA%\zj\daemon-<port>.token`，除 size/auth 拒绝外所有请求须带 `Authorization: Bearer <token>`；头 16 KiB、体 64 KiB、读写 5 秒。不要改成无鉴权或把令牌写进日志/仓库。
13. **阶段化错误不伪装成功**：配置保存与 daemon reload 是两个可分别失败的步骤；reload 失败时文件已经写好了，错误必须说明是哪一步。
14. **配置校验分两档**：加载 / 保存 / `/reload` 只做结构校验（`Config::validate_shape`：字段、id、重名、端口冲突、引用组），**不要求项目目录存在**；目录存在性只在 GUI 表单提交时检查（`interfaces/gui/actions.rs`）。`validate_with`（注入 dir_exists）仅测试使用。

## 6. 编码约定

- 错误类型统一 `Result<T, String>`，用 `format!` 拼中文消息；不建自定义 error 枚举。
- 函数职责单一，命名沿用现有动词：`start/stop/session/snapshot`、`commit/say/poll/reload`、`write_layout/list_sessions`、`load/save/reload/validate`。
- 注释只写代码说不出的原因：平台坑、竞态窗口、为什么不能用更方便的写法。已有 `// saf:`、`// shortcut:` 前缀，沿用。
- 锁毒化按现状 `lock().unwrap()`；不是新增 panic 来源，保持一致性优先。
- 测试内联在源文件末尾 `#[cfg(test)] mod tests`，命名描述行为（如 `up_keeps_config_order_and_isolates_failures`）。新逻辑跟职责走：规则进 domain，编排用假 `ProcessControl` 测，文件行为进 `config_store`。**不要在文档里写死用例总数，以 `cargo test --release` 输出为准。**
- GUI 纯逻辑（解码、剥转义、增量读、动画曲线）必须留在可单测函数里；需要窗口/鼠标才能验的交互，改完用截图 + 像素/接口证据说明，不要声称"应该没问题"。
- 不引新依赖。确需引入时说明理由、体积、是否有 std/现有依赖替代。
- 文档与代码用「文件 + 符号名」定位（如 `infrastructure/process.rs` `Supervisor::start`），不要写固定行号。

## 7. 构建与验证

- **一键更新（推荐）**：`.\script\update.ps1` 跑完「停 daemon → `cargo build --release` → 部署（目标目录无配置才拷模板，已有则保留用户配置）→ 启动 GUI」；只构建+部署不启动用 `.\script\update.ps1 -NoStart`。脚本自动按 `projectstart.toml` 的 `[daemon] port` 找 token 停 daemon。

```powershell
# 构建（vendored_curl 会走 openssl 源码构建）
$env:Path="D:\visual2022\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;" + $env:Path
$env:Path="<perl bin>;$env:LOCALAPPDATA\bin\NASM;" + $env:Path
$env:PERL="<perl bin>\perl.exe"
cargo build --release          # → target\release\projectstart.exe
cargo clippy --release --all-targets --locked -- -D warnings
cargo test --release --locked
```

- CI（`.github/workflows/ci.yml`，windows-latest）就是 `cargo clippy --all-targets --locked -- -D warnings` + `cargo test --release --locked`；本地改完按同一口径过一遍。

- MSVC 的 `link.exe` 必须排在 Git 自带的 `link.exe` 前面，否则链接会走错。
- **构建/替换 exe 前先停 daemon**：`$t = Get-Content "$env:LOCALAPPDATA\zj\daemon-17891.token"; curl -H "Authorization: Bearer $t" -XPOST http://127.0.0.1:17891/shutdown` + `Get-Process projectstart | Stop-Process -Force`，否则 `target\release\projectstart.exe` 被占用（`os error 5`）。杀 daemon 会连带杀掉受管进程与终端命令。
- 配置必须与 exe 同目录：`copy projectstart.toml target\release\projectstart.toml`。
- **性能基线**：`.\script\bench.ps1` 对 release exe 只读测 `--version` / `status` 的耗时并打印 exe 大小与源码行数（N 次平均/最小/最大）；不启动或停止任何项目。改动后在部署前可对比该基线。
- **不要用模拟鼠标键盘做验证**，除非用户明确同意。
- 只跑 `cargo test` 不算功能验收：进程、终端、zellij、配置写回需要 Windows 实机检查（清单见 `docs/architecture.md` §9 与 `prd.md` §8.2）。未验证项必须标注。

检索辅助：本仓库有 codegraph 索引（`.codegraph/`）。模块搬迁后索引可能落后于源码，需要时用 `codegraph init` 重建；它只用来定位符号与调用方，结论仍以读源码为准。

## 8. 已知偏差

不在此维护清单——按实测结果记录在 `docs/architecture.md` §8，改到相关代码时顺手处理；只有确认修复的项才从那里删除。

## 9. 文档同步矩阵

| 改动 | 必须同步 |
| --- | --- |
| 新增/删除/移动模块 | 本文件第 2、3 节；`docs/architecture.md` §1–2 |
| 依赖方向、端口、状态所有权变化 | 本文件第 3、5 节；`docs/architecture.md` §3 |
| 关键链路、线程模型 | 本文件第 4、5 节；`docs/architecture.md` §4–5 |
| unsafe 位置 | 本文件第 5 节第 8 条；`docs/architecture.md` §6 |
| HTTP 路由/字段/状态码、TOML 字段、CLI 命令或输出、退出码 | `README.md` 对应节；本文件第 5 节 |
| 日志路径、布局前缀、兼容命名 | 本文件第 2 节运行期数据与第 5 节；`README.md` |
| 测试组织、构建命令 | 本文件第 6、7 节；`README.md` 的「开发」节 |
| 已知偏差新增/修复 | `docs/architecture.md` §8 |

文档里不写未从源码或实机确认的结论；新平台行为（例如 Win10 上 DWM 圆角是否降级、全屏 TUI 与终端鼠标选择是否可用）标注为「未验证」，不要写成事实。