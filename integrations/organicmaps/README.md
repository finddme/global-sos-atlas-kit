# Organic Maps viewer for Global SOS Atlas Kit

The kit's map window is the Organic Maps desktop viewer with a patch. Organic Maps is Apache-2.0 (`LICENSE`, `NOTICE` here are upstream's); the patch is Apache-2.0 too. Map data has its own licence: see [LICENSES/MAPS.md](../../LICENSES/MAPS.md).

- Upstream: https://github.com/organicmaps/organicmaps, release `2026.11.11-39` (`5c0c5ec0a706b9bea17b4d5b0b40e7b60f916a13`), map edition `261110`.
- Patch: [`global-2026.11.patch`](global-2026.11.patch).

## What the patch changes

- Search and routing made easier on a desktop: start and destination buttons on places, a route panel, results list that keeps its place, clearer selection colours.
- Settings stay inside the portable folder on Windows (`SOS_ATLAS_SETTINGS_DIR`).
- Network: the only thing the viewer may fetch is a map file from this project's GitHub releases (`libs/platform/atlas_release.hpp`). Any other request is refused before a socket is opened, and a download may only be redirected to GitHub's own file hosts. Organic Maps' servers are never contacted; terrain files, map diffs and edit uploads are off.
- `Download Maps` lists countries and regions and fetches them from those releases, after checking for free space.
- CPU rendering fallback on Windows for PCs without a usable graphics driver (`SOS_ATLAS_SOFTWARE_GL=1`, Mesa llvmpipe).
- The Organic Maps name, logo and map attribution are unchanged; the About box says this is a modified edition.

The releases are filled by the maps workflow; see `integrations/maps/`.

## Windows build

[`organicmaps-windows.yml`](../../.github/workflows/organicmaps-windows.yml) builds the viewer on GitHub Actions: upstream at the commit above, this patch, Qt, the Visual C++ runtime and Mesa beside the executable, licences and a `SHA256SUMS` of every file. The kit pins that `SHA256SUMS` in `data/assets.json` and checks every file before it starts the viewer.

## Linux build (development only)

```sh
git clone --filter=blob:none --no-checkout https://github.com/organicmaps/organicmaps upstream
git -C upstream checkout 5c0c5ec0a706b9bea17b4d5b0b40e7b60f916a13
git -C upstream submodule update --init --recursive --depth 1
flatpak run --user --unshare=network --filesystem="$PWD" --command=bash org.kde.Sdk//6.10 \
  <kit source>/integrations/organicmaps/build.sh "$PWD/upstream" "$PWD/build"
```
