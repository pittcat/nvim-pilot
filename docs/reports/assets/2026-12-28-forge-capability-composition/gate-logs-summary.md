# Sanitized gate logs summary

```
full_forge_chain:
uv lock --check + ruff check . + ruff format --check . + ty check src tests + pytest: 527 passed, 2 skipped (linux-pinned bootstrap fixtures) in 522.45s, exit 0

final_python_static_and_unit:
uv lock --check + ruff check + ruff format --check (144 files) + ty check + manifest/template/skill unit tests: 98 passed

cargo_required_targets:
talled_lua_skills_run_their_preflight_standalone ... ok
test symlinked_subpath_is_rejected ... ok
test symlinked_template_directory_is_rejected ... ok
test single_and_multiple_installs_keep_other_skills_absent ... ok
test reinstall_skips_identical_files_without_touching_them ... ok
test legacy_nvim_mcp_install_reports_conflicts_and_is_not_auto_removed ... ok
test u8_install_and_upgrade_sync_updated_shared_references ... ok
test installed_skills_receive_handoff_rules_on_fresh_install_and_force_upgrade ... ok
test each_single_skill_install_is_self_contained_outside_the_source_tree ... ok
test every_installed_skill_has_resolvable_markdown_references_and_detects_a_missing_one ... ok
test u8_installed_skill_examples_drive_real_tool_success_timeout_alias_and_loss_workflows ... ok

test result: ok. 20 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.04s

cargo_test_exit=0


check_skills_package:
check-skills-package: OK (exit 0); offline release build from crate passed 62 lib tests outside source tree; skills_lua: 12 checks passed; nix not installed -> Nix binary skipped (unverified)

test_plugin_development:
ying extra sensitive fields never exports
52 passed, 0 failed
parallel-jobs summary: total=6 concurrency=4 interrupted=None logs=<TMPDIR>/tmp.eqncmqcHnH/logs
job joint:rust: PASSED exit=0 duration_ms=199006 log=<TMPDIR>/tmp.eqncmqcHnH/logs/joint_rust.log
job joint:forge: PASSED exit=0 duration_ms=76780 log=<TMPDIR>/tmp.eqncmqcHnH/logs/joint_forge.log
job joint:native_all: PASSED exit=0 duration_ms=5058 log=<TMPDIR>/tmp.eqncmqcHnH/logs/joint_native_all.log
job joint:native_smoke: PASSED exit=0 duration_ms=117 log=<TMPDIR>/tmp.eqncmqcHnH/logs/joint_native_smoke.log
job joint:evidence_self: PASSED exit=0 duration_ms=189 log=<TMPDIR>/tmp.eqncmqcHnH/logs/joint_evidence_self.log
job joint:trace_viewer: PASSED exit=0 duration_ms=4480 log=<TMPDIR>/tmp.eqncmqcHnH/logs/joint_trace_viewer.log
first_failure: none
exit=0


clippy_and_lib:
cargo clippy --all-targets --all-features --locked -- -D warnings: exit 0; cargo fmt --check: exit 0; lib skills_only_name_existing_tools_and_parameters and skills::catalog::tests (12 tests): passed
```
