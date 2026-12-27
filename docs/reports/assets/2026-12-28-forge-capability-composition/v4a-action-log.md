# v4a 执行日志（action log）

## 0. 技能与环境约束遵循

- 只读取了指定已安装技能：`<ISO_ACCEPT>/skills/nvim-forge/SKILL.md`，按需读取了 `references/composition.md`（全文）和 `references/cli.md`（`One-shot CLI template` 与 `Composing a CLI with a Neovim plugin` 段落）。未读取源码 checkout 中的其他技能副本。
- 未修改 `<ISO_ACCEPT>/skills`，未修改 `<REPO_WORKTREE>` 源码文件（只读运行其 Forge CLI 与 git rev-parse，及其 worktree `nvim-pilot` 二进制）。
- 所有 Bash 调用 Forge/Pilot 相关命令时设置：
  `PATH="<REPO_WORKTREE>/target/debug:$PATH"`、`NVIM_PILOT_FORGE_DIR="<REPO_WORKTREE>/forge"`。
- 未执行任何 `git push` / 分支切换 / 用户配置修改 / 全局安装。

## 1. 需求分类与决策账本（questions_asked = []）

用户请求已明确给出全部关键架构决定，无阻塞待确认项，因此未提问：

- 已决定：Rust CLI（纯标准库）、包名 `rsearch`、目录 `cli/`、默认 release 产物 `cli/target/release/rsearch`；CLI flags `--dir`/`--query` 与 stdout JSON 契约。
- 已决定：纯 Lua 5.1 计算模块、位置在插件 `lua/rsort/core.lua`（对应 `<repo>/plugin/lua/rsort/core.lua`），不含 `vim`、不依赖 Rust；插件目录 `plugin/`、项目名 `rsearch.nvim`、namespace `rsort`、基础模板 `basic`；Lua API `require("rsort").search(opts)`、编辑器命令 `:RsortSearch <query>`（可加 `--dir`）。
- 已决定：真实二进制显式绝对路径调用，不依赖 PATH 同名程序、不回退 mock；`scripts/mock_cli.lua` 保留作可控故障测试；外部根目录干净、不嵌套 `.git`；架构文档 `repo/docs/architecture.md` 并从插件规则/README 链接；重跑不重复注册命令或依赖。
- 可推导/本 Agent 作出的非阻塞细节约定（均已在文档写明）：
  - CLI 遍历采用递归遍历普通文件（`is_file()`，跳过符号链接/非普通文件），跳过含 NUL 或非法 UTF-8 的文件；CRLF 去 `\r`，行号 1-based，相对路径 `/` 分隔，结果按 `(path, line)` 排序。
  - 参数错误 `exit 2`、目录不存在/非目录/I/O 错误 `exit 3`、零匹配 `exit 0`；空字符串 query 按子串语义匹配所有文本行；支持 `--dir=...`/`--query=...`、`--help`、`--version`。
  - 插件 `executable` 强制要求绝对路径（校验拒绝裸命令名），从结构上杜绝 PATH 查找。
  - 插件配置 `executable` 默认取相对 `config.lua` 位置推导的 `<repo>/cli/target/release/rsearch`（realpath 后为 `/private<ISO_ACCEPT>/scenarios/v4a/repo/cli/target/release/rsearch`）。
- 延后（不阻塞）：发布/打包渠道。

## 2. Phase A — Forge 基线生成与基线验证

1. 使用给定 Forge CLI：`<REPO_WORKTREE>/forge/.venv/bin/nvim-forge`（`nvim-forge 0.1.0`），Forge 仓库 commit `c64ffbbfcfcc9526ded02cb3424b992781469b71`。直接调用 `nvim-forge` CLI（未走 `nvim-pilot` 子命令路由）。
2. 在临时目录 `<ISO_ACCEPT>/work-v4a/ref-basic` 执行：
   - `nvim-forge new rsort.nvim --template basic --dry-run --json` → exit `0`。
   - `nvim-forge new rsort.nvim --template basic --json` → exit `0`（临时目录内由 Forge 自己执行了 `git init`，生成 `project_name=rsort.nvim`、`namespace=rsort`）。
3. 在临时目录 `<ISO_ACCEPT>/work-v4a/ref-cli` 执行 `nvim-forge new rsort.nvim --template cli --json` → exit `0`（只取 `lua/rsort/runner.lua` 模式参考与 `scripts/mock_cli.lua` 原样文件）。
4. 合入 `<repo>/plugin/`（`<repo>` 新建，不运行根目录 `init`）：通过 `tar --exclude=.git --exclude=.mcp.json --exclude=.codex --exclude=.claude --exclude=.agents/skills` 只拷贝基础工程文件，再把 `ref-cli` 的 `scripts/mock_cli.lua` 原样拷入。无嵌套 `.git`、无外部仓库根模板污染。
5. 调整 `plugin/.nvim-forge.json`：`template` 保持 `"basic"`，`namespace/module/entry_module` 保持 `"rsort"`，`project_name`/`names.project_name`/`names.repo_name` 改为 `"rsearch.nvim"`，`names.command_name` 改为 `"RsortSearch"`。

