# v4b sanitized user prompt and exchange

多语言同仓：Go（标准库）CLI 在 tools/wordstat/ 构建到 tools/wordstat/bin/wordstat（统计 runes 和 bytes），cli 模板插件在 plugin/（namespace wordstat）调用同一产物，:Wordstat 与 Lua API、终端一致（含 'a 中 🚀'），缺失报 spawn_error。
