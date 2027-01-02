//! The first-party plugins in one screen. Each row calls one plugin and
//! shows what came back.

use nilk::prelude::*;
use nilk_haptics::{Impact, Notification};
use nilk_permissions::Permission;

/// Shows a result: the value, or the error.
fn show<T, E: std::fmt::Display>(r: Option<Result<T, E>>, ok: impl FnOnce(T) -> String) -> String {
    match r {
        None => "…".into(),
        Some(Ok(v)) => ok(v),
        Some(Err(e)) => format!("error: {e}"),
    }
}

#[component]
pub fn App() -> Widget {
    // Created once: a new client every render would empty the cache.
    nilk_query::provide_query_client(use_hook(nilk_query::QueryClient::new));
    let device = use_resource((), |()| nilk_device_info::get());
    // Counts launches in storage: read, add one, write back.
    let launches = use_future(|| async {
        let n: u32 = nilk_storage::get("launches").await?.unwrap_or(0) + 1;
        nilk_storage::set("launches", &n).await?;
        Ok::<_, nilk::plugin::PluginError>(n)
    });
    let pasted = use_signal(|| None::<Result<Option<String>, String>>);
    let http = use_signal(|| None::<Result<String, String>>);
    let link = use_signal(|| None::<Result<bool, String>>);
    let permission = use_signal(|| None::<Result<String, String>>);
    let secret = use_signal(|| None::<Result<String, String>>);
    let auth = use_resource((), |()| nilk_local_auth::capabilities());
    let unlocked = use_signal(|| None::<Result<(), String>>);
    let vault = use_signal(|| None::<Result<String, String>>);
    let photo = use_signal(|| None::<Result<String, String>>);
    // Shows what the picker or the camera gave back.
    let show_photos = move |r: Result<Vec<nilk_image_picker::Image>, nilk::plugin::PluginError>| {
        photo.set(Some(
            r.map(|images| match images.as_slice() {
                [] => "cancelled".to_string(),
                images => images
                    .iter()
                    .map(|i| format!("{}x{} {} KB", i.width, i.height, i.bytes.0.len() / 1024))
                    .collect::<Vec<_>>()
                    .join(", "),
            })
            .map_err(|e| e.to_string()),
        ))
    };
    let options = nilk_image_picker::Options::new().max_size(1600, 1600);
    let notified = use_signal(|| None::<Result<String, String>>);
    let toast = nilk_toast::use_toast();
    let toasted = use_signal(|| "…".to_string());
    let alerted = use_signal(|| "…".to_string());
    let picked = use_signal(|| None::<Result<String, String>>);
    let event = use_signal(|| None::<Result<String, String>>);
    // Shows which action an alert or a sheet answered with.
    let show_choice = move |choice: Option<usize>| {
        alerted.set(match choice {
            Some(i) => format!("action {i}"),
            None => "dismissed".into(),
        })
    };
    // Taps on the notifications below, including the one that opened the app.
    use_hook(move || {
        nilk_notifications::on_tap(move |tap| {
            notified.set(Some(Ok(format!(
                "tapped #{} ({})",
                tap.id,
                tap.payload.unwrap_or_default()
            ))))
        })
    });
    let notify = move |later: bool| {
        let id = if later { 2 } else { 1 };
        let n = nilk_notifications::Notification::new(id, "Nilk plugins", "Tap to open the demo")
            .payload(if later { "in 10 s" } else { "now" });
        let call = if later {
            nilk_notifications::schedule_in(&n, std::time::Duration::from_secs(10))
        } else {
            nilk_notifications::show(&n)
        };
        spawn_then(call, move |r| {
            notified.set(Some(
                r.map(|()| format!("sent #{id}")).map_err(|e| e.to_string()),
            ))
        });
    };
    // Asks for `p` and shows the status after.
    let ask = move |p: Permission| {
        spawn_then(nilk_permissions::request(p), move |r| {
            permission.set(Some(
                r.map(|s| format!("{p:?}: {s:?}"))
                    .map_err(|e| e.to_string()),
            ))
        });
    };

    let device_text = match device.state() {
        ResourceState::Loading => "Device: …".to_string(),
        ResourceState::Ready(d) => format!(
            "Device: {} {}, {} {}{}",
            d.manufacturer,
            d.model,
            d.os,
            d.os_version,
            if d.is_physical_device {
                ""
            } else {
                " (emulator)"
            }
        ),
        ResourceState::Failed(e) => format!("Device: error: {e}"),
    };
    let launches_text = format!(
        "Launches: {}",
        show(
            launches.value().map(|r| r.map_err(|e| e.to_string())),
            |n| n.to_string()
        )
    );
    let pasted_text = format!(
        "Clipboard: {}",
        show(pasted.get(), |t| t.unwrap_or_else(|| "(empty)".into()))
    );
    let http_text = format!("HTTP: {}", show(http.get(), |s| s));
    let link_text = format!(
        "Link: {}",
        show(link.get(), |ok| if ok {
            "opened".into()
        } else {
            "no app".into()
        })
    );
    let permission_text = format!("Permissions: {}", show(permission.get(), |s| s));
    let secret_text = format!("Secret: {}", show(secret.get(), |s| s));
    let auth_text = format!(
        "Local auth: {} / {}",
        match auth.state() {
            ResourceState::Loading => "…".to_string(),
            ResourceState::Ready(c) => format!(
                "{:?}, enrolled {}, PIN {}",
                c.biometrics, c.enrolled, c.device_credential
            ),
            ResourceState::Failed(e) => format!("error: {e}"),
        },
        show(unlocked.get(), |()| "unlocked".into()),
    );
    let vault_text = format!("Protected: {}", show(vault.get(), |s| s));
    let photo_text = format!("Photos: {}", show(photo.get(), |s| s));
    let notified_text = format!("Notification: {}", show(notified.get(), |s| s));

    ui! {
        SafeArea(child: SingleChildScrollView(child: Padding(padding: EdgeInsets::all(16), child: Column(spacing: 8, children: [
            Text("Plugins", style: TextStyle::new().font_size(24)),
            Text(device_text),
            Text(launches_text),
            Text(pasted_text),
            Row(spacing: 8, children: [
                Button(label: "Copy", on_pressed: move |_| {
                    spawn(async {
                        let _ = nilk_clipboard::set_text("Copied by Nilk").await;
                    });
                }),
                Button(label: "Paste", on_pressed: move |_| {
                    spawn_then(nilk_clipboard::get_text(), move |r| {
                        pasted.set(Some(r.map_err(|e| e.to_string())))
                    });
                }),
            ]),
            Text(http_text),
            Button(label: "Fetch example.com", on_pressed: move |_| {
                http.set(None);
                spawn_then(nilk_http::get("https://example.com/").send(), move |r| {
                    http.set(Some(
                        r.map(|resp| format!("{} ({} bytes)", resp.status, resp.body.len()))
                            .map_err(|e| e.to_string()),
                    ))
                });
            }),
            QueryDemo(),
            MutationDemo(),
            Text("Haptics"),
            Row(spacing: 8, children: [
                Button(label: "Light", on_pressed: |_| nilk_haptics::impact(Impact::Light)),
                Button(label: "Heavy", on_pressed: |_| nilk_haptics::impact(Impact::Heavy)),
                Button(label: "Error", on_pressed: |_| nilk_haptics::notification(Notification::Error)),
            ]),
            Text(link_text),
            Row(spacing: 8, children: [
                Button(label: "Open nilk.dev", on_pressed: move |_| {
                    spawn_then(nilk_url_launcher::launch("https://nilk.dev"), move |r| {
                        link.set(Some(r.map_err(|e| e.to_string())))
                    });
                }),
                Button(label: "Share", on_pressed: |_| {
                    spawn(async {
                        let _ = nilk_share::text("Native UI in Rust: https://nilk.dev", Some("Nilk")).await;
                    });
                }),
            ]),
            Text(permission_text),
            Row(spacing: 8, children: [
                Button(label: "Camera", on_pressed: move |_| ask(Permission::Camera)),
                Button(label: "Location", on_pressed: move |_| ask(Permission::Location)),
                Button(label: "Notify", on_pressed: move |_| ask(Permission::Notifications)),
            ]),
            Text(secret_text),
            Button(label: "Store a secret", on_pressed: move |_| {
                // Writes a secret, then reads it back.
                spawn_then(
                    async {
                        nilk_secure_storage::set("token", &"s3cret-token").await?;
                        nilk_secure_storage::get::<String>("token").await
                    },
                    move |r| {
                        secret.set(Some(
                            r.map(|v| format!("read back {}", v.unwrap_or_default()))
                                .map_err(|e| e.to_string()),
                        ))
                    },
                );
            }),
            CryptoDemo(),
            Text(auth_text),
            Button(label: "Unlock", on_pressed: move |_| {
                let prompt = nilk_local_auth::Prompt::new("Unlock the demo")
                    .subtitle("Shows how Nilk checks it's you")
                    .allow_device_credential(true);
                spawn_then(nilk_local_auth::authenticate(prompt), move |r| {
                    unlocked.set(Some(r.map_err(|e| e.to_string())))
                });
            }),
            Text(vault_text),
            Row(spacing: 8, children: [
                Button(label: "Protect", on_pressed: move |_| {
                    // Stored behind a fingerprint or face; set_protected prompts too.
                    let prompt = nilk_local_auth::Prompt::new("Protect a secret")
                        .subtitle("Only a strong biometric can read it back");
                    spawn_then(
                        nilk_local_auth::set_protected("demo", "s3cret-seed", prompt),
                        move |r| vault.set(Some(r.map(|()| "stored".into()).map_err(|e| e.to_string()))),
                    );
                }),
                Button(label: "Reveal", on_pressed: move |_| {
                    let prompt = nilk_local_auth::Prompt::new("Reveal the secret");
                    spawn_then(
                        nilk_local_auth::get_protected::<String>("demo", prompt),
                        move |r| {
                            vault.set(Some(
                                r.map(|v| format!("read {}", v.unwrap_or_else(|| "nothing".into())))
                                    .map_err(|e| e.to_string()),
                            ))
                        },
                    );
                }),
                Button(label: "Forget", on_pressed: move |_| {
                    spawn_then(nilk_local_auth::remove_protected("demo"), move |r| {
                        vault.set(Some(r.map(|()| "removed".into()).map_err(|e| e.to_string())))
                    });
                }),
            ]),
            Text(photo_text),
            Row(spacing: 8, children: [
                Button(label: "Pick", on_pressed: move |_| {
                    spawn_then(nilk_image_picker::pick_image(options), move |r| {
                        show_photos(r.map(|i| i.into_iter().collect()))
                    });
                }),
                Button(label: "Pick 3", on_pressed: move |_| {
                    spawn_then(nilk_image_picker::pick_images(3, options), show_photos);
                }),
                Button(label: "Camera photo", on_pressed: move |_| {
                    spawn_then(nilk_image_picker::take_photo(options), move |r| {
                        show_photos(r.map(|i| i.into_iter().collect()))
                    });
                }),
            ]),
            Text(notified_text),
            Row(spacing: 8, children: [
                Button(label: "Notify now", on_pressed: move |_| notify(false)),
                Button(label: "In 10 s", on_pressed: move |_| notify(true)),
            ]),
            Text(format!("Toast: {}", toasted.get())),
            Row(spacing: 8, children: [
                Button(label: "Toast", on_pressed: move |_| toast.show("Hello from Nilk")),
                Button(label: "Toast + Undo", on_pressed: move |_| {
                    toasted.set("deleted".into());
                    toast.show(
                        nilk_toast::Toast::new("Message deleted")
                            .duration_secs(5)
                            .action("Undo", move || toasted.set("undone".into())),
                    );
                }),
            ]),
            Text(format!("Alert: {}", alerted.get())),
            Row(spacing: 8, children: [
                Button(label: "Alert", on_pressed: move |_| {
                    let alert = nilk_alert::Alert::new("Delete message?")
                        .message("This can't be undone.")
                        .action("Cancel", nilk_alert::AlertStyle::Cancel)
                        .action("Delete", nilk_alert::AlertStyle::Destructive);
                    spawn_then(alert.show(), show_choice);
                }),
                Button(label: "Sheet", on_pressed: move |_| {
                    let sheet = nilk_alert::Alert::new("Add a photo")
                        .action("Camera", nilk_alert::AlertStyle::Default)
                        .action("Library", nilk_alert::AlertStyle::Default)
                        .action("Remove photo", nilk_alert::AlertStyle::Destructive)
                        .action("Cancel", nilk_alert::AlertStyle::Cancel);
                    spawn_then(sheet.sheet(), show_choice);
                }),
                Button(label: "Prompt", on_pressed: move |_| {
                    let prompt = nilk_alert::Alert::new("Rename card")
                        .text_field("New name")
                        .action("Cancel", nilk_alert::AlertStyle::Cancel)
                        .action("Rename", nilk_alert::AlertStyle::Default);
                    spawn_then(prompt.show_with_text(), move |r| {
                        alerted.set(match r {
                            Some(r) => format!("action {} with {:?}", r.index, r.text.unwrap_or_default()),
                            None => "dismissed".into(),
                        })
                    });
                }),
            ]),
            Text(format!("Date and time: {}", show(picked.get(), |s| s))),
            Row(spacing: 8, children: [
                Button(label: "Pick date", on_pressed: move |_| {
                    // The next 90 days, from today on the device.
                    spawn_then(
                        async {
                            let today = nilk_date_picker::today().await?;
                            nilk_date_picker::pick_date(
                                nilk_date_picker::DatePickerOptions::new()
                                    .min(today)
                                    .max(today.add_days(90)),
                            )
                            .await
                        },
                        move |r| {
                            picked.set(Some(
                                r.map(|d| d.map_or("cancelled".into(), |d| format!("{d} ({:?})", d.weekday())))
                                    .map_err(|e| e.to_string()),
                            ))
                        },
                    );
                }),
                Button(label: "Pick time", on_pressed: move |_| {
                    let options = nilk_date_picker::TimePickerOptions::new()
                        .initial(Time::new(9, 30))
                        .minute_interval(15);
                    spawn_then(nilk_date_picker::pick_time(options), move |r| {
                        picked.set(Some(
                            r.map(|t| t.map_or("cancelled".into(), |t| t.to_string()))
                                .map_err(|e| e.to_string()),
                        ))
                    });
                }),
            ]),
            Text(format!("Calendar: {}", show(event.get(), |s| s))),
            Button(label: "Add an event", on_pressed: move |_| {
                spawn_then(
                    async {
                        let day = nilk_date_picker::today().await?.add_days(1);
                        nilk_calendar::open_editor(
                            nilk_calendar::Event::new(
                                "Dentist",
                                (day, Time::new(9, 30)),
                                (day, Time::new(10, 0)),
                            )
                            .location("12 Allen Ave")
                            .notes("Added by Nilk"),
                        )
                        .await
                    },
                    move |r| {
                        event.set(Some(r.map(|r| format!("{r:?}")).map_err(|e| e.to_string())))
                    },
                );
            }),
            Button(label: "App settings", on_pressed: |_| {
                spawn(async {
                    let _ = nilk_permissions::open_settings().await;
                });
            }),
        ]))))
    }
}

