mod common;

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

const BIN: &str = env!("CARGO_BIN_EXE_nvim-pilot");

const NEW_SKILLS: [&str; 11] = [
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
];

fn source_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("skills")
}

fn skill_names() -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(source_root())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name != "shared")
        .collect();
    names.sort();
    names
}

fn run(args: &[&str], cwd: &Path) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(cwd)
        .env("HOME", cwd)
        .output()
        .expect("run nvim-pilot")
}

fn install(dir: &Path, extra: &[&str]) -> Output {
    let mut args = vec!["skills", "install", "--dir", dir.to_str().unwrap()];
    args.extend_from_slice(extra);
    run(&args, dir.parent().unwrap_or(Path::new(".")))
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

fn assert_ok(output: &Output) {
    assert!(
        output.status.success(),
        "status: {:?}\nstdout: {}\nstderr: {}",
        output.status,
        stdout(output),
        stderr(output)
    );
}

fn relative_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap().filter_map(Result::ok) {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                files.push(path.strip_prefix(root).unwrap().to_path_buf());
            }
        }
    }
    files.sort();
    files
}

// Project-level skills receive the shared references; the global-only
// nvim-forge skill keeps its own reference tree.
const GLOBAL_ONLY_SKILLS: [&str; 1] = ["nvim-forge"];

fn expected_installed(skill: &str) -> Vec<(PathBuf, PathBuf)> {
    let source = source_root().join(skill);
    let mut files: Vec<(PathBuf, PathBuf)> = relative_files(&source)
        .into_iter()
        .map(|relative| (relative.clone(), source.join(relative)))
        .collect();
    if NEW_SKILLS.contains(&skill) {
        files.push((
            PathBuf::from("references/connection-safety.md"),
            source_root().join("shared").join("connection-safety.md"),
        ));
        files.push((
            PathBuf::from("references/connection-operations.md"),
            source_root()
                .join("shared")
                .join("connection-operations.md"),
        ));
    }
    if [
        "nvim-pilot",
        "nvim-debug",
        "nvim-plugin-dev",
        "nvim-performance",
    ]
    .contains(&skill)
    {
        files.push((
            PathBuf::from("references/interaction-state.md"),
            source_root().join("shared").join("interaction-state.md"),
        ));
    }
    if ["nvim-pilot", "nvim-debug", "nvim-plugin-dev"].contains(&skill) {
        files.push((
            PathBuf::from("references/managed-development.md"),
            source_root().join("shared").join("managed-development.md"),
        ));
    }
    if ["nvim-pilot", "nvim-debug", "nvim-config-fix"].contains(&skill) {
        files.push((
            PathBuf::from("references/authorized-repair.md"),
            source_root().join("shared").join("authorized-repair.md"),
        ));
    }
    if ["nvim-pilot", "nvim-debug"].contains(&skill) {
        files.push((
            PathBuf::from("references/async-execution.md"),
            source_root().join("shared").join("async-execution.md"),
        ));
    }
    if ["nvim-debug", "nvim-plugin-dev"].contains(&skill) {
        files.push((
            PathBuf::from("references/live-debug.md"),
            source_root().join("shared").join("live-debug.md"),
        ));
    }
    if [
        "nvim-debug",
        "nvim-plugin-dev",
        "nvim-config-fix",
        "nvim-performance",
        "nvim-lsp-debug",
    ]
    .contains(&skill)
    {
        files.push((
            PathBuf::from("references/lua-runtime-debug.md"),
            source_root().join("shared").join("lua-runtime-debug.md"),
        ));
    }
    if [
        "nvim-pilot",
        "nvim-debug",
        "nvim-plugin-dev",
        "nvim-theme-dev",
        "nvim-config-fix",
    ]
    .contains(&skill)
    {
        files.push((
            PathBuf::from("references/ui-automation.md"),
            source_root().join("shared").join("ui-automation.md"),
        ));
    }
    files
}

#[test]
fn nvim_forge_global_skill_keeps_its_own_reference_tree() {
    assert_eq!(GLOBAL_ONLY_SKILLS, ["nvim-forge"]);
    assert!(!NEW_SKILLS.contains(&"nvim-forge"));
    let temp = tempfile::TempDir::new().unwrap();
    let target = temp.path().join("global skills");
    assert_ok(&install(&target, &["nvim-forge"]));
    let skill_dir = target.join("nvim-forge");
    assert!(skill_dir.join("SKILL.md").is_file());
    for reference in [
        "references/cli.md",
        "references/composition.md",
        "references/dependencies.md",
        "references/development.md",
        "references/mcp-integration.md",
        "references/project-layout.md",
        "references/release.md",
        "references/templates.md",
        "references/testing.md",
    ] {
        assert!(skill_dir.join(reference).is_file(), "missing {reference}");
    }
    assert!(!skill_dir.join("references/connection-safety.md").exists());
    assert!(
        !skill_dir
            .join("references/connection-operations.md")
            .exists()
    );
    for (relative, source) in expected_installed("nvim-forge") {
        assert_eq!(
            fs::read(skill_dir.join(&relative)).unwrap(),
            fs::read(&source).unwrap(),
            "{} differs",
            relative.display()
        );
    }
    // This global-only skill describes generated-project files (AGENTS.md etc.)
    // rather than installing shared connection references.
    let links = fs::read_to_string(skill_dir.join("SKILL.md")).unwrap();
    for reference in [
        "references/cli.md",
        "references/composition.md",
        "references/dependencies.md",
        "references/development.md",
        "references/mcp-integration.md",
        "references/project-layout.md",
        "references/release.md",
        "references/templates.md",
        "references/testing.md",
    ] {
        assert!(
            links.contains(reference),
            "SKILL.md does not link {reference}"
        );
    }
}

