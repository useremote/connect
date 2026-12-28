# Troubleshooting

How to find and fix common problems with Remote Connect. For problems with the dashboard itself, see [Remote Server's page](https://github.com/useremote/server/blob/main/docs/troubleshooting.md).

## Start here

Open **Diagnostics** on Home and choose **Run tests**. It checks the dashboard connection, pairing, engine, display driver, block and updates. **Fix issues** makes the safe repairs, and asks before it unlocks the PC or forgets a pairing.

From a terminal:

```sh
remote-connect status
remote-engine probe
```

To ask for help, choose **Copy report**. It contains no names, addresses or secrets.

## The PC is offline in the dashboard

| Remote Connect says | What to do |
| --- | --- |
| **Not paired** | [Pair it](getting-started.md#pair) |
| **Stopped** | Choose **Start** |
| **Blocked** | Choose **Unlock** |
| **Disconnected here** | Choose **Reconnect** |
| **Not reachable** | Check that the server is on, and that its address opens in a browser on this PC. It keeps trying by itself |

If Remote Connect isn't running, open it and turn on **Start with Windows** in Settings. A PC that sleeps goes offline too: turn on **Keep this computer awake while plugged in**.

## Pairing doesn't work

- **The code is refused.** It works once, for 10 minutes. Get a new code in the dashboard.
- **"This address only works on this computer" in Add device.** The server accepts only its own computer. Follow the message to open it to your network or your domain.
- **The certificate isn't trusted.** A dashboard at a public address needs a certificate Windows trusts. A wrong date or time on this PC causes this too.
- **The certificate key changed.** The dashboard was reinstalled, or something is in the way. If you reinstalled it, open **Diagnostics**, choose **Run tests**, then **Forget this pairing**, and pair again.
- **A newer version is needed.** Update Remote Connect, or Remote Server if the message names the dashboard.

## Something isn't allowed

- **A switch can't be turned on.** Someone is connected. While they are, you can only make changes that allow less.
- **The terminal or administrator windows are off.** They need **Administrative** as the maximum access on Home. Administrator windows also need [permission prompts](uac.md#turn-it-on) set up.
- **The session shows "Waiting for approval".** Windows is showing a permission prompt. Answer it at the PC, or [set up remote answers](uac.md).
- **The level is View only and you didn't choose it.** The [file that holds the level](configuration.md#files) can't be read or isn't owned by an administrator. Choose the level again on Home.
- **The session shows "This computer is locked".** Unlock it at the PC, or turn on [remote use of the lock screen](uac.md#use-the-lock-screen) for next time. It needs an Administrative session.

## There is no picture or it is slow

- **The engine is missing.** Install Remote Connect again. Security software may have removed `remote-engine.exe`.
- **The PC has no monitor.** Add a [virtual display](virtual-display.md).
- **Hidden during stream.** Remote Connect's own windows are covered on purpose for people with Control or View only.

## The PC doesn't wake

Look at **Wake from the dashboard** in the advanced settings. Waking needs all of these:

- Wake on LAN turned on in the PC's BIOS or UEFI settings.
- A network adapter that Windows lets wake the PC, in Device Manager.
- Another PC with Remote Connect on the same network that stays on, with **Wake other computers on this network** turned on.

Fast Startup in Windows can prevent waking after a shutdown. Waking never works from one network to another.

## The commands aren't found

Open a new terminal after installing. If `remote-connect` still isn't found, install Remote Connect again. It adds `bin`, in its install folder, to your PATH. It can't when the folder's name contains `;` or `%`, or when your PATH is already as long as Windows allows. The commands then still work from that folder.

If a command says that Remote Connect isn't running, run `remote-connect open` from a normal terminal, not one that runs as administrator.

## An update doesn't install

- **Someone is connected.** End the session first.
- **The release could not be verified.** The message says why. Remote Connect never installs such a release. Check again later, and [report it](../SECURITY.md) if it stays.
- **No update is offered.** Remote Connect offers only versions that work with your dashboard. Update Remote Server first.
- **The program is a development build.** It takes no updates. Install a [release](https://github.com/useremote/connect/releases/latest).

## An older version doesn't start

It says that the settings were saved by a newer version. Install the newer version again, or [go back to an older backup](releases.md#data-versions-and-rollback).
