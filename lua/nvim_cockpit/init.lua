local config = require("nvim_cockpit.config")

local M = {}

M._initialized = false
M.config = vim.deepcopy(config.defaults)

function M.setup(opts)
  local resolved = config.resolve(opts)
  M.config = resolved
  M._initialized = true
  return M.config
end

function M.status()
  if not M._initialized then
    M.setup(nil)
  end
  return {
    name = "nvim-cockpit",
    version = "0.1.0",
    initialized = M._initialized,
    lua = (rawget(_G, "jit") and rawget(_G, "jit").version) or _VERSION,
    config = vim.deepcopy(M.config),
  }
end

function M.show()
  local info = M.status()
  local lines = {
    ("nvim-cockpit v%s"):format(info.version),
    ("initialized: %s"):format(tostring(info.initialized)),
    ("lua: %s"):format(info.lua),
    ("prefix: %s"):format(info.config.prefix),
  }
  vim.notify(table.concat(lines, "\n"), vim.log.levels.INFO)
  return info
end

return M
