---
title: nvim-forge and nvim-mcp Agent E2E Repairs - Plan
type: fix
date: 2026-12-17
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
origin: reports/AGENT_E2E_REPORT.md
---

# nvim-forge and nvim-mcp Agent E2E Repairs - Plan

## Goal Capsule

**目标**　让开发者用项目锁定的依赖复现并修复插件故障，能核实测试究竟跑了什么、调试资源是否收干净，以及消费者能否安装和卸载交付版。

**方案**　Forge 先补齐回退、交付和验收流程。MCP 修复运行器兼容与沙箱生命周期。最后用同一项目对照新旧服务端（KTD1–KTD4）。

**交付**　计划只保存在 Forge。后续实现按仓库及发布依赖拆为三个 PR，由各仓库维护者合并，Forge 验收方负责最后联测。路径相对各组仓库根目录。

**依据与停止条件**　遵守各仓库 AGENTS.md。以[试跑报告](../../reports/AGENT_E2E_REPORT.md)界定现象，以对应版本源码和可复现实验判定根因。无法确认执行授权、依赖来源或资源归属时停止对应操作，保留脱敏证据并标记未验证。

---

## Product Contract

### Summary

覆盖报告全部 P1、P2、P3。先让旧版用户安全完成开发，再验证新版 MCP 可以直接跑项目测试并处理异常中断。

### Problem Frame

2026-12-17 的 Linux / Claude Code headless / tui 试跑中，12 项有 10 项通过。G2 缺少第一次修改前的基线。G9 的按键和屏幕重放成功，但三次 mini 测试被拒绝，失败和重启后还需人工清理。交付版原生与 Forge 各 24/24，无法据此推断 MCP 测试通过。原临时证据已清理，需重新采集。

### Requirements

**调试与资源**

- R1. P1-1　新版 MCP 能用项目固定的 mini.nvim v0.18.0 执行真实套件，保留旧版可信文件支持，拒绝未知内容。
- R2. P1-1　旧版拒绝运行时，Agent 能回退到原生和 Forge 验证，独立记录 MCP 缺口。
- R3. P1-2　输入变化导致确认失效时不创建资源。已启动后失败或取消的资源须回收，失败须可定位。
- R4. P1-3　重启后能识别并安全清理本工具失效的沙箱目录，不影响其他会话、工作实例和用户文件。

**交付与验收**

- R5. P2-1　生成项目明确何时生成、提交和检查 doc/tags。
- R6. P2-2　构建者能预判根 rockspec 与 dist/ 的变化，保留已有用户内容。
- R7. P2-3　用户选用 tui 前知道 Git-only 限制，交付时能区分构建、安装验证和发布资格。
- R8. P2-4　自写 headless 验证在成功、异常和超时后均有明确结论及资源核查。
- R9. P3　验收方在首次编辑前冻结生成基线，隔离各阶段环境，用真实 Neovim 验证消费者路径。

### Scope Boundaries

保留现有模板依赖、默认构建输出和只读检查语义。不引入任意哈希豁免、全机清扫、自动信任、真实发布或客户端 Bash 内部改造。旧目录没有可信记录时仅提供人工核查指引。外部进程归属无法证明时宁可报告残留。此次结果仅覆盖实测组合。

---

## Planning Contract

### Key Technical Decisions

- KTD1. **分开两个 mini 来源。** Forge 基线 `379c213` 的 `tests/e2e/test_tui_mcp_debug.py` 用 `_prepare_mini_upstream` 另取 `40384662369322a4f7dfa9323f91e8b0b17b33f0`。MCP 基线 `pittcat/nvim-mcp@5a32a03` 的 `src/server/debug/tests.rs` 只接受单一 BLAKE3。保留这个对照组，新增实际 Lux 文件组。只扩充经审核的内置摘要集合，避免项目自证可信。
- KTD2. **分开拒绝创建与启动后失败。** 上游 `src/server/debug/tools.rs` 在分配实验号和调用 `create_resolved_with_session` 之前就会返回 `confirmation_required`。报告证明时间上相邻，尚不能证明 TTL 错配启动了进程。先按请求追踪，再修实证路径。
- KTD3. **跨重启只回收已失效资源。** 保留 `session.rs` 的会话内句柄和 TTL。新增用户私有的沙箱父目录、每次创建的随机标识和最小所有权记录。恢复操作不重新加载插件，不复用旧会话授权。目录名前缀和 PID 单独都不构成删除依据。
- KTD4. **保持交付兼容。** `src/nvim_forge/workflows/checks.py` 已提示生成 tags。`workflows/build.py` 的 `generate_rockspec` 成功时会留下新根文件，异常时有恢复逻辑。先规范交付副本和文档，避免默认变更破坏已有测试或误删用户文件。

