# Phase 07 — 包分发、跨平台 CI 与发布预演

前置：06 PASS。目标：得到可安装的 Python wheel/sdist、可独立分发的 Skill、可消费的 Neovim 插件模板；发布准备通过，但不自动推送或真实上传。

## 任务
1. 完成 build workflow：nvim-forge build 在生成项目里校验 Lux manifest、运行 sync/tests/check（明确可选项），按 02 验证的命令构建或生成 rockspec，产物放项目 dist/，有 artifact manifest（name、version、sha256、用途）。禁止跨路径写入与覆盖未确认产物。
2. Python 自身打包：uv build；从 wheel 安装到干净临时 env 或用 uv tool 的本地 wheel 安装方式；从 cwd 之外调用 CLI、生成所有模板、读取 Skill，验证 importlib.resources 资源包含正确。sdist 也能重建 wheel；记录构建工具版本。检查 PyPI 名称可用性，冲突只报告并提出备选，未经用户确认不改品牌。
3. 插件发布策略：
   - Git 基础分发：README 给出 lazy.nvim / vim.pack 等安装方式，实际验收至少一种原生 pack 安装。
   - LuaRocks：符合 LuaRocks 规则的模板生成 rockspec，校验包名、源码 tag、module 目录、依赖、build/安装内容。使用本地 rock build/install 流程或 Lux 支持的对应验证，不需真实上传。测试消费者在独立 Neovim 中 require，不能依赖开发目录。
   - 有非 LuaRocks Git 依赖或原生库的模板：明确分发限制及独立安装方法，不宣称可直接发布到 LuaRocks；未验证的路径不标记支持。
   - nvim-forge publish 默认 dry-run，输出版本、目标、待执行命令、artifact；真实发布必须显式参数加用户确认，本文阶段不执行上传。
4. GitHub Actions：lint/type/python test、build artifact、模板生成功能测试、真实 Lux+Neovim smoke 和 UI test 矩阵。在 Linux、Windows、macOS 执行核心流程，确定 Neovim minimum 与 current stable；固定工具版本/来源，CI 缓存 key 包含 OS/arch、工具版本、uv.lock、Lux lock；缓存不能掩盖无缓存失败。测试 job 默认只读权限、无发布 token；发布 job 手动触发并使用受保护环境/受限权限。
5. 离线：提供依赖缓存准备说明，实测至少一个无网络的本地 fixture/预缓存恢复场景；若 Lux 或原生依赖尚不具备通用离线能力，清楚列为限制。不得把已有缓存就绪冒充全量离线交付。CI 需要联网则文档明确。
6. 文档：安装、卸载、升级、环境变量、doctor、模板兼容性、开发/发布两套依赖管理方案、CI 排障。记录许可证与第三方 attribution；项目内不要包含 API token、私有路径或完整环境转储。

## 分发边界

- wheel/sdist 包含全部规则、客户端配置模板及全局 nvim-forge Skill。项目 Skills 由兼容版本的 nvim-mcp 在生成时安装。CI 分别准备固定版本的 nvim-mcp 和无 MCP 的原生测试环境。
- 从 wheel 生成五种模板，检查隐藏目录、配置和引用在 Git 跟踪并重新检出后仍完整。排除本地日志、授权数据和沙箱产物。插件 rockspec 只安装运行所需文件。
- 给每个插件补齐无需 Forge 的发布步骤，实测本地 Git 消费或适用的 rockspec 构建、安装与回滚。验证全局 Skill zip 可单独解压，不进入插件仓库。

## 验证
- uv build 得到 wheel/sdist；从 wheel 干净安装并执行 --help/new/dev/test/skill install；sdist 重建、资源清单、无凭证。
- 不使用开发仓库目录验证消费端；依赖运行例子至少验证一个真正来自 LuaRocks 的纯 Lua 包（独立宿主），并明确普通 Git 插件路径部署依赖的限制。
- CI 矩阵实际结果：每平台核心流程与至少 basic UI 测试；模板扩展尽量全覆盖；若某平台当前不能实际执行，明确 BLOCKED/未验证，不能宣布三平台通过。最小 Neovim 版本由矩阵确认。
- 失败的 publish/dry-run 不生成外部副作用；无账户也能通过本阶段发布准备测试。

## 交付
wheel/sdist、本地插件 build 产物、Skill zip、CI YAML、兼容矩阵、发布 Runbook、reports/07-REPORT.md。通过后进入 08。
