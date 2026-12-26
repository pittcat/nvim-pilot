-- Shared wrapper for user-facing exec_lua (direct and monitored). Receives
-- (user_code, format_name) via `...`, runs user code at most once, and returns
-- a single sanitized JSON string so arbitrary RPC values never cross msgpack.
-- Internal callers keep using raw execute_lua / execute_lua_with_args.
local code, format_name = ...
if type(code) ~= "string" then
    code = ""
end
if format_name ~= "json" and format_name ~= "debug" and format_name ~= "auto" then
    format_name = "auto"
end

local MAX_DEPTH = 32
local MAX_NODES = 20000
local MAX_TABLE_ITEMS = 5000
local MAX_PREVIEW_DEPTH = 6
local MAX_PREVIEW_ITEMS = 50
local MAX_PREVIEW_NODES = 2000
local MAX_DEBUG_LINE_BYTES = 240
local MAX_DEBUG_BYTES = 65536
local MAX_ERROR_BYTES = 16384

local function seq_valid(bytes, i)
    local b = bytes[i]
    if b < 0x80 then
        return 1, true
    end
    if b >= 0xC2 and b <= 0xDF then
        local b2 = bytes[i + 1]
        if b2 and b2 >= 0x80 and b2 <= 0xBF then
            return 2, true
        end
        return 1, false
    end
    if b >= 0xE0 and b <= 0xEF then
        local b2, b3 = bytes[i + 1], bytes[i + 2]
        if b2 and b3 and b2 >= 0x80 and b2 <= 0xBF and b3 >= 0x80 and b3 <= 0xBF then
            if (b == 0xE0 and b2 < 0xA0) or (b == 0xED and b2 >= 0xA0) then
                return 1, false
            end
            return 3, true
        end
        return 1, false
    end
    if b >= 0xF0 and b <= 0xF4 then
        local b2, b3, b4 = bytes[i + 1], bytes[i + 2], bytes[i + 3]
        if
            b2
            and b3
            and b4
            and b2 >= 0x80
            and b2 <= 0xBF
            and b3 >= 0x80
            and b3 <= 0xBF
            and b4 >= 0x80
            and b4 <= 0xBF
        then
            if (b == 0xF0 and b2 < 0x90) or (b == 0xF4 and b2 >= 0x90) then
                return 1, false
            end
            return 4, true
        end
        return 1, false
    end
    return 1, false
end

local function byte_array(s)
    local bytes = {}
    for i = 1, #s do
        bytes[i] = string.byte(s, i)
    end
    return bytes
end

