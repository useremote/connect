# Streaming engine

## Relationship to Moonlight Web

The engine is built from [Moonlight Web](https://github.com/linckosz/moonlight-web) by Bruno Martin (linckosz), a GPL-3.0 streaming server written in Qt and C++.

[useremote/remote-engine](https://github.com/useremote/remote-engine) is a public fork of it, with Remote's changes on its `main` branch. The Remote target is a **headless** executable, `remote-engine.exe`, that uses the native capture backend directly, without the Qt application or a Sunshine server. It has no listener, web assets, account database or tray. Remote owns sign-in, pairing and authorization. The upstream protocol libraries and configuration sources stay in the tree so upstream changes can be merged.

## Submodule

This repository contains the fork as the submodule `engine/`, pinned to a single commit, which `git submodule status` shows. Updating it is a normal commit that moves the pointer. The engine has nested submodules of its own, so use:

```sh
git clone --recurse-submodules https://github.com/useremote/remote.git
git submodule update --init --recursive   # for an existing clone
```

Do not edit files inside `engine/` from this repository. Engine changes go to `remote-engine` first and arrive here as a new pin.

## How Remote uses it

- **Build.** `npm run host` builds the engine with CMake into `apps/desktop/target/engine` and copies `remote-engine.exe` beside the host app. The installer bundles it with `ENGINE_COMMIT.txt`. See [development.md](development.md#windows-installer). `REMOTE_ENGINE` points a development build at another binary.
- **Process contract.** The host app starts one child per stream. The only argument is `full`, `user`, `view` or `probe`. The host writes one settings line, then display switches, live tuning, statistics requests and input lines, and reads length-prefixed video, audio, display and statistics records from stdout. The engine's own [README](https://github.com/useremote/remote-engine#process-contract) has the exact fields.
- **Probe.** `remote-engine probe` captures nothing and reports the codecs, hardware encoding, 4:4:4 and HDR support the machine's encoders offer. The host includes it in its health report so the dashboard offers only codecs that can work.
- **Input.** The dashboard and host check access and permissions before forwarding input. The engine uses `view`, `user` or `full` for the resulting input scope. See [session access modes](security.md#session-access-modes).
- **Statistics.** The engine answers a statistics request with capture and encode rates, drop counters, encode time and host-side input-to-encode time, which the host forwards only with Share system details on. See [security.md](security.md#host-controls).
- **Dashboard seam.** See [architecture.md](architecture.md#where-the-engine-attaches).

## Update pipeline

```text
linckosz/moonlight-web (upstream, main)
        |  sync-upstream.yml, daily
        v
useremote/remote-engine
   branch upstream-sync  --- pull request --->  main   (a person reviews and merges)
        |  update-engine.yml, daily
        v
useremote/remote
   branch automation/engine-update  --- pull request --->  main   (CI runs, a person merges)
   moves the engine/ pointer to remote-engine main
```

Neither workflow merges anything.

`sync-upstream.yml` fetches upstream `main` and `remote-engine` `main`, pushes upstream `main` to the `upstream-sync` branch as a fast-forward, and opens or updates a pull request into `main` of `remote-engine`. It never force-pushes, so rewritten upstream history makes the job fail instead of overwriting anything. When upstream conflicts with `remote-engine` `main`, it lists the conflicting files in the pull request body, and a person resolves them. It builds and runs nothing from upstream.

`update-engine.yml` compares the pinned commit with `remote-engine` `main`. It always uses the application's `main` branch as the base. If the pin needs an update, it opens or updates a pull request from `automation/engine-update`. It reuses the pending commit while the base and proposed pin stay the same.

The upstream sync uses a GitHub App to write to `remote-engine` from `remote`. The pin update also uses a GitHub App so its pull request can run CI without separate workflow approval. GitHub requires approval for certain [pull request workflow runs triggered with `GITHUB_TOKEN`](https://docs.github.com/en/actions/concepts/security/github_token#when-github_token-triggers-workflow-runs).

### Credentials setup

Both workflows are inert until configured. Each job is skipped while its variable is unset.

| Workflow | App installed on | App permissions | Variable | Secret |
| --- | --- | --- | --- | --- |
| `sync-upstream.yml` | `useremote/remote-engine` | Contents, Pull requests, Workflows: read and write | `ENGINE_APP_ID` | `ENGINE_APP_KEY` |
| `update-engine.yml` | `useremote/remote` | Contents, Pull requests: read and write | `REPO_APP_ID` | `REPO_APP_KEY` |

Set the variables and secrets in `useremote/remote`. One App can serve both: install it on both repositories with the union of permissions and set both pairs to the same values.

### Updating the engine

1. Review the `upstream-sync` pull request in `remote-engine`. Use a merge commit to preserve upstream history. If it conflicts, create a separate branch from `upstream-sync`, merge `main` into it, resolve the conflicts, and open a replacement pull request into `main`. Close the original pull request after the replacement merges if it is still open. Keep `upstream-sync` as a copy of upstream `main` so later runs can fast-forward it.
2. The `update-engine` pull request then appears in this repository. Wait for CI, including the engine pin check, and merge it.

Manual alternative:

```sh
git -C engine fetch
git -C engine checkout <sha>
git add engine && git commit -m "chore: update engine"
```

Engine work lands on `remote-engine` `dev` first. `remote` `dev` pins the `remote-engine` `dev` head so Dev builds run the newest engine; move it by hand with the commands above after pushing to `remote-engine` `dev`. `main` pins only commits that `remote-engine` `main` contains, so an engine change reaches Stable after a person merges `remote-engine` `dev` into its `main`, and `update-engine.yml` or a manual pin then proposes it for `remote` `main`.

The pin check in `ci.yml` (`.github/scripts/engine-pin.sh`) judges a pull request by the branch it merges into and a push by the branch pushed. For `main` the pinned commit must be in the history of `remote-engine` `main`. For `dev` and any other target it may also come from `remote-engine` `dev`.

`npm run host` refuses to build when the `engine/` checkout is not exactly the pinned commit or has local changes, and checks again after the engine build, so `ENGINE_COMMIT.txt` always names the engine that was built.

## Licensing

Original Remote code is MIT licensed. The engine and the patch that binds its HTTP and HTTPS listeners to loopback are GPL-3.0. See [LICENSE](../LICENSE). The engine's `COPYRIGHT` file asks anyone who forks or redistributes it to keep the notice and credit the original author.

Open question, to settle with legal review before any public distribution: shipping the engine in one installer with the host app, and having the dashboard embed the engine's stream UI, might create a combined work under the GPL, or the pieces might be separate programs that communicate over HTTP. Separate repositories and submodules do not decide this. This document makes no conclusion.

Third-party packages keep their own licenses. The dashboard and host UI builds copy the Inter font's license file into their assets as `inter-license.txt`. `@cloudflare/kumo` (MIT) is a dependency of both UIs, and Inter (`@fontsource-variable/inter`) is OFL-1.1 licensed. The installer bundles Virtual Display Driver (MIT) from `engine/backend/installer/drivers/vdd`, with its `LICENSE`, installed under `%ProgramFiles%\Remote Virtual Display Driver`. See [architecture.md](architecture.md#virtual-display).
