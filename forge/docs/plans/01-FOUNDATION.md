# Phase 01 — Python 工程基础与 CLI 契约

前置：00-ROADMAP.md。目标：空仓库可用 uv 安装、测试与执行 CLI，不依赖 Neovim 或 Lux 即可显示帮助。

## 任务
1. 检查现有仓库；配置 Python >=3.12、src layout、pyproject.toml、uv.lock、LICENSE（建议 MIT，创建前确认现有许可证不冲突）、README、AGENTS.md。选择当前可用构建 backend（如 hatchling）；声明 console script nvim-forge = nvim_forge.cli:main。
2. 记录 ADR-001：uv 管理 Python 项目；Lux 管理生成的 Lua 项目；不引入 mise/nvelope。ADR-002：默认 Typer、Rich、Jinja2、pytest、Ruff；避免过度依赖，类型检查工具选一个并锁定。开发与运行依赖分组；禁止隐式系统级 pip 安装。
3. 架构：cli 层解析参数，workflow 层协调，adapter 层运行外部程序，scaffold 层处理模板；业务层不直接打印、退出或调用 Typer。构建统一异常模型、Result 数据结构和输出接口。
4. 实现 --help、--version、基本命令分组；未实现命令不伪装成功，明确未实现并非零退出。约定 --json（适用子命令）、--verbose、--dry-run（写操作）行为。CLI 帮助应说明参数、退出码。
5. 建立安全的 Path 与临时目录工具：限制生成路径、拒绝目录穿越、非法 Windows 文件名、意外符号链接覆盖；独立测试跨平台路径和 Unicode。
6. 在 CLI 契约中区分项目生成（new/init）、项目诊断（doctor）和全局 Forge Skill 管理（skill）。预留 NvimMcpAdapter，帮助与版本命令无需安装 nvim-mcp 或 Agent 客户端。
7. 编写测试与开发者命令；本阶段不需要联网下载 Neovim 或 Lua 包。

## 测试与门禁
- uv lock --check / uv sync --locked（按已安装 uv 版本验证）；uv run pytest；uv run ruff check .；uv run ruff format --check .；选定类型检查命令实际通过。
- uv run nvim-forge --help、--version；未知参数非零；JSON schema 和 stderr/stdout 分离；模拟错误不泄漏环境变量。
- 从仓库外的临时 cwd 启动已安装包；源码布局不能依赖当前路径。路径安全测试（../、绝对目标、空名、Unicode、Windows 保留名/尾部点空格、目标已存在）。
- 检查 uv.lock 已入库、无 mise/nvelope、无私有路径或凭证。现有用户工作区未被破坏。

## 交付
源码、锁文件、配置、基础测试、两份 ADR、README Quickstart，reports/01-REPORT.md。通过后进入 Phase 02。
