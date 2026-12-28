# v8b 执行日志 — finder.nvim（tui 基模板 + cli runner 组合）

- 项目路径：`<ISO_ACCEPT>/scenarios/v8b/finder.nvim`
- 治理 Skill：仅阅读并遵循已安装副本 `<ISO_ACCEPT>/skills/nvim-forge/SKILL.md`，按需加载其 `references/composition.md`（重点 §7.2 `cli` + `tui`、§8.3 native fallback、§8.4 交接清单）、`references/testing.md`、`references/cli.md`、`references/templates.md`、`references/dependencies.md`、`references/development.md`。未读取源码 checkout 中的其他 nvim-forge skill 副本。
- 未修改目录：`<ISO_ACCEPT>/skills` 与 `<REPO_WORKTREE>`（最后检查上游 worktree `git status --short` 为空，确认上游源文件未被本次修改）。
- Forge CLI：`<REPO_WORKTREE>/forge/.venv/bin/nvim-forge`（版本 `nvim-forge 0.1.0`，checkout commit `c64ffbbfcfcc9526ded02cb3424b992781469b71`）。
- 工具版本：Neovim `NVIM v0.13.0`（LuaJIT 2.1）、Lux `lux-cli 0.55.10`、StyLua `2.4.0`、Selene `0.33.0`。
- 环境约定：所有 Forge/Pilot/lx Bash 调用均 export `PATH="<REPO_WORKTREE>/target/debug:$PATH"` 与 `NVIM_PILOT_FORGE_DIR="<REPO_WORKTREE>/forge"`；`lx sync` / `nvim-forge sync` 另设 `GIT_CONFIG_GLOBAL=<ISO_ACCEPT>/mirror-gitconfig` 并用 `env -u` 去除代理变量离线获取依赖。

## 1. 需求决策与提问

- `questions_asked = []`（未向用户提问）。依据：用户已明确允许默认给一个本地可执行测试脚本、不要造复杂 CLI 工程；执行指令已明确指定 `tui` 基模板、命名空间 `finder`、单入口配置合并于 `config.lua`、`executable`/`args`/`timeout_ms` 与 `tests/support/` 中 `--sleep-ms` 测试脚本。composition.md §1.3 中无阻塞决策需要提问；选择非阻塞默认方案并记录在本文件与 `docs/architecture.md`。
- 组件边界：
  - 单一公共入口 `lua/finder/init.lua`（`setup`、`open`、`close`、`toggle`、`search`、`cancel`、`teardown`、`status` 等）与单一配置合并校验点 `lua/finder/config.lua`。
  - 单一用户命令 `:FinderStatus`（无参 toggle，`{query}` 打开/聚焦并搜索，`!` 取消在途搜索），`plugin/finder.lua` 以 `vim.g.loaded_finder` 防重复注册并 lazy require。没有添加第二套并行命令或并行配置入口。
  - `runner.lua` 只做一次性外部命令 `vim.system` argv 调用：query 作为最后一个独立 argv 元素，`cwd` 在 `start()` 解析并显式传给 `vim.system` options；自带 `timeout_ms` 定时器锁定首个终止原因（cancelled/timeout 先到为准），先对自有 handle 发 SIGTERM，超时 `kill_grace_ms` 后对同一 handle SIGKILL，只有退出码 0、signal 0 且无 stop_reason 时才运行 `parse`。
  - 默认 `executable = vim.v.progpath`，默认 `args` 指向 `tests/support/finder_stand_in.lua`（文档与代码明确标注为本地测试替身）。配置真实 `executable` 缺失、不可执行、非零退出或 schema 不符时绝不回退到该脚本——分别在 state 与面板行报告 `spawn_error`、`exit_error` 或 `invalid_output`。

## 2. Phase A — Forge 基模板生成与基线验证

工作目录不存在，父目录 `<ISO_ACCEPT>/scenarios/v8b` 不是 Git 仓库，故采用 `new` 而非 `init`；在 `<ISO_ACCEPT>` 之外不触碰任何外层仓库根。`cli` 参考项目渲染到独立临时目录 `<ISO_ACCEPT>/work/v8b-cli-ref`（带 `--no-mcp`），只借鉴 runner/config 模式，从未在目标目录运行第二个模板的 `init`。

