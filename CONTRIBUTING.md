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
Rust reads one typed profile inside a short-lived JNI frame and reuses it for
retries. The service holds no serialized copy of the credentials. The profile
clears the VPN and proxy passwords on drop. One nonblocking poll loop
drives TCP, rustls and a duplicate TUN descriptor. The service protects the
TCP socket before connect and retains ownership of the original Android TUN fd.
Rust consumes the Android certificate iterator one DER certificate at a time.
The iterator and JNI local references are released before the TLS handshake.
Rust verifies the chain, endpoint
identity and handshake signatures. Custom SNI never changes the identity to verify.
The build script uses the NDK compiler and archiver for ring on each ABI.
The rcgen dependency generates ephemeral certificates for host tests only.
Keep host test JNI exports in TestClient and out of the Android library.
Android packed relocations require the current minimum API level of 23.

Keep the methods of `NativePlatform`, `UpdatePlatform` and `ExitPlatform` in
`app/src/main/java/kittoku/osc/io/NativeClient.kt` in sync with
the JNI callbacks in `android.rs`, `android_link.rs` and `android_update.rs`.
The release rules preserve their names and signatures. Rust applies the plan
directly to VpnService.Builder. The service owns the resulting descriptor.
Only update the visible status and the exit probe for matching VPN addresses.

The settings allowlist and defaults are in `native/sstp-wire/src/profile.rs`.
Android stores numeric fields as strings. Exported profiles keep the five
typed maps used by earlier versions. `storage.rs` computes a single preference
patch for migration, saving, deleting or selecting a profile. Keep editor drafts
in memory across configuration changes and out of saved instance state. Never
commit a real exported profile. `prefs.rs` reads a single SharedPreferences
snapshot and writes each patch with one Editor. Only the migration step reads
all saved profile records. `android_service.rs` handles service state changes
and log formatting. `android_io.rs` limits profile imports to 16 MiB and
streams HTTP downloads with a byte limit even for chunked responses.

The exit address probe in `exit.rs` is scoped to a VPN network generation.
Use the Android Network for both DNS and HTTPS. Never fall back to the default
network if a probe fails. Ignore replies for a previous connection.

### Android UI

The Rust UI under `native/sstp-wire/src/ui` runs on the Android main looper.
`fields.rs` describes the editors and dependencies. `model.rs` computes rows,
navigation and effects from a snapshot. `views.rs` and `prompts.rs` construct
Android widgets using JNI. Keep the callbacks in `MainActivity.kt` and the R8
keep rules in sync. Do not retain the activity or local JNI references between
events. Android retains only an opaque draft ID across rotation. Keep the Rust
draft and app list on the main looper and release them on editor close or final
activity destruction. Never put the ID or credentials in a saved-state Bundle.
Pass an open InputStream for import and package name/label pairs for app lists.

To run the Android widget tests with Robolectric, use
`bash gradlew -PuiTests :app:testDebugUnitTest`. The first run downloads
Android test artifacts. The tests exercise the host Rust library with Android
views, selection dialogs, profile migration and switching, the update scheduler,
package verification and storage intents.

### Publishing updates

Use a stable release tag of the form `vX.Y.Z` and increment Android's versionCode.
Before signing, recompress and align the two release APKs with Android build
tools. This step uses Zopfli on the entries Gradle already compressed.

```sh
cd app/build/outputs/apk/release
for abi in arm64-v8a universal; do
  "$ANDROID_HOME/build-tools/36.0.0/zipalign" -f -z -P 16 4 \
    "app-$abi-release-unsigned.apk" "aligned-$abi.apk"
done
```

Sign both aligned APKs with the same certificate as the installed version. Never commit
the signing key. Include the following files in the tagged commit so that clients
can verify an update even when GitHub release attachments are unavailable.

- `downloads/Open-SSTP-X.Y.Z-arm64.apk`
- `downloads/Open-SSTP-X.Y.Z.apk`
- `downloads/SHA256SUMS-X.Y.Z.txt` generated by running `sha256sum` on the two
  file names from inside the downloads directory.

Publish the tag as the latest stable GitHub release. The Rust update planner
uses this fork's GitHub repository ID and the repository name from the release
URL. It ignores release notes and arbitrary attachment URLs. Android provides
HTTPS and PackageManager metadata. In `updater.rs`, Rust checks the SHA-256
digest, package ID, version code, version name and complete signer set before
moving the download into the cache. Automatic installation also hashes
the actual bytes sent into the PackageInstaller session. Abandon the session
on write failure or a digest mismatch. The system installer enforces Android's
installation policy. During VPN use and profile handover, record the version
that is waiting for automatic installation. Recheck it offline on the same
worker after service teardown. Verify the permissions and VPN state again
before session commit. Clear the pending version on commit or opt-out.

When a stable release is published, the **Attach Android release assets**
workflow checks both tagged APKs against the SHA-256 manifest and attaches
the three files to the release. It downloads each attachment again and compares
it with the tagged file. It never replaces an existing attachment.

To retry, open **Actions → Attach Android release assets → Run workflow** on
`main` and supply the full stable tag. A blank tag checks the published
releases `v1.10.6` and `v1.10.7`. The workflow uses the repository token and
does not need a signing key.
