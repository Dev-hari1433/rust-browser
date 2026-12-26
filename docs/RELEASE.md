# Releases

A tag such as `v1.0.0` builds, signs and tests a version, and drafts a GitHub release with the
APK for phones, the bundle for Google Play and their SHA-256. The files in the draft are the
ones that passed the tests. Nothing is published by itself.

## Once: the key

Whoever has this key can publish updates that phones accept, and without it nobody can ever
update an installed app. So make it on your own computer, keep a copy in a safe place, and
never put it into the repository.

```sh
keytool -genkeypair -keystore release.keystore -alias browser -keyalg RSA -keysize 4096 -validity 10000
base64 -w0 release.keystore    # on a Mac: base64 -i release.keystore
```

Then add four secrets under Settings > Secrets and variables > Actions:

| Secret | What |
|---|---|
| `RELEASE_KEYSTORE` | The output of `base64` |
| `RELEASE_STORE_PASSWORD` | The password of the file |
| `RELEASE_KEY_ALIAS` | `browser` |
| `RELEASE_KEY_PASSWORD` | The password of the key. Leave it out if it is the same |

An app signed with the debug key has to be uninstalled before the first signed one, because
Android does not accept a new key for an installed app.

## Each time

1. Raise `versionCode` and `versionName` in `android/app/build.gradle.kts`, write down what is new in `CHANGELOG.md`, and merge that.
2. `git tag v1.0.0 && git push origin v1.0.0`
3. Install the APK of the draft on a phone and go through the gates in PRODUCTION_PLAN.md.
4. Publish the draft, or upload the `.aab` to the internal test track of Google Play.

## A preview without a key

The workflow "Release", started by hand with the number of a green run of "Android" and a version,
publishes the APK of that run as a pre-release. The text comes from `docs/releases/<version>.md`.
Such an APK carries a debug key. That key proves nothing about who made the file, so compare the
SHA-256, and expect to uninstall the preview before the first signed release.

## The engine

Every month, the workflow "GeckoView update" looks for a new stable version of the engine and
proposes it. Do not leave that waiting: it is how security holes get closed. It can only open
pull requests if Settings > Actions > General allows workflows to do that.
