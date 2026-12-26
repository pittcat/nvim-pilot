local util = require("nvim-pilot.cockpit.util")

local M = {}

M._state = {
  active = {}, -- target -> key -> resource
  current_generation = {}, -- target -> generation
  failures = {}, -- target -> list
  created = 0,
  released = 0,
}

local function resource_key(entry)
  return tostring(entry.type) .. ":" .. tostring(entry.id)
end

local function copy_snapshot_entry(entry)
  return {
    target = entry.target,
    type = entry.type,
    id = entry.id,
    source = entry.source,
    generation = entry.generation,
  }
end

function M.reset()
  M._state.active = {}
  M._state.current_generation = {}
  M._state.failures = {}
  M._state.created = 0
  M._state.released = 0
end

function M.set_generation(target, generation)
  M._state.current_generation[target] = generation
end

function M.get_generation(target)
  return M._state.current_generation[target]
end

function M.register(target, generation, entry)
  if type(target) ~= "string" or target == "" then
    error("nvim-pilot.cockpit.resources.register: target must be a non-empty string", 2)
  end
  if type(generation) ~= "number" then
    error("nvim-pilot.cockpit.resources.register: generation must be a number", 2)
  end
  if type(entry) ~= "table" or type(entry.type) ~= "string" or entry.id == nil then
    error("nvim-pilot.cockpit.resources.register: entry requires type and id", 2)
  end
  local state = M._state
  local target_resources = state.active[target]
  if not target_resources then
    target_resources = {}
    state.active[target] = target_resources
  end
  local key = resource_key(entry)
  if target_resources[key] then
    local existing = target_resources[key]
    error(
      ("nvim-pilot.cockpit: resource collision %s (type=%s id=%s existing source=%s generation=%s)"):format(
        key,
        tostring(entry.type),
        tostring(entry.id),
        tostring(existing.source),
        tostring(existing.generation)
      ),
      2
    )
  end
  local stored = {
    target = target,
    generation = generation,
    type = entry.type,
    id = tostring(entry.id),
    source = entry.source or "unknown:0",
  }
  target_resources[key] = stored
  state.created = state.created + 1
  return stored
end

function M.release(target, generation, resource_type, resource_id, failure)
  local state = M._state
  local target_resources = state.active[target]
  if not target_resources then
    return false
  end
  local key = resource_key({ type = resource_type, id = resource_id })
  local existing = target_resources[key]
  if not existing then
    return false
  end
  target_resources[key] = nil
  if next(target_resources) == nil then
    state.active[target] = nil
  end
  state.released = state.released + 1
  if failure then
    local list = state.failures[target]
    if not list then
      list = {}
      state.failures[target] = list
    end
    list[#list + 1] = {
      target = target,
      generation = failure.generation or generation or existing.generation,
      type = failure.type or resource_type,
      id = failure.id or tostring(resource_id),
      source = failure.source or existing.source,
      error_kind = failure.error_kind or "runtime_error",
    }
    if #list > 100 then
      table.remove(list, 1)
    end
  end
  return true
end

function M.forget_target(target)
  M._state.active[target] = nil
  M._state.current_generation[target] = nil
  M._state.failures[target] = nil
end

local function unmanaged_summary(managed_counts)
  local totals = {
    windows = 0,
    buffers = 0,
    autocmds = 0,
  }
  local ok, result = pcall(function()
    return {
      windows = #vim.api.nvim_list_wins(),
      buffers = #vim.api.nvim_list_bufs(),
      autocmds = #vim.api.nvim_get_autocmds({}),
    }
  end)
  if ok and type(result) == "table" then
    totals = result
  end
  return {
    total_windows = totals.windows,
    total_buffers = totals.buffers,
    total_autocmds = totals.autocmds,
    managed_windows = managed_counts.window or 0,
    managed_buffers = managed_counts.buffer or 0,
    managed_autocmds = managed_counts.autocmd or 0,
    unmanaged_windows = math.max(0, totals.windows - (managed_counts.window or 0)),
    unmanaged_buffers = math.max(0, totals.buffers - (managed_counts.buffer or 0)),
    unmanaged_autocmds = math.max(0, totals.autocmds - (managed_counts.autocmd or 0)),
  }
