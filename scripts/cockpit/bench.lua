-- Performance measurements for nvim-cockpit (M5).
-- Usage: nvim --headless --clean -u tests/cockpit/minimal_init.lua -l scripts/cockpit/bench.lua --report=PATH
local uv = vim.uv or vim.loop
local report_path = nil
for _, value in ipairs(arg or {}) do
  if value:match("^%-%-report=") then
    report_path = value:sub(#"--report=" + 1)
  end
end

local root = vim.fn.tempname()
vim.fn.mkdir(root, "p")
vim.fn.system({ "cp", "-R", vim.fn.getcwd() .. "/tests/cockpit/fixtures/demo_panel/.", root .. "/" })

local blank_root = vim.fn.tempname()
vim.fn.mkdir(blank_root .. "/lua/blank_target", "p")
local blank_file = assert(io.open(blank_root .. "/lua/blank_target/init.lua", "wb"))
blank_file:write([[
local M = {}
local runtime = {}
function M.setup(scope, state)
  runtime.state = state or {}
  runtime.state.count = (runtime.state.count or 0) + 1
  runtime.scope = scope
end
function M.snapshot()
  return { count = runtime.state and runtime.state.count or 0 }
end
function M.health()
  return { ok = runtime.state ~= nil }
end
function M.teardown()
  runtime.state = nil
end
return M
]])
blank_file:close()

local cockpit = require("nvim-pilot.cockpit")
local events = require("nvim-pilot.cockpit.events")
local runs = require("nvim-pilot.cockpit.runs")
local targets = require("nvim-pilot.cockpit.targets")

local base_opts = {
  targets = {
    demo_panel = {
      root = root,
      entry = "demo_panel",
      modules = { "demo_panel", "demo_panel.ui" },
      mode = "managed",
      watch = true,
    },
    blank_target = {
      root = blank_root,
      entry = "blank_target",
      modules = { "blank_target" },
      mode = "managed",
      watch = false,
    },
  },
  reload = { debounce_ms = 200 },
  blackbox = { enabled = true, capacity = 5000, max_bytes = 2097152, max_event_bytes = 4096 },
}

local function now_ms()
  return uv.hrtime() / 1000000
end

local function percentile(sorted, p)
  local index = math.max(1, math.ceil(#sorted * p))
  return sorted[index]
end

local function stats(samples)
  local sorted = vim.deepcopy(samples)
  table.sort(sorted)
  local sum = 0
  for _, value in ipairs(sorted) do
    sum = sum + value
  end
  return {
    samples = #sorted,
    median_ms = sorted[math.ceil(#sorted * 0.5)],
    p95_ms = percentile(sorted, 0.95),
    max_ms = sorted[#sorted],
    min_ms = sorted[1],
    mean_ms = sum / #sorted,
  }
end

local function round(value, digits)
  local mult = 10 ^ (digits or 3)
  return math.floor(value * mult + 0.5) / mult
end

local function round_stats(st)
  local out = {}
  for key, value in pairs(st) do
    out[key] = type(value) == "number" and round(value, 3) or value
  end
  return out
end

local function demo_window()
  for _, win in ipairs(vim.api.nvim_list_wins()) do
    local buf = vim.api.nvim_win_get_buf(win)
    if vim.api.nvim_buf_is_valid(buf) and vim.bo[buf].filetype == "demo_panel" then
      return win, buf
    end
  end
  return nil, nil
end

local function demo_title()
  local _, buf = demo_window()
  if not buf then
    return nil
  end
  local lines = vim.api.nvim_buf_get_lines(buf, 0, 1, false)
  return lines[1]
end

local function write_source_title(title)
  local path = root .. "/lua/demo_panel/init.lua"
  local original_tab = vim.api.nvim_get_current_tabpage()
  local original_win = vim.api.nvim_get_current_win()
  vim.cmd("noautocmd tabnew")
  vim.cmd("noautocmd edit " .. vim.fn.fnameescape(path))
  local lines = vim.api.nvim_buf_get_lines(0, 0, -1, false)
  local pattern = 'M.default_title = "'
  for index, line in ipairs(lines) do
    local start_idx = line:find(pattern, 1, true)
    if start_idx then
      lines[index] = line:sub(1, start_idx + #pattern - 1) .. title .. '"\n'
      lines[index] = lines[index]:gsub("\n$", "")
      break
    end
  end
  vim.api.nvim_buf_set_lines(0, 0, -1, false, lines)
  vim.cmd("silent write")
  local buf = vim.api.nvim_get_current_buf()
  vim.cmd("noautocmd tabclose!")
  if vim.api.nvim_buf_is_valid(buf) then
    pcall(vim.api.nvim_buf_delete, buf, { force = true })
  end
  if vim.api.nvim_tabpage_is_valid(original_tab) then
    vim.api.nvim_set_current_tabpage(original_tab)
  end
  if vim.api.nvim_win_is_valid(original_win) then
    vim.api.nvim_set_current_win(original_win)
  end
end

cockpit.setup(base_opts)
assert(demo_title() == "Title: Alpha", "baseline title mismatch")

-- 1. Reload latency (100 samples after 10 warmups).
for _ = 1, 10 do
  local run_id = assert(cockpit.reload("demo_panel"))
  assert(cockpit.runs.get(run_id).status == "ok", "warmup reload failed")
end
local reload_samples = {}
for _ = 1, 100 do
  local started = now_ms()
  local run_id = assert(cockpit.reload("demo_panel"))
  local record = cockpit.runs.get(run_id)
  local duration = now_ms() - started
  assert(record.status == "ok", "reload failed: " .. tostring(record.status))
  reload_samples[#reload_samples + 1] = duration
end

-- Blank baseline target reload latency.
for _ = 1, 10 do
  local run_id = assert(cockpit.reload("blank_target"))
  assert(cockpit.runs.get(run_id).status == "ok", "blank warmup reload failed")
end
local blank_samples = {}
for _ = 1, 100 do
  local started = now_ms()
  local run_id = assert(cockpit.reload("blank_target"))
  local record = cockpit.runs.get(run_id)
  local duration = now_ms() - started
  assert(record.status == "ok", "blank reload failed")
  blank_samples[#blank_samples + 1] = duration
end

-- 2. Time from the last save to the visible title refresh (200 ms debounce included).
local save_samples = {}
local function run_save_round(expected_title, collect)
  local expected_line = "Title: " .. expected_title
  local started = now_ms()
  write_source_title(expected_title)
  local deadline = uv.hrtime() + 5000 * 1000000
  local ok = false
  while uv.hrtime() < deadline do
    if demo_title() == expected_line then
      ok = true
      break
    end
    vim.wait(1)
  end
  local duration = now_ms() - started
  assert(ok, "visible refresh timeout for " .. expected_title)
  if collect then
    save_samples[#save_samples + 1] = duration
  end
end
for round_index = 1, 10 do
  local expected = round_index % 2 == 1 and "Beta" or "Alpha"
  run_save_round(expected, false)
end
for round_index = 1, 100 do
  local expected = round_index % 2 == 1 and "Beta" or "Alpha"
  run_save_round(expected, true)
end

-- 3. No periodic polling with watch disabled and panel closed.
cockpit.setup(vim.tbl_extend("force", base_opts, {
  targets = {
    demo_panel = vim.tbl_extend("force", base_opts.targets.demo_panel, { watch = false }),
    blank_target = base_opts.targets.blank_target,
  },
}))
local original_new_timer = uv.new_timer
local timers_created = 0
uv.new_timer = function(...)
  local trace = debug.traceback("", 2)
  if trace:find("nvim-pilot.cockpit", 1, true) then
    timers_created = timers_created + 1
  end
  return original_new_timer(...)
end
vim.wait(1000)
uv.new_timer = original_new_timer
local pending_after_idle = require("nvim-pilot.cockpit.scheduler").pending_count()

-- 4. Ten rounds filling the blackbox buffer and measuring Lua heap after GC.
local gc_heap_kb = {}
for _ = 1, 10 do
  for index = 1, 5200 do
    events.emit({ kind = "bench.event", target = "demo_panel", details = { count = index } })
  end
  collectgarbage("collect")
  gc_heap_kb[#gc_heap_kb + 1] = round(collectgarbage("count"), 2)
end

local reload_stats = round_stats(stats(reload_samples))
local blank_stats = round_stats(stats(blank_samples))
local save_stats = round_stats(stats(save_samples))
local report = {
  protocol = "nvim-cockpit.bench/v1",
  platform = vim.fn.has("mac") == 1 and "macOS"
    or (vim.fn.has("linux") == 1 and "Linux" or "other"),
  neovim = string.format("%d.%d.%d", vim.version().major, vim.version().minor, vim.version().patch),
  config = {
    debounce_ms = 200,
    blackbox_capacity = 5000,
    blackbox_max_bytes = 2097152,
  },
  reload_ms = reload_stats,
  blank_reload_ms = blank_stats,
  reload_vs_blank_ratio_p95 = round(reload_stats.p95_ms / math.max(blank_stats.p95_ms, 0.0001), 2),
  save_to_visible_ms = save_stats,
  polling = {
    duration_ms = 1000,
    timers_created = timers_created,
    scheduler_pending = pending_after_idle,
  },
  gc_heap_kb = {
    rounds = gc_heap_kb,
    first = gc_heap_kb[1],
    last = gc_heap_kb[#gc_heap_kb],
    delta = round(gc_heap_kb[#gc_heap_kb] - gc_heap_kb[1], 2),
  },
  targets = {
    reload_p95_ms = 100,
    save_to_visible_p95_ms = 350,
  },
  passed = {
    reload_p95 = reload_stats.p95_ms <= 100,
    save_to_visible_p95 = save_stats.p95_ms <= 350,
    no_periodic_polling = timers_created == 0 and pending_after_idle == 0,
  },
  blackbox = require("nvim-pilot.cockpit.blackbox").stats(),
  runs_count = runs.count(),
  targets_count = #targets.names(),
}
if report_path then
  vim.fn.mkdir(vim.fn.fnamemodify(report_path, ":h"), "p")
  local handle = assert(io.open(report_path, "wb"))
  handle:write(vim.json.encode(report) .. "\n")
  handle:close()
end
print(vim.json.encode(report))
vim.fn.delete(root, "rf")
vim.fn.delete(blank_root, "rf")
