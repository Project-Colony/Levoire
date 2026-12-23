//! Which pages are side by side, when a book is read two pages at a time.

/// What is shown at once: a page, or two that face each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leaf {
    pub first: usize,
    pub second: Option<usize>,
}

impl Leaf {
    pub fn last(&self) -> usize {
        self.second.unwrap_or(self.first)
    }

    pub fn pages(&self) -> impl Iterator<Item = usize> + use<> {
        [Some(self.first), self.second].into_iter().flatten()
    }

    pub fn holds(&self, page: usize) -> bool {
        self.pages().any(|held| held == page)
    }
}

/// How the pages go together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pairs {
    /// One page at a time.
    Apart,
    /// The cover is alone, and the pages after it go by two.
    Together,
    /// The first page goes with the second one: the file has no cover, or one
    /// page too many before the drawings.
    Shifted,
}

/// Puts the pages together, in their order. The wide ones are already two pages
/// and stay alone, and the counting starts again after them. The same pages
/// always give the same leaves, so going back shows the ones seen before.
pub fn leaves(
    pages: impl IntoIterator<Item = usize>,
    is_wide: impl Fn(usize) -> bool,
    pairs: Pairs,
) -> Vec<Leaf> {
    let mut leaves: Vec<Leaf> = Vec::new();
    // Whether the last leaf waits for a second page.
    let mut waits = false;
    for page in pages {
        let is_alone = is_wide(page)
            || pairs == Pairs::Apart
            || (pairs == Pairs::Together && leaves.is_empty());
        if !is_alone
            && waits
            && let Some(last) = leaves.last_mut()
        {
            last.second = Some(page);
            waits = false;
            continue;
        }
        waits = !is_alone;
        leaves.push(Leaf {
            first: page,
            second: None,
        });
    }
    leaves
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(count: usize, wide: &[usize], pairs: Pairs) -> Vec<Vec<usize>> {
        let leaves = leaves(0..count, |page| wide.contains(&page), pairs);
        leaves.iter().map(|leaf| leaf.pages().collect()).collect()
    }

    #[test]
    fn a_cover_is_alone_and_the_others_go_by_two() {
        assert_eq!(put(3, &[], Pairs::Apart), [[0], [1], [2]]);
        let together = put(6, &[], Pairs::Together);
        assert_eq!(together, [vec![0], vec![1, 2], vec![3, 4], vec![5]]);
        let shifted = put(5, &[], Pairs::Shifted);
        assert_eq!(shifted, [vec![0, 1], vec![2, 3], vec![4]]);
        assert_eq!(put(1, &[], Pairs::Shifted), [[0]]);
        assert!(put(0, &[], Pairs::Together).is_empty());
    }

    #[test]
    fn a_wide_page_is_alone_and_the_pairs_start_again_after_it() {
        let leaves = put(8, &[4], Pairs::Together);
        let expected = [vec![0], vec![1, 2], vec![3], vec![4], vec![5, 6], vec![7]];
        assert_eq!(leaves, expected);
        let leaves = put(4, &[0, 1], Pairs::Shifted);
        assert_eq!(leaves, [vec![0], vec![1], vec![2, 3]]);
    }

    #[test]
    fn a_page_left_out_is_in_no_pair() {
        let pages = (0..7).filter(|page| *page != 2);
        let leaves = leaves(pages, |_| false, Pairs::Together);
        let pages: Vec<Vec<usize>> = leaves.iter().map(|leaf| leaf.pages().collect()).collect();
        assert_eq!(pages, [vec![0], vec![1, 3], vec![4, 5], vec![6]]);
    }
}
