---
title: "nvim-forge and nvim-pilot Guidance Boundaries - Plan"
type: refactor
date: 2026-12-23
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# nvim-forge and nvim-pilot Guidance Boundaries - Plan

## Goal Capsule

- **目标** 上游更换终端工具或调整调试步骤时，维护者无需同步修改脚手架。插件作者仍能独立判断功能是否符合预期。
- **手段** 按名称和职责推荐 Skill，将任务推荐与安装必需项分开。保留项目知识和验收场景。
- **依据** 仓库约束遵循 `AGENTS.md`，本次范围以 R1–R8 为准。上游操作以用户安装的 Skills 为准。
- **交付** 实施者在当前分支完成一组可共同评审的变更和验证，按一个 PR 控制规模。维护者决定合入和发布。
- **停止条件** 如果实施需要覆盖用户文件、绕过授权或修改上游，暂停相关步骤并报告冲突。

---

## Product Contract

### Summary

五种模板只提供项目加载、开发、测试和验收所需的知识。需要通用调试或交互自动化时，引导使用 nvim-pilot 提供的 Skills。
Forge 维护常用 Skill 的名称与职责。上游增减可选 Skill 或调整内部文档时，默认创建流程仍可使用。

### Problem Frame

终端操作步骤同时存在于共享规则、两个场景和随包分发的 Skill 中。测试还要求这些文档包含特定 CLI 参数和 MCP 字段。一次上游变更会让多份说明过期，即使插件行为完全没变。

当前 `EXPECTED_SKILLS` 同时承担功能目录、预检、安装校验和回滚范围四种职责。一个性能分析 Skill 改名就可能阻止所有模板创建，而新增 Skill 又可能漏掉校验和回滚。

### Key Decisions

- **仅对接 nvim-pilot**。Governs R1, R2. (session-settled: user-directed — chosen over maintaining two automation paths: keep backend changes upstream)
- **同时精简 MCP 教程**。Governs R2, R3, R4. (session-settled: user-directed — chosen over removing CLI references alone: keep project acceptance independent of automation syntax)
- **保留按名称和职责选择 Skill 的能力**。Governs R6, R7. (session-settled: user-directed — chosen over removing name bindings: Forge should guide agents to the right skill)

### Requirements

**维护边界**

- R1. Forge 自有源码、模板、随包 Skill 和现行使用指南不直接引用、探测或调用 `agent-tty`，包括环境变量与后端标识。
- R2. 通用调试、交互操作、授权流程和清理由上游 Skills 说明。Forge 只保留任务入口、项目约束和明确的授权前提。

**用户可用性**

- R3. TUI 和 Agent 的场景可由人直接执行，包含前置条件、操作、预期结果与失败判据。
- R4. 五种模板在 `--no-mcp` 下仍能独立开发和运行原生测试。默认模式保留既有 MCP 配置和全量安装入口，兼容性判定见 R7。
- R5. 对旧项目执行 `init` 时保留用户内容，遵循现有差异报告和冲突策略。

**Skills 兼容性**

- R6. Forge 保留已知 Skill 名称和用途，按任务推荐。可选项缺失时明确提示，不能把缺失的能力描述成已安装。
- R7. 上游新增 Skill、移除非核心项或调整内部资料布局不阻断默认创建。核心项缺失时，默认 `new` 和 `init` 应在写入前报告具体缺项和 `--no-mcp` 入口。
- R8. 区分上游没有提供某个可选项与安装过程遗漏已提供的文件。安装不完整、文件冲突或无法确认安装结果时，禁止报告成功。

### Scope Boundaries

保留现有 CLI 参数、最低版本要求、MCP 启动方式、Lux 依赖、插件逻辑和原生测试运行器。doctor 仅同步 Skills 判定，不新增后端探测。不修改上游，不引入动态注册框架或自动升级。保留历史计划、报告和带版本的兼容性验证记录。

