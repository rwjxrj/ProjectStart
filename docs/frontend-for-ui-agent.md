# ProjectStart 前端现状说明（供 UI 优化 Agent 使用）

> 本文目标：让另一个 Agent 在**不读源码**的情况下，理解本项目「前端」的全部组成、各组件职责与相互关系，作为后续 UI 优化的背景材料。
> 本文只描述现状，不含优化建议、不改代码。
> 信息来源：通读 `src/interfaces/gui/` 全部源码与 `src/interfaces/` 的接口实现；凡源码无法确认的点均标注「未验证」。

---

## 1. 项目前端概览

- **本项目是 Windows 上的原生桌面 GUI，不是 Web 前端**。没有 HTML/CSS/JS、没有前端框架、没有组件库、没有样式系统文件。
- UI 技术栈：**Rust + `eframe` 0.31 / `egui` 0.31（即时模式 immediate-mode GUI）**；终端控件用仓库内 vendored 的 `egui_term`（`vendor/egui_term`，基于 `alacritty_terminal`）。
- 前端代码集中在 `src/interfaces/gui/` 目录，共 6 个文件：

  | 文件 | 角色 |
  | --- | --- |
  | `src/interfaces/gui/mod.rs` | 应用主体：窗口、四大面板、弹窗（含设置弹窗）、拖拽与全部绘制辅助 |
  | `src/interfaces/gui/theme.rs` | 主题与偏好：5 套玻璃拟态主题（`ThemeId` / `ThemeTokens`）、卡片密度 `Density`、`UiSettings`（经 `eframe::Storage` 键 `ps_ui_settings_v1` 持久化） |
  | `src/interfaces/gui/icons.rs` | 矢量图标：基于 `egui::Painter` 自绘拖拽把手、重命名、关闭、齿轮、主题太阳图标，避免系统字体缺字 |
  | `src/interfaces/gui/terminal.rs` | 右侧「终端」页签，连接 daemon 的伪控制台（远程终端），配色联动 `ThemeTokens` 与强制深色开关 |
  | `src/interfaces/gui/text.rs` | 右侧「日志」页签的增量日志读取 + ANSI 剥离 |
  | `src/interfaces/gui/platform.rs` | 平台相关：字体安装、窗口图标、DWM 圆角与 Mica 玻璃材质（`apply_glass_backdrop`）、单实例、GBK 解码、摘控制台 |

- **前端是 daemon 的「瘦客户端」**：所有项目进程的启动/停止/状态都经 HTTP 调后台 daemon（`src/interfaces/daemon.rs`），GUI 自己不开子进程、不写日志文件。例外两处：配置的读写（`application::config` + `infrastructure::config_store`）和 zellij 会话管理（`infrastructure::zellij`）由 GUI 直接调用。
- **窗口无系统标题栏**（`with_decorations(false)`），标题栏、最小化/最大化/关闭按钮、四边缩放全部自绘。
- GUI 入口：`src/interfaces/gui/mod.rs` 的 `pub fn run()`（`mod.rs:1640`）；应用根实现在 `impl eframe::App for Jz` 的 `update()`（`mod.rs:1580`）。

---

## 2. 整体布局与交互模式

窗口为**四区块布局**（全部由 egui 面板承载，背景统一米白色 `BG`）：

```
┌──────────────────────────────────────────────────────────────┐
│ 顶栏 top_bar: [logo][项目启动器][daemon状态pill] …消息… [刷新][全部停止][会话菜单][—][□][×] │  ← TopBottomPanel::top
├───────────────┬──────────────────────────────────┬────────────┐
│ 左侧 side_bar  │ 中部 main_area                    │ 右侧 log_panel │
│ 「组/会话」     │  组标题 + 运行统计 pill            │ ┌──────────┐ │
│ 每行=一个组/会话│  [启动整组][+新建项目][编辑组][删除组]│ │[日志][终端]│ │  ← SidePanel::left / SidePanel::right
│ 显示 running/total│  ┌─项目卡片 card─┐              │ │ 内容区    │ │
│ 会话指示灯     │  │ ● 名称 :端口 pid   [启动/停止]  │ │          │ │
│ 拖拽把手       │  │   命令                  [编辑][删除]│ │          │ │
│ [+新建组]      │  └────────────────┘              │ └──────────┘ │
└───────────────┴──────────────────────────────────┴────────────┘
        ↑ 浮层（覆盖在以上之上）：表单 Modal / 确认 Modal / 重命名 Modal / zellij 会话弹出菜单
```

