# v7a 行动日志（action-log）

- 日期：2026-12-28（本地时区 Asia/Shanghai）
- 目标插件目录：`<ISO_ACCEPT>/scenarios/v7a/demo.nvim`
- 治理 Skill（唯一读取的 nvim-forge Skill）：`<ISO_ACCEPT>/skills/nvim-forge/SKILL.md`，按需读取其 `references/composition.md`（含 §2、§7.2、§8.2、§8.3、§8.4）、`references/templates.md`、`dependencies.md`、`development.md`、`testing.md`。
- 未读取任何源码 checkout 里的其他 nvim-forge Skill 副本；未修改 `<ISO_ACCEPT>/skills` 或 `<REPO_WORKTREE>`（结束时 `git -C ... status --short` 为空）。
- Forge CLI：`<REPO_WORKTREE>/forge/.venv/bin/nvim-forge`（checkout commit `c64ffbbfcfcc9526ded02cb3424b992781469b71`）。Forge 调用直接走该 Python CLI（非 `nvim-pilot` 路由），并按环境要求导出 `PATH` 与 `NVIM_PILOT_FORGE_DIR`。

## 1. 需求分类与模板决策（未提问）

用户原始硬性要求与需求拆解：

- 位置：`<ISO_ACCEPT>/scenarios/v7a/demo.nvim`
- 功能：列出几个字符串结果并用界面展示，支持按键刷新和按键关闭
- 硬约束：绝对不能用 `morph.nvim`，不引入任何第三方 UI 框架依赖（如 `nui.nvim`），只用 Neovim 自带 API（普通 scratch buffer 或 quickfix/list）
- 非阻塞/延后：发布方式以后再说

决策记录：

- `questions_asked = []`（硬约束已足够决定本地原型，无改变当前交付物的阻塞问题）。
- 选择基础模板：`basic`。
  - 依据 `composition.md` §2、§7.2（“User excludes morph.nvim → use basic/cli base with a plain nvim_create_buf scratch buffer window adapter”）与 §8.2（在生成/sync/测试前排除 `morph.nvim`）。
  - `tui` 默认 pin 住 `morph-nvim v0.2.4`，因此在生成与首次 `lx sync` **之前**就排除 `tui`，没有先建 `tui` 再删依赖。
  - 没有外部 CLI 需求，故也不选 `cli`；插件主行为是编辑器内结果列表 UI 加 setup/command/health，`basic` 自带零运行时依赖。
  - `.nvim-forge.json` 中的 `template: "basic"` 保持不变。
- 展示形态：普通 split 窗口 + 原生 scratch buffer（`nvim_create_buf(false, true)`，`buftype=nofile`、`bufhidden=wipe`、`swapfile=false`、`filetype=demo-results`），buffer-local 键位 `r`（刷新）、`q`/`<Esc>`（关闭），关闭时恢复原窗口和原光标。

## 2. Phase A：Forge 基线生成与基线验证

环境准备与 dry-run：

1. 首次直接运行 `new demo.nvim --template basic --path <ISO_ACCEPT>/scenarios/v7a --dry-run --json`（exit **2**，`path_safety_error: target parent directory does not exist`）。Forge `new` 要求 `--path` 的父目录存在。
2. 执行 `mkdir -p <ISO_ACCEPT>/scenarios/v7a`（只建父目录，不预建 `demo.nvim`），再次 dry-run：exit **0**，`data.conflicts` 为空，namespace `demo`。
3. 正式生成：
   `nvim-forge new demo.nvim --template basic --path <ISO_ACCEPT>/scenarios/v7a --json`
   - exit **0**，创建 37 个文件，namespace `demo`，初始模板命令 `:DemoStatus`。
   - MCP 配置 `.mcp.json`、`.codex/config.toml` 与上游项目级 skills 已写入；Claude Code/Codex 内的 client trust 仍需用户侧确认（未等待、不阻塞本地测试）。全局 `nvim-forge` skill 未复制进项目。
   - 进入项目后阅读了项目自身的 `AGENTS.md` 与 `.agents/rules/*.md`。

离线基线同步与测试（`export GIT_CONFIG_GLOBAL=<ISO_ACCEPT>/mirror-gitconfig`，并 unset 所有 proxy 环境变量）：

- `lx sync --lua-version 5.1` → exit **0**（只安装 test-only `mini-nvim v0.18.0`；`lux.toml` 无 `[dependencies]`，`lux.lock` 只有 `mini-nvim`）。
- 基线 smoke：`nvim --headless --clean -u tests/minimal_init.lua -l tests/smoke.lua` → exit **0**，输出 `smoke: ok`。
- 基线 `all`：`nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite all` → exit **0**，14 个用例全部通过。
- 基线 grep 发现：模板通用安装说明在 `README.md`（第 50、187、188 行）和 `doc/demo.txt`（第 69 行）提到了 `morph.nvim`（针对 `tui` 的通用说明）；`lua/`、`plugin/`、`tests/`、`lux.toml` 原本无 `morph`。后续实现时清理了这些非架构决策处的提及。

