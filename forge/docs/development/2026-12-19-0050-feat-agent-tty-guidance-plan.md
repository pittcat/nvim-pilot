---
title: "Neovim 插件开发中的 agent-tty 交互验收指引 - Plan"
type: feat
date: 2026-12-19
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# Neovim 插件开发中的 agent-tty 交互验收指引 - Plan

## Goal Capsule

让编程 Agent 从生成项目的入口文档找到适用场景，按用户操作复现问题，并交付可核对的屏幕证据。一次变更交付模板、文档和契约测试。遵循仓库 AGENTS.md，项目规则负责验收，工具参数以本机安装版本为准。无法确认会话归属时停止操作并报告。

---

## Product Contract

### Summary

五个模板都说明如何选择 mini.test、nvim-mcp 和 agent-tty。tui 和 agent 额外提供可以照做的交互场景。工具可选，开发者仍能独立运行原生测试。

### Problem Frame

从 Lua 调用函数能绕过按键和焦点问题。终端里看到一次正确结果，也无法证明所有回归测试都通过。本次实测中，慢速会话可以按键取消，但两个原生测试没有观察到流式状态。开发者需要知道每项结论的条件和证据。

### Requirements

- R1. Codex 和 Claude Code 从任一项目入口都能按任务找到相同规则，包括未配置 MCP 的项目。纯逻辑优先 mini.test，内部状态可用已获信任的 nvim-mcp，涉及键盘、焦点、模式、渲染或流式交互时尝试真实终端验证。
- R2. 修复交互缺陷前记录复现步骤、尺寸、预期和实测。无法复现须说明。可自动断言的行为补回归测试，改后在新会话重放相同步骤。按键验证必须发送实际按键。
- R3. 使用独立终端数据目录和项目开发实例，只输入模拟数据。成功、失败、超时和取消均清理本次会话，核对残留。不得操作用户正在使用的实例、提交原始会话或自动覆盖 UI 基线。
- R4. 提供面板和流式会话两组场景，每步有可观察结果。生成的命令和模块名随项目变化。
- R5. 分列原生测试、TTY、MCP 和清理结果。通过需附观察依据，失败记明步骤和实际值，工具缺失或能力不足注明未验证，不适用说明原因。禁止用一项通过抵消另一项失败。

### Key Decisions

仅交付指引、场景和配套测试，保持 agent-tty 可选。Governs R1, R4, R5. (session-settled: user-directed — chosen over Forge doctor integration and a replay runner: keep the change focused on Agent instructions.)

### Scope Boundaries

本次安装和实测用于验证方案。生成器不安装工具，不改 Forge CLI、插件运行逻辑、依赖清单或上游 Skill。场景是供 Agent 阅读的 Markdown。除非有批量执行需求，不引入可执行场景格式。原生测试失败单独跟踪，保留原断言。

---

## Planning Contract

### Key Technical Decisions

