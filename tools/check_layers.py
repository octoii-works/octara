#!/usr/bin/env python3
"""Check workspace package placement, dependency direction, and source file sizes."""

import json
import os
import re
from pathlib import Path
import subprocess
import sys


# Spec 30 assigns each crate a canonical directory without changing its Cargo name.
CRATE_DOMAINS = {
    "core": {
        "octara-core", "octara-macros", "octara-shader-compiler",
    },
    "ui": {
        "octara", "octara-headless", "octara-ui", "octara-markdown", "octara-native", "octara-tui",
    },
    "render": {
        "octara-pipeline", "octara-render", "octara-render-metal", "octara-render-vulkan",
    },
    "hosts": {"octara-host-native", "octara-host-web", "octara-host-tui"},
    "tooling": {"octara-inspect", "octara-cli", "octara-bridge-build"},
}

APP_DIRS = {
    "octara-projects": "apps/projects",
    "octara-projects-desktop": "apps/projects/desktop",
    "octara-examples": "examples",
    "tui_agent": "examples/tui_agent",
    "tui_inline": "examples/tui_inline",
    "tui_dashboard": "examples/tui_dashboard",
    "octara-examples-desktop": "examples/desktop",
    "octara-example-android": "examples/android",
}

CANONICAL_DIRS = {
    **{name: f"{domain}/{name}" for domain, names in CRATE_DOMAINS.items() for name in names},
    **APP_DIRS,
}

# Explicit edges make a new package or an upward dependency a reviewable decision.
# Dev dependencies can host integration tests without entering the shipped library graph.
# Applications and examples may opt into optional modules.
ALLOWED = {
    "octara-core": {"octara-macros"},
    "octara-macros": {"octara-shader-compiler"},
    "octara-shader-compiler": set(),
    "octara": {"octara-core", "octara-macros"},
    "octara-headless": {"octara", "octara-core"},
    "octara-ui": {"octara", "octara-core", "octara-headless", "octara-inspect"},
    "octara-native": {"octara", "octara-core", "octara-headless"},
    "octara-markdown": {"octara", "octara-headless"},
    "octara-tui": {"octara", "octara-core", "octara-headless", "octara-markdown"},
    "octara-pipeline": {"octara-core", "octara-render"},
    "octara-render": {"octara-core"},
    "octara-render-metal": {"octara-core", "octara-render"},
    "octara-render-vulkan": {"octara-core", "octara-render"},
    "octara-host-native": {
        "octara", "octara-core", "octara-pipeline", "octara-render", "octara-render-metal", "octara-render-vulkan",
    },
    "octara-host-web": {"octara", "octara-core"},
    "octara-host-tui": {"octara", "octara-core"},
    "tui_agent": {"octara", "octara-host-tui", "octara-tui", "octara-markdown"},
    "tui_dashboard": {"octara", "octara-host-tui", "octara-tui"},
    "tui_inline": {"octara", "octara-host-tui", "octara-tui", "octara-markdown"},
    "octara-inspect": {"octara", "octara-core", "octara-pipeline", "octara-render", "octara-shader-compiler"},
    "octara-bridge-build": set(),
    "octara-cli": {"octara", "octara-core", "octara-inspect", "octara-modules", "octara-host-tui", "octara-host-native", "octara-native", "octara-tui"},
    "octara-projects": {"octara", "octara-headless", "octara-ui", "octara-markdown", "octara-native"},
    "octara-projects-desktop": {"octara", "octara-projects", "octara-host-native", "octara-native"},
    "octara-examples": {
        "octara", "octara-headless", "octara-ui", "octara-markdown", "octara-native", "octara-pipeline", "octara-render", "octara-inspect",
        "octara-render-metal", "octara-render-vulkan",
    },
    "octara-example-android": {"octara", "octara-host-native", "octara-native"},
    "octara-examples-desktop": {
        "octara", "octara-examples", "octara-host-native", "octara-inspect", "octara-ui", "octara-native",
        "octara-pipeline", "octara-render",
    },
}

TUI_PTY = {"portable-pty", "vt100", "libc", "windows-sys"}
TUI_SYNTAX = {
    "tree-sitter", "tree-sitter-bash", "tree-sitter-diff", "tree-sitter-javascript",
    "tree-sitter-json", "tree-sitter-md", "tree-sitter-python", "tree-sitter-rust",
    "tree-sitter-toml-ng", "tree-sitter-typescript",
}
TUI_EXTERNAL = {"unicode-width", "unicode-segmentation", "libc", "windows-sys"}

