-- Read-only context and reviewed plugin adapter probes for the diagnose tool.
-- Nothing is loaded, executed, mutated or registered.
local params = vim.json.decode(...)
local op = params.op
local warnings = {}

local function opt(value)
    if value == nil or value == vim.NIL then
        return nil
    end
    return value
end

local function opt_id(value)
    value = opt(value)
    if type(value) ~= "number" then
        return nil
    end
    return math.floor(value)
end

local function fail(code, message)
    return { error = { code = code, message = message } }
end

local function buffer_name(buf)
    local name = vim.api.nvim_buf_get_name(buf)
    if name == "" then
        return nil
    end
    return name
end

local function resolve_target(request)
    local win = opt_id(request.window)
    local buf = opt_id(request.buffer)
    if win and not vim.api.nvim_win_is_valid(win) then
        return nil, nil, "window is not valid: " .. tostring(win)
    end
    if buf and not vim.api.nvim_buf_is_valid(buf) then
        return nil, nil, "buffer is not valid: " .. tostring(buf)
    end
    if win and buf and vim.api.nvim_win_get_buf(win) ~= buf then
        return nil, nil, ("window %d does not show buffer %d (conflicting target)"):format(win, buf)
    end
    if win and not buf then
        buf = vim.api.nvim_win_get_buf(win)
    end
    if not win and not buf then
        win = vim.api.nvim_get_current_win()
        buf = vim.api.nvim_get_current_buf()
    end
    if not win then
        for _, candidate in ipairs(vim.api.nvim_list_wins()) do
            if vim.api.nvim_win_get_buf(candidate) == buf then
                win = candidate
                break
            end
        end
    end
    if not buf then
        buf = vim.api.nvim_get_current_buf()
    end
    return win, buf, nil
end

local function context(request)
    local win, buf, err = resolve_target(request)
    if err then
        return fail("conflicting_target", err)
    end
    local target_win_valid = win ~= nil and vim.api.nvim_win_is_valid(win)
    local target_buf_valid = buf ~= nil and vim.api.nvim_buf_is_valid(buf)
    local relation_ok = target_win_valid and target_buf_valid and vim.api.nvim_win_get_buf(win) == buf
    local version = vim.version()
    return {
        data = {
            pid = vim.fn.getpid(),
            version = string.format("%d.%d.%d", version.major, version.minor, version.patch),
            cwd = vim.fn.getcwd(),
            current_win = vim.api.nvim_get_current_win(),
            current_buf = vim.api.nvim_get_current_buf(),
            current_tab = vim.api.nvim_get_current_tabpage(),
            mode = vim.api.nvim_get_mode().mode,
            target = {
                window = win,
                buffer = buf,
                window_valid = target_win_valid,
                buffer_valid = target_buf_valid,
                relation_ok = relation_ok,
                changedtick = target_buf_valid and vim.api.nvim_buf_get_changedtick(buf) or nil,
                name = target_buf_valid and buffer_name(buf) or nil,
                filetype = target_buf_valid and vim.bo[buf].filetype or nil,
            },
            focus = {
                window = vim.api.nvim_get_current_win(),
                buffer = vim.api.nvim_get_current_buf(),
                is_target_window = win ~= nil and vim.api.nvim_get_current_win() == win,
                is_target_buffer = buf ~= nil and vim.api.nvim_get_current_buf() == buf,
            },
            source = "observed",
            basis = "nvim_get_current_win/buf/tabpage, nvim_get_mode and nvim_buf_get_changedtick",
        },
        warnings = warnings,
    }
end

local function scalar(value)
    local kind = type(value)
    if kind == "string" or kind == "number" or kind == "boolean" then
        return { known = true, value = value }
    end
    return { known = false, type = kind }
end

local function raw_scalar(root, key)
    if type(root) ~= "table" then
        return { known = false, type = "missing" }
    end
    local value = rawget(root, key)
    if value == nil then
        return { known = false, type = "missing" }
    end
    return scalar(value)
