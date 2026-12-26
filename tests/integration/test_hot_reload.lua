local MiniTest = require("mini.test")
local expect = MiniTest.expect
local helpers = require("tests.helpers.cockpit")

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
  return child.lua_get(
    ("__api.write_via_buffer(%s, %s)"):format(vim.inspect(rel), vim.inspect(content))
  )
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
  return child.lua_get(
    ("__api.target_status(%s)"):format(vim.inspect(name or "demo_panel"))
  )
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
      child.start({ "-u", "tests/minimal_init.lua" })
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
  local resources = child.lua_get('require("nvim_cockpit").resources.snapshot("demo_panel")')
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

  replace_save(
    "lua/demo_panel/init.lua",
    'M.default_title = "Alpha"',
    'M.default_title = = "Alpha"'
  )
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

  local events = child.lua_get(
    'require("nvim_cockpit").events.query({ kind = "reload.precheck_failed" })'
  )
  expect.equality(#events.events, 1)
  expect.equality(events.events[1].level, "error")
  expect.equality(events.events[1].details.path, "lua/demo_panel/init.lua")

  replace_save(
    "lua/demo_panel/init.lua",
    'M.default_title = = "Alpha"',
    'M.default_title = "Beta"'
  )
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
  local resources = child.lua_get('require("nvim_cockpit").resources.snapshot("demo_panel")')
  expect.equality(resources.total, 3)
  expect.equality(resources.active_generations, { old_generation + 2 })
end

T["H03 old health failure reports restart_required instead of recovered"] = function()
  local root = make_root()
  setup(root)
  local initial = target_status()
  child.lua(
    'require("demo_panel").health = function() return { ok = false, reason = "forced" } end'
  )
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
  local runs_before = child.lua_get('require("nvim_cockpit").runs.count()')
  local last_run = failed.target.last_run_id

  -- Further saves must not trigger an automatic reload loop.
  child.lua([[
    __api.append_and_save("lua/demo_panel/init.lua", "-- another save\n")
  ]])
  child.lua_get("vim.wait(400)")
  local after = target_status()
  expect.equality(after.target.last_run_id, last_run)
  expect.equality(child.lua_get('require("nvim_cockpit").runs.count()'), runs_before)
end

T["H05 prefix sibling, escaping symlink and other plugin files do not reload"] = function()
  local root = make_root()
  setup(root)
  local initial = target_status()
  local old_run = initial.target.last_run_id
  local runs_before = child.lua_get('require("nvim_cockpit").runs.count()')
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
  local ok_link, link_err = vim.uv.fs_symlink(outside .. "/ui.lua", ui_path)
  expect.equality(link_err, nil)
  child.lua_get(
    ("__api.write_abs_and_save(%s, %s)"):format(
      vim.inspect(ui_path),
      vim.inspect(ui_content .. "-- escaped\n")
    )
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
  expect.equality(child.lua_get('require("nvim_cockpit").runs.count()'), runs_before)
  expect.equality(child.lua_get("rawequal(package.loaded.other_plugin, _G.__other_ref)"), true)
  expect.equality(
    child.lua_get("rawequal(package.loaded['demo_panel.ui'], _G.__ui_ref)"),
    true
  )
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
    '  scope:schedule(function()\n'
      .. '    scope:buffer({ scratch = true, filetype = "g2_stale" })\n'
      .. '  end)\n'
      .. '  error("g2 setup failure")'
  )
  helpers.write_file(root .. "/lua/demo_panel/init.lua", content)

  local result = child.lua([[
    local old_mod = require("demo_panel")
    local queued_async = old_mod.queue_async("G1_ASYNC_STALE")
    local queued_timer = old_mod.queue_timer("G1_TIMER_STALE")
    local cockpit = require("nvim_cockpit")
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
    local events = require("nvim_cockpit").events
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
  local duplicate = child.lua(
    ([[
      local ok, err = pcall(require("nvim_cockpit").setup, {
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
    ]]):format(
      vim.inspect(helpers.setup_opts(root).targets.demo_panel),
      vim.inspect(root2)
    )
  )
  expect.equality(duplicate.ok, false)
  expect.equality(duplicate.err:find("assigned to both targets", 1, true) ~= nil, true)
  expect.equality(child.lua_get("rawequal(package.loaded.demo_panel, _G.__old_demo)"), true)
  expect.equality(
    child.lua_get("rawequal(package.loaded.unrelated_module, _G.__unrelated)"),
    true
  )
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
  local result = child.lua(
    ([[
      local shadow = function() return { shadow = true } end
      package.preload["demo_panel"] = shadow
      _G.__shadow = shadow
      _G.__unrelated = { marker = "keep" }
      package.loaded["unrelated_module"] = _G.__unrelated
      local ok, err = pcall(require("nvim_cockpit").setup, %s)
      return {
        ok = ok,
        err = tostring(err),
        preload_same = rawequal(package.preload["demo_panel"], _G.__shadow),
        unrelated_same = rawequal(package.loaded.unrelated_module, _G.__unrelated),
        demo_loaded = package.loaded["demo_panel"] ~= nil,
        autocmds = #vim.api.nvim_get_autocmds({ event = "BufWritePost", pattern = "*.lua" }),
      }
    ]]):format(vim.inspect(helpers.setup_opts(root)))
  )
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
  local result = child.lua(
    ([[
      vim.opt.runtimepath:prepend(%s)
      _G.__unrelated = { marker = "keep" }
      package.loaded["unrelated_module"] = _G.__unrelated
      local ok, err = pcall(require("nvim_cockpit").setup, %s)
      return {
        ok = ok,
        err = tostring(err),
        unrelated_same = rawequal(package.loaded.unrelated_module, _G.__unrelated),
        demo_loaded = package.loaded["demo_panel"] ~= nil,
        autocmds = #vim.api.nvim_get_autocmds({ event = "BufWritePost", pattern = "*.lua" }),
      }
    ]]):format(vim.inspect(shadow_root), vim.inspect(helpers.setup_opts(root)))
  )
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
  local ui_path = root .. "/lua/demo_panel/ui.lua"
  local new_init = helpers
    .read_file(init_path)
    :gsub('M.default_title = "Alpha"', 'M.default_title = "Beta"')
  helpers.write_file(init_path, new_init)
  write_save("lua/demo_panel/ui.lua", 'error("ui top-level failure")\n')

  local recovered = wait_run(old_run)
  expect.equality(recovered.status, "recovered")
  expect.equality(recovered.run.status, "recovered")
  expect.equality(recovered.target.generation, old_generation + 2)
  expect.equality(recovered.target.revision, old_revision)
  expect.equality(
    child.lua_get("rawequal(package.loaded.demo_panel, _G.__old_init)"),
    true
  )
  expect.equality(
    child.lua_get("rawequal(package.loaded['demo_panel.ui'], _G.__old_ui)"),
    true
  )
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
    local cockpit = require("nvim_cockpit")
    local run_id, record = cockpit.reload("demo_panel")
    return { run_id = run_id, status = record and record.status }
  ]])
  expect.equality(reload_result.status, "recovered")
  local after = target_status()
  expect.equality(after.target.revision, old_revision)
  expect.equality(after.target.state, "active")
  expect.equality(
    child.lua_get('rawequal(package.loaded["demo_panel.ui"], _G.__old_ui_before)'),
    true
  )
  expect.equality(
    child.lua_get('package.loaded["demo_panel.ui"].revision_label()'),
    "ui-v1"
  )
  expect.equality(
    child.lua_get('package.loaded["demo_panel.ui"].format_counter(7)'),
    "Enter: 7"
  )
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
      local_child.start({ "-u", "tests/minimal_init.lua" })
      local_child.lua("vim.loader.enable(" .. tostring(loader_enabled) .. ")")
      helpers.setup_child(
        local_child,
        root,
        helpers.setup_opts(root, { reload = { debounce_ms = 20 } })
      )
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
      local waited = local_child.lua_get(
        ("__api.wait_run_after(%s, %d, 3000)"):format(
          vim.inspect("demo_panel"),
          old_run
        )
      )
      expect.equality(waited.status, "ok")
      expect.equality(local_child.lua_get("__api.demo_state().lines[1]"), "Title: Beta")

      -- H03
      local content = helpers.read_file(root .. "/lua/demo_panel/init.lua")
      content = inject_setup_failure(
        content,
        '  scope:buffer({ scratch = true, filetype = "half_setup" })\n'
          .. '  error("half setup boom")'
      )
      local_child.lua_get(
        ("__api.write_via_buffer(%s, %s)"):format(
          vim.inspect("lua/demo_panel/init.lua"),
          vim.inspect(content)
        )
      )
      local recovered = local_child.lua_get(
        ("__api.wait_run_after(%s, %d, 3000)"):format(
          vim.inspect("demo_panel"),
          waited.target.last_run_id
        )
      )
      expect.equality(recovered.status, "recovered")
      expect.equality(
        local_child.lua_get("__api.demo_state().lines[1]"),
        "Title: Beta"
      )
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
        local cockpit = require("nvim_cockpit")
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

return T
