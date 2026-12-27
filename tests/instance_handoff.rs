//! Instance handoff plugin tests (U1, U2).
//!
//! Every scenario runs an isolated real Neovim process with a mock clipboard
//! provider that records writes without touching the host clipboard. A final
//! MCP test drives the commands through `exec_lua` like `tests/debug_session.rs`.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use common::{McpSession, find_binary};
use serde_json::Value;

fn git_root(dir: &Path) -> Option<PathBuf> {
    let output = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(dir)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    Some(PathBuf::from(text.trim()))
}

struct NvimRun {
    json: Value,
    cleanup_sockets: Vec<String>,
}

fn run_nvim_script(
    dir: &Path,
    cwd: &Path,
    body: &str,
    envs: &[(&str, &str)],
    extra_args: &[String],
) -> NvimRun {
    let socket = dir.join(format!("test-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&socket);
    let script = dir.join("scenario.lua");
    let wrapped = format!(
        "local function emit(value) io.stdout:write(vim.json.encode(value) .. '\\n') end\nvim.opt.rtp:prepend(vim.env.NP_TEST_REPO)\n{body}\n",
        body = body
    );
    std::fs::write(&script, &wrapped).expect("write lua script");

    let mut command = Command::new(find_binary("nvim"));
    command
        .arg("--headless")
        .arg("-n")
        .arg("-i")
        .arg("NONE")
        .arg("-u")
        .arg("NONE")
        .arg("--listen")
        .arg(&socket)
        .args(extra_args)
        .arg("-l")
        .arg(&script)
        .current_dir(cwd)
        .env("NP_TEST_REPO", env!("CARGO_MANIFEST_DIR"))
        .env_remove("NVIM_PILOT_DISABLE")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in envs {
        command.env(key, value);
    }

    let output = command.output().expect("run nvim");
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "nvim exited with {:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        stdout,
        stderr
    );
    let last_line = stdout
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_else(|| panic!("script printed no JSON\nstdout: {stdout}\nstderr: {stderr}"));
    let json: Value = serde_json::from_str(last_line).unwrap_or_else(|err| {
        panic!("invalid JSON line ({err}): {last_line}\nfull stdout:\n{stdout}\nstderr:\n{stderr}")
    });

    let mut cleanup_sockets = vec![socket.to_string_lossy().into_owned()];
    if let Some(plugin_addr) = json.get("plugin_address").and_then(Value::as_str) {
        cleanup_sockets.push(plugin_addr.to_string());
    }
    NvimRun {
        json,
        cleanup_sockets,
    }
}

impl Drop for NvimRun {
    fn drop(&mut self) {
        for path in &self.cleanup_sockets {
            let _ = std::fs::remove_file(path);
        }
    }
}

const MOCK_CLIPBOARD: &str = r#"
local copies = {}
local notes = {}
local paste_reads = 0
vim.g.clipboard = {
    name = 'mock',
    copy = {
        ['+'] = function(lines) table.insert(copies, table.concat(lines, '\n')) end,
        ['*'] = function() end,
    },
    paste = {
        ['+'] = function() paste_reads = paste_reads + 1; return { 'ORIGINAL_CLIP' } end,
        ['*'] = function() return { 'ORIGINAL_CLIP' } end,
    },
}
vim.notify = function(msg, level)
    table.insert(notes, { msg = tostring(msg), level = level or 0 })
end
local function decode_payload(text)
    local _, stop = text:find('@nvim-pilot ', 1, true)
    assert(stop, 'missing @nvim-pilot prefix in ' .. text)
    return vim.json.decode(text:sub(stop + 1))
end
"#;

#[test]
fn setup_registers_commands_once_and_disabled_instances_do_not_register() {
    let dir = tempfile::tempdir().unwrap();
    let script = format!(
        r#"{MOCK_CLIPBOARD}
local pilot = require('nvim-pilot')
pilot.setup({{}})
pilot.setup({{}})
local commands = {{
    vim.fn.exists(':NvimPilotCopy'),
    vim.fn.exists(':NvimPilotCopyContext'),
    vim.fn.exists(':NvimPilotInfo'),
}}
local after_setup = #copies
vim.cmd('NvimPilotCopy')
vim.cmd('NvimPilotCopyContext')
emit({{
    commands = commands,
    after_setup = after_setup,
    copy_count = #copies,
    first = decode_payload(copies[1]),
    second = decode_payload(copies[2]),
    first_raw = copies[1],
    plugin_address = pilot._server_address,
    server_address = pilot._server_address,
    listening = vim.fn.serverlist(),
    leader_np = vim.fn.maparg('<leader>np', 'n'),
    global_y = vim.fn.maparg('y', 'n'),
    pid = vim.fn.getpid(),
}})
"#
    );
    let run = run_nvim_script(dir.path(), dir.path(), &script, &[], &[]);
    let v = &run.json;
    assert_eq!(v["commands"], serde_json::json!([2, 2, 2]), "{v}");
    assert_eq!(
        v["after_setup"], 0,
        "setup itself must never write clipboard"
    );
    assert_eq!(v["copy_count"], 2, "each user command writes once: {v}");
    assert_eq!(v["first"]["context"], Value::Null);
    assert_eq!(v["first"]["pid"], v["pid"]);
    assert_eq!(v["first"]["target"], v["first"]["target"]);
    assert_eq!(v["first"]["pid"], v["second"]["pid"]);
    assert!(
        v["first_raw"]
            .as_str()
            .unwrap()
            .starts_with("@nvim-pilot {")
    );
    assert_eq!(v["leader_np"], "");
    assert_eq!(v["global_y"], "");
    assert!(
        v["listening"]
            .as_array()
            .unwrap()
            .contains(&v["server_address"])
    );

    let disabled_script = r#"
require('nvim-pilot').setup({})
local instance = require('nvim-pilot.instance')
emit({
    c1 = vim.fn.exists(':NvimPilotCopy'),
    c2 = vim.fn.exists(':NvimPilotCopyContext'),
    c3 = vim.fn.exists(':NvimPilotInfo'),
    address_nil = require('nvim-pilot')._server_address == nil,
    manual_nil = instance._manual == nil,
})
"#;
    let disabled = run_nvim_script(
        dir.path(),
        dir.path(),
        disabled_script,
        &[("NVIM_PILOT_DISABLE", "1")],
        &[],
    );
    assert_eq!(disabled.json["c1"], 0);
    assert_eq!(disabled.json["c2"], 0);
    assert_eq!(disabled.json["c3"], 0);
    assert_eq!(disabled.json["address_nil"], true);
    assert_eq!(disabled.json["manual_nil"], true);
}

#[test]
fn preferred_address_falls_back_and_stops_without_guessing_from_cwd() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let sub = repo.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&repo)
            .status()
            .unwrap()
            .success()
    );

    let script = format!(
        r#"{MOCK_CLIPBOARD}
local pilot = require('nvim-pilot')
local instance = require('nvim-pilot.instance')
pilot.setup({{}})
local initial_target = instance.resolve_target()
vim.cmd('NvimPilotCopy')
local initial_copy = decode_payload(copies[1])

local sub = vim.env.NP_SUBDIR
vim.cmd('cd ' .. vim.fn.fnameescape(sub))
vim.cmd('NvimPilotCopyContext')
local after_cd = decode_payload(copies[2])

vim.fn.serverstop(vim.v.servername)
local listening_after_stop = vim.fn.serverlist()
vim.cmd('NvimPilotCopy')
local fallback_copy = decode_payload(copies[3])

for _, addr in ipairs(vim.fn.serverlist()) do
    pcall(vim.fn.serverstop, addr)
end
local servers_after_all_stopped = #vim.fn.serverlist()
local ok_all, reason_all = instance.copy(false)
local manual_nil_after_missing_address = instance._manual == nil

-- Restore a valid server for address collection in JSON report.
emit({{
    initial_target = initial_target,
    first_target = initial_copy.target,
    after_cd_target = after_cd.target,
    after_cd_project = after_cd.context.project,
    fallback_target = fallback_copy.target,
    plugin_address = pilot._server_address,
    listening_after_stop = listening_after_stop,
    servers_after_all_stopped = servers_after_all_stopped,
    ok_all = ok_all,
    reason_all = reason_all,
    manual_nil_after_missing_address = manual_nil_after_missing_address,
    total_copies = #copies,
    paste_reads = paste_reads,
    has_success_note = (function()
        for _, note in ipairs(notes) do
            if note.msg:find('handed to clipboard provider', 1, true) then return true end
        end
        return false
    end)(),
    notes = notes,
}})
"#
    );
    let sub_str = sub.to_string_lossy().to_string();
    let run = run_nvim_script(dir.path(), &repo, &script, &[("NP_SUBDIR", &sub_str)], &[]);
    let v = &run.json;
    assert_eq!(v["first_target"], v["initial_target"]);
    assert_eq!(
        v["after_cd_target"], v["initial_target"],
        "target must not derive from cwd"
    );
    let project = PathBuf::from(v["after_cd_project"].as_str().unwrap());
    assert_eq!(git_root(&repo).unwrap(), project);
    assert_eq!(v["fallback_target"], v["plugin_address"]);
    assert!(
        v["listening_after_stop"]
            .as_array()
            .unwrap()
            .contains(&v["plugin_address"])
    );
    assert_eq!(v["servers_after_all_stopped"], 0);
    assert_eq!(v["ok_all"], false);
    assert_eq!(v["manual_nil_after_missing_address"], true);
    assert_eq!(
        v["total_copies"], 3,
        "all-invalid path must not write clipboard"
    );
    assert_eq!(v["paste_reads"], 0, "plugin must not read clipboard back");
    assert!(v["reason_all"].as_str().unwrap().contains("v:servername"));
}

