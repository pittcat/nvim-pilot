# Forge `cli` 模板交付验收报告

- 计划：`docs/plans/2026-12-27-1234-feat-forge-cli-template-plan.md`
- 分支：`feat/forge-cli-template`（独立 worktree：`/Users/pittcat/Dev/lua/nvim-pilot-forge-cli`）
- 本次交付不包含发布、远端推送或合并。

## 1. 验证环境

| 项 | 实际值 |
|---|---|
| 系统 | macOS（sw_vers 27.3.1），arm64 |
| Neovim | NVIM v0.13.0（bob 安装，`vim.v.progpath` 绝对路径） |
| Lux (`lx`) | lux-cli 0.55.10（测试经本地 Git HTTP 镜像同步 `mini.nvim` v0.18.0） |
| uv / Python | uv 0.6.9 / Python 3.13.2（`forge/.venv`） |
| Git | git 2.50.1 (Apple Git-155) |
| Rust 工具链 | rustc 1.100.1 / clippy 0.1.100（本机 stable，非 Nix shell） |
| 本机缺失项 | `nix`（Nix 二进制检查跳过）、`selene`（可选检查跳过） |

## 2. U1–U4 验证结论

### U1 模板生成与目录识别

- 目录与清单：六个模板 ID 按排序输出 `["agent", "basic", "cli", "library", "rpc", "tui"]`；`manifest.json` 复用 `_shared` 脚本和规则片段，`.nvim-forge.json` 记录 `template = "cli"`。
- 冻结基线：`forge/tests/fixtures/template_baseline.json` 未改动，旧五模板逐字节 SHA-256 基线测试通过；共享 `scripts_verify.lua.j2` 仅新增 `cli` 条件分支，旧模板渲染字节不变。
- 运行 `uv run pytest tests/unit tests/templates`：**351 passed, 2 skipped**（跳过项见第 4 节）。另运行 `tests/integration/test_pilot_layout.py` 全文件通过（含 `cli` 连字符命名生成、元数据、smoke 无 `lx sync` 通过、dry-run 零写入、重复 init 保留用户修改、`--managed` 拒绝且零写入、无元数据标记识别、仅有普通 `cli.lua` 不触发识别、多标记冲突零写入）。
- 生成工程 smoke 验证模块加载与 `setup` 不启动任何进程（`state == "idle"` 后才执行演示查询）。

### U2 执行、诊断与进程清理

- 通过公开 `nvim-pilot` CLI 路径在干净生成工程执行：
  - `nvim-pilot test --suite smoke --json`：`status: ok`，`smoke: ok`。
  - `nvim-pilot test --suite all --json`：0 失败，共 **17 个 mini.test 用例**（unit 10、integration 7），另经 `nvim-forge test --suite all` 与 `run_check` 验证通过（stylua 通过；selene 可选未安装按跳过处理）。
- 覆盖 AE1（空格、单双引号、shell 元字符与中文查询原样往返，canary 文件未创建，慢查询期间主循环定时器响应）、AE2（健康检查通过/删除可执行文件后报错、实际调用 `spawn_error`、stage `start`、无演示回退）、AE3（`teardown` 卸载并重新加载模块后新结果不变、旧回调计数为 0）。
- 分类验证：程序自行退出 124 归为 `exit_error`（非 `timeout`），信号退出 `signal = 9`、非零码、空输出、坏 JSON、错 `text` 类型分别归类；成功伴随 stderr 时正常解析且 `has_stderr = true`。
- 生命周期验证：忙时拒绝重叠提交（只启动一次）；手动取消重复调用只通知一次；插件计时器超时锁定原因；忽略 SIGTERM 的进程在原句柄上按 `kill_grace_ms` 升级 SIGKILL；模拟 kill 失败/进程不退出不报告 `cleanup_status = "cleaned"`；`setup` 重配置、`VimLeavePre` 退出与 `teardown` 均清理直接子进程，并用 `vim.uv.kill(pid, 0) == nil` 核对 OS 级退出。
- 敏感标记（查询、原始 stdout/stderr）不出现在 `status()` 或健康检查文本中。

### U3 CLI/MCP 一致性与安装验证

- `cargo test --test forge_cli --test forge_mcp`：**8 passed / 6 passed，0 failed**。
  覆盖 CLI 与 MCP 同样六模板目录、MCP `plan`/`apply` 与 CLI 生成 `cli` 工程目录逐文件一致、确认后改模板参数拒绝、未知模板 `invalid_parameter`、CLI `--managed` 两端退出码 2 一致且零写入。
