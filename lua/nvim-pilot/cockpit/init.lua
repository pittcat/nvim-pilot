local config = require("nvim-pilot.cockpit.config")
local util = require("nvim-pilot.cockpit.util")
local targets_mod = require("nvim-pilot.cockpit.targets")
local resources = require("nvim-pilot.cockpit.resources")
local runs = require("nvim-pilot.cockpit.runs")
local events = require("nvim-pilot.cockpit.events")
local blackbox = require("nvim-pilot.cockpit.blackbox")
local reload = require("nvim-pilot.cockpit.reload")
local scheduler = require("nvim-pilot.cockpit.scheduler")
local health = require("nvim-pilot.cockpit.health")

local M = {}

M.version = "0.1.0"
M._initialized = false
M._shutdown = false
M._fingerprint = nil
M._runtime = nil
M.config = vim.deepcopy(config.defaults)

M.runs = runs
M.events = events
M.resources = resources

local RX_HINT =
  "install rxlua 0.0.3-1 (declared in lux.toml; run `lx sync --lua-version 5.1` in the plugin checkout)"

local function close_panel_if_loaded()
  local panel = package.loaded["nvim-pilot.cockpit.ui.panel"]
  if panel and type(panel.close) == "function" then
    pcall(panel.close)
  end
end

local function neovim_version()
  local ok, version = pcall(vim.version)
  if ok and type(version) == "table" then
    return string.format("%d.%d.%d", version.major or 0, version.minor or 0, version.patch or 0)
  end
  return tostring(vim.version())
end

local function rxlua_capability()
  local ok, rx = pcall(require, "rx")
  if ok and type(rx) == "table" then
    return {
      available = true,
      version = "0.0.3-1",
      module = "rx",
    }
  end
  return {
    available = false,
    version = nil,
    module = "rx",
    hint = RX_HINT,
    error = tostring(rx),
  }
end

function M.setup(opts)
  if vim.g.loaded_nvim_cockpit == 1 then
    error(
      "nvim-pilot.cockpit.setup: legacy nvim-cockpit plugin is loaded; disable it before enabling the embedded Cockpit",
      2
    )
  end
  if not health.version_supported() then
    error(
      "nvim-pilot.cockpit.setup: Neovim >= " .. health.minimum_neovim .. " is required",
      2
    )
  end
  local resolved = config.resolve(opts)
  if resolved.enabled and next(resolved.targets) ~= nil and not rxlua_capability().available then
    error("nvim-pilot.cockpit.setup: rxlua (rx) is required for managed targets; " .. RX_HINT, 2)
  end
  local fingerprint = util.serialize_key(resolved)
  if M._initialized and not M._shutdown and M._fingerprint == fingerprint then
    return util.deepcopy(M.config)
  end

  local previous_owned = targets_mod.owned_modules()
  local prepared = targets_mod.prepare(resolved, { previous_owned = previous_owned })
  local new_listeners = {}
  if resolved.enabled then
    new_listeners = reload.prepare_listeners(prepared.targets)
  end

  local old_runtime = M._runtime
  if old_runtime then
    reload.deactivate_listeners(old_runtime.listeners)
    reload.teardown_targets(old_runtime.targets)
    for _, name in ipairs(old_runtime.order or {}) do
      resources.forget_target(name)
    end
  end
  close_panel_if_loaded()

  targets_mod.install_prepared(prepared)
  blackbox.configure(resolved.blackbox)
  reload.configure(resolved)
  reload.set_active(resolved.enabled == true)

  M.config = util.deepcopy(resolved)
  M._fingerprint = fingerprint
  M._initialized = true
  M._shutdown = false
  M._runtime = {
    targets = prepared.targets,
    order = prepared.order,
    listeners = new_listeners,
  }

  if resolved.enabled then
    reload.activate_listeners(new_listeners)
    for _, name in ipairs(prepared.order) do
      local target = prepared.targets[name]
      if target.mode == "managed" then
        reload.request(name, "setup", {})
      end
    end
  end

  return util.deepcopy(M.config)
end

