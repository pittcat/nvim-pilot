---
title: "Pilot 2 - Agent Plugin Development - Plan"
type: feat
date: 2026-12-27
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# Pilot 2 - Agent Plugin Development - Plan

[2026-12-27 联合复核与未验收项](../reports/2026-12-27-pilot-integration.md)

## Goal Capsule

- **Objective** Agent 修改插件后可以确认本轮代码实际生效、交互状态保持，失败时能定位到对应操作和画面。
- **Means** 由 Pilot 持有沙箱，Forge 提供项目描述，Cockpit 独占受管重载（KTD1–KTD5）。
- **Authority** 以本计划的 R 编号约束产品行为，KTD 编号约束实现。沿用 `AGENTS.md` 和 `docs/release.md` 的兼容及发布规则。
- **Execution profile** 本计划按一个 PR 组织，开发者交付实现与验证记录，维护者决定合并和发布。
- **Stop** 授权失效、目标归属不清或写入结果未知时停止后续写操作。

[1 · 工程整合](2026-12-27-0123-refactor-forge-cockpit-integration-plan.md) · [2 · Agent 开发流程](2026-12-27-0123-feat-agent-plugin-development-plan.md) · [3 · 联调与验收](2026-12-27-0123-test-cockpit-integration-reliability-plan.md)

---

## Product Contract

### Summary

为生成工程和存量项目提供同一套开发流程。把源码变更、重载结果、资源变化与指定 UI 帧关联到一次可核查的操作。

### Problem Frame

原 Cockpit 的 `docs/reports/pilot-p01-p02.md` 用沙箱内保存触发 BufWritePost。Agent 直接写盘没有这个事件。Pilot 通用重载也无法自行清理受管目标的旧闭包。仅看到旧画面仍可用会掩盖加载失败。

### Requirements

**工程与授权**

- R1. Forge 生成可选开发配置，既有项目可预览接入，普通用户运行插件无需 Pilot。
- R2. MCP 只对明确授权的项目执行有界工程操作，沙箱内操作必须属于当前会话和实验。
- R3. 创建沙箱时可显式加载内置 Cockpit，保持实验不可被工作实例发现。

**迭代与证据**

- R4. Agent 完成一批外部修改后仅提交一次受管重载，沙箱内保存另有独立监听模式。
- R5. 成功须同时确认本轮终态、预期版本标记、受管资源与交互断言。恢复旧版应报告本轮失败。
- R6. CLI、MCP 与已安装 Skills 对失败、超时及下一步给出一致解释。
- R7. 能在离线 Viewer 对照操作、事件与指定帧，证据缺口必须可见。

### Scope Boundaries

首版只控制本会话沙箱。工作实例保持既有权限。无全盘文件监听，批次提交可避免多文件半成品。保留 `docs/agent-tty.md` 的可选终端后端，常规验收使用 persistent Grid。发布操作只保留原有 CLI 路径。

---

## Planning Contract

### Key Technical Decisions

- KTD1. **配置归属**。新 `nvim-pilot.toml` 只保存开发目标、模块白名单、触发模式和测试选择。`.nvim-forge.json` 继续保存生成来源，Lux 清单负责依赖。歧义、未知字段及逃逸路径在写前拒绝。
- KTD2. **执行授权**。工程操作先返回规范根、参数、读写范围、网络和执行风险摘要。执行时校验会话、确认摘要与实际计划。运行测试也会执行项目代码。项目文件不能授予权限。沿用 `src/server/debug/sandbox.rs` 的实验信任边界。
- KTD3. **分离启动**。`lua/nvim-pilot/init.lua` 遇到 `NVIM_PILOT_DISABLE` 会跳过实例注册。实验启动脚本只加载内置子模块，按实际副本解析目标并显式加载锁定依赖。保持禁用标记，拒绝重复 setup。
- KTD4. **单一执行者**。默认 Agent 模式关闭 watch，完成批次后显式 reload。编辑器模式仅由 BufWritePost 驱动。受管目标拒绝 Pilot 通用 reload，未受管目标才可使用通用路径。copy 模式要验证宿主修改必须重建副本。
- KTD5. **关联与去重**。按会话、实验、目标和请求 ID 串行登记操作，绑定批次摘要与前置 run。相同请求查原记录，冲突请求拒绝。记录过期或丢失时返回未知，禁止重放。操作记录连接 Cockpit run_id、generation、revision、事件 seq 区间与 Pilot frame_id，两个 generation 分开存储。
- KTD6. **证据最小化**。仅投影允许的字段，排除原始配置、绝对根路径、键入内容及环境。扩展正式 Trace schema、校验器和 Viewer，保持旧包可读。缺少授权时只返回有界结果，禁止私自改写归档。

