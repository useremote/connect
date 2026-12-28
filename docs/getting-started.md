# Getting started

How to install Remote Connect on a Windows PC, pair it with your dashboard and control it from a browser.

## What you need

- A computer that stays on and runs [Remote Server](https://github.com/useremote/server/blob/main/docs/getting-started.md). It can be the same PC.
- A Windows PC you want to control.

## Install

1. Download [Remote-Connect-Setup-x64.exe](https://github.com/useremote/connect/releases/latest/download/Remote-Connect-Setup-x64.exe) and open it. Windows may warn you, because the installer isn't code-signed yet: choose **More info**, then **Run anyway**.
2. Choose the most that people may do on this PC. **Control** suits most people, and you can change it later.
3. Open Remote Connect. It asks for a name for this PC, its pairing, and whether to start with Windows and stay awake while plugged in.

It installs for your Windows account and needs no administrator, unless you choose **Administrative**.

## Pair

1. In the dashboard, choose **Add device**.
2. If you're at the PC you're adding, open **This computer** and choose **Pair on this device**. If not, open **Another computer** and copy the pairing code. On the PC, choose **Pair** in Remote Connect and paste it, or run `remote-connect pair <code>` there.
3. Check the address Remote Connect shows, and confirm it. Continue only if it's your own dashboard.

A code works once, for 10 minutes. Closing **Add device** or getting a new code withdraws it. Treat it like a password, since anyone who has it can pair a PC.

To pair a PC for a limited time, choose 1 hour, 1 day or 7 days under **Remove automatically after**. Remote Connect then asks you before every connection.

## Connect

When the PC shows as online in the dashboard, choose **Connect**. If it doesn't, check that Remote Connect is open and says **Ready**, or see [troubleshooting](troubleshooting.md).

In Remote Connect, **Stop** lets nobody connect until you choose **Start**, also after a restart. **Block** ends every connection until you unlock the PC.

## Choose what people may do

**Maximum access** on Home applies to everyone who connects, whatever the dashboard allows.

| Level | What people can do |
| --- | --- |
| View only | Watch the screen |
| Control | Also use the keyboard, mouse, clipboard and files, and restart, sleep or shut down the PC |
| Administrative | Also use the terminal, and administrator windows once [permission prompts](uac.md) are set up |

Every other switch is in [configuration](configuration.md#settings).

## Update

Remote Connect checks for a new version when it starts and about once a day. You can switch that off under **Updates** in Settings, and check there yourself. Nothing is installed until you choose it. Choose **View update**, then **Update**. It keeps your settings and pairing. It doesn't install an update while someone is connected.

## Uninstall

Uninstall Remote Connect in Windows Settings, under **Apps**. Your settings and pairing stay, so installing it again reconnects the PC. Tick **Delete the application data** to delete them and remove the PC from the dashboard.

The level an administrator saved for the whole PC always stays, so installing again can't allow more. Windows asks for permission if the virtual display driver or the permission prompt helper has to be removed too.
