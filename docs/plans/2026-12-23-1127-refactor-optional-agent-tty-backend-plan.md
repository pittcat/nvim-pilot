---
title: Neovim UI Testing with an Optional agent-tty Backend - Plan
type: refactor
date: 2026-12-23
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# Neovim UI Testing with an Optional agent-tty Backend - Plan

## Goal Capsule

- **Objective** 插件作者能在无桌面的 CI 验证 Neovim 交互，也能用同一套测试定位终端显示与编辑器内部状态不一致的步骤。
- **Means** 原生 Grid 与可选 agent-tty 共用沙箱、RPC、测试步骤和离线报告，见 KTD1–KTD6。
- **Authority** 产品行为以 R1–R10 为准。沿用仓库授权、隔离和发布规则。旧多后端计划仅用于核对回归范围。
- **Delivery** 一个 PR，按 U1–U9 验收。实施者交付验证记录和迁移指南，维护者决定发布。
- **Stop** 无法证明会话归属、日志清理或核心交互时，暂停移除旧后端。独立的原生测试和诊断工作可继续。

---

## Product Contract

### Summary

把通用终端操作委托给可选的 agent-tty。插件测试从同一个 MCP 入口选择后端，Skills 按任务指导选择。离线 Trace Viewer 将失败步骤与编辑器状态、可用画面和复现记录对应起来。

### Problem Frame

当前 Pilot 同时维护 Neovim Grid、PTY、VT 解析、字体渲染和 Kitty 桌面捕获。插件作者关心的是按键是否触发、浮窗为何没关、错误发生在哪一行。仅凭画面无法回答这些问题。把两个工具完全分开又需要调用者自行管理进程、关联截图和清理录制。

### Key Decisions

- **可选集成** (session-settled: user-directed — chosen over Skills-only coordination: Pilot owns the tested Neovim session and its evidence). Governs R1, R2, R3, R9.
- **移除旧终端实现及别名** (session-settled: user-approved — chosen over long-term compatibility: avoid maintaining parallel terminal engines). Governs R8.
- **保留离线故障分析** (session-settled: user-approved — chosen over terminal playback alone: plugin failures need editor state and source locations). Governs R6, R7.

### Requirements

**后端与测试**

- R1. 不安装 agent-tty、Node 或浏览器时，原生沙箱仍能完成插件 UI 测试、Lua 调试、复现和报告导出。保留已有 live UI 授权流程。
- R2. 显式选择 `agent_tty` 可对同一个沙箱 Neovim 发送终端输入、等待、读取快照、按需截图及导出录像。逐项声明可用性，缺失时给出原因，禁止暗中换后端。
- R3. 两侧共享操作、定位、等待和断言。按窗口、Buffer、filetype、浮窗属性定位，支持焦点、模式、内容、光标及关闭后的残留检查。结果注明观测来源。
- R4. 步骤有期限和取消路径。输入结果不确定时禁止自动重发。RPC 卡住时仍允许对所属终端独立观察和显式发送一次恢复键。

**所有权与证据**

- R5. 仅操作本次授权创建的实例。创建前说明终端日志可能包含输入和屏幕内容，按既有沙箱确认流程绑定授权。退出时清理私有记录，明确报告残留。导出和持久保留另需明确选择。
- R6. 失败能追到步骤、预期与实际、来源位置、授权范围内的 Lua 事件和最小复现记录。缺少证据、顺序不明、画面与 RPC 冲突均可见。
- R7. 可离线查看失败前后帧、断言、修复前后及原始与缩减步骤。终端媒体可缺省。查看时无需运行 Neovim、MCP 或 agent-tty。

**迁移**

- R8. 删除 PTY、Kitty、内置 VT 和终端图像生成。旧参数在产生副作用前明确拒绝，列出替代路径。真实桌面像素验证退出范围。
- R9. 安装和升级后的 Skills 能按意图选择后端，并说明预检失败、权限不足和证据缺失时的处理方式。
- R10. 保住现有原生资源订阅、固定帧分页、主题查询、孤儿清理和诊断回归。CI 分开证明无外部依赖与真实集成两种环境。

