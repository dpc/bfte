"""Run python3 formal/prove.py. Check all TLAPS obligations from scratch."""

import os
import shutil
import subprocess
import tempfile
from pathlib import Path

from check import HERE, Runner, output, revision

EXPECTED = {
    "Quorums": 0,
    "BfteCore": 0,
    "ProofDomain": 0,
    "Intersection": 63,
    "Ancestry": 171,
    "RoundDomain": 0,
    "DynamicDomain": 0,
    "ViewDomain": 0,
    "SignDomain": 0,
    "CheckDomain": 0,
    "CutDomain": 0,
    "PathDomain": 0,
    "RoundAncestry": 188,
    "ViewSteps": 175,
    "SignSteps": 98,
    "ScheduleStability": 151,
    "FirstAuthentication": 108,
    "CheckSteps": 95,
    "DynamicAgreement": 202,
    "CutSteps": 154,
    "RetainSteps": 127,
    "PathProjection": 170,
    "PathSteps": 91,
    "Signing": 167,
    "Progress": 312,
    "Support": 20,
    "Finality": 131,
    "Histories": 250,
    "Incoming": 160,
    "Selection": 146,
    "Retention": 225,
    "ActivationPaths": 112,
    "Safety": 218,
    "Recovery": 165,
    "Storage": 293,
    "Origins": 319,
    "Temporal": 128,
    "Pruning": 115,
}


def check_coverage(tlapm, work, module, expected):
    # Toolbox mode silently drops missing and omitted proofs. Require a
    # clean structural summary as well, including the definitions-only module.
    summary = subprocess.check_output(
        [tlapm, "--summary", f"{module}.tla"], cwd=work, text=True, timeout=30,
    )
    (work / f"{module}.summary").write_text(summary)
    if summary.strip() != (
        f'---- summary of module "{module}" ----\n'
        f"  obligations_count = {expected}\n===="
    ):
        raise ValueError(f"unexpected proof coverage: {summary}")


def verify(text):
    # TLAPM can exit zero even when a prover fails. Check the entire
    # toolbox stream, including announcements and the independent count.
    announced = set()
    closed = set()
    count = None
    fields = None
    for line in text.splitlines():
        if not line.startswith("@!!"):
            continue
        if line == "@!!BEGIN" and fields is None:
            fields = {}
        elif fields is None:
            raise ValueError(f"unexpected toolbox line: {line}")
        elif line != "@!!END":
            key, value = line[3:].split(":", 1)
            if key in fields:
                raise ValueError(f"duplicate field: {key}")
            fields[key] = value
        else:
            kind = fields["type"]
            if kind == "obligationsnumber" and count is None:
                count = int(fields["count"])
            elif kind == "obligation":
                number = int(fields["id"])
                status = fields["status"]
                if status == "to be proved" and number not in announced:
                    announced.add(number)
                elif number not in announced or number in closed:
                    raise ValueError(f"unexpected obligation {number}: {status}")
                elif status in ("proved", "trivial"):
                    closed.add(number)
                elif status != "being proved":
                    raise ValueError(f"obligation {number} at {fields['loc']}: {status}")
            else:
                raise ValueError(f"unexpected toolbox message: {kind}")
            fields = None
    if fields is not None or not announced or len(announced) != count or closed != announced:
        raise ValueError(f"incomplete proof: {len(closed)}/{count}, open: {announced - closed}")
    return count


def main():
    # Only the TLC fixtures bound Nat, not the proofs.
    runner = Runner()
    for module in ("Rotation", "InstallTrace"):
        runner.check(
            module.lower(), module,
            "INIT Init\nNEXT Next\nCONSTANT Nat <- Bound\nINVARIANT Controls\n",
        )
    work = Path(tempfile.mkdtemp(prefix="bfte-tlaps-"))
    print("Artifacts:", work, flush=True)
    tlaps, z3, ptl = output(
        "nix", "build", "--impure", "--no-link", "--print-out-paths",
        "-f", "tools.nix", "tlaps", "z3", "ptl",
    ).splitlines()
    for module in EXPECTED:
        shutil.copy(HERE / f"{module}.tla", work)
    tlapm = f"{tlaps}/bin/tlapm"
    metadata = f"{revision()}\n{tlaps}\n{z3}\n{ptl}\n"
    print(metadata, end="")
    (work / "version").write_text(metadata)
    path = f"{ptl}/bin:{z3}/bin:{tlaps}/lib/tlaps/bin:{os.environ['PATH']}"
    for module, expected in EXPECTED.items():
        check_coverage(tlapm, work, module, expected)
        if not expected:
            continue
        log = work / f"{module}.log"
        with log.open("w") as stream:
            subprocess.run(
                [tlapm, "--toolbox", "0", "0", "--nofp", f"{module}.tla"],
                cwd=work, env=dict(os.environ, PATH=path), stderr=stream,
                timeout=240, check=True,
            )
        count = verify(log.read_text())
        if count != expected:
            raise ValueError(f"expected {expected} obligations, got {count}")
        print(f"{module}: {count} obligations discharged")


if __name__ == "__main__":
    main()
