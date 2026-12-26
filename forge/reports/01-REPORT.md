# Phase 01 报告 — Python 工程基础与 CLI 契约

- 状态：**PASS**
- 日期：2026-12-17
- 平台：Linux x86_64（本地已验证）；macOS / Windows 未在本地验证

## 1. 基线

- 仓库初始状态：非 Git 仓库，仅包含 `docs/plans/`（00–08 计划与执行提示词），无用户代码或未提交修改。
- 已初始化 Git 仓库，默认分支 `master`，保留 `docs/plans/` 原文未改。
- 工具版本：`uv 0.11.7`、Python（uv 托管）`3.13.13`（项目要求 `>=3.12`）、`ruff 0.17.7`、`ty 1.4.0`、`pytest 9.2.0`。
- 本阶段未联网下载 Neovim 或 Lua 包。

## 2. 实施内容

- `pyproject.toml`：Python >=3.12、src layout、hatchling 构建后端、console script `nvim-forge = nvim_forge.cli:main`；运行依赖 Typer/Rich/Jinja2/tomlkit，开发依赖 pytest/Ruff/ty；`uv.lock` 已生成并入库。
- 架构分层：
  - `cli.py`：仅负责参数解析、调用 workflow/适配器入口、渲染输出与退出码映射。
  - `errors.py`：统一 `ForgeError` 异常模型与退出码（0 成功、1 通用/未实现、2 用法、3 环境、4 测试、5 构建/发布）。
  - `result.py` / `output.py`：`Result` 数据结构、诊断项、版本化 JSON 封装 `nvim-forge/v1`（stdout），诊断/错误摘要走 stderr。
  - `config.py`：显式参数 > 环境变量覆盖（`NVIM_FORGE_NVIM/LX/GIT/NVIM_MCP`）> `shutil.which`；不修改 PATH。
  - `paths.py`：项目名校验（空名、`..`、路径分隔符、控制字符、Windows 保留名、尾部点/空格、非法字符、长度）；目标已存在（含悬空符号链接）拒绝；相对路径校验与 symlink 逃逸防护；临时目录自动清理。
- CLI 契约：`--help`、`--version`、分组命令 `new/init/templates`、`doctor/bootstrap`、`dev/test/check/fmt/docs/build/publish`、`skill list/show/install/uninstall`；暂未实现命令明确返回 `not_implemented` 且退出码 1，不伪装成功。帮助文本包含退出码说明。
- 预留 `NvimMcpAdapter` 边界，帮助与版本命令不依赖 nvim-mcp 或 Agent 客户端。
- 文档：`README.md` Quickstart、`AGENTS.md`、`docs/adr/ADR-001-toolchain-uv-lux.md`、`docs/adr/ADR-002-cli-stack.md`。

## 3. 验证命令与结果（实际执行）

| 命令 | 退出码 | 结果 |
|---|---|---|
| `uv lock --check` | 0 | Resolved 23 packages |
| `uv sync --locked` | 0 | Checked 22 packages |
| `uv run ruff check .` | 0 | All checks passed |
| `uv run ruff format --check .` | 0 | 39 files already formatted |
| `uv run ty check src tests` | 0 | All checks passed |
| `uv run pytest -q` | 0 | **90 passed**，0 failed，0 skipped |
| `.venv/bin/nvim-forge --version`（等价 `uv run`） | 0 | `nvim-forge 0.1.0` |
| `.venv/bin/nvim-forge --help` | 0 | 显示命令与退出码说明，不要求 nvim/lx |
| `.venv/bin/nvim-forge --bogus` | 2 | 用法错误，stderr 输出 |
| `.venv/bin/nvim-forge new demo` | 1 | `not_implemented`，非零退出 |
| `.venv/bin/nvim-forge new demo --json` | 1 | stdout JSON envelope，`status=error`、`code=not_implemented`；stderr 有摘要 |
| 仓库外临时 cwd 调用 console script | 0 / 2 / 1 | `tests/integration/test_installed_cli.py` 覆盖，全部通过 |

测试覆盖：路径安全（`../`、绝对路径、空名、Unicode、Windows 保留名、尾部点/空格、已存在目标/悬空 symlink、symlink 逃逸）、配置解析、输出流分离、JSON schema、未实现命令非零退出、未知参数退出 2、模拟环境变量中的 secret 不泄漏、依赖元数据中无 `mise`/`nvelope`。

## 4. 未验证内容与已知限制

- macOS / Windows 仅做代码级兼容设计（路径规则、保留名、平台分支尚未覆盖），留待 Phase 07 CI 验证。
- `new/init/doctor` 等业务命令尚未实现（按计划归属后续阶段）。
- 未执行 Python 打包（`uv build` 在 Phase 07 验证）。

## 5. 风险与后续项

- Typer 0.29 内部改为 vendored click，但公共异常基类 `typer.TyperException`/`typer.Exit` 可用；已在 `cli.py` 中通过公共基类处理，无 click 直接依赖。
- 后续阶段需真实接入 `lx` 与 `nvim` 并在沙箱目录验证。

## 6. 提交

- 本阶段提交：见 `reports/STATUS.md` 中的 commit SHA。
