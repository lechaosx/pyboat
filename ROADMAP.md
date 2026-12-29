# Roadmap

What the owner wants built, in the owner's order, then what is undecided and
what was decided against. Check the code before calling an item unbuilt. The
orchestrator removes items as they land and adds open questions from reports.
Only the owner drops or reorders wanted items.

## Wanted

### Now

- **A benchmark page** that opens on any device and gathers as much as it can
  about how the game performs there, with a profile of where the time goes.
- **Even motion on phones**, also below 30 FPS.
- **A lost connection shows a message and a timer** over the sea. The page
  reconnects meanwhile; when the time runs out, the player is out of the match.
  Proposed: the 30 seconds for which the server keeps the boat.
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

- **Shore waves, surf and swash.** Published as the trial "Surf on beaches" for
  sandy ones. Before it can be on for everyone it must cost far less on the
  lowest preset. Still missing: surf on rocks and reefs, and boats that feel it.
- **Sheltered water, the rest.** Land and reefs already limit waves and swell.
  Still missing: sea ice that blocks waves, mud beds and brown water, whose hard
  sediment cap becomes a smooth saturation, and plants of sheltered shores.
- **Waves on currents.** Waves steepen against a current, and a strong one stops
  them.
- **A way to see currents.** The place in the order is not confirmed.
- **Richer coasts, the rest.** Clearly different kinds of shore, each
  recognizable from above, that blend naturally into their neighbours. Five
  rocks with their own stones, sand and belts of weed, drowned valleys and coral
  reefs exist; more kinds are missing, such as silted bays. The place in the
  order is not confirmed.
- **Polar coast**, together with the sea ice: milky plumes of glacial flour, an
  ice foot and brash ice. Whether glaciers end in cliffs at the sea is open.
- **Drawing the swell cheaply.** Noted, not scheduled. Boats already ride it.

### Graphics settings

- **Four levels: Minimal, Performance, Balanced and Quality.** Performance holds
  a steady 30 FPS on a phone, Balanced is meant for laptops, and Quality gives a
  desktop as much as possible.
- **Minimal** draws only what matters for play as simple flat shapes, with dots
  that move with the water instead of the sea, for the weakest phones. It shows
  the same amount of sea as the other levels. Published as the trial "Simple
  graphics"; whether it becomes a level is open until it has been played on a
  real phone.

### Life, air and sky

- **Birds that move in swarms.** Only visual, near the view. A few
  gulls already fly along coasts, each on its own.
- **Clouds seen from above.** Every cloud lies at its real height, and those
  below the camera are drawn. In play the camera is 1 km up, so the higher ones
  show only as shadows and light, at no extra cost. Low clouds give no ambient
  light yet. In this order:
  - **A camera that climbs** in wide views and comes down through the clouds
    when a player joins, with cumulus and the cloud deck drawn below it.
  - **Cirrus.**
- **Aurora.** From above only its faint light shows.
- **Sound**, procedural or semi-procedural, beautiful and realistic: sea,
  sailing, wind, surf, storms, rain and creaking hulls. It changes with distance,
  and thunder arrives late. It plays water, sail, wind, rain, simple surf,
  creaks, thunder, ramming, leaves, gulls and crickets. Next come surf and bow
  slaps from the drawn waves, then other boats' sails, grounding, ice and the
  salvage run's cargo. Levels and phone cost are open.
- **Seagrass, more swaying plants, and algae above the tide.**

### Smaller

- **Sea gloss and wetness follow the water's height.** Not very important; at
  the end.
- **Denser detail on raised land**, which now gets the detail of land at sea
  level (see Land detail below).
- **Gusts show as faint round spots in the Sun's glint** in views of about
  2.5 km and wider.
- **Light under cumulus joins the diffuse light**, with a check that overcast
  dims the ground as much as measured.
- **Cloud shadow edges are pixelated** in views of 3 km and wider. Decks and
  cirrus should store the distance to their rim, as cumulus do.
- **Air over islands:** its humidity, and polar pressure (see Weather below).
- **Rain begins softly everywhere.** In places it jumps from none to hard within
  centimetres, where the lift of the air near the ground changes sign
  (`surface_air_lift`), and a shower's shade then has a hard edge.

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

### Gameplay

Starts now, beside the work above. Each step starts only when the one before
proved to be fun.

- **Prize Run**, which replaces today's Salvage Run: a free-for-all that plays
  the same offline, where computer captains take the place of players. There are
  no friendly ships and no trader. A little cargo drifts in, but most comes from
  boats that sink, at first by ramming. It weighs the boat down, and sinking
  spills it. For now a player can go home at any moment and keep what is aboard.
  Open: whether leaving a fight should be harder. A ban lets harmless boats
  around a strong one keep it from leaving.
- **Guns and cards:** weapons such as cannons and exploding barrels, and
  upgrades chosen during a run.
- **Online:** the same rules on a shared sea, with 40 m of it from top to bottom
  of the screen instead of 15 m, and boats that stop when the player lets go of
  the controls, as offline. Proposed: computer captains fill the empty places,
  marked as such.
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

- **Special actions:** how many the player has besides steering. The Prize Run
  starts with one, throwing cargo out; the crew rows by itself when the sail
  can't do what is asked.
- **Boat style:** whether boats stay stylized in the realistic world, and
  whether hulls become semi-stylized sprites with animated cloth sails. Painted
  sprites suit single details such as trees, rocks and wreckage.
- **Zoom:** whether it stays fixed or widens for bigger or faster boats.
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
- **Short waves on phones:** Performance draws two layers of short waves.
  Whether a phone holds 30 FPS with them and stays cool needs a benchmark on
  one.
- **One wave pattern per view:** only if waves run over budget. Wide views would
  lose local waves, and crests under other boats would stop matching the server.
- **Current ripples:** whether currents ripple sand where they outrun the waves.
- **Sand color:** whether beds need shells and dark grains, which would still
  show inside a boat's shadow. The sand's color already follows the coast's
  rock, and shell and coral in warm water.

### Weather and light

- **Clearer night:** whether the trial of that name replaces the present night,
  which hides coasts and unlit boats almost completely. Black basalt coasts stay
  faint in it until surf shows them.
- **Clouds have no depth.** Rain onset and thickness need cloud depth, mixing
  and the humidity of the upper air. This is behind several questions here; cold
  oceans, for one, rain too rarely.
- **Storm rain:** whether air should rise more in stronger storms. Winter now
  rains about as often as summer at 40–60°, near the low end of what is
  observed.
- **Deck scale:** whether the cloud deck also follows weather systems. It would
  put rain under the drawn deck, but cover would change about twice as fast.
  Without it, showers bring only a shade of their own.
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

- **Hiding as part of the game.** The server limits how far each player sees. A
  changed client can still draw everything within that distance, so the server
  would have to work out what darkness and weather hide, at a cost that isn't
  worth it. Darkness and weather set the mood.
- **Cheaper stand-ins for caustics, or a fallback for them.** The present map
  stays (e79e172, b59546d).
- **Glints drawn as points or glitter of their own.** The Sun's flecks on the
  drawn waves are wanted.
- **A veil of glare** around bright light: invisible even in its strongest case
  (d7c4e1e).
- **Clouds reflected in water, sky color by direction, and aerosol in layers:**
  invisible in the game's view.
- **Floating kelp and caustics below the Quality preset:** on a laptop's chip
  they push Balanced over its frame in shallows and at kelp coasts.
