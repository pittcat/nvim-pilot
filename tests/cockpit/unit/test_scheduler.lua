local MiniTest = require("mini.test")
local expect = MiniTest.expect
local scheduler = require("nvim-pilot.cockpit.scheduler")

local function fake_clock()
  local clock = {
    time = 0,
    timers = {},
    scheduled = {},
    next_id = 0,
    cancelled = {},
  }
  function clock.now_ms()
    return clock.time
  end
  function clock.after(delay, callback)
    clock.next_id = clock.next_id + 1
    local id = clock.next_id
    clock.timers[#clock.timers + 1] = {
      id = id,
      due = clock.time + delay,
      callback = callback,
    }
    return id
  end
  function clock.cancel(handle)
    clock.cancelled[handle] = true
    for index = #clock.timers, 1, -1 do
      if clock.timers[index].id == handle then
        table.remove(clock.timers, index)
      end
    end
  end
  function clock.schedule(callback)
    clock.scheduled[#clock.scheduled + 1] = callback
  end
  function clock.flush_scheduled()
    while #clock.scheduled > 0 do
      local job = table.remove(clock.scheduled, 1)
      job()
    end
  end
  function clock.advance(ms)
    local target = clock.time + ms
    while true do
      local next_timer
      for _, timer in ipairs(clock.timers) do
        if timer.due <= target and (not next_timer or timer.due < next_timer.due) then
          next_timer = timer
        end
      end
      if not next_timer then
        break
      end
      for index = #clock.timers, 1, -1 do
        if clock.timers[index].id == next_timer.id then
          table.remove(clock.timers, index)
        end
      end
      clock.time = next_timer.due
      next_timer.callback()
    end
    clock.time = target
  end
  return clock
end

local T = MiniTest.new_set({
  hooks = {
    pre_case = function()
      scheduler.reset_clock()
    end,
    post_case = function()
      scheduler.reset_clock()
    end,
  },
})

T["E01 debounce fires once after the last save"] = function()
  local clock = fake_clock()
  scheduler.use_clock(clock)
  local fired = 0
  scheduler.after("target", 200, function()
    fired = fired + 1
  end)
  clock.advance(100)
  scheduler.after("target", 200, function()
    fired = fired + 1
  end)
  -- The second save at t=100 resets the timer to t=300.
  clock.advance(199)
  clock.flush_scheduled()
  expect.equality(fired, 0)
  clock.advance(2)
  clock.flush_scheduled()
  expect.equality(fired, 1)
  expect.equality(scheduler.pending("target"), false)
end

T["E04 cancel suppresses queued main-thread work"] = function()
  local clock = fake_clock()
  scheduler.use_clock(clock)
  local fired = 0
  scheduler.after("watch", 200, function()
    fired = fired + 1
  end)
  clock.advance(200)
  -- Timer fired and queued work on the main loop, but work has not run yet.
  scheduler.cancel("watch")
  clock.flush_scheduled()
  expect.equality(fired, 0)
  expect.equality(scheduler.pending("watch"), false)

  scheduler.after("watch", 200, function()
    fired = fired + 1
  end)
  clock.advance(100)
  scheduler.cancel("watch")
  clock.advance(500)
  clock.flush_scheduled()
  expect.equality(fired, 0)
end

T["cancelling one target does not affect another"] = function()
  local clock = fake_clock()
  scheduler.use_clock(clock)
  local fired = {}
  scheduler.after("a", 100, function()
    fired[#fired + 1] = "a"
  end)
  scheduler.after("b", 100, function()
    fired[#fired + 1] = "b"
  end)
  scheduler.cancel("a")
  clock.advance(100)
  clock.flush_scheduled()
  expect.equality(fired, { "b" })
end

T["timer replacement keeps only the latest callback"] = function()
  local clock = fake_clock()
  scheduler.use_clock(clock)
  local count = 0
  scheduler.after("k", 50, function()
    count = count + 10
  end)
  scheduler.after("k", 50, function()
    count = count + 1
  end)
  clock.advance(49)
  expect.equality(count, 0)
  clock.advance(1)
  clock.flush_scheduled()
  expect.equality(count, 1)
end

return T