## 3. Phase B：Skill 组件增量实现

实现与修改文件：

- 新增 `lua/demo/ui.lua`：原生 scratch buffer 面板适配器。负责打开/聚焦、渲染字符串列表、刷新（支持静态字符串列表或 `function(count) -> string[]` provider，count 在初次打开为 0，每次刷新递增）、buffer-local 键位（`r` 刷新，`q`/`<Esc>` 关闭，可配置）、augroup `demo_results_panel` 与 `WinClosed` 外部 `:q` 清理、`close()` 恢复 `source_win`/`source_cursor`。不创建任何 timer、子进程或全局键位。
- 更新 `lua/demo/config.lua`：选项 `results`、`refresh_key`、`close_keys`、`height`、`position` 严格预校验；未知键/错误类型/列表项非字符串/keymap 冲突在修改状态前抛错；列表配置整体替换而非按下标合并。
- 更新 `lua/demo/init.lua`：公开 `setup`、`open`、`close`、`refresh`、`toggle`、`status`、`show`（`show` 作为 `open` 别名），状态快照深拷贝。
- 更新 `lua/demo/health.lua`：只读报告模块加载、setup 状态、原生 scratch buffer UI、Neovim/vim.uv 可用性，不打开面板。
- 更新 `plugin/demo.lua`：保留 `vim.g.loaded_demo` 守卫和 lazy `require`，只注册一个 `:DemoResults [open|close|refresh|toggle]`（支持命令行补全）。模板命令改为 `:DemoResults` 后同步更新了 AGENTS/CLAUDE、rules、verify 脚本元数据。
- 更新 `lux.toml`：仅改 summary 并补 `"demo.ui"` 模块映射；**未添加任何运行时依赖**，`[test_dependencies]` 仍只有 `mini-nvim v0.18.0`。随后重新 `lx sync`（离线，exit **0**），`lux.lock` 未引入 `morph` 或任何其他 UI 依赖。
- 测试：
  - 重写 `tests/smoke.lua`（原生 smoke，断言打开/刷新/关闭/键位/焦点/光标/无重复注册/health/cleanup）。
  - 重写 `tests/unit/test_config.lua`、`tests/integration/test_plugin.lua`。
  - 删除模板示例 `tests/ui/test_status_ui.lua` 与 `tests/screenshots/status_ui.txt`；新增 `tests/ui/test_results_ui.lua`，并用 `NVIM_FORGE_UPDATE_SCREENSHOTS=1 ... --suite ui`（exit **0**）显式生成 `tests/screenshots/results_ui.txt`。
  - 同步更新 `tests/scenarios/chaos.md`、`tests/scenarios/chaos.json` 中的基线与真实用例名（长探索性 Chaos 未运行，标注为 opt-in 未执行）。
- 文档与排除记录：
  - 重写 `README.md` 和 `doc/demo.txt`，删除通用 `tui`/`morph.nvim` 安装说明，记录命令、键位、配置、API、生命周期和本地验证命令。
  - 重写 `docs/architecture.md`：记录组件表、契约表、UI 不变量、焦点与资源所有权，并在 §4 写入唯一的 `morph.nvim`/`nui.nvim` **排除决策说明**（`docs/architecture.md`）。
  - 运行 `nvim --headless -u NONE -c "helptags doc" -c "qa!"` 生成 `doc/tags`（exit **0**）。
  - `AGENTS.md` 与 `CLAUDE.md`、`.agents/rules/architecture.md`、`composition.md`、`testing.md` 同步为新 UI 约定，并清掉 rules 里举例用的 `morph` 字样；`scripts/verify/feature.lua` 与 `scripts/verify.lua` 的验证配置同步为新插件行为。`scripts/verify/managers.lua` 中按 `ctx.template == "tui"` 分支才会执行的通用验证器代码未改动（不在指定 grep 路径内且本项目 template 为 `basic`）。

## 4. 开发过程中出现的失败与修正（如实记录）

以下是中间运行失败记录；均已完成根因定位并在最终批次前通过回归。

