"""The order and markers in which the spec checks print each spec's result.
A `==> <spec>` line starts each spec's output, and the failed specs come
last, so the failure issue that failure-report.sh writes quotes the last
failed spec's output."""


def report(results):
    """The text of *results*, a {spec: (passed, output)} map."""
    ordered = sorted(results.items(), key=lambda result: not result[1][0])
    return "\n".join(f"==> {spec}\n{output}" for spec, (_, output) in ordered)
