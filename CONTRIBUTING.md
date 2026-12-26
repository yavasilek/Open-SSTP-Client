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

The native session and uplink workers share one Android TLS connection. The
service owns the original TUN descriptor until both workers have exited. Each
worker owns a separate duplicate. Keep the callback names in
`app/proguard-rules.pro` in sync with the JNI signatures in
`native/sstp-wire/src/android.rs` when changing the Android adapter.
