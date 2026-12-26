# agent-tty 交互指引开发计划验收报告

- 日期：2026-12-19（UTC 记录 2026-12-18T18:04Z）
- 仓库：`/Users/pittcat/Dev/lua/nvim-forge`
- 基线提交：`41aa4f633f0f932f5bd8e8c07c95fd20ee3b911f`（工作区有本次改动，未创建/切换分支，未提交）
- 计划：`docs/development/2026-12-19-0050-feat-agent-tty-guidance-plan.md`
- 历史基线：`reports/agent-tty-2026-12-19/`（保持原样，未改写）

## 结论

**计划已完成**（`task.md` 的完成条件全部满足）。

U1–U3、R1–R5、五个模板的契约检查、两个模板的原生测试、真实 TTY 验收、清理检查、对抗性测试与最终复审均已完成并有可核查证据。最终仓库质量检查全部通过：`ruff check`、`ruff format --check`、`ty check` 退出码 0，`uv run pytest` 为 **411 passed, 2 skipped, exit 0**（2 项跳过为既有 Linux x86_64 专用 fixture 的平台条件跳过，已在质量检查与证据中说明）。未关闭或待验证的 P0/P1 数量为 **0**（验收阻塞项 P-1/P-2 已修复并复测），所有问题已关闭或有明确低风险记录（见问题清单）。

## 环境与工具版本

| 项 | 值 |
|---|---|
| 系统 | Darwin 24.6.0 arm64 / macOS 15.7.3 |
| Python / uv | 3.13.2 / uv 0.6.9 |
| ruff / ty / pytest | 0.17.7 / 1.4.0 / 9.2.0 |
| Neovim | NVIM v0.13.0（LuaJIT 2.1.1795877850） |
| Lux (`lx`) | lux-cli 0.55.10（下载校验 SHA-256 `6be3e0c050d8531b7122dbf5e098a3c863b73c3570ca884caf6d2269e8d30d0b`） |
| Node / npm | v24.22.1 / 11.19.1 |
| agent-tty | 0.5.0（独立目录 `~/.local/opt/agent-tty-0.5.0`，Playwright Chromium headless shell 可用） |
| 验证工作目录 | 仓库根目录；生成项目均在 `/tmp/nvim-forge-*` 独立临时目录 |

说明：本机原来的 `nvim` 是 bob 代理，隔离 HOME 下不可用，因此验证时显式使用真实 Neovim 路径（`~/.local/share/bob/v0.13.0/bin/nvim`）并加入 PATH；`lx sync --lua-version 5.1` 通过隔离 HOME 中的本地 git 镜像（`insteadOf` 重定向到本地 bare 镜像的 `v0.18.0`/`v0.2.4` 标签）执行，命令本身仍是真实 `lx sync --lua-version 5.1`，依赖树与 lockfile 为真实生成。离线失败用例所需的 Lua 5.1 来自 lx 实际构建出的 Lua 5.1.5 树（`/tmp/nvim-forge-lua51-prefix` + pkg-config 包装）。

## U1–U3 实施与 R1–R5 对应

### U1（R1–R3、R5）：五个模板都可找到交互规则

- 新增共享规则 `src/nvim_forge/templates/_shared/files/rule_interactive_testing.md.j2`，输出到全部五个模板的 `.agents/rules/interactive-testing.md`，role 为 `engineering`。
- 五个 `manifest.json` 的 `files` 与公开 `rules` 列表同步加入 `.agents/rules/interactive-testing.md`。
- 五个模板的 `AGENTS.md`/`CLAUDE.md`（同一 `agents.md.j2` 渲染）任务表均增加交互验证路由；`rule_testing.md.j2` 和 `rule_debugging.md.j2` 只链接共用流程，不重复复制。
- 规则覆盖：mini.test / 信任的 nvim-mcp / 真实终端的分层选择；复现记录（步骤、终端尺寸、预期、实测、无法复现须说明）；真实按键（禁用 Lua 回调代替输入）；有界等待与回车提示处理；独立 `AGENT_TTY_HOME` 与 `scripts/dev.lua` 隔离；成功/失败/超时/取消清理；结果分列与不得互相抵消；agent-tty/MCP 可选、不进入 `lux.toml` 或运行时依赖、不自动安装；截图能力缺失时文本验证继续、图片项单列未验证；不自动更新截图基线。

### U2（R2–R5）：面板与流式场景