#[test]
fn full_install_is_byte_identical_in_a_directory_with_spaces_and_chinese() {
    let temp = tempfile::TempDir::new().unwrap();
    let target = temp.path().join("my skills 中文");
    assert_ok(&install(&target, &[]));

    let mut installed: Vec<_> = fs::read_dir(&target)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    installed.sort();
    assert_eq!(installed, skill_names());

    for skill in skill_names() {
        for (relative, source) in expected_installed(&skill) {
            let installed = target.join(&skill).join(&relative);
            assert!(installed.is_file(), "missing {}", installed.display());
            assert_eq!(
                fs::read(&installed).unwrap(),
                fs::read(&source).unwrap(),
                "{} differs from {}",
                installed.display(),
                source.display()
            );
        }
    }

    let nvim_context = fs::read_to_string(target.join("nvim-context").join("SKILL.md")).unwrap();
    assert!(nvim_context.contains("references/connection-safety.md"));
    assert!(target.join("nvim-pilot").join("references").is_dir());
    assert!(
        target
            .join("nvim-debug")
            .join("references")
            .join("symptoms.md")
            .is_file()
    );
    assert!(
        target
            .join("nvim-debug")
            .join("references")
            .join("live-debug.md")
            .is_file()
    );
    assert!(
        target
            .join("nvim-debug")
            .join("references")
            .join("lua-runtime-debug.md")
            .is_file()
    );
    for relative in [
        "references/connection-safety.md",
        "references/exploration.md",
        "references/ui-testing.md",
        "references/mini-test.md",
        "references/regression.md",
        "references/live-debug.md",
        "references/lua-runtime-debug.md",
        "templates/minimal_init.lua",
        "templates/test_plugin.lua",
        "templates/test_ui.lua",
    ] {
        assert!(
            target.join("nvim-plugin-dev").join(relative).is_file(),
            "missing nvim-plugin-dev/{relative}"
        );
    }
}

#[test]
fn single_and_multiple_installs_keep_other_skills_absent() {
    let temp = tempfile::TempDir::new().unwrap();
    let only = temp.path().join("only");
    let output = run(
        &[
            "skills",
            "install",
            "nvim-context",
            "nvim-context",
            "--dir",
            only.to_str().unwrap(),
        ],
        temp.path(),
    );
    assert_ok(&output);
    assert!(only.join("nvim-context").join("SKILL.md").is_file());
    assert!(!only.join("nvim-pilot").exists());

    let partial = temp.path().join("partial");
    let output = run(
        &[
            "skills",
            "install",
            "nvim-pilot",
            "generate-safe-nvim-lua",
            "--dir",
            partial.to_str().unwrap(),
        ],
        temp.path(),
    );
    assert_ok(&output);
    assert!(
        partial
            .join("nvim-pilot")
            .join("references")
            .join("connection-safety.md")
            .is_file()
    );
    assert!(
        partial
            .join("generate-safe-nvim-lua")
            .join("lint_rules.py")
            .is_file()
    );
    assert!(!partial.join("nvim-debug").exists());
}

#[test]
fn conflict_blocks_every_write_and_force_preserves_user_files() {
    let temp = tempfile::TempDir::new().unwrap();
    let target = temp.path().join("skills");
    assert_ok(&install(&target, &[]));

    let modified = target.join("generate-safe-nvim-lua").join("lint_rules.py");
    fs::write(&modified, "user edit\n").unwrap();
    let extra = target.join("nvim-pilot").join("notes.md");
    fs::write(&extra, "keep me\n").unwrap();
    let deleted = target.join("nvim-context").join("SKILL.md");
    fs::remove_file(&deleted).unwrap();
    let sentinel = temp.path().join("sentinel");
    fs::write(&sentinel, "outside\n").unwrap();

    let blocked = install(&target, &[]);
    assert!(!blocked.status.success());
    let text = stdout(&blocked);
    assert!(text.contains("conflict"), "{text}");
    assert!(text.contains("1 conflict"), "{text}");
    assert_eq!(fs::read_to_string(&modified).unwrap(), "user edit\n");
    assert!(!deleted.exists(), "blocked batch wrote a missing file");
    assert_eq!(fs::read_to_string(&extra).unwrap(), "keep me\n");
    assert_eq!(fs::read_to_string(&sentinel).unwrap(), "outside\n");
    assert!(!has_temporary_files(&target));

    let forced = install(&target, &["--force"]);
    assert_ok(&forced);
    assert!(stdout(&forced).contains("replaced"));
    assert_eq!(
        fs::read_to_string(&modified).unwrap(),
        fs::read_to_string(
            source_root()
                .join("generate-safe-nvim-lua")
                .join("lint_rules.py")
        )
        .unwrap()
    );
    assert!(deleted.is_file());
    assert_eq!(fs::read_to_string(&extra).unwrap(), "keep me\n");
    assert!(!has_temporary_files(&target));
}

#[test]
fn reinstall_skips_identical_files_without_touching_them() {
    let temp = tempfile::TempDir::new().unwrap();
    let target = temp.path().join("skills");
    assert_ok(&install(&target, &[]));
    let watched = target.join("nvim-debug").join("SKILL.md");
    let before = fs::metadata(&watched).unwrap().modified().unwrap();

    let again = install(&target, &[]);
    assert_ok(&again);
    let text = stdout(&again);
    assert!(text.contains("skipped"), "{text}");
    assert!(text.contains("0 create"), "{text}");
    assert!(text.contains("0 replace"), "{text}");
    let after = fs::metadata(&watched).unwrap().modified().unwrap();
    assert_eq!(before, after, "reinstall rewrote {}", watched.display());
}

