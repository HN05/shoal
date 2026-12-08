import unittest
import copy
import json
from io import BytesIO
from pathlib import Path
import subprocess
import tempfile
from unittest.mock import ANY, MagicMock, call, patch
from urllib.error import HTTPError
import isolated_git
import release


class ReleaseTests(unittest.TestCase):
    manifest = ('[workspace.package]\nversion = "0.1.0"\n\n'
                '[package]\nname = "shoal"\nversion.workspace = true\n')
    lock = ('[[package]]\nname = "shoal"\nversion = "0.1.0"\n\n'
            '[[package]]\nname = "shoal-core"\nversion = "0.1.0"\n\n'
            '[[package]]\nname = "shoal-client"\nversion = "0.3.0"\n\n'
            '[[package]]\nname = "other"\nversion = "0.1.0"\nsource = "registry"\n')

    def test_next_unused_patch_and_only_local_package_changes(self):
        version, manifest, lock = release.bump(self.manifest, self.lock, None, {"v0.1.1"})
        self.assertEqual(version, "0.1.2")
        self.assertEqual(release.versions(manifest, lock), version)
        self.assertIn('name = "shoal-core"\nversion = "0.1.2"', lock)
        self.assertIn('name = "shoal-client"\nversion = "0.3.0"', lock)
        self.assertIn('name = "other"\nversion = "0.1.0"', lock)

    def test_explicit_version_and_rejections(self):
        self.assertEqual(release.bump(self.manifest, self.lock, "1.0.0", set())[0], "1.0.0")
        for version in ("0.1.0", "0.0.9", "0.1.1", "v1.0.0", "1.0.0-rc1", "01.0.0"):
            with self.subTest(version=version), self.assertRaises(ValueError):
                release.bump(self.manifest, self.lock, version, {"v0.1.1"})
        with self.assertRaises(ValueError):
            release.bump(self.manifest, self.lock.replace('"0.1.0"', '"0.2.0"'), None, set())

    def test_merged_identity_including_deleted_branch(self):
        pr = {"merged": True, "number": 7, "merge_commit_sha": "a" * 40,
              "base": {"ref": "main", "repo": {"full_name": "HN05/shoal"}},
              "head": {"ref": "release/v0.1.1", "repo": {"full_name": "HN05/shoal"}}}
        self.assertEqual(release.merged_release(pr, "HN05/shoal", 7), ("0.1.1", "a" * 40))
        pr["head"].update(ref="refs/pull/7/head", label="release/v0.1.1")
        self.assertEqual(release.merged_release(pr, "HN05/shoal", 7), ("0.1.1", "a" * 40))
        mutations = [
            lambda p: p.update(merged=False),
            lambda p: p.update(number=8),
            lambda p: p.update(merge_commit_sha="not-a-commit"),
            lambda p: p["base"].update(ref="other"),
            lambda p: p["head"]["repo"].update(full_name="fork/shoal"),
            lambda p: p["base"]["repo"].update(full_name="fork/shoal"),
            lambda p: p["head"].update(ref="refs/pull/8/head"),
            lambda p: p["head"].update(ref="feature", label="release/v0.1.1"),
        ]
        for mutate in mutations:
            invalid = copy.deepcopy(pr)
            mutate(invalid)
            with self.assertRaises(ValueError):
                release.merged_release(invalid, "HN05/shoal", 7)

    def test_one_click_release_publishes_only_after_the_merge(self):
        with patch.dict(release.os.environ, {"RELEASE_REPOSITORY": "HN05/shoal"}), \
                patch.object(release, "versions", return_value="0.1.0"), \
                patch.object(release, "continue_release", return_value=None), \
                patch.object(release, "prepare", return_value={"number": 7}) as prepare, \
                patch.object(release, "keep_on_main") as keep_on_main, \
                patch.object(release, "git", return_value="t" * 40) as git, \
                patch.object(release, "merge_release_pr", return_value={"merged": True}) as merge, \
                patch.object(release, "publish_merged") as publish:
            release.release_all(None)
            prepare.assert_called_once_with(None, False, automated=True)
            keep_on_main.assert_called_once_with("0.1.0", "HN05/shoal", 7)
            git.assert_called_once_with("rev-parse", "HEAD^{tree}")
            merge.assert_called_once_with("HN05/shoal", 7)
            publish.assert_called_once_with({"merged": True}, "HN05/shoal", 7, "t" * 40)
            merge.side_effect = ValueError("merge blocked")
            publish.reset_mock()
            with self.assertRaises(ValueError):
                release.release_all("0.2.0")
            publish.assert_not_called()

    def test_one_click_release_continues_a_left_release_branch(self):
        with patch.dict(release.os.environ, {"RELEASE_REPOSITORY": "HN05/shoal"}), \
                patch.object(release, "versions", return_value="0.1.0"), \
                patch.object(release, "continue_release", return_value=8) as continued, \
                patch.object(release, "prepare") as prepare, \
                patch.object(release, "keep_on_main") as keep_on_main, \
                patch.object(release, "git", return_value="t" * 40), \
                patch.object(release, "merge_release_pr", return_value={"merged": True}) as merge, \
                patch.object(release, "publish_merged"):
            release.release_all(None)
        continued.assert_called_once_with("HN05/shoal", "0.1.0", None)
        prepare.assert_not_called()
        keep_on_main.assert_called_once_with("0.1.0", "HN05/shoal", 8)
        merge.assert_called_once_with("HN05/shoal", 8)

    def test_a_left_release_branch_is_the_requested_or_lowest_newer_version(self):
        refs = "\n".join(["origin/release/v0.1.0", "origin/release/v0.1.3", "origin/release/v0.1.2",
                          "origin/release/vnext"])
        cases = {None: "0.1.2", "0.1.3": "0.1.3", "0.1.4": None, "0.1.0": None}
        for requested, expected in cases.items():
            with self.subTest(requested=requested), patch.object(release, "git", return_value=refs):
                self.assertEqual(release.left_release("0.1.1", requested), expected)
        with patch.object(release, "git", return_value="origin/release/v0.1.0"):
            self.assertIsNone(release.left_release("0.1.1", None))

    def test_open_pull_finds_only_the_branchs_pr_into_main(self):
        def pr(number, ref, repository="HN05/shoal", base="main"):
            return {"number": number, "base": {"ref": base},
                    "head": {"ref": ref, "repo": {"full_name": repository}}}

        pages = [[pr(1, "feature"), pr(2, "release/v0.1.2", "fork/shoal")],
                 [pr(3, "release/v0.1.2", base="other"), pr(4, "release/v0.1.2")], []]
        with patch.object(release, "api", side_effect=pages) as api:
            self.assertEqual(release.open_pull("HN05/shoal", "release/v0.1.2"), 4)
        api.assert_called_with("/repos/HN05/shoal/pulls?state=open&limit=50&page=2")
        with patch.object(release, "api", side_effect=pages[:1] + [[]]):
            self.assertIsNone(release.open_pull("HN05/shoal", "release/v0.1.2"))

    def test_merge_release_pr_pins_the_validated_commit(self):
        with patch.object(release, "git", return_value="a" * 40), \
                patch.object(release, "api", side_effect=[None, {"merged": True}]) as api:
            self.assertEqual(release.merge_release_pr("HN05/shoal", 7), {"merged": True})
        self.assertEqual(api.call_args_list, [
            call("/repos/HN05/shoal/pulls/7/merge", {
                "Do": "rebase", "head_commit_id": "a" * 40, "delete_branch_after_merge": True,
            }),
            call("/repos/HN05/shoal/pulls/7"),
        ])

    def test_merge_release_pr_retries_only_while_not_mergeable(self):
        def refusal(code):
            return HTTPError("url", code, "refused", {}, BytesIO())

        with patch.object(release, "git", return_value="a" * 40), \
                patch.object(release.time, "sleep") as sleep, \
                patch.object(release, "api",
                             side_effect=[refusal(405), None, {"merged": True}]) as api:
            self.assertEqual(release.merge_release_pr("HN05/shoal", 7), {"merged": True})
        self.assertEqual(api.call_count, 3)
        sleep.assert_called_once_with(2)
        with patch.object(release, "git", return_value="a" * 40), \
                patch.object(release.time, "sleep"), \
                patch.object(release, "api", side_effect=[refusal(409)]) as api, \
                self.assertRaises(HTTPError):
            release.merge_release_pr("HN05/shoal", 7)
        api.assert_called_once()
        with patch.object(release, "git", return_value="a" * 40), \
                patch.object(release.time, "sleep"), \
                patch.object(release, "api", side_effect=refusal(405)) as api, \
                self.assertRaises(HTTPError):
            release.merge_release_pr("HN05/shoal", 7)
        self.assertEqual(api.call_count, 30)

    def test_merge_waits_until_the_forge_shows_the_pushed_head(self):
        def pull(sha):
            return {"head": {"sha": sha}}

        with patch.object(release.time, "sleep") as sleep, \
                patch.object(release, "api", side_effect=[pull("o" * 40), pull("a" * 40)]) as api:
            release.await_pull_head("HN05/shoal", 7, "a" * 40)
        api.assert_called_with("/repos/HN05/shoal/pulls/7")
        sleep.assert_called_once_with(2)
        with patch.object(release.time, "sleep"), \
                patch.object(release, "api", return_value=pull("o" * 40)), \
                self.assertRaisesRegex(ValueError, "a" * 40):
            release.await_pull_head("HN05/shoal", 7, "a" * 40)

    def test_one_click_release_resumes_current_explicit_version(self):
        with patch.object(release, "versions", return_value="0.2.0"), \
                patch.object(release, "resume") as resume, \
                patch.object(release, "prepare") as prepare:
            release.release_all("0.2.0")
            resume.assert_called_once_with("0.2.0")
            prepare.assert_not_called()

    def test_resume_publishes_from_the_existing_tag_commit(self):
        def git(*args):
            responses = {
                ("status", "--porcelain"): "",
                ("tag", "--list", "v0.2.0"): "v0.2.0",
                ("rev-parse", "refs/tags/v0.2.0^{commit}"): "a" * 40,
                ("merge-base", "--is-ancestor", "a" * 40, "origin/main"): "",
                ("show", "a" * 40 + ":Cargo.toml"): self.manifest.replace("0.1.0", "0.2.0"),
                ("show", "a" * 40 + ":Cargo.lock"): self.lock.replace("0.1.0", "0.2.0"),
            }
            return responses[args]

        with patch.object(release, "git", side_effect=git), \
                patch.object(release, "run") as run, \
                patch.object(release, "publish") as publish:
            release.resume("0.2.0")
            run.assert_any_call("git", "checkout", "--detach", "a" * 40)
            publish.assert_called_once_with("0.2.0", False, merged_commit="a" * 40)

    def test_publish_merged_fetches_server_merge_before_checkout(self):
        sha = "a" * 40
        with patch.object(release, "merged_release", return_value=("0.2.0", sha)), \
                patch.object(release, "run") as run, \
                patch.object(release, "publish") as publish:
            release.publish_merged({}, "HN05/shoal", 7, "t" * 40)
        run.assert_has_calls([
            call("git", "fetch", "origin",
                 "+refs/heads/main:refs/remotes/origin/main", "--tags"),
            call("git", "checkout", "--detach", sha),
        ])
        publish.assert_called_once_with("0.2.0", False, merged_commit=sha, validated_tree="t" * 40)

    def test_publish_validates_only_a_tree_not_yet_validated(self):
        sha = "a" * 40

        def git(*args):
            responses = {
                ("status", "--porcelain"): "",
                ("merge-base", "--is-ancestor", sha, "origin/main"): "",
                ("rev-parse", "HEAD"): sha,
                ("show", sha + ":Cargo.toml"): self.manifest.replace("0.1.0", "0.2.0"),
                ("show", sha + ":Cargo.lock"): self.lock.replace("0.1.0", "0.2.0"),
                ("tag", "--list", "v0.2.0"): "",
                ("rev-parse", sha + "^{tree}"): "t" * 40,
            }
            return responses[args]

        for validated_tree, validations in (("t" * 40, 0), ("u" * 40, 1), (None, 1)):
            with self.subTest(validated_tree=validated_tree), \
                    patch.object(release, "git", side_effect=git), \
                    patch.object(release, "run"), \
                    patch.object(release, "create_release"), \
                    patch.object(release, "validate") as validate:
                release.publish("0.2.0", False, merged_commit=sha, validated_tree=validated_tree)
            self.assertEqual(validate.call_count, validations)

    def test_validation_skips_version_commits_to_the_commit_ci_tested(self):
        subjects = {"r" * 40: "chore: prepare release v0.2.0",
                    "q" * 40: "chore: prepare release v0.1.9", "m" * 40: "Fix the daemon"}
        parents = {"r" * 40: "q" * 40, "q" * 40: "m" * 40}

        def git(*args):
            if args[:3] == ("log", "-1", "--format=%s"):
                return subjects[args[3]]
            return parents[args[1].removesuffix("^")]

        with patch.object(release, "git", side_effect=git):
            self.assertEqual(release.tested_commit("r" * 40), "m" * 40)
            self.assertEqual(release.tested_commit("m" * 40), "m" * 40)

    def test_validation_accepts_only_a_version_bump_of_the_tested_commit(self):
        _, manifest, lock = release.bump(self.manifest, self.lock, "0.2.0", set())
        cases = {
            "bump": (manifest, lock, "Cargo.toml\nCargo.lock", True),
            "other file": (manifest, lock, "Cargo.toml\nCargo.lock\nsrc/main.rs", False),
            "other manifest change": (manifest + "\n[profile.dev]\ndebug = 0\n", lock,
                                      "Cargo.toml\nCargo.lock", False),
        }
        for case, (manifest_now, lock_now, changed, accepted) in cases.items():
            with self.subTest(case=case), tempfile.TemporaryDirectory() as root, \
                    patch.object(release, "ROOT", Path(root)), \
                    patch.object(release, "git", return_value=changed), \
                    patch.object(release, "run", side_effect=lambda *args, **_: {
                        "m" * 40 + ":Cargo.toml": self.manifest,
                        "m" * 40 + ":Cargo.lock": self.lock}[args[2]]):
                (Path(root) / "Cargo.toml").write_text(manifest_now)
                (Path(root) / "Cargo.lock").write_text(lock_now)
                if accepted:
                    release.check_only_versions_changed("m" * 40)
                else:
                    with self.assertRaisesRegex(ValueError, "m" * 40):
                        release.check_only_versions_changed("m" * 40)

    # Each required check by its job's name, with the gate, which is not required.
    CONTEXTS = {**{context.split()[2]: context for context in release.REQUIRED_CHECKS},
                "gate": "ci / gate (push)"}

    @classmethod
    def statuses(cls, **states):
        return {"statuses": [{"context": cls.CONTEXTS[name], "status": state}
                             for name, state in states.items()] or None}

    @classmethod
    def all_passed(cls):
        return {name: "success" for name in cls.CONTEXTS if name != "gate"}

    def test_validation_reads_main_ci_from_the_forge_and_checks_the_build(self):
        workflow = (release.ROOT / release.CI_WORKFLOW).read_text()
        with patch.dict(release.os.environ, {"RELEASE_REPOSITORY": "HN05/shoal"}), \
                patch.object(release, "tested_commit", return_value="m" * 40), \
                patch.object(release, "git", return_value=workflow) as git, \
                patch.object(release, "forge",
                             return_value=self.statuses(**self.all_passed())) as forge, \
                patch.object(release, "check_only_versions_changed") as versions_only, \
                patch.object(release, "run") as run:
            self.assertEqual(release.validate("r" * 40), "m" * 40)
        git.assert_called_once_with("show", f"{'m' * 40}:{release.CI_WORKFLOW}")
        forge.assert_called_once_with(f"/repos/HN05/shoal/commits/{'m' * 40}/status")
        versions_only.assert_called_once_with("m" * 40)
        self.assertEqual([c.args[1:3] for c in run.call_args_list],
                         [("fmt", "--all"), ("CARGO_BUILD_WARNINGS=deny", "cargo")])

    def test_the_current_workflow_posts_every_required_check(self):
        workflow = (release.ROOT / release.CI_WORKFLOW).read_text()
        self.assertEqual(release.required_checks(workflow), release.REQUIRED_CHECKS)

    def test_an_older_workflow_requires_only_the_checks_it_posts(self):
        workflow = (release.ROOT / release.CI_WORKFLOW).read_text()
        older = workflow.replace(f"      macos_checks: {release.check_label(self.CONTEXTS['macos'])}\n", "")
        self.assertNotEqual(older, workflow)
        self.assertEqual(release.required_checks(older),
                         tuple(check for check in release.REQUIRED_CHECKS if check != self.CONTEXTS["macos"]))
        with patch.object(release, "forge", return_value=self.statuses(rust="success", scripts="success",
                                                                       crates="success")):
            release.await_passed_ci("m" * 40, release.required_checks(older))

    def test_ci_status_waits_while_a_check_is_pending_or_not_posted(self):
        with patch.object(release, "forge", side_effect=[
                    self.statuses(),
                    self.statuses(rust="pending", gate="success"),
                    self.statuses(**self.all_passed(), gate="success")]) as forge, \
                patch.object(release.time, "sleep") as sleep:
            release.await_passed_ci("m" * 40, release.REQUIRED_CHECKS)
        self.assertEqual(forge.call_count, 3)
        self.assertEqual(sleep.call_count, 2)

    def test_ci_status_refuses_a_failed_check_without_waiting(self):
        with patch.object(release, "forge",
                          return_value=self.statuses(rust="pending", crates="failure")), \
                patch.object(release.time, "sleep") as sleep, \
                self.assertRaises(ValueError) as refused:
            release.await_passed_ci("m" * 40, release.REQUIRED_CHECKS)
        self.assertIn("m" * 40, str(refused.exception))
        self.assertIn(f"{self.CONTEXTS['crates']} is failure", str(refused.exception))
        sleep.assert_not_called()

    def test_forge_reads_through_shoal_without_the_workflow_token(self):
        with patch.dict(release.os.environ, {"RELEASE_AUTOMATION_TOKEN": ""}), \
                patch.object(release, "run", return_value='{"statuses": []}') as run:
            self.assertEqual(release.forge("/repos/HN05/shoal/commits/m/status"), {"statuses": []})
        run.assert_called_once_with("shoal", "forge", "api", "repos/HN05/shoal/commits/m/status",
                                    "--json", capture=True)

    def test_resume_refuses_a_dirty_checkout_before_fetching(self):
        with patch.object(release, "git", return_value="dirty"), \
                patch.object(release, "run") as run, self.assertRaisesRegex(
                    ValueError, "clean checkout"):
            release.resume("0.2.0")
        run.assert_not_called()

    def test_resume_without_a_tag_publishes_mains_version_commit(self):
        log = "\n".join([f"{'n' * 40} Fix the daemon",
                         f"{'v' * 40} chore: prepare release v0.2.0",
                         f"{'p' * 40} chore: prepare release v0.1.9"])

        def git(*args):
            return {("status", "--porcelain"): "", ("tag", "--list", "v0.2.0"): "",
                    ("log", "--first-parent", "--format=%H %s", "origin/main"): log}[args]

        with patch.object(release, "git", side_effect=git), \
                patch.object(release, "run") as run, \
                patch.object(release, "publish") as publish:
            release.resume("0.2.0")
            run.assert_any_call("git", "checkout", "--detach", "v" * 40)
            publish.assert_called_once_with("0.2.0", False, merged_commit="v" * 40)

    def test_resume_requires_a_tag_or_version_commit(self):
        def git(*args):
            return {("status", "--porcelain"): "", ("tag", "--list", "v0.2.0"): "",
                    ("log", "--first-parent", "--format=%H %s", "origin/main"):
                        f"{'p' * 40} chore: prepare release v0.2.01"}[args]

        with patch.object(release, "git", side_effect=git), \
                patch.object(release, "run"), self.assertRaisesRegex(ValueError, "0.2.0"):
            release.resume("0.2.0")

    def test_ci_publishes_with_repository_api_without_cli_login(self):
        with patch.dict(release.os.environ, {"RELEASE_AUTOMATION_TOKEN": "test-token",
                                             "RELEASE_REPOSITORY": "HN05/shoal"}), \
                patch.object(release, "api") as api, patch.object(release, "run") as run, \
                patch.object(release.release_notes, "generate", return_value="Changelog") as notes:
            missing = HTTPError("url", 404, "missing", {}, None)
            self.addCleanup(missing.close)
            api.side_effect = [missing, None, []]
            release.create_release("0.2.0")
            run.assert_not_called()
            self.assertEqual(api.call_args_list[0].args,
                             ("/repos/HN05/shoal/releases/tags/v0.2.0",))
            self.assertEqual(api.call_args_list[0].kwargs, {"authenticated": False})
            endpoint, payload = api.call_args_list[1].args
            self.assertEqual(endpoint, "/repos/HN05/shoal/releases")
            self.assertEqual(payload["tag_name"], "v0.2.0")
            self.assertFalse(payload["draft"])
            self.assertFalse(payload["prerelease"])
            self.assertEqual(payload["body"], "Changelog")
            self.assertEqual(notes.call_args.args[0], "v0.2.0")
            self.assertEqual(notes.call_args.args[4], "HN05/shoal")
            notes.call_args.args[2]("/releases?limit=50&page=1")
            self.assertEqual(api.call_args.args, ("/repos/HN05/shoal/releases?limit=50&page=1",))
            self.assertEqual(api.call_args.kwargs, {"authenticated": False})

    def test_existing_forgejo_release_is_reused_with_or_without_ci_token(self):
        for token in ("test-token", ""):
            with self.subTest(token=bool(token)), \
                    patch.dict(release.os.environ, {"RELEASE_AUTOMATION_TOKEN": token,
                                                    "RELEASE_REPOSITORY": "HN05/shoal"}), \
                    patch.object(release, "api",
                                 return_value={"tag_name": "v0.2.0"}) as api, \
                    patch.object(release, "run") as run, \
                    patch.object(release.release_notes, "generate") as notes:
                release.create_release("0.2.0")
                api.assert_called_once_with("/repos/HN05/shoal/releases/tags/v0.2.0",
                                            authenticated=False)
                run.assert_not_called()
                notes.assert_not_called()

    def test_http_errors_include_the_forge_message(self):
        error = HTTPError("url", 403, "Forbidden", {},
                          BytesIO(b'{"message":"token scope denied"}'))
        self.assertEqual(release.http_error_message(error),
                         "HTTP 403 Forbidden: token scope denied")

    def test_public_api_reads_omit_the_release_token(self):
        response = MagicMock()
        response.__enter__.return_value.read.return_value = b"[]"
        with patch.dict(release.os.environ, {"RELEASE_AUTOMATION_TOKEN": "secret"}), \
                patch.object(release, "urlopen", return_value=response) as urlopen:
            self.assertEqual(release.api("/public", authenticated=False), [])
        request = urlopen.call_args.args[0]
        self.assertIsNone(request.get_header("Authorization"))


