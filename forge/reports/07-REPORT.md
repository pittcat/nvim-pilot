# Phase 07 报告 — 包分发、跨平台 CI 与发布预演

- 状态：**PASS**（本地发布准备完成；GitHub Actions 矩阵与 macOS/Windows 运行 **BLOCKED / 未验证**，未声明三平台通过）
- 日期：2026-12-17
- 平台：Linux x86_64（实际执行）；macOS / Windows（仅 CI YAML 配置，未执行）
- 基线：Phase 06 PASS，commit `95b1f5b`

## 1. 实施内容

### 1.1 `nvim-forge build`（插件项目本地构建）

- 重写 `src/nvim_forge/workflows/build.py`：
  - 校验 `lux.toml`（package、version、lua、`[source].url`、`[build]`、`[build.modules]` 路径存在且在 `lua/` 内）、`lux.lock`、运行时文件与 Neovim Lua 语法；校验 release Git tag（`v<version>` 或 `<version>`）；有未提交改动时给出 `git_work_tree_dirty` 警告。
  - 通过真实 `lx generate-rockspec` 生成 rockspec，对 Lux 输出模块表进行确定性排序并回写/校验；校验 package/version/rockspec_format/source tag/模块映射/运行时依赖/测试依赖未泄漏；`OWNER` 占位符给出警告。
  - 生成确定性运行时 source `tar.gz`（`lua/**`、`plugin/**`、`doc/*.txt`、`README.md`、可选 `LICENSE*`；固定 mtime 1704067200、uid/gid 0、mode 0644；拒绝符号链接；排除 tests/scripts/.lux/.git/.agents/.claude/.codex/.mcp.json/日志等）。
  - 写出 `dist/<pkg>-<version>-1.rockspec`、`dist/<pkg>-<version>.tar.gz`、`dist/manifest.json`（`nvim-forge-artifacts/v1`，含 `name`、`version`、`sha256`、`size`、`purpose`、`path`、`publishable`，以及 `luarocks_publishable`/`restrictions`）。
  - 显式可选阶段：`--sync`（隔离 Lux sandbox 内 `lx sync`）、`--tests`（完整测试套件）、`--check`（静态检查）、`--verify-install`（本地 rockspec 改为 `file://` source 后 `lx install-rockspec` 到临时 tree，再以独立 Neovim 进程 `require` 模块）、`--force`（覆盖内容不同的既有 dist 产物）。阶段状态在 `stages` 中逐个报告 `passed`/`skipped`（含跳过原因）；测试失败传播退出码 4，缺少必需工具退出 3，构建/校验/冲突失败退出 5。
  - 拒绝覆盖已有且内容不同的 dist 产物；保留用户手工修改过的项目根 rockspec（警告 `existing_rockspec_preserved`）；失败时回收本次新建的根 rockspec；临时 sandbox 自动清理。
  - 检测 `[dependencies]` 中 Git/local-only 依赖（如 tui 的 `morph-nvim`）：`luarocks_publishable=false`、记录 `restrictions`、跳过 `--verify-install` 并警告。
- `LuxAdapter` 增加 `install_rockspec`、`path_lua(tree=...)`；`GitAdapter` 增加 `tag_exists`、`is_work_tree_dirty`。

### 1.2 `nvim-forge publish`（默认 dry-run，真实上传禁用）

- 新增 `src/nvim_forge/workflows/publish.py` 并接入 CLI：
  - 默认 `--dry-run`：输出版本、目标（git/luarocks）、待执行 argv 命令、artifact 清单、restrictions、credentials 名称；不执行任何命令/网络/文件写入。缺失 dist 时警告 `artifacts_missing` 并规划 `nvim-forge build`。
  - 校验 dist manifest schema、package/version 匹配、文件存在且 sha256 匹配；不匹配退出 5 `artifacts_invalid`。
  - Git-only 项目默认 all 时将 luarocks 标记 `blocked`；显式 `--target luarocks` 退出 5 `publish_restricted`。
  - `--execute` 缺少 `--confirm`：退出 2 `confirmation_required`；`--execute --confirm`：完成 preflight 后退出 5 `publish_not_performed`，明确本阶段不执行真实上传，无外部副作用。
  - `--dry-run` 与 `--execute` 同时给出、非法 target/version 退出 2。

### 1.3 全局 Skill 独立 zip

- `create_skill_zip` 复用并新增 `nvim-forge skill export --output FILE [--force] [--json]`：生成确定性 standalone zip（`nvim-forge/SKILL.md`、8 个 references、`.nvim-forge-manifest.json`），默认拒绝覆盖；可独立解压，不进入任何插件项目。

### 1.4 Python 打包与干净安装

