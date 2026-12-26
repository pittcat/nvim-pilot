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

local function setup(root, extra, api)
  local target_child = api or child
  return helpers.setup_child(target_child, root, helpers.setup_opts(root, extra))
end

local function replace_save(rel, search, replacement)
  return child.lua_get(
    ("__api.replace_and_save(%s, %s, %s)"):format(
      vim.inspect(rel),
      vim.inspect(search),
      vim.inspect(replacement)
    )
  )
end

local function wait_run(previous_run_id, api)
  local target_child = api or child
  return target_child.lua_get(
    ("__api.wait_run_after(%s, %d, %d)"):format(
      vim.inspect("demo_panel"),
      previous_run_id or 0,
      3000
    )
  )
end

local function target_status(api)
  local target_child = api or child
  return target_child.lua_get('__api.target_status("demo_panel")')
end

local function demo_state(api)
  local target_child = api or child
  return target_child.lua_get("__api.demo_state()")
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

T["C01 invalid config and listener preparation failure keep old listener and config"] = function()
  local root = make_root()
  setup(root)
  local initial = target_status()
  expect.equality(initial.target.state, "active")
  local old_run = initial.target.last_run_id
  local config_before = child.lua_get("require('nvim-pilot.cockpit').config")

  local invalid = child.lua(([[
      local ok, err = pcall(require("nvim-pilot.cockpit").setup, {
        targets = {
          demo_panel = {
            root = %s,
            entry = "demo_panel",
            modules = { "demo_panel" },
            mode = "managed",
            watch = true,
          },
        },
      })
      return { ok = ok, err = tostring(err) }
    ]]):format(vim.inspect(root .. "/does-not-exist")))
  expect.equality(invalid.ok, false)
  expect.equality(invalid.err:find("root directory does not exist", 1, true) ~= nil, true)
  expect.equality(child.lua_get("require('nvim-pilot.cockpit').config"), config_before)
  expect.equality(target_status().target.last_run_id, old_run)
  expect.equality(demo_state().lines[1], "Title: Alpha")

  local prepare_failure = child.lua(([[
      local baseline_autocmds = #vim.api.nvim_get_autocmds({})
      local original = vim.api.nvim_create_autocmd
      local fired = false
      vim.api.nvim_create_autocmd = function(event, opts)
        if not fired and opts and opts.desc and opts.desc:find("nvim-cockpit watch", 1, true) then
          fired = true
          error("injected listener preparation failure")
        end
        return original(event, opts)
      end
      local ok, err = pcall(require("nvim-pilot.cockpit").setup, %s)
      vim.api.nvim_create_autocmd = original
      return {
        ok = ok,
        err = tostring(err),
        autocmds = #vim.api.nvim_get_autocmds({}),
        baseline_autocmds = baseline_autocmds,
        watch_listeners = #vim.api.nvim_get_autocmds({ event = "BufWritePost", pattern = "*.lua" }),
      }
    ]]):format(vim.inspect(helpers.setup_opts(root, { reload = { debounce_ms = 11 } }))))
  expect.equality(prepare_failure.ok, false)
  expect.equality(
    prepare_failure.err:find("injected listener preparation failure", 1, true) ~= nil,
    true
  )
  expect.equality(prepare_failure.autocmds, prepare_failure.baseline_autocmds)
  expect.equality(prepare_failure.watch_listeners, 1)
  local config_after = child.lua_get("require('nvim-pilot.cockpit').config")
  expect.equality(config_after.reload.debounce_ms, 30)

  replace_save("lua/demo_panel/init.lua", 'M.default_title = "Alpha"', 'M.default_title = "Beta"')
  local waited = wait_run(old_run)
  expect.equality(waited.status, "ok")
  expect.equality(demo_state().lines[1], "Title: Beta")
  local resources = child.lua_get('require("nvim-pilot.cockpit").resources.snapshot("demo_panel")')
  expect.equality(resources.total, 3)
end