#[test]
fn context_encoding_handles_paths_utf8_modified_null_and_exclusions() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let sub = repo.join("sub dir");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&repo)
            .status()
            .unwrap()
            .success()
    );
    let weird_name = "src-weird \"quote\" 中文\nname.lua";
    let weird_path = repo.join(weird_name);
    std::fs::write(&weird_path, "line one\n中文abc\n").unwrap();
    let outside_path = outside.join("outside file.txt");
    std::fs::write(&outside_path, "outside\n").unwrap();

    let script = format!(
        r#"{MOCK_CLIPBOARD}
local instance = require('nvim-pilot.instance')
require('nvim-pilot').setup({{}})
vim.cmd('cd ' .. vim.fn.fnameescape(vim.env.NP_SUBDIR))
vim.api.nvim_set_current_buf(vim.fn.bufadd(vim.env.NP_WEIRD))
local buf = vim.api.nvim_get_current_buf()
vim.api.nvim_buf_set_lines(buf, -1, -1, false, {{ 'BODY_SENTINEL_DO_NOT_LEAK' }})
vim.api.nvim_buf_set_name(buf, vim.env.NP_WEIRD)
vim.api.nvim_win_set_cursor(0, {{ 2, 3 }})
vim.cmd('NvimPilotCopyContext')
vim.cmd('NvimPilotCopy')
local context_copy = decode_payload(copies[1])
local plain_copy = decode_payload(copies[2])

-- Unnamed normal buffer.
vim.cmd('enew')
vim.cmd('NvimPilotCopyContext')
local unnamed_copy = decode_payload(copies[3])

-- Special nofile buffer with a secret name.
local special_buf = vim.api.nvim_create_buf(false, true)
vim.api.nvim_buf_set_name(special_buf, 'special-buffer-secret-name')
vim.api.nvim_set_current_buf(special_buf)
vim.cmd('NvimPilotCopyContext')
local special_copy = decode_payload(copies[4])

-- File outside the git project.
vim.api.nvim_set_current_buf(vim.fn.bufadd(vim.env.NP_OUTSIDE))
vim.cmd('NvimPilotCopyContext')
local outside_copy = decode_payload(copies[5])

emit({{
    context_copy = context_copy,
    plain_copy = plain_copy,
    unnamed_copy = unnamed_copy,
    special_copy = special_copy,
    outside_copy = outside_copy,
    raws = copies,
    context_text_had_newline = copies[1]:find('\n', 1, true) ~= nil,
    plain_has_context_key = copies[2]:find('"context"', 1, true) ~= nil,
    leaks_body = (function()
        for _, raw in ipairs(copies) do
            if raw:find('BODY_SENTINEL_DO_NOT_LEAK', 1, true) then return true end
        end
        return false
    end)(),
    leaks_env = (function()
        for _, raw in ipairs(copies) do
            if raw:find('ENV_SENTINEL_DO_NOT_LEAK', 1, true) then return true end
        end
        return false
    end)(),
    special_name_leaked = copies[4]:find('special-buffer-secret-name', 1, true) ~= nil,
    live_cursor = vim.api.nvim_win_get_cursor(vim.api.nvim_get_current_win()),
    pid = vim.fn.getpid(),
    plugin_address = require('nvim-pilot')._server_address,
}})
"#
    );
    let weird_str = weird_path.to_string_lossy().to_string();
    let sub_str = sub.to_string_lossy().to_string();
    let outside_str = outside_path.to_string_lossy().to_string();
    let run = run_nvim_script(
        dir.path(),
        &repo,
        &script,
        &[
            ("NP_WEIRD", &weird_str),
            ("NP_SUBDIR", &sub_str),
            ("NP_OUTSIDE", &outside_str),
            ("NVIM_PILOT_TEST_SECRET", "ENV_SENTINEL_DO_NOT_LEAK"),
        ],
        &[],
    );
    let v = &run.json;
    assert_eq!(
        v["context_text_had_newline"], false,
        "payload must be one physical line"
    );
    assert_eq!(v["plain_has_context_key"], false);
    assert_eq!(v["leaks_body"], false);
    assert_eq!(v["leaks_env"], false);
    assert_eq!(v["special_name_leaked"], false);

    let ctx = &v["context_copy"]["context"];
    assert_eq!(ctx["file"].as_str().unwrap(), weird_name, "{ctx}");
    assert_eq!(ctx["line"], 2);
    assert_eq!(
        ctx["byte_col"], 4,
        "byte column for 文 (bytes 3-5) is 1-based 4"
    );
    assert_eq!(ctx["modified"], true);
    let project_path = PathBuf::from(ctx["project"].as_str().unwrap());
    assert_eq!(
        std::fs::canonicalize(&project_path).unwrap(),
        std::fs::canonicalize(git_root(&repo).unwrap()).unwrap()
    );

    assert_eq!(v["unnamed_copy"]["context"]["file"], Value::Null);
    assert_eq!(v["special_copy"]["context"]["file"], Value::Null);
    assert_eq!(
        std::fs::canonicalize(v["outside_copy"]["context"]["file"].as_str().unwrap()).unwrap(),
        std::fs::canonicalize(&outside_str).unwrap(),
        "file outside project uses absolute path"
    );
    assert_eq!(v["context_copy"]["pid"], v["pid"]);
}

