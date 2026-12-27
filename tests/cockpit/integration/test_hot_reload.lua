local MiniTest = require("mini.test")
local expect = MiniTest.expect
local helpers = require("tests.cockpit.helpers.cockpit")

local child = MiniTest.new_child_neovim()
local roots = {}

local function make_root()
    local root = helpers.copy_fixture("demo_panel")
    roots[#roots + 1] = root
    return root
end

local function setup(root, extra)
    return helpers.setup_child(child, root, helpers.setup_opts(root, extra))
end

local function replace_save(rel, search, replacement, all)
    return child.lua_get(
        ("__api.replace_and_save(%s, %s, %s, %s)"):format(
            vim.inspect(rel),
            vim.inspect(search),
            vim.inspect(replacement),
            all and "true" or "false"
        )
    )
end

local function write_save(rel, content)
    return child.lua_get(("__api.write_via_buffer(%s, %s)"):format(vim.inspect(rel), vim.inspect(content)))
end

local function wait_run(previous_run_id, name, timeout)
    return child.lua_get(
        ("__api.wait_run_after(%s, %d, %d)"):format(
            vim.inspect(name or "demo_panel"),
            previous_run_id or 0,
            timeout or 3000
        )
    )
end

local function demo_state()
    return child.lua_get("__api.demo_state()")
end

local function target_status(name)
    return child.lua_get(("__api.target_status(%s)"):format(vim.inspect(name or "demo_panel")))
end

local function press_enter()
    return child.lua_get("__api.press_enter()")
end

local function inject_setup_failure(content, lines)
    local marker = "function M.setup(scope, previous_state)"
    local replacement = table.concat({
        marker,
        lines,
    }, "\n")
    local start_idx, end_idx = content:find(marker, 1, true)
    assert(start_idx, "setup marker not found")
    return content:sub(1, start_idx - 1) .. replacement .. content:sub(end_idx + 1)
end

local T = MiniTest.new_set({
    hooks = {
        pre_case = function()
            child.start({ "-u", "tests/cockpit/minimal_init.lua" })
        end,
        post_case = function()
            child.stop()
            expect.equality(child.is_running(), false)
            for _, root in ipairs(roots) do
                vim.fn.delete(root, "rf")
            end
            roots = {}
        end,
    },
})

T["H01 title change save preserves selection and executes Enter once"] = function()
    local root = make_root()
    setup(root)
    local initial = target_status()
    expect.equality(initial.target.state, "active")
    expect.equality(initial.run.status, "ok")
    local old_run = initial.target.last_run_id
    local old_generation = initial.target.generation
    local old_revision = initial.target.revision
    local pid = child.pid
    local state = demo_state()
    expect.equality(state.lines[1], "Title: Alpha")
    expect.equality(state.lines[5], "> Three")
    expect.equality(state.snapshot.selected, 3)

    press_enter()
    expect.equality(demo_state().snapshot.counter, 1)

    replace_save("lua/demo_panel/init.lua", 'M.default_title = "Alpha"', 'M.default_title = "Beta"')
    local waited = wait_run(old_run)
    expect.equality(waited.status, "ok")
    expect.equality(waited.run.status, "ok")
    expect.equality(waited.run.trigger, "auto")
    expect.equality(waited.run.changed_paths, { "lua/demo_panel/init.lua" })
    expect.equality(child.pid, pid)
    expect.equality(waited.target.generation, old_generation + 1)
    expect.equality(waited.target.revision ~= old_revision, true)
    expect.equality(waited.target.last_run_id > old_run, true)

    local after = demo_state()
    expect.equality(after.lines[1], "Title: Beta")
    expect.equality(after.lines[5], "> Three")
    expect.equality(after.snapshot.selected, 3)
    expect.equality(after.snapshot.counter, 1)

    press_enter()
    local pressed = demo_state()
    expect.equality(pressed.snapshot.counter, 2)
    expect.equality(pressed.lines[6], "Enter: 2")
    local resources = child.lua_get('require("nvim-pilot.cockpit").resources.snapshot("demo_panel")')
    expect.equality(resources.total, 3)
    expect.equality(resources.active_generations, { old_generation + 1 })
end

T["H02 syntax error keeps old generation and window, fix recovers"] = function()
    local root = make_root()
    setup(root)
    local initial = target_status()
    local old_run = initial.target.last_run_id
    local old_generation = initial.target.generation
    local old_revision = initial.target.revision

    replace_save("lua/demo_panel/init.lua", 'M.default_title = "Alpha"', 'M.default_title = = "Alpha"')
    local failed = wait_run(old_run)
    expect.equality(failed.status, "precheck_failed")
    expect.equality(failed.run.status, "precheck_failed")
    expect.equality(failed.run.path, "lua/demo_panel/init.lua")
    expect.equality(type(failed.run.line), "number")
    expect.equality(failed.run.line > 0, true)
    expect.equality(failed.target.generation, old_generation)
    expect.equality(failed.target.revision, old_revision)
    expect.equality(failed.target.state, "active")

    local state = demo_state()
    expect.equality(state.lines[1], "Title: Alpha")
    expect.equality(state.lines[5], "> Three")
    press_enter()
    expect.equality(demo_state().snapshot.counter, 1)

    local events = child.lua_get('require("nvim-pilot.cockpit").events.query({ kind = "reload.precheck_failed" })')
    expect.equality(#events.events, 1)
    expect.equality(events.events[1].level, "error")
    expect.equality(events.events[1].details.path, "lua/demo_panel/init.lua")

    replace_save("lua/demo_panel/init.lua", 'M.default_title = = "Alpha"', 'M.default_title = "Beta"')
    local fixed = wait_run(failed.target.last_run_id)
    expect.equality(fixed.status, "ok")
    expect.equality(fixed.target.generation, old_generation + 1)
    expect.equality(fixed.target.revision ~= old_revision, true)
    expect.equality(demo_state().lines[1], "Title: Beta")
    expect.equality(demo_state().lines[5], "> Three")
end

T["H03 failed new setup cleans partial resources and recovers old revision"] = function()
    local root = make_root()
    setup(root)
    local initial = target_status()
    local old_run = initial.target.last_run_id
    local old_generation = initial.target.generation
    local old_revision = initial.target.revision

    local content = helpers.read_file(root .. "/lua/demo_panel/init.lua")
    content = inject_setup_failure(
        content,
        '  scope:buffer({ scratch = true, filetype = "half_setup" })\n'
            .. '  scope:window(scope:buffer({ scratch = true, filetype = "half_setup_win" }), false, { relative = "editor", row = 2, col = 2, width = 8, height = 2 })\n'
            .. '  error("half setup boom")'
    )
    write_save("lua/demo_panel/init.lua", content)
    local recovered = wait_run(old_run)
    expect.equality(recovered.status, "recovered")
    expect.equality(recovered.run.status, "recovered")
    expect.equality(recovered.target.state, "active")
    expect.equality(recovered.target.generation, old_generation + 2)
    expect.equality(recovered.target.revision, old_revision)

    local state = demo_state()
    expect.equality(state.lines[1], "Title: Alpha")
    expect.equality(state.lines[5], "> Three")
    local leftovers = child.lua([[
    local out = {}
    for _, buf in ipairs(vim.api.nvim_list_bufs()) do
      if vim.api.nvim_buf_is_valid(buf) then
        local ft = vim.bo[buf].filetype
        if ft == "half_setup" or ft == "half_setup_win" then
          out[#out + 1] = ft
        end
      end
    end
    return out
  ]])
    expect.equality(leftovers, {})
    expect.equality(demo_state().snapshot.counter, 0)
    press_enter()
    expect.equality(demo_state().snapshot.counter, 1)
    local resources = child.lua_get('require("nvim-pilot.cockpit").resources.snapshot("demo_panel")')
    expect.equality(resources.total, 3)
    expect.equality(resources.active_generations, { old_generation + 2 })
end

T["H03 old health failure reports restart_required instead of recovered"] = function()
    local root = make_root()
    setup(root)
    local initial = target_status()
    child.lua('require("demo_panel").health = function() return { ok = false, reason = "forced" } end')
    local content = helpers.read_file(root .. "/lua/demo_panel/init.lua")
    content = inject_setup_failure(content, '  error("new setup fails")')
    write_save("lua/demo_panel/init.lua", content)
    local result = wait_run(initial.target.last_run_id)
    expect.equality(result.status, "restart_required")
    expect.equality(result.target.state, "restart_required")
    expect.equality(result.target.auto_reload_disabled, true)
end

T["H04 both setups fail yields restart_required and disables auto reload"] = function()
    local root = make_root()
    setup(root)
    local initial = target_status()
    local old_run = initial.target.last_run_id
    child.lua([[
    local mod = require("demo_panel")
    if not _G.__wrapped_old_setup then
      local original = mod.setup
      mod.setup = function(scope, state)
        if _G.__old_setup_fail then
          error("old setup forced failure")
        end
        return original(scope, state)
      end
      _G.__wrapped_old_setup = true
    end
    _G.__old_setup_fail = true
  ]])
    local content = helpers.read_file(root .. "/lua/demo_panel/init.lua")
    content = inject_setup_failure(content, '  error("new setup forced failure")')
    write_save("lua/demo_panel/init.lua", content)
    local failed = wait_run(old_run)
    expect.equality(failed.status, "restart_required")
    expect.equality(failed.target.state, "restart_required")
    expect.equality(failed.target.auto_reload_disabled, true)
    local runs_before = child.lua_get('require("nvim-pilot.cockpit").runs.count()')
    local last_run = failed.target.last_run_id

    -- Further saves must not trigger an automatic reload loop.
    child.lua([[
    __api.append_and_save("lua/demo_panel/init.lua", "-- another save\n")
  ]])
    child.lua_get("vim.wait(400)")
    local after = target_status()
    expect.equality(after.target.last_run_id, last_run)
    expect.equality(child.lua_get('require("nvim-pilot.cockpit").runs.count()'), runs_before)
end

T["H05 prefix sibling, escaping symlink and other plugin files do not reload"] = function()
    local root = make_root()
    setup(root)
    local initial = target_status()
    local old_run = initial.target.last_run_id
    local runs_before = child.lua_get('require("nvim-pilot.cockpit").runs.count()')
    child.lua([[
    _G.__other_ref = { marker = "orig" }
    package.loaded["other_plugin"] = _G.__other_ref
    _G.__ui_ref = package.loaded["demo_panel.ui"]
  ]])

    local sibling = root .. "-sibling"
    roots[#roots + 1] = sibling
    helpers.write_file(
        sibling .. "/lua/demo_panel/init.lua",
        helpers.read_file(root .. "/lua/demo_panel/init.lua") .. "-- sibling\n"
    )
    child.lua_get(
        ("__api.write_abs_and_save(%s, %s)"):format(
            vim.inspect(sibling .. "/lua/demo_panel/init.lua"),
            vim.inspect(helpers.read_file(sibling .. "/lua/demo_panel/init.lua"))
        )
    )

    local outside = vim.fn.tempname()
    roots[#roots + 1] = outside
    helpers.write_file(outside .. "/ui.lua", helpers.read_file(root .. "/lua/demo_panel/ui.lua"))
    local ui_path = root .. "/lua/demo_panel/ui.lua"
    local ui_content = helpers.read_file(ui_path)
    os.remove(ui_path)
    local _, link_err = vim.uv.fs_symlink(outside .. "/ui.lua", ui_path)
    expect.equality(link_err, nil)
    child.lua_get(
        ("__api.write_abs_and_save(%s, %s)"):format(vim.inspect(ui_path), vim.inspect(ui_content .. "-- escaped\n"))
    )

    local other_root = vim.fn.tempname()
    roots[#roots + 1] = other_root
    local other_file = other_root .. "/lua/other_plugin/init.lua"
    helpers.write_file(other_file, "return { marker = 'other' }\n")
    child.lua_get(
        ("__api.write_abs_and_save(%s, %s)"):format(
            vim.inspect(other_file),
            vim.inspect("return { marker = 'other changed' }\n")
        )
    )
    child.lua_get("vim.wait(150)")
    local after = target_status()
    expect.equality(after.target.last_run_id, old_run)
    expect.equality(child.lua_get('require("nvim-pilot.cockpit").runs.count()'), runs_before)
    expect.equality(child.lua_get("rawequal(package.loaded.other_plugin, _G.__other_ref)"), true)
    expect.equality(child.lua_get("rawequal(package.loaded['demo_panel.ui'], _G.__ui_ref)"), true)
    local state = demo_state()
    expect.equality(state.lines[1], "Title: Alpha")
end

T["H06 recovered generation rejects queued G1 and failed G2 callbacks"] = function()
    local root = make_root()
    setup(root)
    local initial = target_status()
    local old_run = initial.target.last_run_id
    local old_generation = initial.target.generation
    local old_revision = initial.target.revision

    local content = helpers.read_file(root .. "/lua/demo_panel/init.lua")
    content = inject_setup_failure(
        content,
        "  scope:schedule(function()\n"
            .. '    scope:buffer({ scratch = true, filetype = "g2_stale" })\n'
            .. "  end)\n"
            .. '  error("g2 setup failure")'
    )
    helpers.write_file(root .. "/lua/demo_panel/init.lua", content)

    local result = child.lua([[
    local old_mod = require("demo_panel")
    local queued_async = old_mod.queue_async("G1_ASYNC_STALE")
    local queued_timer = old_mod.queue_timer("G1_TIMER_STALE")
    local cockpit = require("nvim-pilot.cockpit")
    local run_id, record = cockpit.reload("demo_panel")
    return {
      run_id = run_id,
      record = record,
      queued_async = queued_async,
      queued_timer = queued_timer,
    }
  ]])
    expect.equality(result.run_id ~= nil, true)
    expect.equality(result.record.status, "recovered")
    expect.equality(result.queued_async, true)
    expect.equality(result.queued_timer, true)

    local stale = child.lua([[
    local deadline = vim.uv.hrtime() + 800 * 1000000
    local events = require("nvim-pilot.cockpit").events
    while vim.uv.hrtime() < deadline do
      local count = 0
      for _, event in ipairs(events.query({ kind = "stale_callback", limit = 200 }).events) do
        if event.target == "demo_panel" then
          count = count + 1
        end
      end
      if count >= 2 then
        return events.query({ kind = "stale_callback", limit = 200 }).events
      end
      vim.wait(10)
    end
    return events.query({ kind = "stale_callback", limit = 200 }).events
  ]])
    local generations = {}
    local kinds = {}
    for _, event in ipairs(stale) do
        if event.target == "demo_panel" then
            generations[event.details.generation] = true
            kinds[event.details.callback_kind] = true
        end
    end
    expect.equality(generations[old_generation], true)
    expect.equality(generations[old_generation + 1], true)
    expect.equality(generations[old_generation + 2], nil)
    expect.equality(kinds.scheduled, true)

    local after = target_status()
    expect.equality(after.target.generation, old_generation + 2)
    expect.equality(after.target.revision, old_revision)
    expect.equality(after.target.last_run_id > old_run, true)
    local state = demo_state()
    expect.equality(state.lines[1], "Title: Alpha")
    expect.equality(state.snapshot.async, "idle")
    local g2_buffers = child.lua([[
    local out = {}
    for _, buf in ipairs(vim.api.nvim_list_bufs()) do
      if vim.api.nvim_buf_is_valid(buf) and vim.bo[buf].filetype == "g2_stale" then
        out[#out + 1] = buf
      end
    end
    return out
  ]])
    expect.equality(g2_buffers, {})
    press_enter()
    expect.equality(demo_state().snapshot.counter, 1)
end

T["H07 duplicate module ownership and shadowing are rejected without cache changes"] = function()
    local root = make_root()
    setup(root)
    local initial = target_status()
    local old_run = initial.target.last_run_id
    child.lua([[
    _G.__old_demo = package.loaded["demo_panel"]
    _G.__unrelated = { marker = "keep" }
    package.loaded["unrelated_module"] = _G.__unrelated
  ]])

    local root2 = make_root()
    local duplicate = child.lua(([[
      local ok, err = pcall(require("nvim-pilot.cockpit").setup, {
        targets = {
          demo_panel = %s,
          demo_b = {
            root = %s,
            entry = "demo_panel",
            modules = { "demo_panel", "demo_panel.ui" },
            mode = "managed",
            watch = true,
          },
        },
      })
      return { ok = ok, err = tostring(err) }
    ]]):format(vim.inspect(helpers.setup_opts(root).targets.demo_panel), vim.inspect(root2)))
    expect.equality(duplicate.ok, false)
    expect.equality(duplicate.err:find("assigned to both targets", 1, true) ~= nil, true)
    expect.equality(child.lua_get("rawequal(package.loaded.demo_panel, _G.__old_demo)"), true)
    expect.equality(child.lua_get("rawequal(package.loaded.unrelated_module, _G.__unrelated)"), true)
    local after_fail = target_status()
    expect.equality(after_fail.target.last_run_id, old_run)
    expect.equality(demo_state().lines[1], "Title: Alpha")

    replace_save("lua/demo_panel/init.lua", 'M.default_title = "Alpha"', 'M.default_title = "Beta"')
    local reloaded = wait_run(old_run)
    expect.equality(reloaded.status, "ok")
    expect.equality(demo_state().lines[1], "Title: Beta")
end

T["H07 package.preload shadow rejects setup and leaves caches untouched"] = function()
    local root = make_root()
    helpers.install_child_api(child, root)
    local result = child.lua(([[
      local shadow = function() return { shadow = true } end
      package.preload["demo_panel"] = shadow
      _G.__shadow = shadow
      _G.__unrelated = { marker = "keep" }
      package.loaded["unrelated_module"] = _G.__unrelated
      local ok, err = pcall(require("nvim-pilot.cockpit").setup, %s)
      return {
        ok = ok,
        err = tostring(err),
        preload_same = rawequal(package.preload["demo_panel"], _G.__shadow),
        unrelated_same = rawequal(package.loaded.unrelated_module, _G.__unrelated),
        demo_loaded = package.loaded["demo_panel"] ~= nil,
        autocmds = #vim.api.nvim_get_autocmds({ event = "BufWritePost", pattern = "*.lua" }),
      }
    ]]):format(vim.inspect(helpers.setup_opts(root))))
    expect.equality(result.ok, false)
    expect.equality(result.err:find("package.preload", 1, true) ~= nil, true)
    expect.equality(result.preload_same, true)
    expect.equality(result.unrelated_same, true)
    expect.equality(result.demo_loaded, false)
    expect.equality(result.autocmds, 0)
end

T["H07 runtimepath shadow rejects setup and leaves caches untouched"] = function()
    local root = make_root()
    local shadow_root = vim.fn.tempname()
    roots[#roots + 1] = shadow_root
    helpers.write_file(shadow_root .. "/lua/demo_panel/init.lua", "return { shadow = true }\n")
    helpers.install_child_api(child, root)
    local result = child.lua(([[
      vim.opt.runtimepath:prepend(%s)
      _G.__unrelated = { marker = "keep" }
      package.loaded["unrelated_module"] = _G.__unrelated
      local ok, err = pcall(require("nvim-pilot.cockpit").setup, %s)
      return {
        ok = ok,
        err = tostring(err),
        unrelated_same = rawequal(package.loaded.unrelated_module, _G.__unrelated),
        demo_loaded = package.loaded["demo_panel"] ~= nil,
        autocmds = #vim.api.nvim_get_autocmds({ event = "BufWritePost", pattern = "*.lua" }),
      }
    ]]):format(vim.inspect(shadow_root), vim.inspect(helpers.setup_opts(root))))
    expect.equality(result.ok, false)
    expect.equality(result.err:find("shadowed", 1, true) ~= nil, true)
    expect.equality(result.unrelated_same, true)
    expect.equality(result.demo_loaded, false)
    expect.equality(result.autocmds, 0)
end

T["H08 new module require error leaves no partial cache and recovers"] = function()
    local root = make_root()
    setup(root)
    local initial = target_status()
    local old_run = initial.target.last_run_id
    local old_generation = initial.target.generation
    local old_revision = initial.target.revision
    child.lua([[
    _G.__old_init = package.loaded["demo_panel"]
    _G.__old_ui = package.loaded["demo_panel.ui"]
  ]])

    local init_path = root .. "/lua/demo_panel/init.lua"
    local new_init = helpers.read_file(init_path):gsub('M.default_title = "Alpha"', 'M.default_title = "Beta"')
    helpers.write_file(init_path, new_init)
    write_save("lua/demo_panel/ui.lua", 'error("ui top-level failure")\n')

    local recovered = wait_run(old_run)
    expect.equality(recovered.status, "recovered")
    expect.equality(recovered.run.status, "recovered")
    expect.equality(recovered.target.generation, old_generation + 2)
    expect.equality(recovered.target.revision, old_revision)
    expect.equality(child.lua_get("rawequal(package.loaded.demo_panel, _G.__old_init)"), true)
    expect.equality(child.lua_get("rawequal(package.loaded['demo_panel.ui'], _G.__old_ui)"), true)
    expect.equality(demo_state().lines[1], "Title: Alpha")
    press_enter()
    local pressed = demo_state()
    expect.equality(pressed.snapshot.counter, 1)
    expect.equality(pressed.lines[6], "Enter: 1")
end

T["H09 recovered delayed submodule comes from the old revision"] = function()
    local root = make_root()
    setup(root, { targets = { demo_panel = { watch = false } } })
    local initial = target_status()
    local old_revision = initial.target.revision
    child.lua('_G.__old_ui_before = package.loaded["demo_panel.ui"]')

    local init_path = root .. "/lua/demo_panel/init.lua"
    local ui_path = root .. "/lua/demo_panel/ui.lua"
    local new_init = helpers.read_file(init_path)
    new_init = new_init:gsub('M.default_title = "Alpha"', 'M.default_title = "Gamma"')
    new_init = inject_setup_failure(new_init, '  error("v2 setup failure")')
    helpers.write_file(init_path, new_init)
    helpers.write_file(
        ui_path,
        'local M = {}\nfunction M.format_counter(n) return "Clicks: " .. tostring(n) end\n'
            .. 'function M.revision_label() return "ui-v2" end\nreturn M\n'
    )
    expect.equality(helpers.read_file(ui_path):find("Clicks:", 1, true) ~= nil, true)

    local reload_result = child.lua([[
    local cockpit = require("nvim-pilot.cockpit")
    local run_id, record = cockpit.reload("demo_panel")
    return { run_id = run_id, status = record and record.status }
  ]])
    expect.equality(reload_result.status, "recovered")
    local after = target_status()
    expect.equality(after.target.revision, old_revision)
    expect.equality(after.target.state, "active")
    expect.equality(child.lua_get('rawequal(package.loaded["demo_panel.ui"], _G.__old_ui_before)'), true)
    expect.equality(child.lua_get('package.loaded["demo_panel.ui"].revision_label()'), "ui-v1")
    expect.equality(child.lua_get('package.loaded["demo_panel.ui"].format_counter(7)'), "Enter: 7")
    expect.equality(demo_state().lines[1], "Title: Alpha")
    press_enter()
    local pressed = demo_state()
    expect.equality(pressed.snapshot.counter, 1)
    expect.equality(pressed.lines[6], "Enter: 1")
end

T["H10 H01, H03 and H09 hold with vim.loader enabled and disabled"] = function()
    for _, loader_enabled in ipairs({ true, false }) do
        local local_child = MiniTest.new_child_neovim()
        local root = helpers.copy_fixture("demo_panel")
        roots[#roots + 1] = root
        local ok, err = pcall(function()
            local_child.start({ "-u", "tests/cockpit/minimal_init.lua" })
            local_child.lua("vim.loader.enable(" .. tostring(loader_enabled) .. ")")
            helpers.setup_child(local_child, root, helpers.setup_opts(root, { reload = { debounce_ms = 20 } }))
            local initial = local_child.lua_get('__api.target_status("demo_panel")')
            local old_run = initial.target.last_run_id
            local old_gen = initial.target.generation

            -- H01
            local_child.lua_get(
                ("__api.replace_and_save(%s, %s, %s)"):format(
                    vim.inspect("lua/demo_panel/init.lua"),
                    vim.inspect('M.default_title = "Alpha"'),
                    vim.inspect('M.default_title = "Beta"')
                )
            )
            local waited =
                local_child.lua_get(("__api.wait_run_after(%s, %d, 3000)"):format(vim.inspect("demo_panel"), old_run))
            expect.equality(waited.status, "ok")
            expect.equality(local_child.lua_get("__api.demo_state().lines[1]"), "Title: Beta")

            -- H03
            local content = helpers.read_file(root .. "/lua/demo_panel/init.lua")
            content = inject_setup_failure(
                content,
                '  scope:buffer({ scratch = true, filetype = "half_setup" })\n' .. '  error("half setup boom")'
            )
            local_child.lua_get(
                ("__api.write_via_buffer(%s, %s)"):format(vim.inspect("lua/demo_panel/init.lua"), vim.inspect(content))
            )
            local recovered = local_child.lua_get(
                ("__api.wait_run_after(%s, %d, 3000)"):format(vim.inspect("demo_panel"), waited.target.last_run_id)
            )
            expect.equality(recovered.status, "recovered")
            expect.equality(local_child.lua_get("__api.demo_state().lines[1]"), "Title: Beta")
            expect.equality(recovered.target.generation, old_gen + 3)

            -- H09: old delayed submodule after recovery
            local ui_path = root .. "/lua/demo_panel/ui.lua"
            local init_path = root .. "/lua/demo_panel/init.lua"
            local new_init = inject_setup_failure(
                helpers.read_file(init_path):gsub('M.default_title = "Beta"', 'M.default_title = "Gamma"'),
                '  error("h10 setup failure")'
            )
            helpers.write_file(init_path, new_init)
            helpers.write_file(
                ui_path,
                'local M = {}\nfunction M.format_counter(n) return "Clicks: " .. tostring(n) end\n'
                    .. 'function M.revision_label() return "ui-v2" end\nreturn M\n'
            )
            local manual = local_child.lua([[
        local cockpit = require("nvim-pilot.cockpit")
        local run_id, record = cockpit.reload("demo_panel")
        __api.press_enter()
        return {
          status = record and record.status,
          lines = __api.demo_state().lines,
          counter_line = package.loaded["demo_panel.ui"].format_counter(1),
        }
      ]])
            expect.equality(manual.status, "recovered")
            expect.equality(manual.lines[1], "Title: Beta")
            expect.equality(manual.counter_line, "Enter: 1")
            expect.equality(manual.lines[6], "Enter: 1")
        end)
        local_child.stop()
        expect.equality(local_child.is_running(), false)
        if not ok then
            error(("H10 failed for loader_enabled=%s: %s"):format(tostring(loader_enabled), tostring(err)), 0)
        end
    end
end

local function write_raw(root, rel, content)
    local handle = assert(io.open(root .. "/" .. rel, "wb"))
    handle:write(content)
    handle:close()
end

local function manual_reload_lua(name)
    return "(function()\n"
        .. table.concat({
            "local c = require('nvim-pilot.cockpit')",
            ("local id, res = c.reload(%q)"):format(name or "demo_panel"),
            "if not id then return { status = 'rejected', reason = tostring(res) } end",
            "return require('nvim-pilot.cockpit.runs').get(id)",
        }, "\n")
        .. "\nend)()"
end

T["AD3 continuous failures keep fixed B snapshot resources and revision then C lands"] = function()
    local root = make_root()
    setup(root)
    replace_save("lua/demo_panel/init.lua", 'M.default_title = "Alpha"', 'M.default_title = "B"')
    local b_wait = wait_run(1)
    expect.equality(b_wait.run.status, "ok")
    press_enter()
    local fixed_b = demo_state().snapshot
    expect.equality(fixed_b.title, "B")
    expect.equality(fixed_b.counter, 1)
    local b_status = target_status().target
    local b_gen = b_status.generation
    local b_rev = b_status.revision
    local b_win = demo_state().win
    local ui_original = helpers.read_file(root .. "/lua/demo_panel/ui.lua")
    local b_source = helpers.read_file(root .. "/lua/demo_panel/init.lua")

    -- 1. Syntax error: precheck_failed, exact old generation and B state.
    write_raw(root, "lua/demo_panel/init.lua", "local broken = (\n")
    local r1 = child.lua_get(manual_reload_lua())
    expect.equality(r1.status, "precheck_failed")
    expect.equality(target_status().target.generation, b_gen)
    expect.equality(target_status().target.revision, b_rev)
    expect.equality(demo_state().snapshot, fixed_b)

    -- 2. Candidate registers extra resource after window/map then throws.
    local ui_v2 = ui_original:gsub('"ui%-v1"', '"ui-v2"')
    write_raw(root, "lua/demo_panel/ui.lua", ui_v2)
    local marker = "  state.ticks = 0\n  render(runtime)"
    local partial = b_source:gsub(
        vim.pesc(marker),
        "  scope:register('custom', 'partial_extra', function() end)\n  error('candidate partial boom')\n" .. marker,
        1
    )
    -- plain replacement to avoid gsub percent edge cases
    local idx = b_source:find(marker, 1, true)
    partial = b_source:sub(1, idx - 1)
        .. "  scope:register('custom', 'partial_extra', function() end)\n  error('candidate partial boom')\n"
        .. b_source:sub(idx)
    write_raw(root, "lua/demo_panel/init.lua", partial)
    local r2 = child.lua_get(manual_reload_lua())
    expect.equality(r2.status, "recovered")
    expect.equality(r2.revision, b_rev)
    local after_rec1 = target_status().target
    expect.equality(after_rec1.generation > b_gen, true)
    expect.equality(after_rec1.revision, b_rev)
    expect.equality(demo_state().snapshot, fixed_b)
    local res1 = child.lua_get("require('nvim-pilot.cockpit.resources').snapshot('demo_panel')")
    expect.equality(res1.old_generation_active, false)
    expect.equality(res1.generation, after_rec1.generation)
    for _, item in ipairs(res1.active) do
        expect.equality(item.id ~= "partial_extra", true)
    end
    expect.equality(child.lua_get("require('demo_panel.ui').revision_label()"), "ui-v1")

    -- 3. Health rejection on candidate: another recovery generation with fixed B.
    local health_bad = b_source:gsub(
        "return M",
        'M.default_title = "C-health"\nM.health = function() return { ok = false } end\nreturn M',
        1
    )
    write_raw(root, "lua/demo_panel/init.lua", health_bad)
    local r3 = child.lua_get(manual_reload_lua())
    expect.equality(r3.status, "recovered")
    expect.equality(r3.revision, b_rev)
    local after_rec2 = target_status().target
    expect.equality(after_rec2.generation > after_rec1.generation, true)
    expect.equality(demo_state().snapshot, fixed_b)

    -- 4. Valid C: fresh generation, only C resources and new ui revision.
    local c_source = b_source:gsub('M.default_title = "B"', 'M.default_title = "C"', 1)
    write_raw(root, "lua/demo_panel/init.lua", c_source)
    local r4 = child.lua_get([[(function()
        _G.__ad3_stale_hits = 0
        local scope = require('nvim-pilot.cockpit.targets').get('demo_panel').instance.scope
        scope:schedule(function() _G.__ad3_stale_hits = _G.__ad3_stale_hits + 1 end)
        local id = require('nvim-pilot.cockpit').reload('demo_panel')
        return require('nvim-pilot.cockpit.runs').get(id)
    end)()]])
    expect.equality(r4.status, "ok")
    expect.equality(target_status().target.generation > after_rec2.generation, true)
    expect.equality(target_status().target.revision ~= b_rev, true)
    local after_c = demo_state().snapshot
    expect.equality(after_c.title, "C")
    expect.equality(after_c.counter, fixed_b.counter)
    expect.equality(after_c.items, fixed_b.items)
    local res_c = child.lua_get("require('nvim-pilot.cockpit.resources').snapshot('demo_panel')")
    expect.equality(res_c.old_generation_active, false)
    vim.wait(60)
    expect.equality(child.lua_get("_G.__ad3_stale_hits"), 0)
    expect.equality(child.lua_get(("vim.api.nvim_win_is_valid(%d)"):format(b_win)), false)
end

local function restore_fixture_and_reload(root)
    local base =
        helpers.read_file(helpers.project_root() .. "/tests/cockpit/fixtures/demo_panel/lua/demo_panel/init.lua")
    write_raw(root, "lua/demo_panel/init.lua", base)
    local r = child.lua_get(manual_reload_lua())
    return r.status == "ok"
end

for _, mode in ipairs({ "nil", "false", "empty", "cycle", "throws" }) do
    T["AD3 snapshot return mode " .. mode .. " verify and next reload consistency"] = function()
        local root = make_root()
        setup(root)
        local body_by_mode = {
            ["nil"] = "return nil",
            ["false"] = "return false",
            empty = "return {}",
            cycle = "local t = {}; t.self = t; return t",
            throws = "error('snapshot exploded')",
        }
        local src = helpers.read_file(root .. "/lua/demo_panel/init.lua")
        local start_idx, end_idx = src:find("function M.snapshot()%s*.-\nend\n", 1)
        expect.equality(start_idx ~= nil, true)
        local replaced = src:sub(1, start_idx - 1)
            .. "function M.snapshot()\n  "
            .. body_by_mode[mode]
            .. "\nend\n"
            .. src:sub(end_idx + 1)
        write_raw(root, "lua/demo_panel/init.lua", replaced)
        local run1 = child.lua_get(manual_reload_lua())
        if mode == "empty" then
            expect.equality(run1.status, "ok")
            write_raw(
                root,
                "lua/demo_panel/init.lua",
                src:gsub('M.default_title = "Alpha"', 'M.default_title = "EmptyNext"', 1)
            )
            local run2 = child.lua_get(manual_reload_lua())
            expect.equality(run2.status, "ok")
        elseif mode == "nil" or mode == "false" then
            expect.equality(run1.status, "recovered")
            local fixed_title = src:gsub('M.default_title = "Alpha"', 'M.default_title = "AfterFixed"', 1)
            write_raw(root, "lua/demo_panel/init.lua", fixed_title)
            local run2 = child.lua_get(manual_reload_lua())
            expect.equality(run2.status, "ok")
            expect.equality(target_status().target.auto_reload_disabled, false)
            expect.equality(target_status().target.state, "active")
            local title = child.lua_get("require('demo_panel').snapshot().title")
            expect.equality(title, "AfterFixed")
        else
            expect.equality(run1.status, "recovered")
            local ok_next = restore_fixture_and_reload(root)
            expect.equality(ok_next, true)
        end
    end
end

T["AD3 old snapshot throwing before unload never releases old generation"] = function()
    local root = make_root()
    setup(root)
    local before = target_status().target
    child.lua([[
    local m = require('demo_panel')
    local orig = m.snapshot
    m.snapshot = function() error('old snapshot boom') end
    _G.__orig_snap = orig
  ]])
    local src = helpers.read_file(root .. "/lua/demo_panel/init.lua")
    write_raw(
        root,
        "lua/demo_panel/init.lua",
        src:gsub('M.default_title = "Alpha"', 'M.default_title = "NeverLoaded"', 1)
    )
    local run = child.lua_get(manual_reload_lua())
    expect.equality(run.status, "precheck_failed")
    expect.equality(run.reason_code, "snapshot_failed")
    local after = target_status().target
    expect.equality(after.generation, before.generation)
    expect.equality(after.revision, before.revision)
    -- Old keymap/press still works (old scope not frozen or deactivated).
    local lines = press_enter()
    local found_counter = false
    for _, line in ipairs(lines) do
        if line:find("1", 1, true) and (line:find("Enter", 1, true) or line:find("Clicks", 1, true)) then
            found_counter = true
        end
    end
    expect.equality(found_counter, true)
    expect.equality(child.lua_get("_G.__orig_snap ~= nil"), true)
end

for _, loader_state in ipairs({ false, true }) do
    T["AD3 failing release triggers restart_required stops watch loader=" .. tostring(loader_state)] = function()
        local root = make_root()
        vim.loader.enable(loader_state)
        local ok_run, err = pcall(function()
            setup(root)
            local side_buf = child.lua_get(
                "(function() local b = vim.api.nvim_create_buf(true, true); vim.api.nvim_buf_set_lines(b, 0, -1, false, {'side'}); return b end)()"
            )
            local before = target_status().target
            child.lua([[
        local scope = require('nvim-pilot.cockpit.targets').get('demo_panel').instance.scope
        scope:register('custom', 'must_still_release', function() _G.__other_released = (_G.__other_released or 0) + 1 end)
        scope:register('custom', 'always_fails', function() error('release exploded') end)
      ]])
            local src = helpers.read_file(root .. "/lua/demo_panel/init.lua")
            write_raw(
                root,
                "lua/demo_panel/init.lua",
                src:gsub('M.default_title = "Alpha"', 'M.default_title = "RelFail"', 1)
            )
            local run = child.lua_get(manual_reload_lua())
            expect.equality(run.status, "restart_required")
            expect.equality(run.reason_code, "cleanup_failed")
            expect.equality(child.lua_get("_G.__other_released"), 1)
            local after = target_status().target
            expect.equality(after.state, "restart_required")
            expect.equality(after.auto_reload_disabled, true)
            local auto_ok, auto_err = child.lua_get(
                "(function() local r, e = require('nvim-pilot.cockpit.reload').request('demo_panel', 'auto', {}); return { r = r, e = e } end)()"
            )
            expect.equality(auto_ok.r, nil)
            expect.equality(auto_ok.e, "watch_off")
            expect.equality(child.lua_get(("vim.api.nvim_buf_is_valid(%d)"):format(side_buf)), true)
            local found_side = child.lua_get(("vim.api.nvim_buf_get_lines(%d, 0, -1, false)[1]"):format(side_buf))
            expect.equality(found_side, "side")
            expect.equality(before.auto_reload_disabled, false)
            local _ = auto_err
        end)
        vim.loader.enable(false)
        if not ok_run then
            error(err, 0)
        end
    end
end

T["AD3 rendered basic managed template restores items on recovery generation"] = function()
    local root = vim.fn.tempname()
    roots[#roots + 1] = root
    vim.fn.mkdir(root .. "/lua/adv_tpl", "p")
    local template_path = helpers.project_root()
        .. "/forge/src/nvim_forge/templates/basic/files/managed/lua_managed.lua.j2"
    local raw = helpers.read_file(template_path)
    local rendered = raw:gsub("{{ project_name }}", "adv_tpl")
    write_raw(root, "lua/adv_tpl/managed.lua", rendered)

    local opts = helpers.setup_opts(root, {
        targets = {
            demo_panel = {
                root = root,
                entry = "adv_tpl.managed",
                modules = { "adv_tpl.managed" },
                mode = "managed",
                watch = false,
            },
        },
    })
    helpers.setup_child(child, root, opts)
    -- Select item 2 and establish B title from source.
    child.lua_get([[(function()
    local m = require('adv_tpl.managed')
    m.state.selected = 2
    return m.snapshot()
  end)()]])
    local b_text = rendered:gsub('"adv_tpl"', '"TplB"')
    write_raw(root, "lua/adv_tpl/managed.lua", b_text)
    local rb = child.lua_get(
        "(function() local c = require('nvim-pilot.cockpit'); local id = c.reload('demo_panel'); return require('nvim-pilot.cockpit.runs').get(id) end)()"
    )
    expect.equality(rb.status, "ok")
    local b_snap = child.lua_get("require('adv_tpl.managed').snapshot()")
    expect.equality(b_snap.title, "TplB")
    expect.equality(b_snap.selected, 2)
    expect.equality(b_snap.items, { "One", "Two", "Three" })
    local b_gen = target_status().target.generation

    -- Candidate fails in setup -> recovery reuses the old module table whose
    -- teardown release callbacks already set M.state.items = {}.
    local idx = b_text:find("  M.state.ready = true", 1, true)
    local broken = b_text:sub(1, idx + #"  M.state.ready = true")
        .. "\n  error('candidate fail after state')\n"
        .. b_text:sub(idx + #"  M.state.ready = true" + 1)
    write_raw(root, "lua/adv_tpl/managed.lua", broken)
    local rr = child.lua_get(manual_reload_lua())
    expect.equality(rr.status, "recovered")
    expect.equality(target_status().target.generation > b_gen, true)
    local snap = child.lua_get("require('adv_tpl.managed').snapshot()")
    -- Contract AE2: recovery restores B's full business snapshot including items.
    expect.equality(snap.ready, true)
    expect.equality(snap.title, "TplB")
    expect.equality(snap.selected, 2)
    expect.equality(snap.items, { "One", "Two", "Three" })
    expect.equality(snap.resources, 3)

    -- Fixing disk file and submitting a new revision reloads a fresh module table with items intact.
    write_raw(root, "lua/adv_tpl/managed.lua", b_text:gsub('"TplB"', '"TplC"'))
    local rc = child.lua_get(manual_reload_lua())
    expect.equality(rc.status, "ok")
    local snap_c = child.lua_get("require('adv_tpl.managed').snapshot()")
    expect.equality(snap_c.items, { "One", "Two", "Three" })
    expect.equality(snap_c.title, "TplC")
end

T["AD3 recovery under vim.loader on and off serves old cache revision"] = function()
    for _, loader_on in ipairs({ false, true }) do
        vim.loader.enable(loader_on)
        local root = make_root()
        setup(root)
        local b_src = helpers.read_file(root .. "/lua/demo_panel/init.lua")
        write_raw(
            root,
            "lua/demo_panel/init.lua",
            b_src:gsub('M.default_title = "Alpha"', 'M.default_title = "LoaderB"', 1)
        )
        local rb = child.lua_get(manual_reload_lua())
        expect.equality(rb.status, "ok")
        local rev_b = target_status().target.revision
        local bad = b_src:gsub("return M", "M.setup = function() error('loader probe fail') end\nreturn M", 1)
        bad = bad:gsub('M.default_title = "Alpha"', 'M.default_title = "LoaderBad"', 1)
        write_raw(root, "lua/demo_panel/init.lua", bad)
        local r_bad = child.lua_get(manual_reload_lua())
        expect.equality(r_bad.status, "recovered")
        expect.equality(target_status().target.revision, rev_b)
        expect.equality(demo_state().snapshot.title, "LoaderB")
        vim.loader.enable(false)
        child.stop()
        child.start({ "-u", "tests/cockpit/minimal_init.lua" })
        -- Reuse a fresh root after restarting child so pre_case state stays clean.
        roots[#roots + 1] = root
    end
end

local function u7_manual_reload_info()
    return child.lua_get([[(function()
        local c = require('nvim-pilot.cockpit')
        local runs = require('nvim-pilot.cockpit.runs')
        local id, err = c.reload('demo_panel')
        if not id then return { error = tostring(err) } end
        return { run_id = id, run = runs.get(id), probe = runs.probe(id, { target = 'demo_panel' }) }
    end)()]])
end

T["U7 verify snapshot is frozen once and survives later commits without resampling"] = function()
    local root = make_root()
    setup(root)
    child.lua("require('nvim-pilot.cockpit').watch('demo_panel', false)")

    local ra = u7_manual_reload_info()
    expect.equality(ra.error, nil)
    expect.equality(ra.run.status, "ok")
    expect.equality(ra.run.business_probe, nil)
    expect.equality(ra.run.has_business_evidence, true)
    expect.equality(ra.probe.available, true)
    expect.equality(ra.probe.ok, true)
    local frozen_title = ra.probe.snapshot.title
    local a_id = ra.run_id

    local reads = child.lua_get([[(function()
        local runs = require('nvim-pilot.cockpit.runs')
        local m = require('demo_panel')
        local orig = m.snapshot
        _G.__u7_calls = 0
        m.snapshot = function() _G.__u7_calls = _G.__u7_calls + 1; return orig() end
        local expected_title = ]] .. string.format("%q", frozen_title) .. [[
        local same = true
        for _ = 1, 3 do
            local p = runs.probe(]] .. tostring(a_id) .. [[, { target = 'demo_panel' })
            if p.snapshot.title ~= expected_title then same = false end
            runs.get(]] .. tostring(a_id) .. [[)
        end
        local p_mut = runs.probe(]] .. tostring(a_id) .. [[, { target = 'demo_panel' })
        p_mut.snapshot.title = 'MUTATED'
        local still = runs.probe(]] .. tostring(a_id) .. [[, { target = 'demo_panel' }).snapshot.title
        m.snapshot = orig
        return { calls = _G.__u7_calls, same = same, after_mut = still }
    end)()]])
    expect.equality(reads.calls, 0)
    expect.equality(reads.same, true)
    expect.equality(reads.after_mut, frozen_title)

    local content = helpers.read_file(root .. "/lua/demo_panel/init.lua")
    content = content:gsub('M.default_title = "Alpha"', 'M.default_title = "U7-B-Title"', 1)
    write_raw(root, "lua/demo_panel/init.lua", content)
    local rb = u7_manual_reload_info()
    expect.equality(rb.error, nil)
    expect.equality(rb.run.status, "ok")
    expect.equality(rb.probe.snapshot.title, "U7-B-Title")
    expect.equality(rb.run_id ~= a_id, true)

    local a_again = child.lua_get(
        ("require('nvim-pilot.cockpit.runs').probe(%d, { target = 'demo_panel' }).snapshot.title"):format(a_id)
    )
    expect.equality(a_again, frozen_title)
    local mismatch_reason =
        child.lua_get(("require('nvim-pilot.cockpit.runs').probe(%d, { target = 'other' }).reason"):format(a_id))
    expect.equality(mismatch_reason, "target_mismatch")
end

T["U7 health failure after verify never records a passing business probe"] = function()
    local root = make_root()
    setup(root)
    child.lua("require('nvim-pilot.cockpit').watch('demo_panel', false)")

    local good = u7_manual_reload_info()
    expect.equality(good.error, nil)
    expect.equality(good.probe.available, true)

    local content = helpers.read_file(root .. "/lua/demo_panel/init.lua")
    content = content:gsub('M.default_title = "Alpha"', 'M.default_title = "U7-Health-Bad"', 1)
    content =
        content:gsub("return M", 'M.health = function() return { ok = false, reason = "u7-forced" } end\nreturn M', 1)
    write_raw(root, "lua/demo_panel/init.lua", content)
    local bad = u7_manual_reload_info()
    expect.equality(bad.error, nil)
    expect.equality(bad.run.status ~= "ok", true)
    expect.equality(bad.run.has_business_evidence, false)
    expect.equality(bad.probe.available, false)
    expect.equality(bad.probe.ok, false)
    expect.equality(bad.probe.reason:sub(1, 11), "run_status_")

    local good_still = child.lua_get(
        ("require('nvim-pilot.cockpit.runs').probe(%d, { target = 'demo_panel' }).available"):format(good.run_id)
    )
    expect.equality(good_still, true)
end

return T
