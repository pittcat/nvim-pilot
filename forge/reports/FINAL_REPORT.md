# nvim-forge 最终交付报告

- 版本：`nvim-forge 0.1.0`
- 代码基线 commit：`1af6d3d`（历史交付基线；复核修复提交见 `git log --oneline 0ee0247..HEAD`）
- 状态：**发布准备完成（release preparation complete）** — **尚未**发布到 PyPI、LuaRocks 或 GitHub（未 push、未上传、未实际发布）
- 日期：2026-12-17
- 验收平台：Linux x86_64（实际执行）；按项目负责人最新要求 CI 只验收 Linux，macOS / Windows 不在本轮支持评审范围内（历史矩阵文本保留）
- 历史交付验收：13/13 验收场景通过（Linux），历史全量自动化测试 **249 passed / 0 failed / 0 skipped**（历史证据保留）
- 复核修复更新（`PLAN_REVIEW.md`）：P0-01–P0-06、P1-01–P1-08、P2-01/P2-02 已修复并逐项提交；本地全量回归 **277 passed / 0 failed / 0 skipped**；逐模板 init 证据见 `reports/acceptance/14-init-templates.json`；远程 Linux CI 尚未执行。

## 1. 项目概览与目录结构

`nvim-forge` 是 Python 3.12+ / uv 开发的 Neovim 插件脚手架与工作流 CLI；生成的 Lua 项目由 Lux（`lx`）管理依赖，不使用 `mise` 或 `nvelope`。项目包含五种可独立维护的插件模板与一个独立可选的全局 Agent Skill。

```text
nvim-force/
├── pyproject.toml, uv.lock, README.md, AGENTS.md, LICENSE, THIRD_PARTY_NOTICES.md
├── src/nvim_forge/
│   ├── cli.py, config.py, errors.py, output.py, paths.py, result.py, skill_bundle.py
│   ├── adapters/{base,runner,versions,lux,neovim,git,nvim_mcp}.py
│   ├── scaffolding/{manifest,naming,render,validate,mcp}.py
│   ├── workflows/{scaffold,isolated_env,dev,test_runner,checks,build,publish,skill,doctor,bootstrap}.py
│   └── templates/{_shared,basic,library,tui,agent,rpc}/{manifest.json,files/*.j2}
├── skills/nvim-forge/{SKILL.md,references/{cli,templates,project-layout,dependencies,development,testing,mcp-integration,release}.md}
├── tests/{unit,integration,e2e,support,conftest.py}
├── docs/{install,release,templates,testing}.md, docs/adr/*, docs/compatibility/*, docs/development/*
├── .github/{workflows/{ci,release}.yml,actions/setup-tools/action.yml,scripts/install-tools.{sh,ps1}}
├── reports/{01..08}-REPORT.md, STATUS.md, FINAL_REPORT.md, acceptance/*
└── dist/ (gitignored 本地交付产物：wheel、sdist、skill zip、本地插件 build 示例)
```

## 2. 已实现 CLI 清单

| 命令 | 功能 |
|---|---|
| `nvim-forge new NAME [--template basic\|library\|tui\|agent\|rpc] [--path DIR] [--no-mcp] [--dry-run] [--json]` | 在临时 staging 生成并校验项目，安全落地、拒绝覆盖；Git 可用时初始化；默认调用 nvim-mcp 配置双客户端与项目 Skills，`--no-mcp` 可跳过 |
| `nvim-forge init [--path DIR] [--no-mcp] [--dry-run] [--json]` | 为已有插件补齐工程文件/规则/MCP 配置与 Skills，不覆盖业务代码与既有配置；冲突停止且事务回滚；重复执行幂等 |
| `nvim-forge templates [--json]` | 列出模板、能力、特性、依赖要求、文件与规则清单 |
| `nvim-forge doctor [--json]` | 只读探测 native 工具链（nvim/lx/git）、可选工具、nvim-mcp 及项目配置；缺必需工具 exit 3 |
| `nvim-forge bootstrap [--dry-run] [--json]` | 规划缺失工具安装；仅 `--execute --tool lx --target-dir DIR` 支持固定校验和下载，绝不改 PATH/不 sudo |
| `nvim-forge dev [--headless] [--keep-env]` | 基于隔离 HOME/XDG/RPC 启动项目开发实例 |
| `nvim-forge test [--suite unit\|integration\|ui\|all] [--json] [--keep-artifacts]` | 调用项目原生 `scripts/test.lua`（mini.test）并解析 `nvim-forge.test/v1` 报告；断言失败/超时/空报告 exit 4 |
| `nvim-forge check [--json]` | 静态配置/Lua 语法/health 检查；缺可选工具为警告，缺必需工具 exit 3 |
| `nvim-forge fmt [--check]` | 使用 StyLua 格式化或校验项目 Lua 文件；`--check` 不写入 |
| `nvim-forge docs [--check]` | 生成/校验 `doc/tags` 与 `:help` 可解析性；`--check` 不写入 |
| `nvim-forge build [--version V] [--lua-version 5.1] [--sync] [--tests] [--check] [--verify-install] [--force] [--json]` | 校验 manifest/lock/模块/语法/发布 tag，生成 rockspec、确定性运行时源包与 `dist/manifest.json`；可选阶段显式声明，防覆盖 |
| `nvim-forge publish [--dry-run] [--execute --confirm] [--target git\|luarocks\|all] [--version V] [--json]` | 默认 dry-run 输出计划命令/artifact，无副作用；Git-only 项目阻止 LuaRocks；真实上传在本版本禁用（exit 5 `publish_not_performed`） |
| `nvim-forge skill list\|show NAME\|install --target-dir DIR [--dry-run]\|uninstall --target-dir DIR\|export --output FILE [--force] [--json]` | 管理可选全局 Forge Skill：列表/详情、显式目标安装/更新（事务回滚、冲突保护）、仅删未修改自有文件的卸载、确定性独立 zip 导出 |

