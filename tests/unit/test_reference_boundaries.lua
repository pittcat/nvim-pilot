local MiniTest = require("mini.test")
local expect = MiniTest.expect
local util = require("nvim_cockpit.util")

local T = MiniTest.new_set()

-- lume.hotswap recursively copies new keys into the old table but never
-- removes keys that disappeared from the new module. Cockpit therefore swaps
-- the module cache table instead of mutating the old one in place.
T["in-place table merge keeps removed fields"] = function()
  local old = { kept = 1, removed = "stale" }
  local new = { kept = 2 }
  for key, value in pairs(new) do
    old[key] = value
  end
  expect.equality(old.kept, 2)
  expect.equality(old.removed, "stale")
end

-- Replacing package.loaded does not rewrite an old closure that captured the
-- old module table. Generation guards and scope disposal are required.
T["cache replacement leaves old closures on the old table"] = function()
  local old_table = { value = "v1" }
  local new_table = { value = "v2" }
  local function old_closure()
    return old_table.value
  end
  package.loaded["__cockpit_boundary_test"] = old_table
  package.loaded["__cockpit_boundary_test"] = new_table
  expect.equality(require("__cockpit_boundary_test").value, "v2")
  expect.equality(old_closure(), "v1")
  package.loaded["__cockpit_boundary_test"] = nil
end

-- A failing module can leave external side effects behind before its cache
-- entry is restored. Restoring package.loaded alone does not undo them.
T["failed top-level execution leaves external side effects"] = function()
  local root = vim.fn.tempname()
  vim.fn.mkdir(root .. "/mod", "p")
  local path = root .. "/mod/broken.lua"
  assert(util.write_file(path, "author=author or {}; author.seen='partial'; error('boom')\n"))
  local old_table = { marker = "old" }
  package.loaded["boundary_broken"] = old_table
  local old_loader = package.loaders[2]
  package.loaders[2] = function(name)
    if name == "boundary_broken" then
      return loadfile(path)
    end
    return old_loader(name)
  end
  package.loaded["boundary_broken"] = nil
  _G.author = nil
  local ok = pcall(require, "boundary_broken")
  -- Restore the loader and old module cache as a rollback would.
  package.loaders[2] = old_loader
  package.loaded["boundary_broken"] = old_table
  expect.equality(ok, false)
  expect.equality(require("boundary_broken").marker, "old")
  expect.equality(type(_G.author), "table")
  expect.equality(_G.author.seen, "partial")
  _G.author = nil
  package.loaded["boundary_broken"] = nil
  vim.fn.delete(root, "rf")
end

return T