兼容目标针对既有启动、列举和安装接口。旧项目中同名 Skill 内容不同，可能源于上游升级或用户编辑，现有证据无法区分。按 R5 保留冲突保护，提示可用 `--no-mcp` 处理脚手架部分。自动合并或覆盖不在本次范围内。

---

## Planning Contract

### Key Technical Decisions

- KTD1. **移除独立交互规则文件**。现有 testing、debugging 和场景入口足以承载 R1–R3。保留空壳会多出一条需要同步的引用链。(session-settled: user-directed — chosen over duplicating tool instructions: maintain one upstream guide)
- KTD2. **按任务引用 Skill 名称**。连接用 `nvim-pilot`，插件复现用 `nvim-plugin-dev`，诊断用 `nvim-debug`。名称来自 `src/nvim_forge/adapters/nvim_pilot.py` 的 EXPECTED_SKILLS。按 R2、R4 使用条件式说明，避免硬编码客户端安装路径或假设已连接。(session-settled: user-directed — chosen over embedding MCP recipes: let installed skills own operational details)
- KTD3. **按文件归属验收**。默认生成会安装上游 Skills，内容可能合法提到终端工具。以 `src/nvim_forge/scaffolding/render.py` 的渲染产物和 Forge 自有 Skill 为检查对象，单独验证上游资源完整性。禁止改写或过滤上游内容。
- KTD4. **沿用 init 的差异语义**。`src/nvim_forge/workflows/scaffold.py` 按当前 rendered.files 比较内容。退出清单的历史文件原样保留，无须为其增加专用迁移代码或差异项。
- KTD5. **分清已知项与必需项**。以 KTD2 的三项作为初始核心集，覆盖连接、插件复现和诊断。其余七项保留名称和用途，作为可选推荐。核心集是本计划的设计建议，今后只有新增默认工作流必需的能力才加入。上游新名称可随包安装，无需先添加 Forge 路由。
- KTD6. **让安装器说明本次交付内容**。复用现有 `skills list` 和 `skills install --dry-run`。以本次列出的名称核对入口，以安装预览列出的受管文件核对安装结果和两处副本。停止从 Markdown 文案推断资源路径。列表只表明可供安装，不证明已安装。离线静态检查仅报告可见入口和检查局限。
- KTD7. **把文件保护与推荐名单分开**。仅纳入经校验且位于目标目录内的受管路径。沿用预先快照、文件身份与内容校验，回滚限于本次安装新增的文件。拒绝越界及符号链接逃逸，不扩大删除范围。预览失败或输出无法判定时，不得按空计划继续。

### High-Level Technical Design

| 使用情形 | Forge 提供的入口 | 可验证的结果 |
|---|---|---|
| 默认创建 | 项目规则与已安装的 Skills | 安装完整，连接状态另行确认 |
| 仅缺少已知可选项 | 仍提供其余任务入口 | 提示受影响的任务，允许创建 |
| 缺少核心项 | 预检列出缺项 | 默认流程无写入，原生路径仍可用 |
| 已有同名 Skill 内容不同 | 报告冲突路径与处理选项 | 保护原文件，不把冲突说成版本不兼容 |
| 跳过 MCP | 开发脚本和原生测试 | 无需上游工具即可运行 |
| MCP 未授权或不可用 | 原生验证和手动场景 | 单列尚未验证的自动化结果 |
| TUI 或 Agent 交互变更 | 对应项目场景 | 人和 Agent 使用同一组预期 |
| 旧项目重新初始化 | 当前清单与差异报告 | 仍受管理的变更可见，历史文件保留 |

---

## Implementation Units

### U1. Preserve observable plugin behavior