- `nvim-pilot verify --manager all --source local` 通过（lazy 与 vim-plug 全阶段 `passed`、cleanup `passed`）。`test_verify_managers.py` 中 `cli` 相关矩阵（local/git × lazy/vim-plug）及 README 安装片段 local/remote 重放通过。
- 不同工作目录调用 `scripts/verify.lua`（绝对脚本路径，`cwd` 为无关目录）local/git 均通过；`run_verify` Python 工作流验证 `VALID_TEMPLATES` 包含 `cli` 且报告校验通过。
- 负向：篡改 `scripts/mock_cli.lua` 后 `verify` 退出码 4、报告 `failed`、`first_use` 失败、`feature` 跳过、cleanup 与临时根清理通过；lazy 与 vim-plug 独立安装副本仅删除副本中的演示脚本后，插件从该副本加载（源码树脚本仍在）并报 `exit_error`，不回读源码树。
- KTD5：独立测试函数以真实 `git` 配置 `args = { "rev-parse", "--show-toplevel" }` 和测试侧文本解析器，从仓库内子目录运行并比对规范化真实路径；核对 `lux.toml` 无运行时依赖、`runtime_lua_dependencies` 为空。缺少 Git 时该测试以 `pytest.skip("blocked: ...")` 记录受阻而非通过（本机实际已执行并通过）。
- R4 授权读取：在隔离启动的 Neovim（独立 socket、`--clean`）上通过 MCP `connect` 与 `exec_lua` 读取 `status()` 和 `checkhealth` 文本，验证成功与缺失程序两条路径。

### U4 打包、资源包与 Skill

- `bash scripts/check-skills-package.sh`：**OK（EXIT=0）**。crate 资源检查与 cargo 二进制离线 `skills` list/install 通过；日志明确记录 `nix not found; Nix binary skipped (record as unverified)`。
- wheel：`test_release_packaging.py` 全文件通过（`uv build` wheel/sdist、wheel 与 sdist 模板集合一致、隔离安装 wheel 后在源码树外生成六模板并做 git 跟踪/克隆检查）。其中 `cli` 额外核对示例、runner、测试、help、`feature.lua` 齐全，直接 smoke 与 `docs` / `docs --check` 通过。
- Pilot 资源包：`nvim-pilot resources pack` + 隔离 `XDG_DATA_HOME` 下 `resources install` 后，清除 `NVIM_PILOT_FORGE_DIR` 并在源码树外调用 `nvim-pilot new --template cli` 生成工程、`nvim-pilot test --suite smoke` 通过；从已安装资源包内的 `skills/nvim-forge/references/cli.md` 提取自检脚本执行成功。
- 全局 Forge Skill：fresh 新装与基于旧哈希清单的 upgrade 两条路径均通过；`--dry-run` 预检与陈旧副本升级正确覆盖 `references/cli.md`。安装后的 Agent 按 `references/cli.md` 与 `SKILL.md` 完成模板预览/创建（默认 MCP 配置）、无需 `lx sync` 的 smoke，以及从已安装 Skill 原样提取的自检脚本（成功 JSON 调用与缺失工具 `spawn_error` + `checkhealth` 诊断）。确认全局 `nvim-forge` Skill 未写入生成项目，项目级 `.agents/skills` 也不含 `nvim-forge`，HOME 未被隐式写入全局 Skill。
- 联合静态评估：`python3 tests/plugin_dev_eval.py` **29/29 checks passed**。

## 3. 全量与模块门禁汇总

| 门禁 | 最终结果 | 状态 |
|---|---|---|
| `cd forge && uv lock --check` | 通过 | 通过 |
| `uv run ruff check .` / `uv run ruff format --check .` | 全部通过（143 files formatted） | 通过 |
| `uv run ty check src tests` | All checks passed | 通过 |
| `uv run pytest tests/unit tests/templates` | 351 passed, 2 skipped | 通过（跳过项列于第 4 节） |
| `cd forge && uv run pytest`（完整套件） | **503 passed, 2 skipped**，退出码 0（478.12s） | 通过（2 项平台跳过） |
| `cargo test --test forge_cli --test forge_mcp` | 8 passed + 6 passed | 通过 |
| `cargo test --lib skills` 与 `skills_only_name_existing_tools_and_parameters` | 30 passed；文档标识符检查通过 | 通过 |
| `cargo test --lib -- server::forge resources` | 7 passed | 通过 |
| `bash scripts/check-skills-package.sh` | EXIT=0，cargo crate/binary 通过 | 通过（Nix 项跳过，见第 4 节） |
| 生成工程 stylua 检查（全部 `cli` Lua 模板） | `stylua --check` 退出码 0 | 通过 |
| `cargo clippy --lib --test forge_cli -- -D warnings` | 0 warning，退出码 0 | 通过 |
| `cargo clippy --all-targets --all-features -- -D warnings` | 未通过（见第 4 节受阻项） | 受阻（未算通过） |

