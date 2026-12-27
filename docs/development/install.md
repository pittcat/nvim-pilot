# Post-Update Build, Install and Skill Sync

After completing any feature update, always rebuild and reinstall the binary,
and overwrite the previously installed skills with the updated bundled copies:

```bash
cargo install --path . --force --locked
nvim-pilot skills install --dir "$HOME/.agents/skills" --force
```

Reinstall skills to every directory the user has them installed in (for example
`~/.agents/skills` or `~/.claude/skills`) using `--force` so existing files are
replaced with the new versions.

Restarting the running service after a code update is mandatory: replacing the
binary on disk does not update a process that is already in memory. Never finish
an update while a user-facing `nvim-pilot` HTTP service is still serving the old
build.

1. Inspect `nvim-pilot service status --json` first.
2. Restart through the service's actual supervisor:
   - If `startup_record_verified` and `control_reachable` are true, run
     `nvim-pilot service restart --json` (controlled drain + manager restart).
   - If the service predates startup records (for example a launchd job without
     a verified record), restart it through that supervisor, such as
     `launchctl kickstart -k gui/$(id -u)/com.github.pittcat.nvim-pilot`.
     Never leave the legacy process running on the old image just because
     `service restart` refuses unverified records.
3. Verify after restart: confirm a new PID/start time, `stale_binary == false`,
   `accepting == true`, and that the configured listener (for example
   `127.0.0.1:8080`) answers requests. Report the new PID and verification
   evidence in the handoff or final reply. Never kill processes by broad
   command-line patterns or touch other sessions' stdio servers.

## Resource bundles

Runtime resource bundles can be built, installed and inspected offline:

```bash
nvim-pilot resources pack --from . --output /tmp/nvim-pilot-bundle --json
nvim-pilot resources install --from /tmp/nvim-pilot-bundle --json
nvim-pilot resources status --json
```
