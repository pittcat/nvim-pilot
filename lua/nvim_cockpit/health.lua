local M = {}

function M.check()
  vim.health.start("nvim-cockpit (nvim_cockpit)")
  local ok, plugin = pcall(require, "nvim_cockpit")
  if ok and type(plugin) == "table" then
    vim.health.ok("module 'nvim_cockpit' loads")
    if plugin._initialized then
      vim.health.ok("setup has been called")
    else
      vim.health.info("setup has not been called yet (defaults apply on demand)")
    end
  else
    vim.health.error("module 'nvim_cockpit' failed to load: " .. tostring(plugin))
  end
  if vim.uv ~= nil then
    vim.health.ok("vim.uv is available")
  else
    vim.health.error("vim.uv is not available (requires Neovim >= 0.10)")
  end
  local jit = rawget(_G, "jit")
  vim.health.info("Lua runtime: " .. (jit and jit.version or _VERSION))
end

return M