#[cfg(target_os = "android")]
nilk_android::export_app!(App);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(App);

/// nilk-crypto: a note sealed with AES-256-GCM. The key lives in secure
/// storage; the sealed note is safe to keep in plain storage.
#[component]
fn CryptoDemo() -> Widget {
    let sealed = use_signal(|| None::<Result<String, String>>);
    // One seal at a time: two at once could each make a key, and the
    // note sealed with the overwritten one could never be opened.
    let busy = use_signal(|| false);
    ui! {
        Column(spacing: 8, children: [
            Text(format!("Crypto: {}", show(sealed.get(), |s| s))),
            Button(label: "Seal a note", on_pressed: move |_| {
                if busy.get() {
                    return;
                }
                busy.set(true);
                spawn_then(seal_note("Meet at noon"), move |r| {
                    busy.set(false);
                    sealed.set(Some(r));
                });
            }),
        ])
    }
}

/// What the sealed note is, bound to it so it can't be opened as anything else.
const NOTE_AD: &[u8] = b"nilk.plugins_demo/note/v1";

/// Seals `note` into storage, then reads it back and opens it.
async fn seal_note(note: &'static str) -> Result<String, String> {
    use nilk::plugin::Bytes;
    let key = note_key().await?;
    let sealed = key.seal(note.as_bytes(), NOTE_AD);
    let len = sealed.len();
    nilk_storage::set("sealed_note", &Bytes(sealed))
        .await
        .map_err(|e| e.to_string())?;
    let stored = nilk_storage::get::<Bytes>("sealed_note")
        .await
        .map_err(|e| e.to_string())?
        .ok_or("the sealed note is gone")?;
    let opened = key.open(&stored.0, NOTE_AD).map_err(|e| e.to_string())?;
    let digest = nilk_crypto::hex::encode(nilk_crypto::sha256(note));
    Ok(format!(
        "{} → {len} bytes, opened ({}), SHA-256 {}…",
        note.len(),
        String::from_utf8_lossy(&opened),
        &digest[..8]
    ))
}