### High-Level Technical Design

**职责与证据流**　Agent 读取 Forge 规则 → MCP 返回实验与运行记录 → 验收方对照原生及 Forge 结果。每个结果单列来源、版本、用例清单、退出状态和清理证据。

**信任协议**　固定输入 → plan → 人工确认 → create 复算 → 同会话操作 → destroy。只要输入变化就回到 plan，重新确认。

| 状态或触发条件 | 唯一责任方 | 可观察结果 |
|---|---|---|
| 摘要不符 | MCP 工具入口 | 拒绝，无新增 PID 或目录 |
| 启动中失败 | Pending | 清理报告或取消后的外部资源核查 |
| 已注册 | DebugSession | 对应实验可操作，超时或销毁后检查资源 |
| 服务异常退出 | 下次服务的恢复操作 | 列出候选与不可处理原因 |
| 归属、存活或路径不确定 | 操作者 | 保留原物，记录未解决项 |
| 已核实失效并获确认 | 恢复操作 | 逐项报告结果，重复操作无副作用 |

**运行器判定**　缺文件 → `runner_missing`。未知摘要 → `runner_invalid`。可信文件 → 检查实际执行、完整性和失败明细。只有完整且符合预期的非空结果可计通过。

---

## Implementation Units

### PR1: nvim-forge

Waits on: 无。兼容现有 0.7.2，可独立交付。

### U1. MCP fallback and trust

**目标与依赖**　R2–R4，无前置。把已有回退说明变成可直接执行的调试规则。

**文件**　`skills/nvim-forge/SKILL.md`、`skills/nvim-forge/references/mcp-integration.md`、`docs/compatibility/nvim-mcp.md`、`src/nvim_forge/templates/{basic,library,tui,rpc,agent}/files/rule_debugging.md.j2`。用 `tests/unit/test_manifest_render.py` 和 `tests/integration/test_skill_real.py` 检查渲染与安装，真实调用留给 U8。

**做法**

1. 复用同一组有效输入，包括有序 plugin_dirs、copy、网络、配置、启动超时和 ttl_ms。create 仅变更 action 并附加确认与原摘要。拒绝时展示新计划，禁止盲重试。
2. 按 KTD1 区分项目锁定版与对照版。将 Lux 的 src 布置为临时 lua/ 运行时目录，保留文件字节。拒绝时记录错误，运行 `scripts/test.lua` 和 `nvim-forge test`，另列沙箱重放结果。
3. 创建后在实验外保存会话、实验号、PID、私有路径和时间。同会话在所有出口 destroy，核对两个 cleanup 字段和 list。重启后先核对会话，旧版用记录核查进程身份和目录归属，人工确认后仅清理对应残留。

**验收场景**

- 五种模板和安装后的 Skill 均指明 TTL 一致及回退条件，`--no-mcp` 下原生路径可独立完成。
- `runner_invalid` 后原生通过仍标记 MCP 未验证。用例自身失败必须保留失败。
- 空 list 或 `unknown experiment` 仍核对目录。新会话同名实验不得被旧记录销毁。

### U2. Release conventions

**目标与依赖**　R5–R7，无前置。统一选型、开发和发布说明。

**文件**　`docs/release.md`、`skills/nvim-forge/references/{development,templates,release}.md`、上述五个模板的 `files/{readme,agents}.md.j2`。用 `tests/unit/test_checks_workflows.py` 验证只读检查，`tests/integration/test_build_release_real.py` 验证实际文件，`tests/unit/test_publish_workflow.py` 验证发布判定。

