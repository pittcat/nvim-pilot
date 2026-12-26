# nvim-forge — 总体开发计划与执行协议

## 1. 目标与边界

把 Neovim 插件作为可初始化、可复现、可测试、可交付的软件工程项目。核心交付是一个可直接交给 Codex 或 Claude Code 开发的插件目录。生成后，即使移除 Forge CLI 和全局 Skill，也能依据项目文档独立开发、测试、调试和发布。面向人类与 AI Agent，不要求最终插件用户安装 Python、uv 或 nvim-forge。

已确定：Python 3.12+、uv 管理脚手架；Lux（命令 lx）管理 Lua 项目依赖；Neovim / LuaJIT 为插件运行时；支持 macOS、Linux、Windows。**明确排除 mise 和 nvelope**。不自研包管理器、Lua 解释器、UI 引擎、测试框架；不做常驻服务或 GUI；默认生成流程需要兼容的 nvim-mcp 来安装项目 Skills，显式 `--no-mcp` 可生成纯原生开发环境。插件运行和原生测试均不依赖 MCP、Agent、cmux 或 tmux。暂用项目名 nvim-forge，PyPI 名称是否可用要到发布阶段核实。

默认技术选择：Typer、Jinja2（StrictUndefined）、Rich、tomlkit（仅修改 TOML 时）、pytest、Ruff；Pydantic 仅在标准库 dataclass 难以满足复杂配置校验时启用。类型检查选一套（Pyright 或 ty），不要重复引入。mini.test 作为 Neovim 集成/UI 测试默认候选；StyLua、Selene、LuaLS 或 EmmyLua 视实际可用性选用。使用 Lux 原生操作，CLI 只编排工作流；依赖版本、实际 backend、锁文件名、rockspec 生成方式以已安装版本的帮助、实际执行和官方文档为准。

## 2. 交付架构

- Python CLI：项目初始化、环境健康检查、工具适配、dev/test/check/fmt/build/docs/publish 工作流、机器可读输出。
- 模板：basic（默认）、library、tui、agent、rpc；native 仅列为后续拓展。不默认引入 UI/网络库；按模板特性选择兼容的依赖及发布途径。
- 项目规则由 Forge 按模板生成。AGENTS.md 和 CLAUDE.md 指向同一套 .agents/rules/，包含当前项目的原生开发命令。
- 项目调试能力由 nvim-mcp 提供。new/init 默认生成两个客户端配置并安装两套项目级 Skills，具体契约见 03。客户端授权和工具可用性单独验证。
- 全局 nvim-forge Skill 仅指导使用脚手架，单独分发、显式安装。任何模板均不包含它。
- 发布：Python wheel/sdist；模板随 wheel 分发；生成插件可通过 Git 与兼容 rockspec 的管理器或 LuaRocks 安装。含原生模块时验证宿主 ABI。
- 文档：中文开发计划、英文 CLI 命令/代码/commit；面向用户的 Quickstart、平台兼容矩阵、故障排查、发布流程。

建议仓库：
```text
pyproject.toml
uv.lock
src/nvim_forge/
  cli.py
  config.py
  adapters/
  workflows/
  scaffolding/
  templates/
skills/nvim-forge/
tests/{unit,integration,e2e,templates}/
docs/{adr,compatibility,development}/
reports/
.github/workflows/
```

## 3. 顺序执行

| 阶段 | 计划文件 | 依赖 | 完成后能力 |
|---|---|---|---|
| 01 | 01-FOUNDATION.md | 无 | uv + Python 包、CLI、基础测试 |
| 02 | 02-TOOLCHAIN-LUX.md | 01 | 环境探测、Lux、Neovim 与 nvim-mcp 适配 |
| 03 | 03-SCAFFOLD-BASIC.md | 02 | basic、项目规则、双客户端配置与项目 Skills |
| 04 | 04-DEV-TEST-WORKFLOW.md | 03 | 隔离 dev/test/check、真正的 UI 测试 |
| 05 | 05-TEMPLATES.md | 04 | library/tui/agent/rpc 模板 |
| 06 | 06-AGENT-SKILL.md | 05 | 全局 Forge Skill、项目调试与客户端验证 |
| 07 | 07-PACKAGE-RELEASE.md | 06 | 分发、CI、平台兼容与发布预演 |
| 08 | 08-FINAL-ACCEPTANCE.md | 07 | 从干净机器到交付的全链路验收 |

