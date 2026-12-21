# Sailing game

A browser sailing game with multiplayer naval combat. The prototype supports
steering, ramming, collision damage, and foundering wrecks in a procedural
world, whose islands a drone-like camera shows in perspective. Wooden hull
sprites carry cloth sails that fill or luff with apparent wind. Day/night
lighting models eye sensitivity and color as illumination changes; darkness
can hide unlit boats and coasts. At sunset, active dinghies light flickering
lanterns that cast soft shadows and glint on nearby water. Supported browsers
and displays show HDR highlights. The local wind, stormier in each hemisphere's
winter, raises a fully developed sea that lifts, tilts and carries boats; swell
from distant storms isn't drawn, but it does the same
and can ground them in its troughs. Water mirrors the sky and
glints in sunlight and moonlight off short wind chop that travels across
it, duller where gusts or rain roughen it; its depth, its bed, rippled by
waves where it is sand and covered by seaweed and coral where it is rock, and
the sediment waves stir set its color, and with caustics on the waves focus
sunlight into moving caustics across clear beds and wobble the beds' ripples,
and floating kelp mats sway and shade the bed over cool rocky coasts; rocky shores
carry seaweed between the tides and black lichen above them, and ground
darkens where tide, waves, dew, or humid and rainy weather wet it. Boats
cast and receive shadows, including on their wooden mast and rigging and
under water: on the bed through clear water, moving with the waves, and near
the hull where the water is turbid. Moving boats leave white water at the
bow and a trail of foam that rides the waves, drifts, breaks into lace and
slowly fades. Storm lightning lights the clouds, whose glow lights the scene
and shows in the water.

The intended game adds varied ships, mostly automatic weapons, and progression.
[Product decisions](PRODUCT.md) describe that scope.

## Start here

You need Rust, its `wasm32-unknown-unknown` target, `wasm-pack`, `cargo-about`
(for the web build's third-party notices), and Node.js/npm versions matching
[package.json](package.json). On `x86_64-linux`, the optional
Nix shell provides the toolchain:

```sh
nix develop       # optional
npm ci
```

Run `npm run dev` to serve the game at `/` and the procedural playground at
`/playground/`. The playground provides a live preview and controls for inspecting
the world and tuning its appearance; it needs no backend.
“Drive a boat” spawns a dinghy or brig in nearby safe water. Choose a starting
course, then steer with the keyboard, gamepad, or pointer. Change controller
settings while sailing or paused. Repeat start restores the starting course,
position, and weather clock. Remove the boat to switch hulls or resume clock
controls. Open the Controller Lab at `/playground/controller-lab/` to compare
the same presets and individual settings with linked conditions, force maps,
and held-input replays.

For GitHub Pages and backend deployment, follow the
[hosting setup](crates/server/README.md#hosting).

### Browser multiplayer

1. Run `cargo run -p server`.
2. In another terminal, run `npm run dev`.
3. Copy the server's complete `Browser certificate hash` into the browser URL:

   ```text
   http://localhost:5173/?webtransportCertificateHash=d7:3a:...:72:48
   ```

4. Open the URL in a browser with WebGPU and WebTransport support.

Replace the hash and reload after every server restart. TLS alert 42 usually
means the hash is missing or stale. Omit it when using a browser-trusted server
certificate; the local Vite page can use HTTP, but WebTransport stays encrypted.

The Settings gear opens from the menu and during play. Changes apply immediately
and save on this device. Scene resolution follows CSS pixels by default, with
a 2× upscale limit. Boats stay at display resolution. Visual detail presets
set wave detail, material detail, and caustics, which can also be set one by
one; a mix matching no preset shows as Custom. Touch screens default to lower
detail, a frame-rate cap, and adaptive resolution.

Sound is currently unavailable in the game and playground.

Startup URL overrides remain available: `quality` (`low`, `medium`, or `high`)
and its fine settings `waves` and `material` (the same levels) and `caustics`
(`off`, `soft`, or `detailed`),
`renderScale` (scene fraction of output resolution), `pixelRatio` (device pixel
ratio cap), `fps` (frame-rate cap, 0 for none), and `autoResolution` (1 to lower
the scale when frames run long).

## Controls

| Input | Action |
| --- | --- |
| `W` / `S`, `A` / `D` | Forward / reverse power, turn |
| Gamepad left stick | World-relative movement |
| Touch / left mouse drag | World-relative movement; floating wheel shows rudder position |

The menu shows loading stages over the live sea. Keep the generated nickname
or choose your own, then Join when ready; the camera moves to your spawned boat.
Choose a live player to follow while spectating. Escape or the corner menu
button opens the menu during play. Resume returns to your boat. Leave boat
returns to spectating. Join spawns a new boat. Abandoned and destroyed boats
stay at sea as wrecks for a few minutes, then founder. Destruction or
connection failure returns to the menu with a reason and an action to join
again or reconnect.

Gameplay has a fixed zoom and a compact player list. The scale appears with the
world view, and a tiny FPS counter appears at the top left once measured.

## Project guide

| Read | For |
| --- | --- |
| [Product decisions](PRODUCT.md) | Player experience, future scope, and open product questions |
| [Architecture decisions](ARCHITECTURE.md) | Technical boundaries, contracts, and open technical questions |
| [Maintainer guide](MAINTAINERS.md) | Checks, visual verification, and source navigation |
| [Server guide](crates/server/README.md) | Listen address and deployed certificates |
| [Engineering guidelines](AGENTS.md) | Change, documentation, and testing policy |

Implementation details and calibration rationale live beside the relevant code;
accepted behavior lives in tests. Use the maintainer guide to find those sources.