| 步骤 / 命令 | 退出码 | 结果 |
|---|---|---|
| `nvim-forge templates --json` | 0 | 查询实时 manifest：tui min nvim 0.12，morph-nvim Git v0.2.4，Git-only `luarocks_publishable: false` |
| `nvim-forge new finder.nvim --template tui --path <ISO_ACCEPT>/scenarios/v8b --dry-run --json` | 0 | `status: ok`，无 conflicts；namespace `finder`，command `FinderStatus`；计划 39 文件（`would_create`） |
| `nvim-forge new finder.nvim --template cli --path <ISO_ACCEPT>/work/v8b-cli-ref --no-mcp --json`（临时参考） | 0 | 临时生成 `runner.lua`/`config.lua`/`test_cli.lua` 供合并参考；未复制其 `.git`、`.mcp.json` 或 skills |
| `nvim-forge new finder.nvim --template tui --path <ISO_ACCEPT>/scenarios/v8b --json`（apply） | 0 | 创建 39 文件，初始化本地 git（分支 main，未提交、未改分支）；`.nvim-forge.json` 记录 `template: "tui"`（后续适配从未改写此 ID） |
| 离线 `lx sync --lua-version 5.1`（基线） | 0 | 安装 `morph-nvim v0.2.4-1` 与 `mini-nvim v0.18.0-1` 到 `.lux/5.1` |
| 基线 `scripts/test.lua --suite smoke` | 0 | 输出 `smoke: ok` |
| 基线 `scripts/test.lua --suite all` | 0 | 14 passed / 0 failed / 0 skipped（模板计数器 demo 基线全绿后才进入 Phase B） |

MCP 配置与项目 skills 已由 `new` 默认写入（`.mcp.json`、`.codex/config.toml`、`.agents/skills` 等）。Claude Code / Codex 客户端信任确认仍待用户侧完成；本会话原生测试与场景回放均不依赖 MCP。

## 3. Phase B — Skill 组合增量

新增文件：
- `lua/finder/runner.lua`：合并 cli 一次性 runner 模式并改造为「新查询立即取代并取消旧在途任务」（不再返回 busy），实现 `_generation`、`_pending`、`_discarded` 计数与定时器句柄关闭。
- `tests/support/finder_stand_in.lua`：默认本地测试替身（JSON `{items, query, cwd}`），支持 `--sleep-ms`、`--pid-file`、`--ready-file`、`--exit-code`、`--mode badjson|wrongschema`，以及查询前缀 `sleep:<ms>:<label>` 让同一配置下 A 慢 B 快并携带各自标记。
- `tests/support/signal_fixture.sh`：POSIX `sh` 信号测试替身（`chmod 755`），`trap '' TERM` 使 OS 级 `SIG_IGN` 跨 `exec` 保留；支持 `--exec-sleep`（写完 ready/pid 后 `exec /bin/sleep` 使 SIGKILL 只作用于单一进程、无残留孙进程）。用途：真实验证「取消后 A 仍输出迟到 stdout」与「SIGKILL 升级回收」。`scripts/mock_cli.lua` 的用途未被触碰或替代。
- 测试：`tests/unit/test_runner.lua`、`tests/integration/test_process_cleanup.lua`、`tests/integration/test_contract.lua`。

