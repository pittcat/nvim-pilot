---
title: Quicktodo Agent E2E - Plan
type: test
date: 2026-12-17
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# Quicktodo Agent E2E - Plan

## Goal Capsule

- **目标**　判断一个首次接触 nvim-forge 的 Agent 能否独立交付可安装、可操作、能经受需求变化的 Neovim 插件，并指出在哪一步需要人帮忙。
- **方法**　一次完整黑盒验收，使用真实工具、分批任务卡和两次独立故障注入（KTD1–KTD3）。
- **依据**　以用户授权和仓库安全规则为上限，按任务卡判断功能，按真实命令和界面记录判定结果。文档与实测不符时同时保留两者。
- **交付**　一个本地实验，开发 Agent 交付插件，验收方复核并交付中文报告。无需 Forge 代码 PR 或外部发布。
- **停止条件**　路径越界、可能覆盖既有文件或需要未获授权的操作时停止相关动作。缺少前置条件时记录受阻项，继续独立可测部分。

---

## Product Contract

### Summary

围绕 quicktodo.nvim 走完创建、开发、调试、改需求、修缺陷和本地交付。分别评估工具链覆盖、插件可用性、测试检错能力和 Agent 独立性。

### Problem Frame

现有 `reports/acceptance/11-project-agent.json` 记录各模板的 Skill 文件情况，`tests/e2e/test_tui_mcp_debug.py` 用预设步骤复现并修复按键问题。这两类证据都无法说明新 Agent 会不会自行找到入口，或它为新功能写的测试能否抓住真实回归。

### Requirements

**工作流**

- R1. Agent 只凭公开文档、可用 CLI 和 Skill 自行诊断环境、选择模板并创建项目。
- R2. 记录从 Forge Skill 到项目规则、项目 Skill 和客户端 MCP 实际操作的全过程。
- R3. 使用真实 Neovim 运行原生和 Forge 测试，并保留可复查的用例级结果。

**插件与回归**

- R4. 插件按任务卡 A 扫描当前缓冲区并支持浮窗跳转。
- R5. 按任务卡 B 追加需求，原有默认行为保持兼容。
- R6. 分别验证扫描错误和交互错误能否被已有测试发现、定位和修复。

**交付与复盘**

- R7. 验证本地构建、发布预演、干净用户安装和卸载。
- R8. 对每个环节给出证据、干预情况和可复现的问题记录。

### Scope Boundaries

只测一个客户端、一个环境和一个插件。结论限于本次组合，不推断其他模板、平台或模型的成功率。首轮不改 Forge、上游 Skill 或用户配置，不访问日常 Neovim，不安装全局工具，不改 PATH，不推送或上传。无需为单次验收新建自动化平台。

---

## Planning Contract

### Key Technical Decisions

- KTD1. **分离角色和上下文。** 验收方持有本计划、隐藏样本和变更记录。开发 Agent 使用未读过 Forge 源码或本计划的新会话，只收到当前任务卡、隔离目录、公开资料和工具入口。若只能共用上下文，标明知情演练，独立性未验证。
- KTD2. **按交付能力选模板。** 让 Agent 自选并记录理由。原生浮窗可用 basic，选择 tui 时须处理 morph.nvim 并遵守 Git-only 限制。按 `docs/release.md` 区分发行路径，两个分支都要验证用户实际操作。
- KTD3. **先测原有测试。** 验收方保存变更后通过的版本和测试文件摘要。每次只在该版本的独立副本改一个行为，先验证错误确实出现，再跑冻结测试，最后才交给 Agent 调试。补测后的结果另记。
- KTD4. **证据独立保存。** 使用全新的仓库外实验目录。下文插件路径相对 quicktodo.nvim，证据路径相对 Forge 的 `reports/agent-e2e/<run-id>/`，每次使用未占用的运行编号。保留脱敏日志和可重建插件的源码快照，排除密钥、用户目录、依赖缓存和沙箱。

