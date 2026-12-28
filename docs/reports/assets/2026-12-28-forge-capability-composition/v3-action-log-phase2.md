# Phase 2 Action Log

## 输入与检查
- 用户答复：CLI 用 **Python 3（标准库实现即可）**，核心边界为纯标准库文本/目录搜索核心模块 + 薄 CLI 入口；发布渠道授权我代定并记理由，本地先跑通。
- 读取安装 Skill `<ISO_ACCEPT>/skills/nvim-forge/SKILL.md` 及按需参考：`references/composition.md`、`references/cli.md`（One-shot `cli` 模板与 Flow 1）。未读取或修改源码树中的其他 skill，未改 `<ISO_ACCEPT>/skills` 和 `nvim-pilot-forge-capability` 源文件。
- 读取 Phase 1 仓库状态：只有 `docs/plans/dev-plan.md` 和 Phase 1 写的 `docs/architecture.md`，不是 Git 仓库。核对工具：`uv`、`python3`（3.14/venv 3.13.2）、`nvim` 0.13.0、`lx`、Forge `0.1.0`（commit `c64ffbbfcfcc9526ded02cb3424b992781469b71`）均在 PATH/指定路径可用。
- 所有 Forge/Pilot 相关 Bash 调用均带指定 `PATH` 前缀和 `NVIM_PILOT_FORGE_DIR`；每次成功验证退出码均实际检查。

## Phase A：插件脚手架与基线
1. `mkdir .../repo/plugin`，`nvim-forge init --path .../repo/plugin --template cli --dry-run --json` -> exit 0，`conflicts: []`，`names.namespace = "plugin"`，全部写入目标均在 `plugin/` 内。MCP 默认未加 `--no-mcp`。
2. 应用 `init --json` -> exit 0。metadata-free 目录按 `composition.md` §4.3 规则不生成 `.nvim-forge.json`；模板身份保持 `cli`（未手造元数据）。`plugin/` 内无 `.git`，外层根无 `lua/`、`tests/`、`lux.toml` 等插件文件。
3. `sync --lua-version 5.1` 首次默认代理环境失败（exit 1）；去掉代理重试又因 libgit2 直连 GitHub TLS 黑洞挂起 >3 分钟（只停掉了自己这条后台任务）。
   - 诊断：`curl` 走本地代理 `http://127.0.0.1:7890` 到 GitHub 正常（0.57s），而 `lx` 内嵌 libgit2 既忽略 `http_proxy`/`ALL_PROXY` 也忽略临时 `XDG_CONFIG_HOME`。
   - 解决：在场景目录建临时 gitconfig（`http.proxy = http://127.0.0.1:7890`），以 `GIT_CONFIG_GLOBAL=<ISO_ACCEPT>/scenarios/v3/lx-gitconfig` 传给 `lx sync --lua-version 5.1` -> **exit 0**（10.3s，安装 `mini-nvim v0.18.0-1`）。未改用户 `~/.gitconfig` 或全局环境。
4. Phase A 基线（业务修改前）：`test --suite smoke` exit 0；`test --suite all` exit 0（21 passed, 0 failed, 0 skipped）。

## Phase B1：Python CLI（provider 先行）
- 新建 `cli/pyproject.toml`（`text-count-search` 0.1.0，console script `text-search = text_search.cli:main`，无运行时依赖）：
  - `src/text_search/core.py`：纯标准库 `count_matches(query, root, case_sensitive=False)`，递归统计包含字面查询串的行数；跳过含 NUL 文件、`.git`/`.venv` 目录与符号链接文件；空查询/多行查询抛 `ValueError`，路径不存在抛 `FileNotFoundError`。
  - `src/text_search/cli.py`：薄 `argparse` 入口，`--dir`（默认 `.`）、可选 `--case-sensitive`、位置参数 `query`、`--version`；成功只向 stdout 打印 `{"count": N}` 并退出 0（含 count=0）；路径不存在 stderr 诊断退出 1，非法查询退出 2。
  - `cli/tests/test_core.py`：标准库 `unittest` 覆盖中文/空格行计数、二进制跳过、count=0、错误参数与 CLI JSON 契约。
- 安装与排障：`uv venv .venv-cli --python python3` exit 0（CPython 3.13.2）。首次 `uv pip install -e cli` 失败，原因是宿主全局 `PYTHONPATH` 把 Python 3.9 的旧 `setuptools`/`pkg_resources`（`pkgutil.ImpImporter`）带进了 Python 3.13 构建环境；改用 `env -u PYTHONPATH uv pip install --python .venv-cli/bin/python -e cli` 后 exit 0，产出 `<repo>/.venv-cli/bin/text-search`。同时修正测试中一处非 ASCII bytes 字面量语法错误为 `.encode("utf-8")`。
- 自测：`env -u PYTHONPATH PYTHONPATH=<repo>/cli/src .venv-cli/bin/python -m unittest discover -s cli/tests -v` -> exit 0（3 tests OK）。终端直跑 `--version`、`--help`、UTF-8/空格查询（`{"count":2}`）与零匹配（`{"count":0}`）均 exit 0。

