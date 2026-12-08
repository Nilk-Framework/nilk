//! The first-party plugins in one screen. Each row calls one plugin and
//! shows what came back.

use nilk::prelude::*;
use nilk_haptics::{Impact, Notification};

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
        ]))))
    }
}

#[cfg(target_os = "android")]
nilk_android::export_app!(App);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(App);
