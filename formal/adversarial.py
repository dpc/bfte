"""One-way core replay: python3 -B formal/adversarial.py from the repo root.

Unlike fork.py these are unanchored Rust schedules (D=3, horizon=32).
Local proposals, votes and nonempty signing callbacks include release;
an empty callback batch requires no enabled signing. Only API effects are
recorded: no claims about driver timers, packets not delivered, staged reads
or crash atomicity. Xr identifies the sole concrete real header at r,
including its opaque payload commitment. Each view covers only the affected
honest peer after auto-ack. Private authorizations and vote tables are
model state, not Rust observations. Reopen means closing the disk DB.
"""

import json
import os
import subprocess

from check import HERE, Runner, output


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def witness(case, trace, last):
    events = [row["event"] for row in trace["events"]]
    actions = [e["action"] for e in events]
    peers = last["db"].values()
    require(last["pc"] == len(events) and last["phase"] == "api", "short replay")
    if case.startswith("timeout"):
        require(actions.count("reopen") >= 3, "missing restarts")
        if case == "timeout-6":
            require(actions.count("install") == 1 and actions.count("certificate") == 1
                    and any(e["result"] == "WrongParent" for e in events), "missing recovery")
            rounds = [1, 2, 4, 5, 6, 7, 8]
        else:
            require(actions.count("certificate") == 2 and actions.count("pull") == 1
                    and (actions.index("certificate") < actions.index("pull"))
                    == (int(case[-1]) < 3), "wrong duplicate or delivery order")
            rounds = [1, 2, 3, 4]
        require(all(s["output"] == [f"X{r}" for r in rounds] for s in peers),
                "missing reliable continuation")
        return

    if case == "catch-up":
        pulls = [e for e in events if e["action"] == "pull"][-2:]
        require([e["block"] for e in pulls] == ["X30", "X31"]
                and pulls[0]["dst"] == pulls[1]["dst"]
                and all(s["output"] == [f"X{r}" for r in range(33)]
                        and s["processed"] == 33 for s in peers), "no unlocked recovery")
        return

    chain = [] if case == "dummy" else [f"X{r}" for r in range(32)]
    require([e["dst"] for e in events if e["result"] == "UnauthenticatedRound"] == [0, 1, 2]
            and all(s["round"] == 32 and s["processed"] == 0 and s["chain"] == chain
                    and not s["output"] and not s["certs"] for s in peers),
            "wrong horizon")
    for r in range(32):
        locked = {int(p) for p, s in last["db"].items() if r in s["dummy"]}
        signers = {p for p, b in last["released"] if b == f"F{r}"}
        require(len(locked) == (3 if case == "dummy" else 1)
                and signers == {0, 1, 2} - locked, f"wrong support at {r}")


def replay(runner, case, expected="NoComplete"):
    path = runner.root / f"{case}.json"
    config = (HERE / "Adversarial.cfg").read_text() + f'CONSTANT TraceFile = "{path}"\n'
    return runner.check(case, "Adversarial", config, expected=expected)[-1]


def main():
    runner = Runner()
    revision = (runner.root / "version").read_text().splitlines()[0]
    with (runner.root / "version").open("a") as version:
        for tool in ("rustc", "cargo"):
            print(output(tool, "--version"), file=version)
    with (runner.root / "rust.log").open("w") as log:
        subprocess.run(
            ["cargo", "test", "--locked", "-p", "bfte-consensus-tests", "--test", "adversarial"],
            env=dict(os.environ, BFTE_ADVERSARIAL_DIR=str(runner.root),
                     BFTE_TRACE_REVISION=revision),
            cwd=HERE.parent, stdout=log, stderr=subprocess.STDOUT, timeout=180, check=True,
        )
    for case in [*(f"timeout-{i}" for i in range(7)), "dummy", "locked", "catch-up"]:
        trace = json.loads((runner.root / f"{case}.json").read_text())
        header = trace["header"]
        require(header["schema"] == "adversarial-1" and header["case"] == case
                and header["revision"] == revision and header["faulty"] == [3]
                and header["bounds"] == {"max_round": 33, "horizon": 32}
                and header["leaders"][:8] == [3, 1, 1, 0, 3, 2, 2, 3], "unexpected header")
        witness(case, trace, replay(runner, case))

    bad = json.loads((runner.root / "timeout-6.json").read_text())
    install, = (r for r in bad["events"] if r["event"]["action"] == "install")
    install["observations"]["processed"] = 0
    (runner.root / "bad-frontier.json").write_text(json.dumps(bad))
    mismatch = replay(runner, "bad-frontier", "Matches")
    require(mismatch["pc"] == install["event"]["step"], "wrong mismatch")


if __name__ == "__main__":
    main()