function M.status()
  if not M._initialized and not M._shutdown then
    M.setup(nil)
  end
  local target_status = {}
  local all = targets_mod.all()
  local order = util.deepcopy(targets_mod.order())
  local recent_failures = {}
  for _, name in ipairs(order) do
    local target = all[name]
    if target then
      local last_failure = target.last_failure and util.deepcopy(target.last_failure) or nil
      target_status[name] = {
        root = target.root,
        root_exists = targets_mod.root_exists(target),
        entry = target.entry,
        modules = util.deepcopy(target.modules),
        mode = target.mode,
        watch = target.watch,
        watch_enabled = target.watch_enabled,
        auto_reload_disabled = target.auto_reload_disabled,
        state = target.state,
        revision = target.revision,
        generation = target.generation,
        last_run_id = runs.last_for(name),
        running_run_id = target.running_run_id,
        last_failure = last_failure,
        active_resources = resources.snapshot(name).total,
      }
      if last_failure then
        recent_failures[#recent_failures + 1] = vim.tbl_extend("force", {
          target = name,
        }, util.deepcopy(last_failure))
      end
    end
  end
  local nvim_version = neovim_version()
  local nvim_ok = health.version_supported(vim.fn.has)
  local rx_info = rxlua_capability()
  local panel_stats = nil
  local panel = package.loaded["nvim-pilot.cockpit.ui.panel"]
  if panel and type(panel.stats) == "function" then
    local ok, value = pcall(panel.stats)
    if ok then
      panel_stats = value
    end
  end
  return {
    name = "nvim-cockpit",
    version = M.version,
    initialized = M._initialized,
    shutdown = M._shutdown,
    enabled = M.config.enabled,
    lua = (jit and jit.version) or _VERSION,
    neovim = nvim_version,
    neovim_minimum = health.minimum_neovim,
    neovim_ok = nvim_ok,
    config = util.deepcopy(M.config),
    targets = target_status,
    capabilities = {
      neovim_0_13 = nvim_ok,
      rx = rx_info,
      loader = type(vim.loader) == "table",
      pilot_adapter = "unavailable",
    },
    dependencies = {
      rxlua = rx_info,
    },
    recent_failures = recent_failures,
    events = events.stats(),
    blackbox = blackbox.stats(),
    runs = {
      count = runs.count(),
    },
    panel = panel_stats,
    resources = resources.stats(),
  }
end

function M.show()
  local info = M.status()
  local lines = {
    ("nvim-cockpit v%s"):format(info.version),
    ("initialized: %s"):format(tostring(info.initialized)),
    ("enabled: %s"):format(tostring(info.enabled)),
    ("lua: %s"):format(info.lua),
    ("prefix: %s"):format(info.config.prefix),
    ("neovim: %s (>= %s: %s)"):format(info.neovim, info.neovim_minimum, tostring(info.neovim_ok)),
  }
  local names = {}
  for name in pairs(info.targets) do
    names[#names + 1] = name
  end
  table.sort(names)
  if #names == 0 then
    lines[#lines + 1] = "targets: none"
  else
    for _, name in ipairs(names) do
      local target = info.targets[name]
      lines[#lines + 1] = ("target %s: state=%s generation=%s revision=%s run=%s watch=%s"):format(
        name,
        tostring(target.state),
        tostring(target.generation),
        tostring(target.revision or "-"),
        tostring(target.last_run_id or "-"),
        tostring(target.watch_enabled)
      )
    end
  end
  local rx = info.dependencies.rxlua
  lines[#lines + 1] = "rxlua: "
    .. (rx.available and ("available " .. tostring(rx.version)) or "missing")
  if info.recent_failures[1] then
    local failure = info.recent_failures[1]
    lines[#lines + 1] = ("recent failure: %s %s (%s)"):format(
      tostring(failure.target),
      tostring(failure.status),
      tostring(failure.reason_code or "unknown")
    )
  end
  vim.notify(table.concat(lines, "\n"), vim.log.levels.INFO)
  return info
end

function M.reload(name)
  if type(name) ~= "string" or name == "" then
    return nil, "unknown_target"
  end
  local run_id, result = reload.request(name, "manual", {})
  if not run_id then
    return nil, result
  end
  return run_id, result
end

function M.watch(name, state)
  if type(name) ~= "string" or name == "" then
    return nil, "unknown_target"
  end
  return reload.set_watch(name, state)
end

function M.freeze()
  return events.freeze()
end

function M.resume()
  return events.resume()
end

function M.export()
  return blackbox.export()
end

function M.open(page)
  local panel = require("nvim-pilot.cockpit.ui.panel")
  return panel.open(page)
end

function M.toggle()
  local panel = require("nvim-pilot.cockpit.ui.panel")
  return panel.toggle()
end

function M.close()
  local panel = require("nvim-pilot.cockpit.ui.panel")
  return panel.close()
end

function M.shutdown()
  if M._shutdown then
    return true
  end
  close_panel_if_loaded()
  reload.set_active(false)
  local runtime = M._runtime
  if runtime then
    reload.deactivate_listeners(runtime.listeners)
    reload.teardown_targets(runtime.targets)
    for _, name in ipairs(runtime.order or {}) do
      resources.forget_target(name)
    end
    runtime.listeners = {}
  end
  M._runtime = nil
  scheduler.cancel_all()
  M._shutdown = true
  return true
end

return M
