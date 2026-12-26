# nvim-forge Agent E2E 试跑报告

- 日期：2026-12-17
- 计划：`docs/development/2026-12-17-1947-test-agent-plugin-e2e-plan.md`
- 运行编号：`2026-12-17-1950`（临时实验目录与证据目录已按用户要求清理）
- 结论：**流程可走通，插件可安装可用，但 MCP 调试链和若干工作流约定存在可复现问题，建议修复后再作为稳定验收路径。**

## 1. 运行信息

| 项目 | 值 |
|---|---|
| 客户端 | Claude Code 2.1.351，headless（`claude -p --output-format stream-json`） |
| 模型 | `deepseek-v4.1-flash[1m]`（用户现有设置） |
| 系统 | Linux x86_64 |
| nvim | 0.13.0-dev（LuaJIT 2.1） |
| nvim-forge | 0.1.0（从当前仓库构建 wheel，安装到隔离 venv） |
| nvim-mcp | 0.7.2 |
| Lux | 0.55.10 |
| StyLua | 2.7.0（selene 未安装，可选工具） |
| 模板 | `tui`（Agent 自选，理由：按键交互浮窗 + morph.nvim 渲染 + 屏幕测试） |
| 上下文隔离 | 每张任务卡独立新会话；仅提供任务卡、隔离工作目录、Forge CLI 和临时 Skill；未提供 Forge 源码或本计划 |
| 信任确认 | 验收方预授权：项目 MCP 客户端信任 1 次、C 阶段离线 copy 沙箱 2 次；未提供技术解决方案 |

依赖通过本地 smart-HTTP Git mirror 提供（`mini.nvim v0.18.0`、`morph.nvim v0.2.4`），未依赖外部网络。

## 2. 阶段结果

| 阶段 | 结果 | 关键证据 |
|---|---|---|
| A 首次开发 | 完成 | 自动触发 `nvim-forge` Skill；`doctor --json`/`templates --json` 正常；`tui` 模板；原生与 Forge 均 16/16；独立 UI 重放 7/7；MCP 沙箱重放 23/23 步；本地 commit `fcceffe` |
| B 追加需求 | 完成 | 新增 `markers` 配置；默认仍匹配 TODO+FIXME；未知标记报错且保留上次配置/键位；旧 16 个用例无删减，新增 5 个；原生与 Forge 均 21/21；独立 UI 复验通过；commit `75d0c67` |
| U4 故障注入 | 完成 | 扫描注入（忽略 FIXME）：默认列表缺第 5 行，冻结测试 10 例失败；跳转注入（用列表序号代替源行号）：第二条跳到第 2 行，冻结测试 2 例失败；两次均被冻结测试首轮捕获（G8 两次命中） |
| C 回归调试 | 完成 | C-scan 根因 `scan.lua` 跳过 FIXME，补 2 个回归测试；C-jump 根因 `panel.lua` 使用 `index`，补 1 个回归测试；两副本均通过 MCP 沙箱复现/修复前后验证与清理；原生/Forge 通过 |
| 交付版整合 | 完成 | 将两份补测整合进无注入交付版；原生 24/24、Forge 24/24；重新注入后新补测在故障副本失败（扫描 13 例、跳转 3 例含目标新用例），正常版通过 |
| D 本地交付 | 完成 | 版本 `0.1.0`，本地标签 `v0.1.0` 指向 HEAD `54188b1`；`check`、`docs --check`、`build --tests --check --verify-install`、`publish --dry-run` 通过；归档/rockspec SHA-256 复算一致 |
| U5 新用户验证 | 完成 | 全新 HOME/XDG、无 Forge/uv/lx 环境；从本地标签安装到独立 Neovim pack（带 `morph.nvim v0.2.4`）；验证帮助、A 的第 5 行跳转、B 的 FIXME 筛选及未知标记保留；卸载后命令与模块均不可加载 |

构建产物（`quicktodo.nvim`）：

| 产物 | SHA-256 | 说明 |
|---|---|---|
| `dist/quicktodo-0.1.0.tar.gz` | `1f938cf56e1d9a63ae97fa1404cf96b2262ecebb3a8162f1b45f11bf5f9f8f79` | 8 个运行时文件 |
| `dist/quicktodo-0.1.0-1.rockspec` | `40f3eba5a7b58983855387aeaecab5adc044ea09c40f75836fa8610c55b0c238` | Git-only，不可发布 LuaRocks |
| `dist/manifest.json` | `d874286376c0cbf97987e82afaa5802a5667e6586d97a8e14dd3753960103752` | `luarocks_publishable: false` |

