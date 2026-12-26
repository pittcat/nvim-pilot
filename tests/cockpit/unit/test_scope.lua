local MiniTest = require("mini.test")
local expect = MiniTest.expect
local scope_mod = require("nvim-pilot.cockpit.scope")
local resources = require("nvim-pilot.cockpit.resources")

local function make_target(name)
  local root = vim.fn.tempname()
  vim.fn.mkdir(root, "p")
  return { name = name, root = root }, root
end

local T = MiniTest.new_set({
  hooks = {
    pre_case = function()
      resources.reset()
      require("nvim-pilot.cockpit.events").reset()
      require("nvim-pilot.cockpit.blackbox").reset()
      require("nvim-pilot.cockpit.blackbox").configure({})
    end,
    post_case = function()
      resources.reset()
      require("nvim-pilot.cockpit.events").reset()
      require("nvim-pilot.cockpit.blackbox").reset()
    end,
  },
})

T["resources release in reverse order even when one fails"] = function()
  local target, root = make_target("scope_reverse")
  local scope = scope_mod.new(target, 1)
  local order = {}
  scope:register("custom", "one", function()
    order[#order + 1] = "one"
  end)
  scope:register("custom", "two", function()
    order[#order + 1] = "two"
    error("cleanup failure")
  end)
  scope:register("custom", "three", function()
    order[#order + 1] = "three"
  end)
  local ok, failures = scope:deactivate()
  expect.equality(ok, false)
  expect.equality(table.concat(order, ","), "three,two,one")
  expect.equality(#failures, 1)
  expect.equality(failures[1].type, "custom")
  expect.equality(failures[1].id, "two")
  expect.equality(failures[1].error_kind, "runtime_error")
  expect.equality(type(failures[1].source), "string")
  local snapshot = resources.snapshot("scope_reverse")
  expect.equality(snapshot.total, 0)
  expect.equality(#snapshot.failures, 1)
  expect.equality(snapshot.failures[1].id, "two")
  -- Repeated deactivate is idempotent.
  local ok2, failures2 = scope:deactivate()
  expect.equality(ok2, false)
  expect.equality(#failures2, 1)
  vim.fn.delete(root, "rf")
end

T["duplicate resource registration is rejected"] = function()
  local target, root = make_target("scope_dup")
  local scope = scope_mod.new(target, 1)
  scope:register("custom", "same", function() end)
  local ok, err = pcall(function()
    scope:register("custom", "same", function() end)
  end)
  expect.equality(ok, false)
  expect.equality(tostring(err):find("duplicate resource", 1, true) ~= nil, true)
  scope:deactivate()
  vim.fn.delete(root, "rf")
end

T["buffer, keymap, timer and schedule cleanup leaves no residue"] = function()
  local target, root = make_target("scope_resources")
  local scope = scope_mod.new(target, 1)
  local buf = scope:buffer({ scratch = true, filetype = "scope_test", lines = { "hello" } })
  expect.equality(vim.api.nvim_buf_is_valid(buf), true)
  expect.equality(vim.bo[buf].filetype, "scope_test")
  scope:keymap("n", "<CR>", function() end, { buffer = buf })
  local maps = vim.api.nvim_buf_get_keymap(buf, "n")
  local found = false
  for _, item in ipairs(maps) do
    if item.lhs == "<CR>" then
      found = true
    end
  end
  expect.equality(found, true)

  local ticks = 0
  scope:timer({ timeout = 1 }, function()
    ticks = ticks + 1
  end)
  local scheduled = 0
  scope:schedule(function()
    scheduled = scheduled + 1
  end)
  vim.wait(200, function()
    return ticks >= 1
  end, 5)
  expect.equality(ticks, 1)
  vim.wait(50, function()
    return scheduled >= 1
  end, 5)
  expect.equality(scheduled, 1)

  local snapshot = resources.snapshot("scope_resources")
  expect.equality(snapshot.counts.by_type.buffer, 1)
  expect.equality(snapshot.counts.by_type.keymap, 1)
  expect.equality(snapshot.counts.by_type.timer, 1)
  scope:deactivate()
  expect.equality(vim.api.nvim_buf_is_valid(buf), false)
  local second = scope_mod.new(target, 2)
  -- A new generation can reuse the same keys without collision.
  local buf2 = second:buffer({ scratch = true })
  expect.equality(vim.api.nvim_buf_is_valid(buf2), true)
  second:deactivate()
  vim.fn.delete(root, "rf")
end

T["queued scheduled callback from a deactivated scope is rejected"] = function()
  local target, root = make_target("scope_stale")
  local scope = scope_mod.new(target, 1)
  local ran = false
  scope:schedule(function()
    ran = true
  end)
  scope:freeze()
  scope:deactivate()
  vim.wait(50, function()
    return false
  end, 5)
  expect.equality(ran, false)
  vim.fn.delete(root, "rf")
end

T["resource snapshots and diffs report stale generations, growth and unmanaged scope"] = function()
  resources.reset()
  resources.set_generation("demo", 1)
  resources.register("demo", 1, { type = "window", id = "1", source = "lua/demo/init.lua:10" })
  resources.register("demo", 1, { type = "buffer", id = "2", source = "lua/demo/init.lua:11" })
  local before = resources.snapshot("demo")
  expect.equality(before.total, 2)
  expect.equality(before.old_generation_active, false)
  expect.equality(before.unmanaged.total_windows >= 1, true)

  resources.release("demo", 1, "window", "1")
  resources.release("demo", 1, "buffer", "2")
  resources.set_generation("demo", 2)
  resources.register("demo", 2, { type = "window", id = "3", source = "lua/demo/init.lua:10" })
  resources.register("demo", 2, { type = "buffer", id = "4", source = "lua/demo/init.lua:11" })
  resources.register("demo", 2, { type = "timer", id = "t", source = "lua/demo/ui.lua:5" })
  local after = resources.snapshot("demo")
  expect.equality(after.total, 3)
  expect.equality(after.old_generation_active, false)
  local diff = resources.diff(before, after)
  expect.equality(diff.removed, 2)
  expect.equality(diff.added, 3)
  expect.equality(diff.suspected_growth, true)
  expect.equality(diff.by_type.window.added, 1)
  expect.equality(diff.by_type.window.removed, 1)
  expect.equality(diff.by_source["lua/demo/init.lua:10"].added, 1)
  expect.equality(diff.by_generation["1"].removed, 2)
  expect.equality(diff.by_generation["2"].added, 3)
  expect.equality(#diff.warnings >= 1, true)

  -- Declaring an old generation still active produces an explicit warning.
  resources.set_generation("demo", 3)
  local stale = resources.snapshot("demo")
  expect.equality(stale.old_generation_active, true)
  expect.equality(stale.old_generations[1], 2)
  local stale_diff = resources.diff(after, stale)
  expect.equality(stale_diff.old_generation_active, true)
  local found_warning = false
  for _, warning in ipairs(stale_diff.warnings) do
    if warning:find("old generation still active", 1, true) then
      found_warning = true
    end
  end
  expect.equality(found_warning, true)
end

return T