全局选项：`--version`、`--verbose`；`--json` 输出 `schema_version: "nvim-forge/v1"` 信封到 stdout，诊断/错误到 stderr。退出码：0 成功，1 通用失败，2 用法/路径安全，3 环境/缺必需工具，4 测试失败/超时，5 构建/发布失败。

## 3. 模板功能

| 模板 | 最小 Neovim | 功能 | 运行时依赖 | 分发 |
|---|---|---|---|---|
| `basic` | 0.10.0 | `setup` 配置校验合并、用户命令、`status()`/`show()`、`checkhealth`；unit/integration/UI 测试（11 用例，含 80x24 屏幕与按键） | 无 | Git/pack、LuaRocks rockspec |
| `library` | 0.10.0（测试） | 纯 Lua 函数库（`normalize_text`/`clamp`/`chunk`/`version`），无 `vim`，Lua 5.1/LuaJIT 兼容；mini.test + 独立 pure-Lua spec | 无 | 复制 `lua/`、Git、rockspec |
| `tui` | 0.12.0 | morph.nvim 浮动状态面板，按键 `+`/`<CR>`/`-`/`r`/`q`，状态更新、外部关闭清理、可重复开关、屏幕基线 | `morph-nvim` v0.2.4（Git） | **Git-only**（不宣称 LuaRocks 可发布） |
| `agent` | 0.10.0 | 可替换 transport 注册表（fixture 进程内流、cli 本地子进程）、session 状态机/事件/取消/超时、流式 UI、mock CLI，无模型 API/账户 | 无 | Git/pack、rockspec |
| `rpc` | 0.10.0 | 严格 Content-Length stdio JSON-RPC 2.0 客户端：并发 id、超时、`$/cancelRequest`、迟到响应、协议错误、shutdown/exit、清理；无网络端口 | 无 | Git/pack、rockspec |

所有模板共享：`AGENTS.md`+`CLAUDE.md`、`.agents/rules/`（6 条规则含按实际 nvim-mcp 0.7.2 校验的调试流程）、默认 `.mcp.json`+`.codex/config.toml` 与 `.agents/skills`/`.claude/skills` 上游 skills（33 文件，`--no-mcp` 可跳过并由 init 补齐）、`lux.toml`/`lux.lock`、`tests/minimal_init.lua`、`scripts/test.lua`、`scripts/dev.lua`、`doc/<ns>.txt`、README 原生工作流与无 Forge 发布步骤；项目内不含 `nvim-forge` 全局 Skill。

## 4. 工具版本、依赖与许可证

