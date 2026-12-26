# nvim-forge 与 nvim-pilot 指导边界重构报告（2026-12-23）

对应计划：`docs/development/2026-12-23-1435-refactor-nvim-pilot-guidance-plan.md`
（U1–U4）。

## 1. 实施摘要

| 单元 | 结果 | 主要变更 |
|---|---|---|
| U1 | 完成 | 两份场景（`tests/scenarios/panel.md`、`tests/scenarios/stream.md`）改为可直接由人或 Agent 执行的步骤：前置条件、真实按键、预期可见结果、失败判据、退出与清理条件；保留启动方式、渲染后的命令名、夹具参数与退出条件；删去具体终端命令、会话句柄与截图流程。 |
| U2 | 完成 | 删除共享交互规则模板及各模板的生成项与 rules 声明；`AGENTS.md`/`CLAUDE.md`、`testing.md`、`debugging.md` 改为引用本地规则和适用场景；AGENTS、rules 仅保留项目约束与上游 skill 任务入口。旧项目 `init` 不再把历史 `.agents/rules/interactive-testing.md` 纳入当前清单，历史文件原样保留。 |
| U3 | 完成 | 更新随包 `nvim-forge` skill 与 references；MCP 参考文档集中维护已知 skill 名称、用途及核心/可选项路由；模板文档写明维护边界、安装校验语义和旧文件人工核对方式；`docs/compatibility/nvim-pilot.md` 记录新的校验语义并保留历史验证记录。 |
| U4 | 完成 | `nvim-pilot` 适配器拆分已知目录、核心项（`nvim-pilot`、`nvim-plugin-dev`、`nvim-debug`）与可选推荐项；`skills list` 只判定命令可用性/核心缺项/可选缺项；安装完整性改为使用 `skills install --dry-run` 的受管文件清单（校验目标目录内、拒绝越界与符号链接）；`init` 事务仅回滚本次新增且属于受管清单的文件；`doctor` 区分核心缺项、可选缺项与未能确认的预览。 |

## 2. 质量门禁（实际命令与结果）

在仓库根目录执行；`PATH` 中加入本机已有的 Lux 与 StyLua 二进制目录
（`/home/chaowen/.local/share/nvim-forge-tools/lux-0.55.10`、
`/home/chaowen/.local/share/nvim-forge-tools/stylua-2.7.0`）。

| 命令 | 退出码 | 实际结果 |
|---|---|---|
| `uv run ruff check .` | 0 | All checks passed |
| `uv run ruff format --check .` | 0 | 所有文件已格式化 |
| `uv run ty check src tests` | 0 | All checks passed |
| `uv run pytest -q --basetemp=/tmp/nf-t` | 0 | **444 passed**（116.70 秒） |

说明：本机直接使用 pytest 默认的 `/tmp/pytest-of-chaowen/...` 长临时路径时，
`tests/integration/test_verify_managers.py::test_timeout_kills_feature_process_and_still_cleans_up`
会因 Unix socket 路径长度限制留下截断路径的 socket 而失败；该用例及其
`verify` 代码不在本次变更范围内，改用较短 `--basetemp` 后全量 444 个用例
全部通过（含真实 `nvim`/`lx`/`nvim-pilot` 集成用例与 U1–U4 新增回归用例）。

## 3. 真实工具与人工走查记录

### 3.1 五个 `--no-mcp` 项目的原生流程

使用真实 `nvim`、真实 `lx` 与本地 Git 镜像执行 `new --no-mcp` →
`lx sync --lua-version 5.1` → `scripts/test.lua --suite all` →
`scripts/test.lua --suite smoke` → `scripts/dev.lua --headless`：

| 模板 | `test.lua --suite all` | smoke（`smoke: ok`） | `dev.lua --headless`（`dev: ready`） |
|---|---|---|---|
| `basic` | 退出 0，0 failures | 退出 0，marker 出现 | 退出 0 |
| `library` | 退出 0，0 failures | 退出 0，marker 出现 | 退出 0 |
| `tui` | 退出 0，0 failures | 退出 0，marker 出现 | 退出 0 |
| `agent` | 退出 0，0 failures | 退出 0，marker 出现 | 退出 0 |
| `rpc` | 退出 0，0 failures | 退出 0，marker 出现 | 退出 0 |

证据：[no-mcp-native-results.txt](nvim-pilot-guidance-2026-12-23/no-mcp-native-results.txt)

### 3.2 U1 场景人工走查

使用隔离 HOME/XDG 的开发实例与独立终端驱动会话（仅用于本次验证，不是
Forge 源码、模板或文档的一部分）：

- **TUI 场景**：面板初始 `Count: 0`、`Parity: even`；按 `+` 到 `1/odd`，
  按 `<CR>` 到 `2/even`；缩放到 90x26 后面板仍显示 `2/even`；按 `-` 到
  `1/odd`；按 `r` 回到 `0/even`；按 `q` 后面板消失、原窗口可输入
  `focus-restored`；重新打开 `:PanelTuiStatus` 从 `Count: 0` 开始。
  全部步骤观察到预期屏幕文本，导航与清理均通过。
  证据：[tui-scenario-walkthrough.txt](nvim-pilot-guidance-2026-12-23/tui-scenario-walkthrough.txt)
