# Phase 08 — 全链路验收、缺陷收敛与交付

前置：01–07 PASS，或按 00 规则先修复缺失门禁。目标：从用户和 Agent 视角验证完整项目，不再增加新功能。

## 验收场景（必须实际运行）
1. CLEAN-INSTALL：从已构建的 wheel 在新环境安装 nvim-forge，不使用源码目录；--version、--help、doctor 正常；缺工具有明确非零/建议。
2. CREATE-BASIC：生成在含空格/Unicode 的临时工作目录；确认 no overwrite / dry-run；Git 可用时初始化；实际 lx sync；锁文件可重复、require 成功。
3. DEV-TEST：交互 dev 人工验证或可自动驱动的等效场景；headless dev；unit、integration、UI suite 全部执行；真实命令、按键、状态变化；注入一个必然失败的断言后确认 test 失败且不泄漏资源，再恢复。
4. DEPENDENCY：添加真实的 LuaRocks 纯 Lua 依赖（版本约束经核实），sync、require、锁文件变化及第二次同步；验证生成插件的消费端运行无需 nvim-forge Python 进程、uv 环境或开发目录；明确所需 Lua 依赖如何安装/定位。
5. TEMPLATES：生成 library/tui/agent/rpc，各项 Phase 05 业务测试全部通过；测试错误、取消、超时、退出；不启动外部 API、不暴露默认端口。
6. EXISTING-PROJECT：创建带手工文件与未提交修改的 fixture，init 默认不覆盖；重复运行幂等；错误操作不破坏现有配置。
7. SKILL：安装到显式临时目录、验证 references、使用全局 nvim-forge Skill 指导 CLI 创建和测试项目；卸载仅移除自身内容；检查实际 Agent 路径/版本限制。
8. BUILD-RELEASE：本地 Python/插件/Skill 产物可解包使用，checksum 对应；publish dry-run 无远程变化；检查适用模板的 rockspec consumer 测试；不需要真实 PyPI/LuaRocks 发布。
9. PLATFORM：校验 07 的 CI 或实际机器结果、工具版本与退出码；Linux、macOS、Windows 逐项标注 PASS/FAIL/BLOCKED；不可用平台不造假。检查路径、进程、HOME/XDG、symlink、离线和 C 模块兼容边界。
10. SECURITY/REGRESSION：恶意模板参数、路径穿越、shell 元字符、无权限目录、缺工具、超时、无网络、token 保护、无用户配置改动；全量回归通过，依赖树中无 mise/nvelope（文档中说明排除项允许）。

11. PROJECT-AGENT：从 wheel 默认生成全部模板，检查两个入口、规则、双客户端配置、上游 Skills 及引用，确认无项目级 Forge Skill。模拟 nvim-mcp 缺失、安装中断、冲突和重复 init。验证 --no-mcp 生成后可无损补齐，全局目录不变。
12. MCP-DEBUG：从重新检出的 tui 项目开始，不安装全局 Forge Skill。按项目规则用真实 nvim-mcp 沙箱复现一个按键错误，修复后验证选择变化、关闭及资源释放。保留失败与通过证据，核实工作实例未变。按 06 单列两种客户端的实际验证范围。
13. WITHOUT-FORGE：在没有 Forge CLI、全局 Skill、MCP 服务和 Forge 开发仓库的环境中，仅依据生成项目说明完成依赖同步、新增功能、复现并修复失败、运行原生测试与静态检查、构建和本地消费验证。不得借用 Forge 虚拟环境或全局 Lua 依赖。

## 缺陷收敛
- 缺陷记录 ID、严重级别、复现、预期/实际、影响范围、修复 commit、回归命令及结果；P0/P1 全部关闭后才能通过。功能不可用不得通过调整测试预期掩盖。
- 实际失败优先原因定位；重现不了则标记不确定，不能虚报修复。对于平台缺少资源，明确需要的环境/工具、未验证范围、可复用验证步骤。
- 只在验收修复范围内修改，不新增模板、框架或替换技术栈。最终重新执行所有 Python 与插件门禁、检查 artefacts。

## 最终交付报告
生成 reports/FINAL_REPORT.md 与 reports/STATUS.md：
- 版本、commit SHA、目录树、已实现 CLI 清单、各模板功能。
- Python/Lua 工具版本、依赖/许可证、发布方式。
- 场景矩阵、实际命令、执行平台、测试通过/失败/跳过及证据路径。
- 已知限制、未验证内容、缺陷闭环、下一阶段建议。
- Quickstart：从安装本地 wheel 或开发版到默认 new、原生开发、MCP 调试、构建和可选全局 Skill 安装 的可复制真实命令，区分已发布与尚未发布。
- 交付 dist/ 文件名、hash；如实际未发布，明确状态“发布准备完成”，不得声称 PyPI/GitHub/LuaRocks 已上线。

验收通过条件：所有 P0/P1 与必需场景通过、有真实证据、用户配置不受影响、状态报告完整。不满足则 FAIL/BLOCKED，并列出用户要做的最小决策。仅本地 commit；真实发布和 push 留待用户授权。
