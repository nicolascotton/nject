/// Groups the items by a key, in order of first appearance: the generated code must not depend on
/// a hash map's iteration order, which changes from one build to the next.
pub fn group_by<T, K, F>(iter: impl Iterator<Item = T>, key: F) -> Vec<(K, Vec<T>)>
where
    F: Fn(&T) -> K,
    K: PartialEq,
{
    let mut groups: Vec<(K, Vec<T>)> = Vec::new();
    for item in iter {
        let k = key(&item);
        match groups.iter_mut().find(|(g, _)| *g == k) {
            Some((_, group)) => group.push(item),
            None => groups.push((k, vec![item])),
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::group_by;

    #[test]
    fn groups_are_in_order_of_first_appearance() {
        let groups = group_by(["b1", "a1", "c1", "a2", "b2"].into_iter(), |s| {
            s.as_bytes()[0]
        });
        assert_eq!(
            groups,
            vec![
                (b'b', vec!["b1", "b2"]),
                (b'a', vec!["a1", "a2"]),
                (b'c', vec!["c1"]),
            ]
        );
    }
}
