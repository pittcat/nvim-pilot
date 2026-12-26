# Phase 02 — 工具链探测与 Lux 适配

前置：Phase 01 PASS。目标：可靠调用真实 Lux / Neovim；识别能力与版本，而非假设所有平台行为一致。

## 任务
1. 查验当前官方资料与实际 CLI（lx --help、lx new/add/sync/build/test/generate-rockspec 等帮助、nvim --version）；记录版本、链接、命令帮助及限制至 docs/compatibility/lux.md 和 tool matrix。确认 LuaJIT/5.1 profile、Lua 库搜索路径、lockfile 名称/提交策略、run/test 的环境变量传递、生成 rockspec 的语法、支持 Git 依赖及发布限制。若某功能没验证，不宣称支持。
2. 实现 CommandRunner：argv list、cwd、最小必要 env、timeout、输出捕获与 stream 模式；超时/中断清理子进程（Windows 与 POSIX 分支），保留可复现错误信息；测试命令参数中的空格、非 ASCII 与 shell 元字符。
3. 实现 LuxAdapter / NeovimAdapter / GitAdapter。通过 shutil.which 与显式覆盖路径解析 executable；不得自动修改 PATH；适配器返回结构化结果。Neovim 检测 Lua 版本、vim API、可用编译特性；原生库 ABI 不匹配需区分诊断。
4. 实现 doctor [--json]：required（nvim、lx；Git 在需拉取时）、optional（StyLua、Selene、LuaLS/EmmyLua 等）；输出版本、路径、兼容性及建议。缺 required 非零，缺 optional 不导致失败。doctor 不写用户配置。
5. 实现 bootstrap --dry-run：输出缺失工具、来源、安装动作；真实 bootstrap 只对已实现且明确选中的平台/工具执行，默认不安装。没有用户授权、离线或无法校验下载时，给出手动命令并停止；禁止管道执行未知安装脚本。
6. 做最小 Lux 实验：临时 Lua 项目、固定纯 Lua 依赖、sync、lock、Neovim 内 require、外部普通 Neovim require 失败/成功差异验证；选择实际可行的项目内加载方法。不得只通过普通 lua 解释器判定插件可用。用小型本地 fixture 测试离线行为；在线测试需明确 label。

7. 用相邻 nvim-mcp 仓库的 README.md、src/skills/、skills/nvim-plugin-dev/SKILL.md 对照实际二进制，验证 `nvim-mcp skills list` 和 `nvim-mcp skills install --dir DIR [--dry-run]`。在临时目录实测安装、引用文件展开、冲突及退出码。记录版本、来源、兼容命令和所需 Skill 名。运行时只依赖可执行程序，禁止依赖相邻源码路径。
8. doctor 分开报告原生工具链、nvim-mcp 二进制及 Skills 子命令、两个客户端的项目配置与 Skill 完整性。编写配置前核对 Codex 与 Claude Code 当前官方规范，记录版本、项目根目录发现、信任和启用条件。静态检查无法证明 MCP 已连接。普通原生检查允许缺 MCP，默认 new/init 按 03 预检。

## 测试与门禁
- 用真实 nvim-mcp 在含空格的目录安装完整 Skills，校验共享 references。模拟缺失、旧版本和安装失败，确认诊断可指导修复。
- mock runner 验证缺工具、超时、错误码、异常输出、包含空格的路径、离线、版本不受支持。
- 真机 doctor + lx sync + nvim smoke，保存实际 argv/exit code；真实依赖可在 Neovim LuaJIT 里 require。
- 对照原用户 XDG/HOME 配置，确保未修改；缓存只写项目或专用 sandbox。
- macOS/Linux/Windows 的实现差异记录；本地未覆盖平台由 07 CI 补验，不能标记已验证。若本阶段必须的本地 Lux/Neovim 缺失且无法安装，BLOCKED。

## 交付
adapters、doctor/bootstrap、tool matrix、实际运行记录、reports/02-REPORT.md。通过后进入 03。
