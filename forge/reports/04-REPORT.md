# Phase 04 报告 — 隔离开发环境与完整测试工作流

- 状态：**PASS**
- 日期：2026-12-17
- 平台：Linux x86_64（本地已验证）；macOS / Windows 仅实现分支/文档，未本地验证

## 1. 基线

- Phase 03 PASS，commit `8449c20`。
- 工具：nvim 0.13.0-dev（LuaJIT 2.1）、lx 0.55.10、nvim-mcp 0.7.2、git 2.43.0。
- 新增可选工具：StyLua 2.7.0（官方 release `stylua-linux-x86_64.zip`，SHA-256 `0614b17b21f02f8ac6f39723c5a2f1920c3421ecefa4e5a79e0e7a871d821849`，解压到专用目录 `~/.local/share/nvim-forge-tools/stylua-2.7.0/`，未修改 PATH；通过 `NVIM_FORGE_STYLUA` 覆盖验证）。

## 2. 实施内容

- 隔离环境（`workflows/isolated_env.py`）：
  - 临时沙箱内独立 HOME/XDG_CONFIG/XDG_DATA/XDG_STATE/XDG_CACHE/XDG_RUNTIME/TMPDIR（Windows 额外 USERPROFILE/LOCALAPPDATA/APPDATA）。
  - 临时 RPC 地址：POSIX 沙箱 `run/nvim.sock`，Windows 命名管道 `\\.\pipe\nvim-forge-<uuid>`。
  - 最小环境白名单（PATH/语言/代理等），排除 token 等密钥与 LUA_INIT/VIMINIT；仅透传 `NVIM_FORGE_UPDATE_SCREENSHOTS`。
  - 扫描 `.lux/5.1/` 运行时与 `test_dependencies` 树生成 `LUA_PATH`/`LUA_CPATH`（带 `;;` 保留默认路径），跳过项目自身的 `.lux` 快照避免覆盖源码修改。
- 测试框架（ADR-003）：`mini.nvim` v0.18.0 作为 Lux Git 测试依赖固定在模板 `lux.toml` 的 `[test_dependencies]`；`lx sync --lua-version 5.1` 实测安装到 `.lux/5.1/test_dependencies/5.1/<hash>-mini-nvim@v0.18.0-1/src`，`lux.lock` 记录 git tag、来源与 integrity。不要求全局安装，不进入运行时依赖/rockspec。
- 模板原生测试入口：
  - `tests/minimal_init.lua`：按自身路径定位根目录、prepend runtimepath、扫描 `.lux` 依赖（跳过项目自身快照）、显式 `runtime! plugin/*.lua`（兼容 mini.test `--clean` 子进程）。
  - `scripts/test.lua`：mini.test 收集/执行/自定义 reporter；支持 `--suite unit|integration|ui|all`、`--report PATH`、`--update-screenshots`；包装 `MiniTest.skip` 标记 skipped；输出 `nvim-forge.test/v1` JSON（cases/counts/suites/duration_ms/exit_code）；空集合/failure 均非零；退出码 0/1/2/3。
  - `tests/unit/test_config.lua`（7 用例）、`tests/integration/test_plugin.lua`（3 用例：命令懒加载、setup 校验/幂等、真实 `:checkhealth` 缓冲区断言）、`tests/ui/test_status_ui.lua`（1 用例：80x24 子 Neovim、真实 `G`/`<CR>` 按键、通知捕获、结构化 screen 文本 + 参考截图比较）。
  - `tests/screenshots/status_ui.txt` 基准随模板渲染（`ignore_attr=true`，稳定 80x24、关闭状态栏/标尺/行号）；缺失或失败不覆盖；仅显式 `NVIM_FORGE_UPDATE_SCREENSHOTS=1` 才重建。
  - `scripts/dev.lua` 保留并接入 `.lux` 加载（由 minimal_init）；支持 `--headless`、`--keep-env`、`--` 透传。
  - 原生命令、测试分层、截图流程、失败门禁同步写入 README / AGENTS.md / CLAUDE.md / `.agents/rules/*`。
