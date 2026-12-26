# Phase 03 报告 — 可运行 Basic 模板与项目生成器

- 状态：**PASS**
- 日期：2026-12-17
- 平台：Linux x86_64（本地已验证）；macOS / Windows 未本地验证

## 1. 基线

- Phase 02 PASS，commit `93eff78`。
- 工具：nvim 0.13.0-dev（LuaJIT 2.1）、lx 0.55.10、nvim-mcp 0.7.2、git 2.43.0。

## 2. 实施内容

- 模板资源：`src/nvim_forge/templates/basic/manifest.json` + 22 个生成文件（Jinja2 模板，`importlib.resources` 读取，`StrictUndefined`，UTF-8/LF）。
  - 配置：`lux.toml`、`lux.lock`（由 `lx sync` 生成并提交）、`.luarc.json`、`.gitignore`、`stylua.toml`、`selene.toml`
  - 插件代码：`lua/<ns>/{init,config,health}.lua`、`plugin/<ns>.lua`
  - 文档/规则：`README.md`、`AGENTS.md`、`CLAUDE.md`（同一模板数据）、`.agents/rules/{architecture,lua-style,neovim-api,dependencies,testing,debugging}.md`、`doc/<ns>.txt`
  - 原生测试/开发：`tests/minimal_init.lua`、`tests/smoke.lua`、`scripts/dev.lua`
- 名称规范化（`scaffolding/naming.py`）：分别生成 repo/project 名、Lua namespace、Vim 命令名（PascalCase + `Status`）、LuaRocks 包名与 plugin 路径；支持 `.nvim` 后缀；拒绝穿越、Windows 保留名、非 ASCII 标识符、非法命名。
- 渲染与校验（`scaffolding/{manifest,render,validate}.py`）：清单校验、输出路径安全校验、重复输出与模板变量残留检测、禁止硬编码 home 路径、JSON/TOML 解析校验、真实 Neovim `loadfile` LuaJIT 语法校验。
- 生成器工作流（`workflows/scaffold.py`）：
  - `new`：目标存在默认拒绝；在目标父目录的临时 staging 中渲染+装 Skills+校验，再原子 rename 落地，失败不留半成品；成功后 Git 可用时 `git init`。
  - `init`：生成计划（create/unchanged/preserved/conflict/config update）；未覆盖既有业务代码；合并 MCP 配置；准备事务回滚；冲突时列出冲突并停止且不写盘；重复执行幂等；支持 `--dry-run`。
  - `templates`：输出 manifest 公开信息。
- MCP 集成（`scaffolding/mcp.py`）：默认预检 nvim-mcp 可用性/版本（>=0.7.2）/`skills` 子命令；写入 `.mcp.json` 与 `.codex/config.toml`（条目 `nvim`：`nvim-mcp --connect auto`，PATH 命令、无个人路径/凭证）；调用真实 `nvim-mcp skills install --dir` 安装项目 Skills 到 `.agents/skills` 与 `.claude/skills`，不复制源码目录；核对两份清单与内容一致；缺失/incompatible 时非零并提示安装、重试或 `--no-mcp`。
- 插件最小功能：
  - `setup(opts)` 类型/未知键校验、默认值合并、重复调用幂等、非法参数不污染旧配置。
  - `status()` 状态快照、`show()` 通知；`plugin/<ns>.lua` 轻量命令 `:<Command>`，回调内懒 `require`。
  - `health.lua` 实现 `:checkhealth <ns>`（模块加载、setup 状态、vim.uv、Lua 运行时）。
- CLI 接入 `new`、`init`、`templates`（`--dry-run`、`--no-mcp`、`--json`）。
- 文档：`docs/development/scaffolding.md`，更新根 `README.md`。
- 测试：单元测试 `test_naming.py`、`test_manifest_render.py`、`test_mcp_config.py`；真实工具集成测试 `tests/integration/test_scaffold_basic.py`。

## 3. 实际验证与证据

