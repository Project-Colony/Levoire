//! Binding the far chapters of a long series into thick volumes, so that all of
//! it stands in the place there is.

use std::ops::Range;

/// The fewest books that make a volume.
const FEWEST: usize = 3;
/// The share of the free place for what comes before the place being read.
const BEFORE: f32 = 0.75;
/// The share of the whole place that the volumes of one side can take to show
/// where they stop.
const ONE_SIDE: f32 = 0.3;

/// What stands in the run of a series.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Item {
    pub width: f32,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Read,
    Unread,
    /// Just arrived. The new ones are bound together, and never with others
    /// while there is room.
    New,
    /// Their files are gone. They are bound together too.
    Gone,
    /// Something to see: one with a bookmark, the place of one that is absent. A
    /// volume stops there.
    Apart,
}

/// The place for a run.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    pub room: f32,
    /// Between two spines.
    pub gap: f32,
    /// The thinnest and the thickest volume.
    pub volume: (f32, f32),
}

impl Place {
    /// More books make a thicker volume, up to a point.
    fn volume_width(&self, books: usize) -> f32 {
        let (thinnest, thickest) = self.volume;
        let share = (books as f32 / FEWEST as f32).log2() / 6.0;
        (thinnest + (thickest - thinnest) * share.clamp(0.0, 1.0)).round()
    }
}

/// Items that stand as one.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub items: Range<usize>,
    pub width: f32,
}

/// How the items of a run stand in it.
#[derive(Debug, PartialEq)]
pub struct Bound {
    /// The parts, in order: one item each, or several bound together.
    pub parts: Vec<Part>,
    /// The items around the place to show, which are all single.
    pub window: Range<usize>,
}

/// Cuts a run into the parts that stand in it. All the items are single when
/// they fit. Otherwise `shown` is, and as many as possible around it. A place too
/// narrow for a volume on each side only has that one.
pub fn bind(items: &[Item], shown: usize, place: &Place) -> Bound {
    let single = |index: usize| items[index].width + place.gap;
    if (0..items.len()).map(single).sum::<f32>() <= place.room + place.gap + 0.5 {
        return Bound {
            parts: singles(items, 0..items.len()),
            window: 0..items.len(),
        };
    }

    let mut start = shown.min(items.len() - 1);
    let mut end = start + 1;
    // Three things have to fit: this item, and a volume on each side of it.
    let for_volumes = (place.room - items[start].width) / 2.0 - place.gap;
    if for_volumes < place.volume.0 {
        return Bound {
            parts: singles(items, start..end),
            window: start..end,
        };
    }
    let place = &Place {
        volume: (place.volume.0, place.volume.1.min(for_volumes)),
        ..*place
    };

    // How wide what stays on each side would be, by the end of the window.
    let left = widths(items.iter(), place);
    let right = widths(items.iter().rev(), place);
    let most = (place.room * ONE_SIDE).max(place.volume.1 + place.gap);
    let sides =
        |start: usize, end: usize| (left[start].min(most), right[items.len() - end].min(most));

    let (mut before, mut after) = (0.0, single(start));
    let fits = |start: usize, end: usize, window: f32| {
        let (left, right) = sides(start, end);
        window + left + right <= place.room + place.gap + 0.5
    };
    // The first chapters are only bound when they do not fit with the next one.
    let all_before: f32 = (0..start).map(single).sum();
    if end < items.len() {
        let window = all_before + after + single(end);
        if fits(0, end + 1, window) {
            before = all_before;
            after += single(end);
            (start, end) = (0, end + 1);
        }
    }
    loop {
        let to_the_right = end < items.len() && fits(start, end + 1, before + after + single(end));
        let to_the_left = start > 0 && fits(start - 1, end, before + after + single(start - 1));
        let wants_right = before * (1.0 - BEFORE) > after * BEFORE;
        if to_the_right && (wants_right || !to_the_left) {
            after += single(end);
            end += 1;
        } else if to_the_left {
            before += single(start - 1);
            start -= 1;
        } else {
            break;
        }
    }

    let (left, right) = sides(start, end);
    let mut parts = merged(items, cut(items, 0..start, place), left, place);
    parts.extend(singles(items, start..end));
    // The furthest first, as on the other side.
    let mut after = cut(items, end..items.len(), place);
    after.reverse();
    parts.extend(merged(items, after, right, place).into_iter().rev());
    Bound {
        parts,
        window: start..end,
    }
}

fn singles(items: &[Item], range: Range<usize>) -> Vec<Part> {
    range
        .map(|index| Part {
            items: index..index + 1,
            width: items[index].width,
        })
        .collect()
}

/// Whether books next to each other take less place in a volume.
fn is_volume(books: usize, singles: f32, place: &Place) -> bool {
    books >= FEWEST && place.volume_width(books) + place.gap < singles
}

