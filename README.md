# ProjectStart

Windows 下的本地项目启动器。后台常驻一个守护进程（daemon），通过 Job Object 托管每个项目的整棵进程树；既可以在桌面端查看状态、翻阅日志、直接操作内置终端，也可以配合 zellij 一键把整组项目铺进分屏会话。

主要能力：

- **进程托管**：项目运行在守护进程创建的 ConPTY 伪控制台中（以挂起方式启动，加入 Job Object 后再恢复，确保子进程不会脱离托管）。启动前会检查端口占用，输出原样写入日志文件，退出时记录退出码。
- **zellij 会话**：一个项目组对应一个 zellij 会话，组内每个项目占一个标签页，左侧实时跟随日志，右侧打开同目录命令行。
- **图形界面**：无边框窗口，支持 6 套内置主题切换；左侧管理项目组，中间展示项目卡片与运行状态，右侧提供「日志 / 终端」双页签；从资源管理器把 `.exe / .lnk / .url / .bat / .cmd / .ps1` 拖入窗口，自动生成启动项（当前组、自动去重命名、已有项跳过）。
- **内置终端**：基于 ConPTY 的真终端，支持 `vim` 等全屏程序及中文输入法。

![ProjectStart 主界面](UIPhoto/主页.png)

### 主题预览

![主题预览](UIPhoto/主题预览.png)

## 安装与使用