**做法**　按 KTD4 在帮助变更后运行 `nvim-forge docs`，审阅并随帮助提交 `doc/tags`，再执行 `docs --check`。交付构建使用隔离副本，记录构建前文件状态，只从 dist/ 收集产物。根生成物默认不纳入交付提交，禁止批量删除或忽略所有 rockspec。

**验收场景**

- 干净副本缺 tags 或内容过期时分别报 `helptags_missing`、`helptags_outdated`，检查不写文件。生成提交后全新检出通过。
- 根文件原先不存在时验证成功后出现，失败后无新残留。预置自定义文件在成功及失败后逐字节一致，符号链接目标不变。
- tui 构建成功时核对 `luarocks_publishable: false`、请求安装验证后 skipped 和 dry-run 的 LuaRocks blocked。单列 OWNER 提示，替换占位符仍不解除 Git-only 限制。
- 对照无 Git-only 运行时依赖的模板，确保安装验证真实执行。

### U3. Safe headless checks

**目标与依赖**　R8，无前置。让 Agent 自写验证在错误路径也能结束。

**文件**　U1 的五份调试规则、`skills/nvim-forge/references/testing.md`、新增 `tests/integration/test_headless_validation.py`。用真实子进程检查退出行为，客户端超时另在 U4 核查。

**做法**　给出统一 Lua 入口，保护脚本加载和执行，错误输出到 stderr 后 `cquit 1`，成功后 `qa!`。外层以独立进程组、显式 argv、cwd、env 和超时启动。超时后先终止本组，再限时强制结束并等待回收，最后清理本次临时目录。

**验收场景**

- 正常脚本返回零，加载错误与断言错误均及时非零退出并保留错误位置。
- 阻塞脚本带子进程时超时返回失败，无本组残留，旁路 Neovim 仍存活。

### U4. Acceptance controls

**目标与依赖**　R5–R9，依赖 U1–U3。让验收方在 Agent 开始编辑前掌握原始状态。

**文件**　`docs/development/2026-12-17-1947-test-agent-plugin-e2e-plan.md`、`tests/integration/test_templates_real.py`、`tests/integration/test_isolated_consumer.py`（新增）。自动化覆盖隔离安装，任务卡交接需真实客户端复验。

**做法**　把 A 拆为生成与开发两次交接。验收方先保存树和锁文件摘要、工具版本、smoke、dev、全套测试原始输出，再放行编辑。每阶段以子进程单独传入 HOME/XDG，保存必要工具解析结果。仅在一次性缓冲区使用 `:edit!`，用实际 rtp 和 `require` 判断模块。

在原计划 G9 中新增项目锁定版套件的独立判据，按本文 Verification Contract 区分旧版回退与完整通过。保留原计划的任务编号，跨文档引用时使用阶段名，避免把原计划的 U4 故障注入与本文 U4 验收流程混淆。

**验收场景**

- 未留基线或已编辑时阻断 G2，重建新项目，禁止用修改后快照补签。
- 消费环境无 Forge、uv、lx，安装本地标签与 morph.nvim v0.2.4 后验证帮助、跳转、筛选和无效配置保留。卸载后新进程中命令和模块均不可用。
- 消费阶段异常后回到开发环境，lx 和 StyLua 仍可解析。模拟超时后核查包装进程、子进程与临时目录。

### PR2: nvim-mcp

Waits on: 无。上游 Rust 仓库有独立的发布流程，以下路径均相对 `pittcat/nvim-mcp`。先核对实际运行二进制与源码提交，版本号 0.7.2 本身不足以确认两者一致。

### U5. Trusted mini versions

**目标与依赖**　R1，无前置。用真实项目文件补足可信版本覆盖。

**文件**　`src/server/debug/tests.rs`、`src/server/lua/debug/mini_runner.lua`、`src/server/debug/experiment_tests.rs`、`docs/tools/debug_run_tests.md`。保留 `src/testdata/debug/plugins/mini-test-upstream/lua/mini/test.lua`，新增同级插件 `mini-test-v018` 的真实夹具和来源说明。摘要单测验证身份，实验测试验证实际事件流。

**做法**

