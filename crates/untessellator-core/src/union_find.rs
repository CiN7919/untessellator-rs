//! Sets joined two at a time (union-find): a list of each member's parent, a set's root its own.

/// The root of `x` in the union-find `p`, its path pointed at the root.
pub(super) fn find(p: &mut [u32], x: u32) -> u32 {
    let mut r = x;
    while let Some(&up) = p.get(r as usize)
        && up != r
    {
        r = up;
    }
    let mut y = x;
    while let Some(&up) = p.get(y as usize)
        && up != r
    {
        p[y as usize] = r;
        y = up;
    }
    r
}

/// `f` and `g` in one set, numbered by the lower root.
pub(super) fn join(p: &mut [u32], f: u32, g: u32) {
    let (x, y) = (find(p, f), find(p, g));
    if x != y
        && let Some(slot) = p.get_mut(x.max(y) as usize)
    {
        *slot = x.min(y);
    }
}
