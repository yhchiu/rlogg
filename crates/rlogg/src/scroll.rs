//! Scrolling and the geometry of scroll bars.

/// Position and size of the thumb on a track of `track` pixels.
pub fn thumb(track: i32, total: u64, visible: u64, first: u64) -> (i32, i32) {
    const MIN: i32 = 20;
    if track <= 0 || total <= visible {
        return (0, track.max(0));
    }
    let size = (f64::from(track) * visible as f64 / total as f64) as i32;
    let size = size.max(MIN.min(track));
    let room = f64::from(track - size);
    let pos = (room * first as f64 / (total - visible) as f64).round() as i32;
    (pos.clamp(0, track - size), size)
}

/// The first visible item when the thumb is dragged to `pos`.
pub fn first_for_thumb(track: i32, total: u64, visible: u64, pos: i32) -> u64 {
    let (_, size) = thumb(track, total, visible, 0);
    let room = track - size;
    if room <= 0 || total <= visible {
        return 0;
    }
    let part = f64::from(pos.clamp(0, room)) / f64::from(room);
    ((total - visible) as f64 * part).round() as u64
}

/// Which pixels of a track of `height` have an item in the lines they stand
/// for. `count` returns the number of items in a range of lines.
pub fn ticks(
    height: i32,
    lines: u64,
    count: impl Fn(std::ops::Range<u64>) -> u64,
) -> Vec<(i32, i32)> {
    let mut ticks: Vec<(i32, i32)> = Vec::new();
    if height <= 0 || lines == 0 {
        return ticks;
    }
    let line_at = |y: i32| (u128::from(lines) * y as u128 / height as u128) as u64;
    for y in 0..height {
        let start = line_at(y);
        // With more pixels than lines, every pixel still stands for a line.
        if count(start..line_at(y + 1).max(start + 1)) == 0 {
            continue;
        }
        match ticks.last_mut() {
            Some((top, h)) if *top + *h == y => *h += 1,
            _ => ticks.push((y, 1)),
        }
    }
    ticks
}

/// Moves `first` as little as needed to make `item` visible. An item that is
/// far away is centred, so that its surroundings can be seen.
pub fn reveal(first: u64, visible: u64, item: u64) -> u64 {
    let visible = visible.max(1);
    if (first..first + visible).contains(&item) {
        first
    } else if item + 1 == first {
        item
    } else if item == first + visible {
        first + 1
    } else {
        item.saturating_sub(visible / 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumb_and_back() {
        assert_eq!(thumb(100, 10, 20, 0), (0, 100));
        assert_eq!(thumb(100, 200, 100, 0), (0, 50));
        assert_eq!(thumb(100, 200, 100, 100), (50, 50));
        // The thumb stays large enough to grab in huge files.
        let total = 5_000_000_000;
        assert_eq!(thumb(500, total, 50, 0), (0, 20));
        assert_eq!(thumb(500, total, 50, total - 50), (480, 20));
        assert_eq!(first_for_thumb(500, total, 50, 480), total - 50);
        assert_eq!(first_for_thumb(500, total, 50, 9999), total - 50);
        assert_eq!(first_for_thumb(500, total, 50, -5), 0);
        assert_eq!(first_for_thumb(10, 100, 50, 5), 0);
    }

    #[test]
    fn ticks_cover_every_item() {
        let items = [0u64, 499, 999];
        let count = |r: std::ops::Range<u64>| items.iter().filter(|i| r.contains(i)).count() as u64;
        assert_eq!(ticks(100, 1000, count), [(0, 1), (49, 1), (99, 1)]);
        assert_eq!(ticks(10, 2, |r| u64::from(r.contains(&1))), [(5, 5)]);
        assert_eq!(ticks(4, 100, |_| 1), [(0, 4)]);
        assert_eq!(ticks(4, 0, |_| 1), []);
    }

    #[test]
    fn reveal_moves_as_little_as_possible() {
        assert_eq!(reveal(10, 20, 15), 10);
        assert_eq!(reveal(10, 20, 9), 9);
        assert_eq!(reveal(10, 20, 30), 11);
        assert_eq!(reveal(10, 20, 500), 490);
        assert_eq!(reveal(10, 0, 0), 0);
    }
}
