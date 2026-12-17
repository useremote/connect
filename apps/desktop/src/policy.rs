//! What a viewer may do on this computer.
//!
//! The dashboard sends `access` and `permissions` with each stream start. This computer also keeps its
//! own allow list (settings.rs). A permission holds only when both sides grant it, and anything missing,
//! malformed or unknown counts as refused. The engine receives an access level and an options line that
//! already reflect the result, and the bridge drops input lines the result does not allow.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Permissions {
    /// Keyboard and mouse.
    pub input: bool,
    /// Input in elevated windows and Ctrl+Alt+Del (the engine's "full" access).
    pub elevated: bool,
    /// Switching between displays during a stream.
    pub displays: bool,
    /// Clipboard sharing. Its local opt-in lives in transfer.rs, not in this computer's allow list here.
    pub clipboard: bool,
    /// File transfer. Its local opt-in lives in transfer.rs too.
    pub files: bool,
    /// This computer's sound in the stream.
    pub audio: bool,
}

impl Permissions {
    /// Only the paired dashboard sets this bit, outside the viewer's permission payload.
    /// Missing or malformed role information is always unprivileged.
    pub fn for_account(access: &str, permissions: &Value, admin: bool) -> Self {
        let mut result = Self::granted(access, permissions);
        result.elevated &= admin;
        result
    }

    pub const ALL: Self = Self { input: true, elevated: true, displays: true, clipboard: true, files: true, audio: true };
    pub const NONE: Self = Self { input: false, elevated: false, displays: false, clipboard: false, files: false, audio: false };

    /// What the dashboard grants for one stream. `permissions` holds the booleans; dashboards from before the
    /// field send only `access`, which then decides input and elevation as it always has.
    pub fn granted(access: &str, permissions: &Value) -> Self {
        let level = match access {
            "full" | "elevated" => 2,
            "user" => 1,
            _ => 0,
        };
        if permissions.is_null() {
            return Self { input: level >= 1, elevated: level == 2, displays: true, clipboard: false, files: false, audio: true };
        }
        let flag = |name: &str| permissions.get(name).and_then(Value::as_bool).unwrap_or(false);
        Self {
            input: flag("input") && level >= 1,
            elevated: flag("elevated") && flag("input") && level == 2,
            displays: flag("displays"),
            clipboard: level >= 1 && flag("input") && flag("clipboard"),
            files: level >= 1 && flag("input") && flag("files"),
            audio: flag("audio"),
        }
    }

    /// Narrows the dashboard's grant to this computer's allow list. Elevation also needs input. Clipboard and
    /// files pass through as the dashboard granted them: transfer.rs applies their own local opt-in.
    pub fn and(self, local: Self) -> Self {
        let input = self.input && local.input;
        Self {
            input,
            elevated: input && self.elevated && local.elevated,
            displays: self.displays && local.displays,
            clipboard: input && self.clipboard,
            files: input && self.files,
            audio: self.audio && local.audio,
        }
    }

    /// Only what both hold: a live change can take permissions away from a running stream, never add any.
    pub fn intersect(self, other: Self) -> Self {
        Self {
            input: self.input && other.input,
            elevated: self.elevated && other.elevated,
            displays: self.displays && other.displays,
            clipboard: self.clipboard && other.clipboard,
            files: self.files && other.files,
            audio: self.audio && other.audio,
        }
    }

