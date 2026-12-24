# Roadmap

What the owner wants built, in the owner's order, then what is undecided and
what was decided against. Check the code before calling an item unbuilt. The
orchestrator removes items as they land and adds open questions from reports.
Only the owner drops or reorders wanted items.

Gameplay starts when the owner is happy with graphics and physics.

## Wanted

### Now

- **Foam** for wakes and whitecaps together. Wakes have foam already; whitecaps
  were removed because they looked wrong. The two are one material:
  - Whitecaps are seeded breaking events that need no history, so the first
    frame shows a sea that has been running.
  - They gather on the drawn dominant crests without changing the mean coverage.
    Coverage follows wind speed by Monahan and O'Muircheartaigh's law and levels
    off at the plateau Holthuijsen et al. measured. Breaking segments have the
    lengths Gemmrich et al. measured.
  - Fresh foam rides the crest and leaves foam behind, which stays there, ages
    and drifts with the water.
  - Fresh foam is solid and hides the water beneath. Old foam opens into a net,
    and its thin film lets the water show through.
  - Foam is lit like land, takes every shadow, and close up casts a short one
    that removes the glint beside it.
  - The lowest graphics preset draws it at half resolution.
- **Foam's shadow on the seabed.** Built but not landed; it waits for the new
  foam.
- **V-shaped wake waves.** Partly built, not landed. A boat that stops must not
  leave frozen waves behind.

### Sea and shore

- **Shore waves, surf and swash.**
- **Sheltered water.** Land and the open distance upwind limit waves, islands
  shadow the swell, and sea ice blocks waves. With it come mud beds and brown
  water, whose hard sediment cap becomes a smooth saturation, and plants of
  sheltered shores.
- **Waves on currents.** Waves steepen against a current, and a strong one stops
  them. Rare in the game, because its currents are slow.
- **Currents worth playing with, and a way to see them.** They should vary, be
  semi-realistic and make sailing more fun. The simulation has currents; check
  what they do for play first. The place in the order is not confirmed.
- **Sea ice redone**, without cartoonish cells: floes of many sizes, open leads,
  ridges and melt ponds.
  - The ice near the poles, on land too, visibly changes with the seasons and
    reaches further in winter. Today land ice follows the yearly mean and stays
    put, while sea ice solid enough to stop boats starts near 64° in winter and
    77° in summer.
  - The wall stays closed in every season and for every seed, guarded by a test.
    Calculated from today's climate, it always closes from about 88°.
- **Richer coasts.** Clearly different kinds of shore, each recognizable from
  above, that blend naturally into their neighbours. The place in the order is
  not confirmed.
- **Polar coast**, together with the sea ice: milky plumes of glacial flour, an
  ice foot and brash ice. Whether glaciers end in cliffs at the sea is open.
- **Drawing the swell cheaply.** Noted, not scheduled. Boats already ride it.

### Graphics settings

- **Four levels: Minimal, Performance, Balanced and Quality.** Performance holds
  a steady 30 FPS on a phone, Balanced is meant for laptops, and Quality gives a
  desktop as much as possible.
- **Minimal** draws only what matters for play as simple flat shapes, with a grid
  instead of the sea, for the weakest phones. First a small trial on a real
  phone: one boat, an island, wind and waves. It shows the same amount of sea as
  the other levels.

### Life, air and sky

- **Birds and fish**, gulls first. Only visual, near the view, moving in swarms.
- **Sea fog.** Weather may hide boats, but mostly as a symbol: fog covers boats
  like everything else and isn't tuned for hiding.
- **Clouds seen from above.** Every cloud lies at its real height, and those
  below the camera are drawn. In play the camera is 1 km up, so the higher ones
  show only as shadows and light, at no extra cost. In this order:
  - **Scud**, ragged low cloud, as beautiful as possible, on a layer the other
    clouds can reuse. It adds depth and shows the wind. Low clouds give no
    ambient light yet.
  - **A camera that climbs** in wide views and comes down through the clouds
    when a player joins, with cumulus and the cloud deck drawn below it.
  - **Cirrus.**