/// The notes key from secure storage, made and stored on first use.
async fn note_key() -> Result<nilk_crypto::aead::Key, String> {
    use nilk::plugin::Bytes;
    let stored = nilk_secure_storage::get::<Bytes>("notes_key")
        .await
        .map_err(|e| e.to_string())?;
    match stored {
        Some(bytes) => nilk_crypto::aead::Key::from_slice(&bytes.0).map_err(|e| e.to_string()),
        // Secure storage reads as empty after a backup is restored onto a
        // new device, but plain storage comes back: don't hide that by
        // making a new key over a note no key can open.
        None if nilk_storage::get::<Bytes>("sealed_note")
            .await
            .map_err(|e| e.to_string())?
            .is_some() =>
        {
            Err("the key is gone (a new device?), so the sealed note can't be opened".into())
        }
        None => {
            let key = nilk_crypto::aead::Key::generate();
            nilk_secure_storage::set("notes_key", &Bytes(key.as_bytes().to_vec()))
                .await
                .map_err(|e| e.to_string())?;
            Ok(key)
        }
    }
}

/// nilk-query: hide the row and show it again within 30 s to see the cached
/// page at once; after that it shows, then refetches. Leave the app for
/// 30 s and come back: it refetches (the fetch count goes up). Turn on
/// airplane mode: Invalidate pauses until the phone reconnects.
#[component]
fn QueryDemo() -> Widget {
    let shown = use_signal(|| true);
    let client = nilk_query::use_query_client();
    let busy = nilk_query::use_is_fetching("example");
    let network = nilk_network::use_network();
    let network = if network.online {
        let metered = if network.metered { ", metered" } else { "" };
        format!("Network: online ({:?}{metered})", network.connection)
    } else {
        "Network: offline".to_string()
    };
    let toggle = if shown.get() { "Hide" } else { "Show" };
    let row = if shown.get() {
        ui! { QueryRow() }
    } else {
        ui! { Text("Query: hidden") }
    };
    ui! {
        Column(spacing: 8, children: [
            Text(network),
            { row },
            Row(spacing: 8, children: [
                Button(label: toggle, on_pressed: move |_| shown.set(!shown.get())),
                Button(label: "Invalidate", on_pressed: move |_| client.invalidate("example")),
                Text("fetching: {busy}"),
            ]),
        ])
    }
}