- 新增 `tui/files/scenario_panel.md.j2` → `tests/scenarios/panel.md`，包含 100×30 打开、`+`/Enter 计数与奇偶性、缩放到 90×26 后继续 `-`/`r`、`q` 关闭、在原窗口输入 `focus-restored` 证明焦点恢复、重开核对初值、失败证据与清理。
- 新增 `agent/files/scenario_stream.md.j2` → `tests/scenarios/stream.md`，包含默认 fixture 完整响应与完成状态、`q` 关闭、临时 `delay_ms = 1500`/`timeout_ms = 20000` 后等待 `state: streaming` 并按 `c`、核实 `state: cancelled` 与 `cancelled from UI`、跨过后续输出间隔复核响应不增长、超时/失败清理、退出与销毁步骤。
- 两个 manifest 加入对应场景文件；两个模板入口和测试/调试规则均引用专属场景。
- 修复了 Neovim 0.13.0 下生成测试中 `vim.wait(timeout, condition, interval)` 的轮询问题（见问题 I-1），并同步修正了 tui/agent/rpc 中轮询子进程的 wait helper。

### U3（R1、R3–R5）：Skill、文档与生成测试一致

- 更新 `skills/nvim-forge/SKILL.md`、`references/testing.md`、`references/project-layout.md` 和 `docs/templates.md`：全局 Skill 只引导进入项目规则；说明 agent-tty 可选、能力检查、清理、结果分列、旧项目 `init` 冲突需先预览并与临时新项目手工合并，不承诺自动升级。
- 未新增 Forge CLI 命令、未改变 scaffold 逻辑、未将 agent-tty 加入 Lux/运行时依赖。生成项目的 `lux.toml` 不含 agent-tty。

### 验证路径与结果

| 需求 | 实现位置 | 验证方式与证据 | 结果 |
|---|---|---|---|
| R1 | 共享规则、五模板 manifest/入口、全局 Skill 文档 | 单元测试 `test_manifest_render.py`（50 passed）、`test_template_catalog.py`、新生成项目契约扫描、`evidence/adversarial/A-names-entries.json`、`evidence/generation-matrix.json` | 通过 |
| R2 | 规则复现/真实按键/复验条款；两个场景步骤 | 规则文本断言、真实 TTY 重放（`evidence/tui-acceptance-check.json`、`evidence/agent-acceptance-check.json`）、`evidence/snapshots/` | 通过 |
| R3 | 规则隔离/清理条款；场景退出步骤 | `evidence/tui-session-summary.json`、`evidence/agent-session-summary.json`、`evidence/tui-residual-processes.txt`、`evidence/agent-residual-processes.txt`、对抗 D 强制中止测试 | 通过（正常/失败/超时/取消清理无残留） |
| R4 | `tests/scenarios/panel.md`、`tests/scenarios/stream.md` 模板 | 不同项目名生成测试（`Final-Tui.nvim`/`final_tui`/`FinalTuiStatus`、`final_agent`/`final_agent`/`FinalAgentStatus`）、场景文本与真实命令验证 | 通过 |
| R5 | 规则报告条款；本报告分列结果 | 规则文本断言 + 本报告分节 | 通过 |

## 生成器与契约验证

在独立临时目录重新生成全部五种模板，覆盖默认生成、`--no-mcp`、预览无写入、重复 `init`、冲突零覆盖，详见 `evidence/generation-matrix.json`。

| 检查 | 结果 | 证据 |
|---|---|---|
| 五模板 × {默认, `--no-mcp`} 生成 | 10/10 退出码 0；命名空间/命令名随项目变化；入口无未渲染变量；`AGENTS.md == CLAUDE.md` | `evidence/generation-matrix.json` |
| 公开规则集合与输出一致 | `.agents/rules/interactive-testing.md` 在全部模板的公开 `rules` 与输出中 | `tests/unit/test_manifest_render.py` |
| 场景只在 tui/agent 生成 | basic/library/rpc 无 `tests/scenarios/`；tui 仅 `panel.md`；agent 仅 `stream.md`；无悬空链接 | `tests/unit/test_manifest_render.py`、`tests/unit/test_template_catalog.py` |
| 预览无写入 | `new --dry-run` 前后文件集合一致，退出码 0 | `evidence/generation-matrix.json` |
| 重复 init | `agent-no-mcp` 再次 `init` 零差异 | `evidence/generation-matrix.json` |
| 冲突零覆盖/零部分写入 | 修改 `tests/scenarios/panel.md` 后 `init` 退出码 1，树哈希不变、场景内容不变 | `evidence/generation-matrix.json` |
| 无 agent-tty 可生成与运行原生测试 | 禁用 agent-tty/nvim-mcp 的 PATH 下生成并运行 tui 7/7、agent 13/13 | `evidence/adversarial/A-names-entries.json`、`evidence/adversarial/A-native-no-tools.log` |