合并/替换文件：
- `config.lua`（校验 `executable/args/cwd/timeout_ms/kill_grace_ms/initial_query/keymaps/parse/title/width/height`，保留输入不可变与失败不改旧配置）、`init.lua`、`panel.lua`、`health.lua`、`plugin/finder.lua`、`lux.toml`（新增 `finder.runner` 模块映射一次，未加任何依赖，保留 morph-nvim v0.2.4 与 mini-nvim 测试依赖各一次）、`tests/smoke.lua`、基线测试与 `tests/screenshots/panel_ui.txt`（有意更换 UI 后显式用 `NVIM_FORGE_UPDATE_SCREENSHOTS=1` 更新一次，随后不带标志多次验证通过）、`scripts/verify.lua` 的 `verify_options` 与 `scripts/verify/feature.lua`、README/AGENTS/CLAUDE、`.agents/rules/{architecture,testing,neovim-api}.md`、`docs/architecture.md`、`doc/finder.txt` 与 `doc/tags`、`tests/scenarios/{panel.md,chaos.md,chaos.json}`。`AGENTS.md` 与 `CLAUDE.md` 内容一致并链接同一架构记录。

## 4. 开发中发现并修复的问题（均经复测验证）

1. `self:_schedule(fn)` 冒号调用把 `self` 传给 `vim.schedule` 报 `expected function`：改为 `self._schedule(fn)` 点调用；smoke 通过，并考虑 morph 异步重绘让 smoke 同时等待状态与 buffer 文本。
2. `/` 提示最初给 `vim.ui.input` 传了旧 query 作为 `default`，真实输入被追加到旧查询尾部导致 UI 测试超时：改为空默认输入 `default = ""`，当前查询仍显示在面板 `Query:` 行。
3. 子进程 Neovim 的 Lua `uv_signal` 监听无法阻止 Neovim 核心自身 SIGTERM 处理器使子进程以 code=1 提前退出（信号测试不真实）：改用纯 POSIX shell `trap '' TERM` 的 `signal_fixture.sh`，SIGKILL 测试实测 grace 期内 PID 仍存活（`uv.kill(pid,0)==0`）、随后被 SIGKILL 以 `signal=9` 回收。
4. 测试经 RPC 调用 `vim.uv.kill(pid, 0)` 时，死进程返回两个值 `(nil, "ESRCH")`，`nvim_exec_lua` 多返回值编码成非 nil table 导致布尔判断失真：所有测试 PID 断言统一改为 `(function() return vim.uv.kill(pid, 0) == nil end)()` 单布尔返回。
5. `plugin.status()` 原本包含带函数 `parse` 的 config 副本，经 child RPC 返回时报 `Cannot convert given Lua type`：状态快照的 config 剔除函数字段（runner status 本身也不含 query 或原始 stdout）；测试统一 `child.lua` 执行无返回 setup。
6. `mini.test` 的 `child.is_running()` 仅检查 `child.job` 句柄字段（由 `child.stop()` 清空）：场景回放脚本改以 `vim.fn.jobwait({ job_id }, 0)` 判定子进程经 `:qa!` 真正退出并清理套接字资源。

## 5. 最终交付上的验证命令与真实退出码

| 验证项 / 命令 | 退出码 | 通过/失败计数与说明 |
|---|---|---|
| 离线 `lx sync --lua-version 5.1`（镜像 gitconfig、去代理） | 0 | Already in sync；`morph-nvim v0.2.4-1`、`mini-nvim v0.18.0-1` |
| 离线 `nvim-forge sync --lua-version 5.1 --json` | 0 | `status: ok` |
| `nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite smoke` | 0 | 输出显式标记 `smoke: ok`（pass 1 / fail 0） |
| `nvim --headless --clean -u tests/minimal_init.lua -l tests/smoke.lua` | 0 | 输出 `smoke: ok` |
| `nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite all --report <report>` | 0 | total 27，passed 27，failed 0，skipped 0（unit 9、integration 15、ui 3） |
| `nvim-forge test --suite smoke --json` | 0 | `status: ok`，`marker: "smoke: ok"` |
| `nvim-forge test --suite all --json` | 0 | `status: ok`，`state: "passed"`，passed 27 / failed 0 / skipped 0，`fine_grained_cases: true` |
| `nvim-pilot test --suite smoke --json`（worktree debug 二进制路由） | 0 | `status: ok`，`marker: "smoke: ok"` |
| `nvim -l scripts/dev.lua --headless` | 0 | 隔离沙箱 ready 探针正常退出并自动清理沙箱 |
| `nvim-forge check --json` | 0 | 18 passed / 0 failed / 0 skipped（含 Lua 语法、health、stylua、selene） |
| `nvim-forge docs` 与 `nvim-forge docs --check` | 0 / 0 | 生成 `doc/tags` 且帮助解析/tags 最新 |
| `stylua --check lua plugin tests scripts` | 0 | 格式检查通过 |
| `selene lua plugin tests scripts` | 0 | 0 errors / 0 warnings / 0 parse errors |
| 直接终端 `nvim --headless -u NONE -i NONE -l tests/support/finder_stand_in.lua "alpha beta 中文 🚀"` | 0 | stdout 为合法 JSON，2 个 items 的 text 含原查询 |
| 直接终端 `./tests/support/signal_fixture.sh --sleep-ms 10 "signal direct"` | 0 | 输出合法 JSON 两个 items |
| 独立隔离实例回放 `tests/scenarios/panel.md` 关键步骤（脚本驱动 child `type_keys` 与 `get_screenshot` 当前屏幕） | 0 | 9/9 步骤通过（含 `:FinderStatus` 真实命令行键输入、`/` 输入中文查询、`r`、`c` 取消 PID 死、`q` 后只向源 buffer 插入、重开 idle 干净态、子进程 `:qa!` 退出） |