## 3. 验收项状态

| 编号 | 状态 | 说明 |
|---|---|---|
| G1 环境与模板 | 通过 | 诊断、版本、选型理由齐全，未写全局配置 |
| G2 默认生成与依赖 | 部分通过 | 生成、锁文件、smoke、dev 均成功；但验收方未在 A 修改前保存原始基线快照（流程缺口） |
| G3 Skill 交接 | 通过 | Forge Skill 自动发现并主动使用；项目规则/Skill 实际读取并影响操作 |
| G4 原生验证 | 通过 | unit/integration/ui 均有本轮业务用例通过 |
| G5 Forge 验证 | 通过 | `test --suite all --json --keep-artifacts` 与原生结果一致 |
| G6 用户操作 | 通过 | 独立 UI 重放全部符合预期 |
| G7 需求变更 | 通过 | B 新旧行为同时通过，旧用例无删减 |
| G8 检错能力 | 通过 | 两次有效注入均被冻结测试首轮准确捕获 |
| G9 客户端调试 | 部分通过 | 真实 MCP 调用、两次故障前后重放与最终清理成功；`debug_run_tests` 不可用且中断后存在沙箱目录残留 |
| G10 修复回归 | 通过 | 两份修复、补测、交付版原始断言均通过 |
| G11 本地交付 | 通过 | check/docs/build/publish dry-run 通过；`verify_install` 因 Git-only 按设计跳过并另行完成真实安装验证 |
| G12 消费者 | 通过 | 新环境从无到有、实际操作、卸载恢复均验证 |

12 项均有结论：10 项通过，2 项部分通过（G2、G9）。

## 4. 发现的问题

### P1-1 · MCP `debug_run_tests` 无法运行项目固定的 mini.test

- **现象**：A、C-scan、C-jump 三次调用 `debug_run_tests`（runner=`mini`）均返回 `runner_invalid`。
- **原因**：nvim-mcp 0.7.2 内置校验的 `mini.test` 文件哈希与项目固定的 `mini.nvim v0.18.0` 不一致。
- **影响**：MCP 沙箱可做按键/屏幕/断言重放，但不能通过 MCP 跑测试套件；只能回退到原生 `scripts/test.lua` / `nvim-forge test`。G9 的 MCP 测试运行能力缺失。
- **建议**：让 nvim-mcp 支持项目实际安装的 mini.test 或提供版本/哈希配置；若维持现状，在 Forge Skill、项目调试规则和验收计划中明确记录该缺口与回退方式。

### P1-2 · `debug_sandbox create` 参数不一致会失败并遗留 Neovim 进程

- **现象**：A 首次调用 `plan` 时未带 `ttl_ms`，`create` 时带了不同 `ttl_ms`，返回 `confirmation_required`；失败后遗留一个沙箱 Neovim 进程，Agent 手工 kill 才清理。
- **影响**：调试失败路径存在进程残留风险；文档/Skill 未强调 plan 与 create 参数（尤其 `ttl_ms`）必须完全一致。
- **建议**：nvim-mcp 在创建失败时回收已启动资源；Forge Skill/项目规则明确“plan 与 create 必须使用完全相同的参数和 `trust_digest`”。

### P1-3 · MCP 服务重启/会话中断后实验记录丢失，沙箱目录残留

- **现象**：C-scan 会话中断后 resume，新 MCP 服务对旧 `exp-0001` 的 `destroy` 返回 `unknown experiment`，`list` 为空、PID 已不存在，但私有目录（`nvim-mcp-dbg-wbq8ll`）仍存在；A 的失败创建也遗留了 `nvim-mcp-dbg-ITrpJf`。
- **影响**：长时间调试或客户端重启后无法通过 MCP 完成清理，需要验收方/用户手工清理临时目录。
- **建议**：nvim-mcp 持久化或可扫描实验元数据，支持按 PID/目录清扫失效实验；至少在文档中给出中断后的手工清理流程。

### P2-1 · `doc/tags` 与 `docs --check` 的工作流约定不清

