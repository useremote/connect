# Commands

Every command of `remote-connect`, which controls Remote Connect from a terminal.

## Before you start

The installer adds the commands to your PATH. Open a new terminal after installing, so it finds them.

```sh
remote-connect <command> [--json]
```

The commands ask the running app to do what its window does, by the same rules. If it isn't running, `open` and `start` open it. Run them in a terminal on the PC's own desktop: they can't reach the app from an SSH session.

## Commands

| Command | What it does |
| --- | --- |
| `status` | Shows whether people can connect and who is connected |
| `open` | Opens the Remote Connect window |
| `start` | Lets people connect, like **Start** in the window. It also connects to the dashboard again after `disconnect` |
| `stop` | Disconnects everyone, closes the remote terminal and files, and allows nothing until `start` |
| `pair <code>` | Pairs with the dashboard that made the code in **Add device** |
| `unpair` | Removes this PC from its dashboard |
| `disconnect` | Disconnects from the dashboard until `start` |
| `block` | Blocks all connections, also after a restart, until `unblock` |
| `unblock` | Allows connections again after `block` |
| `update` | Checks for a new version. You install it in the window |
| `version` | Shows the version |
| `help` | Shows this list |

`pair`, `unpair` and `unblock` open the window and wait up to two minutes for you to confirm there. `start` is refused while someone is connected, so nobody in a session can use it to allow more.

No command changes the maximum access, or turns on the terminal, files or permission prompts.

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

`status` adds these fields. When Remote Connect isn't running, it adds only `running` and `version`, and still exits with code `0`.

| Field | Value |
| --- | --- |
| `running` | Whether Remote Connect is running |
| `version` | Its version |
| `state` | `ready`, `connected`, `terminal`, `asking`, `stopped`, `blocked`, `disconnected`, `reconnecting` or `unpaired` |
| `status` | The same in words |
| `allowed`, `blocked`, `paired`, `connected` | Whether it is started, blocked, paired, and connected to the dashboard |
| `dashboard` | The dashboard's address, or `null` |
| `access` | `View only`, `Control` or `Administrative` |
| `problem` | What is wrong, or `null` |

`update` adds `current` and `available`, the newer version or `null`. `pair` adds `dashboard`.

## remote-engine

Remote Connect starts the [streaming engine](engine.md) by itself. The installer also adds a `remote-engine` command, so you can see which video encoders this PC has:

```sh
remote-engine probe
```

It captures nothing and prints one line of JSON. Everything else about the engine is on [its commands page](https://github.com/useremote/engine/blob/main/docs/commands.md).
