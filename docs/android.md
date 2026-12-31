# Android app

The app (`android/`, Kotlin) shows the site of a bks server, so every page of the site is in it and follows each
deployment of the server. It adds what a browser tab cannot do:

- a lock (fingerprint, face or phone code) when it opens and after a minute away, on by default. Accounts are also
  hidden in the list of recent apps;
- launcher shortcuts to transactions, budget and calendar;
- updates of the app itself, silent from Android 12 on.

It needs Android 8 or later, and Android 9 or later for passkeys.

## How it finds the server

The APK is public, so it contains no address. The person types it on first launch, or opens an enrolment link:

1. on the computer, local interface › **Appareils** › **Ajouter un appareil**;
2. scan the QR code with the phone, then **Ouvrir dans l'appli**.

The app only accepts HTTPS addresses, and checks that the server answers with this app in
`/.well-known/assetlinks.json` (`src/android.rs`). Android reads the same file before it lets the app use a passkey, so
**the server must run a version that serves it**. `server.public_dashboard = false` also turns it off.

## Releases

On `main`, CI builds the app, signs it in a separate job and publishes a GitHub release (`android-v<number>`) with
`bks.apk` and `version.json`. The number is the count of commits that touch `android/`, so nothing is published when
that folder has not changed. Rewriting the history of `main` would lower it, and phones would stop updating.

The app reads the latest release twice a day and when the person leaves it. Android refuses an APK signed with
another key.

## Signing key

One key signs every version. **If it is lost, everybody has to uninstall the app.** Keep a copy outside the computer.
CI reads it from two repository secrets:

| Secret | Value |
|---|---|
| `ANDROID_KEYSTORE_BASE64` | the keystore, in base64 on one line |
| `ANDROID_KEYSTORE_PASSWORD` | its password (alias `bks`) |

Without them, CI builds the app but does not publish it.

A copy of the project published by someone else needs its own key, and its own values for the package and the
fingerprint in `src/android.rs`, `web/src/native.ts`, `.github/workflows/ci.yml` and `android/app/build.gradle.kts`.

## Development

JDK 21 and the Android SDK (platform 36) are required; Gradle comes with the project.

```bash
cd android
./gradlew :app:lintDebug :app:testDebugUnitTest :app:assembleDebug
adb install -r app/build/outputs/apk/debug/app-debug.apk
adb reverse tcp:19889 tcp:19889     # public side of the development server (README)
```

Debug builds also accept `http://localhost:19889`. Passkeys cannot be tried there: Android only trusts a public HTTPS
address and the signed app. `cargo test android` covers that exchange with a simulated phone.

To try an update, serve `latest/download/version.json` and `download/android-v<number>/bks.apk` from another address
and build with `-PreleasesUrl=…`.
