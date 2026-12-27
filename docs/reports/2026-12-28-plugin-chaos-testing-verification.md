# Neovim 插件 Chaos 测试交付验收报告

- 计划：`docs/plans/2026-12-27-2324-feat-plugin-chaos-testing-plan.md`
- U1 场景与能力核对：`docs/reports/2026-12-27-plugin-chaos-scenarios.md`
- 原始证据目录：`docs/reports/assets/2026-12-28-plugin-chaos/`
- 执行环境：macOS arm64（27.3.0）、Neovim v0.13.0、Lux 0.55.10、
  uv 0.6.9 / Python 3.13、cargo-nextest 0.9.140、StyLua 2.4.0、
  Selene 0.33.0（可选静态检查本机可用）、git 本地 smart-HTTP mirror
  （pinned `mini.nvim v0.18.0`、`morph.nvim v0.2.4`）。
- 版本控制：按单元提交（U1 `7fa400c`；后续 U2/U3/U4 及 U5 见仓库提交历史），
  未执行发布、远端推送或合并。

## 1. 交付摘要

- 新增独立项目级 Skill `nvim-chaos-test`，包含能力选测指南、七层验收模型、
  六个模板判据、证据与异步事件屏障规则、复现到离线回归的流程；共享安全/
  操作/UI 参考随 Skill 安装；`nvim-forge` 保持全局安装边界。
- 六个 Forge 模板均交付 `tests/scenarios/chaos.md`、`tests/scenarios/chaos.json`、
  测试规则指引、Agent 指南、可直接执行的离线 mini.test 用例及本地替身：
  - `basic`：prefix 通知、连续命令/重载、status 副本隔离、配置校验、命令/监听不累积。
  - `library`：空/边界/非有限数、输入不变、五项分两组保留尾项、弱引用释放、
    重载一致性、无 `vim` 独立 LuaJIT 进程。
  - `cli`：成功/错误通知、`!` 取消再运行、旧回调不覆盖、坏 JSON/错误类型、
    teardown/running、子进程/计时器释放、缺失可执行文件后恢复。
  - `tui`：重开计数/初始值、缩窗计数可见与窗口边界、双窗口焦点/光标/插入归属、
    强关后立即重开旧回调失效、资源基线、缺 `morph.nvim` 诊断与恢复。
  - `agent`：显式事件屏障与预定义本地故障模式、跨会话污染、迟到分块/重复
    done、订阅/计时器释放、替身失败后新会话恢复、取消键 UI 冻结与重开。
  - `rpc`：分片/逆序/重复/超时迟到按 ID 处理、挂起集合收敛、shutdown 后新
    客户端、进程/管道/计时器清理、服务提前退出终态与恢复。
- 未新增命令、套件、运行脚本、报告协议或 MCP 路由；默认 CI 只运行固定原生
  用例；随机探索与需要 Agent 判断的步骤留在场景与 Skill 中另行触发。

## 2. 单元完成情况

### U1 · 全模板场景和结果样例

完成件为 `docs/reports/2026-12-27-plugin-chaos-scenarios.md`：枚举六个
`manifest.json`，建立 42 格七层矩阵/场景 ID、每条正常基线和正常/故障/证据
不足三份预期结果，并核对 `replay.rs`、`sandbox.rs`、`reduction.rs` 实际支持
动作与限制，区分直接重放、本地替身、仅供交互观察三类。

### U2 · Forge 模板资产与 TUI 首例

- TUI 模板新增七层 criteria 资产，`rule_testing.md`、`panel.md`、`AGENTS.md`
  指向判据和测试数据；新增重开计数、缩窗、双窗口焦点/光标、强关重开、
  missing morph 与资源基线用例。
- 生成项目原生入口 `scripts/test.lua --suite all` 收集 **14** 个 mini.test
  用例，名称与 `chaos.json` 对应；删除目标断言时仓库门禁
  `test_chaos_criteria_report_deleted_assertion_as_coverage_gap` 报告覆盖缺口。
- 临时副本缺陷（重开后计数未清零）使 2 个断言失败（integration/UI），恢复
  实现后同例通过；验证不修改测试文件。

### U3 · Skill 驱动首次发现与回归

