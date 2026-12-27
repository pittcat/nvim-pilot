local uv = vim.uv or vim.loop
local util = require("nvim-pilot.cockpit.util")

local M = {}

local TERMINAL = {
  ok = true,
  precheck_failed = true,
  recovered = true,
  restart_required = true,
}

M._state = {
  next_id = 0,
  max_completed = 100,
  records = {},
  order = {},
  last_by_target = {},
}

function M.configure(opts)
  opts = opts or {}
  if opts.max_completed ~= nil then
    if type(opts.max_completed) ~= "number" or opts.max_completed < 1 then
      error("nvim-pilot.cockpit.runs.configure: max_completed must be >= 1", 2)
    end
    M._state.max_completed = math.floor(opts.max_completed)
    M:_evict()
  end
end

function M.reset()
  M._state.next_id = 0
  M._state.records = {}
  M._state.order = {}
  M._state.last_by_target = {}
end

function M._now_ns()
  return string.format("%.0f", uv.hrtime())
end

function M.start(fields)
  fields = fields or {}
  local state = M._state
  state.next_id = state.next_id + 1
  local run_id = state.next_id
  local record = {
    found = true,
    run_id = run_id,
    target = fields.target,
    trigger = fields.trigger or "manual",
    status = "running",
    revision = fields.revision,
    previous_revision = fields.previous_revision,
    generation = fields.generation,
    previous_generation = fields.previous_generation,
    changed_paths = fields.changed_paths and util.deepcopy(fields.changed_paths) or {},
    started_ns = M._now_ns(),
  }
  state.records[run_id] = record
  state.order[#state.order + 1] = run_id
  if fields.target then
    state.last_by_target[fields.target] = run_id
  end
  return util.deepcopy(record)
end

function M.finish(run_id, status, fields)
  if not TERMINAL[status] then
    error("nvim-pilot.cockpit.runs.finish: invalid terminal status " .. tostring(status), 2)
  end
  local record = M._state.records[run_id]
  if not record then
    return nil, "not_found"
  end
  if record.status ~= "running" then
    return util.deepcopy(record)
  end
  record.status = status
  record.finished_ns = M._now_ns()
  if fields then
    for key, value in pairs(fields) do
      if key ~= "run_id" and key ~= "found" and key ~= "status" then
        record[key] = util.deepcopy(value)
      end
    end
  end
  M:_evict()
  return util.deepcopy(record)
end

function M._evict()
  local state = M._state
  local completed = {}
  for _, run_id in ipairs(state.order) do
    local record = state.records[run_id]
    if record and record.status ~= "running" then
      completed[#completed + 1] = run_id
    end
  end
  local excess = #completed - state.max_completed
  if excess <= 0 then
    return
  end
  local remove = {}
  for index = 1, excess do
    remove[completed[index]] = true
  end
  local new_order = {}
  for _, run_id in ipairs(state.order) do
    if remove[run_id] then
      state.records[run_id] = nil
    else
      new_order[#new_order + 1] = run_id
    end
  end
  state.order = new_order
end

function M.get(run_id)
  if run_id == nil then
    return { found = false, reason = "not_found" }
  end
  local record = M._state.records[run_id]
  if not record then
    return { found = false, reason = "not_found" }
  end
  return util.deepcopy(record)
end

function M.last_for(target)
  local cached = M._state.last_by_target[target]
  if cached and M._state.records[cached] then
    return cached
  end
  for index = #M._state.order, 1, -1 do
    local run_id = M._state.order[index]
    local record = M._state.records[run_id]
    if record and record.target == target then
      M._state.last_by_target[target] = run_id
      return run_id
    end
  end
  M._state.last_by_target[target] = nil
  return nil
end

function M.count()
  local count = 0
  for _ in pairs(M._state.records) do
    count = count + 1
  end
  return count
end

return M
