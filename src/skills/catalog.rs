/// One file shipped inside a skill directory.
pub struct SkillFile {
    /// Path relative to the skill directory, using `/` separators.
    pub relative_path: &'static str,
    pub contents: &'static str,
}

/// A skill that can be listed, previewed and installed on its own.
pub struct Skill {
    pub name: &'static str,
    pub summary: &'static str,
    pub files: &'static [SkillFile],
}

const CONNECTION_SAFETY: &str = include_str!("../../skills/shared/connection-safety.md");
const CONNECTION_SAFETY_PATH: &str = "references/connection-safety.md";
const UI_AUTOMATION: &str = include_str!("../../skills/shared/ui-automation.md");
const UI_AUTOMATION_PATH: &str = "references/ui-automation.md";
const LIVE_DEBUG: &str = include_str!("../../skills/shared/live-debug.md");
const LIVE_DEBUG_PATH: &str = "references/live-debug.md";
const LUA_RUNTIME_DEBUG: &str = include_str!("../../skills/shared/lua-runtime-debug.md");
const LUA_RUNTIME_DEBUG_PATH: &str = "references/lua-runtime-debug.md";
const INTERACTION_STATE: &str = include_str!("../../skills/shared/interaction-state.md");
const INTERACTION_STATE_PATH: &str = "references/interaction-state.md";
const CONNECTION_OPERATIONS: &str = include_str!("../../skills/shared/connection-operations.md");
const CONNECTION_OPERATIONS_PATH: &str = "references/connection-operations.md";
const AUTHORIZED_REPAIR: &str = include_str!("../../skills/shared/authorized-repair.md");
const AUTHORIZED_REPAIR_PATH: &str = "references/authorized-repair.md";
const ASYNC_EXECUTION: &str = include_str!("../../skills/shared/async-execution.md");
const ASYNC_EXECUTION_PATH: &str = "references/async-execution.md";
const MANAGED_DEVELOPMENT: &str = include_str!("../../skills/shared/managed-development.md");
const MANAGED_DEVELOPMENT_PATH: &str = "references/managed-development.md";

