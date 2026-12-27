# v5a Action Log — oldgrep.nvim 插件对接现有 `oldgrep` CLI

日期：2026-12-28
工作流依据：安装版 Skill `<ISO_ACCEPT>/skills/nvim-forge/SKILL.md`，按需加载 `references/composition.md`、`references/cli.md`、`references/templates.md`（未读取其他源码副本 Skill，未修改 `<ISO_ACCEPT>/skills` 或 worktree 源文件）。

## 0. 环境与只读勘察

- Forge CLI：`<REPO_WORKTREE>/forge/.venv/bin/nvim-forge`（`nvim-forge 0.1.0`，checkout commit `d13c791e12c3176d19015144f37ab456981ed35b`）。直接调用 Python `nvim-forge` CLI（未走 `nvim-pilot` 路由）。所有调用均设置要求的 `PATH` 与 `NVIM_PILOT_FORGE_DIR`。
- Neovim：`v0.13.0`；`lx` 可用；仓库 `<ISO_ACCEPT>/scenarios/v5a/repo` **不是 Git 仓库**（`git status` 报 not a git repository），故用 SHA-256 校验文件未改动。
- 阅读 `tools/oldgrep/oldgrep.py` 与根 `Makefile`：
  - `Makefile` 规则：`mkdir -p dist && cp tools/oldgrep/oldgrep.py dist/oldgrep && chmod +x dist/oldgrep`。
  - CLI 只接受恰好三个参数 `--dir DIR --json`；成功输出 `{"entries": [...], "total": N}`（直接子条目名、含隐藏项、按名称排序，文件和目录均包含），退出码 `0`；参数不符退出码 `2`（stderr usage）；目录不存在退出码 `3`（stderr `dir missing`）。
  - 结论：复用意图明确（用户已明确指定复用现有 `oldgrep`），查询词按工具实际能力映射为目标目录参数（`--dir` 的 `DIR`），在 README 与架构文档中明确说明不是内容/关键字过滤。无需提问，`questions_asked = []`；发布渠道用户明确延后。
- 修改前记录基线 SHA-256：
  - `Makefile`：`8ea5bb5190099536e81c349b6c530875e2053b9213dc27da754fea17fa35fc3e`
  - 根 `README.md`：`394095a93dc704a670bcf3c50ae9565f6832e57910dadc6d51fb49d71af41a67`
  - `tools/oldgrep/oldgrep.py`：`2c8443419b7ec302cffedb52e277672237d2c6a58f0abbf6eeeecf300db92fbf`
- 基线构建与直接运行：`make` 退出码 `0`；`./dist/oldgrep --dir . --json` 退出码 `0`（`entries=["Makefile","README.md","dist","tools"]`，total 4）；缺失目录退出码 `3`；`badarg` 退出码 `2`。

## 1. Phase A — Forge 基础工程生成与基线验证（未触碰外层根文件）

- 先试 `nvim-forge init --path <repo>/plugin --template cli --dry-run --json`（exit 0，conflicts=[]）：发现空目录 `plugin` 会让 `names.project_name = "plugin"`、`namespace = "plugin"`，与用户指定项目名 `oldgrep.nvim`（对应命名空间 `oldgrep`）不符；且 metadata-free `init` 不生成 `.nvim-forge.json`。
- 按 `composition.md` §4.2 参考合并流程：在仓库外临时目录 `<ISO_ACCEPT>/work/v5a-ref` 执行：
  - `nvim-forge new oldgrep.nvim --template cli --path .../v5a-ref --no-mcp --dry-run --json`（exit 0）
  - `nvim-forge new oldgrep.nvim --template cli --path .../v5a-ref --no-mcp --json`（exit 0）
  - 得到 `project_name = "oldgrep.nvim"`、`namespace = "oldgrep"`、`plugin/oldgrep.lua`、命令 `OldgrepStatus`。
- 将参考目录内容（`tar --exclude='./.git'`，无嵌套 `.git`、无 `.mcp.json`、无 `.codex/`）复制到新建空目录 `<repo>/plugin/`。外层仓库根仍只有原文件加 `plugin/` 目录。
- 基线测试（进入 `<repo>/plugin`）：
  - `nvim-forge test --suite smoke --json`：exit `0`（demo smoke `smoke: ok`）。
  - `nvim-forge sync --lua-version 5.1 --json`：exit `1` —— 拉取 `mini-nvim v0.18.0` 时 `github.com` 连接超时，luarocks 回退 URL 404（环境网络限制，不是项目代码问题）。
  - 首次 `nvim-forge test --suite all --json`：exit `3`（`mini.test is not available`）。