- `skills/nvim-chaos-test/SKILL.md` 与 `references/`（capabilities、
  seven-layers、templates、evidence、regression）新增并嵌入
  `src/skills/catalog.rs`；`nvim-plugin-dev`、`nvim-forge` 加入口；
  `tests/skills_catalog.rs`、`skills_install.rs`、Forge adapter/doctor/install
  测试同步至 12 个 Skill（11 个项目级 + 全局 `nvim-forge`）。
- 在临时 TUI 副本注入“重开后计数未清零”缺陷：从公开场景复现、经 MCP
  `debug_reduce_repro` plan/start/status/export 生成离线回归，并在无 MCP 的
  新树用同一生成用例验证（缺陷树 exit 1 / 期望断言失败，修复树 exit 0），
  详见 `v4-reduce-export.json`。可离线断言同时适配为项目原生 mini.test；
  屏幕/焦点/当前帧检查保留为独立交互验收（`v1-tui-mcp-frames.json`）。

### U4 · 六个模板专属场景与回归

每个模板均更新 manifest、测试规则、场景说明、离线用例和本地替身；每类至少
一项可检出临时缺陷（见 V1–V3/V8–V10）与一项故障后恢复检查（TUI morph
恢复、CLI 缺失可执行文件恢复、agent transport 失败恢复、RPC 服务退出恢复、
basic 非法配置后命令仍可用、library 重载后一致）。agent barrier transport
与 mock CLI、RPC mock server 仅接受预定义本地模式，故障开关只在测试资产中；
异步用例使用屏障/条件等待而非固定睡眠猜时序；默认正常模式保留对照测试。

### U5 · 安装、兼容性与联合验收

- 新增 `forge/tests/unit/test_chaos_completeness.py` 动态比对模板 ID、专属
  场景、Skill 判据与验收矩阵；缺项、证据缺失、误标 `not_applicable`、新模板
  未适配均失败。
- `test_templates_real.py` 在六个真实生成工程验证全部 chaos criteria 用例
  被收集且通过；新增 basic 真实套件、无场景旧工程保留原套件并在 `init` 后
  补齐缺失资产且不覆盖用户规则；`test_adapters`/`test_doctor` /
  `test_skill_installer` 与 Rust 安装测试覆盖新 Skill、升级与冲突。
- 生成项目静态检查兼容 Selene 0.33：`selene.toml` 更新为 `std = "vim"` 并排除 `.lux`，新增 `vim.yml` 提供 `vim`/`io` 全局声明；保留 undefined-variable 检查，对既有共享脚本的 lint 允许项显式列出。StyLua 按生成配置格式化新增测试。
- 打包资源：`src/resources.rs` 必需文件加入 `skills/nvim-chaos-test/SKILL.md`；开发构建优先使用所在源码 checkout 的 Forge 目录，安装二进制继续使用版本化资源包（`src/forge.rs`），避免旧全局资源遮蔽本次模板；
  `scripts/check-skills-package.sh` 资源清单和 12 项安装检查同步；Forge wheel
  模板资产由现有打包逻辑包含。
- 文档更新：根 `README.md`、`docs/skills/scenarios.md`、
  `skills/nvim-forge/references/{testing,project-layout,templates,mcp-integration}.md`、
  `forge/docs/{templates,testing}.md` 及六模板生成的 testing rules/AGENTS。

## 3. 验证矩阵 V1–V11

缺陷实验均先冻结测试文件，只改临时项目副本实现：保存三轮（正常基线、缺陷
失败、恢复实现）结果；核对失败用例名、首个失败位置/原因与恢复结果。原始
JSON 在 `docs/reports/assets/2026-12-28-plugin-chaos/defects.json`。

