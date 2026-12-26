local MiniTest = require("mini.test")
local expect = MiniTest.expect
local runs = require("nvim-pilot.cockpit.runs")

local T = MiniTest.new_set({
  hooks = {
    pre_case = function()
      runs.reset()
      runs.configure({ max_completed = 100 })
    end,
    post_case = function()
      runs.reset()
    end,
  },
})

T["runs track running and terminal states with copied results"] = function()
  local run = runs.start({ target = "demo_panel", trigger = "manual", revision = "rev1" })
  expect.equality(run.status, "running")
  expect.equality(run.found, true)
  local fetched = runs.get(run.run_id)
  expect.equality(fetched.status, "running")
  fetched.status = "mutated"
  expect.equality(runs.get(run.run_id).status, "running")
  local finished = runs.finish(run.run_id, "ok", { generation = 2, revision = "rev2" })
  expect.equality(finished.status, "ok")
  expect.equality(finished.generation, 2)
  expect.equality(runs.get(run.run_id).revision, "rev2")
  expect.equality(runs.last_for("demo_panel"), run.run_id)
  local missing = runs.get(99999)
  expect.equality(missing.found, false)
  expect.equality(missing.reason, "not_found")
end

T["completed runs are evicted by count without evicting running runs"] = function()
  runs.configure({ max_completed = 2 })
  local first = runs.start({ target = "t", trigger = "auto" })
  runs.finish(first.run_id, "ok")
  local second = runs.start({ target = "t", trigger = "auto" })
  runs.finish(second.run_id, "ok")
  local running = runs.start({ target = "t", trigger = "auto" })
  local fourth = runs.start({ target = "t", trigger = "auto" })
  runs.finish(fourth.run_id, "ok")
  -- Evict oldest completed (first), keep the running one and the newest two.
  expect.equality(runs.get(first.run_id).found, false)
  expect.equality(runs.get(second.run_id).found, true)
  expect.equality(runs.get(running.run_id).found, true)
  expect.equality(runs.get(fourth.run_id).found, true)
end

T["only documented terminal states are accepted"] = function()
  local run = runs.start({ target = "t" })
  expect.error(function()
    runs.finish(run.run_id, "bogus")
  end, "invalid terminal status")
  for _, state in ipairs({ "ok", "precheck_failed", "recovered", "restart_required" }) do
    local item = runs.start({ target = "t" })
    expect.equality(runs.finish(item.run_id, state).status, state)
  end
end

return T