MODULE_ALLOWED = {"octara", "octara-headless", "octara-ui"}
MODULE_CROSS_PLATFORM_DEPS = {"reqwest", "ring", "serde", "serde_json", "sha2", "tempfile", "url"}
OFFICIAL_MODULES = {"octara-modules"}
SHARED_STATE = re.compile(r"\b(?:Rc\s*::\s*new\b|RefCell\b|todo\s*!)")
KIT_NATIVE_ROUTING = re.compile(r"\b(?:ControlPresentation|HostCapabilities|ModalRequest|NativeSlot)\b")
CORE_RC = re.compile(r"\bRc\b")
RENDER_THREADS = re.compile(r"\bstd\s*::\s*thread\b")

# Core paths must resolve to the current layer or to one earlier in this list.
CORE_LAYERS = ("kernel", "model", "tree", "runtime")
CORE_REFERENCE = re.compile(
    r"(?:(?P<absolute>\b(?:crate|octara_core))|(?P<parent>\bsuper(?:\s*::\s*super)*))"
    r"(?:\s*::\s*|(?P<alias>\s+as\b))"
    r"|(?P<self_alias>\bextern\s+crate\s+self\b)"
    r"|(?P<scope>\bmod\s+(?:r#)?[a-zA-Z_]\w*\s*\{|[{}])"
)
RUST_PATH_TOKEN = re.compile(r"(?:r#)?[a-zA-Z_]\w*|::|\S")
RUST_TRIVIA = re.compile(
    r'//[^\n]*|/\*|\b(?:br|cr|r)(?P<hashes>#{0,255})"'
    r'|"(?:[^"\\]|\\[\s\S])*"'
    r"|'(?:[^'\\\n]|\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|[^\n]))'"
)
RUST_BLOCK_COMMENT = re.compile(r"/\*|\*/")


AUTHORING_PACKAGES = ("octara-markdown", *APP_DIRS)
INTERNAL_IMPORT = re.compile(
    r"\boctara_core\b"
    r"|\boctara\s*::\s*(?:model|runtime|tree)\b"
    r"|\boctara\s*::\s*\{[^;]*?\b(?:model|runtime|tree)\s*(?=::|as\b|[,}])"
)

SOURCE_LINE_LIMIT = 600
BRIDGE_BUILD = "octara-bridge-build"
BRIDGE_EXTENSIONS = {".swift", ".java", ".kt", ".m"}
GENERATED_DIRS = {".git", ".gradle", ".build", "node_modules", "target"}
SOURCE_DOMAINS = (*CRATE_DOMAINS, "modules", "apps", "examples")
# Cargo test and benchmark targets use dedicated directories. In-tree unit test
# modules use tests.rs, tests/, or *_tests.rs.
IGNORED_RUST_DIRS = {".git", "target", "tests", "benches"}


def authoring_import_violations(root, directories, authoring_packages):
    for package in authoring_packages:
        for source in sorted((directories[package] / "src").rglob("*.rs")):
            content = source.read_text()
            for match in INTERNAL_IMPORT.finditer(content):
                line = content.count("\n", 0, match.start()) + 1
                yield f"{source.relative_to(root)}:{line}: use the Octara authoring facade"


def rust_code(content):
    """Mask comments and literals while preserving positions and line numbers."""
    parts = []
    cursor = 0
    while match := RUST_TRIVIA.search(content, cursor):
        parts.append(content[cursor:match.start()])
        end = match.end()
        if match[0] == "/*":
            depth = 1
            end = len(content)
            for delimiter in RUST_BLOCK_COMMENT.finditer(content, match.end()):
                depth += 1 if delimiter[0] == "/*" else -1
                if depth == 0:
                    end = delimiter.end()
                    break
        elif match["hashes"] is not None:
            terminator = '"' + match["hashes"]
            closing = content.find(terminator, end)
            end = len(content) if closing == -1 else closing + len(terminator)
        parts.append(re.sub(r"[^\n]", " ", content[match.start():end]))
        cursor = end
    parts.append(content[cursor:])
    return "".join(parts)


def root_path_targets(code, offset):
    tokens = RUST_PATH_TOKEN.finditer(code, offset)
    first = next(tokens, None)
    if first is None:
        return
    if first[0] != "{":
        yield first
        return
    # A grouped use of the root can mix layers, including layer aliases.
    groups = [True]
    previous = "{"
    for token in tokens:
        starts_member = groups[-1] and previous in ("{", ",")
        if token[0] == "{":
            groups.append(starts_member)
        elif token[0] == "}":
            groups.pop()
            if not groups:
                return
        elif starts_member and token[0] != ",":
            yield token
        previous = token[0]


