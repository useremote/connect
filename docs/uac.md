# Permission prompts and the lock screen

How to answer Windows permission prompts and unlock the computer from somewhere else, and how to check that it works.

## What it does

When a program needs administrator rights, Windows asks "Do you want to allow this app to make changes to your device?" Normally only someone sitting at the computer can answer. With this setting on, you can answer from somewhere else, in two ways:

- **From your phone or another computer:** the device's owner gets a notification with a picture of the prompt, and chooses Approve or Deny.
- **While connected:** in an **Administrative** session you see the prompt and click it yourself.

People connected with Control or View only can't answer. They only see that a prompt is waiting. A prompt that asks for a password can only be answered in an Administrative session or at the computer.

It is off by default. Turn it on only if you trust everyone who controls your Remote Server, because the server can answer these prompts.

## Turn it on

You need to be at the computer, with nobody connected to it.

1. On Home in Remote Connect, set **Maximum access** to **Administrative**, then restart Remote Connect.
2. Open **Settings**, turn on **Answer Windows permission prompts remotely** and choose **Yes** when Windows asks. A window shows a 12-character code.
3. In the dashboard, open that device, choose **Enter code** and type it in. The code expires after 30 minutes.

If the dashboard refuses a code you typed correctly, turn the setting off right away. Something on that computer may be tampering with it.

## Try it

Keep the phone or second computer you use for the dashboard next to you. To make a prompt appear, right-click Notepad in the Start menu and choose **Run as administrator**.

| Do this | You should see |
| --- | --- |
| Make a prompt appear at the computer. On your phone, open the notification and choose **Approve** | A picture of the prompt on your phone, then Notepad opens on the computer |
| Do it again and choose **Deny** | Notepad doesn't open |
| Connect with **Administrative**, make a prompt appear and click **Yes** in the session | The prompt shows in the session, then Notepad opens and you can type in it |
| Connect with **Control** and make a prompt appear | **Waiting for approval**, with no picture and nothing to click |

If all four work, it's set up correctly.

## Use the lock screen

Normally a locked computer waits until someone unlocks it there. With **Use the lock screen remotely** on, people in an **Administrative** session see the lock screen and type the PIN or password themselves. After that the session shows the desktop again.

It has its own switch and is off until you turn it on, also after an update or when permission prompts are already on.

1. Turn on permission prompts as described above, including the code.
2. At the computer, open **Settings**, turn on **Use the lock screen remotely** and choose **Yes** when Windows asks. If it asks you to turn permission prompts off and on again first, the helper is from an older version.
3. The screen turns dark and shows one question, whether to allow the lock screen to be used remotely. Choose **Yes** within a minute. Only someone at the computer can see and answer it. Any other end leaves the setting off.

Good to know:

- Everything you type there, including the PIN or password, passes through your Remote Server, which could read it. The server doesn't keep it. Turn this on only if you trust whoever runs the server.
- Windows still decides who gets in. Wrong tries count as they do at the computer, and too many lock the account or the PIN for a while.
- The buttons on the lock screen work too, such as Power and Accessibility.
- People who only watch, or whose access is lower, never see the lock screen. Their picture stops when the computer locks and goes on after the unlock.
- You can type the PIN right away while the clock is still shown. The first key dismisses the clock, as it does at the computer. Click only once you see what you click on.
- It can't sign you in after a restart, because Remote Connect starts only once you are signed in. It also can't press Ctrl+Alt+Del, so it doesn't work on a computer that asks for that first.

To check it, connect with **Administrative** and press Windows+L at the computer:

| Do this | You should see |
| --- | --- |
| Turn the setting on, choose **Yes** when Windows asks, then **No** in the dark question, or wait a minute | **Nobody at this computer chose Yes, so nothing changed**, and the setting stays off |
| Lock the computer during the session | The lock screen in the session within a few seconds. A second person who watches sees no part of it, not even the clock |
| Press a key, type a wrong PIN, then the right one | Windows refuses the first, and the desktop comes back after the second |
| Lock it again, and type the PIN quickly while the clock is still shown | Every digit after the key that dismisses the clock is in the PIN box |
| Turn the setting off at the computer during a session, then lock it | **This computer is locked**, and what to do about it |
| Disconnect, lock the computer and connect again | The lock screen right away, and the desktop after you sign in |
| Connect with **Control** while it is locked | **This computer is locked**, and what to do about it |

## Turn it off

Switch the setting off in Remote Connect and choose **Yes** when Windows asks. Choosing a lower level or uninstalling Remote Connect turns it off too. After updating Remote Connect, turn it off and on again to update this part.

Turning off permission prompts also turns off the lock screen, and turning them on again doesn't bring it back.

How it works and what it protects against is in [permission prompt internals](uac-internals.md).
