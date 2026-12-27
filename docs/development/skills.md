# Skill compatibility

- **Planning** — Assess every change against the bundled Skills in `skills/`.
  Record affected workflows, files, and acceptance scenarios in the plan.
  If no Skill is affected, give a brief reason.
- **Development** — Recheck that assessment against the actual changes in
  each iteration. Update affected `SKILL.md` files, shared references, and
  examples alongside changes to tools, resources, CLI behavior, permissions,
  defaults, or error handling. Preserve each Skill's scope and safety rules.
  Include new assets in `src/skills/catalog.rs` and installation tests.
- **Verification** — Check affected Skills after isolated CLI installation
  and upgrade. Verify references and examples against the shipped interface.
  For workflow changes, exercise both success and failure with the installed
  Skill. Report evidence and blocked checks in the handoff or PR, or explain
  why the change has no Skill impact.

Use `bash scripts/check-skills-package.sh` for offline packaging checks.
For changes to shared workflows, verify each installed copy under
`references/` against its source in `skills/shared/`.