- 离线环境适配（仅插件本地测试环境）：
  - 在常见位置查找后发现机器上没有 `mini.nvim v0.18.0` 仓库副本，但 `nvim-luapad` 内嵌了独立的 `lua/mini/test.lua`（无其他 `mini.*` require）。将其复制到 gitignored 的 `plugin/.lux/5.1/test_dependencies/5.1/mini-nvim-local/src/mini/test.lua`（不修改 `lux.toml` 锁定声明、不改测试断言）。
  - 该内嵌 mini.test 版本用非链式 `vim.schedule` 预排所有用例，用例内 `vim.wait` 会嵌套触发后续用例和 `reporter.finish`，导致并发 `setup()` 互相杀掉子进程、报告未写完即退出。将 `plugin/scripts/test.lua` 的执行段改为**顺序逐用例调用 `MiniTest.execute({ case })` 并 `vim.wait` 等待完成**，汇总原样 JSON 报告后 `os.exit(exit_code)`。不跳过任何用例、不放宽任何 `expect`。
  - 复跑模板原生基线：`nvim-forge test --suite all --json` exit `0`（21 passed, 0 failed）。至此 Phase A 基线全绿。

## 2. Phase B — Skill 组件增量适配（真实 `dist/oldgrep` 接线）

增量清单与执行结果：

1. `lua/oldgrep/config.lua`：
   - 默认 `executable = <repo>/dist/oldgrep`（由模块文件位置推导外层仓库根，不用 PATH 同名程序），`args = {"--dir"}`，新增 `args_suffix = {"--json"}`（查询参数之后追加）与 `cwd = <repo>`（传给 `vim.system` 并作为相对 query 基准）。
   - `default_parse` 校验真实 JSON `{entries: string[], total: non-negative int == #entries}`，返回 `{ entries, total, text }`（`text` 为目录条目摘要供通知显示）。
   - 新增 `resolve_target_dir(query, cwd)`（空/nil -> `cwd`；绝对路径原样；相对路径 `<cwd>/<query>`）作为默认 `resolve_query`（可传 `false` 关闭映射供替身测试透传）。
   - 所有新增键均做类型校验，非法类型报错且不修改配置。
2. `lua/oldgrep/runner.lua`：
   - `Runner:start` 在 query 参数后追加 `args_suffix`，调用 `resolve_query(query, cwd)` 计算 argv 参数。
   - `vim.system(argv, { text = true, cwd = self._cfg.cwd }, on_exit)`；argv 始终为数组元素直传，不经 shell。
3. `lua/oldgrep/init.lua`：`run` 将原始 `query` 交给 runner，默认映射开启时在回调结果附加 `result.dir`（解析后的目标目录路径）；`resolve_target_dir` 导出供查询。`present` 默认通知仍用 `result.text`。
4. `lua/oldgrep/health.lua`：缺失可执行文件时 `vim.health.error` 的建议里加入 `make -C <repo_root>` 构建提示；仍只做 `exepath`/`executable` 只读检查。
5. `plugin/oldgrep.lua`：保留唯一命令 `:OldgrepStatus`（`!` 取消）和 `VimLeavePre` 清理与 `vim.g.loaded_oldgrep` 防重注册守卫，更新描述文本。
6. 测试与替身边界：
   - `tests/smoke.lua`：改为直接测默认真实 `dist/oldgrep`（仓库根列表含 `Makefile`，相对 query `tools/oldgrep` 返回条目），保留 `smoke: ok` 标记。
   - `tests/unit/test_runner.lua`：覆盖 `args_suffix`/`cwd`/`resolve_query` 校验与 argv/system opts 传递、`default_parse` 合法/旧 schema/计数不符/非字符串元素等拒绝用例；既有 runner 生命周期单测显式用单测文本解析 stub。
   - `tests/integration/test_cli.lua`：
     - **真实集成用例**（不覆盖 `executable`/`args`/`parse` 默认产品值）：含中文与空格目录 fixture 下直接 CLI vs Lua API vs `:OldgrepStatus` 结果一致；exit 3（缺失目录）与 exit 2（非法 argv）映射为 `exit_error`；缺失真实二进制 -> `spawn_error` + `checkhealth` 报错 + 无 mock 回退 + 恢复成功；不兼容旧输出/计数不符替身脚本 -> `invalid_output` + 恢复成功。
     - **故障注入用例**（显式标注 stand-in，通过 `mock_cli_opts()` 传 `scripts/mock_cli.lua` 与 `resolve_query = false`）：退出码/信号/badjson 分类、超时/取消/busy/忽略 SIGTERM 升级、teardown 与模块重载旧回调隔离、`VimLeavePre` 杀子进程、通知与泄露防护、`:OldgrepStatus!` 取消恢复。`scripts/mock_cli.lua` 文件本身未改。
   - `scripts/verify/feature.lua`：按其文件头注释同步更新管理器安装自检断言，显式使用标注的 stand-in 配置，避免依赖外层仓库布局。