| 命令/场景 | 退出码 | 结果 |
|---|---|---|
| `uv run ruff check .` | 0 | All checks passed |
| `uv run ruff format --check .` | 0 | 67 files already formatted |
| `uv run ty check src tests` | 0 | All checks passed |
| `PATH="$LUX_TOOLS:$PATH" uv run pytest -q` | 0 | **183 passed**，0 failed，0 skipped |
| `nvim-forge templates --json` | 0 | `ok`，模板 `['basic']` |
| `nvim-forge new awesome.nvim --dry-run --json` | 0 | `dry_run=true`，22 个 `would_create`，`mcp.planned=true`、`installed=false`，目标目录不存在 |
| `nvim-forge new awesome.nvim --json`（父目录含中文+空格） | 0 | 22 文件；names：namespace `awesome`、command `AwesomeStatus`、rock `awesome`；MCP 安装 33+33 文件；git 初始化 true |
| 外部 cwd 执行 `nvim --headless -u <proj>/tests/minimal_init.lua -c "lua dofile(<proj>/tests/smoke.lua)" -c "qa!"` | 0 | stdout `smoke: ok` |
| 在生成项目执行 `lx sync --lua-version 5.1 --no-progress`（隔离 HOME/XDG） | 0 | `lux.lock` 生成且 JSON version 2.0.0，`.lux/5.1` 存在；第二次 sync 后锁文件字节不变 |
| 生成项目 `checkhealth <ns>` / `helptags doc` / `scripts/dev.lua --headless` | 0 | 命令、docs/tags、隔离 dev 实例输出 `dev: ready` 均正常 |
| `nvim-forge init --json` 连续两次 | 0 | 第二次全为 unchanged/preserved，树快照无差异 |
| 已有自定义 `AGENTS.md` 执行 `init` | 1 | `scaffold_conflict`，`details.conflicts=[AGENTS.md]`，目录无新增文件 |
| 缺 nvim-mcp 环境执行 `new needs.nvim --json` | 3 | `nvim_mcp_unavailable`，hint 含 `--no-mcp`，目标未创建 |
| 同环境 `new needs.nvim --no-mcp --json` | 0 | 生成成功，无 `.mcp.json`；随后默认 `init` 补齐配置与 Skills |

集成测试覆盖（真实工具）：
- 默认生成、显式 `--no-mcp` 再补齐、已有配置合并（保留其他 MCP 服务/注释/第三方 Skill）、工程文件/配置/无效 TOML/Skill 同名冲突停止且无写入、第二个 Skill 目录安装失败回滚、重复 init 幂等、多组名称映射与真实 smoke、dry-run 零副作用、目标已存在与恶意名称拒绝、生成前后用户 HOME/XDG 配置目录快照一致。
- 生成项目无项目级 `nvim-forge` Skill；`.agents/skills` 与 `.claude/skills` 的 nvim-mcp 托管内容一致（33 文件）；`AGENTS.md` 与 `CLAUDE.md` 内容一致且引用同一套 `.agents/rules/`。

## 4. 缺陷修复记录（阶段内）

- 修复 `init` 名称推断：优先使用合法目录名，避免用 `lux.toml` 的 rock 包名（去掉 `.nvim` 后）渲染出不同工程名导致误报冲突。
- 修复 `scripts/dev.lua`：libuv spawn 默认不继承 stdio（显式 `stdio={0,1,2}`），并将沙箱置于父 Neovim 临时目录之外以支持 `--keep-env`。
- 修复 smoke/dev 输出：headless 下 `print` 走 stderr，改为显式 `io.stdout:write` 并 flush，保证 stdout/退出码契约稳定。
- 修复事务回滚：配置新建也纳入 created 记录，避免中途失败遗留 `.mcp.json` 等文件。

## 5. 未验证内容与已知限制

- macOS / Windows：代码含平台分支但未本地运行；由 Phase 07 CI 验证。
- MCP 客户端真实信任/连接与工具调用不在本阶段验证（仅写配置与安装 Skills）；待 Phase 06 客户端联调。
- `init` 对工程文件同名不同内容采取冲突停止策略，需要人工处理；业务实现文件与 config 类文件则保留不覆盖。
- `new`/`init` 的语法校验与 dry-run 预检需要本机可用 nvim；默认 MCP 预检需要 nvim-mcp（除非 `--no-mcp`）。
- 仅提供 `basic` 模板；library/tui/agent/rpc 留待 Phase 05。
- 交互式 `dev` 人工终端体验未自动化验证（Phase 04 完善）。

## 6. 后续项

- Phase 04：隔离开发/完整测试工作流（mini.test unit/integration/ui）、`dev/test/check/fmt/docs` CLI 与模板原生入口。

## 7. 提交

- 见 `reports/STATUS.md`。