def core_layer_violations(root, directory):
    source_root = directory / "src"
    for source in sorted(source_root.rglob("*.rs")):
        relative = source.relative_to(source_root)
        if relative == Path("lib.rs"):
            continue
        layer = relative.parts[0]
        if layer not in CORE_LAYERS:
            yield f"{source.relative_to(root)}: put core source in an explicit layer"
            continue
        allowed = CORE_LAYERS[:CORE_LAYERS.index(layer) + 1]
        code = rust_code(source.read_text(encoding="utf-8"))
        depth = len(relative.parts) - (relative.name == "mod.rs")
        scopes = []
        for path in CORE_REFERENCE.finditer(code):
            if scope := path["scope"]:
                if scope == "}":
                    if scopes:
                        depth -= scopes.pop()
                else:
                    module = scope != "{"
                    scopes.append(module)
                    depth += module
                continue
            from_root = (
                path["absolute"] is not None or path["self_alias"] is not None
                or path["parent"] is not None and path["parent"].count("super") == depth
            )
            if path["self_alias"] is not None or path["alias"] is not None:
                if from_root:
                    line = code.count("\n", 0, path.start()) + 1
                    yield f"{source.relative_to(root)}:{line}: name the core layer instead of aliasing the crate root"
                continue
            for target in root_path_targets(code, path.end()):
                name = target[0].removeprefix("r#")
                line = code.count("\n", 0, target.start()) + 1
                if name in CORE_LAYERS and name not in allowed:
                    yield f"{source.relative_to(root)}:{line}: forbidden core dependency: {layer} -> {name}"
                elif from_root and name not in CORE_LAYERS:
                    yield f"{source.relative_to(root)}:{line}: name the core layer in the crate-root path"


def violations(metadata):
    root = Path(metadata["workspace_root"]).resolve()
    modules_root = root / "modules"
    members = set(metadata["workspace_members"])
    packages = [p for p in metadata["packages"] if p["id"] in members]
    modules = OFFICIAL_MODULES | {
        package["name"] for package in packages
        if package["name"] not in CANONICAL_DIRS
        and Path(package["manifest_path"]).resolve().parent.parent == modules_root
    }
    directories = {name: root / directory for name, directory in CANONICAL_DIRS.items()}
    directories.update({name: modules_root / name for name in modules})
    names = {p["name"] for p in packages}
    errors = [f"missing workspace member: {name}" for name in sorted(CANONICAL_DIRS.keys() - names)]
    errors.extend(f"missing workspace module: {name}" for name in sorted(OFFICIAL_MODULES - names))
    for package in packages:
        name = package["name"]
        if name not in directories:
            errors.append(f"unexpected workspace member: {name}")
            continue
        expected_manifest = directories[name] / "Cargo.toml"
        if Path(package["manifest_path"]).resolve() != expected_manifest:
            errors.append(f"workspace member {name}: expected {expected_manifest.relative_to(root)}")

        is_module = name in modules
        is_app = name in APP_DIRS
        allowed = MODULE_ALLOWED if is_module else ALLOWED[name]
        if is_app:
            allowed = allowed | modules

        # Cargo's declared dependencies include optional and target-specific edges.
        for dependency in package["dependencies"]:
            target = dependency["name"]
            path = Path(dependency["path"]) if dependency.get("path") else None
            resolved_path = path.resolve() if path else None
            if name == BRIDGE_BUILD:
                errors.append(f"{BRIDGE_BUILD} requires zero dependencies: {target}")
            if target == BRIDGE_BUILD:
                if dependency["kind"] != "build":
                    errors.append(f"{name} must use {BRIDGE_BUILD} only in [build-dependencies]")
                elif name not in CRATE_DOMAINS["hosts"] and not is_module:
                    errors.append(f"forbidden bridge build dependency: {name} -> {BRIDGE_BUILD}")
                elif resolved_path != directories[BRIDGE_BUILD]:
                    errors.append(f"{name} -> {BRIDGE_BUILD}: expected path {CANONICAL_DIRS[BRIDGE_BUILD]}")
                continue
            if name == "octara-native" and target == "octara-ui":
                errors.append("native UI and its tests may only use shared headless parts")
            if dependency["kind"] == "dev":
                if name in {"octara-host-tui", "octara-tui"} and target not in allowed | (
                    TUI_EXTERNAL if name == "octara-host-tui" else TUI_SYNTAX | TUI_PTY
                ):
                    errors.append(f"forbidden terminal development dependency: {name} -> {target}")
                if not is_app and not is_module and (
                    target in modules or any(p is not None and p.is_relative_to(modules_root) for p in (path, resolved_path))
                ):
                    errors.append(f"forbidden development dependency: {name} -> {target}")
                continue
            in_repo = path is not None and (
                path.is_relative_to(root) or resolved_path.is_relative_to(root)
            )
            if name == "octara-host-tui":
                if dependency["kind"] == "build" or target not in allowed | TUI_EXTERNAL and not (target == "serde_json" and dependency["optional"]):
                    errors.append(f"forbidden terminal host dependency: {target}")
            if name == "octara-tui":
                if dependency["kind"] == "build" or (target not in allowed and not (
                    target in TUI_SYNTAX | TUI_PTY | {"serde", "serde_json", "toml", "unicode-width", "shell-words"} and dependency["optional"]
                )):
                    errors.append(f"forbidden terminal kit dependency: {target}")
                if target == "octara-markdown" and not dependency["optional"]:
                    errors.append("octara-tui requires octara-markdown to be optional")
            if target not in directories and not in_repo:
                if is_module and dependency["target"] is None and target not in MODULE_CROSS_PLATFORM_DEPS:
                    errors.append(f"production dependency {name} -> {target}: expected a target-specific dependency")
                continue
            if target not in allowed:
                errors.append(f"forbidden production dependency: {name} -> {target}")
            elif resolved_path != directories[target]:
                expected = directories[target].relative_to(root)
                errors.append(f"production dependency {name} -> {target}: expected path {expected}")
    errors.extend(authoring_import_violations(root, directories, (*AUTHORING_PACKAGES, *sorted(modules))))
    component_packages = sorted(modules | {"octara-headless", "octara-ui", "octara-markdown", "octara-tui"})
    for name in component_packages:
        errors.extend(state_violations(root, directories[name], SHARED_STATE))
    errors.extend(state_violations(root, directories["octara-ui"] / "src", KIT_NATIVE_ROUTING))
    errors.extend(state_violations(root, root / "core", CORE_RC))
    errors.extend(core_layer_violations(root, directories["octara-core"]))
    errors.extend(state_violations(root, directories["octara-render"], RENDER_THREADS))
    return errors


