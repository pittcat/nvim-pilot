local MiniTest = require("mini.test")
local expect = MiniTest.expect
local events = require("nvim-pilot.cockpit.events")
local blackbox = require("nvim-pilot.cockpit.blackbox")

local function reset_all()
  events.reset()
  blackbox.reset()
  blackbox.configure({
    enabled = true,
    capacity = 5000,
    max_bytes = 2097152,
    max_event_bytes = 4096,
  })
end

local T = MiniTest.new_set({
  hooks = {
    pre_case = reset_all,
    post_case = reset_all,
  },
})

T["E03 subscriber error is isolated and dispose is idempotent"] = function()
  local disposed_errors = 0
  local first = events.subscribe(function(event)
    expect.equality(event.kind, "test.event")
    error("subscriber boom")
  end)
  expect.equality(type(first), "function")
  local second_count = 0
  local second = events.subscribe(function(event)
    if event.kind == "test.event" then
      second_count = second_count + 1
    end
    if event.kind == "subscriber.error" then
      disposed_errors = disposed_errors + 1
    end
  end)
  events.emit({ kind = "test.event", details = { count = 1 } })
  expect.equality(second_count, 1)
  expect.equality(disposed_errors, 1)
  local stats = events.stats()
  expect.equality(stats.subscriber_errors, 1)
  expect.equality(second(), true)
  expect.equality(second(), false)
  first()
  events.emit({ kind = "test.event", details = { count = 2 } })
  expect.equality(second_count, 1)
  expect.equality(events.stats().subscriber_errors, 1)
end

T["E05 subscriber can dispose itself without skipping others"] = function()
  local got_self = 0
  local got_two = 0
  local got_three = 0
  local dispose_self
  dispose_self = events.subscribe(function(event)
    if event.kind == "self.cancel" then
      got_self = got_self + 1
      dispose_self()
      dispose_self()
    end
  end)
  local d2 = events.subscribe(function(event)
    if event.kind == "self.cancel" then
      got_two = got_two + 1
    end
  end)
  local d3 = events.subscribe(function(event)
    if event.kind == "self.cancel" then
      got_three = got_three + 1
    end
  end)
  events.emit({ kind = "self.cancel" })
  expect.equality(got_self, 1)
  expect.equality(got_two, 1)
  expect.equality(got_three, 1)
  events.emit({ kind = "self.cancel" })
  expect.equality(got_self, 1)
  expect.equality(got_two, 2)
  expect.equality(got_three, 2)
  expect.equality(events.stats().subscribers, 2)
  d2()
  d3()
end