def command(*args, cwd=None):
    return subprocess.check_output(args, cwd=cwd, text=True, stderr=subprocess.DEVNULL).strip()


def clone(root):
    """A bare remote under *root* whose main holds the test manifests, and a checkout of it."""
    remote, checkout = root / "remote.git", root / "checkout"
    command("git", "init", "--bare", "--initial-branch=main", str(remote))
    command("git", "clone", str(remote), str(checkout))
    command("git", "config", "user.name", "Test", cwd=checkout)
    command("git", "config", "user.email", "test@example.invalid", cwd=checkout)
    command("git", "config", "core.hooksPath", "/dev/null", cwd=checkout)
    (checkout / "Cargo.toml").write_text(ReleaseTests.manifest)
    (checkout / "Cargo.lock").write_text(ReleaseTests.lock)
    command("git", "add", ".", cwd=checkout)
    command("git", "commit", "-m", "Initial", cwd=checkout)
    command("git", "push", "origin", "main", cwd=checkout)
    return remote, checkout


class ReleaseIntegrationTests(unittest.TestCase):
    def test_a_version_commit_follows_main_until_main_stays(self):
        with tempfile.TemporaryDirectory() as temporary, \
                patch.dict(release.os.environ, isolated_git.environment(temporary), clear=True):
            remote, checkout = clone(Path(temporary))
            other = Path(temporary) / "other"
            command("git", "clone", str(remote), str(other))
            with patch.object(release, "ROOT", checkout), \
                    patch.object(release, "validate") as validate:
                command("git", "switch", "-c", "release/v0.1.1", cwd=checkout)
                release.commit_version("0.1.1")
                command("git", "push", "-u", "origin", "release/v0.1.1", cwd=checkout)
                # Main moves on twice while the version commit validates.
                moves = []

                def move_main(*_args):
                    if len(moves) < 2:
                        command("git", "-c", "user.name=Other", "-c", "user.email=o@example.invalid",
                                "commit", "--allow-empty", "-m", f"Move {len(moves)}", cwd=other)
                        command("git", "push", "origin", "main", cwd=other)
                        moves.append(command("git", "rev-parse", "HEAD", cwd=other))

                move_main()
                validate.side_effect = move_main
                heads = []
                with patch.object(release, "await_pull_head",
                                  side_effect=lambda *args: heads.append(args)):
                    release.keep_on_main("0.1.1", "HN05/shoal", 7)
            head = command("git", "rev-parse", "HEAD", cwd=checkout)
            self.assertEqual(command("git", "rev-parse", "HEAD^", cwd=checkout), moves[-1])
            self.assertEqual(command("git", "rev-parse", "release/v0.1.1", cwd=remote), head)
            self.assertEqual(command("git", "log", "-1", "--format=%s", cwd=checkout),
                             "chore: prepare release v0.1.1")
            self.assertEqual(release.versions((checkout / "Cargo.toml").read_text(),
                                              (checkout / "Cargo.lock").read_text()), "0.1.1")
            # Once for the first commit, then once per rebuild on a moved main.
            self.assertEqual(validate.call_count, 3)
            self.assertEqual(heads[-1], ("HN05/shoal", 7, head))
            self.assertEqual(len(heads), 2)

    def continue_left_branch(self, temporary, open_pr, main_moves=False):
        """Leave release/v0.1.1 on the remote as a stopped run does, then continue it.

        Return the PR number, the open_release_pr and validate mocks, the left
        commit and the main commit it was built on."""
        _, checkout = clone(Path(temporary))
        initial = command("git", "rev-parse", "HEAD", cwd=checkout)
        with patch.object(release, "ROOT", checkout), \
                patch.object(release, "validate") as validate:
            command("git", "switch", "-c", "release/v0.1.1", cwd=checkout)
            release.commit_version("0.1.1")
            command("git", "push", "origin", "release/v0.1.1", cwd=checkout)
            left = command("git", "rev-parse", "HEAD", cwd=checkout)
            command("git", "switch", "--detach", "main", cwd=checkout)
            command("git", "branch", "-D", "release/v0.1.1", cwd=checkout)
            if main_moves:
                command("git", "commit", "--allow-empty", "-m", "Move", cwd=checkout)
                command("git", "push", "origin", "HEAD:main", cwd=checkout)
            validate.reset_mock()
            with patch.object(release, "open_pull", return_value=open_pr), \
                    patch.object(release, "open_release_pr",
                                 return_value={"number": 9}) as opened:
                number = release.continue_release("HN05/shoal", "0.1.0", None)
        self.assertEqual(command("git", "rev-parse", "HEAD", cwd=checkout), left)
        self.assertEqual(command("git", "branch", "--show-current", cwd=checkout), "release/v0.1.1")
        return number, opened, validate, left, initial

    def test_a_release_continues_the_branch_a_stopped_run_left(self):
        with tempfile.TemporaryDirectory() as temporary, \
                patch.dict(release.os.environ, isolated_git.environment(temporary), clear=True):
            number, opened, validate, left, _ = self.continue_left_branch(temporary, 8)
        self.assertEqual(number, 8)
        opened.assert_not_called()
        validate.assert_called_once_with(left)

    def test_a_continued_branch_without_a_pr_gets_one(self):
        with tempfile.TemporaryDirectory() as temporary, \
                patch.dict(release.os.environ, isolated_git.environment(temporary), clear=True):
            number, opened, _, _, initial = self.continue_left_branch(temporary, None)
        self.assertEqual(number, 9)
        opened.assert_called_once_with("HN05/shoal", "0.1.1", initial)

    def test_a_continued_branch_on_a_moved_main_waits_for_its_rebuild_to_validate(self):
        with tempfile.TemporaryDirectory() as temporary, \
                patch.dict(release.os.environ, isolated_git.environment(temporary), clear=True):
            number, _, validate, _, _ = self.continue_left_branch(temporary, 8, main_moves=True)
        self.assertEqual(number, 8)
        validate.assert_not_called()

    def test_prepare_and_publish_use_separate_reviewed_commits(self):
        with tempfile.TemporaryDirectory() as temporary, \
                patch.dict(release.os.environ, isolated_git.environment(temporary), clear=True):
            remote, checkout = clone(Path(temporary))
            actual_run = release.run
            forge_calls = []

            def run(*args, **kwargs):
                if args[0] == "shoal":
                    forge_calls.append((args[1:4], json.loads(kwargs["input"])))
                    return "{}"
                return actual_run(*args, **kwargs)

            def api(path, **_kwargs):
                if "/releases/tags/" in path:
                    raise HTTPError(path, 404, "missing", {}, None)
                return []

            with patch.object(release, "ROOT", checkout), patch.object(release, "run", run), \
                    patch.dict(release.os.environ, {"RELEASE_AUTOMATION_TOKEN": ""}), \
                    patch.object(release, "validate") as validate, \
                    patch.object(release, "api", side_effect=api):
                release.prepare(None, False)
                self.assertEqual(command("git", "branch", "--show-current", cwd=checkout), "release/v0.1.1")
                self.assertIn((("forge", "api", "repos/HN05/shoal/pulls"),
                               {"title": "Release v0.1.1", "base": "main",
                                "head": "release/v0.1.1", "body": ANY}), forge_calls)
                self.assertEqual(validate.call_count, 1)
                with self.assertRaises(ValueError):
                    release.publish("0.1.1", False)
                # Simulate the separately approved merge of the release PR.
                command("git", "switch", "main", cwd=checkout)
                command("git", "merge", "--ff-only", "release/v0.1.1", cwd=checkout)
                command("git", "push", "origin", "main", cwd=checkout)
                release.publish("0.1.1", False)
                self.assertEqual(forge_calls[-1][0], ("forge", "api", "repos/HN05/shoal/releases"))
                self.assertEqual(forge_calls[-1][1]["tag_name"], "v0.1.1")
                self.assertEqual(command("git", "rev-parse", "v0.1.1^{commit}", cwd=remote),
                                 command("git", "rev-parse", "main", cwd=remote))
                self.assertEqual(validate.call_count, 2)


if __name__ == "__main__":
    unittest.main()
