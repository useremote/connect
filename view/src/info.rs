//! What the info button beside each setting says. One table, in the order of the Settings page. Say what the setting does
//! and what happens when it's on or off, in one to three plain sentences, and only what the code does.

use crate::Msg;
use remote_ui::kumo::node::Node;
use remote_ui::kumo_native::ui::Cx;
use remote_ui::Info;

pub const INFO: &[Info] = &[
    // General.
    Info { key: "startup", name: "Start with Windows", text: "Opens Remote Connect in the notification area when you sign in to Windows. When it's off, nobody can connect after a restart until you open it." },
    Info { key: "keep-awake", name: "Keep this computer awake while plugged in", text: "This computer doesn't go to sleep by itself while it's plugged in and people can connect. The screen can still turn off. When it's off, it sleeps when Windows says so." },
    Info { key: "notify", name: "Tell me when someone connects", text: "Windows shows a notification when someone starts or ends a session, or joins one to watch. When it's off, the only notification you still get is for the remote terminal." },
    Info { key: "appearance", name: "Appearance", text: "The colors of this window. System follows the light or dark mode of Windows." },
    // People who connect.
    Info { key: "prompts", name: "Answer Windows permission prompts remotely", text: "The dashboard's owner can approve or deny Windows permission prompts, and people with Administrative access can use them during a session. When it's off, only someone at this computer can answer. Windows asks for your permission when you change this." },
    Info { key: "lock-screen", name: "Use the lock screen remotely", text: "People with Administrative access can see the lock screen during a session and type the PIN or password there, so nobody has to be at this computer to unlock it. Your dashboard passes on what they type and doesn't keep it. When it's off, only someone at this computer can unlock it. Windows asks for your permission when you change this, and turning it on also needs a Yes in a window that shows only on this computer." },
    Info { key: "ask-first", name: "Ask me before each connection", text: "Nobody can see this computer until you choose Allow here. A request without an answer is refused after 60 seconds. While it's on, the dashboard can't open the remote terminal or files, use the power actions or wake other computers from here." },
    Info { key: "clipboard", name: "Copy and paste", text: "People who control this computer can copy text on one computer and paste it on the other. When it's off, the two clipboards stay apart. The advanced settings can limit it to one direction." },
    Info { key: "files", name: "Send and receive files", text: "People can send files to this computer and take files from it, during a session or from the dashboard. When it's off, neither is possible. The advanced settings can limit it to one direction." },
    // Updates.
    Info { key: "version", name: "Version", text: "The version of Remote Connect on this computer. Dev marks a build for testing, which gets its updates from the Dev releases." },
    Info { key: "update-status", name: "Status", text: "What the last check for a newer version found. Check for updates looks again now. Nothing is installed until you choose it." },
    Info { key: "auto-update", name: "Automatically check for updates", text: "Looks for a newer version when Remote Connect starts and about once a day. It never installs one by itself. When it's off, it looks only when you choose Check for updates." },
    // Also allowed.
    Info { key: "sound", name: "Hear this computer's sound", text: "People who connect hear what this computer plays. When it's off, they get the picture without sound." },
    Info { key: "displays", name: "Switch between displays", text: "People can choose which of this computer's displays they see. When it's off, they stay on the display the session starts with." },
    Info { key: "clipboard-way", name: "Direction of copy and paste", text: "Whether copied text can go both ways, only to this computer or only from it. Turn off Copy and paste above to stop it altogether." },
    Info { key: "files-way", name: "Direction of files", text: "Whether files can go both ways, only to this computer or only from it. Turn off Send and receive files above to stop it altogether." },
    Info { key: "terminal", name: "Remote terminal with your Windows account", text: "The dashboard's owner can open a PowerShell window here and run anything your Windows account can. It needs Administrative as the maximum access. Windows shows a notification each time one opens, and you can end it on Home." },
    Info { key: "power", name: "Restart, sleep or shut down this computer", text: "The dashboard's owner can restart this computer, put it to sleep or shut it down. When it's off, the dashboard can't do any of these." },
    Info { key: "wake-others", name: "Wake other computers on this network", text: "This computer sends the signal that wakes the owner's other computers on the same network. It has to be on and connected for that. When it's off, it sends none." },
    Info { key: "share-health", name: "Share system details with the dashboard", text: "The dashboard shows this computer's processor and memory use, hardware and Windows version. When it's off, it only gets what it needs to connect, such as the list of displays." },
    // Virtual displays.
    Info { key: "virtual-displays", name: "Let the dashboard add virtual displays", text: "The dashboard's owner can add a display that isn't a real monitor during a session. It needs the driver below. When it's off, only the displays you have can be shown." },
    Info { key: "driver", name: "Virtual display driver", text: "The Windows driver that makes virtual displays. Without it, nobody can see this computer while no monitor is connected. Windows asks for an administrator to install or uninstall it." },
    // This computer.
    Info { key: "shortcut", name: "Shortcut to block all connections", text: "These keys end every connection at once and block new ones until you unlock this computer, also after a restart. They work in any app while Remote Connect runs." },
    Info { key: "wake", name: "Wake from the dashboard", text: "Whether the dashboard can wake this computer from sleep. It depends on the network adapter and on Windows, so there is nothing to change here." },
];

pub fn find(key: &str) -> Option<&'static Info> {
    INFO.iter().find(|i| i.key == key)
}

/// Puts the info button beside the name in the row of the setting `key`.
pub fn about(cx: &mut Cx<Msg>, key: &str, row: Node) -> Node {
    match find(key) {
        Some(info) => remote_ui::with_info(cx, row, info, Msg::Info(Some(info.key))),
        None => row,
    }
}