- `uv build` 生成 wheel/sdist；wheel 包含全部 5 个模板资源与 `nvim_forge/skills/nvim-forge/**`（force-include）；sdist 包含 `src/tests/skills/docs/README.md/LICENSE/THIRD_PARTY_NOTICES.md/pyproject.toml`，可由 sdist 重建文件集合一致的 wheel。
- 集成测试在仓库外临时目录使用 `uv tool install --from <wheel>` 安装，执行 `--help`、`--version`、`new` 生成五种模板、`dev`、`test`、`build`、`skill list/show/install/uninstall/export`；检查 Git 跟踪与重新 clone 后隐藏目录/配置/规则完整，生成项目不含 Forge skill。
- PyPI 名称检查（2026-12-17 `https://pypi.org/pypi/<name>/json`）：`nvim-forge`、`nvim_forge`、`nvimforge`、`forge-nvim` 均返回 HTTP 404（未占用）；未修改品牌。
- 构建环境：`uv 0.11.7`、`hatchling 1.33.0`（uv build 隔离解析）、构建 Python 3.13.13；项目 `requires-python >=3.12`。

### 1.5 插件发布策略验证

- Git/pack：将项目 clone 到隔离 HOME 的 `pack/vendor/start/<name>`，独立 Neovim 自动加载模块且注册命令；删除 clone 后 require 失败（回滚有效）。
- LuaRocks 风格本地构建/安装：用构建的 source tarball 生成 `file://` rockspec，经 `lx install-rockspec` 安装到独立临时 tree，独立 Neovim 仅用 `lx path lua` 路径 `require` 模块；删除 tree 后 require 失败。
- 真实 LuaRocks 纯 Lua 包依赖：basic 项目经真实 Lux 从 LuaRocks 添加 `inspect@3.1.3`，`lux.lock`/`.lux` 安装成功、rockspec 写入 `inspect==3.1.3`，独立 host 的安装 tree 中同时 `require("depdemo")` 与 `require("inspect")` 成功；普通 Git pack 部署仅复制运行时文件时插件可加载但 `require("inspect")` 失败，验证并文档化该限制。
- `tui`：`morph-nvim` Git-only 依赖导致 `luarocks_publishable=false`、`--verify-install` 跳过、publish luarocks 受限。
- 独立 Skill zip 解压验证（9 文件 + manifest）。

### 1.6 CI 与发布工作流

- `.github/workflows/ci.yml`：`lint`；`python-tests`（Ubuntu/macOS/Windows）；`build-artifacts`（wheel/sdist/skill zip 资源校验+上传）；`mcp-binary`（从 `pittcat/nvim-mcp` 固定 revision `54b3df0f...` 构建 Linux 二进制 artifact）；`smoke` 矩阵（Ubuntu Neovim 0.10.4 min、Ubuntu 0.12.7 tui min、Ubuntu 0.13.0 full unit/integration/e2e、macos-14 native、windows-latest native）。所有测试/构建 job `permissions: contents: read`，无发布 token。
- `.github/workflows/release.yml`：仅 `workflow_dispatch`，`environment: release`，read-only 权限，只构建并上传 workflow artifacts（不上传 PyPI/LuaRocks）。
- `.github/actions/setup-tools/action.yml` + `.github/scripts/install-tools.{sh,ps1}`：固定 Neovim 0.10.4/0.12.7/0.13.0、Lux 0.55.10、StyLua 2.7.0、nvim-mcp rev、uv 0.11.7 来源与 SHA-256；缓存 key 包含 OS/arch、工具版本、`uv.lock` 与 `**/lux.lock`；缓存仅工具/uv/cargo 缓存，不缓存项目 `.lux`，每次 job 重新 sync。
- 兼容矩阵：`docs/compatibility/platforms.md`（Linux 本地已验证；macOS/Windows 与 Neovim 最小版本矩阵未执行标注 BLOCKED/unverified）。

### 1.7 离线方案

- `docs/release.md` 记录：sync 完成后 `.lux` 可离线运行 test/dev/check/build；本地 smart-HTTP fixture mirror 用于无外网同步；Lux 在 `.lux` 缺失且远端不可达时无通用离线解析能力（实测失败并可能留下部分 `lux.lock`/空 tree）。

### 1.8 文档与许可证

- 新增/更新：`docs/install.md`、`docs/release.md`（含发布 Runbook、CI 排障、离线说明）、`docs/development/dependencies.md`（开发/发布两套依赖管理）、`docs/compatibility/platforms.md`、`THIRD_PARTY_NOTICES.md`、`README.md`、`docs/testing.md`、`docs/compatibility/tools.md`、`skills/nvim-forge/references/{cli,release}.md`。
- 扫描确认 docs/skills/src/wheel/sdist 无 `/home/` 私有路径、无 API token；`LUAROCKS_API_KEY` 仅作为环境变量名出现在计划命令中。

## 2. 实际执行证据

### 自动化测试