- **交互模式**：左侧选组 → 中部显示该组项目卡片 → 点卡片选中项目 → 右侧切「日志/终端」查看该项目。
- **浮层（Modal）**：新建/编辑项目·组用 `egui::Modal`（`zj-form`）；删除/停止等破坏性操作用确认框（`zj-confirm`）；会话改名用输入框（`zj-prompt`）。
- **弹窗菜单**：顶栏「会话」按钮弹出 zellij 本地会话列表（`zj-sessions-menu`）。
- **拖拽**：组行可上下调序；项目卡片可拖到别的组换组、或拖到卡片间调序。
- **主题**：全局唯一浅色主题（米白 `BG` + 白卡片 `CARD` + 墨色 `ACCENT`，纯色无渐变）；仅右侧「终端」页签有独立的暗底/亮底两套配色可切换。
- **动效**：会话切换时中部内容从右滑入（150ms 缓出）；左侧组行选中/悬停底色有 ~0.12–0.14s 过渡；顶栏消息 3 秒淡出；均有对应时长常量。

---

## 3. 组件清单（逐个）

> 说明：本项目是即时模式 GUI，「组件」对应 `Jz` 上的一个视图方法或一个模块。每个视图方法在每帧被 `update()` 调用重绘。

### 3.1 应用根：`Jz` 与主循环 `update`
- 位置：`struct Jz`（`mod.rs:114`）；`Jz::new`（`mod.rs:143`）；`impl eframe::App for Jz::update`（`mod.rs:1580`）。
- 职责：持有全部 UI 状态（见 §4）；每帧调度：轮询 daemon（≥1s）→ 收后台保存回执 → 跟随刷新日志 → 依次绘制 `top_bar → side_bar → hairline → log_panel → main_area → resize_edges → form_ui → confirm_ui → prompt_ui`。
- 刷新节奏：最小化时完全不干活（每秒空转）；滑入/拖拽中 16ms；跟随日志 400ms；终端页签 33ms；其余 1000ms（`mod.rs:1581-1637`）。
- 与其他组件关系：它**拥有并调用**所有其他视图方法，是所有 UI 状态的唯一持有者。

### 3.2 顶部标题栏 `top_bar`
- 位置：`mod.rs:1095`；`TopBottomPanel::top("top")`。
- 功能：自绘标题栏。左侧 logo（应用图标纹理 `icon_tex` 或 "PS" 占位）+ 标题「项目启动器」+ daemon 状态 pill（运行中/未启动，未启动时可点「启动 daemon」）；右侧依次为消息（3 秒淡出）、刷新、全部停止、zellij 会话菜单按钮、以及最小化/最大化/关闭三个自绘窗口按钮；中间空白区域为窗口拖动区（双击最大化）。
- 角色：全局动作入口 + 窗口控制。
- 依赖：`pill`、`top_icon_btn`、`win_btn`、`sessions_menu`、`is_max/toggle_max`、`Client::ensure`。

### 3.3 左侧组/会话栏 `side_bar`
- 位置：`mod.rs:1221`；`SidePanel::left("groups")`，固定宽 224px。
- 功能：列出所有组（含虚拟「未分组」），每行显示组名、`运行中/总数`、zellij 会话指示灯（实心=会话在跑）、拖拽把手；底部「＋ 新建组」和图例。点行切换当前组并清空选中项目。
- 角色：导航 / 分组切换。
- 依赖：`groups()`、`sessions`（zellij 会话列表）、`drop_target`（接收项目拖入换组、组拖拽调序）。

