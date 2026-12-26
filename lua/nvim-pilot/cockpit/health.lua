local M = {}

M.minimum_neovim = "0.13.0"

-- Pure version predicate used by health.check() and unit tests.
function M.version_supported(has_fn)
  local check = has_fn or vim.fn.has
  return check("nvim-0.13") == 1
end

local function report_rxlua()
  local ok, rx = pcall(require, "rx")
  if ok and type(rx) == "table" then
    vim.health.ok("RxLua (rx) is available")
  else
    vim.health.warn(
      "RxLua (rx) is not available; install the declared rxlua 0.0.3-1 dependency "
        .. "(for example `lx sync --lua-version 5.1` in the plugin checkout): "
        .. tostring(rx)
    )
  end
end

local function report_targets(plugin)
  if type(plugin) ~= "table" then
    return
  end
  local info
  if type(plugin.status) == "function" then
    local ok, result = pcall(plugin.status)
    if ok and type(result) == "table" then
      info = result
    end
  end
  if not info then
    return
  end
  if info.neovim_minimum and info.neovim_ok == false then
    vim.health.error(
      ("Neovim >= %s is required; current version is %s. Upgrade Neovim."):format(
        tostring(info.neovim_minimum),
        tostring(info.neovim)
      )
    )
  end
  if type(info.dependencies) == "table" and type(info.dependencies.rxlua) == "table" then
    local dep = info.dependencies.rxlua
    if dep.available then
      vim.health.ok("dependency rxlua is loadable")
    else
      vim.health.warn("dependency rxlua is missing: " .. tostring(dep.hint or "install rxlua"))
    end
  end
  if type(info.targets) == "table" then
    for name, target in pairs(info.targets) do
      local root_ok = target.root_exists == true
      local label = ("target %s (%s)"):format(tostring(name), tostring(target.state or "unknown"))
      local detail = ("root=%s generation=%s revision=%s"):format(
        tostring(target.root),
        tostring(target.generation or 0),
        tostring(target.revision or "-")
      )
      if root_ok then
        vim.health.ok(label .. ": " .. detail)
      else
        vim.health.error(label .. ": root directory is missing (" .. tostring(target.root) .. ")")
      end
      if target.last_failure then
        vim.health.warn(
          ("%s: latest failure %s (%s)"):format(
            label,
            tostring(target.last_failure.status or "unknown"),
            tostring(target.last_failure.reason_code or "unknown")
          )
        )
      end
      if target.auto_reload_disabled then
        vim.health.warn(label .. ": automatic reload is disabled after a failure")
      end
    end
  end
  if type(info.blackbox) == "table" then
    vim.health.info(
      ("blackbox: %s, %s events, %s bytes, frozen=%s"):format(
        info.blackbox.enabled and "recording" or "closed",
        tostring(info.blackbox.count or 0),
        tostring(info.blackbox.bytes or 0),
        tostring(info.blackbox.frozen == true)
      )
    )
  end
end

function M.check(opts)
  opts = opts or {}
  vim.health.start("nvim-pilot.cockpit (nvim-cockpit)")
  local has_fn = opts.has or vim.fn.has
  if M.version_supported(has_fn) then
    vim.health.ok("Neovim >= " .. M.minimum_neovim .. " is supported")
  else
    vim.health.error(("Neovim >= %s is required; please upgrade Neovim"):format(M.minimum_neovim))
  end

  local ok, plugin = pcall(require, "nvim-pilot.cockpit")
  if ok and type(plugin) == "table" then
    vim.health.ok("module 'nvim-pilot.cockpit' loads")
    if plugin._initialized then
      vim.health.ok("setup has been called")
    else
      vim.health.info("setup has not been called yet (defaults apply on demand)")
    end
  else
    vim.health.error("module 'nvim-pilot.cockpit' failed to load: " .. tostring(plugin))
  end

  if vim.uv ~= nil then
    vim.health.ok("vim.uv is available")
  else
    vim.health.error("vim.uv is not available (requires Neovim >= " .. M.minimum_neovim .. ")")
  end

  local jit_runtime = jit
  vim.health.info("Lua runtime: " .. (jit_runtime and jit_runtime.version or _VERSION))

  report_rxlua()
  if ok and type(plugin) == "table" then
    report_targets(plugin)
  end
end

return M