- 新增/扩展测试：
  - `tests/unit/test_publish_workflow.py`（13）：dry-run、确认拒绝、execute 禁用、Git-only 限制、artifact 校验（篡改/版本/JSON/package）、缺失 dist、正常化排序、无副作用快照。
  - `tests/unit/test_skill_installer.py` 新增 export 测试（13 个该文件用例）：zip 确定性、9 文件+manifest、解压、拒绝覆盖、`--force`。
  - `tests/integration/test_build_release_real.py`（3，真实工具）：全阶段 build（sync/tests/check/verify-install，basic 11 tests）、artifact/manifest/hash/source archive、确定性重建、冲突 `--force`、根 rockspec 保留、独立 rockspec/Git pack 消费与回滚；真实 LuaRocks `inspect 3.1.3` 依赖消费 + pack 依赖限制；tui Git-only 与 publish 限制。
  - `tests/integration/test_release_packaging.py`（1，network）：uv build、干净 tool 安装、五模板生成、Git clone 完整性、dev/test/build/skill 命令、skill export、sdist 重建 wheel 资源集合一致、无私有路径/凭证。
  - `tests/integration/test_offline_workflows.py`（2，真实工具）：预缓存 `.lux` 在 dead proxy 下运行 test/dev/check/build 全通过；本地 fixture mirror 同步通过、不可达远端失败且无依赖 tree 安装。
- 全量回归：`PATH=... NVIM_FORGE_STYLUA=... uv run pytest -q` → **247 passed in 64.38s**（Phase 06 为 229，新增 18）。
- 静态门禁：`uv run ruff check .`、`uv run ruff format --check .`、`uv run ty check src tests`、`uv lock --check` 全部通过。
- 既有测试适配：`test_cli.py`/`test_installed_cli.py` 中 publish 由 `not_implemented` 更新为项目外 `usage_error`；`test_dev_test_workflow.py` 增加 git tag 且断言新 build 数据；原生测试 fixture 允许无 nvim-mcp 环境（MCP 专属用例按需 skip）。

### 打包产物（本地 `dist/`，gitignored）

| 文件 | 大小 (bytes) | SHA-256 |
|---|---|---|
| `nvim_forge-0.1.0-py3-none-any.whl` | 241351 | `44995b13d1accb7787ce724d7bbbdc258223d4276470a5478f55d5f4db40d45f` |
| `nvim_forge-0.1.0.tar.gz` | 276191 | `be14b63e34e622ab981bed00a44198d566935e7bab785ba59f9147673f049dee` |
| `nvim-forge-skill-0.1.0.zip` | 13822 | `4626866f274f63887875481f0d8ca6567c5350483559503c06546f6acf60e64b` |
| `local-plugin-basic/sample-0.1.0-1.rockspec` | 587 | `4585edd7f4b502169a36ac7279374101d568918b98a0580f4258eef653298d01` |
| `local-plugin-basic/sample-0.1.0.tar.gz` | 4460 | `1b7a100f27238be65c13b2a3d91915cdede4ced171d3d11b3549bfe9fbf96709` |
| `local-plugin-basic/manifest.json` | 867 | `18df969b0678853bc235dd735edc580178e8080aca66eb0e4866d343c24790e2` |

说明：本地插件示例产物由 real 工具执行 `new basic --no-mcp → lx sync → git tag v0.1.0 → nvim-forge build --tests --check --verify-install` 生成，三个阶段均退出 0。

### CI 证据与限制

- 三个 YAML 文件通过 PyYAML 解析校验。
- `bash -n .github/scripts/install-tools.sh` 通过；在临时目录实际下载并校验 Neovim 0.13.0、Lux 0.55.10、StyLua 2.7.0（SHA-256 匹配），二进制版本验证为 `NVIM v0.13.0`、`lux-cli 0.55.10`、`stylua 2.7.0`；缓存命中重跑幂等（0.006s）。
- **GitHub Actions 未执行**（本地无 runner，未 push）：macOS/Windows 工具安装与测试矩阵、Windows PowerShell 安装脚本、Neovim 0.10.4/0.12.7 最小版本矩阵均标记 **BLOCKED / 未验证**，不声明三平台通过。

### 发布与副作用证据

- publish dry-run、`--execute` 无 `--confirm`、`--execute --confirm`、`--target luarocks`（tui）及 artifact 篡改/缺失场景均通过目录快照断言无文件写入/无外部命令执行；真实上传未执行。
- PyPI 名称 HTTP 状态检查：404（可用）；未改动项目名。

## 3. 已知限制与未验证项

- GitHub Actions 与 macOS/Windows 平台未实际运行；最小 Neovim 版本（0.10.4/0.12.7）由矩阵确认的要求尚未完成，需在可推送的 CI 环境运行后更新报告。
- Windows PowerShell 安装脚本、Windows Lux `cargo install` 路径、macOS `http.server`/Git Smart HTTP 测试基础设施未本地验证。
- Lux 无通用离线解析/缓存回退：无 `.lux` 且无本地 mirror/缓存时 `lx sync` 失败并可能留下部分状态。
- 真实发布（git push、luarocks upload、PyPI 上传）在本阶段有意禁用，仅提供 Runbook 与 dry-run 计划。
- LuaRocks 依赖网络测试依赖外网；本地通过代理访问 LuaRocks/GitHub 下载实测通过，编排器/CI 环境需网络。