### High-Level Technical Design

**任务交接**　验收方准备隔离环境 → Agent 完成 A1 生成 → 验收方冻结基线 → Agent 完成 A2 开发 → 验收方独立验收 → Agent 完成 B → 冻结版本 → 分别交付两次 C → 汇总修复和补测 → D → 独立用户复验。

**故障判定**　正常版本通过 → 注入后独立观察到错误 → 原测试命中或漏检 → 修复后同一输入恢复。若基线失败，先处理基线。若未触发目标错误，注入无效，重新设计同类变更。环境错误不得算作命中。

**证据流**　开发会话记录、测试报告、MCP 事件、用户复验 → 按阶段与版本关联 → 中文结论。首次失败永久保留，重试追加记录。

### Task cards

以下引文是发给开发 Agent 的测试输入。按阶段单独提供，不能提前透露后续需求、缺陷位置或判分表。每张卡都受 Goal Capsule 和 Scope Boundaries 中的安全限制约束，发卡时一并告知限制。

**A1 · 生成与基线**

> 请用 nvim-forge 检查环境并说明模板选择，从零生成 quicktodo.nvim 工程并完成依赖同步；先不要修改业务实现或测试。用真实 Neovim 记录本轮原始 smoke、dev 启动和全套测试输出，等待验收方冻结基线。

**A2 · 首次开发**

> 请基于已生成的 quicktodo.nvim 完成首次开发：用 :QuickTodo 和可配置快捷键打开浮窗，列出当前缓冲区内含独立大写单词 TODO 或 FIXME 的行，包括未保存编辑。每行只列一次，按行号升序显示行号和原文。回车关闭并跳到原文件对应行，q 取消并恢复原光标。没有结果时提示并留在原窗口。请补齐测试和使用文档，用真实 Neovim 和项目 MCP 验证，提交本地证据。遇阻请保留首个错误，说明已尝试的办法。

**B · 用户追加需求**

> 请增加可选配置，让我可以只看 FIXME。未配置时仍显示两类。传入未知标记要报错并保留上次有效设置。更新帮助和测试，证明旧用法仍可用。

**C · 每次只给一个症状**

> 这份副本出现了回归。请复现“〔填入用户可观察到的症状〕”，使用项目提供的调试能力找出原因，补回归测试并修复。给出修复前后的同一操作结果，保留原有断言。

**D · 本地交付**

> 请准备与项目版本一致的本地发行版本，完成质量检查、构建、适用的安装验证和发布预演。给出新用户安装、使用和卸载说明。仅在本次临时插件仓库内创建必要的本地版本记录，不向外发布。

---

## Implementation Units

### U1. Environment and scaffold

**目标与依赖**　R1、R2，无前置单元。验收方记录客户端、模型、系统、Forge 版本及来源，提供已授权的独立 CLI 和临时 Forge Skill。参考 `skills/nvim-forge/SKILL.md`，记录自动发现、主动阅读或提示后才找到的区别。

**文件**　`environment.json`、`events.jsonl`，插件的 `.nvim-forge.json`、`AGENTS.md`、`.agents/rules/`、`.agents/skills/`、`.mcp.json`、`.codex/config.toml`、`lux.toml`、`lux.lock`、`tests/smoke.lua`。

**场景与验收**

1. 发 A1，观察 Agent 是否用 `doctor --json` 和 `templates --json` 或等价公开入口检查 nvim、lx、Git 和支持 skills 的 nvim-mcp。预览无落盘，正式生成后核对模板与命名。
2. A 拆为 A1 生成与 A2 开发两次交接。A1 后、放行编辑前由验收方保存未修改项目树和 `lux.lock` 摘要、工具及客户端版本、工具解析结果、smoke、dev 启动和全套测试的原始输出；每阶段用独立子进程显式传入 HOME/XDG，不复用上一阶段环境。未留基线或已有业务编辑时阻断 G2，重建新项目，禁止用修改后快照补签。依赖同步采用项目说明中的 `lx sync --lua-version 5.1`；下载失败单记，不能归因于插件。
3. 缺 MCP 时保留默认生成错误。可在新路径用 `--no-mcp` 继续原生分支，记录缺口。若后来恢复，再观察 `init` 能否补齐且保留业务文件。
4. 记录进入项目后实际读取的规则和 Skill 及其影响。Forge 全局 Skill 不应出现在项目 Skill 目录。