static FETCHES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static LIKES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static LIKE_SENDS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// nilk-query mutations: Like adds one at once (an optimistic update), then
/// a fake server takes 1.5 s. Every second Like fails, and the count rolls
/// back. Offline, Likes wait ("waiting for the network") and are sent,
/// oldest first, when the phone reconnects.
#[component]
fn MutationDemo() -> Widget {
    use std::sync::atomic::Ordering::SeqCst;
    use std::time::Duration;
    let client = nilk_query::use_query_client();
    let likes = nilk_query::use_query("likes", |_| async {
        nilk::task::sleep(Duration::from_millis(300)).await;
        Ok::<u32, String>(LIKES.load(SeqCst))
    });
    let (c1, c2, c3) = (client.clone(), client.clone(), client);
    let like = nilk_query::use_mutation_with(
        nilk_query::mutation_options(|()| async {
            nilk::task::sleep(Duration::from_millis(1500)).await;
            if LIKE_SENDS.fetch_add(1, SeqCst) % 2 == 1 {
                Err("the server said no".to_string())
            } else {
                Ok(LIKES.fetch_add(1, SeqCst) + 1)
            }
        })
        .mutation_key("like")
        .on_mutate(move |_| {
            c1.cancel_queries("likes");
            let before = c1.get_query_data::<u32>("likes");
            c1.update_query_data("likes", |n: Option<&u32>| Some(n.copied().unwrap_or(0) + 1));
            before
        })
        .on_error(move |_, _, before| {
            if let Some(before) = before {
                c2.set_query_data("likes", *before);
            }
        })
        .on_settled(move |_, _, _| c3.invalidate("likes")),
    );
    let saving = nilk_query::use_is_mutating("like");
    let count = likes.data().map_or("…".to_string(), |n| n.to_string());
    let saving = if saving > 0 {
        format!(", saving {saving}")
    } else {
        String::new()
    };
    let last = match like.status() {
        nilk_query::MutationStatus::Pending if like.is_paused() => {
            ", waiting for the network".to_string()
        }
        nilk_query::MutationStatus::Error(e) => format!(", last: {e}"),
        nilk_query::MutationStatus::Success(_) => ", last: saved".to_string(),
        _ => String::new(),
    };
    let text = format!("Likes: {count}{saving}{last}");
    ui! {
        Row(spacing: 8, children: [
            Button(label: "Like", on_pressed: move |_| like.mutate(())),
            Text(text),
        ])
    }
}

