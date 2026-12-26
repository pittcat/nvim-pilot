from __future__ import annotations

import pytest

from nvim_forge.errors import PathSafetyError
from nvim_forge.scaffolding.naming import normalize_names


@pytest.mark.parametrize(
    ("name", "namespace", "command", "rock", "plugin"),
    [
        ("awesome.nvim", "awesome", "AwesomeStatus", "awesome", "plugin/awesome.lua"),
        ("My-Plugin", "my_plugin", "MyPluginStatus", "my-plugin", "plugin/my_plugin.lua"),
        ("my_plugin.nvim", "my_plugin", "MyPluginStatus", "my-plugin", "plugin/my_plugin.lua"),
        ("foo.bar.nvim", "foo_bar", "FooBarStatus", "foo-bar", "plugin/foo_bar.lua"),
    ],
)
def test_normalize_names_mapping(
    name: str, namespace: str, command: str, rock: str, plugin: str
) -> None:
    names = normalize_names(name)
    assert names.project_name == name
    assert names.repo_name == name
    assert names.namespace == namespace
    assert names.entry_module == namespace
    assert names.plugin_file == plugin
    assert names.rock_package == rock
    assert names.command_name == command


@pytest.mark.parametrize(
    "name",
    ["../evil", "a/b", "a\\b", "CON", "con.nvim", "trail.", "", ".nvim", "插件测试", "bad$name"],
)
def test_normalize_names_rejects_unsafe_inputs(name: str) -> None:
    with pytest.raises(PathSafetyError):
        normalize_names(name)


def test_numeric_start_rejected_for_user_command() -> None:
    with pytest.raises(PathSafetyError):
        normalize_names("3d-tools.nvim")
