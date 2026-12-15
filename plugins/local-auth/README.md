# nilk-local-auth

Check that the person holding the phone is its owner, from
[Nilk](https://nilk.dev) apps: a fingerprint, their face (Face ID), or the
device PIN, pattern or passcode.

```rust
use nilk_local_auth::Prompt;

let prompt = Prompt::new("Confirm transfer")
    .subtitle("Send ₦15,000 to Ada Okafor")
    .allow_device_credential(true);
match nilk_local_auth::authenticate(prompt).await {
    Ok(()) => send(),
    Err(e) if e.is(nilk_local_auth::CANCELLED) => {}
    Err(e) => show_error(e),
}
```

`capabilities()` tells what the device can do without prompting.

On iOS, set the reason shown when Face ID is first used:

```toml
[ios]
info = { NSFaceIDUsageDescription = "Confirms transfers and shows your balance" }
```

On Android it uses strong (class 3) biometrics, on Android 9 and up.

To protect a secret (a wallet key, a token), store it with
`set_protected`: it can only be read back with `get_protected` after the
user gets through the prompt, and it's lost if they change their
biometrics.