#[test]
fn force_preview_lists_replacements_without_writing() {
    let temp = tempfile::TempDir::new().unwrap();
    let target = temp.path().join("skills");
    assert_ok(&install(&target, &[]));
    let modified = target.join("nvim-pilot").join("SKILL.md");
    fs::write(&modified, "changed\n").unwrap();
    let before = fs::metadata(&modified).unwrap().modified().unwrap();

    let preview = install(&target, &["--force", "--dry-run"]);
    assert_ok(&preview);
    let text = stdout(&preview);
    assert!(text.contains("replace"), "{text}");
    assert!(text.contains("dry run: no files written"), "{text}");
    assert_eq!(fs::read_to_string(&modified).unwrap(), "changed\n");
    assert_eq!(fs::metadata(&modified).unwrap().modified().unwrap(), before);
}

#[test]
fn directory_that_is_a_file_fails_without_touching_it() {
    let temp = tempfile::TempDir::new().unwrap();
    let target = temp.path().join("occupied");
    fs::write(&target, "not a directory\n").unwrap();
    let output = install(&target, &[]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("is not a directory"),
        "{}",
        stderr(&output)
    );
    assert_eq!(fs::read_to_string(&target).unwrap(), "not a directory\n");
}

#[test]
fn empty_and_path_like_names_fail() {
    let temp = tempfile::TempDir::new().unwrap();
    let target = temp.path().join("skills");
    for name in ["../escape", "nested/name", ".", ".."] {
        let output = run(
            &["skills", "install", name, "--dir", target.to_str().unwrap()],
            temp.path(),
        );
        assert!(!output.status.success(), "accepted {name}");
        assert!(!target.exists(), "wrote for {name}");
    }
}

#[cfg(unix)]
#[test]
fn symlinked_template_directory_is_rejected() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::TempDir::new().unwrap();
    let outside = temp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    let target = temp.path().join("skills");
    let skill = target.join("nvim-plugin-dev");
    fs::create_dir_all(&skill).unwrap();
    symlink(&outside, skill.join("templates")).unwrap();

    let output = run(
        &[
            "skills",
            "install",
            "nvim-plugin-dev",
            "--dir",
            target.to_str().unwrap(),
        ],
        temp.path(),
    );
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("symbolic link"),
        "{}",
        stderr(&output)
    );
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
fn occupied_reference_directory_blocks_install_without_partial_writes() {
    let temp = tempfile::TempDir::new().unwrap();
    let target = temp.path().join("skills");
    let skill = target.join("nvim-plugin-dev");
    fs::create_dir_all(&skill).unwrap();
    let occupied = skill.join("references");
    fs::write(&occupied, "occupied\n").unwrap();

    let output = install(&target, &["nvim-plugin-dev"]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("not a directory"),
        "{}",
        stderr(&output)
    );
    assert!(
        !skill.join("SKILL.md").exists(),
        "partial install wrote files"
    );
    assert_eq!(fs::read_to_string(&occupied).unwrap(), "occupied\n");
}

#[test]
fn installed_plugin_dev_references_resolve_without_the_source_tree() {
    let temp = tempfile::TempDir::new().unwrap();
    let target = temp.path().join("installed skills");
    assert_ok(&install(&target, &["nvim-plugin-dev"]));
    let skill_dir = target.join("nvim-plugin-dev");
    let text = fs::read_to_string(skill_dir.join("SKILL.md")).unwrap();
    let mut rest = text.as_str();
    let mut checked = 0usize;
    while let Some(start) = rest.find("references/") {
        let after = &rest[start..];
        let end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '`' | ')' | ',' | ';'))
            .unwrap_or(after.len());
        let relative = after[..end].trim_end_matches(['.', ':', '`']);
        if relative.ends_with(".md") {
            assert!(
                skill_dir.join(relative).is_file(),
                "installed skill lacks {relative}"
            );
            checked += 1;
        }
        rest = &after[end.max(1)..];
    }
    assert!(checked >= 3, "SKILL.md did not reference installed files");
}

#[test]
fn installed_templates_can_be_instantiated_without_rewriting_the_original() {
    let temp = tempfile::TempDir::new().unwrap();
    let target = temp.path().join("skills");
    assert_ok(&install(&target, &["nvim-plugin-dev"]));
    let installed_templates = target.join("nvim-plugin-dev").join("templates");
    let original_before = fs::read(installed_templates.join("test_plugin.lua")).unwrap();
    let project = temp.path().join("new project");
    fs::create_dir_all(project.join("tests")).unwrap();
    fs::copy(
        installed_templates.join("minimal_init.lua"),
        project.join("tests/minimal_init.lua"),
    )
    .unwrap();
    let template = fs::read_to_string(installed_templates.join("test_plugin.lua")).unwrap();
    let instantiated = template
        .replace(
            "  -- @PROJECT_TEST_BODY@\n  error('replace @PROJECT_TEST_BODY@ before running this template')",
            "  MiniTest.expect.equality(1, 1)",
        );
    assert!(!instantiated.contains("@PROJECT_TEST_BODY@"));
    fs::write(project.join("tests/test_regression.lua"), instantiated).unwrap();
    assert_eq!(
        fs::read(installed_templates.join("test_plugin.lua")).unwrap(),
        original_before,
        "instantiating a template rewrote the installed skill"
    );
}

#[cfg(unix)]
#[test]
fn symlinked_subpath_is_rejected() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::TempDir::new().unwrap();
    let outside = temp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    let target = temp.path().join("skills");
    let skill = target.join("nvim-debug");
    fs::create_dir_all(&skill).unwrap();
    symlink(&outside, skill.join("references")).unwrap();

    let output = run(
        &[
            "skills",
            "install",
            "nvim-debug",
            "--dir",
            target.to_str().unwrap(),
        ],
        temp.path(),
    );
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("symbolic link"),
        "{}",
        stderr(&output)
    );
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