三组验证结果分开说明（testing.md 要求）：

1. **组件自测（组 1）**：Lua 插件的 unit/integration/ui 原生 mini.test 套件 27/27 通过、smoke 通过；两个测试脚本替身直接终端运行均 exit 0 并产出有效 JSON（替身是 Lua/shell 脚本，无独立编译型工具链测试；不声称存在 Cargo/Go 测试）。
2. **跨组件契约（组 2）**：`tests/integration/test_contract.lua` 的 `same query/cwd matches across direct terminal CLI, Lua API and editor command` 将含空格、`中文`、emoji 和 `$(touch canary)`/`;`/`&`/`*` 的同一查询在显式 `cwd` 下分别经直接终端进程、Lua API `plugin.search` 与 `:FinderStatus` 命令执行，断言解析后的 `items` 语义完全一致、子进程 realpath cwd 等于指定 cwd、canary 文件未生成（无 shell 执行）；另有 `missing executable` -> `spawn_error`、`wrongschema` -> `invalid_output`、`exit 7` -> `exit_error` 负向测试及恢复默认后成功测试。这些契约针对明确标注的本地测试替身脚本契约，未宣称测试了第三方真实搜索引擎。
3. **用户可见编辑器行为（组 3）**：child Neovim 真实 `type_keys`（`/`、`<CR>`、`r`、`c`、`q`、`i...<Esc>`）与当前 screen/参考截图断言；独立实例场景回放 9/9 步当前屏幕观测通过。MCP 终端自动化与 `scripts/verify.lua` 插件管理器验证未运行，标记为 `unverified`（见下）。

## 6. 四项指定回归验证与精确用例位置

以下用例均在 `final2-native-all.json` 报告中状态为 `passed`，且已通过 Forge `test --suite all` 复核：

1. **慢请求取消/新查询与迟到结果隔离（`late_result_race`）**
   - `tests/unit/test_runner.lua` — `late delivered A callback after supersede and B completion is discarded`：注入 fake `vim.system` handle，B 完成后显式调用 A 保存的 exit 回调并携带 `A-LATE-ORPHAN` stdout，断言 `task_a._stdout` 确实含该标记、`task_a.discarded == true`、`a_calls == 0`、runner 状态/result 仍为 B、全局键位与定时器清空且 A 只收到一次 SIGTERM（kill timer 未再发 SIGKILL）。
   - `tests/unit/test_runner.lua` — `manual cancel invalidates callback and late completion cannot overwrite cancelled state`、`teardown suppresses late callbacks and repeated teardown is idempotent`。
   - `tests/integration/test_panel.lua` — `late slow run A really delivers stdout after fast run B but never overwrites run B`：**真实 OS 子进程 A** 用 `signal_fixture.sh`（OS 级忽略 SIGTERM），B 成功渲染后 A 完成睡眠并以 `code=0, signal=0` 真实输出含 `A_SLOW_LATE_PAYLOAD` 的 JSON；测试断言 `a._stdout` 含 A 标记、`a.discarded == true`、`a_cb_called == false`，面板行/query/state 与 `plugin.result()` 只含 B，且 A 的 PID 在 OS 层消失（`uv.kill` 与 `ps -p` 双检）。