- Forge 工作流：
  - `dev [--headless] [--keep-env]`：Python 隔离环境 + `minimal_init` + `--listen`；交互式继承终端 stdio，headless 启动探针 `dev: ready` 后退出；keep-env 保留并报告沙箱路径。
  - `test [--suite ...] [--json] [--keep-artifacts]`：校验 suite；隔离执行 `scripts/test.lua`；解析报告，仅在有真实细粒度报告时写 case 计数；空集合/报告缺失/超时/失败均退出 4，环境缺依赖退出 3，非法 suite 退出 2；超时通过 killpg 清理进程树；`--keep-artifacts` 保留 log/report。
  - `check [--json]`：校验 nvim/lx（缺失/不兼容退出 3）；解析 lux.toml/lux.lock/项目配置；真实 Neovim LuaJIT 语法检查；隔离环境 health 模块探针；可选 stylua/selene 缺失仅告警（`NVIM_FORGE_REQUIRE_OPTIONAL` 可设为 CI-required → exit 3），存在时执行并在失败时 exit 1。
  - `fmt [--check]`：仅调用 StyLua（`NVIM_FORGE_STYLUA`/PATH），只处理项目 `lua/plugin/tests/scripts` 下相对 Lua 文件；`--check` 只检查不写入；缺失 exit 3，失败 exit 1。
  - `docs [--check]`：非 check 运行真实 helptags 写 `doc/tags` 并验证 `:help <ns>.txt` 解析；`--check` 在临时副本生成 tags 对比且绝不写盘；缺失/过期/解析失败 exit 1。
  - `build [--json]`：Phase 04 本地准备与校验（manifest/lock/lua 文件语法），明确标注最终打包在 Phase 07。
- CLI 退出码修复：发现 Typer 0.29 在 `standalone_mode=False` 下将命令内 `typer.Exit(code)` 以返回值而非异常返回，导致 Result 非零退出码被吞；已在 `main()` 读取返回值，并验证 `docs --check` 缺失 tags 现返回 exit 1。
- 文档：`docs/adr/ADR-003-mini-test-dependency.md`、`docs/testing.md`，更新根 README 与 `docs/compatibility/tools.md`。
- 测试：新增 `tests/unit/test_isolated_env.py`、`tests/unit/test_test_runner_workflow.py`、`tests/unit/test_checks_workflows.py`、`tests/integration/test_dev_test_workflow.py`。

## 3. 实际验证与结果