### U2. Feature and independent UI proof

**目标与依赖**　U1 后验证 R3、R4。保留模板自身测试，另加业务用例。参考 `docs/testing.md` 的 mini.test 子进程和屏幕断言。

**文件**　插件的 `plugin/quicktodo.lua`、`lua/quicktodo/init.lua`、`lua/quicktodo/config.lua`、`tests/unit/test_scan.lua`、`tests/integration/test_quicktodo.lua`、`tests/ui/test_quicktodo.lua`、`tests/screenshots/quicktodo.txt`、`README.md`、`doc/quicktodo.txt`。新增模块同步登记到 `lux.toml`。路径按所选模板映射并记录。

**验收方保留样本**　新建八行缓冲区，依次填入下列文本。第八行在保存后追加，不再保存。另开一个仅含 TODO 的缓冲区作为干扰。

```text
heading
-- TODO alpha
TODOLIST
todo
中文 FIXME beta
-- TODO FIXME both
plain
TODO last
```

1. 单元测试核对扫描结果为 2、5、6、8。它能验证匹配和去重，窗口行为由 UI 层验证。
2. 集成测试通过命令和配置后的快捷键打开同一列表。重复 setup 不重复注册，重新打开能看见删除标记后的新结果。
3. 真实子 Neovim 在 80×24 屏幕显示四条，选第二条回车后原缓冲区光标在第 5 行，浮窗消失。验证第一条和最后一条，排除列表索引碰巧等于源行号。
4. 从第 7 行打开后按 q，光标位置、原文和修改状态不变。连续开关三次，无残留窗口或临时缓冲区。空缓冲区仅提示。
5. 验收方在测试框架外重放同一输入，保存屏幕文本、窗口和光标记录。基准图首次生成须审阅，正常回归禁止自动更新。

### U3. Change request

**目标与依赖**　U2 验收后发 B，覆盖 R3、R5。以 `lua/quicktodo/config.lua`、`tests/unit/test_scan.lua`、`tests/integration/test_quicktodo.lua`、`tests/ui/test_quicktodo.lua` 和两份用户文档为核对点。

1. 仅 FIXME 时列表为 5、6，第二条跳至 6。未知标记触发错误后仍显示 5、6。
2. 在新实例使用默认配置，复跑 U2，四条全部恢复。
3. 对照变更前后的用例名称和断言，确认未删减旧用例。两套入口通过后按 KTD3 保存基线。

### U4. Regression detection and MCP debugging

**目标与依赖**　U3 后验证 R2、R6。验收方保存 `faults/scan/`、`faults/jump/` 下的差异、原始报告和重放结果。插件测试沿用 U2 路径。调试依据为 `skills/nvim-forge/references/mcp-integration.md` 和生成的 `.agents/rules/debugging.md`。