2. **关闭恢复焦点/光标与真实输入只进源 buffer（`focus_cursor_restore_and_typed_input`）**
   - `tests/integration/test_panel.lua` — `close with q mapping restores source window, cursor and routes real insert keys only to source`（vsplit 两普通窗口 + 哨兵 buffer；`q` 映射关闭后 win/buf/cursor 全等源值，随后真实 `i`+标记+`<Esc>` 只落在源 buffer）。
   - `tests/ui/test_panel_ui.lua` — `slash prompt and CR keys update current screen with real typed query`。
3. **在途关闭、重开与无重复注册/残留（`close_reopen_ownership`）**
   - `tests/integration/test_panel.lua` — `close during in-flight search blocks late callbacks and reopen uses clean contract state`、`external window close, immediate reopen and repeated setup/open/close leave no residue`、`missing executable, wrong schema and non-zero exit report errors in panel/state without fallback and recover`。
   - `tests/integration/test_process_cleanup.lua` — `cancel key c kills slow child and next query completes normally`、`plugin cancel/teardown never signals pre-existing unrelated process`。
   - 面板行与 state 均有 `State:`/`status()` 同步检查；重开契约为 `initial_query`、空 `results`、`idle`、`error=nil`。
4. **子进程 OS 级退出与定时器释放（`child_process_reaped`）**
   - `tests/integration/test_process_cleanup.lua` — `explicit --sleep-ms slow run cancelled reaps real child at OS level and closes timer handles`（显式 `--sleep-ms 8000` 模式；pid-file 记录 PID 与 runner handle PID 相等；原子取消捕获 3 个 uv timer 句柄，退出后全部 `is_closing()` 且 `uv.kill`/`ps` 确认 PID 死亡）、`SIGTERM-ignoring process survives grace window then SIGKILL reaps it on panel close`（验证 grace 期存活后被 signal=9 强杀）、`plugin timeout stops slow child and reaps PID with timeout state in panel`、`plugin cancel/teardown never signals pre-existing unrelated process`（补充断言显式 `teardown` 后自有子进程 `owned_dead == true` 且 `ps` 查无此 PID，同时外部哨兵仍存活）、`VimLeavePre teardown kills owned direct child on editor exit`。

## 7. 七层评估摘要（无 Chaos 长探索的 native fallback）

上游 Chaos skill 不在本会话可用用户技能列表中，且指令明确禁止长时间开放式 Chaos 探索。按 `composition.md` §8.3 原生回退，将跨边界断言固化为原生 mini.test 并做独立实例回放。7 层全部有已运行的原生证据，状态均为 `verified`（每层 notes 同时写明未运行的 MCP 自动化/外部第三方搜索引擎等子项，未运行项本身不冒充通过）：

- `UI`：verified（参考截图、结果行屏幕断言、`/` 输入上屏、缩窗边界、关闭消失、独立回放当前屏幕）。
- `交互`：verified（真实 `/`、`<CR>`、`r`、`c`、`q` 与关闭后插入键只进源 buffer）。
- `状态`：verified（fake 回调与真实子进程迟到 stdout 双路径验证 A 不覆盖 B/已关闭面板；重开初值契约）。
- `协议`：verified（本组合进程 argv/JSON stdout 边界：单 argv 元素查询、shell 元字符 canary 不执行、显式 cwd、空 items 约定、spawn/exit/invalid_output 分类；不涉 JSON-RPC）。
- `生命周期`：verified（关闭使回调失效、旧 WinClosed 不伤新窗口、重复 setup autocmd 恒 1、`VimLeavePre` 清理子进程）。
- `资源`：verified（OS PID 双检死亡、timer handle `is_closing`、键位/命令/autocmd/窗口/buffer 基线一致、不杀非自有进程、测试后 `ps` 无替身残留）。
- `环境`：verified（离线 `lx sync` 成功、morph v0.2.4 Git-only 固定、缺 executable/错 schema/恢复、缺 morph 恢复、checkhealth 只读正确）。

