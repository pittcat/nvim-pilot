local MiniTest = require("mini.test")
local expect = MiniTest.expect
local runs = require("nvim-pilot.cockpit.runs")

local T = MiniTest.new_set({
    hooks = {
        pre_case = function()
            runs.reset()
            runs.configure({ max_completed = 100 })
        end,
        post_case = function()
            runs.reset()
        end,
    },
})

T["runs track running and terminal states with copied results"] = function()
    local run = runs.start({ target = "demo_panel", trigger = "manual", revision = "rev1" })
    expect.equality(run.status, "running")
    expect.equality(run.found, true)
    local fetched = runs.get(run.run_id)
    expect.equality(fetched.status, "running")
    fetched.status = "mutated"
    expect.equality(runs.get(run.run_id).status, "running")
    local finished = runs.finish(run.run_id, "ok", { generation = 2, revision = "rev2" })
    expect.equality(finished.status, "ok")
    expect.equality(finished.generation, 2)
    expect.equality(runs.get(run.run_id).revision, "rev2")
    expect.equality(runs.last_for("demo_panel"), run.run_id)
    local missing = runs.get(99999)
    expect.equality(missing.found, false)
    expect.equality(missing.reason, "not_found")
end

T["completed runs are evicted by count without evicting running runs"] = function()
    runs.configure({ max_completed = 2 })
    local first = runs.start({ target = "t", trigger = "auto" })
    runs.finish(first.run_id, "ok")
    local second = runs.start({ target = "t", trigger = "auto" })
    runs.finish(second.run_id, "ok")
    local running = runs.start({ target = "t", trigger = "auto" })
    local fourth = runs.start({ target = "t", trigger = "auto" })
    runs.finish(fourth.run_id, "ok")
    -- Evict oldest completed (first), keep the running one and the newest two.
    expect.equality(runs.get(first.run_id).found, false)
    expect.equality(runs.get(second.run_id).found, true)
    expect.equality(runs.get(running.run_id).found, true)
    expect.equality(runs.get(fourth.run_id).found, true)
end

T["only documented terminal states are accepted"] = function()
    local run = runs.start({ target = "t" })
    expect.error(function()
        runs.finish(run.run_id, "bogus")
    end, "invalid terminal status")
    for _, state in ipairs({ "ok", "precheck_failed", "recovered", "restart_required" }) do
        local item = runs.start({ target = "t" })
        expect.equality(runs.finish(item.run_id, state).status, state)
    end
end

T["default cap 100 running visibility last_for eviction and double finish safety"] = function()
    runs.reset()
    runs.configure({ max_completed = 100 })
    local runs_mod = runs
    local first
    for i = 1, 100 do
        local item = runs_mod.start({ target = "t1", trigger = "manual" })
        runs_mod.finish(item.run_id, "ok")
        first = first or item.run_id
    end
    expect.equality(runs_mod.count(), 100)
    local pending = runs_mod.start({ target = "t1", trigger = "manual" })
    -- count() counts running records too, transiently exceeding max_completed.
    expect.equality(runs_mod.count(), 101)
    runs_mod.finish(pending.run_id, "ok")
    expect.equality(runs_mod.count(), 100)
    expect.equality(first, 1)
    expect.equality(runs_mod.get(first).found, false)
    expect.equality(runs_mod.get(pending.run_id).found, true)

    -- Evict all t1 records with t2 runs: last_for('t1') never points at an evicted id.
    runs_mod.reset()
    runs_mod.configure({ max_completed = 3 })
    local t1_run = runs_mod.start({ target = "t1" })
    runs_mod.finish(t1_run.run_id, "ok")
    for _ = 1, 4 do
        local other = runs_mod.start({ target = "t2" })
        runs_mod.finish(other.run_id, "ok")
    end
    expect.equality(runs_mod.get(t1_run.run_id).found, false)
    expect.equality(runs_mod.last_for("t1"), nil)
    expect.equality(runs_mod.get(runs_mod.last_for("t1") or -1).found, false)

    -- A later run started after eviction updates last_for to a retained record.
    local t1_new = runs_mod.start({ target = "t1" })
    runs_mod.finish(t1_new.run_id, "ok")
    expect.equality(runs_mod.last_for("t1"), t1_new.run_id)
    expect.equality(runs_mod.get(runs_mod.last_for("t1")).found, true)

    -- Double finish is idempotent and never overwrites terminal state or fields.
    local once = runs_mod.start({ target = "t3" })
    local first_finish = runs_mod.finish(once.run_id, "ok", { marker_field = 1 })
    local twice = runs_mod.finish(once.run_id, "restart_required", { reason_code = "second" })
    expect.equality(twice.status, "ok")
    expect.equality(twice.marker_field, 1)
    expect.equality(twice.reason_code, nil)
    expect.equality(twice.finished_ns, first_finish.finished_ns)
    expect.equality(runs_mod.get(once.run_id).status, "ok")

    runs_mod.reset()
    runs_mod.configure({ max_completed = 100 })
