<div align="center">

<a href="https://yezi-webx.pages.dev"><img src="assets/brand/icons/128x128@2x.png" width="112" alt="YeZi"></a>

# YeZi

### Helping users find great open-source apps, and makers find their first users.

**Curated GitHub open-source apps, community-maintained lists, and a Launchpad for Vibe Coding makers.**<br>
Discover trending tools, try fresh indie releases, and star or discuss them without leaving the app —<br>
then let YeZi install, verify, and keep them updated for you.

[![Release](https://img.shields.io/github/v/release/superMC5657/yezi?label=release&color=111111)](https://github.com/superMC5657/yezi/releases/latest) [![Stars](https://img.shields.io/github/stars/superMC5657/yezi?style=flat&color=111111)](https://github.com/superMC5657/yezi/stargazers) [![License](https://img.shields.io/badge/license-GPL--3.0--only-111111)](LICENSE)<br>
![Windows](https://img.shields.io/badge/Windows-0078D4?logo=windows&logoColor=white) ![Linux](https://img.shields.io/badge/Linux-FCC624?logo=linux&logoColor=black) ![macOS](https://img.shields.io/badge/macOS-000000?logo=apple&logoColor=white)

**[Download](https://yezi-webx.pages.dev/en/download)** &nbsp;·&nbsp; **[Live Demo](https://yezi-demo.pages.dev)** &nbsp;·&nbsp; **[Docs](https://yezi-webx.pages.dev/en/docs)** &nbsp;·&nbsp; **[Catalog](https://github.com/superMC5657/yezi-catalog)** &nbsp;·&nbsp; **[Launchpad](https://github.com/superMC5657/yezi-launchpad)** &nbsp;·&nbsp; **English** · [简体中文](README.zh-CN.md)

</div>

<br>

## Is YeZi for you?

Great open-source software is scattered across millions of GitHub repositories and hard to find. And if you build a useful tool yourself — maybe in a single afternoon of Vibe Coding — publishing a release on GitHub usually means nobody ever sees it.

YeZi connects both sides in one desktop store, with no backend server:

- **For users looking for software**: Browse 360+ popular open-source apps out of the box, follow GitHub's daily, weekly, and monthly trends, or add community-maintained `catalog.json` lists alongside the official catalog.
- **For makers looking for users**: Shipped a new open-source tool? List it on **Launchpad** with a single GitHub Issue. People can discover it, read your one-line pitch, upvote with `+1`, comment, star, and install it — all inside the app.
- **And the chores in between**: Once you find an app you like, YeZi picks the right package for your OS, verifies its SHA-256 checksum, tracks updates, and can even adopt open-source apps already installed on your machine.

If you already know exactly what you want and are happy running `winget` or `brew` in a terminal, you don't need YeZi. It's built for **discovering** great open-source software — and for **getting discovered** when you ship some.

## Quick start

**Looking for apps?**

1. Try the **[Live Demo](https://yezi-demo.pages.dev)** in your browser, or download the **Windows** (`.exe`), **macOS** (`.dmg`), or **Linux** (`.AppImage` / `.deb`) build from **[yezi-webx.pages.dev](https://yezi-webx.pages.dev/en/download)** or **[GitHub Releases](https://github.com/superMC5657/yezi/releases)**.
2. Browse **Featured**, **Latest**, **Trends**, **Launchpad**, or **Categories**. The built-in catalog opens instantly, even offline, and syncs new entries from [yezi-catalog](https://github.com/superMC5657/yezi-catalog).
3. Press `⌘K` / `Ctrl+K` to search your catalog and all of GitHub at once, or expand **Settings → Catalog** to add, edit, or remove extra lists. Save to sync them.

The default catalog is separate from this list. In the `[catalog]` section of `yezi.toml`, set `default_source_url = ""` and restart to disable it. Omitting or commenting out the key restores the built-in catalog. Removing the extra lists as well leaves your catalog empty without deleting installed apps, favorites, or local entries.

Use a direct HTTP(S) URL (no redirects) or a local JSON file. The default list takes precedence over additional lists, then the first additional list wins. If a source has invalid repository IDs or a third-party list contains an unsupported license, that source keeps its last good snapshot; other sources still sync.

**Shipping an open-source app?**

- Submit a new project to **[Launchpad](https://github.com/superMC5657/yezi-launchpad)** using its Issue template. Once merged, it shows up in the Launchpad feed with a direct `yezi://launchpad/owner/repo` link and a README badge.
- Submit an established project to **[yezi-catalog](https://github.com/superMC5657/yezi-catalog)** — or draft it under **Pending** in the app and send it upstream from there.

## Features

### 1 · Find great open-source software

| | |
| :-- | :-- |
| **Curated & community lists** | Ships with 360+ popular GitHub apps and syncs incrementally from [yezi-catalog](https://github.com/superMC5657/yezi-catalog). Add multiple community catalogs, or add a missing app locally under **Pending** and submit a pre-filled Issue upstream in one click. |
| **Trends & Latest** | Follow GitHub's daily, weekly, monthly, and rising trending boards, or open **Latest** to see what was just added. |
| **Local recommendations** | **Featured** builds personalized shelves from your stars, installs, and browsing history — computed entirely on your machine. |
| **Cross-platform filters** | Filter any view by platform (`Windows`, `macOS`, `Linux`, `Android`, `iOS`) and across 10 categories at the same time. |
| **Beyond GitHub** | Search all of GitHub live, or pull releases from **Codeberg**, **GitLab**, **Forgejo**, and **self-hosted Gitea**. |

### 2 · Launchpad: a front door for Vibe Coding makers

Built something useful with Vibe Coding and cut a release, but not sure how to reach your first users?

**Launchpad** is a dedicated space inside YeZi for new indie open-source tools. It's kept separate from the curated catalog, so fresh projects get seen right away instead of waiting months to qualify.

- **Launch with one Issue & in-app preflight**: Run the in-app **Launchpad Submission Preflight** wizard (or open an Issue on [yezi-launchpad](https://github.com/superMC5657/yezi-launchpad)) to validate public repo reachability, the 37-item OSI license gate, installable release assets, and icon probing with a live `<LaunchpadCard>` preview before submitting the pre-filled Issue Form.
- **Engagement inside the app**: Users can read your note, upvote with `+1`, discuss via GitHub Discussions, **Star** the repo, and **Install** it — without leaving YeZi.
- **Shareable deep links & README badges**: Every launch and app detail header provides a one-click generator for `yezi://launchpad/owner/repo` / `yezi://app/owner/repo` deep links and monochrome (`#111111` / `#f4f4f5`) README Markdown/HTML badges.
- **Transparent Spotlight & sponsorships**: Up to 4 Spotlight slots at the top sustain the project through curated open-source highlights and clearly labeled developer-oriented commercial sponsorships. Sponsored entries are strictly isolated from the curated catalog and recommendation scoring, with no ad networks and no behavioral tracking.

### 3 · Installs and updates, handled

Once you find an app you want to try, YeZi takes care of the tedious parts:

- **The right asset, verified**: Picks the matching `.msi`, `.exe`, portable `.zip` / tarball, `.AppImage`, `.deb`, `.rpm`, `.dmg`, or `.pkg` for your OS and CPU, and checks its SHA-256 against `checksums.txt` / `SHA256SUMS` before anything runs. `.apk`, `.7z`, and other archives are downloaded with SHA-256 verification too.
- **Faster downloads**: An optional download mirror prefix (`https://gh-proxy.com` by default, with a one-click speed test), plus live system proxy / TUN support (Clash, v2ray, etc.) that applies without a restart.
- **Updates on your terms**: Check all installed apps for updates at once, skip a broken version, pin an app to its current build, or watch a repo for new releases before you install it.
- **Adopt existing apps**: Optionally scan for open-source apps already on your computer (Windows Registry / Scoop / Start Menu, Linux `.desktop` / AppImage, macOS `/Applications`) and manage their updates in one place.

<details>
<summary><b>Deep links</b> — open an app, a search, or a launch from your browser or terminal</summary>

<br>

```sh
yezi://launchpad/owner/repo      # open a Launchpad entry
yezi://app/localsend/localsend   # open an app's detail page
yezi://install/videolan/vlc      # open the install confirmation (never installs silently)
yezi://search?q=markdown         # search inside YeZi
yezi://developer/rustdesk        # list all open-source apps by an author
yezi://collection?title=Rust&ids=rustdesk/rustdesk,localsend/localsend  # preview & batch-install a shared collection
yezi://view/updates              # jump to available updates
```

</details>

## Privacy

YeZi has no backend server and collects no analytics or telemetry — not even Launchpad views or clicks.

Your browsing history, search history, favorites, update rules, and recommendation preferences are stored in a local SQLite database on your computer. You can turn off local activity signals or GitHub profile signals at any time under **Settings → User Profile**.

Signing in with GitHub is optional and uses Device Flow. It raises API rate limits and lets you import your stars and comment or upvote on Launchpad. Your token never leaves your machine and is excluded from backup exports.

## Build from source

Run these commands from the repository root. Both clients use the same Rust workspace (Rust >= 1.92). Install the platform dependencies for the client you work on.

**Native preview** (`apps/gpui`) requires Rust and GPUI platform libraries.

```sh
cargo run --locked -p yezi-gpui
cargo test --locked -p yezi-gpui
```

**Stable desktop** (`apps/tauri`) uses Node.js 22, the pnpm version pinned in package.json and the Tauri platform prerequisites. Use `pnpm dev` for Web development.

```sh
pnpm install --frozen-lockfile
pnpm check
pnpm tauri dev
pnpm tauri build
```

Architecture notes and design decisions (ADRs) live in [CONTEXT.md](CONTEXT.md), [AGENTS.md](AGENTS.md), [development guides](docs/README.md), and [ADRs](docs/adr/).

## License

Licensed under the [GNU General Public License v3.0 only (`GPL-3.0-only`)](LICENSE).

- **Commercial licensing**: Proprietary, OEM, or private enterprise distributions without `GPL-3.0-only` copyleft obligations are available under a separate commercial license (see [`NOTICE`](NOTICE) and [`CONTRIBUTING.md`](CONTRIBUTING.md)).
- **Trademarks**: The `YeZi` name and official icons are not licensed under the GPL; forks must use distinct branding.