### Acceptance Examples

- AE1. 在只有 Neovim 的测试环境中，经映射打开自带测试浮窗，等待焦点进入，关闭后验证窗口消失及原焦点恢复。Covers R1, R3.
- AE2. 同一用例经终端按键执行。若 RPC 已确认内容而调整尺寸后的快照丢行，报告并列展示两份证据，视觉断言不能通过。Covers R2, R4, R6.
- AE3. 故意让关闭回调报错，断网打开报告可看到失败步骤、调用位置和缩减前后映射。关闭录制时原始测试判定保持一致。Covers R6, R7.

### Scope Boundaries

只支持 Pilot 创建的 Neovim 沙箱。排除通用 shell、任意命令透传、接管用户终端、自动安装外部程序和自研播放器。只有出现新的独立产品需求时再评估这些边界。保留用户现有 Neovim 中的终端 Buffer 语义。

#### Deferred to Follow-Up Work

性能趋势、长期 Flaky 统计、跨版本回归平台及更广泛的插件集合缩减另行规划。最低支持版本的现有测试继续执行。

---

## Planning Contract

### Key Technical Decisions

- KTD1. **选择与发现**。沿用 `debug_sandbox` 的 plan/create、`ui_backend` 和 `capabilities.supports`。保留 `SandboxSpec::ui_backend` 省略时的 `temporary` 默认值。持续测试由 Skill 显式选 `persistent`。仅显式选外部后端时探测 CLI。Governs R1, R2, R9. (session-settled: user-directed — chosen over separate tool orchestration: one sandbox binds RPC and terminal evidence).
- KTD2. **进程边界**。通过受信任的可执行文件、固定子命令、分离参数及 JSON 调用 [agent-tty CLI](https://github.com/coder/agent-tty/blob/681bc58/docs/USAGE.md)。禁止拼接 shell。固定程序为已解析的 Neovim，保留私有工作目录、环境白名单、网络限制与专属监听地址。先记录私有 home 所有权，再创建会话，RPC 握手核验本次实例。外部 host PID 不作 Neovim PID 使用。Governs R2, R5.
- KTD3. **兼容性**。从发行版 0.5.0 与源码 681bc58 分别取证。按实测发布包登记支持范围，不能用 main 的命令推断发布包能力。检查退出码、JSON 结构、doctor 分项、wait 的 matched/timedOut 和产物有效性。对子进程设置总期限和输出上限。缺浏览器仅影响依赖它的能力。Governs R2, R4.
- KTD4. **帧与动作**。按 [Neovim 0.11.3 UI 协议](https://github.com/neovim/neovim/blob/v0.11.3/runtime/doc/ui.txt) 在 flush 发布完整原生帧。外部后端按需读取带序号的快照，不承诺连续刷新或捕获瞬态。RPC 查询负责语义，终端按键只走一次 CLI。显式 normal、insert 等编辑器操作保留原语义，不能当作终端按键测试。Governs R3, R4.
- KTD5. **证据关联**。以运行、实验、步骤和来源标识关联授权事件、帧及终端序号。记录操作前基线和操作后观测区间。缺少可靠时间对应时只链接媒体，不猜视频时间点。沿用[离线报告方案](03-nvim-mcp-trace-viewer.md)的归档校验和只读边界，以外部快照替换旧终端帧来源。Governs R6, R7. (session-settled: user-approved — chosen over playback alone: preserve evidence for debugging).
- KTD6. **破坏性变更**。在请求解析边界识别废弃字段并拒绝，防止反序列化忽略字段后误启默认后端。复用已有 MCP 图片读取与所有权校验。Governs R8, R10. (session-settled: user-approved — chosen over emulation of retired backends: clients must opt into the new recording boundary).

### High-Level Technical Design

```mermaid
flowchart TB
  S[Skills / MCP] --> P[debug_sandbox]
  P --> N[temporary / persistent]
  P --> A[agent_tty adapter]
  N --> G[Remote UI Grid]
  A --> T[agent-tty CLI]
  T --> V[Sandbox Neovim TUI]
  P --> R[RPC to selected Neovim]
  R --> E[Step evidence]
  G --> E
  T --> E
  E --> H[Offline Trace Viewer]
```

| 用例 | temporary | persistent | agent_tty |
| --- | --- | --- | --- |
| 单次采样 | 支持 | 支持 | 按需快照 |
| 连续 Grid、主题属性 | 不提供历史 | 支持 | 不声明 |
| 语义定位 | RPC | RPC | RPC |
| 屏幕资源 | 保持不可用 | 固定帧及订阅 | 已采样帧，按需刷新，无推送承诺 |
| 截图与视频 | 不提供 | 报告重建 Grid | 按探测结果 |
| RPC 阻塞时发恢复键 | 不承诺 | 不承诺 | 独立控制路径 |

```mermaid
sequenceDiagram
  participant P as Pilot
  participant T as agent-tty
  participant N as Neovim
  P->>T: version / doctor in private home
  P->>P: confirm plan and persist ownership
  P->>T: create fixed nvim with listener
  T->>N: launch TUI
  T-->>P: sessionId
  P->>N: verify RPC identity
  P->>T: input once and snapshot
  P->>N: read semantic state
  P->>P: correlate step and authorized artifacts
  P->>T: destroy and verify exit
```

```mermaid
stateDiagram-v2
  [*] --> Planned
  Planned --> Starting: confirmed
  Starting --> Ready: RPC verified
  Starting --> Closing: timeout or mismatch
  Ready --> Uncertain: input ack lost
  Uncertain --> Ready: explicit observation and reconciliation
  Ready --> Closing: destroy or disconnect
  Uncertain --> Closing: cancel
  Closing --> Residual: ownership or exit unclear
  Residual --> Closing: verified cleanup
  Closing --> [*]: cleaned
```

```mermaid
flowchart LR
  I{Terminal required?} -->|No| G[persistent]
  I -->|Yes| C{Core ready?}
  C -->|No| F[Explain missing dependency]
  C -->|Yes| M{Requested media available?}
  M -->|No| D[Report unavailable evidence]
  M -->|Yes| A[Confirm agent_tty]
```

```mermaid
flowchart LR
  B[Baseline] --> X[Action] --> O[Observations] --> J[Assertion]
  O --> L[Authorized frame copies]
  J --> Z[Trace archive]
  L --> Z
  Z --> W[Offline comparison]
```

### Risks and System-Wide Impact

本地 0.5.0 的一次复现实验中，80×24 调至 96×28 后稳定快照漏掉首行，RPC 仍有文本，重绘后恢复。将其作为回归夹具，复核候选发布版。若无法保证 resize 后的观测，关闭该能力并解释限制。禁止自动发送重绘键掩盖差异。

终端日志可能在 destroy 后留存。CLI 参数还可能进入进程列表。Skills 要提示使用隔离夹具，避免输入凭据。原生路径不触发外部录制。升级前完成现有运行并导出所需证据，回退时使用上一个完整二进制及匹配 Skills，禁止跨版本接管会话。

---

## Implementation Units

### U1. Establish backend acceptance fixtures

**目标与依赖** R1–R5, R10。无前置。先证明两条路径可用，保留旧实现作基线。

**文件** 新增 `tests/agent_tty_backend.rs`、`tests/fixtures/agent_tty/` 和 `docs/agent-tty.md`。复用 `tests/ui_scenarios.rs`、`tests/terminal_pty.rs` 的真实实例场景。

**方法** 固定本地浮窗和故障插件夹具，分别记录 KTD3 的发布包、平台、渲染依赖、命令结果及限制。模拟 CLI 覆盖异常包，真实 CLI 验证进程和画面。

**场景与验收**

- Covers AE1. 隐藏外部依赖后原生用例通过，确认无 CLI 调用。
- Covers AE2. 同一监听地址验证输入、快照、调整尺寸和 RPC。分别记录重绘前后观测。
- 验证截图、短录像、退出、日志清理和进程残留。只有至少一个可安装版本通过核心输入、快照、RPC 及隔离清理，才进入替换工作。

### U2. Define the optional CLI contract

**目标与依赖** R1, R2, R5, R8。依赖 U1。

**文件** `AGENTS.md`、`CLAUDE.md`、`src/server/debug/{mod,sandbox,tools}.rs`、新增 `src/server/debug/agent_tty.rs`、`tests/ui_contract.rs`、`tests/agent_tty_backend.rs`。

**方法** 两份规则明确允许 Neovim 专用适配，禁止重写终端。按 KTD1–KTD3 实现预检和能力表。plan 只做预检，清理独立探测目录。确认摘要绑定后端、版本、录制范围和环境，create 复核。U3 完成前不开放创建。

现有配置授权只覆盖部分模式。把 `agent_tty` 加入 `confirm_trusted` 与 `trust_digest` 的必验条件，即使 clean 模式也须展示日志范围并确认。原生模式的授权条件不变。

**场景与验收**

- clean 模式缺确认或摘要过期，拒绝外部创建且无会话日志。
- 假 CLI 返回外层成功、内层缺渲染器，预检准确区分文本和媒体能力。
- 缺程序、未知协议、超量输出、非法 JSON 和计划后换版本均不启动目标。
- schema 测试验证枚举和错误可发现，真实版本的兼容性由 U1 证明。

### U3. Own the session lifecycle

**目标与依赖** R2, R4, R5, R10。依赖 U2。

**文件** `src/server/debug/{agent_tty,sandbox,session,recovery}.rs`、`tests/sandbox_lifecycle.rs`、`tests/agent_tty_backend.rs`。

**方法** 按 KTD2 将独立 home、返回的会话 ID 和 RPC 实例绑定至实验所有者。创建响应丢失时仅在该私有 home 内核对记录，禁止再次创建。正常退出、取消、TTL、断连和重启恢复共用幂等清理。先完成获准导出，再销毁并核验进程，最后删除受控目录。保留现有孤儿复核机制。

**场景与验收**

- 并发两个实验，跨会话访问失败，销毁一个不影响另一个。
- 创建超时、RPC 地址被占用、host 崩溃和重复销毁均可追踪，未核实身份时不得终止陌生进程。
- 模拟目录替换及清理失败，报告残留且不越界删除。重启后 list_orphans 只读，cleanup_orphan 仅回收已核实且无活动进程的目录，绝不杀进程。进程级测试核验日志及子进程，单元测试只验证状态转换。

### U4. Route actions and observations

**目标与依赖** R2–R4, R10。依赖 U3。

**文件** `src/server/debug/{agent_tty,replay,tools}.rs`、`src/neovim/ui/{grid,history,stream}.rs`、`src/server/{resources,subscriptions}.rs`、`tests/{ui_protocol,ui_regions,resource_subscriptions,agent_tty_backend}.rs`。

**方法** 按 KTD4 复用现有步骤。区分按键序列与字面文本，预检不支持的模式。外部 wait 后核对实际快照及序号。独立观察不等待 run 锁，恢复键沿用白名单并串行化写入。只向历史发布已核实的采样帧。

**场景与验收**

- Covers AE2. 稳定但内容错误的快照不能满足文本断言。测试宽字符、重复内容、过期序号和超时。
- 输入确认丢失后返回 uncertain，显式恢复一次，确认无重复输入。
- RPC 阻塞时仍可读画面及恢复。原生订阅和分页跨刷新保持一致，外部不支持的连续订阅明确失败。
- 协议测试锁定字段，真实实例证明输入与恢复路径独立。

### U5. Capture external media safely

**目标与依赖** R2, R5–R7。依赖 U4。

**文件** `src/server/debug/{agent_tty,artifacts,tools}.rs`、`src/server/hybrid_router.rs`、新增 `tests/agent_tty_media.rs`。

**方法** capture/read_image 复用 PNG 校验与会话预算。新增受控录像导出动作，仅允许已授权实验导出 WebM 到受控目录。返回有期限的产物引用，获准持久报告在清理前复制。验证常规文件、归属、大小和格式，拒绝符号链接和越界路径。仅记录脱敏元数据。

**场景与验收**

- 真实截图可读，短录像可播放，记录源序号或可证明的范围。模拟结果不能替代真实媒体验收。
- 未授权、过期、跨会话、超限和损坏产物均拒绝读取。
- 单独请求媒体失败返回明确错误，附加采集失败保留原断言结果和证据缺口。

### U6. Add semantic checks and failure context

**目标与依赖** R1, R3, R6。依赖 U1，跨后端验证依赖 U4。

**文件** `src/server/debug/{replay,snapshot,timeline,recording}.rs`、`src/server/{diagnosis,reduction}.rs`、`tests/{ui_scenarios,debug_replay,debug_timeline}.rs`、`tests/accept_diagnostics.py`、`tests/accept_reduction.py`。

**方法** 扩展现有 query、wait、assert 和 keys 步骤，共用只读定位条件。动作前复核目标和焦点，零匹配按期限等待，多匹配返回候选。等待使用剩余期限，禁止重做动作。关联已有 Lua 调用、源码定位、错误和缩减试验 ID，只有明确关联时才展示调用边。

**场景与验收**

- Covers AE1. 异步创建、同名多窗、焦点变化及窗口关闭后句柄失效均有明确结果。
- 故意残留 Buffer 或模式不符时报告差异。原生属性断言与终端文本断言不混用。
- Covers AE3. 断言失败能在原始和缩减记录间定位。未授权变量不进入报告，事件缺口不推导因果。
- RPC 测试验证语义，双后端用例对比断言结果，允许帧号和耗时不同。

### U7. Export correlated traces

**目标与依赖** R1, R5–R7。依赖 U5, U6，原生报告运行不依赖媒体。

**文件** `src/server/debug/{tools,recording,replay}.rs`、新增 `src/trace/mod.rs`、`viewer/index.html`、`viewer/src/main.ts`、`tests/accept_trace_viewer.py`，更新 `src/main.rs`、`Cargo.toml` 及发布打包配置。

**方法** 复用[原设计的录制、归档、浏览和对比验收](03-nvim-mcp-trace-viewer.md)，沿用其 V01–V24。按 KTD5 加入来源、序号区间、缺失原因和可选本地媒体。显式授权后在步骤边界复制帧，撤权即停止并清理未发布副本。发布前提示已导出的副本无法撤回。默认打开首个失败，支持键盘逐步浏览和修复前后对照。

既有报告的资源白名单只允许 PNG。录像单独作为同目录附件交付，报告用纯文本展示经校验的相对文件名、步骤和可核验时间范围，不加载视频或放宽页面权限。

**场景与验收**

- Covers AE3. 断网打开导出包，查看前后 Grid、Lua 来源、断言和缩减映射，无外部请求。
- 无媒体、帧已淘汰、时间未对齐时显示缺口，不借用相邻步骤画面。
- 恶意文本、目录穿越、损坏归档及撤权竞态不能执行脚本、读取外部文件或发布未授权内容。
- 浏览器验收验证离线交互，归档测试独立验证数据完整性及原始判定。

### U8. Retire legacy backends and migrate CI

**目标与依赖** R1, R2, R4, R8, R10。依赖 U3–U7 验收，和 U9 同步交付。

**文件** `src/server/debug/terminal/`、`src/vt100/`、`src/lib.rs`、`src/server/debug/{sandbox,session,replay,tools,mod,experiment_tests}.rs`、`src/server/{tools,hybrid_router,subscriptions}.rs`、`src/neovim/ui/`、`Cargo.toml`、`Cargo.lock`、`NOTICE`、`.github/workflows/CI.yaml`、`tests/workflow_checks.sh`、`tests/ui_contract.rs`。

**方法** 先迁移 `tests/{terminal_pty,terminal_png,desktop_capture,desktop_terminal}.rs` 中可复用的行为测试，再删专属实现和用例。逐项查找混合测试中的旧路径，尤其是 `tests/ui_stress.rs` 和 `tests/live_debug_eval.py`。替换 CI 的终端和 X11 作业及汇总依赖。清理 portable-pty、vte、字体依赖和对应归属说明，保留 Grid 用的 Unicode 依赖和图片验证用的 png。

| 旧调用 | 迁移目标 |
| --- | --- |
| 省略后端或 temporary | 原行为 |
| persistent | 原生持续 UI 测试 |
| pty、terminal | 显式选 agent_tty 并重新确认 |
| kitty、desktop、real_terminal | 可改测终端渲染，真实桌面截图无等价替代 |
| terminal 选择字段 | 改用 ui_backend |
| terminal_input、terminal_resize | 新后端的 input、resize，按能力启用 |
| observe_terminal、recover | 新后端保留受控操作 |
| capture、read_image | U5 的会话产物 |

**场景与验收**

- 按表逐条验证 schema、请求解析与迁移提示，旧选择字段和新后端同时出现也拒绝。
- 删除后重跑原生、外部及混合套件。工作流静态检查验证依赖闭合，实际 CI 分别证明两种环境可用。
- 核对裁剪后没有旧运行入口、无效资产或悬空许可引用。保留历史计划和第三方测试夹具。

### U9. Ship Skills and migration guidance

**目标与依赖** R1, R2, R5, R8–R10。与 U2–U8 的接口变更同步修改，最终按 U8 核对。

**文件** `skills/shared/ui-automation.md`、`skills/{nvim-pilot,nvim-debug,nvim-plugin-dev,nvim-theme-dev,nvim-config-fix}/SKILL.md`、`src/skills/catalog.rs`、`tests/{skills_catalog,skills_cli,skills_install}.rs`、`README.md`、`docs/{tools,agent-tty,development,release}.md`。

**方法** 修正共享说明中遗漏的主题 Skill。入口负责选型，插件开发展示同一夹具的两种运行方式，调试说明恢复与证据缺口，主题开发优先 persistent，配置修复保持原授权范围。新引用资产同步注册和测试。迁移表单列在新后端指南，与更名迁移分开。

**场景与验收**

- 隔离目录全新安装和从旧包强制升级，五份共享引用都可解析，旧示例已替换。
- 用安装后的 Skill 完成原生浮窗、外部截图和失败 trace。缺 CLI、缺渲染器、拒绝录制时准确解释可用范围。
- 安装测试验证文件，实际 MCP 调用验证示例。核对主题颜色仍来自原生帧，配置修复不会自动开启终端。

---

## Verification Contract

以下为实施阶段验收。使用仓库固定的 Nix 环境，保留 Neovim 0.11.3 最低版本验证。

| 验收 | 范围 | 通过条件 |
| --- | --- | --- |
| 原生隔离 | U1, U4, U6, U7 | 无 agent-tty、桌面及浏览器运行时依赖，AE1 与报告生成通过 |
| 外部集成 | U1–U5 | 固定发布版运行 AE2、恢复、截图和录像，记录平台及可选依赖，必测任务不能以跳过代替 |
| 故障复现 | U6, U7 | 诊断、缩减与 Viewer 验收脚本覆盖 AE3，留存脱敏报告 |
| 全量回归 | U1–U9 | `./scripts/run-test.sh -- --show-output`、`pre-commit run --all-files` 及全目标 Clippy 无告警 |
| 工作流与发布 | U8 | `bash tests/workflow_checks.sh`、`bash tests/release_checks.sh`、`bash tests/install_migration.sh` 通过 |
| 安装与升级 | U9 | `bash scripts/check-skills-package.sh` 通过，核对 Cargo/Nix 包和安装后的成功、失败路径 |

实施完成后按 `AGENTS.md` 强制重装锁定版本二进制，并覆盖所有已安装目录的 bundled Skills。记录未验证平台、可用版本、能力限制和遗留进程检查结果。发布遵循 `docs/release.md`。

---

## Definition of Done

- U1–U5 有原生和外部真实实例证据，已验证不确定输入、授权边界及异常退出。每项对外声明的能力都有通过记录。
- U6–U7 的故障夹具能从失败操作追到可用的源码及复现证据，报告可离线打开。
- U8 的迁移表与最终工具 schema、依赖和 CI 一致，U9 的五个角色通过安装及升级验证。
- 删除试验代码、未用依赖和临时录制。核对用户已有实例及其他会话未受影响。
