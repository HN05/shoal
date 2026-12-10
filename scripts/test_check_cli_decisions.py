from pathlib import Path
import tempfile
import unittest

import check_cli_decisions as check

DIRECTORIES = ("crates/cli/",)
LISTING = f"scripts/{check.ALLOWED.name}"


class CheckCliDecisionsTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def write(self, path, text):
        path = self.root / path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def found(self, listing=None):
        return [(problem.path, problem.line, problem.reason) for problem in
                check.problems(self.root, DIRECTORIES, listing or {})]

    def test_a_file_that_resolves_config_is_refused_with_its_line(self):
        self.write("crates/cli/src/start.rs",
                   "use crate::protocol::ConfigTarget;\n\n"
                   "async fn mode(paths: &Paths) -> Result<()> {\n"
                   "    let settings = shoal_workers::settings::of(paths, ConfigTarget::Global)"
                   ".await?;\n}\n")
        self.write("crates/cli/src/agents.rs",
                   "use crate::config::{Effective, modes::ModeName};\n")
        self.write("crates/cli/src/context.rs",
                   "fn load(paths: &Paths) {\n    crate::config::Config::load_tools(paths);\n}\n")
        self.write("crates/cli/src/check.rs",
                   "use shoal_protocol::config::check::ConfigCheck;\n\n"
                   "fn run(paths: &Paths) {\n    crate::config::check::check(paths, &files);\n}\n")
        self.assertEqual(self.found(), [
            ("crates/cli/src/agents.rs", 1, "names config resolution: ask the daemon instead"),
            ("crates/cli/src/check.rs", 4, "names config resolution: ask the daemon instead"),
            ("crates/cli/src/context.rs", 2, "names config resolution: ask the daemon instead"),
            ("crates/cli/src/start.rs", 4, "names config resolution: ask the daemon instead"),
        ])

    def test_a_file_that_names_the_git_module_or_the_store_is_refused(self):
        self.write("crates/cli/src/diff.rs",
                   "use crate::{\n    cli::context::Context,\n    execution, git,\n};\n")
        self.write("crates/cli/src/branch.rs",
                   "fn f() {\n    shoal_git::head_branch(path)?;\n}\n")
        self.write("crates/cli/src/rows.rs", "fn f(store: &shoal_store::Store) {}\n")
        self.assertEqual(self.found(), [
            ("crates/cli/src/branch.rs", 2, "names `shoal-git`: ask the daemon instead"),
            ("crates/cli/src/diff.rs", 3, "names `shoal-git`: ask the daemon instead"),
            ("crates/cli/src/rows.rs", 1, "names the store: ask the daemon instead"),
        ])

    def test_comments_strings_test_code_and_like_names_are_no_reads(self):
        self.write("crates/cli/src/args.rs",
                   "use crate::git_profile::Profile;\n"
                   "use crate::config::{modes::ModeName, permissions::PermissionKey};\n"
                   "/// The branch to start on, as git switch takes it.\n"
                   "// Unlike `Effective`, `config_layers` and `git::`, this parses.\n"
                   'const HELP: &str = "run git::diff on the Effective config";\n'
                   "#[cfg(test)]\nmod inline {\n    use crate::config::Effective;\n}\n")
        self.write("crates/cli/src/start/tests.rs", "use crate::config::Effective;\n")
        self.write("crates/cli/src/start/test_support.rs", "use shoal_git as git;\n")
        self.assertEqual(self.found(), [])

    def test_a_listed_file_passes(self):
        self.write("crates/cli/src/entry.rs", "use shoal_git as git;\n")
        self.write("crates/cli/src/start.rs", "use crate::config::Effective;\n")
        listing = {"process": {"crates/cli/src/entry.rs": "clears its own Git variables"},
                   "moves": {"4340": ["crates/cli/src/start.rs"]}}
        self.assertEqual(self.found(listing), [])

    def test_an_entry_whose_file_names_no_read_is_stale(self):
        self.write("crates/cli/src/start.rs", "use crate::protocol::Launch;\n")
        listing = {"process": {"crates/cli/src/gone.rs": "completes arguments"},
                   "moves": {"4340": ["crates/cli/src/start.rs"]}}
        stale = ("is listed, but names none of config resolution, the store or `shoal-git`: "
                 "remove its entry")
        self.assertEqual(self.found(listing), [
            (LISTING, 0, f"`crates/cli/src/gone.rs` {stale}"),
            (LISTING, 0, f"`crates/cli/src/start.rs` {stale}"),
        ])

    def test_the_listing_refuses_a_double_entry_a_missing_reason_and_a_key_that_is_no_issue(
            self):
        self.write("crates/cli/src/entry.rs", "use shoal_git as git;\n")
        self.write("crates/cli/src/start.rs", "use crate::config::Effective;\n")
        listing = {"process": {"crates/cli/src/entry.rs": " "},
                   "moves": {"start": ["crates/cli/src/start.rs", "crates/cli/src/entry.rs"]}}
        self.assertEqual([reason.split(":")[0] for _, _, reason in self.found(listing)], [
            "`crates/cli/src/entry.rs` gives no reason",
            "`crates/cli/src/entry.rs` is listed twice",
            "`moves.start` names no issue",
        ])


if __name__ == "__main__":
    unittest.main()
