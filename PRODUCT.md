# Product decisions

These choices constrain the intended player experience, including future scope.
See [README.md](README.md) for what is playable now and
[ARCHITECTURE.md](ARCHITECTURE.md) for technical contracts.

**[Explicit]** means requested or clearly endorsed by the user.
**[Implicit]** means selected by an agent; passive acceptance does not change it.

## Experience and scope

- **[Explicit]** An accessible, multiplayer, top-down naval combat game with
  semi-realistic sailing combines Agar.io's shared-world immediacy with the naval
  combat of *Assassin's Creed IV: Black Flag*.
- **[Explicit]** The game experience is primary; learning sailing may be a supporting goal.
- **[Explicit]** Persistent matches accept players while capacity remains.
- **[Explicit]** Combat includes ramming, cannons, exploding barrels, and other
  mostly automatic weapons, leaving steering and two custom actions analogous
  to Agar.io's boost and split.
- **[Explicit]** Ship classes, customization, progression, and metaprogression
  belong in the game. Matchmaking accounts for skill, equipment tier, or metaprogression.
- **[Explicit]** Advanced AI uses state-driven behavior and maneuvers informed by
  its ship's resources and capabilities.
- **[Explicit]** Browser is the primary platform; native desktop and mobile are
  future scope. A visible frontend slice takes priority when a simulation feature supports one.

## World and sailing

- **[Explicit]** The world is an infinite cylinder: boats can sail longitude laps
  and interact across the seam, while north-south travel has no edge. Independent
  longitude circumference and pole-to-pole span start at equal defaults.
- **[Explicit]** Latitude and seasons mirror-repeat through successive poles,
  while terrain and seeded weather continue without repeating. Daylight and
  climate remain continuous through each pole.
- **[Explicit]** A dominant, statistically connected sea contains sparse groups
  of large, coherent procedural islands. Fine coasts, reefs, channels, and rocks
  preserve their silhouettes. Rare enclosed water is acceptable; common isolation
  from open sea and equal land/water patchworks are not.
- **[Explicit]** Coast geology varies from connected gentle beaches to beachless
  cliffs that continue underwater. Smooth sediment, rugged rock, sparse outcrops,
  shallow shelves, deep basins, and rare trenches form a coherent landscape;
  outcrops may cross the shoreline and beaches may cover rocky shallows.
- **[Explicit]** Depth affects sailing and ship-class access. Shallows slow and
  ground boats, rocks can damage them, and small boats commonly reach reef
  passages unavailable to larger ships. Grounding holds at rest with lower
  resistance while sliding; spawning requires safe under-keel clearance.
- **[Explicit]** Weather, wind, currents, waves, storms, seasons, and tides are
  procedural and deterministic across space and time from match state.
- **[Explicit]** Currents include gyres, coastal flow, and reversing tides with
  zero world-scale net transport. Rotational circulation reverses between
  hemispheres and fades near the equator.
- **[Explicit]** Shared waves raise, lower, tilt, and carry boats and change
  the depth beneath them. Exceptional crests emerge through interference in
  severe seas.
- **[Explicit]** Storm conditions emerge continuously from weather.
- **[Implicit]** Default humidity and variation normally leave severe rain active
  somewhere at world scale, without guaranteeing a storm.
- **[Explicit]** Wind spans gusts through broad systems, can blow in any
  direction, and weakens in the lee of land. Pressure-driven turning reverses
  between hemispheres; evolving systems have zero world-scale mean motion.
- **[Explicit]** Sun and Moon drive tides that change depth, grounding,
  navigability, and shorelines.
- **[Explicit]** Seasonal temperature, snow, vegetation, and ice derive
  analytically without stored per-location history.
- **[Explicit]** Day/night temperature changes feed humidity, instability, and
  precipitation. Latitude climate caricatures observed daily land-temperature
  distributions on land, including seasonal, diurnal, and extreme variation;
  the weather's surface air follows the open ocean's.
- **[Explicit]** Snow responds to freezing opportunity, moisture, cold
  precipitation, elevation, and melt independently of sea ice, allowing snow
  beside open water and bare land beside frozen water.
- **[Explicit]** Perennial land ice requires colder annual conditions or
  elevation so ordinary polar lowlands still change seasonally.
- **[Explicit]** Solid ice is one immovable surface across land and polar water.
  Its climate-derived edge is sharp at water and blended into land; the poles
  stay frozen while the caps advance in winter and retreat in summer.

## Visual presentation

