//! What the info button beside a setting says, only where its label leaves something important unsaid. One table, in the
//! order of the Settings page. Say what the setting does and what happens when it's on or off, in one to three plain
//! sentences, and only what the code does.

use crate::Msg;
use remote_ui::kumo::node::Node;
use remote_ui::kumo_native::ui::Cx;
use remote_ui::Info;

pub const INFO: &[Info] = &[
    Info { key: "prompts", name: "Answer Windows permission prompts remotely", text: "The dashboard's owner can approve or deny Windows permission prompts, and people with Administrative access can use them during a session. When it's off, only someone at this computer can answer. Windows asks for your permission when you change this." },
    Info { key: "lock-screen", name: "Use the lock screen remotely", text: "People with Administrative access can see the lock screen during a session and type the PIN or password there, so nobody has to be at this computer to unlock it. Your dashboard passes on what they type and doesn't keep it. When it's off, only someone at this computer can unlock it. Windows asks for your permission when you change this, and turning it on also needs a Yes in a window that shows only on this computer." },
    Info { key: "ask-first", name: "Ask me before each connection", text: "Nobody can see this computer until you choose Approve here. A request without an answer is declined after 60 seconds. While it's on, the dashboard can't open the remote terminal or files, use the power actions or wake other computers from here." },
    Info { key: "auto-disconnect", name: "Disconnect inactive people", text: "Ends a session after a while without mouse or keyboard input, and pauses it when the person leaves its browser tab hidden. The times are in the dashboard's settings. When it's off, a session stays open until someone ends it or the person's access runs out." },
    Info { key: "lower-hidden", name: "Lower quality in hidden tabs", text: "Lowers the picture quality while the person has another browser tab in front, which saves work for this computer. The time is in the dashboard's settings. When it's off, the quality stays the same." },
    Info { key: "terminal", name: "Remote terminal with your Windows account", text: "The dashboard's owner can open a PowerShell window here and run anything your Windows account can. It needs Administrative as the maximum access. Windows shows a notification each time one opens, and you can end it on Home." },
    Info { key: "share-health", name: "Share system details with the dashboard", text: "Sends this computer's load, uptime, hardware names and Windows version to the dashboard, with statistics during a session and the network details that let the dashboard wake it. When it's off, the dashboard only gets what it needs to connect, such as the list of displays." },
    Info { key: "driver", name: "Virtual display driver", text: "The Windows driver that makes virtual displays. Without it, nobody can see this computer while no monitor is connected. Windows asks for an administrator to install or uninstall it." },
];

pub fn find(key: &str) -> Option<&'static Info> {
    INFO.iter().find(|i| i.key == key)
}

/// Puts the info button beside the name in the row of the setting `key`, when it has one.
pub fn about(cx: &mut Cx<Msg>, key: &str, row: Node) -> Node {
    match find(key) {
        Some(info) => remote_ui::with_info(cx, row, info, Msg::Info(Some(info.key))),
        None => row,
    }
}