end

local function plugin_layers(request)
    local module = opt(request.module)
    if type(module) ~= "string" or module == "" then
        return fail("invalid_params", "module is required")
    end
    -- Reviewed fixture adapter only. Unknown modules report gaps in all four
    -- layers instead of reading arbitrary tables or invoking metamethods.
    if module ~= "diagnosis_fixture" then
        return {
            data = {
                module = module,
                adapter = "none",
                supported = false,
                layers = {
                    default = { known = false, reason = "no reviewed adapter for this module" },
                    user = { known = false, reason = "no reviewed adapter for this module" },
                    cache = { known = false, reason = "no reviewed adapter for this module" },
                    effective = { known = false, reason = "no reviewed adapter for this module" },
                },
                dependencies = { known = false, reason = "no reviewed adapter for this module" },
                source = "unknown",
                basis = "reviewed adapters only; unknown modules are never traversed",
            },
            warnings = { "no reviewed configuration adapter exists for this module" },
        }
    end
    local root = rawget(package.loaded, module)
    if type(root) ~= "table" then
        return {
            data = {
                module = module,
                adapter = "diagnosis_fixture/v1",
                supported = true,
                loaded = false,
                layers = {
                    default = { known = false, reason = "module is not loaded" },
                    user = { known = false, reason = "module is not loaded" },
                    cache = { known = false, reason = "module is not loaded" },
                    effective = { known = false, reason = "module is not loaded" },
                },
                dependencies = { known = false, reason = "module is not loaded" },
                source = "observed",
                basis = "rawget(package.loaded, module); the module was not required",
            },
            warnings = { "module is not loaded; configuration layers are unknown" },
        }
    end
    local config = rawget(root, "config")
    local layers = {
        default = raw_scalar(config, "default"),
        user = raw_scalar(config, "user"),
        cache = raw_scalar(config, "cache"),
        effective = raw_scalar(config, "effective"),
    }
    local backend = raw_scalar(root, "backend")
    local dependency = raw_scalar(root, "dependency_loaded")
    if type(config) ~= "table" then
        for _, name in ipairs({ "default", "user", "cache", "effective" }) do
            layers[name] = { known = false, reason = "config table is missing" }
        end
    end
    return {
        data = {
            module = module,
            adapter = "diagnosis_fixture/v1",
            supported = true,
            loaded = true,
            layers = layers,
            backend = backend,
            dependencies = dependency,
            source = "observed",
            basis = "rawget on package.loaded['diagnosis_fixture'].config and backend; no metamethod calls",
        },
        warnings = warnings,
    }
end

local TS_MODELINE_FORMAT = "^;+%s*inherits%s*:?%s*([a-z_,()]+)%s*$"
local TS_EXTENDS_FORMAT = "^;+%s*extends%s*$"
local TS_SAFE_NAME = "^[%w_%-]+$"
local TS_MAX_LANGS = 32
local TS_MAX_KINDS = 8
local TS_MAX_PARSER_CANDIDATES = 16
local TS_MAX_PARSER_DIGEST_BYTES = 16 * 1024 * 1024
local TS_MAX_QUERY_FILE_BYTES = 2 * 1024 * 1024
local TS_MAX_CONCAT_BYTES = 4 * 1024 * 1024

local function ts_read_bounded(path, max_bytes)
    local stat_ok, stat = pcall(vim.uv.fs_stat, path)
    local size = (stat_ok and type(stat) == "table" and stat.size) or nil
    local mtime_sec = (stat_ok and type(stat) == "table" and type(stat.mtime) == "table") and stat.mtime.sec or nil
    local meta = { size = size, mtime_sec = mtime_sec }
    if size and size > max_bytes then
        meta.skipped = "size_budget"
        return nil, meta
    end
    local ok_open, f = pcall(io.open, path, "rb")
    if not ok_open or not f then
        meta.skipped = "open_failed"
        return nil, meta
    end
    local ok_read, content = pcall(function()
        return f:read("*a")
    end)
    pcall(function()
        f:close()
    end)
    if not ok_read or type(content) ~= "string" then
        meta.skipped = "read_failed"
        return nil, meta
    end
    meta.size = #content
    return content, meta
