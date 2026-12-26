local MiniTest = require("mini.test")
local expect = MiniTest.expect
local Ring = require("nvim-pilot.cockpit.ring")

local function make_event(seq, text)
  return {
    schema_version = 1,
    seq = seq,
    monotonic_ns = tostring(seq),
    kind = "test.event",
    level = "info",
    source = "unit",
    details = { path = "lua/demo_panel/init.lua", module = "demo_panel" },
    payload = text,
  }
end

local function valid_utf8(text)
  local index = 1
  local length = #text
  while index <= length do
    local byte = text:byte(index)
    local size
    if byte < 0x80 then
      size = 1
    elseif byte >= 0xC2 and byte <= 0xDF then
      size = 2
    elseif byte >= 0xE0 and byte <= 0xEF then
      size = 3
    elseif byte >= 0xF0 and byte <= 0xF4 then
      size = 4
    else
      return false
    end
    if index + size - 1 > length then
      return false
    end
    for offset = 1, size - 1 do
      local continuation = text:byte(index + offset)
      if not continuation or continuation < 0x80 or continuation > 0xBF then
        return false
      end
    end
    index = index + size
  end
  return true
end

local T = MiniTest.new_set()

T["capacity eviction keeps newest events and counts dropped"] = function()
  local ring = Ring.new({ capacity = 5, max_bytes = 1024 * 1024, max_event_bytes = 4096 })
  for seq = 1, 12 do
    ring:push(make_event(seq, "short"))
  end
  local stats = ring:stats()
  expect.equality(stats.count, 5)
  expect.equality(stats.dropped, 7)
  expect.equality(stats.evicted, 7)
  expect.equality(stats.total, 12)
  local events = ring:list()
  expect.equality(#events, 5)
  for index, event in ipairs(events) do
    expect.equality(event.seq, index + 7)
  end
  expect.equality(stats.bytes <= stats.max_bytes, true)
  -- Evicted slots are cleared immediately so stale event payloads are not
  -- retained between compactions.
  expect.equality(ring.items[ring.head - 1], nil)
  expect.equality(ring:count(), 5)
end

T["byte limit bounds encoded payload with multibyte strings"] = function()
  local ring = Ring.new({ capacity = 100, max_bytes = 2048, max_event_bytes = 512 })
  local long = string.rep("中文标题😀", 80)
  for seq = 1, 30 do
    ring:push(make_event(seq, long .. tostring(seq)))
  end
  local stats = ring:stats()
  expect.equality(stats.bytes <= stats.max_bytes, true)
  expect.equality(stats.count >= 1, true)
  expect.equality(stats.dropped, 30 - stats.count)
  local last_seq = 0
  for _, event in ipairs(ring:list()) do
    expect.equality(type(event.seq), "number")
    expect.equality(type(event.monotonic_ns), "string")
    expect.equality(event.kind, "test.event")
    expect.equality(event.level, "info")
    expect.equality(event.source, "unit")
    expect.equality(event.seq > last_seq, true)
    last_seq = event.seq
    local encoded = vim.json.encode(event)
    expect.equality(#encoded <= 512, true)
    expect.equality(valid_utf8(encoded), true)
    expect.equality(type(vim.json.decode(encoded)), "table")
  end
  expect.equality(stats.truncated, 30)
end

T["oversized event is truncated instead of dropped"] = function()
  local ring = Ring.new({ capacity = 10, max_bytes = 4096, max_event_bytes = 256 })
  local event = make_event(1, string.rep("x", 5000))
  local fitted, encoded = ring:push(event)
  expect.equality(type(fitted), "table")
  expect.equality(#encoded <= 256, true)
  expect.equality(type(vim.json.decode(encoded)), "table")
  local stats = ring:stats()
  expect.equality(stats.count, 1)
  expect.equality(stats.truncated, 1)
end

return T
