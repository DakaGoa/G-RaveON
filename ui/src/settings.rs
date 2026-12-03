//! The Settings menu in the hero's top-right corner (theme, install the app, Contact, About),
//! the contact chat box that sends a message to the site's inbox, and the admin's inbox.
use crate::account::{DialogShell, FlyerField};
use crate::{bridge, cloud, ctx, Dialog};
use leptos::{ev, prelude::*, task::spawn_local};

/// The newest Android APK. Every release uploads it under this fixed name, so the link never changes.
const ANDROID_APK: &str =
    "https://github.com/DakaGoa/G-RaveON/releases/latest/download/G-RaveON-android-arm64.apk";

/// The dropdown itself. Lives in the top bar, so it replaces the separate theme and install pills.
#[component]
pub fn SettingsMenu(theme: RwSignal<String>, installable: RwSignal<bool>) -> impl IntoView {
    let ctx = ctx();
    let open = RwSignal::new(false);
    // On a phone that asks for reduced motion the hero would stand still; this can override it.
    let motion = bridge::motion();
    // A click anywhere else closes the menu; its own clicks stop before they reach the window.
    let _ = window_event_listener(ev::click, move |_| open.set(false));
    let go = move |d: Dialog| {
        open.set(false);
        ctx.dialog.set(d);
    };
    view! {
        <div class="settings" on:click=|ev| ev.stop_propagation()>
            <button
                class="pill settings-toggle"
                aria-haspopup="menu"
                aria-expanded=move || open.get().to_string()
                on:click=move |_| open.update(|o| *o = !*o)
            >
                "Settings"
                <span class="caret" aria-hidden="true">"▾"</span>
            </button>
            <Show when=move || open.get()>
                <div class="menu" role="menu" aria-label="Settings">
                    <div class="menu-row">
                        <span>"Theme"</span>
                        <div class="theme-switch inline" role="group" aria-label="Theme">
                            {[("uv", "UV"), ("dark", "Dark")]
                                .into_iter()
                                .map(|(value, label)| {
                                    view! {
                                        <button
                                            aria-pressed=move || (theme.get() == value).to_string()
                                            on:click=move |_| {
                                                theme.set(value.to_string());
                                                bridge::save_theme(value);
                                            }
                                        >
                                            {label}
                                        </button>
                                    }
                                })
                                .collect_view()}
                        </div>
                    </div>
                    <div class="menu-row">
                        <span>"Animations"</span>
                        <div class="theme-switch inline" role="group" aria-label="Animations">
                            {[(true, "On"), (false, "Off")]
                                .into_iter()
                                .map(|(value, label)| {
                                    view! {
                                        <button
                                            aria-pressed=move || (motion.get() == value).to_string()
                                            on:click=move |_| {
                                                if motion.get_untracked() != value {
                                                    bridge::save_motion(value);
                                                    // The stylesheet and the hero's loop both follow
                                                    // this, so the change lands without a reload.
                                                    motion.set(value);
                                                }
                                            }
                                        >
                                            {label}
                                        </button>
                                    }
                                })
                                .collect_view()}
                        </div>
                    </div>
                    <Show when=move || installable.get()>
                        <button
                            class="menu-item"
                            role="menuitem"
                            on:click=move |_| {
                                bridge::install();
                                installable.set(false);
                                open.set(false);
                            }
                        >
                            "Install app"
                        </button>
                    </Show>
                    <button class="menu-item" role="menuitem" on:click=move |_| go(Dialog::Highlighted)>
                        "Highlighted"
                        <span class="menu-note">"from 2 €"</span>
                    </button>
                    <button class="menu-item" role="menuitem" on:click=move |_| go(Dialog::Ask)>
                        "Ask AI"
                        <span class="menu-note">"questions and flyers"</span>
                    </button>
                    <button class="menu-item" role="menuitem" on:click=move |_| go(Dialog::Contact)>"Contact"</button>
                    <button class="menu-item" role="menuitem" on:click=move |_| go(Dialog::About)>"About"</button>
                    <Show when=move || ctx.is_admin.get()>
                        <button class="menu-item" role="menuitem" on:click=move |_| go(Dialog::Inbox)>
                            "Inbox"
                            <span class="badge" class:zero=move || ctx.inbox_unread.get() == 0>
                                {move || ctx.inbox_unread.get()}
                            </span>
                        </button>
                        <button class="menu-item" role="menuitem" on:click=move |_| go(Dialog::Banner)>
                            "Start-up banner"
                        </button>
                    </Show>
                </div>
            </Show>
        </div>
    }
}