- **agent 场景（默认完成）**：打开 `:PanelAgentStatus` 后观察到
  `state: completed | transport: fixture`、`Deterministic fixture response`、
  最后事件 `done`；按 `q` 浮窗消失。
  证据：[agent-completion-walkthrough.txt](nvim-pilot-guidance-2026-12-23/agent-completion-walkthrough.txt)
- **agent 场景（流式取消）**：配置 `delay_ms = 1500, timeout_ms = 20000` 后
  打开 UI，观察到 `state: streaming`，立即按 `c`；观察到
  `state: cancelled | transport: fixture`、最后事件 `cancelled from UI`；
  跨过下一个 1500 ms 输出周期后响应文本仍为单个 `Deterministic`，未增长。
  证据：[agent-cancellation-walkthrough.txt](nvim-pilot-guidance-2026-12-23/agent-cancellation-walkthrough.txt)
- **agent 场景（超时与失败清理）**：超时配置观察到 `state: failed` 与
  `session timed out after 500ms`；`transport = 'cli'` 配置观察到
  `state: failed` 与 transport 启动错误；两者按 `q` 后浮窗关闭，退出实例并
  销毁会话后无残留会话。
  证据：[agent-failure-cleanup-walkthrough.txt](nvim-pilot-guidance-2026-12-23/agent-failure-cleanup-walkthrough.txt)
- 走查中两次主动在 Neovim 退出前销毁会话产生的已确认 `nvim-forge-dev-*`
  临时沙箱（进程已不存在）已按精确路径单独清除，随后确认无残留会话、
  无残留 `nvim-forge-dev-*` 目录、无残留项目 Neovim 进程。

### 3.3 真实 nvim-pilot 安装与 doctor

- 真实 `nvim-pilot 0.8.0-rc.1`：`skills list` 名称集合与 `skills install --dry-run`
  的受管文件顶层 skill 一致；安装后所有受管文件均为普通文件，再次 dry-run
  完整且无 `create/conflict`，重复安装为 `0 created, 0 replaced`；篡改同名
  文件后安装返回冲突且保留篡改内容，`--force` 后恢复原始内容。
- 真实 `new`/`init` 项目：默认安装在两处 skill 副本各报告 64 个受管文件，
  第二次 `init` 为 0 created、33 unchanged、0 preserved；项目 `doctor` 的
  `.agents/skills` 与 `.claude/skills` 均为 `complete`，`method` 为
  `nvim-pilot-dry-run`，`skills_subcommand` 与 `skills_list_ok` 均为 `true`。
- `tests/e2e/test_tui_mcp_debug.py` 的真实集成覆盖保留；仅将该测试对
  nvim-pilot 返回结果的严格字典相等断言改为检查仍在契约内的
  `actual`/`expected` 字段，以兼容上游新增的 `observation_source` 字段
  （不改变真实 MCP 调用与复现/修复/清理流程）。
- 上述能力同时被 `tests/integration/test_real_tools.py`、
  `tests/integration/test_scaffold_basic.py`、`tests/integration/test_templates_real.py`
  与 `tests/integration/test_skill_real.py` 的真实工具用例覆盖，并在全量
  `pytest` 中通过。

## 4. 兼容性与边界核对

- 模拟上游新增未知 skill、改变描述与重排受管文件：默认 `new` 成功，两处
  安装内容一致，再次 `init` 无多余写入。
- 仅移除可选 `nvim-performance`：`new`/`init` 成功并输出
  `optional_skill_missing` 警告（含名称与用途），`doctor` 仍为 `ok`、
  `skills_subcommand=true`，只输出可选缺项告警。
- 逐一移除三个核心 skill：`new`/`init` 在写入前抛出
  `nvim_pilot_core_skills_missing`，消息含具体缺项与 `--no-mcp` 入口；
  `--no-mcp` 流程完全不调用 nvim-pilot。
- 模拟预览不可解析、列表中有但未安装的可选项、缺失受管文件、两处副本
  内容不同：均不报告安装完整；`init` 失败时回滚本次新增受管文件。
- 模拟旧项目同名 skill 内容不同：`init` 在写入前以 `ScaffoldConflictError`
  停止并保留旧文件；新项目正常安装当前内容。
- 模拟第二处 skill 目录中途失败：新增受管文件回滚，既有文件、第三方
  skill、预先存在的空目录、并发修改过的文件均保持原样；越界路径与
  符号链接路径被拒绝，不写入也不清理目标外部。
- 对 Forge 自有内容（`src/nvim_forge`、`skills`、当前使用文档）的扫描断言
  确认无 `agent-tty` / `AGENT_TTY` 引用；上游 skill 文本中的外部工具名称
  不触发误报，也不被 Forge 改写。

## 5. 未验证项与限制

- Claude Code / Codex 客户端内的 MCP 授权、服务器连接和真实工具调用仍为
  client-unverified（静态检查只能证明配置存在/可解析；本次未在客户端内
  执行授权点击）。
- 未执行 macOS/Windows 平台矩阵；本地为 Linux。
- 未修改上游 nvim-pilot，未修改用户全局配置、PATH 或安装任何工具；验证
  使用的 Lux/StyLua 位于本机已有工具目录，通过环境 PATH 显式提供。
- 未提交、未推送、未创建分支或 PR。