end

local function ts_canonical(path)
    local ok, real = pcall(vim.uv.fs_realpath, path)
    if ok and type(real) == "string" and real ~= "" then
        return real
    end
    return path
end

local function ts_modelines(content)
    local inherits, extends = false, false
    if type(content) == "string" then
        for line in (content .. "\n"):gmatch("([^\n]*)\n") do
            if line:sub(1, 1) ~= ";" then
                break
            end
            if line:match(TS_MODELINE_FORMAT) then
                inherits = true
            elseif line:match(TS_EXTENDS_FORMAT) then
                extends = true
            end
        end
    end
    return inherits, extends
end

local function ts_explicit_queries_table()
    local set_fn = vim.treesitter and vim.treesitter.query and vim.treesitter.query.set
    if type(set_fn) ~= "function" or type(debug) ~= "table" or type(debug.getupvalue) ~= "function" then
        return nil
    end
    for i = 1, 16 do
        local ok, name, val = pcall(debug.getupvalue, set_fn, i)
        if not ok or name == nil then
            break
        end
        if name == "explicit_queries" and type(val) == "table" then
            return val
        end
    end
    return nil
end

local function ts_named_symbols(info)
    local all_list, named_list = {}, {}
    local symbols = type(info) == "table" and type(info.symbols) == "table" and info.symbols or {}
    for name, is_named in pairs(symbols) do
        if type(name) == "string" then
            table.insert(all_list, name)
            if is_named == true then
                table.insert(named_list, name)
            end
        end
    end
    table.sort(all_list)
    table.sort(named_list)
    local named_set = {}
    local all_set = {}
    for _, name in ipairs(named_list) do
        named_set[name] = true
    end
    for _, name in ipairs(all_list) do
        all_set[name] = true
    end
    return all_list, named_list, named_set, all_set
end

local function ts_parse_query_error(err_message)
    local raw = type(err_message) == "string" and err_message or tostring(err_message)
    local at = raw:find("Query error at", 1, true)
    local msg = at and raw:sub(at) or raw
    local err_line, err_col = msg:match("Query error at (%d+):(%d+)")
    local node_name = msg:match('Invalid node type "([^"]+)"') or msg:match('node type "([^"]+)"')
    return tonumber(err_line), tonumber(err_col), node_name, msg
end