- **Aurora.** From above only its faint light shows.
- **Seagrass, more swaying plants, and algae above the tide.**

### Smaller

- **The tide follows the drawn Moon.** `tide_height_m` adds the Moon's phase to
  the Sun's hour angle, while the drawn Moon uses its own position in the sky.
- **Sea gloss and wetness follow the water's height.** Not very important; at
  the end.
- **Denser detail on raised land**, which now gets the detail of land at sea
  level (see Land detail below).
- **Gusts cut the glint into sharp patches.** Recheck; may be fixed.
- **Light under cumulus joins the diffuse light**, with a check that overcast
  dims the ground as much as measured.
- **Cloud shadow edges are pixelated** in views of 3 km and wider. Decks and
  cirrus should store the distance to their rim, as cumulus do.
- **Air over islands:** the time scale of its anomaly, its humidity, and polar
  pressure (see Weather below).

### Maybe

- **Hurricanes.**
- **Cumulus water loss:** a study of taking cumulus thickness from cloud water
  instead of a tuned value.
- **Cloud deck from fronts:** a study of deriving its thickness from the lift of
  Earth's fronts.
- **Cheaper wind convergence**, from neighbouring points of the grid.

### Last of the graphics and physics

- **Test worlds:** small hand-made worlds that run through the production code.
  The owner reviews the plan first.

### Then gameplay

Each step starts only when the one before proved to be fun.

- **Salvage Run:** a short offline run of collecting cargo, which weighs the
  boat down, and banking it at a trader, against a few computer boats.
- **Guns and cards:** weapons such as cannons and exploding barrels, and
  upgrades chosen during a run.
- **Online:** the same rules on a shared sea.
- **Ship classes.**
- **Weather as events.**
- **Logs and trials:** a captain's log and timed courses.
- **Boarding.**
- **Big ships.**

### Not placed in the order yet

- **Progression, customization and matchmaking** by skill, equipment or
  progress.
- **Smarter computer captains**, who act on their ship's state and abilities.
- **Native desktop and mobile apps.** The browser stays first.
- **Older clients keep working:** a client plays on servers of the same major
  version and the same or an older minor one. Today both need the same protocol
  version.

## Open questions

### Game

- **Special actions:** how many the player has besides steering.
- **Boat style:** whether boats stay stylized in the realistic world, and
  whether hulls become semi-stylized sprites with animated cloth sails. Painted
  sprites suit single details such as trees, rocks and wreckage.
- **Zoom:** whether it stays fixed or widens for bigger or faster boats, and how
  much sea the screen shows from top to bottom, 15 m or about 40 m.
- **Rules** for progression, matchmaking, classes, weapons and actions.
- **Combat:** health, impact thresholds and damage by part of the hull, after
  playtesting.
- **Grounding:** getting free, damage from rocks, draft, spawn clearance and
  friction.
- **Reefs by ship size:** the draft of large ships and which passages they can
  use.
- **Heavy seas:** whether steep or breaking waves swamp, damage, capsize or
  broach boats.
- **Length of a day:** whether it lasts a real day in play.
- **Sound:** whether and when it returns. It would carry sea, sailing, wind,
  surf, storms, rain and creaking hulls, change with distance, and let thunder
  arrive late. The code is in `crates/browser/src/sound.rs`.

### Foam and wakes

- **Coverage:** whether to use Holthuijsen et al.'s own whitecap and streak
  fits, once their coefficients can be found.
- **Amount:** which measurement sets how much of a hull's wave-making breaks
  into foam. The present value was matched to photographs.
- **Film life:** how long the thin film lasts. Also matched to photographs.
- **Cost:** where a wake's cost in the scene lies, up to about 0.8 ms at 1080p
  on a Radeon 780M, and how to pay it only near wakes.
- **Wake waves:** whether they and the smooth band behind a boat read as a wake
  in motion. In still frames they only disturb the glint on calm water.

### Water and shore