| 验收 | 实验与结果 | 证据 |
|---|---|---|
| V1 面板 | TUI 正常 14/14；重开计数缺陷命中 2 个断言（integration + UI），错误焦点缺陷命中焦点/光标恢复断言；两轮恢复后均 0 failed。MCP persistent Grid 100x30→90x26 帧显示 `Count: 2`、面板在屏幕范围内，关闭后源窗口/光标恢复且插入只进入源 buffer，清理确认。 | `defects.json` (`V1a`,`V1b`)、`v1-tui-mcp-frames.json` |
| V2 流式 | agent 缺陷将旧 A 尾块写入新 B，目标用例 `cancelled session late events cannot change the next session` 在缺陷轮失败（B 响应混入 `A-TAIL`），恢复轮 19/19 通过；UI 取消冻结/新会话无旧文本用例通过。MCP persistent Grid 当前帧捕获 UI 完成文本与关闭后 frames=0 并确认清理（`v2-agent-mcp-frames.json`）。若旧事件未投递按 Skill 记 `unverified`（证据规则明确禁止记 pass）。 | `defects.json` (`V2`)、`v2-agent-mcp-frames.json` |
| V3 RPC | 客户端忽略 ID 缺陷使逆序响应错配，命中 `out of order, duplicate and split responses match request ids` 与 `split chunks ...`；恢复轮 24/24 通过；正常实现无重复回调、下一请求可用。 | `defects.json` (`V3`) |
| V4 重跑 | 缺陷树步骤 5 `reopen resets count` 失败（`repro_failed_index: 5`，verdict `fail`）；`debug_reduce_repro` `plan→start→status(proven)→export` 生成 `tests/test_tui_reopen.lua` 等3文件；无 MCP 离线 runner 在缺陷树 exit 1/`expected_assertion_failed`、修复树 exit 0/`all_passed`；实验清理 `process_reaped`/`directory_removed` 为真。导出文件 `tests/test_tui_reopen.lua` 不在 `tests/{unit,integration,ui}/test_*.lua` 发现目录，默认 `scripts/test.lua` 不自动收集；同等断言已适配进项目原生 `tests/integration/test_panel.lua` 与 `tests/ui/test_panel_ui.lua`。视觉缺口：导出离线用例断言窗口/buffer/状态，不替代真实当前帧渲染断言；当前帧/焦点证据由 V1 MCP 帧与 UI 用例单独保留。 | `v4-reduce-export.json` |
| V5 反例 | 禁用观察能力：`agent_tty_backend::u2_missing_capabilities_and_cli_failures_never_start_target` 通过（`agent_tty` 未安装时报告缺失能力与 remediation）；交替成功/失败：`accept_reduction` R10 PASS（`flaky`，baseline kinds `other,pass,other`，不发布 proven）；耗尽预算：R14 PASS（launch bound 7，时间预算 170ms，`budget_exhausted`，unfinished 保留）。 | `v5-reduction.json`；cargo 定向输出 |
| V6 隔离 | 取消运行：R15 PASS（cancelled，活动 PID 释放，后续不再调度）；模拟清理失败：`agent_tty_backend::u3_ownership_record_and_unconfirmed_cleanup_report_residual` PASS；篡改已确认参数：`sandbox_lifecycle::confirmation_refusals_do_not_change_process_or_directory_baseline` 与 `debug_replay::v04_confirmation_config_steps_and_timeout_checks` PASS（baseline 进程/目录不变，参数变更不执行）；MCP e2e 验证 working Neovim pid/标记/行/命令哨兵全程不变，并覆盖 `confirmation_required`、错误 digest、超时 step 与 cleanup 报告；`debug_lifecycle::l01_revocation_during_wait_and_frozen_reads_returns_no_evidence` PASS 验证授权撤销后无证据外泄。 | `v6-cancel.json`；cargo 定向输出；`forge/tests/e2e/test_tui_mcp_debug.py` PASS |
| V7 兼容 | 普通非 Forge 插件可探索（Skill 明确 ordinary plugin/无迁移要求，catalog 测试断言）；无场景旧工程 `old-project` 用例：删场景/加自定义规则后旧套件 14/14，`init` 只创建缺失 chaos 文件并保留所有既有文件哈希，随后仍 14/14；全新安装、冲突、`--force` 与升级由 `skills_install` 20 passed 覆盖；全局 `nvim-forge` 不进入生成项目。 | `test_templates_real.py`、`tests/skills_install.rs` |
| V8 basic | 将 `status().config` 副本改成共享引用后，`status configuration copy cannot mutate the actual config` 失败（副本修改污染实际配置）；恢复后 14/14，命令仍显示原 prefix。 | `defects.json` (`V8`) |
| V9 library | `chunk` 丢弃不足一组尾项后，mini.test `chunk returns independent tables, preserves tail...` 失败且独立 `pure_lua_spec.lua` exit 1（五项分两组保留第五项失败）；恢复后 mini.test 9/9、pure spec ok。 | `defects.json` (`V9`) |
| V10 cli | 把错误类型 JSON 当成功后，`exit code, signal, empty, bad JSON and wrong field...` 与 unit `invalid output variants...` 失败；恢复后 21/21 通过，后续正常请求成功且错误类型被拒绝。 | `defects.json` (`V10`) |
| V11 七层完整性 | 6 模板 × 7 层 = 42 格；37 applicable + 5 `not_applicable`（均带依据：basic 协议，library UI/交互/协议，tui 协议）；每适用格有关联场景 ID、独立断言、可收集用例和证据；三种故障注入（缺证据、误标不适用、新增未适配模板）均被门禁拒绝。 | `test_chaos_completeness.py` (9 passed)；`docs/reports/2026-12-27-plugin-chaos-scenarios.md` |