pub const SKILLS: &[Skill] = &[
    Skill {
        name: "nvim-pilot",
        summary: "Connect to verified Neovim instances, choose UI backends, read/subscribe to resources, record offline trace evidence and configure opt-in edit hooks",
        files: &[
            SkillFile {
                relative_path: "SKILL.md",
                contents: include_str!("../../skills/nvim-pilot/SKILL.md"),
            },
            SkillFile {
                relative_path: CONNECTION_SAFETY_PATH,
                contents: CONNECTION_SAFETY,
            },
            SkillFile {
                relative_path: INTERACTION_STATE_PATH,
                contents: INTERACTION_STATE,
            },
            SkillFile {
                relative_path: UI_AUTOMATION_PATH,
                contents: UI_AUTOMATION,
            },
            SkillFile {
                relative_path: CONNECTION_OPERATIONS_PATH,
                contents: CONNECTION_OPERATIONS,
            },
            SkillFile {
                relative_path: AUTHORIZED_REPAIR_PATH,
                contents: AUTHORIZED_REPAIR,
            },
            SkillFile {
                relative_path: ASYNC_EXECUTION_PATH,
                contents: ASYNC_EXECUTION,
            },
            SkillFile {
                relative_path: MANAGED_DEVELOPMENT_PATH,
                contents: MANAGED_DEVELOPMENT,
            },
        ],
    },
    Skill {
        name: "nvim-context",
        summary: "Read live cursor, selection and unsaved context, show locations without stealing focus and manage review marks",
        files: &[
            SkillFile {
                relative_path: "SKILL.md",
                contents: include_str!("../../skills/nvim-context/SKILL.md"),
            },
            SkillFile {
                relative_path: CONNECTION_SAFETY_PATH,
                contents: CONNECTION_SAFETY,
            },
            SkillFile {
                relative_path: CONNECTION_OPERATIONS_PATH,
                contents: CONNECTION_OPERATIONS,
            },
        ],
    },
    Skill {
        name: "nvim-debug",
        summary: "Diagnose editor behavior, Quickfix lists, review findings and review marks",
        files: &[
            SkillFile {
                relative_path: "SKILL.md",
                contents: include_str!("../../skills/nvim-debug/SKILL.md"),
            },
            SkillFile {
                relative_path: "references/symptoms.md",
                contents: include_str!("../../skills/nvim-debug/references/symptoms.md"),
            },
            SkillFile {
                relative_path: "references/treesitter-probes.md",
                contents: include_str!("../../skills/nvim-debug/references/treesitter-probes.md"),
            },
            SkillFile {
                relative_path: "references/plugin-state.md",
                contents: include_str!("../../skills/nvim-debug/references/plugin-state.md"),
            },
            SkillFile {
                relative_path: LIVE_DEBUG_PATH,
                contents: LIVE_DEBUG,
            },
            SkillFile {
                relative_path: LUA_RUNTIME_DEBUG_PATH,
                contents: LUA_RUNTIME_DEBUG,
            },
            SkillFile {
                relative_path: INTERACTION_STATE_PATH,
                contents: INTERACTION_STATE,
            },
            SkillFile {
                relative_path: CONNECTION_SAFETY_PATH,
                contents: CONNECTION_SAFETY,
            },
            SkillFile {
                relative_path: UI_AUTOMATION_PATH,
                contents: UI_AUTOMATION,
            },
            SkillFile {
                relative_path: CONNECTION_OPERATIONS_PATH,
                contents: CONNECTION_OPERATIONS,
            },
            SkillFile {
                relative_path: AUTHORIZED_REPAIR_PATH,
                contents: AUTHORIZED_REPAIR,
            },
            SkillFile {
                relative_path: ASYNC_EXECUTION_PATH,
                contents: ASYNC_EXECUTION,
            },
            SkillFile {
                relative_path: MANAGED_DEVELOPMENT_PATH,
                contents: MANAGED_DEVELOPMENT,
            },
        ],
    },
    Skill {
        name: "nvim-plugin-dev",
        summary: "Reproduce and verify a plugin fix in an isolated instance with native UI checks, optional agent_tty terminal evidence and offline trace export",
        files: &[
            SkillFile {
                relative_path: "SKILL.md",
                contents: include_str!("../../skills/nvim-plugin-dev/SKILL.md"),
            },
            SkillFile {
                relative_path: LIVE_DEBUG_PATH,
                contents: LIVE_DEBUG,
            },
            SkillFile {
                relative_path: LUA_RUNTIME_DEBUG_PATH,
                contents: LUA_RUNTIME_DEBUG,
            },
            SkillFile {
                relative_path: INTERACTION_STATE_PATH,
                contents: INTERACTION_STATE,
            },
            SkillFile {
                relative_path: "references/exploration.md",
                contents: include_str!("../../skills/nvim-plugin-dev/references/exploration.md"),
            },
            SkillFile {
                relative_path: "references/ui-testing.md",
                contents: include_str!("../../skills/nvim-plugin-dev/references/ui-testing.md"),
            },
            SkillFile {
                relative_path: "references/mini-test.md",
                contents: include_str!("../../skills/nvim-plugin-dev/references/mini-test.md"),
            },
            SkillFile {
                relative_path: "references/regression.md",
                contents: include_str!("../../skills/nvim-plugin-dev/references/regression.md"),
            },
            SkillFile {
                relative_path: "templates/minimal_init.lua",
                contents: include_str!("../../skills/nvim-plugin-dev/templates/minimal_init.lua"),
            },
            SkillFile {
                relative_path: "templates/test_plugin.lua",
                contents: include_str!("../../skills/nvim-plugin-dev/templates/test_plugin.lua"),
            },
            SkillFile {
                relative_path: "templates/test_ui.lua",
                contents: include_str!("../../skills/nvim-plugin-dev/templates/test_ui.lua"),
            },
            SkillFile {
                relative_path: "templates/run_regression.lua",
                contents: include_str!("../../skills/nvim-plugin-dev/templates/run_regression.lua"),
            },
            SkillFile {
                relative_path: CONNECTION_SAFETY_PATH,
                contents: CONNECTION_SAFETY,
            },
            SkillFile {
                relative_path: UI_AUTOMATION_PATH,
                contents: UI_AUTOMATION,
            },
            SkillFile {
                relative_path: CONNECTION_OPERATIONS_PATH,
                contents: CONNECTION_OPERATIONS,
            },
            SkillFile {
                relative_path: MANAGED_DEVELOPMENT_PATH,
                contents: MANAGED_DEVELOPMENT,
            },
        ],
    },
    Skill {
        name: "nvim-chaos-test",
        summary: "Explore plugin behavior with bounded chaos variants, prove failures with evidence and convert them into native regressions",
        files: &[
            SkillFile {
                relative_path: "SKILL.md",
                contents: include_str!("../../skills/nvim-chaos-test/SKILL.md"),
            },
            SkillFile {
                relative_path: "references/capabilities.md",
                contents: include_str!("../../skills/nvim-chaos-test/references/capabilities.md"),
            },
            SkillFile {
                relative_path: "references/seven-layers.md",
                contents: include_str!("../../skills/nvim-chaos-test/references/seven-layers.md"),
            },
            SkillFile {
                relative_path: "references/templates.md",
                contents: include_str!("../../skills/nvim-chaos-test/references/templates.md"),
            },
            SkillFile {
                relative_path: "references/evidence.md",
                contents: include_str!("../../skills/nvim-chaos-test/references/evidence.md"),
            },
            SkillFile {
                relative_path: "references/regression.md",
                contents: include_str!("../../skills/nvim-chaos-test/references/regression.md"),
            },
            SkillFile {
                relative_path: CONNECTION_SAFETY_PATH,
                contents: CONNECTION_SAFETY,
            },
            SkillFile {
                relative_path: UI_AUTOMATION_PATH,
                contents: UI_AUTOMATION,
            },
            SkillFile {
                relative_path: CONNECTION_OPERATIONS_PATH,
                contents: CONNECTION_OPERATIONS,
            },
        ],
    },
    Skill {
        name: "nvim-theme-dev",
        summary: "Inspect theme colors and highlights read-only, verify visual changes in a persistent sandbox and check contrast",
        files: &[
            SkillFile {
                relative_path: "SKILL.md",
                contents: include_str!("../../skills/nvim-theme-dev/SKILL.md"),
            },
            SkillFile {
                relative_path: CONNECTION_SAFETY_PATH,
                contents: CONNECTION_SAFETY,
            },
            SkillFile {
                relative_path: CONNECTION_OPERATIONS_PATH,
                contents: CONNECTION_OPERATIONS,
            },
            SkillFile {
                relative_path: UI_AUTOMATION_PATH,
                contents: UI_AUTOMATION,
            },
        ],
    },
    Skill {
        name: "nvim-config-fix",
        summary: "Diagnose a configuration read-only, verify a fix in a sandbox copy and output a diff suggestion",
        files: &[
            SkillFile {
                relative_path: "SKILL.md",
                contents: include_str!("../../skills/nvim-config-fix/SKILL.md"),
            },
            SkillFile {
                relative_path: LUA_RUNTIME_DEBUG_PATH,
                contents: LUA_RUNTIME_DEBUG,
            },
            SkillFile {
                relative_path: CONNECTION_SAFETY_PATH,
                contents: CONNECTION_SAFETY,
            },
            SkillFile {
                relative_path: UI_AUTOMATION_PATH,
                contents: UI_AUTOMATION,
            },
            SkillFile {
                relative_path: CONNECTION_OPERATIONS_PATH,
                contents: CONNECTION_OPERATIONS,
            },
            SkillFile {
                relative_path: AUTHORIZED_REPAIR_PATH,
                contents: AUTHORIZED_REPAIR,
            },
        ],
    },
    Skill {
        name: "nvim-lsp-debug",
        summary: "Explain LSP attachment, jump, diagnostics, formatter state and review publication",
        files: &[
            SkillFile {
                relative_path: "SKILL.md",
                contents: include_str!("../../skills/nvim-lsp-debug/SKILL.md"),
            },
            SkillFile {
                relative_path: LUA_RUNTIME_DEBUG_PATH,
                contents: LUA_RUNTIME_DEBUG,
            },
            SkillFile {
                relative_path: CONNECTION_SAFETY_PATH,
                contents: CONNECTION_SAFETY,
            },
            SkillFile {
                relative_path: CONNECTION_OPERATIONS_PATH,
                contents: CONNECTION_OPERATIONS,
            },
        ],
    },
    Skill {
        name: "nvim-performance",
        summary: "Measure startup, callback and Lua cost and narrow plugin conflicts",
        files: &[
            SkillFile {
                relative_path: "SKILL.md",
                contents: include_str!("../../skills/nvim-performance/SKILL.md"),
            },
            SkillFile {
                relative_path: LUA_RUNTIME_DEBUG_PATH,
                contents: LUA_RUNTIME_DEBUG,
            },
            SkillFile {
                relative_path: INTERACTION_STATE_PATH,
                contents: INTERACTION_STATE,
            },
            SkillFile {
                relative_path: CONNECTION_SAFETY_PATH,
                contents: CONNECTION_SAFETY,
            },
            SkillFile {
                relative_path: CONNECTION_OPERATIONS_PATH,
                contents: CONNECTION_OPERATIONS,
            },
        ],
    },
    Skill {
        name: "nvim-forge",
        summary: "Scaffold, evolve and release Neovim plugin projects with the bundled nvim-forge CLI (global-only)",
        files: &[
            SkillFile {
                relative_path: "SKILL.md",
                contents: include_str!("../../skills/nvim-forge/SKILL.md"),
            },
            SkillFile {
                relative_path: "references/cli.md",
                contents: include_str!("../../skills/nvim-forge/references/cli.md"),
            },
            SkillFile {
                relative_path: "references/composition.md",
                contents: include_str!("../../skills/nvim-forge/references/composition.md"),
            },
            SkillFile {
                relative_path: "references/dependencies.md",
                contents: include_str!("../../skills/nvim-forge/references/dependencies.md"),
            },
            SkillFile {
                relative_path: "references/development.md",
                contents: include_str!("../../skills/nvim-forge/references/development.md"),
            },
            SkillFile {
                relative_path: "references/mcp-integration.md",
                contents: include_str!("../../skills/nvim-forge/references/mcp-integration.md"),
            },
            SkillFile {
                relative_path: "references/project-layout.md",
                contents: include_str!("../../skills/nvim-forge/references/project-layout.md"),
            },
            SkillFile {
                relative_path: "references/release.md",
                contents: include_str!("../../skills/nvim-forge/references/release.md"),
            },
            SkillFile {
                relative_path: "references/templates.md",
                contents: include_str!("../../skills/nvim-forge/references/templates.md"),
            },
            SkillFile {
                relative_path: "references/testing.md",
                contents: include_str!("../../skills/nvim-forge/references/testing.md"),
            },
        ],
    },
    Skill {
        name: "generate-safe-nvim-lua",
        summary: "Generate conservative, template-first Lua for exec_lua",
        files: &[
            SkillFile {
                relative_path: "SKILL.md",
                contents: include_str!("../../skills/generate-safe-nvim-lua/SKILL.md"),
            },
            SkillFile {
                relative_path: "templates.json",
                contents: include_str!("../../skills/generate-safe-nvim-lua/templates.json"),
            },
            SkillFile {
                relative_path: "lint_rules.py",
                contents: include_str!("../../skills/generate-safe-nvim-lua/lint_rules.py"),
            },
            SkillFile {
                relative_path: CONNECTION_SAFETY_PATH,
                contents: CONNECTION_SAFETY,
            },
            SkillFile {
                relative_path: CONNECTION_OPERATIONS_PATH,
                contents: CONNECTION_OPERATIONS,
            },
        ],
    },
    Skill {
        name: "rewrite-unsafe-nvim-lua",
        summary: "Rewrite unsafe or deprecated Neovim Lua into safe templates",
        files: &[
            SkillFile {
                relative_path: "SKILL.md",
                contents: include_str!("../../skills/rewrite-unsafe-nvim-lua/SKILL.md"),
            },
            SkillFile {
                relative_path: "lint_rules.py",
                contents: include_str!("../../skills/rewrite-unsafe-nvim-lua/lint_rules.py"),
            },
            SkillFile {
                relative_path: CONNECTION_SAFETY_PATH,
                contents: CONNECTION_SAFETY,
            },
            SkillFile {
                relative_path: CONNECTION_OPERATIONS_PATH,
                contents: CONNECTION_OPERATIONS,
            },
        ],
    },
];

