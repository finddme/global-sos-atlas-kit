# Map data and map viewer rights

Inherited from the Korea edition's review (2026-11-14, updated 2026-11-25) and reduced to what this edition ships. The app's licence (AGPL-3.0-only) is separate from the licences of the map data and the map viewer and does not replace them.

## What a release contains

| Part | Content | Rights |
|---|---|---|
| Map viewer | Organic Maps desktop release `2026.11.11-39` (`5c0c5ec0a706b9bea17b4d5b0b40e7b60f916a13`) with this repository's [usability patch](https://github.com/finddme/global-sos-atlas-kit/blob/main/integrations/organicmaps/global-2026.11.patch), built for Windows x64 on GitHub Actions | Apache-2.0. The original `LICENSE` and `NOTICE`, the patch and the build record are kept in `data/runtime/organicmaps-win-x64/licenses/` |
| Runtime components | Qt 6.8.3, the Visual C++ runtime, Mesa 26.2.5 (llvmpipe) for CPU rendering | Each notice is kept in the same `licenses/` folder (including the Mesa and LLVM licences) |
| Map data | The world base maps that come with the viewer (`World.mwm`, `WorldCoasts.mwm`). Country and region maps are not bundled: the user installs them from this repository's releases `maps-261110-a` and `maps-261110-b`, which hold unmodified Organic Maps map files of edition `261110` (1,159 files), copied once from a public Organic Maps mirror. Their SHA-256 list is [integrations/maps/sha256-261110.tsv](https://github.com/finddme/global-sos-atlas-kit/blob/main/integrations/maps/sha256-261110.tsv) | Organic Maps Binary Data License ([text](Organic-Maps-DATA-LICENSE.txt)). A Produced Work based on OpenStreetMap (ODbL) |

## Organic Maps data conditions and how they are met

| Condition (Binary Data License) | How it is met |
|---|---|
| Show "Map data © OpenStreetMap and Organic Maps" where it can be seen: on the map, the information screen, the main menu | The viewer keeps its original notice at the lower left of the map on its information screen and in the map download window. The kit shows the same words on its Status screen, in the Maps category, and in the message when the map opens |
| Link `https://organicmaps.app` and `https://openstreetmap.org/copyright` with each mention | The viewer shows clickable links. The kit's Status screen and the README show both addresses |
| Do not distribute map files without attribution | The notices above, this file and the licence text ship with the release |
| No white-labelling or rebranding without written permission | The name, logo and map notice are unchanged. The window title is "Organic Maps" only. The kit does not put its own name on the viewer. |

The map data carries its own sources: OpenStreetMap (ODbL), Wikipedia text (CC BY-SA 4.0), terrain data and others. Place names are the map data's own and are not translated or edited.

- OpenStreetMap: https://www.openstreetmap.org/copyright , ODbL 1.0: https://opendatacommons.org/licenses/odbl/1-0/
- Organic Maps source: https://github.com/organicmaps/organicmaps

## Use

- The viewer works without internet. The only thing it can fetch is a map file the user chooses, from this project's GitHub releases (`github.com`, and GitHub's file hosts `release-assets.githubusercontent.com` and `objects.githubusercontent.com`). The files there are unmodified copies of Organic Maps map files. Every other request is refused.
- Location comes from the operating system's location service; map files alone do not provide GPS.

## Linux build (development only)

The same patch builds on Linux for development; it is not part of a release. See [integrations/organicmaps/](https://github.com/finddme/global-sos-atlas-kit/blob/main/integrations/organicmaps/README.md).