- **Swell:** whether it can be drawn within budget. The full spectrum cost about
  2.8 ms for crests that show only from about 2 km. Two or three waves might
  cost 0.5–0.8 ms but look too regular; a coarse grid is the other candidate.
- **Short waves on phones:** whether the lowest preset can afford a second
  layer. Needs a phone benchmark.
- **One wave pattern per view:** only if waves run over budget. Wide views would
  lose local waves, and crests under other boats would stop matching the server.
- **Current ripples:** whether currents ripple sand where they outrun the waves.
- **Sheltered rock:** whether its plants and lichen follow each coast's own
  waves, once coasts limit waves.
- **Sand color:** whether beds need shells and dark grains, which would still
  show inside a boat's shadow.

### Weather and light

- **Clouds have no depth.** Rain onset and thickness need cloud depth, mixing
  and the humidity of the upper air. This is behind several questions here; cold
  oceans, for one, rain too rarely.
- **Storm rain:** whether air should rise more in stronger storms. Winter now
  rains about as often as summer at 40–60°, near the low end of what is
  observed.
- **Deck scale:** whether the cloud deck also follows weather systems. It would
  put rain under cloud, but cover would change about twice as fast.
- **Stratus thickness:** whether thick stratus and stratocumulus let through as
  much light as measured.
- **Stratus height:** whether it moves down to its real 0.5–1.5 km, where it
  would lie below the camera.
- **Subtropical low cloud:** whether it needs more than today's stratus. Cover
  falls short at 10–20° in summer, 0.24 against 0.31.
- **Low Sun on cloud decks:** whether light should enter through their gaps and
  edges, where a flat layer passes almost none.
- **Thick cumulus shadows:** how their sharpest rims come to span the whole
  penumbra instead of 0.9 of it.
- **Air mass over days:** whether temperature anomalies should change over days
  rather than hours. At one place on land they swing 35 °C within a January day
  at 50°.
- **Island humidity:** whether islands take their moisture from their own air
  instead of the sea's. At 40–60° their air is 7–8 °C warmer than the sea's in
  summer and 3–10 °C colder in winter, yet it holds the sea air's water.
- **Polar pressure:** whether polar systems should carry less wind. Their highs
  reach about 1100 hPa, above Earth's record.
- **Cold air under rain:** whether it should spread out as gust fronts.

### Look

- **Switching detail levels:** whether the jump between stored ground levels
  needs blending. Judged in motion.
- **Smooth edges:** whether shorelines and the edge of sea ice get smoothing.
- **Land detail:** how detail accounts for height and slope. Land above about
  260 m loses some of the finest texture, now only in lab views; it matters if
  the zoom changes. Drawing such land directly is too slow, 10–20 ms.

### Physics

- **Added mass of water:** whether sail, keel and rudder should feel all the
  water they push aside, not only when they spin. With 64 boats and one hard
  collision the full model took nearly nine times as long per step, and no
  measured boat shows which model is closer. If it is built, water acceleration
  comes from the waves' phase alone, and forces from differences across the hull
  wait for better waves and currents.

### Performance

- **Worst view:** how to lower the cost of the forced bench: the ground stored
  per frame, and the water, sea-ice and cloud branches.
- **Ground wetness:** how it fits the scene shader without slowing every view.
  Either smooth wetness moves to the coarse grid, or land and water get separate
  programs.
- **Skipped code:** why water gets slower from sediment code it never runs.

## Decided against

- **Hiding as part of the game.** A changed client can draw whatever the server
  sends, so the server would have to decide what each player sees, at a cost that
  isn't worth it. Darkness and weather set the mood.
- **Cheaper stand-ins for caustics, or a fallback for them.** The present map
  stays (e79e172, b59546d).
- **Glints drawn as points or glitter.**
- **A veil of glare** around bright light: invisible even in its strongest case
  (d7c4e1e).
- **Clouds reflected in water, sky color by direction, and aerosol in layers:**
  invisible in the game's view.
- **Floating kelp below the High preset** (f7ec968).