/// The contact chat box: a message goes straight to the site's inbox, with the visitor's email.
#[component]
pub fn ContactDialog() -> impl IntoView {
    let ctx = ctx();
    let signed_in = ctx.session.with_untracked(|s| s.as_ref().map(|s| s.email.clone()).unwrap_or_default());
    let email = RwSignal::new(signed_in);
    let text = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let sent = RwSignal::new(Vec::<String>::new());
    let send = move |ev: ev::SubmitEvent| {
        ev.prevent_default();
        let (to, message) = (email.get_untracked().trim().to_string(), text.get_untracked().trim().to_string());
        if !to.contains('@') || !to.rsplit('.').next().is_some_and(|tld| tld.len() >= 2) {
            error.set(Some("Add your email address, so I can reply.".into()));
            return;
        }
        if message.is_empty() {
            error.set(Some("Write your message first.".into()));
            return;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match cloud::send_message(&to, &message).await {
                Ok(()) => {
                    sent.update(|list| list.push(message));
                    text.set(String::new());
                }
                Err(e) => error.set(Some(e.to_string())),
            }
            busy.set(false);
        });
    };
    view! {
        <DialogShell title="Contact">
            <p class="hint">
                "Ask me anything: a party that's missing, a venue that closed, advertising your event, or something broken on the site. I read every message and reply by email."
            </p>
            <div class="chat">
                <div class="bubble">
                    <p>"Hi! What can I help with?"</p>
                </div>
                {move || {
                    sent.get()
                        .into_iter()
                        .map(|m| {
                            view! {
                                <div class="bubble you">
                                    <p>{m}</p>
                                </div>
                            }
                        })
                        .collect_view()
                }}
            </div>
            <form class="form chat-form" on:submit=send>
                <label class="field">
                    <span>"Your email"</span>
                    <input
                        type="email"
                        required
                        maxlength="200"
                        autocomplete="email"
                        prop:value=move || email.get()
                        on:input=move |ev| email.set(event_target_value(&ev))
                    />
                </label>
                <label class="field">
                    <span>"Message"</span>
                    <textarea
                        rows="4"
                        maxlength="4000"
                        placeholder="Type your message…"
                        prop:value=move || text.get()
                        on:input=move |ev| text.set(event_target_value(&ev))
                    ></textarea>
                </label>
                {move || error.get().map(|e| view! { <p class="form-msg" role="alert">{e}</p> })}
                <div class="actions">
                    <button class="button" type="submit" disabled=move || busy.get()>
                        {move || if busy.get() { "Sending…" } else { "Send message" }}
                    </button>
                </div>
            </form>
            {move || {
                (!sent.with(Vec::is_empty))
                    .then(|| view! { <p class="hint">"Sent: it's in my inbox. I'll reply to your email."</p> })
            }}
        </DialogShell>
    }
}