-- Check UTF-8 validity, or produce a printable ASCII-safe escaped string.
local function scan_utf8(s, escape_invalid)
    if type(s) ~= "string" then
        return "", false
    end
    if not s:find("[%z\1-\31\127-\255]") then
        return s, true
    end
    local bytes = byte_array(s)
    local parts = {}
    local i = 1
    local valid = true
    while i <= #bytes do
        local len, ok = seq_valid(bytes, i)
        if ok then
            parts[#parts + 1] = string.sub(s, i, i + len - 1)
        else
            valid = false
            if escape_invalid then
                parts[#parts + 1] = string.format("\\x%02X", bytes[i])
            end
        end
        i = i + len
    end
    if not escape_invalid then
        return s, valid
    end
    return table.concat(parts), valid
end

local function utf8_prefix(s, max_bytes)
    if #s <= max_bytes then
        return s, false
    end
    local cut = max_bytes
    while cut > 0 do
        local b = string.byte(s, cut + 1)
        if b and b >= 0x80 and b < 0xC0 then
            cut = cut - 1
        else
            break
        end
    end
    return string.sub(s, 1, cut), true
end

local function sanitize(s, max_bytes)
    local text = s
    if type(text) ~= "string" then
        local ok_ts, ts = pcall(tostring, text)
        text = (ok_ts and type(ts) == "string") and ts or "<unprintable>"
    end
    local escaped = scan_utf8(text, true)
    if max_bytes and #escaped > max_bytes then
        escaped = utf8_prefix(escaped, max_bytes)
    end
    return escaped
end

local function run_probe_impl()
    local load_chunk
    if type(loadstring) == "function" then
        load_chunk = function(src)
            return loadstring(src, "@exec_lua")
        end
    elseif type(load) == "function" then
        load_chunk = function(src)
            return load(src, "@exec_lua", "t", _G)
        end
    else
        return vim.json.encode({
            ok = false,
            error_type = "runtime_error",
            stage = "compile",
            message = "Lua load/loadstring is unavailable in this runtime",
            line = vim.NIL,
            executed = false,
            side_effects = "none",
            auto_retry = false,
        })
    end

    local fn, compile_err = load_chunk(code)
    if type(setfenv) == "function" and fn then
        pcall(setfenv, fn, _G)
    end
    if not fn then
        local msg = sanitize(compile_err or "Lua syntax error", MAX_ERROR_BYTES)
        local line = tonumber(msg:match(":(%d+):"))
        return vim.json.encode({
            ok = false,
            error_type = "syntax_precheck",
            stage = "compile",
            message = msg,
            line = line or vim.NIL,
            executed = false,
            side_effects = "none",
            auto_retry = false,
            recovery_note = "Fix the Lua syntax and call again explicitly; the script never ran and produced no side effects.",
        })
    end

    local function on_error(err)
        local tb = ""
        if debug and type(debug.traceback) == "function" then
            local tb_ok, captured = pcall(function()
                return debug.traceback("", 2)
            end)
            if tb_ok and type(captured) == "string" then
                tb = captured
            end
        end
        return { err = err, traceback = tb }
    end

    -- Single execution point: never called again after a failure below.
    local ok, value_or_failure = xpcall(fn, on_error)
    if not ok then
        local failure = type(value_or_failure) == "table" and value_or_failure or {}
        local raw_err = failure.err
        local msg
        if type(raw_err) == "string" then
            msg = sanitize(raw_err, MAX_ERROR_BYTES)
        else
            local ts_ok, ts = pcall(tostring, raw_err)
            if ts_ok and type(ts) == "string" then
                msg = sanitize("error(" .. type(raw_err) .. "): " .. ts, MAX_ERROR_BYTES)
            else
                msg = "error(" .. type(raw_err) .. ") with unprintable value"
            end
        end
        local line = tonumber(msg:match(":(%d+):"))
        local tb = sanitize(type(failure.traceback) == "string" and failure.traceback or "", MAX_ERROR_BYTES * 2)
        if not line then
            line = tonumber(tb:match("exec_lua:(%d+):"))
        end
        return vim.json.encode({
            ok = false,
            error_type = "runtime_error",
            stage = "runtime",
            message = msg,
            line = line or vim.NIL,
            traceback = tb,
            executed = true,
            side_effects = "partial_possible",
            auto_retry = false,
            recovery_note = "The script started and failed partway through; earlier side effects remain in Neovim. Inspect current state before acting and never replay automatically.",
        })
    end

    local result_value = value_or_failure

    local function tostring_safe_key(k)
        if type(k) == "string" then
            return "s:" .. scan_utf8(k, true)
        elseif type(k) == "number" then
            return "n:" .. string.format("%020.0f", k)
        end
        return "t:" .. type(k)
    end

    local function preview_value(v, depth, state, on_path)
        if v == nil or v == vim.NIL then
            return vim.NIL
        end
        local kind = type(v)
        if kind == "string" then
            local clean = scan_utf8(v, true)
            local short, cut = utf8_prefix(clean, 256)
            if cut or clean ~= v then
                state.truncated = true
            end
            return short
        elseif kind == "number" or kind == "boolean" then
            if kind == "number" and (v ~= v or v == math.huge or v == -math.huge) then
                return tostring(v)
            end
            return v
        elseif kind == "table" then
            if on_path[v] then
                state.truncated = true
                return "<cycle>"
            end
            if depth >= MAX_PREVIEW_DEPTH then
                state.truncated = true
                return "<max depth>"
            end
            state.nodes = state.nodes + 1
            if state.nodes > MAX_PREVIEW_NODES then
                state.truncated = true
                return "<node budget>"
            end
            on_path[v] = true
            local entries = {}
            local count = 0
            local k = nil
            while count < MAX_PREVIEW_ITEMS * 4 do
                local ok_next, nk, nv = pcall(next, v, k)
                if not ok_next or nk == nil then
                    break
                end
                k = nk
                entries[#entries + 1] = { nk, nv }
                count = count + 1
            end
            table.sort(entries, function(a, b)
                local ka, kb = tostring_safe_key(a[1]), tostring_safe_key(b[1])
                return ka < kb
            end)
            local out = {}
            for index, pair in ipairs(entries) do
                if index > MAX_PREVIEW_ITEMS then
                    state.truncated = true
                    break
                end
                local key = pair[1]
                local out_key = key
                if type(key) == "string" then
                    out_key = scan_utf8(key, true)
                elseif type(key) ~= "number" then
                    out_key = "<" .. type(key) .. " key " .. index .. ">"
                end
                out[out_key] = preview_value(pair[2], depth + 1, state, on_path)
            end
            on_path[v] = nil
            return out
        end
        return "<" .. kind .. ">"
    end

    local function debug_text(v)
        local state = { truncated = false, nodes = 0 }
        local preview = preview_value(v, 0, state, {})
        local ok_insp, text = pcall(vim.inspect, preview, { newline = "\n", indent = "  " })
        if not ok_insp or type(text) ~= "string" then
            ok_insp, text = pcall(vim.inspect, preview)
        end
        if not ok_insp or type(text) ~= "string" then
            text = "<uninspectable " .. type(v) .. ">"
        end
        text = scan_utf8(text, true)
        local lines = {}
        for line in (text .. "\n"):gmatch("(.-)\n") do
            local short, cut = utf8_prefix(line, MAX_DEBUG_LINE_BYTES)
            if cut then
                state.truncated = true
                short = short .. "..."
            end
            lines[#lines + 1] = short
        end
        local out = table.concat(lines, "\n")
        if #out > MAX_DEBUG_BYTES then
            out = utf8_prefix(out, MAX_DEBUG_BYTES - 64)
            state.truncated = true
            out = out .. "\n... [truncated]"
        end
        return out, state.truncated
    end

    if format_name == "debug" then
        local text, truncated = debug_text(result_value)
        return vim.json.encode({
            ok = true,
            result = text,
            truncated = truncated,
            executed = true,
        })
    end

    local state = { nodes = 0 }
    local function json_fail(reason, path, vtype)
        return { reason = reason, path = path, vtype = vtype }
    end

    local function child_key_path(path, key)
        if type(key) == "string" then
            if key:match("^[%a_][%w_]*$") then
                return path .. "." .. key
            end
            return path .. "[" .. sanitize(key, 128) .. "]"
        end
        if type(key) == "number" or type(key) == "boolean" then
            return path .. "[" .. sanitize(key, 64) .. "]"
        end
        return path .. "[<" .. type(key) .. " key>]"
    end

    local convert_value
    convert_value = function(v, depth, path, on_path)
        if v == nil or v == vim.NIL then
            return vim.NIL, nil
        end
        local kind = type(v)
        if kind == "boolean" then
            return v, nil
        elseif kind == "number" then
            if v ~= v or v == math.huge or v == -math.huge then
                return nil, json_fail("non_finite_float", path, "number")
            end
            return v, nil
        elseif kind == "cdata" then
            local ok_num, num = pcall(tonumber, v)
            if ok_num and type(num) == "number" and num == num and math.abs(num) <= 9007199254740992 then
                return num, nil
            end
            return nil, json_fail("integer_out_of_range", path, "cdata")
        elseif kind == "string" then
            local _, valid = scan_utf8(v, false)
            if not valid then
                return nil, json_fail("invalid_utf8", path, "string")
            end
            return v, nil
        elseif kind ~= "table" then
            return nil, json_fail(kind .. "_value", path, kind)
        end

        if on_path[v] then
            return nil, json_fail("circular_reference", path, "table")
        end
        if depth >= MAX_DEPTH then
            return nil, json_fail("depth_limit_exceeded", path, "table")
        end
        state.nodes = state.nodes + 1
        if state.nodes > MAX_NODES then
            return nil, json_fail("node_limit_exceeded", path, "table")
        end

        on_path[v] = true
        local keys = {}
        local count = 0
        local max_index = 0
        local all_sequence = true
        local k = nil
        while true do
            local ok_next, nk = pcall(next, v, k)
            if not ok_next then
                on_path[v] = nil
                return nil, json_fail("table_iteration_error", path, "table")
            end
            if nk == nil then
                break
            end
            k = nk
            count = count + 1
            if count > MAX_TABLE_ITEMS then
                on_path[v] = nil
                return nil, json_fail("node_limit_exceeded", path, "table")
            end
            keys[count] = nk
            if type(nk) == "number" and nk >= 1 and nk % 1 == 0 then
                if nk > max_index then
                    max_index = nk
                end
            else
                all_sequence = false
            end
        end

        if count == 0 then
            on_path[v] = nil
            local ok_list, is_list = pcall(vim.islist, v)
            if ok_list and is_list == false then
                return vim.empty_dict(), nil
            end
            return {}, nil
        end

        local out = {}
        if all_sequence and max_index == count then
            for i = 1, count do
                local item, fail = convert_value(rawget(v, i), depth + 1, path .. "[" .. i .. "]", on_path)
                if fail then
                    on_path[v] = nil
                    return nil, fail
                end
                out[i] = item
            end
            on_path[v] = nil
            return out, nil
        end

        table.sort(keys, function(a, b)
            local ta, tb = type(a), type(b)
            if ta ~= tb then
                return ta < tb
            end
            if ta == "number" then
                return a < b
            end
            return scan_utf8(a, true) < scan_utf8(b, true)
        end)
        for _, key in ipairs(keys) do
            local item, fail = nil, nil
            if type(key) ~= "string" then
                fail = json_fail("non_string_key", child_key_path(path, key), type(key))
            else
                local _, key_valid = scan_utf8(key, false)
                local child_path = child_key_path(path, key)
                if not key_valid then
                    fail = json_fail("invalid_utf8", child_path, "string")
                else
                    item, fail = convert_value(rawget(v, key), depth + 1, child_path, on_path)
                end
            end
            if fail then
                on_path[v] = nil
                return nil, fail
            end
            out[key] = item
        end
        on_path[v] = nil
        return out, nil
    end

    local converted, fail = convert_value(result_value, 1, "result", {})
    if fail then
        if format_name == "json" then
            local msg = string.format(
                "The chunk ran and returned, but its result could not be encoded as JSON at %s (%s, type %s); the script already executed and was not retried.",
                fail.path,
                fail.reason,
                fail.vtype
            )
            return vim.json.encode({
                ok = false,
                error_type = "result_encoding",
                stage = "encode",
                message = msg,
                line = vim.NIL,
                fallback_reason = fail.reason,
                path = fail.path,
                ["type"] = fail.vtype,
                executed = true,
                side_effects = "partial_possible",
                auto_retry = false,
                recovery_note = "The chunk already ran and returned; only result encoding failed. Query state with an explicit compatible call or format debug/auto; never replay the original script automatically.",
            })
        end
        local text, truncated = debug_text(result_value)
        return vim.json.encode({
            ok = true,
            result = text,
            result_format = "debug",
            fallback_reason = fail.reason,
            path = fail.path,
            ["type"] = fail.vtype,
            truncated = truncated,
            executed = true,
        })
    end

    return vim.json.encode({
        ok = true,
        result = converted,
        executed = true,
    })
end

local outer_ok, outer_result = pcall(run_probe_impl)
if outer_ok and type(outer_result) == "string" then
    return outer_result
end
local fallback_msg = sanitize(outer_ok and "unknown encoder failure" or outer_result, 2048)
return vim.json.encode({
    ok = false,
    error_type = "result_encoding",
    stage = "encode",
    message = "Result wrapper failed without re-executing Lua: " .. fallback_msg,
    executed = true,
    side_effects = "partial_possible",
    auto_retry = false,
})