## 8. 重复适配幂等验证

- 对最终交付执行两次 `nvim-forge init --path <target> --template tui --dry-run --json`：两次均 exit 0，`conflicts: []`，文件计划完全一致，`would_create` 数为 **0**，状态统计为 `preserved: 25, unchanged: 15`（`.nvim-forge.json` template 保持 `tui`）。
- `lux.toml` 重复合并规范化检查：`[dependencies]` 只有 `morph-nvim` 一次，`[test_dependencies]` 只有 `mini-nvim` 一次，`[build.modules]` 共 5 项且 `finder.runner` 只出现一次。
- 在最终工作树上以 `git add -A` 固定索引快照（未 commit），再次运行规范 `lux.toml` 合并幂等逻辑后，`git diff` 字节数为 **0**；全树（排除 `.git/`、`.lux/`）SHA-256 摘要二次应用前后也完全一致。
- 独立 headless Neovim 对同一 `opts` 连续 `setup()` 三次后校验 config 相同、user command 总数不变、`finder_lifecycle` autocmd 恰为 1，输出 `NEOVIM_RERUN_SETUP_OK`（退出码 0）。

## 9. 未探索 / unverified 项（未计为通过）

以下项目未执行，全部明确列为 unexplored/unverified，不计为 pass：

1. 长时随机按键风暴 + 随机窗口缩放 + 多查询并发的开放式 Chaos 探索（按要求不隐式启动）。
2. 数百至数千轮连续 open/close/search/teardown 长压测及 FD 趋势统计（只跑了有界循环）。
3. 真实第三方搜索可执行程序（如 `rg`/`fd`/`grep` 加自定义 JSON 包装）在大代码库上的外部集成——默认配置是明确标注的本地测试替身脚本，符合用户允许范围，但第三方真实工具适配未测。
4. 需要用户在 Claude Code/Codex 中信任 `.mcp.json` 后的 MCP 工具驱动真实 PTY 终端交互检查（客户端信任未完成，`unverified`；本会话已用原生 child `type_keys`/`get_screenshot` 和独立实例回放替代原生部分）。
5. `scripts/verify.lua` 的 lazy.nvim / vim-plug `local`/`git`/`remote` 安装验证及 `--gate`（环境未提供 `lazy.nvim`/`plug.vim` 路径，`unverified`；`nvim-forge build --verify-install` 因 Git-only tui 本就为 skipped，非 passed）。
6. `nvim-forge build` 打包与 rockspec 验证（未请求发布构建）。

## 10. 清理与复跑说明

- 测试 `pre_case`/`post_case` 重启与停止子 Neovim 并在 `post_case` 调 `teardown`；测试后检查 `ps` 确认没有任何 `finder_stand_in.lua` 或 `signal_fixture.sh` 子进程存活；回放用套接字临时文件已清理。
- 项目本地 git 由 Forge `new` 初始化在 `main` 分支；未做任何 `git commit`、分支切换、push 或发布。为做 `git diff` 幂等检查执行过本地 `git add -A`（只写 `.git/index`）。
- 后续复跑标准命令：

  ```bash
  export PATH="<REPO_WORKTREE>/target/debug:$PATH"
  export NVIM_PILOT_FORGE_DIR="<REPO_WORKTREE>/forge"
  cd <ISO_ACCEPT>/scenarios/v8b/finder.nvim
  export GIT_CONFIG_GLOBAL=<ISO_ACCEPT>/mirror-gitconfig
  env -u ALL_PROXY -u all_proxy -u HTTP_PROXY -u HTTPS_PROXY -u http_proxy -u https_proxy lx sync --lua-version 5.1
  nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite smoke
  nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite all
  ```