#[component]
pub fn AboutDialog() -> impl IntoView {
    view! {
        <DialogShell title="About G-RaveON">
            <p class="hint">
                "G-RaveON gathers techno, house, trance and psytrance parties and festivals from public listings into one place, so you can find a night anywhere in the world and keep it in your own calendar."
            </p>
            <p class="hint">
                "We don't sell tickets. Every event links to the organiser or the original listing, so check the details with them before you travel."
            </p>
            <p class="hint">
                "Events come from goabase.net, Festival Abroad, Only Clubbing, Urban BUG, Ticketmaster, Skiddle and organisers who submit their own. The list is rescanned twice a day."
            </p>
            <p class="hint">
                "G-RaveON works in the browser, as an installable app from Settings, and as a Windows and Android app. Events you save stay on your device and sync with your account."
            </p>
            <p class="hint">
                "The Android app is a free download: "
                <a class="link" href=ANDROID_APK target="_blank" rel="noopener">
                    "get the latest APK"
                </a>
                " (arm64). The Windows installer is on the same releases page."
            </p>
            <h3>"Advertising"</h3>
            <p class="hint">
                "Promoters: featured spots on G-RaveON are arranged directly with me, not through this form's automatic listing. Send a message with the Contact form and I'll get back to you."
            </p>
        </DialogShell>
    }
}

/// Admin only: the messages people sent with the Contact form.
#[component]
pub fn InboxDialog() -> impl IntoView {
    let ctx = ctx();
    let rows = RwSignal::new(None::<Vec<cloud::Message>>);
    let mail = RwSignal::new(None::<cloud::MailSetup>);
    // Opened again from the Inbox, with the saved ids filled in, to correct a wrong or rotated one.
    let mail_edit = RwSignal::new(false);
    let reload = move || {
        spawn_local(async move {
            let list = cloud::admin_messages(ctx).await;
            ctx.inbox_unread.set(list.iter().filter(|m| !m.handled).count() as u32);
            rows.set(Some(list));
        })
    };
    reload();
    spawn_local(async move { mail.set(Some(cloud::mail_setup().await)) });
    view! {
        <DialogShell title="Inbox">
            <p class="hint">"Messages from the Contact form. Answer them here: the reply goes to the sender's email address from your own mailbox."</p>
            {move || {
                let m = mail.get()?;
                if !m.ready() || mail_edit.get() {
                    return None;
                }
                Some(
                    view! {
                        <div class="actions">
                            <button class="ghost" on:click=move |_| mail_edit.set(true)>"Mail setup"</button>
                        </div>
                    }
                    .into_any(),
                )
            }}
            {move || {
                let m = mail.get()?;
                let list = rows.get()?;
                Some(if mail_edit.get() {
                    view! {
                        <MailSetupForm
                            setup=m.clone()
                            on_cancel=Callback::new(move |_| mail_edit.set(false))
                            on_saved=Callback::new(move |m: cloud::MailSetup| {
                                mail.set(Some(m));
                                mail_edit.set(false);
                            })
                        />
                    }
                    .into_any()
                } else if !m.ready() {
                    view! { <MailSetupForm setup=m.clone() on_saved=Callback::new(move |m: cloud::MailSetup| mail.set(Some(m))) /> }
                        .into_any()
                } else if list.is_empty() {
                    view! { <p class="empty">"No messages yet."</p> }.into_any()
                } else {
                    view! {
                        <ul class="inbox-list">
                            {list
                                .into_iter()
                                .map(|msg| view! { <MessageItem m=msg setup=m.clone() on_change=Callback::new(move |_| reload()) /> })
                                .collect_view()}
                        </ul>
                    }
                    .into_any()
                })
            }}
        </DialogShell>
    }
}

