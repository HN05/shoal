"""The Rust sources of the workspace's crates, and those of them that
production builds compile, with the test code inside them blanked."""
import re
from pathlib import Path

from rust_source import blank

SOURCE_DIRECTORIES = ("src/", "tests/")
TEST_NAMES = ("tests", "stand_in", "test_support")
TEST_ONLY = (r"test|all\(\s*test\b[^\]]*\)|any\(\s*test\s*,\s*feature\s*=\s*\"test-support\"\s*\)"
             r"|feature\s*=\s*\"test-support\"")
TEST_MODULE = re.compile(
    r"#\[cfg\(\s*(?:" + TEST_ONLY + r")\s*\)\]\s*(?:#\[[^\]]*\]\s*)*"
    r"(?:pub(?:\([\w:\s]+\))?\s+)?mod\s+(?P<name>\w+)\s*(?:;|(?P<body>\{))")
RUST_COMMENT = re.compile(r"//[^\n]*|/\*.*?\*/", re.DOTALL)


def sources(root, directories):
    """The path, relative to *root*, of each Rust file below *directories*,
    the crates' directories or the root package's `src/` and `tests/`."""
    root = Path(root)
    for directory in sorted(set(directories)):
        roots = (directory,) if directory in SOURCE_DIRECTORIES else (
            directory + source for source in SOURCE_DIRECTORIES)
        for source_root in roots:
            for path in sorted((root / source_root).rglob("*.rs")):
                if path.is_file():
                    yield path.relative_to(root).as_posix()


def test_modules(path, text):
    """The paths, relative to the workspace root, of the module files that
    the Rust file at *path*, which holds *text*, compiles only for tests, and
    *text* with its inline test modules blanked."""
    code = RUST_COMMENT.sub(lambda match: blank(match.group(0)), text)
    file = Path(path)
    directory = file.parent if file.name in ("lib.rs", "main.rs", "mod.rs") else (
        file.parent / file.stem)
    modules = []
    for module in TEST_MODULE.finditer(code):
        if module.group("body"):
            end = block_end(code, module.end("body"))
            text = text[:module.start()] + blank(text[module.start():end]) + text[end:]
        else:
            modules.append((directory / module.group("name")).as_posix())
    return modules, text


def block_end(code, at):
    depth = 1
    for brace in re.finditer(r"[{}]", code[at:]):
        depth += 1 if brace.group(0) == "{" else -1
        if depth == 0:
            return at + brace.end()
    return len(code)


def in_test_code(path, modules):
    """Whether *path* is test code: by its name, or below one of the test
    *modules*, paths without `.rs`."""
    parts = Path(path).with_suffix("").parts
    stem = Path(path).with_suffix("").as_posix()
    return any(part in TEST_NAMES for part in parts) or any(
        stem == module or stem.startswith(module + "/") for module in modules)


def production_texts(root, directories):
    """{path: text} of each production Rust source, with inline test
    modules blanked."""
    root = Path(root)
    texts, modules = {}, []
    for path in sources(root, directories):
        if in_test_code(path, ()):
            continue
        found, text = test_modules(path, (root / path).read_text())
        modules += found
        texts[path] = text
    return {path: text for path, text in texts.items() if not in_test_code(path, modules)}


def test_texts(root, directories):
    """{path: text} of each Rust source that holds test code, with its
    production code blanked."""
    root = Path(root)
    originals, production, modules = {}, {}, []
    for path in sources(root, directories):
        originals[path] = (root / path).read_text()
        if not in_test_code(path, ()):
            found, production[path] = test_modules(path, originals[path])
            modules += found
    texts = {}
    for path, text in originals.items():
        if path not in production or in_test_code(path, modules):
            texts[path] = text
        elif production[path] != text:
            texts[path] = "".join(original if original != kept or original == "\n" else " "
                                  for original, kept in zip(text, production[path]))
    return texts