### `lx sync` 网络问题与离线依赖种子（如实记录）

- `env -u ALL_PROXY -u all_proxy -u HTTP_PROXY -u HTTPS_PROXY -u http_proxy -u https_proxy lx sync --lua-version 5.1` → exit `1`（约 76s）：`failed to connect to github.com: Operation timed out`，luarocks 回退 `mini-nvim-v0.18.0-1.src.rock` 返回 `404`。
- 带默认代理环境 `lx sync --lua-version 5.1` → exit `1`（同样错误）；`env -u ALL_PROXY -u all_proxy lx sync` → exit `1`。
- 诊断：`git ls-remote https://github.com/echasnovski/mini.nvim.git refs/tags/v0.18.0` 在 git `http.proxy`（`127.0.0.1:7890`）下约 1s 成功，而 `lx`（libgit2）clone 未使用代理导致直连超时。未修改全局 git/lx 配置。
- 处理：本机并行场景 `v4b` 的 Lux 树已有官方 `mini-nvim@v0.18.0-1` 完整安装（含 `lux.lock` 与 `sha256` source/rockspec 哈希）。将该官方目录原样复制到本插件 gitignored 的 `.lux/5.1/test_dependencies/5.1/`，并复制对应 `.lux` lock 与根 `lux.lock`。`lux.toml` 未改依赖（只有 1 条 `mini-nvim` test_dependency），`mini.test` 源码和 `scripts/test.lua` 执行逻辑均未改动。
- 种子后 Phase A 基线（改动业务代码前）验证：
  - `nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite smoke` → exit `0`（`smoke: ok`）。
  - 同上 `--suite all` → exit `0`（14 个模板基线用例通过）。
  - `nvim-forge test --suite smoke --json` / `--suite all --json` → 均 exit `0`。

## 3. Phase B — 组件实现与集成

### 新增文件（Repo 级 / CLI / 纯核心 / 验证脚本 / 文档）

- `cli/Cargo.toml`、`cli/src/lib.rs`、`cli/src/main.rs`、`cli/tests/cli_contract.rs`：纯 std 实现（手写 JSON 转义器保留 UTF-8 原文、递归搜索、行处理、退出码约定）；生成 `cli/Cargo.lock`（仅 `rsearch` 自身包，零 crates.io 包）。
- `plugin/lua/rsort/core.lua`：纯 Lua 5.1 模块（`validate`、`sort_matches`、`summarize`），全文 `vim` 字样出现次数为 0，深拷贝排序输出，不修改输入。
- `plugin/tests/pure_core_spec.lua`：无 `vim` 独立断言脚本（26 项断言，断言 `_G.vim == nil`），自带 `package.path` 推导。
- `plugin/scripts/verify_integration.lua`：可复现端到端与负向验证脚本，支持 `all` 或单独子用例。
- `repo/docs/architecture.md`（权威架构记录）、`repo/README.md`（外层仓库简介，链接架构文档）、`repo/.gitignore`。

### 修改/适配文件（插件目录 `plugin/`）

- `lua/rsort/runner.lua`：从 `cli` 模板 runner 派生，扩展 `Runner:start` 支持逐次 `opts.args` 和 `opts.cwd` 及 `sys_opts.cwd` 传入 `vim.system`。
- `lua/rsort/config.lua`、`lua/rsort/init.lua`、`lua/rsort/health.lua`、`plugin/rsort.lua`：适配 `basic` 的 `setup`/`status`/`show`/`health`/命令入口为 `rsort`/`rsearch` 行为。
- `tests/smoke.lua`、`tests/unit/test_config.lua`、`tests/integration/test_plugin.lua`、`tests/ui/test_status_ui.lua` 及参考截图 `tests/screenshots/status_ui.txt`；新增 `tests/unit/test_core.lua`、`tests/unit/test_runner.lua`。
- `lux.toml`：仅更新 summary 描述并在 `[build.modules]` 增补 `rsort.core`、`rsort.runner` 模块映射；`mini-nvim` 测试依赖保持唯一一条。
- `README.md`（插件）、`AGENTS.md`/`CLAUDE.md`（保持内容一致）、`.agents/rules/{architecture,composition,testing}.md`、`plugin/docs/architecture.md`（改为指向根文档的指针页避免竞争副本）、`doc/rsort.txt` 与 `doc/tags`（`helptags` 生成）、`scripts/verify.lua`/`scripts/verify/feature.lua`（同步 `RsortSearch` 与 `teardown` 清理，并由 `scripts/verify.lua` 显式传入绝对 `executable` 以兼容 manager 暂存拷贝）、`tests/scenarios/{chaos.md,chaos.json}`（同步命令与现有测试用例名）。

### 开发中发现并修复的真实问题

