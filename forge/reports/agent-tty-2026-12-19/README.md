# agent-tty 实测记录

2026-12-19，macOS arm64。使用仓库现有生成器，未改生成的 Lua 文件。

## 安装与检查

本机用 npm 的独立 prefix 安装 `agent-tty@0.5.0`，目录为 `~/.local/opt/agent-tty-0.5.0`。使用该目录的 Playwright 执行 `install chromium --only-shell`，浏览器缓存放在其 browsers 子目录。启动入口 `~/.local/bin/agent-tty` 为子进程指定该缓存，尊重已有 PLAYWRIGHT_BROWSERS_PATH。未修改 PATH。

在空临时目录中复现时，用项目所需的 Lua 包管理器 lx 0.55.10。此次使用临时下载的 macOS arm64 发行包，SHA-256 为 `6be3e0c050d8531b7122dbf5e098a3c863b73c3570ca884caf6d2269e8d30d0b`。本机的 lux 是视频下载器，不能替代 lx。

## 复现步骤

以下是等价操作。将 nvim-forge 和 lx 换成本机可执行文件的路径。分别生成 `nvim-forge new prooftui.nvim -t tui --no-mcp` 与 `nvim-forge new proofagent.nvim -t agent --no-mcp`。进入各自项目根目录后执行 `lx sync --lua-version 5.1`。

```bash
export AGENT_TTY_HOME="$(mktemp -d)"
agent-tty skills get agent-tty
agent-tty doctor --json
agent-tty create --cwd "$PWD" --cols 100 --rows 30 --json -- "$(command -v nvim)" -l scripts/dev.lua
```

将返回的 result.sessionId 记为 SID。以下每行在观察前一步结果后单独使用。两个项目分别建立会话。

- 用 `agent-tty type "$SID" ':ProoftuiStatus' --append-newline --json` 打开面板。agent 项目替换为 `:ProofagentStatus`。
- 用 `agent-tty snapshot "$SID" --format text --json` 读屏。出现回车提示才执行 `agent-tty send-keys "$SID" Enter --json`，随后重新读屏。
- 面板依次输入 +、Enter，执行 `agent-tty resize "$SID" --cols 90 --rows 26 --json`，再输入 -、r、q，重新打开。普通字符使用 `agent-tty type "$SID" '+' --json` 的形式，Enter 使用 send-keys。每步读取快照。计数和奇偶性依次为 0/even、1/odd、2/even、缩放后 2/even、1/odd、0/even，重开后为 0/even。
- agent 项目首次见到 completed 和完整响应后输入 q。再在 Neovim 命令行执行 `:lua require('proofagent').setup({delay_ms=1500, timeout_ms=20000})`。重开后处理提示，执行 `agent-tty wait "$SID" --text 'state: streaming' --timeout 5000 --json`，核对快照并立即输入 c。两次后续快照均显示 cancelled。默认 5 毫秒配置未测试取消。
- 用 `agent-tty screenshot "$SID" --json` 保存关键帧。退出时关闭浮窗，输入 `:qa!` 并回车。即使中途失败也要从外层终端执行 `agent-tty destroy "$SID" --json` 并检查 `agent-tty list --json`。本次两个会话均已销毁。

## 原生测试

分别在两个插件根目录运行 `nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite all`。tui 7 项零失败，agent 两次均有 2 项失败，见同目录日志。两处失败发生在发出取消操作之前，尚未确定为什么未观察到 streaming。未验证 MCP、焦点恢复或异常中断清理。