| 组件 | 版本 | 来源/用途 | 许可证 |
|---|---|---|---|
| nvim-forge | 0.1.0 | 本项目 | MIT |
| Python | 要求 >=3.12；验证环境 3.13.13（uv venv / 系统 3.12.3） | 运行时 | PSF |
| uv | 0.11.7 | Python 脚手架/构建/工具安装 | MIT / Apache-2.0 |
| hatchling | 1.33.0（uv build 隔离解析） | 构建后端 | MIT |
| Typer / Rich / Jinja2 / tomlkit | 0.29.4 / 14.3.4 / 3.1.6 / 0.15.3 | CLI 运行时依赖 | MIT / MIT / BSD-3-Clause / MIT |
| pytest / Ruff / ty | 9.2.0 / 0.17.7 / 1.4.0 | 开发测试 | MIT / MIT / MIT |
| Neovim | 0.13.0-dev-ac8459a（LuaJIT 2.1.1774896198，API 14）；CI 固定 0.10.4/0.12.7/0.13.0 | 宿主运行时 | Apache-2.0（含 Vim 许可组件） |
| Lux (`lx`) | 0.55.10（SHA-256 `676fb1ea…bba8c` Linux x86_64） | Lua 依赖管理与 rockspec | LGPL-3.0 |
| Lua | 5.1.5（可选独立 spec） | 纯 Lua 测试 | MIT |
| StyLua | 2.7.0（zip SHA-256 `0614b17b…21849`） | 可选格式化（`fmt`/`check`） | MPL-2.0 |
| nvim-mcp | 0.7.2（sha `54b3df0fa360e2136af2084729ce6b6ede120f66`） | 项目 MCP 配置、Skills 安装、调试工作流 | Apache-2.0 |
| mini.nvim | v0.18.0（Git） | 模板测试依赖（test-only，不进运行时 rockspec） | MIT |
| morph.nvim | v0.2.4（Git） | tui 模板运行时依赖（Git-only，不 vendoring） | MIT |
| inspect | 3.1.3（LuaRocks 纯 Lua，验收/测试依赖示例） | 真实 LuaRocks 依赖消费验证 | MIT |
| selene / lua-language-server / emmylua_ls | 本地未安装 | 可选工具（缺失仅警告） | MPL-2.0 / MIT / MIT |

完整第三方 attribution 见 `THIRD_PARTY_NOTICES.md`；依赖矩阵见 `docs/templates.md` 与 `docs/development/dependencies.md`。已确认项目元数据/uv.lock 无 `mise`、`nvelope` 依赖。

## 5. 发布方式与当前状态

- **Python 分发**：`uv build` 生成 wheel/sdist；`uv tool install --from dist/nvim_forge-0.1.0-py3-none-any.whl nvim-forge` 干净安装验证；sdist 可重建文件集合一致的 wheel；wheel/sdist 含全部模板与全局 Skill 资源。PyPI 名称 `nvim-forge`/`nvim_forge`/`nvimforge`/`forge-nvim` 在 2026-12-17 查询均 404（可用），未变更品牌，**未上传 PyPI**。
- **Skill 分发**：`nvim-forge skill export --output dist/nvim-forge-skill-0.1.0.zip --json` 生成确定性独立 zip（9 文件 + manifest，可独立解压）；安装使用显式 `--target-dir`，`new/init` 永不自动安装。
- **插件分发**：Git/pack 原生安装与 LuaRocks rockspec 本地构建/安装/独立 Neovim require/卸载回滚均实测；`tui` 为 Git-only，`publish --target luarocks` 拒绝；`publish` 默认 dry-run，`--execute --confirm` 在本版本返回 `publish_not_performed`（无外部副作用）；**未 push、未上传 LuaRocks、未实际发布**。
- **CI**：`.github/workflows/ci.yml`（lint、三平台 Python tests、产物构建、固定 revision nvim-mcp 构建、Ubuntu 0.10.4/0.12.7/0.13.0 + macOS + Windows smoke 矩阵，只读权限）与 `.github/workflows/release.yml`（手动 `workflow_dispatch` + 受保护 `release` 环境，仅构建/校验 artifacts）。GitHub Actions **未执行**（本地无 runner 且未 push）；macOS/Windows 与 Neovim 最小版本矩阵 **BLOCKED/未验证**。

## 6. 验收场景矩阵与证据

所有场景在 Linux x86_64 实际执行，结果文件 `reports/acceptance/results.json`（`success: true`）。