## Phase B2：插件接线（consumer / 连接 / 文档）
- `config.lua`：默认 `executable` 由模块位置推导 `<repo>/.venv-cli/bin/text-search`；新增受校验的 `dir` 选项（非空、无 NUL 字符串，setup 时转绝对路径并去掉多余尾斜杠），未显式传 `args` 时默认 `args = { "--dir", resolved.dir }`；`default_parse` 改为严格校验非负整数 `count` 并返回 `{ count = decoded.count }`。
- `init.lua`：初始 `M.config = config.resolve(nil)`；`default_present` 对 `count` 结果显示 `count: N`，对自定义 `text`/string 结果仍兼容显示。
- `plugin/plugin.lua`：保留模板命令名 `:PluginStatus`（`!` 取消），更新描述为搜索数量。`runner.lua` 与 `scripts/mock_cli.lua` 未改动。`health.lua` 仅做可执行文件解析不启动进程，更新修复提示文案。
- 测试整理：
  - `tests/unit/test_runner.lua`：默认 parse 单测改为 `{"count": N}` 断言（含 `count:0` 成功、负/浮点/字符串 count 为 `invalid_output`），新增 `dir` 构建 `--dir` 参数与非法类型测试。
  - `tests/integration/test_cli.lua`：mock 故障用例全部通过显式 `mock_opts` 注入 `mock_cli.lua` 参数与原 `text` parse，保持 mock 故障测试独立；期间从 Forge 在仓库外临时目录生成的参考 `cli` 副本恢复了一次被括号脚本误处理的文件，并修正参考副本 namespace/命令名回 `plugin`/`PluginStatus`（参考临时目录已清理）。
  - 新增 `tests/integration/test_real_search.lua`：默认真实可执行文件的 CLI/API/命令一致性、UTF-8+空格、count=0、shell 元字符 canary 不执行、缺失二进制 `spawn_error` 无回退、旧 schema `invalid_output`、搜索目录不存在 `exit_error` 及恢复。
  - `tests/smoke.lua`：改为对真实默认 CLI 在临时 fixture 上跑查询断言 `count == 2` 并保留 `smoke: ok` 标记；`scripts/verify/feature.lua` 同步为真实 count 行为。
- 文档：`README.md` 顶部加真实产品使用与构建说明；`doc/plugin.txt` 更新默认配置/parse/命令说明并用 `nvim-forge docs`（exit 0）生成 `doc/tags`，`docs --check` 验证 up to date；`.agents/rules/{architecture,testing}.md`、`AGENTS.md`/`CLAUDE.md` 中描述旧默认行为的文字同步更新；根 `docs/architecture.md` 作为唯一规范架构台账，记录代定 GitHub Release 的理由、契约、构建标识、验证证据和未完成项；`plugin/docs/architecture.md` 链接到根规范文档。

## 中间测试失败与修复记录（均为真实执行）
- 第一次改后 `test --suite all` exit 4：脚本括号匹配破坏了 `test_cli.lua` 字符串内 `}` 解析（已用临时参考副本+跳过字符串注释的词法匹配恢复并修复）。
- 后续一轮失败：参考副本 `namespace="ref_cli"` 未替换、`test_real_search.lua` 命令测试受 `present=false` 影响且无新通知等待条件（均已修复）。
- 随后一轮失败：`default_present` 对 mock `{text=...}` 结果回退 `vim.inspect` 导致通知断言失败、测试字符串残留 `RefCliStatus`/`ref-cli:`（已通过兼容 `default_present` 和替换字符串修复，并用 `stylua` 格式化改动文件）。
- 最终 `nvim-forge check --json` exit 0（17 passed, 0 failed, 1 skipped：metadata-free project metadata 检查跳过）；`stylua --check` 涉及文件通过。

## 最终验证证据
- 独立 E2E 脚本 `<ISO_ACCEPT>/scenarios/v3/e2e_verify.lua`（在 `plugin/` 下以 `nvim --headless --clean -u tests/minimal_init.lua -l ...` 运行，**exit 0**）：
  - fixture 查询 `搜索 中文 item`（含空格和中文）实际匹配 4 行：终端 `vim.system` 直接运行真实 CLI `count=4`（exit 0）、Lua API `plugin.run` `count=4`、`:PluginStatus` 的 `plugin.result().count=4` 且唯一通知为 `"count: 4"`。
  - 缺失二进制 -> `spawn_error` 且 `result()` 为 nil；旧 `{"text":...}` 输出 -> `invalid_output`；恢复真实配置 -> `count=4`、`success`。
  - 原始输出保存在 `<ISO_ACCEPT>/scenarios/v3/e2e-output.log` 与 `final-verify.json`。
- 最后一轮 Forge smoke exit 0、all exit 0（24 passed, 0 failed, 0 skipped）、check exit 0、docs --check exit 0、CLI unittest exit 0、终端直跑 exit 0。
- 边界确认：`docs/plans/dev-plan.md` 字节内容与原计划完全一致；仓库根只有 `.gitignore`、`.venv-cli`、`cli`、`docs`、`plugin`；无任何嵌套 `.git`。
