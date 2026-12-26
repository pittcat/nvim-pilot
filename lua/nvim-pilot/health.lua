--- Health check for nvim-pilot base capabilities.
--- Cockpit health is delegated only when the Cockpit module is already loaded,
--- so checking health never loads rx or starts Cockpit listeners/timers.
local M = {}

function M.check()
    vim.health.start("nvim-pilot")

    local version = nil
    if vim.version ~= nil then
        local ok, parsed = pcall(vim.version)
        if ok and type(parsed) == "table" then
            version = parsed
        end
    end
    local current = version and string.format("%d.%d.%d", version.major, version.minor, version.patch or 0)
        or "unknown"
    local ok_version = version ~= nil
        and (version.major > 0
            or version.minor > 11
            or (version.minor == 11 and (version.patch or 0) >= 3))
    if ok_version then
        vim.health.ok("Neovim " .. current .. " (>= 0.11.3)")
    else
        vim.health.error("Neovim >= 0.11.3 is required; current version is " .. current)
    end

    if vim.uv ~= nil then
        vim.health.ok("vim.uv is available")
    else
        vim.health.error("vim.uv is not available")
    end

    if package.loaded["nvim-pilot.cockpit"] then
        local ok, cockpit_health = pcall(require, "nvim-pilot.cockpit.health")
        if ok and type(cockpit_health.check) == "function" then
            local checked, err = pcall(cockpit_health.check)
            if not checked then
                vim.health.error("cockpit health check failed: " .. tostring(err))
            end
        else
            vim.health.warn("cockpit health module unavailable: " .. tostring(cockpit_health))
        end
    else
        vim.health.info(
            "cockpit not loaded; enable explicitly with require('nvim-pilot').setup({ cockpit = ... }) on Neovim >= 0.13"
        )
    end
end

return M