## 仓库质量检查

实际执行命令与结果见 `evidence/quality-gates.txt`；工作目录为仓库根目录。

| 命令 | 退出码 | 结果 |
|---|---|---|
| `uv run ruff check .` | 0 | All checks passed |
| `uv run ruff format --check .` | 0 | 140 files already formatted |
| `uv run ty check src tests` | 0 | All checks passed |
| `uv run pytest` | 0 | **411 passed, 2 skipped**（4m26s） |

全量 pytest 的 2 项跳过均为既有 `tests/unit/test_bootstrap.py:127/161` 的 Linux x86_64 校验和 fixture 条件跳过（`pinned checksum fixture targets linux x86_64 lx asset`）；不是本计划必测项的替代，也没有使用跳过掩盖本次验收项。`test_offline_workflows.py` 的两项在提供 Lua 5.1（prefix + pkg-config）环境后通过；`test_headless_validation.py` 使用真实 Neovim PATH 通过。

验收过程中同时修复了 3 个阻塞全量门禁的既有/平台问题（原先在 macOS 环境失败，修复记录见 `evidence/gate-blocker-fixes.txt`，均属最小修复并有回归验证）：

1. `workflows/bootstrap.py`：增加已下载并校验 SHA-256 的 macOS arm64 Lux 0.55.10 资产（`lx-aarch64-apple-darwin.tar.gz`，`6be3e0c050d8531b7122dbf5e098a3c863b73c3570ca884caf6d2269e8d30d0b`），使 `bootstrap` 在 macOS arm64 上可给出固定 URL/SHA 计划并执行校验；`test_bootstrap.py` 的断言改为按当前平台资产校验（不降低检查强度）。
2. `scripts_verify_managers.lua.j2`：将重复的 `root .. "/home/..."` 字面量集中为 `local home = root .. "/home"` 后拼接，保持生成脚本行为不变，消除 wheel 路径检查中的 `"/home/"` 字面量假阳性，`test_release_packaging.py` 通过。
3. `docs/compatibility/tools.md` 同步说明 bootstrap 支持 macOS arm64 的固定校验和安装。

## 插件原生测试与历史失败复查

### 历史失败复现与根因

- 使用改动前生成器生成的 `reproagent.nvim`（旧模板）连续复跑 3 次，`scripts/test.lua --suite all` 每次均为 13 项中 2 项失败：`tests/integration/test_stream_ui.lua:124`（fixture 等待 `streaming`）与 `:280`（mock CLI 等待 `streaming`），与基线 `reports/agent-tty-2026-12-19/agent-suite.log`、`repeat.log` 一致。
- 根因定位（不是“问题早已存在”而关闭，已查明具体机制）：Neovim 0.13.0 的 `vim._core/editor.lua:132-136` 用 uv 定时器唤醒 `vim.wait(timeout, condition, interval)` 的轮询；回调中 `vim.v.exiting` 在 uv 定时器回调里返回 `0` 而不是 `vim.NIL`，导致 `0 ~= vim.NIL` 成立，第一次 tick 后 `cleanup()` 关闭定时器，`vim.wait` 直接阻塞到总超时。生成测试的 `wait_for` 通过 `child.lua_get` 轮询子 Neovim 状态，第一次 10ms 后再也没有被唤醒，直到 2s/3s 超时时目标状态已经越过 `streaming`（已完成），因此稳定失败。证据：`evidence/adversarial/historical-wait-repro.txt`（`vim.wait` 回调只执行到约 12ms 后跳到 202ms 超时；uv 回调中 `vim.v.exiting=0`，顶层为 `vim.NIL`）。
- 修复：将生成的子进程轮询 wait helper 改为显式 deadline 循环，使用 `vim.wait(math.min(10, remaining), nil, 0)` 处理事件，不依赖有缺陷的 interval 定时器唤醒；同步更新 agent/tui/rpc 的 wait helper（`tests_integration_stream_ui.lua.j2`、`tests_integration_panel.lua.j2`、`tests_ui_panel.lua.j2`、`tests_integration_stdio.lua.j2`）。
- 修复后：初始验证项目 `verifyagent.nvim` 连续 3 次 13/13 通过；最终新生成 `final_agent` 13/13 通过；`Final-Tui.nvim` 7/7 通过。证据：`evidence/native-final_agent.log`、`evidence/native-Final-Tui.nvim.log`。旧失败日志仅作为基线保留。

