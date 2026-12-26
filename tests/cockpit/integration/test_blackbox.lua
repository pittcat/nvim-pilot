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

local function wait_run(previous_run_id)
  return child.lua_get(
    ("__api.wait_run_after(%s, %d, %d)"):format(
      vim.inspect("demo_panel"),
      previous_run_id or 0,
      3000
    )
  )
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

T["B02 sensitive details are redacted, freeze holds scene, export is private and resume marks gap"] = function()
  local root = make_root()
  setup(root)
  local state_dir = vim.fn.tempname()
  roots[#roots + 1] = state_dir
  helpers.install_child_api(child, root)
  local result = child.lua(([[
      local cockpit = require("nvim-pilot.cockpit")
      local events = require("nvim-pilot.cockpit.events")
      local blackbox = require("nvim-pilot.cockpit.blackbox")
      events.subscribe(function(event)
        if event.kind == "trigger" then
          error("FAKE_TOKEN=sk_live_SECRET_0001 body=secret body text")
        end
      end)
      events.emit({
        kind = "trigger",
        target = "demo_panel",
        source = "unit",
        details = {
          path = "/tmp/private/secret/file.lua",
          module = "SECRET_TOKEN_ABC",
          paths = { "/tmp/private/secret/file.lua", "../../etc/passwd", "lua/demo_panel/init.lua" },
          token = "sk_live_FAKE_TOKEN_123",
          body = "secret body text",
          message = "raw exception text",
          count = 2,
        },
      })
      local frozen = blackbox.is_frozen()
      events.emit({ kind = "after.freeze" })
      local before_resume = events.query({ limit = 200 })
      local serialized = vim.json.encode(before_resume.events)
      vim.env.XDG_STATE_HOME = %q
      local path1, err1 = cockpit.export()
      local path2, err2 = cockpit.export()
      local handle1 = assert(io.open(path1, "r"))
      local raw1 = handle1:read("*a")
      handle1:close()
      local handle2 = assert(io.open(path2, "r"))
      local raw2 = handle2:read("*a")
      handle2:close()
      local stat1 = vim.uv.fs_stat(path1)
      local mode = stat1 and stat1.mode or 0
      local ok_resume, gap = cockpit.resume()
      local after_resume = events.query({ limit = 200 })
      local last = after_resume.events[#after_resume.events]
      events.emit({ kind = "after.resume" })
      local final_count = #events.query({ limit = 200 }).events
      return {
        frozen = frozen,
        gap = gap,
        ok_resume = ok_resume,
        serialized = serialized,
        raw1 = raw1,
        raw2 = raw2,
        path1 = path1,
        path2 = path2,
        mode = mode,
        last_kind = last and last.kind or nil,
        last_gap = last and last.details and last.details.gap or nil,
        final_count = final_count,
        after_resume_count = #after_resume.events,
        before_count = #before_resume.events,
        err1 = err1 and tostring(err1) or nil,
        err2 = err2 and tostring(err2) or nil,
      }
    ]]):format(state_dir))
  expect.equality(result.err1, nil)
  expect.equality(result.err2, nil)
  expect.equality(result.frozen, true)
  expect.equality(result.path1 ~= result.path2, true)
  expect.equality(result.mode % 512, 384) -- 0600
  expect.equality(result.path1:find(state_dir, 1, true), 1)
  for _, blob in ipairs({ result.serialized, result.raw1, result.raw2 }) do
    expect.equality(blob:find("FAKE_TOKEN", 1, true), nil)
    expect.equality(blob:find("sk_live", 1, true), nil)
    expect.equality(blob:find("secret body text", 1, true), nil)
    expect.equality(blob:find("/tmp/private", 1, true), nil)
    expect.equality(blob:find("raw exception text", 1, true), nil)
    expect.equality(blob:find("lua/demo_panel/init.lua", 1, true) ~= nil, true)
  end
  expect.equality(result.raw1 == result.raw2, true)
  expect.equality(result.ok_resume, true)
  expect.equality(result.gap, 1)
  expect.equality(result.last_kind, "blackbox.resumed")
  expect.equality(result.last_gap, 1)
  expect.equality(result.after_resume_count, result.before_count + 1)
  expect.equality(result.final_count, result.after_resume_count + 1)
  local lines = vim.split(result.raw1, "\n", { plain = true, trimempty = true })
  for _, line in ipairs(lines) do
    expect.equality(type(vim.json.decode(line)), "table")
  end
end

T["B03 closed recording still reloads and hidden panel keeps render count"] = function()
  local root = make_root()
  setup(root)
  local initial = child.lua_get('__api.target_status("demo_panel")')
  local old_run = initial.target.last_run_id
  local old_events = child.lua_get('require("nvim-pilot.cockpit").events.query({ limit = 200 })')
  local history_count = old_events.total
  local old_last_seq = old_events.events[#old_events.events].seq
  child.lua(([[
      local cockpit = require("nvim-pilot.cockpit")
      cockpit.setup(%s)
    ]]):format(vim.inspect(helpers.setup_opts(root, { blackbox = { enabled = false } }))))
  local after_close = child.lua_get('__api.target_status("demo_panel")')
  expect.equality(after_close.target.state, "active")
  expect.equality(after_close.target.last_run_id > old_run, true)
  local new_run = after_close.target.last_run_id
  local history_after_close = child.lua_get('require("nvim-pilot.cockpit").events.query({ limit = 200 })')
  expect.equality(history_after_close.total, history_count)
  expect.equality(history_after_close.events[#history_after_close.events].seq, old_last_seq)

  local panel = child.lua([[
    local cockpit = require("nvim-pilot.cockpit")
    local panel = require("nvim-pilot.cockpit.ui.panel")
    cockpit.open("timeline")
    local open_stats = panel.stats()
    cockpit.close()
    local hidden = panel.stats()
    local events = require("nvim-pilot.cockpit.events")
    for index = 1, 5 do
      events.emit({ kind = "hidden.event", details = { count = index } })
    end
    vim.wait(150)
    local after_hidden = panel.stats()
    return { open = open_stats, hidden = hidden, after_hidden = after_hidden }
  ]])
  expect.equality(panel.open.visible, true)
  expect.equality(panel.hidden.visible, false)
  expect.equality(panel.after_hidden.render_count, panel.hidden.render_count)

  child.lua(
    [[__api.replace_and_save("lua/demo_panel/init.lua", 'M.default_title = "Alpha"', 'M.default_title = "Beta"')]]
  )
  local waited = wait_run(new_run)
  expect.equality(waited.status, "ok")
  expect.equality(waited.run.status, "ok")
  expect.equality(child.lua_get("__api.demo_state().lines[1]"), "Title: Beta")
  local final_history = child.lua_get('require("nvim-pilot.cockpit").events.query({ limit = 200 })')
  expect.equality(final_history.total, history_count)
  local stats = child.lua_get("require('nvim-pilot.cockpit.blackbox').stats()")
  expect.equality(stats.enabled, false)
end

T["B03 panel ignores its own events and refreshes when visible"] = function()
  local root = make_root()
  setup(root)
  helpers.install_child_api(child, root)
  local result = child.lua([[
    local cockpit = require("nvim-pilot.cockpit")
    local panel = require("nvim-pilot.cockpit.ui.panel")
    local events = require("nvim-pilot.cockpit.events")
    cockpit.open("timeline")
    local start = panel.stats()
    events.emit({ kind = "ui.self.refresh", source = "ui.panel" })
    events.emit({ kind = "ui.self.refresh2", details = { origin = "ui.panel" } })
    vim.wait(120)
    local after_self = panel.stats()
    local before_visible = after_self.render_count
    events.emit({ kind = "visible.event", target = "demo_panel", details = { count = 1 } })
    local deadline = vim.uv.hrtime() + 1000 * 1000000
    while vim.uv.hrtime() < deadline and panel.stats().render_count <= before_visible do
      vim.wait(10)
    end
    local after_visible = panel.stats()
    local lines = vim.api.nvim_buf_get_lines(panel.stats().visible and vim.api.nvim_get_current_buf() or 0, 0, -1, false)
    cockpit.close()
    return {
      start = start,
      after_self = after_self,
      after_visible = after_visible,
      lines = lines,
      closed = panel.stats(),
    }
  ]])
  expect.equality(result.after_self.ignored_self >= 2, true)
  expect.equality(result.after_self.render_count, result.start.render_count)
  expect.equality(result.after_visible.render_count > result.after_self.render_count, true)
  expect.equality(table.concat(result.lines, "\n"):find("visible.event", 1, true) ~= nil, true)
  expect.equality(result.closed.visible, false)
end

T["B04 reload while frozen records terminal run and leaves history unchanged until resume"] = function()
  local root = make_root()
  setup(root)
  local initial = child.lua_get('__api.target_status("demo_panel")')
  local old_run = initial.target.last_run_id
  local history = child.lua_get('require("nvim-pilot.cockpit").events.query({ limit = 200 })')
  local before_count = history.total
  local result = child.lua([[
    local cockpit = require("nvim-pilot.cockpit")
    cockpit.freeze()
    local run_id, record = cockpit.reload("demo_panel")
    local fetched = require("nvim-pilot.cockpit").runs.get(run_id)
    local events_inside = cockpit.events.query({ limit = 200 })
    local stats = require("nvim-pilot.cockpit.blackbox").stats()
    local resumed, gap = cockpit.resume()
    local after_resume = cockpit.events.query({ limit = 200 })
    return {
      run_id = run_id,
      record_status = record and record.status or nil,
      fetched = fetched,
      inside_count = events_inside.total,
      gap = gap,
      resumed = resumed,
      after_total = after_resume.total,
      last_kind = after_resume.events[#after_resume.events].kind,
      last_gap = after_resume.events[#after_resume.events].details.gap,
      frozen_gap = stats.gap,
    }
  ]])
  expect.equality(result.run_id, old_run + 1)
  expect.equality(result.record_status, "ok")
  expect.equality(result.fetched.status, "ok")
  expect.equality(result.inside_count, before_count)
  expect.equality(result.frozen_gap > 0, true)
  expect.equality(result.resumed, true)
  expect.equality(result.gap, result.frozen_gap)
  expect.equality(result.after_total, before_count + 1)
  expect.equality(result.last_kind, "blackbox.resumed")
  expect.equality(result.last_gap, result.frozen_gap)
end

T["B04 reload with closed recording records terminal run and keeps history"] = function()
  local root = make_root()
  setup(root)
  local initial = child.lua_get('__api.target_status("demo_panel")')
  local old_run = initial.target.last_run_id
  local before_count = child.lua_get('require("nvim-pilot.cockpit").events.query({ limit = 200 }).total')
  child.lua(([[
      require("nvim-pilot.cockpit").setup(%s)
    ]]):format(vim.inspect(helpers.setup_opts(root, { blackbox = { enabled = false } }))))
  local after_setup = child.lua_get('__api.target_status("demo_panel")')
  local run_id = after_setup.target.last_run_id
  local result = child.lua([[
      local cockpit = require("nvim-pilot.cockpit")
      local manual_id, record = cockpit.reload("demo_panel")
      return {
        manual_id = manual_id,
        manual_status = record and record.status or nil,
        fetched = require("nvim-pilot.cockpit").runs.get(manual_id),
        events_total = cockpit.events.query({ limit = 200 }).total,
        blackbox_enabled = require("nvim-pilot.cockpit.blackbox").stats().enabled,
      }
    ]])
  expect.equality(run_id > old_run, true)
  expect.equality(result.manual_id, run_id + 1)
  expect.equality(result.manual_status, "ok")
  expect.equality(result.fetched.status, "ok")
  expect.equality(result.events_total, before_count)
  expect.equality(result.blackbox_enabled, false)
end

return T
