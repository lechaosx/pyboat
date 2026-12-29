# Working on pyboat

A browser multiplayer sailing game. One Rust simulation runs on the server and,
as WebAssembly, in the browser; WGSL shaders draw the world; TypeScript runs the
page around it. One owner directs the project, and agents write nearly all of it.

These two pages load with this file; if you see only their names, read both.

@PRODUCT.md

@ARCHITECTURE.md

The loaded copies can be older than your checkout. Read the file there before you
edit any of the three pages or rely on its exact wording.

## Building

- Look for how the code already solves a problem before you build a new way. Take
  the same approach, or say why it doesn't fit in a comment beside your code and
  in your report.
- When a simulation feature can be shown, build a visible slice of it first.
- Publish an unfinished feature as a [trial](web/src/trials.ts), off unless
  chosen, if the world, physics, messages and other players' shader programs stay
  the same. Anything else waits on a short branch. A trial ends as part of the
  game or is deleted with its code.
- The [benchmark page](web/src/bench/main.ts) is a maintained product. Whatever
  you change in what the game draws, simulates, loads or offers, make the page
  measure it in the same change.
- Node stays on the latest LTS line, in `package.json`, `flake.nix` and
  `.github/workflows/frontend.yml` alike.

## Checking

- Rust: `cargo clippy --workspace --all-targets --all-features`, then
  `cargo test --workspace`
- Rust in the browser:
  `cargo clippy -p browser --target wasm32-unknown-unknown --all-features`
- TypeScript, page lengths and links in documents: `npm test`
- The shipped build: `npm run build`, then `npm run test:browser`, which
  [opens its pages](README.md#working-on-the-code)

Rendering tests need a hardware Vulkan GPU, and server tests need loopback UDP.
For looks and rendering cost, [capture, bench or open the
playground](tools/playground-capture/README.md), and say what still needs the
owner's eye.

A bug first gets a test that fails because of it. Tests check behavior; they
don't search source text or private names.

A test threshold an agent chose for tuning or looks is a guess. When it fails,
first check that it measures the intended property, and never tune the game just
to satisfy it. If a test is wrong, fix it and say so in your report. Don't test
that a thin wrapper forwards; test what it calls.

## Modelling

- A fake that follows the physics well enough to look and play right is the
  default, most of all for what is only seen. Find out how realistic it has to
  be: what players would notice, what gameplay needs, what it costs.
- Keep the structure of the real physics, with its dependencies and published
  constants, so the model largely calibrates itself. Aim for the most realism per
  complexity. A more physical model may replace a simpler one, even at a higher
  cost, when it earns that cost.
- Depart from the physics where the world lacks the physical cause, its small
  scale makes the physics read wrongly, or the physics costs more than it gives.
  Name each departure and known shortcoming as a `Compromise:` beside the code,
  with what it stands in for, even when the fake is good enough.
- When a model falls short, make it more physical, simpler, or both. If neither
  works, name the compromise instead of adding a correction term or tuned
  constant.
- Judge cost against each graphics preset's budget for a frame and a simulation
  tick, and on phones for battery and heat. Every preset stays within its budget
  and every cost earns its keep; cheaper is not a goal in itself.
- When you propose a model, say what it does to realism, cost and gameplay.

## Deploying

Every push to `master` publishes the page by itself, unless a check fails on
GitHub; then the old page stays. The server is deployed by hand, which ends the
match for everyone, so never deploy or restart it unless the owner asks. After a
push with a new `PROTOCOL_VERSION` nobody can play together until the server is
deployed too; if your change raises it, say so in your report.

## Writing things down

Write each fact once, where whoever needs it will look:

| What it is | Where it goes |
| --- | --- |
| What the owner decided the game is | [PRODUCT.md](PRODUCT.md) |
| A settled way to solve a problem several parts share, or a rule someone elsewhere would break unknowingly | [ARCHITECTURE.md](ARCHITECTURE.md) |
| Wanted, undecided, or decided against | [ROADMAP.md](ROADMAP.md) |
| How one part works: model, sources, tuned values, compromises | A comment beside its code |
| Measurements, and alternatives that lost | The commit message |
| How to run, host, capture or bench | The README nearest to it |

Most changes touch neither of the first two; a new feature, model, setting or
tuned value is no reason to. The repository is public, so leave out names, local
paths and private notes.

- **Implementers** correct every statement their change makes false, in the same
  change. In PRODUCT.md and ROADMAP.md they report it instead. They also report
  each changed ARCHITECTURE.md entry, old and new.
- **Reviewers** flag an unexplained second solution to a solved problem, a
  statement the change makes false, and an entry in the wrong place. A single
  mechanism without an entry is not a finding.
- **Orchestrators** write the owner's decisions into PRODUCT.md or ROADMAP.md
  when they are made, remove ROADMAP.md items as they land, and tell the owner
  afterwards about each changed ARCHITECTURE.md entry. They give implementers the
  goal, not document wording.

Implementers and reviewers can't ask the owner. They leave the part in question
as it is, finish the rest and put the question in the report.

`npm test` limits the length of the three loaded pages. An implementer who
reaches a limit reports it instead of cutting other text, and the orchestrator
prunes the page before landing.
