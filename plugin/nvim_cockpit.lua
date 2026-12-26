if vim.g.loaded_nvim_cockpit == 1 then
  return
end
vim.g.loaded_nvim_cockpit = 1

vim.api.nvim_create_user_command("NvimCockpitStatus", function()
  require("nvim_cockpit").show()
end, {
  desc = "Show nvim-cockpit status",
})