/// Admin only: the one-time EmailJS setup, so answers are sent from the admin's own mailbox.
/// Reopened from the Inbox with the saved ids filled in, so a wrong or rotated one can be corrected.
#[component]
fn MailSetupForm(
    setup: cloud::MailSetup,
    #[prop(optional)] on_cancel: Option<Callback<()>>,
    on_saved: Callback<cloud::MailSetup>,
) -> impl IntoView {
    let ctx = ctx();
    let service = RwSignal::new(setup.service_id.clone());
    let template = RwSignal::new(setup.template_id.clone());
    let key = RwSignal::new(setup.public_key.clone());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let save = move |_| {
        let m = cloud::MailSetup {
            service_id: service.get_untracked(),
            template_id: template.get_untracked(),
            public_key: key.get_untracked(),
        };
        if !m.ready() {
            error.set(Some("Fill in all three ids from EmailJS.".into()));
            return;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match cloud::save_mail_setup(ctx, &m).await {
                Ok(()) => {
                    ctx.toast.set(Some("Email replies are set up.".into()));
                    on_saved.run(m);
                }
                Err(e) => error.set(Some(e.to_string())),
            }
            busy.set(false);
        });
    };
    view! {
        <section class="inbox-setup">
            <p class="hint">
                "One-time setup, so answers send from your own mailbox: at EmailJS connect your Gmail to an email service, then set its template to use {{to_email}}, {{subject}} and {{message}}."
            </p>
            <p class="hint">
                "Then paste here the three ids EmailJS shows for it: the service id, the template id and the public key. In Account → Security, also allow this site's address as an origin."
            </p>
            <p class="hint">
                "Saving replaces them, so a wrong id or a rotated key can simply be corrected here."
            </p>
            <a class="link" href="https://dashboard.emailjs.com" target="_blank" rel="noopener">"Open EmailJS"</a>
            <div class="form grid-form">
                <label class="field">
                    <span>"Service id"</span>
                    <input type="text" autocomplete="off" prop:value=move || service.get() on:input=move |ev| service.set(event_target_value(&ev)) />
                </label>
                <label class="field">
                    <span>"Template id"</span>
                    <input type="text" autocomplete="off" prop:value=move || template.get() on:input=move |ev| template.set(event_target_value(&ev)) />
                </label>
                <label class="field">
                    <span>"Public key"</span>
                    <input type="text" autocomplete="off" prop:value=move || key.get() on:input=move |ev| key.set(event_target_value(&ev)) />
                </label>
            </div>
            {move || error.get().map(|e| view! { <p class="form-msg" role="alert">{e}</p> })}
            <div class="actions">
                <button class="button" disabled=move || busy.get() on:click=save>
                    {move || if busy.get() { "Saving…" } else { "Save setup" }}
                </button>
                {on_cancel.map(|cancel| {
                    view! { <button class="ghost" on:click=move |_| cancel.run(())>"Cancel"</button> }
                })}
            </div>
        </section>
    }
}

