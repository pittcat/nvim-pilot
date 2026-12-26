-- D03: inspect built dist artifacts, install via LuaRocks into an isolated
-- Lua 5.1 tree, and load modules + commands/help in a clean Neovim.
-- Usage: nvim -l scripts/d03_check.lua --dist DIR --version 0.1.0
local source = debug.getinfo(1, "S").source
if source:sub(1, 1) == "@" then
  source = source:sub(2)
end
local script_path = vim.fn.fnamemodify(source, ":p")
local project_root = vim.fn.fnamemodify(script_path, ":h:h")
local nvim = vim.v.progpath

local opts = { dist = nil, version = "0.1.0" }
for _, value in ipairs(arg or {}) do
  if value:match("^%-%-dist=") then
    opts.dist = vim.fn.fnamemodify(value:sub(#"--dist=" + 1), ":p"):gsub("/$", "")
  elseif value == "--dist" then
    error("use --dist=DIR")
  elseif value:match("^%-%-version=") then
    opts.version = value:sub(#"--version=" + 1)
  end
end
if not opts.dist then
  error("missing --dist=DIR")
end

local function read(path)
  local handle = io.open(path, "rb")
  if not handle then
    return nil
  end
  local content = handle:read("*a")
  handle:close()
  return content
end

local function write(path, content)
  vim.fn.mkdir(vim.fn.fnamemodify(path, ":h"), "p")
  local handle = assert(io.open(path, "wb"))
  handle:write(content)
  handle:close()
end

local function run(cmd, cwd, env, timeout)
  local result =
    vim.system(cmd, { cwd = cwd, env = env, text = true, timeout = timeout or 120000 }):wait()
  return { code = result.code, stdout = result.stdout or "", stderr = result.stderr or "" }
end

local work = vim.fn.tempname()
vim.fn.mkdir(work, "p")
local home = work .. "/home"
vim.fn.mkdir(home .. "/.config", "p")
vim.fn.mkdir(home .. "/.local/share", "p")
vim.fn.mkdir(home .. "/.local/state", "p")
vim.fn.mkdir(home .. "/.cache", "p")

local rockspec = ("%s/nvim-cockpit-%s-1.rockspec"):format(opts.dist, opts.version)
local tarball = ("%s/nvim-cockpit-%s.tar.gz"):format(opts.dist, opts.version)
local rockspec_content = assert(read(rockspec), "missing rockspec: " .. rockspec)
local src = work .. "/source"
vim.fn.mkdir(src, "p")
local tar_list = run({ "tar", "tzf", tarball }, work, vim.fn.environ())
local extract = run({ "tar", "xzf", tarball, "-C", src }, work, vim.fn.environ())
local archive_files = {}
for line in tar_list.stdout:gmatch("[^\r\n]+") do
  archive_files[#archive_files + 1] = line
end
table.sort(archive_files)

-- The generated rockspec installs Lua modules only; plugin/help/LICENSE come
-- from the source archive as a runtimepath companion directory.
local companion = work .. "/runtime/nvim-cockpit"
vim.fn.mkdir(companion, "p")
run({ "cp", "-R", src .. "/plugin", companion .. "/plugin" }, work, vim.fn.environ())
run({ "cp", "-R", src .. "/doc", companion .. "/doc" }, work, vim.fn.environ())
run({ "cp", src .. "/LICENSE", companion .. "/LICENSE" }, work, vim.fn.environ())

local tree = work .. "/tree"
local env = {
  HOME = home,
  XDG_CONFIG_HOME = home .. "/.config",
  XDG_DATA_HOME = home .. "/.local/share",
  XDG_STATE_HOME = home .. "/.local/state",
  XDG_CACHE_HOME = home .. "/.cache",
  PATH = vim.env.PATH or "/usr/bin:/bin",
  LANG = "C.UTF-8",
  TERM = "xterm-256color",
  GIT_CONFIG_COUNT = "1",
  GIT_CONFIG_KEY_0 = "url.https://github.com/.insteadOf",
  GIT_CONFIG_VALUE_0 = "git://github.com/",
}
for _, key in ipairs({
  "HTTP_PROXY",
  "HTTPS_PROXY",
  "http_proxy",
  "https_proxy",
  "ALL_PROXY",
  "all_proxy",
  "NO_PROXY",
  "no_proxy",
}) do
  if vim.env[key] and vim.env[key] ~= "" then
    env[key] = vim.env[key]
  end
end

local install = run({
  "luarocks",
  "--lua-version=5.1",
  "make",
  "--tree",
  tree,
  "--deps-mode=all",
  rockspec,
}, src, env, 180000)

local function tree_files()
  local files = {}
  local found = vim.fn.glob(tree .. "/**/*", false, true)
  for _, path in ipairs(found) do
    if vim.fn.filereadable(path) == 1 then
      files[#files + 1] = path:sub(#tree + 2)
    end
  end
  table.sort(files)
  return files
end

local installed_files = tree_files()
local has = {}
for _, file in ipairs(installed_files) do
  has[file] = true
end
local has_mini = false
for _, file in ipairs(installed_files) do
  if file:lower():find("mini", 1, true) then
    has_mini = true
  end
end

local check_script = work .. "/check.lua"
write(
  check_script,
  ([[
package.path = %q .. "/share/lua/5.1/?.lua;" .. %q .. "/share/lua/5.1/?/init.lua;" .. package.path
local out = {}
local cockpit = require("nvim_cockpit")
out.setup_source = debug.getinfo(cockpit.setup, "S").source
out.rx_searchpath = package.searchpath("rx", package.path)
out.rx_source = debug.getinfo(require("rx").Subject.create, "S").source
out.mini_searchpath = package.searchpath("mini", package.path)
out.plugin_entry = vim.api.nvim_get_runtime_file("plugin/nvim_cockpit.lua", false)[1]
out.doc_file = vim.api.nvim_get_runtime_file("doc/nvim_cockpit.txt", false)[1]
out.license_file = vim.fn.filereadable(%q .. "/LICENSE") == 1
out.commands = {
  NvimCockpitStatus = vim.api.nvim_get_commands({}).NvimCockpitStatus ~= nil,
  Cockpit = vim.api.nvim_get_commands({}).Cockpit ~= nil,
}
local notes = {}
local original = vim.notify
vim.notify = function(message)
  notes[#notes + 1] = tostring(message)
end
vim.cmd("NvimCockpitStatus")
vim.notify = original
out.status_message = notes[1]
pcall(vim.cmd, "helptags " .. vim.fn.fnameescape(%q .. "/doc"))
local help_ok, help_err = pcall(vim.cmd, "help nvim_cockpit")
out.help_ok = help_ok
out.help_error = help_ok and nil or tostring(help_err)
out.help_buffer = vim.api.nvim_buf_get_name(0)
local received = {}
local dispose = cockpit.events.subscribe(function(event)
  if event.kind == "d03.stream" then
    received[#received + 1] = event.details.count
  end
end)
local emit_ok = pcall(cockpit.events.emit, { kind = "d03.stream", details = { count = 9 } })
if dispose then
  dispose()
end
out.stream_ok = emit_ok and received[1] == 9
print("D03_RESULT:" .. vim.json.encode(out))
]]):format(tree, tree, companion, companion)
)

write(
  work .. "/init.lua",
  ([[
package.path = %q .. "/share/lua/5.1/?.lua;" .. %q .. "/share/lua/5.1/?/init.lua;" .. package.path
vim.opt.runtimepath:append(%q)
]]):format(tree, tree, companion)
)
-- Re-run after init exists (the initialization above only validates ordering).
local check_run = run(
  {
    nvim,
    "--headless",
    "-i",
    "NONE",
    "-u",
    work .. "/init.lua",
    "-l",
    check_script,
  },
  work,
  {
    HOME = home,
    XDG_CONFIG_HOME = home .. "/.config",
    XDG_DATA_HOME = home .. "/.local/share",
    XDG_STATE_HOME = home .. "/.local/state",
    XDG_CACHE_HOME = home .. "/.cache",
    PATH = "/usr/bin:/bin",
    LANG = "C.UTF-8",
    TERM = "xterm-256color",
  }
)
local check_result = nil
for line in check_run.stdout:gmatch("[^\r\n]+") do
  local payload = line:match("^D03_RESULT:(.*)$")
  if payload then
    local ok, decoded = pcall(vim.json.decode, payload)
    if ok then
      check_result = decoded
    end
  end
end

local report = {
  protocol = "nvim-cockpit.d03/v1",
  neovim = string.format("%d.%d.%d", vim.version().major, vim.version().minor, vim.version().patch),
  dist = opts.dist,
  rockspec = {
    path = rockspec,
    sha256 = vim.fn.sha256(rockspec_content),
    dependencies = rockspec_content:match("dependencies = {([^}]+)}"),
    module_count = select(2, rockspec_content:gsub('%["?[%w_%.]+"?%]? = "lua/', "")),
  },
  archive = {
    path = tarball,
    extract_exit = extract.code,
    files = archive_files,
    has_license = vim.tbl_contains(archive_files, "LICENSE"),
    has_plugin_entry = vim.tbl_contains(archive_files, "plugin/nvim_cockpit.lua"),
    has_help = vim.tbl_contains(archive_files, "doc/nvim_cockpit.txt"),
    has_tests = (function()
      for _, file in ipairs(archive_files) do
        if file:sub(1, 6) == "tests/" then
          return true
        end
      end
      return false
    end)(),
    has_fixtures = (function()
      for _, file in ipairs(archive_files) do
        if file:find("tests/fixtures", 1, true) then
          return true
        end
      end
      return false
    end)(),
  },
  install = {
    command = string.format(
      "luarocks --lua-version=5.1 make --tree %s --deps-mode=all %s",
      tree,
      rockspec
    ),
    exit_code = install.code,
    stderr_tail = install.stderr:sub(-800),
    installed_files = installed_files,
    module_installed = has["share/lua/5.1/nvim_cockpit/init.lua"] == true,
    rxlua_auto_installed = has["share/lua/5.1/rx.lua"] == true,
    plugin_in_rock_tree = has["plugin/nvim_cockpit.lua"] == true,
    doc_in_rock_tree = has["doc/nvim_cockpit.txt"] == true,
    license_in_rock_tree = has["LICENSE"] == true,
    mini_installed = has_mini,
    companion_dir = companion,
    companion_plugin = vim.fn.filereadable(companion .. "/plugin/nvim_cockpit.lua") == 1,
    companion_doc = vim.fn.filereadable(companion .. "/doc/nvim_cockpit.txt") == 1,
    companion_license = vim.fn.filereadable(companion .. "/LICENSE") == 1,
  },
  clean_neovim = {
    exit_code = check_run.code,
    stderr = check_run.stderr,
    result = check_result,
  },
}
report.cleanup = {
  work = work,
  removed = vim.fn.delete(work, "rf") == 0,
}
print(vim.json.encode(report))
