local util = require("nvim-pilot.cockpit.util")
local targets_mod = require("nvim-pilot.cockpit.targets")
local scope_mod = require("nvim-pilot.cockpit.scope")
local resources = require("nvim-pilot.cockpit.resources")
local runs = require("nvim-pilot.cockpit.runs")
local scheduler = require("nvim-pilot.cockpit.scheduler")
local events = require("nvim-pilot.cockpit.events")

local M = {}

local listener_seq = 0
local executor_override = nil
local generation_counters = {}

local function next_generation(target)
    local current = generation_counters[target.name] or target.generation_counter or 0
    current = current + 1
    generation_counters[target.name] = current
    target.generation_counter = current
    return current
end

M._active = false
M._debounce_ms = 200
M._listeners = {}
M._hooks = {}

local function emit_safe(fields)
    local ok, err = pcall(events.emit, fields)
    if not ok then
        return nil, err
    end
    return true
end

local function set_to_sorted_list(set)
    local list = {}
    for item in pairs(set) do
        list[#list + 1] = item
    end
    table.sort(list)
    return list
end

local function cache_snapshot(target)
    local snapshot = {}
    for _, module in ipairs(target.modules) do
        local value = package.loaded[module]
        snapshot[module] = {
            exists = value ~= nil,
            value = value,
        }
    end
    return snapshot
end

local function restore_cache(target, snapshot)
    for _, module in ipairs(target.modules) do
        local item = snapshot[module]
        if item and item.exists then
            package.loaded[module] = item.value
        else
            package.loaded[module] = nil
        end
    end
end

local function clear_cache(target)
    for _, module in ipairs(target.modules) do
        package.loaded[module] = nil
    end
end

local function cache_is_clear(target)
    for _, module in ipairs(target.modules) do
        if package.loaded[module] ~= nil then
            return false, module
        end
    end
    return true
end

local function cache_matches(target, snapshot)
    for _, module in ipairs(target.modules) do
        local item = snapshot[module]
        local current = package.loaded[module]
        if item and item.exists then
            if current ~= item.value then
                return false, module
            end
        elseif current ~= nil then
            return false, module
        end
    end
    return true
end

local function failure_source(target, fallback_rel, err)
    local rel = fallback_rel or "unknown"
    local err_path = util.error_path(err)
    if err_path then
        local relative = util.relative_path(err_path, target.root)
        if relative and relative ~= "" then
            rel = relative
        end
    end
    local line = util.error_line(err) or 1
    return rel .. ":" .. tostring(line)
end

local function failure_from_error(target, resource_type, id, fallback_rel, err)
    return {
        type = resource_type,
        id = tostring(id),
        source = failure_source(target, fallback_rel, err),
        error_kind = util.error_kind(err),
    }
end

local function cleanup_instance(target, instance)
    local failures = {}
    if not instance then
        return true, failures
    end
    if instance.scope then
        instance.scope:freeze()
    end
    local entry_module = instance.entry_module
    if instance.setup_attempted ~= false and entry_module and type(entry_module.teardown) == "function" then
        local ok, err = pcall(entry_module.teardown)
        if not ok then
            local rel = target.module_files[instance.entry] and target.module_files[instance.entry].rel or nil
            local failure = failure_from_error(target, "teardown", instance.entry, rel, err)
            failure.generation = instance.generation
            failures[#failures + 1] = failure
        end
    end
    if instance.scope then
        local _, scope_failures = instance.scope:deactivate()
        for _, item in ipairs(scope_failures or {}) do
            failures[#failures + 1] = item
        end
    end
    return #failures == 0, failures
end

local function run_snapshot(target, entry_module, rel)
    if type(entry_module.snapshot) ~= "function" then
        return nil, "snapshot_missing"
    end
    local ok, snapshot = pcall(entry_module.snapshot)
    if not ok then
        return nil, "snapshot_failed", util.error_kind(snapshot), failure_source(target, rel, snapshot)
    end
    if not util.is_plain_data(snapshot) then
        return nil, "invalid_snapshot"
    end
    return snapshot
end

local function run_health_check(entry_module)
    if type(entry_module.health) ~= "function" then
        return true, nil
    end
    local ok, result = pcall(entry_module.health)
    if not ok then
        return false, result
    end
    if result == false then
        return false, "health_false"
    end
    if type(result) == "table" and result.ok == false then
        return false, "health_not_ok"
    end
    return true, nil
end

local function precheck(target)
    if not targets_mod.root_exists(target) then
        return nil, {
            reason_code = "root_missing",
            error_kind = "io_error",
        }
    end
    local conflict_reason, conflict_module = targets_mod.check_conflicts(target)
    if conflict_reason then
        local info = conflict_module and target.module_files[conflict_module] or nil
        return nil,
            {
                reason_code = conflict_reason,
                module = conflict_module,
                path = info and info.rel or nil,
                line = 1,
                error_kind = "conflict",
            }
    end
    local digest_parts = {}
    for _, module in ipairs(target.module_order or target.modules) do
        local info = target.module_files[module]
        if not info then
            return nil,
                {
                    reason_code = "missing_module",
                    module = module,
                    error_kind = "io_error",
                }
        end
        local canonical = util.canonical(info.abs)
        if not canonical or not util.is_under(canonical, target.root) then
            return nil,
                {
                    reason_code = "symlink_escape",
                    module = module,
                    path = info.rel,
                    line = 1,
                    error_kind = "io_error",
                }
        end
        local content, read_err = util.read_file(info.abs)
        if not content then
            return nil,
                {
                    reason_code = "unreadable",
                    module = module,
                    path = info.rel,
                    line = 1,
                    error_kind = util.error_kind(read_err),
                }
        end
        local chunk, compile_err = loadfile(info.abs)
        if not chunk then
            local rel = info.rel
            local err_path = util.error_path(compile_err)
            if err_path then
                local relative = util.relative_path(err_path, target.root)
                if relative and relative ~= "" then
                    rel = relative
                end
            end
            return nil,
                {
                    reason_code = "syntax_error",
                    module = module,
                    path = rel,
                    line = util.error_line(compile_err) or 1,
                    error_kind = "syntax_error",
                }
        end
        digest_parts[#digest_parts + 1] = module .. ":" .. vim.fn.sha256(content) .. ";"
    end
    local revision = vim.fn.sha256(table.concat(digest_parts, ""))
    return revision, nil
end

local function fail_new_generation(
    target,
    new_gen,
    new_scope,
    loaded_entry_module,
    stage,
    err,
    new_revision,
    old_instance,
    old_state,
    old_revision,
    old_gen,
    old_cache,
    setup_attempted
)
    local cleanup_ok, cleanup_failures = cleanup_instance(target, {
        scope = new_scope,
        entry_module = loaded_entry_module,
        generation = new_gen,
        entry = target.entry,
        setup_attempted = setup_attempted == true,
    })
    clear_cache(target)
    local cache_clear_ok, stuck_module = cache_is_clear(target)
    if not cleanup_ok or not cache_clear_ok then
        target.instance = nil
        target.state = "restart_required"
        target.auto_reload_disabled = true
        target._candidate_generation = nil
        return {
            status = "restart_required",
            reason_code = "cleanup_incomplete",
            error_kind = util.error_kind(err),
            module = stuck_module,
            cleanup_failures = cleanup_failures,
            event = {
                kind = "reload.restart_required",
                level = "error",
                source = "reload",
                details = {
                    reason_code = "cleanup_incomplete",
                    error_kind = util.error_kind(err),
                    generation = new_gen,
                },
            },
        }
    end
    if not old_instance then
        target.instance = nil
        target.state = "restart_required"
        target.auto_reload_disabled = true
        target._candidate_generation = nil
        return {
            status = "restart_required",
            reason_code = stage .. "_failed",
            error_kind = util.error_kind(err),
            revision = new_revision,
            cleanup_failures = cleanup_failures,
            event = {
                kind = "reload.restart_required",
                level = "error",
                source = "reload",
                details = {
                    reason_code = stage .. "_failed",
                    error_kind = util.error_kind(err),
                    generation = new_gen,
                },
            },
        }
    end

    -- Restore the complete old cache and rebuild the old implementation in a
    -- new generation.
    restore_cache(target, old_cache)
    local recovery_gen = next_generation(target)
    target._candidate_generation = recovery_gen
    resources.set_generation(target.name, recovery_gen)
    local old_entry = old_cache[target.entry] and old_cache[target.entry].value or nil
    local old_rel = target.module_files[target.entry] and target.module_files[target.entry].rel or nil
    local recovery_scope = scope_mod.new(target, recovery_gen, {
        check_current = function(gen)
            return target.generation == gen or target._candidate_generation == gen
        end,
    })
    local function recovery_failed(reason, recovery_error)
        local rec_cleanup_ok, rec_failures = cleanup_instance(target, {
            scope = recovery_scope,
            entry_module = old_entry,
            generation = recovery_gen,
            entry = target.entry,
        })
        local all_failures = {}
        for _, item in ipairs(cleanup_failures or {}) do
            all_failures[#all_failures + 1] = item
        end
        for _, item in ipairs(rec_failures or {}) do
            all_failures[#all_failures + 1] = item
        end
        target.instance = nil
        target.state = "restart_required"
        target.auto_reload_disabled = true
        target._candidate_generation = nil
        return {
            status = "restart_required",
            reason_code = reason,
            error_kind = util.error_kind(recovery_error),
            revision = new_revision,
            previous_revision = old_revision,
            cleanup_failures = all_failures,
            recovered_cleanup = rec_cleanup_ok,
            event = {
                kind = "reload.restart_required",
                level = "error",
                source = "reload",
                details = {
                    reason_code = reason,
                    error_kind = util.error_kind(recovery_error),
                    generation = recovery_gen,
                    previous_generation = old_gen,
                },
            },
        }
    end

    if type(old_entry) ~= "table" or type(old_entry.setup) ~= "function" then
        return recovery_failed("recovery_entry_invalid", "invalid_entry")
    end
    local setup_ok, setup_err = pcall(old_entry.setup, recovery_scope, util.deepcopy(old_state or {}))
    if not setup_ok then
        return recovery_failed("recovery_setup_failed", setup_err)
    end
    local health_ok, health_err = run_health_check(old_entry)
    if not health_ok then
        return recovery_failed("recovery_health_failed", health_err)
    end
    if not recovery_scope:is_active() then
        return recovery_failed("recovery_scope_inactive", "scope_inactive")
    end
    local restored_snapshot, snapshot_err = run_snapshot(target, old_entry, old_rel)
    if not restored_snapshot then
        return recovery_failed("recovery_" .. tostring(snapshot_err), snapshot_err or "snapshot_failed")
    end
    local restored_ok, mismatch_module = cache_matches(target, old_cache)
    if not restored_ok then
        return recovery_failed("recovery_cache_mismatch", mismatch_module or "cache")
    end

    target.instance = {
        scope = recovery_scope,
        generation = recovery_gen,
        revision = old_revision,
        entry = target.entry,
        entry_module = old_entry,
        modules = old_cache,
    }
    target.generation = recovery_gen
    target.revision = old_revision
    target.state = "active"
    target.cache_owned = {}
    for _, module in ipairs(target.modules) do
        target.cache_owned[module] = true
    end
    target._candidate_generation = nil
    return {
        status = "recovered",
        reason_code = stage .. "_failed",
        error_kind = util.error_kind(err),
        revision = old_revision,
        previous_revision = new_revision,
        generation = recovery_gen,
        previous_generation = old_gen,
        cleanup_failures = cleanup_failures,
        event = {
            kind = "reload.recovered",
            level = "warn",
            source = "reload",
            details = {
                reason_code = stage .. "_failed",
                error_kind = util.error_kind(err),
                generation = recovery_gen,
                previous_generation = old_gen,
                revision = old_revision,
                previous_revision = new_revision,
            },
        },
    }
end

function M.perform(task)
    local target = task.target
    if not target or targets_mod.get(target.name) ~= target then
        return {
            status = "restart_required",
            reason_code = "target_removed",
            event = {
                kind = "reload.restart_required",
                level = "error",
                source = "reload",
                details = { reason_code = "target_removed" },
            },
        }
    end

    emit_safe({
        kind = "reload.started",
        level = "info",
        target = target.name,
        generation = target.generation,
        run_id = task.run_id,
        source = "reload",
        details = {
            trigger = task.trigger,
            paths = task.changed_paths,
        },
    })

    local revision, precheck_err = precheck(target)
    if not revision then
        emit_safe({
            kind = "reload.precheck_failed",
            level = "error",
            target = target.name,
            generation = target.generation,
            run_id = task.run_id,
            source = "reload",
            details = {
                reason_code = precheck_err.reason_code,
                error_kind = precheck_err.error_kind,
                module = precheck_err.module,
                path = precheck_err.path,
                line = precheck_err.line,
                expected_failure = true,
            },
        })
        return {
            status = "precheck_failed",
            reason_code = precheck_err.reason_code,
            error_kind = precheck_err.error_kind,
            module = precheck_err.module,
            path = precheck_err.path,
            line = precheck_err.line,
            previous_revision = target.revision,
            previous_generation = target.generation,
            event = nil,
        }
    end

    local old_instance = target.instance
    local old_revision = target.revision
    local old_generation = target.generation
    local old_cache = cache_snapshot(target)
    local old_state = {}
    if old_instance then
        local old_rel_info = target.module_files[target.entry]
        local snapshot, snap_reason, snap_kind, snap_source =
            run_snapshot(target, old_instance.entry_module, old_rel_info and old_rel_info.rel or nil)
        if not snapshot then
            emit_safe({
                kind = "reload.precheck_failed",
                level = "error",
                target = target.name,
                generation = old_generation,
                run_id = task.run_id,
                source = "reload",
                details = {
                    reason_code = snap_reason or "snapshot_failed",
                    error_kind = snap_kind or "runtime_error",
                    path = snap_source and snap_source:match("^([^:]+)") or nil,
                    line = snap_source and tonumber(snap_source:match(":(%d+)$")) or nil,
                    expected_failure = true,
                },
            })
            return {
                status = "precheck_failed",
                reason_code = snap_reason or "snapshot_failed",
                error_kind = snap_kind or "runtime_error",
                previous_revision = old_revision,
                previous_generation = old_generation,
                event = nil,
            }
        end
        old_state = util.deepcopy(snapshot)
    end

    if old_instance then
        local ok, cleanup_failures = cleanup_instance(target, old_instance)
        if not ok then
            target.instance = nil
            target.state = "restart_required"
            target.auto_reload_disabled = true
            return {
                status = "restart_required",
                reason_code = "cleanup_failed",
                error_kind = "cleanup_failed",
                revision = old_revision,
                generation = old_generation,
                cleanup_failures = cleanup_failures,
                event = {
                    kind = "reload.restart_required",
                    level = "error",
                    source = "reload",
                    details = {
                        reason_code = "cleanup_failed",
                        error_kind = "cleanup_failed",
                        generation = old_generation,
                    },
                },
            }
        end
    end

    clear_cache(target)

    local new_generation = next_generation(target)
    target._candidate_generation = new_generation
    resources.set_generation(target.name, new_generation)

    local loaded = {}
    local load_error = nil
    local new_scope = nil
    local original_path = package.path
    local ok_path = pcall(function()
        package.path = targets_mod.lua_path_pattern(target) .. ";" .. original_path
        for _, module in ipairs(target.module_order or target.modules) do
            local ok, value = pcall(require, module)
            if not ok then
                load_error = { stage = "require", module = module, err = value }
                return
            end
            if value == nil or value == false then
                load_error = { stage = "require", module = module, err = "require returned no module" }
                return
            end
            loaded[module] = value
        end
    end)
    package.path = original_path
    if not ok_path then
        load_error = load_error or { stage = "require", module = target.entry, err = "package.path failure" }
    end

    local rel_entry = target.module_files[target.entry] and target.module_files[target.entry].rel or nil
    if load_error then
        local fail_module_rel = target.module_files[load_error.module] and target.module_files[load_error.module].rel
            or rel_entry
        local source_failure = failure_from_error(target, "module", load_error.module, fail_module_rel, load_error.err)
        local result = fail_new_generation(
            target,
            new_generation,
            nil,
            loaded[target.entry],
            load_error.stage,
            load_error.err,
            revision,
            old_instance,
            old_state,
            old_revision,
            old_generation,
            old_cache,
            false
        )
        result.path = source_failure.source:match("^([^:]+)")
        result.line = tonumber(source_failure.source:match(":(%d+)$"))
        result.module = load_error.module
        return result
    end

    local entry_module = loaded[target.entry]
    if type(entry_module) ~= "table" or type(entry_module.setup) ~= "function" then
        local err = "entry module must export setup(scope, state)"
        local result = fail_new_generation(
            target,
            new_generation,
            nil,
            type(entry_module) == "table" and entry_module or nil,
            "verify",
            err,
            revision,
            old_instance,
            old_state,
            old_revision,
            old_generation,
            old_cache,
            false
        )
        result.path = rel_entry
        result.line = 1
        return result
    end

    new_scope = scope_mod.new(target, new_generation, {
        check_current = function(gen)
            return target.generation == gen or target._candidate_generation == gen
        end,
    })
    local setup_ok, setup_err = pcall(entry_module.setup, new_scope, util.deepcopy(old_state))
    if not setup_ok then
        local source_failure = failure_from_error(target, "setup", target.entry, rel_entry, setup_err)
        local result = fail_new_generation(
            target,
            new_generation,
            new_scope,
            entry_module,
            "setup",
            setup_err,
            revision,
            old_instance,
            old_state,
            old_revision,
            old_generation,
            old_cache,
            true
        )
        result.path = source_failure.source:match("^([^:]+)")
        result.line = tonumber(source_failure.source:match(":(%d+)$"))
        return result
    end

    local verify_error = nil
    local verify_stage = "verify"
    local business_evidence = nil
    local max_business_bytes = 256 * 1024
    if not new_scope:is_active() then
        verify_error = "new scope is not active"
    elseif type(entry_module.snapshot) ~= "function" then
        verify_error = "entry module must export snapshot()"
    else
        local snap_ok, snapshot = pcall(entry_module.snapshot)
        if not snap_ok then
            verify_error = snapshot
        elseif type(snapshot) ~= "table" or not util.is_plain_data(snapshot) then
            verify_error = "snapshot must return a plain data table"
        else
            -- Freeze a private copy at verify time; health/cache checks and commit
            -- must still pass before finish_task persists it into the run record.
            local frozen = util.deepcopy(snapshot)
            local enc_ok, encoded = pcall(vim.json.encode, frozen)
            if not enc_ok then
                business_evidence = {
                    state = "unavailable",
                    reason = "evidence_encode_failed",
                    sampled_ns = runs._now_ns(),
                }
            elseif #encoded > max_business_bytes then
                business_evidence = {
                    state = "unavailable",
                    reason = "evidence_limit_exceeded",
                    encoded_bytes = #encoded,
                    limit_bytes = max_business_bytes,
                    sampled_ns = runs._now_ns(),
                }
            else
                business_evidence = {
                    state = "ok",
                    snapshot = frozen,
                    limit_bytes = max_business_bytes,
                    sampled_ns = runs._now_ns(),
                }
            end
        end
    end
    if not verify_error then
        verify_stage = "health"
        local health_ok, health_err = run_health_check(entry_module)
        if not health_ok then
            verify_error = health_err
        end
    end
    if not verify_error then
        for _, module in ipairs(target.module_order or target.modules) do
            if package.loaded[module] ~= loaded[module] then
                verify_error = "module cache mismatch for " .. module
                break
            end
        end
    end
    if verify_error then
        local source_failure = failure_from_error(target, verify_stage, target.entry, rel_entry, verify_error)
        local result = fail_new_generation(
            target,
            new_generation,
            new_scope,
            entry_module,
            verify_stage,
            verify_error,
            revision,
            old_instance,
            old_state,
            old_revision,
            old_generation,
            old_cache,
            true
        )
        result.path = source_failure.source:match("^([^:]+)")
        result.line = tonumber(source_failure.source:match(":(%d+)$"))
        return result
    end

    target.instance = {
        scope = new_scope,
        generation = new_generation,
        revision = revision,
        entry = target.entry,
        entry_module = entry_module,
        modules = loaded,
    }
    target.generation = new_generation
    target.revision = revision
    target.state = "active"
    target.cache_owned = {}
    for _, module in ipairs(target.modules) do
        target.cache_owned[module] = true
    end
    target._candidate_generation = nil
    target.auto_reload_disabled = false
    return {
        status = "ok",
        revision = revision,
        previous_revision = old_revision,
        generation = new_generation,
        previous_generation = old_generation,
        business_probe = business_evidence,
        event = {
            kind = "reload.ok",
            level = "info",
            source = "reload",
            details = {
                generation = new_generation,
                previous_generation = old_generation,
                revision = revision,
                previous_revision = old_revision,
                trigger = task.trigger,
                count = #(task.changed_paths or {}),
            },
        },
    }
end

local function has_entries(tbl)
    return tbl ~= nil and next(tbl) ~= nil
end

local function finish_task(task, result)
    local target = task.target
    if target.running_run_id == task.run_id then
        target.running_run_id = nil
    end
    result = result or { status = "restart_required", reason_code = "executor_no_result" }
    local status = result.status or "restart_required"
    local fields = {}
    for key, value in pairs(result) do
        if key ~= "status" and key ~= "event" and key ~= "business_probe" then
            fields[key] = value
        end
    end
    local record = runs.finish(task.run_id, status, fields, result.business_probe)
    if status == "ok" then
        target.last_failure = nil
    elseif status ~= "running" then
        target.last_failure = {
            run_id = task.run_id,
            status = status,
            reason_code = result.reason_code,
            error_kind = result.error_kind,
            module = result.module,
            path = result.path,
            line = result.line,
            cleanup_failures = result.cleanup_failures,
        }
    end
    if result.cleanup_failures then
        for _, failure in ipairs(result.cleanup_failures) do
            local source_path = tostring(failure.source or "unknown:0")
            local path = source_path:match("^([^:]+)") or "unknown"
            local line = tonumber(source_path:match(":(%d+)$")) or 0
            emit_safe({
                kind = "reload.cleanup_failed",
                level = "error",
                target = target.name,
                generation = failure.generation or target.generation,
                run_id = task.run_id,
                source = "reload",
                resource_id = failure.id,
                details = {
                    resource_type = failure.type,
                    resource_id = failure.id,
                    path = path,
                    line = line,
                    error_kind = failure.error_kind,
                    expected_failure = true,
                },
            })
        end
    end
    if result.event then
        local event_fields = util.deepcopy(result.event)
        event_fields.target = target.name
        event_fields.run_id = task.run_id
        event_fields.generation = result.generation or target.generation
        emit_safe(event_fields)
    end

    if
        M._active
        and targets_mod.get(target.name) == target
        and target.watch_enabled
        and not target.auto_reload_disabled
        and has_entries(target.pending_followup)
    then
        local paths = set_to_sorted_list(target.pending_followup)
        target.pending_followup = {}
        M.request(target.name, "auto", paths)
    end
    return record
end

local function default_executor(task, done)
    local ok, result = pcall(M.perform, task)
    if not ok then
        result = {
            status = "restart_required",
            reason_code = "internal_error",
            error_kind = util.error_kind(result),
            event = {
                kind = "reload.restart_required",
                level = "error",
                source = "reload",
                details = {
                    reason_code = "internal_error",
                    error_kind = util.error_kind(result),
                },
            },
        }
    end
    done(result)
end

function M.set_executor(fn)
    if fn ~= nil and type(fn) ~= "function" then
        error("nvim-pilot.cockpit.reload.set_executor: expected function or nil", 2)
    end
    executor_override = fn
end

function M.configure(config)
    M._debounce_ms = config.reload and config.reload.debounce_ms or 200
end

function M.set_active(active)
    M._active = active == true
end

function M.request(name, trigger, paths)
    trigger = trigger or "manual"
    if type(name) ~= "string" then
        return nil, "unknown_target"
    end
    local target = targets_mod.get(name)
    if not target then
        return nil, "unknown_target"
    end
    if not M._active then
        return nil, "disabled"
    end
    if target.mode ~= "managed" then
        return nil, "unsupported"
    end
    if trigger == "auto" and (not target.watch_enabled or target.auto_reload_disabled) then
        return nil, "watch_off"
    end
    if target.running_run_id then
        if trigger == "auto" then
            for _, path in ipairs(paths or {}) do
                target.pending_followup[path] = true
            end
        end
        return nil, "busy"
    end
    local changed = {}
    for _, path in ipairs(paths or {}) do
        changed[#changed + 1] = path
    end
    local run = runs.start({
        target = name,
        trigger = trigger,
        changed_paths = changed,
        revision = target.revision,
        previous_revision = target.revision,
        generation = target.generation,
        previous_generation = target.generation,
    })
    target.running_run_id = run.run_id
    local task = {
        run_id = run.run_id,
        target = target,
        name = name,
        trigger = trigger,
        changed_paths = changed,
    }
    if M._hooks.after_start then
        pcall(M._hooks.after_start, task)
    end
    local executor = executor_override or default_executor
    local ok, err = pcall(executor, task, function(result)
        finish_task(task, result)
    end)
    if not ok then
        finish_task(task, {
            status = "restart_required",
            reason_code = "executor_failed",
            error_kind = util.error_kind(err),
            event = {
                kind = "reload.restart_required",
                level = "error",
                source = "reload",
                details = {
                    reason_code = "executor_failed",
                    error_kind = util.error_kind(err),
                },
            },
        })
    end
    return run.run_id, runs.get(run.run_id)
end

function M.set_watch(name, state)
    local target = targets_mod.get(name)
    if not target then
        return nil, "unknown_target"
    end
    local enabled
    if type(state) == "boolean" then
        enabled = state
    elseif state == "on" then
        enabled = true
    elseif state == "off" then
        enabled = false
    else
        return nil, "invalid_state"
    end
    target.watch_enabled = enabled
    scheduler.cancel("watch:" .. name)
    target.pending_paths = {}
    target.pending_followup = {}
    if enabled then
        target.auto_reload_disabled = false
    end
    return true, target.watch_enabled
end

local function resolve_event_file(args)
    local candidates = {}
    if type(args.file) == "string" and args.file ~= "" then
        candidates[#candidates + 1] = args.file
    end
    if type(args.buf) == "number" and vim.api.nvim_buf_is_valid(args.buf) then
        local name = vim.api.nvim_buf_get_name(args.buf)
        if name ~= "" then
            candidates[#candidates + 1] = name
        end
    end
    if type(args.match) == "string" and args.match ~= "" then
        candidates[#candidates + 1] = args.match
    end
    for _, candidate in ipairs(candidates) do
        local normalized = util.normalize_path(candidate)
        if normalized then
            if not util.is_absolute(normalized) then
                normalized = util.normalize_path(vim.fn.getcwd() .. "/" .. normalized)
            end
            local canonical = util.canonical(normalized)
            if canonical then
                return canonical
            end
        end
    end
    return nil
end

function M._handle_buf_write(listener, args)
    if not listener.active then
        return
    end
    local target = listener.target
    if targets_mod.get(target.name) ~= target then
        return
    end
    if not target.watch_enabled or target.auto_reload_disabled then
        return
    end
    local canonical = resolve_event_file(args or {})
    if not canonical then
        return
    end
    if not util.is_under(canonical, target.root) then
        return
    end
    if not canonical:match("%.lua$") then
        return
    end
    local module, rel = targets_mod.is_module_path(target, canonical)
    if not module then
        return
    end
    target.pending_paths[rel] = true
    emit_safe({
        kind = "save.detected",
        level = "info",
        target = target.name,
        generation = target.generation,
        source = "watch",
        details = {
            path = rel,
            module = module,
        },
    })
    scheduler.after("watch:" .. target.name, M._debounce_ms, function()
        if not listener.active then
            return
        end
        if targets_mod.get(target.name) ~= target then
            return
        end
        local paths = set_to_sorted_list(target.pending_paths)
        target.pending_paths = {}
        if not target.watch_enabled or target.auto_reload_disabled then
            return
        end
        if target.running_run_id then
            for _, path in ipairs(paths) do
                target.pending_followup[path] = true
            end
            return
        end
        M.request(target.name, "auto", paths)
    end)
end

function M.prepare_listeners(prepared_targets)
    local created = {}
    local function cleanup_created()
        for index = #created, 1, -1 do
            local listener = created[index]
            if listener.autocmd_id then
                pcall(vim.api.nvim_del_autocmd, listener.autocmd_id)
            end
            if listener.augroup_id then
                pcall(vim.api.nvim_del_augroup_by_id, listener.augroup_id)
            end
            if listener.target then
                listener.target.listener = nil
            end
        end
    end
    local ok, err = pcall(function()
        for _, target in pairs(prepared_targets) do
            if target.mode == "managed" then
                listener_seq = listener_seq + 1
                local group_name = ("nvim_cockpit_watch_%s_%d"):format(target.name:gsub("[^%w_]", "_"), listener_seq)
                local augroup_id = vim.api.nvim_create_augroup(group_name, { clear = true })
                local listener = {
                    target = target,
                    active = false,
                    augroup_id = augroup_id,
                    autocmd_id = nil,
                }
                created[#created + 1] = listener
                local autocmd_id = vim.api.nvim_create_autocmd("BufWritePost", {
                    group = augroup_id,
                    pattern = "*.lua",
                    desc = "nvim-cockpit watch " .. target.name,
                    callback = function(args)
                        M._handle_buf_write(listener, args)
                    end,
                })
                listener.autocmd_id = autocmd_id
                target.listener = listener
            end
        end
    end)
    if not ok then
        cleanup_created()
        error(err, 0)
    end
    return created
end

function M.activate_listeners(listeners)
    for _, listener in ipairs(listeners or {}) do
        listener.active = true
    end
end

function M.deactivate_listeners(listeners)
    for _, listener in ipairs(listeners or {}) do
        listener.active = false
        if listener.autocmd_id then
            pcall(vim.api.nvim_del_autocmd, listener.autocmd_id)
            listener.autocmd_id = nil
        end
        if listener.augroup_id then
            pcall(vim.api.nvim_del_augroup_by_id, listener.augroup_id)
            listener.augroup_id = nil
        end
        if listener.target then
            scheduler.cancel("watch:" .. listener.target.name)
            if listener.target.listener == listener then
                listener.target.listener = nil
            end
        end
    end
end

function M.teardown_targets(target_list, opts)
    opts = opts or {}
    local failures = {}
    for _, target in pairs(target_list or {}) do
        scheduler.cancel("watch:" .. target.name)
        target.pending_paths = {}
        target.pending_followup = {}
        if target.listener then
            target.listener.active = false
        end
        local instance = target.instance
        if instance then
            local ok, instance_failures = cleanup_instance(target, instance)
            if not ok then
                for _, item in ipairs(instance_failures or {}) do
                    failures[#failures + 1] = item
                end
            end
            target.instance = nil
        end
        if not opts.keep_cache then
            for module in pairs(target.cache_owned or {}) do
                if package.loaded[module] ~= nil then
                    package.loaded[module] = nil
                end
            end
        end
        target.cache_owned = {}
        target.state = target.mode == "observe" and "observe" or "inactive"
        target.generation = 0
        target.revision = nil
        target._candidate_generation = nil
        target.running_run_id = nil
    end
    return failures
end

function M.reset()
    M._active = false
    M._debounce_ms = 200
    M._listeners = {}
    executor_override = nil
    generation_counters = {}
    M._hooks = {}
    scheduler.reset_clock()
end

return M