T["reentrant events are queued in order and recorded"] = function()
  reset_all()
  local seen = {}
  events.subscribe(function(event)
    if event.kind == "outer" then
      seen[#seen + 1] = event.kind .. ":" .. tostring(event.seq)
      events.emit({ kind = "inner" })
      seen[#seen + 1] = "after-inner-emit"
    elseif event.kind == "inner" then
      seen[#seen + 1] = event.kind .. ":" .. tostring(event.seq)
    end
  end)
  events.emit({ kind = "outer" })
  expect.equality(seen[1]:find("outer:", 1, true), 1)
  expect.equality(seen[2], "after-inner-emit")
  expect.equality(seen[3]:find("inner:", 1, true), 1)
  local page = events.query()
  expect.equality(#page.events, 2)
  expect.equality(page.events[1].kind, "outer")
  expect.equality(page.events[2].kind, "inner")
  expect.equality(page.events[2].seq > page.events[1].seq, true)
end

T["reentrant queue caps length and records drops"] = function()
  reset_all()
  local dispose = events.subscribe(function(event)
    if event.kind == "flood.start" then
      for index = 1, 200 do
        events.emit({ kind = "flood.item", details = { count = index } })
      end
    end
  end)
  events.emit({ kind = "flood.start" })
  dispose()
  local stats = events.stats()
  expect.equality(stats.queue_dropped > 0, true)
  expect.equality(stats.emitted >= 2, true)
end

T["B05 query returns independent deep copies"] = function()
  reset_all()
  events.emit({
    kind = "reload.ok",
    target = "demo_panel",
    details = { path = "lua/demo_panel/init.lua", count = 1, paths = { "a.lua" } },
  })
  local first = events.query()
  local event = first.events[1]
  expect.equality(type(event.monotonic_ns), "string")
  expect.equality(event.monotonic_ns:match("^%d+$") ~= nil, true)
  event.details.path = "changed.lua"
  event.details.count = 99
  event.details.paths[1] = "changed.lua"
  event.level = "debug"
  local second = events.query()
  expect.equality(second.events[1].details.path, "lua/demo_panel/init.lua")
  expect.equality(second.events[1].details.count, 1)
  expect.equality(second.events[1].details.paths[1], "a.lua")
  expect.equality(second.events[1].level, "info")
  -- Export is unchanged as well.
  local dir = vim.fn.tempname()
  local path, err = blackbox.export(dir)
  expect.equality(err, nil)
  local handle = assert(io.open(path, "r"))
  local raw = handle:read("*a")
  handle:close()
  expect.equality(raw:find("changed.lua", 1, true), nil)
  expect.equality(raw:find("lua/demo_panel/init.lua", 1, true) ~= nil, true)
  vim.fn.delete(dir, "rf")
end

T["B02 redaction, freeze, export privacy and resume gap"] = function()
  reset_all()
  events.subscribe(function(event)
    if event.kind == "trigger" then
      error("FAKE_TOKEN=sk_live_SECRET_0001 body=secret body text")
    end
  end)
  events.emit({
    kind = "trigger",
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
  -- The subscriber error auto-freezes the blackbox after recording the error.
  expect.equality(blackbox.is_frozen(), true)
  expect.equality(events.query().events[1].details.path, "<absolute-path>")
  expect.equality(events.query().events[1].details.module, "<redacted>")
  expect.equality(events.query().events[1].details.paths[1], "<absolute-path>")
  expect.equality(events.query().events[1].details.paths[2], "<redacted>")
  expect.equality(events.query().events[1].details.paths[3], "lua/demo_panel/init.lua")
  expect.equality(events.query().events[1].details.token, nil)
  local before = #events.query().events
  events.emit({ kind = "after.freeze", details = { count = 1 } })
  expect.equality(#events.query().events, before)
  expect.equality(blackbox.stats().gap, 1)

  local dir = vim.fn.tempname()
  local path = assert(blackbox.export(dir))
  local handle = assert(io.open(path, "r"))
  local raw = handle:read("*a")
  handle:close()
  expect.equality(raw:find("FAKE_TOKEN", 1, true), nil)
  expect.equality(raw:find("secret body text", 1, true), nil)
  expect.equality(raw:find("/tmp/private", 1, true), nil)
  expect.equality(raw:find("raw exception text", 1, true), nil)
  expect.equality(raw:find("lua/demo_panel/init.lua", 1, true) ~= nil, true)
  vim.fn.delete(dir, "rf")

  local ok, gap = events.resume()
  expect.equality(ok, true)
  expect.equality(gap, 1)
  local page = events.query()
  local last = page.events[#page.events]
  expect.equality(last.kind, "blackbox.resumed")
  expect.equality(last.details.gap, 1)
  expect.equality(blackbox.is_frozen(), false)
  events.emit({ kind = "after.resume" })
  local final = events.query()
  expect.equality(final.events[#final.events].kind, "after.resume")
end

T["B01 query pagination respects after_seq and max page size"] = function()
  reset_all()
  blackbox.configure({ enabled = true, capacity = 1000, max_bytes = 1024 * 1024 })
  for index = 1, 250 do
    events.emit({ kind = "page.event", details = { count = index } })
  end
  local first = events.query({ after_seq = 0, limit = 500 })
  expect.equality(#first.events, 200)
  expect.equality(first.limit, 200)
  expect.equality(first.has_more, true)
  expect.equality(first.events[1].seq, 1)
  expect.equality(first.events[200].seq, 200)
  local second = events.query({ after_seq = first.next_after_seq, limit = 200 })
  expect.equality(#second.events, 50)
  expect.equality(second.has_more, false)
  expect.equality(second.events[1].seq, 201)
  expect.equality(second.events[50].seq, 250)
  local third = events.query({ after_seq = 250 })
  expect.equality(#third.events, 0)
end

return T