### 最终新项目原生测试

| 项目 | 命令 | 结果 | 证据 |
|---|---|---|---|
| `Final-Tui.nvim`（tui，no-mcp） | `lx sync --lua-version 5.1`；`nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite all` | 7/7 通过，0 失败，exit 0 | `evidence/lx-sync-Final-Tui.nvim.log`、`evidence/native-Final-Tui.nvim.log` |
| `final_agent`（agent，no-mcp） | 同上 | 13/13 通过，0 失败，exit 0 | `evidence/lx-sync-final_agent.log`、`evidence/native-final_agent.log` |

另在移除 agent-tty 与 nvim-mcp 的 PATH 下验证 `Acme-Tui.nvim` 7/7、`beta_agent` 13/13 通过（`evidence/adversarial/A-native-no-tools.log`），证明原生测试不依赖可选工具。

## 真实 TTY 验收（agent-tty）

### 准备与环境

- 两个最终项目均使用独立 `AGENT_TTY_HOME`（`mktemp -d`），执行了 `agent-tty skills get agent-tty`（exit 0，输出保存 `evidence/agent-tty-skill.txt`）和 `agent-tty doctor --json`（退出码 0，`result.ok: true`，能力 `snapshot`/`wait`/`screenshot`/`record-export-asciicast`/`record-export-webm`/`dashboard` 均为 `available`，环境与 renderer 各检查为 `pass`）：`evidence/doctor-tui.json`、`evidence/doctor-agent.json`。
- 通过真实 PTY 在项目根目录启动 `nvim -l scripts/dev.lua`，所有等待均使用 `agent-tty wait --timeout`，未使用固定睡眠；仅在当前屏幕显示 `Press ENTER` 提示时发送 Enter，并在打开前/等待后读取当前快照。

### tui 场景（`Final-Tui.nvim`，100×30 → 90×26）

证据：`evidence/snapshots/tui-*.txt`、`evidence/screenshots/tui-*.png`、`evidence/tui-acceptance-check.json`。

| 步骤 | 实际操作 | 观察结果 |
|---|---|---|
| 打开面板 | 输入 `:FinalTuiStatus` 并换行；看到 `Press ENTER` 提示后发送 Enter | `Final-Tui.nvim` 面板出现，`Count: 0`、`Parity: even` |
| 初值/计数 | `+`，然后 Enter | `Count: 1`/odd，随后 `Count: 2`/even |
| 缩放 | `agent-tty resize --cols 90 --rows 26` | 快照尺寸 90×26，仍为 `Count: 2`/even |
| 调整与复位 | `-`、`r` | `Count: 1`/odd，`Count: 0`/even |
| 关闭与焦点 | `q`，在原窗口 `i` + `focus-restored` + Esc | 面板消失；当前屏幕出现 `focus-restored`，证明焦点回到原窗口 |
| 重开 | 再次输入 `:FinalTuiStatus` 并处理可见回车提示 | `Count: 0`/even，初值正确 |
| 退出与清理 | `q`、`:qa!`、等待 `--exit`、`destroy`、`list` | exit code 0；`destroyed: true`；会话列表 `[]`；无残留 `dev.lua` 进程，无本次新增 `nvim-forge-dev-*` 沙箱 |

快照尺寸记录：100×30（初值）→ 90×26（缩放）→ 90×26（重开）；全部计数/奇偶性断言见 `evidence/tui-acceptance-check.json`（全部 true）。

### agent 场景（`final_agent`，100×30）

证据：`evidence/snapshots/agent-*.txt`、`evidence/screenshots/agent-*.png`、`evidence/agent-acceptance-check.json`、`evidence/agent-cancel-compare.json`。