local function treesitter_query(request)
    local started_ns = vim.uv.hrtime()
    local budget_ms = math.max(50, math.min(tonumber(request.budget_ms) or 1200, 5000))
    local proc_start = tonumber(request.process_start_sec)
    local function elapsed_ms()
        return math.floor((vim.uv.hrtime() - started_ns) / 1000000)
    end

    local complete = true
    local warnings_list = {}
    local unchecked_languages = {}
    local langs = {}
    local lang_set = {}
    local function add_lang(lang)
        if type(lang) ~= "string" or not lang:match(TS_SAFE_NAME) or #lang > 64 then
            return false
        end
        if lang_set[lang] then
            return true
        end
        lang_set[lang] = true
        table.insert(langs, lang)
        return true
    end

    local only_lang = opt(request.language)
    if type(only_lang) == "string" and only_lang ~= "" then
        if not add_lang(only_lang) then
            return fail("invalid_params", "invalid language name")
        end
    else
        for _, dir in ipairs(vim.api.nvim_get_runtime_file("queries/*", true)) do
            local base = dir:match("([^/]+)/?$")
            if base then
                add_lang(base)
            end
        end
        for _, p in ipairs(vim.api.nvim_get_runtime_file("parser/*", true)) do
            local file = p:match("([^/]+)$")
            local lang = file and file:match("^([^%.]+)%.[^%.]+$")
            if lang then
                add_lang(lang)
            end
        end
        local hl_ok, active = pcall(function()
            return vim.treesitter.highlighter.active
        end)
        if hl_ok and type(active) == "table" then
            local bufs = {}
            for buf in pairs(active) do
                table.insert(bufs, buf)
            end
            table.sort(bufs)
            for _, buf in ipairs(bufs) do
                local lt = TSProbe.locate(buf)
                if lt then
                    local ok_l, l = pcall(function()
                        return lt:lang()
                    end)
                    if ok_l and l then
                        add_lang(l)
                    end
                end
            end
        end
        local tbuf = opt_id(request.buffer)
        if tbuf and vim.api.nvim_buf_is_valid(tbuf) then
            local lt = TSProbe.locate(tbuf)
            if lt then
                local ok_l, l = pcall(function()
                    return lt:lang()
                end)
                if ok_l and l then
                    add_lang(l)
                end
            end
        end
    end

    local selected_langs = {}
    for i, lang in ipairs(langs) do
        if i <= TS_MAX_LANGS then
            table.insert(selected_langs, lang)
        else
            table.insert(unchecked_languages, lang)
        end
    end
    table.sort(selected_langs)
    if #unchecked_languages > 0 then
        table.sort(unchecked_languages)
        complete = false
    end

    local kinds = {}
    local kinds_req = opt(request.query_kind)
    if type(kinds_req) == "string" then
        kinds_req = { kinds_req }
    end
    if type(kinds_req) == "table" then
        for _, kind in ipairs(kinds_req) do
            if type(kind) == "string" and kind:match(TS_SAFE_NAME) and #kind <= 64 and #kinds < TS_MAX_KINDS then
                local seen = false
                for _, existing in ipairs(kinds) do
                    if existing == kind then
                        seen = true
                    end
                end
                if not seen then
                    table.insert(kinds, kind)
                end
            end
        end
    end
    if #kinds == 0 then
        kinds = { "highlights", "injections" }
    end
    table.sort(kinds)

    local explicit_table = ts_explicit_queries_table()
    local qcache = type(vim.treesitter.query.get) == "table" and rawget(vim.treesitter.query.get, "_cache") or nil
    local qcache_count = 0
    if type(qcache) == "table" then
        for _ in next, qcache do
            qcache_count = qcache_count + 1
        end
    end

    local parsers = {}
    local queries = {}
    local shadowed_queries = {}
    local active_failures = 0
    local unverified_queries = 0

    for _, lang in ipairs(selected_langs) do
        if elapsed_ms() > budget_ms * 0.8 and #parsers > 0 then
            complete = false
            table.insert(unchecked_languages, lang)
        else
            local loaded = false
            if type(vim._ts_has_language) == "function" then
                local ok_has, has = pcall(vim._ts_has_language, lang)
                loaded = ok_has and has == true
            end

            -- Parser binary candidates on disk; never loaded by this probe.
            local parser_candidates = {}
            local digest_seen = {}
            local distinct_digests = 0
            local ppaths = vim.api.nvim_get_runtime_file("parser/" .. lang .. ".*", true)
            for index, path in ipairs(ppaths) do
                if index > TS_MAX_PARSER_CANDIDATES then
                    complete = false
                    break
                end
                local content, meta = ts_read_bounded(path, TS_MAX_PARSER_DIGEST_BYTES)
                local digest = nil
                if content then
                    digest = TSProbe.content_digest(content)
                end
                content = nil
                if digest and not digest_seen[digest] then
                    digest_seen[digest] = true
                    distinct_digests = distinct_digests + 1
                end
                local newer = (type(meta.mtime_sec) == "number" and type(proc_start) == "number")
                        and meta.mtime_sec > proc_start
                    or false
                table.insert(parser_candidates, {
                    path = path,
                    canonical_path = ts_canonical(path),
                    runtime_index = index,
                    preferred_by_runtime = index == 1,
                    size = meta.size,
                    mtime_sec = meta.mtime_sec,
                    digest = digest or vim.NIL,
                    digest_skipped = meta.skipped and meta.skipped or vim.NIL,
                    newer_than_process = newer,
                })
            end

            local memory = {
                loaded = loaded,
                state_count = vim.NIL,
                abi_version = vim.NIL,
                symbol_count = vim.NIL,
                named_symbol_count = vim.NIL,
                named_symbol_fingerprint = vim.NIL,
                named_symbols = vim.NIL,
                basis = loaded
                        and "vim.treesitter.language.inspect on already-loaded language; language.add returned early"
                    or "language is not loaded in target (vim._ts_has_language == false); memory symbols unavailable and parser was never loaded",
            }
            local named_list, named_set, all_set = {}, {}, {}
            if loaded then
                local ok_info, info = pcall(vim.treesitter.language.inspect, lang)
                if ok_info and type(info) == "table" then
                    local all_symbols
                    all_symbols, named_list, named_set, all_set = ts_named_symbols(info)
                    memory.state_count = info.state_count or vim.NIL
                    memory.abi_version = info.abi_version or vim.NIL
                    memory.symbol_count = #all_symbols
                    memory.named_symbol_count = #named_list
                    memory.named_symbol_fingerprint = vim.fn.sha256(table.concat(named_list, "\n"))
                    memory.named_symbols = named_list
                else
                    memory.basis = "language.inspect failed on loaded language: " .. tostring(info)
                    complete = false
                end
            end

            table.insert(parsers, {
                language = lang,
                loaded = loaded,
                parser_candidates = parser_candidates,
                distinct_digest_count = distinct_digests,
                parser_candidates_differ = distinct_digests > 1,
                memory = memory,
            })

            for _, kind in ipairs(kinds) do
                local ok_gf, qfiles = pcall(vim.treesitter.query.get_files, lang, kind)
                local active_paths = {}
                if ok_gf and type(qfiles) == "table" then
                    for _, path in ipairs(qfiles) do
                        if type(path) == "string" then
                            table.insert(active_paths, path)
                        end
                    end
                else
                    table.insert(
                        warnings_list,
                        "query.get_files failed for " .. lang .. "/" .. kind .. ": " .. tostring(qfiles)
                    )
                end

                local active_set = {}
                for _, path in ipairs(active_paths) do
                    active_set[ts_canonical(path)] = true
                end

                local raw_qpaths = vim.api.nvim_get_runtime_file("queries/" .. lang .. "/" .. kind .. ".scm", true)
                local shadowed_for_kind = {}
                for rindex, rpath in ipairs(raw_qpaths) do
                    local canon = ts_canonical(rpath)
                    if not active_set[canon] then
                        local rcontent, rmeta = ts_read_bounded(rpath, TS_MAX_QUERY_FILE_BYTES)
                        local inherits, extends = ts_modelines(rcontent)
                        if not inherits and not extends then
                            local active_base_canon = #active_paths > 0 and ts_canonical(active_paths[1]) or nil
                            local shadow_item = {
                                language = lang,
                                query_kind = kind,
                                path = rpath,
                                canonical_path = canon,
                                runtime_index = rindex,
                                size = rmeta.size,
                                mtime_sec = rmeta.mtime_sec,
                                digest = rcontent and TSProbe.content_digest(rcontent) or vim.NIL,
                                role = "base",
                                shadowed_by = active_base_canon or vim.NIL,
                                reason = "non-extension base query on lower-priority runtimepath is not in query.get_files",
                            }
                            table.insert(shadowed_for_kind, shadow_item)
                            table.insert(shadowed_queries, shadow_item)
                        end
                    end
                end

                local explicit_text = explicit_table
                        and type(explicit_table) == "table"
                        and (function()
                            local per_lang = rawget(explicit_table, lang)
                            if type(per_lang) ~= "table" then
                                return nil
                            end
                            local t = rawget(per_lang, kind)
                            return type(t) == "string" and t or nil
                        end)()
                    or nil
                local source_kind = explicit_text ~= nil and "explicit_override" or "disk_files"

                local active_files = {}
                local contents = {}
                local all_read = true
                local total_bytes = 0
                for index, path in ipairs(active_paths) do
                    local fcontent, fmeta = ts_read_bounded(path, TS_MAX_QUERY_FILE_BYTES)
                    total_bytes = total_bytes + (fcontent and #fcontent or 0)
                    if total_bytes > TS_MAX_CONCAT_BYTES then
                        fcontent = nil
                        all_read = false
                    end
                    if not fcontent then
                        all_read = false
                    end
                    local inherits, extends = ts_modelines(fcontent)
                    contents[index] = fcontent or ""
                    table.insert(active_files, {
                        path = path,
                        canonical_path = ts_canonical(path),
                        order = index,
                        role = extends and "extends" or (inherits and "inherits" or "base"),
                        inherits = inherits,
                        extends = extends,
                        size = fmeta.size,
                        mtime_sec = fmeta.mtime_sec,
                        digest = fcontent and TSProbe.content_digest(fcontent) or vim.NIL,
                        newer_than_process = (type(fmeta.mtime_sec) == "number" and type(proc_start) == "number")
                                and fmeta.mtime_sec > proc_start
                            or false,
                    })
                end

                local item = {
                    language = lang,
                    query_kind = kind,
                    source_kind = source_kind,
                    live_status = "unverified",
                    healthy = vim.NIL,
                    query_present = vim.NIL,
                    query_get_healthy = vim.NIL,
                    query_get_error = vim.NIL,
                    active_files = active_files,
                    active_file_count = #active_files,
                    shadowed_count = #shadowed_for_kind,
                    explicit_override = explicit_text ~= nil,
                    file = vim.NIL,
                    canonical_file = vim.NIL,
                    local_line = vim.NIL,
                    column = vim.NIL,
                    node_name = vim.NIL,
                    similar_symbols = vim.NIL,
                    node_is_symbol = vim.NIL,
                    error_message = vim.NIL,
                    attribution = vim.NIL,
                    from_cache = false,
                    basis = "",
                }

                if not loaded then
                    unverified_queries = unverified_queries + 1
                    item.basis =
                        "language is not loaded in target (vim._ts_has_language == false); query.get was skipped so no parser is loaded and live query health is unverified"
                else
                    local qget = vim.treesitter.query.get
                    local from_cache = false
                    if type(qget) == "table" and type(rawget(qget, "_hash")) == "function" then
                        local live_cache = rawget(qget, "_cache")
                        local ok_h, hkey = pcall(qget._hash, lang, kind)
                        if type(live_cache) == "table" and ok_h and type(hkey) == "string" then
                            from_cache = rawget(live_cache, hkey) ~= nil
                        end
                    end
                    item.from_cache = from_cache
                    local ok_q, qres = pcall(vim.treesitter.query.get, lang, kind)
                    item.query_get_healthy = ok_q
                    if not ok_q then
                        local _, _, _, raw_msg = ts_parse_query_error(qres)
                        item.query_get_error = raw_msg:sub(1, 2048)
                    else
                        item.query_get_error = vim.NIL
                    end

                    local function fill_error_details(err_value, attribution, basis_text)
                        item.healthy = false
                        item.query_present = true
                        item.live_status = "failed"
                        local err_line, err_col, node_name, msg = ts_parse_query_error(err_value)
                        item.error_message = msg:sub(1, 4096)
                        item.node_name = node_name or vim.NIL
                        item.column = err_col or vim.NIL
                        if node_name then
                            item.node_is_symbol = all_set[node_name] == true
                            local prefix = node_name:sub(1, math.min(4, #node_name))
                            local similar = {}
                            for _, sname in ipairs(named_list) do
                                if #similar >= 16 then
                                    break
                                end
                                if sname:sub(1, #prefix) == prefix or sname:find(node_name, 1, true) then
                                    table.insert(similar, sname)
                                end
                            end
                            item.similar_symbols = #similar > 0 and similar or vim.NIL
                        end
                        if attribution == "explicit_override" then
                            item.attribution = attribution
                            item.basis = basis_text
                        elseif err_line and err_col and all_read then
                            local line_starts, spans = TSProbe.concat_spans(active_paths, contents)
                            local mapped = TSProbe.map_query_error(line_starts, spans, err_line, err_col)
                            if mapped then
                                item.attribution = "mapped_file"
                                item.file = mapped.path
                                item.canonical_file = ts_canonical(mapped.path)
                                item.local_line = mapped.local_line
                                item.basis = basis_text
                            else
                                item.attribution = "unmapped_position"
                                item.basis =
                                    "error position did not fall inside an active query file span; original error and candidates preserved"
                            end
                        else
                            item.attribution = attribution or "no_position_in_error"
                            item.basis = basis_text
                        end
                    end

                    if explicit_text ~= nil or source_kind == "explicit_override" then
                        if ok_q then
                            item.healthy = true
                            item.query_present = qres ~= nil
                            item.live_status = qres ~= nil and "healthy" or "no_query"
                            item.basis =
                                "explicit vim.treesitter.query.set override active; health from protected query.get, file-level attribution disabled for override text"
                        else
                            active_failures = active_failures + 1
                            fill_error_details(
                                qres,
                                "explicit_override",
                                "query failed under explicit vim.treesitter.query.set override; original error and candidate files kept without inventing a file path"
                            )
                        end
                    elseif #active_paths == 0 then
                        item.healthy = true
                        item.query_present = false
                        item.live_status = "no_query"
                        item.basis = "no active query files on disk for this language and query kind"
                    elseif not all_read then
                        unverified_queries = unverified_queries + 1
                        item.live_status = "unverified"
                        item.healthy = vim.NIL
                        item.attribution = "unread_files"
                        item.basis =
                            "one or more active query files could not be read within byte budget; live chain compilation skipped so no partial file set is misreported"
                    else
                        local concat_text = table.concat(contents, "")
                        local ok_parse, parse_res = pcall(vim._ts_parse_query, lang, concat_text)
                        concat_text = nil
                        if ok_parse then
                            item.healthy = true
                            item.query_present = true
                            item.live_status = "healthy"
                            item.basis =
                                "fresh C parse (vim._ts_parse_query) of current active get_files chain on already-loaded language; memoized query.get cache untouched and separately reported via from_cache/query_get_healthy"
                        else
                            active_failures = active_failures + 1
                            fill_error_details(
                                parse_res,
                                nil,
                                "fresh C parse (vim._ts_parse_query) of current active get_files chain failed on loaded language; line/column mapped by concatenated byte spans (query cache preserved)"
                            )
                        end
                    end
                end

                table.insert(queries, item)
            end
        end
    end

    return {
        data = {
            languages = selected_langs,
            query_kinds = kinds,
            process_start_sec = proc_start or vim.NIL,
            progpath = vim.v.progpath,
            runtimepath = vim.api.nvim_list_runtime_paths(),
            unchecked_languages = unchecked_languages,
            parsers = parsers,
            queries = queries,
            shadowed_queries = shadowed_queries,
            active_failures = active_failures,
            unverified_queries = unverified_queries,
            memoized_query_cache_entries = qcache_count,
            explicit_queries_available = explicit_table ~= nil,
            complete = complete,
            elapsed_ms = elapsed_ms(),
            basis = "read-only live checks on loaded languages only (vim._ts_has_language), static get_files/runtimepath metadata otherwise; never loads parsers, never clears query cache",
        },
        warnings = warnings_list,
    }
end

if op == "context" then
    return context(params)
elseif op == "plugin_layers" then
    return plugin_layers(params)
elseif op == "treesitter" then
    return treesitter_query(params)
end
return fail("invalid_params", "unknown op: " .. tostring(op))