### 3.4 中部主区 `main_area → group_body → card`
- 位置：`main_area`（`mod.rs:1405`，`CentralPanel`）、`group_body`（`mod.rs:1422`）、`card`（`mod.rs:1465`）。
- 功能：
  - `main_area`：承载滑入动画（`slide_offset`，切换组时内容平移）。
  - `group_body`：显示当前组名、`运行/总数` pill、整组动作按钮（启动整组/新建项目/编辑组/删除组），再滚动列出本项目卡片。
  - `card`：单个项目卡片。显示运行状态圆点、名称、`:端口` chip、`pid` chip、底部命令；右侧按钮按状态显示「启动/停止」，另有「编辑」「删除」；未运行时左侧有拖拽把手。卡片主体可点击选中并切到终端页签。
- 角色：项目卡片列表 / 主要操作区。
- 依赖：`rows_of`、`pill`、`chip`、`card_shadow`、`Frame`、`open_project`、`confirm_*`、`act("/up"/"/down")`、`drop_target`。

### 3.5 右侧面板 `log_panel`（日志 / 终端 双页签）
- 位置：`mod.rs:1320`；`SidePanel::right("log")`，默认宽 396px（280–760 可拖）。
- 功能：外框用 `surface`（圆角白卡）。顶部「日志 / 终端」页签切换；日志页签有「跟随」「重读」控件并以等宽字体滚动显示日志；终端页签有「亮底/暗底」切换并嵌入终端组件。未选项目时显示空状态提示。
- 角色：单项目的输出查看区。
- 依赖：`Tail`（日志）、`Term`/`terminal()`（终端）、`RightTab` 状态、`surface`。

### 3.6 终端组件 `terminal.rs`（`Term` / `Conn`）
- 位置：`struct Term`（`terminal.rs:16`）、`struct Conn`（`terminal.rs:22`）、`impl Jz::terminal`（`terminal.rs:99`）。
- 功能：每个项目一个远程终端。运行中则 TCP 连 daemon 的终端服务（端口 = daemon 端口 +1）→ 握手 `token 项目id 列 行` → 订阅该项目伪控制台（先回放后实时）；键盘输入与窗口尺寸变化打帧回发。断线每秒自动重连，重连整块重建避免回放重复；项目停止后保留最后一屏。
- 角色：右侧「终端」页签的实现体。
- 依赖：`stream`（帧协议、`port_of`）、`Config::token_file`、`egui_term::{TerminalBackend, TerminalView, RemoteOut}`、`term_theme`。
- 注意：GUI **不开本地 PTY**，只作为远程客户端。

### 3.7 日志读取 `text.rs`（`Tail` + `strip_ansi`）
- 位置：`struct Tail`（`text.rs:6`）、`strip_ansi`（`text.rs:95`）。
- 功能：增量读取日志文件，只读新增字节、按行解码（`platform::decode_line`）并剥 ANSI 转义，保留最近 `LOG_LINES`(300) 行；文件轮转/变小时自动重置。
- 角色：右侧「日志」页签的数据源。
- 依赖：`platform::decode_line`、`LOG_*` 常量。

### 3.8 新建/编辑表单 `form_ui` + `apply_form`
- 位置：`form_ui`（`mod.rs:798`，`egui::Modal` id `zj-form`）、`apply_form`（`mod.rs:412`）、`open_new_project/open_project/open_new_group/open_group`（`mod.rs:350/367/383/396`）。
- 功能：项目与组共用一套表单，按 `Kind` 决定字段。项目字段：名称/目录（带「浏览…」文件对话框 `rfd`）/命令/端口/所属组；组字段：名称/启动延迟 ms。运行中的项目只能改名字。保存时校验并 `commit` 落盘 + 通知 daemon 重载。
- 角色：唯一的「写」入口（新增/修改配置）。
- 依赖：`Form`/`Kind`、`commit`、`Config`、`rfd::FileDialog`。
- 注意：每帧必须把编辑中的 `Form` 写回 `self.form`，否则输入框打字「闪一下就没」（`mod.rs:932`）。

