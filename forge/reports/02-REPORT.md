# Phase 02 报告 — 工具链探测与 Lux 适配

- 状态：**PASS**
- 日期：2026-12-17
- 平台：Linux x86_64（本地已验证）；macOS / Windows 仅代码分支与文档，未本地验证

## 1. 基线

- Phase 01 PASS，commit `1c79e17`。
- 工具探测结果：
  - `nvim` 0.13.0-dev-ac8459a（LuaJIT 2.1.1774896198，API level 14，Lua ABI 5.1）
  - `lx` 0.55.10（通过官方 GitHub Release `v0.55.10` 的 `lx-x86_64-unknown-linux-gnu.tar.gz` 获取，SHA-256 `676fb1ea3f7cc533b8e56d69038d8e041125f07e16dffcd48b4e4a641cfbba8c`，解压到专用目录 `~/.local/share/nvim-forge-tools/lux-0.55.10/lx`，未修改 PATH）
  - `nvim-mcp` 0.7.2（`sha:54b3df0fa360e2136af2084729ce6b6ede120f66`）
  - `git` 2.43.0
  - 可选工具 `stylua`、`selene`、`lua-language-server`、`emmylua_ls` 本机缺失（按设计不导致 doctor 失败）
- 本地 Lux 缺失时通过显式覆盖 `NVIM_FORGE_LX` 或命令级 PATH 使用，不修改用户环境。

## 2. 实施内容

- `adapters/runner.py`：`CommandRunner`（argv list、显式 cwd/env/timeout、stdout/stderr 捕获与 stream 模式、POSIX `start_new_session`+`killpg` / Windows `CREATE_NEW_PROCESS_GROUP`+`taskkill /T` 超时清理、`minimal_env` 白名单不含 token/密钥）。
- `adapters/lux.py`：`LuxAdapter` 版本/兼容性检查、`sync/build/generate-lockfile/add/test/path_lua/path_c/generate-rockspec/run_lua`、沙箱环境构造。默认 Lua profile 设为 `5.1`（与 Neovim LuaJIT 2.1 的 Lua 5.1 ABI 兼容，避免 Lux 在新环境临时下载/编译 LuaJIT 的不可靠路径）。
- `adapters/neovim.py`：`NeovimAdapter` 版本/能力探测（版本、LuaJIT、API level、unix/win32 特性）、最低版本检查、原生模块 `package.loadlib` 探测与 `abi_mismatch` / `missing_file` 分类。
- `adapters/git.py`：`GitAdapter`（init/status/rev-parse/clone，强制 `GIT_TERMINAL_PROMPT=0`）。
- `adapters/nvim_mcp.py`：二进制解析、版本兼容检查、`skills list` 解析、`skills install`（含 dry-run/force）、安装计划解析、静态完整性检查（9 个预期 skill 名）。
- `workflows/doctor.py`：只读诊断，分离报告 `native_tools` / `optional_tools` / `nvim_mcp` / `project`；缺 required 退出码 3，缺 optional 或 nvim-mcp 仅为 warning；项目配置解析（`.mcp.json`、`.codex/config.toml`）与 Skills 完整性（nvim-mcp dry-run，不写磁盘）；明确标注客户端信任/连接无法由静态检查证明。
- `workflows/bootstrap.py`：默认只输出计划不写盘；`--execute` 必须显式 `--tool` + `--target-dir`；当前仅实现 Linux x86_64 `lx` 的固定 URL+SHA256 校验下载与安全解包（仅提取普通文件 `lx`，拒绝覆盖），其余给出人工命令并停止；不修改 PATH。
- CLI 接入 `doctor`、`bootstrap`（`--dry-run`、`--execute`、`--tool`、`--target-dir`、`--json`）。
- 文档：`docs/compatibility/lux.md`、`docs/compatibility/tools.md`、`docs/compatibility/nvim-mcp.md`。
- 测试：`tests/unit/test_runner.py`、`test_adapters.py`、`test_doctor.py`、`test_bootstrap.py`；`tests/integration/test_real_tools.py`（真实 Lux/Neovim/nvim-mcp，在线测试带 `network` 标记，真实工具测试带 `real_tools` 标记）。

## 3. 关键实验与发现

1. `lx sync --lua-version 5.1`（默认）：在含空格与中文的项目路径、隔离 HOME/XDG 沙箱中成功同步 `dkjson ~> 2`，生成 `lux.lock`（version 2.0.0，含 dkjson 2.11-1 及 integrity hash）、`.lux/5.1/`、`.luarc.json`；第二次 sync 后 `lux.lock` 字节不变。
2. Neovim 加载差异（真实 `nvim --headless -u NONE`）：
   - 不设置 `LUA_PATH`：`require("dkjson")` 失败（`module 'dkjson' not found`）。
   - 设置 `LUA_PATH="$(lx path lua)";;`、`LUA_CPATH="$(lx path c)";;"`：LuaJIT 中 `require("dkjson")` 成功（`dkjson 2.11`），并通过 runtimepath `require("demo")` 成功。`;;` 保留默认搜索路径。
   - 发布二进制缺少 `lux-lua`（`lx path full` 警告 `lux-lua library not found`），故不依赖 `LUA_INIT`/`lux.loader`。
