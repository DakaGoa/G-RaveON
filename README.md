# G-RaveON

Find techno, house, trance and psytrance parties and festivals worldwide. One Rust codebase ships as:

- a **Windows app** and an **Android app** (Tauri 2), and
- a **website** (the same Leptos UI compiled to WASM).

**Android:** [download the latest APK](https://github.com/DakaGoa/G-RaveON/releases/latest/download/G-RaveON-android-arm64.apk) (arm64).

Two tabs, **Parties** and **Festivals**, can be filtered by date, genre (Hard Techno, Melodic Techno, Afro House, Deep House, Progressive House, Goa Trance, Forest Psy, Dark Psy and more) and country. **My calendar** holds the events you save, each with its own reminder.

## Features

- Search by event, artist, club or city (accents ignored); filters for dates, weekdays, free entry, genre and country; save or reset filters
- List or map view (OpenStreetMap), sort by soonest or nearest
- Event pages with flyer, line-up, weather forecast, Google map, share, add to Google Calendar / .ics
- Follow artists and save searches as alerts; new matches raise a notification after each scan
- Accounts (optional): calendar, follows and alerts sync across devices, "people going" counts, shareable public calendar
- Organisers submit events. The admin reviews them on a separate admin page (`#admin`, visible only to the admin
  account): edit, approve or reject, with a badge and a notification when new ones are waiting. Approved events
  and admin edits show for everyone right away and survive rescans; the admin can also hide any event
- **Update now** on the website asks for a fresh scan instead of waiting for the 12-hour one (at most one per
  30 minutes for everyone); the page refreshes itself when the new events are out
- Times are shown and entered in 24-hour format
- **Ask AI** in the Settings menu: anyone can ask about the site and the parties it is showing, and the
  admin can send a flyer's photo, have the night read off it and add it (or be told it is already there)
- Installable website that works offline (PWA)

## Accounts backend (Supabase)

Project `g-raveon` (Frankfurt, free tier). Every table uses row-level security; contact details of
submitters are never readable by the public, and approving submissions is admin-only. One-time setup in the
Supabase dashboard (Authentication → URL Configuration): set **Site URL** to the website address so
confirmation emails link back to it. Make an account admin with
`update public.profiles set is_admin = true where id = '<user id>';`.

**Update now** runs through the Edge Function `request-scan`, which starts the `scan-and-deploy` GitHub workflow.
It needs a GitHub token: create a fine-grained personal access token for the `G-RaveON` repository only, with
**Actions: Read and write**, and add it in Supabase (Edge Functions → Secrets) as `GITHUB_TOKEN`. Until then the
button only reloads approved events and edits.

## How it works

| Part | Where | What it does |
| --- | --- | --- |
| `core/` | Rust lib | Event model, genre rules (`GENRES`), internet scanner (`scan` feature) |
| `core/src/bin/scan.rs` | Rust CLI | Writes `events.json`. CI runs it every 12h for the website |
| `src-tauri/` | Rust (Tauri 2) | The apps scan the internet themselves every 12h and fire reminders |
| `ui/` | Rust (Leptos to WASM) | All screens, shared by the website and the apps |
| `supabase/functions/rave-ai/` | Deno (Supabase Edge Function) | The AI chat and reading a flyer's photo; holds the Gemini key |

**Sources**

| Source | Access | Coverage |
| --- | --- | --- |
| [Goabase](https://www.goabase.net/api/party/) | public API | Goa / psytrance parties and festivals worldwide |
| [Festival Abroad](https://www.festivalabroad.com/) | schema.org data on public pages; only its techno, tech-house, house and melodic lists | festivals worldwide |
| [Urban BUG](https://urbanbug.net/) | schema.org data on public pages; parties and festivals, never its concerts list | Serbia |
| [Only Clubbing](https://onlyclubbing.com/) | public WordPress event list + page data | Serbia and the ex-Yu region |
| [Ticketmaster](https://developer.ticketmaster.com/) | free key `TICKETMASTER_API_KEY` | ~30 countries |
| [Skiddle](https://www.skiddle.com/api/) | free key `SKIDDLE_API_KEY` (non-commercial) | UK and Europe |

Keys go in as repository secrets (website) or environment variables when building the apps (compiled in).
Page-based sources are read politely: an honest user agent, 3 requests at a time, and only pages that
changed since the last scan (sitemap dates / known event pages).

Only electronic events are kept: an event needs at least one genre from `core/src/lib.rs`, and events
whose own genre tags lean to rock, pop, hip-hop, indie and the like are dropped. The same night listed by
two sources is merged into one entry. afisha.rs is not scanned (it blocks automated requests) and
clubber.rs has no dated event listings.

**Reminders**

- **Android** schedules them with the system alarm manager, so they fire even when the app is closed.
- **Windows**: closing the window keeps G-RaveON in the tray, and scans and reminders keep running there.
- **Website**: browser notifications fire only while the tab is open.

## AI (Ask AI)

**Ask AI** answers questions about the site and the events it is showing, and the admin can send a flyer's
photo there: the AI reads the night off it, and the admin adds it or is told that night is already on the site.
The add still runs through the admin-only database function, so the database keeps deciding who may add an
event.

The Gemini key never ships in the website or the apps. It lives in the Edge Function `rave-ai`: create it from
`supabase/functions/rave-ai/index.ts` and add **GEMINI_API_KEY** in Supabase (Edge Functions → Secrets), a free
key from Google AI Studio. Until then the chat says the AI is not switched on yet. The function reads
`SUPABASE_URL` and `SUPABASE_ANON_KEY` from the project (both are provided to it), answers questions without
signing in, and reads a flyer's photo only for the admin's account.

```powershell
# Edge Functions → rave-ai → paste supabase/functions/rave-ai/index.ts, then add GEMINI_API_KEY under Secrets.
# With the Supabase CLI instead: supabase functions deploy rave-ai --no-verify-jwt
```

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

The brand images are all made from the hero art, `ui/public/hero-globe.webp`: the link-preview card and the PWA icons by `python scripts/brand-images.py`, then the desktop and Android icons by `cargo tauri icon assets/app-icon.png`. The deploy runs the first; run both after changing that picture.

The build leaves the APK unsigned: align and sign it with the key the installed versions use (`apksigner` and the debug keystore work for now), then upload it under the fixed name the README and the About screen link to, so `/releases/latest/download/` keeps working:

```powershell
cp builds/G-RaveON_0.7.1_arm64.apk G-RaveON-android-arm64.apk
gh release upload v0.7.1 G-RaveON-android-arm64.apk
```

The website deploys to GitHub Pages through `.github/workflows/scan-and-deploy.yml` every 12h. Turn on Pages with "GitHub Actions" as the source.

### Home-PC scan

urbanbug.net and onlyclubbing.com refuse GitHub's cloud servers, so CI can only keep their last known
events. `scripts/scheduled-scan.ps1` scans from a home PC at 06:00 and 18:00 and pushes the feed, which
redeploys the site. It works in its own clone under `%LOCALAPPDATA%\G-RaveON` and logs to `scan.log` there.

```powershell
powershell -ExecutionPolicy Bypass -File scripts\scheduled-scan.ps1             # first run: clone, build, scan, push
powershell -ExecutionPolicy Bypass -File "$env:LOCALAPPDATA\G-RaveON\repo\scripts\scheduled-scan.ps1" -Install    # schedule it
```

Remove it with `-Uninstall`. Its commits only touch `ui/public/events.json`, so run `git pull` before pushing
your own work.
