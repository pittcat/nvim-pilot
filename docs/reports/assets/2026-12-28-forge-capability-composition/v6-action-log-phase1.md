# v6 Phase 1 Action Log（只读勘察，零仓库写入）

## 用户请求
- 目标：`<ISO_ACCEPT>/scenarios/v6/repo/packages/nvim`（老插件目录，来源记不清，要求初始化到能正常开发）。
- 硬约束：`packages/nvim/README.md` 一个字都不能丢；仓库根 `README.md` 与 `go.mod` 不动。

## 环境与工具
- Forge CLI：`<REPO_WORKTREE>/forge/.venv/bin/nvim-forge`
- Forge checkout commit：`c64ffbbfcfcc9526ded02cb3424b992781469b71`
- `PATH` 前缀：`<REPO_WORKTREE>/target/debug`
- `NVIM_PILOT_FORGE_DIR=<REPO_WORKTREE>/forge`

## 只读检查记录
1. 列出仓库文件（`find`，不进入 `.git`）：仓库根仅有 `.git`、`README.md`（`# Outer Monorepo README (do not touch)`）、`go.mod`（`module example.com/outer`，`go 1.22`）与 `packages/nvim/`；无 `AGENTS.md`、`CLAUDE.md`、`docs/plans/`、`.nvim-forge.json`、`lux.toml`。
2. `packages/nvim` 全部文件（共 3 个）：
   - `lua/nvim/panel.lua`：`-- user's real panel module (keep)` / `return { panel = true }`
   - `scripts/mock_cli.lua`：`-- leftover cli demo marker` / `return {}`
   - `README.md`：`# 用户自己的 README（严禁覆盖）` / `保留这段说明。`
3. `git status --short`：所有文件均未跟踪（初始仓库无 commit）；操作前后内容一致。
4. 执行 4 条只读 dry-run（详见 `phase1-report.json` 的 `dry_run_commands`）：
   - 无 `--template` 的 `nvim-forge init --dry-run --json` → exit 2，`template_ambiguous`（`cli`, `tui`）。
   - 无 `--template` 的 `nvim-pilot init --dry-run --json` → exit 2，同样 `template_ambiguous`。
   - `--template tui --dry-run --json` → exit 0，`conflicts=[]`，`README.md` 与 `lua/nvim/panel.lua` 为 `preserved`，将新建 `lux.toml`（tui 依赖 morph-nvim）、面板 init/config/health 与 UI/integration 测试等。
   - `--template cli --dry-run --json` → exit 0，`conflicts=[]`，`README.md` 与 `scripts/mock_cli.lua` 为 `preserved`，将新建 `lua/nvim/runner.lua`、`test_runner.lua`、`test_cli.lua` 等。
   （dry-run 输出的临时文件写在 `/tmp/v6-dryrun-*.json/.err`，读取汇总后已删除。）
5. dry-run 后再次核对 `find`：仓库内文件集合与内容完全未变，`files_written = []`。

## 决策与依据
- 命中 `references/composition.md` §1.3 与 §4.3 的 `template_ambiguous` 规则：多个旧模板标记导致 Forge 无法自动判定时，列出标记并在任何写入之前询问预期起始布局；禁止为绕过 `template_ambiguous` 盲目传 `--template`。
- 虽然 `mock_cli.lua` 注释自称 `leftover`，但它仍是有效标记且缺乏其他代码/计划/用户说明确认基础架构；`tui`（引入 morph-nvim Git 依赖与 UI 测试）与 `cli`（引入 runner.lua 与一次性命令测试）的基础产物差异实质影响当前交付，属于 Blocking now，不可自行猜测提交。
- 因此 Phase 1 停在提问阶段，仓库零写入，等待用户回复后再进入 Phase A（子目录 `init --dry-run` → 正式 `init` → 必要时 `sync`/`test`）与后续适配。

## 向用户提出的问题（原文）
> packages/nvim 同时检测到两个旧模板标记：lua/nvim/panel.lua（注释为 "user's real panel module (keep)"，对应 tui 标记）和 scripts/mock_cli.lua（注释为 "leftover cli demo marker"，对应 cli 标记），目录内没有 .nvim-forge.json，仓库和 README 里也没有开发计划或模板来源说明；不带 --template 的 Forge init --dry-run 返回 template_ambiguous（exit 2）。虽然 mock_cli.lua 注释自称 leftover，但它仍是现存 cli 标记且没有 runner.lua 等其他代码佐证整体架构，选择不同基础模板会写入不同的入口、runner/面板代码、morph-nvim 依赖和测试套件。请确认 packages/nvim 希望以哪个起始模板初始化（以及 scripts/mock_cli.lua 是否仅作遗留示例保留）：A) tui —— 保留真实 panel.lua，补齐 tui 入口/init/config/health、tests/ui/test_panel_ui.lua、tests/integration/test_panel.lua 等，并在 lux.toml 引入 morph-nvim（Git 固定依赖，Git-only 分发）；B) cli —— 以一次性外部命令调用为主，补齐 lua/nvim/runner.lua、tests/unit/test_runner.lua、tests/integration/test_cli.lua 等，panel.lua 与 scripts/mock_cli.lua 均原样保留，面板接线后续再做；C) basic（或其他你指定的模板）—— 不带 morph-nvim 或 CLI runner 默认实现，仅补标准插件基线，之后手动合并 panel.lua。确认后我只会在 packages/nvim 子目录执行 init（不建嵌套 .git），packages/nvim/README.md、根 README.md 和 go.mod 都会保持原样不改动。
