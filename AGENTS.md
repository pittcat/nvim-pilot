# Nvim Pilot

只在任务命中时读取对应文件。跨模块时按影响范围补读，禁止启动时批量读取。
保留当前分支，分支操作和发布须经用户明确授权。每次变更评估 Skills 影响。

- 设计新功能前检查能力重叠 → [agent-tty](docs/agent-tty.md)
- 构建、编码、常规测试或提交 → [开发](docs/development.md)
- 修改模块间共享的参数、配置、结果或依赖 → [联动适配](docs/development/integration.md)
- 工程命令、模板或 Python → [Forge](docs/development/forge.md)
- MCP 工具、连接或权限 → [MCP](docs/development/mcp.md)
- Lua 重载、监听或资源释放 → [Cockpit](docs/development/cockpit.md)
- 生成工程并实际调试 → [联合使用](docs/development/managed.md)
- 跨模块验证、CI 或验收 → [联合验收](docs/development/acceptance.md)
- 工作流、示例或 Skill 受影响 → [Skill 适配](docs/development/skills.md)
- 功能交付、安装、同步或服务重启 → [更新流程](docs/development/install.md)
- 迁移或兼容旧配置 → [迁移](docs/migration.md)
- 发布或回退 → [发布](docs/release.md)
