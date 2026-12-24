# Seeing and timing what the game draws

A build can't show whether something looks right. Run `npm run dev` and open
`/playground/` to inspect the world, or `/` with a server running to check it
during play. For images and timings you can compare, use this tool. It needs a
hardware Vulkan GPU and rejects software ones.

## Capturing an image

```sh
cargo run -p playground-capture -- --output /tmp/pyboat.png
```

This draws the lab's own composition. Add `--diagnostic scene_production` to draw
the game's shaders and tuning. `--help` lists the world, camera, clock and
diagnostic options. A `.json` file beside the PNG records the inputs, the
conditions they gave and image metrics. Keep captures out of version control.

A fresh capture doesn't match a cloud view that has been running for a while,
even at the same clock, because its clouds haven't drifted yet. `--cloud-motion`
supplies the drift.

## Filming

```sh
cargo run --release -p playground-capture -- --diagnostic scene_production \
  --view-height 15 --boat 0,0,30 --boat-speed 3 --width 1920 --height 1080 \
  --clip 10 --output >(ffmpeg -f rawvideo -pix_fmt rgba -s 1920x1080 \
  -framerate 30 -i - -pix_fmt yuv420p /tmp/pyboat.mp4)
```

`--clip` writes the frames alone, uncompressed, for a program like ffmpeg. Its
eye is adapted to every frame, and its boats hold their course through anything
in their way.

## Finding a place

```sh
cargo run -p playground-capture -- --find storm
cargo run -p playground-capture -- --find 'depth=1..4 wind=8..12 sun=30..' --view-height 60
```

This needs no GPU. It prints the options that capture the nearest view, in place
and later time, that meets every condition, and what else is there. The search
starts from `--camera-x`, `--camera-y` and `--world-time`. `--help` lists the
named places and what a range can ask for.

## Timing the rendering

```sh
cargo run --release -p playground-capture -- --bench --output-dir /tmp/bench-before
cargo run --release -p playground-capture -- --bench --output-dir /tmp/bench-after --baseline /tmp/bench-before
```

Each run writes `report.json`, one PNG per scenario and a contact sheet. A
baseline adds timing ratios and difference images. On hardware that heats up and
on integrated GPUs, two runs of the same build can differ by about 10% per
scenario, so compare at least two runs of each build, interleaved.

The bench times the shipped shaders in three ways:

- **As shipped**, for the still views in
  [bench-scenarios.json](../../playground/src/bench-scenarios.json), once their
  caches have settled.
- **Forced**, with the work that pixels normally skip switched on, and with
  caches refilling every frame as in a fast pan. This bounds the worst view.
- **Cold start**, from empty caches until they settle, as after a teleport.

It then follows the camera paths in
[bench-sequences.json](../../playground/src/bench-sequences.json). They show the
slow frames that filling caches causes during motion, and the report keeps every
frame's pass times.

A scenario's `conditions` say what its place has to show, in the words of
`--find`. When a change to the world breaks them, `cargo test -p
playground-capture --bin playground-capture builtin_scenarios` fails and names
the nearest place that meets them. Move every scenario it lists there, then look
at their pictures: conditions can't ask for everything a view is for, such as
kelp. The scenarios keep their names, and camera paths follow them. The bench
doesn't compare a view with a baseline from before it moved.

A scenario can set `quality` to use a graphics preset, `renderScale` to draw the
scene below the output size (its cost is still per output pixel), and `boats` to
add boats with their shadows, which lie still unless `boatSpeedMS` sails them.

## Phones and other browsers

Open the playground with `?bench`, optionally with `&width=`, `&height=`,
`&warmup=` and `&frames=`. It renders the same scenarios, except those with
boats. It shows the GPU time of each pass where the browser can measure it, and
otherwise the time from submission to completion.