#[test]
fn missing_or_failing_provider_opens_readonly_manual_view_without_success_claim() {
    let dir = tempfile::tempdir().unwrap();
    let script = format!(
        r#"{MOCK_CLIPBOARD}
require('nvim-pilot').setup({{}})
local instance = require('nvim-pilot.instance')
vim.cmd('edit manual-source.txt')
local source_win = vim.api.nvim_get_current_win()

-- 1. Missing provider (invalid g:clipboard makes Executable() fail).
vim.g.clipboard = {{}}
local ok_missing, msg_missing = instance.copy(true, source_win)
local manual = instance._manual
local m_win, m_buf = manual.win, manual.buf
local m_lines = vim.api.nvim_buf_get_lines(m_buf, 0, -1, false)
local m_modifiable = vim.bo[m_buf].modifiable
local m_readonly = vim.bo[m_buf].readonly
local m_decoded = decode_payload(m_lines[1])
local notes_after_missing = vim.deepcopy(notes)
local messages_missing = vim.fn.execute('messages')
local target_not_in_messages = messages_missing:find(m_decoded.target, 1, true) == nil
local success_notes_after_missing = 0
for _, note in ipairs(notes_after_missing) do
    if note.msg:find('handed to clipboard provider', 1, true) then
        success_notes_after_missing = success_notes_after_missing + 1
    end
end
vim.api.nvim_win_close(m_win, true)

-- 2. Provider write raises an error: manual view replaces previous manual buffer.
vim.g.clipboard = {{
    name = 'throws',
    copy = {{ ['+'] = function() error('simulated provider write failure') end }},
    paste = {{ ['+'] = function() paste_reads = paste_reads + 1; return {{}} end }},
}}
local ok_fail = instance.copy(false, source_win)
local manual2 = instance._manual
local m2_lines = vim.api.nvim_buf_get_lines(manual2.buf, 0, -1, false)
local notes_after_fail = vim.deepcopy(notes)
local success_notes_total = 0
for _, note in ipairs(notes_after_fail) do
    if note.msg:find('handed to clipboard provider', 1, true) then
        success_notes_total = success_notes_total + 1
    end
end
local m1_invalid_after_replace = not vim.api.nvim_buf_is_valid(m_buf)
local m2_modifiable = vim.bo[manual2.buf].modifiable

-- Close manual view with q; returns focus to source window.
vim.api.nvim_feedkeys('q', 'x', false)
local manual_closed = manual2.win == nil or not vim.api.nvim_win_is_valid(manual2.win)
local back_at_source = vim.api.nvim_get_current_win() == source_win

emit({{
    ok_missing = ok_missing,
    m_modifiable = m_modifiable,
    m_readonly = m_readonly,
    m_line_count = #m_lines,
    m_decoded = m_decoded,
    m_raw = m_lines[1],
    target_not_in_messages = target_not_in_messages,
    success_notes_after_missing = success_notes_after_missing,
    notes_after_missing = notes_after_missing,
    paste_reads = paste_reads,
    ok_fail = ok_fail,
    m2_modifiable = m2_modifiable,
    m2_lines_count = #m2_lines,
    m2_decoded = decode_payload(m2_lines[1]),
    m1_invalid_after_replace = m1_invalid_after_replace,
    success_notes_total = success_notes_total,
    manual_closed = manual_closed,
    back_at_source = back_at_source,
}})
"#
    );
    let run = run_nvim_script(dir.path(), dir.path(), &script, &[], &[]);
    let v = &run.json;
    assert_eq!(v["ok_missing"], false);
    assert_eq!(v["m_modifiable"], false);
    assert_eq!(v["m_readonly"], true);
    assert_eq!(v["m_line_count"], 1);
    assert_eq!(v["m_raw"].as_str().unwrap().lines().count(), 1);
    assert!(v["m_decoded"]["pid"].as_u64().unwrap() > 0);
    assert_eq!(
        v["target_not_in_messages"], true,
        "full path must not enter message history"
    );
    assert_eq!(v["success_notes_after_missing"], 0);
    assert_eq!(
        v["paste_reads"], 0,
        "missing provider must never read clipboard"
    );
    assert_eq!(v["ok_fail"], false);
    assert_eq!(v["m2_modifiable"], false);
    assert_eq!(v["m2_lines_count"], 1);
    assert_eq!(v["m2_decoded"]["context"], Value::Null);
    assert_eq!(v["m1_invalid_after_replace"], true);
    assert_eq!(v["success_notes_total"], 0);
    assert_eq!(v["manual_closed"], true);
    assert_eq!(v["back_at_source"], true);
    let warn = &v["notes_after_missing"];
    assert!(warn.as_array().unwrap().iter().any(|n| n["level"] == 3));
}