end

function M.snapshot(target_name)
  if target_name ~= nil and type(target_name) ~= "string" then
    error("nvim-pilot.cockpit.resources.snapshot: target name must be a string or nil", 2)
  end
  local state = M._state
  local names = {}
  if target_name ~= nil then
    names[1] = target_name
  else
    for name in pairs(state.active) do
      names[#names + 1] = name
    end
    for name in pairs(state.current_generation) do
      if not state.active[name] then
        names[#names + 1] = name
      end
    end
    table.sort(names)
  end
  local active = {}
  local by_type = {}
  local by_generation = {}
  local by_source = {}
  local active_generations = {}
  local global_counts = {}
  for _, name in ipairs(names) do
    for name2, list in pairs(state.active) do
      if target_name == nil or name2 == name then
        local _ = list
      end
    end
  end
  local function add_from(name)
    local target_resources = state.active[name]
    if not target_resources then
      return
    end
    for _, entry in pairs(target_resources) do
      local item = copy_snapshot_entry(entry)
      active[#active + 1] = item
      by_type[entry.type] = (by_type[entry.type] or 0) + 1
      local gen_key = tostring(entry.generation)
      by_generation[gen_key] = (by_generation[gen_key] or 0) + 1
      by_source[entry.source] = (by_source[entry.source] or 0) + 1
      active_generations[entry.generation] = true
      -- Global managed counts are used for the unmanaged scope summary.
      global_counts[entry.type] = (global_counts[entry.type] or 0) + 1
    end
  end
  if target_name ~= nil then
    add_from(target_name)
  else
    for name in pairs(state.active) do
      add_from(name)
    end
  end
  table.sort(active, function(a, b)
    if a.type ~= b.type then
      return a.type < b.type
    end
    if a.id ~= b.id then
      return a.id < b.id
    end
    return tostring(a.generation) < tostring(b.generation)
  end)
  local old_generations = {}
  if target_name ~= nil then
    local current = state.current_generation[target_name] or 0
    for generation, _ in pairs(active_generations) do
      if generation < current then
        old_generations[#old_generations + 1] = generation
      end
    end
  else
    for name, resources in pairs(state.active) do
      local current = state.current_generation[name] or 0
      for _, entry in pairs(resources) do
        if entry.generation < current then
          old_generations[#old_generations + 1] = entry.generation
          break
        end
      end
    end
  end
  table.sort(old_generations)
  local active_generation_list = {}
  for generation in pairs(active_generations) do
    active_generation_list[#active_generation_list + 1] = generation
  end
  table.sort(active_generation_list)
  local failures = target_name and util.deepcopy(state.failures[target_name] or {}) or {}

  local managed_for_unmanaged = {}
  if target_name ~= nil then
    managed_for_unmanaged = global_counts
  else
    for name, resources in pairs(state.active) do
      local _ = resources
      local _ = name
    end
    for target, resources in pairs(state.active) do
      local _ = target
      for _, entry in pairs(resources) do
        managed_for_unmanaged[entry.type] = (managed_for_unmanaged[entry.type] or 0) + 1
      end
    end
  end

  return {
    target = target_name,
    generation = target_name and (state.current_generation[target_name] or 0) or nil,
    current_generation = target_name and (state.current_generation[target_name] or 0) or 0,
    active = active,
    total = #active,
    counts = {
      total = #active,
      by_type = by_type,
      by_generation = by_generation,
      by_source = by_source,
    },
    by_type = by_type,
    by_generation = by_generation,
    by_source = by_source,
    active_generations = active_generation_list,
    old_generations = old_generations,
    old_generation_active = #old_generations > 0,
    failures = failures,
    unmanaged = unmanaged_summary(managed_for_unmanaged),
  }
end

local function key_of(entry)
  return table.concat({
    tostring(entry.type),
    tostring(entry.id),
    tostring(entry.source),
    tostring(entry.generation),
  }, "|")
end

function M.diff(before, after)
  if type(before) == "string" then
    before = M.snapshot(before)
  end
  if type(after) == "string" then
    after = M.snapshot(after)
  end
  if type(before) ~= "table" or type(after) ~= "table" then
    error("nvim-pilot.cockpit.resources.diff: expected two snapshots or target names", 2)
  end
  local before_map = {}
  for _, entry in ipairs(before.active or {}) do
    before_map[key_of(entry)] = entry
  end
  local after_map = {}
  for _, entry in ipairs(after.active or {}) do
    after_map[key_of(entry)] = entry
  end
  local result = {
    added = 0,
    removed = 0,
    delta = 0,
    by_type = {},
    by_source = {},
    by_generation = {},
    warnings = {},
  }
  local function type_bucket(resource_type)
    local bucket = result.by_type[resource_type]
    if not bucket then
      bucket = { added = 0, removed = 0, delta = 0 }
      result.by_type[resource_type] = bucket
    end
    return bucket
  end
  local function source_bucket(source)
    local bucket = result.by_source[source]
    if not bucket then
      bucket = { added = 0, removed = 0 }
      result.by_source[source] = bucket
    end
    return bucket
  end
  local function generation_bucket(generation)
    local key = tostring(generation)
    local bucket = result.by_generation[key]
    if not bucket then
      bucket = { added = 0, removed = 0, before = 0, after = 0 }
      result.by_generation[key] = bucket
    end
    return bucket
  end
  for key, entry in pairs(before_map) do
    generation_bucket(entry.generation).before = generation_bucket(entry.generation).before + 1
    if not after_map[key] then
      result.removed = result.removed + 1
      type_bucket(entry.type).removed = type_bucket(entry.type).removed + 1
      source_bucket(entry.source).removed = source_bucket(entry.source).removed + 1
      generation_bucket(entry.generation).removed = generation_bucket(entry.generation).removed + 1
    end
  end
  for key, entry in pairs(after_map) do
    generation_bucket(entry.generation).after = generation_bucket(entry.generation).after + 1
    if not before_map[key] then
      result.added = result.added + 1
      type_bucket(entry.type).added = type_bucket(entry.type).added + 1
      source_bucket(entry.source).added = source_bucket(entry.source).added + 1
      generation_bucket(entry.generation).added = generation_bucket(entry.generation).added + 1
    end
  end
  result.delta = result.added - result.removed
  for _, bucket in pairs(result.by_type) do
    bucket.delta = bucket.added - bucket.removed
  end
  result.old_generation_active = after.old_generation_active == true
  result.old_generations = util.deepcopy(after.old_generations or {})
  if result.old_generation_active then
    result.warnings[#result.warnings + 1] = "old generation still active: "
      .. table.concat(result.old_generations, ",")
  end
  result.suspected_growth = (after.total or 0) > (before.total or 0)
  if result.suspected_growth then
    result.warnings[#result.warnings + 1] =
      "resource count grew; suspected growth (unconfirmed, see unmanaged scope)"
  end
  result.unmanaged = util.deepcopy(after.unmanaged or {})
  return result
end

function M.stats()
  local counts = {}
  local total = 0
  for _, resources in pairs(M._state.active) do
    for _, entry in pairs(resources) do
      total = total + 1
      counts[entry.type] = (counts[entry.type] or 0) + 1
    end
  end
  return {
    total = total,
    by_type = counts,
    created = M._state.created,
    released = M._state.released,
    generations = util.deepcopy(M._state.current_generation),
  }
end

return M
