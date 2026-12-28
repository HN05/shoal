"""Each check that .shoal.toml's [ci.attest] names is a job of ci.yml. Where
an agent's run attested the PR's head, the gate sends the job to
ATTESTED_RUNNER, where its steps skip. A step left unguarded there would
run without the job's workspace."""
import re
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = (ROOT / ".forgejo/workflows/ci.yml").read_text()
ATTESTATION = "uses: https://git.henriknordvik.com/HN05/shoal/actions/attested@main"


def config():
    with open(ROOT / ".shoal.toml", "rb") as file:
        return tomllib.load(file)


def job(name):
    """The text of the job whose key is *name*, up to the next job."""
    return re.search(rf"^  {name}:\n(.*?)(?=^  [\w-]+:\n|\Z)", WORKFLOW, re.M | re.S)[1]


def steps(text):
    """The steps of the job *text*, each as its text."""
    listed = text[text.index("\n    steps:\n"):]
    return re.split(r"\n(?=      - )", listed)[1:]


def output(check):
    return f"{check.replace('-', '_')}_runner"


class AttestedChecksTests(unittest.TestCase):
    def test_each_attesting_command_is_configured(self):
        commands = config()["commands"]
        for command in config()["ci"]["attest"]:
            with self.subTest(command=command):
                self.assertIn(command, commands)

    def test_the_gate_looks_for_each_attestation_only_on_a_pull_request(self):
        gate = job("gate")
        lookups = {re.search(r"check: ([\w-]+)", step)[1]: step
                   for step in steps(gate) if ATTESTATION in step}
        self.assertEqual(set(lookups), set(config()["ci"]["attest"].values()))
        for check, step in lookups.items():
            with self.subTest(check=check):
                self.assertIn("if: github.event_name == 'pull_request'", step)
                self.assertIn("continue-on-error: true", step)
                step_id = re.search(r"id: (\w+)", step)[1]
                skip = f"steps.{step_id}.outputs.attested == 'true'"
                if check == "musl-tests":
                    skip = f"({skip} || steps.musl.outputs.empty == 'true')"
                self.assertIn(f"{output(check)}: ${{{{ {skip} && env.ATTESTED_RUNNER || 'shoal' }}}}", gate)

    def test_each_attested_job_runs_where_the_gate_sends_it(self):
        for check in config()["ci"]["attest"].values():
            with self.subTest(check=check):
                text = job(check)
                runs_on = re.search(r"\n    runs-on:((?: .*)?(?:\n      - .*)*)", text)[1]
                self.assertIn(f"${{{{ needs.gate.outputs.{output(check)} || 'shoal' }}}}", runs_on)

    def test_only_a_shoal_runner_runs_an_attested_jobs_steps(self):
        for check in config()["ci"]["attest"].values():
            with self.subTest(check=check):
                guards = [re.search(r"\n        if: (.*)", step) for step in steps(job(check))]
                self.assertEqual([guard and guard[1] for guard in guards],
                                 [f"needs.gate.outputs.{output(check)} == env.ATTESTED_RUNNER"]
                                 + [f"needs.gate.outputs.{output(check)} != env.ATTESTED_RUNNER"]
                                 * (len(guards) - 1))


if __name__ == "__main__":
    unittest.main()