逐模板覆盖汇总（覆盖率与通过率分开报告，`verified` 均为已执行且有证据的适用格）：

| 模板 | 适用 | 已验证 | 失败 | 未决/未验证 | 不适用 | 覆盖率 | 通过率 |
|---|---|---|---|---|---|---|---|
| basic | 6 | 6 | 0 | 0 | 1 | 100% | 100% |
| library | 4 | 4 | 0 | 0 | 3 | 100% | 100% |
| cli | 7 | 7 | 0 | 0 | 0 | 100% | 100% |
| tui | 6 | 6 | 0 | 0 | 1 | 100% | 100% |
| agent | 7 | 7 | 0 | 0 | 0 | 100% | 100% |
| rpc | 7 | 7 | 0 | 0 | 0 | 100% | 100% |
| **合计** | **37** | **37** | **0** | **0** | **5** | **100%** | **100%** |

## 4. 仓库门禁命令

| 门禁 | 结果 |
|---|---|
| `(cd forge && uv lock --check && uv run ruff check . && uv run ruff format --check . && uv run ty check src tests && uv run pytest)` | `uv lock --check`、`ruff check`、`ruff format --check`（145 files）、`ty check` 全部通过；完整 pytest **521 passed, 2 skipped**（2 项为 linux x86_64 固定夹具平台跳过，7:35），EXIT=0 |
| `cargo test --locked --test forge_cli --test forge_mcp --test skills_catalog --test skills_install` | 全部通过：forge_cli 9、forge_mcp 7、skills_catalog 13、skills_install 20；修复开发构建优先源码 Forge 后，routed/direct 生成与模板一致 |
| `bash scripts/check-skills-package.sh` | 通过（EXIT=0）：cargo package 46 必需文件、离线 release 构建、解包 crate 测试 62 passed、cargo binary 12 项 skills 列表/安装/冲突/升级检查与 `skills_lua: 12 checks passed`；`nix not found; Nix binary skipped` 记未验证 |
| `bash scripts/test-plugin-development.sh` | 通过（EXIT=0）：6 个并行 job 全部 PASSED（joint:rust、joint:forge、joint:native_all、joint:native_smoke、joint:evidence_self 39/39、joint:trace_viewer 52/0），候选二进制摘要前后一致，`first_failure: none` |

## 5. 跳过、受阻与未验证项（不计为通过）

- **可选 `agent_tty` 真实终端能力**：本机未安装 `agent-tty` CLI；缺失能力
  分支（V5）已验证报告与 remediation，未运行真实终端媒体/像素能力。TUI
  当前帧/焦点证据使用原生 persistent Grid 与真实子 Neovim 屏幕（非 `agent-tty`）。
- **真实外部服务/网络**：所有 Chaos 用例仅用本地预定义模式与临时目录；未对真实
  语言服务、Git 远端或用户数据执行扰动，符合计划边界。
- **平台与 Nix**：只在 macOS arm64 实跑；Linux/Windows、Nix 二进制（若本机
  `nix` 缺失，`check-skills-package.sh` 会明确跳过）、最低 Neovim 版本未逐项
  实跑，按原仓库门禁规则记录为未验证。
- **独立盲 Agent 审计**：本次由当前 Agent 按计划执行脚本化发现/复现/回归与
  缺陷轮次，未安排独立盲审 Agent；不宣称替代独立人工/Agent 评审。
- **报告语言与代码**：Forge 报告中文；CLI 命令/提交信息英文。