/// How wide the first items are once bound, for every number of them.
fn widths<'a>(items: impl Iterator<Item = &'a Item>, place: &Place) -> Vec<f32> {
    let mut widths = vec![0.0];
    // What is before the last run of books that are alike, and this run.
    let mut closed = 0.0;
    let mut run = (0, 0.0, None);
    for item in items {
        let single = item.width + place.gap;
        if run.2 == Some(item.kind) && item.kind != Kind::Apart {
            run.0 += 1;
            run.1 += single;
        } else {
            closed = widths[widths.len() - 1];
            run = (1, single, Some(item.kind));
        }
        let bound = if is_volume(run.0, run.1, place) {
            place.volume_width(run.0) + place.gap
        } else {
            run.1
        };
        widths.push(closed + bound);
    }
    widths
}

/// Binds the books of one side, stopping at each one that is to be seen.
fn cut(items: &[Item], side: Range<usize>, place: &Place) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut start = side.start;
    while start < side.end {
        let kind = items[start].kind;
        let alike = items[start..side.end]
            .iter()
            .take_while(|item| item.kind == kind && kind != Kind::Apart)
            .count()
            .max(1);
        let end = start + alike;
        let apart = items[start..end].iter().map(|item| item.width + place.gap);
        if is_volume(alike, apart.sum(), place) {
            parts.push(Part {
                items: start..end,
                width: place.volume_width(alike),
            });
        } else {
            parts.extend(singles(items, start..end));
        }
        start = end;
    }
    parts
}

/// What a volume made of several parts would take and hide.
#[derive(Clone, Copy, Default)]
struct Joined {
    items: usize,
    /// The width of its parts while they stand apart.
    apart: f32,
    /// The new chapters in it, then all that is to be seen.
    hidden: (usize, usize),
}

impl Joined {
    fn of(items: &[Item], part: &Part, place: &Place) -> Self {
        let items = &items[part.items.clone()];
        let count = |is_so: fn(Kind) -> bool| items.iter().filter(|item| is_so(item.kind)).count();
        Self {
            items: items.len(),
            apart: part.width + place.gap,
            hidden: (
                count(|kind| kind == Kind::New),
                count(|kind| !matches!(kind, Kind::Read | Kind::Unread)),
            ),
        }
    }

    fn with(self, other: Self) -> Self {
        Self {
            items: self.items + other.items,
            apart: self.apart + other.apart,
            hidden: (
                self.hidden.0 + other.hidden.0,
                self.hidden.1 + other.hidden.1,
            ),
        }
    }

    fn without(self, other: Self) -> Self {
        Self {
            items: self.items - other.items,
            apart: self.apart - other.apart,
            hidden: (
                self.hidden.0 - other.hidden.0,
                self.hidden.1 - other.hidden.1,
            ),
        }
    }
}