### High-Level Technical Design

| 能力 | 所属入口 | 消费者得到的结果 |
|---|---|---|
| 工程发现 | 计划新增 project 工具 | 模板、能力、配置诊断 |
| 生成与验证 | project 的 plan / apply | 确认范围及 Forge v1 结果 |
| 实验生命周期 | debug_sandbox | 实验标识、目标、触发模式 |
| 状态查询 | 计划新增 cockpit 工具 | status、run、events、resources |
| 单轮迭代 | cockpit 的 iterate | 请求 ID、终态、证据引用 |
| 离线复查 | debug_trace_record 与 Viewer | 已授权记录及缺口 |

**操作顺序**　检查目标与基线 → Agent 完成写入 → 记录请求 → 一次 reload → 按 run 查询 → 资源对照 → 等待新帧 → 同帧断言 → 独立冷启动复核。

| 状态 | 可观察含义 | 下一步 |
|---|---|---|
| ok | 新代加载完成 | 继续检查业务标记和 UI |
| precheck_failed | 预检查未通过 | 核对旧版本，修复后提交新批次 |
| recovered | 恢复代使用旧 revision | 标明新代码未生效 |
| restart_required | 自动重载停用 | 保全证据后重建 |
| unknown | 无法确认提交结果 | 只读核对记录，仍不确定则新建实验 |

### System-Wide Impact

依赖计划 1 的 CLI 桥、内置模块和资源包。会话持有者管理实验，Python 无权自行连接用户实例。短命 CLI 只管理自身创建的开发会话或读取报告，不能用另一个 MCP 会话的实验 ID 接管它。

---

## Implementation Units

### U1. Project configuration

- **Goal** 让模板声明真实可管理的目标。
- **Requirements** R1、KTD1
- **Dependencies** 计划 1 U2、U3
- **Files** `forge/src/nvim_forge/config.py`、`forge/src/nvim_forge/templates/`、`forge/src/nvim_forge/workflows/scaffold.py`、`forge/tests/templates/test_cockpit.py`
- **Approach** 先为 basic 添加显式选择的 managed 变体，生成 setup、snapshot、teardown 和 scope 示例。其余模板沿用能力矩阵，library 保持纯 Lua。
- **Test scenarios**
  - 生成 basic 后可保留选中项，普通 setup 仍能独立运行。
  - 旧工程 init 只预览缺项，冲突不覆盖。
  - library 请求 managed 时说明不支持且不落盘。
- **Verification** 模板测试验证生成内容，实际运行由 U3 覆盖。

### U2. Expose project actions

- **Goal** 允许 Agent 安全地创建、测试和验证项目。
- **Requirements** R1、R2、R6、KTD2
- **Dependencies** U1、计划 1 U4
- **Files** `src/server/tools.rs`、`src/server/forge.rs`、`src/forge.rs`、`tests/forge_mcp.rs`、`docs/tools.md`
- **Approach** 复用 CLI 进程桥，限定 templates、doctor、new、init、sync、test、verify。只读发现与执行项目代码分开，禁用任意 shell 和发布。维护工具组过滤。
- **Test scenarios**
  - 授权新目录生成与 CLI 对照，文件及诊断一致。
  - 变更目标软链接、计划参数或会话后确认失效，目录保持不变。
  - 诊断工具组直接调用写操作也被拒绝。
- **Verification** 真实 MCP 验证授权边界与响应，模板效果交计划 3。

### U3. Bootstrap experiments

- **Goal** 提供原生受管沙箱启动和销毁。
- **Requirements** R2、R3、KTD2、KTD3
- **Dependencies** U1、计划 1 U5
- **Files** `src/server/debug/sandbox.rs`、`src/server/debug/tools.rs`、`lua/nvim-pilot/cockpit/init.lua`、`src/server/debug/experiment_tests.rs`、`tests/sandbox_lifecycle.rs`
- **Approach** 将资源包身份、配置、目标和来源模式纳入既有 plan。创建后报告目标实际根的脱敏标识与能力。失败时 shutdown 并回收实验。
- **Test scenarios**
  - link 和 copy 的目标各自指向正确文件，实例列表无实验 PID。
  - 缺 Rx 或 Neovim 版本低时受管创建失败，普通实验仍可用。
  - 启动中断、TTL 到期或 destroy 后无本次残留。
