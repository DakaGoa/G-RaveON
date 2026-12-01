# G-RaveON

Find techno, house, trance and psytrance parties and festivals worldwide. One Rust codebase ships as:

- a **Windows app** and an **Android app** (Tauri 2), and
- a **website** (the same Leptos UI compiled to WASM).

Two tabs, **Parties** and **Festivals**, can be filtered by date, genre (Hard Techno, Melodic Techno, Afro House, Deep House, Progressive House, Goa Trance, Forest Psy, Dark Psy and more) and country. **My calendar** holds the events you save, each with its own reminder.

## How it works

| Part | Where | What it does |
| --- | --- | --- |
| `core/` | Rust lib | Event model, genre rules (`GENRES`), internet scanner (`scan` feature) |
| `core/src/bin/scan.rs` | Rust CLI | Writes `events.json`. CI runs it every 12h for the website |
| `src-tauri/` | Rust (Tauri 2) | The apps scan the internet themselves every 12h and fire reminders |
| `ui/` | Rust (Leptos to WASM) | All screens, shared by the website and the apps |

**Sources**

- [Goabase](https://www.goabase.net/api/party/): public API, no key needed. Covers Goa and psytrance parties and festivals.
- [Ticketmaster Discovery API](https://developer.ticketmaster.com/): optional. It adds techno, house and trance events. Get a free key, then set `TICKETMASTER_API_KEY`:
  - as a repository secret, for the website;
  - as an environment variable when building the apps (it is compiled into the binary).

Only events matching at least one genre in `core/src/lib.rs` are kept. To add a genre, add a line there.

**Reminders**

- **Android** schedules them with the system alarm manager, so they fire even when the app is closed.
- **Windows**: closing the window keeps G-RaveON in the tray, and scans and reminders keep running there.
- **Website**: browser notifications fire only while the tab is open.

## Develop

Needs the Rust toolchain, `rustup target add wasm32-unknown-unknown`, `cargo install trunk`, and `cargo install tauri-cli`.

```powershell
cargo test -p rave-core --features scan                                  # genre, date and festival rules
cargo run -p rave-core --features scan --bin scan -- ui/public/events.json  # refresh the bundled feed
cd ui; trunk serve --port 1420                                           # website at http://localhost:1420
cargo tauri dev                                                          # Windows app
```

## Build

```powershell
cargo tauri build --bundles nsis                         # Windows installer, in target/release/bundle/nsis
cargo tauri android build --apk --target aarch64         # Android APK (needs NDK_HOME)
```

The website deploys to GitHub Pages through `.github/workflows/scan-and-deploy.yml` every 12h. Turn on Pages with "GitHub Actions" as the source.