7. 文档与帮助：
   - `plugin/README.md`（插件目录内 README，不是外层根 README）：写明真实 CLI 契约、`query` 到目录参数映射、argv/cwd、JSON schema、退出码映射、API、原生测试命令与离线环境说明。
   - `plugin/doc/oldgrep.txt`：同步更新帮助文档；`nvim-forge docs` 生成 `doc/tags`（exit 0），`nvim-forge docs --check` 通过（exit 0）。
   - `plugin/docs/architecture.md`：唯一权威组件契约文档（职责、路径、依赖方向、语言工具链、argv/stdout/stderr/cwd/env、退出码/终态、超时/取消/所有权、构建与验证命令、产物 SHA-256、产品 vs stand-in、延后项），并在 `AGENTS.md` / `CLAUDE.md` 同步链接与项目目标/模块表。`plugin/.nvim-forge.json` 保持 `template: "cli"`、`project_name: "oldgrep.nvim"`。

## 3. 验证结果汇总（真实退出码）

- `make -C <repo>`：exit `0`。
- CLI 直接运行（绝对路径和 `cwd` 下相对路径 `"目录 with 空格 中文"`）：均 exit `0`，两份 JSON 字节完全一致（`cmp` exit `0`）；缺失目录 exit `3`；错误参数 exit `2`。
- 独立 Lua API 脚本（`nvim --headless --clean -u NONE -l .../lua_api_check.lua`）：exit `0`（绝对/相对含中文空格 query、`tools/oldgrep` 与直接 CLI 结果 `entries`/`total` 深相等，打印 `LUA_API_CONSISTENCY_OK`）。注：首次运行时脚本内先改了 `cwd` 后查相对路径触发预期的 exit 3 断言（说明相对 `cwd` 解析生效），改为在默认 `cwd` 下查仓库子目录后通过。
- 全新编辑器命令验证（`nvim --headless --clean --cmd "set rtp+=<repo>/plugin" -u NONE -l .../editor_cmd_check.lua`）：exit `0`（`:OldgrepStatus` 与 CLI/API 一致、单次 INFO 通知；缺失目录 exit 3 映射为 `exit_error` + 单次 WARN 通知）。
- 缺失真实工具测试：临时将 `dist/oldgrep` 移到临时备份位置后运行 `missing_bin_check.lua` -> Neovim exit `0`，确认插件报 `spawn_error`/`start`、`result()` 为 nil、`checkhealth` 报 ERROR、无 mock 回退；立即移回原二进制后重跑 Lua API 检查 exit `0`。文件哈希最终一致。
- 原生测试最终：
  - `nvim-forge test --suite smoke --json` -> exit `0`。
  - `nvim-forge test --suite all --json` -> exit `0`（26 passed, 0 failed, 0 skipped）。
  - 原生 `nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite all --report ...` -> exit `0`（26/26）。
  - `stylua --check lua/ plugin/ tests/ scripts/` -> exit `0`；`nvim-forge docs --check` -> exit `0`；`nvim -l scripts/dev.lua --headless` -> exit `0`。
- 受保护文件最终复核：`Makefile`、根 `README.md`、`tools/oldgrep/oldgrep.py`、`dist/oldgrep` 的 SHA-256 与基线全部一致；外层仓库根无新增 `lux.toml`/`lua/`/`tests/`/`AGENTS.md`/`.git` 等文件。

## 4. 未决/延后事项

- 发布/分发渠道延后（用户要求）；未发布、未改 `lux.toml` 的 `OWNER` 占位。
- 沙箱内无法联网拉取 `mini-nvim`：离线 `.lux` 本地 mini.test 与顺序执行版 `scripts/test.lua` 已在 `plugin/README.md` 和架构文档标注；联网标准环境下执行 `lx sync --lua-version 5.1` 可恢复标准依赖。
- MCP 配置未合并进插件子目录；如需可后续在 `plugin/` 执行 `init` 补齐并由用户在客户端确认信任。
