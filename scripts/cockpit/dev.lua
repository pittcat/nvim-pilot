-- Launch an isolated Neovim development instance for the embedded Cockpit.
-- Usage (from the project root):
--   nvim -l scripts/cockpit/dev.lua [--headless] [--keep-env] [-- <extra nvim args>...]
-- Creates a temporary HOME/XDG sandbox, starts Neovim with tests/cockpit/minimal_init.lua
-- and removes the sandbox afterwards unless --keep-env is given.
local source = debug.getinfo(1, "S").source
if source:sub(1, 1) == "@" then
  source = source:sub(2)
end
local root = vim.fn.fnamemodify(source, ":p:h:h:h")

local argv = {}
for _, value in ipairs(arg or {}) do
  argv[#argv + 1] = value
end

local headless = false
local keep_env = false
local extra = {}
local index = 1
while index <= #argv do
  local value = argv[index]
  if value == "--headless" then
    headless = true
  elseif value == "--keep-env" then
    keep_env = true
  elseif value == "--" then
    for rest = index + 1, #argv do
      extra[#extra + 1] = argv[rest]
    end
    break
  else
    extra[#extra + 1] = value
  end
  index = index + 1
end

local tmpdir = vim.env.TMPDIR or vim.env.TEMP or vim.env.TMP or "/tmp"
local sandbox = vim.fs.joinpath(tmpdir, ("nvim-forge-dev-%d-%d"):format(vim.fn.getpid(), os.time()))
local home = vim.fs.joinpath(sandbox, "home")
vim.fn.mkdir(vim.fs.joinpath(home, ".config"), "p")
vim.fn.mkdir(vim.fs.joinpath(home, ".local", "share"), "p")
vim.fn.mkdir(vim.fs.joinpath(home, ".local", "state"), "p")
vim.fn.mkdir(vim.fs.joinpath(home, ".cache"), "p")

local env = {
  PATH = vim.env.PATH or "",
  HOME = home,
  NVIM_FORGE_ISOLATED = "1",
  NVIM_FORGE_RUNTIME_ONLY = "1",
  XDG_CONFIG_HOME = vim.fs.joinpath(home, ".config"),
  XDG_DATA_HOME = vim.fs.joinpath(home, ".local", "share"),
  XDG_STATE_HOME = vim.fs.joinpath(home, ".local", "state"),
  XDG_CACHE_HOME = vim.fs.joinpath(home, ".cache"),
  TERM = vim.env.TERM or "xterm-256color",
  LANG = vim.env.LANG or "C.UTF-8",
  NO_COLOR = vim.env.NO_COLOR or "",
}
local proxy_keys =
  { "HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy", "NO_PROXY", "no_proxy" }
for _, key in ipairs(proxy_keys) do
  if vim.env[key] and vim.env[key] ~= "" then
    env[key] = vim.env[key]
  end
end

local child_args = {
  "--clean",
  "-u",
  root .. "/tests/cockpit/minimal_init.lua",
  "-i",
  "NONE",
  "--cmd",
  "set noswapfile",
}
if headless then
  child_args[#child_args + 1] = "--headless"
end
for _, value in ipairs(extra) do
  child_args[#child_args + 1] = value
end
if headless and #extra == 0 then
  child_args[#child_args + 1] = "-c"
  child_args[#child_args + 1] = "lua io.stdout:write('dev: ready\\n');io.stdout:flush()"
  child_args[#child_args + 1] = "-c"
  child_args[#child_args + 1] = "qa!"
end

local done = false
local exit_code = 1
local spawn_handle = nil
local spawn_error = nil
local ok_spawn, spawn_err = pcall(function()
  spawn_handle, spawn_error = vim.uv.spawn(vim.v.progpath, {
    args = child_args,
    cwd = root,
    env = env,
    stdio = { 0, 1, 2 },
  }, function(code)
    exit_code = code
    done = true
  end)
  if not spawn_handle then
    spawn_error = spawn_err or spawn_error
  end
end)

if not ok_spawn or not spawn_handle then
  if not keep_env then
    vim.fn.delete(sandbox, "rf")
  end
  error("dev: failed to launch nvim: " .. tostring(spawn_error or spawn_err or "unknown"))
end

vim.wait(600000, function()
  return done
end, 25)
pcall(function()
  spawn_handle:close()
end)

if keep_env then
  io.stdout:write("dev env kept: " .. sandbox .. "\n")
else
  vim.fn.delete(sandbox, "rf")
end
if exit_code ~= 0 then
  os.exit(exit_code)
end