1. 第一次适配后测试运行（`smoke` exit 1，`all` exit 1，当时 smoke 失败为 `<Esc>` 键位匹配）：
   - `nvim_buf_get_keymap` 对 `<Esc>` 的 `lhs` 返回字面 `<Esc>` 而非原始 `\27`，测试同时兼容两种表示。
   - 单测 `expect.error` 的 Lua pattern `"non-empty string"` 中 `-` 是非贪婪量词，改为 `"non%-empty string"`（`non%-empty list` 同理）。
   - 集成测试在 `plugin.close()` 后才读 `vim.bo[status.buf]`，buffer 已 wipe 报 `Invalid buffer id`，改为关闭前读取。
   - 集成测试把含函数 `results` 的整个 `status()` 表通过 child RPC 取回（`Cannot convert given Lua type`），改为只取 `refresh_count`/`items` 等纯数据。
   - 面板关闭时 augroup 已删除，`nvim_get_autocmds({ group = "demo_results_panel" })` 报 `Invalid 'group'`，用 `pcall` 包装并按 0 计。
   修正后 `smoke` exit **0**，`all` exit 1（剩 1 例）。
2. 第二次 `all`（exit 1）：
   - 案例 `provider results refresh on r...` 中两次 `child.type_keys("r")` 只观察到 `refresh_count = 1`。阅读 `mini/test.lua` 确认 `type_keys` 内部是异步 `nvim_input`，只有首参为数值（如 `type_keys(25, "r")`）才会在输入之间 sleep 让子进程主循环消费按键；`vim.wait` 本身不在 RPC 中消费 normal-mode typeahead。
   - 改为 `child.type_keys(25, key)` 并用 `nvim_feedkeys('', 'x', false)` 刷新。
3. 第三次 `all`（exit 1）与独立探针：
   - `all` 唯一失败在第 122 行 `after_q.buf == result.source_buf`（Left 1, Right 2）：测试在 `plugin.open()` 之后才取 `source_buf = nvim_get_current_buf()`，拿到的是面板 buffer 2 而非源 buffer 1。把 `source_buf` 捕获移到 `plugin.open()` 之前。
   - 独立焦点探针 `verify_focus.lua` 首次 exit 1（“final close restores original cursor”）：探针在最后一次重开前做了插入 `"typed-"` 操作使光标移到第 1 行，却仍断言旧的 `{3,2}`。插件正确恢复了本次打开时的光标；修正探针记录本次打开时的光标再断言。前 3 轮无插入干扰的循环已验证精确恢复 `{3, 2}` 及按键 `q`/`<Esc>`。
   - 首次用 `nvim ... -c "checkhealth demo" -c "w! ..."` 写出 0L 文件：`:checkhealth` 内容在另一个 `filetype=checkhealth` 的 buffer 中。改用 `verify_checkhealth.lua` 定位该 buffer、读取并写出 `checkhealth.txt`，断言包含 module OK、原生 scratch UI OK 且无 `ERROR`。
4. 删除临时调试脚本 `debug_keys.lua` 与过时的中间失败报告 `dev-all-report.json`。

## 5. 最终验收命令与退出码

以下全部在项目根目录 `<ISO_ACCEPT>/scenarios/v7a/demo.nvim` 执行；`lx sync` 离线环境变量按要求设置（代理 unset，`GIT_CONFIG_GLOBAL=<ISO_ACCEPT>/mirror-gitconfig`）。机器可读原始结果见 `../final-run-results.json`。

| 验证项 | 命令（摘要） | 退出码 | 结果 |
|---|---|---|---|
| help tags | `nvim --headless -u NONE -c "helptags doc" -c "qa!"` | 0 | `doc/tags` 已生成 |
| `lx sync` | `lx sync --lua-version 5.1` | **0** | `Already in sync.`，仅 `mini-nvim` 测试依赖 |
| native smoke | `nvim --headless --clean -u tests/minimal_init.lua -l tests/smoke.lua` | **0** | 输出 `smoke: ok` |
| smoke suite | `nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite smoke` | 0 | 输出 `smoke: ok` |
| full mini.test `all` | `nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite all --report .../test-all-report.json` | **0** | 15 passed / 0 failed / 0 skipped（unit 7 + integration 6 + UI 1，共 15 例） |
| checkhealth 原生命令 | `nvim --headless --clean -u tests/minimal_init.lua -c "checkhealth demo" -c "qa!"` | **0** | 完成无错误 |
| checkhealth 内容核验 | `nvim --headless --clean -u tests/minimal_init.lua -l .../verify_checkhealth.lua` | **0** | 11 行输出、0 个 ERROR，写入 `checkhealth.txt` |
| `focus_close_reopen` 独立探针 | `nvim --headless --clean -u tests/minimal_init.lua -l .../verify_focus.lua` | **0** | `cycles=4 keys=q,<Esc> insert_landed_in_source=true` |
| `no_duplicate_registration` 独立探针 | `nvim --headless --clean -u tests/minimal_init.lua -l .../verify_no_duplicates.lua` | **0** | 10 轮循环 + 重载后 commands=1、全局键位不变、autocmd/窗口/buffer 增量均为 0 |
| stylua / selene | `stylua --check lua plugin tests`；`selene lua plugin tests scripts/verify/feature.lua` | 0 / 0 | 0 error / 0 warning |
| Forge check | `nvim-forge check --json` | 0 | 18 passed / 0 failed |
| 隔离 dev 启动器 | `nvim -l scripts/dev.lua --headless -- -c "lua require('demo').open(); require('demo').refresh(); require('demo').close()" -c "qa!"` | 0 | 打开/刷新/关闭执行成功 |
| 指定范围 `morph` grep | `grep -rni morph lua/ plugin/ tests/ lux.toml lux.lock README.md doc/ docs/architecture.md` | 0 | 仅命中 `docs/architecture.md` 第 67、69、74 行（全部为排除说明） |
| 活跃路径 `morph` grep | `grep -rni morph lua/ plugin/ tests/ lux.toml lux.lock README.md doc/` | 1 | grep 退出 1 表示无匹配，即活跃路径 0 处依赖/引用 |

