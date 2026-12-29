"""Check fork reachability, closure and bidirectional replay. Run from repo root."""

import copy
import json
import os
import subprocess

from check import HERE, Runner, output


def require(condition, reason):
    if not condition:
        raise RuntimeError(reason)


def canonicalize(events):
    for row in events:
        row["event"]["signers"].sort()
        for view in row["observations"]:
            for field in ("released", "certs", "updates"):
                view[field].sort()


def normalized(states, revision, policy):
    events = []
    for s in states[1:]:
        events.append({"event": s["event"], "observations": s["observations"]})
    canonicalize(events)
    return {
        "header": {
            "schema": 1, "case": "alternating-fork", "revision": revision,
            "bounds": {"max_round": 7, "horizon": 32},
            "committee": [0, 1, 2, 3], "faulty": [1],
            "leaders": [3, 1, 1, 0, 3, 2, 2, 3], "policy": policy,
        },
        "events": events,
    }


def witness(states, policy):
    gst = next(s for s in states if s["event"]["action"] == "gst")
    db = gst["db"]
    a, b, c = (db[i] for i in ("0", "2", "3"))
    require(a["round"] == 4 and a["chain"] == ["G0", "X1", "X3"]
            and b["dummy"] == [1, 2, 3]
            and all(p["round"] == 5 and p["chain"] == ["G0", "Y2", "Y4"] for p in (b, c))
            and all(p["output"] == ["G0"] for p in (a, b, c)), "wrong GST fork")
    failures = [(s["event"]["block"], s["event"]["result"])
                for s in states[1:] if s["event"]["result"] != "ok"]
    expected = [("Y4", "wrong-parent"), ("Y2", "stale"), ("Y4", "missing-certificate")]
    if policy == "fixed":
        expected.append(("Y4", "stale"))
    require(failures == expected, f"unexpected refusals: {failures}")
    last = states[-1]
    if policy == "baseline":
        facts = last["released"]
        for obj, peers in [("D4", {0}), ("W5", {2, 3}), ("D5", {2, 3}), ("F4", {2, 3})]:
            require({i for i, b in facts if b == obj} == peers, f"wrong support for {obj}")
        require(last["observations"] == [
            dict(view, released=after["released"])
            for view, after in zip(gst["observations"], last["observations"], strict=True)
        ], "baseline advanced")
    else:
        install = next(s for s in states[1:] if s["event"]["result"] == "ok"
                       and s["event"]["action"] in ("certified", "tentative"))
        y = ["G0", "Y2", "Y4"]
        local = install["db"]["0"]
        require(local["round"] == 5 and local["chain"] == y
                and local["output"] == (y if policy == "certificate" else ["G0"]),
                "wrong recovery")
        require(all(p["output"] == y + ["W5", "W6", "W7"] and p["processed"] == 8
                    for p in last["observations"]), "missing fresh activation")
    return gst["pc"]


def rust(root, model):
    work = root / model["header"]["policy"]
    (work / "model.json").write_text(json.dumps(model))
    with (work / "rust.log").open("w") as log:
        subprocess.run(
            ["cargo", "test", "--locked", "-p", "bfte-consensus-tests", "--test", "adversarial",
             "--", "--ignored", "--exact", "support::fork::replay_fork", "--nocapture"],
            env=dict(os.environ, BFTE_TRACE_DIR=str(work)), cwd=HERE.parent,
            stdout=log, stderr=subprocess.STDOUT, timeout=180, check=True,
        )
    trace = json.loads((work / "rust.json").read_text())
    canonicalize(trace["events"])
    for step, (want, got) in enumerate(zip(model["events"], trace["events"], strict=True), 1):
        require(want == got, f"step {step}: expected {want}, got {got}")
    return trace


def replay(runner, config, name, trace, mismatch=None):
    path = runner.root / f"{name}.json"
    path.write_text(json.dumps(trace))
    cfg = config.replace("NEXT Next", "NEXT ReplayNext")
    cfg += f'  NoMismatch NoComplete\nCONSTANT TraceFile = "{path}"\n'
    states = runner.check(name, "Replay", cfg,
                          expected="NoMismatch" if mismatch else "NoComplete")
    require(states[-1]["pc"] == (mismatch or len(trace["events"])), "wrong replay endpoint")


def main():
    runner = Runner()
    revision = (runner.root / "version").read_text().splitlines()[0]
    with (runner.root / "version").open("a") as version:
        for tool in ("rustc", "cargo"):
            print(output(tool, "--version"), file=version)
    config = (HERE / "Fork.cfg").read_text()
    models = {}
    traces = {}
    for policy in ("baseline", "fixed", "certificate"):
        cfg = config.replace('"fixed"', f'"{policy}"')
        name = "NoStall" if policy == "baseline" else "NoAdvance"
        states = runner.check(policy, "Fork", cfg + f"  {name}\n", expected=name)
        gst = witness(states, policy)
        models[policy] = normalized(states, revision, policy)
        if policy == "fixed":
            count = gst + 5
            require(models["baseline"]["events"][:count] == models["fixed"]["events"][:count],
                    "policies differ before tentative recovery")
        traces[policy] = rust(runner.root, models[policy])
        replay(runner, cfg, f"replay-{policy}", traces[policy])

    for field, value in [("signers", [0, 1, 3]), ("parent", "X3"),
                         ("released", []), ("processed", 6)]:
        bad = copy.deepcopy(traces["fixed"])
        row = next(r for r in bad["events"] if r["event"]["action"] == "tentative")
        target = row["event"] if field in row["event"] else row["observations"][0]
        target[field] = value
        replay(runner, config, f"bad-{field}", bad, row["event"]["step"])


if __name__ == "__main__":
    main()
