//! The books that are not in the folder of a series, as far as the numbers of
//! the others tell.

use super::Book;

/// Above this share, the numbers were not understood, or the reader only has a
/// few volumes.
const MOST_ABSENT: f64 = 0.3;

/// An empty place in a series.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    /// The rank of the book after it.
    pub before: usize,
    /// The numbers that are not there: "13", or "13-15".
    pub numbers: String,
    /// How many there are.
    pub count: usize,
}

/// Looks for the numbers missing between two whole ones that follow each other
/// in the same volume.
pub fn gaps(books: &[Book]) -> Vec<Gap> {
    let numbered: Vec<_> = books
        .iter()
        .enumerate()
        .filter_map(|(rank, book)| {
            let number = book.number.as_ref()?;
            let value: u64 = number.value.parse().ok()?;
            Some((rank, (number.kind, &number.volume), value))
        })
        .collect();
    let mut absent = 0_u64;
    let gaps: Vec<Gap> = numbered
        .windows(2)
        .filter_map(|pair| {
            let [(_, one, from), (before, other, to)] = pair else {
                return None;
            };
            let missing = to.checked_sub(*from)?.checked_sub(1)?;
            if one != other || missing == 0 {
                return None;
            }
            absent = absent.saturating_add(missing);
            let (first, last) = (from + 1, to - 1);
            Some(Gap {
                before: *before,
                count: usize::try_from(missing).unwrap_or(usize::MAX),
                numbers: if first == last {
                    first.to_string()
                } else {
                    format!("{first}-{last}")
                },
            })
        })
        .collect();
    let all = absent as f64 + numbered.len() as f64;
    if absent as f64 > all * MOST_ABSENT {
        return Vec::new();
    }
    gaps
}

#[cfg(test)]
mod tests {
    use super::super::tests::{library, stored};

    fn found(names: &[&str]) -> Vec<(usize, String)> {
        let books = names
            .iter()
            .enumerate()
            .map(|(id, name)| stored(id as i64, &format!("/l/s/{name}.cbz")))
            .collect();
        let library = library(books);
        let gaps = library.series[0].gaps.iter();
        gaps.map(|gap| (gap.before, gap.numbers.clone())).collect()
    }

    #[test]
    fn a_number_that_is_absent_leaves_one_empty_place() {
        let names = ["Ch 1", "Ch 2", "Ch 4", "Ch 5", "Ch 6", "Ch 7", "Ch 8"];
        assert_eq!(found(&names), [(2, "3".into())]);
        let names = [
            "Ch 1", "Ch 2", "Ch 3", "Ch 4", "Ch 4.5", "Ch 7", "Ch 8", "Ch 9",
        ];
        assert_eq!(found(&names), [(5, "5-6".into())]);
    }

    #[test]
    fn chapters_that_start_again_in_each_volume_miss_nothing() {
        let names = [
            "Vol 1 Ch 1",
            "Vol 1 Ch 2",
            "Vol 1 Ch 3",
            "Vol 2 Ch 1",
            "Vol 2 Ch 2",
            "Vol 3 Ch 4",
        ];
        assert_eq!(found(&names), []);
    }

    #[test]
    fn numbers_that_mean_nothing_leave_no_gap() {
        assert_eq!(found(&["Tome 1", "Tome 9"]), []);
        assert_eq!(found(&["1984", "2001", "2049"]), []);
        let huge = ["1", "2", "18446744073709551615", "99999999999999999999999"];
        assert_eq!(found(&huge), []);
    }
}