不要并行修改同一阶段依赖的公共接口。允许阶段内部不冲突的测试/审查并行。工作区一级目录为现有仓库根目录；首次执行若为空则初始化 Git。保留现有 git history、用户文件和未提交修改；不擅自 reset、清理未跟踪文件或 push。若有 AGENTS.md，先读取并遵守。

## 4. 每阶段 Agent 执行协议

1. 读取本文件、当前计划、上一阶段报告与当前源码；记录 git status、工具版本、已知限制。校验前置门禁，不满足则先修复或标记 BLOCKED，禁止假装完成。
2. 从干净可重复环境运行 baseline。真实调用外部工具与 mock 单元测试分开；测试不应依赖用户 init.lua、工作目录偶然状态或全局 LuaRocks。
3. 实施、运行测试、审查 diff。外部命令必须逐参数调用、明确 cwd/env/timeout，默认不使用 shell=True；用户输入不能成为 shell 命令、任意覆盖路径或依赖执行入口。
4. 安全约束：默认不自动联网安装工具、不使用 sudo、不改用户 PATH/Neovim 配置、不发布或注销软件包、不覆盖用户文件。下载/安装由显式命令、可审查清单和明确授权触发。只使用可信来源，记录版本/校验值；测试不需要个人账号。需要 token 时使用环境变量，不写入报告。
5. 写 reports/NN-REPORT.md（基线、变更文件、实际命令/exit code、通过/失败/跳过数量、未验证平台、风险、后续项），同时更新 reports/STATUS.md。阶段状态：PASS、BLOCKED 或 FAIL。只有必需测试通过且证据充分才可 PASS；有未验证的必需平台则标记 BLOCKED，不能把 skip 当 pass。
6. 更新实际用户文档、测试用例和 ADR。兼容性变化需要说明。允许本地 commit（英文 Conventional Commits），但不得自动推送。报告要列出 commit SHA 或工作树状态。阶段通过后继续下一阶段；任何关键失败停止后续依赖阶段。

## 5. 统一质量门禁

- Python：uv lock/check、uv sync --locked、Ruff 格式与 lint、选定的类型检查、pytest；命令应随项目实际配置落地并写入文档。无法证明跨平台支持时标明未验证。
- 生成项目：干净配置下 nvim --headless 执行 smoke、mini.test 集成与 UI 测试；不只断言文件存在。验证真正 require、命令、状态变化及错误传播。
- 约定 CLI 成功退出 0，失败非 0；确定并文档化具体退出码（建议 usage=2，环境=3，测试=4，构建/发布=5）。--json 输出使用版本化 JSON，诊断信息走 stderr；不以文本解析作为内部协议。
- 不将用户 token、绝对私有路径、设备日志或敏感环境变量写入报告；临时目录自动清理，失败产物可显式保留。
- 所有生成模板必须至少有一个真实 smoke test。支持矩阵由实际 CI 及本机证据决定，不假设任何 Lua C 扩展自动跨平台。
- 不把发布凭证上传、实际发包、安装用户 Skill 作为本地阶段成功的必要条件；先通过可复现的 dry-run。正式发布需用户确认。

## 6. MVP 验收定义

能从安装好的 Python wheel 启动 CLI，创建 basic 模板，使用 Lux 同步依赖，隔离启动 Neovim，通过测试、静态检查、构建/rockspec 检查和干净环境消费端验证；其余模板同样能启动与测试；默认项目可用 nvim-mcp 完成调试，移除 Forge 后原生工作流仍通过，全局 Forge Skill 可独立安装；没有 mise/nvelope；真实跨平台证据与限制清晰。计划只要求完成本地开发和发布准备，不授权实际上线。
