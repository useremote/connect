# Streaming engine

How Remote Connect includes and starts Remote Engine, how engine updates arrive, and its license.

## What it is

[Remote Engine](https://github.com/useremote/engine) is a public fork of [Moonlight Web](https://github.com/linckosz/moonlight-web) by Bruno Martin (linckosz), a GPL-3.0 streaming server written in Qt and C++. Remote's changes are on its `main` branch.

Remote builds only `remote-engine.exe`, which uses the native capture code directly, without the Qt application or a Sunshine server. It has no listener, web assets, accounts or notification area icon. Remote owns sign-in, pairing and authorization.

## How Remote Connect uses it

- **Build.** `npm run build` builds the engine with CMake into `target/engine` and copies `remote-engine.exe` beside the app. The installer includes it with `ENGINE_COMMIT.txt`, which names its commit. `REMOTE_ENGINE` points a development build at another file.
- **Process.** The app starts one engine for each session. The only argument is `full`, `user`, `view` or `probe`. The app writes one settings line, then display switches, live tuning, statistics requests and input, and reads video, audio, display and statistics records from stdout. The exact format is in [the engine's architecture page](https://github.com/useremote/engine/blob/main/docs/architecture.md).
- **Probe.** `remote-engine probe` captures nothing and reports the codecs, hardware encoding, 4:4:4 and HDR support this PC has. The app adds it to its health report, so the dashboard offers only codecs that can work.
- **Input.** The dashboard and the app check access before passing input on. The engine gets `view`, `user` or `full` for what is left. See [limits of privilege separation](security.md#limits-of-privilege-separation).
- **Statistics.** The engine reports capture and encode rates, dropped frames, encode time and the time from input to encode. The app asks at most twice a second, and only with [system details](security.md#system-details) shared.
- **In the browser.** Remote Server has the same submodule, for the modules of the stream page. See [its engine page](https://github.com/useremote/server/blob/main/docs/engine.md).

## The submodule

`engine/` is pinned to one commit, which `git submodule status` shows. The engine has submodules of its own, so an existing clone needs:

```sh
git submodule update --init --recursive
```

Don't edit files in `engine/` from this repository. Engine changes go to `useremote/engine` first and arrive here as a new pin.

`npm run build` refuses to build when `engine/` isn't exactly the pinned commit or has local changes, and checks again after the engine build, so `ENGINE_COMMIT.txt` always names the engine that was built.

## How updates arrive

```text
linckosz/moonlight-web  main
        |  sync-upstream.yml, daily
        v
useremote/engine  upstream-sync  --- pull request --->  main
        |  update-engine.yml, daily
        v
useremote/connect  automation/engine-update  --- pull request --->  main
```

A person reviews and merges both pull requests. Neither workflow merges anything.

- **`sync-upstream.yml`** copies upstream `main` to `upstream-sync` and opens or updates the pull request into `main` of `useremote/engine`. It never force-pushes, so rewritten upstream history makes it fail instead of overwriting anything. It lists conflicting files in the pull request. It builds and runs nothing from upstream.
- **`update-engine.yml`** compares the pinned commit with `main` of `useremote/engine`, and opens or updates the pull request that moves the pin on `main` here.

### Set up the workflows

Each job is skipped until its variable is set in `useremote/connect`.

| Workflow | App installed on | App permissions | Variable | Secret |
| --- | --- | --- | --- | --- |
| `sync-upstream.yml` | `useremote/engine` | Contents, Pull requests, Workflows: read and write | `ENGINE_APP_ID` | `ENGINE_APP_KEY` |
| `update-engine.yml` | `useremote/connect` | Contents, Pull requests: read and write | `REPO_APP_ID` | `REPO_APP_KEY` |

One GitHub App can serve both: install it on both repositories with the permissions of both, and set both pairs to the same values. The pin update uses an App so that its pull request can run CI, since GitHub requires approval for certain [runs started with `GITHUB_TOKEN`](https://docs.github.com/en/actions/concepts/security/github_token#when-github_token-triggers-workflow-runs).

### Update the engine

1. Review the `upstream-sync` pull request in `useremote/engine`, and merge it with a merge commit to keep upstream's history.
2. Wait for the `update-engine` pull request here, let CI pass, and merge it.

If the first one conflicts, make a branch from `upstream-sync`, merge `main` into it, resolve the conflicts and open a new pull request into `main`. Close the first one afterwards. Leave `upstream-sync` as a copy of upstream, so later runs can move it forward.

To move the pin by hand:

```sh
git -C engine fetch
git -C engine checkout <commit>
git add engine
git commit -m "Update the engine"
```

Engine work lands on `dev` of `useremote/engine` first. `dev` here pins the head of that branch, moved by hand. It reaches Stable after a person merges the engine's `dev` into its `main` and the pin on `main` here follows.

### The pin check

`.github/scripts/engine-pin.sh` runs in CI and before a release. On `main`, and for a pull request into it, the pinned commit must be in the history of the engine's `main`. Elsewhere it may also come from the engine's `dev`.

## Licensing

Original Remote code is MIT licensed. The engine is GPL-3.0. See [LICENSE](../LICENSE). The engine's `COPYRIGHT` file asks anyone who forks or redistributes it to keep the notice and credit the original author.

Open question, not yet settled by legal review: shipping the engine in one installer with the app might create a combined work under the GPL, or the pieces might be separate programs that communicate over pipes. Separate repositories and submodules do not decide this. This document makes no conclusion.

Third-party packages keep their own licenses. The window's Kumo components (MIT), Phosphor icons and Inter font (OFL-1.1) keep their licenses in `kumo/`. The installer bundles Virtual Display Driver (MIT) from `engine/backend/installer/drivers/vdd`, with its `LICENSE`, installed under `%ProgramFiles%\Remote Virtual Display Driver`. See [virtual display](virtual-display.md#the-driver).