### 3.9 确认框 `confirm_ui` + `run_cfm`
- 位置：`confirm_ui`（`mod.rs:937`，`egui::Modal` id `zj-confirm`）、`run_cfm`（`mod.rs:544`）、`ask_force_start`（`mod.rs:279`）、`confirm_del_group`（`mod.rs:621`）。
- 功能：统一处理破坏性/危险操作（删项目、删组[可带 kill 会话]、结束会话、全部停止、端口被占时「强制启动」）。部分确认框带「次要选项」（如删组时「只删配置，保留会话」）。
- 角色：危险操作二次确认 + 执行。
- 依赖：`ConfirmBox`/`Cfm`、`zellij::{kill_session}`、`ports::{holders,kill,occupied}`、`act`。

### 3.10 重命名会话 `prompt_ui`
- 位置：`mod.rs:993`（`egui::Modal` id `zj-prompt`）。
- 功能：给**无对应组的** zellij 会话改名（有对应组的改名走「编辑组」，见 `sessions_menu`）；改名后同步刷新会话列表。
- 角色：小型文本输入弹窗。
- 依赖：`Prompt`、`zellij::rename_session`。

### 3.11 zellij 会话菜单 `sessions_menu`
- 位置：`mod.rs:734`；由顶栏「会话」按钮的 popup 触发（`mod.rs:1182-1194`）。
- 功能：列出本机 zellij 会话（区分「有对应组 / 无对应组」）；点击链接在新窗口打开；每行提供结束（✕）与改名（✎）；底部「进入当前组会话」。
- 角色：zellij 会话的集中管理浮层。
- 依赖：`sessions`、`zellij::{attach_window,kill_session,rename_session}`、`confirm_ui`/`prompt`。

### 3.12 拖拽系统 `drop_target` / `reorder_*` / `set_group`
- 位置：`drop_target`（`mod.rs:705`）、`reorder_project`（`mod.rs:666`）、`reorder_group`（`mod.rs:685`）、`set_group`（`mod.rs:650`）；`enum Drag`（`mod.rs:55`）。
- 功能：组行与项目卡片通用落点判定（拖动中描边高亮，松手换位/换组）。项目拖到组=换组；项目拖到项目=调序；组拖到组=组调序。运行中的项目不允许拖动/换组。
- 角色：列表排序与分组的交互层。
- 依赖：`Drag`、`commit`。

### 3.13 平台适配 `platform.rs`
- 位置：`detach_console`（5）、`acquire_single_instance`（14）、`app_icon`（42）、`install_fonts`（48）、`round_window`（97）、`decode_line`（128）。
- 功能：双击启动时摘掉控制台窗口；单实例守卫（二次启动唤起旧窗口）；加载窗口/任务栏图标；安装字体（拉丁用系统 Segoe UI/Consolas，中文回退 微软雅黑/黑体，**硬编码 `C:\Windows\Fonts`**）；DWM 把无边框窗口画成 Win11 圆角并设边框色；日志字节 UTF-8 失败时按 GBK(936) 解码。
- 角色：GUI 的 Windows 平台层，和具体视图无关。

### 3.14 样式与复用绘制件（`mod.rs` 底部）
这些是**被各视图共享的可复用绘制辅助**，是 UI 优化时最需要关注的部分：
- **颜色常量**（`mod.rs:17-28`）：`BG/PANEL/CARD/HOVER/LINE/TEXT/MUTED/ACCENT/FOCUS/OK/BAD`。
- **圆角常量**（`mod.rs:30-34`）：`R_LG=18 / R_ROW=11 / R_BTN=9 / R_HOVER=8 / R_MICRO=6`。
- **动效/日志常量**（`mod.rs:36-41`）：`SWITCH_MS/SWITCH_DX/LOG_TAIL_BYTES/LOG_LINES/LOG_LINE_MAX`。
- `apply_style(ctx)`（`mod.rs:1683`）：把 `egui::Visuals::light()` 改成米白+墨色主题，设置控件圆角、描边、焦点描边、滚动条宽度。
- `mix(a,b,t)`（`mod.rs:1718`）：两色线性插值（用于过渡高亮，非渐变背景）。
- `card_shadow()`（`mod.rs:1725`）：卡片投影。
- `surface(ui, add)`（`mod.rs:1735`）：圆角白卡容器（右侧面板用）。
- `hairline(ctx,…)`（`mod.rs:1670`）：面板间竖分割线。
- `slide_offset(elapsed)`（`mod.rs:1663`）：会话切换滑入缓动。
- `resize_edges(ctx)`（`mod.rs:1856`）：无边框窗口的四边/四角缩放热区。
- `win_btn`（`mod.rs:1774`）/ `top_icon_btn`（`mod.rs:1806`）：**全部自绘**的窗口按钮与动作图标（用 `painter` 画线/圆/多边形，不依赖字体符号）。
- `pill(ui,color,text)`（`mod.rs:1885`）/ `chip(ui,text)`（`mod.rs:1906`）：两种标签绘制件。

