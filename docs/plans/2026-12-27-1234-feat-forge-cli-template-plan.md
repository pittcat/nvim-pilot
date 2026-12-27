---
title: Forge CLI Plugin Template - Plan
type: feat
date: 2026-12-27
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# Forge CLI Plugin Template - Plan

## Goal Capsule

- **Objective** 插件作者能把已有命令行工具接入 Neovim，验证一次调用的结果，并在失败时判断问题出在启动、执行还是输出解析。
- **Means** Forge 提供独立的 `cli` 模板，生成的 Lua 插件负责单次调用与清理，见 KTD1–KTD4。
- **Authority** R 编号定义用户行为，KTD 定义实现边界。遵守 `AGENTS.md` 与 `docs/development/integration.md`。
- **Execution profile** 按一个 PR 组织。开发者交付模板和验收证据，维护者决定合并与发布。
- **Stop** 发现目标文件冲突、授权失效或无法确认进程归属时，停止对应写入或终止操作并报告原因。

---

## Product Contract

### Summary

选择 `nvim-pilot new finder.nvim --template cli` 后，作者可先运行随附示例，再将命令和结果解析替换为自己的工具。外部项目照常独立开发和发布。

### Problem Frame

现有 `agent` 模板面向流式会话，`rpc` 提供带分帧的双向通信。对执行一次、返回结果就退出的命令，作者用 `basic` 起步仍需自行解决参数传递、失败诊断和进程回收。按语言生成后端还会让 Forge 承担各工具链的维护成本。

### Key Decisions

- **独立模板** (session-settled: user-directed — chosen over a basic example or both: keep basic small and give one-shot commands a dedicated starting point). Governs R1, R2.
- **外部工具独立维护** (session-settled: user-directed — chosen over cross-language orchestration: keep toolchain complexity outside Pilot). Governs R2, R3, R7.

### Requirements

**工程与调用**

- R1. CLI 与已授权的 Forge MCP 入口均可发现、预览、创建和补齐 `cli` 工程，遵守原有禁止覆盖规则。
- R2. 新工程可用 Neovim 自带能力运行演示，切换至自有工具只涉及生成工程中的 Lua 配置和结果适配。
- R3. 用户主动执行插件命令时才启动指定程序，异步传递参数并显示解析结果。指定程序不可用时禁止回退到演示。

**诊断与清理**

- R4. 插件通过 `checkhealth` 说明可执行文件是否可用，通过 `status()` 区分启动失败、异常退出、无效输出、超时、取消和成功。已有 MCP 读取路径应能查看同一诊断。
- R5. 取消、重新配置或卸载时，插件负责结束自己启动的直接子进程。上一轮的回调不得覆盖本轮结果或刷新界面。

**验证与交付**

- R6. 自动测试与安装验证必须经过真实进程边界，报告中区分示例程序和独立工具的验收结果。
- R7. 已安装的 Forge Skill 能指引用户选择模板、接入工具和定位故障，无须安装对应语言的开发环境。

### Acceptance Examples

- AE1. Covers R2, R3. 将带空格和中文的查询传给示例程序，插件显示原样返回的内容，编辑器在等待时仍可响应。
- AE2. Covers R3, R4. 指定不存在的路径，健康检查指出配置问题，实际调用报告启动失败，不显示示例结果。
- AE3. Covers R5. 运行慢命令后卸载并再次加载插件，旧回调到达时，新命令的结果保持不变。

### Scope Boundaries

- 工具的构建、下载、版本管理和发布归工具项目。版本要求由具体插件定义，通用模板不假设存在 `--version`。
- 流式输出、常驻服务沿用 `agent` 与 `rpc`。首版面向输出较小、直接退出的命令，不承诺管理孙进程或无限输出。
- 沿用 `basic` 独占 `--managed` 的约定。先通过插件自身的卸载接口验证 R5。只有出现现有接口无法定位的故障，再评估新增 MCP 工具或 Cockpit 核心能力。

---

## Planning Contract

### Key Technical Decisions