## 4. 跳过、受阻与未验证项（均不计为通过）

1. **平台夹具跳过（2 项）**：`tests/unit/test_bootstrap.py` 中针对固定 linux x86_64 `lx` 资产的校验和测试（第 127、161 行）在 macOS arm64 下按设计跳过。
2. **Nix 二进制未验证**：本机 PATH 中无 `nix`，`check-skills-package.sh` 只执行并通过了 cargo crate 与 cargo binary 两条路径，Nix binary 未验证。
3. **可选 `selene` 未安装**：本机无 `selene`，`run_check` 将其作为可选缺失处理（`selene_missing` warning），stylua 与其余检查通过。
4. **全目标 clippy 受阻**：本机使用 rustc/clippy 1.100.1（无 Nix 工具链环境）。`cargo clippy --all-targets --all-features -- -D warnings` 在未改动的 `tests/common/forge_lab.rs:578` 报 `collapsible_if`（`git diff main -- tests/common/forge_lab.rs` 为空，确认非本次引入）；`forge_mcp` 因 `mod common` 包含该文件同样被阻断。本次涉及文件在 `cargo clippy --lib --test forge_cli -- -D warnings` 下零告警，`cargo test` 编译目标全部正常通过。
5. **未验证平台与最低版本**：本次仅在 macOS arm64 实跑，未执行 Windows 或 Linux 实机验证；模板声明 `min_nvim = "0.10.0"` 且代码仅用 Neovim 0.10 已有 API（`vim.system`、`vim.uv`、`vim.json`、`vim.health`），但本机只实跑了 Neovim 0.13.0，未单独实跑 0.10.0 二进制。
6. **未做发布验证**：未执行公网远端仓库推送、正式发布或 LuaRocks 上传（测试中的 remote 矩阵使用测试自带本地 Git/HTTPS 镜像）。

## 5. 首轮失败与修复记录（不以重试覆盖首次失败）

- 模板开发期首轮真实测试发现两处 Lua 细节并已修正后复跑通过：`mock:ignore-term` 在 Lua pattern 中的 `-` 未转义（改为 `%-`）及 `uv.signal_start` 参数顺序（改为 `sig:start("sigterm", cb)`）；首轮 `plugin.lua` stylua 格式化缺少项目 `stylua.toml` 及命令名字面量回填问题已修复并复验 `stylua --check` 与 `run_check`。
- 首轮全量 pytest（505 collected）结果为 **1 failed, 502 passed, 2 skipped**：唯一失败为本次新增断言把 `test_cli.lua` 内容检查写成 `"mock_cli"`（测试实际使用 `"mock:"` 控制查询）。修正断言后先单独运行 `tests/e2e/test_pilot.py`（5 passed）确认，再在未改动源码的条件下完整重跑全量 pytest，得到 503 passed, 2 skipped。
- Rust 首轮 `--lib skills` 失败 1 项：`SKILL.md` 新条目给状态名和 `vim.system` 加了反引号，触发 `skills_only_name_existing_tools_and_parameters` 文档工具/参数引用检查。改为无反引号正文表述后复跑该测试与 `skills` 全部单测通过（30 passed）。
- 验证环境插曲：本机常驻 sccache 服务持有已删除的旧临时目录导致首次 `cargo test` 编译报 sccache temp dir 错误，执行 `sccache --stop-server` 后正常编译；一次手工无镜像 `lx sync` 直连 GitHub 遇到瞬时 Broken pipe，随后使用测试自带本地 Git HTTP 镜像通过。本次创建的手工临时验证目录已清理，无残留 `mock_cli` 测试子进程；预先存在的其他会话 Neovim 进程未触碰。
