local M = {}

function M.format_counter(count)
  return "Enter: " .. tostring(count)
end

function M.revision_label()
  return "ui-v1"
end

return M