- **[Explicit]** A view adapted to clear-sky daylight retains its calibrated
  daytime brightness.
- **[Explicit]** Material colors are calibrated reflectances; rendered colors
  follow the physical light that reaches them, as an eye adapted to that
  light's color sees them.
- **[Explicit]** Night vision follows the available light. Darkness can hide
  unlit boats, coastlines, and navigation hazards; moonlight and storm cover
  retain their visual differences.
- **[Explicit]** Active dinghies light a flickering lantern at sunset.
- **[Explicit]** Exposure adapts gradually when moving between dark and bright
  environments, like eyes adjusting to light.
- **[Explicit]** Rendering starts with the eye settled to the first visible
  world, consistently across boats and surroundings. Later changes in light
  retain adaptation history.
- **[Explicit]** Exposure and tone mapping apply to the whole rendered view.
- **[Explicit]** Dark adaptation progressively shifts the rendered view from
  color-sensitive cone vision toward achromatic rod vision, making red dimmer
  relative to blue-green.
- **[Explicit]** Faint night detail has subtle, evolving visual noise.
- **[Explicit]** HDR-capable displays use brighter highlights when the browser
  supports HDR output, with SDR output as the fallback.
- **[Explicit]** Procedural graphics communicate physical scale and environment,
  including waves around islands and moving ships.
- **[Implicit]** Moving boats leave white water at the bow and foam behind
  them that drifts and rides the waves with the water, spreads and breaks
  into lace, and slowly fades.
- **[Explicit]** Wakes are drawn only; they push, turn, and tilt no boat, and
  the server neither computes nor sends them.
- **[Explicit]** Authored sprites are appropriate for discrete detail such as
  trees, rocks, and wreckage.
- **[Explicit]** Every boat component, ropes included, casts and receives
  shadows, including between nearby boats.
- **[Explicit]** Lantern flames cast soft shadows from their finite size.
- **[Explicit]** Under water a boat's shadow is soft and never fully dark. In
  clear water it falls on the bed where refracted light places it, beside the
  boat by the water's depth, and moves with the waves; in turbid water it
  fades into the water near the hull.
- **[Explicit]** In clear water with caustics on, sunlight the waves focus
  plays over the bed as moving caustics, the shadows of boats and kelp on the
  bed sway and break up within that light, and the bed's ripples wobble
  beneath the waves.
- **[Explicit]** Water changes continuously with depth and distinctly at the
  moving shoreline. Tinted shallow water reveals bottom relief, reefs, and
  the ripples waves leave in sand, which the waves above can blur into a
  mottle; moving open-water structure responds to shared waves and wind.
  Fine detail stays stable at boat zoom, apart from the waves' refraction,
  and filters away at wider scales.
- **[Explicit]** Beach, vegetation, rock, snow, and ice remain recognizable.
- **[Explicit]** Relief shading and landform shadows add depth without moving
  physical shorelines.
- **[Explicit]** Terrain covers follow continuous physical causes, with different
  transitions rather than classified zones or a shared decorative edge. Beaches occupy
  suitable intertidal geology and vegetation starts above permanent tidal reach;
  temperate vegetation can change seasonally while tropical vegetation remains stable.
- **[Explicit]** Seaweed, seagrass, and coral cover beds and rocky shores where
  substrate, depth, tide, and waves let them grow, black lichen marks the
  splash zone above them, and exposed at low tide they look wet or dry as the
  shore around them does.
- **[Explicit]** Floating kelp mats lie just under the surface over cool rocky
  coasts, tangled and uneven, streaming downstream and swaying with the waves,
  and they shade the bed and themselves.
- **[Explicit]** Frozen water is opaque, with angular plates, fine relief, and
  a shallow and shore tint from the bedrock beneath, which stands in for
  landfast and grounded ice and keeps shallows readable under ice.
- **[Explicit]** Weather-shaped clouds never conceal players or affect gameplay.
- **[Explicit]** Lower clouds are sparse fractus and scud fragments below the
  camera that add parallax and show system wind.
- **[Explicit]** Local cumulus shadows come from the upper field, where convective
  triggers set cumulus cover.
- **[Explicit]** One unseen upper field holds every cloud above the camera, from
  cumulus to decks, fronts, cirrus, and anvils, and supplies all cloud shadows.
- **[Explicit]** Diffuse light from cloud stays regional. Thin cloud approaches
  clear sky, moderate cover can glow at sunset or under moonlight, and thick
  storm cover darkens the scene while gray overcast can remain softly luminous.
