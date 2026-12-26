# Phase 04 — 隔离开发环境与完整测试工作流

前置：03 PASS。目标：让开发者和 Agent 从同一入口启动插件、执行断言与 UI 测试，任何失败可靠传递。

## 工作流命令
- dev [--headless] [--keep-env]：启动独立的 Neovim 开发实例；默认交互，不把 dev 状态写进用户 init。
- test [--suite unit|integration|ui|all] [--json] [--keep-artifacts]：选择真实测试；不支持的 suite 明确报错。
- check：静态校验和健康检查；可选工具缺失明确报告，CI-required 工具缺失非零。
- fmt [--check]：默认仅项目范围，--check 禁止写入；使用 StyLua 或已验证的 Lux 格式化接口，避免重复格式化器。
- docs：生成或校验帮助文档，验证 :help / helptags；没有引入生成器时从模板文档起步。
- build 暂作本地准备和校验，最终包交付在 07 落地。

## 任务
1. 创建运行环境隔离器：专用临时 HOME/XDG（Windows 对应目录和环境变量），必要环境变量白名单、临时 RPC socket/pipe、项目 runtimepath、Lux 依赖加载和固定 cwd。使用 02 验证过的方法；不要盲目 source 用户配置或依赖 LUA_INIT 一定被 Neovim 执行。开发交互实例应允许终端输入；测试实例 headless。记录环境路径但不泄漏个人目录。
2. 采用 mini.test 作为 Neovim 集成/UI 测试默认候选；确认安装、版本固定、runtimepath、child Neovim Screen 与测试 API。mini.test 可以作为测试依赖通过已验证途径获得，不要求用户安装在全局。若 Lux 发布格式不允许其 Git test dependency，改用正式 rock 或独立测试依赖安装方案；在 ADR 写明。
3. 测试分层：纯逻辑单元（实际 LuaJIT 或 Neovim 内）、集成（命令/Buffer/window/extmark/autocmd）、UI（child Neovim 真实 screen snapshot 与操作），并校验异步事件/退出码。Busted 可选，不强制依赖；busted-nlua 等后端未经跨平台验证不得列为默认。
4. 最小 UI 测试：basic 可开 scratch buffer 展示状态（若不扩展产品功能，可在测试 fixture 中渲染），发送按键触发实际 UI 行为、断言 screen 或结构化 buffer 和光标变化；稳定尺寸/字体无关、禁用不相关配置；snapshot 明确生成和更新流程，不自动覆盖失败基准。
5. 测试错误门禁：故意失败用例验证非零；超时杀掉子进程；断言错误日志可定位；运行后确认不会留下 Neovim 实例、pipe、临时目录（用户要求保留除外）。
6. 设计机器可读测试结果：suite/case/state/duration/exit_code/artifacts；仅在 runner 实际提供细粒度数据时写 case 数，否则报告 suite 级，不捏造。成功/失败/跳过明确区分。
7. 编写 test runner 与 check/fmt/docs workflow、标准命令说明，模板内也提供原生命令入口，保证没有 CLI 仍可测试。

## 项目内的原生工作流

在 README、两个 Agent 入口及对应规则中列出已实测的项目根目录命令，覆盖 lx 同步、以 scripts/dev.lua 启动隔离开发实例、headless smoke、完整测试、格式和静态检查。提供可直接执行的 Lua 测试入口，确保失败传递到进程退出码。Forge CLI 只作为快捷方式。需要 mini.test 时，测试文件采用 tests/**/test_*.lua，记录如何让沙箱加载同一版本的依赖。

debugging.md 写明如何用最小配置复现、检查 :messages、命令注册、runtimepath 和模块来源、验证修复并清理实例。可用 MCP 时按 06 的沙箱步骤操作。无 MCP 时仍可用 headless 和 child Neovim 断言，不能把缺少的 MCP 验证记为通过。

## 验证
- 从独立副本移除 Forge CLI、全局 Skill 和 MCP 的可见性，逐条执行文档中的原生命令，比较成功与故意失败的结果。
- basic 的 unit/integration/ui 全部真实执行；UI 截图比较与操作验证至少一项；注入失败、超时、缺 optional/required 工具均符合契约。
- 对比运行前后用户配置；在不同 cwd、包含空格/Unicode 路径运行；重复执行无残余数据。
- 替代 runner 未验证时不标记支持；跨平台后续 CI 负责真实执行。
- 通过 Python 回归与生成插件 Lua 测试，确认命令日志和 exit code 可供 Agent 判断。

## 交付
workflows、隔离环境、真实测试套件与日志、docs/testing.md、reports/04-REPORT.md。通过后进入 05。
