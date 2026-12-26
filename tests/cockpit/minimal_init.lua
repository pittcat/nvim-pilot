-- Isolated test/dev init: resolves the project root from this file's path,
-- disables user plugin loading, restricts runtimepath/packpath/Lua search paths
-- to the project and Neovim runtime, and loads only the target Lux profile.
-- Usage: nvim --headless --clean -u tests/cockpit/minimal_init.lua ...
local source = debug.getinfo(1, "S").source
if source:sub(1, 1) == "@" then
  source = source:sub(2)
end
local root = vim.fn.fnamemodify(source, ":p:h:h:h")

-- Prevent user plugins from being sourced after this init finishes.
vim.cmd("set noloadplugins")
vim.opt.loadplugins = false
vim.opt.swapfile = false
vim.opt.shadafile = "NONE"
vim.g.mapleader = " "

local vimruntime = vim.env.VIMRUNTIME or vim.fn.expand("$VIMRUNTIME")
local runtime_entries = { root }
if vimruntime ~= "" then
  runtime_entries[#runtime_entries + 1] = vimruntime
end
vim.opt.runtimepath = runtime_entries
vim.opt.packpath = {}
vim.env.VIMRUNTIME = vimruntime

-- Restrict Lua dependency groups: dev/smoke only expose runtime dependencies;
-- mini.test suites additionally expose test_dependencies for the target profile.
local runtime_only = vim.env.NVIM_FORGE_RUNTIME_ONLY == "1"
if not runtime_only then
  local argv = table.concat(vim.v.argv or {}, " ")
  local script = tostring(arg and arg[0] or "")
  local combined = argv .. " " .. script
  if
    combined:find("tests/cockpit/smoke.lua", 1, true)
    or combined:find("tests\\cockpit\\smoke.lua", 1, true)
    or combined:find("scripts/cockpit/dev.lua", 1, true)
  then
    runtime_only = true
  end
end

local dependencies_path = vim.fs.joinpath(root, "scripts", "lib", "dependencies.lua")
local chunk, load_err = loadfile(dependencies_path)
local dependencies
if chunk then
  dependencies = chunk()
else
  error(
    "missing shared dependency helper "
      .. dependencies_path
      .. " ("
      .. tostring(load_err)
      .. "); run `nvim-forge init` or merge scripts/lib/dependencies.lua"
  )
end
local profile = vim.env.NVIM_FORGE_LUA_PROFILE or dependencies.DEFAULT_PROFILE
local discovered = dependencies.apply(root, {
  profile = profile,
  include_test_deps = not runtime_only,
})

-- Expose isolation markers to child processes started by tests.
vim.env.NVIM_FORGE_LUA_PROFILE = profile
if not discovered.available then
  vim.g.nvim_forge_missing_dependencies = true
end
if discovered.reason then
  vim.g.nvim_forge_dependency_hint = discovered.reason
  io.stderr:write("nvim-forge: " .. discovered.reason .. "\n")
  io.stderr:flush()
end

-- Explicitly load this project's plugin entries so tests also work when Neovim
-- is started with --clean (which implies --noplugin, as mini.test child
-- processes do). --noplugin above guarantees each entry is sourced only once.
local plugin_dir = vim.fs.joinpath(root, "plugin")
if vim.fn.isdirectory(plugin_dir) == 1 then
  local names = vim.fn.readdir(plugin_dir)
  table.sort(names)
  for _, name in ipairs(names) do
    if name:match("%.lua$") then
      dofile(vim.fs.joinpath(plugin_dir, name))
    end
  end
end

-- Return the resolved root for scripts that load this file via dofile().
return root
