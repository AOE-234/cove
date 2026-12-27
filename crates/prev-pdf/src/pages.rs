//! Page orders: where pages go when some of them move, and how to put
//! them back.

/// The order after moving `moving` (in any order) to the gap before page
/// `to`, where `to` may be `count` for the end. `order[i]` is the page
/// that ends up at index `i`; the moved pages keep their relative order.
pub fn moved_order(count: usize, moving: &[usize], to: usize) -> Vec<usize> {
    let mut moved = vec![false; count];
    for page in moving {
        if let Some(moved) = moved.get_mut(*page) {
            *moved = true;
        }
    }
    let to = to.min(count);
    let staying = |page: &usize| !moved[*page];
    (0..to)
        .filter(staying)
        .chain((0..count).filter(|page| moved[*page]))
        .chain((to..count).filter(staying))
        .collect()
}

/// The order that undoes `order`, which is also where each page went:
/// `inverse(order)[old] == new`.
pub fn inverse(order: &[usize]) -> Vec<usize> {
    let mut inverse = vec![0; order.len()];
    for (new, old) in order.iter().enumerate() {
        inverse[*old] = new;
    }
    inverse
}

/// Whether `order` leaves every page where it is.
pub fn is_identity(order: &[usize]) -> bool {
    order.iter().enumerate().all(|(index, page)| index == *page)
}

/// Single page moves, each `(from, to)` in the order at that point, that
/// turn the pages into `order`, which names every page once. A page not yet
/// placed waits after the placed ones, behind the lower pages still waiting,
/// so `placed`, a Fenwick tree, counts the lower pages already placed.
pub fn moves(order: &[usize]) -> Vec<(usize, usize)> {
    let mut placed = vec![0; order.len() + 1];
    let mut moves = Vec::new();
    for (target, &page) in order.iter().enumerate() {
        let mut lower_placed = 0;
        let mut at = page;
        while at > 0 {
            lower_placed += placed[at];
            at &= at - 1;
        }
        let from = target + page - lower_placed;
        if from != target {
            moves.push((from, target));
        }
        at = page + 1;
        while at < placed.len() {
            placed[at] += 1;
            at += at & at.wrapping_neg();
        }
    }
    moves
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(order: &[usize], pages: &[char]) -> Vec<char> {
        order.iter().map(|page| pages[*page]).collect()
    }

    #[test]
    fn moving_pages_forward_and_back() {
        let pages = ['a', 'b', 'c', 'd', 'e'];
        let order = moved_order(5, &[1, 2], 4);
        assert_eq!(apply(&order, &pages), ['a', 'd', 'b', 'c', 'e']);
        let order = moved_order(5, &[4], 0);
        assert_eq!(apply(&order, &pages), ['e', 'a', 'b', 'c', 'd']);
        let order = moved_order(5, &[3, 0], 5);
        assert_eq!(apply(&order, &pages), ['b', 'c', 'e', 'a', 'd']);
        // Dropping pages next to themselves changes nothing.
        assert!(is_identity(&moved_order(5, &[1, 2], 2)));
        assert!(is_identity(&moved_order(5, &[1, 2], 3)));
    }

    #[test]
    fn inverse_puts_pages_back() {
        let order = moved_order(6, &[0, 4], 3);
        let pages: Vec<usize> = (0..6).collect();
        let moved: Vec<usize> = order.iter().map(|page| pages[*page]).collect();
        let back: Vec<usize> = inverse(&order).iter().map(|page| moved[*page]).collect();
        assert_eq!(back, pages);
        let went = inverse(&order);
        for (old, new) in went.iter().enumerate() {
            assert_eq!(order[*new], old);
        }
    }

    #[test]
    fn any_order_is_reached_by_moving_single_pages() {
        let mut seed = 7usize;
        for count in 0..60 {
            let mut order: Vec<usize> = (0..count).collect();
            for at in (1..count).rev() {
                seed = seed.wrapping_mul(1103515245).wrapping_add(12345) % (1 << 31);
                order.swap(at, seed % (at + 1));
            }
            let mut pages: Vec<usize> = (0..count).collect();
            for (from, to) in moves(&order) {
                assert!(from > to);
                let page = pages.remove(from);
                pages.insert(to, page);
            }
            assert_eq!(pages, order);
        }
        assert_eq!(moved_order(4, &[9, 2, 2], 9), [0, 1, 3, 2]);
    }
}
