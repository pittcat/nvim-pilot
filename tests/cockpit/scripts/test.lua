-- Native headless test runner for the embedded nvim-pilot.cockpit module (mini.test).
-- Usage (from the repository root):
--   nvim --headless -u tests/cockpit/minimal_init.lua -l tests/cockpit/scripts/test.lua --suite unit|integration|ui|all [--report PATH]
-- Environment:
--   NVIM_FORGE_UPDATE_SCREENSHOTS=1  explicitly regenerate reference screenshots
local source = debug.getinfo(1, "S").source
if source:sub(1, 1) == "@" then
  source = source:sub(2)
end
local root = vim.fn.fnamemodify(source, ":p:h:h:h:h")
vim.fn.chdir(root)

local function die(code, message)
  io.stderr:write("test runner: " .. message .. "\n")
  io.stderr:flush()
  os.exit(code)
end

local suite = "all"
local report_path = nil
local argv = arg or {}
local index = 1
while index <= #argv do
  local value = argv[index]
  if value == "--suite" then
    index = index + 1
    suite = argv[index] or ""
  elseif value:match("^%-%-suite=") then
    suite = value:sub(#"--suite=" + 1)
  elseif value == "--report" then
    index = index + 1
    report_path = argv[index]
  elseif value:match("^%-%-report=") then
    report_path = value:sub(#"--report=" + 1)
  elseif value == "--update-screenshots" then
    vim.g.nvim_forge_update_screenshots = true
  else
    die(2, "unknown argument: " .. tostring(value))
  end
  index = index + 1
end

if suite == "smoke" then
  local smoke_path = vim.fs.joinpath(root, "tests", "cockpit", "smoke.lua")
  if vim.fn.filereadable(smoke_path) ~= 1 then
    die(3, "tests/cockpit/smoke.lua is missing")
  end
  if not vim.system then
    die(3, "vim.system is required for the native smoke suite")
  end
  local init_path = vim.fs.joinpath(root, "tests", "cockpit", "minimal_init.lua")
  local result = vim
    .system({
      vim.v.progpath,
      "--headless",
      "--clean",
      "-u",
      init_path,
      "-l",
      smoke_path,
    }, { cwd = root, text = true })
    :wait()
  if result.stdout and result.stdout ~= "" then
    io.stdout:write(result.stdout)
    io.stdout:flush()
  end
  if result.stderr and result.stderr ~= "" then
    io.stderr:write(result.stderr)
    io.stderr:flush()
  end
  if result.code ~= 0 then
    if result.code == 3 then
      os.exit(3)
    end
    os.exit(1)
  end
  if not (result.stdout or ""):find("smoke: ok", 1, true) then
    die(1, "smoke did not print the explicit completion marker 'smoke: ok'")
  end
  os.exit(0)
end

local suite_dirs = {
  unit = "tests/cockpit/unit",
  integration = "tests/cockpit/integration",
  ui = "tests/cockpit/ui",
}
local selected = {}
if suite == "all" then
  selected = { "unit", "integration", "ui" }
elseif suite_dirs[suite] then
  selected = { suite }
else
  die(2, "unsupported suite: " .. tostring(suite))
end

local files = {}
local suite_files = {}
for _, name in ipairs(selected) do
  local found = vim.fn.glob(suite_dirs[name] .. "/test_*.lua", false, true)
  table.sort(found)
  suite_files[name] = found
  for _, path in ipairs(found) do
    files[#files + 1] = path
  end
end
if #files == 0 then
  die(1, "no test files found for suite '" .. suite .. "'")
end

local ok_mini, MiniTest = pcall(require, "mini.test")
if not ok_mini then
  die(
    3,
    "mini.test is not available ("
      .. tostring(MiniTest)
      .. "); run `lx sync --lua-version 5.1` to install test dependencies"
  )
end
MiniTest.setup({})

-- MiniTest.skip raises an error and only records a note; mark the case explicitly
-- so the JSON report can distinguish skipped from passed cases.
local original_skip = MiniTest.skip
MiniTest.skip = function(message)
  local current = MiniTest.current and MiniTest.current.case
  if current and current.exec then
    current.exec.__nvim_forge_skipped = true
  end
  return original_skip(message)
end

local cases = MiniTest.collect({
  find_files = function()
    return files
  end,
})
if #cases == 0 then
  die(1, "no test cases collected for suite '" .. suite .. "'")
end

local function suite_of(file)
  if file:match("^tests/cockpit/unit/") then
    return "unit"
  elseif file:match("^tests/cockpit/integration/") then
    return "integration"
  elseif file:match("^tests/cockpit/ui/") then
    return "ui"
  end
  return "other"
end

local function describe_case(case)
  local exec = case.exec or {}
  local state = "failed"
  if exec.__nvim_forge_skipped then
    state = "skipped"
  else
    local raw = tostring(exec.state or "")
    if raw:find("Fail", 1, true) then
      state = "failed"
    elseif raw:find("Pass", 1, true) then
      state = "passed"
    end
  end
  local file = case.desc[1] or ""
  local fails = exec.fails or {}
  local notes = exec.notes or {}
  return {
    name = table.concat(case.desc, " / "),
    file = file,
    suite = suite_of(file),
    state = state,
    fails = #fails > 0 and fails or nil,
    notes = #notes > 0 and notes or nil,
  }
end

local stdout_reporter = MiniTest.gen_reporter.stdout({ quit_on_finish = false })
local started_ns = vim.uv.hrtime()
local reporter = {
  start = function(all_cases)
    started_ns = vim.uv.hrtime()
    stdout_reporter.start(all_cases)
  end,
  update = function(case_num)
    stdout_reporter.update(case_num)
  end,
  finish = function()
    stdout_reporter.finish()
    local duration_ms = math.floor((vim.uv.hrtime() - started_ns) / 1000000)
    local out_cases = {}
    local counts = { passed = 0, failed = 0, skipped = 0, total = 0 }
    local suites = {}
    for _, name in ipairs(selected) do
      local suite_info = { name = name, files = suite_files[name] }
      if #suite_info.files == 0 then
        suite_info.files = {}
      end
      suites[#suites + 1] = suite_info
    end
    for _, case in ipairs(cases) do
      local item = describe_case(case)
      out_cases[#out_cases + 1] = item
      counts.total = counts.total + 1
      counts[item.state] = (counts[item.state] or 0) + 1
      for _, suite_info in ipairs(suites) do
        if suite_info.name == item.suite then
          suite_info.total = (suite_info.total or 0) + 1
          suite_info[item.state] = (suite_info[item.state] or 0) + 1
        end
      end
    end
    local exit_code = 0
    if counts.failed > 0 or counts.passed == 0 then
      exit_code = 1
    end
    if report_path and report_path ~= "" then
      local report = {
        protocol = "nvim-forge.test/v1",
        runner = "mini.test",
        suite = suite,
        selected_suites = selected,
        cases = out_cases,
        counts = counts,
        suites = suites,
        duration_ms = duration_ms,
        exit_code = exit_code,
      }
      local ok_write, write_err = pcall(function()
        local path = vim.fn.fnamemodify(report_path, ":p")
        vim.fn.mkdir(vim.fn.fnamemodify(path, ":h"), "p")
        local handle = assert(io.open(path, "w"))
        handle:write(vim.json.encode(report))
        handle:write("\n")
        handle:close()
      end)
      if not ok_write then
        io.stderr:write("test runner: failed to write report: " .. tostring(write_err) .. "\n")
        exit_code = 1
      end
    end
    io.stdout:flush()
    io.stderr:flush()
    vim.cmd("silent! " .. exit_code .. "cquit")
  end,
}

MiniTest.execute(cases, { reporter = reporter })
