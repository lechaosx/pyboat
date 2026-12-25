# Recorded sounds

`sea.opus` holds the recordings that the [audio thread](../src/audio-dsp.js) cuts into quarter-second pieces, and
`sea.json` tells where each piece starts, how much to turn it up, and their order from calm to lively. A gull's cries
stay whole, so they also have a length.

All are CC0 1.0 from freesound.org, checked on each sound's page on 2026-12-24 and 25.

| Plays as | Recording | Author |
| --- | --- | --- |
| `hull` | [Sailing boat, bow wave (close perspective)](https://freesound.org/s/360631/) | Pfannkuchn |
| `lap` | [Ammersee Sailboat Cabin ~ Gentle Lake Waves from Inside](https://freesound.org/s/851577/) | myLoop |
| `sand` | [Waves On The Beach (Sand Wash)](https://freesound.org/s/470648/) | ralph.whitehead |
| `rain` | [180723 Rain, on water lake](https://freesound.org/s/572429/) | TRP |
| `deck` | [Rainfall on roof of sailboat at the dock](https://freesound.org/s/849790/) | douglasbruce |
| `leaves` | [Wind rustling leaves through tree Cardiff](https://freesound.org/s/848978/) | gsparrysound |
| `gull` | [Herring Gull passing over roof](https://freesound.org/s/744592/) | genghisattenborough |
| `gull` | [Herring Gull 2](https://freesound.org/s/538015/) | Canardo55 |

They were cut from the high-quality Ogg previews that each page plays; the originals give a different file.

To change them, download the previews as `NUMBER.ogg`, the number being the last part of the link, and run
`node web/sounds/build.mjs FOLDER` with `ffmpeg` installed.