fn has_temporary_files(root: &Path) -> bool {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap().filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.path().is_dir() {
                stack.push(entry.path());
            } else if name.contains(".nvim-pilot-tmp") {
                return true;
            }
        }
    }
    false
}

#[test]
fn installed_lua_skills_run_their_preflight_standalone() {
    for skill in ["generate-safe-nvim-lua", "rewrite-unsafe-nvim-lua"] {
        let temp = tempfile::TempDir::new().unwrap();
        let target = temp.path().join("skills");
        let installed = run(
            &[
                "skills",
                "install",
                skill,
                "--dir",
                target.to_str().unwrap(),
            ],
            temp.path(),
        );
        assert_ok(&installed);
        let skill_dir = target.join(skill);
        assert!(skill_dir.join("SKILL.md").is_file());
        let script = skill_dir.join("lint_rules.py");
        assert!(
            script.is_file(),
            "missing installed script {}",
            script.display()
        );
        // Only the selected skill is installed; the script must not import
        // anything from another skill or from the source tree.
        let others: Vec<_> = fs::read_dir(&target)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name != skill)
            .collect();
        assert!(others.is_empty(), "installed extra entries: {others:?}");

        let run_script = |input: &str| -> Output {
            let mut child = Command::new("python3")
                .arg(&script)
                .current_dir(temp.path())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("start python3");
            child
                .stdin
                .as_mut()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
            child.wait_with_output().unwrap()
        };

        let safe = run_script("return vim.api.nvim_buf_get_name(0)");
        assert!(
            safe.status.success(),
            "{skill}: {}",
            String::from_utf8_lossy(&safe.stdout)
        );
        let payload: serde_json::Value =
            serde_json::from_slice(&safe.stdout).expect("safe JSON output");
        assert_eq!(payload["ok"], true, "{skill}: {payload}");

        let blocked = run_script("vim . cmd \"edit other-file.txt\"");
        assert!(!blocked.status.success(), "{skill} accepted a blocked call");
        let payload: serde_json::Value =
            serde_json::from_slice(&blocked.stdout).expect("blocked JSON output");
        assert_eq!(payload["ok"], false, "{skill}: {payload}");
        assert!(
            payload["blocked_patterns"]
                .as_array()
                .is_some_and(|items| !items.is_empty()),
            "{skill}: {payload}"
        );
    }
}

#[test]
fn each_single_skill_install_is_self_contained_outside_the_source_tree() {
    for skill in NEW_SKILLS {
        let temp = tempfile::TempDir::new().unwrap();
        let target = temp.path().join("isolated skills");
        let output = run(
            &[
                "skills",
                "install",
                skill,
                "--dir",
                target.to_str().unwrap(),
            ],
            temp.path(),
        );
        assert_ok(&output);
        let skill_dir = target.join(skill);
        let skill_md = fs::read_to_string(skill_dir.join("SKILL.md")).unwrap();
        assert!(
            skill_md.contains("references/connection-safety.md"),
            "{skill}"
        );
        assert!(
            skill_dir
                .join("references")
                .join("connection-safety.md")
                .is_file(),
            "{skill} lacks standalone safety reference"
        );
        if skill == "nvim-debug" {
            assert!(skill_dir.join("references").join("symptoms.md").is_file());
            assert!(
                skill_dir
                    .join("references")
                    .join("plugin-state.md")
                    .is_file(),
                "nvim-debug lacks plugin-state reference"
            );
            assert!(
                skill_dir
                    .join("references")
                    .join("authorized-repair.md")
                    .is_file(),
                "nvim-debug lacks authorized-repair reference"
            );
            assert!(
                skill_dir
                    .join("references")
                    .join("async-execution.md")
                    .is_file(),
                "nvim-debug lacks async-execution reference"
            );
        }
        assert!(
            skill_dir
                .join("references")
                .join("connection-operations.md")
                .is_file(),
            "{skill} lacks connection-operations reference"
        );
        if [
            "nvim-pilot",
            "nvim-debug",
            "nvim-plugin-dev",
            "nvim-performance",
        ]
        .contains(&skill)
        {
            assert!(
                skill_dir
                    .join("references")
                    .join("interaction-state.md")
                    .is_file(),
                "{skill} lacks interaction-state reference"
            );
        } else {
            assert!(
                !skill_dir
                    .join("references")
                    .join("interaction-state.md")
                    .exists(),
                "{skill} should not install interaction-state"
            );
        }
        if ["nvim-pilot", "nvim-debug", "nvim-config-fix"].contains(&skill) {
            assert!(
                skill_dir
                    .join("references")
                    .join("authorized-repair.md")
                    .is_file(),
                "{skill} lacks authorized-repair reference"
            );
        } else {
            assert!(
                !skill_dir
                    .join("references")
                    .join("authorized-repair.md")
                    .exists(),
                "{skill} should not install authorized-repair"
            );
        }
        let has_async = ["nvim-pilot", "nvim-debug"].contains(&skill);
        assert_eq!(
            skill_dir
                .join("references")
                .join("async-execution.md")
                .is_file(),
            has_async,
            "{skill} async-execution installation"
        );
        assert_eq!(
            skill_md.contains("references/async-execution.md"),
            has_async,
            "{skill} async-execution reference"
        );
        if skill == "nvim-config-fix" {
            assert!(!skill_md.contains("references/interaction-state.md"));
            assert!(!skill_md.contains("references/async-execution.md"));
        }
        let has_live_debug = ["nvim-debug", "nvim-plugin-dev"].contains(&skill);
        assert_eq!(
            skill_dir.join("references").join("live-debug.md").is_file(),
            has_live_debug,
            "{skill} live-debug installation"
        );
        assert_eq!(
            skill_md.contains("references/live-debug.md"),
            has_live_debug,
            "{skill} live-debug reference"
        );
        let has_lua_runtime = [
            "nvim-debug",
            "nvim-plugin-dev",
            "nvim-config-fix",
            "nvim-performance",
            "nvim-lsp-debug",
        ]
        .contains(&skill);
        assert_eq!(
            skill_dir
                .join("references")
                .join("lua-runtime-debug.md")
                .is_file(),
            has_lua_runtime,
            "{skill} lua-runtime-debug installation"
        );
        assert_eq!(
            skill_md.contains("references/lua-runtime-debug.md"),
            has_lua_runtime,
            "{skill} lua-runtime-debug reference"
        );
        let ui_automation = skill_dir.join("references").join("ui-automation.md");
        if [
            "nvim-pilot",
            "nvim-debug",
            "nvim-plugin-dev",
            "nvim-theme-dev",
            "nvim-config-fix",
            "nvim-chaos-test",
        ]
        .contains(&skill)
        {
            assert!(
                ui_automation.is_file(),
                "{skill} lacks standalone ui-automation reference"
            );
            assert!(
                skill_md.contains("references/ui-automation.md"),
                "{skill} does not reference ui-automation"
            );
        } else {
            assert!(
                !ui_automation.exists(),
                "{skill} should not install ui-automation"
            );
        }
        let entries: Vec<_> = fs::read_dir(&target)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec![skill.to_string()]);
    }
}