---

## 4. 共享数据模型与数据来源

### 4.1 UI 状态（`Jz` 字段，`mod.rs:114-140`）
`cfg: Config`（当前配置）、`client: Client`（daemon HTTP 客户端）、`rows: Vec<Row>`（daemon 实时状态快照）、`daemon_ok`、`group/project`（当前选中）、`log: String`、`follow`、`msg`（顶部消息+时间）、`last_poll`、`tail: Tail`、`anim`（滑入动画计时）、`form/form_err`、`confirm`、`prompt`、`drag`、`sessions: Vec<String>`（zellij 会话）、`bg_save`（后台保存回执通道）、`right_tab: RightTab`、`terms: HashMap<String,Term>`（每项目一个终端）、`term_dark`、`term_focus`、`icon_tex`。

### 4.2 辅助结构
`Row`（`mod.rs:44`，项目行：id/name/group/port/running/pid）、`Kind`（新建/编辑项目·组）、`Form`、`Cfm`（确认动作枚举）、`ConfirmBox`、`Prompt`、`RightTab{Log,Term}`、`Drag{Group,Project}`。

### 4.3 数据来源（前端并不持有真数据）
- **项目状态**：`Client` HTTP `GET /status`（`poll`，`mod.rs:207`）→ 映射成 `rows`。
- **项目动作**：HTTP `POST /up`、`POST /down`（`act`，`mod.rs:235`）；配置重载 `POST /reload`（`commit`，`mod.rs:336`）。daemon 路由见 `src/interfaces/daemon.rs:168-246`（另有 `/health`、`/shutdown`，GUI 未直接调）。
- **配置**：`application::config::{load,save}` + `infrastructure::config_store::FileStore`；GUI 保存后调 `/reload` 让 daemon 重读同一份文件。
- **终端**：TCP 长连接 `src/interfaces/stream.rs`（daemon 端口+1，握手+分帧），见 §3.6。
- **zellij 会话**：`infrastructure::zellij`（列/改名/结束/新窗口）。

---

## 5. 组件间关系说明

调用树（每帧 `update()` 自上而下）：

```
Jz::update (App 主循环, mod.rs:1580)
├─ poll()                         → Client GET /status → rows
├─ (bg_save 回执) → sessions
├─ reload_log()                   → Tail.poll → log
├─ top_bar(ctx)                                              [全局动作/窗口控制]
│   ├─ pill / top_icon_btn / win_btn
│   └─ sessions_menu(ui)                                     [zellij 会话浮层]
├─ side_bar(ctx) → groups()/sessions/drop_target             [组导航]
├─ hairline
├─ log_panel(ctx) → surface
│   ├─ RightTab::Log  → scroll(self.log)                     [日志]
│   │    └─ reload_log() → Tail(text.rs)
│   └─ RightTab::Term → terminal(ui,ctx,r)                   [终端]
│        └─ connect() → stream TCP → TerminalBackend(egui_term)
├─ main_area(ctx) → group_body → card(ui,r)                  [项目卡片]
│   └─ 按钮 → act(/up,/down) / open_project / confirm / drop_target
├─ resize_edges(ctx)
├─ form_ui(ctx)     → apply_form → commit(config save + /reload)   [表单]
├─ confirm_ui(ctx)  → run_cfm → act/zellij/ports                    [确认]
└─ prompt_ui(ctx)   → zellij::rename_session                        [重命名]
```