#[component]
fn MessageItem(m: cloud::Message, setup: cloud::MailSetup, on_change: Callback<()>) -> impl IntoView {
    let ctx = ctx();
    let (id, handled) = (m.id, m.handled);
    let email = m.email.clone();
    let answered = !m.reply.trim().is_empty();
    let sent_reply = m.reply.clone();
    let answering = RwSignal::new(false);
    let draft = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let mailto = format!("mailto:{}?subject={}", email, bridge::encode("Re: your message to G-RaveON"));
    let mark = move |done: bool| {
        spawn_local(async move {
            match cloud::set_message_handled(ctx, id, done).await {
                Ok(()) => on_change.run(()),
                Err(e) => ctx.toast.set(Some(e.to_string())),
            }
        });
    };
    let open = move |_| {
        answering.set(true);
        error.set(None);
    };
    let close = move |_| {
        answering.set(false);
        error.set(None);
    };
    let send = Callback::new({
        let email = email.clone();
        move |_: ()| {
            let text = draft.get_untracked();
            if text.trim().is_empty() {
                error.set(Some("Write your answer first.".into()));
                return;
            }
            busy.set(true);
            error.set(None);
            let email = email.clone();
            let setup = setup.clone();
            spawn_local(async move {
                let subject = "Re: your message to G-RaveON";
                match cloud::email_reply(&setup, &email, subject, text.trim()).await {
                    Ok(()) => match cloud::reply_message(ctx, id, text.trim()).await {
                        Ok(()) => {
                            ctx.toast.set(Some(format!("Answer sent to {email}.")));
                            draft.set(String::new());
                            answering.set(false);
                            on_change.run(());
                        }
                        Err(e) => error.set(Some(e.to_string())),
                    },
                    Err(e) => error.set(Some(e.to_string())),
                }
                busy.set(false);
            });
        }
    });
    view! {
        <li class="inbox-item" class:new=!handled>
            <div class="inbox-head">
                <a class="link" href=mailto.clone()>{m.email.clone()}</a>
                <span class="place">{m.created_at.get(..16).unwrap_or_default().replace('T', " ")}</span>
            </div>
            <p class="pre">{m.body.clone()}</p>
            {answered.then(|| {
                let sent = sent_reply.clone();
                view! {
                    <div class="inbox-answer">
                        <span class="hint">"You answered"</span>
                        <p class="pre">{sent}</p>
                    </div>
                }
            })}
            {move || error.get().map(|e| view! { <p class="form-msg" role="alert">{e}</p> })}
            <Show
                when=move || answering.get()
                fallback=move || {
                    view! {
                        <div class="actions">
                            <button class="ghost" on:click=open>{if answered { "Answer again" } else { "Answer" }}</button>
                            {if handled {
                                view! { <button class="ghost" on:click=move |_| mark(false)>"Mark as new"</button> }.into_any()
                            } else {
                                view! { <button class="ghost" on:click=move |_| mark(true)>"Mark handled"</button> }.into_any()
                            }}
                        </div>
                    }
                }
            >
                <div class="inbox-compose">
                    <textarea
                        rows="4"
                        maxlength="4000"
                        placeholder="Write your answer…"
                        prop:value=move || draft.get()
                        on:input=move |ev| draft.set(event_target_value(&ev))
                    ></textarea>
                    <div class="actions">
                        <button class="button" disabled=move || busy.get() on:click=move |_| send.run(())>
                            {move || if busy.get() { "Sending…" } else { "Send answer" }}
                        </button>
                        <button class="ghost" on:click=close>"Cancel"</button>
                    </div>
                </div>
            </Show>
        </li>
    }
}

/// The full-screen advertised event shown when the site or app opens. Anyone closes it with the X.
#[component]
pub fn PromoBanner(banner: cloud::Banner, on_close: Callback<()>) -> impl IntoView {
    let (title, subtitle, image, url) = (
        banner.title.clone(),
        banner.subtitle.clone(),
        banner.image.clone(),
        banner.url.clone(),
    );
    let has_image = image.starts_with("https://") || image.starts_with("http://");
    let has_link = url.starts_with("https://") || url.starts_with("http://");
    view! {
        <div class="promo-backdrop">
            <article class="promo" class:no-img=!has_image role="dialog" aria-modal="true" aria-label="Advertised event">
                {has_image.then(|| {
                    view! {
                        <img class="promo-bg" src=image.clone() alt="" aria-hidden="true" />
                        <img class="promo-img" src=image.clone() alt="" />
                    }
                })}
                <button class="icon promo-close" aria-label="Close" on:click=move |_| on_close.run(())>"✕"</button>
                <div class="promo-body">
                    <p class="promo-tag">"Sponsored"</p>
                    <h2>{title}</h2>
                    {(!subtitle.is_empty()).then(|| view! { <p class="promo-sub">{subtitle.clone()}</p> })}
                    {has_link.then(|| {
                        let target = url.clone();
                        view! {
                            <a
                                class="button promo-link"
                                href=url.clone()
                                target="_blank"
                                rel="noopener noreferrer"
                                on:click=move |ev| {
                                    if bridge::is_app() {
                                        ev.prevent_default();
                                        bridge::open_url(target.clone());
                                    }
                                }
                            >
                                "See the event"
                            </a>
                        }
                    })}
                </div>
            </article>
        </div>
    }
}

/// Admin only: write the start-up banner (only the admin account can save it).
#[component]
pub fn BannerDialog() -> impl IntoView {
    view! {
        <DialogShell title="Start-up banner">
            <p class="hint">
                "The full-screen advertisement shown when the site or app opens. Only you can change it; visitors close it with the X."
            </p>
            <BannerForm />
        </DialogShell>
    }
}

