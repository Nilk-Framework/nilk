//! Phase 1 demo app.
//!
//! The app itself is `nilk_core::demo::hello`, written only against
//! `nilk-core`. This crate just exports it through each platform's entry
//! points.

#[cfg(target_os = "android")]
nilk_android::export_app!(nilk_core::demo::hello);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(nilk_core::demo::hello);