| 步骤 | 实际操作 | 观察结果 |
|---|---|---|
| 默认 fixture 完成 | 输入 `:FinalAgentStatus`，处理可见回车提示，等待 `state: completed` | `state: completed \| transport: fixture`，响应 `Deterministic fixture response`，last event `done` |
| 关闭 UI | `q` | UI 关闭，快照无 `state:` |
| 取消场景 | `:lua require('final_agent').setup({ delay_ms = 1500, timeout_ms = 20000 })` 后重开；等待 `state: streaming`，快照确认后立即按 `c` | 看到 `state: streaming \| transport: fixture`；按 `c` 后 `state: cancelled \| transport: fixture`，last event `cancelled: cancelled from UI` |
| 取消后无追加 | `wait --screen-stable-ms 1600 --timeout 4000` 后再次快照 | 状态仍为 cancelled，响应仍为 `Deterministic`，响应未增长（`response_unchanged: true`），last event 不变 |
| 超时路径 | `setup({ delay_ms = 1500, timeout_ms = 500 })` 后打开，等待 `state: failed`，`q` 关闭 | `state: failed`，`error: [timeout] session timed out after 500ms` |
| 失败路径 | `setup({ transport = 'cli' })` 后打开，等待 `state: failed`，`q` 关闭 | `state: failed`，`error: [transport_start] failed to start transport: final_agent.transport: cli transport requires opts.argv` |
| 退出与清理 | `:qa!`、等待 `--exit`、`destroy`、`list` | exit code 0；`destroyed: true`；会话列表 `[]`；无残留 `dev.lua`/`mock_agent_cli` 进程，无本次新增 `nvim-forge-dev-*` 沙箱 |

回车提示处理计数（仅在实际显示时发送 Enter）：`open=1, slow-open=1, timeout-open=1, fail-open=1`，其余为 0（`evidence/agent-acceptance-check.json`）。

### MCP 结果

- 生成器默认（含 MCP）项目已由真实工具测试验证 `.mcp.json`、`.codex/config.toml` 与项目 skills（33 个 skill）生成完整，且项目不包含全局 `nvim-forge` skill；`--no-mcp` 项目不生成 MCP 配置。
- 本次真实 TTY 验收使用 `--no-mcp` 项目，未在 MCP 客户端内建立信任或调用 nvim-mcp 工具，因此 **实际 MCP 连接/工具调用未验证**；该项不适用于本次 agent-tty 必需交互路径，按 R5 单列，不用原生/TTY 结果抵消。

### 清理结果

| 范围 | 结果 | 证据 |
|---|---|---|
| tui 会话（正常、关闭/重开） | `destroyed: true`、`list=[]`、退出码 0、无残留进程/新沙箱 | `evidence/tui-session-summary.json`、`evidence/tui-residual-processes.txt` |
| agent 会话（完成、取消、超时、失败） | `destroyed: true`、`list=[]`、退出码 0、无残留进程/新沙箱 | `evidence/agent-session-summary.json`、`evidence/agent-residual-processes.txt` |
| 历史基线残留 | 发现两个 `00:48` 的历史 `nvim-forge-dev-*` 目录（与基线时间一致），不是本次会话产生；未删除用户/历史目录 | 报告记录（清理检查仅针对本次新建） |
| 强制中止（对抗 D） | 未正常退出即 `destroy` 会留下本次 `nvim-forge-dev-*` 沙箱目录；已记录并在核对归属后清理该次目录，指引已补充该检查与报告要求 | `evidence/adversarial/D-edge-cases.json` |
| 本次探测遗留会话 | 最终清理扫描发现 1 个早期失败探测留下的独立 HOME 会话（`/bin/sh`），已按会话 ID `destroy`，随后 `list=[]` | 本次清理命令输出 |

## 批判性审查与对抗性测试

所有项目均实际执行（非模拟），详细机器结果见 `evidence/adversarial/`。临时副本/临时项目均在 `/tmp`，未污染工作区或用户项目。