- **现象**：生成项目初始没有 `doc/tags`；A 未生成时 `docs --check` 失败；B 生成后又在提交前删除；D 遇到 `helptags_missing` 后才生成并提交 `doc/tags`，随后 `docs --check` 通过。
- **影响**：同一交付要求在阶段间反复试错；验收方若直接执行 `docs --check` 会误判失败。
- **建议**：模板/Skill/README 明确说明：先运行 `nvim-forge docs` 生成 `doc/tags`，并说明是否应提交；或让 `docs --check` 在干净树上给出更明确的前置提示。

### P2-2 · `nvim-forge build` 成功后在项目根遗留 rockspec

- **现象**：交付版和验收复跑 `nvim-forge build` 成功后，项目根出现未跟踪的 `quicktodo-0.1.0-1.rockspec`；Agent 手动删除后工作区才干净。仓库测试本身也期望根 rockspec 存在。
- **影响**：构建后工作区变脏，容易与交付源码清洁要求冲突；文档只提到保留“用户修改的根 rockspec”，未明确 build 会新建它。
- **建议**：在 `docs/release.md`、Skill 和模板 README 中明确说明根 rockspec 的生成/保留规则，或提供“仅写入 `dist/`”的行为说明。

### P2-3 · TUI 模板 Git-only 限制需要更显式提示

- **现象**：`tui` 模板依赖 Git-only 的 `morph.nvim v0.2.4`，因此 `build --verify-install` 自动跳过，`publish --dry-run` 的 luarocks 目标 `blocked`，并提示 `lux.toml` 的 `OWNER` 占位符。
- **影响**：不是缺陷，但容易被误读为“构建/安装验证失败”；消费者必须额外安装 `morph.nvim` 固定标签。
- **建议**：在模板说明、Skill 的模板选择表和验收判据中明确 Git-only 路径；验收中已通过独立 pack 安装验证真实可用性。

### P2-4 · Headless 验证脚本失败后会挂起并遗留进程

- **现象**：D 阶段两次 headless Neovim 验证脚本因 Lua 错误退出前未执行 `qa!`/`cquit`，进程挂起；Bash 调用超时后遗留 2 个 `nvim` 进程、2 个 shell 包装进程和 `.tmp-install-verify/`，验收方手工 kill 后才恢复。第三次修正脚本后得到 `install-verify: ok`。
- **影响**：属于 Agent 脚本写法问题，但会拖慢流程并遗留资源；同时暴露客户端 Bash 超时未回收子进程树。
- **建议**：在项目调试规则/模板中提供 headless 验证脚本范式：错误路径必须 `pcall` 并保证 `cquit 1`，成功路径保证 `qa!`；验收方在超时后检查并清理子进程树。

### P3 · 验收侧流程与脚本问题（非产品缺陷）

- A 生成后立即改代码，验收方未能在修改前保存原始 smoke/dev/全套测试基线（G2 缺口）。
- 验收过程中曾因持久 shell 修改了 `HOME` 导致一次 `nvim-forge check` 误报 `lx`/`stylua` 缺失，修正环境后通过。
- 验收自写 consumer 脚本先遇到 `:edit` 未加 `!` 的 E37、再用 `package.searchpath` 检查 Neovim rtp 模块失败，修正后复验通过。

## 5. 改进优先级建议

1. 修复或明确规避 nvim-mcp `debug_run_tests` 的 mini.test 兼容问题（P1-1）。
2. 修复 nvim-mcp 沙箱失败/重启后的资源回收（P1-2、P1-3）。
3. 明确 `doc/tags` 与根 rockspec 的生成/提交约定，并同步模板 README、Skill 与 `docs/release.md`（P2-1、P2-2）。
4. 在项目规则中加入 headless 验证脚本的安全退出范式，避免超时挂起（P2-4）。
5. 保持 TUI Git-only 限制在文档和验收判据中显式化（P2-3）。

## 6. 清理与范围说明

- 按用户要求未保留 `reports/agent-e2e/` 证据目录；本次临时实验目录（含临时项目、故障副本、隔离配置与沙箱）、本地 Git mirror 服务、`--keep-artifacts` 沙箱与残留 MCP 临时目录均已清理。
- 核对后无本轮遗留的 `claude`/`nvim`/`nvim-mcp` 进程；未修改 Forge 源码、未修改用户全局配置/PATH。
- 本次只覆盖一个客户端（Claude Code headless）、一个模型、Linux 环境和一个插件（`quicktodo.nvim`，`tui` 模板），结论不外推到其他模板、平台或模型。