#[test]
fn info_float_copies_snapshot_context_and_identifier_and_returns_to_source() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&repo)
            .status()
            .unwrap()
            .success()
    );
    let file = repo.join("note file.lua");
    std::fs::write(&file, "l1\n中文x\nl3\nl4\nl5\nl6\n").unwrap();

    let script = format!(
        r#"{MOCK_CLIPBOARD}
vim.keymap.set('n', 'y', '<Cmd>let g:global_y_hit = 1<CR>', {{ desc = 'user global y sentinel' }})
require('nvim-pilot').setup({{}})
local instance = require('nvim-pilot.instance')
vim.cmd('edit ' .. vim.fn.fnameescape(vim.env.NP_FILE))
local source_win = vim.api.nvim_get_current_win()
local source_buf = vim.api.nvim_get_current_buf()
vim.api.nvim_buf_set_lines(source_buf, -1, -1, false, {{ 'BODY_SENTINEL_FLOAT_HIDDEN' }})
vim.api.nvim_win_set_cursor(source_win, {{ 2, 3 }})

vim.cmd('NvimPilotInfo')
local float_win = M_INFO_WIN()
local float_buf = M_INFO_BUF()
local focused_float = vim.api.nvim_get_current_win() == float_win
local lines = vim.api.nvim_buf_get_lines(float_buf, 0, -1, false)
local joined = table.concat(lines, '\n')

-- Cursor moves in source window while viewing info: c still copies shown context snapshot.
vim.api.nvim_win_set_cursor(source_win, {{ 5, 0 }})
vim.api.nvim_feedkeys('c', 'x', false)
local after_c = {{
    copied = decode_payload(copies[1]),
    current_win = vim.api.nvim_get_current_win(),
    float_valid = vim.api.nvim_win_is_valid(float_win),
    float_buf_valid = vim.api.nvim_buf_is_valid(float_buf),
}}

-- Reopen info and press y.
vim.cmd('NvimPilotInfo')
local float2_buf = instance._info.buf
vim.api.nvim_feedkeys('y', 'x', false)
local after_y = {{
    copied = decode_payload(copies[2]),
    current_win = vim.api.nvim_get_current_win(),
    float2_buf_valid = vim.api.nvim_buf_is_valid(float2_buf),
}}

-- Reopen once more and close with q.
vim.cmd('NvimPilotInfo')
vim.api.nvim_feedkeys('q', 'x', false)

emit({{
    focused_float = focused_float,
    joined = joined,
    leaks_body = joined:find('BODY_SENTINEL_FLOAT_HIDDEN', 1, true) ~= nil,
    after_c = after_c,
    after_y = after_y,
    source_win = source_win,
    live_cursor_after = vim.api.nvim_win_get_cursor(source_win),
    global_y_map = vim.fn.maparg('y', 'n', false, true).desc,
    global_y_in_info_buffer_scope_only = true,
    leader_np = vim.fn.maparg('<leader>np', 'n'),
    final_current_win = vim.api.nvim_get_current_win(),
    info_cleared = instance._info == nil,
    plugin_address = require('nvim-pilot')._server_address,
}})
"#
    )
    .replace("M_INFO_WIN()", "instance._info.win")
    .replace("M_INFO_BUF()", "instance._info.buf");
    let file_str = file.to_string_lossy().to_string();
    let run = run_nvim_script(dir.path(), &repo, &script, &[("NP_FILE", &file_str)], &[]);
    let v = &run.json;
    assert_eq!(v["focused_float"], true);
    assert_eq!(v["leaks_body"], false);
    assert!(v["joined"].as_str().unwrap().contains("note file.lua"));
    assert_eq!(
        v["after_c"]["current_win"], v["source_win"],
        "c returns focus to source window"
    );
    assert_eq!(v["after_c"]["float_valid"], false);
    assert_eq!(v["after_c"]["float_buf_valid"], false);
    let ctx = &v["after_c"]["copied"]["context"];
    assert_eq!(ctx["file"].as_str().unwrap(), "note file.lua");
    assert_eq!(
        ctx["line"], 2,
        "c copies the snapshot shown when info opened"
    );
    assert_eq!(ctx["byte_col"], 4);
    assert_eq!(ctx["modified"], true);
    assert_ne!(
        v["live_cursor_after"][0].as_i64().unwrap(),
        2,
        "live position moved away from snapshot"
    );
    assert_eq!(v["after_y"]["copied"]["context"], Value::Null);
    assert_eq!(v["after_y"]["copied"]["pid"], v["after_c"]["copied"]["pid"]);
    assert_eq!(v["after_y"]["current_win"], v["source_win"]);
    assert_eq!(v["after_y"]["float2_buf_valid"], false);
    assert_eq!(
        v["final_current_win"], v["source_win"],
        "q returns to source window"
    );
    assert_eq!(v["info_cleared"], true);
    assert_eq!(v["leader_np"], "");
    assert!(
        v["global_y_map"]
            .as_str()
            .unwrap()
            .contains("user global y sentinel")
    );
}

