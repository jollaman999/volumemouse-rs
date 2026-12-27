//! The list of output devices. Pure logic, tested on any OS.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub id: String,
    pub name: String,
}

/// The output devices in the order of the OS, and the default one's id.
#[derive(Clone, Default, Debug)]
pub struct Outputs {
    pub list: Vec<Output>,
    pub current: Option<String>,
}

impl Outputs {
    /// The device after the default one, going round; None without any.
    pub fn next(&self) -> Option<&Output> {
        let at = self.list.iter().position(|o| Some(&o.id) == self.current.as_ref());
        let next = at.map_or(0, |at| (at + 1) % self.list.len());
        self.list.get(next)
    }
}

/// Which default devices to change: Windows has one each for sounds, for
/// music and for calls.
#[derive(Default, Debug)]
pub struct Roles {
    /// The device the user has calls alone on. Kept so that they stay there
    /// after the others came to that device and went on. That the user
    /// since chose it for everything looks the same, and so does, after a
    /// restart, that calls were alone on it.
    calls_on: Option<String>,
    /// The device calls are on because moving them along failed.
    left_on: Option<String>,
}

impl Roles {
    /// The roles to be moved along with a switch, from the devices they
    /// have now: always the first two, and calls unless they are apart.
    pub fn moving(&mut self, now: &[Option<String>; 3]) -> [bool; 3] {
        let [sounds, music, calls] = now;
        if calls != sounds && calls != music {
            self.calls_on = calls.clone().filter(|_| *calls != self.left_on);
        } else if self.calls_on != *calls {
            self.calls_on = None;
        }
        [true, true, self.calls_on.is_none()]
    }

    /// Takes in the devices the roles have after a switch to `id` that was
    /// to move calls along or not.
    pub fn moved(&mut self, id: &str, along: bool, now: &[Option<String>; 3]) {
        self.left_on = now[2].clone().filter(|calls| along && calls != id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(ids: &[&str], current: Option<&str>) -> Option<String> {
        let output = |id: &&str| Output { id: id.to_string(), name: format!("{id} name") };
        let outputs = Outputs {
            list: ids.iter().map(output).collect(),
            current: current.map(str::to_string),
        };
        outputs.next().map(|o| o.id.clone())
    }

    #[test]
    fn goes_round() {
        assert_eq!(next(&["a", "b", "c"], Some("a")).as_deref(), Some("b"));
        assert_eq!(next(&["a", "b", "c"], Some("b")).as_deref(), Some("c"));
        assert_eq!(next(&["a", "b", "c"], Some("c")).as_deref(), Some("a"));
        assert_eq!(next(&["a"], Some("a")).as_deref(), Some("a"));
    }

    #[test]
    fn calls_go_along_unless_apart() {
        let now = |ids: [&str; 3]| ids.map(|id| Some(id.to_string()));
        let mut roles = Roles::default();
        assert_eq!(roles.moving(&now(["a", "a", "a"])), [true; 3]);
        assert_eq!(roles.moving(&now(["b", "a", "a"])), [true; 3]);
        // On "c" by the user's choice, also once the others pass by there.
        assert_eq!(roles.moving(&now(["a", "a", "c"])), [true, true, false]);
        assert_eq!(roles.moving(&now(["c", "c", "c"])), [true, true, false]);
        assert_eq!(roles.moving(&now(["a", "a", "c"])), [true, true, false]);
        // Moved elsewhere to where the others are.
        assert_eq!(roles.moving(&now(["a", "a", "a"])), [true; 3]);
        assert_eq!(roles.moving(&now(["c", "c", "c"])), [true; 3]);
    }

    #[test]
    fn calls_left_behind_by_a_failure_go_along_next_time() {
        let now = |ids: [&str; 3]| ids.map(|id| Some(id.to_string()));
        let mut roles = Roles::default();
        assert_eq!(roles.moving(&now(["a", "a", "a"])), [true; 3]);
        roles.moved("b", true, &now(["b", "b", "a"]));
        assert_eq!(roles.moving(&now(["b", "b", "a"])), [true; 3]);
        roles.moved("c", true, &now(["c", "c", "c"]));
        // Now by the user's choice.
        assert_eq!(roles.moving(&now(["c", "c", "a"])), [true, true, false]);
        roles.moved("b", false, &now(["b", "b", "a"]));
        assert_eq!(roles.moving(&now(["b", "b", "a"])), [true, true, false]);
    }

    #[test]
    fn without_a_known_default() {
        assert_eq!(next(&["a", "b"], None).as_deref(), Some("a"));
        assert_eq!(next(&["a", "b"], Some("gone")).as_deref(), Some("a"));
        assert_eq!(next(&[], None), None);
        assert_eq!(next(&[], Some("gone")), None);
    }
}
