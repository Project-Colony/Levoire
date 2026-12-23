//! The places left by a jump, to come back to.

use crate::library::{BookId, Place};

/// How many are kept.
const MOST: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub book: BookId,
    pub place: Place,
}

/// Works like the one of a browser: a new jump drops what was ahead.
#[derive(Debug, Default)]
pub struct History {
    back: Vec<Spot>,
    ahead: Vec<Spot>,
}

impl History {
    /// To call before a jump, with the place that is left.
    pub fn leave(&mut self, spot: Spot) {
        self.ahead.clear();
        self.push(spot);
    }

    fn push(&mut self, spot: Spot) {
        if self.back.last() == Some(&spot) {
            return;
        }
        if self.back.len() == MOST {
            self.back.remove(0);
        }
        self.back.push(spot);
    }

    /// The place to go to, from `here`, when there is one.
    pub fn go(&mut self, back: bool, here: Spot) -> Option<Spot> {
        let from = if back {
            &mut self.back
        } else {
            &mut self.ahead
        };
        // Coming back can end where the reader is already.
        let to = std::iter::from_fn(|| from.pop()).find(|spot| *spot != here)?;
        if back {
            self.ahead.push(here);
        } else {
            self.push(here);
        }
        Some(to)
    }

    /// Whether there is a place to go to.
    pub fn can_go(&self, back: bool) -> bool {
        !(if back { &self.back } else { &self.ahead }).is_empty()
    }

    /// The last place left, to show it.
    pub fn last(&self) -> Option<&Spot> {
        self.back.last()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::Position;

    fn at(page: usize) -> Spot {
        Spot {
            book: BookId::for_tests(1),
            place: Place {
                position: Position { page, offset: 0.0 },
                ..Place::default()
            },
        }
    }

    #[test]
    fn jumps_are_undone_and_done_again() {
        let mut history = History::default();
        assert_eq!(history.go(true, at(1)), None);
        history.leave(at(1));
        history.leave(at(5));
        assert_eq!(history.last(), Some(&at(5)));
        assert_eq!(history.go(true, at(9)), Some(at(5)));
        assert_eq!(history.go(true, at(5)), Some(at(1)));
        assert_eq!(history.go(true, at(1)), None);
        assert_eq!(history.go(false, at(1)), Some(at(5)));
        assert_eq!(history.go(false, at(5)), Some(at(9)));
        assert!(history.ahead.is_empty());

        // Another jump from the middle drops what was ahead.
        history.go(true, at(9));
        assert!(!history.ahead.is_empty());
        history.leave(at(5));
        assert!(history.ahead.is_empty());
    }

    #[test]
    fn a_place_is_kept_once_and_the_oldest_go() {
        let mut history = History::default();
        history.leave(at(1));
        history.leave(at(1));
        assert_eq!(history.go(true, at(1)), None, "already there");
        for page in 0..200 {
            history.leave(at(page));
        }
        assert_eq!(history.back.len(), MOST);
    }
}