1. 先固定 v0.18.0 标签对应提交，核对来源、许可和 Lux 安装文件。独立计算 BLAKE3，记录提交、相对路径和摘要。若安装字节不同，追查转换原因，禁止直接采信现场摘要。
2. 将 `MINI_UPSTREAM_BLAKE3` 的单值判断改为版本与摘要的有限映射。校验运行时实际选中的文件，确保测试子进程使用同一已核验副本，拒绝路径替换。诊断中区分缺失、内容不符和运行失败。
3. 对照 `mini_runner.lua` 的事件、用例定位和计数。仅在真实夹具暴露 API 差异时做版本适配，保持现有结果字段与分页语义。

**验收场景**

- 两个可信版本分别跑正常套件与注入失败套件，核对完整性、总数、失败名、退出码和分页。文件、单例和位置选择仍生效。
- 缺失、简化桩、修改一个字节、同名文件遮蔽和校验后替换均不能执行未核验内容。
- 空套件、全跳过、超时和事件流中断均不得误报成功。

### U6. Sandbox failure ownership

**目标与依赖**　R3，无前置。确认进程来源后修复真正的泄漏路径。

**文件**　`src/server/debug/{tools,sandbox,session,experiment_tests}.rs`、`src/neovim/discovery.rs`（核查连接来源）、新增 `tests/sandbox_lifecycle.rs`。工具级断言验证拒绝顺序，独立 stdio 测试观察进程和磁盘。

**做法**

1. 在隔离临时根中记录服务启动前、自动连接后、plan 后、create 返回后和断连后的进程树、启动时间及目录差集。比较无并发与已有实验两组，区分连接实例、已有实验和本次子进程。
2. 按 KTD2 保留提前拒绝。沿 `Pending`、`Sandbox`、`insert_sandbox` 检查所有权转移，覆盖注册前取消与注册后响应丢失。显式错误等待回收并返回现有 cleanup、residual_pid 等字段，取消保留 Drop 兜底。已注册但未收到响应的实验由同会话查询、TTL 或 shutdown 处理。
3. 若拒绝分支无资源增量，保留回归测试与归因记录，继续检查客户端重试、并行请求和连接生命周期。只修复可复现的归属缺口，不根据进程名清理。

**验收场景**

- plan 省略 TTL、create 改为不同有效值，或变更插件顺序、启动超时、摘要，均返回确认要求且无资源增量。重新确认后可创建并销毁。
- 在启动后、握手中、注册前分别注入失败或取消，等待清理后核对 PID 与目录基线。模拟删除失败时显式报告残留。
- 丢失成功响应后仍能回收实验。重复销毁、TTL 与断连竞争时不影响同机另一服务和用户 Neovim。

### U7. Restart recovery

**目标与依赖**　R4，依赖 U6。服务崩溃后提供可审计的遗留目录恢复路径。

**文件**　`src/server/debug/{mod,session,sandbox,tools}.rs`、新增 `src/server/debug/recovery.rs`、`src/server/debug/experiment_tests.rs`、U6 的 `tests/sandbox_lifecycle.rs`、新增 `docs/tools/debug_sandbox.md`。单测覆盖筛选，跨进程测试覆盖真正的服务重启。

**做法**

1. 按 KTD3，在私有父目录内独占创建实验目录。启动前原子记录格式版本、随机标识、会话、服务进程身份和创建时间。启动后补充子进程身份及状态。记录置于插件副本之外，不保存配置正文、令牌或信任摘要。正常回收成功后移除记录，失败保留可重试信息。
2. 在 `debug_sandbox` 增加只读 `list_orphans` 与显式 `cleanup_orphan` 两个拟议动作。列举时为可回收项生成绑定当前会话、目录身份和记录快照的短期摘要。清理时要求用户确认、候选标识与匹配摘要，不接受任意路径或旧实验号。保持原 list 和 destroy 的会话语义。
3. 列举与执行时均检查私有根权限、所有权、目录身份、记录完整性及服务与子进程的 PID 和启动标识。执行前独占锁定并复验，采用相对已打开目录句柄且不跟随链接的删除操作。活跃、身份不明、挂载越界或记录不完整时仅报告。首版仅清理可证实进程均已退出的目录，不跨会话杀进程。
4. 核查正常 EOF 是否调用 `DebugSession::shutdown`。将无法运行析构的强制终止单独纳入恢复测试。旧版无记录目录执行 U1 的人工路径。

