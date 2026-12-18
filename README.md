# Global SOS Atlas Kit

A portable app for looking up disaster and survival knowledge on a PC when the internet is down. Copy the folder to a USB stick or any drive and run it without installing anything. It is the worldwide edition of [Korea SOS Atlas Kit](https://github.com/finddme/korea-sos-atlas-kit) <!-- name-gate:allow -->.

> **In development — there is no release yet.** The app builds and runs with reviewed English documents and offline maps; the AI (optional pack) works and is marked experimental. See [What works today](#what-works-today).

This is not a rescue service. If official guidance is available, follow it first.

## What it will do

- **Search and read documents.** English guides on first aid, water, food, shelter, power, hygiene and hazards, each with its source and the original text. Only material that may be redistributed, translated and edited is included, and only knowledge that holds in any country.
- **Offline maps.** A modified Organic Maps viewer. You pick the countries you need and install them from the map window, before you lose your connection.
- **Ask in your own language (optional AI pack).** A small local model finds the English documents that answer your question and replies in the language you asked in, with the sources it used. The documents come first; the AI is a way in.

## What works today

| Part | State |
|---|---|
| App (terminal UI, search, reading, status screen) | Works, in English |
| Documents | Works: English documents with sources, reviewed for rights and for use in any country. Counts and gaps are on the Status screen. The documents are added when the kit is packaged; they are not in this repository |
| Maps | Works. The viewer comes with the world base map; country maps are installed from the map window (see [Maps](#maps)) |
| AI | Works with the AI pack: Qwen3.5 4B, experimental, sources first. Answers in the language you ask in; Arabic, Hindi and Portuguese questions get English answers. Needs about 3 GB of free memory |
| Shelters, water points and medical facilities | Not part of this edition |

## Maps

Press `4` to open the map. Before you lose your connection, click **Download Maps** at the top right, then click each country or region you need. Large countries are split into regions. Click an installed one to delete it.

The map files are unmodified Organic Maps files (edition `261110`), hosted on this repository's releases [`maps-261110-a`](https://github.com/finddme/global-sos-atlas-kit/releases/tag/maps-261110-a) (names A–M) and [`maps-261110-b`](https://github.com/finddme/global-sos-atlas-kit/releases/tag/maps-261110-b) (N–Z). The viewer downloads only from there and makes no other connection.

No internet on the PC? Download the `.mwm` files on another device into your Downloads folder or next to the kit, then in the app open the Maps category and press `f`. Each file is checked against its SHA-256 before it is installed.

## Build

Rust (2021 edition) is the only requirement for the app itself.

```sh
./build.sh          # cargo build --release --locked --offline
```

The Windows x64 app is also built on GitHub Actions ([app-windows.yml](.github/workflows/app-windows.yml)). The map viewer and the inference engine are built from [integrations/](integrations/).

## Licences

- App code: **AGPL-3.0-only** ([LICENSES/AGPL-3.0-only.txt](LICENSES/AGPL-3.0-only.txt)).
- Map viewer: Organic Maps, Apache-2.0, with this repository's patch. Map files: Organic Maps Binary Data License. Map data © [OpenStreetMap](https://openstreetmap.org/copyright) and [Organic Maps](https://organicmaps.app).
- Documents, model and engine each keep their own licence; the app's licence does not replace them.

Details: [LICENSING.md](LICENSING.md), [LICENSES/](LICENSES/).