/// Catalog version tracks the crate release version; exact content identity
/// is carried by `catalog_digest()` and per-skill content digests.
pub fn catalog_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn content_hash(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

pub fn file_hashes_digest(files: &std::collections::BTreeMap<String, String>) -> String {
    let mut hasher = blake3::Hasher::new();
    for (path, hash) in files {
        hasher.update(path.as_bytes());
        hasher.update(&[0]);
        hasher.update(hash.as_bytes());
        hasher.update(b"\n");
    }
    hasher.finalize().to_hex().to_string()
}

pub fn skill_content_digest(skill: &Skill) -> String {
    let mut map = std::collections::BTreeMap::new();
    for file in skill.files {
        map.insert(file.relative_path.to_string(), content_hash(file.contents));
    }
    file_hashes_digest(&map)
}

pub fn catalog_digest() -> String {
    let mut skills: Vec<&Skill> = SKILLS.iter().collect();
    skills.sort_by_key(|skill| skill.name);
    let mut hasher = blake3::Hasher::new();
    for skill in skills {
        hasher.update(skill.name.as_bytes());
        hasher.update(&[0]);
        hasher.update(skill_content_digest(skill).as_bytes());
        hasher.update(b"\n");
    }
    hasher.finalize().to_hex().to_string()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::SKILLS;

    fn frontmatter_name(contents: &str) -> Option<&str> {
        let mut lines = contents.lines();
        if lines.next()? != "---" {
            return None;
        }
        for line in lines {
            if line == "---" {
                break;
            }
            if let Some(name) = line.strip_prefix("name:") {
                return Some(name.trim());
            }
        }
        None
    }

    #[test]
    fn names_are_unique_and_complete() {
        let names: Vec<_> = SKILLS.iter().map(|skill| skill.name).collect();
        let unique: HashSet<_> = names.iter().copied().collect();
        assert_eq!(names.len(), 12);
        assert_eq!(unique.len(), names.len());
        for expected in [
            "nvim-pilot",
            "nvim-context",
            "nvim-debug",
            "nvim-plugin-dev",
            "nvim-theme-dev",
            "nvim-config-fix",
            "nvim-lsp-debug",
            "nvim-performance",
            "generate-safe-nvim-lua",
            "rewrite-unsafe-nvim-lua",
            "nvim-chaos-test",
            "nvim-forge",
        ] {
            assert!(unique.contains(expected), "missing skill {expected}");
        }
        assert!(!unique.contains("shared"), "shared files are not an entry");
    }

    #[test]
    fn frontmatter_matches_directory_name() {
        for skill in SKILLS {
            let skill_md = skill
                .files
                .iter()
                .find(|file| file.relative_path == "SKILL.md")
                .expect("every skill ships SKILL.md");
            assert_eq!(
                frontmatter_name(skill_md.contents),
                Some(skill.name),
                "frontmatter name for {}",
                skill.name
            );
        }
    }

    #[test]
    fn file_paths_are_relative_and_unique() {
        for skill in SKILLS {
            let mut seen = HashSet::new();
            for file in skill.files {
                let path = std::path::Path::new(file.relative_path);
                assert!(
                    path.is_relative(),
                    "{} has absolute path {}",
                    skill.name,
                    file.relative_path
                );
                assert!(
                    !file.relative_path.contains(".."),
                    "{} escapes its directory",
                    skill.name
                );
                assert!(
                    !file.relative_path.contains('\\'),
                    "{} uses a non-portable separator",
                    skill.name
                );
                assert!(
                    seen.insert(file.relative_path),
                    "{} duplicates {}",
                    skill.name,
                    file.relative_path
                );
            }
        }
    }

    #[test]
    fn files_have_content_and_summaries_are_set() {
        for skill in SKILLS {
            assert!(!skill.summary.trim().is_empty(), "{} summary", skill.name);
            for file in skill.files {
                assert!(
                    !file.contents.trim().is_empty(),
                    "{} ships empty {}",
                    skill.name,
                    file.relative_path
                );
            }
        }
    }

    #[test]
    fn shared_safety_file_is_expanded_for_every_skill() {
        for skill in SKILLS {
            if skill.name == "nvim-forge" {
                // nvim-forge is a global-only scaffolding workflow skill and
                // keeps its own references instead of connection safety rules.
                assert!(
                    skill
                        .files
                        .iter()
                        .any(|file| file.relative_path == "references/cli.md"),
                    "nvim-forge lacks its CLI reference"
                );
                assert!(
                    skill
                        .files
                        .iter()
                        .any(|file| file.relative_path == "references/mcp-integration.md"),
                    "nvim-forge lacks its MCP integration reference"
                );
                assert!(
                    !skill
                        .files
                        .iter()
                        .any(|file| file.relative_path == "references/connection-safety.md"),
                    "nvim-forge must stay a global-only workflow skill"
                );
                continue;
            }
            assert!(
                skill
                    .files
                    .iter()
                    .any(|file| file.relative_path == "references/connection-safety.md"),
                "{} lacks the shared safety reference",
                skill.name
            );
        }
    }

    #[test]
    fn interaction_state_reference_is_expanded_for_role_skills() {
        let role_skills = [
            "nvim-pilot",
            "nvim-debug",
            "nvim-plugin-dev",
            "nvim-performance",
        ];
        let mut reference: Option<&str> = None;
        for name in role_skills {
            let skill = SKILLS.iter().find(|skill| skill.name == name).unwrap();
            let shared = skill
                .files
                .iter()
                .find(|file| file.relative_path == "references/interaction-state.md")
                .unwrap_or_else(|| panic!("{name} lacks interaction-state reference"));
            if let Some(first) = reference {
                assert_eq!(first, shared.contents, "{name} reference drifted");
            } else {
                reference = Some(shared.contents);
            }
            let skill_md = skill
                .files
                .iter()
                .find(|file| file.relative_path == "SKILL.md")
                .unwrap()
                .contents;
            assert!(
                skill_md.contains("references/interaction-state.md"),
                "{name} SKILL.md must point to the shared reference"
            );
            assert!(shared.contents.contains("execution_status"));
            assert!(shared.contents.contains("get_editor_state"));
            assert!(shared.contents.contains("auto_dismiss"));
        }
        assert!(reference.expect("reference present").contains("draft"));
    }

    #[test]
    fn connection_operations_is_distributed_to_every_skill() {
        for skill in SKILLS {
            if skill.name == "nvim-forge" {
                continue;
            }
            let operations = skill
                .files
                .iter()
                .find(|file| file.relative_path == "references/connection-operations.md")
                .unwrap_or_else(|| panic!("{} lacks connection-operations", skill.name));
            assert!(operations.contents.contains("Remote hosts over SSH"));
            assert!(operations.contents.contains("Quickfix and review lists"));
            assert!(operations.contents.contains("Review marks"));
            let skill_md = skill
                .files
                .iter()
                .find(|file| file.relative_path == "SKILL.md")
                .unwrap()
                .contents;
            assert!(
                skill_md.contains("references/connection-operations.md"),
                "{} SKILL.md must point to connection operations",
                skill.name
            );
        }
    }

    #[test]
    fn repair_async_and_plugin_state_references_follow_role_matrix() {
        for name in ["nvim-pilot", "nvim-debug", "nvim-config-fix"] {
            let skill = SKILLS.iter().find(|skill| skill.name == name).unwrap();
            let repair = skill
                .files
                .iter()
                .find(|file| file.relative_path == "references/authorized-repair.md")
                .unwrap_or_else(|| panic!("{name} lacks authorized-repair"));
            assert!(repair.contents.contains("nvim-config-fix"));
            let skill_md = skill
                .files
                .iter()
                .find(|file| file.relative_path == "SKILL.md")
                .unwrap()
                .contents;
            assert!(
                skill_md.contains("references/authorized-repair.md"),
                "{name} SKILL.md must point to authorized-repair"
            );
        }
        for name in ["nvim-pilot", "nvim-debug"] {
            let skill = SKILLS.iter().find(|skill| skill.name == name).unwrap();
            let async_guide = skill
                .files
                .iter()
                .find(|file| file.relative_path == "references/async-execution.md")
                .unwrap_or_else(|| panic!("{name} lacks async-execution"));
            assert!(async_guide.contents.contains("interaction-state.md"));
            let skill_md = skill
                .files
                .iter()
                .find(|file| file.relative_path == "SKILL.md")
                .unwrap()
                .contents;
            assert!(
                skill_md.contains("references/async-execution.md"),
                "{name} SKILL.md must point to async-execution"
            );
        }
        for skill in SKILLS {
            let has_async = skill
                .files
                .iter()
                .any(|file| file.relative_path == "references/async-execution.md");
            assert_eq!(
                has_async,
                matches!(skill.name, "nvim-pilot" | "nvim-debug"),
                "{} async-execution distribution",
                skill.name
            );
            let has_repair = skill
                .files
                .iter()
                .any(|file| file.relative_path == "references/authorized-repair.md");
            assert_eq!(
                has_repair,
                matches!(skill.name, "nvim-pilot" | "nvim-debug" | "nvim-config-fix"),
                "{} authorized-repair distribution",
                skill.name
            );
            let skill_md = skill
                .files
                .iter()
                .find(|file| file.relative_path == "SKILL.md")
                .unwrap()
                .contents;
            if skill.name == "nvim-config-fix" {
                assert!(!skill_md.contains("references/async-execution.md"));
                assert!(!skill_md.contains("references/interaction-state.md"));
            }
        }
        let debug = SKILLS
            .iter()
            .find(|skill| skill.name == "nvim-debug")
            .unwrap();
        let plugin_state = debug
            .files
            .iter()
            .find(|file| file.relative_path == "references/plugin-state.md")
            .expect("nvim-debug ships plugin-state");
        for needle in ["observed", "inferred", "unknown", "format", "timeout_ms"] {
            assert!(plugin_state.contents.contains(needle), "{needle}");
        }
    }

    #[test]
    fn static_diagnostic_loading_stays_below_baseline() {
        let debug = SKILLS
            .iter()
            .find(|skill| skill.name == "nvim-debug")
            .unwrap();
        let skill_md = debug
            .files
            .iter()
            .find(|file| file.relative_path == "SKILL.md")
            .unwrap();
        let lines = skill_md.contents.lines().count();
        assert!(
            (80..=120).contains(&lines),
            "nvim-debug SKILL.md has {lines} lines; expected 80-120"
        );
        let required = [
            "SKILL.md",
            "references/connection-safety.md",
            "references/symptoms.md",
            "references/plugin-state.md",
            "references/connection-operations.md",
        ];
        let total: usize = required
            .iter()
            .map(|path| {
                debug
                    .files
                    .iter()
                    .find(|file| file.relative_path == *path)
                    .unwrap_or_else(|| panic!("missing {path}"))
                    .contents
                    .len()
            })
            .sum();
        let baseline = 42_000;
        assert!(
            total < baseline,
            "static diagnostic loading is {total} bytes; baseline is {baseline}"
        );
    }

    #[test]
    fn instance_handoff_rules_ship_with_every_skill() {
        for needle in [
            "Select from a pasted `@nvim-pilot` identifier",
            "@nvim-pilot {\"pid\":",
            "`expected`",
            "identity.servername",
            "`list_instances`",
            "`connection_id`",
            "servername` from `target`",
        ] {
            assert!(
                super::CONNECTION_SAFETY.contains(needle),
                "connection-safety lacks {needle}"
            );
        }
        for skill in SKILLS {
            if skill.name == "nvim-forge" {
                continue;
            }
            let safety = skill
                .files
                .iter()
                .find(|file| file.relative_path == super::CONNECTION_SAFETY_PATH)
                .unwrap_or_else(|| panic!("{} lacks shared safety", skill.name));
            assert_eq!(safety.contents, super::CONNECTION_SAFETY);
            assert!(safety.contents.contains("@nvim-pilot"));
        }
        for name in ["nvim-pilot", "nvim-context", "nvim-debug", "nvim-lsp-debug"] {
            let skill = SKILLS.iter().find(|skill| skill.name == name).unwrap();
            let md = skill
                .files
                .iter()
                .find(|file| file.relative_path == "SKILL.md")
                .unwrap();
            assert!(
                md.contents.contains("@nvim-pilot")
                    && md.contents.contains("references/connection-safety.md"),
                "{name} SKILL.md lacks handoff routing"
            );
        }
    }

    #[test]
    fn ui_automation_guidance_covers_optional_backend_and_trace() {
        let skill = SKILLS
            .iter()
            .find(|skill| skill.name == "nvim-plugin-dev")
            .expect("nvim-plugin-dev");
        let guide = skill
            .files
            .iter()
            .find(|file| file.relative_path == "references/ui-automation.md")
            .expect("ui-automation reference");
        for needle in [
            "agent_tty",
            "capabilities.availability",
            "failure_context",
            "debug_trace_record",
            "trace export",
            "evidence_gap",
            "never silently falls back",
        ] {
            assert!(
                guide.contents.contains(needle),
                "ui-automation lacks {needle}"
            );
        }
        for name in [
            "nvim-pilot",
            "nvim-debug",
            "nvim-plugin-dev",
            "nvim-theme-dev",
            "nvim-config-fix",
        ] {
            let role = SKILLS.iter().find(|skill| skill.name == name).unwrap();
            assert!(
                role.files
                    .iter()
                    .any(|file| file.relative_path == "references/ui-automation.md"),
                "{name} lacks shared ui-automation reference"
            );
        }
        let theme = SKILLS
            .iter()
            .find(|skill| skill.name == "nvim-theme-dev")
            .unwrap();
        let theme_md = theme
            .files
            .iter()
            .find(|file| file.relative_path == "SKILL.md")
            .unwrap();
        assert!(theme_md.contents.contains("persistent"));
        assert!(theme_md.contents.contains("agent_tty"));
    }

    #[test]
    fn required_skill_sections_are_present() {
        let config_fix = SKILLS
            .iter()
            .find(|skill| skill.name == "nvim-config-fix")
            .expect("nvim-config-fix");
        let text = config_fix
            .files
            .iter()
            .find(|file| file.relative_path == "SKILL.md")
            .unwrap()
            .contents;
        assert!(text.contains("不写入用户真实配置"));
        assert!(text.contains("输出 diff 建议"));
        for name in ["generate-safe-nvim-lua", "rewrite-unsafe-nvim-lua"] {
            let skill = SKILLS.iter().find(|skill| skill.name == name).unwrap();
            let text = skill
                .files
                .iter()
                .find(|file| file.relative_path == "SKILL.md")
                .unwrap()
                .contents;
            assert!(text.contains("# Scope"), "{name} lacks scope section");
            assert!(
                text.contains("confirm_trusted") && text.contains("trust_digest"),
                "{name} must require confirm_trusted and the matching trust_digest"
            );
            assert!(
                !text.contains("- `require(...)` for unknown modules\n"),
                "{name} still bans require unconditionally"
            );
        }
    }
}
