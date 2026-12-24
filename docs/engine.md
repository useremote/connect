# Streaming engine

## Relationship to Moonlight Web

The engine is built from [Moonlight Web](https://github.com/linckosz/moonlight-web) by Bruno Martin (linckosz), a GPL-3.0 streaming server written in Qt and C++.

[useremote/engine](https://github.com/useremote/engine) is a public fork of it, with Remote's changes on its `main` branch. The Remote target is a **headless** executable, `remote-engine.exe`, that uses the native capture backend directly, without the Qt application or a Sunshine server. It has no listener, web assets, account database or tray. Remote owns sign-in, pairing and authorization. The upstream protocol libraries and configuration sources stay in the tree so upstream changes can be merged.

## Submodule

This repository contains the fork as the submodule `engine/`, pinned to a single commit, which `git submodule status` shows. Updating it is a normal commit that moves the pointer. The engine has nested submodules of its own, so use:

```sh
git clone --recurse-submodules https://github.com/useremote/connect.git
git submodule update --init --recursive   # for an existing clone
```

Do not edit files inside `engine/` from this repository. Engine changes go to `useremote/engine` first and arrive here as a new pin.

## How Remote uses it

- **Build.** `npm run build` builds the engine with CMake into `target/engine` and copies `remote-engine.exe` beside the app. The installer bundles it with `ENGINE_COMMIT.txt`. See [development.md](development.md#windows-installer). `REMOTE_ENGINE` points a development build at another binary.
- **Process contract.** The host app starts one child per stream. The only argument is `full`, `user`, `view` or `probe`. The host writes one settings line, then display switches, live tuning, statistics requests and input lines, and reads length-prefixed video, audio, display and statistics records from stdout. The engine's own [README](https://github.com/useremote/engine#process-contract) has the exact fields.
- **Probe.** `remote-engine probe` captures nothing and reports the codecs, hardware encoding, 4:4:4 and HDR support the machine's encoders offer. The host includes it in its health report so the dashboard offers only codecs that can work.
- **Input.** The dashboard and host check access and permissions before forwarding input. The engine uses `view`, `user` or `full` for the resulting input scope. See [limits of privilege separation](security.md#limits-of-privilege-separation).
- **Statistics.** The engine answers a statistics request with capture and encode rates, drop counters, encode time and host-side input-to-encode time, which the host forwards only with Share system details on. See [security.md](security.md#host-controls).
- **In the browser.** Remote Server has the same submodule, for the engine's stream page modules. See [its engine page](https://github.com/useremote/server/blob/main/docs/engine.md).

## Update pipeline

```text
linckosz/moonlight-web (upstream, main)
        |  sync-upstream.yml, daily
        v
useremote/engine
   branch upstream-sync  --- pull request --->  main   (a person reviews and merges)
        |  update-engine.yml, daily
        v
useremote/connect
   branch automation/engine-update  --- pull request --->  main   (CI runs, a person merges)
   moves the engine/ pointer to the head of the engine's main
```

Neither workflow merges anything.

`sync-upstream.yml` fetches upstream `main` and `useremote/engine` `main`, pushes upstream `main` to the `upstream-sync` branch as a fast-forward, and opens or updates a pull request into `main` of `useremote/engine`. It never force-pushes, so rewritten upstream history makes the job fail instead of overwriting anything. When upstream conflicts with `useremote/engine` `main`, it lists the conflicting files in the pull request body, and a person resolves them. It builds and runs nothing from upstream.

`update-engine.yml` compares the pinned commit with `useremote/engine` `main`. It always uses the application's `main` branch as the base. If the pin needs an update, it opens or updates a pull request from `automation/engine-update`. It reuses the pending commit while the base and proposed pin stay the same.

The upstream sync uses a GitHub App to write to `useremote/engine` from this repository. The pin update also uses a GitHub App so its pull request can run CI without separate workflow approval. GitHub requires approval for certain [pull request workflow runs triggered with `GITHUB_TOKEN`](https://docs.github.com/en/actions/concepts/security/github_token#when-github_token-triggers-workflow-runs).

### Credentials setup

Both workflows are inert until configured. Each job is skipped while its variable is unset.

| Workflow | App installed on | App permissions | Variable | Secret |
| --- | --- | --- | --- | --- |
| `sync-upstream.yml` | `useremote/engine` | Contents, Pull requests, Workflows: read and write | `ENGINE_APP_ID` | `ENGINE_APP_KEY` |
| `update-engine.yml` | `useremote/connect` | Contents, Pull requests: read and write | `REPO_APP_ID` | `REPO_APP_KEY` |

Set the variables and secrets in `useremote/connect`. One App can serve both: install it on both repositories with the union of permissions and set both pairs to the same values.

### Updating the engine

1. Review the `upstream-sync` pull request in `useremote/engine`. Use a merge commit to preserve upstream history. If it conflicts, create a separate branch from `upstream-sync`, merge `main` into it, resolve the conflicts, and open a replacement pull request into `main`. Close the original pull request after the replacement merges if it is still open. Keep `upstream-sync` as a copy of upstream `main` so later runs can fast-forward it.
2. The `update-engine` pull request then appears in this repository. Wait for CI, including the engine pin check, and merge it.

Manual alternative:

```sh
git -C engine fetch
git -C engine checkout <sha>
git add engine && git commit -m "chore: update engine"
```

Engine work lands on `useremote/engine` `dev` first. `dev` here pins the `useremote/engine` `dev` head so Dev builds run the newest engine; move it by hand with the commands above after pushing to `useremote/engine` `dev`. `main` pins only commits that `useremote/engine` `main` contains, so an engine change reaches Stable after a person merges `useremote/engine` `dev` into its `main`, and `update-engine.yml` or a manual pin then proposes it for `main` here.

The pin check in `ci.yml` (`.github/scripts/engine-pin.sh`) judges a pull request by the branch it merges into and a push by the branch pushed. For `main` the pinned commit must be in the history of `useremote/engine` `main`. For `dev` and any other target it may also come from `useremote/engine` `dev`.

`npm run build` refuses to build when the `engine/` checkout is not exactly the pinned commit or has local changes, and checks again after the engine build, so `ENGINE_COMMIT.txt` always names the engine that was built.

## Licensing

Original Remote code is MIT licensed. The engine is GPL-3.0. See [LICENSE](../LICENSE). The engine's `COPYRIGHT` file asks anyone who forks or redistributes it to keep the notice and credit the original author.

Open question, not yet settled by legal review: shipping the engine in one installer with the app might create a combined work under the GPL, or the pieces might be separate programs that communicate over pipes. Separate repositories and submodules do not decide this. This document makes no conclusion.

Third-party packages keep their own licenses. The window's Kumo components (MIT), Phosphor icons and Inter font (OFL-1.1) keep their licenses in `kumo/`. The installer bundles Virtual Display Driver (MIT) from `engine/backend/installer/drivers/vdd`, with its `LICENSE`, installed under `%ProgramFiles%\Remote Virtual Display Driver`. See [architecture.md](architecture.md#virtual-display).
