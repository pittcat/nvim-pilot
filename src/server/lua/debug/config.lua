-- Origins of mappings, options, autocommands and user commands. Read-only:
-- the current window is never switched and nothing is executed.
local params = vim.json.decode(...)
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

local script_names = nil

local function script_name(sid)
    if not sid or sid == 0 then
        return nil
    end
    if not script_names then
        script_names = {}
        for line in vim.fn.execute("scriptnames"):gmatch("[^\n]+") do
            local id, path = line:match("^%s*(%d+): (.*)$")
            if id then
                script_names[tonumber(id)] = path
            end
        end
    end
    return script_names[sid]
end

local function function_info(fn)
    if type(fn) ~= "function" then
        return nil
    end
    local info = debug.getinfo(fn, "S")
    if not info then
        return { source = "unknown", line = nil, known = false }
    end
    local source = info.source or ""
    if source:sub(1, 1) == "@" then
        source = source:sub(2)
    end
    local line = info.linedefined
    if not line or line < 0 then
        line = nil
    end
    return {
        source = source ~= "" and source or "unknown",
        line = line,
        known = source ~= "" and line ~= nil,
        basis = "debug.getinfo",
    }
end

local function buffer_scope(buf)
    local name = vim.api.nvim_buf_get_name(buf)
    if name == "" then
        return "buffer:<unnamed>"
    end
    return "buffer:" .. vim.fn.fnamemodify(name, ":p")
end

-- Resolve the window and buffer a query is about. A window and a buffer that
-- do not belong together are a conflicting target.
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
    return win, buf, nil
end

local function normalize_lhs(lhs)
    local ok, value = pcall(vim.api.nvim_replace_termcodes, lhs, true, true, true)
    return ok and value or lhs
end

local MODES = { n = true, i = true, v = true, x = true, s = true, o = true, c = true, t = true }

local function mapping_record(map, scope, buf, mode)
    local sid = map.sid or map.script
    return {
        scope = scope,
        buffer = buf,
        mode = mode,
        lhs = map.lhs,
        rhs = map.rhs,
        noremap = map.noremap == true or map.noremap == 1,
        silent = map.silent == true or map.silent == 1,
        nowait = map.nowait == true or map.nowait == 1,
        expr = map.expr == true or map.expr == 1,
        desc = map.desc,
        registered_at = {
            script = script_name(sid),
            line = map.lnum,
            sid = sid,
        },
        definition = function_info(map.callback),
        source = "observed",
        basis = "nvim_get_keymap / nvim_buf_get_keymap",
    }
end

