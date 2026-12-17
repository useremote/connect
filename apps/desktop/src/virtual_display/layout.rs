use super::{Deserialize, Serialize, Mode};

// Health reports and the engine use at most 64 displays, including physical ones.
pub const MAX: usize = 64;
/// The driver's bounds for a new virtual display mode, the dashboard's too (display-modes.ts MODE_MIN, MODE_MAX).
pub const MODE_MIN: u32 = 480;
pub const MODE_MAX: u32 = 4096;
/// A new refresh rate for a virtual display, up to the stream's own top frame rate (display-modes.ts HZ_MIN, HZ_MAX).
pub const HZ_MIN: u32 = 24;
pub const HZ_MAX: u32 = 240;

/// A virtual display keeps its size (or the same size turned), or takes a new one inside the driver's bounds. A new
/// size is even on both sides: the encoder's 4:2:0 frames have no odd edge.
fn virtual_size(row: &Screen, old: &Screen) -> bool {
    let kept = (row.width, row.height) == (old.width, old.height) || (row.width, row.height) == (old.height, old.width);
    kept || [row.width, row.height].iter().all(|n| (MODE_MIN..=MODE_MAX).contains(n) && n % 2 == 0)
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Screen {
    pub id: u32,
    pub virtualized: bool,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub hz: u32,
    pub rotation: u32,
}

impl Screen {
    pub fn device(&self) -> String { format!(r"\\.\DISPLAY{}", self.id) }
    pub fn mode(&self) -> Mode {
        let (width, height) = if self.rotation % 2 == 1 { (self.height, self.width) } else { (self.width, self.height) };
        Mode { width, height, hz: self.hz }
    }
    fn valid(&self) -> bool {
        (1..=65535).contains(&self.id) && self.x.unsigned_abs() <= 32767 && self.y.unsigned_abs() <= 32767
            && (1..=16384).contains(&self.width) && (1..=16384).contains(&self.height)
            && (1..=1000).contains(&self.hz) && self.rotation < 4
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all="lowercase")]
pub enum Change {
    Add,
    Remove(u32),
    Arrange(Vec<Screen>),
}

impl Change {
    pub fn parse(raw: &str) -> Option<Self> {
        if raw.len() > 12288 || raw.contains(['\r','\n']) { return None; }
        let change: Self = serde_json::from_str(raw).ok()?;
        match &change {
            Self::Add => (),
            Self::Remove(1..=65535) => (),
            Self::Arrange(rows) if (1..=MAX).contains(&rows.len()) && rows.iter().enumerate().all(|(i, s)|
                s.valid() && !rows[..i].iter().any(|r| r.id == s.id)) => (),
            _ => return None,
        }
        Some(change)
    }
    pub fn real_only(&self, active: &[Screen]) -> bool {
        matches!(self, Self::Arrange(rows) if rows.iter().all(|r| !r.virtualized &&
            active.iter().any(|s| s.id == r.id && !s.virtualized)))
    }
    pub fn validate(&self, active: &[Screen]) -> Result<(), String> {
        match self {
            Self::Add if active.len() >= MAX => Err("The host already has 64 active displays.".into()),
            Self::Remove(id) if active.len() < 2 || !active.iter().any(|r| r.id == *id && r.virtualized)
                => Err("Only an extra virtual display can be removed.".into()),
            Self::Arrange(rows) => {
                for row in rows {
                    let old = active.iter().find(|s| s.id == row.id && s.virtualized == row.virtualized)
                        .ok_or("The display list changed. Open Advanced again.")?;
                    if !row.virtualized && old.rotation != row.rotation { return Err("Only virtual displays can rotate.".into()); }
                    if row.virtualized && !virtual_size(row, old) {
                        return Err(format!("A virtual display is {MODE_MIN} to {MODE_MAX} pixels on a side, in even numbers."));
                    }
                    if row.virtualized && row.hz != old.hz && !(HZ_MIN..=HZ_MAX).contains(&row.hz) {
                        return Err(format!("A virtual display refreshes {HZ_MIN} to {HZ_MAX} times a second."));
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_identity_and_preserves_the_last_screen() {
        let mut screen = Screen { id: 2, virtualized: false, x: -1920, y: 0, width: 1920, height: 1080, hz: 75, rotation: 0 };
        let active = [screen.clone()];
        assert!(Change::Arrange(active.to_vec()).real_only(&active));
        screen.rotation = 1;
        assert!(Change::Arrange(vec![screen.clone()]).validate(&active).is_err());
        screen.virtualized = true;
        assert!(Change::Arrange(vec![screen.clone()]).validate(&active).is_err());
        assert!(Change::Remove(2).validate(&[screen.clone()]).is_err());
        assert!(Change::Remove(2).validate(&[screen.clone(), Screen { id: 1, ..screen.clone() }]).is_ok());
        assert_eq!(screen.mode().width, 1080);
        let parse = |rows: Vec<Screen>| Change::parse(&serde_json::json!({"arrange":rows}).to_string());
        assert!(parse(vec![screen.clone()]).is_some());
        assert!(parse(vec![screen.clone(),screen.clone()]).is_none());
        screen.hz = 1001;
        assert!(parse(vec![screen]).is_none());
        assert!(Change::parse(r#"{"remove":0}"#).is_none());
        assert!(Change::parse(r#"{"arrange":[]}"#).is_none());
        // A virtual display is remade only inside the driver's bounds; its own size, or that size turned, always stays.
        let virt = Screen { id: 3, virtualized: true, x: 0, y: 0, width: 1920, height: 1080, hz: 60, rotation: 0 };
        let active = [virt.clone()];
        let sized = |width, height| Change::Arrange(vec![Screen { width, height, ..virt.clone() }]).validate(&active);
        assert!(sized(16384, 16384).is_err());
        assert!(sized(400, 300).is_err());
        assert!(sized(4097, 2160).is_err());
        assert!(sized(4096, 480).is_ok());
        assert!(sized(1080, 1920).is_ok());
        assert!(sized(1601, 900).is_err(), "a new size is even");
        assert!(sized(1600, 901).is_err());
        assert!(sized(1366, 768).is_ok());
        let odd = Screen { width: 1601, ..virt.clone() };
        assert!(Change::Arrange(vec![odd.clone()]).validate(&[odd.clone()]).is_ok(), "an odd size set elsewhere stays");
        let rate = |hz| Change::Arrange(vec![Screen { hz, ..virt.clone() }]).validate(&active);
        assert!(rate(24).is_ok() && rate(240).is_ok() && rate(165).is_ok() && rate(60).is_ok());
        assert!(rate(23).is_err() && rate(241).is_err() && rate(1000).is_err());
        let slow = Screen { hz: 10, ..virt.clone() };
        assert!(Change::Arrange(vec![Screen { width: 2560, height: 1440, ..slow.clone() }]).validate(&[slow]).is_ok(),
            "a rate set elsewhere stays while the size changes");
    }

}