    /// The engine's access argument. Elevated keys alone are "elevated": Control with the cover and input filter.
    pub fn engine_access(self) -> &'static str {
        match (self.input, self.elevated) {
            (false, _) => "view",
            (true, false) => "user",
            (true, true) => "elevated",
        }
    }

    /// The same, but "full" (no cover, no input filter) only when the dashboard granted Admin Control.
    pub fn engine_access_for(self, granted: &str) -> &'static str {
        match self.engine_access() {
            "elevated" if granted == "full" => "full",
            other => other,
        }
    }

    /// The engine's options line with audio switched off when it isn't allowed: field 5 is audio, field 11
    /// mutes this computer's speakers (which needs audio). Any other shape is refused: the engine would
    /// refuse it too. Two optional trailing fields choose the encoder GPU: its name as lowercase hex of
    /// at most 128 UTF-8 bytes (or `-` for Auto) and its rank 1-16 among same-named GPUs.
    pub fn engine_options(self, options: &str) -> Option<String> {
        let mut fields: Vec<&str> = options.split_whitespace().collect();
        match fields.len() {
            25 => {}
            27 if gpu_name_field(fields[25]) && gpu_rank_field(fields[26]) => {}
            _ => return None,
        }
        if !self.audio {
            fields[4] = "0";
            fields[10] = "0";
        }
        Some(fields.join(" "))
    }

    /// Whether a line from the viewer may reach the engine. Only the input vocabulary passes: engine
    /// commands such as `stats` have their own ops with their own checks.
    pub fn allows_line(self, line: &str) -> bool {
        if line.starts_with("display ") {
            return self.displays;
        }
        if line == "attention" {
            return self.elevated;
        }
        let op = line.split(' ').next().unwrap_or_default();
        const INPUT: [&str; 7] = ["down", "up", "press", "release", "wheel", "move", "relative"];
        self.input && line.len() <= 128 && INPUT.contains(&op)
    }
}

