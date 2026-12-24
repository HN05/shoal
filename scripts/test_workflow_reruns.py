"""Rerunning any job of a workflow reruns every job that needs it."""

from dataclasses import dataclass
import math
from pathlib import Path
import re
import textwrap
import unittest

WORKFLOWS = Path(__file__).resolve().parents[1] / ".forgejo/workflows"

JOB = re.compile(r"([\w-]+):")
JOB_KEY = re.compile(r"    ([\w-]+):(.*)")
MATRIX = re.compile(r"      matrix:(.*)")
MATRIX_KEY = re.compile(r"        ([\w-]+):(.*)")
COMMENT = re.compile(r"(?:^|\s+)#.*")
EXPRESSION = re.compile(r"\$\{\{.*?\}\}")


@dataclass(frozen=True)
class Job:
    name: str
    needs: tuple
    instances: int


def indent(line):
    return len(line) - len(line.lstrip(" "))


def content(line):
    """A line without its comment and surrounding blanks."""
    return COMMENT.sub("", line).strip()


def items(value, following, depth):
    """A YAML list given inline or as the block items at `depth` that follow.
    Refuses a list in any other form."""
    value = content(value)
    if value.startswith("["):
        if not value.endswith("]"):
            raise ValueError(f"cannot read the list {value}")
        inner = EXPRESSION.sub("x", value[1:-1])
        return [item.strip().strip("'\"") for item in inner.split(",") if item.strip()]
    if value:
        return [value.strip("'\"")]
    block = []
    for line in following:
        if not content(line):
            continue
        if indent(line) < depth or (indent(line) == depth and not line.strip().startswith("- ")):
            break
        if indent(line) == depth:
            block.append(content(line)[2:].strip("'\""))
    if not block:
        raise ValueError(f"cannot read the list after {following[:1]}")
    return block


def nested(lines, depth):
    """The lines nested deeper than `depth`, up to the next one that is not."""
    end = next((index for index, line in enumerate(lines)
                if content(line) and indent(line) <= depth), len(lines))
    return lines[:end]


def matrix_size(lines):
    """How many jobs a matrix expands to."""
    keys = {}
    for index, line in enumerate(lines):
        if not content(line) or indent(line) > 8:
            continue
        match = MATRIX_KEY.fullmatch(line)
        if not match:
            raise ValueError(f"cannot read the matrix line {line}")
        keys[match[1]] = len(items(match[2], lines[index + 1:], 10))
    if not keys or "exclude" in keys or ("include" in keys and len(keys) > 1):
        raise ValueError(f"cannot count the jobs of the matrix {lines}")
    return keys.get("include") or math.prod(keys.values())


def strategy_size(lines):
    """How many jobs a job's `strategy` block expands it to."""
    size = 1
    for index, line in enumerate(lines):
        if not content(line) or indent(line) > 6:
            continue
        if line.strip().startswith("matrix"):
            match = MATRIX.fullmatch(line)
            if not match or content(match[1]):
                raise ValueError(f"cannot read the matrix {line}")
            size = matrix_size(nested(lines[index + 1:], 6))
    return size


def jobs(text):
    """A workflow's jobs, in declaration order. Refuses a workflow whose
    jobs, needs or matrices it cannot read."""
    lines = text.splitlines()
    lines = nested(lines[lines.index("jobs:") + 1:], 0)
    starts = []
    for index, line in enumerate(lines):
        if content(line) and indent(line) <= 2:
            if indent(line) != 2 or not JOB.fullmatch(content(line)):
                raise ValueError(f"cannot read the job {line}")
            starts.append(index)
    if not starts:
        raise ValueError("found no jobs at two spaces")
    found = []
    for start, stop in zip(starts, starts[1:] + [len(lines)]):
        block = lines[start + 1:stop]
        needs, instances = (), 1
        for index, line in enumerate(block):
            if not content(line) or indent(line) > 4:
                continue
            match = JOB_KEY.fullmatch(line)
            if not match:
                raise ValueError(f"cannot read the job key {line}")
            if match[1] == "needs":
                needs = tuple(items(match[2], block[index + 1:], 6))
            elif match[1] == "strategy":
                if content(match[2]):
                    raise ValueError(f"cannot read the strategy {line}")
                instances = strategy_size(nested(block[index + 1:], 4))
        found.append(Job(JOB.fullmatch(content(lines[start]))[1], needs, instances))
    return found