- **[Explicit]** Raised ground facing the light and lower clouds keep a fading,
  reddening sunlight after ground sunset, until the light sinks below the horizon their
  height has on Earth.
- **[Explicit]** Finite Sun and Moon discs keep landform shadows physically soft.
- **[Explicit]** Cloud shadows take their softness from the cloud field.
- **[Explicit]** Sunrise, sunset, moonrise, and moonset change light and
  shadows gradually.
- **[Explicit]** A tilted lunar orbit produces paired solar/lunar eclipse seasons.
  Lunar penumbra subtly dims moonlight; totality becomes dim deep red from
  sunlight refracted through Earth's atmosphere.
- **[Explicit]** Rain and snow contact open water at physical world-space scale;
  unresolved contacts filter away without enlarged drops, haze, or screen-aligned streaks.
- **[Explicit]** One local apparent-wind windsock indicates speed through visible
  length. Ship-direction arrows are diagnostic UI; world grids and wind-arrow
  fields are outside the product UI.
- **[Explicit]** Gameplay shows only a small player list, menu and settings buttons,
  FPS, and a scale indicator once the view is known.
- **[Explicit]** The game camera has a fixed zoom.
- **[Explicit]** At the same zoom, every gameplay view covers the same sea-level
  area. Wider views trade vertical reach for horizontal reach; extreme aspect
  ratios have bars instead of extra visibility or stretching.
- **[Explicit]** A tiny top-left indicator shows rendered frames per second once
  it has a measurement from the world view.

## Sound

- **[Explicit]** Sound output is disabled.
- **[Explicit]** Procedural sound conveys sea conditions, sailing, wind, shore
  surf, storms, rain, and wooden hull movement.
- **[Explicit]** Local sounds change with physical distance from the listener.
- **[Explicit]** Storm lightning brightens the whole scene without a visible bolt.
- **[Implicit]** Thunder arrives after the sound has travelled from the storm.

## Graphics settings

- **[Explicit]** Players can adjust graphics before joining and during play.
- **[Explicit]** No graphics setting, whether detail, resolution, or frame rate,
  gives any player an advantage or affects physics or gameplay.
- **[Implicit]** Every graphics setting preserves the same visibility boundaries
  for boats, coastlines, and hazards, including darkness, terrain, and wave occlusion.
- **[Explicit]** Graphics presets trade visual detail for rendering cost,
  from battery-friendly mobile through richer mobile to the best desktop graphics.
- **[Explicit]** Players can set each part of a preset's visual detail on its
  own as a fine setting.
- **[Explicit]** Choosing a preset sets every fine setting; fine settings that
  match no preset show the preset as Custom.
- **[Explicit]** Floating kelp may be limited to the best desktop graphics.
- **[Implicit]** Touch screens default to battery-friendly frame rate,
  resolution, and preset; other devices default to full quality.

## Controls and multiplayer

- **[Explicit]** An ideal sailor reacts immediately with bounded hand force;
  boat inertia, friction, and fluid loads determine the resulting motion.
- **[Explicit]** The sailor pursues player movement intent as effectively as
  physical limits allow, including useful attempts when the requested motion
  cannot be achieved.
- **[Explicit]** Simple sailor holds the sail on the boat's centerline at zero
  forward intent and interpolates its angle toward forward or reverse trim with
  fractional intent. Turn intent directly sets rudder position, including when
  moving stern-first.
- **[Explicit]** The player chooses maneuvers; the controller executes present
  forward and turn intent.
- **[Explicit]** Keyboard, gamepad, touch, and mouse controls remain usable
  together.
- **[Explicit]** Keyboard movement is boat-relative; the first gamepad's left
  stick is world-relative with no added software deadzone.
- **[Explicit]** Touch or primary mouse drag places a floating joystick at the
  contact point, with the gamepad stick's world-relative and fractional input.
- **[Explicit]** The floating joystick looks like a ship's wheel whose rotation
  follows actual rudder movement.
- **[Explicit]** Preserve how device input becomes separate forward and turn
  intentions, including fractional input. Changes downstream of those intentions
  are evaluated through side-by-side playtesting.
- **[Explicit]** Nearby boats appear without intentional interpolation delay.
  Prediction, reconciliation, and entry/exit from physical interaction stay smooth.
  Accepted steering and latency compensation remain the responsiveness baseline
  until contrary measurement or playtesting exists.
- **[Explicit]** A minimal naval-themed menu offers a generated nickname and Join
  over a live spectator view. Loading names its current work; joining waits for
  the first valid world frame, then the camera moves to the spawned boat.
