# Controller handover

**Next step — play the same starts with the owner.** The dinghy turns across
the wind more readily with the 7/8 correction, but can sail through a space
where the player meant to stop. The brig can tack with a gradual stick turn.
It struggles to reverse the helm while backing. Shorter orders help.

This is a research snapshot on `codex/controller-handover`, based on
`eed1c0f`. It carries the brig crew and wheel work, the controller settings
used for comparison and three playable research presets. The original
**Simple · live game** dinghy is the production control. The brig is a
playground boat. No new sailor has been selected for production.

Keep the owner's two manual axes and device mapping intact. The player
chooses the maneuver. The sailor may trim sails for the current request
within real actuator limits. Keep direct helm, with no automatic tack,
heading lock, helm reversal, inferred destination or runtime search over
maneuvers or trim candidates. Sweeps below are player inputs or offline
experiments. Wait for a human side-by-side comparison before changing live
handling. This handover authorizes no merge, deployment or server restart.

## Play it

Follow [Start here](README.md#start-here). Run `npm ci` and `npm run dev`
with the project toolchain. No multiplayer server is needed.

1. Open `/playground/` in a WebGPU browser. In **Drive a boat**, choose the
   hull first, a beam reach and a preset. Spawn in open water. **Repeat
   start** restores the starting place and clock. Repeat the approach too.
2. Compare **Simple · live game** on the dinghy or **Path-aware reverse +
   quartic** on the brig against **Research · forward only**. Then change
   one thing at a time by comparing the other research presets to forward
   only. The normal spawn defaults are different from these references.
3. Try a full drag about 30° upwind of the starting bow for 10 s dinghy or
   120 s brig. Aim 60° beyond headwind on the other side. First follow the
   bow with about 45° lead. Then repeat and point at the final direction
   immediately (a flick). On a missed brig flick try returning to 45° lead
   after 10 s. Watch the wake, time spent moving backward and room consumed.
4. Repeat for a different purpose. Try to stop short of an imagined line
   one boat length beyond the bow and back straight out. Compare S alone,
   S with A or D, and holding the drag 135° from the **initial** bow toward
   the wind. Try a smaller reverse component too. Watch the whole hull.
5. On the brig hold S for 30 s, keep S down and add A for 12 s, release
   A for 18 s, then add D for 30 s. Compare with holding A for all 30 s.
   Mirror it. Try a full stick 14° off the stern then 45° off the other
   side, re-aiming every two seconds. The speed readout is unsigned.

Use `/playground/controller-lab/` for A/B order maps and 24 s held inputs
in fixed wind and deep still water. A brig tack can take minutes. Use Drive
for the whole maneuver. Ask what the player meant at the start of each
rearward diagonal, whether they can tell when sternway starts, how easily
they recover, and whether the sail motion looks distracting. Record both
successful and failed attempts with hull, preset, world, course and inputs.

## What changes between presets

[Browser mapping](crates/browser/src/lib.rs) in `player_motion_intent`
rotates a world stick into the hull every tick, scaling the larger absolute
component to stick radius. Full radius at 122° gives about −0.625 forward
and full turn. A fixed world stick changes both orders as the boat rotates.
Keys stay boat-relative. In sternway a direct rudder usually swings the bow
opposite the helm input. The same instantaneous request can come from a
player trying to turn forward or brake and back out.

| Research preset | Sail assistance in addition to the common trim |
| --- | --- |
| Forward only | On forward turns, use available canvas for yaw while protecting thrust and position lightly loaded square yards for the turn. No reverse assist. |
| 7/8 reverse (Projected) | Same forward rule. When reverse is weaker than turn, ease angles opposing yaw toward the turn. Preserve guarded cloth, sheet effort and the backing side. Full keyboard diagonals match Forward. |
| Astern | Same forward rule. Under reverse orders with sternway, ease angles and reduce cloth opposing yaw **opposite** the helm. Even full keyboard diagonals can change. |

These are separate alternatives. All use guarded Angle then canvas, Smooth
neutral, Always and direct helm. The dinghy also uses NearBacking and a peak
torque cap while backing. Select intact presets in
[controller settings](playground/src/controller-settings.ts). Rust checks
the combinations in [controller.rs](crates/game/src/controller.rs).
Follow `allocate` in [game](crates/game/src/lib.rs), `LoadCurve` in
[angle_canvas.rs](crates/game/src/angle_canvas.rs) and the multi-sail loads
and crew in [brig.rs](crates/game/src/brig.rs).

## Evidence and how to repeat it

The numbers below come from native scripted experiments on earlier working
copies, before rebasing this branch. They are descriptive comparisons on
reused starts, with no players, network delay or collisions. The exploratory
drivers and raw traces are outside this snapshot. These recipes describe
how to reconstruct the comparisons. The branch tests cover selected
behavior, not these full grids. Recheck on this checkout before tuning.

### Procedural water

Use 60 Hz, a 64 km square, seed `0x5eed`. For site index i use metres and
simulation ticks as follows.

```text
x    = 100 * ((197*i + 19) % 509 - 254)
y    = 100 * ((281*i + 71) % 487 - 243)
tick = 60 * ((17971*i) % 864000)
```

Spawn aligned with the true wind **velocity** rotated +90° for even i,
−90° for odd. Start with local water velocity and zero rotation and surface
angles. Hold the full world stick another 30° in the same signed direction
from the starting bow with Forward for 600 or 7,200 ticks (dinghy or brig).
Use `procedural_boat_environment`, browser input mapping and
`Controller::step` every tick. Switch via `set_settings` keeping motion,
crew and rig. The initial selection used deep starts, handoff headway
≥0.5 m/s, wind ≥3 m/s and upwind bearing 40–80° into the turn.

| Hull | Original 18 indices | Later eight for reversal and exit checks |
| --- | --- | --- |
| Dinghy | 0 2 4 5 6 7 10 13 14 15 19 20 22 23 25 26 28 29 | 101 103 104 106 108 109 110 111 |
| Brig | 2 6 7 10 20 23 30 31 32 37 39 46 47 48 54 55 57 58 | 100 108 110 116 123 131 133 139 |

Live paths see different subsequent weather. Frozen controls keep handoff
wind, water velocity and depth, dropping wave acceleration and yaw moment.
Use signed surge relative to local water, integrate its negative part for
backing distance and unwrap heading each tick. Measure displacement over
ground separately. Following the moving wind line can count a wind shift
as a crossing.

**Tack.** Fix the goal 60° past handoff headwind. Sweep at full radius,
limiting lead to 45° every quarter second, or hold the goal from the start.
Count any continuous 3/15 s within 10° with headway by 30/360 s. Each entry
is holds out of 18. Reference is Simple or Path-aware reverse + quartic.

| Hull and input | Reference | Forward | Projected | Frozen Forward / Projected |
| --- | ---: | ---: | ---: | ---: |
| Dinghy sweep | 18 | 18 | 18 | 17 / 17 |
| Dinghy flick | 14 | 6 | 13 | 9 / 15 |
| Brig sweep | 12 | 14 | 14 | 18 / 18 |
| Brig flick | 0 | 0 | 3 | 0 / 1 |

The sweep never requested reverse. At 75° lead Forward and Projected held
16 dinghies and eight brigs. At 105° both asked for reverse and Projected
gained four holds on each hull. Brig flick backing averaged 422 → 282 m.
At site 48 it grew from 544 to 623 m even though the sweep held from 131 s.
At dinghy site 7 Forward backed 36 m, Projected held from 10.33 s and Simple
from 8.08 s. These two sites make useful contrasting replays.

**Brake.** Let L be 4.05 m dinghy or 37.49 m brig. Clear means the whole
hull stays short of a line 1 L beyond the initial bow for 20/120 s. Back
out means the origin reaches 1 L behind its start on the initial axis over
ground while backing through water for at least 181/901 consecutive samples.
Joint requires both. Exit also keeps the whole hull within ±1 L laterally
through first back-out.

| Input toward initial wind side | Forward joint / exit | Projected | Astern |
| --- | ---: | ---: | ---: |
| Dinghy S + turn | 9 / 5 | 9 / 5 | 9 / 4 |
| Dinghy fixed 135° | 9 / 6 | 0 / 0 | 9 / 6 |
| Brig S + turn | 16 / 15 | 16 / 15 | 15 / 14 |
| Brig fixed 135° | 16 / 15 | 16 / 14 | 16 / 15 |

Straight S gave 3 dinghy joint successes with Forward and Projected versus
12 Simple. Brig gave 14 with all three of Forward, Projected and Quartic.
At quarter reverse with full turn, dinghy clearance alone fell 16 → 4
with Projected. At half reverse it fell 18 → 11. None of the boats stayed
below 0.2 m/s over ground through a 3/15 s pause after releasing at the
first approach speed ≤0.2 m/s checked every 250 ms. Waves can trigger that
cue early. A momentary near-stop is a poor proxy for safe clearance.

**Reverse steering.** Hold S until 1 s continuous sternway, checked every
250 ms within 20/120 s. Try both initial helm signs for 6/30 s then opposite
for as long, still holding S. Require net backing each leg and >5° yaw
opposite input both raw and beyond a matched centered-helm run from each
leg's start. For short key, center after 12 s of the first 30 s. Half helm
uses half on both legs. Counts include nonstarts. The eight later sites per
hull were held out of the original reversal comparison.

| Brig | Original Forward / Projected / Astern of 36 | Later of 16 |
| --- | ---: | ---: |
| Full | 0 / 0 / 2 | 0 / 0 / 0 |
| Short key | 10 / 10 / 24 | 2 / 2 / 7 |
| Half helm | 4 / 4 / 21 | 1 / 1 / 6 |

Raising the threshold to 10° cut Astern's original half-helm result to
3 and short key to 12. A 14° then 45° stick with ±6° simulated error every
2 s improved 5 → 15 at 5°. A separate fixed 30 s S approach over 27 sites
gave 19/54 raw short-key pairs versus zero full, with only five sites
working short in both directions. Four starts still had slight headway at
30 s. Timing and centering controls matter.

Only 28 of 36 original dinghy attempts reached the trigger with Forward.
All three presets passed 24 full and 26 half. Astern cut median first-leg
backing from 2.22 to 1.64 L at full helm. On the later eight, Forward /
Projected / Astern gave 2 / 6 / 2 dinghy flick holds and 5 / 0 / 4 fixed
135° exits. These sites overlap a separate braking study below.

### Why the brig takes so long

The command switched on the first tick. Two helmsmen through 42:1 gearing
give 15.435 kN·m stall torque, 147 W peak mechanical power and 13.74 s
unloaded from 30° to center. Under reverse flow water can pin the blade at
the stop. In a straight tow probe, restore hull speed, pose and zero yaw
each tick, keeping blade angle and rate. From −30° order +30°.

| Speed magnitude (m/s) | 0 | 1 | 2 | 2.5 | 2.6 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Seconds to center ahead | 13.80 | 12.97 | 10.95 | 9.88 | 9.68 |
| Seconds to center astern | 13.80 | 15.25 | 22.53 | 56.68 | >90 |

At 30° the straight-flow stall estimate is 2.51 m/s. Sway and yaw change
local flow. All 16 original Forward brig full-key misses of center by 30 s
saw opposing water torque exceed stall with >1 s within 0.05° of the stop.
None of the 20 timely crossings saw overload before center. They still took
a median 17.8 s. Allowing 90 s counterhelm raised paired successes from
0 to 13 Forward and 2 to 26 Astern. Earlier raw scoring without the matched
center control gave 14 Forward. No sign or input-delay defect emerged.

## Experiment map

These are earlier alternatives and diagnostics. Only the three Research
entries above correspond to the final comparison. In particular, **Smooth**
in the early reverse studies means the unprojected correction, distinct
from the Smooth neutral setting. In comparisons of reverse rules **Off**
means Forward. In the first forward studies Off disables all sail assistance.

### Rig, crew and tacking

- Before the crew change, a 74,964-replay screen at `8c0282d` favored a
  strict canvas cap with side hold for dinghy braking and different brig
  assists for progress and tight turns. Treat those rankings as historical.
  With independent sail orders, keeping the fore backed and gathering the
  main let the old brig cross in 82 s at 11 m/s. Holding both squares lost
  yaw 35° short as rudder force faded and the main opposed the turn.
- Sixteen rig variants across mirrored 5/11/17 m/s winds gave zero of 96
  W-and-steer recoveries within 360 s. Only rigs allowing both yards 60°
  recovered by 1,200 s. [Niagara's manual](https://brigniagara.files.wordpress.com/2015/04/niagara-seamanship-1st-edition-complete.pdf)
  and [the sail study](https://doi.org/10.1080/19942060.2009.11015255)
  give working settings, insufficient to identify whole-mast stops.
  The game lumps sails together and omits staysails. A pressure shadow
  affected downwind speed. Adding circulation changed yaw but rescued no
  tacks. Increasing crew pull alone also failed to rescue W.
- The 42:1 trial versus two hands at 30:1 saved about 25 s turning 30°
  toward wind from abeam at 17 m/s but slowed unloaded travel and increased
  overshoot. Gearing and crew strength are estimates. With the new crew
  and ordinary trim W still fell 18/12/18° short. Independent main
  gathering recovered in 308/161 s at 5/11 m/s and failed at 17 despite
  crossing and backing 333 m. These scripted sail changes diagnosed
  available forces. They are outside the player's controls.

### From trim choices to Forward

- **Neutral and reverse path.** Tiny drive requests could change the chosen
  angle root and all the cloth. Easing effort with cloth softened that jump.
  At 17 m/s abeam a full dinghy crossing could face 374 N·m against a
  75 N·m motor. NearBacking tries the accessible side. The guard gathers
  before crossing peak drive. Eased angles can strand a bare boom. Going
  straight to peak with proportional cloth got eight of eight moving
  dinghies backing after 120 s at 1% reverse, but Peak failed all three
  flicks. Grading the brig's gathering softened tiny orders at a cost in
  partial braking. A quarter reverse can already save most of the initial
  distance because full and partial orders share travel limits.
- **Turn axes, analytic step, thrust relaxation and gates.** After W for
  10 s, re-aim a 45 px sideways drag on a 64 px radius every 250 ms for
  10 s, offset 0, ±1, ±3 or ±8 px fore/aft, then W for 10 s. Across both
  signs, 61/90/130° and 5/11/17 m/s, Path + Quadrant + Bounded gave zero
  wrong turns of 126 versus five for Blend. Zero-drive gating missed tiny
  residual inputs. A local angle and cloth step matched mixed recovery
  with fewer boom reversals. Relaxing thrust both ways gave an 80° wrong
  turn in strong wind. Allowing extra forward thrust helped the dinghy.
  Always gave more ordinary brig yaw, yet none of the constrained analytical
  variants settled a tack in 27 tries each by 360 s.
- **Quartic, allocation and continuous loading.** At 11 m/s on a 45°
  sweep Quartic bought 87.6 kN·m mean requested yaw gain for 6.70 kN
  forward force lost versus 1.35 kN·m for 0.068 kN with tight constraints.
  Keep fore cloth at the old brace, unload opposing sails and move the main
  while light. The exact exponent mattered less. On 14 common successful
  outward legs, simple yaw-based allocation backed 98 m on average, staging
  bare sails 44 m and combining staging with load allocation 27 m. Testing
  for exactly zero cloth gave abrupt orders. Estimating spare line pull
  from the larger of exposed and requested cloth gave 33 m with local
  allocation and a shared thrust reserve. It ignores moving leverage and
  pressure differences across a yard. Pure helm from rest still gave wrong
  yaw in 10/18 brig and 3/18 dinghy cases.

### Before the 7/8 projection

- **Reverse trade.** A half step toward feather reduces adverse yaw without
  stepping through feather. Applying it on all reverse turns cost backing.
  Fading by smoothstep on the cubed reverse/turn ratio restored all 108
  held backing-dominant outcomes per hull from motion and again from rest.
  Linear and squared fades lost light-air flicks. A circular fade amplified
  jitter near equality. A fixed world stick can still leave this sector.
- **Manual envelope and recovery.** On flat water after 10/120 s approaches,
  use 4.7/8.4/12.6/16.3 m/s from 54/60/67°, steady or shifting ±12° with
  ±32% gusts. Require headway within 10° through the final 3/15 s of
  30/360 s. With ±10° lead error every 0.5/2 s, 45° full-radius sweeps
  settled 30/36 brigs. Switching from flick or 90° lead after 10 s kept
  those 30. Waiting for sternway cost minutes in some runs. Releasing
  turn 10° early under W left 35 brigs overshooting. The dinghy flick
  settled 31/36 by 30 s and all by 60 s. These results predate Projected.
- **Heading and balance.** A steady stick 42° off upwind in 12.6 m/s left
  the brig bow 11.14° and travel 14.29° farther off wind. The blade was
  within 0.003° of demand. Error supplies the turn needed to balance rig
  torque. Reducing canvas to balance about lateral resistance cost 32% of
  target thrust there and still left drift. Balancing about the hull
  origin worsened broad reaches. Score heading and track separately.

### Projection, stability and cost

- **Smooth audit and guard projection.** At rest in 5 m/s from −15°, turn
  1, adjacent f32 forward inputs −0.20274080336 and −0.20274081826
  switched dinghy canvas from bare to full. Rechecking the corrected trim
  across the drive crest released the motor. The effort boundary at −0.05
  also jumped. Projecting the angle inside the already guarded backing arc
  removed four reproductions across both hulls. Across 155,520 reverse
  stick pairs per hull, canvas jumps over 0.1 returned to Forward counts
  of zero dinghy and 24 brig. Bow and stern side switches remain.
- **Margin.** Using all estimated room let moving apparent wind or boom
  overshoot toggle the guard. Late physical cloth reversals reached 181
  dinghy and 2,400 brig, often tiny. Slope and curvature bounds still
  cycled. Both 3/4 and 7/8 kept 42 shifted dinghy flick pairs with few
  reversals. At 5 m/s the latter returned in a median 24.63 versus 27.03 s.
  This is empirical. On the original 30/360 s flat-water grid from 61°
  with a 122° aim and 5/11/17 m/s, Projected settled all three dinghy
  flick pairs versus one Forward and no brig flicks. Both retained 17/18
  dinghy and 14/18 brig full sweep pairs at 30/45/50/60/75/90° lead.
- **Braking reserve.** A separate penalty for braking lost per yaw gained
  required two more target-load evaluations. At strength 3/4 it gained two
  dinghy near-stops at 0.2 m/s but lost six brig world-stick stops and ten
  held turns toward input. Changing the cutoff changed the conclusion.
  Even Projected can add 1.32 m forward travel without new positive drive.
- **Runtime.** Desktop release builds replayed identical snapshots with
  precomputed parameters, timing orders alone. Mixed 64-boat estimates
  were 10/34 µs native and 16/52 µs Node WebAssembly for dinghy/brig.
  All brigs reversing took about 103 µs in Node. Using libm for reverse
  atan2 and sine removed last-bit differences on 49,152 states per profile
  and 1,024-tick closed loops. This predates Astern and says little about
  phones, browser frame cost or longer prediction traces.

### Remaining experiments and open choices

**Straight braking and crossing path.** In 15 of 18 original dinghy starts
the boom was just outside the drive peak. NearBacking chose the shroud and
all 15 missed joint clearance and back-out. Changing only side or guard
gave 3 or 4 joint successes. Removing both while retaining the peak torque
cap gave 12, but median width grew from 1.12 to 4.58 L.

Add 37 deep spawns from indices 100–139 for each of four approaches
(10 s upwind, beam, broad, 3 s upwind). Across 166 straight starts, keeping
the motor hauling while gathering through adverse drive reduced the worst
peak from 18.39 to 6.90 L versus torque cap alone. A further side rule
stayed on the outer side when braking or overloaded if the shroud braked,
reduced drive or avoided the crest. This raised joint successes from 21 to
75 versus Forward and exits from 8 to 39. Yet only two per variant stayed
within ±1 L for all 20 s. In 220 held turns exits fell 45 → 28. Travel
efficiency scoring could jump 122° in trim for 0.001 more reverse. These
are discarded diagnostics. The open question is how much lateral swing
players tolerate for earlier braking.

**Astern trim and combined flow rules.** Astern scales help by reverse ×
absolute turn × sternway divided by √(1 + water-relative speed²) in m/s.
Hull surge misses yaw flow at the blade. Cutting cloth based on the current
angle avoided a 0.894 canvas jump seen with planned-angle cuts. Easing
alone preserved more backing. Combining Astern with Projected weighted by
positive surge gave 24 short brig reversals but just two full, and cut
dinghy fixed-diagonal exits from six to three. Scaling sternway help by
lengths backed during an estimated rudder sweep restored much dinghy
backing, yet later dinghy diagonal exits still fell five to two and no
later full brig reversal worked. Keep these combinations out of the three
preset comparison until player intent is clearer.

**Watch in motion.** Adding repeating +5, −4, +2, −5, +4, −2° aiming
errors every 250 ms produced up to 558 physical sail direction reversals
above 0.05° per tick in the last 180 s of a projected brig flick at site
57. Some are commanded. Orders can jump by over 100° near axial wind even
when surfaces move slowly. Check visible motion with real inputs. No
script resolves whether the owner prefers more backing, quicker yaw or
less correction work.
