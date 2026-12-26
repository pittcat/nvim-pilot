-- Shared read-only Tree-sitter point inspection. Concatenated ahead of each
-- entrypoint so `TSProbe` stays a chunk-local value. Never calls get_parser,
-- get_node, language.add or creates highlight groups.
local TSProbe = (function()
    local M = {}

    local function opt_index(value, key)
        local ok, item = pcall(function()
            return value[key]
        end)
        if ok then
            return item
        end
        return nil
    end

    local function method_is_fn(value, name)
        return type(opt_index(value, name)) == "function"
    end

    local function valid_language_tree(value, buf)
        if type(value) ~= "table" and type(value) ~= "userdata" then
            return false
        end
        for _, name in ipairs({ "lang", "parse", "children" }) do
            if not method_is_fn(value, name) then
                return false
            end
        end
        local ok_lang, lang = pcall(function()
            return value:lang()
        end)
        if not ok_lang or type(lang) ~= "string" or lang == "" then
            return false
        end
        if method_is_fn(value, "source") then
            local ok_src, src = pcall(function()
                return value:source()
            end)
            if ok_src and type(src) == "number" and src ~= buf then
                return false
            end
        end
        return true
    end

    local function native_parsers_table()
        local ts = type(vim) == "table" and vim.treesitter or nil
        local get_parser = type(ts) == "table" and ts.get_parser or nil
        if type(get_parser) ~= "function" or type(debug) ~= "table" then
            return nil, "vim.treesitter.get_parser or debug API is unavailable"
        end
        if type(debug.getinfo) ~= "function" or type(debug.getupvalue) ~= "function" then
            return nil, "debug.getinfo/getupvalue is unavailable"
        end
        local ok_info, info = pcall(debug.getinfo, get_parser, "Su")
        if not ok_info or type(info) ~= "table" then
            return nil, "debug info for vim.treesitter.get_parser is unavailable"
        end
        local source = info.source or ""
        if info.what ~= "Lua" or not source:match("^@.*[/\\]lua[/\\]vim[/\\]treesitter%.lua$") then
            return nil, "vim.treesitter.get_parser is wrapped or has an unexpected source; parser registry unverifiable"
        end
        local nups = math.min(tonumber(info.nups) or 0, 32)
        for i = 1, nups do
            local ok_up, name, val = pcall(debug.getupvalue, get_parser, i)
            if ok_up and name == "parsers" then
                if type(val) ~= "table" then
                    return nil, "parsers upvalue is not a table"
                end
                local ok_mt, mt = pcall(getmetatable, val)
                if not ok_mt or (mt ~= nil and type(mt) ~= "table") then
                    return nil, "parsers table metatable has an unrecognized layout"
                end
                return val, nil
            end
        end
        return nil, "named parsers upvalue was not found on vim.treesitter.get_parser"
    end

    -- Locate an already attached LanguageTree without creating one.
    function M.locate(buf)
        local hl_active = false
        local highlighter = nil
        local ok_hl, active_map = pcall(function()
            return vim.treesitter.highlighter.active
        end)
        if ok_hl and type(active_map) == "table" then
            local ok_entry, active = pcall(function()
                return active_map[buf]
            end)
            if ok_entry and type(active) == "table" then
                hl_active = true
                highlighter = active
            end
        else
            hl_active = vim.NIL
        end

        if hl_active == true then
            local hl_parser = opt_index(highlighter, "tree") or opt_index(highlighter, "_parser")
            if valid_language_tree(hl_parser, buf) then
                return hl_parser,
                    {
                        parser_attached = true,
                        highlighter_active = true,
                        source = "observed",
                        basis = "LanguageTree held by the active treesitter highlighter; parser was never created",
                    }
            end
            return nil,
                {
                    parser_attached = true,
                    highlighter_active = true,
                    source = "unknown",
                    basis = "treesitter highlighter is active but its LanguageTree layout is unrecognized",
                }
        end

        local parsers, reason = native_parsers_table()
        if not parsers then
            return nil,
                {
                    parser_attached = vim.NIL,
                    highlighter_active = hl_active,
                    source = "unknown",
                    basis = reason .. "; the read-only probe never calls get_parser and never creates a parser",
                }
        end

        local entry = rawget(parsers, buf)
        if entry == nil then
            return nil,
                {
                    parser_attached = false,
                    highlighter_active = hl_active,
                    source = "observed",
                    basis = "native treesitter get_parser registry has no parser entry for buffer "
                        .. tostring(buf)
                        .. "; the probe never calls get_parser and never creates a parser",
                }
        end
        if valid_language_tree(entry, buf) then
            return entry,
                {
                    parser_attached = true,
                    highlighter_active = hl_active,
                    source = "observed",
                    basis = "existing parser from the native get_parser registry read via rawget; get_parser was never called",
                }
        end
        return nil,
            {
                parser_attached = vim.NIL,
                highlighter_active = hl_active,
                source = "unknown",
                basis = "parser registry entry does not match the expected LanguageTree layout or buffer",
            }
    end

    local function contains_point(sr, sc, er, ec, row, col)
        local after_start = sr < row or (sr == row and sc <= col)
        local before_end = row < er or (row == er and col < ec)
        return after_start and before_end
    end

    M.contains_point = contains_point

    local function range_four(range)
        if type(range) ~= "table" or type(range[1]) ~= "number" or type(range[2]) ~= "number" then
            return nil
        end
        if #range == 6 then
            return range[1], range[2], range[4], range[5]
        end
        if #range == 4 and type(range[3]) == "number" and type(range[4]) == "number" then
            return range[1], range[2], range[3], range[4]
        end
        return nil
    end

    local function default_priority()
        local ok, prio = pcall(function()
            return vim.hl and vim.hl.priorities and vim.hl.priorities.treesitter
        end)
        return (ok and type(prio) == "number") and prio or 100
    end

    -- Collect captures of every already attached tree (ancestors and recursive
    -- injections included) whose metadata-adjusted half-open range covers the point.
    function M.captures(lt, buf, row, col)
        local captures = {}
        local seen = {}
        local report = {
            complete = true,
            languages = {},
            injections = {},
            reasons = {},
            stale = false,
            unparsed = false,
            trees_checked = 0,
            queries_checked = 0,
        }
        if not valid_language_tree(lt, buf) then
            report.complete = false
            table.insert(report.reasons, "parser is not a verifiable LanguageTree for this buffer")
            return captures, report
        end

        local langs_seen = {}
        local inj_seen = {}
        local function note_lang(list, seen_set, lang)
            if not seen_set[lang] then
                seen_set[lang] = true
                table.insert(list, lang)
            end
        end

        local function add_reason(text)
            for _, existing in ipairs(report.reasons) do
                if existing == text then
                    return
                end
            end
            if #report.reasons < 20 then
                table.insert(report.reasons, text)
            end
        end

        local visited = {}
        local stack = { { lt, true } }
        local prio_default = default_priority()
        while #stack > 0 do
            local item = table.remove(stack)
            local node, is_root = item[1], item[2]
            if not visited[node] then
                visited[node] = true
                local ok_lang, lang = pcall(function()
                    return node:lang()
                end)
                if ok_lang and type(lang) == "string" and lang ~= "" then
                    note_lang(report.languages, langs_seen, lang)
                    if not is_root then
                        note_lang(report.injections, inj_seen, lang)
                    end
                else
                    report.complete = false
                    add_reason("a child LanguageTree did not report a valid language")
                end

                if type(node) == "table" and rawget(node, "_trees") == nil then
                    report.unparsed = true
                end
                local ok_valid, valid = pcall(function()
                    return node:is_valid()
                end)
                if ok_valid and valid == false then
                    report.stale = true
                end

                local ok_parse, trees = pcall(function()
                    return node:parse()
                end)
                local query = nil
                if type(lang) == "string" and lang ~= "" then
                    local ok_q, q = pcall(vim.treesitter.query.get, lang, "highlights")
                    if ok_q and type(q) == "table" and type(q.iter_captures) == "function" then
                        query = q
                    else
                        report.complete = false
                        add_reason("highlights query could not be read for language " .. lang .. ": " .. tostring(q))
                    end
                end

                if not ok_parse or type(trees) ~= "table" or next(trees) == nil then
                    report.complete = false
                    add_reason("no parsed tree available for language " .. tostring(lang) .. ": " .. tostring(trees))
                elseif query then
                    report.queries_checked = report.queries_checked + 1
                    for _, tst in ipairs(trees) do
                        local ok_root, root = pcall(function()
                            return tst:root()
                        end)
                        if ok_root and root then
                            report.trees_checked = report.trees_checked + 1
                            local ok_iter, iter_err = pcall(function()
                                for id, cap_node, metadata in query:iter_captures(root, buf, row, row + 1) do
                                    local cap_name = type(query.captures) == "table" and query.captures[id] or nil
                                    if type(cap_name) == "string" then
                                        local cap_meta = type(metadata) == "table" and metadata[id] or nil
                                        local ok_range, range = pcall(vim.treesitter.get_range, cap_node, buf, cap_meta)
                                        if not ok_range or type(range) ~= "table" then
                                            local ok_r2, r2 = pcall(function()
                                                return { cap_node:range() }
                                            end)
                                            range = (ok_r2 and r2) or nil
                                        end
                                        local sr, sc, er, ec = range_four(range)
                                        if sr and contains_point(sr, sc, er, ec, row, col) then
                                            local ok_nt, node_type = pcall(function()
                                                return cap_node:type()
                                            end)
                                            local prio = tonumber(
                                                type(metadata) == "table"
                                                    and (
                                                        metadata.priority
                                                        or (type(cap_meta) == "table" and cap_meta.priority)
                                                    )
                                            ) or prio_default
                                            local key = table.concat({
                                                lang,
                                                cap_name,
                                                tostring(sr),
                                                tostring(sc),
                                                tostring(er),
                                                tostring(ec),
                                                tostring(node_type),
                                            }, "|")
                                            if not seen[key] then
                                                seen[key] = true
                                                table.insert(captures, {
                                                    capture = cap_name,
                                                    language = lang,
                                                    lang = lang,
                                                    node = ok_nt and node_type or vim.NIL,
                                                    range = {
                                                        start_row = sr,
                                                        start_col = sc,
                                                        end_row = er,
                                                        end_col = ec,
                                                    },
                                                    priority = prio,
                                                    coordinate_system = "zero_based_row_and_utf8_byte_column",
                                                    source = "observed",
                                                    basis = "highlights query capture whose metadata-adjusted half-open byte range contains the point",
                                                })
                                            end
                                        end
                                    end
                                end
                            end)
                            if not ok_iter then
                                report.complete = false
                                add_reason(
                                    "highlights capture iteration failed for language "
                                        .. lang
                                        .. ": "
                                        .. tostring(iter_err)
                                )
                            end
                        else
                            report.complete = false
                            add_reason("tree root could not be read for language " .. lang)
                        end
                    end
                end

                local ok_ch, children = pcall(function()
                    return node:children()
                end)
                if ok_ch and type(children) == "table" then
                    local keys = {}
                    for key, child in pairs(children) do
                        if type(key) == "string" then
                            table.insert(keys, key)
                        end
                    end
                    table.sort(keys)
                    for _, key in ipairs(keys) do
                        local child = children[key]
                        if type(child) == "table" or type(child) == "userdata" then
                            table.insert(stack, { child, false })
                        end
                    end
                end
            end
        end

        table.sort(captures, function(a, b)
            local ra, rb = a.range, b.range
            if ra.start_row ~= rb.start_row then
                return ra.start_row < rb.start_row
            end
            if ra.start_col ~= rb.start_col then
                return ra.start_col < rb.start_col
            end
            if ra.end_row ~= rb.end_row then
                return ra.end_row < rb.end_row
            end
            if ra.end_col ~= rb.end_col then
                return ra.end_col < rb.end_col
            end
            if a.language ~= b.language then
                return a.language < b.language
            end
            return a.capture < b.capture
        end)
        return captures, report
    end

    -- Binary-safe SHA-256 digest via base64 (NUL bytes never reach Vimscript strings).
    function M.content_digest(content)
        if type(content) ~= "string" then
            return nil
        end
        local ok, digest = pcall(function()
            return vim.fn.sha256(vim.base64.encode(content))
        end)
        return (ok and type(digest) == "string") and digest or nil
    end

    -- Compute global line-start byte offsets and per-file spans for contents
    -- concatenated with "" exactly like query.get's read_query_files.
    function M.concat_spans(paths, contents)
        local line_starts = { 1 }
        local spans = {}
        local base_offset = 1
        local base_line = 1
        for i, path in ipairs(paths) do
            local content = type(contents[i]) == "string" and contents[i] or ""
            local nl = 0
            for pos in content:gmatch("()\n") do
                nl = nl + 1
                line_starts[#line_starts + 1] = base_offset + pos
            end
            spans[i] = {
                path = path,
                start_byte = base_offset,
                end_byte = base_offset + #content - 1,
                byte_len = #content,
                start_line = base_line,
            }
            base_offset = base_offset + #content
            base_line = base_line + nl
        end
        return line_starts, spans
    end

    -- Map 1-based (line, col) from "Query error at L:C" to file and local line.
    function M.map_query_error(line_starts, spans, line, col)
        if type(line) ~= "number" or type(col) ~= "number" or line < 1 then
            return nil
        end
        local line_start = line_starts[line]
        if not line_start then
            return nil
        end
        local offset = line_start + math.max(math.floor(col) - 1, 0)
        for _, span in ipairs(spans) do
            if span.start_byte <= offset and offset <= span.end_byte then
                return {
                    path = span.path,
                    start_byte = span.start_byte,
                    local_line = line - span.start_line + 1,
                    global_offset = offset,
                }
            end
        end
        return nil
    end

    return M
end)()