local function keymap(request)
    local mode = opt(request.mode)
    if type(mode) ~= "string" or not MODES[mode] then
        return fail("invalid_params", "mode must be one of n, i, v, x, s, o, c, t")
    end
    local win, buf, err = resolve_target(request)
    if err then
        return fail("conflicting_target", err)
    end
    local lhs = opt(request.lhs)
    local wanted = lhs and normalize_lhs(lhs) or nil

    local definitions = {}
    for _, map in ipairs(vim.api.nvim_get_keymap(mode)) do
        if not wanted or normalize_lhs(map.lhs) == wanted then
            table.insert(definitions, mapping_record(map, "global", nil, mode))
        end
    end
    for _, map in ipairs(vim.api.nvim_buf_get_keymap(buf, mode)) do
        if not wanted or normalize_lhs(map.lhs) == wanted then
            table.insert(definitions, mapping_record(map, buffer_scope(buf), buf, mode))
        end
    end

    local data = {
        mode = mode,
        lhs = lhs,
        context = {
            window = win,
            buffer = buf,
            buffer_name = vim.api.nvim_buf_get_name(buf),
            scope = buffer_scope(buf),
        },
        definitions = definitions,
        candidates = {},
        source = "observed",
        basis = "nvim_get_keymap and nvim_buf_get_keymap for the target buffer",
    }

    if wanted then
        -- The effective mapping is what maparg() reports in the target window.
        local effective = nil
        if win then
            local ok, result = pcall(vim.api.nvim_win_call, win, function()
                return vim.fn.maparg(lhs, mode, false, true)
            end)
            if ok and type(result) == "table" and next(result) ~= nil then
                local sid = result.sid
                effective = {
                    scope = (result.buffer == 1) and buffer_scope(buf) or "global",
                    lhs = result.lhs,
                    rhs = result.rhs,
                    noremap = result.noremap == 1,
                    silent = result.silent == 1,
                    nowait = result.nowait == 1,
                    expr = result.expr == 1,
                    desc = result.desc,
                    registered_at = { script = script_name(sid), line = result.lnum, sid = sid },
                    definition = function_info(result.callback),
                    source = "observed",
                    basis = "vim.fn.maparg evaluated with nvim_win_call on the target window",
                }
            end
        else
            for _, def in ipairs(definitions) do
                if def.scope ~= "global" then
                    effective = {
                        scope = def.scope,
                        lhs = def.lhs,
                        rhs = def.rhs,
                        desc = def.desc,
                        source = "inferred",
                        basis = "the buffer is not shown in any window; buffer-local definitions shadow global ones",
                    }
                    break
                end
            end
            if not effective and #definitions > 0 then
                local def = definitions[1]
                effective = {
                    scope = def.scope,
                    lhs = def.lhs,
                    rhs = def.rhs,
                    desc = def.desc,
                    source = "inferred",
                    basis = "the buffer is not shown in any window; only the global definition is known",
                }
            end
        end
        data.effective = effective or vim.NIL
        if effective == nil then
            table.insert(warnings, "no mapping is defined for this mode and key in the target context")
        end

        -- Visible candidates: the same key in other buffers.
        local seen = 0
        local matched = 0
        for _, other in ipairs(vim.api.nvim_list_bufs()) do
            if other ~= buf and vim.api.nvim_buf_is_valid(other) then
                for _, map in ipairs(vim.api.nvim_buf_get_keymap(other, mode)) do
                    if normalize_lhs(map.lhs) == wanted then
                        matched = matched + 1
                        if seen < 20 then
                            seen = seen + 1
                            table.insert(data.candidates, mapping_record(map, buffer_scope(other), other, mode))
                        end
                    end
                end
            end
        end
        if matched > seen then
            table.insert(
                warnings,
                ("candidate list was limited to %d of %d mappings; narrow the query or inspect the buffers directly"):format(
                    seen,
                    matched
                )
            )
        end
    end

    return { data = data, warnings = warnings }
end

local function option(request)
    local name = opt(request.name)
    if type(name) ~= "string" or name == "" then
        return fail("invalid_params", "name is required")
    end
    local win, buf, err = resolve_target(request)
    if err then
        return fail("conflicting_target", err)
    end
    -- The API takes a window or a buffer, never both, and refuses the wrong
    -- one for the option scope. Pick by scope and fall back to the other.
    local base_ok, base = pcall(vim.api.nvim_get_option_info2, name, {})
    if not base_ok then
        return fail("unknown_option", tostring(base))
    end
    local option_scope = base.scope or ""
    local attempts = {}
    if option_scope:find("win") and win then
        attempts = { { win = win }, { buf = buf } }
    elseif option_scope:find("buf") then
        attempts = { { buf = buf }, win and { win = win } or nil }
    else
        attempts = { win and { win = win } or { buf = buf }, {} }
    end
    local info = nil
    local last_error = nil
    local value = nil
    local value_known = false
    for _, attempt in ipairs(attempts) do
        if not info then
            local ok, result = pcall(vim.api.nvim_get_option_info2, name, attempt)
            if ok then
                info = result
            else
                last_error = result
            end
        end
        if not value_known then
            local ok, result = pcall(vim.api.nvim_get_option_value, name, attempt)
            if ok then
                value = result
                value_known = true
            end
        end
    end
    if not info then
        return fail("unknown_option", tostring(last_error))
    end
    local global_ok, global_value = pcall(vim.api.nvim_get_option_value, name, {})
    local local_value = nil
    if option_scope:find("global") and option_scope ~= "global" then
        local scope_opts = (option_scope:find("win") and win) and { win = win } or { buf = buf }
        local ok, result = pcall(vim.api.nvim_get_option_value, name, scope_opts)
        if ok then
            local_value = result
        end
    end
    -- A global-local option that was never set for the target keeps the
    -- origin of its global value.
    local origin = info
    if not info.was_set and base.was_set then
        origin = base
    end
    local sid = origin.last_set_sid
    local data = {
        name = name,
        value = value,
        value_known = value_known,
        type = info.type,
        scope = info.scope,
        global_value = global_ok and global_value or nil,
        local_value = local_value,
        was_set = info.was_set,
        last_set = {
            script = script_name(sid),
            line = origin.last_set_linenr,
            sid = sid,
            known = script_name(sid) ~= nil,
            scope = (origin == base) and "global" or "target",
        },
        context = { window = win, buffer = buf, scope = buffer_scope(buf) },
        source = "observed",
        basis = "nvim_get_option_value and nvim_get_option_info2 with the target window or buffer",
    }
    return { data = data, warnings = warnings }