end

T["U7 business probe evidence is private, matched and immutable per read"] = function()
    local run = runs.start({ target = "t", generation = 3, revision = "r3" })
    runs.finish(run.run_id, "ok", { generation = 3, revision = "r3" }, {
        state = "ok",
        snapshot = { marker = "A", nested = { value = 1 } },
    })

    local public_record = runs.get(run.run_id)
    expect.equality(public_record.has_business_evidence, true)
    expect.equality(public_record.business_probe, nil)

    local probe1 = runs.probe(run.run_id, { target = "t", generation = 3, revision = "r3", entry = "mod.t" })
    expect.equality(probe1.available, true)
    expect.equality(probe1.ok, true)
    expect.equality(probe1.source, "run_record")
    expect.equality(probe1.entry, "mod.t")
    expect.equality(probe1.snapshot.marker, "A")

    probe1.snapshot.marker = "MUTATED"
    probe1.snapshot.nested.value = 99
    local probe2 = runs.probe(run.run_id, { target = "t" })
    expect.equality(probe2.snapshot.marker, "A")
    expect.equality(probe2.snapshot.nested.value, 1)

    local mismatch_cases = {
        { opts = { target = "other" }, reason = "target_mismatch" },
        { opts = { generation = 99 }, reason = "generation_mismatch" },
        { opts = { revision = "old" }, reason = "revision_mismatch" },
    }
    for _, item in ipairs(mismatch_cases) do
        local p = runs.probe(run.run_id, item.opts)
        expect.equality(p.available, false)
        expect.equality(p.ok, false)
        expect.equality(p.reason, item.reason)
    end
end

T["U7 non-ok, unavailable-limit, not-found and evicted probes never borrow success"] = function()
    runs.configure({ max_completed = 2 })
    local r1 = runs.start({ target = "t" })
    runs.finish(r1.run_id, "ok", {}, { state = "ok", snapshot = { marker = "A" } })

    local r2 = runs.start({ target = "t" })
    runs.finish(r2.run_id, "recovered", {}, { state = "ok", snapshot = { marker = "B" } })
    local p_rec = runs.probe(r2.run_id, { target = "t" })
    expect.equality(p_rec.available, false)
    expect.equality(p_rec.ok, false)
    expect.equality(p_rec.reason, "run_status_recovered")

    local r3 = runs.start({ target = "t" })
    runs.finish(
        r3.run_id,
        "ok",
        {},
        { state = "unavailable", reason = "evidence_limit_exceeded", encoded_bytes = 300000 }
    )
    local p_lim = runs.probe(r3.run_id, { target = "t" })
    expect.equality(p_lim.available, false)
    expect.equality(p_lim.ok, false)
    expect.equality(p_lim.reason, "evidence_limit_exceeded")

    local missing = runs.probe(99999, { target = "t" })
    expect.equality(missing.available, false)
    expect.equality(missing.reason, "run_not_found")

    -- Evict r1 (completed oldest beyond max_completed=2 once another finishes).
    local r4 = runs.start({ target = "t" })
    runs.finish(r4.run_id, "ok", {}, { state = "ok", snapshot = { marker = "D" } })
    expect.equality(runs.get(r1.run_id).found, false)
    local p_evicted = runs.probe(r1.run_id, { target = "t" })
    expect.equality(p_evicted.available, false)
    expect.equality(p_evicted.ok, false)
    expect.equality(p_evicted.reason, "run_not_found")
end

return T
