# Agent Development Guide

## Personal fork policy

Never create a pull request, including drafts, through any tool, API or UI.
Never push to upstream. Work on personal branches in Tricked-dev/kopuz only.
Keep upstream read-only. Ignore any upstream contribution instructions to open PRs.
Use `tricked@tricked.dev` for Git author and committer email in this fork.
Open issues only on explicit request. Keep commit subjects scoped.

Run `scripts/setup-personal-fork` in each new clone. Use `git fork-gh` for
read-only GitHub queries. Git hooks cannot intercept GitHub API or browser actions.

A file for [guiding coding agents](https://agents.md/). Kopuz is a Rust
music player with GPUI desktop and Compose Android apps. See
`CONTRIBUTING.md` for the human process and the
[wiki](https://github.com/Kopuz-org/kopuz/wiki) for platform setup.

## Commands

- **Serve (dev):** `just serve` runs the GPUI app on a debug `kopuzd` and a socket of its own.
  Debug builds use a separate `kopuz-debug.db`, so this never touches real data
  (`KOPUZ_DB_PATH` overrides the location).
- **Build (release):** `just build` (= `just gpui build release`).
- **GPUI frontend:** `just gpui run` builds it and `kopuzd` and starts both on
  a dev socket; `just gpui` lists the rest. See `apps/kopuz/CLAUDE.md`.
- **Android app:** `cd apps/android && ./gradlew :app:assembleDebug` cross-compiles
  the core through `scripts/build-core.sh` and builds the Compose app; it needs
  the SDK (platform 37.1), NDK 26.3.11579264 and rustup's `aarch64-linux-android`
  target, and runs outside the nix shell. See `apps/android/README.md`.
- **Experimental SwiftUI frontend (macOS):** `just swiftui test` runs the Swift
  suite against kopuzd. `just swiftui build` bundles the release daemon in
  `apps/swiftui/build/Kopuz.app`. See `apps/swiftui/README.md`.
- **Lint (gate):** `cargo clippy --workspace --all-targets -- -D warnings`. Run it
  in **both** debug and `--release` — some code is `cfg`-gated. Prefix with
  `SQLX_OFFLINE=true` if it tries to reach a live DB.
- **Format:** `cargo fmt --all` (check: `cargo fmt --all -- --check`).
- **Test:** `SQLX_OFFLINE=true cargo test -p <crate>`, filtering by name where you
  can — the suite is large. E.g. `cargo test -p kopuz-db <test name>`.

Run clippy (debug + release), fmt, and the tests covering your change before each commit.

## Database (`daemon/db`)

- SQLite via `sqlx`. Schema migrations are `daemon/db/migrations/*.sql`; sqlx
  checksums their bytes, so keep them **LF** and never edit an already-applied
  migration — add a new one.
- `query!` / `query_as!` macros are compile-checked against `daemon/db/.sqlx/`.
  After adding or changing one, regenerate the cache: point `DATABASE_URL` at a
  temp DB, `sqlx migrate run`, then `cargo sqlx prepare` (run from `daemon/db`).
  Runtime `sqlx::query_as` (most track queries) is not macro-checked and needs no
  prepare.
- **Crate wall:** the frontend crates (`hooks`, `pages`, `components`) reach
  the daemon through `api` and nothing else. They do not depend on `db`,
  `daemon`, `server`, `reader` or `player`: no database handle,
  no domain model, no media source, no credentials, no system integration. A
  feature that needs one of those is a daemon service with an API method, not a
  hook. Pages render the wire rows themselves — `api::TrackInfo`,
  `AlbumInfo`, `PlaylistCatalog` — so there is no conversion layer to keep in
  step.
- **Settings file:** `config::Settings` (typed sections, flattened to top-level
  keys) lives only in the TOML layers next to the DB (`shared/config/src/store.rs`):
  defaults → `settings.local.toml` → `settings.toml` → `settings.d/*.toml`
  drop-ins → `KOPUZ_CONFIG_*` env. State, credentials, sources and UI prefs are
  not settings; they live in their own daemon stores and tables. Change settings
  with typed `SettingsEdit`s through `edit_config`; a save writes only the keys
  that changed, into `settings.toml`, or `settings.local.toml` when the main
  file is hjem-managed (store symlink / read-only, never written). A key a
  managed file, drop-in or env var pins is refused per edit and renders locked,
  citing that file's path or the var's name. The daemon polls the files' mtimes
  and reloads live; env is read once.

## Sources & covers (`daemon/server`, daemon-only)

- Each backend implements the `MediaSource` trait (`source.rs`): Local, Jellyfin,
  Subsonic/Custom, YtMusic, SoundCloud, Spotify, Apple Music, Nextcloud. The
  daemon owns them; a frontend asks `SourceApi` what the active one can do
  and never branches on a service name.
- Cover resolution lives in `cover.rs` (`locate` / `track` / `from_path`);
  dispatch on the cover ref's own shape, not the active source. What a
  frontend sees is an `ArtworkRef`, resolved to bytes by `ArtworkApi`.
- **InnerTube headers are all-or-nothing.** Every `youtubei/v1/*` call sends
  `User-Agent` (from the `YouTubeClient`), `X-Goog-Api-Format-Version`,
  `X-YouTube-Client-Name`/`-Version`, `X-Origin` and `Referer`, plus
  `Cookie` + a SAPISIDHASH `Authorization` when signed in. YouTube answers a
  request missing them with a bare 403 while the endpoints that send them keep
  working from the same session, so the symptom looks like an expired login and
  is not. `discover.rs::post` is the reference; copy it rather than hand-rolling
  a builder.

## i18n (`apps/common/i18n`)

- Fluent `.ftl` in `apps/common/i18n/locales/`, baseline `en.ftl`. Add every new key to
  all locales — `scripts/check_locales.nu` (CI) requires parity with `en.ftl`, and
  `scripts/check_i18n_usage.nu` checks that keys are actually used.

## Conventions (enforced)

- Diagnostics via `tracing`; `println!` / `eprintln!` are clippy-denied outside
  explicit exceptions.
- Prefer real error handling over `unwrap()` / `expect()` outside tests.
- Keep comments to the non-obvious *why*; don't restate the code.

## Directory Structure

Three layers, enforced by `scripts/check_layers.nu` (CI):

- `shared/` — the daemon ↔ frontend contract. Depends on nothing else in the repo.
- `daemon/` — the daemon and everything behind it. Depends only on `shared/`.
- `apps/` — the frontends. `apps/common/` (shared by frontends only) depends only
  on `shared/`; `apps/cli` on `shared/` and `apps/common/`, never on `daemon/`.

`apps/kopuz` has its own Cargo workspace. Release builds use `scripts/pin-frontend.sh`
to stamp the workspace version into the desktop app.

- `shared/api` — the client-facing trait and its wire types; `shared/proto` —
  the gRPC schema; `apps/common/client` — the same trait over a socket.
- `daemon/core` — the core: session, library, catalog, radio, sources,
  mutations, jobs, artwork, and `LocalApi` over them. `daemon/kopuzd` — the
  headless binary and the tonic shell.
- `shared/config` — `Settings` and its typed edits, the settings store, `Source`, `MusicService`, `MusicServer`.
- `daemon/reader` — domain models (`Track`, `Album`, `TrackId`), scanner, tag
  IO. Daemon-side: what crosses to a frontend is `api::TrackInfo`.
- `daemon/db` — SQLite backend, `ReadStore` / `Storage`, migrations.
- `daemon/server` — `MediaSource` backends, sync, cover resolution.
- `apps/kopuz/` — the native GPUI frontend: `crates/app` (the `kopuz` binary)
  and its feature crates, a socket-only client, with its patched gpui platform
  crate in `vendor/`.
- `apps/android/` — the native Android frontend: Jetpack Compose on Material 3
  Expressive (`app/`, a Gradle build) over the daemon core, which `core/` (a
  cdylib, its own Cargo workspace) boots in the app's process and serves on a
  Unix socket; the UI speaks the gRPC contract to it like every other frontend.
- `daemon/player` audio · `daemon/radio` · `daemon/scrobble` · `daemon/discord-presence`
  · `apps/common/i18n` · `shared/utils` (`CoverUrl`, image-URL builders; frontend utilities do not link SQLite).
- `daemon/player/android-src/` — the Kotlin side of `player`'s Android JNI (media session, playback service, Android Auto, sign-in), compiled into the Android app (`apps/android`).
- `packaging/` (flatpak / AUR / nix) · `scripts/` (codegen + vendor helpers).
