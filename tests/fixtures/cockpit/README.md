# Cockpit integration fixtures

`demo_project/` is the disposable managed target used by
`tests/cockpit_e2e.rs` and `tests/cockpit_faults.rs`. Each scenario copies it
to a private temporary directory, edits files externally from Rust, and
points a managed sandbox at the copy. No scenario writes to the checked-in
fixture or to a user working instance.