- KTD1. **模板发现与识别**。沿用 `forge/src/nvim_forge/templates/rpc/manifest.json` 的清单结构及共享脚本。新工程记录 `.nvim-forge.json`。无元数据时以模板专用示例脚本为标记，避免把已有项目常见的 `cli.lua` 误判为新模板。
- KTD2. **调用边界**。目标为 Neovim 0.10+。用异步 `vim.system` 直接传 argv，命令参数只作数据，不拼 shell。默认用当前 Neovim 在独立进程执行示例脚本，从插件安装根定位脚本。示例约定 stdout 为含字符串 `text` 的单个 JSON 对象，解析集中在可替换函数。按 [Neovim 0.10 Lua 文档](https://github.com/neovim/neovim/blob/v0.10.0/runtime/doc/lua.txt) 分别处理启动抛错和异步退出。
- KTD3. **生命周期**。每个插件实例只保留一个活动任务，忙时拒绝重复提交。由插件计时器记录超时意图，避免将工具自行返回的 124 判为超时。取消和超时先锁定原因，再请求终止。仍未退出时仅对原句柄做有界强制清理。退出回调负责释放资源，切回主循环后再次核对任务身份才可更新界面。卸载使旧身份失效，清理回调仍可完成。
- KTD4. **诊断最小化**。健康检查只解析可执行路径，不运行目标程序。状态保留工具标识、阶段、退出码、信号、清理状态与安全错误摘要。默认不记录查询、完整 argv、环境或原始输出。stderr 与 stdout 分流，报告可标明是否有错误输出。复用既有授权和报告格式。
- KTD5. **独立工具证明**。选用真实 Git 的 `rev-parse --show-toplevel` 做第二个样本。在临时仓库中用测试侧文本解析器验证返回目录，证明用户可替换默认 JSON 约定。Git 仅用于此项验收，不成为生成插件的运行依赖。

### High-Level Technical Design

- **组件**　Pilot CLI 或 Forge MCP → Forge 渲染器 → 生成的 Lua 插件 → 独立可执行文件。运行时不依赖 Pilot 服务。
- **入口**　普通创建 → 演示配置。显式配置 → 自有工具。请求受管变体 → 写入前拒绝。
- **数据**　用户输入 → 单个参数 → 子进程 stdout → 结果适配函数 → 主循环展示。
- **状态**　空闲 → 运行 → 已退出。运行中收到取消或超时 → 等待退出 → 已清理或清理失败。
- **判定**　先检查任务归属，再看已记录的终止原因、退出信号和退出码，只有正常成功才解析输出。
- **卸载**　使任务失效 → 停止业务计时 → 清理原进程 → 释放剩余句柄。重复卸载无副作用。

---

## Implementation Units

### U1. Generate the standalone template

- **Goal** 交付可生成、可运行的最小示例。**Requirements** R1–R3。**Dependencies** 无。
- **Files** 新建 `forge/src/nvim_forge/templates/cli/manifest.json` 及其同级 `files/` 下的入口、配置、命令、健康检查、示例程序、帮助和测试模板。适配 `forge/src/nvim_forge/project.py`、`forge/tests/unit/test_template_catalog.py`、`forge/tests/unit/test_manifest_render.py`、`forge/tests/integration/test_pilot_layout.py`、`forge/tests/templates/test_cockpit.py`。
- **Compatibility** 在布局测试中分开当前六模板目录与原始五模板快照。保留 `forge/tests/fixtures/template_baseline.json` 和原提交的哈希断言，给 `cli` 单列生成与 smoke 用例。
- **Approach** 依 KTD1–KTD2 渲染独立命名空间。复用共享测试与验证入口。对照 `forge/src/nvim_forge/templates/basic/` 保留常规工程布局，避免引入 RPC 客户端。
- **Test scenarios**
  1. 新建连字符项目，确认清单、命令、模块名、元数据和示例路径一致。
  2. 预览后目录不变。重复初始化保留用户修改，旧五个模板的基线不变。
  3. 移除元数据后能识别专用标记。仅有普通 `cli.lua` 不触发识别，多种标记沿用冲突提示。
  4. 请求 `cli --managed` 时无写入，原有受管工程仍能创建。
- **Verification** 目录测试证明生成内容。生成工程的 smoke 另证模块可加载，加载过程不启动程序。

### U2. Handle execution and cleanup

- **Goal** 用户可执行、取消并诊断命令。**Requirements** R2–R5。**Dependencies** U1。
- **Files** 在 `forge/src/nvim_forge/templates/cli/files/` 新增或完善 `lua_init.lua.j2`、`lua_config.lua.j2`、`lua_runner.lua.j2`、`lua_health.lua.j2`、`plugin.lua.j2`、`scripts_mock_cli.lua.j2`、`tests_unit_runner.lua.j2`、`tests_integration_cli.lua.j2`，同步清单。
- **Approach** 按 KTD2–KTD4 将运行器与展示分开。提供运行命令、取消入口和幂等 `teardown()`。重新配置及编辑器退出时调用同一清理逻辑。参考 `lua/nvim-pilot/cockpit/reload.lua` 对入口卸载的调用方式。
- **Test scenarios**
  1. Covers AE1. 增加引号和 shell 元字符，断言原样往返且无额外命令执行。
  2. Covers AE2. 再测健康检查后删除程序，捕获实际启动错误。
  3. 分别返回非零码、信号、空输出、坏 JSON 和错字段，验证错误归类。成功时伴随 stderr 仍能解析。
  4. 程序主动返回 124、真实超时、手动取消分别产生正确原因。重复取消不重复通知。
  5. Covers AE3. 令旧回调晚到，检查旧进程已退出、计时器释放、新状态不变。模拟终止失败，禁止报告已清理。
  6. 工作中重复提交只启动一次。用敏感标记检查状态和健康报告不泄露参数及原始输出。
- **Verification** 单测控制回调顺序，独立进程测试记录退出证据。单看 Lua 状态不足以证明进程退出。

### U3. Verify installed behavior and MCP parity

- **Goal** 从两个入口都能创建工程，并在安装后验证功能。**Requirements** R1, R3, R4, R6。**Dependencies** U1, U2。
- **Files** `src/server/forge.rs`、`tests/forge_cli.rs`、`tests/forge_mcp.rs`、`forge/src/nvim_forge/workflows/verify.py`、`forge/src/nvim_forge/templates/_shared/files/scripts_verify.lua.j2`、新增 `forge/src/nvim_forge/templates/cli/files/scripts_verify_feature.lua.j2`、`forge/tests/integration/test_templates_real.py`、`forge/tests/integration/test_verify_managers.py`。
- **Approach** 更新 `ALLOWED_TEMPLATES` 与 `VALID_TEMPLATES`。沿用 RPC 模板的 first_use、config、feature、health 阶段与共享 cleanup。测试侧单独执行 KTD5，避免将工具安装要求传给默认 verify。
- **Test scenarios**
  1. 两端列出同样六个模板，显式创建结果一致。MCP 确认后篡改模板被拒绝，未知 ID 仍拒绝。
  2. lazy.nvim 与 vim-plug 从不同工作目录验证安装副本。删除副本的演示脚本后必须失败，禁止读回源码树。
  3. 在隔离 Neovim 中通过授权的 Lua 读取和健康检查观察成功与缺失程序，核对 R4。
  4. 执行 KTD5 并比对规范化目录。缺少 Git 时记录该项受阻，演示成功不能代替它。
- **Verification** 保存两种管理器的阶段结果和独立工具的单独证据。桥接测试只证明路由和权限。

### U4. Ship examples and guidance

- **Goal** 安装后的 Agent 能复现接入与诊断。**Requirements** R1, R6, R7。**Dependencies** U3。
- **Files** `forge/README.md`、`forge/docs/templates.md`、`skills/nvim-forge/SKILL.md`、`skills/nvim-forge/references/cli.md`、`forge/src/nvim_forge/templates/cli/files/readme.md.j2` 及生成的测试与调试规则。核对 `forge/tests/integration/test_release_packaging.py`、`forge/tests/integration/test_skill_real.py`、`forge/tests/integration/test_pilot_layout.py`、`forge/tests/e2e/test_pilot.py`。
- **Approach** 给出一次性命令、流式会话、常驻 RPC 的选型示例。说明替换程序、适配输出和读取诊断的方法。按 `docs/development/skills.md` 验证安装副本。
- **Test scenarios**
  1. 在源码树外用 wheel 和 Pilot 资源包分别生成工程，确认示例、测试、帮助及验证脚本齐全。
  2. 隔离新装和升级后按 Skill 完成成功调用与缺失工具诊断，确认全局 Forge Skill 未写入生成项目。
- **Verification** 包内容检查与实际安装演练均通过，示例无需全局修改 PATH。

---

## Verification Contract

| 单元 | 检查入口 | 通过依据 |
|---|---|---|
| U1 | 在 `forge/` 执行 `uv run pytest tests/unit tests/templates` | 六模板可发现，原模板输出与受管边界保留 |
| U2 | 生成工程的 `nvim-pilot test --suite smoke` 和 `nvim-pilot test --suite all` | 两套报告独立通过，含取消与卸载证据 |
| U3 | `cargo test --test forge_cli --test forge_mcp` | 目录、确认与拒绝路径一致 |
| U3 | 生成工程的 `nvim-pilot verify --manager all --source local` 及 Git 安装副本用例 | 区分本地引用、安装副本和 KTD5 |
| U4 | `bash scripts/check-skills-package.sh` 及隔离安装升级 | 安装后的 Skill 可执行两条路径 |
| 全部 | 按 `docs/development/forge.md` 完成锁文件、Ruff、ty 与完整 pytest 检查 | 报告列明跳过项及环境，受阻项不算通过 |

---

## Definition of Done

U1–U4 各自的验证结论均有可复查证据。作者能从干净工程切换到独立工具并确认调用结果。既有五模板、授权范围和项目文件保持兼容。移除试验代码、临时进程和测试目录，列出尚未验证的平台。本次交付不包括发布。