/// The banner's fields and Save button, used by the Settings dialog and the admin page.
#[component]
pub fn BannerForm() -> impl IntoView {
    let ctx = ctx();
    let loaded = RwSignal::new(false);
    let title = RwSignal::new(String::new());
    let subtitle = RwSignal::new(String::new());
    let image = RwSignal::new(String::new());
    let url = RwSignal::new(String::new());
    let active = RwSignal::new(false);
    let event_id = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let message = RwSignal::new(None::<String>);
    spawn_local(async move {
        if let Some(b) = cloud::banner().await {
            title.set(b.title.clone());
            subtitle.set(b.subtitle.clone());
            image.set(b.image.clone());
            url.set(b.url.clone());
            active.set(b.active);
            event_id.set(b.event_id.clone());
            ctx.banner.set(Some(b));
        }
        loaded.set(true);
    });
    let save = move |_| {
        let b = cloud::Banner {
            title: title.get_untracked().trim().to_string(),
            subtitle: subtitle.get_untracked().trim().to_string(),
            image: image.get_untracked().trim().to_string(),
            url: url.get_untracked().trim().to_string(),
            active: active.get_untracked(),
            event_id: event_id.get_untracked(),
        };
        if b.active && b.title.is_empty() {
            message.set(Some("Give the banner a headline before turning it on.".into()));
            return;
        }
        if !b.image.is_empty() && !b.image.starts_with("http") {
            message.set(Some("The image link must start with https://".into()));
            return;
        }
        if !b.url.is_empty() && !b.url.starts_with("http") {
            message.set(Some("The link must start with https://".into()));
            return;
        }
        busy.set(true);
        message.set(None);
        spawn_local(async move {
            match cloud::save_banner(ctx, &b).await {
                Ok(()) => {
                    let on = b.active;
                    ctx.banner.set(Some(b));
                    ctx.dialog.set(Dialog::None);
                    ctx.promo_open.set(on);
                    ctx.toast.set(Some(
                        if on { "Banner saved. This is how it looks when the site opens." } else { "Banner saved. It stays off." }.into(),
                    ));
                }
                Err(e) => message.set(Some(e.to_string())),
            }
            busy.set(false);
        });
    };
    view! {
        <div class="banner-form">
            {move || {
                if !loaded.get() {
                    view! { <p class="hint">"Loading…"</p> }.into_any()
                } else {
                    view! {
                        <div class="form">
                            <label class="field">
                                <span>"Headline (the event)"</span>
                                <input
                                    type="text"
                                    maxlength="120"
                                    placeholder="e.g. Solar Fields live in Belgrade"
                                    prop:value=move || title.get()
                                    on:input=move |ev| title.set(event_target_value(&ev))
                                />
                            </label>
                            <label class="field">
                                <span>"Line under it (date, city, price…)"</span>
                                <input
                                    type="text"
                                    maxlength="200"
                                    placeholder="e.g. Fri 12 Dec, 23:00 · Beograd · from 1500 RSD"
                                    prop:value=move || subtitle.get()
                                    on:input=move |ev| subtitle.set(event_target_value(&ev))
                                />
                            </label>
                            <FlyerField image=image />
                            <label class="field">
                                <span>"Link when the banner is clicked (https://…)"</span>
                                <input
                                    type="text"
                                    maxlength="500"
                                    prop:value=move || url.get()
                                    on:input=move |ev| url.set(event_target_value(&ev))
                                />
                            </label>
                            <label class="check">
                                <input
                                    type="checkbox"
                                    prop:checked=move || active.get()
                                    on:change=move |ev| active.set(event_target_checked(&ev))
                                />
                                "Show the banner when the site or app opens"
                            </label>
                            {move || message.get().map(|m| view! { <p class="form-msg" role="status">{m}</p> })}
                            <div class="actions">
                                <button class="button" disabled=move || busy.get() on:click=save>
                                    {move || if busy.get() { "Saving…" } else { "Save banner" }}
                                </button>
                            </div>
                        </div>
                    }
                        .into_any()
                }
            }}
        </div>
    }
}