def state_violations(root, directory, pattern):
    for source in sorted(directory.rglob("*.rs")):
        if set(source.relative_to(directory).parts) & {"target", ".git"}:
            continue
        content = source.read_text(encoding="utf-8")
        for match in pattern.finditer(content):
            line = content.count("\n", 0, match.start()) + 1
            yield f"{source.relative_to(root)}:{line}: forbidden state pattern {match[0]}"


def rust_line_violations(root):
    terminal_dirs = {
        Path(CANONICAL_DIRS[name])
        for name in ("octara-host-tui", "octara-tui", "tui_agent", "tui_inline", "tui_dashboard")
    }
    for domain in SOURCE_DOMAINS:
        for directory, subdirs, filenames in os.walk(root / domain):
            relative_directory = Path(directory).relative_to(root)
            terminal = Path(*relative_directory.parts[:2]) in terminal_dirs
            ignored = {".git", "target"} if terminal else IGNORED_RUST_DIRS
            subdirs[:] = sorted(set(subdirs) - ignored)
            for filename in sorted(filenames):
                if not filename.endswith(".rs"):
                    continue
                source = Path(directory) / filename
                if not terminal and (filename == "tests.rs" or filename.endswith("_tests.rs")):
                    continue
                yield from line_violations(root, source)


def bridge_line_violations(root):
    for directory, subdirs, filenames in os.walk(root):
        subdirs[:] = sorted(set(subdirs) - GENERATED_DIRS)
        for filename in sorted(filenames):
            source = Path(directory) / filename
            if source.suffix in BRIDGE_EXTENSIONS:
                yield from line_violations(root, source)


def line_violations(root, source):
    with source.open(encoding="utf-8") as content:
        line_count = sum(1 for _ in content)
    if line_count > SOURCE_LINE_LIMIT:
        relative = source.relative_to(root).as_posix()
        yield f"{relative}: {line_count} lines exceed the {SOURCE_LINE_LIMIT}-line limit"


def main():
    root = Path(__file__).resolve().parent.parent
    result = subprocess.run(
        ["cargo", "metadata", "--offline", "--no-deps", "--format-version", "1"],
        cwd=root, capture_output=True, text=True,
    )
    if result.returncode:
        sys.stderr.write(result.stderr)
        return result.returncode
    errors = violations(json.loads(result.stdout))
    errors.extend(rust_line_violations(root))
    errors.extend(bridge_line_violations(root))
    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1
    print("Workspace package placement, crate and core layer dependencies, and Rust and bridge file sizes passed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
