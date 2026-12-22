# Controller benchmarks

Use the native game and browser input mapping in this checkout. Run from
the repository root with the project Rust toolchain and Python 3.12 or
newer. No Python packages, server or GPU are needed.

```sh
cd tools/controller-bench
cargo build --release --locked --target-dir ../../target/controller-bench
python3 replay.py ../../target/sample
python3 replay.py ../../target/trials --full --jobs 8 | tee ../../target/scores.txt
python3 replay.py ../../target/trials --full --score-only
```

The sample uses one site per hull. The full run takes several minutes on a
desktop. Choose a new output directory per run. Use the same sample or full
selection when rescoring. Compare score files with `diff -u` and inspect
the individual runs behind a change. A player may intend either a stop or
a turn with the same rearward stick input.

## Read the results

Modes **0 Forward**, **1 Projected** and **7 Astern** match the three
research presets in the [handover](../../CONTROLLER-HANDOVER.md).
`live` uses the original procedural starts, `wide` adds eight sites per
hull, and `frozen` fixes wind, current and depth after the original approach
and removes wave forcing. These are paired comparisons on selected starts.

- The first table counts successful sites. `flick` holds the new heading
  with headway. `depart` stops short of the line, pauses and sails away
  through at least 80° of turn. Exits require bow clearance, sustained
  backing and lateral room for the whole hull. Compare full, quarter and
  half reverse with full turn against a fixed 135° world stick.
- The second table counts both helm signs. `starts` reached sustained
  sternway. `pairs` backed on both legs and turned more than 5° each way,
  also beating the centered helm by more than 5°. Compare full helm
  (`long`), half helm (`body`), quarter reverse (`quarter`), a re-aimed
  stick (`pqdiag`) and releasing the brig helm after 12 s (`k12`).
- Raw files use `hull.site.side.order.mode` under each group. `aux` contains
  the first table's scenarios. `k0` centers the first leg and a trailing
  `Z` centers the second. The output statements in [handling](src/bin/handling.rs)
  and [reverse](src/bin/reverse.rs) give the space-separated field order.

To inspect one brig reversal and its controls, run these from this directory.

```sh
for order in k12 k12Z k0; do
  mode=7
  if [ "$order" = k0 ]; then mode=0; fi
  ../../target/controller-bench/release/reverse 10 1 "$order" "$mode" Brig
done
```

## Older experiments

[Historical sources](historical-sources.tar.xz) preserves exploratory
drivers, analysis scripts and experimental model snapshots. Extract in a
fresh directory. For the original multi-axis comparison, use a clone with
commit `8c0282d` available. From the repository root run

```sh
mkdir -p target/history/checkout
tar -xJf tools/controller-bench/historical-sources.tar.xz -C target/history
git archive 8c0282d | tar -xf - -C target/history/checkout
bash target/history/pyboat-playability-8c0282d/run.sh
```

That study writes its CSVs and charts beside `METHOD.md`. It uses up to 16
workers. Its physics and preset names predate this branch.

For the later combined-assist experiment the archived Rust crate contains
its own game and simulation. This example runs the same short brig order
with mode 9, which combines assistance ahead and astern.

```sh
cd target/history/pyboat-flow-merge
cargo run --release --locked --bin flow-merge -- 10 1 k12 9 Brig
```

The remaining snapshots are reference material. Some shell recipes expect
earlier runs, local toolchain wrappers or temporary source layouts. Some
edit their own source. Inspect them in the extracted copy before reuse.
Raw measurements, generated charts and build products stay outside Git.