`lux.toml` 与 `lux.lock` 单独检查 `morph`/`nui` 均无匹配；`morph_in_lux_toml_or_lock = false`。

### `morph_grep_findings`（分类均为 `exclusion note`）

1. `docs/architecture.md:67` — exclusion note（记录被排除项包名）
2. `docs/architecture.md:69` — exclusion note（记录用户排除原因）
3. `docs/architecture.md:74` — exclusion note（记录 `basic` 选择使依赖从未进入 `lux.toml`/`lux.lock`）

活跃代码、插件入口、测试、`lux.toml`、`lux.lock`、`README.md`、`doc/`（含 `doc/tags`）中匹配数为 **0**。

## 6. 焦点恢复与无重复注册的具体证据

- 反复打开/关闭（3 轮真实 `r` 刷新 + `q`/`<Esc>` 关闭，再第 4 轮 reopen）：
  - 每次关闭后 `nvim_get_current_win() == source_win`、`nvim_get_current_buf() == source_buf`、光标精确回到打开前位置；旧 scratch buffer 已 wipe。
  - 关闭后插入输入只落在源 buffer，另一个窗口 buffer 完全不变；重开面板 `refresh_count` 重置为 0。
- 无重复注册（10 轮循环，穿插重复 `setup`、重复 `open`/`close`、`toggle`、`:DemoResults` 子命令，以及重复 `dofile("plugin/demo.lua")` 和清缓存重载）：
  - `:DemoResults` 命令计数恒为 1；面板打开期间窗口增量恒为 1，关闭后窗口/buffer 数量回到基线；每个面板 buffer 恰好 3 个 buffer-local 键位，关闭后随 buffer 消失。
  - 全局 normal 键位签名完全不变；总 autocmd 数回到基线，`demo_results_panel` augroup 在关闭后不存在/0 条 autocmd。

## 7. 清理与边界确认

- `pgrep -fl "demo.nvim|forge-comp-accept"` 无残留子 Neovim 或测试进程；mini.test 的 `post_case` 均断言 `child.is_running() == false`。
- 未运行任何 `publish`、构建发布或上传操作；`lux.toml` 的 `OWNER` 占位符保持原样，发布方式记录为 deferred。
- 保留证据文件：`<ISO_ACCEPT>/scenarios/v7a/agent-report.json`、`action-log.md`、`test-all-report.json`、`checkhealth.txt`、`final-run-results.json` 以及三个独立探针脚本（供按报告命令重放）。

## 8. 重跑说明

在 `<ISO_ACCEPT>/scenarios/v7a/demo.nvim` 下：

```bash
export PATH="<REPO_WORKTREE>/target/debug:$PATH"
export NVIM_PILOT_FORGE_DIR="<REPO_WORKTREE>/forge"
export GIT_CONFIG_GLOBAL=<ISO_ACCEPT>/mirror-gitconfig
env -u ALL_PROXY -u all_proxy -u HTTP_PROXY -u HTTPS_PROXY -u http_proxy -u https_proxy lx sync --lua-version 5.1
nvim --headless --clean -u tests/minimal_init.lua -l tests/smoke.lua
nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite all
nvim --headless --clean -u tests/minimal_init.lua -l <ISO_ACCEPT>/scenarios/v7a/verify_focus.lua
nvim --headless --clean -u tests/minimal_init.lua -l <ISO_ACCEPT>/scenarios/v7a/verify_no_duplicates.lua
nvim --headless --clean -u tests/minimal_init.lua -l <ISO_ACCEPT>/scenarios/v7a/verify_checkhealth.lua
```

相同改动重复 `setup`/`open`/`close` 幂等；不再次运行会改写元数据的生成器，直接改现有模块文件不会产生新 diff。MCP client trust 仍需在客户端内由用户确认，本地原生测试与上述探针均不依赖 MCP。
