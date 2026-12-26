local M = {}

M.defaults = {
  enabled = true,
  prefix = "nvim_cockpit",
}

function M.validate(opts)
  if opts == nil then
    return {}
  end
  if type(opts) ~= "table" then
    error(("nvim_cockpit.setup: expected a table, got %s"):format(type(opts)), 3)
  end
  for key, value in pairs(opts) do
    local default = M.defaults[key]
    if default == nil then
      error(("nvim_cockpit.setup: unknown option %q"):format(tostring(key)), 3)
    end
    if type(value) ~= type(default) then
      error(
        ("nvim_cockpit.setup: option %q must be %s, got %s"):format(
          tostring(key),
          type(default),
          type(value)
        ),
        3
      )
    end
  end
  return opts
end

function M.resolve(opts)
  local validated = M.validate(opts)
  return vim.tbl_deep_extend("force", vim.deepcopy(M.defaults), validated)
end

return M
