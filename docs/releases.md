# Releases

How Remote Connect is versioned, signed, published and updated. For building it, see [development](development.md).

## Channels

| Channel | Branch | Tag and title | Takes |
| --- | --- | --- | --- |
| Stable | `main` | `vX.Y.Z` | Stable |
| Dev | `dev` | `vX.Y.Z-dev.N`, a GitHub pre-release | Dev and Stable |

Each release has one file, `Remote-Connect-Setup-x64.exe`. The name never changes, so [this link](https://github.com/useremote/connect/releases/latest/download/Remote-Connect-Setup-x64.exe) always gets the newest Stable version.

Stable builds are named **Remote Connect** and Dev builds **Remote Connect (Dev)**. Installing one replaces the other. They share the app id `dev.remote.host`, the settings folder, the credential and the startup entry, so switching keeps the pairing and every setting.

The channel is under **Update channel** in the advanced settings. It defaults to the build's own channel, or Stable. Saved Beta and Experimental choices count as Dev. It can't be changed while someone is connected.

Each build is stamped with its channel: `main` makes Stable, `dev` makes Dev, and any other branch makes a development build, which takes no updates. In a release, `N` is the workflow's run number. In a local build on `dev` it is the number of commits (`scripts/local-stamp.mjs`). To choose it yourself:

```sh
npm run build -- --installer --channel-stamp dev --prerelease 3
```

## Versions

Versions are `X.Y.Z` with an optional `-dev.N`, with no leading zeros. Any other form is refused. The numbers count first, then a Dev version sorts before the Stable one with the same numbers, and `dev.10` is newer than `dev.9`.

The version is in `tauri.conf.json` and `Cargo.toml`. Raise it on `dev` when work on the next release starts, so later Dev builds sort above the last release.

## How an update is found

1. Remote Connect asks GitHub for the repository's releases every 30 minutes, and when you choose **Check for updates** or run `remote-connect update`.
2. It reads the signed record in the notes of up to five of the newest releases of the followed channel, and offers only those whose [record verifies](security.md#release-signing).
3. The record's protocol must be the one the dashboard uses, or Remote Connect's own (`BRIDGE_PROTOCOL` in `src/bridge.rs`) until the dashboard has connected.
4. **Update** downloads the installer, checks its size and SHA-256, and runs it. It is refused while someone is connected.

The installer then runs with `/P /UPDATE /R`: it shows progress, asks nothing, starts Remote Connect again and never changes what people may do on the PC.

Changing to Stable never goes back a version by itself. The Dev build stays until Stable has a newer version. Until then Remote Connect offers an install of the Stable version (**Install 1.2.3 from Stable**), but only when that release can read this PC's data.

## The signed record

The record is the last line of a release's notes. It is an HTML comment, so GitHub doesn't show it, and the apps leave it out of the notes they show:

```html
<!-- remote-release-record:<base64 of record.json> -->
```

`record.json` holds the manifest's exact text and two base64 signatures, `ed25519` and `mldsa65` (pure ML-DSA-65 with an empty context), over the UTF-8 text `remote-release-manifest-v1\n` followed by the manifest. The manifest names the product (`remote`), version, channel, protocol, data version, commits and the installer's name, size and SHA-256.

The notes must contain exactly one record, alone on its line, of at most 64 KB. Otherwise the release is refused, and the reason is shown. You can edit the rest of the notes after publishing. Don't change that line, and don't write `remote-release-record` anywhere else in them. The format and its test cases are in [protocol/](../protocol/README.md).

## Publish a release

1. Raise the version, and merge to `main` for Stable or `dev` for Dev.
2. Start **Release build** (`.github/workflows/release.yml`) on that branch in GitHub Actions.
3. Approve the signing job when GitHub asks.
4. Read the draft release it makes, edit the notes if needed, and publish it. Publishing creates the tag.

The workflow never publishes anything itself:

| Job | What it does |
| --- | --- |
| `build` | Stops if the shared folders differ from Remote Server's or the engine pin isn't [allowed for the branch](engine.md#the-pin-check). Builds the installer on Windows Server 2022, writes the unsigned manifest and attests both. It has no keys |
| `sign` | Runs only on `main` and `dev`. Verifies the attestations against the workflow, branch and commit, rebuilds the manifest, stops unless it is the same, and signs it. Only this step receives private keys |
| `draft` | Makes the draft with the installer, and puts the signed record in its notes. It checks that GitHub returns exactly that record, and deletes the draft if not |

Without public keys for the branch, signing and the draft are skipped.

## Signing keys

Stable and Dev have separate keys. Never use one for the other.

1. On a trusted offline computer with Node 26, run the command below. It prints both public keys in base64 and both private keys in PKCS #8 PEM. Keep the output out of logs, shell history and Git, and store encrypted offline backups.

   ```sh
   node scripts/release-manifest.mjs --generate-keys
   ```

2. Run it again with `--generate-keys prerelease` for the Dev keys.
3. Make two GitHub environments with required reviewers. Limit `release` to `main` and `release-prerelease` to `dev`. GitHub has to enforce this, because each branch can change its own workflow. If the environments can't be protected, keep the keys offline.
4. Store the public keys as repository variables and the private keys as secrets of the matching environment. Remove any copy of a private key at repository level.

   | Environment | Public variable | Raw bytes | Environment secret |
   | --- | --- | ---: | --- |
   | `release` | `REMOTE_RELEASE_PUBLIC_KEY` | 32 | `REMOTE_RELEASE_SIGNING_KEY` |
   | `release` | `REMOTE_RELEASE_MLDSA65_PUBLIC_KEY` | 1,952 | `REMOTE_RELEASE_MLDSA65_SIGNING_KEY` |
   | `release-prerelease` | `REMOTE_PRERELEASE_PUBLIC_KEY` | 32 | `REMOTE_RELEASE_SIGNING_KEY` |
   | `release-prerelease` | `REMOTE_PRERELEASE_MLDSA65_PUBLIC_KEY` | 1,952 | `REMOTE_RELEASE_MLDSA65_SIGNING_KEY` |

The app embeds the public keys when it is built. Verify them independently before you distribute the first build with new keys. When adding ML-DSA to an existing Ed25519 deployment, keep the trusted Ed25519 key and use only the new ML-DSA pair.

### Replace a key

Generate the new keys offline. First distribute a build that contains the new public keys, signed with the current ones, and only then sign with the new ones. The normal workflow uses the same keys for building and signing, so this needs its own reviewed procedure. Keep that release available for PCs that still use the old keys.

### If a key is lost or stolen

- **Lost.** Restore it from a trusted backup and check its public key.
- **Stolen, or it can't be restored.** Stop publishing, revoke access, audit the runner and the releases, and replace the keys. A compromised signing step could expose both keys. Distribute a clean build with new public keys through a separately authenticated channel.

Never turn off one of the two checks to recover.

## Data versions and rollback

Remote Connect writes its data version to `data-version.json` (`src/datadir.rs`).

- **Newer data than it knows.** It refuses to start and says why, so an older version never rewrites data it doesn't understand.
- **Older data.** It copies the settings files to `backups\<version>-<time>\` before changing them, and keeps the newest five. It refuses when the settings folder, `backups\` or the new backup is a link.

To go back to an older version, install it. If it refuses to start:

1. Close Remote Connect.
2. Copy the files from the backup made before the upgrade over the settings folder, `%APPDATA%\dev.remote.host`.
3. Start the older version. Changes made since that backup are lost.