| 场景 | 结果 | 执行平台 | 关键结果 | 证据路径 |
|---|---|---|---|---|
| 1 CLEAN-INSTALL | PASS | Linux | wheel 安装于仓库外；`--version`/`--help`/`doctor` exit 0；空 PATH 缺工具 doctor exit 3（nvim/lx missing + advice） | `reports/acceptance/1-clean-install-doctor.json`, `1-clean-install-doctor-missing.txt` |
| 2 CREATE-BASIC | PASS | Linux | `工作 空间` 路径；dry-run 0 写入；重复 new 拒绝；Git 初始化；33 Skills×2；sync×2 lock 稳定；require；dev headless；all 11 passed | `reports/acceptance/2-create-basic.json`, `junit/3-DEV-TEST.xml` |
| 3 DEV-TEST | PASS | Linux | 6 workflow tests passed；注入失败 exit 4；恢复通过；unit/integration/UI 真实断言 | `reports/acceptance/3-dev-test.json`, `junit/3-DEV-TEST.xml`, `logs/3-DEV-TEST.log` |
| 4 DEPENDENCY | PASS | Linux | LuaRocks `inspect@3.1.3` 真实安装/锁变化/二次稳定/require；rockspec 含约束；无 Forge 独立 host 安装/require/回滚 | `reports/acceptance/4-dependency.json` |
| 5 TEMPLATES | PASS | Linux | 4 模板 + 全模板业务测试 5 passed；错误/取消/超时/退出；无监听端口 | `reports/acceptance/junit/5-TEMPLATES.xml`, `logs/5-TEMPLATES.log` |
| 6 EXISTING-PROJECT | PASS | Linux | 12 scaffold tests passed；未提交修改/手工文件/第三方 Skill 保留；dry-run 无写入；重复 init 幂等；冲突零写入 | `reports/acceptance/6-existing-project.json`, `junit/6-EXISTING-PROJECT.xml` |
| 7 SKILL | PASS | Linux | 2 skill tests passed；显式临时目录安装/卸载；9 文件 hash 匹配；引导 CLI 流程；保留用户文件 | `reports/acceptance/7-skill.json`, `junit/7-SKILL.xml` |
| 8 BUILD-RELEASE | PASS | Linux | dist 文件 hash/manifest 匹配；解包检查；build --verify-install；publish dry-run/execute 零副作用 | `reports/acceptance/8-build-release.json` |
| 9 PLATFORM | PASS（Linux）/ BLOCKED（macOS、Windows） | Linux | 工具版本/边界测试 82 passed；macOS/Windows CI 未执行 | `reports/acceptance/9-platform.json`, `docs/compatibility/platforms.md` |
| 10 SECURITY/REGRESSION | PASS | Linux | 无权限目录 exit 2 结构化 + 零写入；缺工具 exit 3；路径穿越/shell 元字符拒绝；token 不泄漏；249 passed；无 mise/nvelope | `reports/acceptance/10-security.json`, `junit/FINAL-REGRESSION.xml` |
| 11 PROJECT-AGENT | PASS | Linux | 5 模板默认 MCP 契约全通过；缺 nvim-mcp 阻塞与 --no-mcp；init 补齐不覆盖业务；无项目级 Forge Skill | `reports/acceptance/11-project-agent.json` |
| 12 MCP-DEBUG | PASS | Linux | 真实 nvim-mcp 沙箱复现按键失败→修复→重建验证→清理；工作实例未变 | `reports/acceptance/junit/12-MCP-DEBUG.xml`, `logs/12-MCP-DEBUG.log` |
| 13 WITHOUT-FORGE | PASS | Linux | 干净环境按 README 完成 sync、新增功能+失败复现/修复、原生测试/smoke/stylua/语法检查、rockspec 与本地消费/回滚 | `reports/acceptance/13-without-forge.json` |
| 14 INIT-TEMPLATES | PASS（复核新增） | Linux | 五模板 `new --no-mcp → init → init`：首次 exit 0 且业务文件哈希不变，二次 init 差异为空；记录工具版本 | `reports/acceptance/14-init-templates.json` |

自动化测试统计（历史交付与复核修复分别记录）：
- 历史全量：**249 passed, 0 failed, 0 skipped**（`reports/acceptance/junit/FINAL-REGRESSION.xml`，`logs/FINAL-REGRESSION.log`；历史独立复跑 249 passed in 67.55s）。
- 复核修复后本地全量：**277 passed, 0 failed, 0 skipped**（2026-12-17，68.51s；Linux 本机工具路径下执行；远程 Linux CI 尚未运行）。
- 分场景 JUnit：DEV-TEST 6、TEMPLATES 5、EXISTING-PROJECT 12、SKILL 2、PLATFORM 82、MCP-DEBUG 1、FINAL-REGRESSION 249，全部 0 失败。
- 静态门禁：`uv lock --check`、`ruff check .`、`ruff format --check .`、`ty check src tests` 全部通过。

## 7. 缺陷闭环