1. **Lua API 同步返回未走 core 汇总**：首轮 `verify_integration.lua` 发现同步 `search` 把 runner 原始 `parsed` 表直接赋给了输出，缺少 `per_file`/`file_counts`。重构为统一的 `process_result` 管道（同步与异步都经 `core.summarize`），并用深拷贝隔离缓存后修复。
2. **不存在目录作为 `vim.system` `cwd` 导致 spawn ENOENT**：最初把不存在的搜索目录直接设为子进程 `cwd`，导致 CLI 还没运行就被报 `spawn_error`。改为显式 `--dir <abs_dir>` 传目标目录，子进程 `cwd` 在目标目录存在时用它、不存在时用插件根目录；CLI 因此能正常按契约 `exit 3` 并在插件侧映射为 `exit_error`（保留 `exit_code=3`）。
3. **macOS `/tmp` 与 `/var` 符号链接 realpath 差异**：统一用 `uv.fs_realpath` 规范化插件根与搜索目录，避免 `/var` vs `/private/var` 比较不一致。
4. **测试脚本自身小问题**：Rust 字节字符串含非 ASCII、测试 `pre_case` 表达式语句语法、`expect.error` 模式中的 `-` 转义、Lua API 失败覆盖 `last_result` 断言假设错误（实际设计为失败保留上次成功结果，改为断言失败前后 `result()` 不变）均已修正并复跑通过。
5. 修复过程中曾因并行同时发出 Edit 与依赖该文件的 Bash 导致两次跑到旧文件；后续全部改为 Edit 完成后单独运行验证，最终结果均在最终落盘文件上顺序复跑确认。

## 4. 最终顺序验证结果（均在最终代码与文档落盘后执行）

| 验证项 | 实际命令（工作目录见括号） | exit code | 结果摘要 |
|---|---|---|---|
| rust_self_tests | `(repo)` `cargo test --offline --manifest-path cli/Cargo.toml` | 0 | 7 个 unit + 1 个真实二进制 integration 通过，0 failed；前置 `cargo build --release --offline` exit 0 |
| pure_lua_core_tests | `(plugin)` `lua5.1 tests/pure_core_spec.lua`（另跑 `luajit`） | 0 | `lua5.1` 26 断言通过；`luajit` 同样 exit 0 |
| cli_direct | `python3 evidence/terminal_cli_check.py <abs rsearch>`（不经过 Neovim 直接 spawn 终端进程） | 0 | 含空格中文 3 条精确匹配、JSON 引号/反斜杠/tab 转义、中文原样输出、单行 JSON、零匹配、exit 2、exit 3 全部断言通过；`verify_integration.lua cli_direct` 也 exit 0 |
| lua_api | `(plugin)` `nvim --headless --clean -u tests/minimal_init.lua -l scripts/verify_integration.lua lua_api` | 0 | Lua API 与 CLI 结果语义一致、per_file 正确、无共享可变状态、恢复测试通过 |
| editor_command | 同上 case `editor_command` | 0 | `:RsortSearch` 通知/quickfix/`--dir`/`--query`/默认目录/重复 setup 幂等均通过 |
| utf8_spaces_consistency | 同上 case `utf8_spaces_consistency` | 0 | `"alpha 中文 beta"` 在终端 CLI、Lua API、编辑器命令三者完全一致；引号+反斜杠+中文混合查询也一致 |
| missing_binary_spawn_error | 同上 case `missing_binary_spawn_error` | 0 | 不存在绝对路径 → Lua API 与命令均 `spawn_error`（无 mock 兜底），恢复真实路径成功，真实二进制 sha256 不变 |
| stale_binary_detected | 同上 case `stale_binary_detected` | 0 | 两种旧 schema/错误 schema 替身均 `invalid_output`，恢复真实路径成功，临时替身删除，真实二进制 sha256 不变 |
| native_smoke | `(plugin)` `nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite smoke` | 0 | `smoke: ok`；另 `nvim-forge test --suite smoke --json` 也 exit 0 |
| native_all | `(plugin)` `nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite all` | 0 | 17 passed / 0 failed / 0 skipped；另 `nvim-forge test --suite all --json` 也 exit 0 |

其他核验：
- 真实二进制 sha256：`4f36ea77cd12ff334437d92a098ed8a6abbc1d312f56e18efce52bd8a81e5936`（负向测试前后一致，产物未被替换或移动）。
- `<repo>` 顶层条目仅 `[".gitignore", "README.md", "cli", "docs", "plugin"]`，`<repo>` 内不存在任何 `.git` 目录。
- `plugin/.nvim-forge.json` 的 `template="basic"`、`namespace="rsort"`；`lux.toml` 中 `mini-nvim` 依赖声明只有 1 处；各规则/README 到 `../docs/architecture.md`（rules 用 `../../../docs/architecture.md`）的相对链接实际解析验证存在。
- Forge 重跑 dry-run：`nvim-forge init --path <repo>/plugin --template basic --dry-run --json` exit `0`、`conflicts=[]`、修改文件全部 `preserved`（仅默认 MCP 配置文件 `would_create`，未执行 apply）。

证据日志与 `final-run-summary.json` 保存在 `<ISO_ACCEPT>/scenarios/v4a/evidence/`（在 `repo/` 之外，不污染外部根目录）。
