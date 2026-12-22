"""Generate paired trials and summarize the three handover presets."""

import argparse
import os
import subprocess
from concurrent.futures import ThreadPoolExecutor
from itertools import product
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("output", type=Path, help="new directory for measurements")
parser.add_argument("--full", action="store_true", help="all sites, orders and weather variants")
parser.add_argument("--score-only", action="store_true", help="read an existing run without simulating")
parser.add_argument("--jobs", type=int, default=4)
args = parser.parse_args()
binaries = Path("../../target/controller-bench/release")
modes = (0, 1, 7)
original = {
    "Brig": [10, 2, 20, 23, 30, 31, 32, 37, 39, 46, 47, 48, 54, 55, 57, 58, 6, 7],
    "Dinghy": [0, 10, 13, 14, 15, 19, 2, 20, 22, 23, 25, 26, 28, 29, 4, 5, 6, 7],
}
extra = {
    "Brig": [100, 108, 110, 116, 123, 131, 133, 139],
    "Dinghy": [101, 103, 104, 106, 108, 109, 110, 111],
}


def replay(path):
    hull, site, side, order, mode = path.name.split(".")
    env = os.environ.copy()
    for flag in ("FREEZE", "LONG", "ANALOG"):
        env.pop(flag, None)
    if path.parent.name == "frozen":
        env["FREEZE"] = "1"
    if order == "aux":
        cmd = [binaries / "handling", hull, site, mode]
    else:
        cmd = [binaries / "reverse", site, side, order, mode, hull]
    path.write_bytes(subprocess.check_output(cmd, env=env))


def compare(group, hull, sites, pool):
    folder = args.output / group
    orders = ["long"]
    if group != "frozen":
        orders.append("body")
    if group == "live":
        orders.extend(["quarter", "pqdiag"])
    if hull == "Brig":
        orders.append("k12")

    def path(i, side, order, mode):
        return folder / f"{hull}.{i}.{side}.{order}.{mode}"

    runs = [path(i, 0, "aux", m) for i, m in product(sites, modes)]
    for i, side in product(sites, (-1, 1)):
        runs.append(path(i, side, "k0", 0))
        for order, m in product(orders, modes):
            runs.extend([path(i, side, order, m), path(i, side, order + "Z", m)])
    if not args.score_only:
        list(pool.map(replay, runs))

    print(group, hull, len(sites), "sites", flush=True)
    print("mode flick depart exit_full exit_135 exit_quarter exit_half")
    for mode in modes:
        rows = [dict((r[2], list(map(float, r[3:]))) for r in
                     map(str.split, path(i, 0, "aux", mode).read_text().splitlines())) for i in sites]
        hold = 181 if hull == "Dinghy" else 901
        flick = sum(r["target"][27] >= hold for r in rows)
        depart = sum(x[27] >= hold and x[10] <= 1 and x[17] <= -80 and x[9] >= 0
                     for x in (r["depart"] for r in rows))
        exits = [sum(x[10] <= 1 and x[22] > 0 and x[37] <= 1 for x in (r[k] for r in rows))
                 for k in ("body", "diagonal", "quarter", "half")]
        print(mode, flick, depart, *exits)

    print("helm mode starts pairs")
    for order, mode in product(orders, modes):
        starts = pairs = 0
        for i, side in product(sites, (-1, 1)):
            def read(label, m):
                return list(map(float, path(i, side, label, m).read_text().split()[4:]))
            a, z, c = read(order, mode), read(order + "Z", mode), read("k0", 0)
            assert a[1:5] == z[1:5] == c[1:5] and a[11:15] == z[11:15]
            if a[2] == 0:
                continue
            starts += 1
            # Signed yaw must beat centering from each leg's own start.
            pairs += min(a[12], a[16]) > 0 and min(a[11], a[15], a[11]-c[11], a[15]-z[15]) > 5
        print(order, mode, starts, pairs, flush=True)


if not args.score_only:
    args.output.mkdir(parents=True)
with ThreadPoolExecutor(args.jobs) as pool:
    for group in (("live", "wide", "frozen") if args.full else ("live",)):
        if not args.score_only:
            (args.output / group).mkdir()
        for hull, sites in (extra if group == "wide" else original).items():
            compare(group, hull, sites if args.full else sites[:1], pool)
