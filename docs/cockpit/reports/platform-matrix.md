# D02 平台与 Neovim 版本矩阵

执行日期：2026-12-26/27。GitHub `releases/latest` 查询结果为 `v0.13.0`，与
最低支持版本相同；按“同一版本只跑一次”，每个平台只执行一次 0.13.0。

| 平台 | Neovim 版本 | 状态 | 证据 |
|---|---|---|---|
| macOS arm64 (Darwin 27.3.0) | 0.13.0 | 通过 | `nvim-forge test --suite smoke --json`、`--suite all --json`（72/72），`nvim-forge check --json`（16 pass / 1 legacy skip / 0 fail），`nvim-forge fmt --check`（47 文件），`selene .`（0 errors / 0 warnings） |
| macOS arm64 | 最新稳定版 v0.13.0 | 与最低版本相同，不重复执行 | 上游 `releases/latest` 返回 v0.13.0 |
| Linux arm64 · Ubuntu 24.04.5 LTS | 0.13.0 | 通过 | 通过 SSH 在本地内网 Ubuntu 主机执行：官方 `nvim-linux-arm64.tar.gz` v0.13.0；`tests/smoke.lua` → `smoke: ok`；`scripts/test.lua --suite all` → 72 passed / 0 failed / 0 skipped（3036 ms，exit 0）。报告：`linux-0.13.0-all.json`、`linux-0.13.0-smoke.txt`、`linux-0.13.0-platform.txt` |
| Linux arm64 · Ubuntu 24.04.5 LTS | 最新稳定版 v0.13.0 | 与最低版本相同，不重复执行 | 同上；同一版本只跑一次 |

说明：Linux 测试使用隔离临时目录 `/tmp/nvim-cockpit-linux-d02`（运行后
清理），未修改 Ubuntu 主机上的用户配置或仓库；主机通过 Existing SSH 配置
访问，项目以 tar + `COPYFILE_DISABLE=1` 复制以避免 macOS AppleDouble 文件。