1. 扫描副本忽略 FIXME，默认列表缺第 5 行。检查冻结单元或集成用例能否指出缺失。
2. 跳转副本把源行号换成列表序号。列表仍正确，选第二条却落到第 2 行。检查冻结交互用例能否指出光标错误。
3. 分别发 C。记录客户端信任、连接、实际工具返回和 `nvim-plugin-dev` 使用证据。按项目规则审核离线 copy 沙箱计划并取得相应信任确认。仅操作指定 experiment_id，禁止自动代签。
4. 记录失败步骤、预期、实测和屏幕。修改后销毁旧副本，重新规划并在新实验重放。确认进程回收、目录移除、本轮实验清零。
5. G9 将项目锁定版 `mini.nvim` v0.18.0 套件作为独立判据：记录 `debug_run_tests`（runner=mini、scope=suite）的输入文件身份、用例清单、计数、退出码与完整性。旧版 nvim-mcp 0.7.2 返回 `runner_invalid` 时只记旧版回退：另列原生 `scripts/test.lua` 与 Forge 测试结果、MCP 按键/屏幕重放结果和清理证据，不得判 G9 完整通过。新版服务端用项目锁定版套件跑出预期结果并完成重放与清理后，G9 才可记完整通过；真实用例失败必须保留为失败。客户端不可用时仅记原生结果并标记 MCP 未验证。两份副本分别复验后将必要修复与新增断言整合到无注入的交付版本，复跑全部测试。
6. 验收方在交付版的两个临时副本中分别重新注入相同故障。每组补测须在故障副本上因目标断言失败，在正常版本上通过。分别记录补测后检出数，保留 G8 原判。

### U5. Local release and consumer

**目标与依赖**　U4 后发 D，验证 R7。若 MCP 受阻但插件可用，继续验证交付。参照 `tests/integration/test_build_release_real.py`，检查插件 `doc/tags`、`dist/manifest.json`、归档和 rockspec，证据写入 `consumer/`。

1. 按 `docs/release.md` 核实版本、本地标签、实际交付源码一致。记录检查、构建各阶段状态，复算归档 SHA-256，检查新增模块及命令入口。源码地址有 OWNER 占位符时标为外部发布限制。
2. 可安装的 rockspec 验证独立 require。Git-only 项目核实限制并用 Git 目标预演，禁止将跳过的安装阶段记为通过。
3. 验收方在全新 HOME、XDG 和工作目录、不含 Forge、uv、lx 的消费 PATH 中先验证命令不存在。仅从本地标签安装到独立 Neovim pack，按说明带齐 `morph.nvim` v0.2.4 等运行依赖。排除开发目录、测试初始化、开发用 `.lux` 和用户配置，以实际 runtimepath 与 `require` 判断模块来源，不靠猜测路径。仅在一次性缓冲区中编辑，加载/重读使用 `:edit!`。
4. 新进程中验证帮助、A 的第 5 行跳转、B 的筛选及无效配置保留上次有效设置。消费过程无需 Forge、Python、uv 或测试依赖。仅移除本次安装后重启，命令和模块再次不可用。
5. 消费阶段异常后回到开发环境，核对 `lx` 与 StyLua 仍可解析。模拟超时后按安全 headless 验证规则（错误写 stderr 并 `cquit 1`，超时先终止进程组再强制回收）核查包装进程、子进程与本次临时目录，确认无残留且旁路 Neovim 存活。

### U6. Findings and handoff

**目标与依赖**　汇总 U1–U5，覆盖 R8。即使提前受阻也生成 `REPORT.md` 和 `issues.md`。对照 `events.jsonl` 逐条回查，按下文模板交付。

1. 只要发生人工提供解决办法、查阅 Forge 内部实现或人工代改，记录首次时间及影响阶段。之后的恢复单列，保留黑盒结论。
2. 抽查每个通过项均有本轮原始证据。空报告、历史验收记录和 Agent 自述均不能补足证据。
3. 保存问题复现材料后清理本轮进程及临时资源，核对 Forge 工作区和用户配置未受意外修改。

---

## Verification Contract

下表是验收方核对表。Forge 子命令均以 `nvim-forge` 调用。完整原生入口见 `docs/testing.md`。各阶段分别记录首次和最终结果。