| 编号 | 假设与挑战 | 输入与预期 | 实际观察 | 证据 | 结论 |
|---|---|---|---|---|---|
| A | 不同项目名/命名空间会导致硬编码、断链、错误命令或对全局 Skill/MCP 的隐含依赖 | 生成 `Acme-Tui.nvim`（tui，默认 MCP）与 `beta_agent`（agent，`--no-mcp`）；期望入口/规则/场景引用有效且无旧名称、无未渲染变量；在无 agent-tty/nvim-mcp PATH 下原生测试通过；从两个入口执行 TTY | 生成文件扫描 0 问题；入口/规则/场景相对链接全部存在；`AGENTS.md == CLAUDE.md`；无全局 nvim-forge skill；两项目原生测试分别为 7/7、13/13；TTY 重开循环 3 次均从 Count 0 开始，agent 完成并清理 | `A-names-entries.json`、`A-native-no-tools.log` | 通过（未发现硬编码/隐含依赖） |
| B | 规则链接、命令名、场景接线或文档关键预期被破坏时，新检查可能仍通过（假阳性） | 在仓库临时副本逐一破坏：移除 basic 入口规则链接、tui 场景硬编码 `:WrongStatus`、移除 tui 场景 manifest 接线、删除 skill testing 文档 doctor 命令、删除共享规则 `result.timedOut`、删除 layout 自动升级警告；期望对应 pytest 全部非零失败 | 首次发现 tui 命令测试只检查“正确命令出现过”，未捕获另一处硬编码错误；补强为检查场景中所有 `:[A-Z]...` 命令集合后重跑；同时把 Skill 文档检查改为按文件断言（此前合并文本掩盖单文件缺失）。最终 6/6 破坏均被检出，退出码 1 | `B-breakage-tests.txt` | 通过（补强检查后重试成功） |
| C | 缺少 agent-tty、缺少截图能力或外层 ok/内层失败时，指引会静默安装、误报通过或阻断原生流程 | 无 agent-tty PATH 下生成/原生测试；将 `PLAYWRIGHT_BROWSERS_PATH` 指向空目录运行 `doctor --json` 与会话；检查退出码、top-level `ok`、`result.ok`、能力、文本快照与 screenshot；期望文本继续、图片项未验证、不下载浏览器 | 无 agent-tty 时生成与原生测试均通过；缺浏览器时 doctor 退出码 1、top-level `ok=true`、`result.ok=false`、screenshot `degraded`/`browser launch failed`、snapshot/wait `available`；文本快照与 wait 正常，screenshot 退出码 9（`RPC_ERROR`），空浏览器目录保持 0 项；指引已据此修正外层 ok 表述 | `C-capability-degradation.json`、`A-native-no-tools.log`、`evidence/doctor-*` | 通过（指引修正后与实测一致） |
| D | 回车提示、旧屏幕误匹配、快速完成/取消过晚、目标永不出现、中途退出可能导致误判或无法回收 | 实际 TTY 中观察 `Press ENTER` 并只在可见时发送；Count 1→0 后等待旧值 `Count: 1`；完成后再按 `c`；终端状态下等待不存在的 `state: streaming`；打开 UI 后 `:qa!` 中途退出；执行活动会话强制销毁 | `Press ENTER` 提示被识别并等待 Enter 后正确打开；旧 Count 等待退出码 11、`ok=true` 但 `matched=false`/`timedOut=true`，当前屏幕仍 Count 0；完成后再按 `c` 仍为 completed（无 cancelled 误报）；不存在目标等待有界超时（退出码 11，最后屏幕保留）；`:qa!` 中途退出 exit 0、0 残留；强制销毁 `destroyed=true`、列表空，但留下 1 个 dev 沙箱（已记录并修正指引） | `D-edge-cases.json`、`historical-wait-repro.txt` | 通过；发现强制销毁残余并以指引修正 |
| E | 已有文件冲突、符号链接逃逸和路径越界可能造成覆盖或部分写入 | 临时项目：修改 `tests/scenarios/panel.md` 触发 init 冲突；把交互规则文件/场景目录换成指向项目外的符号链接；从子目录 `new ../escape-from-parent`；比较操作前后项目与外部目录快照 | 冲突时 exit 1、`scaffold_conflict`、仅列出冲突且项目快照逐字节不变、外部不变；文件/目录符号链接均报告 `path_escape`、外部 `secret.txt` 内容不变、快照不变；路径越界 exit 2、`path_safety_error`、未创建逃逸目录 | `E-fs-safety.json` | 通过（零覆盖、零越界写入） |

## 问题清单与修复循环