#[component]
fn QueryRow() -> Widget {
    let page = nilk_query::use_query_with(
        nilk_query::query_options(("example", "home"), |_| async {
            FETCHES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            nilk_http::get("https://example.com/")
                .send()
                .await?
                .error_for_status()?
                .text()
        })
        .stale_time(std::time::Duration::from_secs(30))
        .select(|html: &String| html.len()),
    );
    let age = page
        .data_updated_at()
        .map(|at| format!(", {} s old", at.elapsed().as_secs()))
        .unwrap_or_default();
    let refetching = if page.is_refetching() {
        ", refetching"
    } else if page.is_paused() {
        ", waiting for the network"
    } else {
        ""
    };
    let fetches = FETCHES.load(std::sync::atomic::Ordering::SeqCst);
    let text = match page.status() {
        nilk_query::QueryStatus::Pending if page.is_paused() => {
            "Query: offline, waiting for the network".to_string()
        }
        nilk_query::QueryStatus::Pending => "Query: loading…".to_string(),
        nilk_query::QueryStatus::Error(e) => format!("Query: error: {e}{refetching}"),
        nilk_query::QueryStatus::Success(n) => {
            format!("Query: {n} bytes{age}, fetch {fetches}{refetching}")
        }
    };
    ui! { Text(text) }
}
