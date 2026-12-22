<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/svg/hyperion-wordmark-dark-bg.svg">
    <img src="assets/logo/svg/hyperion-wordmark-light-bg.svg" width="380" alt="Hyperion">
  </picture>
</p>

<h3 align="center">A lightweight window for Spotify on Windows</h3>

<p align="center">
  <a href="https://github.com/hyperion-app/Hyperion/releases/latest/download/Hyperion-Setup.exe"><img src="docs/img/download.png" width="236" alt="Download for Windows"></a>
</p>

<p align="center">
  <a href="https://hyperion-app.github.io">Website</a> &nbsp;&nbsp; <a href="#install">Install</a> &nbsp;&nbsp; <a href="docs/addons.md">Write an add-on</a> &nbsp;&nbsp; <a href="#build">Build</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/img/home.png">
    <img src="docs/img/home.webp" width="830" alt="Hyperion window: the library on the left, the home page in the middle and the visualizer moving to the beat on the right">
  </picture>
</p>

The official Spotify client keeps playing the music, but its own interface is hidden and unloaded. Hyperion shows its own window instead, written in Rust and [Slint](https://slint.dev).

On my PC the official client took **1.5 GB** of memory. Hyperion together with Spotify took **0.5 GB** with the visualizer open.

## Features

* Home, search, library, playlists, albums, artists and the queue
* Downloads and playback settings of the official client
* A visualizer that follows the beat, and Canvas videos
* A window that takes the colors of the cover
* Mini player on top of other windows
* Playlist import from Yandex Music, YouTube Music and VK Music
* Add-ons with their own pages and menu items. They run in a sandbox and only get the access you allow
* English, Polish, Russian and Ukrainian

<table>
  <tr>
    <td width="50%"><img src="docs/img/visualizer.png" alt="The visualizer across the whole window"><br>The visualizer across the whole window</td>
    <td width="50%"><img src="docs/img/playlist.png" alt="A playlist page"><br>A playlist</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/img/import.png" alt="Moving a playlist from YouTube Music"><br>Moving a playlist from YouTube Music</td>
    <td width="50%"><img src="docs/img/addons.png" alt="The Add-ons page"><br>The Add-ons page</td>
  </tr>
</table>

The tracks and artists in the pictures are made up.

## Before you install

> [!WARNING]
> This is an unofficial project. It is not made, endorsed or supported by Spotify. It uses internal parts of the official client, which goes against Spotify's terms of use, so in theory Spotify may restrict an account. Use it at your own risk.

A Spotify update can break Hyperion until a new version comes out.

Hyperion does not change Spotify files. You can go back to the regular Spotify window at any time.

## Install

1. Install Spotify from [spotify.com](https://www.spotify.com/download/windows/). The Microsoft Store version does not work.
2. Download [Hyperion-Setup.exe](https://github.com/hyperion-app/Hyperion/releases/latest/download/Hyperion-Setup.exe) and run it.
3. The installer has no Microsoft signature, so Windows shows a warning. Click "More info", then "Run anyway".

## Add-ons

<img src="docs/img/install.png" width="830" alt="The install window of an add-on lists what it will be able to do">

An add-on is a single `.hyperion` file. Drag it into the window, and before installing it Hyperion lists what it will be able to do. Add-ons run in a sandbox with no access to your files or your password. The internet is open only to add-ons checked by the author of Hyperion, and only to the servers listed in that window.

Checked add-ons are in the [catalog](https://github.com/hyperion-app/addons), which also opens inside Hyperion.

[How to write an add-on](docs/addons.md), with a [working example](addons/no-repeats).

## Build

You need Rust with the `x86_64-pc-windows-gnu` toolchain and [WinLibs](https://winlibs.com) in `PATH` (`gcc` and `windres`).

```
cargo build --release
```

The program is `target\release\Hyperion.exe`.

## License

Copyright (C) 2026 TerraMiner. Hyperion is open under [GPL-3.0](LICENSE) with the terms in [NOTICE](NOTICE): keep the author's name, mark your changes and give your version a different name. Changes to third-party libraries are described in [vendor/README.md](vendor/README.md).

Part of the code was written with the help of AI.

Spotify is a trademark of Spotify AB. Other names and logos belong to their owners.
