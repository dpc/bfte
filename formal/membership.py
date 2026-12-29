"""Check the nvpomk schedule and isolate each pre-fix (017cdc) failure."""

from check import HERE, Runner


def witness(name, states):
    def snapshot(source, activation, size):
        return dict(source=source, activation=activation, members=list(range(1, size + 1)))

    # Base 4, initial size 5: shrink activates at 9; source 8 reserves 17.
    pending = snapshot(8, 17, 6)
    intermediate = snapshot(9, 18, 7)
    final = snapshot(9, 18, 8)
    if name == "NoRecovery":
        down = next(i for i, s in enumerate(states) if s["cursor"][0] == 0)
        crash = states[down]
        # The other replica may also run while this one is down.
        reopen = next(s for s in states[down + 1:] if s["restarted"])
        return (crash["db"][0] == reopen["db"][0]
                and intermediate in crash["db"][0]["index"]
                and reopen["cursor"][0] == 4
                and all(d["frontier"] == 19 and pending in d["index"]
                        and final in d["index"] and intermediate in d["store"]
                        and intermediate not in d["index"] for d in states[-1]["db"]))

    for before, after in zip(states[-2]["db"], states[-1]["db"]):
        if pending not in before["index"] or after["frontier"] != 9:
            continue
        index = after["index"]
        if name == "References":
            return (intermediate in before["index"] and final in index
                    and final not in after["store"])
        if name == "AllSources":
            return pending not in index and snapshot(9, 17, 7) in index
        if name == "Ordered":
            return pending in index and snapshot(9, 16, 7) in index
    return False


def main():
    runner = Runner()
    cfg = (HERE / "Membership.cfg").read_text()
    for size, scenario, failure in [(4, "collision", "AllSources"), (3, "inversion", "Ordered")]:
        base = cfg + f"CONSTANTS Base = 4 Smaller = {size}\n"
        fixed = base + "Reserve = TRUE StoreReplacement = TRUE\n"
        runner.check(scenario, "Membership", fixed)
        cases = [
            ("raw", base + "Reserve = FALSE StoreReplacement = TRUE\n", failure),
            ("restart", fixed + "INVARIANT NoRecovery\n", "NoRecovery"),
        ]
        if size == 4:
            cases.append(("missing", base + "Reserve = TRUE StoreReplacement = FALSE\n",
                          "References"))
        for label, config, invariant in cases:
            states = runner.check(f"{scenario}-{label}", "Membership", config,
                                  expected=invariant)
            if not witness(invariant, states):
                raise RuntimeError(f"{scenario}: missing concrete witness for {invariant}")


if __name__ == "__main__":
    main()