def forgejo_rerun(instances, start):
    """The jobs Forgejo reruns with instances[start], as `GetAllRerunJobs` in
    Forgejo's services/actions/rerun.go picks them at v17.0.1: one pass in
    declaration order, skipping a job whose name it already chose."""
    chosen, names = {start}, {instances[start].name}
    for index, job in enumerate(instances):
        if job.name not in names and names.intersection(job.needs):
            chosen.add(index)
            names.add(job.name)
    return chosen


def missed_reruns(text):
    """For each job whose rerun leaves a job that needs it alone, the job and
    the jobs left alone."""
    declared = jobs(text)
    instances = [job for job in declared for _ in range(job.instances)]
    missed = []
    for start, job in enumerate(instances):
        needing = {job.name}
        while grown := {other.name for other in declared
                        if needing.intersection(other.needs)} - needing:
            needing |= grown
        wanted = {index for index, other in enumerate(instances)
                  if other.name in needing - {job.name}} | {start}
        if left := wanted - forgejo_rerun(instances, start):
            missed.append((job.name, sorted({instances[index].name for index in left})))
    return missed


def workflow(body):
    return "on: push\njobs:\n" + textwrap.indent(textwrap.dedent(body), "  ")


class Workflows(unittest.TestCase):
    def test_a_rerun_reaches_every_job_that_needs_it(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            with self.subTest(workflow=path.name):
                self.assertEqual(missed_reruns(path.read_text()), [])


class MissedReruns(unittest.TestCase):
    def test_a_job_declared_before_a_job_it_needs_is_missed(self):
        text = workflow("""
            build:
              runs-on: docker
            tap:
              needs: release
              runs-on: docker
            release:
              needs: build
              runs-on: docker
        """)
        self.assertEqual(missed_reruns(text), [("build", ["tap"])])

    def test_only_the_first_job_of_a_matrix_that_needs_the_rerun_one_reruns(self):
        text = workflow("""
            release:
              runs-on: docker
            tap:
              needs: release
              strategy:
                fail-fast: false
                matrix:
                  include:
                    - tap: forgejo
                    - tap: github
              runs-on: docker
        """)
        self.assertEqual(missed_reruns(text), [("release", ["tap"])])

    def test_a_matrix_of_one_job_reruns(self):
        text = workflow("""
            gate:
              runs-on: docker
            rust:
              needs: gate
              strategy:
                matrix:
                  checks: ["${{ needs.gate.outputs.checks }}"]
              runs-on: docker
        """)
        self.assertEqual(missed_reruns(text), [])

    def test_a_dependent_of_a_dependent_reruns(self):
        text = workflow("""
            publish:
              runs-on: docker
            build:
              needs:
                - publish
              runs-on: docker
            sums:
              needs: build
              runs-on: docker
        """)
        self.assertEqual(missed_reruns(text), [])

    def test_rerunning_one_job_of_a_matrix_leaves_its_siblings(self):
        text = workflow("""
            build:
              strategy:
                matrix:
                  os: [linux, macos]
              runs-on: docker
        """)
        self.assertEqual(missed_reruns(text), [])


class Parse(unittest.TestCase):
    def test_reads_names_needs_and_matrix_sizes(self):
        text = workflow("""
            gate:
              runs-on: docker
            build:
              needs: [gate]
              strategy:
                matrix:
                  os: [linux, macos]
                  arch:
                    - x86_64
                    - arm64
              runs-on: docker
        """) + "\nenv:\n  A: b\n"
        self.assertEqual(jobs(text), [Job("gate", (), 1), Job("build", ("gate",), 4)])

    def test_reads_needs_beside_a_comment(self):
        text = workflow("""
            build:
              runs-on: docker
            sums:
              needs: build  # The binaries
              runs-on: docker
        """)
        self.assertEqual(jobs(text)[1].needs, ("build",))

    def test_refuses_forms_it_cannot_read(self):
        unreadable = {
            "a list over several lines": """
                build:
                  needs: [
                    gate,
                  ]
            """,
            "a list at the key's indentation": """
                build:
                  needs:
                  - gate
            """,
            "an inline strategy": """
                build:
                  strategy: {matrix: {tap: [a, b]}}
            """,
            "a matrix from an expression": """
                build:
                  strategy:
                    matrix: ${{ fromJSON(needs.gate.outputs.matrix) }}
            """,
        }
        for form, body in unreadable.items():
            with self.subTest(form), self.assertRaises(ValueError):
                jobs(workflow(body))

    def test_refuses_jobs_at_four_spaces(self):
        with self.assertRaises(ValueError):
            jobs("on: push\njobs:\n    build:\n      needs: gate\n")

if __name__ == "__main__":
    unittest.main()