- **Verification** 生命周期测试覆盖进程，业务帧由 U4 验证。

### U4. Verify iterations

- **Goal** 一次操作核对重载和可见行为。
- **Requirements** R4–R6、KTD4、KTD5
- **Dependencies** U3
- **Files** `src/main.rs`、`tests/server_cli.rs`、`src/server/debug/cockpit.rs`、`src/server/debug/mod.rs`、`lua/nvim-pilot/cockpit/reload.lua`、`lua/nvim-pilot/cockpit/runs.lua`、`tests/cockpit_iteration.rs`
- **Approach** 为 CLI 增加显式受管 dev 模式，由 Rust 持有本次实验直到退出，默认 dev 延续计划 1 的终端转发。CLI 与 MCP 共用判定器。从 status.targets 读取 last_run_id。基于 runs.get 的准确记录，在有限期限内等候本轮结果。记录资源差异后按同一帧做断言，未声明 UI 的目标必须提供业务探针。
- **Test scenarios**
  - 外部两文件修改后 run 只增加一次，旧帧同名文本不能满足新标记。
  - 受管 CLI 和 MCP 分别运行同一场景，业务判定一致，退出后各自只清理本会话。
  - 同 ID 重发或响应丢失后查询，计数不增加。
  - 旧 revision 恢复时即使画面可用也判失败。
  - 目标忙或并发提交过期基线时拒绝覆盖。
- **Verification** 对照计划 3 的 CP01–CP14，核查画面及独立资源清单。

### U5. Correlate trace evidence

- **Goal** 在离线报告中追踪同一轮操作。
- **Requirements** R7、KTD5、KTD6
- **Dependencies** U4
- **Files** `src/trace/mod.rs`、`src/trace/recorder.rs`、`src/trace/redact.rs`、`viewer/src/main.ts`、`tests/debug_trace_record.rs`、`tests/accept_trace_viewer.py`
- **Approach** 新增有版本的关联记录，无明确关联就显示缺口。只在原有录制授权范围内展示，校验跨实验引用。
- **Test scenarios**
  - 旧归档原样读取，新包可从失败操作定位到准确帧。
  - 冻结、淘汰及无帧情况显示缺口，禁止按时间猜测。
  - 伪造引用被拒，敏感哨兵在导出及 Viewer 中均不可见。
- **Verification** 归档往返和实际查看器均核对，未采集文本不能恢复。

### U6. Teach installed workflows

- **Goal** 让 Agent 从已安装说明完成一轮开发。
- **Requirements** R4–R7
- **Dependencies** U2、U4、U5
- **Files** `skills/nvim-plugin-dev/SKILL.md`、`skills/nvim-pilot/SKILL.md`、`skills/nvim-debug/SKILL.md`、`skills/nvim-forge/SKILL.md`、`skills/shared/ui-automation.md`、`src/skills/catalog.rs`、`tests/skills_cli.rs`、`tests/plugin_dev_eval.py`、`docs/development.md`
- **Approach** 在现有 Skill 中统一发现、选择触发方式、失败分流和清理。补充 CLI 自有 dev 会话与 MCP 会话示例。
- **Test scenarios**
  - 全新安装后用示例完成模板生成、外部改动、热验证和干净重验。
  - 升级后模拟旧服务无能力、恢复旧版及授权拒绝，均无越权重试。
- **Verification** 从隔离安装目录执行示例，检查引用解析及真实状态变化。

---

## Verification Contract

U1 运行 Forge 模板 pytest。U2–U5 用 `scripts/run-test.sh` 覆盖新增 Rust 集成测试，结合 `tests/accept_trace_viewer.py` 核对离线证据。U6 用 `scripts/check-skills-package.sh` 与安装后行为评价。对新工具同时检查发现结果、参数、结构化响应和受限工具组。

每个功能合入前先执行计划 3 对应场景，可先按矩阵手工取证。缺少持久 UI 或信任确认时记录 blocked，不能用 mock 充当联合验收。

---

## Definition of Done

U1–U6 在同一候选版本验证。报告至少包含一次外部批量编辑生效、一次失败恢复、一次拒绝和一次冷启动对照。若新适配层异常，禁用新入口，保留原沙箱与 CLI。
逐项附上 U 编号对应的验证证据，标明未执行项，移除试验代码、临时目录及本次创建的子进程。
