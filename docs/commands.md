# Commands

Every command of `remote-connect`, which controls Remote Connect from a terminal.

## Before you start

The installer adds the commands to your PATH. Open a new terminal after installing, so it finds them.

```sh
remote-connect <command> [--json]
```

## Commands

| Command | What it does |
| --- | --- |
| `status` | Shows whether this PC is paired, reachable and in use |
| `open` | Opens the Remote Connect window |
| `start` | Lets people connect to this PC |
| `stop` | Lets nobody connect, and ends the current connection |
| `pair <code>` | Pairs this PC with the dashboard that made the code |
| `unpair` | Removes this PC from its dashboard |
| `disconnect` | Ends the current connection |
| `block` | Blocks all connections until you unblock them, also after a restart |
| `unblock` | Allows connections again after `block` |
| `update` | Installs the newest version |
| `version` | Shows the installed version |
| `help` | Lists the commands |

## Output

A command prints a short answer and exits with code `0`, or prints the problem and exits with code `1`.

Add `--json` to get one JSON object instead, for scripts:

```sh
remote-connect status --json
```

| Result | JSON |
| --- | --- |
| It worked | `{ "ok": true, ... }` |
| It didn't | `{ "ok": false, "error": "..." }` |

## remote-engine

Remote Connect starts the [streaming engine](engine.md) by itself. The installer also adds a `remote-engine` command, so you can see which video encoders this PC has:

```sh
remote-engine probe
```

It captures nothing and prints one line of JSON. Everything else about the engine is on [its commands page](https://github.com/useremote/engine/blob/main/docs/commands.md).