- **目标与依赖** R1、R3、R4。无前置依赖。先保存两份场景的行为覆盖，便于后续删除共享规则。
- **文件** `src/nvim_forge/templates/tui/files/scenario_panel.md.j2`、`src/nvim_forge/templates/agent/files/scenario_stream.md.j2`、`tests/unit/test_manifest_render.py`。
- **做法** 沿用现有按键与预期表。保留项目启动方式、渲染后的命令名、夹具参数和退出条件。去掉具体终端命令、会话句柄和截图流程。
- **测试场景**
  1. 面板从 0 开始，按加号和回车依次到 1 和 2，检查奇偶显示。缩放后保持 2，再递减、重置、关闭。确认输入落回原窗口，重新打开从 0 开始。
  2. 流式夹具正常完成时核对完整响应。保留原场景的失败夹具及对应错误预期。
  3. 流式输出期间按 c，检查取消原因。跨过下一次 1500 ms 输出周期后内容仍不增长。错过取消窗口记为未验证。
- **验收** 渲染测试证明上述输入和判据仍在。实际交互单独记录，不能由文本断言推断通过。

### U2. Remove duplicated template guidance

- **目标与依赖** R1–R5。依赖 U1，使入口可以直接指向独立场景。
- **文件** `src/nvim_forge/templates/{basic,library,rpc,tui,agent}/manifest.json` 及各自的 `files/{agents,rule_testing,rule_debugging}.md.j2`，另含 `src/nvim_forge/templates/_shared/files/{rule_interactive_testing,rule_testing_common}.md.j2`。
- **测试文件** `tests/unit/test_template_catalog.py`、`tests/unit/test_manifest_render.py`、`tests/integration/test_scaffold_basic.py`、`tests/integration/test_templates_real.py`。前两者核对目录和文本，后两者覆盖落盘与重入。
- **做法**
  1. 按 KTD1 同时删除共享交互模板、各清单的输出项和 rules 项，清理所有入口及交叉引用。
  2. 按 KTD2 让 AGENTS 指向本地规则和适用场景。保留 Lux 的 src 到 Neovim lua 目录映射、项目锁定的 mini.test 来源、各模板特有诊断及安全的 headless 检查。删去请求样例、返回字段表和上游信任名单。
  3. 将绑定标题编号、摘要值和操作语法的断言换成项目行为与引用完整性检查。按 KTD3 集中检查自有内容中的直接工具引用，负向断言仅留在测试中。
- **测试场景**
  1. 五种模板的公开规则、生成文件与 AGENTS 引用一致。仅 tui 和 agent 生成对应场景，library 不虚构插件命令。
  2. 在缺少可选工具的隔离环境创建五类无 MCP 项目，检查开发与测试入口。默认创建仍走原有工具预检。
  3. 按 KTD4 在测试项目中显式放入旧交互规则，定制现行场景后执行 init。只要求现行场景出现在差异中，两份内容原样保留，再次运行文件快照一致。
- **验收** 新项目无悬空引用，旧项目无覆盖。原生通过、授权不足与交互未验证可清楚区分。

### U3. Align the distributed skill and documentation

- **目标与依赖** R1、R2、R4–R7。依赖 U2 的最终目录结构，按 KTD5 说明核心与可选职责。
- **文件** `skills/nvim-forge/SKILL.md`、`skills/nvim-forge/references/{testing,project-layout,mcp-integration}.md`、`docs/templates.md`、`docs/compatibility/nvim-pilot.md`、`tests/integration/test_skill_real.py`、`tests/unit/test_manifest_render.py`。
- **做法** 更新随包 Skill 的任务指引和布局说明。按 KTD2 保留安装、客户端确认及本地验证入口。在模板文档写明维护边界和旧文件手动核对方式。沿用现有安装测试验证实际分发内容。
- **测试场景**
  1. 在临时目录安装 Forge Skill，核对入口与引用文件一致，按其说明能找到新项目中的测试和适用场景。
  2. 对已授权的插件复现请求，指引可定位项目场景与上游 Skill。对无 MCP 的同一请求，可定位手动步骤且不会要求安装工具。
  3. 按 KTD3 验证上游 Skill 内的工具名称不会触发误报。保留现有同名 Skill 冲突保护。
  4. 将已知名称和职责集中在随包 Skill 的 MCP 参考文档，模板只提相关入口。核对名称与适配器已知集合一致，历史版本的清单数量不作为永久要求。