end

local function autocmd_record(au)
    local scope = "global"
    local buffer = nil
    if au.buflocal and au.buffer then
        buffer = au.buffer
        scope = buffer_scope(au.buffer)
    end
    return {
        group = au.group_name or "",
        event = au.event,
        pattern = au.pattern or "",
        scope = scope,
        buffer = buffer,
        once = au.once == true,
        desc = au.desc,
        command = au.command,
        definition = function_info(au.callback),
        source = "observed",
        basis = "nvim_get_autocmds",
    }
end

local function autocmd(request)
    local query = {}
    local event = opt(request.event)
    local group = opt(request.group)
    local buf = opt_id(request.buffer)
    if event then
        query.event = event
    end
    if group then
        query.group = group
    end
    if buf then
        if not vim.api.nvim_buf_is_valid(buf) then
            return fail("invalid_params", "buffer is not valid: " .. tostring(buf))
        end
        query.buffer = buf
    end
    local ok, list = pcall(vim.api.nvim_get_autocmds, query)
    if not ok then
        return fail("invalid_params", tostring(list))
    end
    local definitions = {}
    for _, au in ipairs(list) do
        table.insert(definitions, autocmd_record(au))
    end
    return {
        data = {
            event = event,
            group = group,
            definitions = definitions,
            source = "observed",
            basis = "nvim_get_autocmds; callbacks are described, never run",
        },
        warnings = warnings,
    }
end

-- Values that cannot cross RPC (functions, tables) are described as text.
local function plain(value)
    local kind = type(value)
    if kind == "string" or kind == "number" or kind == "boolean" then
        return value
    end
    if kind == "function" then
        local info = debug.getinfo(value, "S")
        return ("function %s:%s"):format(info and info.short_src or "?", info and tostring(info.linedefined) or "?")
    end
    return tostring(value)
end

local function command_record(name, cmd, scope, buf)
    return {
        name = name,
        scope = scope,
        buffer = buf,
        definition = cmd.definition,
        bang = cmd.bang == true or cmd.bang == 1,
        bar = cmd.bar == true or cmd.bar == 1,
        nargs = plain(cmd.nargs),
        complete = plain(cmd.complete),
        range = plain(cmd.range),
        registered_at = { script = script_name(cmd.script_id), sid = cmd.script_id },
        source = "observed",
        basis = "nvim_get_commands / nvim_buf_get_commands; the command is not executed",
    }
end

local function command(request)
    local name = opt(request.name)
    if type(name) ~= "string" or name == "" then
        return fail("invalid_params", "name is required")
    end
    local buf = opt_id(request.buffer) or vim.api.nvim_get_current_buf()
    if not vim.api.nvim_buf_is_valid(buf) then
        return fail("invalid_params", "buffer is not valid: " .. tostring(buf))
    end
    local definitions = {}
    local global = vim.api.nvim_get_commands({ builtin = false })
    if global[name] then
        table.insert(definitions, command_record(name, global[name], "global", nil))
    end
    local ok, local_commands = pcall(vim.api.nvim_buf_get_commands, buf, { builtin = false })
    if ok and local_commands[name] then
        local record = command_record(name, local_commands[name], buffer_scope(buf), buf)
        record.effective = true
        table.insert(definitions, record)
    end
    if #definitions == 0 then
        table.insert(warnings, "no user command with this name is defined for the target buffer")
    end
    return {
        data = {
            name = name,
            context = { buffer = buf, scope = buffer_scope(buf) },
            definitions = definitions,
            source = "observed",
            basis = "nvim_get_commands and nvim_buf_get_commands",
        },
        warnings = warnings,
    }
end

-- Snapshot collectors. Every record carries a stable scope and no internal IDs.