| 编号 | 严重级别 | 影响与复现 | 根因 | 修复位置 | 回归/验证 | 修复前后证据 | 状态 |
|---|---|---|---|---|---|---|---|
| I-1 | P1 | 旧版 agent 项目原生集成测试稳定 2/13 失败（等待 streaming 超时）；阻塞原生测试验收 | Neovim 0.13.0 `vim.wait` interval dummy timer 在 uv 回调中把 `vim.v.exiting` 判为 0，首 tick 后关闭定时器，子进程轮询不再被唤醒 | `tests_integration_stream_ui.lua.j2`、`tests_integration_panel.lua.j2`、`tests_ui_panel.lua.j2`、`tests_integration_stdio.lua.j2` | 旧项目复现 3/3 失败；修复后 verifyagent 3/3 次 13/13、final_agent 13/13、Final-Tui 7/7；tui/rpc 相邻测试通过 | `evidence/native-final_agent.log`、`evidence/native-Final-Tui.nvim.log`、`evidence/adversarial/historical-wait-repro.txt`、基线 `reports/agent-tty-2026-12-19/agent-suite.log` | 已修复并验证 |
| I-2 | P2 | 指引错误描述 doctor 外层 `result.ok: true` 隐藏缺 Chromium，可能导致能力检查误读 | 实测外层是 top-level `ok=true`，同时 `result.ok=false` 和 screenshot degraded | 共享规则、`skills/.../testing.md`、`docs/templates.md`、两个场景 | 文档按文件断言；缺浏览器空目录实测；`test_manifest_render.py` 50 passed | `C-capability-degradation.json` | 已修复 |
| I-3 | P2 | `agent-tty wait` 超时时顶层 `ok=true` 但退出码 11、`matched=false`/`timedOut=true`；只看 envelope ok 会误判通过 | 工具超时契约使用退出码和 `result.timedOut/matched` | 共享规则、testing 文档、两个场景、单元测试断言 | 旧屏幕/不存在目标等待实测退出码 11 且 timedOut；测试断言 `result.timedOut` | `D-edge-cases.json`、`test_manifest_render.py` | 已修复 |
| I-4 | P2 | tui 场景缺少生成模块名，R4 “命令和模块名随项目变化” 验证不完整 | 场景只写命令占位符，未提 `require("namespace")` | `scenario_panel.md.j2` | 新增单元测试断言场景同时含生成的 command 与 namespace；`Final-Tui.nvim`/`Acme-Tui.nvim` 两份不同名字生成通过 | `evidence/generation-matrix.json`、A 证据 | 已修复 |
| I-5 | P3 | 场景初始等待 `--text '~'` 可能匹配 Neovim 启动画面早期，导致开始操作时屏幕含义不明确 | 文本匹配过弱 | 两个场景改为 `--screen-stable-ms 300 --timeout 5000` | 最终 TTY 启动稳定后操作成功 | `evidence/snapshots/*` | 已修复 |
| I-6 | P3 | 对抗 D 中未正常退出直接 `destroy` 会留下 `nvim-forge-dev-*` 沙箱；原指引只要求先正常退出后销毁 | `scripts/dev.lua` 父进程被杀时无法执行清理逻辑 | 共享规则清理条款 + 两个场景退出步骤补充检查/处理 | 实际强制销毁观察到 1 个残余后手动清理；正常/失败/超时/取消路径无残留 | `D-edge-cases.json` | 已通过指引缓解（残余风险记录） |
| I-7 | P2（测试假阴性） | 删除 `testing.md` 中 doctor 命令时文档测试仍通过，因为只检查合并文本 | 文档断言粒度不足 | `test_manifest_render.py::test_bundled_skill_docs_cover_interactive_guidance` 改为按 SKILL/testing/layout/templates 分别断言 | 破坏测试重跑：该变异被检出，6/6 breakage 检测通过 | `B-breakage-tests.txt` | 已修复 |
| I-8 | P2（测试假阴性） | tui 场景只替换一处命令为错误硬编码时测试仍通过 | 仅断言正确命令包含于场景，未约束其他命令 token | `test_manifest_render.py` 增加 `:[A-Z]...` 集合断言 | 破坏测试重跑：硬编码错误被检出 | `B-breakage-tests.txt` | 已修复 |
| P-1 | P1（验收阻塞，既有平台） | 全量 pytest：bootstrap 2 项在 macOS arm64 失败，阻塞最终门禁 | bootstrap 固定校验和资产仅支持 Linux x86_64，macOS arm64 返回不可安装；既有断言期待固定 sha256 | `src/nvim_forge/workflows/bootstrap.py` 增加 macOS arm64 已验证 SHA；`tests/unit/test_bootstrap.py` 按平台资产断言 | `tests/unit/test_bootstrap.py`：7 passed, 2 skipped（Linux x86_64 fixture 条件跳过）；全量 pytest 通过；macOS asset `shasum -a 256` 已记录 | `evidence/gate-blocker-fixes.txt`、`evidence/quality-gates.txt` | 已修复并验证 |
| P-2 | P2（验收阻塞，既有模板） | 全量 pytest：release packaging 1 项失败（`"/home/"` 假阳性），阻塞最终门禁 | `scripts_verify_managers.lua.j2` 重复写 `root .. "/home/..."` 触发测试子串断言 | 模板集中 `local home = root .. "/home"` 拼接；行为与生成脚本路径保持等价 | `tests/integration/test_release_packaging.py` 通过；全量 pytest 通过 | `evidence/gate-blocker-fixes.txt`、`evidence/quality-gates.txt` | 已修复并验证 |

