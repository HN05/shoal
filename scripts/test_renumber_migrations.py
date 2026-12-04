from pathlib import Path
import os
import subprocess
import sys
import tempfile
import unittest

import isolated_git
from test_migration_numbers import listing, schema_listing

SCRIPT = Path(__file__).resolve().parent / "renumber_migrations.py"
STORE = "crates/shoal-store"
HUB = "crates/shoal-hub"
LIST = f"{STORE}/src/migrations.rs"
DIRECTORY = f"{STORE}/src/migrations"
HUB_LIST = f"{HUB}/src/migrations.rs"
HUB_DIRECTORY = f"{HUB}/src/migrations"
CITING = f"{DIRECTORY}/tests/branch.rs"

# Stands in for cargo's schema test of the package `-p` names: a schema is
# the migrations' files in list order, which `SHOAL_WRITE_SCHEMA` writes and
# a plain run checks. As the real test does, a schema beside core's checks
# core's too.
FAKE_CARGO = f"""#!{sys.executable}
import os, re, sys

def written(package):
    listed = open(package + "/src/migrations.rs").read()
    return "\\n".join(re.findall(r'include_str!\\("migrations/([^"]+)"\\)', listed)) + "\\n"

def generated(package):
    return package + "/src/migrations/schema.sql"

package = "crates/" + sys.argv[sys.argv.index("-p") + 1]
if os.environ.get("SHOAL_WRITE_SCHEMA"):
    open(generated(package), "w").write(written(package))
checked = {{package, "{STORE}"}}
sys.exit(0 if all(open(generated(each)).read() == written(each) for each in checked) else 1)
"""


class RenumberTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        tools = self.root / "bin"
        tools.mkdir()
        (tools / "cargo").write_text(FAKE_CARGO)
        (tools / "cargo").chmod(0o755)
        self.repository = self.root / "repository"
        self.repository.mkdir()
        # rustup finds its toolchains from the HOME the fixture replaces.
        self.environment = isolated_git.environment(
            self.root, PATH=f"{tools}{os.pathsep}{os.environ['PATH']}",
            RUSTUP_HOME=os.environ.get("RUSTUP_HOME", str(Path.home() / ".rustup")))
        self.git("init", "-q", "-b", "main")
        for name, value in (("user.name", "Test"), ("user.email", "test@example.com")):
            self.git("config", name, value)
        self.write("Cargo.toml", '[workspace.package]\nedition = "2024"\n')
        self.write_schema(HUB, [], name="hub")
        self.commit_migrations([(1, "a")], "Add migration 1")
        self.git("checkout", "-q", "-b", "branch")
        self.git("checkout", "-q", "main")

    def git(self, *arguments):
        return subprocess.run(["git", *arguments], cwd=self.repository, check=True,
                              env=self.environment, capture_output=True, text=True).stdout

    def write(self, path, text):
        target = self.repository / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text)

    def read(self, path):
        return (self.repository / path).read_text()

    def write_schema(self, package, migrations, name="core"):
        """Write the list of (number, name) migrations of the schema
        `package` declares, their files and the schema they make."""
        entries = [(number, migration, "None") for number, migration in migrations]
        self.write(f"{package}/src/migrations.rs",
                   listing(entries) if name == "core" else schema_listing(name, entries))
        for number, migration in migrations:
            self.write(f"{package}/src/migrations/{number:04d}_{migration}.sql",
                       f"-- {migration}\n")
        self.write(f"{package}/src/migrations/schema.sql",
                   "".join(f"{number:04d}_{migration}.sql\n" for number, migration in migrations)
                   or "\n")

    def commit_migrations(self, migrations, message, extra=None, hub=None):
        """Commit core's list of (number, name) migrations, and the hub's
        when given, with their files, the schemas they make and `extra`
        files."""
        self.write_schema(STORE, migrations)
        if hub is not None:
            self.write_schema(HUB, hub, name="hub")
        for path, text in (extra or {}).items():
            self.write(path, text)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", message)

    def renumber(self, *arguments):
        return subprocess.run([sys.executable, str(SCRIPT), *arguments], cwd=self.repository,
                              env=self.environment, capture_output=True, text=True)

    def branch_adding(self, number=2):
        self.git("checkout", "-q", "branch")
        self.commit_migrations([(1, "a"), (number, "branch")], "Add the branch's migration",
                               extra={CITING: f"//! Migration {number}: the branch's.\n"
                                              f"migrate_until(&mut db, {number - 1})?;\n"})
        self.commit_migrations([(1, "a"), (number, "branch")], "Note the branch's migration",
                               extra={"notes.md": f"Migration {number} adds a column.\n"})

    def test_a_branch_conflicting_in_migration_numbers_rebases_above_main(self):
        self.commit_migrations([(1, "a"), (2, "main"), (3, "later")], "Add main's migrations")
        self.branch_adding()

        result = self.renumber("main")

        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(self.git("rev-parse", "HEAD~2"), self.git("rev-parse", "main"))
        self.assertIn('(4, include_str!("migrations/0004_branch.sql"), None)', self.read(LIST))
        self.assertIn("SCHEMA_VERSION: i64 = 4;", self.read(LIST))
        self.assertEqual(self.read(f"{DIRECTORY}/schema.sql"),
                         "0001_a.sql\n0002_main.sql\n0003_later.sql\n0004_branch.sql\n")
        self.assertFalse((self.repository / f"{DIRECTORY}/0002_branch.sql").exists())
        self.assertEqual(self.read(CITING),
                         "//! Migration 4: the branch's.\nmigrate_until(&mut db, 1)?;\n")
        self.assertEqual(self.read("notes.md"), "Migration 4 adds a column.\n")
        self.assertEqual(self.git("status", "--porcelain"), "")
        # Each commit holds the schema its migrations make.
        self.assertEqual(self.git("show", f"HEAD~1:{DIRECTORY}/schema.sql"),
                         self.read(f"{DIRECTORY}/schema.sql"))

    def test_a_branch_adding_to_core_and_the_hub_renumbers_each_in_its_own_sequence(self):
        self.commit_migrations([(1, "a")], "Add the hub's first migration", hub=[(2, "a")])
        self.git("branch", "-f", "branch")
        self.commit_migrations([(1, "a"), (2, "main"), (3, "later")], "Add main's migrations",
                               hub=[(2, "a"), (3, "main")])
        self.git("checkout", "-q", "branch")
        hub_citing = f"{HUB_DIRECTORY}/tests/branch.rs"
        self.commit_migrations(
            [(1, "a"), (2, "branch")], "Add the branch's migrations", hub=[(2, "a"), (3, "branch")],
            extra={hub_citing: "//! Migration 3: the hub's.\nmigrate_to(&mut db, &SCHEMA, 3)?;\n",
                   CITING: "-- At migration 2\n-- At hub migration 3\n"})

        result = self.renumber("main")

        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(self.git("rev-parse", "HEAD~1"), self.git("rev-parse", "main"))
        self.assertEqual(self.read(LIST), listing([(1, "a", "None"), (2, "main", "None"),
                                                   (3, "later", "None"), (4, "branch", "None")]))
        self.assertEqual(self.read(HUB_LIST),
                         schema_listing("hub", [(2, "a", "None"), (3, "main", "None"),
                                                (4, "branch", "None")]))
        self.assertEqual(self.read(f"{DIRECTORY}/schema.sql"),
                         "0001_a.sql\n0002_main.sql\n0003_later.sql\n0004_branch.sql\n")
        self.assertEqual(self.read(f"{HUB_DIRECTORY}/schema.sql"),
                         "0002_a.sql\n0003_main.sql\n0004_branch.sql\n")
        self.assertEqual(self.read(f"{HUB_DIRECTORY}/0004_branch.sql"), "-- branch\n")
        self.assertEqual(self.read(hub_citing),
                         "//! Migration 4: the hub's.\nmigrate_to(&mut db, &SCHEMA, 4)?;\n")
        self.assertEqual(self.read(CITING), "-- At migration 4\n-- At hub migration 4\n")
        self.assertEqual(self.git("status", "--porcelain"), "")

    def test_a_subsystem_list_that_starts_empty_takes_both_sides_first_migrations(self):
        self.commit_migrations([(1, "a")], "Add the hub's first migration", hub=[(2, "main")])
        self.git("checkout", "-q", "branch")
        self.commit_migrations([(1, "a")], "Add the branch's hub migration", hub=[(2, "branch")])

        result = self.renumber("main")

        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(self.read(HUB_LIST),
                         schema_listing("hub", [(2, "main", "None"), (3, "branch", "None")]))
        self.assertEqual(self.read(f"{HUB_DIRECTORY}/schema.sql"),
                         "0002_main.sql\n0003_branch.sql\n")
        self.assertFalse((self.repository / f"{HUB_DIRECTORY}/0002_branch.sql").exists())

    def test_a_migration_takes_the_file_another_of_the_branch_leaves(self):
        self.commit_migrations([(1, "a"), (2, "main")], "Add main's migration")
        self.git("checkout", "-q", "branch")
        self.commit_migrations([(1, "a"), (2, "columns"), (3, "columns")],
                               "Add the branch's migrations")

        result = self.renumber("main")

        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(self.read(f"{DIRECTORY}/schema.sql"),
                         "0001_a.sql\n0002_main.sql\n0003_columns.sql\n0004_columns.sql\n")
        for number in (3, 4):
            self.assertEqual(self.read(f"{DIRECTORY}/{number:04d}_columns.sql"), "-- columns\n")

    def test_a_conflict_elsewhere_stops_until_the_user_resolves_it(self):
        self.commit_migrations([(1, "a"), (2, "main")], "Add main's migration",
                               extra={"notes.md": "Main's notes.\n"})
        self.branch_adding()

        stopped = self.renumber("main")
        self.assertEqual(stopped.returncode, 1, stopped.stdout + stopped.stderr)
        self.assertIn("notes.md", stopped.stderr)
        self.write("notes.md", "Both notes.\n")
        self.git("add", "notes.md")
        resumed = self.renumber("--continue")

        self.assertEqual(resumed.returncode, 0, resumed.stdout + resumed.stderr)
        self.assertIn("SCHEMA_VERSION: i64 = 3;", self.read(LIST))
        self.assertEqual(self.read("notes.md"), "Both notes.\n")
        self.assertEqual(self.git("rev-parse", "HEAD~2"), self.git("rev-parse", "main"))

    def test_a_rebase_git_refuses_to_start_fails_the_script(self):
        self.commit_migrations([(1, "a"), (2, "main")], "Add main's migration")
        self.branch_adding()
        hook = self.repository / ".git/hooks/pre-rebase"
        hook.write_text("#!/bin/sh\nexit 1\n")
        hook.chmod(0o755)

        result = self.renumber("main")

        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("git rebase failed before it started", result.stderr)
        self.assertNotEqual(self.git("rev-parse", "HEAD~2"), self.git("rev-parse", "main"))

    def test_a_branch_that_changed_mains_migration_is_refused_unchanged(self):
        self.commit_migrations([(1, "a"), (2, "main")], "Add main's migration")
        self.branch_adding()
        self.write(f"{DIRECTORY}/0001_a.sql", "-- changed\n")
        self.git("commit", "-q", "-am", "Change migration 1")
        head = self.git("rev-parse", "HEAD")

        result = self.renumber("main")

        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("0001_a.sql", result.stderr)
        self.assertEqual(self.git("rev-parse", "HEAD"), head)

    def test_a_branch_whose_migrations_are_not_the_tail_is_refused_unchanged(self):
        self.git("checkout", "-q", "branch")
        self.commit_migrations([(1, "a"), (2, "b")], "Add migration 2")
        self.git("checkout", "-q", "-b", "topic")
        self.write(LIST, listing([(1, "a", "None"), (3, "c", "None"), (2, "b", "None")],
                                 version=3))
        self.git("commit", "-q", "-am", "Insert migration 3")
        self.git("checkout", "-q", "branch")
        self.commit_migrations([(1, "a"), (2, "b"), (3, "main")], "Add main's migration")
        self.git("checkout", "-q", "topic")
        head = self.git("rev-parse", "HEAD")

        result = self.renumber("branch")

        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("tail", result.stderr)
        self.assertEqual(self.git("rev-parse", "HEAD"), head)


if __name__ == "__main__":
    unittest.main()