#[test]
fn info_float_refuses_closed_or_changed_source_and_closes_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let file_a = dir.path().join("alpha.txt");
    let file_b = dir.path().join("beta.txt");
    std::fs::write(&file_a, "a\n").unwrap();
    std::fs::write(&file_b, "b\n").unwrap();

    let script = format!(
        r#"{MOCK_CLIPBOARD}
require('nvim-pilot').setup({{}})
local instance = require('nvim-pilot.instance')
vim.cmd('edit ' .. vim.fn.fnameescape(vim.env.NP_A))
local win_a = vim.api.nvim_get_current_win()
vim.cmd('vsplit ' .. vim.fn.fnameescape(vim.env.NP_B))
local win_b = vim.api.nvim_get_current_win()
local win_a = vim.fn.win_findbuf(vim.fn.bufnr(vim.env.NP_A))[1] or nil
-- Ensure win_a refers to alpha window.
for _, w in ipairs(vim.api.nvim_list_wins()) do
    if w ~= vim.api.nvim_get_current_win() then win_a = w end
end
vim.api.nvim_set_current_win(win_a)
vim.cmd('NvimPilotInfo')
local float1_buf = instance._info.buf
local source_in_info = instance._info.source_win

vim.api.nvim_win_close(source_in_info, true)
vim.api.nvim_set_current_win(float1_buf and vim.fn.bufwinid(float1_buf) or win_b)
vim.api.nvim_feedkeys('c', 'x', false)
vim.api.nvim_feedkeys('y', 'x', false)
local copies_after_closed_source = #copies
local warns_closed = 0
for _, note in ipairs(notes) do
    if note.msg:find('reopen :NvimPilotInfo', 1, true) then warns_closed = warns_closed + 1 end
end
local listed_before_close = #vim.fn.getbufinfo({{ buflisted = 1 }})
vim.api.nvim_feedkeys('q', 'x', false)
local listed_after_close = #vim.fn.getbufinfo({{ buflisted = 1 }})
local float1_buf_valid = vim.api.nvim_buf_is_valid(float1_buf)
local win_after_q = vim.api.nvim_get_current_win()
local buf_after_q_name = vim.api.nvim_buf_get_name(vim.api.nvim_win_get_buf(win_after_q))

-- Source window switches buffer while info open.
vim.api.nvim_set_current_win(win_b)
vim.cmd('NvimPilotInfo')
local buf_c = vim.api.nvim_create_buf(true, false)
vim.api.nvim_win_set_buf(win_b, buf_c)
vim.api.nvim_feedkeys('y', 'x', false)
local copies_after_buf_switch = #copies
local buf_warn = false
for _, note in ipairs(notes) do
    if note.msg:find('source window changed buffer', 1, true) then buf_warn = true end
end
vim.api.nvim_feedkeys('q', 'x', false)

emit({{
    source_in_info = source_in_info,
    win_a = win_a,
    copies_after_closed_source = copies_after_closed_source,
    warns_closed = warns_closed,
    listed_same = listed_before_close == listed_after_close,
    float1_buf_valid = float1_buf_valid,
    buf_after_q_name = buf_after_q_name,
    beta_path = vim.fn.fnamemodify(vim.env.NP_B, ':p'),
    copies_after_buf_switch = copies_after_buf_switch,
    buf_warn = buf_warn,
    info_cleared = instance._info == nil,
    plugin_address = require('nvim-pilot')._server_address,
}})
"#
    );
    let a_str = file_a.to_string_lossy().to_string();
    let b_str = file_b.to_string_lossy().to_string();
    let run = run_nvim_script(
        dir.path(),
        dir.path(),
        &script,
        &[("NP_A", &a_str), ("NP_B", &b_str)],
        &[],
    );
    let v = &run.json;
    assert_eq!(v["source_in_info"], v["win_a"]);
    assert_eq!(
        v["copies_after_closed_source"], 0,
        "closed source must refuse copy"
    );
    assert!(v["warns_closed"].as_u64().unwrap() >= 2, "{v}");
    assert_eq!(
        v["listed_same"], true,
        "closing float must not open unrelated files"
    );
    assert_eq!(v["float1_buf_valid"], false);
    assert_eq!(
        std::fs::canonicalize(v["buf_after_q_name"].as_str().unwrap()).unwrap(),
        std::fs::canonicalize(v["beta_path"].as_str().unwrap()).unwrap()
    );
    assert_eq!(v["copies_after_buf_switch"], 0);
    assert_eq!(v["buf_warn"], true);
    assert_eq!(v["info_cleared"], true);
}