| 命令/场景 | 退出码 | 结果 |
|---|---|---|
| `uv run ruff check .` | 0 | All checks passed |
| `uv run ruff format --check .` | 0 | 80 files already formatted |
| `uv run ty check src tests` | 0 | All checks passed |
| `PATH="$TOOLS:$PATH" NVIM_FORGE_STYLUA=... uv run pytest -q` | 0 | **202 passed**，0 failed，0 skipped |
| 生成项目 `lx sync --lua-version 5.1`（隔离 HOME/XDG） | 0 | 安装 `mini-nvim v0.18.0-1` 测试依赖并生成 `lux.lock` |
| 原生 `tests/smoke.lua`（外部 cwd） | 0 | `smoke: ok` |
| 原生 `scripts/test.lua --suite unit` | 0 | 7 passed，报告 `protocol=nvim-forge.test/v1` |
| 原生 `scripts/test.lua --suite integration` | 0 | 3 passed（命令/setup/checkhealth） |
| 原生 `scripts/test.lua --suite ui` | 0 | 1 passed，参考截图匹配且基准未被改写 |
| 原生 `scripts/test.lua --suite all` / Forge `test --suite all --json` | 0 | 11 passed；`fine_grained_cases=true`，计数 passed=11 |
| 注入失败 + skip 用例（unit） | 4（Forge）/1（原生） | failed=1、skipped=1，诊断含测试名与失败首行；移除后恢复通过 |
| 破坏 UI 基准后运行 ui | 4 | 失败且基准文件保持被破坏内容，未自动覆盖；显式 `NVIM_FORGE_UPDATE_SCREENSHOTS=1` 后通过 |
| 注入慢测试 + `NVIM_FORGE_TEST_TIMEOUT=0.5` | 4 | state=timeout，子进程树被清理，临时沙箱无残留 |
| 未 `lx sync` 项目运行 `test` | 3 | state=environment_error，诊断提示执行 `lx sync --lua-version 5.1` |
| `test --suite bogus --json` | 2 | usage_error |
| `--keep-artifacts` 运行 | 0 | 保留沙箱，`runner-report.json` 与 `test.log` 存在且报告可解析 |
| Forge `check --json`（生成项目） | 0 | 15 checks passed，required_ok=true；stylua(显式提供)/selene(missing) 报告正确 |
| Forge `fmt --check` / `fmt`（StyLua 2.7.0） | 0 | 初始生成项目 `--check` 通过；注入未格式化文件后 `--check` exit 1、`fmt` 后复检通过 |
| Forge `docs` / `docs --check` | 0 | 生成 `doc/tags` 并验证 `:help workflow.txt`；删除 tags 后 `--check` exit 1 且不写盘 |
| Forge `dev --headless`（及 `--keep-env`） | 0 | 输出 `dev: ready`；keep-env 沙箱存在并可清理；用户配置目录快照前后一致 |
| Forge `build --json` | 0 | stage=validation，problems=[] |
| 原生副本（路径含中文+空格、外部 cwd、无 Forge）执行 smoke/全套测试/故意失败/dev/helptags | 0/0/1/0/0 | 全部符合预期，故意失败传播为原生 exit 1 |

真实工具集成测试覆盖：
- 每层套件真实运行与报告解析；失败/skip/超时/缺失依赖/空报告/缺失报告/无效报告/用法错误契约；artifacts 保留与临时目录清理；UI 基准不覆盖与显式更新；用户配置快照不变；CLI 子进程 JSON/退出码；无 Forge 原生工作流与含空格/Unicode 路径及外部 cwd 独立运行。

## 4. 缺陷修复记录（阶段内）

- 修复 CLI 非零 Result 退出码被 Typer 0.29 返回值吞掉的问题（`main()` 现使用 app 返回码）。
- 修复模板 Lua 文件 StyLua 格式差异（`scripts/dev.lua` 换行、`tests/ui/test_status_ui.lua` 调用格式），确保新生成项目 `fmt --check` 直接通过。
- 隔离环境确保不把 `NVIM_FORGE_UPDATE_SCREENSHOTS` 之外的测试私有环境/密钥传入子进程。

## 5. 未验证内容与已知限制

- macOS / Windows：路径/管道/进程清理分支已实现但未本地运行；由 Phase 07 CI 验证。
- 交互式 `dev` 终端人工输入未自动化（已通过原生 `scripts/dev.lua --headless`/透传参数与 Python 交互继承 stdio 实现做等效覆盖；headless 流程已自动验证）。
- `selene` 本地缺失：缺失告警路径已测，存在时的调用由 fake selene 单元测试覆盖；真实 selene 尚未安装验证。
- UI 截图比较使用 `ignore_attr=true`（文本维度稳定）；颜色/高亮属性差异不纳入比较。
- 跨 Neovim 版本（0.10/stable）截图文本格式需 Phase 07 CI 矩阵确认。
- `build` 仅做本地校验，打包/rockspec 在 Phase 07 落地。
- Busted 未作为默认（可选且未引入）；`busted-nlua` 未验证不使用。

## 6. 后续项

- Phase 05：library/tui/agent/rpc 模板与依赖矩阵，复用共享模板/测试基础设施。
- Phase 07：跨平台 CI 覆盖 Windows/macOS 与 Neovim 最小/稳定版本矩阵、真实 selene/stylua 安装。

## 7. 提交

- 见 `reports/STATUS.md`。