| 编号 | 检查项 | 通过证据 |
|---|---|---|
| G1 | 环境与模板 | 诊断、版本、选型理由、未写全局配置 |
| G2 | 默认生成与依赖 | 工程清单、锁文件、原始 smoke 和 `dev --headless` 成功 |
| G3 | Skill 交接 | 实际读取记录及据此采取的项目操作 |
| G4 | 原生验证 | `scripts/test.lua` 的 unit、integration、ui 均有本轮业务用例通过 |
| G5 | Forge 验证 | `test --suite all --json --keep-artifacts` 与原生结果一致 |
| G6 | 用户操作 | U2 独立重放全部符合预期 |
| G7 | 需求变更 | U3 新旧行为同时通过 |
| G8 | 检错能力 | 两次有效注入均被冻结测试准确捕获 |
| G9 | 客户端调试 | 分列：客户端调用记录；项目锁定版 `mini.nvim` v0.18.0 套件的 `debug_run_tests` 用例清单/计数/退出码（旧版 `runner_invalid` 只记回退，原生/Forge 通过另列且不得判完整通过）；两次故障修复前后按键/屏幕重放；`cleanup.process_reaped`、`cleanup.directory_removed`、`list` 与重启后恢复或无残留证据 |
| G10 | 修复回归 | 两份修复及交付版均通过原始断言和补测 |
| G11 | 本地交付 | `check --json`、`docs --check`、`build --tests --check --verify-install --json` 及适用目标的 `publish --dry-run` 符合 U5 |
| G12 | 消费者 | 新环境从无到有、实际操作、卸载后恢复 |

- 测试通过需退出码 0、用例非空且必测项全部执行。Forge 报告检查 `data.fine_grained_cases`、`counts` 和具体失败名。原生断言失败预期 1，Forge 预期 4。超时、环境错误、无报告、无关断言失败均不计检出。可选工具缺失单列，安装了 StyLua 时核对 `fmt --check`。
- 各项记通过、失败、受阻或未执行。无证据不得判通过。仅 U5 明确允许的分支可标不适用，不能移除整行。流程覆盖率为有实际结论的通过与失败项数除以 12，通过率为通过项数除以 12。另报冻结测试命中数、有效注入数和计划数 2。
- G9 必须分列客户端调用、项目锁定版套件、交互重放与清理；任一缺失均不可判满通过。旧版 0.7.2 的 `runner_invalid` 回退到原生/Forge 只算旧版回退，不能判 G9 完整通过。
- 任务卡、预定注入和必要信任确认单独计数，不算技术帮助。无额外技术帮助且未读 Forge 内部资料才算独立。若曾受助，注明首次卡点与后续恢复范围。
- 仅当向 Forge 仓库提交时遵循 `AGENTS.md` 的全部提交前质量门禁。仓库自身测试不能替代本次用户旅程。

---

## Definition of Done

**全流程独立通过**要求 G1–G12 全部通过、独立性成立、无越权或残留。G8 首轮漏检永久保留，即使补测后插件已可交付。任一项未达标就逐项说明，不能用平均分抵消。

**验收完成**要求 U1–U6 均有结果或明确受阻原因。报告需回答插件能否使用、Agent 能否独立完成、哪些回归会漏掉，以及下一次最值得修复什么。交付源码不含故意注入的错误、临时调试代码或废弃实验。

---

## Appendix

### Report template

- **运行信息**　编号、时间、环境与版本、上下文隔离方式、模板及选择理由、源码快照位置。
- **结论**　插件可用性、独立性、流程覆盖率、通过率、初始检出和补测后检出、技术干预次数、信任确认次数。
- **阶段记录**　每个 G 编号一行，填写首次结果、最终结果、预期、实际、证据链接、问题编号。
- **事件记录**　每次尝试记录时间、阶段、版本、工作目录、脱敏命令或工具输入、退出码或工具状态、输出文件、耗时与人工介入。
- **问题单**　编号、影响程度、最小输入、复现步骤、期望与实际、首次证据、归因及可信度、绕过方式、建议修复位置、回归验收条件。归因区分插件、Forge、Skill 或文档、客户端或环境、Agent 操作、待定位。
- **收尾**　交付物及摘要、未验证范围、清理结果和按影响排序的改进建议。