#[test]
fn info_float_handles_small_window_long_paths_and_repeated_open() {
    let dir = tempfile::tempdir().unwrap();
    let long_dir = dir.path().join("a".repeat(80));
    std::fs::create_dir_all(&long_dir).unwrap();
    let file = long_dir.join("nested-long-path-file-name.lua");
    std::fs::write(&file, "body\n").unwrap();

    let script = format!(
        r#"{MOCK_CLIPBOARD}
require('nvim-pilot').setup({{}})
local instance = require('nvim-pilot.instance')
vim.o.columns = 36
vim.o.lines = 12
vim.cmd('edit ' .. vim.fn.fnameescape(vim.env.NP_FILE))

local bufs = {{}}
for i = 1, 4 do
    vim.cmd('NvimPilotInfo')
    table.insert(bufs, instance._info.buf)
    if i < 4 then
        vim.cmd('NvimPilotInfo')
        table.insert(bufs, instance._info.buf)
        -- Close via native window close too, exercising autocmd cleanup.
        local w = instance._info.win
        vim.api.nvim_win_close(w, true)
    end
end

local win = instance._info.win
local cfg = vim.api.nvim_win_get_config(win)
local width, height = cfg.width, cfg.height
local wrap = vim.wo[win].wrap
-- Move to the longest line (project/file) and press $ to scroll horizontally.
local lines = vim.api.nvim_buf_get_lines(0, 0, -1, false)
local longest_line, longest_len = 1, 0
for idx, line in ipairs(lines) do
    if #line > longest_len then longest_line, longest_len = idx, #line end
end
vim.api.nvim_win_set_cursor(win, {{ longest_line, 0 }})
vim.api.nvim_feedkeys('$', 'x', false)
local leftcol = vim.api.nvim_win_call(win, function() vim.cmd('redraw'); return vim.fn.winsaveview().leftcol end)
vim.api.nvim_feedkeys('q', 'x', false)

local all_wiped = true
local remaining_info_bufs = 0
for _, b in ipairs(bufs) do
    if vim.api.nvim_buf_is_valid(b) then
        all_wiped = false
        local first = vim.api.nvim_buf_get_lines(b, 0, 1, false)[1] or ''
        if first:find('source window:', 1, true) then remaining_info_bufs = remaining_info_bufs + 1 end
    end
end

emit({{
    width = width,
    height = height,
    columns = vim.o.columns,
    lines_opt = vim.o.lines,
    wrap = wrap,
    leftcol = leftcol,
    longest_len = longest_len,
    plugin_address = require('nvim-pilot')._server_address,
    all_wiped = all_wiped,
    remaining_info_bufs = remaining_info_bufs,
    info_nil = instance._info == nil,
}})
"#
    );
    let file_str = file.to_string_lossy().to_string();
    let run = run_nvim_script(
        dir.path(),
        dir.path(),
        &script,
        &[("NP_FILE", &file_str)],
        &[],
    );
    let v = &run.json;
    assert!(
        v["width"].as_u64().unwrap() <= 34 && v["width"].as_u64().unwrap() >= 10,
        "{v}"
    );
    assert!(v["height"].as_u64().unwrap() <= 10 && v["height"].as_u64().unwrap() >= 1);
    assert_eq!(v["wrap"], false);
    assert!(
        v["leftcol"].as_u64().unwrap() > 0,
        "long path should scroll horizontally: {v}"
    );
    assert_eq!(
        v["all_wiped"], true,
        "repeated open must wipe temporary buffers"
    );
    assert_eq!(v["remaining_info_bufs"], 0);
    assert_eq!(v["info_nil"], true);
}

