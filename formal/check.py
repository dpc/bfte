"""Run with python3 formal/check.py. Preserve inputs, logs and TLC JSON in /tmp."""

import json
import os
import re
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent


def output(*args):
    return subprocess.check_output(args, cwd=HERE, text=True).strip()


def revision():
    if tested := os.getenv("SELFCI_TESTED_COMMIT_ID"):
        return tested
    if (HERE.parent / ".jj").exists():
        return output("jj", "log", "-r", "@", "--no-graph", "-T", "commit_id")
    return output("git", "rev-parse", "HEAD")


class Runner:
    def __init__(self):
        self.root = Path(tempfile.mkdtemp(prefix="bfte-tlc-"))
        print("Artifacts:", self.root, flush=True)
        jre, jar = output(
            "nix", "build", "--impure", "--no-link", "--print-out-paths",
            "-f", "tools.nix", "java", "jar",
        ).splitlines()
        self.java = f"{jre}/bin/java"
        self.jar = jar
        rev = revision()
        metadata = f"{rev}\n{output(self.java, '--version')}\n{jar}\n"
        print(metadata, end="")
        (self.root / "version").write_text(metadata)

    def check(self, case, module, config, *, expected=None, timeout=90):
        work = self.root / case
        work.mkdir()
        for source in HERE.glob("*.tla"):
            shutil.copy(source, work)
        (work / "run.cfg").write_text(config)
        print(f"{case} ({module}): {' '.join(config.split())}", flush=True)
        command = [
            self.java, "-XX:+UseParallelGC", "-Xmx1g", "-jar", self.jar,
            "-workers", "1", "-fp", "0", "-seed", "1", "-config", "run.cfg",
            "-dumpTrace", "json", "trace.json", module,
        ]
        start = time.monotonic()
        log = work / "tlc.log"
        with log.open("w") as stream:
            result = subprocess.run(
                command, cwd=work, stdout=stream, stderr=subprocess.STDOUT, timeout=timeout
            )
        text = log.read_text()
        errors = re.findall("^Error: (.*)$", text, re.M)
        counts = re.search(
            r"^(\d+) states generated, (\d+) distinct states found, (\d+) states left on queue\.",
            text, re.M,
        )
        depth = re.search(r"depth of the complete state graph search is (\d+)", text)
        if not counts or not depth or "\nFinished in " not in text:
            raise RuntimeError(f"incomplete TLC run: {log}")
        trace = work / "trace.json"
        if expected is None:
            if (result.returncode or errors or counts[3] != "0" or trace.exists()
                    or "Model checking completed. No error has been found." not in text):
                raise RuntimeError(f"not exhausted cleanly: {log}")
            states = []
        else:
            if result.returncode != 12 or errors != [
                f"Invariant {expected} is violated.", "The behavior up to this point is:"
            ]:
                raise RuntimeError(f"expected only {expected}, got {errors}: {log}")
            data = json.loads(trace.read_text())["counterexample"]
            states = [s for _, s in data["state"]]
            if len(states) < 2 or len(data["action"]) != len(states) - 1:
                raise RuntimeError(f"incomplete trace: {trace}")
        elapsed = time.monotonic() - start
        print(f"{case}: {expected or 'exhausted'}, {counts[1]} generated, {counts[2]} distinct, "
              f"depth {depth[1]}, {elapsed:.2f}s", flush=True)
        return states


def witness(name, states):
    last = states[-1]
    peers = last["db"].values()
    if name == "DummyExclusion":
        return any(1 in p["auth"] and 1 in p["dummy"] for p in peers)
    if name == "NoMixed":
        return any(1 in p["dummy"] and {"X1", "Y1"}.intersection(p["signed"]) for p in peers)
    if name == "NoSplit":
        return {"X1", "Y1"} <= set().union(*(p["proposals"] for p in peers))
    if name == "NoFinal":
        return any(p["certs"] and p["output"] in (["G0"], ["G0", "X1"], ["G0", "Y1"])
                   for p in peers)
    receiver = {s["pc"]: s["db"]["3"] for s in states}
    before = receiver[25]
    after = receiver[26 if name == "CertifiedOutput" else 27]
    parent, child = ("X1", "X2") if last["scenario"] == "history-X" else ("Y1", "Y2")
    if not (before["output"] == ["G0"] and before["archive"] == ["G0"]
            and before["certs"] == [2]
            and {i for i, b in after["proofs"] if b == child} == {0, 1, 2}):
        return False
    if name == "CertifiedOutput":
        return after["output"] == ["G0", child] and parent not in after["archive"]
    if (before != receiver[26] or after["output"] != ["G0", parent, child]
            or after["auth"] != [1]):
        return False
    if name == "NoReplay":
        return (receiver[27] == receiver[28] == receiver[29]
                and receiver[31]["processed"] == 3)
    return name == "NoInstall"


def main():
    runner = Runner()
    tiny = (HERE / "Tiny.cfg").read_text()
    bootstrap = (HERE / "Bootstrap.cfg").read_text()
    runner.check("tiny", "Tiny", tiny)
    runner.check("bootstrap", "Tiny", bootstrap)
    cases = {
        "after-dummy": (
            "TinyMutants", tiny + "CONSTANT AuthNotTimedOut <- AllowAuthAfterDummy\n",
            "DummyExclusion",
        ),
        "missing-parent": (
            "TinyMutants", tiny + "CONSTANT Available <- AllowMissingParent\n",
            "CertifiedOutput",
        ),
        "genesis": ("Tiny", bootstrap + "  NoFinal\n", "NoFinal"),
    }
    for name in ("NoMixed", "NoSplit", "NoFinal", "NoInstall", "NoReplay"):
        cases[name] = ("Tiny", tiny + f"  {name}\n", name)
    for case, (module, config, invariant) in cases.items():
        states = runner.check(case, module, config, expected=invariant)
        if not witness(invariant, states):
            raise RuntimeError(f"{case}: missing concrete witness for {invariant}")


if __name__ == "__main__":
    main()