1. 前往 [GitHub Releases](https://github.com/rwjxrj/ProjectStart/releases) 下载最新的 `projectstart-v*-windows-x86_64.zip`。
2. 解压到任意目录（压缩包内已包含 `projectstart.exe` 与默认示例配置 `projectstart.toml`）。
3. 按你的本地项目修改 `projectstart.toml`（也可以直接在图形界面里新建组和项目），双击 `projectstart.exe` 即可启动。

## 工作原理

```text
   projectstart.exe（双击 / gui）              projectstart up/down/status/logs ...
            │                                          │
            └──────────────► 127.0.0.1:17891 ◄──────────┘
                              （本地 HTTP JSON，daemon 单例）
                                     │
                    ┌────────────────┼──────────────────┐
               Job Object      日志文件         zellij 布局文件
             （进程树托管）  %LOCALAPPDATA%\zj    %APPDATA%\Zellij\config\layouts
                    │                │                  │
              你的项目命令      <id>.log          一个组一张 tab 图
```

CLI 和 GUI 共用同一个守护进程。每个项目实际运行在守护进程打开的伪控制台（`cmd.exe /k <命令>`）里，GUI 的终端页签通过本地长连接（守护进程端口 + 1）接入，可直接输入交互。关闭 GUI 窗口不会中断项目运行；只有点击「停止」或退出守护进程时，整棵进程树才会一起结束。

## 环境要求

- Windows 10 / 11（依赖 Job Object、ConPTY 与 DWM；窗口圆角仅在 Win11 生效）
- Rust stable + MSVC 工具链（源码构建需要）
- [zellij](https://github.com/zellij-org/zellij) 0.40+（仅使用「进 zellij 会话」功能时需要；单独使用 GUI 或 CLI 托管进程无需安装）

## 从源码构建

MSVC 的 `link.exe` 需要排在 Git 自带的 `link.exe` 之前；若构建过程涉及 OpenSSL 源码编译，还需准备 Perl 与 NASM：

```powershell
$env:Path="C:\Path\To\MSVC\bin\Hostx64\x64;" + $env:Path
$env:Path="C:\path\to\perl\bin;$env:LOCALAPPDATA\bin\NASM;" + $env:Path
$env:PERL="C:\path\to\perl\bin\perl.exe"
cargo build --release
```

编译产物位于 `target\release\projectstart.exe`，运行时需要与配置文件放在同一目录：

```powershell
copy projectstart.example.toml target\release\projectstart.toml
```

本地修改代码后重新构建前，需先停止正在运行的守护进程，否则 `exe` 文件会被占用：

```powershell
$t = Get-Content "$env:LOCALAPPDATA\zj\daemon-17891.token"
curl -H "Authorization: Bearer $t" -XPOST http://127.0.0.1:17891/shutdown
Get-Process projectstart | Stop-Process -Force
cargo build --release
```

## 快速开始

1. 双击 `projectstart.exe`，或在终端运行 `projectstart.exe gui` 打开图形界面。
2. 在左侧选择项目组，点击中间项目卡片上的「启动」。
3. 在右侧切换「日志」查看输出，或切到「终端」直接输入命令。
4. 如需使用 zellij 分屏，执行 `projectstart up demo`。

## 命令参考

| 命令 | 作用 |
|---|---|
| `projectstart` / `projectstart gui` | 打开图形界面 |
| `projectstart ls` | 列出配置里的组与项目 |
| `projectstart up <组>` | 启动该组所有项目，并进入或新建对应的 zellij 会话 |
| `projectstart up <项目> --no-zellij` | 只启动单个项目，不打开 zellij |
| `projectstart down <组>` / `down --all` | 停止项目进程（保留会话与标签页） |
| `projectstart status` | 查看运行状态（守护进程未运行时全部显示已停止） |
| `projectstart logs <项目> -f` | 查看并持续跟随日志（zellij 日志面板内部调用此命令） |
| `projectstart attach <组>` | 进入已存在的 zellij 组会话 |
| `projectstart kill-port <端口>` | 结束监听指定端口的进程树 |
| `projectstart daemon` | 在前台运行守护进程（一般由 `up` 自动拉起） |

可用全局参数 `--config <path>` 指定配置文件路径；不指定时默认读取 `projectstart.exe` 同目录的 `projectstart.toml`。

退出码约定：`0` 表示全部成功，`1` 表示存在启动失败的项目（如端口被占用），`2` 表示配置文件读取或解析失败。

## 配置说明

```toml
[daemon]
port = 17891                  # 本地 HTTP 控制面端口

[zellij]
binary = "zellij.exe"         # zellij 可执行文件路径或命令名
log_ratio = 65                # 日志面板占 tab 宽度的百分比（20–90）

[[group]]
name = "demo"                 # 组名即 zellij 会话名，支持中文
delay_ms = 300                # 组内逐个启动项目的间隔（毫秒）

[[project]]
id = "demo_web"               # 唯一标识，不随项目改名而变化
name = "Frontend"             # 显示名称与 zellij tab 名
dir = 'C:\path\to\frontend'
cmd = "npm run dev"           # 经 cmd.exe 执行，支持 && 拼接多条命令
port = 5173                   # 可选：启动前检查端口是否被占用
group = "demo"
```

- 各配置项均可省略并使用默认值；未指定 `group` 的项目会归入「未分组」。
- 配置文件中的组顺序与项目顺序分别对应侧栏顺序与标签页顺序，均可在图形界面中拖拽调整。
- 在 GUI 中修改配置会先做校验，再通过「备份为 `.bak` + 临时文件替换」原子写回磁盘，随后请求 `POST /reload` 通知守护进程重载。

## 图形界面

- **左侧栏**：项目组列表，显示会话状态指示灯（● 运行中 / ○ 未启动）与「运行数/总数」，支持拖拽排序。
- **中间区**：项目卡片列表。点击卡片可选中项目并切到终端；支持拖拽排序，或将未运行的项目拖到左侧其他组中；点击「启动」后会自动选中该项目并切到终端页签；把应用文件（exe/lnk/url/bat/cmd/ps1）拖进窗口即可自动生成启动项，落到当前选中的组，同目录同命令的已有项会跳过。
- **右侧面板**：「日志 / 终端」双页签，宽度可在 280–760px 间拖拽调整。日志页签支持「跟随」与「重读」；终端页签直接对应项目所在命令行，支持输入交互与 `Ctrl+C`，命令结束后仍保留在 `cmd` 中，项目停止后保留最后一屏并支持切换深浅底色。
- **顶栏与弹窗**：「会话」菜单可列出本机全部 zellij 会话（含未关联配置组的孤儿会话）并执行进入、改名或结束；新建/编辑项目与组共用弹窗，支持浏览选择目录；删除组、删除项目、结束会话、全部停止等操作均设有确认框，列出受影响项且默认焦点在取消按钮。
- **外观与性能**：无系统标题栏（支持顶部拖拽移动、双击最大化与四边四角拖拽缩放），提供 Daylight Glass、暖白磨砂、Fluent 2 云母、烟熏深灰玻璃、北欧冷灰磨砂、复古像素纸 6 套主题。日志采用增量读取，窗口最小化时停止轮询与重绘。

## 内置终端说明

- **真 PTY**：基于 `vendor/egui_term`（ConPTY + `alacritty_terminal` 渲染），可运行全屏终端程序。针对中文输入法与焦点交互做了补丁：请求焦点时上报 `output.ime`、处理 `Event::Ime` 上屏提交、移除鼠标悬停才响应按键的限制，并暴露子进程 PID 以纳入 Job Object 托管。
- **统一运行模型**：无论是 GUI 点击「启动」还是 CLI 执行 `up`，均通过 `POST /up` 交由守护进程启动 ConPTY 运行 `cmd.exe /k <cmd>`。伪控制台同时输出到日志文件、256 KB 环形回放缓冲以及所有已连接的 GUI 客户端，因此重新打开 GUI 仍可看到历史输出。
- **长连接协议**：握手发送一行 `token 项目id 列 行`（令牌与 HTTP 控制面相同），随后服务端持续推送原始输出字节，客户端按 `类型(1B) + 长度(4B 大端) + 内容` 发送帧（`0` 为输入，`1` 为窗口尺寸调整）。连接断开时每秒自动重连。

## 日志与数据路径

| 内容 | 位置 |
|---|---|
| 进程日志 | `%LOCALAPPDATA%\zj\logs\<项目 id>.log`（启动时若超过 2 MB 会轮转为 `<id>.log.1`，仅保留一代） |
| zellij 布局 | `%APPDATA%\Zellij\config\layouts\zj-<组名>.kdl` |
| 配置备份 | 配置文件同目录下的 `projectstart.toml.bak` |

每次启动会在日志中追加 `=== [zj] start <名字> @<时间戳> : <命令> ===`，退出时追加退出码。子进程默认设置 `PYTHONIOENCODING=utf-8`，日志按原始字节落盘以兼容 GBK/UTF-8 混合输出。因为程序运行在伪控制台下，stdout 与 stderr 会合并并保留 VT 控制序列，直接用记事本打开会看到 `ESC[...` 字符，使用 `projectstart logs <项目> -f` 或 GUI 日志页签可正常查看。

## 已知限制

- 仅支持 Windows 平台。
- 守护进程为单实例，启动时锁定当时读取的配置；修改配置文件后需通过 GUI 保存（自动重载）或重启守护进程生效。
- 检测到端口占用时仅提示 `projectstart kill-port <端口>`，不会自动强杀占用进程。
- zellij 布局中采用 `cmd /k "<exe> --config <cfg> logs <id> -f"` 包装日志命令；路径含空白时会加上引号，但该嵌套引用规则尚未实机验证（无空格路径不变）。
- GUI 不直接创建 zellij 会话，需要分屏时请使用 `up` 或 `attach` 命令。
- GUI 日志页签当前为只读视图，不支持框选复制；需要复制带颜色的输出请使用 `projectstart logs -f`。
- 中文输入法候选框位置按终端区域近似定位，暂不显示拼音预编辑串；全屏 TUI 与终端内鼠标选择尚未做自动化测试覆盖。
- 命令运行结束后 `cmd` 会保持开启，项目状态仍显示为「运行中」，需手动点击「停止」结束。
- 重启守护进程会连带结束所有受管项目（由 Job Object 的 `KILL_ON_JOB_CLOSE` 机制决定）。
- 断线重连后从环形缓冲中间开始回放，首屏内容可能出现少量错位。

## 开发与接口

项目采用四层结构：`main.rs` 作为组合根，`interfaces` 负责 CLI / daemon / GUI，`application` 负责用例与端口定义，`infrastructure` 负责文件、Win32、HTTP、日志与 zellij 适配，`domain` 负责配置模型与纯规则校验。详细模块职责见 [architecture.md](docs/architecture.md)。

```text
src/main.rs         组合根
src/domain/         配置模型、纯校验、进程领域类型
src/application/    配置与项目生命周期用例（ConfigStore / ProcessControl 端口）
src/infrastructure/ TOML 存储、Job Object 与进程、HTTP 客户端、日志、端口、zellij
src/interfaces/     clap CLI、本地 HTTP 控制面、egui 界面（含内嵌终端）
vendor/egui_term    打补丁的终端组件（路径依赖，随仓库提交）
```

本地 HTTP 接口（所有请求需携带 `Authorization: Bearer <token>`，令牌位于 `%LOCALAPPDATA%\zj\daemon-<port>.token`，缺失或错误返回 401；请求头上限 16 KiB、请求体上限 64 KiB、读写超时 5 秒，超限分别返回 431 与 413）：

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/health` | 存活检查与版本信息 |
| GET | `/status` | 全部项目运行状态（含 PID 与启动时间） |
| POST | `/up` | `{"group":"x"}` 或 `{"project":"name"}` |
| POST | `/down` | `{"group":"x"}` / `{"project":"name"}` / `{"all":true}` |
| POST | `/reload` | 重载配置文件 |
| POST | `/shutdown` | 退出守护进程（会连带结束受管进程） |

运行单元测试与静态检查：

```powershell
cargo test --release --locked
cargo clippy --release --all-targets --locked -- -D warnings
```

性能基线（只读执行 `--version` / `status`，不会启动或停止任何项目）：

```powershell
.\script\bench.ps1
```

审计与重构记录见 [audit-and-redesign.md](docs/audit-and-redesign.md)。

## 开源协议

本项目基于 [MIT License](LICENSE) 开源。
