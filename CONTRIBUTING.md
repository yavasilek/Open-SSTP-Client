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

Gradle packages the Rust library for all four Android ABIs. Run the wire
format tests on the host with
`cargo test --locked --manifest-path native/sstp-wire/Cargo.toml --target-dir app/build/rustHost`.