- **[Explicit]** Spectators can choose any live player to follow.
- **[Explicit]** During play, the menu locks the nickname and camera to the
  player's boat; Resume returns to control. Escape or the touch-friendly menu
  button opens it.
- **[Explicit]** Leaving a boat from the menu turns it into a wreck and returns
  the player to spectating. Joining again spawns a new boat.
- **[Explicit]** Settings is a nested view within the menu.
- **[Explicit]** A gear opens Settings directly from the menu or during play.
- **[Explicit]** Destruction or connection failure returns to the welcome dialog
  with the reason and an action to join again or reconnect.
- **[Explicit]** Boats spawn beyond the fleet at a random bearing, point with
  local wind, and have safe under-keel clearance.
- **[Explicit]** Collision damage depends on impact and hull region. Destroyed
  boats become wrecks; owners can spectate live players.
- **[Explicit]** Wrecks, destroyed or abandoned, stay physical and uncontrolled
  for a few minutes, then founder and leave the match, freeing their place in it.
- **[Explicit]** Disconnection is clearly reported. A surviving local boat can
  cruise locally, remote boats become wrecks, and an already-destroyed local boat
  continues its wreck scene.

## Procedural playground

- **[Explicit]** Players can spawn and drive a boat in the lab with the game’s
  input-to-intent mapping.
- **[Explicit]** The playground and Controller Lab share composable sailor settings
  for both rigs so players can vary one compatible choice at a time and compare
  the resulting motion from the same start.
- **[Explicit]** Multiplayer uses a fixed configuration of the same controller
  on the server and predicting clients.
- **[Explicit]** One browser lab covers weather, landscape, and water with
  production rendering. A spacious live preview remains beside one continuous
  scrolling panel ordered as time/playback, world, scene, then outputs/diagnostics.
- **[Explicit]** Seed, geometry, position, and the world clock generate
  environmental causes; derived conditions stay read-only. Controls tune or enable
  existing mechanisms and readouts follow the same clock as rendering.
- **[Explicit]** The initial view is final composition. One action restores
  production appearance tuning while world state has no arbitrary default reset.
- **[Explicit]** Navigation supports drag panning and cursor-anchored zoom;
  controls support typed values, immediate slider dragging, and eased track clicks.
- **[Explicit]** Independent world dimensions regenerate the live world. Raw,
  cylindrical, and geographic view-center coordinates remain visible while panning.
- **[Explicit]** Playback starts in real time and runs one world clock, at one
  adjustable rate, for clouds, pressure, currents, and every other procedural
  process. Calendar controls and eclipse presets move the world clock without
  overriding orbital state, view, playback, tuning, or diagnostics.
- **[Explicit]** Collapsible scene controls group colors by the surface being
  rendered, followed by meaningful appearance tuning of named compromises.
  Changes take effect immediately; physical terrain, depth, and grounding remain
  authoritative.
- **[Explicit]** Material and light switches work independently; hiding either
  removes its color contribution without changing the underlying world. Sun,
  Moon, clear-sky light, canopy light, and shadow effects stay separately
  inspectable. Hiding all materials or all light gives black output; intermediate
  values have no separate output switches.
- **[Explicit]** Diagnostics follow causes before consequences: primary
  atmosphere, derived weather, transport, then clouds, shadows, lighting, and
  composition. Individual pressure bands and wind mechanisms stay separately
  inspectable without diagnostic-only world fields.
- **[Explicit]** Occluder-grid inspection shows each per-frame occluder grid
  window aspect-preserved with field colors and coverage/resolution readouts, and
  marks any lookup outside its window. A direct reference composition evaluates every
  field per pixel; production contains no playground instrumentation.

## Open questions

| Area | Unresolved choice |
| --- | --- |
| Boat artwork | Whether to adopt semi-stylized hull sprites with animated cloth sails |
| Progression | Progression, matchmaking, ship-class, weapon, and custom-action rules |
| Grounding | Recovery, rock damage, draft, spawn clearance, and friction tuning |
| Seakeeping | Whether steep or breaking seas swamp, damage, capsize, or broach hulls |
| Navigation | Large-ship drafts and reef-passage availability by class |
| Combat | Health, impact thresholds, damage conversion, and hull-zone balance after playtesting |
| Rain haze | Whether falling rain between the camera and the sea veils the view as an eye there would see it, which heavy rain does strongly, at the cost of legibility |
