# Architecture

The shared solutions to problems that keep coming back, and a few hard limits.
How a single part works is written beside its code.

Take the same approach to a problem listed here; repeating a few lines of code is
fine. Where the approach doesn't fit, say why in a comment beside your code and
in your report. Change an entry only for a strong reason: its own reason no
longer holds, or the work can't be done well within it. Add one only when it is
settled: several parts rely on it and it has survived later work, or the owner
decided it.

## Simulation and world

### One simulation everywhere

The server, the player's own prediction and the playground share one simulation
and one sailor. New forces and rules go in once, so predictions rarely need
correcting. Clients replay from the server's last state, so anything that
affects a boat must be in that state or follow from the seed, place and time.

Start: [simulation](crates/simulation/src/lib.rs) for physics,
[game](crates/game/src/lib.rs) for rules and the world

### The world follows from seed, place and time

Terrain, weather, sea and light can be computed for any place and moment
without knowing what came before, so server and clients agree without sending
the world. What would need a history, such as ground drying after a tide, is
worked out from the current moment. The map of open water is worked out from
the seed once, before a match's first step. Only boats and damage are simulated
and sent.

### Causes first, weather second

Randomness shapes a few underlying fields such as pressure and moisture. Wind,
clouds, rain, storms and lightning follow from them, which keeps them
consistent. New weather is a result of these causes too, and tools vary the
causes, never a result.

### One world shape

The world wraps east to west. Its fields run on past the poles with latitude
mirrored, though ice keeps boats from getting there. Distances, directions and
wrapping come from one shared geometry in physics, networking and drawing, so
nothing breaks at the seam. New fields must join there too, in value and slope.

Start: [`WorldGeometry`](crates/simulation/src/lib.rs)

### One family of random fields

Natural variation comes from one kind of seeded noise that joins across the
seam and agrees between Rust and shaders within a small tolerance. A new field
takes its own stream, so it neither copies nor disturbs another. Where a formula
exists, a field gives its slope with its value, because slopes measured between
pixels change with zoom.

Start: [noise.wgsl](crates/browser/src/shader/components/noise.wgsl)

### Rust decides, shaders mirror

Where play and picture need the same fact, such as ground height, ice, wind or
waves, Rust is right and the shader copies it. Each copy names its original, and
tests compare the two on the graphics card. Prefer passing in a computed value;
mirror only what each pixel needs. Purely visual detail lives in shaders alone.

Start: [terrain_parity.rs](tools/playground-capture/tests/terrain_parity.rs)

## Drawing

### Work runs only as often as its result changes

What stays still is kept between frames, what varies slowly across the view is
computed on a coarse grid each frame, and only the rest runs for every pixel.
Put new work in the cheapest of these that still looks right. Kept parts stay at
fixed places in the world, so they don't swim when the camera moves. A grid's
spacing follows its field's finest detail, not the pixel size, or the result
changes with zoom.

Start: [field_grids.rs](crates/browser/src/field_grids.rs),
[baked-surface.wgsl](crates/browser/src/shader/components/baked-surface.wgsl)

### Every shortcut keeps its direct version

When a stored or coarse result stands in for something a shader could compute
itself, the direct version stays. It fills in where nothing is stored yet, and
tests compare the two; without that, errors pass for the intended look. The
stored ground holds the whole view in every frame, which the test
`every_frame_reads_a_level_that_holds_its_whole_view` checks, so there the
direct version lives in the tools alone, and players don't wait for it to build.

Start: [build.rs](crates/browser/build.rs), which assembles the game's, the
playground's and the direct shaders from the same parts

### Large numbers stay out of shaders

World positions and clocks outgrow shader precision. Rust reduces them first, to
small numbers relative to the view or a nearby anchor. Skipping this works near
the start of the world and jitters far away or late.

Start: `SceneUniforms` in [web.rs](crates/browser/src/web.rs)

### Detail too small to see still counts

Detail finer than a pixel fades out instead of flickering, and its average
effect stays: waves too small to draw still roughen the water's shine. New fine
detail needs both halves, or the look changes with zoom and resolution.

Start: [ocean-waves.wgsl](crates/browser/src/shader/components/ocean-waves.wgsl)

### One scale of light, seen by one eye

Every light, from the Sun to a lantern, uses the same physical scale, and the eye
model alone decides how bright the whole picture looks. New lights get their real
strength and no exposure of their own, and materials their real reflectance, so
day, night and storms stay in proportion.

Start: [lighting.wgsl](crates/browser/src/shader/components/lighting.wgsl),
[vision.wgsl](crates/browser/src/shader/vision.wgsl)

### Shadows take light from their source

A shadow removes its share of one light's direct beam and leaves the rest of
the light alone, so overlapping shadows never turn black. Land, clouds, boats
and plants all work this way. Never darken the finished color.

Start: [composition.wgsl](crates/browser/src/shader/components/composition.wgsl)

### Ground is a mix

Above and below the waterline, each spot holds shares of sand, rock, plants, snow
and other covers, set by causes such as height, slope and climate. A new cover
adds a share with its own causes; there are no terrain types or drawn borders,
which keeps edges natural at any zoom.

Start: `terrain_surface` in
[water-materials.wgsl](crates/browser/src/shader/components/water-materials.wgsl)

### The picture remembers little

A frame normally follows from the current state alone. A few things carry
memory: the eye's adaptation, cloth, gulls, fish, and the clouds' drift. Each
client keeps its own, so two players can see different gulls or fish, or a
cloud's shadow in different places.
Memory stays on the client, never affects play, and starts as if it had been
running, so joining or jumping shows no warm-up. Look for a form without memory
first.

Start: [exposure.rs](crates/browser/src/exposure.rs)

### One camera

One perspective camera, looking straight down, serves drawing, overlays, pointer
input and what hides what. Sea level maps evenly to the screen, so play stays
flat while things have height.

Start: [camera.rs](crates/browser/src/camera.rs)

### Settings are data

Changing a graphics setting changes values and sizes, never the shader
program, because building one freezes the whole browser.

Start: [graphics.rs](crates/browser/src/graphics.rs)

### Skipped work can be forced

When a shader skips work a pixel doesn't need, a test switch can still make it
run, so benchmarks show the worst view too. New skips join the same switch.

Start: `EVALUATE_ALL_BRANCHES` in
[scene-state.wgsl](crates/browser/src/shader/components/scene-state.wgsl)

## Network and page

### The newest state wins

Boat positions, views and similar state replace whatever is still waiting to be
sent or used, so a slow connection skips ahead instead of falling behind. What
must arrive, such as joining, goes over a reliable path.

Start: [server](crates/server/src/lib.rs)

### Rust runs the game, TypeScript runs the page

Rust owns networking, physics and drawing. TypeScript owns menus, settings and
input devices, sends commands to Rust and shows the small summary it gets back.

Start: [main.ts](web/src/main.ts)

## Hard limits

- **The server decides.** Clients send intentions and predict; they never
  report results. Otherwise a changed client could cheat.
- **The [protocol version](crates/protocol/src/lib.rs) covers more than
  messages.** Raise it whenever an old client would read a message, build the
  world or predict a boat differently from the server.
- **Simulation steps are fixed and never wait.** Frame rate, network and disk
  stay outside a step, or server and clients drift apart.
- **Cost and detail don't depend on the world's size.** Work out only what the
  boats and the view need around them, as the world may become much larger. The
  map of open water still covers the whole world and has to become local.
- **Boats keep double precision** in physics and in what the server sends.
  Rounding shows up as jitter far from the start of the world and as false
  corrections.
