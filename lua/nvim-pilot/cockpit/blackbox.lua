local Ring = require("nvim-pilot.cockpit.ring")
local exporter = require("nvim-pilot.cockpit.export")
local util = require("nvim-pilot.cockpit.util")

local M = {}

local MAX_PAGE = 200

local CRITICAL_KINDS = {
  ["subscriber.error"] = true,
  ["runtime.error"] = true,
  ["callback.error"] = true,
}

M._state = {
  enabled = true,
  frozen = false,
  frozen_auto = false,
  frozen_reason = nil,
  gap = 0,
  ring = nil,
  options = nil,
  recorded = 0,
  closed_skipped = 0,
  frozen_skipped = 0,
  auto_freezes = 0,
}

local function ensure_ring(opts)
  local state = M._state
  local options = {
    capacity = opts.capacity or 5000,
    max_bytes = opts.max_bytes or 2097152,
    max_event_bytes = math.min(opts.max_event_bytes or 4096, opts.max_bytes or 2097152),
  }
  local previous = state.options
  local storage_changed = state.ring == nil
    or previous == nil
    or previous.capacity ~= options.capacity
    or previous.max_bytes ~= options.max_bytes
    or previous.max_event_bytes ~= options.max_event_bytes
  if storage_changed then
    state.ring = Ring.new(options)
    state.options = options
    state.frozen = false
    state.frozen_auto = false
    state.frozen_reason = nil
    state.gap = 0
  end
end

function M.configure(opts)
  opts = opts or {}
  local state = M._state
  local was_enabled = state.enabled
  ensure_ring(opts)
  state.enabled = opts.enabled ~= false
  if not was_enabled and state.enabled and state.options then
    -- Reopening recording starts a fresh gap accounting window.
    if state.frozen and not state.frozen_auto then
      state.frozen = false
      state.frozen_reason = nil
      state.gap = 0
    end
  end
  return M.stats()
end

function M.reset()
  local state = M._state
  state.enabled = true
  state.frozen = false
  state.frozen_auto = false
  state.frozen_reason = nil
  state.gap = 0
  state.ring = nil
  state.options = nil
  state.recorded = 0
  state.closed_skipped = 0
  state.frozen_skipped = 0
  state.auto_freezes = 0
end

function M.record(event)
  local state = M._state
  if not state.enabled then
    state.closed_skipped = state.closed_skipped + 1
    return false, "closed"
  end
  if state.frozen then
    state.gap = state.gap + 1
    state.frozen_skipped = state.frozen_skipped + 1
    return false, "frozen"
  end
  if not state.ring then
    ensure_ring({})
  end
  local stored = state.ring:push(event)
  if not stored then
    return false, "encode_failed"
  end
  state.recorded = state.recorded + 1
  if event.level == "error" and CRITICAL_KINDS[event.kind] then
    state.frozen = true
    state.frozen_auto = true
    state.frozen_reason = event.kind
    state.gap = 0
    state.auto_freezes = state.auto_freezes + 1
  end
  return true, nil
end

function M.freeze()
  local state = M._state
  if state.frozen then
    return true
  end
  state.frozen = true
  state.frozen_auto = false
  state.frozen_reason = "manual"
  state.gap = 0
  return true
end

function M.unfreeze()
  local state = M._state
  if not state.frozen then
    return true, 0
  end
  local gap = state.gap
  state.frozen = false
  state.frozen_auto = false
  state.frozen_reason = nil
  state.gap = 0
  return true, gap
end

function M.is_frozen()
  return M._state.frozen == true
end

function M.is_enabled()
  return M._state.enabled == true
end

function M.gap()
  return M._state.gap or 0
end

function M.query(opts)
  opts = opts or {}
  if type(opts) ~= "table" then
    error("nvim-pilot.cockpit.events.query: opts must be a table", 2)
  end
  local after_seq = opts.after_seq or 0
  if type(after_seq) ~= "number" or after_seq < 0 or math.floor(after_seq) ~= after_seq then
    error("nvim-pilot.cockpit.events.query: after_seq must be an integer >= 0", 2)
  end
  local limit = opts.limit or MAX_PAGE
  if type(limit) ~= "number" or limit < 1 or math.floor(limit) ~= limit then
    error("nvim-pilot.cockpit.events.query: limit must be an integer >= 1", 2)
  end
  if limit > MAX_PAGE then
    limit = MAX_PAGE
  end
  for _, field in ipairs({ "target", "kind", "level" }) do
    if opts[field] ~= nil and type(opts[field]) ~= "string" then
      error(("nvim-pilot.cockpit.events.query: %s must be a string"):format(field), 2)
    end
  end
  local state = M._state
  local all = state.ring and state.ring:list() or {}
  local selected = {}
  local has_more = false
  local next_after_seq = after_seq
  for _, event in ipairs(all) do
    local matches = event.seq > after_seq
      and (opts.target == nil or event.target == opts.target)
      and (opts.kind == nil or event.kind == opts.kind)
      and (opts.level == nil or event.level == opts.level)
    if matches then
      if #selected < limit then
        selected[#selected + 1] = util.deepcopy(event)
        next_after_seq = event.seq
      else
        has_more = true
        break
      end
    end
  end
  return {
    events = selected,
    after_seq = after_seq,
    limit = limit,
    returned = #selected,
    next_after_seq = next_after_seq,
    has_more = has_more,
    total = #all,
    recording = {
      enabled = state.enabled,
      frozen = state.frozen,
      gap = state.gap,
    },
  }
end

function M.export(dir)
  local state = M._state
  local events = state.ring and state.ring:list() or {}
  local path, err = exporter.export(events, dir and { dir = dir } or nil)
  return path, err
end

function M.stats()
  local state = M._state
  local ring_stats = state.ring and state.ring:stats()
    or {
      count = 0,
      bytes = 0,
      capacity = state.options and state.options.capacity or 0,
      max_bytes = state.options and state.options.max_bytes or 0,
      max_event_bytes = state.options and state.options.max_event_bytes or 0,
      dropped = 0,
      evicted = 0,
      truncated = 0,
      total = 0,
    }
  return {
    enabled = state.enabled,
    frozen = state.frozen,
    frozen_auto = state.frozen_auto,
    frozen_reason = state.frozen_reason,
    gap = state.gap,
    recorded = state.recorded,
    closed_skipped = state.closed_skipped,
    frozen_skipped = state.frozen_skipped,
    auto_freezes = state.auto_freezes,
    count = ring_stats.count,
    bytes = ring_stats.bytes,
    capacity = ring_stats.capacity,
    max_bytes = ring_stats.max_bytes,
    max_event_bytes = ring_stats.max_event_bytes,
    dropped = ring_stats.dropped,
    evicted = ring_stats.evicted,
    truncated = ring_stats.truncated,
    total = ring_stats.total,
  }
end

return M