**验收场景**

- 正常 EOF 后无遗留。强制终止服务，确认子进程退出后重启，旧 ID 不可直接操作，列举不写盘，明确确认后只删除选中目录。
- 两服务同时运行、PID 重用、记录损坏、未知版本、目录被换成链接或检查后发生变化时拒绝删除，外部哨兵文件不变。
- 并发清理同一候选至多一次生效。权限不足时报告失败，恢复权限后重新列举可重试。
- 子进程仍活着时保留目录并报告需人工核查。无可靠进程身份能力的平台禁用破坏性操作。

### PR3: nvim-forge compatibility verification

Waits on: PR1 合并，PR2 提供可复验的候选二进制后开始联测。只有发布版本完成实测后才能更新对外兼容结论。

### U8. Cross-version E2E

**目标与依赖**　R1–R9，依赖 U1–U7。用真实安装的 Forge wheel 和对应 MCP 二进制复跑原任务卡。

**文件**　`tests/e2e/test_tui_mcp_debug.py`、`tests/support/mcp_stdio.py`、`docs/compatibility/nvim-mcp.md`、U1 的规则和 Skill、另建带日期的 `reports/AGENT_E2E_RETEST-YYYY-MM-DD.md`。stdio 测试覆盖协议，独立客户端复跑验证信任、Skill 发现与操作行为。

**做法**　按 KTD1 增加独立参数组，保留现有 7 例及缺失运行器分支。明确选择旧版和候选版二进制，记录路径、构建提交和摘要。新版缺能力必须失败，不能因回退而放行。将 U7 实测动作和版本边界同步到规则，保留旧版操作说明。

**验收场景**

- 0.7.2 基线配原对照文件仍检出故障，修复后通过。配 Lux 锁定文件重现拒绝并完成 R2，差异须调查二进制和文件身份。
- 新版配两种文件均跑出故障前后预期结果。对照原生用例名称与集合，解释发现规则差异，不能用固定 7 例代表整个业务项目。
- 在真实客户端分别重放 A、C-scan、C-jump，修改后重建 copy 实验。复跑 TTL 错配、失败启动、服务中断和恢复，核实无本轮残留。
- 按原计划完成 B、两次冻结测试注入、交付整合、D 和消费者验证。保存原断言及新增回归的独立检错证据。

---

## Verification Contract

- **Forge**　每次提交前按 `AGENTS.md` 运行 `uv run ruff check . && uv run ruff format --check . && uv run ty check src tests && uv run pytest`。单列 real_tools 和 network 的执行与跳过原因。缺工具或网络导致跳过时，对应实测项保持未验证。
- **MCP**　按上游 `AGENTS.md` 使用项目工具链，执行 `pre-commit run --all-files` 与 `./scripts/run-test.sh -- --show-output`。核实新增跨进程用例确实被执行。仅快速测试无法证明重启清理。
- **联合验收**　以[原 E2E 计划](2026-12-17-1947-test-agent-plugin-e2e-plan.md)为场景依据，按 G1–G12 分项记录版本、输入、结果、失败原因及证据位置。G2 要有编辑前时间点和摘要。G9 要分列客户端调用、项目锁定版套件、交互重放与清理。任一缺失均不可判满通过。
- **回退**　新版运行器出现误判时撤回新增摘要，恢复 U1。恢复操作出现误删风险时先停用写动作，保留记录供只读核查。保留旧版兼容结论直至复验完成。

---

## Definition of Done

1. PR1 各场景通过，旧版用户可完成开发和本地交付，未覆盖的 MCP 能力清晰可见。
2. PR2 两个可信版本和拒绝用例均有真实测试结果。P1-2 的归因有资源差集支持，尚不能复现时明确保留未决项，不宣称已修复。
3. PR3 新版 G2、G9 完整通过，其余十项无回退。旧版限制与新版证据分别列出，历史报告保持原样。
4. 无未解释的进程或目录残留，无误删、全局配置改动或试验代码遗留。所有未验证项和阻塞原因如实记录，未满足上述条件时不宣布联合验收完成。