| ID | 级别 | 缺陷 | 修复 commit | 回归与结果 |
|---|---|---|---|---|
| D-01 | P1 | `new` 写入无权限目标父目录时抛未处理 PermissionError，输出 `internal error` 且无 JSON envelope | `1af6d3d` | `tests/integration/test_scaffold_basic.py::test_new_permission_denied_parent_reports_clean_error` PASS；验收 10 `target_not_writable` exit 2 |
| D-02 | P1 | 生成 basic README 缺少无需 Forge 的发布/构建步骤；agent/rpc 未给出显式 `git tag` 命令，影响 WITHOUT-FORGE 指引 | `1af6d3d` | `tests/unit/test_template_catalog.py::test_readmes_document_native_release_steps_without_forge` PASS；验收 13 PASS |
| D-03 | P2 | rpc README 命令拼写 `lsx sync` | `1af6d3d` | 同上模板 README 测试断言无 `lsx`；PASS |

历史交付时：P0：无；P1：2 项全部关闭；P2：1 项关闭。

复核修复（针对 `reports/PLAN_REVIEW.md`，2026-12-17）：
- P0-01 五模板 init：`.nvim-forge.json` 保留模板/命名，旧项目安全检测或 `--template`；证据 `reports/acceptance/14-init-templates.json`。
- P0-02/P0-04 并发与临时文件：独占创建登记、回滚只删本事务未替换文件；临时文件随机独占 fd 写入与原子替换。
- P0-03 fmt/docs 路径：拒绝符号链接目录/悬空链接/多级链接/已有 tags 链接，docs 在隔离目录生成并安全写回。
- P0-05 强制构建回滚：临时文件预生成、备份并恢复旧产物与 manifest。
- P0-06/P1-01 启动与报告：dev 初始化异常终止；Lua/Python 要求至少一个通过用例；畸形报告结构化 exit 4。
- P1-02 模板最低版本预检；P1-03 tag 提交与 HEAD 一致性；P1-04 publish 标签复用与先规划标签再构建；P1-05 Linux-only CI + JUnit/版本证据门禁；P1-06 测试镜像按需启用、加锁并原子准备；P1-07 状态与逐模板证据更新；P1-08 结构化 `:help` 参数调用与特殊文件名测试。
- P2-01 共享项目根解析；P2-02 分离产物事务/rockspec 校验。
- 本地门禁：ruff check/format、ty、`uv lock --check`、全量 pytest **277 passed / 0 skipped**；远程 Linux CI 未执行，客户端内验证仍为 client-unverified。

## 8. 已知限制与未验证内容

- **未发布**：PyPI/LuaRocks/GitHub 均未发布或 push；真实 `publish --execute` 被有意禁用，仅为手工 Runbook 准备。
- **平台**：macOS、Windows 未在本地执行（BLOCKED/未验证）；Windows PowerShell 安装脚本、Windows Lux 的 cargo 构建路径、Windows 进程终止分支、macOS runner 的 Lux 归档/回退路径待 CI 实际验证。
- **Neovim 版本矩阵**：本地验证使用 0.13.0-dev；CI 固定 0.10.4/0.12.7/0.13.0 并配置 SHA-256，但矩阵尚未实际运行，最小版本由矩阵确认这一项仍待完成。
- **Agent 客户端**：Claude Code 2.1.351/Codex 0.177.4 仅实测项目配置发现（Claude 显示 Pending approval，Codex 因未 trust 未列出）；客户端内实际 MCP 工具调用与 Forge Skill 自动加载为 **client-unverified**；本地通过真实 nvim-mcp stdio 驱动验证工具协议。
- **离线**：sync 完成后 `.lux` 可离线执行 test/dev/check/build；本地 fixture mirror 可在无外网下完成同步；但 Lux 在 `.lux` 缺失且远端不可达时无通用离线解析/缓存回退（实测失败，可能残留部分 `lux.lock`/空 tree）；CI 需要联网。
- **上游行为**：morph.nvim 懒创建模块级隐藏 textlock probe buffer 属上游行为，清理断言限定插件自有资源；`tui` 不可发布 LuaRocks。
- 其余可选工具（selene、lua-language-server、emmylua_ls）本地未安装，按可选缺失报告。

## 9. 下一阶段建议