**关键关系要点**：
- 所有视图方法都挂在 `Jz` 上，共享同一份 `Jz` 状态；视图之间不直接互相调用，而是通过修改 `Jz` 字段（如 `self.project`、`self.form`、`self.confirm`、`self.drag`）间接协同，下一帧统一重绘。
- 「读」统一走 daemon HTTP（`poll`/`act`）；「写配置」走 `commit`（FileStore + `/reload`）；破坏性动作统一走 `confirm_ui → run_cfm`；zellij 操作集中在 `sessions_menu`/`run_cfm`/`prompt_ui`/`apply_form`（组改名后台线程）。
- 终端是唯一走 TCP 长连接（非 HTTP）的组件，且按项目分别维护（`terms: HashMap`）。

---

## 6. 与 UI 优化相关的现状备注（只陈述，不评价、不建方案）

1. **样式组织方式**：没有独立样式系统或设计 token 文件。颜色（`mod.rs:17-28`）、圆角（`mod.rs:30-34`）、动效/日志阈值（`mod.rs:36-41`）以模块级 `const` 集中写在 `mod.rs` 顶部；全局主题通过 `apply_style()` 一次性写入 `egui::Visuals`；大量元素用 `painter` 直接绘制（自绘标题栏按钮、pill、chip、卡片高亮等）。
2. **复用情况**：已抽取的复用绘制件为 `pill`、`chip`、`win_btn`、`top_icon_btn`、`surface`、`card_shadow`、`mix`、`hairline`、`slide_offset`、`resize_edges`（见 §3.14）。布局与业务逻辑仍以即时模式内联在各视图方法中。
3. **单文件规模**：`mod.rs` 约 1947 行，同时包含状态、业务编排、全部视图绘制与绘制辅助，绘制与逻辑高度混合，无按「组件/视图」拆分的独立文件（终端与日志已各自拆到 `terminal.rs`/`text.rs`）。
4. **布局参数硬编码**：面板宽度（左 224px、右默认 396px/范围 280–760）、卡片内边距、各字号等以字面量散落在视图代码中。
5. **字体**：`platform::install_fonts` 硬编码读取 `C:\Windows\Fonts` 下的具体字体文件名，中文字形依赖系统字体回退链（`msyh.ttc/simhei.ttf/msyh.ttf`）。
6. **主题范围**：全局仅一套浅色主题；深/亮底色仅限「终端」页签，且只改前景/背景/个别色（`terminal.rs` `term_theme`）。
7. **动效实现**：过渡用 `egui::Context::animate_bool_with_time`（列表底色）与自写的 `slide_offset`（会话切换滑入）；时长集中在 `SWITCH_MS` 等常量。
8. **弹窗**：三类弹窗统一用 `egui::Modal`（id 分别为 `zj-form`/`zj-confirm`/`zj-prompt`），样式复用同一套 `Frame`（`PANEL` 底 + `R_LG` 圆角 + `LINE` 描边）。
9. **可访问性/焦点**：仅对输入框/按钮加了焦点描边（`FOCUS`）；键盘导航、Tab 顺序、屏幕阅读器等**未验证**。
10. **缩放适配**：无 DPI 显式处理，依赖 egui 默认缩放；150% 缩放下布局实际观感**未验证**（AGENTS.md 提及验证需按逻辑 px×缩放换算）。

---

## 7. 未验证 / 边界说明

- 「未验证」项：DPI/150% 缩放下的实际像素观感、键盘与无障碍交互、深色主题在本项目仅为终端页签局部（不存在全局深色模式）、不同机器字体缺失时的回退效果。
- 本文未涉及的后端/非 UI 模块：`application/`、`domain/`、`infrastructure/`、`interfaces/{cli,daemon,stream}.rs`（仅在说明数据来源时提及接口名）。
- 旧 Go 版遗留目录（`cmd/ internal/ web/` 等）已被 `.gitignore` 排除，**不属于当前实现**，与本文描述的前端无关。