#[tokio::test]
async fn mcp_exec_lua_drives_copy_commands_against_target_instance()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let socket = dir.path().join("mcp-handoff.sock");
    let socket_str = socket.to_string_lossy().to_string();
    let child = Command::new(find_binary("nvim"))
        .args([
            "--headless",
            "-n",
            "-i",
            "NONE",
            "-u",
            "NONE",
            "--cmd",
            &format!(
                "lua vim.opt.rtp:prepend('{}')",
                env!("CARGO_MANIFEST_DIR").replace('\'', "''")
            ),
            "--listen",
            &socket_str,
        ])
        .current_dir(dir.path())
        .env_remove("NVIM_PILOT_DISABLE")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let mut child = child?;
    let started = std::time::Instant::now();
    while std::os::unix::net::UnixStream::connect(&socket).is_err() {
        if started.elapsed() > std::time::Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("target nvim did not listen".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }

    let result = async {
        let mut session = McpSession::start().await?;
        let connected = session
            .call("connect", serde_json::json!({"target": socket_str}))
            .await?;
        let connection_id = connected["connection_id"].as_str().unwrap().to_string();
        let exec = session
            .call(
                "exec_lua",
                serde_json::json!({
                    "connection_id": connection_id,
                    "format": "json",
                    "code": r#"
                        local copies = {}
                        vim.g.clipboard = {
                            name = 'mcp-mock',
                            copy = { ['+'] = function(lines) table.insert(copies, table.concat(lines, '')) end },
                            paste = { ['+'] = function() return {} end },
                        }
                        require('nvim-pilot').setup({})
                        vim.cmd('NvimPilotCopy')
                        vim.cmd('NvimPilotCopyContext')
                        return vim.json.encode({
                            pid = vim.fn.getpid(),
                            target = copies[1] and vim.json.decode(copies[1]:sub(12)).target or nil,
                            first = copies[1],
                            second = copies[2],
                            count = #copies,
                        })
                    "#
                }),
            )
            .await?;
        session.close().await;
        Ok::<Value, Box<dyn std::error::Error>>(exec)
    }
    .await;

    let _ = child.kill();
    let _ = child.wait();
    let result = result?;
    let inner = if let Some(text) = result["result"].as_str() {
        serde_json::from_str::<Value>(text).unwrap_or(Value::Null)
    } else {
        result["result"].clone()
    };
    let plugin_sock = inner["target"].as_str().unwrap_or_default().to_string();
    if !plugin_sock.is_empty() && plugin_sock != socket_str {
        let _ = std::fs::remove_file(&plugin_sock);
    }
    assert_eq!(inner["count"], 2, "exec_lua result: {result}");
    assert!(inner["first"].as_str().unwrap().starts_with("@nvim-pilot "));
    assert_ne!(inner["second"], inner["first"]);
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn restricted_list_and_exact_target_never_probe_env_third_address()
-> Result<(), Box<dyn std::error::Error>> {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let dir = tempfile::tempdir()?;
    let a_dir = dir.path().join("project-a");
    let b_dir = dir.path().join("project-b");
    std::fs::create_dir_all(&a_dir)?;
    std::fs::create_dir_all(&b_dir)?;

    // A single Neovim instance listening on two unix sockets.
    let a_sock = dir.path().join("a.sock");
    let b_sock = dir.path().join("b-alias.sock");
    struct ChildGuard(std::process::Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut nvim_a = ChildGuard(
        Command::new(find_binary("nvim"))
            .args(["--headless", "-n", "-i", "NONE", "-u", "NONE", "--listen"])
            .arg(&a_sock)
            .current_dir(&a_dir)
            .env_remove("NVIM_PILOT_DISABLE")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?,
    );
    let started = std::time::Instant::now();
    while std::os::unix::net::UnixStream::connect(&a_sock).is_err() {
        if started.elapsed() > std::time::Duration::from_secs(10) {
            let _ = nvim_a.0.kill();
            let _ = nvim_a.0.wait();
            return Err("nvim_a did not listen".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    // Start the second socket on the same instance over RPC.
    let a_str = a_sock.to_string_lossy().to_string();
    let b_str = b_sock.to_string_lossy().to_string();
    let rpc_out = Command::new(find_binary("nvim"))
        .args(["--server", &a_str, "--remote-expr"])
        .arg(format!("serverstart('{b_str}')"))
        .output()?;
    assert!(
        rpc_out.status.success(),
        "serverstart failed: {:?}",
        rpc_out
    );
    let started_b = std::time::Instant::now();
    while std::os::unix::net::UnixStream::connect(&b_sock).is_err() {
        if started_b.elapsed() > std::time::Duration::from_secs(5) {
            let _ = nvim_a.0.kill();
            let _ = nvim_a.0.wait();
            return Err("alias socket did not listen".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }

    // Second distinct Neovim instance in another project.
    let other_sock = dir.path().join("other.sock");
    let mut nvim_other = ChildGuard(
        Command::new(find_binary("nvim"))
            .args(["--headless", "-n", "-i", "NONE", "-u", "NONE", "--listen"])
            .arg(&other_sock)
            .current_dir(&b_dir)
            .env_remove("NVIM_PILOT_DISABLE")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?,
    );
    let started2 = std::time::Instant::now();
    while std::os::unix::net::UnixStream::connect(&other_sock).is_err() {
        if started2.elapsed() > std::time::Duration::from_secs(10) {
            let _ = nvim_other.0.kill();
            let _ = nvim_other.0.wait();
            let _ = nvim_a.0.kill();
            let _ = nvim_a.0.wait();
            return Err("nvim_other did not listen".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }

    // Counting listener for third address (`$NVIM`): any TCP connect to it is
    // recorded, whether or not the probe later fails RPC handshake.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let third_addr = listener.local_addr()?.to_string();
    let accepts = Arc::new(AtomicUsize::new(0));
    let accepts_task = accepts.clone();
    let accept_task = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            accepts_task.fetch_add(1, Ordering::SeqCst);
            drop(stream);
        }
    });

    let empty_data = dir.path().join("empty-xdg");
    std::fs::create_dir_all(&empty_data)?;
    let other_str = other_sock.to_string_lossy().to_string();
    let empty_str = empty_data.to_string_lossy().to_string();

    let result = async {
        let mut session = McpSession::start_with_env(&[
            ("NVIM", &third_addr),
            ("XDG_DATA_HOME", &empty_str),
            ("XDG_RUNTIME_DIR", &empty_str),
        ])
        .await?;

        // 1. Exact resolve_instance and inspect_instance never touch $NVIM.
        let resolved = session
            .call("resolve_instance", serde_json::json!({"target": a_str}))
            .await?;
        assert_eq!(resolved["status"], "unique", "{resolved}");
        let inspected = session
            .call("inspect_instance", serde_json::json!({"target": a_str}))
            .await?;
        assert_eq!(inspected["status"], "unique", "{inspected}");
        assert_eq!(
            accepts.load(Ordering::SeqCst),
            0,
            "exact target resolution/inspect connected to $NVIM"
        );

        // 2. Restricted list with two aliases merges one verified instance and
        // zero contact with $NVIM (even with all=true).
        let listed = session
            .call(
                "list_instances",
                serde_json::json!({
                    "targets": [a_str, b_str],
                    "all": true,
                    "restrict_to_targets": true
                }),
            )
            .await?;
        let items = listed["instances"].as_array().expect("instances array");
        assert_eq!(items.len(), 1, "{listed}");
        assert!(items[0]["target"].is_string(), "{listed}");
        let all_addrs: Vec<&str> = std::iter::once(items[0]["target"].as_str().unwrap_or(""))
            .chain(
                items[0]["aliases"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str()),
            )
            .collect();
        assert!(all_addrs.contains(&a_str.as_str()), "{listed}");
        assert!(all_addrs.contains(&b_str.as_str()), "{listed}");
        assert_eq!(
            accepts.load(Ordering::SeqCst),
            0,
            "restricted list touched $NVIM"
        );

        // 3. Two different PIDs are never merged as aliases; stale address
        // does not produce a fabricated alias.
        let two_pids = session
            .call(
                "list_instances",
                serde_json::json!({
                    "targets": [a_str, other_str],
                    "all": true,
                    "restrict_to_targets": true
                }),
            )
            .await?;
        let two_items = two_pids["instances"].as_array().unwrap();
        assert_eq!(two_items.len(), 2, "{two_pids}");
        assert_ne!(two_items[0]["pid"], two_items[1]["pid"], "{two_pids}");
        assert_eq!(two_items[0]["aliases"], serde_json::json!([]), "{two_pids}");
        assert_eq!(two_items[1]["aliases"], serde_json::json!([]), "{two_pids}");

        let stale = dir.path().join("stale.sock");
        let _ = std::os::unix::net::UnixListener::bind(&stale)?;
        std::fs::remove_file(&stale)?;
        let _listener = std::os::unix::net::UnixListener::bind(&stale)?;
        drop(_listener);
        std::fs::remove_file(&stale)?;
        let with_stale = session
            .call(
                "list_instances",
                serde_json::json!({
                    "targets": [a_str, stale.to_string_lossy()],
                    "all": true,
                    "restrict_to_targets": true
                }),
            )
            .await?;
        assert_eq!(
            with_stale["instances"].as_array().unwrap().len(),
            1,
            "{with_stale}"
        );
        assert_eq!(
            with_stale["instances"][0]["aliases"],
            serde_json::json!([]),
            "{with_stale}"
        );
        assert_eq!(
            accepts.load(Ordering::SeqCst),
            0,
            "still zero $NVIM connections"
        );

        // 4. Restricted with empty targets is rejected before discovery.
        let empty_err = session
            .call_raw(
                "list_instances",
                serde_json::json!({"targets": [], "restrict_to_targets": true}),
            )
            .await
            .expect_err("restrict_to_targets with empty targets must fail");
        assert!(empty_err.contains("non-empty targets"), "{empty_err}");
        assert_eq!(accepts.load(Ordering::SeqCst), 0);

        // 5. Default list (no restriction) still enumerates $NVIM env candidate
        // and keeps additive targets behavior.
        let default_list = session
            .call("list_instances", serde_json::json!({"all": true}))
            .await?;
        let _ = default_list;
        let wait_start = std::time::Instant::now();
        while accepts.load(Ordering::SeqCst) == 0
            && wait_start.elapsed() < std::time::Duration::from_secs(1)
        {
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert!(
            accepts.load(Ordering::SeqCst) >= 1,
            "default list should still probe $NVIM candidate"
        );

        session.close().await;
        Ok::<(), Box<dyn std::error::Error>>(())
    }
    .await;

    accept_task.abort();
    let _ = nvim_a.0.kill();
    let _ = nvim_a.0.wait();
    let _ = nvim_other.0.kill();
    let _ = nvim_other.0.wait();
    result
}
