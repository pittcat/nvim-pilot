local util = require("nvim-pilot.cockpit.util")

local M = {}
M.__index = M

local function encode(value)
  local ok, encoded = pcall(vim.json.encode, value)
  if ok and type(encoded) == "string" then
    return encoded
  end
  return nil
end

local function clamp_value(value, max_str, max_list, depth)
  local kind = type(value)
  if kind == "string" then
    return util.utf8_truncate(value, max_str, "…")
  elseif kind == "number" or kind == "boolean" then
    return value
  elseif kind == "table" and depth < 6 then
    local copy = {}
    local count = 0
    for key, item in pairs(value) do
      count = count + 1
      -- Never drop top-level event envelope fields; only bound nested values.
      if depth > 0 and count > max_list * 4 then
        break
      end
      if type(key) == "string" then
        local key_copy = util.utf8_truncate(key, math.max(8, math.floor(max_str / 4)), "")
        copy[key_copy] = clamp_value(item, max_str, max_list, depth + 1)
      elseif type(key) == "number" and key >= 1 and key <= max_list then
        copy[key] = clamp_value(item, max_str, max_list, depth + 1)
      end
    end
    return copy
  elseif kind == "table" then
    return {}
  end
  return nil
end

local function fit_event(event, limit)
  local copy = util.deepcopy(event)
  local encoded = encode(copy)
  if encoded and #encoded <= limit then
    return copy, encoded, false
  end
  local sizes = { 2048, 1024, 512, 256, 128, 64, 32, 16, 8, 4 }
  local list_sizes = { 32, 16, 8, 4, 2, 1 }
  for _, max_str in ipairs(sizes) do
    for _, max_list in ipairs(list_sizes) do
      local candidate = clamp_value(event, max_str, max_list, 0)
      local text = encode(candidate)
      if text and #text <= limit then
        return candidate, text, true
      end
    end
  end
  -- Last-resort minimal structural event that is always valid JSON.
  local minimal = {
    schema_version = event.schema_version or 1,
    seq = event.seq,
    monotonic_ns = event.monotonic_ns,
    kind = util.utf8_truncate(tostring(event.kind or "unknown"), 64, ""),
    level = util.utf8_truncate(tostring(event.level or "info"), 16, ""),
    source = util.utf8_truncate(tostring(event.source or "core"), 64, ""),
    details = { truncated = true },
  }
  local text = encode(minimal)
  if not text then
    minimal.details = {}
    text = encode(minimal)
  end
  return minimal, text, true
end

function M.new(opts)
  opts = opts or {}
  local max_bytes = math.max(1, opts.max_bytes or 2097152)
  local max_event_bytes = math.min(math.max(1, opts.max_event_bytes or 4096), max_bytes)
  local self = setmetatable({
    capacity = math.max(1, opts.capacity or 5000),
    max_bytes = max_bytes,
    max_event_bytes = max_event_bytes,
    items = {},
    head = 1,
    tail = 0,
    bytes = 0,
    dropped = 0,
    evicted = 0,
    truncated = 0,
    total = 0,
  }, M)
  return self
end

function M:count()
  if self.tail < self.head then
    return 0
  end
  return self.tail - self.head + 1
end

function M:_compact()
  local count = self:count()
  if self.head > 256 and self.head * 2 > self.tail then
    local compacted = {}
    for index = self.head, self.tail do
      compacted[#compacted + 1] = self.items[index]
    end
    self.items = compacted
    self.head = 1
    self.tail = count
  end
end

function M:push(event)
  local fitted, encoded, changed = fit_event(event, self.max_event_bytes)
  if not encoded then
    return nil
  end
  if changed then
    self.truncated = self.truncated + 1
  end
  local size = #encoded
  while self:count() >= 1 do
    if self:count() + 1 <= self.capacity and self.bytes + size <= self.max_bytes then
      break
    end
    local oldest = self.items[self.head]
    self.items[self.head] = nil
    self.bytes = math.max(0, self.bytes - #oldest.encoded)
    self.head = self.head + 1
    self.dropped = self.dropped + 1
    self.evicted = self.evicted + 1
  end
  self.tail = self.tail + 1
  self.items[self.tail] = { event = fitted, encoded = encoded }
  self.bytes = self.bytes + size
  self.total = self.total + 1
  self:_compact()
  return fitted, encoded
end

function M:list()
  local out = {}
  for index = self.head, self.tail do
    out[#out + 1] = self.items[index].event
  end
  return out
end

function M:stats()
  return {
    count = self:count(),
    bytes = self.bytes,
    capacity = self.capacity,
    max_bytes = self.max_bytes,
    max_event_bytes = self.max_event_bytes,
    dropped = self.dropped,
    evicted = self.evicted,
    truncated = self.truncated,
    total = self.total,
  }
end

function M:clear()
  self.items = {}
  self.head = 1
  self.tail = 0
  self.bytes = 0
  self.dropped = 0
  self.evicted = 0
  self.truncated = 0
  self.total = 0
end

return M