fn gpu_name_field(field: &str) -> bool {
    field == "-"
        || (!field.is_empty()
            && field.len() % 2 == 0
            && field.len() <= 256
            && field.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

fn gpu_rank_field(field: &str) -> bool {
    !field.starts_with('0') && matches!(field.parse::<u8>(), Ok(1..=16))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const OPTIONS: &str = "1920 1080 60 20000 1 1 0 h264 0 0 1 focused 1 0 0 0 50 0 -1 0 0 0 0 0 -1";

    #[test]
    fn user_input_never_runs_with_elevation() {
        let caps = json!({ "input": true, "elevated": true, "admin": true });
        for mode in ["full", "elevated"] {
            let user = Permissions::for_account(mode, &caps, false);
            assert_eq!(user.engine_access_for(mode), "user");
            assert!(!user.allows_line("attention"));
            assert_eq!(Permissions::for_account(mode, &caps, true).engine_access_for(mode), mode);
        }
    }

    #[test]
    fn old_dashboards_keep_their_access_level() {
        let full = Permissions::granted("full", &Value::Null);
        assert!(full.input && full.elevated && full.displays && full.audio && !full.clipboard && !full.files);
        assert_eq!(Permissions::granted("user", &Value::Null).engine_access(), "user");
        assert_eq!(Permissions::granted("view", &Value::Null).engine_access(), "view");
        assert_eq!(Permissions::granted("bogus", &Value::Null).engine_access(), "view");
    }

    #[test]
    fn missing_or_malformed_flags_are_refused() {
        let p = Permissions::granted("full", &json!({ "input": true, "elevated": "yes", "audio": 1 }));
        assert_eq!(p, Permissions { input: true, ..Permissions::NONE });
        assert_eq!(p.engine_access(), "user");
        assert_eq!(Permissions::granted("full", &json!({})), Permissions::NONE);
        assert_eq!(Permissions::granted("full", &json!("all")), Permissions::NONE);
    }

    #[test]
    fn a_live_change_only_narrows() {
        let started = Permissions { clipboard: false, ..Permissions::ALL };
        assert!(!started.intersect(Permissions::ALL).clipboard, "never widened");
        let revoked = Permissions { files: false, ..Permissions::ALL };
        assert!(!Permissions::ALL.intersect(revoked).files);
    }

    #[test]
    fn access_level_caps_the_flags() {
        let all = json!({ "input": true, "elevated": true, "displays": true, "clipboard": true, "files": true, "audio": true });
        let view = Permissions::granted("view", &all);
        assert_eq!(view.engine_access(), "view");
        assert!(!view.clipboard && !view.files);
        assert_eq!(Permissions::granted("user", &all).engine_access(), "user");
        assert_eq!(Permissions::granted("full", &all), Permissions::ALL);
        let no_input = json!({ "input": false, "elevated": true });
        assert!(!Permissions::granted("full", &no_input).elevated, "elevation needs input");
    }

    #[test]
    fn this_computer_can_only_narrow() {
        let local = Permissions { input: true, elevated: false, displays: false, audio: false, ..Permissions::ALL };
        let p = Permissions::ALL.and(local);
        assert_eq!(p.engine_access(), "user");
        assert!(!p.displays && !p.audio);
        assert!(p.clipboard && p.files, "transfer.rs owns their local opt-in");
        let none = Permissions { clipboard: false, files: false, ..Permissions::ALL };
        assert!(!none.and(Permissions::ALL).clipboard, "never widened");
        assert_eq!(Permissions::NONE.and(Permissions::ALL), Permissions::NONE);
        let p = Permissions::ALL.and(Permissions { input: false, ..Permissions::ALL });
        assert_eq!(p.engine_access(), "view");
        assert!(!p.elevated && !p.clipboard && !p.files);
    }

    #[test]
    fn audio_is_removed_from_the_engine_options() {
        let quiet = Permissions { audio: false, ..Permissions::ALL };
        let out = quiet.engine_options(OPTIONS).unwrap();
        let fields: Vec<_> = out.split(' ').collect();
        assert_eq!((fields[4], fields[10]), ("0", "0"));
        assert_eq!(Permissions::ALL.engine_options(OPTIONS).unwrap(), OPTIONS);
        assert!(Permissions::ALL.engine_options("1 2 3").is_none());
    }

    #[test]
    fn input_lines_follow_the_permissions() {
        let view = Permissions { input: false, elevated: false, ..Permissions::ALL };
        assert!(!view.allows_line("down 65") && !view.allows_line("attention"));
        assert!(view.allows_line("display 1"));
        let user = Permissions { elevated: false, displays: false, ..Permissions::ALL };
        assert!(user.allows_line("move 1 2") && !user.allows_line("attention") && !user.allows_line("display 0"));
        assert!(Permissions::ALL.allows_line("attention"));
        // Touchscreen input was removed: touch lines never reach the engine.
        assert!(!view.allows_line("touch down 0 5000 5000") && !user.allows_line("touch down 0 5000 5000 512"));
    }

    #[test]
    fn only_input_commands_pass_as_input() {
        for line in ["stats", "stats ", "downx 65", "", "probe", "full"] {
            assert!(!Permissions::ALL.allows_line(line), "{line:?}");
        }
        for line in ["down 65", "up 65", "press 1", "release 1", "wheel -120", "move 1 2", "relative 3 4"] {
            assert!(Permissions::ALL.allows_line(line), "{line:?}");
        }
        assert!(!Permissions::ALL.allows_line(&format!("move {}", "1".repeat(200))));
    }

    #[test]
    fn a_chosen_encoder_gpu_passes_when_well_formed() {
        let gpu = format!("{OPTIONS} 4e5649444941 2");
        assert_eq!(Permissions::ALL.engine_options(&gpu).unwrap(), gpu);
        let auto = format!("{OPTIONS} - 1");
        assert_eq!(Permissions::ALL.engine_options(&auto).unwrap(), auto);
        let quiet = Permissions { audio: false, ..Permissions::ALL };
        assert!(quiet.engine_options(&gpu).unwrap().ends_with(" 4e5649444941 2"));
        for bad in ["4E56 1", "4e5 1", "zz 1", "4e56 0", "4e56 17", "4e56 01", "4e56 x", "4e56"] {
            assert!(Permissions::ALL.engine_options(&format!("{OPTIONS} {bad}")).is_none(), "{bad}");
        }
        let long = "61".repeat(129);
        assert!(Permissions::ALL.engine_options(&format!("{OPTIONS} {long} 1")).is_none());
        assert!(Permissions::ALL.engine_options(&format!("{OPTIONS} {} 1", "61".repeat(128))).is_some());
    }
}
