"""Require named TLC counterexamples and inspect their concrete witnesses."""

from check import HERE, Runner


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def witness(case, states):
    last = states[-1]
    peers = last["db"]
    a, b, c = (peers[i] for i in ("0", "2", "3"))
    events = [s["event"] for s in states[1:]]
    gst, = (s for s in states[1:] if s["event"]["action"] == "gst")
    arms = [e for e in events if e["action"] == "arm"]
    for i, e in enumerate(events):
        if e["action"] == "arm":
            expiry = events[i + 1]
            require(e["triggers"] and expiry["action"] == "expire"
                    and expiry["peer"] == e["peer"] and expiry["block"] == e["block"],
                    "missing timer trigger or expiry")
    if case in ("dummy", "locked"):
        require(last["event"]["result"] == "UnauthenticatedRound"
                and last["event"]["block"] == "W5" and last["db"] == gst["db"]
                and all(p["round"] == 5 and p["output"] == ["G0"]
                        and p["processed"] == 1 and not p["certs"] for p in peers.values()),
                "wrong authentication boundary or changed state")
        if case == "dummy":
            require(all(p["dummy"] == [1, 2, 3, 4] and p["chain"] == ["G0"]
                        and not p["auth"] for p in peers.values())
                    and set(last["elapsed"].values()) == {4}, "not dummy-only")
            return
    if case in ("locked", "catch-up"):
        history = ["G0", "X1", "X2", "X3", "X4"]
        for i in ("0", "3"):
            p = gst["db"][i]
            require(p["chain"] == history and p["auth"] == [1, 2, 3, 4]
                    and p["output"] == ["G0"], "missing unfinalized history")
        require([e["demand"][str(e["peer"])] for e in events if e["action"] == "proposal"][:2]
                == [["transaction"], ["params"]], "missing leader proposal triggers")
        if case == "locked":
            require(b["chain"] == history and not b["auth"] and b["dummy"] == [1, 2, 3, 4]
                    and [e["triggers"] for e in arms] == [["proposal"]] * 4,
                    "B did not lock before catch-up")
        else:
            lag = gst["db"]["2"]
            require(lag["round"] == 1 and not lag["signed"] and not arms
                    and [e["block"] for e in events if e["action"] == "pull"] == history[1:]
                    and all(p["output"] == history + ["W5"] and p["processed"] == 6
                            for p in peers.values()), "missing fresh activation after catch-up")
    elif case in ("include", "rotate"):
        target = "Item3" if case == "include" else "X3"
        proposal, = (e for e in events if e["action"] == "proposal")
        require(set(proposal["demand"]["0"]) == ({"module", "mismatch"} if case == "include"
                                                else {"mismatch"})
                and sum(e["triggers"] == ["many"] for e in arms) == 2
                and all(p["dummy"] == [1, 2] and p["output"] == ["G0", target]
                        and p["processed"] == 4 for p in peers.values()), "wrong rotation")
    elif case == "leader-dummy":
        require(arms[0]["triggers"] == ["leader"]
                and all(p["round"] == 2 and p["dummy"] == [1] for p in peers.values()),
                "missing leader wake or mismatch stall")
    elif case == "module":
        require(len(arms) == 1 and arms[0]["triggers"] == ["module"]
                and last["released"] == [[0, "D1"]]
                and all(p["votes"] == [[0, "D1"]] and p["round"] == 1
                        for p in peers.values()), "missing isolated module timeout")
    else:
        demand = gst["event"]["demand"]
        require(not arms and not last["released"] and demand["0"] == (
            [] if case == "idle" else [case]), "wrong idle or pending demand")


def main():
    runner = Runner()
    config = (HERE / "Pacing.cfg").read_text()
    for expected, cases in {
        "NoHorizon": ("dummy", "locked"),
        "NoRecovery": ("catch-up", "rotate", "include"),
        "NoSilence": ("module", "transaction", "params", "idle", "leader-dummy"),
    }.items():
        for case in cases:
            cfg = config + f'  {expected}\nCONSTANT Scenario = "{case}"\n'
            witness(case, runner.check(case, "Pacing", cfg, expected=expected))


if __name__ == "__main__":
    main()
