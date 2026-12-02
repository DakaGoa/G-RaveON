//! G-RaveON native app (Windows + Android): scans the internet every 12h and fires reminders for saved events.
use chrono::{DateTime, Utc};
use rave_core::{
    scan::{scan, Keys},
    Feed,
};
use serde::Deserialize;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_notification::{NotificationExt, PermissionState};

const SCAN_EVERY_HOURS: i64 = 12;

/// The latest reading of the system's media session, written by the watcher and read by the UI.
static SYSTEM_MUSIC: AtomicBool = AtomicBool::new(false);

/// Windows' media session (SMTC) reports whatever is playing, including a player the webview cannot
/// see: the YouTube embed is cross-origin, so its audio never reaches the page's own media session.
#[cfg(windows)]
mod music {
    use super::SYSTEM_MUSIC;
    use std::sync::atomic::Ordering;
    use std::time::Duration;
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };

    /// True when any session the system knows about is playing.
    fn read(cache: &mut Option<Manager>) -> windows::core::Result<bool> {
        if cache.is_none() {
            *cache = Some(Manager::RequestAsync()?.join()?);
        }
        let sessions = cache.as_ref().expect("just set").GetSessions()?;
        for i in 0..sessions.Size()? {
            if sessions.GetAt(i)?.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Follows the system's media session on a thread of its own: the WinRT call blocks until the
    /// session manager answers, so it must not run on the window's thread.
    pub fn watch() {
        std::thread::spawn(|| {
            // This thread only reads and never shows a window, so a multi-threaded apartment suits it.
            let _ = unsafe {
                windows::Win32::System::Com::CoInitializeEx(
                    None,
                    windows::Win32::System::Com::COINIT_MULTITHREADED,
                )
            };
            let mut cache = None;
            loop {
                match read(&mut cache) {
                    Ok(playing) => SYSTEM_MUSIC.store(playing, Ordering::Relaxed),
                    Err(_) => {
                        // No manager (yet, or any more): drop it and ask again next round.
                        cache = None;
                        SYSTEM_MUSIC.store(false, Ordering::Relaxed);
                    }
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    }
}

#[derive(Default)]
struct Store {
    feed: Mutex<Feed>,
    /// Desktop only: the notification plugin can't schedule there, so a timer fires these.
    #[cfg(desktop)]
    reminders: Mutex<Vec<Reminder>>,
}

#[derive(Deserialize, Clone)]
struct Reminder {
    #[cfg_attr(desktop, allow(dead_code))] // notification id; Android only
    id: i32,
    title: String,
    body: String,
    /// RFC 3339 instant.
    at: String,
}

impl Reminder {
    fn at(&self) -> Option<DateTime<Utc>> {
        DateTime::parse_from_rfc3339(&self.at).ok().map(|d| d.with_timezone(&Utc))
    }
}

fn cache_path(app: &AppHandle) -> PathBuf {
    app.path().app_data_dir().expect("app data dir").join("events.json")
}

#[tauri::command]
fn get_events(store: State<Store>) -> Feed {
    store.feed.lock().unwrap().clone()
}

#[tauri::command]
async fn scan_now(app: AppHandle) -> Feed {
    refresh(&app).await
}

/// Whether the system's media session reports music playing. Only Windows can see this; everywhere else
/// it stays false and the page's own players are all there is.
#[tauri::command]
fn music_playing() -> bool {
    SYSTEM_MUSIC.load(Ordering::Relaxed)
}

/// Replaces all scheduled reminders with `reminders` (the UI owns the saved list).
#[tauri::command]
async fn sync_reminders(app: AppHandle, reminders: Vec<Reminder>) -> Result<(), String> {
    let n = app.notification();
    if n.permission_state().map_err(|e| e.to_string())? != PermissionState::Granted {
        n.request_permission().map_err(|e| e.to_string())?;
    }
    let future: Vec<Reminder> = reminders.into_iter().filter(|r| r.at().is_some_and(|t| t > Utc::now())).collect();

    #[cfg(mobile)]
    {
        use tauri_plugin_notification::Schedule;
        n.cancel_all().map_err(|e| e.to_string())?;
        for r in future {
            let ts = r.at().expect("filtered").timestamp();
            let date = time::OffsetDateTime::from_unix_timestamp(ts).map_err(|e| e.to_string())?;
            n.builder()
                .id(r.id)
                .title(r.title)
                .body(r.body)
                .auto_cancel()
                .schedule(Schedule::At { date, repeating: false, allow_while_idle: true })
                .show()
                .map_err(|e| e.to_string())?;
        }
    }
    #[cfg(desktop)]
    {
        *app.state::<Store>().reminders.lock().unwrap() = future;
    }
    Ok(())
}

async fn refresh(app: &AppHandle) -> Feed {
    let prev = app.state::<Store>().feed.lock().unwrap().clone();
    // Optional source keys, baked in at build time.
    let keys = Keys { ticketmaster: option_env!("TICKETMASTER_API_KEY"), skiddle: option_env!("SKIDDLE_API_KEY") };
    let feed = scan(&prev, keys).await;
    let path = cache_path(app);
    let saved = std::fs::create_dir_all(path.parent().expect("parent"))
        .and_then(|_| std::fs::write(&path, serde_json::to_string(&feed).expect("serialize")));
    if let Err(e) = saved {
        eprintln!("could not cache events: {e}");
    }
    *app.state::<Store>().feed.lock().unwrap() = feed.clone();
    let _ = app.emit("events-updated", ());
    feed
}

fn is_stale(app: &AppHandle) -> bool {
    let scanned_at = app.state::<Store>().feed.lock().unwrap().scanned_at.clone();
    DateTime::parse_from_rfc3339(&scanned_at)
        .map_or(true, |t| Utc::now() - t.with_timezone(&Utc) >= chrono::Duration::hours(SCAN_EVERY_HOURS))
}

/// Checks the wall clock every 15 min rather than sleeping 12h: monotonic timers stall while a phone sleeps.
fn spawn_scanner(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            if is_stale(&app) {
                refresh(&app).await;
            }
            tokio::time::sleep(Duration::from_secs(15 * 60)).await;
        }
    });
}

#[cfg(desktop)]
fn spawn_reminder_timer(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let due: Vec<Reminder> = {
                let store = app.state::<Store>();
                let mut list = store.reminders.lock().unwrap();
                let (due, rest) = list.drain(..).partition(|r| r.at().is_some_and(|t| t <= Utc::now()));
                *list = rest;
                due
            };
            for r in due {
                let _ = app.notification().builder().title(r.title).body(r.body).show();
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
}

/// Closing the window hides it to the tray, so 12h scans and reminders keep running.
#[cfg(desktop)]
fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    use tauri::{
        menu::{Menu, MenuItem},
        tray::TrayIconBuilder,
    };
    let open = MenuItem::with_id(app, "open", "Open G-RaveON", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    TrayIconBuilder::new()
        .icon(app.default_window_icon().expect("icon").clone())
        .tooltip("G-RaveON - scanning & reminders active")
        .menu(&Menu::with_items(app, &[&open, &quit])?)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "quit" => app.exit(0),
            _ => {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.unminimize();
                    let _ = w.set_focus();
                }
            }
        })
        .build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .manage(Store::default())
        .setup(|app| {
            let handle = app.handle().clone();
            // Start from the last scan, or on first launch from the feed bundled at build time, so the
            // first scan only refetches what changed instead of crawling every source page again.
            let feed = std::fs::read_to_string(cache_path(&handle))
                .ok()
                .and_then(|s| serde_json::from_str::<Feed>(&s).ok())
                .or_else(|| serde_json::from_str::<Feed>(include_str!("../../ui/public/events.json")).ok());
            if let Some(feed) = feed {
                *app.state::<Store>().feed.lock().unwrap() = feed;
            }
            spawn_scanner(handle.clone());
            #[cfg(windows)]
            music::watch();
            #[cfg(desktop)]
            {
                spawn_reminder_timer(handle);
                setup_tray(app)?;
            }
            Ok(())
        })
        .on_window_event(|_window, _event| {
            #[cfg(desktop)]
            if let tauri::WindowEvent::CloseRequested { api, .. } = _event {
                api.prevent_close();
                let _ = _window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![get_events, scan_now, sync_reminders, music_playing])
        .run(tauri::generate_context!())
        .expect("error while running G-RaveON");
}