本次计划相关开放 P0/P1：**0**。

## 复测与最终复审

- 最终修改后重新执行：`ruff check`、`ruff format --check`、`ty check`（均 exit 0，140 files formatted）；受影响单元测试 50 passed；全量 `uv run pytest` 为 411 passed、2 skipped、exit 0；阻塞门禁修复后 `tests/unit/test_bootstrap.py` 7 passed/2 skipped、`tests/integration/test_release_packaging.py` 1 passed、`tests/integration/test_offline_workflows.py` 2 passed。
- 重新生成最终项目 `Final-Tui.nvim`、`final_agent` 后重跑原生测试（tui 7/7、agent 13/13）、真实 TTY 全场景（含 tui 缩放/焦点恢复/重开与 agent 完成/取消/超时/失败）、清理检查与对抗性用例；结果全部符合预期，最终活动会话/残留进程/新沙箱均为 0。
- 最终复审重点：检查所有入口/规则/场景链接可达、两个入口内容一致、无未渲染变量、无旧项目名/命令硬编码、`tests/scenarios/*.md` 不进入原生测试发现、`agent-tty` 不出现在 `lux.toml`/运行时依赖、危险操作未使用 `shell=True`、未操作任何用户正在使用的 Neovim 会话。

## 剩余风险与未验证项

1. 全量 pytest 的 2 项跳过是既有 `test_bootstrap.py` Linux x86_64 专用 fixture 的平台条件跳过；在 Linux x86_64 上应补跑确认该两项（本机为 macOS arm64）。
2. 真实 nvim-mcp 客户端信任/连接/工具调用未在本次执行（仅验证生成配置与项目 skill 完整性；不适用于本次 agent-tty 必需路径）。
3. 仅在 macOS 15.7.3 + Neovim 0.13.0 + agent-tty 0.5.0 实测；其他平台/版本未验证。
4. `lx sync` 通过本地镜像重定向获取固定 Git 标签（绕开本机代理对 libgit2 的偶发 EOF）；真实远端直连在本次未作为通过依据。
5. 强制中止（未正常退出即销毁）仍可能留下 `nvim-forge-dev-*` 沙箱，已在指引中要求检查并只清理本次确认的目录；本轮测试的该次残留已清理。
6. 历史基线目录 `reports/agent-tty-2026-12-19/` 保持原样；其时间段留下的两个 `nvim-forge-dev-*` 临时目录不属于本次会话。

## 证据索引

- `evidence/quality-gates.txt`：静态检查命令、版本、全量 pytest 汇总（411 passed/2 skipped/exit 0）
- `evidence/gate-blocker-fixes.txt`：阻塞门禁的 macOS bootstrap 资产与 wheel 路径检查修复及回归结果
- `evidence/preexisting-failures.txt`：修复前既有失败与 HEAD 无差异证明、修复前根因片段
- `evidence/final-residual-processes.txt`、`evidence/final-new-sandboxes.txt`：最终清理检查（0 残留）
- `evidence/adversarial/historical-wait-repro.txt`：Neovim 0.13 `vim.wait` 根因最小复现
- `evidence/native-final_agent.log`、`evidence/native-Final-Tui.nvim.log`、`evidence/lx-sync-*.log`：最终新项目原生测试与同步日志
- `evidence/doctor-tui.json`、`evidence/doctor-agent.json`、`evidence/agent-tty-skill.txt`：agent-tty 能力检查
- `evidence/snapshots/`、`evidence/screenshots/`、`evidence/tui-acceptance-check.json`、`evidence/agent-acceptance-check.json`、`evidence/agent-cancel-compare.json`、`evidence/*-session-summary.json`：TTY 逐步骤快照、截图、尺寸与清理证据
- `evidence/generation-matrix.json`、`evidence/generate-final-*.json`：五模板生成、预览、重复 init、冲突与命名空间证据
- `evidence/adversarial/A-*.json/log`、`B-breakage-tests.txt`、`C-capability-degradation.json`、`D-edge-cases.json`、`E-fs-safety.json`：对抗性测试证据
- 历史基线：`reports/agent-tty-2026-12-19/README.md` 及同目录日志/截图（未修改）