T["C02 repeated setup, shutdown and re-enable 50 rounds leaves no residue"] = function()
  local root = make_root()
  helpers.install_child_api(child, root)
  local result = child.lua(([[
      local cockpit = require("nvim-pilot.cockpit")
      local resources = require("nvim-pilot.cockpit.resources")
      local api = __api
      local opts = %s
      local function watch_listeners()
        return #vim.api.nvim_get_autocmds({ event = "BufWritePost", pattern = "*.lua" })
      end
      local function demo_windows()
        local count = 0
        for _, win in ipairs(vim.api.nvim_list_wins()) do
          local buf = vim.api.nvim_win_get_buf(win)
          if vim.api.nvim_buf_is_valid(buf) and vim.bo[buf].filetype == "demo_panel" then
            count = count + 1
          end
        end
        return count
      end
      local baseline = {
        windows = #vim.api.nvim_list_wins(),
        buffers = #vim.api.nvim_list_bufs(),
        autocmds = #vim.api.nvim_get_autocmds({}),
      }
      local errors = {}
      cockpit.setup(opts)
      assert(watch_listeners() == 1, "setup did not create one listener")
      for round = 1, 50 do
        local ok, err = pcall(function()
          cockpit.setup(opts)
          cockpit.setup(opts)
          assert(watch_listeners() == 1, "duplicate listener after repeated setup")
          assert(resources.snapshot("demo_panel").total == 3, "unexpected active resources")
          assert(demo_windows() == 1, "expected one demo window")
          cockpit.shutdown()
          cockpit.shutdown()
          assert(watch_listeners() == 0, "listener remained after shutdown")
          assert(resources.snapshot("demo_panel").total == 0, "resources remained after shutdown")
          assert(demo_windows() == 0, "demo window remained after shutdown")
          assert(package.loaded["demo_panel"] == nil, "module cache remained after shutdown")
          local status1 = cockpit.status()
          local status2 = cockpit.status()
          assert(status1.shutdown == true and status2.shutdown == true, "shutdown flag lost")
          assert(watch_listeners() == 0, "status restarted listeners")
          assert(#vim.api.nvim_list_wins() == baseline.windows, "window count after shutdown")
          assert(#vim.api.nvim_list_bufs() == baseline.buffers, "buffer count after shutdown")
          assert(#vim.api.nvim_get_autocmds({}) == baseline.autocmds, "autocmd count after shutdown")
          cockpit.setup(opts)
          assert(watch_listeners() == 1, "listener missing after re-enable")
          assert(resources.snapshot("demo_panel").total == 3, "resources missing after re-enable")
          assert(demo_windows() == 1, "demo window missing after re-enable")
        end)
        if not ok then
          errors[#errors + 1] = "round " .. round .. ": " .. tostring(err)
          break
        end
      end
      cockpit.setup(opts)
      local final_status = cockpit.status()
      local final_target = final_status.targets.demo_panel
      return {
        errors = errors,
        generation = final_target.generation,
        resources = resources.snapshot("demo_panel").total,
        watch_listeners = watch_listeners(),
      }
    ]]):format(vim.inspect(helpers.setup_opts(root))))
  expect.equality(result.errors, {})
  expect.equality(result.watch_listeners, 1)
  expect.equality(result.resources, 3)
  expect.equality(result.generation >= 51, true)
end

T["E01 rapid saves debounce into one reload containing both paths"] = function()
  local root = make_root()
  helpers.install_child_api(child, root)
  local result = child.lua(([[
      local cockpit = require("nvim-pilot.cockpit")
      local api = __api
      api.install_fake_clock()
      cockpit.setup(%s)
      local initial = api.target_status("demo_panel")
      local old_run = initial.target.last_run_id
      local old_generation = initial.target.generation
      local files = { "lua/demo_panel/init.lua", "lua/demo_panel/ui.lua" }
      for index = 1, 10 do
        api.append_and_save(files[(index %% 2) + 1], "-- save " .. index .. "\n")
        api.clock_advance(10)
      end
      -- The last save happened at t=90; advancing 100ms reaches the debounce
      -- boundary, then 101ms more crosses it.
      api.clock_advance(100)
      api.clock_flush()
      local before_debounce = api.target_status("demo_panel")
      api.clock_advance(101)
      api.clock_flush()
      local after = api.target_status("demo_panel")
      return {
        old_run = old_run,
        old_generation = old_generation,
        before_run = before_debounce.target.last_run_id,
        after_run = after.target.last_run_id,
        after_status = after.run and after.run.status or nil,
        changed_paths = after.run and after.run.changed_paths or nil,
        generation = after.target.generation,
        runs_count = require("nvim-pilot.cockpit").runs.count(),
      }
    ]]):format(vim.inspect(helpers.setup_opts(root, { reload = { debounce_ms = 200 } }))))
  expect.equality(result.before_run, result.old_run)
  expect.equality(result.after_status, "ok")
  expect.equality(result.after_run, result.old_run + 1)
  expect.equality(result.runs_count, 2)
  expect.equality(result.changed_paths, {
    "lua/demo_panel/init.lua",
    "lua/demo_panel/ui.lua",
  })
  expect.equality(result.generation, result.old_generation + 1)
end

T["E02 saves during a running reload coalesce into one follow-up per target"] = function()
  local root_a = make_root()
  local root_b = vim.fn.tempname()
  roots[#roots + 1] = root_b
  vim.fn.mkdir(root_b .. "/lua/demo_b", "p")
  local copy_result =
    vim.fn.system({ "cp", "-R", root_a .. "/lua/demo_panel/.", root_b .. "/lua/demo_b/" })
  if vim.v.shell_error ~= 0 then
    error("failed to copy demo_b fixture: " .. tostring(copy_result))
  end
  for _, rel in ipairs({ "init.lua", "ui.lua" }) do
    local path = root_b .. "/lua/demo_b/" .. rel
    local content = helpers.read_file(path):gsub("demo_panel", "demo_b")
    helpers.write_file(path, content)
  end
  helpers.install_child_api(child, root_a)
  local opts = {
    targets = {
      demo_a = {
        root = root_a,
        entry = "demo_panel",
        modules = { "demo_panel", "demo_panel.ui" },
        mode = "managed",
        watch = true,
      },
      demo_b = {
        root = root_b,
        entry = "demo_b",
        modules = { "demo_b", "demo_b.ui" },
        mode = "managed",
        watch = true,
      },
    },
    reload = { debounce_ms = 200 },
  }
  local result = child.lua(([[
      local cockpit = require("nvim-pilot.cockpit")
      local reload = require("nvim-pilot.cockpit.reload")
      local runs = require("nvim-pilot.cockpit.runs")
      local api = __api
      api.install_fake_clock()
      cockpit.setup(%s)
      local tasks = {}
      local order = {}
      _G.__tasks = tasks
      _G.__order = order
      reload.set_executor(function(task, done)
        tasks[#tasks + 1] = { task = task, done = done }
        order[#order + 1] = "start:" .. task.target.name .. ":" .. task.run_id
      end)
      local function complete(index)
        local item = table.remove(tasks, index)
        order[#order + 1] = "done:" .. item.task.target.name .. ":" .. item.task.run_id
        item.done({ status = "ok" })
        return item.task
      end
      local initial_a = api.target_status("demo_a")
      local initial_b = api.target_status("demo_b")

      -- Start an auto reload of A and hold it in the fake executor.
      api.append_and_save("lua/demo_panel/init.lua", "-- a1\n")
      api.clock_advance(201)
      api.clock_flush()
      local a_running = api.target_status("demo_a")
      assert(#tasks == 1 and tasks[1].task.target.name == "demo_a", "A1 did not start")

      -- Save A three times while A1 is running: merged, no new task yet.
      api.append_and_save("lua/demo_panel/init.lua", "-- a2\n")
      api.append_and_save("lua/demo_panel/ui.lua", "-- a3\n")
      api.append_and_save("lua/demo_panel/init.lua", "-- a4\n")
      api.clock_advance(201)
      api.clock_flush()
      local a_still = api.target_status("demo_a")
      assert(#tasks == 1, "A follow-up started while A1 was running")

      -- Save B independently while A1 is still running.
      local b_root = cockpit.config.targets.demo_b.root
      api.append_and_save(b_root .. "/lua/demo_b/init.lua", "-- b1\n")
      api.clock_advance(201)
      api.clock_flush()
      assert(#tasks == 2, "B did not start independently")
      local b_task = tasks[2].task
      assert(b_task.target.name == "demo_b", "second task is not B")

      -- B finishes on its own.
      complete(2)
      local b_done = api.target_status("demo_b")
      assert(b_done.run.status == "ok", "B did not finish ok")
      assert(api.target_status("demo_a").run.status == "running", "A1 should still run")

      -- Completing A1 triggers exactly one merged A follow-up.
      complete(1)
      assert(#tasks == 1, "merged A follow-up count wrong")
      local follow = tasks[1].task
      assert(follow.target.name == "demo_a" and follow.trigger == "auto", "follow-up task wrong")
      local a_after = api.target_status("demo_a")
      assert(a_after.run.status == "running", "A follow-up should be running")
      complete(1)
      local a_final = api.target_status("demo_a")
      return {
        order = order,
        follow_paths = follow.changed_paths,
        follow_run_id = follow.run_id,
        a1_run_id = a_running.target.last_run_id,
        a_final_status = a_final.run.status,
        a_final_run_id = a_final.target.last_run_id,
        b_final_status = api.target_status("demo_b").run.status,
        a_runs = 2,
        runs_count = runs.count(),
        initial_a_run = initial_a.target.last_run_id,
        initial_b_run = initial_b.target.last_run_id,
      }
    ]]):format(vim.inspect(opts)))
  expect.equality(result.a_final_status, "ok")
  expect.equality(result.b_final_status, "ok")
  expect.equality(result.follow_paths, {
    "lua/demo_panel/init.lua",
    "lua/demo_panel/ui.lua",
  })
  expect.equality(result.follow_run_id > result.a1_run_id, true)
  local order = table.concat(result.order, ",")
  local b_start = order:find("start:demo_b:", 1, true)
  local a_done = order:find("done:demo_a:" .. tostring(result.a1_run_id), 1, true)
  local a_follow = order:find("start:demo_a:" .. tostring(result.follow_run_id), 1, true)
  expect.equality(a_done ~= nil and a_follow ~= nil and a_done < a_follow, true)
  expect.equality(b_start ~= nil, true)
  expect.equality(result.runs_count, 5)
end

T["E04 watch off cancels pending debounce, queued task and keeps manual reload"] = function()
  local root = make_root()
  helpers.install_child_api(child, root)
  local result = child.lua(([[
      local cockpit = require("nvim-pilot.cockpit")
      local api = __api
      api.install_fake_clock()
      cockpit.setup(%s)
      local initial = api.target_status("demo_panel")
      local old_run = initial.target.last_run_id

      api.append_and_save("lua/demo_panel/init.lua", "-- pending\n")
      assert(api.clock_pending() == 1, "debounce timer missing")
      local off_ok = cockpit.watch("demo_panel", "off")
      assert(off_ok == true, "watch off rejected")
      assert(api.clock_pending() == 0, "debounce timer not cancelled")
      api.clock_advance(500)
      api.clock_flush()
      assert(api.target_status("demo_panel").target.last_run_id == old_run, "cancelled debounce reloaded")

      assert(cockpit.watch("demo_panel", "on") == true, "watch on rejected")
      api.append_and_save("lua/demo_panel/init.lua", "-- queued\n")
      api.clock_advance(200)
      -- Timer fired and queued work on the main loop; cancel before flushing.
      cockpit.watch("demo_panel", "off")
      api.clock_flush()
      assert(api.target_status("demo_panel").target.last_run_id == old_run, "queued task ran after watch off")
      local manual_id, manual_record = cockpit.reload("demo_panel")
      return {
        old_run = old_run,
        manual_id = manual_id,
        manual_status = manual_record and manual_record.status or nil,
        last_run = api.target_status("demo_panel").target.last_run_id,
      }
    ]]):format(vim.inspect(helpers.setup_opts(root, { reload = { debounce_ms = 200 } }))))
  expect.equality(result.manual_id, result.old_run + 1)
  expect.equality(result.manual_status, "ok")
  expect.equality(result.last_run, result.manual_id)
end

T["L01 100 reloads with Enter keeps counter, resources and generations stable"] = function()
  local root = make_root()
  setup(root, { targets = { demo_panel = { watch = false } } })
  local result = child.lua([[
    local cockpit = require("nvim-pilot.cockpit")
    local api = __api
    local baseline = api.counts()
    local errors = {}
    for round = 1, 100 do
      local run_id, record = cockpit.reload("demo_panel")
      if not run_id or not record or record.status ~= "ok" then
        errors[#errors + 1] = "round " .. round .. " reload status " .. tostring(record and record.status)
        break
      end
      local ok, err = pcall(api.press_enter)
      if not ok then
        errors[#errors + 1] = "round " .. round .. " enter: " .. tostring(err)
        break
      end
      local snapshot = require("demo_panel").snapshot()
      if snapshot.counter ~= round then
        errors[#errors + 1] = "round " .. round .. " counter " .. tostring(snapshot.counter)
        break
      end
    end
    local snapshot = require("demo_panel").snapshot()
    local resources = cockpit.resources.snapshot("demo_panel")
    local target = cockpit.status().targets.demo_panel
    local counts = api.counts()
    local old_active = 0
    for _, entry in ipairs(resources.active) do
      if entry.generation ~= target.generation then
        old_active = old_active + 1
      end
    end
    return {
      errors = errors,
      counter = snapshot.counter,
      baseline = baseline,
      counts = counts,
      resource_total = resources.total,
      active_generations = resources.active_generations,
      old_generation_active = resources.old_generation_active,
      old_active = old_active,
      generation = target.generation,
      state = target.state,
      keymap_maps = vim.inspect(vim.api.nvim_buf_get_keymap(api.demo_state().buf, "n")),
    }
  ]])
  expect.equality(result.errors, {})
  expect.equality(result.counter, 100)
  expect.equality(result.resource_total, 3)
  expect.equality(result.old_active, 0)
  expect.equality(result.old_generation_active, false)
  expect.equality(result.active_generations, { result.generation })
  expect.equality(result.state, "active")
  expect.equality(result.counts.windows, result.baseline.windows)
  expect.equality(result.counts.buffers, result.baseline.buffers)
  expect.equality(result.counts.autocmds, result.baseline.autocmds)
  expect.equality(result.counts.demo_keymaps, 1)
end

T["L02 queued old timer callback is rejected with stale_callback after reload"] = function()
  local root = make_root()
  setup(root)
  local result = child.lua([[
    local cockpit = require("nvim-pilot.cockpit")
    local api = __api
    local initial = api.target_status("demo_panel")
    local old_run = initial.target.last_run_id
    local old_generation = initial.target.generation
    local created = {}
    require("nvim-pilot.cockpit.scope").set_timer_factory(function()
      local handle = { closed = false, stopped = false }
      function handle:start(_, _, callback)
        self.callback = callback
      end
      function handle:stop()
        self.stopped = true
      end
      function handle:close()
        self.closed = true
      end
      function handle:is_closing()
        return self.closed
      end
      created[#created + 1] = handle
      return handle
    end)
    local old_mod = require("demo_panel")
    local queued = old_mod.queue_timer("STALE_TIMER")
    assert(queued == true, "queue_timer failed")
    assert(#created == 1 and type(created[1].callback) == "function", "timer callback missing")
    -- Simulate the timer callback having queued guarded work on the main loop.
    created[1].callback()
    local run_id, record = cockpit.reload("demo_panel")
    return {
      queued = queued,
      closed = created[1].closed,
      run_id = run_id,
      status = record and record.status or nil,
      old_generation = old_generation,
      old_run = old_run,
    }
  ]])
  expect.equality(result.queued, true)
  expect.equality(result.closed, true)
  expect.equality(result.status, "ok")
  local waited = child.lua([[
    local events = require("nvim-pilot.cockpit").events
    local deadline = vim.uv.hrtime() + 800 * 1000000
    while vim.uv.hrtime() < deadline do
      local found = events.query({ kind = "stale_callback", limit = 200 }).events
      for _, event in ipairs(found) do
        if event.target == "demo_panel" and event.details.callback_kind == "timer" then
          return { found = found, state = __api.demo_state() }
        end
      end
      vim.wait(10)
    end
    return { found = events.query({ kind = "stale_callback", limit = 200 }).events, state = __api.demo_state() }
  ]])
  local matched = nil
  for _, event in ipairs(waited.found) do
    if event.target == "demo_panel" and event.details.callback_kind == "timer" then
      matched = event
    end
  end
  expect.equality(matched ~= nil, true)
  expect.equality(matched.details.generation, result.old_generation)
  expect.equality(waited.state.lines[1], "Title: Alpha")
  expect.equality(waited.state.snapshot.async, "idle")
  local press = child.lua("return __api.press_enter()")
  expect.equality(press[6], "Enter: 1")
end

T["L03 cleanup failure continues, reports location, keeps unrelated plugin resources, disables auto reload"] = function()
  local root = make_root()
  local init_path = root .. "/lua/demo_panel/init.lua"
  local content = helpers.read_file(init_path)
  local marker = "  state.ticks = 0\n  render(runtime)\nend"
  local replacement = table.concat({
    "  state.ticks = 0",
    "  if _G.__install_bad_release then",
    '    scope:register("custom", "bad_cleanup", function()',
    '      error("cleanup boom")',
    "    end)",
    "  end",
    "  render(runtime)",
    "end",
  }, "\n")
  local marker_start = content:find(marker, 1, true)
  assert(marker_start, "fixture setup marker missing")
  helpers.write_file(
    init_path,
    content:sub(1, marker_start - 1) .. replacement .. content:sub(marker_start + #marker)
  )
  local bad_line = nil
  for index, line in ipairs(vim.split(helpers.read_file(init_path), "\n")) do
    if line:find('scope:register("custom", "bad_cleanup"', 1, true) then
      bad_line = index
      break
    end
  end
  assert(bad_line, "bad_line marker not found")
  helpers.install_child_api(child, root)
  local baseline = child.lua(([[
      _G.__install_bad_release = true
      local cockpit = require("nvim-pilot.cockpit")
      cockpit.setup(%s)
      local unrelated = {}
      unrelated.buf = vim.api.nvim_create_buf(false, true)
      vim.api.nvim_buf_set_lines(unrelated.buf, 0, -1, false, { "unrelated" })
      unrelated.win = vim.api.nvim_open_win(unrelated.buf, false, {
        relative = "editor", row = 0, col = 0, width = 12, height = 2,
      })
      unrelated.group = vim.api.nvim_create_augroup("unrelated_plugin", { clear = true })
      unrelated.autocmd = vim.api.nvim_create_autocmd("User", {
        group = unrelated.group,
        pattern = "Unrelated",
        callback = function() end,
      })
      vim.keymap.set("n", "<F12>", function() end, { desc = "unrelated" })
      _G.__unrelated = unrelated
      local status = cockpit.status().targets.demo_panel
      local resources = cockpit.resources.snapshot("demo_panel")
      return {
        last_run = status.last_run_id,
        generation = status.generation,
        resources = resources.total,
        has_custom = resources.by_type.custom == 1,
      }
    ]]):format(vim.inspect(helpers.setup_opts(root))))
  expect.equality(baseline.has_custom, true)
  expect.equality(baseline.resources, 4)
  local old_run = baseline.last_run

  replace_save("lua/demo_panel/init.lua", 'M.default_title = "Alpha"', 'M.default_title = "Beta"')
  local waited = wait_run(old_run)
  expect.equality(waited.status, "restart_required")
  expect.equality(waited.target.state, "restart_required")
  expect.equality(waited.target.auto_reload_disabled, true)
  expect.equality(waited.run.status, "restart_required")
  expect.equality(#waited.run.cleanup_failures, 1)
  local failure = waited.run.cleanup_failures[1]
  expect.equality(failure.type, "custom")
  expect.equality(failure.id, "bad_cleanup")
  expect.equality(failure.source, "lua/demo_panel/init.lua:" .. tostring(bad_line))
  expect.equality(failure.error_kind, "runtime_error")

  local cleanup_events =
    child.lua_get('require("nvim-pilot.cockpit").events.query({ kind = "reload.cleanup_failed" }).events')
  expect.equality(#cleanup_events, 1)
  expect.equality(cleanup_events[1].details.resource_type, "custom")
  expect.equality(cleanup_events[1].details.resource_id, "bad_cleanup")
  expect.equality(cleanup_events[1].details.path, "lua/demo_panel/init.lua")
  expect.equality(cleanup_events[1].details.line, bad_line)

  local state = child.lua([[
    local api = __api
    local unrelated = _G.__unrelated
    local demo_windows = 0
    local demo_buffers = 0
    for _, buf in ipairs(vim.api.nvim_list_bufs()) do
      if vim.api.nvim_buf_is_valid(buf) and vim.bo[buf].filetype == "demo_panel" then
        demo_buffers = demo_buffers + 1
      end
    end
    for _, win in ipairs(vim.api.nvim_list_wins()) do
      local buf = vim.api.nvim_win_get_buf(win)
      if vim.api.nvim_buf_is_valid(buf) and vim.bo[buf].filetype == "demo_panel" then
        demo_windows = demo_windows + 1
      end
    end
    local group_ok = true
    for _, item in ipairs(vim.api.nvim_get_autocmds({ group = unrelated.group })) do
      local _ = item
    end
    local maps = vim.api.nvim_get_keymap("n")
    local f12 = false
    for _, map in ipairs(maps) do
      if map.lhs == "<F12>" then f12 = true end
    end
    return {
      demo_windows = demo_windows,
      demo_buffers = demo_buffers,
      unrelated_buf = vim.api.nvim_buf_is_valid(unrelated.buf),
      unrelated_win = vim.api.nvim_win_is_valid(unrelated.win),
      unrelated_autocmd = #vim.api.nvim_get_autocmds({ group = unrelated.group }) == 1,
      unrelated_keymap = f12,
      resources = require("nvim-pilot.cockpit").resources.snapshot("demo_panel"),
    }
  ]])
  expect.equality(state.demo_windows, 0)
  expect.equality(state.demo_buffers, 0)
  expect.equality(state.unrelated_buf, true)
  expect.equality(state.unrelated_win, true)
  expect.equality(state.unrelated_autocmd, true)
  expect.equality(state.unrelated_keymap, true)
  expect.equality(state.resources.total, 0)
  expect.equality(#state.resources.failures, 1)
  expect.equality(state.resources.failures[1].id, "bad_cleanup")

  local runs_before = child.lua_get("require('nvim-pilot.cockpit').runs.count()")
  local last_run = waited.target.last_run_id
  child.lua('__api.append_and_save("lua/demo_panel/init.lua", "-- no retry\\n")')
  child.lua_get("vim.wait(300)")
  local after = target_status()
  expect.equality(after.target.last_run_id, last_run)
  expect.equality(child.lua_get("require('nvim-pilot.cockpit').runs.count()"), runs_before)
  expect.equality(after.target.auto_reload_disabled, true)
end

return T