/// Joins some parts that follow each other into one volume, until the side fits.
/// They are those with the least to see, and the furthest from the window among
/// them. `parts` starts with the furthest one.
fn merged(items: &[Item], mut parts: Vec<Part>, room: f32, place: &Place) -> Vec<Part> {
    let each: Vec<Joined> = parts
        .iter()
        .map(|part| Joined::of(items, part, place))
        .collect();
    let whole: f32 = each.iter().map(|part| part.apart).sum();
    if whole <= room + 0.5 {
        return parts;
    }
    let fits = |joined: Joined| {
        whole - joined.apart + place.volume_width(joined.items) + place.gap <= room + 0.5
    };

    let mut best: Option<(Joined, Range<usize>)> = None;
    let (mut joined, mut end) = (Joined::default(), 0);
    for start in 0..parts.len() {
        while end < parts.len() && (end == start || !fits(joined)) {
            joined = joined.with(each[end]);
            end += 1;
        }
        if !fits(joined) {
            break;
        }
        let hides_less = |(best, _): &(Joined, _)| joined.hidden < best.hidden;
        if best.as_ref().is_none_or(hides_less) {
            best = Some((joined, start..end));
        }
        joined = joined.without(each[start]);
    }

    // Everything, when even that is too wide.
    let range = best.map_or(0..parts.len(), |(_, range)| range);
    let first = parts[range.clone()].iter().map(|part| part.items.start);
    let last = parts[range.clone()].iter().map(|part| part.items.end);
    let items = first.min().unwrap_or(0)..last.max().unwrap_or(0);
    let volume = Part {
        width: place.volume_width(items.len()),
        items,
    };
    parts.splice(range, [volume]);
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPINE: f32 = 20.0;

    fn place(room: f32) -> Place {
        Place {
            room,
            gap: 2.0,
            volume: (28.0, 52.0),
        }
    }

    /// The first `read` of `count` chapters are read.
    fn chapters(count: usize, read: usize) -> Vec<Item> {
        let kind = |index| {
            if index < read {
                Kind::Read
            } else {
                Kind::Unread
            }
        };
        (0..count)
            .map(|index| Item {
                width: SPINE,
                kind: kind(index),
            })
            .collect()
    }

    fn total(parts: &[Part], place: &Place) -> f32 {
        let widths = parts.iter().map(|part| part.width + place.gap);
        widths.sum::<f32>() - place.gap
    }

    fn ranges(parts: &[Part]) -> Vec<Range<usize>> {
        parts.iter().map(|part| part.items.clone()).collect()
    }

    fn check(items: &[Item], at: usize, room: f32) -> Vec<Range<usize>> {
        let place = place(room);
        let Bound { parts, window } = bind(items, at, &place);
        assert!(window.contains(&at));
        let mut next = 0;
        for part in &parts {
            assert_eq!(part.items.start, next, "every book once, in order");
            next = part.items.end;
        }
        assert_eq!(next, items.len());
        let used = total(&parts, &place);
        assert!(used <= room + 1.0, "{used} in {room}: {parts:?}");
        let parts = ranges(&parts);
        assert!(parts.contains(&(at..at + 1)), "the place being read shows");
        parts
    }

    #[test]
    fn a_run_that_fits_is_not_bound() {
        let parts = check(&chapters(15, 11), 11, 15.0 * 22.0);
        assert_eq!(parts.len(), 15);
        assert!(bind(&[], 0, &place(100.0)).parts.is_empty());
    }

    #[test]
    fn read_chapters_and_far_ones_are_bound_on_each_side() {
        let parts = check(&chapters(80, 70), 70, 400.0);
        let (first, last) = (parts[0].clone(), parts[parts.len() - 1].clone());
        assert!(first.start == 0 && first.len() > 40, "{parts:?}");
        assert!(last.end == 80 && last.start > 70, "{parts:?}");
        assert!(parts[1..parts.len() - 1].iter().all(|part| part.len() == 1));
        // Most of what shows was read just before.
        let window = parts.len() - 2;
        let before = 70 - first.end;
        assert!(before * 2 > window, "{before} of {window}");
    }

    /// As in the approved drawing: 80 chapters, the first 11 of them read.
    #[test]
    fn the_first_chapters_stand_alone_while_there_is_room() {
        let parts = check(&chapters(80, 11), 11, 336.0);
        assert!(parts[..13].iter().all(|part| part.len() == 1), "{parts:?}");
        assert_eq!(parts.len(), 14);
    }

    #[test]
    fn everything_fits_whatever_the_number_and_the_width() {
        for count in [15, 80, 1_000] {
            for at in [0, 1, count / 3, count / 2, count - 1] {
                let items = chapters(count, at);
                for room in [106.0, 160.0, 380.0, 725.0, 1_800.0, 3_760.0] {
                    let parts = check(&items, at, room);
                    assert!(parts.len() as f32 <= room / SPINE + 1.0);
                }
            }
        }
    }

    /// The room is used: no spine more would fit.
    #[test]
    fn as_many_books_as_possible_stand_alone() {
        let items = chapters(1_000, 500);
        let place = place(725.0);
        let parts = bind(&items, 500, &place).parts;
        assert!(total(&parts, &place) > 725.0 - 2.0 * SPINE);
    }

    #[test]
    fn a_volume_stops_at_what_is_to_be_seen() {
        let mut items = chapters(80, 60);
        items[30].kind = Kind::Apart;
        items[79].kind = Kind::Apart;
        let parts = check(&items, 60, 500.0);
        assert!(parts.contains(&(30..31)) && parts.contains(&(79..80)));
        assert_eq!(parts[0], 0..30);
    }

    /// Each second chapter has a bookmark: they cannot all show.
    #[test]
    fn too_much_to_see_is_bound_all_the_same() {
        let mut items = chapters(400, 200);
        for item in items.iter_mut().step_by(2) {
            item.kind = Kind::Apart;
        }
        for room in [106.0, 380.0, 1_800.0] {
            let parts = check(&items, 200, room);
            let volumes = parts.iter().filter(|part| part.len() > 1).count();
            assert_eq!(volumes, 2, "one on each side");
        }
    }

    /// 62 chapters read, and 8 that came while the 63rd was being read.
    #[test]
    fn new_chapters_are_bound_together_and_not_with_the_others() {
        let mut items = chapters(78, 62);
        for item in &mut items[70..] {
            item.kind = Kind::New;
        }
        let parts = check(&items, 62, 520.0);
        let (first, last) = (parts[0].clone(), parts[parts.len() - 1].clone());
        assert!(first.len() > 3 && first.end < 62, "{parts:?}");
        assert!(last.start >= 70 && last.end == 78, "{parts:?}");

        // The same for files that are gone.
        for item in &mut items[39..62] {
            item.kind = Kind::Gone;
        }
        let parts = check(&items, 62, 520.0);
        assert_eq!(parts[0], 0..39);
        assert!(parts[1].start == 39 && parts[1].len() > 3, "{parts:?}");
    }

    /// The new chapter is at the far end, and what is between hides less.
    #[test]
    fn what_is_new_is_the_last_thing_to_be_hidden() {
        let mut items = chapters(120, 60);
        for index in [66, 75, 80, 90, 100, 110] {
            items[index].kind = Kind::Apart;
        }
        items[119].kind = Kind::New;
        let parts = check(&items, 60, 420.0);
        assert!(parts.contains(&(119..120)), "{parts:?}");
        assert!(parts.iter().any(|part| part.len() > 10 && part.start > 60));
    }

    #[test]
    fn a_place_for_one_book_has_one_book() {
        let parts = bind(&chapters(80, 40), 40, &place(10.0)).parts;
        assert_eq!((parts.len(), parts[0].items.start), (1, 40));
    }
}
