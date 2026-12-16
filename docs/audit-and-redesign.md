# 审计与重设计记录（2026-12-16）

本文件记录当前代码基线的系统审计结果、已修复问题、未解决风险，以及不受现状约束的重设计草案。结论基于源码阅读与 `cargo test --release` / `cargo clippy --release --all-targets` 实测；未部署、未做 Windows 实机交互验证的部分单独标注。

## 1. 事实基线

- 源码：本轮开始时 33 个 `.rs` 文件、约 6833 行（含内联单元测试）。
- 验证：`cargo test --release --locked -q` → 48 passed, 0 failed；`cargo clippy --release --all-targets --locked -- -D warnings` → 0 warning。
- 性能基线：`script/bench.ps1` 测得 release exe `--version` 平均 78.38ms、`status` 平均 79.25ms（10 次运行，旧构建 `target/release/projectstart.exe`，2026-12-02）。
- 端口探测：从每次约 332ms 的 `netstat` 改为 `GetExtendedTcpTable` 后约 0.16ms/次。
- 部署状态：`target/release/projectstart.exe` 仍是旧构建；daemon 正托管 3 个运行中项目，替换 exe 前需经用户确认停止它们。

## 2. 本轮已确认并修复的问题

| 模块 | 问题 | 修复 |
| --- | --- | --- |
| `infrastructure/ports.rs` | 端口占用探测每次启动进程 + 解析 `netstat`，约 332ms | 改为 Win32 `GetExtendedTcpTable`，约 0.16ms/次 |
| `interfaces/cli.rs` `cmd_down` | 未知目标仍发送 `/down` 并返回 0，且按项目名停止时进程表键是 id | 先校验目标存在并返回 1；`application/projects.rs` 解析为 id 再停 |
| `domain/config.rs` `validate_with` / `log_file` | 手工编辑的 id 可带 `..\`/绝对路径导致日志写出目录；空 id 通过校验；空命令通过校验 | 禁止非法 id 字符、空 id、空白命令；日志文件名清洗并避开 Windows 保留设备名 |
| `infrastructure/zellij.rs` `raw` | KDL 原始字符串固定 `r#"..."#`，名称含 `"#` 会截断布局 | 动态选择 `#` 数量，并加单测 |
| `interfaces/gui/drop.rs` | 拖入提示显示的落点组与 `import_dropped` 过滤规则不一致 | 抽出 `target_group` 供提示与导入共用 |
| `interfaces/gui` 拆分 | `mod.rs` 拆分聚合导致单文件过大 | 依次拆出 `arrange`、`cards`、`panels`、`actions`、`drop`、`settings`、`dialogs`、`widgets` |
| `interfaces/daemon.rs` `handle` | 请求头与正文边界/限额不严谨 | 按实际头长判 431，按 `Content-Length` 截断正文，413 有界排空 |
| `interfaces/stream.rs` `handle` | 客户端断开后写线程永久阻塞在 `rx`，静默项目反复重连会积累线程 | 写线程用 500ms 超时 `recv` + 共享关闭标志，读线程退出即唤醒回收 |
| `domain/config.rs`、`application/config.rs` | daemon 端口 0/65535 导致终端端口回绕/不可用且加载不拦截 | 新增 `Config::check_daemon_port`，在 `validate_with`、`load`、`reload` 拦截并加断言 |
| `application/config.rs` `reload` | `/reload` 跳过完整字段校验，手工改坏的重复端口/非法 id/悬空组引用可进入内存配置 | `reload` 改为调用 `validate`（与保存同一套规则），失败不替换内存配置；新增单测覆盖非法 id 拒绝与合法配置重载 |
| `domain/config.rs` `validate_shape`、`application/config.rs` `load` | 启动加载只检查 daemon 端口，手工编辑的非法 id、重复端口、悬空组引用仍可进入运行配置 | 抽出 `validate_shape` 供 `load` 调用，拦截字段语义错误；仍不强制目录存在，保留示例配置首次启动与离线盘容错；新增单测 |
| `interfaces/daemon.rs` `new_token` | 控制面令牌依赖 `RandomState` + 时间/PID，不是密码学随机数 | 改用 Windows `BCryptGenRandom` 取 32 字节并输出 64 位十六进制；失败则拒绝启动，不回退弱随机；新增单测；同步 `AGENTS.md` 与 `docs/architecture.md` §6 unsafe 表 |

## 3. 未修复风险与已知限制

1. **zellij 路径含空格未实机验证**：`infrastructure/zellij.rs` 已对含空白的 exe/config 加双引号，但 `cmd.exe /k` 与 zellij 嵌套引号语义未实机验证（代码内已标 shortcut）。
2. **拖放实机链路**：用户在 Windows 实机确认可导入；本次隔离验证实测 `.exe` 与 `.lnk` 拖入后生成启动项并写入 `projectstart.toml`（`.bat` 未单独确认拖放完成）。
3. **非功能性差距**：GUI 的日志轮询/终端刷新仍是线程 + 定时器模型；未建立 GUI 渲染、日志跟随、终端吞吐的端到端对比基准。

## 4. 目标 1–2 的可行性边界

- **整体 100 倍性能**：当前可测的 CLI 端到端时间约 78–79ms，绝大部分是 Windows 进程启动与调度开销，不是项目代码计算时间；在不换调用方式（例如常驻客户端/服务化）和 OS 调度条件的前提下，项目逻辑无法把端到端耗时降低 100 倍。可证明的 100 倍级优化目前只有端口探测单项（332ms → 0.16ms）。
- **代码量砍掉 90% 且功能一个不能少**：源码当前 33 个文件约 6546 行（含 48 个测试与完整 Win32/ConPTY/egui 适配）；结构拆分只移动代码不减少行数。保留全部功能时仅删除重复/兼容层无法达到 90% 缩减；若强行压缩到约 680 行，必须削减平台适配、测试或功能，与「功能一个不能少」冲突。当前采取的路径是降低单文件认知负担（最大文件 `gui/mod.rs` 从约 2749 行降至 747 行）。

## 5. 无约束重设计草案

- **进程模型**：保留单一 `projectstart` 可执行文件；daemon 常驻并按端口单例；GUI/CLI 作为薄客户端；受管进程仍由 Job Object 管理，确保 daemon 退出全组终止。
- **分层**：维持 domain（纯模型/校验）→ application（端口 + 用例）→ infrastructure（Win32/PTY/文件/zellij）→ interfaces（CLI/daemon/GUI/stream）四层，接口层不直接 spawn 项目。
- **控制面**：HTTP JSON 加本机令牌；所有请求同一限额中间件；`/reload` 与保存分离且统一校验；补齐端口 0/65535 校验。
- **终端**：保留独立端口协议（握手 → 回放 → 实时），但使用统一连接生命周期（读/写线程任一结束即关闭并唤醒另一方），并把回放缓冲改为有界策略。
- **配置写回**：继续先校验 → `.bak` → 临时文件 rename；日志路径统一经 `Config::log_file`；避免手工配置绕过校验。
- **GUI**：把 `Jz` 状态按功能域进一步拆分但不再复制逻辑；拖入导入继续作为纯函数（已可单测），实机验证纳入发布清单。
- **性能**：以 `script/bench.ps1` 为基线，后续若追求端到端数量级提升，应改测「常驻客户端 RPC 延迟」而非每次重新启动 exe，并补 GUI 日志/终端场景指标。

## 6. 解除阻塞所需动作

1. 用户确认停止 daemon 和其托管的运行中项目后，执行 `.\script\update.ps1` 部署新构建，再用 `script/bench.ps1` 复测部署后基线。
