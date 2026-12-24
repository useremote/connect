# Permission prompts

How to answer Windows permission prompts from somewhere else, and how to check that it works.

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

## Turn it off

Switch the setting off in Remote Connect and choose **Yes** when Windows asks. Choosing a lower level or uninstalling Remote Connect turns it off too. After updating Remote Connect, turn it off and on again to update this part.

How it works and what it protects against is in [permission prompt internals](uac-internals.md).