#[test]
fn legacy_nvim_mcp_install_reports_conflicts_and_is_not_auto_removed() {
    let temp = tempfile::TempDir::new().unwrap();
    let target = temp.path().join("legacy-skills");
    let old_main = target.join("nvim-mcp");
    fs::create_dir_all(&old_main).unwrap();
    fs::write(old_main.join("SKILL.md"), "old main skill\n").unwrap();

    // The nine unchanged functional skill names already exist with old content.
    let unchanged = [
        "nvim-context",
        "nvim-debug",
        "nvim-plugin-dev",
        "nvim-theme-dev",
        "nvim-config-fix",
        "nvim-lsp-debug",
        "nvim-performance",
        "generate-safe-nvim-lua",
        "rewrite-unsafe-nvim-lua",
    ];
    for skill in unchanged {
        let dir = target.join(skill);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("SKILL.md"), format!("old {skill} skill\n")).unwrap();
    }
    let custom = target.join("nvim-debug").join("user-note.md");
    fs::write(&custom, "personal note\n").unwrap();
    let backup = temp.path().join("backup-user-note.md");
    fs::copy(&custom, &backup).unwrap();

    // Without --force the whole batch is blocked and nothing is modified.
    let blocked = install(&target, &[]);
    assert!(!blocked.status.success(), "legacy conflicts must block");
    let output = stdout(&blocked);
    assert!(output.contains("conflict"), "{output}");
    assert!(output.contains("9 conflict"), "{output}");
    for skill in unchanged {
        assert_eq!(
            fs::read_to_string(target.join(skill).join("SKILL.md")).unwrap(),
            format!("old {skill} skill\n")
        );
    }
    assert_eq!(
        fs::read_to_string(old_main.join("SKILL.md")).unwrap(),
        "old main skill\n"
    );
    assert!(!target.join("nvim-pilot").exists());

    // After backing up user files, --force replaces the nine same-named skills,
    // creates the new main skill and keeps the old main directory untouched.
    let forced = install(&target, &["--force"]);
    assert_ok(&forced);
    for role in [
        "nvim-pilot",
        "nvim-debug",
        "nvim-plugin-dev",
        "nvim-theme-dev",
        "nvim-config-fix",
    ] {
        let installed = target
            .join(role)
            .join("references")
            .join("ui-automation.md");
        let updated = fs::read_to_string(&installed).unwrap();
        assert_eq!(
            updated,
            fs::read_to_string(source_root().join("shared").join("ui-automation.md")).unwrap(),
            "{role} did not receive the upgraded shared UI guidance"
        );
        assert!(
            updated.contains("agent_tty"),
            "{role} missing agent_tty guidance"
        );
        assert!(
            !updated.contains("ui_backend: \"pty\"") && !updated.contains("ui_backend: \"kitty\""),
            "{role} still carries old backend examples"
        );
    }
    for skill in unchanged {
        assert_eq!(
            fs::read(target.join(skill).join("SKILL.md")).unwrap(),
            fs::read(source_root().join(skill).join("SKILL.md")).unwrap(),
            "{skill} was not updated by --force"
        );
    }
    assert_eq!(
        fs::read(target.join("nvim-pilot").join("SKILL.md")).unwrap(),
        fs::read(source_root().join("nvim-pilot").join("SKILL.md")).unwrap()
    );
    assert_eq!(
        fs::read_to_string(old_main.join("SKILL.md")).unwrap(),
        "old main skill\n",
        "old main skill must not be removed automatically"
    );
    assert_eq!(
        fs::read_to_string(&custom).unwrap(),
        "personal note\n",
        "--force must preserve extra user files"
    );
    assert_eq!(fs::read(backup).unwrap(), b"personal note\n");

    // The old main skill name is gone from the catalog and rejected on install.
    let list = run(&["skills", "list"], temp.path());
    assert_ok(&list);
    assert!(!stdout(&list).contains("nvim-mcp\t"), "{}", stdout(&list));
    let old_name = run(
        &[
            "skills",
            "install",
            "nvim-mcp",
            "--dir",
            target.to_str().unwrap(),
        ],
        temp.path(),
    );
    assert!(!old_name.status.success());
    assert!(
        stderr(&old_name).contains("unknown skill"),
        "{}",
        stderr(&old_name)
    );
}

