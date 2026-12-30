# pyboat

A browser sailing game with multiplayer naval combat, seen from above in a
generated world with its own weather, tides, seasons and nights. Today you can
sail a wooden dinghy with others, ram and sink each other, and watch other
players. More kinds of ships and mostly automatic weapons are planned; see
[what the game should be](PRODUCT.md) and [what comes next](ROADMAP.md).

## Start here

You need Rust with the `wasm32-unknown-unknown` target, `wasm-pack`,
`cargo-about` (it collects the web build's third-party notices), `cargo-watch`,
and the Node.js and npm versions named in [package.json](package.json). On
`x86_64-linux`, the optional Nix shell provides the toolchain:

```sh
nix develop       # optional
npm ci
npm run dev
```

This serves the game at `/`, the playground at `/playground/` and the
[benchmark](#measuring-on-a-device) at `/bench/`. The playground
needs no server: visit known scenes or any other place, change its time and look,
or sail a dinghy or a brig there. "Copy link" copies an address that opens the
same scene again. "Compare two ways of steering" sails two
boats on one set of controls, and shows how both sailors answer the same input
and their forces for every push of the stick.

### Browser multiplayer

You need a browser with WebGPU and WebTransport.

1. Run `cargo run -p server`.
2. In another terminal, run `npm run dev`.
3. Copy the server's complete `Browser certificate hash` into the address and
   open it:

   ```text
   http://localhost:5173/?webtransportCertificateHash=d7:3a:...:72:48
   ```

The hash changes with every server restart. TLS alert 42 usually means that it is
missing or old. A server with a browser-trusted certificate needs no hash.
[Running a server](crates/server/README.md) covers other addresses, certificates
and hosting.

## Playing

| Input | Action |
| --- | --- |
| `W` / `S`, `A` / `D` | Power forward or in reverse, turn |
| Gamepad left stick | Sail in the direction you push |
| Touch or left mouse drag | The same; the wheel shows the rudder |
| Gamepad stick or arrows, A, B, menu button | Move through the menus, press, go back, open the menu |
| Gamepad Y | Go home from a Prize Run |

Keep the generated name or choose your own, then Set sail. Until then you can
watch any player. Escape or Menu opens the menu during play, where you can leave
the boat; it stays at sea as a wreck for a few minutes and then sinks. If your
connection breaks off, or you reload or close the page, your boat drifts for half
a minute, and until then the page takes you back to it. In a full match you can
wait for a place and watch the others. While the server is away or runs another
version, the page keeps trying to connect.

Prize run is a game for one player that needs no server: everybody for themselves,
against computer captains. Sail up to a piece of cargo slowly and the crew hooks
it, pulls it alongside and heaves it aboard; sail on too fast and the line slips.
A hard ram takes part of what a hull can carry for good, most of all when it hits
the side. Water soon fills that part and throws out the cargo that no longer fits;
a boat with nothing left sinks. Cargo and water make the boat heavier and slower,
and pieces adrift soak and sink in time. The crew rows where the sail can't take the
boat and pushes it off the ground, and throws cargo out if the boat is too heavy
for that. Go home at any moment to keep what is aboard. The menu pauses the run.

Settings open before joining and from the menu during play. The presets are
Performance, meant for phones, Balanced for laptops and Quality for desktops.
Touch screens start with Performance and computers with Balanced, or with Quality
when the sea behind the home screen draws with much time to spare. A fast computer
can miss that when it slows its graphics down to save power, and always does with
a fixed resolution or the screen's own frame rate; Quality is then worth a try.
Unless the player fixes the resolution, it adapts to hold 30 or 60 FPS, whichever
is chosen; at the screen's own rate it keeps the window's size. Displays with HDR
show brighter highlights, and brighter white in full sun, where the browser
supports it. A stick dead zone keeps a gamepad that rests off centre from
steering. Sound starts with your first press and pauses while the window is
inactive; some browsers don't count a gamepad's.

The address can override settings at startup: `quality` (`low`, `medium` or
`high`, for Performance, Balanced or Quality), `resolution` (`auto`, `half`,
`window` or `full`) and `fps` (up to 60, 0 for the screen's own rate). `view` sets
how many metres of sea a Prize Run shows from top to bottom on a 16:9 screen.

[Trials](web/src/trials.ts) are unfinished features to switch on in the settings.
`?trial=` with their keys, separated by commas, sets the same choice from the
address, and without a key turns them all off.

## Working on the code

[AGENTS.md](AGENTS.md) says how to check and document a change,
[ARCHITECTURE.md](ARCHITECTURE.md) describes the solutions the code shares, and
the [capture tool](tools/playground-capture/README.md) makes images and timings.

After `npm run build`, `npm run test:browser` opens the game, with a local server,
and the playground in headless Chromium. It fails if either reports an error or
never finishes loading. It needs no graphics card, but drawing without one takes
minutes. `npx playwright-core install chromium` downloads the browser it uses, or
set `CHROMIUM` to the path of your own.

### Measuring on a device

Open `bench/` under the game's address, on a phone too, and press Start. In
about two minutes the page opens the game a few times, sails by itself, and
reports how long opening takes, how evenly pictures come and what holds them up,
how fast the graphics are, and how steady the connection is. Close the browser
fully and run it again to learn whether the browser keeps the shaders between
visits. The long run also times each part of the picture and shows whether the
device slows down as it gets hot. The page sends nothing: share or copy the
report. Settings and trials apply as in the game, but the page measures the
realistic picture wherever the browser can draw it, and the simple one as well
if the game would draw that.

## License

Copyright (C) 2026 Drahomír Dlabaja. [AGPL-3.0-only](LICENSE): whoever lets others
play a changed version must offer those players its source, which the page links
as "Source code" in [web/index.html](web/index.html). Parts taken from other
projects keep the license named beside them.
