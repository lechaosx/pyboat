# Architecture decisions

These choices constrain implementation. Algorithms, constants, schemas, and
calibration provenance belong beside their code; accepted behavior belongs in
tests. [PRODUCT.md](PRODUCT.md) owns player experience and future scope.
Use [source navigation](MAINTAINERS.md#source-navigation) to find implementation
and verification details.

**[Explicit]** means requested or clearly endorsed by the user.
**[Implicit]** means selected by an agent; passive acceptance does not change it.

## Runtime boundaries

- **[Explicit]** Rust gameplay runs natively on the dedicated server and as
  WebAssembly in the browser, sharing the same simulation.
- **[Implicit]** `simulation` owns runtime-independent physics, control, and
  canonical world geometry. `game` owns game policy, tuning, control composition,
  and procedural sampling. Transport serializes the canonical geometry type.
- **[Explicit]** Rapier 2D supplies native and WebAssembly rigid-body physics.
- **[Explicit]** The browser renderer uses Rust `wgpu` with WebGPU as its initial backend.
- **[Explicit]** Rust/WASM owns transport, decoding, replication, prediction,
  reconciliation, physics, and rendering. TypeScript/HTML/CSS own DOM presentation,
  exchanging commands, discrete events, and a small derived UI view with Rust.
- **[Implicit]** Web Audio synthesizes sound from a small derived world view;
  audio processing runs independently of rendering and shared simulation.
- **[Implicit]** The audio listener follows the player's boat or, while
  spectating, the view center at sea level.
- **[Implicit]** Lightning and thunder share client-generated events from the
  match seed, world clock, and weather at the source.
- **[Explicit]** Lightning enters shared illumination and exposure as the glow
  of the cloud around it, which lights the scene diffusely and shows in the
  water.
- **[Implicit]** A flash's light is its strokes' measured optical energy spread
  over the eye's integration time, since the eye sees a brief flash by its
  energy.
- **[Implicit]** Flashes occur at the rate that convective energy and rain
  set (Romps et al. 2014), once convection is strong enough to electrify
  oceanic storms (Cheng et al. 2021).
- **[Explicit]** JavaScript tooling runs on Node.js for ecosystem compatibility.
- **[Implicit]** Development follows the latest Node.js LTS line.
- **[Implicit]** npm manages JavaScript dependencies and scripts.
- **[Implicit]** TypeScript tooling tests use Node's built-in runner and native type stripping.
- **[Explicit]** Server and browser orchestration use asynchronous I/O wherever work may suspend.

## Hosting

- **[Explicit]** GitHub Pages hosts the game frontend.
- **[Explicit]** This repository deploys one backend on the Raspberry Pi.
  Other people may independently host servers and optional frontends.
- **[Explicit]** The backend address is a configurable hostname or IPv4 address
  covered by a matching browser-trusted certificate.
- **[Explicit]** A minimal NixOS host supplies generic rootless Podman and SSH
  deployment access. Application services and certificate renewal belong to
  this repository and deploy independently of the host configuration.
- **[Explicit]** Podman Compose invokes Podman directly through `podman-compose`,
  without a container API socket.
- **[Implicit]** Deployment selects an image by digest from GHCR and retains it
  locally for subsequent starts, so booting never selects a newer release.
- **[Implicit]** The ARM64 container shares host networking for direct UDP
  ingress. WebTransport terminates TLS in the game server.
- **[Implicit]** The frontend selects its backend address at build time so
  static hosting and game transport can use independent origins.
- **[Explicit]** Trusted certificate issuance and renewal are automatic.
- **[Explicit]** acme.sh manages certificates in a separate container. The game
  polls exported certificate contents and adopts valid replacements without
  restarting.
- **[Implicit]** Let's Encrypt runs on the backend host so private keys remain
  there throughout issuance and renewal.
- **[Explicit]** Frontend pushes to `master` deploy automatically and independently
  of backend releases. Graphics and UI updates preserve multiplayer
  compatibility with supported servers.
- **[Explicit]** Backend deployment uses a separate manual workflow. Dispatching
  it requests deployment and discards the game in progress.
- **[Explicit]** Certificate renewal preserves the running match and connections.
- **[Explicit]** Backend updates, host configuration updates, service
  restarts, and reboots remain deliberate.

## Authority and coordinates

- **[Explicit]** The dedicated server is authoritative; clients predict and reconcile.
- **[Explicit]** One validated cylindrical geometry governs simulation,
  prediction, reconciliation, render placement, interest, and replication.
  Longitude wraps around an equatorial reference origin; north-south position is
  unbounded, and minimum-image displacement wraps only longitude.
- **[Explicit]** Climate uses mirror-repeating latitude; celestial geometry uses
  continuous latitude phase to connect each descending band to the far hemisphere.
  Terrain and seeded fields retain the unbounded north-south coordinate. The
  thermally lagged daylight response reverses in descending bands and vanishes
  continuously at poles and in polar night.
- **[Explicit]** Canonical normalized east-west position is longitude. Local
  solar phase adds longitude to global day phase; season and lunar longitude stay global.
- **[Implicit]** Positive X is east/right and positive Y is north/up; input
  adapters convert down-positive device coordinates at their boundaries.
- **[Explicit]** Rigid-body state, integration, and collision coordinates use
  double precision to preserve small integration steps throughout world travel.
  Rendering precision is a separate interface choice.
- **[Explicit]** Replicated boat motion retains double precision so snapshot
  restoration preserves the public physics state without extra rounding.
- **[Explicit]** Cylindrical collision handling puts complete articulated boats
  in common planar contact charts selected by deterministic swept proximity.
  Chart changes preserve logical positions; solver contacts alone cause damage.
  Shared motion bounds and substeps protect the supported hull collision domain.
- **[Implicit]** One fixed-step world advances all boats and wrecks. Runtime
  adapters gather work before a synchronous tick and publish afterward;
  simulation never awaits external work.
- **[Implicit]** Project code owns intent, actuator effort limits, fluid loads,
  game rules, damage, and wreck policy. Rapier owns integration, joint actuation,
  collision response, and spatial queries.
- **[Explicit]** Distributed foil forces use local motion relative to wind or water.
- **[Explicit]** Foils retain intrinsic centroid-spin added inertia through
  stock rigid-body yaw inertia. Omitting normal added mass and its coupling
  to rotation is a deliberate cost compromise, including in collisions;
  retaining this energy term does not guarantee closer complete trajectories.
- **[Explicit]** A future normal added-mass model's ambient-acceleration input
  uses wave-phase derivatives with amplitude and direction held fixed; wind
  and current acceleration are omitted. This approximation retains the dominant
  tested wave response at low computation and maintenance cost.
- **[Explicit]** A floating hull takes the Froude–Krylov load of the waves'
  water acceleration averaged over its waterplane, and that load's yaw moment.
- **[Explicit]** Spatial-gradient loads are deferred until further wave and
  current model development.
- **[Explicit]** Rendered and collision hull geometry agree.
- **[Explicit]** Destruction removes the controller while retaining bodies,
  momentum, fluid forces, and collisions. Spectating falls back to the owned wreck
  when no live target is selected, and to the live match once it founders.

## Procedural contracts

- **[Explicit]** Environment models are deterministic, stateless, locally
  plausible queries rather than global climate, fluid, storm-lifecycle, or basin solves.
- **[Explicit]** The world's physical models follow the structure of the
  governing physics, with its dependencies and published constants, so they
  largely calibrate themselves. Each aims for the most realism per complexity.
- **[Explicit]** A more physical model may replace a simpler one at equal or
  higher cost when the added cost earns its keep, especially where the simpler
  model falls short of gameplay needs.
- **[Explicit]** Departures from that physics are deliberate compromises,
  acceptable where the world lacks the physical cause, its caricatured
  proportions make the physics read wrongly, or a physical model costs more than
  it earns, especially where its detail serves no gameplay need. Each is named
  beside its code with what it stands in for.
- **[Explicit]** Weather wets ground from its current state alone, with no
  memory of past rain: ground is wet where surface air condenses or the
  weather can rain, and dew lasts from nightfall until the morning's sunlight
  evaporates it.
- **[Implicit]** `game` is authoritative for terrain, atmosphere, tides, shelter,
  and depth; native and WASM sample match seed, tick, and world position.
- **[Explicit]** Clients receive seed and geometry as procedural-world data.
  Snapshots synchronize boats rather than sampled fields or model parameters.
- **[Explicit]** Every seeded spatial field joins in value and gradient across
  longitude and continues without repetition north-south. Coordinate wrapping
  alone cannot make an ordinary noise field periodic.
- **[Explicit]** Noise basis is a fixed semantic choice per field and octave,
  independent of geometry. Broad terrain/tide use longitude-circle embeddings;
  evolving weather adds noise time; fine relief and material detail use periodic
  triangular simplex. Preserve local metre scales when dimensions change;
  changing octave partition requires explicit, profiled retuning.
- **[Explicit]** Generators remain portable between Rust and WGSL through
  reproducible hashing, coordinates, constants, and mirrorable arithmetic.
  Shared queries agree within narrow numeric tolerance and preserve categorical
  boundaries outside it; bitwise CPU/GPU floating-point identity is unnecessary.
- **[Explicit]** Seeded noise and cell hashing that WGSL mirrors uses 32-bit
  integer arithmetic, which WGSL supports natively.
- **[Implicit]** Seeded fields mix both words of the 64-bit match seed into
  their keys, so worlds stay distinct across the full seed range.
- **[Implicit]** WGSL mirrors authoritative terrain and short environment
  derivations; Rust governs when a rendering approximation differs.

## Terrain and physical environment

### Terrain

- **[Explicit]** Terrain is a continuous multiscale seeded field in physical
  metres; reefs and rocks are field features. Open-sea connectivity is measured
  statistically across seeds, not structurally guaranteed. Metre-scale physical
  relief may affect depth and grounding; finer detail is appearance-only.
- **[Explicit]** Land and sea relief, outcrops, and material cover share
  geological causes across the shoreline and into inland terrain.
- **[Explicit]** Terrain materials compete as continuous physical cover
  capacities rather than categorical IDs or inferred boundary distances.
  Vegetation starts above the astronomical intertidal band; snow overlays color
  and detail.

### Atmosphere and climate

- **[Explicit]** Primary climate/atmosphere is separate from derived weather.
  Latitude, season, and local solar time provide the baseline; seeded fields
  supply anomalies. Derived values have no override path.
- **[Implicit]** The primary moisture field is total water.
- **[Implicit]** Surface humidity's saturation is over water at and above
  freezing and over ice below, as in the observed humidity that calibrates
  total water.
- **[Implicit]** Cloud is mixed-phase from freezing to well below it, with a
  liquid share by temperature that weights its saturation and latent heat, so
  cloud and rain vary continuously as air cools through freezing.
- **[Implicit]** Total water scales with saturation at the temperature of the
  air mass above the surface layer, without the daily cycle.
- **[Explicit]** The weather's surface air takes the temperature of the open
  sea beneath or around it less the observed mean air–sea difference by
  latitude and season.
- **[Explicit]** Over open water the weather's surface air takes a marine share
  of its air mass's anomaly: the sea pins it while the air mass above keeps its
  own.
- **[Explicit]** The surface air lies on the surface layer's neutral
  logarithmic temperature profile between the sea and that air mass, so air
  warmer than the sea is moister for its temperature and saturates into fog
  over colder water. Compromise: stable warm advection steepens the real
  profile, so fog over cooler water is rarer than observed.
- **[Explicit]** Sea ice insulates the air from the water, so over it the
  weather's surface air takes the land climate's, blended with the air over
  open water by the climate's open-water share. Compromise: the land climate
  stands in for air over sea ice.
- **[Implicit]** The weather's surface air follows the open ocean's daily
  temperature range, over islands too, since the weather has no land flag.
- **[Implicit]** The ground keeps the land climate: ground temperature, snow,
  ground wetness and the thermals' warming.
- **[Explicit]** The land climate's daily cycle is the observed first harmonic
  of land air temperature by local solar hour, in proportion to the day's
  first harmonic of sunlight, so it follows the seasons and vanishes in polar
  night; the seeded anomaly supplies the passing air masses that widen each
  day's own range.
- **[Explicit]** The air mass's anomaly spreads by season: its tails narrow in
  summer and widen in winter, as observed afternoon land temperatures do.
- **[Implicit]** At each latitude the air mass's anomaly spreads as widely as
  observed afternoon land temperatures do about their latitude's mean, so it
  holds the differing climates of places there as well as passing weather.
- **[Explicit]** The surface air's ratio of total water to saturation has the
  mean and spread of observed marine surface humidity by latitude.
- **[Implicit]** The lifted air's low cover and all cloud water come from a
  statistical cloud scheme of total water's unresolved spread about saturation.
- **[Implicit]** The cloud scheme evaluates surface air that ascent lifts and
  that cannot sink below the ground.
- **[Implicit]** Rain comes from the autoconversion of that cloud water.
- **[Explicit]** Low cloud includes the stratus of a boundary layer capped by
  an inversion, whose cover grows with the estimated inversion strength (Wood
  and Bretherton 2006) from an observed 700 hPa temperature climatology plus a
  share of the surface air mass's anomaly, and overlaps the lifted air's cloud
  at random.
- **[Explicit]** The boundary layer's stratus holds no cloud water, so it
  never rains, a compromise: real stratocumulus often drizzles.
- **[Explicit]** Rain's rate maps the rain index by quantile onto observed
  ocean rain rates, a compromise until clouds gain the depth that sets a rate.
- **[Implicit]** Surface air rises and sinks with the convergence of the
  resolved surface wind through the boundary layer, as mass continuity
  requires, for one e-folding of the convergence, strain, and pattern evolution
  that carry it out of the zone or dissolve it, so its displacement stays
  within the layer's depth and cyclone centres lift most.
- **[Explicit]** Air advancing across the isotherms of the weather and the
  climate glides up or down sloping isentropes, which stretch or squash the
  boundary layer as convergence does.
- **[Implicit]** Surface air lifted to its condensation level glides on along
  the moist isentropes above it.
- **[Explicit]** Moist convection, which mixes upper wind into surface gusts,
  needs surface air lifted toward its condensation level.
- **[Implicit]** Over land, afternoon thermals lift surface air to the top of a
  mixed layer that the day's warming grows against the free troposphere's
  stability, and rendered cumulus take their low cover from that air.
- **[Explicit]** Rendered cumulus over land organise with the instability of
  the land's air, which the day heats; over water, with the weather's.
- **[Explicit]** Convective gusts use the resolved ascent, not the afternoon
  thermals, so gameplay wind does not depend on them.
- **[Implicit]** Authoritative low cloud and rain use the resolved ascent; the
  thermals' lift would overcast almost every afternoon island and rain heavily
  on it.
- **[Explicit]** Wind derives from shared atmospheric causes rather than an
  independently generated vector field.
- **[Explicit]** Pressure-driven wind keeps the pressure gradient's speed and
  crosses the isobars toward low pressure at the angle Earth's friction-slowed
  boundary layer has at its latitude, continuously through the equator.
- **[Explicit]** Sea-level pressure departs from its mean by the gradient that
  the same friction-slowed boundary layer needs to drive that wind on Earth, at
  the world's 1:625 reduction, so systems of equal wind deepen with latitude.
- **[Explicit]** Latitude climatology and meridional climate-pressure scale follow
  world height; zonal climate scale and synoptic/local system sizes stay fixed.
  Midlatitude variance transfer and zonal coherence preserve total transient wind energy.
- **[Explicit]** Pressure systems strengthen in each hemisphere's winter: their
  variance follows the season of the climate's baroclinicity and keeps its
  annual mean at every latitude.
- **[Implicit]** The seasonal swing is that of the hemisphere's mean squared
  meridional gradient of the observed 700 hPa climatology, the squared Eady
  growth rate at fixed static stability, which eddy energy follows through the
  year; it reaches each latitude as the land climate's seasons do.
- **[Explicit]** Authoritative wind shelter samples land near requested positions.
  Production surface rendering uses unsheltered wind; the lab may show approximate shelter.
- **[Implicit]** Shelter and long terrain shadows share island-scale blockers;
  fine depth relief does not multiply each shelter ray's cost.

### Ice and ocean

- **[Explicit]** Tide response models unresolved basin dynamics independently of
  terrain. Bathymetry affects depth, while astronomical tide affects authority,
  prediction, and the rendered shoreline.
- **[Explicit]** Climate-derived ice extends the authoritative solid surface
  used by depth and grounding. WGSL renders that same immovable body with a sharp
  water boundary, and the calibrated polar climate remains frozen through summer.
- **[Explicit]** Sea-surface temperature follows the observed zonal-mean sea
  surface by latitude and season, averaged over both hemispheres.
- **[Explicit]** Below seawater's freezing point, the water temperature holds
  the heat deficit that sea ice stands for. Its polar values are calibrated to
  observed ice concentration, and the sea surface stays at freezing.
- **[Explicit]** Ocean motion enters the same water-relative load path on the
  authoritative server and predicting client.
- **[Implicit]** Boat dynamics remain planar: the waves' horizontal motion and
  pressure carry and turn boats; capsize, refraction, and diffraction are
  outside the model.
- **[Explicit]** Hull, keel, and rudder take the waves' orbital velocity
  averaged over the hull's waterplane at the surface.
- **[Implicit]** A boat's water velocity includes the mean drift its heave
  through the orbital velocity's vertical shear adds, so a boat that follows
  the water keeps the waves' Stokes drift.
- **[Implicit]** A hull rides the sea without motion of its own: its heave,
  pitch, and roll are the plane fitted to the surface over its waterplane.
- **[Explicit]** A boat's depth is the still water's plus the whole sea, swell
  included, fitted over its hull, so boats ground in troughs.
- **[Implicit]** Rendering takes ocean wave modes and their clock phases from the
  authoritative Rust modes, computed once per frame in double precision relative
  to the view centre; shaders evaluate only position-dependent terms and local
  amplitudes.
- **[Implicit]** A per-frame grid anchored to world coordinates holds the sums
  of the wind sea's bands that its spacing resolves, each texel at its own sea.
  The scene reads those bands from it, scaled by each pixel's depth limit, and
  sums only the shorter bands per pixel.
- **[Implicit]** The wave grid is written and read only while the sea under the
  view centre's wind reaches the bands it holds; otherwise every band stays per
  pixel.
- **[Implicit]** The wind sea is the fully developed sea of the local unsheltered
  pressure wind, a compromise that gives the caricatured weather systems Earth's
  size and lifetime.
- **[Explicit]** A background swell from storms beyond the world's scale runs
  through all water. Its height, period and direction follow a measured swell
  climate by latitude and season and wander slowly around it.
- **[Explicit]** Both hemispheres share one swell climate, half a year apart,
  because the planet is symmetric.
- **[Explicit]** The swell wanders in steepness and period, and its height
  follows from them, so long swell is high swell; at each latitude its
  steepest swell is as steep as measured.
- **[Explicit]** Each component of the sea takes the larger of the wind sea
  and the swell, so neither counts twice.
- **[Explicit]** The swell shapes the sea's state and the boats' motion, but
  the drawn surface shows only the wind sea.
- **[Implicit]** Wave modes are one fixed seeded table whose eastward wavenumbers
  fit the world's width. Each point weights them by its wind sea's and swell's
  directional spectra, each band holding its spectral variance exactly.

## Rendering and lighting

### Surface rendering

- **[Explicit]** Sail presentation uses a three-dimensional surface; the whole
  scene, relief and sails included, is seen in perspective from one camera
  while gameplay dynamics remain planar.
- **[Explicit]** Standing-rig geometry limits boom travel.
- **[Implicit]** Sail contact with stays is a presentation compromise: free cloth
  bends within the stays' height-dependent angular clearance while its mast and
  boom attachments stay fixed.
- **[Explicit]** One camera, like a drone, looks straight down at the view
  centre from a fixed height above mean sea level; zoom changes only its focal
  length. The playground deliberately lets its height and field of view vary.
- **[Explicit]** The camera's rectilinear lens images sea level as a uniformly
  scaled chart, so gameplay overlays, input and interest keep their sea-level
  mapping; boats project from their height.
- **[Implicit]** The camera height is the upper field's lowest cloud height,
  the highest that keeps every upper cloud above the camera.
- **[Explicit]** A depth pass rasterizes the broad landform grid from the
  camera, and the full-screen scene passes shade the point each pixel's depth
  names.
- **[Implicit]** Each pixel shows the first surface its eye ray meets on the
  broad landform grid; finer relief takes the broad surface's parallax.
- **[Explicit]** Boats are drawn afloat on the drawn surface and tilted by the
  whole sea fitted over their hull, or resting on the ground beneath them.
- **[Explicit]** Drawn boats take the drawn waves filtered by the scene's pixel
  footprint, so render scale does not change what hides them.
- **[Explicit]** A boat hides where the surface the scene shows through a
  pixel stands higher than it.
- **[Explicit]** Lighting and composition use linear color, followed by exposure,
  tone mapping, and display encoding shared by gameplay and the playground.
- **[Explicit]** SDR output is dithered so gradients do not band.
- **[Implicit]** The dither is triangular-PDF of one output step in the
  display-encoded space the output quantizes in, fixed to the screen, so it adds
  no frame-to-frame change.
- **[Implicit]** Dither is limited to SDR: the HDR canvas's half-float steps lie
  below what a display shows.
- **[Explicit]** Each part of the view adapts to the light falling on the
  scene around it, pooled over the eye's adapting field: sunlight and
  moonlight through cloud, storm, and landform shadows at their incidence,
  clear-sky and canopy light, and the night sky. The eye sees each surface's
  reflectance against that light, so coasts, snow beside water, and boats
  leave no halos; the compromise ignores the glare of bright surfaces such as
  snow and Sun glint, to which real adaptation also responds. Full dark
  adaptation under a clear moonless sky bounds it.
- **[Explicit]** Adaptation stays independent of surface color. Its field is a
  fixed visual angle of the view, so a wider view pools more of the world, as
  an eye looking through a wider lens would: small and medium cloud shadows
  keep their contrast while storms, large decks, and the terminator partly
  adapt.
- **[Implicit]** The view subtends the same visual angle on every device, that
  of a full-HD desktop display at arm's length.
- **[Explicit]** The first visible world frame initializes the eye settled to
  its local field. Loading frames preserve history, as does joining a boat in
  an already visible world.
- **[Implicit]** Adaptation is retinal: each part of the screen adapts
  gradually to the adapting field there and keeps its state in place as the
  view pans, so a part panned from daylight into night starts dark while a
  part still in daylight keeps its look.
- **[Implicit]** The adapting field pools the mean light over its extent, as
  CIE defines adapting luminance and as light scattered within the eye adds,
  so a field half in daylight adapts to about half of daylight.
- **[Implicit]** Vision retains separate neural and pigment histories so the
  intensity and duration of prior illumination affect recovery in darkness.
- **[Implicit]** Adaptation to darkness is slower than adaptation to bright light.
- **[Implicit]** The eye adapts to the color of the light falling on the scene,
  pooled over the same adapting field as its brightness, and never to surface
  colors.
- **[Implicit]** Chromatic adaptation follows CIECAM16: its cone gains carry
  the adapting light's color toward the display's white by the degree of
  adaptation that the adapting luminance sets.
- **[Implicit]** Chromatic adaptation evolves independently of the histories
  that govern sensitivity to brightness.
- **[Explicit]** Scene light keeps the physical ratios of daylight, twilight,
  moonlight, and starlight. The eye's rod and cone responses govern visibility
  and color as illumination falls, including loss of unlit detail.
- **[Explicit]** The display shows the brightness and color the eye model
  perceives as display brightness and color, so what the adapted eye sees as
  neutral shows as the display's white, alike for SDR and HDR below diffuse
  white; HDR only adds headroom above it. The viewer's own viewing conditions are unknown and stay
  outside the model.
- **[Explicit]** The view carries no glare veil from intraocular scatter. The
  viewer's eye scatters the light the display shows, and the light beyond the
  output's peak leaves no noticeable veil even in its strongest case, Sun glint
  on near-calm water under a clear, high Sun.
- **[Implicit]** Spatial detail follows a measured steady acuity relation,
  using a narrow mean of visible physical luminance so illuminated surfaces
  retain more detail than dark surroundings. This current stimulus is separate
  from the material-independent adapting history; its instantaneous acuity is
  an approximation during changes in illumination.
- **[Implicit]** World and boats share spatial vision before the display
  shoulder and encoding, preserving coverage and common SDR/HDR filtering.
  Visibility inspection views retain unfiltered detail for examining materials
  and lighting.
- **[Implicit]** A virtual daylight observer maps the eye response to the
  display with zero black and the calibrated daylight palette. Its inverse
  color response uses positive receptor coordinates so rod-dominated colors
  approach achromatic continuously, including pure RGB primaries.
- **[Explicit]** Boats and the windsock take current scene illumination before
  the shared eye response; adaptation history changes perception, not incident light.
- **[Implicit]** Painted hulls use shallow relief for lighting and the sheer
  for occlusion by water and terrain. Cloth and spars take light on their
  three-dimensional geometry, and flat fittings retain planar lighting surfaces.
- **[Implicit]** Boat shadows use one local direction for each celestial source.
  Direction variation across wide views or small worlds remains approximate.
- **[Explicit]** A fullscreen pass composes terrain and materials at each
  rendered world position and reconstructs environment fields there from a
  per-frame grid anchored to world coordinates, with spacing matched to the
  fields' finest detail. Physics samples where needed; a view-center weather
  sample never supplies the surface scene.
- **[Implicit]** The scene's environment grid covers the view alone.
- **[Implicit]** Cloud shadow texels read what the weather under each cloud
  sets for it from a coarser cloud weather grid, whose window covers every such
  read by construction.
- **[Implicit]** Ground-sky exchange reads its regional conditions from the
  cloud weather grid, whose window also covers the view.
- **[Implicit]** The scene's environment grid stores seeded noise and the terms
  inseparable from it, such as latitude-dependent pressure scaling; analytic
  terms applied afterwards, such as temperature climatology and solar phase,
  stay per pixel.
- **[Explicit]** The scene's environment grid stores the surface gusts'
  velocity whole, weather terms included, rather than evaluating it per
  pixel, where it lowers the illumination pass's occupancy.
- **[Implicit]** Per-frame field grids have fixed texel budgets; windows too
  wide for one coarsen its spacing along each overflowing axis instead of
  allocating more memory.
- **[Implicit]** Each occluder layer also has a total texel budget; a layer
  over it coarsens its finer axis first.
- **[Implicit]** An occluder layer keeps its previous spacing until a finer one
  fits well within its budgets, so a window crossing a threshold while the
  camera pans changes lattice once.
- **[Explicit]** One surface normal combines authoritative relief with visual
  material detail before celestial lighting.
- **[Explicit]** Water rendering evaluates current, wave height, and wave slope
  from shared local causes. Fine surface breakup changes appearance alone, rides
  the waves' orbital motion as the boats do, and has fixed cost independent of
  world size.
- **[Explicit]** Whitecaps are a seeded space–time process of breaking events,
  so foam needs no history and the first frame shows a sea that has been
  running.
- **[Explicit]** Whitecaps gather on the drawn dominant crests, with the active
  coverage's measured modulation by those waves, conserving mean coverage.
- **[Explicit]** Whitecap coverage follows Monahan and O'Muircheartaigh's power
  law of wind speed, saturating smoothly at the plateau Holthuijsen et al.
  measured.
- **[Explicit]** Breaking segments take the lengths Gemmrich et al. measured,
  whatever their waves' length.
- **[Explicit]** Fresh foam rides forward with the breaking crest and leaves
  foam behind, which stays where it is left and ages from then.
- **[Explicit]** Aging foam opens into holes, so fresh foam is solid and aged
  foam a net with open water between.
- **[Explicit]** Foam drifts with the whole surface drift and the current.
- **[Explicit]** Foam is lit on the water's surface like land: its sides are
  lit and shaded, and it takes every shadow.
- **[Explicit]** Fresh foam hides the water's reflection and body beneath it;
  aging foam lets them through the holes that open in it and partly through
  the thin film it leaves.
- **[Explicit]** At close zoom, foam casts a short shadow that removes the
  glint beside it.
- **[Implicit]** The client keeps each known boat's recent track through the
  water.
- **[Implicit]** A boat first seen is taken to have sailed straight through
  the water at its present velocity, so its wake is whole on the first frame.
- **[Implicit]** Each track sample leaves out the waves' orbital
  displacement when it was taken, and the wake is drawn with the present one
  at the boat's bow, so its foam rides the waves as the boats do.
- **[Implicit]** A wake's foam is a closed form of the time since the hull
  passed and the distance from its track, so it drifts with the water.
- **[Implicit]** A wake's foam fades in two stages: dense foam as its bubbles
  rise, and a thin film, which the sea's surface films hold, about ten times
  slower.
- **[Implicit]** A wake's dense foam reflects as fresh foam does and its film
  as thin foam does, so its whiteness falls as the film takes over.
- **[Implicit]** The eddies behind a hull spread its wake's foam as the
  turbulent wake widens with the distance the hull has gone since, keeping
  the foam's amount.
- **[Implicit]** The eddies swirl the net a wake's foam gathers into as they
  spread it.
- **[Implicit]** The white water beside a hull lies along the hull as it is
  now and eases onto the bow's track behind it, so it stays beside the hull
  as the stern skids in a turn.
- **[Implicit]** A hull's white water follows the share of its wave-making
  power that breaks, through the energy breaking dissipates per volume of
  bubbly water; the pressure patch carrying its weight gives that power.
- **[Implicit]** Bow spray is drawn as foam on the water at the bow, a
  compromise: at a dinghy's speeds it rises centimetres and lasts under a
  second.
- **[Implicit]** A per-frame wake pass draws every known boat's track into a
  view-anchored field at half the scene's resolution, where white water over
  other white water passes its light as it passes the water's; the scene
  reads that field.
- **[Implicit]** Intertidal ground keeps its composition as the tide covers
  it; below the beach the bed is rock and sand, which covers it in proportion
  to the beach's sediment against the share of time the wave climate moves it,
  on slopes up to sand's angle of rest.
- **[Implicit]** One brown cover of seaweed, turf, and coral, which look alike
  from above, covers rock beneath low water at every depth the view shows: the
  clear water lights those beds above what they need.
- **[Implicit]** Kelp mats grow over rock within the kelp's depths where the
  warmest season's water is cool enough for kelp and no sea ice forms, and
  never trail over the sand downstream of such rock, a compromise: each texel
  of the bake is composed alone.
- **[Implicit]** The bake holds the kelp's rest pose: mat density, cover, blade
  brightness and the share of lower blades, streaming along the climate's
  dominant wave direction, a compromise: real mats follow the present waves
  and current.
- **[Implicit]** The kelp's rest pose takes the land detail's layer on beds
  below the reach of any tide, where no land reads it, so the bake needs no
  more memory; the kelp's shallow fringe thins from below that depth
  instead of from its own shallowest.
- **[Implicit]** Kelp is a layer under the water's surface, dense mat near the
  surface and thin fringes deeper, seen through the water's own body,
  reflection and glint; it tints only itself.
- **[Implicit]** Kelp sways by the drawn wind sea's surface excursion, which the
  wave grid holds, thin fringes freely and dense mat about half as far.
- **[Explicit]** The kelp's shadow on the Sun's beam is drawn into the
  bed-light map, so it shares the caustics' refraction.
- **[Implicit]** Each of the map's beams keeps the share of its light the mat's
  density passes where the beam crossed the canopy, which floats and sways as
  the kelp above the beam's bed point does.
- **[Implicit]** The Moon's beam and the sky's light take the canopy straight
  above the bed: the mat's density shades the Moon's beam and half of it the
  sky's light, a compromise.
- **[Implicit]** Lower blades lie in the shade of the blades above them.
- **[Implicit]** The bake marks where the climate lets kelp grow within shadow
  reach, and the scene and the bed-light map take none of the kelp's
  branches elsewhere.
- **[Implicit]** The bake holds the kelp only while it is drawn, so settings
  without it pay none of its cost; turning it on or off rebakes the view.
- **[Implicit]** Seaweed and barnacles cover rock across the astronomical
  tide's band, and black lichen the rock above it, up to the reach of the
  run-up of the wind and swell climates' mean seas.
- **[Explicit]** Sand carries wave ripples of the length and height that
  measured ripples take from the near-bed orbital motion and the grain,
  averaged over the wind climate's seas that ripple it: seas that wash ripples
  out leave the bed to the next waning sea, and ripples last through calms.
- **[Implicit]** Ripples scale with the share of time the tide covers the
  sand, a compromise: real flats keep ripples through exposure, and swash
  planes them near the waterline.
- **[Explicit]** Ripple crests lie across the waves at the bed, which the bed's
  depth contours refract toward them as it shoals; on level beds they follow a
  seeded storm direction, a compromise.
- **[Implicit]** Where the storm runs down the slope, ripple crests turn
  onshore in proportion to its heading along the contours, so they turn
  continuously as the contours turn, a compromise: real waves wrap around the
  land into its lee.
- **[Explicit]** Ripple crests fork and end as often, per ripple length of
  crest, as in measured ripple fields.
- **[Explicit]** Seabeds feel only the local wind sea, as if sheltered from
  swell.
- **[Explicit]** Wave run-up takes the wind sea and the swell together.
- **[Implicit]** Wet ground returns light as the bed beneath water does under
  no depth, so level ground keeps its brightness as the tide covers it.
- **[Implicit]** The bed beneath water takes its relief light from the beams
  refracted through level water.
- **[Implicit]** The light the water's surface reflects back down lands over
  twice the depth it returns from away, the bed's depth or, in stirred water,
  the attenuation length, so it carries the bed's relief, which that
  neighbourhood shares, and level light where caustics and boat shadows
  narrower than it average out.
- **[Implicit]** Sunlight reaches the bed through the drawn waves: each frame a
  map of the view gathers every drawn facet's refracted beam where it meets
  the bed, so the light focuses into caustics, spread by the slopes no pixel
  draws and by the Sun's disc; only the share the particles leave within their
  forward peak keeps them.
- **[Implicit]** The map filters each drawn wave by the spread the undrawn
  slopes give the beam at the bed, as a pixel's footprint filters the waves it
  draws.
- **[Implicit]** Moonlight lights the bed evenly: its caustics stay below what
  the night eye sees.
- **[Explicit]** Caustics are a fine graphics setting; without them the bed
  takes level water's light.
- **[Implicit]** Kelp is drawn only with caustics, whose map holds its shadow,
  so the caustics setting carries it rather than a fine setting of its own.
- **[Explicit]** The caustics setting's detail trades the size of the map's
  grid cells, which the faintest net of caustics needs small, against the
  map's cost.
- **[Explicit]** The view meets the bed's ripples, and the light and shadows
  on the bed, where the eye ray refracted through the pixel's drawn facet
  reaches the bed; the bed's colour, depth and cover stay beneath the pixel, a
  compromise.
- **[Implicit]** The view refracts to the bed only with caustics, the drawn
  waves' other refraction at the bed, so the caustics setting carries it
  rather than a fine setting of its own.
- **[Implicit]** The ripples the refracted view meets are those beneath the
  pixel moved in phase, as a sinusoid of one ripple length whose phase the
  relief's gradient and its derivative give, so the bed is read only beneath
  the pixel; ripple forks and ends stay in place, a compromise.
- **[Implicit]** The slopes no pixel draws blur the bed's relief and light
  by (1 − 1/n) of the depth times their spread, so ripples beyond the waves'
  focal depth fade into a mottle.
- **[Implicit]** A boat's shadow removes each beam's glint where it falls on
  the water's surface; the water's body takes the beam the bed and the column
  receive.
- **[Implicit]** Under water, a boat's shadow on the Sun's beam is the boats'
  cover of the water's surface where the beam crossed it, read from a
  mip-filtered map of that cover.
- **[Explicit]** The bed's boat shadow is drawn into the bed-light map, so it
  shares the caustics' refraction.
- **[Implicit]** Each of the map's beams keeps the boats' cover where it
  crosses level water's surface, and the slopes no pixel draws blur the
  shadow.
- **[Explicit]** Every caustics setting draws the map where a boat's shadow
  falls on a bed the water shows.
- **[Implicit]** Without caustics only the wave grid tilts the map's beams and
  the bed keeps level water's light, a compromise: the shadow moves with the
  long waves but not with the chop.
- **[Implicit]** Light that particles scatter within their forward peak keeps
  a boat's or the kelp's shadow; light they scatter wider spreads it on the
  bed as small-angle diffusion does, and lights the column unshadowed, a
  compromise.
- **[Explicit]** The column takes a boat's shadow along the Sun's beam,
  weighted by the depths from which it returns light toward the view, so in
  stirred water the shadow lies beside the hull near the surface and in clear
  water it fades along a long slant.
- **[Explicit]** Moonlight under water takes a boat's shadow where it falls on
  the water's surface, a compromise: moonlit boat shadows are barely visible
  to the night eye.
- **[Implicit]** Ground the water uncovers stays wet, drying with the
  clear-sky sunlight it has received since the water left it.
- **[Implicit]** Wave run-up raises the reach that wets the shore.

### Celestial and cloud light

- **[Explicit]** Sun and Moon are independent directional sources. Diffuse light
  combines clear sky, regional canopy underlight, and the light ground and sky
  exchange, and illuminates surfaces and visible clouds; lower clouds do not
  supply ambient light.
- **[Explicit]** Ambient light is evaluated per pixel rather than read from
  field grids.
- **[Explicit]** Regional canopy fraction and cloudy-sky optical thickness come
  from weather causes at the receiver, the deck's from broad ones and the
  boundary layer's stratus from the surface air's, independently of overhead
  texture and directional shadow samples. Taken under each deck, the
  regional fraction governs only deck and overcast cover; cumulus cover follows
  local convective triggers at each cloud's own position. Ambient
  aerosol/scattering remains regional; direct Sun/Moon colors retain local
  humidity, rain, and aerosol response.
- **[Explicit]** The regional canopy's deck is the cloud of the surface air
  that ascent lifts, joined by the boundary layer's stratus at random overlap;
  the authoritative upper cloudiness is that cover.
- **[Implicit]** The deck takes the ascent of the climate pressure band alone,
  which is broader than the sky a receiver sees beneath the deck. Compromise:
  rain that finer ascent lifts can fall beneath a clear canopy.
- **[Implicit]** The deck's optical depth is its lifted cloud's adiabatic water
  path, at ISCCP's effective radii for liquid and ice.
- **[Explicit]** Clear-sky diffuse light fades continuously through twilight
  as the planet's shadow rises through the air above each receiver, for the
  Sun and the Moon alike. The air's scale height keeps Earth's ratio to the
  planet's radius, so twilight spans the same depression of the light on every
  world size.
- **[Implicit]** Light scattered more than once into the planet's shadow keeps
  a fainter twilight after the shadow has risen through most of the air.
- **[Explicit]** As a light sinks below the horizon, clear-sky diffuse light
  turns continuously bluer toward the measured twilight colour, for the Sun
  and the Moon alike.
- **[Implicit]** That bluing comes from ozone: the rays still lighting the air
  above the planet's shadow cross the layer's Chappuis absorption a second
  time.
- **[Explicit]** Lunar diffuse light follows the Moon's phase and eclipse.
- **[Implicit]** A solar eclipse dims clear-sky light with the uncovered share
  of the Sun's disc, as it dims the beam, down to the light measured under
  totality.
- **[Implicit]** The eclipsed Moon reflects sunlight that the spectral
  clear-sky model reddens along twice the horizontal path, at the luminance
  of the Moon's own colour.
- **[Explicit]** Thin canopy approaches clear sky, moderate canopy scatters
  available celestial light, and thick canopy reflects most of it back to space.
- **[Explicit]** High ice cloud's diffuse effects belong in canopy and sky
  diffusion; its direct shadow comes from the upper field.
- **[Implicit]** Clear-sky light on level ground follows a physical clear-sky
  model of each light's height, and its split into direct and diffuse light
  also follows the regional turbidity. Moonlight is sunlight scaled by the full
  Moon's ratio to sunlight, the Moon's phase law, and its eclipse, and splits
  the same way.
- **[Implicit]** Clear-sky light's amount and colour follow the light's height
  above the receiver's local horizontal, as on Earth, whose horizon dips little
  at hill and cloud heights. Its direct part on level ground is each beam's
  light on a surface facing it, projected on that horizontal; the rest
  arrives diffuse.
- **[Implicit]** Each beam reaches a receiver as on Earth. Below the receiver's
  local horizontal it crosses the air along its grazing path, so it dims and
  reddens continuously until its disc sets behind the horizon the receiver's
  height has on Earth, lighting only surfaces tilted toward it.
- **[Implicit]** Land relief takes each beam by Lambert's law and the sky's
  light by an isotropic sky's view factor.
- **[Explicit]** Relief lights land, the bed beneath water, and sea ice at its
  true slopes, so shading agrees with the landform shadows and the perspective
  that give the view its depth.
- **[Explicit]** Water's surface reflects toward the drone camera by Fresnel's
  law from facets whose slopes follow Cox and Munk's clean-sea statistics at
  the surface wind: it mirrors the sky, and each beam glints through the
  shadows that beam casts.
- **[Implicit]** Waves shadow each beam's glint and hide it from the view as
  Smith's statistics give for the water's whole slope distribution, averaged
  over the waves' heights.
- **[Implicit]** The reflected sky takes no wave shadowing or masking: the
  drone camera sees it mirrored well above the horizon, where both vanish.
- **[Explicit]** Water's slopes keep their physical scale.
- **[Explicit]** Short waves that the wave modes leave out hold equal slope
  variance per octave below the spectrum's peak, as in Phillips' saturation
  range. Waves shorter than any octave a pixel draws always keep their share;
  the drawn octaves share what those and the resolved modes leave of Cox and
  Munk's total.
- **[Explicit]** The drawn short waves are per-band periodic tiles of a
  continuous seeded spectrum, recomputed each frame on the GPU by an inverse
  FFT from phases that advance in closed form in time, so each wave travels
  at its own speed.
- **[Explicit]** A variance-preserving random tiling, Heitz and Neyret's
  blend of offset copies, hides each tile's period.
- **[Implicit]** The random tiling runs only where the view is long enough to
  show a tile's wave twice.
- **[Implicit]** The tiles take the direction and spectral peak of the
  sustained wind at the view centre, a compromise: the local wind still sets
  their slope variance and the unresolved facets.
- **[Explicit]** The tiles spread their waves' directions as measured:
  unimodal about the wind near the spectrum's peak, and bimodal for shorter
  waves, whose two lobes part further from the wind as waves shorten, as
  stereo video of free short waves shows. One measured young wind sea stands
  for every wind and wave age, a compromise.
- **[Explicit]** Waves shorter than those measurements turn back toward the
  wind as far as the short waves need to split what the wave modes leave of
  Cox and Munk's slopes along and across the wind.
- **[Implicit]** The pixel's footprint filters each wave of a tile's spectrum
  as it filters the wave modes.
- **[Implicit]** The tiles move with the whole sea's orbital displacement at
  the view centre, a compromise: the whole view takes the centre's
  displacement.
- **[Implicit]** The spectrum's peak is the wind sea's, and never shorter than
  the octaves' longest wavelength, a compromise: the octave layout stands in
  for gravity waves that outlast a calm of the local wind, where a real
  spectrum falls off above its peak.
- **[Explicit]** Gusts roughen the water: Cox and Munk's total takes the
  gusting surface wind.
- **[Implicit]** The wave modes and the short-wave tiles' level follow the
  sustained wind, so a gust's roughness stays unresolved.
- **[Explicit]** Rain roughens the water: the slope variance of its ring
  waves, as measured in natural rain, adds to Cox and Munk's clean-sea total.
- **[Explicit]** Rain's ring waves stay unresolved at every zoom and wave
  detail.
- **[Explicit]** A pixel's unresolved facets carry the slope variance that its
  resolved waves leave of Cox and Munk's, and at least the shortest waves'
  share, so water's mean glint is the same at every zoom and wave detail
  while the resolved modes hold no more slope variance than Cox and Munk's
  total less that share.
- **[Explicit]** Water mirrors the clear sky with the CIE standard clear sky's
  radiance and the canopy with an overcast sky's, each carrying its diffuse
  light.
- **[Explicit]** A light's reflected clear sky keeps that shape through
  twilight.
- **[Implicit]** Below the horizon the shape is the one for a light at the
  horizon, and it carries the glow of the air the light still reaches
  directly; the light scattered more than once into the planet's shadow is
  isotropic. That stand-in loses the broad glow such light keeps toward the
  set light, so water brightens against land where the directly lit glow
  gives way to it.
- **[Implicit]** Water's body returns each light by its inherent optics,
  resolved spectrally, through Fresnel transmittance into and out of the
  surface along refracted paths; seawater, an absorbing background,
  open-ocean particles, and the fine sediment waves stir set those optics.
- **[Explicit]** Water's clarity is pure seawater with one absorbing
  background, open-ocean particles' backscattering, and the fine sediment that
  waves stir from beds that hold it, up to what those beds hold.
- **[Implicit]** Suspended sediment takes its optics from the colour of the
  bed it came from.
- **[Implicit]** A pixel takes the mean relief light of the land it covers:
  the relief its footprint resolves sets the mean slope, and finer terrain and
  material relief spreads slopes around it. Authoritative elevation and its
  gradient stay unfiltered; only lighting takes the split.
- **[Implicit]** A receiver has one horizon for its atmosphere, the one its
  height has on Earth: each light's attenuation and visibility, its shadows'
  sampled direction, and the canopy's interception of its beam follow it. The
  small world's lower horizon bounds only shadow reach and grid windows.
- **[Implicit]** Sunlight above the atmosphere has the Sun's physical colour,
  a 5778 K blackbody's, and moonlight and the night sky take their colours from
  it.
- **[Implicit]** A spectral clear-sky model at three wavelengths gives each
  beam both its brightness and its colour: the luminance it passes sets the
  brightness, so a low light's invisible near-infrared power does not count,
  and its colour, scaled to the luminance of the source's own colour, sets hue.
- **[Implicit]** The clear sky's diffuse light takes its brightness from a
  broadband clear-sky model and its colour from the spectral one.
- **[Implicit]** The canopy's mean optical thickness is a physical cloud
  optical depth, from thin decks through storm cover, and every canopy light
  term, deck shadow, and ground-sky exchange reads that one depth.
- **[Implicit]** The canopy is a non-absorbing two-stream layer. It passes the
  clear sky's diffuse light and each beam's scattered part down and reflects
  ground light back up; each beam's unscattered part reaches the ground
  through the upper field's deck shadows alone.
- **[Implicit]** Clear-sky light reaches the canopy's level face split as on
  level ground: its direct part, which vanishes as the light
  reaches the layer's level, lights the layer from above, and the rest arrives
  diffuse.
- **[Implicit]** A light below the canopy's level lights the layer's underside
  with the beam that reaches the layer's height, which the layer reflects down.
  That beam has crossed the canopy's level once already on the far side, where
  the regional canopy's cover and depth stop it.
- **[Implicit]** Cloud layers keep real absolute heights on the small world.
- **[Implicit]** Light that ground and sky exchange follows regional means, so
  it lifts every shadow in a region alike.
- **[Implicit]** Regional albedo comes from broad ground causes, smooth over
  the kilometres a cloud base averages.
- **[Implicit]** The sky's reflectance from below follows the cover and optical
  depth of the clouds that cast shadows.
- **[Explicit]** A single world clock drives a 24-hour day, 365-day year, and
  independent 28-day lunar phase cycle, with northern winter solstice at season
  zero. Sun/Moon geometry determines illumination, tides, and eclipses; finite
  discs, observer parallax, an inclined lunar orbit, and a fixed node yield
  altitude-dependent solar overlap and shifting paired eclipse seasons. Combined
  geometry repeats after 28 years.
- **[Explicit]** Cloud and landform shadow projection uses physical altitude,
  spherical curvature, and connected celestial direction at every zoom.
  Projected positions retain unbounded cylindrical coordinates; receiver-local
  geometry permits cloud sunlight after surface sunset.
- **[Explicit]** Landform shadows have finite-disc penumbrae at every zoom.
- **[Implicit]** Landform shadows read one per-frame horizon grid per light,
  covering the view, whose texels march the landform grid toward that light.
- **[Implicit]** A horizon texel keeps the receiver heights between which the
  landform's cover of the disc goes from none to all, across every blocker, so
  the cover changes continuously as blockers overtake each other; each pixel
  compares its own height with them.
- **[Explicit]** Cloud shadows sample each light once per pixel; their softness
  comes from the cloud field.
- **[Explicit]** Each cloud type's octaves fade out at the width of the light's
  disc at the slant distance to that type, so the field holds no detail the
  disc would blur away.
- **[Explicit]** Cloud shadow rims span at least the disc's penumbra.
- **[Implicit]** The Moon's cloud shadows fade out at each receiver where the
  Moon supplies less than a just-noticeable share of the receiver's clear-sky
  light. The Moon's cloud shadow grid is not evaluated while that share stays
  negligible everywhere in view.
- **[Explicit]** Every shadow type removes the same share of direct light for the
  same occlusion: a landform blocking the whole disc is as dark as the densest cloud.
- **[Explicit]** Under a low light, horizon dimming and reddening of direct
  light alone reduce shadow contrast, alike for every shadow type.
- **[Explicit]** All shadow types follow the light as far down as it reaches
  each receiver; their reach comes from the world's curvature, so it stays
  bounded on any world size.
- **[Implicit]** Where the Moon's cloud shadows fade out, its direct light keeps
  the region's mean share of the beam that cloud passes, so cover stays about as
  dark as where the shadows show.
- **[Implicit]** Raised land, whose horizon lies below the sea-level one, keeps
  its shadows after sea-level sunset. Shadow windows bound receivers up to the
  highest landform the elevation scale allows.
- **[Explicit]** Landform shadow reach grows as the light lowers.
- **[Implicit]** Below 45°, the landform march reaches where the ray toward the
  light from the lowest receiver that sees it has climbed the high-light reach
  above sea level. Each horizon texel takes the reach from its own light, so
  landform shadows stay world-anchored while the camera pans.
- **[Implicit]** The march steps from a sixteenth of the high-light reach out to
  the march's reach, with steps that widen in proportion to distance beyond a
  fixed shortest step.
- **[Explicit]** Upper-field shadows follow one darkness curve over cloud bodies
  and on the ground.
- **[Implicit]** That curve is extinction along each cloud type's slant path
  through its own height.
- **[Explicit]** The upper field is a set of cloud types, each a continuous
  global periodic field at its own height. Renderer-local integrated view-center
  wind translates each type's latent texture one-to-one, cumulus with the low
  wind, decks with the upper wind, and cirrus faster, while weather stays at
  world positions; ground shadows stay world-anchored.
- **[Explicit]** Cumulus evolve over real cell lifetimes, independently of the
  wind.
- **[Explicit]** At wide views, where per-frame grids coarsen, clouds may soften
  and small clouds may vanish.

### Clocks and renderer lifecycle

- **[Explicit]** Host clocks reduce integer ticks plus fractional presentation
  into bounded shader time coordinates at exactly 60 ticks per second. Simulation
  advances only at integer ticks. Double-precision frame timing and cloud
  displacement survive reconciliation and world/clock changes; uploaded `f32`
  cloud metres accept quantization after prolonged uninterrupted transport.
- **[Implicit]** Animation callbacks keep input, simulation, and presentation
  clocks advancing while GPU submissions are bounded to prevent stale-view
  backlog. The browser owns display synchronization and presentation buffering.
- **[Explicit]** The game allows up to three submitted GPU frames in flight.
- **[Explicit]** A frame-rate cap skips only rendering; input, simulation, and
  prediction run every display frame.
- **[Explicit]** Each light's cloud shadow and broad landform elevation are
  reconstructed from per-frame grids; each light's cloud shadow comes from one
  grid on a plane above every shadow receiver.
- **[Explicit]** Grid spacing follows each field's finest detail, not the pixel
  footprint; landform grids also resolve the finite-disc penumbra.
- **[Explicit]** Grid windows bound every finite-disc shadow tap from the light
  geometry and every landform sample from the shadow reach, so coverage holds by
  construction and the scene reads these fields only from grids.
- **[Implicit]** Cloud shadow grids move with the cumulus transport, so cumulus
  texture is never resampled, while decks and cirrus are resampled on that
  lattice; landform grids stay fixed to the world.
- **[Implicit]** Each cloud shadow grid's shortest resolved wavelength changes
  smoothly with zoom.
- **[Explicit]** Resizes take effect on the next frame at the latest dimensions
  by reconfiguring the surface; per-frame field grid textures keep their size.
- **[Explicit]** Canvas backing resolution follows CSS size at the device pixel
  ratio up to a chosen cap, preserving CSS aspect ratio within device texture
  limits.
- **[Explicit]** The scene renders below the canvas backing resolution at a
  chosen scale.
- **[Implicit]** The default scene scale targets CSS pixels so high-density
  displays do not multiply scene work, within the upscaler's supported 2× limit.
- **[Explicit]** A spatial upscale fills the canvas from the scene.
- **[Implicit]** The upscale uses neither temporal accumulation nor optional GPU
  features, so it runs on mobile WebGPU without history artifacts.
- **[Implicit]** Boats and gameplay overlays draw at canvas backing
  resolution after the upscale.
- **[Explicit]** Graphics detail settings reach the renderer as per-frame
  data and resource sizes, so one set of pipelines serves every setting and
  changing a setting compiles nothing; compiling the scene pipeline stalls the
  game and the whole browser.
- **[Implicit]** Wave detail caps the short-wave tile layers each frame
  transforms and draws, so lower detail skips the hidden layers' transforms
  too.
- **[Explicit]** Wherever foam is drawn, the low preset draws it at half
  resolution.
- **[Implicit]** Wave detail that draws fewer short-wave layers than the
  footprint resolves draws the finest layers, ending at the finest one it
  resolves at least half of, a compromise. The longer layers it skips join the
  unresolved facets, which blur the glint and the mirrored sky where those
  waves should tilt the surface.
- **[Implicit]** Nonrecoverable WebGPU errors stop production animation and close
  transport, clearing queued state; transient surface errors remain recoverable.

### Terrain cache

- **[Explicit]** Static terrain inputs persist between frames in a world-anchored
  cache; a frame refills only texels the view newly exposes or an input change
  invalidates.
- **[Implicit]** The cache holds the circle-embedded octaves of the broad terrain
  noises, from which the surface bake and direct evaluation compose terrain.
- **[Implicit]** Cache levels form a clipmap of camera-centred, toroidally
  addressed windows whose spacing doubles per level.
- **[Implicit]** Each level holds only the octaves with enough texels per
  wavelength to bound its reconstruction error.
- **[Implicit]** The scene reads the finest level whose window holds the view.
- **[Implicit]** Cached terrain places shorelines and shallows within a small
  fraction of a pixel of direct evaluation.
- **[Implicit]** A frame completes the active level and spends a small budget on
  its two neighbours.
- **[Implicit]** No level fills while none holds the view.
- **[Implicit]** Positions without valid cache texels evaluate the noises
  directly.

### Baked surface

- **[Explicit]** The static surface persists between frames in a world-anchored
  clipmap: terrain with land ice, the dry, snowless, unseasoned land
  composition with the factors its wetness and seasons change, the seabed's
  sand cover and ripples, and the sea-ice plate noises and relief.
- **[Explicit]** The bake holds the bed's ripples in the terrain slope that
  lights it, which the scene reads wherever the bed shows.
- **[Explicit]** Positions composed directly show no ripples, a compromise.
- **[Explicit]** The scene applies per pixel only what changes with time,
  season, or weather: tide, sea ice, snow, autumn and dormancy colour, rain,
  waves, and all lighting, clouds, and shadows.
- **[Implicit]** Sea-ice slabs and fractures, whose visibility follows the
  pixel footprint, are evaluated per pixel.
- **[Implicit]** The bake keeps the land ice's own colour and relief beside the
  composition, so snow covers only the land share of partial land ice without
  evaluating ice per pixel.
- **[Implicit]** Texels with land ice hold its detail in the channels of the
  autumn colour change, which the far colder annual climate of land ice rules
  out.
- **[Implicit]** A frame bakes only texels the view newly exposes or an input
  change invalidates.
- **[Explicit]** Level spacings form one fixed geometric ladder whose ratio is a
  single constant, so another spacing needs no other change.
- **[Explicit]** Bake memory follows the scene size at about one texel per
  pixel, within a cap that the device class and its reported memory set; above
  the cap the bake coarsens.
- **[Implicit]** The clipmap keeps two levels at about one texel per pixel: the
  finest rung whose camera-centred window holds the view, and the next coarser
  one as standby.
- **[Implicit]** The scene reads one level at a time, without blending between
  levels.
- **[Implicit]** The bake fades material octaves too short for a level's
  lattice.
- **[Implicit]** The bake reads broad terrain octaves from the terrain cache.
- **[Implicit]** A view no level holds, as after a teleport, first bakes a
  level of a quarter of the density and reads it until the full level holds
  the view.
- **[Explicit]** A zoom in reads the coarser level until the finer one holds
  the view; any level that holds the view serves while the read level bakes.
- **[Implicit]** Each frame's bake is bounded by a share of a level and by a
  fixed texel count.
- **[Implicit]** The standby bakes paced to the next rung change the footprint's
  rate of change predicts, so a gentle zoom spreads it over many frames.
- **[Implicit]** Bake textures that run out of memory are allocated again
  with half the memory; once the smallest allocation fails, every position
  evaluates directly.
- **[Explicit]** Baked shorelines need no close match with direct evaluation;
  tests guard only against gross breakage.
- **[Explicit]** Lab tuning rebakes the surface.
- **[Implicit]** The bake is the same at every graphics detail setting; they
  gate only detail evaluated each frame.
- **[Implicit]** A rung change through the pixel footprint alone, with the view
  unchanged, keeps the finer level in place of a new standby, so a resolution
  controller stepping across a rung does not rebake.
- **[Implicit]** Bake textures follow a resize once the new size has held for a
  short settle period, then rebake from the view; until then the existing
  textures serve, with direct evaluation wherever no level holds the view.
- **[Implicit]** Positions without valid baked texels compose the surface
  directly.
- **[Implicit]** Open water too deep for waves or bottom tint to reach its bed
  reads no bake.
- **[Implicit]** The bake holds sea-ice detail only where the coldest season
  freezes the water.

## Playground boundary

- **[Explicit]** Gameplay and the lab share pure WGSL mechanisms and data types
  through dependency-explicit components, with separate production and live-tuning interfaces.
- **[Explicit]** Production ships only reachable production shader components.
  Feature-gated diagnostics compile lazily by dependency closure; related views
  use overrides and the same field functions as production.
- **[Explicit]** The lab samples live production state through Rust/WASM.
  Diagnostics may approximate shelter but never feed derived state into primary
  inputs or physics. Visibility gates omit composed color/shadow effects while
  retaining operands and downstream calculations.
- **[Implicit]** The eye's adaptation is downstream of the lab's light and
  layer gates, which leave it unchanged. Lab tuning, the cloud and landform
  shadow switches included, changes the light the eye adapts to.
- **[Explicit]** The lab advances all due fixed ticks and presents the newest
  state, using fractional progress when rendering faster than ticks.
- **[Implicit]** Lab and capture clocks share terminal bounds that preserve
  fixed-tick precision.

## Transport and prediction

- **[Explicit]** The target multiplayer compatibility rule is
  `server.major == frontend.major && server.minor <= frontend.minor`, ignoring
  patch versions, including for major version zero. Frontend releases preserve
  compatible message decoding, world generation, and prediction for every
  supported server minor.
- **[Explicit]** Versioned Postcard binary messages travel over encrypted
  WebTransport. Development pins a short-lived certificate hash; deployment
  uses a browser-trusted certificate.
- **[Implicit]** Welcome establishes session identity, seed, and validated shared
  geometry before session registration; a failed send does not register a session.
- **[Explicit]** A connected session can spectate without owning a boat; an
  explicit join requests a server-authoritative spawn.
- **[Implicit]** Session identity survives destruction, leaving a boat, and
  respawn. Each boat has its own identity so earlier wrecks stay at sea
  independently of their owner and a delayed leave command can only affect the
  boat it names.
- **[Explicit]** Browser replication waits for Welcome, retaining the newest
  pending snapshot. Environmental render motion starts with the first
  authoritative snapshot; late messages after disconnection cannot restart replication.
- **[Implicit]** Bounded latest-biased queues and concurrent independent stream
  reads prevent stale backlog and head-of-line blocking. Sequenced commands and
  interest updates cannot regress state; acknowledgements cover only tick-applied input.
- **[Implicit]** Failed viewport sends remain retryable until superseded.
- **[Implicit]** The latest outbound snapshot retains the live-player roster.
  The sender delivers roster changes reliably; the client orders names by their
  own tick before coalescing motion, so faster motion datagrams cannot lose them.
- **[Explicit]** A sequenced spectator target controls both camera focus and
  replication interest; an alive owned boat always takes precedence.
- **[Implicit]** Individual stream resets leave later streams usable.
- **[Implicit]** Protocol/version failure closes the session and discards queued replicated state.
- **[Implicit]** The protocol version also gates shared simulation compatibility,
  including the world generated from a match seed and collision geometry, so
  clients predict the same physical world as their server.
- **[Implicit]** Match boat and session capacity is bounded, including wrecks
  until they founder, to bound simulation, complete snapshots, and rendering
  without a distance cap. Excess sessions close before registration.
- **[Explicit]** Source-style prediction includes local/nearby boat interaction
  before contact. Bubble transitions and authoritative corrections remain visually smooth.
- **[Implicit]** Reconciliation restores acknowledged physics and input
  before replaying bounded unacknowledged fixed-tick input, correcting physics
  immediately and smoothing render pose/velocity. Nearby boats share prediction;
  distant boats use bounded kinematic extrapolation with minimum-image render
  displacement.
- **[Explicit]** Snapshots are per recipient because nearby boats need prediction
  data. Viewport half-diagonal plus margin sets interest with no smaller fixed
  world-distance cap; proximity wraps longitude only.

## Visual verification

- **[Explicit]** Procedural visual work uses the interactive playground and
  deterministic headless capture, keeping generated images outside version control.
  Captures include a sidecar derived from the
  same explicit world inputs and fractional render clock; fresh one-frame
  captures have zero renderer-local cloud displacement.
- **[Implicit]** Still captures use settled vision and, unless asked for an
  HDR output peak, SDR output. Their sidecars record the eye state at the view's
  center so comparisons can account for viewing history.
- **[Explicit]** Capture requires a hardware Vulkan GPU.
- **[Explicit]** Still-view rendering cost is judged on one fixed set of
  scenarios shared by headless capture and the browser playground.
- **[Explicit]** Rendering cost during camera motion is judged on fixed camera
  paths that only headless capture runs, as shipped.
- **[Explicit]** Cost is judged against each graphics preset's frame and
  simulation-tick budget, and on mobile against its battery and heat budget.
  Every cost must earn its keep and every preset stays within its budget; a
  smaller cost is not a goal in itself.
- **[Explicit]** A fleet of 64 lit boats may occasionally miss a frame to
  retain full lantern lighting.
- **[Explicit]** Performance measurements time the shipped production shaders.
- **[Explicit]** The browser playground runs the scenario bench on devices that
  headless capture cannot reach, such as phones.
- **[Explicit]** A lab-only shader override takes the game's own cache and bake
  paths but evaluates every content branch they normally skip, bounding the
  worst-case per-pixel cost of play. Production leaves it off.

## Open questions

| Area | Unresolved choice |
| --- | --- |
| Added fluid inertia | Whether normal added mass and translation/rotation coupling earn their solver and maintenance costs |
| Snapshot format | Whether measured scale justifies batching or application-level deltas |
| Convective outflow | Whether rain-cooled cold pools need a mesoscale pressure/temperature/lifetime/gust-front model |
| Shadow consistency | Whether the consistent shadow look holds up by eye against the lab's legacy shadow look before release |
| Level switches | Whether switching baked levels needs blending, judged by eye |
| Edge smoothing | Whether shorelines and the sea-ice edge get smoothing as a look option |
| Tidal wet band | Whether a falling tide's seepage face needs the beach water table's lag beyond drying since exposure |
| Thick cumulus rims | How the sharpest thick-cumulus rims, about 0.9× the disc's penumbra even when evaluated per pixel, come to span it |
| Forced bench | How to bring the forced bound down: the per-frame bake budget and the cost of the forced water, sea-ice, and cloud branches |
| Scene occupancy | How ground wetness fits the main scene shader without lowering its occupancy, which slows every view, water included where no wetness runs: whether smooth weather wetness moves onto the per-frame environment grid, or land and water take separate pipelines |
| Unrun scene code | Why water pixels slow down for stirred-sediment code they skip, at unchanged occupancy: whether the shader's code size and layout or its branch structure costs them |
| Integrated-GPU memory | Whether the renderer should respond to memory placement on integrated GPUs: on a Radeon 780M the desktop's own use leaves only tens of MiB of the 512 MiB carve-out, so the game's textures sit in system memory at any bake size. Halving the bake left frame times within run-to-run spread, and a prototype bench holding one scene size's textures at a time, in under half the memory, kept the same spread |
| Stratus calibration | Whether thick stratus matches measured transmittance, given how uncertain the conversion from measured cloud thickness to optical depth is, and whether the boundary layer's stratus, at the middle of ISCCP's stratocumulus optical depths, matches measured stratocumulus transmittance |
| Stratus height | Whether the boundary layer's stratus moves from the deck at the canopy's height to its own, about 0.5–1.5 km: its shadows would fall beneath it, but from a camera above its top it would lie below rather than above, where PRODUCT.md keeps only sparse fractus and scud |
| Subtropical low cloud | Whether low cloud under the subtropical highs needs more than the capped boundary layer's stratus, which brings the 10–30° oceans to 0.33–0.37 against CALIPSO-GOCCP's 0.36–0.40 but leaves 10–20° short in summer (0.24 against 0.31) |
| Land daily range | Whether the land's daily range should shrink under cloud and over wet ground, by 25–50% against clear days (Dai et al. 1999), which the tropics' dry-season maximum needs together with seasonal cloud |
| Air-mass time scale | Whether the seeded air-mass anomaly should change over days rather than hours: at a fixed point on land it sweeps 8 K within a day at the equator and 35 K at 50° in January, while day-to-day changes of the daily mean stay at 0.6–2.4 K |
| Island humidity | Whether islands' land air should take its humidity from its own air mass: islands keep the land climate's air and the full air-mass anomaly but take the sea air's water, so at 40–60° their air is 7–8 K warmer than the sea air in summer and 3–10 K colder in winter, and tropical islands condense 3–18% of the time |
| Polar pressure | Whether polar pressure systems should carry less wind: with the midlatitudes' wind variance, highs poleward of 60° reach about 1100 hPa, more in winter, beyond Earth's sea-level record of about 1084 hPa |
| Grazing deck light | Whether decks need sunlight entering through their breaks and edges while the Sun is near the canopy's level, where a plane-parallel layer passes almost none |
| Vertical cloud structure | How the model gains cloud depth, entrainment and upper-air humidity, which rain onset and optical depth need. Cold low clouds hold too little water for the autoconversion threshold, so the 40–60° oceans rain less often than the 0–30° oceans, while at 2011–2020 MERRA-2 open-ocean points they rain about as often (0.26 of hours at 0.1 mm/h or more, against 0.24). The deck takes the lifted surface air's adiabatic cloud, since resolved lift stays far below the canopy's height |
| Storm rain | Whether the boundary layer's ascent should grow with storm strength: lasting one e-folding of the convergence that drives it, it lets winter's stronger systems raise midlatitude ocean rain by only a few percent. With surface humidity following the sea and peaking in summer, winter rains 0.99 times as often as summer at 40–60°, near the bottom of the observed 0.95–1.27 |
| Deck scale | Whether the deck should also follow the synoptic band's ascent: it would place decks over the world's lows and put most rain under cloud, but the sky's cover would change about twice as fast at a point and vary within a few hundred metres |
| Adaptation to glare | Whether adaptation should respond to the luminance of glint and snow, as real adaptation does, at the cost of the halos that pooling illumination rather than luminance avoids |
| Single-sea wave pattern | Whether, only if wave cost exceeds the budget, one FFT tile per frame of the sea state at the boat or view centre should set the waves' period, direction and phases, scaled per pixel by the local significant height: wide views would lose local period and direction, and drawn crests under other players' boats would stop matching the server's waves |
| Short waves on phones | Whether the low preset can afford a second short-wave tile layer, so phones at boat zoom show the longer chop beside the finest layer they resolve, judged by a phone bench |
| Drawing the swell | Whether the swell can be drawn within budget: drawing its full spectrum per pixel cost about 2.8 ms on open ocean at boat zoom, for crests visible only from about 2 km. A narrow-band swell of 2–3 components with heights from a per-frame latitude table might cost 0.5–0.8 ms (unmeasured) but risks a too-regular look; a coarse world-anchored grid like the wave grid is the other candidate |
| Whitecap coverage fit | Whether to adopt Holthuijsen et al.'s own whitecap and streak fits once their coefficients are available |
| Rain damping | Whether rain damps short wind waves: laboratory measurements at high rain rates disagree on its dependence on rate, and field evidence is thin |
| Land footprint | How the pixel footprint accounts for slope, and the baked-surface and terrain-cache levels for land height and slope: the levels follow the sea-level view, so land at height z seen from height H is sampled 1/(1 − z/H) more coarsely than its pixels. In lab views, land above about 260 m keeps about 0.6 of the finest texture that direct composition shows; the game's view is unaffected. Composing such pixels directly costs about 9 ns per pixel on the Radeon 780M, 10–20 ms for a view of raised land |
| Current ripples | Whether tidal and coastal currents ripple sand where they outrun the waves' motion at the bed, as in tidal channels |
| Sheltered shores | Whether rocky shores follow each coast's own wave exposure once waves have fetch: sheltered rock would trade barnacles for fucoids, and the lichen band would narrow |
| Wake foam amount | Which measured relation sets the share of a hull's wave-making power that breaks into white water, now a provisional value chosen against photographs |
| Wake film life | How long the thin film a wake's dense foam leaves lasts in the sea's surface films; its life is chosen against photographs of sailing boats' trails |
| Wake cost | Where the wake's scene cost lies and how to pay it only near the wakes: with a reaching dinghy in view the scene costs up to about 0.8 ms more at 1080p on a Radeon 780M, and the share of reads versus shading varies between sessions |
| Wake waves | Whether a boat's Kelvin waves and the smooth band of its turbulent wake read as a wake in motion; still frames show them only as a disturbance of the glint on calm water under a high Sun |
| Bed albedo | Whether sand beds need albedo texture, such as shell and heavy-mineral lag in ripple troughs or burrow mounds, which would keep its contrast inside a boat's shadow where relief shading fades |