3. `lx` 已知限制：`HOME`/`XDG_DATA_HOME` 含空格时，Lux 0.55.10 安装 LuaJIT 的脚本因未引用 `sed` 前缀报错；把工具缓存目录放在无空格路径可绕过（项目目录含空格/Unicode 已实测可工作）。
4. `--lua-version jit` 在新沙箱触发 LuaJIT 源码下载/编译，本地代理下出现 SSL 错误且耗时不可控；因此默认采用 `5.1` profile，`jit` 记录为可选且未作为默认依赖路径。
5. `lx generate-rockspec` 需要 `lux.toml` 的 `[source] url`/`dev`；无模板变量的 release source 可生成 `rockspec_format = "3.1"` 文件；`scm/dev` 需要 `source.tag`。完整 rockspec 校验安排在 Phase 07。
6. 真实 `nvim-mcp`（0.7.2）：
   - `skills list` 返回 9 个 Skill。
   - `skills install --dir "<含空格/中文目录>"` 安装 33 个文件，含 `nvim-plugin-dev` 的 references/templates 和展开后的共享 references（如 `connection-safety.md` 在多个 skill 下内容一致）。
   - `--dry-run` 不创建目录；重复安装 `0 created, 0 replaced, 33 skipped`；冲突返回 exit 1 且不覆盖；`--force` 仅替换同名文件并保留额外文件。
   - 二进制内嵌内容与相邻源码仓库 `skills/` 布局不同（共享引用已展开），因此生成阶段只调用二进制，不复制源码目录。
7. 客户端规范核对：本机 `codex-cli 0.177.4`、`Claude Code 2.1.351`；确认 `.mcp.json` 的 `mcpServers` 与 `.codex/config.toml` 的 `[mcp_servers.<id>]` 字段，以及项目信任门槛；静态配置存在不等于已授权/已连接。

## 4. 验证命令与结果（实际执行）

| 命令 | 退出码 | 结果 |
|---|---|---|
| `uv run ruff check .` | 0 | All checks passed |
| `uv run ruff format --check .` | 0 | 53 files already formatted |
| `uv run ty check src tests` | 0 | All checks passed |
| `PATH="$TOOLS/lux-0.55.10:$PATH" uv run pytest -q` | 0 | **147 passed**，0 failed，0 skipped（含 6 个真实工具集成测试） |
| `PATH="$TOOLS/lux-0.55.10:$PATH" uv run nvim-forge doctor --json` | 0 | `required_ok=true`；nvim ok 0.13.0-dev；lx ok 0.55.10；git ok；nvim-mcp ok 0.7.2 skills_subcommand=true 9 skills；optional 4 个 missing（不失败）；stderr 为空 |
| `PATH="$TOOLS/lux-0.55.10:$PATH" uv run nvim-forge bootstrap --dry-run --json` | 0 | `dry_run=true`；lx present/installable=true；nvim/nvim-mcp present；stylua/selene missing（optional）；未写盘、未改 PATH |

`tests/integration/test_real_tools.py` 覆盖：
- 真实 `lx sync`（含空格/中文项目路径）+ `lux.lock` 重复性 + 无 `LUA_PATH` 失败 / 有 `LUA_PATH` 成功的 Neovim LuaJIT `require`。
- 无依赖项目在强制失效代理环境下的离线 `lx sync`。
- 真实 `doctor` + 用户 `~/.config/nvim`、`~/.config/lux`、`~/.local/share/lux`、`~/.cache/lux`、`~/.agents/skills` 前后快照一致。
- 真实 `nvim-mcp` 在含空格/中文路径安装、dry-run、幂等、冲突、`--force` 保留额外文件。
- 真实 Neovim 原生模块缺失分类探测。

## 5. 未验证内容与已知限制

- macOS / Windows：仅实现分支与文档，未真实运行；由 Phase 07 CI 验证。
- `lx` 在本机不在默认 PATH 中，通过 `NVIM_FORGE_LX` 或测试 PATH 覆盖；用户机器需按 README/doctor 指引安装。
- Lux 的 `jit` profile 未作为默认，且未验证在无系统 Lua 的机器上的自动安装完整性。
- `lx generate-rockspec` 的模块映射与 scm/tag 行为留待 Phase 07 验证。
- `bootstrap --execute` 只在 Linux x86_64 验证（通过注入 fetcher 的单元测试），未实际网络下载执行。

## 6. 风险与后续项

- Lux 上游对空格路径的 LuaJIT 安装 bug 需要在生成文档/故障排查中说明。
- Phase 03 默认 `new/init` 需要基于本阶段 `NvimMcpAdapter` 做预检并写入客户端配置与 Skills。

## 7. 提交

- 见 `reports/STATUS.md` 中的 commit SHA。