1. 获得授权后 push 分支并运行 GitHub Actions，收集 Linux/macOS/Windows 与 Neovim 0.10.4/0.12.7/0.13.0 矩阵结果，更新平台报告与最小版本确认。
2. 在受保护 `release` 环境触发手动 release workflow 复核 wheel/sdist/skill zip，再按 `docs/release.md` Runbook 人工上传 PyPI 与适用的 LuaRocks rockspec。
3. 如需客户端内联调，在已授权的 Claude Code/Codex 项目中确认信任并验证 MCP 工具调用与全局 Skill 加载，将 `client-unverified` 更新为实测结果。
4. 按需为 Windows 增加可复现的 Lux 安装缓存或打包分发路径，减少 cargo 首次构建时间。

## 10. 交付 dist/ 文件名与 SHA-256（本地，gitignored）

| 文件 | 大小 (bytes) | SHA-256 |
|---|---|---|
| `dist/nvim_forge-0.1.0-py3-none-any.whl` | 242146 | `a34eee891827f49d0434d1f097c8f724b8d80ec89bdc2d97799bcd7917715ed8` |
| `dist/nvim_forge-0.1.0.tar.gz` | 277572 | `5f54cde65b58bb56c9a2a528577ccf31e8c10a4f408b2d8dd6ddcd65ad824ce9` |
| `dist/nvim-forge-skill-0.1.0.zip` | 13822 | `4626866f274f63887875481f0d8ca6567c5350483559503c06546f6acf60e64b` |
| `dist/local-plugin-basic/sample-0.1.0-1.rockspec` | 587 | `4585edd7f4b502169a36ac7279374101d568918b98a0580f4258eef653298d01` |
| `dist/local-plugin-basic/sample-0.1.0.tar.gz` | 4691 | `5be34aab952bd0f77d8f3aff311bcb78a3dc0f003225ae8b5b6c752330c63aa1` |
| `dist/local-plugin-basic/manifest.json` | 867 | `a4f7b75fef829f15b3462debb61bb8b021d251eafd463a1685dc6f9b07d7894a` |

`dist/local-plugin-basic/` 由真实工具执行 `new basic --no-mcp → lx sync → git tag v0.1.0 → nvim-forge build --tests --check --verify-install` 生成，退出码 0。wheel 与 sdist 可由 `uv build` 重建；完整校验/打包测试在 `tests/integration/test_release_packaging.py`。

## 11. Quickstart（当前为本地构建，尚未发布到任何公共仓库）

以下命令在仓库根目录开始（需 Python 3.12+、uv、nvim、lx、git；默认 MCP 集成另需 nvim-mcp；`stylua` 可选）：

```bash
cd /path/to/nvim-force
uv sync --locked
uv build                                   # 生成 dist/nvim_forge-0.1.0-*.whl/.tar.gz
uv tool install --from dist/nvim_forge-0.1.0-py3-none-any.whl nvim-forge

# 1) 生成默认 basic 项目（含双客户端配置与项目 Skills；--no-mcp 可跳过）
nvim-forge new awesome.nvim --path ./projects
cd projects/awesome.nvim

# 2) 原生开发与测试（不依赖 Forge 运行时；也可直接用 nvim-forge test/dev）
lx sync --lua-version 5.1
nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite all
nvim --headless -u tests/minimal_init.lua -c "luafile tests/smoke.lua" -c "qa!"
nvim -l scripts/dev.lua --headless          # 交互式去掉 --headless
# 或从 Forge 运行：
nvim-forge dev --headless
nvim-forge test --suite all --json

# 3) MCP 调试（需客户端信任项目配置；步骤见 .agents/rules/debugging.md）
#    在 Claude Code/Codex 中打开项目并批准 nvim-mcp；本机真实 MCP 协议/工具已由测试验证。
claude mcp list

# 4) 本地构建与发布预演（dry-run 无副作用；真实上传在本版本禁用）
git add -A && git commit -qm "initial" && git tag v0.1.0
nvim-forge build --tests --check --verify-install --json
nvim-forge publish --dry-run --json

# 5) 可选全局 Forge Skill（显式目录，先预览，可卸载；不会自动安装）
nvim-forge skill export --output ./nvim-forge-skill-0.1.0.zip --json
nvim-forge skill install --target-dir ./tmp-skills --dry-run
nvim-forge skill install --target-dir ./tmp-skills
nvim-forge skill uninstall --target-dir ./tmp-skills
```

> 说明：上述 `uv tool install --from dist/...` 使用本地已构建 wheel；`nvim-forge` 目前**未发布到 PyPI**，不提供可直接从公共索引安装的版本；`publish --execute --confirm` 在 0.1.0 版本返回 `publish_not_performed`，真实发布需按 `docs/release.md` Runbook 手工执行。