local function collect_options(request)
    local buf = opt_id(request.buffer) or vim.api.nvim_get_current_buf()
    local win = nil
    for _, candidate in ipairs(vim.api.nvim_list_wins()) do
        if vim.api.nvim_win_get_buf(candidate) == buf then
            win = candidate
            break
        end
    end
    local records = {}
    for name, info in pairs(vim.api.nvim_get_all_options_info()) do
        local scope = info.scope or ""
        local value_ok, value = pcall(vim.api.nvim_get_option_value, name, {})
        local record = {
            name = name,
            scope = "global",
            type = info.type,
            value = value_ok and value or nil,
            last_set = { script = script_name(info.last_set_sid), line = info.last_set_linenr },
            source = "observed",
            basis = "nvim_get_all_options_info",
        }
        if scope:find("buf") and vim.api.nvim_buf_is_valid(buf) then
            local ok, value = pcall(vim.api.nvim_get_option_value, name, { buf = buf })
            if ok then
                record.buffer_value = value
                record.buffer_scope = buffer_scope(buf)
            end
        end
        if scope:find("win") and win then
            local ok, value = pcall(vim.api.nvim_get_option_value, name, { win = win })
            if ok then
                record.window_value = value
            end
        end
        table.insert(records, record)
    end
    table.sort(records, function(a, b)
        return a.name < b.name
    end)
    return { data = records, warnings = warnings }
end

local function collect_keymaps(request)
    local buf = opt_id(request.buffer) or vim.api.nvim_get_current_buf()
    local records = {}
    for _, mode in ipairs({ "n", "i", "v", "x", "s", "o", "c", "t" }) do
        for _, map in ipairs(vim.api.nvim_get_keymap(mode)) do
            table.insert(records, mapping_record(map, "global", nil, mode))
        end
        if vim.api.nvim_buf_is_valid(buf) then
            for _, map in ipairs(vim.api.nvim_buf_get_keymap(buf, mode)) do
                table.insert(records, mapping_record(map, buffer_scope(buf), buf, mode))
            end
        end
    end
    return { data = records, warnings = warnings }
end

local function collect_commands(request)
    local buf = opt_id(request.buffer) or vim.api.nvim_get_current_buf()
    local records = {}
    local global = vim.api.nvim_get_commands({ builtin = false })
    local names = {}
    for name in pairs(global) do
        table.insert(names, name)
    end
    table.sort(names)
    for _, name in ipairs(names) do
        table.insert(records, command_record(name, global[name], "global", nil))
    end
    if vim.api.nvim_buf_is_valid(buf) then
        local ok, local_commands = pcall(vim.api.nvim_buf_get_commands, buf, { builtin = false })
        if ok then
            local local_names = {}
            for name in pairs(local_commands) do
                table.insert(local_names, name)
            end
            table.sort(local_names)
            for _, name in ipairs(local_names) do
                table.insert(records, command_record(name, local_commands[name], buffer_scope(buf), buf))
            end
        end
    end
    return { data = records, warnings = warnings }
end

local function collect_autocmds()
    local ok, list = pcall(vim.api.nvim_get_autocmds, {})
    if not ok then
        return fail("collect_failed", tostring(list))
    end
    local records = {}
    for _, au in ipairs(list) do
        table.insert(records, autocmd_record(au))
    end
    return { data = records, warnings = warnings }
end

