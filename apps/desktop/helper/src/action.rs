//! The closed vocabulary of remote input: the lines the dashboard sends the engine, without commands.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// A position from 0 to 10000 across the display, or across the prompt's picture.
    Move(u16, u16),
    Relative(i16, i16),
    /// A Windows virtual key.
    Key(u8, bool),
    /// 1 left, 2 middle, 3 right, 4 and 5 the side buttons.
    Button(u8, bool),
    Wheel(i16),
}

impl Action {
    pub fn parse(line: &str) -> Option<Self> {
        let mut words = line.split(' ');
        let op = words.next()?;
        let mut number = |low: i32, high: i32| {
            let n: i32 = words.next()?.parse().ok()?;
            (low..=high).contains(&n).then_some(n)
        };
        let action = match op {
            "move" => Self::Move(number(0, 10_000)? as u16, number(0, 10_000)? as u16),
            "relative" => Self::Relative(
                number(-32_767, 32_767)? as i16,
                number(-32_767, 32_767)? as i16,
            ),
            "down" | "up" => Self::Key(number(8, 254)? as u8, op == "down"),
            "press" | "release" => Self::Button(number(1, 5)? as u8, op == "press"),
            "wheel" => Self::Wheel(number(-1200, 1200)? as i16),
            _ => return None,
        };
        words.next().is_none().then_some(action)
    }

    /// Letting go of something, rather than pressing it.
    pub fn is_release(self) -> bool {
        matches!(self, Self::Key(_, false) | Self::Button(_, false))
    }

    /// As it travels to the prompt's own process.
    pub fn line(self) -> String {
        match self {
            Self::Move(x, y) => format!("move {x} {y}"),
            Self::Relative(x, y) => format!("relative {x} {y}"),
            Self::Key(key, down) => format!("{} {key}", if down { "down" } else { "up" }),
            Self::Button(n, down) => format!("{} {n}", if down { "press" } else { "release" }),
            Self::Wheel(amount) => format!("wheel {amount}"),
        }
    }
}

/// What remote input holds down, so all of it can be let go.
#[derive(Default)]
pub struct Held(Vec<Action>);

impl Held {
    /// Remembers the release of a press, or forgets it once released.
    pub fn track(&mut self, action: Action) {
        let release = match action {
            Action::Key(key, _) => Action::Key(key, false),
            Action::Button(button, _) => Action::Button(button, false),
            _ => return,
        };
        self.0.retain(|held| *held != release);
        if release != action {
            self.0.push(release);
        }
    }

    pub fn releases(&self) -> &[Action] {
        &self.0
    }

    pub fn take(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_input_lines_parse() {
        for line in [
            "move 0 10000",
            "relative -5 7",
            "down 65",
            "release 1",
            "wheel -120",
        ] {
            assert_eq!(Action::parse(line).unwrap().line(), line);
        }
        for bad in [
            "",
            "attention",
            "stats",
            "display 1",
            "move 1",
            "move 1 10001",
            "move 1 2 3",
            "down 7",
            "down 255",
            "press 6",
            "wheel 1201",
            "down 65\n",
            "touch down 0 1 1 1",
        ] {
            assert_eq!(Action::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn held_keys_are_released_once() {
        let mut held = Held::default();
        for line in [
            "down 17", "down 65", "down 65", "up 65", "press 1", "move 5 5",
        ] {
            held.track(Action::parse(line).unwrap());
        }
        assert_eq!(
            held.releases(),
            [Action::Key(17, false), Action::Button(1, false)]
        );
        assert_eq!(held.take().len(), 2);
        assert!(held.releases().is_empty());
    }
}