/// The three paid spots, their prices, and a Send button that opens the conversation with the admin.
#[component]
pub fn HighlightDialog() -> impl IntoView {
    let ctx = ctx();
    let signed_in = ctx.session.with_untracked(|s| s.as_ref().map(|s| s.email.clone()).unwrap_or_default());
    let email = RwSignal::new(signed_in);
    let event = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let sent = RwSignal::new(None::<String>);
    let request = Callback::new(move |(plan, price): (String, u32)| {
        let (to, what) = (email.get_untracked().trim().to_string(), event.get_untracked().trim().to_string());
        if !to.contains('@') || !to.rsplit('.').next().is_some_and(|tld| tld.len() >= 2) {
            error.set(Some("Add your email address, so I can reply.".into()));
            return;
        }
        if what.is_empty() {
            error.set(Some("Add the event you want to promote: its name, or a link.".into()));
            return;
        }
        let body = format!(
            "Highlight request: {plan} ({price} €)\n\nEvent: {what}\n\nDuration: 7 days\n\nI'd like this to be the start of our conversation."
        );
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match cloud::send_message(&to, &body).await {
                Ok(()) => {
                    sent.set(Some(format!("{plan} ({price} €)")));
                    event.set(String::new());
                }
                Err(e) => error.set(Some(e.to_string())),
            }
            busy.set(false);
        });
    });
    let plans = [
        ("Main full-page banner", 20u32, "The advertisement everyone sees, over the whole screen, when the site or app opens, for 7 days. Only one banner runs at a time."),
        ("Highlighted event", 5, "First in the event list, in a card twice the size of the others, for 7 days. Any number of events can be highlighted; you can add a YouTube video to each."),
        ("Glowing event", 2, "Your card gets a pulsing glow so it stands out in the list, for 7 days. Any number of events can glow at once."),
    ];
    view! {
        <DialogShell title="Highlighted & ads">
            <p class="hint">
                "Put your event in front of everyone. Pick a spot, tell me which event it is, and press Send: your message starts our conversation and I reply by email with the payment details. One-off price per event: paying covers 7 days, and the spot goes live within 24 hours of payment."
            </p>
            <div class="form plans-form">
                <label class="field">
                    <span>"Your email (for my reply)"</span>
                    <input
                        type="email"
                        autocomplete="email"
                        placeholder="you@example.com"
                        prop:value=move || email.get()
                        on:input=move |ev| email.set(event_target_value(&ev))
                    />
                </label>
                <label class="field">
                    <span>"Your event (name, or a link)"</span>
                    <input
                        type="text"
                        maxlength="300"
                        placeholder="e.g. Solar Fields, Belgrade, 12 Dec"
                        prop:value=move || event.get()
                        on:input=move |ev| event.set(event_target_value(&ev))
                    />
                </label>
            </div>
            <div class="plans">
                {plans
                    .into_iter()
                    .map(|(name, price, blurb)| {
                        view! {
                            <div class="plan">
                                <strong>{name}</strong>
                                <span class="price">{format!("{price} €")}</span>
                                <p>{blurb}</p>
                                <button
                                    class="button"
                                    disabled=move || busy.get()
                                    on:click=move |_| request.run((name.to_string(), price))
                                >
                                    {format!("Send · {price} €")}
                                </button>
                            </div>
                        }
                    })
                    .collect_view()}
            </div>
            {move || error.get().map(|m| view! { <p class="form-msg" role="status">{m}</p> })}
            {move || {
                sent
                    .get()
                    .map(|plan| {
                        view! {
                            <p class="form-msg ok" role="status">
                                {format!("{plan} requested. Check your email: I'll send the payment details, the spot then goes live within 24 hours of payment and runs for 7 days.")}
                            </p>
                        }
                    })
            }}
        </DialogShell>
    }
}