- **验收** 安装产物与仓库说明一致。安装测试只证明文件可用，任务指引另作人工走查。

### U4. Separate skill routing from installation checks

- **目标与依赖** R4–R8。沿用 U3 的任务分工，与 U3 同批交付，确保文档与运行行为一致。
- **文件** `src/nvim_forge/adapters/nvim_pilot.py`、`src/nvim_forge/scaffolding/mcp.py`、`src/nvim_forge/workflows/{scaffold,doctor}.py`。
- **测试文件** `tests/unit/{test_adapters,test_doctor,test_scaffold_safety,test_reproducible_workflows}.py`、`tests/integration/{test_scaffold_basic,test_real_tools}.py`。模拟上游版本差异，真实工具验证实际列举与安装是否一致。
- **做法**
  1. 按 KTD5 复用同一次列举结果，分别判断命令可用性、核心缺项与可选缺项。通过现有 Result 和 CLI 渲染路径传达诊断。保留普通 doctor 对可选集成问题的告警语义。
  2. 按 KTD6 调整预检、安装后验证和 doctor。取消对特定参考文件、辅助脚本及固定总数的断言，保留入口和完整性检查。
  3. 按 KTD7 更新 init 的事务记录。让新名称参与一致性检查和回滚，避免把任意第三方目录视为受管目录。
- **测试场景**
  1. 增加未知 Skill、改变描述或重排参考文件，默认 new 成功，两处安装内容一致，再次 init 无多余写入。
  2. 仅移除 `nvim-performance`，new 和 init 成功并提示性能分析入口缺失。doctor 不误报整个 Skills 子命令不可用。
  3. 逐一移除核心项，默认 new 和 init 在写入前指明缺项，显式跳过 MCP 时不调用 Pilot。
  4. 模拟预览不可解析、已列出但未安装的可选项、缺失资源和两处副本不同。各场景均不得报告安装完整。
  5. 旧版同名文件与新版内容冲突时，init 在写入前停止并保留原文件。区分此情形与新项目使用新版内容成功。
  6. 第二处安装中途失败时，检查新增 Skill 文件回滚。既有文件、并发修改和无关第三方文件保持原样。越界或符号链接目标不能被写入或清理。
- **验收** 只调整上游可选目录或文案时，无需修改 Forge 即可创建项目。真实安装失败与旧项目冲突仍可明确识别。

---

## Verification Contract

- 将 U1–U4 一起验证。每次提交前按 `AGENTS.md` 顺序执行 `uv run ruff check .`、`uv run ruff format --check .`、`uv run ty check src tests`、`uv run pytest`。
- 对五个无 MCP 项目实际运行原生测试，核对开发实例可启动。按 U1 在隔离项目手动走查两份场景，记录观察结果。
- 复用 `tests/integration/test_real_tools.py` 验证上游安装，保留 `tests/e2e/test_tui_mcp_debug.py` 的真实集成覆盖。该测试中的协议调用是验证代码，不作为模板教程分发。
- 分开记录通过、失败、跳过与未验证项。缺少工具或授权时说明影响，禁止以文本检查替代运行结果。

---

## Definition of Done

- U1 的业务判据完整，U2 的五模板与旧项目回归通过，U3 的安装结果和指引经核对一致。
- U4 的兼容性、冲突及回滚用例通过。明确区分推荐目录、核心依赖和安装器实际交付的文件。
- R1 的检查范围按 KTD3 执行。抽查一次上游更换终端命令的假设，Forge 自有文档及测试无需同步改参数。
- 质量门禁和必要走查有实际记录。未验证项明确列出，未完成的必要验证不得宣称通过。
- 清除失效引用、临时产物和废弃尝试，历史资料及用户文件保持原样。
