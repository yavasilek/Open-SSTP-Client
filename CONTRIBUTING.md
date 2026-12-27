Contributors for this project have to accept the following terms

 * For simplicity of licensing, your contribution is under [the licence of this project](LICENSE).
 Of course you can also declare your own license (Dual-licensing).
 * For consistent coding style and maintainability, your contribution could be modified or declined.
 * Your name will be listed on CONTRIBUTORS.md, but you can deny this term if explicitly stated.
 
It's okay you cannot accept these terms. Feel free to fork this project and make better SSTP client!

## Building the Android app

Use JDK 21, Android SDK Platform 36, Android NDK 27.3.13750724, and Rust
1.91 or later. Set `ANDROID_HOME` to the Android SDK and put Cargo on `PATH`.
Install the Rust targets and build from the repository root on Linux or macOS.

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android i686-linux-android
bash gradlew :app:assembleDebug
```

Gradle packages the Rust client for all four Android ABIs. The optional
`-PsplitAbis` flag also builds single-ABI packages. Release builds are unsigned.
Run the protocol tests, host JNI tests and Android build from the repository root.

```sh
cargo test --locked --manifest-path native/sstp-wire/Cargo.toml --target-dir app/build/rustHost
bash gradlew :app:testDebugUnitTest
bash gradlew -PsplitAbis :app:assembleRelease
```

The service dispatches one blocking JNI call off the Android main thread.
The Rust driver retries with an immutable snapshot. One nonblocking poll loop
drives TCP, rustls and a duplicate TUN descriptor. The service protects the
TCP socket before connect and retains ownership of the original Android TUN fd.
Android passes DER trust anchors via JNI. Rust verifies the chain, endpoint
identity and handshake signatures. Custom SNI never changes the identity to verify.
The build script uses the NDK compiler and archiver for ring on each ABI.
The rcgen dependency generates ephemeral certificates for host tests only.

Keep the methods of `NativePlatform` in
`app/src/main/java/kittoku/osc/io/NativeClient.kt` in sync with
`native/sstp-wire/src/android.rs`. The release rules preserve those methods.

The settings allowlist and defaults are in `native/sstp-wire/src/profile.rs`.
Android stores numeric fields as strings. Exported profiles keep the five
typed maps used by earlier versions. Never commit a real exported profile.

### Android UI

The Rust UI under `native/sstp-wire/src/ui` runs on the Android main looper.
`fields.rs` describes the editors and dependencies. `model.rs` computes rows,
navigation and effects from a snapshot. `views.rs` and `prompts.rs` construct
Android widgets using JNI. Keep the callbacks in `MainActivity.kt` and the R8
keep rules in sync. Do not retain the activity or local JNI references between
events. Avoid sending the contents of unrelated saved profiles to the renderer.

To run the Android widget tests with Robolectric, use
`bash gradlew -PuiTests :app:testDebugUnitTest`. The first run downloads
Android test artifacts. The tests exercise the host Rust library with Android
views, selection dialogs, profile operations, menus and storage intents.
