# 更新日志

本文件记录 ProjectStart 的重要变更。格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本号遵循 [Semantic Versioning](https://semver.org/lang/zh-CN/)。

## [0.2.0] - 2026-12-16

### 新增
- GUI 支持从资源管理器拖入 `.exe / .lnk / .url / .bat / .cmd / .ps1`，自动在当前组生成启动项（同目录同命令去重、重名追加序号）。
- 新增只读性能基线脚本 `script/bench.ps1`（测量 `--version` 与 `status` 启动耗时，不启停项目）和审计记录 `docs/audit-and-redesign.md`。

### 变更与修复
- 配置加载、保存与 `/reload` 补齐字段校验：拦截非法项目 id、重复名称/端口、空命令、悬空组引用与非法 daemon 端口；`/reload` 失败不替换内存配置。
- 控制面令牌改用 Windows `BCryptGenRandom`；日志路径清洗并避开 Windows 保留设备名。
- 端口占用探测改用 `GetExtendedTcpTable`（每次约 332ms → 0.16ms）；HTTP 控制面补齐请求头/正文限额与 413 有界排空，终端长连接断开后回收写线程。
- zellij KDL 布局原始字符串按内容动态扩展定界符；GUI 模块拆分（`actions` / `arrange` / `cards` / `dialogs` / `drop` / `panels` / `settings` / `widgets`）。

## [0.1.0] - 2026-12-09

### 新增
- **三层架构与常驻守护进程**：通过 Windows Job Object（`KILL_ON_JOB_CLOSE`）托管项目整棵进程树，支持 `127.0.0.1` 本地 HTTP JSON 控制面与 Bearer 令牌鉴权。
- **内置 ConPTY 伪控制台**：支持 `vim` 等全屏终端程序、中文输入法上屏提交、256 KB 环形回放缓冲以及多客户端实时订阅与断线重连。
- **桌面图形界面（egui）**：无边框窗口支持拖拽移动/缩放，提供组管理、项目卡片拖拽排序与换组、「日志 / 终端」双页签、危险操作确认框。
- **6 套内置主题与个性化设置**：支持 Daylight Glass、暖白磨砂、Fluent 2 云母、烟熏深灰玻璃、北欧冷灰磨砂、复古像素纸，支持透明度调节、密度切换与 `settings.json` 持久化。
- **zellij 会话集成**：按项目组生成 KDL 布局（左日志跟随面板 + 右同目录命令行），支持列举、进入、改名与结束本机 zellij 会话。
- **CLI 与日志轮转**：提供 `gui`、`up`、`down`、`status`、`ls`、`logs -f`、`attach`、`kill-port`、`daemon` 子命令；日志文件超 2 MB 启动时自动轮转保留一代。
- **开源与自动化构建**：补齐 MIT 协议、脱敏配置模板 `projectstart.example.toml` 以及 GitHub Actions CI / Release 自动打包流程（产出便携 `.zip` 与 `.sha256`）。