- KTD1. 复用共享模板和现有 manifest。规则登记为 engineering，同时更新公开 rules 清单。两个入口仍由同一份 agents.md.j2 渲染。按各模板原有规则增量扩展，避免假定所有模板的原始规则相同。
- KTD2. [上游 Skill](https://github.com/coder/agent-tty#agent-skills) 负责工具用法。项目指引先读取 `agent-tty skills get agent-tty`，再用独立 home 检查 `agent-tty doctor --json` 的退出码、result.ok 和各项能力。实测缺少 Chromium 时外层 ok 仍为 true。若文本快照可用，可继续文本验证，图片项单列未验证。
- KTD3. 复用 `nvim -l scripts/dev.lua`，从插件根目录直接启动交互实例。启动器隔离子进程 HOME/XDG，终端记录另按[上游会话说明](https://github.com/coder/agent-tty/blob/main/docs/USAGE.md)隔离。先正常退出 Neovim，再按会话 ID 销毁并检查列表。销毁不代表日志已删除，只保留审阅需要的脱敏证据。
- KTD4. 观察当前快照后再发按键。出现回车提示时才发送 Enter，重新确认面板已显示。对目标文本设置有限等待并复核当前屏幕，避免匹配命令回显或旧状态。截图证明布局，内部资源释放仍由原生断言检查。

### System-Wide Impact

`src/nvim_forge/workflows/scaffold.py` 对内容不同的工程文件报告冲突。旧版入口、规则或同名场景均可能阻止 init。文档应说明先预览，再对照临时新项目手工合并，禁止覆盖或承诺自动升级。保留现有 MCP 信任流程和 --no-mcp 行为。

---

## Implementation Units

### U1. 让五个模板都能找到交互规则

**目标与依赖**　落实 R1–R3、R5，无前置工作。

**文件**　新增 `src/nvim_forge/templates/_shared/files/rule_interactive_testing.md.j2`。修改 `src/nvim_forge/templates/{basic,library,tui,agent,rpc}/manifest.json` 及各自的 `files/{agents,rule_testing,rule_debugging}.md.j2`。测试位于 `tests/unit/test_manifest_render.py` 和 `tests/unit/test_template_catalog.py`。

**做法**　沿用 shared/files 资源映射，输出 `.agents/rules/interactive-testing.md`。入口补任务表，测试和调试规则只链接共用流程。basic 按命令界面变化触发，library 仅在 Neovim 消费端有交互时触发，rpc 限用户可见界面，tui 和 agent 引向专属场景。生成内容用英文。

**测试与验收**

1. 逐模板渲染，验证公开规则集合与输出一致、两个入口引用有效且没有未渲染变量。更新已有精确集合断言。
2. 检查新规则涵盖真实按键、超时、工具缺失、清理和结果分列。保留 MCP 信任和 headless 入口的已有测试。
3. 从纯 Lua 任务和 UI 缺陷各走读一次，前者无强制 TTY 依赖，后者可找到复现和复验步骤。文本断言只证明指引可达。

### U2. 生成可复现的面板和流式场景

**目标与依赖**　依赖 U1，落实 R2–R5。

**文件**　新增 `src/nvim_forge/templates/tui/files/scenario_panel.md.j2` 和 `src/nvim_forge/templates/agent/files/scenario_stream.md.j2`，更新对应 manifest.json 和入口。测试位于 `tests/unit/test_manifest_render.py`、`tests/integration/test_templates_real.py`。参照 `src/nvim_forge/templates/agent/files/tests_integration_stream_ui.lua.j2` 的状态断言。

**做法**　分别生成 `tests/scenarios/panel.md`、`tests/scenarios/stream.md`，角色沿用 engineering。每个场景写清前置配置、操作、期望、失败证据和退出步骤。具体操作以文末实测为样本。

**测试与验收**

1. 用不同项目名生成，核对命令和 namespace，其他三个模板没有场景文件或悬空链接。确认 Markdown 不进入原生测试发现。
2. 面板逐步核对计数和奇偶性，缩小终端后继续操作，关闭后在原窗口输入可辨识文本确认焦点，重开核对初值。
3. 默认 fixture 等待完整响应。取消场景临时调慢 fixture，进入 streaming 后按 c，确认 cancelled 且后续不再追加。错过窗口时记录未命中，不能据此宣称取消成功。
4. 模拟未出现目标状态，确认有界退出、保留最后一屏并清理。上述交互由人工或 Agent 执行，常规 CI 无需安装 agent-tty。

### U3. 验证生成、升级和开发指引一致

**目标与依赖**　依赖 U1、U2，落实 R1、R3–R5。

**文件**　更新 `skills/nvim-forge/SKILL.md`、`skills/nvim-forge/references/testing.md`、`skills/nvim-forge/references/project-layout.md` 和 `docs/templates.md`。测试位于 `tests/integration/test_scaffold_basic.py`、`tests/integration/test_skill_real.py`。

**做法**　全局 Skill 只引导进入项目规则。沿用现有生成与冲突测试，检查落盘内容和安装后的引用。项目不依赖全局 Skill。

**测试与验收**

1. 预览不写盘。默认生成及 --no-mcp 均包含公共规则，未安装 agent-tty 时仍可生成，后者不引入 MCP 配置。
2. 相同内容再次 init 无变化。预置不同的工程规则后 init 报冲突，旧内容不变且无部分新增。
3. 核对安装后的 Skill 和文档都能指向真实产物，且没有新增 Forge 命令或要求将 agent-tty 加入 Lux。

---

## Verification Contract

实施时运行仓库 AGENTS.md 指定的全部质量检查。再从新生成的两个项目独立走读并执行 U2，按 R5 汇报。原生失败须对照相同环境下的基线，附日志，单列新回归。未执行的场景保留未验证标记。

### 2026-12-19 实测基线

复现用的项目名、安装方式和终端操作见[实测记录](../../reports/agent-tty-2026-12-19/README.md)。这组证据只覆盖下列步骤，不代表 U1–U3 已完成。

以下验证针对变更前生成的项目。macOS arm64，Neovim 0.13.0，Node 26.12.1，agent-tty 0.5.0。按[安装说明](https://github.com/coder/agent-tty/blob/main/docs/INSTALL.md)通过 npm 独立安装，并补装 Playwright Chromium headless shell。再次检查 result.ok 为 true。使用校验过发行包摘要的 lx 0.55.10 同步 Lua 5.1 依赖。两个项目均通过 --no-mcp 创建。

1. 从各自根目录在 100×30 终端中启动开发实例。用 type 输入公开命令并换行，观察到回车提示后用 send-keys 发送 Enter。
2. `:ProoftuiStatus` 初值 0。按 + 得 1，按 Enter 得 2，调整至 90×26 仍为 2，按 - 得 1，按 r 得 0。按 q 后面板消失，重开为 0。[计数截图](../../reports/agent-tty-2026-12-19/two.png)。未单独断言焦点恢复。
3. `:ProofagentStatus` 默认完成并显示 Deterministic fixture response。[完成截图](../../reports/agent-tty-2026-12-19/completed.png)。按 q 关闭后通过 proofagent.setup 临时设 delay_ms 为 1500、timeout_ms 为 20000。再次打开，等待 state: streaming，按 c 后看到 state: cancelled 和 cancelled from UI，后续快照仍为取消态。[取消截图](../../reports/agent-tty-2026-12-19/cancel.png)。
4. [屏幕记录](../../reports/agent-tty-2026-12-19/screens.txt)保留关键操作后的文本。两个会话均返回 destroyed=true，[独立目录会话列表](../../reports/agent-tty-2026-12-19/sessions.json)为空。
5. 原生 `scripts/test.lua --suite all` 的 [tui 日志](../../reports/agent-tty-2026-12-19/tui-suite.log) 显示 7 项零失败。agent [首次](../../reports/agent-tty-2026-12-19/agent-suite.log)和[复跑](../../reports/agent-tty-2026-12-19/repeat.log)均为 13 项中 2 项失败。生成项目的 `tests/integration/test_stream_ui.lua` 第 124、280 行都在等待 streaming，分别涉及 fixture 和 mock CLI。慢速终端实验只覆盖 fixture，根因未确定。

---

## Definition of Done

五个模板的入口和规则引用一致，两份场景可用新项目名重放。生成与冲突检查有真实结果，交付说明附原生测试、交互证据和清理结果。任何仍失败的检查都明确列出，禁止宣称全绿。