fn reference_paths_in(text: &str) -> Vec<String> {
    // Skill-local references are bare names or `references/<name>.md`.
    // Project paths such as `tests/scenarios/chaos.md` or
    // `.agents/rules/testing.md` live beside the generated project, not in
    // the installed skill directory, so the match must not start after `/`.
    let pattern =
        regex::Regex::new(r"(?:^|[^A-Za-z0-9_./-])((?:references/)?[A-Za-z0-9_.-]+\.md)").unwrap();
    pattern
        .captures_iter(text)
        .filter_map(|caps| caps.get(1).map(|m| m.as_str().to_string()))
        .filter(|token| token != "SKILL.md")
        .collect()
}

fn missing_references(skill_dir: &Path) -> Vec<String> {
    let mut missing = Vec::new();
    let mut stack = vec![skill_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap().filter_map(Result::ok) {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().and_then(|ext| ext.to_str()) != Some("md") {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap();
            for relative in reference_paths_in(&text) {
                // `references/...` is skill-root relative; bare shared names
                // resolve inside the installed `references/` directory.
                let exists = if relative.starts_with("references/") {
                    skill_dir.join(&relative).is_file()
                } else {
                    skill_dir.join("references").join(&relative).is_file()
                        || skill_dir.join(&relative).is_file()
                };
                if !exists {
                    missing.push(format!("{} -> {relative}", path.display()));
                }
            }
        }
    }
    missing.sort();
    missing
}

#[test]
fn every_installed_skill_has_resolvable_markdown_references_and_detects_a_missing_one() {
    for skill in NEW_SKILLS {
        let temp = tempfile::TempDir::new().unwrap();
        let target = temp.path().join("installed refs skills");
        assert_ok(&install(&target, &[skill]));
        let skill_dir = target.join(skill);
        let missing = missing_references(&skill_dir);
        assert!(
            missing.is_empty(),
            "{skill} has missing references: {missing:?}"
        );

        // Negative case: deleting a required resource must be detected.
        let required = if skill == "nvim-debug" {
            "references/plugin-state.md"
        } else {
            "references/connection-safety.md"
        };
        let removed = skill_dir.join(required);
        fs::remove_file(&removed).unwrap();
        let missing = missing_references(&skill_dir);
        assert!(
            missing.iter().any(|entry| entry.contains(required)),
            "{skill} did not detect removed {required}: {missing:?}"
        );
    }
}

#[test]
fn installed_skills_receive_handoff_rules_on_fresh_install_and_force_upgrade() {
    let temp = tempfile::TempDir::new().unwrap();
    let target = temp.path().join("skills handoff");
    let source_safety =
        fs::read_to_string(source_root().join("shared").join("connection-safety.md")).unwrap();
    assert!(source_safety.contains("Select from a pasted `@nvim-pilot` identifier"));

    // Standalone install of each Skill carries the shared rules in its own directory.
    for skill in ["nvim-pilot", "nvim-context", "nvim-lsp-debug"] {
        let single = temp.path().join(format!("single-{skill}"));
        assert_ok(&install(&single, &[skill]));
        let skill_dir = single.join(skill);
        let installed_safety =
            fs::read_to_string(skill_dir.join("references").join("connection-safety.md")).unwrap();
        assert_eq!(installed_safety, source_safety);
        let skill_md = fs::read_to_string(skill_dir.join("SKILL.md")).unwrap();
        assert!(skill_md.contains("@nvim-pilot"), "{skill}");
        assert!(missing_references(&skill_dir).is_empty(), "{skill}");
    }

    // Full install followed by an outdated safety reference is blocked without --force
    // and replaced with the current shared rules with --force.
    assert_ok(&install(&target, &[]));
    for skill in ["nvim-pilot", "nvim-context", "nvim-debug", "nvim-lsp-debug"] {
        let safety_path = target
            .join(skill)
            .join("references")
            .join("connection-safety.md");
        assert_eq!(fs::read_to_string(&safety_path).unwrap(), source_safety);
        fs::write(&safety_path, "# outdated safety rules without handoff\n").unwrap();
    }
    let blocked = install(&target, &[]);
    assert!(
        !blocked.status.success(),
        "stale rules must block plain reinstall"
    );
    assert!(
        fs::read_to_string(target.join("nvim-context/references/connection-safety.md"))
            .unwrap()
            .contains("without handoff")
    );

    assert_ok(&install(&target, &["--force"]));
    for skill in NEW_SKILLS {
        let safety_path = target
            .join(skill)
            .join("references")
            .join("connection-safety.md");
        assert_eq!(
            fs::read_to_string(&safety_path).unwrap(),
            source_safety,
            "{skill} did not receive updated shared handoff rules"
        );
        let skill_dir = target.join(skill);
        assert!(
            missing_references(&skill_dir).is_empty(),
            "{skill} has broken references after force upgrade"
        );
    }
    assert!(missing_references(&target.join("nvim-pilot")).is_empty());
    assert!(
        target
            .join("nvim-context/references/connection-safety.md")
            .is_file()
    );
}

#[test]
fn u8_install_and_upgrade_sync_updated_shared_references() {
    let temp = tempfile::TempDir::new().unwrap();
    let target = temp.path().join("installed skills");
    assert_ok(&install(&target, &[]));
    // Simulate a stale local edit then run an offline upgrade with --force.
    let safety_path = target.join("nvim-pilot/references/connection-safety.md");
    fs::write(&safety_path, b"stale pre-upgrade copy").unwrap();
    assert_ok(&install(&target, &["--force"]));

    for skill in [
        "nvim-pilot",
        "nvim-plugin-dev",
        "nvim-debug",
        "nvim-performance",
    ] {
        let installed =
            fs::read_to_string(target.join(skill).join("references/connection-safety.md")).unwrap();
        let source = fs::read_to_string(source_root().join("shared/connection-safety.md")).unwrap();
        assert_eq!(
            installed, source,
            "installed {skill} connection-safety differs"
        );
    }
    for skill in ["nvim-pilot", "nvim-plugin-dev", "nvim-debug"] {
        let installed =
            fs::read_to_string(target.join(skill).join("references/managed-development.md"))
                .unwrap();
        assert!(
            installed.contains("business_probe") && installed.contains("experiment_quarantined")
        );
    }
    for (relative, source) in expected_installed("nvim-forge") {
        let path = target.join("nvim-forge").join(&relative);
        assert!(
            path.exists(),
            "missing installed forge file {}",
            path.display()
        );
        assert_eq!(
            fs::read(&path).unwrap(),
            fs::read(&source).unwrap(),
            "{}",
            relative.display()
        );
    }
}

#[tokio::test]
async fn u8_installed_skill_examples_drive_real_tool_success_timeout_alias_and_loss_workflows()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let target = temp.path().join("skills");
    assert_ok(&install(
        &target,
        &["nvim-pilot", "nvim-plugin-dev", "nvim-debug"],
    ));

    // Extract the restricted alias JSON example from the installed reference.
    let installed_safety =
        fs::read_to_string(target.join("nvim-pilot/references/connection-safety.md"))?;
    assert!(
        installed_safety.contains("restrict_to_targets: true")
            && installed_safety.contains("targets")
    );

    let isolated = common::cockpit::Isolated::new()?;
    let mut session = common::cockpit::start_session(&isolated).await?;

    // 1. One successful test using compact create/run shapes from managed-development.md.
    let comp_create = session
        .call(
            "debug_sandbox",
            serde_json::json!({ "action": "create", "mode": "minimal", "compact": true }),
        )
        .await?;
    assert_eq!(comp_create["data"]["compact"], serde_json::json!(true));
    assert!(comp_create["data"]["capabilities"].is_object());
    let exp_id = comp_create["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();

    // One successful Lua test runner job in-process + compact run check.
    let copy = session
        .call(
            "debug_sandbox",
            serde_json::json!({
                "action": "run", "experiment_id": exp_id, "compact": true,
                "steps": [{ "type": "lua", "code": "local f = assert(io.open('t_spec.lua', 'w')); f:write([[print(vim.json.encode({ pass = 1, fail = 0 }))]]); f:close(); return vim.fn.filereadable('t_spec.lua')" }]
            }),
        )
        .await?;
    assert_eq!(
        copy["data"]["run"]["completed"],
        serde_json::json!(true),
        "{copy}"
    );
    let run_test = session
        .call(
            "debug_run_tests",
            serde_json::json!({
                "experiment_id": exp_id, "runner": "lua", "file": "t_spec.lua", "timeout_ms": 120000
            }),
        )
        .await?;
    assert_eq!(
        run_test["data"]["status"],
        serde_json::json!("passed"),
        "{run_test}"
    );

    // 2. One timeout recovery following interaction-state/managed-development guidance:
    // timeout write -> quarantined -> second write refused -> destroy recovers cleanly.
    let timeout_res = session
        .call(
            "debug_sandbox",
            serde_json::json!({
                "action": "run", "experiment_id": exp_id,
                "steps": [{ "type": "lua", "code": "vim.wait(5000, function() return false end, 20)", "timeout_ms": 200 }]
            }),
        )
        .await?;
    assert_eq!(
        timeout_res["data"]["run"]["steps"][0]["status"],
        serde_json::json!("timeout"),
        "{timeout_res}"
    );
    assert_eq!(
        timeout_res["data"]["run"]["steps"][0]["result"]["quarantined"],
        serde_json::json!(true)
    );
    let blocked_write = session
        .call(
            "debug_sandbox",
            serde_json::json!({
                "action": "run", "experiment_id": exp_id,
                "steps": [{ "type": "lua", "code": "return 2" }]
            }),
        )
        .await?;
    assert_eq!(
        blocked_write["data"]["run"]["steps"][0]["result"]["error_type"],
        serde_json::json!("experiment_quarantined"),
        "{blocked_write}"
    );
    let destroyed = session
        .call(
            "debug_sandbox",
            serde_json::json!({ "action": "destroy", "experiment_id": exp_id }),
        )
        .await?;
    assert_eq!(
        destroyed["data"]["cleanup"]["process_reaped"],
        serde_json::json!(true),
        "{destroyed}"
    );

    // 3. Alias conflict / distinct-PID rejection using installed JSON template shape.
    let tpl = serde_json::json!({"targets": ["<bound>", "<pasted>"], "all": true, "restrict_to_targets": true});
    assert_eq!(tpl["restrict_to_targets"], serde_json::json!(true));
    // Use two addresses belonging to different PIDs via sandbox instances:
    // create two minimal sandboxes and use their rpc.sock paths as targets.
    let s_a = session
        .call(
            "debug_sandbox",
            serde_json::json!({ "action": "create", "mode": "minimal" }),
        )
        .await?;
    let s_b = session
        .call(
            "debug_sandbox",
            serde_json::json!({ "action": "create", "mode": "minimal" }),
        )
        .await?;
    let sock_a =
        std::path::PathBuf::from(s_a["data"]["private_root"].as_str().unwrap()).join("rpc.sock");
    let sock_b =
        std::path::PathBuf::from(s_b["data"]["private_root"].as_str().unwrap()).join("rpc.sock");
    // Discovery skips debug-sandbox paths by design, so verify alias semantics
    // via two ordinary headless nvim sockets below instead.
    let sock_a_str = sock_a.display().to_string();
    let sock_b_str = sock_b.display().to_string();
    let restricted_list = session
        .call("list_instances", {
            let mut v = tpl.clone();
            v["targets"] = serde_json::json!([sock_a_str, sock_b_str]);
            v["all"] = serde_json::json!(true);
            v
        })
        .await?;
    assert_eq!(
        restricted_list["instances"],
        serde_json::json!([]),
        "debug sandbox addresses stay excluded: {restricted_list}"
    );
    session.call("debug_sandbox", serde_json::json!({ "action": "destroy", "experiment_id": s_a["data"]["experiment_id"] })).await?;
    session.call("debug_sandbox", serde_json::json!({ "action": "destroy", "experiment_id": s_b["data"]["experiment_id"] })).await?;

    // Real two-PID alias check with ordinary Neovim instances on private sockets.
    let n1_dir = isolated.tmp_root.join("n1");
    let n2_dir = isolated.tmp_root.join("n2");
    fs::create_dir_all(&n1_dir)?;
    fs::create_dir_all(&n2_dir)?;
    struct NvimGuard(std::process::Child);
    impl Drop for NvimGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let nv1 = NvimGuard(
        std::process::Command::new("nvim")
            .args(["--headless", "-n", "-i", "NONE", "-u", "NONE", "--listen"])
            .arg(n1_dir.join("s.sock"))
            .current_dir(&n1_dir)
            .env_remove("NVIM_PILOT_DISABLE")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?,
    );
    let nv2 = NvimGuard(
        std::process::Command::new("nvim")
            .args(["--headless", "-n", "-i", "NONE", "-u", "NONE", "--listen"])
            .arg(n2_dir.join("s.sock"))
            .current_dir(&n2_dir)
            .env_remove("NVIM_PILOT_DISABLE")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?,
    );
    let s1p = n1_dir.join("s.sock");
    let s2p = n2_dir.join("s.sock");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    while (std::os::unix::net::UnixStream::connect(&s1p).is_err()
        || std::os::unix::net::UnixStream::connect(&s2p).is_err())
        && std::time::Instant::now() < deadline
    {
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    let a_str = s1p.display().to_string();
    let b_str = s2p.display().to_string();
    let mut list_args = tpl.clone();
    list_args["targets"] = serde_json::json!([a_str, b_str]);
    let two_list = session.call("list_instances", list_args).await?;
    let two_items = two_list["instances"].as_array().unwrap();
    assert_eq!(
        two_items.len(),
        2,
        "distinct PIDs never become aliases: {two_list}"
    );
    assert!(
        two_items
            .iter()
            .all(|i| i["aliases"] == serde_json::json!([]))
    );

    // Alias conflict rejection at connect level: mismatched expected pid refused.
    let bad_bind = session
        .call_raw(
            "connect",
            serde_json::json!({ "target": a_str, "expected": { "pid": 999999999u64 } }),
        )
        .await;
    assert!(
        bad_bind.is_err(),
        "conflicting expected pid must be refused"
    );

    drop(nv1);
    drop(nv2);

    // 4. Lost-response query on Cockpit iterate + read-only run probe + dedup resend.
    let project = common::cockpit::DemoProject::new(&isolated.tmp_root, "u8-loss")?;
    let created = common::cockpit::plan_and_create_managed(
        &mut session,
        &project.path,
        serde_json::json!({}),
    )
    .await
    .map_err(std::io::Error::other)?;
    let exp_id = common::cockpit::experiment_id(&created).map_err(std::io::Error::other)?;
    let _pid = common::cockpit::experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = common::cockpit::private_root(&created).map_err(std::io::Error::other)?;

    let args = serde_json::json!({
        "action": "iterate", "experiment_id": exp_id, "target": "demo_panel",
        "request_id": "u8-loss-req-1", "marker": "Alpha", "timeout_ms": 8000
    });
    let req_id = session
        .send_call("cockpit", args.clone())
        .await
        .map_err(std::io::Error::other)?;
    session
        .drop_response_for(req_id)
        .await
        .map_err(std::io::Error::other)?;

    let status = common::cockpit::cockpit_status(&mut session, &exp_id, Some("demo_panel"))
        .await
        .map_err(std::io::Error::other)?;
    let committed_run_id = status["targets"]["demo_panel"]["last_run_id"]
        .as_u64()
        .expect("committed last_run_id");
    let run_q = common::cockpit::cockpit(&mut session, serde_json::json!({
        "action": "run", "experiment_id": exp_id, "run_id": committed_run_id, "target": "demo_panel"
    })).await.map_err(std::io::Error::other)?;
    assert_eq!(
        run_q["result"]["run"]["status"],
        serde_json::json!("ok"),
        "{run_q}"
    );
    assert_eq!(
        run_q["result"]["business_probe"]["available"],
        serde_json::json!(true),
        "{run_q}"
    );
    assert_eq!(
        run_q["result"]["business_probe"]["run_id"],
        serde_json::json!(committed_run_id)
    );

    let resend = common::cockpit::cockpit(&mut session, args)
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(resend["deduplicated"], serde_json::json!(true), "{resend}");
    assert_eq!(
        resend["run"]["run_id"],
        serde_json::json!(committed_run_id),
        "{resend}"
    );

    common::cockpit::destroy_clean(&mut session, &exp_id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!std::path::Path::new(&root).exists());
    session.close().await;
    Ok(())
}