local function_probe = (function()
    local function valid_vim_fn_name(name)
        if type(name) ~= "string" or #name == 0 or #name > 128 then
            return false
        end
        return name:match("^[A-Za-z_][A-Za-z0-9_#]*$") ~= nil
            or name:match("^[sS]:[A-Za-z0-9_#]+$") ~= nil
            or name:match("^<[sS][iI][dD]>[A-Za-z0-9_#]+$") ~= nil
    end

    local function valid_lua_fn_path(name)
        if type(name) ~= "string" or #name == 0 or #name > 160 then
            return false
        end
        local count = 0
        for seg in (name .. "."):gmatch("([^%.]*)%.") do
            if not seg:match("^[A-Za-z_][A-Za-z0-9_]*$") then
                return false
            end
            count = count + 1
            if count > 8 then
                return false
            end
        end
        return count >= 1
    end

    local function lua_function(request, name)
        if not valid_lua_fn_path(name) then
            return fail(
                "invalid_params",
                "lua function name must be a dotted identifier path (no pipes, spaces or newlines)"
            )
        end
        local segments = {}
        for seg in name:gmatch("[^%.]+") do
            table.insert(segments, seg)
            if #segments > 8 then
                return fail("invalid_params", "lua function path exceeds 8 segments")
            end
        end
        local cur = rawget(_G, segments[1])
        local resolved_from = "_G"
        if cur == nil then
            cur = rawget(package.loaded, segments[1])
            resolved_from = "package.loaded"
        end
        local path_trace = { "root:" .. resolved_from }
        local idx = 2
        while cur ~= nil and idx <= #segments do
            if type(cur) ~= "table" then
                return {
                    data = {
                        found = false,
                        resolved = false,
                        language = "lua",
                        name = name,
                        kind = "not_table_path",
                        reason = "path segment "
                            .. tostring(segments[idx - 1])
                            .. " is not a table; raw traversal stopped",
                        source = "observed",
                        basis = "rawget on _G/package.loaded and existing tables only; require and __index were never invoked",
                    },
                    warnings = warnings,
                }
            end
            cur = rawget(cur, segments[idx])
            table.insert(path_trace, segments[idx])
            idx = idx + 1
        end
        if cur == nil then
            local missing_reason = resolved_from == "_G"
                    and "global or loaded module root is not present; require was never called"
                or "module is not loaded or field is absent; require was never called"
            return {
                data = {
                    found = false,
                    resolved = false,
                    language = "lua",
                    name = name,
                    kind = resolved_from == "package.loaded" and "module_not_loaded_or_field_missing" or "missing",
                    resolved_from = resolved_from,
                    reason = missing_reason,
                    source = "observed",
                    basis = "rawget on _G/package.loaded and existing tables only; require and __index were never invoked",
                },
                warnings = warnings,
            }
        end
        if type(cur) ~= "function" then
            return {
                data = {
                    found = false,
                    resolved = false,
                    language = "lua",
                    name = name,
                    kind = "not_a_function",
                    reason = "resolved value is of type " .. type(cur) .. ", not a function",
                    source = "observed",
                    basis = "rawget chain; target was not called",
                },
                warnings = warnings,
            }
        end

        local ok_info, info = pcall(debug.getinfo, cur, "Slu")
        if not ok_info or type(info) ~= "table" then
            return {
                data = {
                    found = false,
                    resolved = true,
                    language = "lua",
                    name = name,
                    kind = "unknown",
                    reason = "debug.getinfo Slu failed on resolved function",
                    source = "unknown",
                    basis = "function was not called",
                },
                warnings = warnings,
            }
        end

        local src = type(info.source) == "string" and info.source or ""
        local file = nil
        if src:sub(1, 1) == "@" then
            file = src:sub(2)
        end
        local base = {
            language = "lua",
            name = name,
            resolved_from = resolved_from,
            path_trace = path_trace,
            what = info.what,
            source = src,
            short_src = info.short_src,
            linedefined = info.linedefined,
            lastlinedefined = info.lastlinedefined,
            nparams = info.nparams,
            isvararg = info.isvararg,
            upvalue_count = info.nups,
            file = file,
            coordinate_system = "lua_line_1_based",
        }

        if info.what == "C" then
            base.found = false
            base.resolved = true
            base.kind = "c_function"
            base.reason = "C function has no Lua source body (built-in or C module function)"
            base.body_lines = vim.NIL
        elseif info.what ~= "Lua" or file == nil then
            base.found = false
            base.resolved = true
            base.kind = "dynamic_chunk"
            base.reason = "function chunk has no backing source file (dynamic loadstring/load chunk or main chunk)"
            base.body_lines = vim.NIL
        else
            base.found = true
            base.resolved = true
            base.kind = "lua_file"
            base.reason = vim.NIL
            base.body_lines = vim.NIL
            base.body_available = false
            local lo = tonumber(info.linedefined) or 0
            local hi = tonumber(info.lastlinedefined) or 0
            if lo >= 1 and hi >= lo and hi - lo + 1 <= 500 then
                local ok_open, fh = pcall(io.open, file, "r")
                if ok_open and fh then
                    local lines = {}
                    local nr = 0
                    for line in fh:lines() do
                        nr = nr + 1
                        if nr >= lo and nr <= hi then
                            table.insert(lines, line)
                        elseif nr > hi then
                            break
                        end
                    end
                    pcall(function()
                        fh:close()
                    end)
                    base.body_lines = lines
                    base.body_available = #lines > 0
                    base.basis_file = "source lines read from " .. file .. " (" .. lo .. "-" .. hi .. ")"
                else
                    base.basis_file = "definition file could not be read; line range still reported from getinfo"
                end
            end
        end
        base.source = base.source or ""
        return {
            data = {
                found = base.found,
                resolved = base.resolved,
                language = base.language,
                name = base.name,
                kind = base.kind,
                reason = base.reason,
                resolved_from = base.resolved_from,
                path_trace = base.path_trace,
                what = base.what,
                source_file = base.file and base.file or vim.NIL,
                short_src = base.short_src,
                line_range = { linedefined = base.linedefined, lastlinedefined = base.lastlinedefined },
                nparams = base.nparams,
                isvararg = base.isvararg,
                upvalue_count = base.upvalue_count,
                body_lines = base.body_lines,
                body_available = base.body_available and base.body_available or false,
                basis = "rawget chain over _G/package.loaded without require or __index; debug.getinfo Slu only; upvalue contents and closure values never read",
            },
            warnings = warnings,
        }
    end

    local function vimscript_function(request, name)
        if not valid_vim_fn_name(name) then
            return fail("invalid_params", "vimscript function name has invalid syntax or contains forbidden characters")
        end
        local ok, out = pcall(vim.api.nvim_exec2, "verbose function " .. name, { output = true })
        if not ok then
            local exists_ok, exists = pcall(vim.fn.exists, "*" .. name)
            local is_builtin = exists_ok and exists == 1
            local err_text = tostring(out):sub(1, 300)
            return {
                data = {
                    found = false,
                    resolved = false,
                    language = "vimscript",
                    name = name,
                    kind = is_builtin and "builtin_c_function" or "missing",
                    reason = is_builtin
                            and "built-in Vimscript function is implemented in C and has no Vimscript definition body"
                        or "Vimscript function is not defined",
                    error_detail = err_text,
                    source = "observed",
                    basis = "fixed verbose function template with strict name whitelist and vim.fn.exists; function never executed",
                },
                warnings = warnings,
            }
        end
        local text = (out and out.output) or ""
        local body_lines = {}
        local last_set_raw = nil
        local script_path = nil
        local script_line = nil
        for _, line in ipairs(vim.split(text, "\n", { plain = true })) do
            local ls_from = line:match("^%s*Last set from (.+)$")
            if ls_from then
                last_set_raw = ls_from
                local p, ln = ls_from:match("^(.-) line (%d+)$")
                if p then
                    script_path = p
                    script_line = tonumber(ln)
                end
            end
            local trimmed = line:gsub("^%s+", "")
            local content = trimmed:match("^%d+%s+(.*)$")
            if content ~= nil then
                table.insert(body_lines, content)
            end
        end
        local found = #body_lines > 0 or text:find("function", 1, true) ~= nil
        return {
            data = {
                found = found,
                resolved = found,
                language = "vimscript",
                name = name,
                kind = found and "vimscript" or "missing",
                definition = found and table.concat(body_lines, "\n") or vim.NIL,
                body_lines = body_lines,
                line_count = #body_lines,
                script_source = script_path or vim.NIL,
                script_line = script_line or vim.NIL,
                last_set_from = last_set_raw or vim.NIL,
                source = "observed",
                basis = "fixed verbose function template via nvim_exec2 on whitelisted name; body indentation normalized after stripping :function line numbers; function never executed",
            },
            warnings = warnings,
        }
    end

    return function(request)
        local name = type(request.name) == "string" and request.name or ""
        local language = type(request.language) == "string" and request.language or "lua"
        if language == "lua" then
            return lua_function(request, name)
        elseif language == "vimscript" then
            return vimscript_function(request, name)
        end
        return fail("invalid_params", "language must be lua or vimscript")
    end
end)()

local op = opt(params.op) or "keymap"
if op == "keymap" then
    return keymap(params)
elseif op == "option" then
    return option(params)
elseif op == "autocmd" then
    return autocmd(params)
elseif op == "command" then
    return command(params)
elseif op == "collect_options" then
    return collect_options(params)
elseif op == "collect_keymaps" then
    return collect_keymaps(params)
elseif op == "collect_commands" then
    return collect_commands(params)
elseif op == "collect_autocmds" then
    return collect_autocmds(params)
elseif op == "function" then
    return function_probe(params)
end
return fail("invalid_params", "unknown op: " .. tostring(op))
