use nject::{All, Iterable, init, injectable, module, provider};
use std::vec;

#[test]
fn dense_groups_preserve_order_skips_and_empty_queries() {
    macro_rules! group {
        ($($v:literal),*) => {
            #[module]
            $(#[export(u32, $v)])*
            struct Numbers;
            #[provider]
            $(#[provide(u32, $v)])*
            struct Local;
        };
    }
    group!(
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
        25, 26, 27, 28, 29, 30, 31
    );
    #[provider]
    struct Root(#[import] Numbers);
    let p = Root(Numbers);
    assert_eq!(p.iter::<u32>().nth(26), Some(26));
    assert_eq!(Local.iter::<u32>().nth_back(10), Some(21));
    assert_eq!(
        p.iter::<u32>().collect::<Vec<_>>(),
        (0..32).collect::<Vec<_>>()
    );
    assert_eq!(Local.iter::<u16>().next(), None);
    assert_eq!(p.iter::<u16>().next(), None);
}

#[test]
fn missing_sources_are_empty_including_disabled_imports_and_factory_inputs() {
    #[provider]
    struct Empty;
    #[module]
    #[export(u16, 1)]
    struct Numbers;
    #[provider]
    #[provide(usize, |xs: All<u16>| xs.count())]
    struct Disabled(
        #[cfg(any())]
        #[import]
        Numbers,
        #[provide] u8,
    );
    #[provider]
    struct Imported(#[import] Numbers);
    assert_eq!(Empty.iter::<u8>().len(), 0);
    assert_eq!(Disabled(0).iter::<u16>().next_back(), None);
    assert_eq!(Disabled(0).provide::<usize>(), 0);
    assert_eq!(Imported(Numbers).iter::<u8>().count(), 0);
    #[injectable]
    struct Optional(#[inject(|xs: All<u16>| xs.sum())] u16);
    assert_eq!(Empty.provide::<Optional>().0, 0);
}

#[test]
fn folds_cross_subtrees_in_both_directions_without_calling_skipped_factories() {
    use core::cell::Cell;
    #[module]
    #[export(u8, { self.1.set(self.1.get() + 1); self.0 })]
    struct Number(u8, Cell<usize>);
    #[provider]
    struct Numbers(
        #[import] Number,
        #[import] Number,
        #[import] Number,
        #[import] Number,
        #[import] Number,
        #[import] Number,
        #[import] Number,
        #[import] Number,
        #[import] Number,
        #[import] Number,
        #[import] Number,
        #[import] Number,
    );
    let n = |x| Number(x, Cell::new(0));
    let p = Numbers(
        n(0),
        n(1),
        n(2),
        n(3),
        n(4),
        n(5),
        n(6),
        n(7),
        n(8),
        n(9),
        n(10),
        n(11),
    );
    for start in 0..=12 {
        for end in start..=12 {
            let mut it = p.iter::<u8>();
            if start > 0 {
                it.nth(start - 1);
            }
            if end < 12 {
                it.nth_back(11 - end);
            }
            let before = p.5.1.get();
            let append = |mut acc: Vec<u8>, v| {
                acc.push(v);
                acc
            };
            let expected = start as u8..end as u8;
            assert_eq!(
                it.clone().fold(Vec::new(), append),
                expected.clone().collect::<Vec<_>>()
            );
            assert_eq!(
                it.rfold(Vec::new(), append),
                expected.clone().rev().collect::<Vec<_>>()
            );
            assert_eq!(p.5.1.get() - before, 2 * usize::from(expected.contains(&5)));
        }
    }
}

#[test]
fn short_circuits_stop_at_the_break_and_resume_after_it_in_both_directions() {
    use core::cell::Cell;
    #[module]
    #[export(u8, { self.1.set(self.1.get() + 1); self.0 })]
    struct Number(u8, Cell<usize>);
    #[provider]
    #[rustfmt::skip]
    struct Numbers(
        #[import] Number, #[import] Number, #[import] Number, #[import] Number,
        #[import] Number, #[import] Number, #[import] Number, #[import] Number,
        #[import] Number, #[import] Number, #[import] Number, #[import] Number,
    );
    let n = |x| Number(x, Cell::new(0));
    let p = Numbers(
        n(0),
        n(1),
        n(2),
        n(3),
        n(4),
        n(5),
        n(6),
        n(7),
        n(8),
        n(9),
        n(10),
        n(11),
    );
    let numbers = [
        &p.0, &p.1, &p.2, &p.3, &p.4, &p.5, &p.6, &p.7, &p.8, &p.9, &p.10, &p.11,
    ];
    let created = || numbers.map(|n| n.1.replace(0));
    let only = |range: core::ops::Range<u8>| {
        core::array::from_fn(|i| usize::from(range.contains(&(i as u8))))
    };
    for start in 0..12u8 {
        for end in start + 1..=12u8 {
            let window = || {
                let mut it = p.iter::<u8>();
                if start > 0 {
                    it.nth(usize::from(start) - 1);
                }
                if end < 12 {
                    it.nth_back(usize::from(11 - end));
                }
                created();
                it
            };
            for target in start..end {
                let mut it = window();
                assert_eq!(it.find(|&v| v == target), Some(target));
                assert_eq!(
                    created(),
                    only(start..target + 1),
                    "find {target} in {start}..{end}"
                );
                assert_eq!(it.len(), usize::from(end - target - 1));
                assert_eq!(it.next(), (target + 1 < end).then_some(target + 1));

                let mut it = window();
                assert_eq!(it.rfind(|&v| v == target), Some(target));
                assert_eq!(
                    created(),
                    only(target..end),
                    "rfind {target} in {start}..{end}"
                );
                assert_eq!(it.len(), usize::from(target - start));
                assert_eq!(it.next_back(), (target > start).then(|| target - 1));

                let mut it = window();
                assert_eq!(
                    it.position(|v| v == target),
                    Some(usize::from(target - start))
                );
                let sum = it.try_fold(0u32, |acc, v| acc.checked_add(u32::from(v)));
                assert_eq!(sum, Some((u32::from(target) + 1..u32::from(end)).sum()));
                assert_eq!(it.next(), None);
            }
            let mut it = window();
            assert!(!it.any(|v| v == 12));
            assert_eq!(created(), only(start..end));
            assert_eq!(it.next(), None);
        }
    }
}

#[test]
fn folds_follow_source_order_and_only_consume_the_remaining_range() {
    #[module]
    #[export(u8, 1)]
    #[export(bool, false)]
    #[export(u8, 2)]
    struct Pair;
    #[module]
    struct Wrapped(
        #[import]
        #[export]
        Pair,
    );
    #[provider]
    #[provide(u8, 3)]
    struct App(#[import] Wrapped, #[import] Pair);
    let app = App(Wrapped(Pair), Pair);
    let mut values = app.iter::<u8>();
    let append = |v: u32, n: u8| 10 * v + u32::from(n);
    assert_eq!(values.clone().fold(0, append), 12123);
    assert_eq!(values.clone().rfold(0, append), 32121);
    assert_eq!(values.next(), Some(1));
    assert_eq!(values.next_back(), Some(3));
    assert_eq!(values.clone().fold(0, append), 212);
    assert_eq!(values.next(), Some(2));
    assert_eq!(values.rfold(0, append), 21);
}

#[test]
fn iter_with_multiple_exports_for_a_type_from_different_modules_should_return_iterable_of_exports()
{
    // Given
    #[module]
    #[injectable]
    #[export(&'prov str, "First")]
    struct IterDiffFirstModuleStr;
    #[module]
    #[injectable]
    #[export(&'prov str, "Last")]
    struct IterDiffLastModuleStr;
    #[injectable]
    #[provider]
    struct Provider(
        #[import] IterDiffFirstModuleStr,
        #[import] IterDiffLastModuleStr,
    );
    let provider: Provider = init!();
    // When
    let values = provider.iter::<&str>().collect::<Vec<_>>();
    // Then
    assert_eq!(values, vec!["First", "Last"]);
}

#[test]
fn provide_with_multiple_exports_for_a_type_from_different_modules_should_return_value_from_last_module()
 {
    // Given
    #[module]
    #[injectable]
    #[export(&'prov str, "First")]
    struct ProvDiffFirstModuleStr;
    #[module]
    #[injectable]
    #[export(&'prov str, "Last")]
    struct ProvDiffLastModuleStr;
    #[injectable]
    #[provider]
    struct Provider(
        #[import] ProvDiffFirstModuleStr,
        #[import] ProvDiffLastModuleStr,
    );
    let provider: Provider = init!();
    // When
    let value = provider.provide::<&str>();
    // Then
    assert_eq!(value, "Last");
}

#[test]
fn iter_with_multiple_exports_for_a_type_from_same_modules_should_return_iterable_of_exports() {
    // Given
    #[module]
    #[injectable]
    #[export(&'prov str, "First")]
    #[export(&'prov str, "Last")]
    struct IterSameModuleStr;
    #[injectable]
    #[provider]
    struct Provider(#[import] IterSameModuleStr);
    let provider: Provider = init!();
    // When
    let values = provider.iter::<&str>().collect::<Vec<_>>();
    // Then
    assert_eq!(values, vec!["First", "Last"]);
}

#[test]
fn provide_with_multiple_exports_for_a_type_from_same_modules_should_return_last_one() {
    // Given
    #[module]
    #[injectable]
    #[export(&'prov str, "First")]
    #[export(&'prov str, "Last")]
    struct ProvSameModuleStr;
    #[injectable]
    #[provider]
    struct Provider(#[import] ProvSameModuleStr);
    let provider: Provider = init!();
    // When
    let value = provider.provide::<&str>();
    // Then
    assert_eq!(value, "Last");
}

#[test]
fn iter_with_multiple_exports_module_imported_from_scope_should_return_iterable_of_exports() {
    // Given
    #[module]
    #[injectable]
    #[export(i32, 1)]
    #[export(i32, 2)]
    struct MultiExportScopeModule;

    #[injectable]
    #[provider]
    #[scope(#[import] MultiExportScopeModule)]
    struct Root;

    let scope = Root.scope();
    // When
    let values = scope.iter::<i32>().collect::<Vec<_>>();
    // Then
    assert_eq!(values, vec![1, 2]);
}

#[test]
fn iter_with_multiple_exports_module_imported_from_root_should_return_iterable_of_exports() {
    // Given
    #[module]
    #[injectable]
    #[export(i32, 1)]
    #[export(i32, 2)]
    struct MultiExportRootModule;

    #[injectable]
    #[derive(PartialEq, Debug)]
    struct ScopedDep(i32);

    #[injectable]
    #[provider]
    #[scope(ScopedDep)]
    struct Root(#[import] MultiExportRootModule);

    let root: Root = init!();
    let scope = root.scope();
    // When
    let values = scope.iter::<i32>().collect::<Vec<_>>();
    // Then
    assert_eq!(values, vec![1, 2]);
    assert_eq!(scope.provide::<ScopedDep>(), ScopedDep(2));
}

#[test]
fn iter_with_single_export_for_a_type_should_return_iterable_of_one() {
    // Given
    #[module]
    #[injectable]
    #[export(&'prov str, "Only")]
    struct IterSingleExportModule;
    #[injectable]
    #[provider]
    struct Provider(#[import] IterSingleExportModule);
    let provider: Provider = init!();
    // When
    let values = provider.iter::<&str>().collect::<Vec<_>>();
    // Then
    assert_eq!(values, vec!["Only"]);
}

#[test]
fn iter_should_know_its_length_iterate_from_both_ends_and_only_create_returned_values() {
    // Given
    use std::cell::Cell;
    #[injectable]
    #[module]
    #[export(usize, { self.0.set(self.0.get() + 1); 1 })]
    #[export(usize, { self.0.set(self.0.get() + 1); 2 })]
    #[export(usize, { self.0.set(self.0.get() + 1); 3 })]
    struct CountingModule(#[inject(Cell::new(0))] Cell<usize>);
    #[injectable]
    #[provider]
    struct Provider(#[import] CountingModule);
    let provider: Provider = init!();
    let created = || provider.0.0.get();
    // When
    let len = provider.iter::<usize>().len();
    let reversed = provider.iter::<usize>().rev().collect::<Vec<_>>();
    let created_by_rev = created();
    let second = provider.iter::<usize>().nth(1);
    let last = provider.iter::<usize>().last();
    let skipped_to_end = provider.iter::<usize>().nth(3);
    // Then
    assert_eq!(len, 3);
    assert_eq!(reversed, vec![3, 2, 1]);
    assert_eq!(created_by_rev, 3);
    assert_eq!(second, Some(2));
    assert_eq!(last, Some(3));
    assert_eq!(skipped_to_end, None);
    // `nth` and `last` only created the value they returned.
    assert_eq!(created(), 5);
}

#[test]
fn iter_should_return_exports_then_provides_in_written_order_ending_with_the_provided_value() {
    // Given
    #[injectable]
    #[module]
    #[export(u8, 1)]
    struct First;
    #[injectable]
    #[module]
    #[export(u8, 2)]
    #[export(u8, 3)]
    struct Second;
    #[injectable]
    #[provider]
    #[provide(u8, 4)]
    #[provide(u8, |x: &u16| *x as u8)]
    struct Provider {
        #[import]
        first: First,
        #[provide]
        #[provide(u8, |x| *x as u8 + 1)]
        #[inject(5)]
        value: u16,
        #[import]
        second: Second,
    }
    let provider: Provider = init!();
    // When
    let values = provider.iter::<u8>().collect::<Vec<_>>();
    let provided = provider.provide::<u8>();
    // Then
    // Imports in order, then the provides on the struct, then those on the fields.
    assert_eq!(values, vec![1, 2, 3, 4, 5, 6]);
    assert_eq!(values.last(), Some(&provided));
}

#[test]
fn iter_without_imports_should_return_the_provides() {
    // Given
    #[provider]
    #[provide(u8, 1)]
    struct Provider(#[provide(u8, |x| *x)] u8, #[provide] u16);
    let provider = Provider(2, 3);
    // When
    let values = provider.iter::<u8>().collect::<Vec<_>>();
    let fields = provider.iter::<&u16>().copied().collect::<Vec<_>>();
    // Then
    assert_eq!(values, vec![1, 2]);
    assert_eq!(provider.provide::<u8>(), 2);
    assert_eq!(fields, vec![3]);
}

#[test]
fn iter_should_only_create_the_returned_provides() {
    // Given
    use std::cell::Cell;
    #[injectable]
    #[module]
    #[export(usize, 1)]
    struct Module;
    #[injectable]
    #[provider]
    #[provide(usize, { self.1.set(self.1.get() + 1); 2 })]
    #[provide(usize, { self.1.set(self.1.get() + 1); 3 })]
    struct Provider(#[import] Module, #[inject(Cell::new(0))] Cell<usize>);
    let provider: Provider = init!();
    // When
    let len = provider.iter::<usize>().len();
    let second = provider.iter::<usize>().nth(1);
    let created_by_nth = provider.1.get();
    let reversed = provider.iter::<usize>().rev().collect::<Vec<_>>();
    // Then
    assert_eq!(len, 3);
    assert_eq!(second, Some(2));
    assert_eq!(created_by_nth, 1);
    assert_eq!(reversed, vec![3, 2, 1]);
    assert_eq!(provider.1.get(), 3);
}

#[test]
fn iter_should_give_an_iterated_provide_asking_for_its_type_the_source_before_it() {
    // Given
    #[injectable]
    #[module]
    #[export(u8, 1)]
    struct Module;
    #[injectable]
    #[provider]
    // Not selected: its input of its own type is the source before it, the module's.
    #[provide(u8, |x: u8| x + 100)]
    #[provide(u8, 2)]
    struct Provider(#[import] Module);
    let provider: Provider = init!();
    // When
    let values = provider.iter::<u8>().collect::<Vec<_>>();
    // Then
    assert_eq!(values, vec![1, 101, 2]);
}

#[test]
fn iter_in_a_provide_body_should_combine_the_values_into_another_type() {
    // Given
    #[derive(Debug, PartialEq)]
    struct Total(u32);
    #[injectable]
    #[module]
    #[export(u32, 1)]
    struct Module;
    #[injectable]
    #[provider]
    #[provide(u32, 2)]
    // Iterating over `Total` in its body would call itself: see the README's limitations.
    #[provide(Total, Total(self.iter::<u32>().sum()))]
    struct Provider(#[import] Module);
    let provider: Provider = init!();
    // When
    let total = provider.provide::<Total>();
    // Then
    assert_eq!(total, Total(3));
}

#[test]
fn iter_in_a_scope_should_return_the_exports_then_the_provider_provides_then_the_scope_ones() {
    // Given
    #[injectable]
    #[module]
    #[export(u8, 1)]
    struct RootModule;
    #[injectable]
    #[module]
    #[export(u8, 2)]
    struct ScopeModule;
    #[injectable]
    #[provider]
    #[scope(#[import] ScopeModule)]
    #[scope(#[arg] #[provide(u8, |x| *x)] u8)]
    // Written after the scope's attributes: the scope's sources still come after the provider's.
    #[provide(u8, 3)]
    struct Root(#[import] RootModule);
    let root: Root = init!();
    let scope = root.scope(4);
    // When
    let root_values = root.iter::<u8>().collect::<Vec<_>>();
    let scope_values = scope.iter::<u8>().collect::<Vec<_>>();
    // Then
    assert_eq!(root_values, vec![1, 3]);
    assert_eq!(scope_values, vec![1, 2, 3, 4]);
    assert_eq!(scope.provide::<u8>(), 4);
}

#[test]
fn iter_should_shorten_static_references_of_provides_with_the_exports() {
    // Given
    static VALUE: i32 = 2;
    #[injectable]
    #[module]
    #[export(&'prov i32, &self.0)]
    struct Module(#[inject(1)] i32);
    #[injectable]
    #[provider]
    #[provide(&'static i32, &VALUE)]
    struct Provider(#[import] Module);
    let provider: Provider = init!();
    // When
    let values = provider.iter::<&i32>().copied().collect::<Vec<_>>();
    // Then
    assert_eq!(values, vec![1, 2]);
}

#[test]
fn iter_should_return_the_provides_of_a_generic_provider() {
    // Given
    #[injectable]
    #[module]
    #[export(Vec<T>, |x: T| vec![x])]
    struct Module<T>(#[inject(core::marker::PhantomData)] core::marker::PhantomData<T>);
    #[injectable]
    #[provider]
    #[provide(u8, 1)]
    #[provide(Vec<T>, Vec::new())]
    struct Provider<T>(#[import] Module<T>);
    fn collect<'prov, T>(provider: &'prov Provider<T>) -> Vec<Vec<T>>
    where
        Provider<T>: Iterable<'prov, Vec<T>>,
    {
        provider.iter().collect()
    }
    let provider: Provider<u8> = init!();
    // When
    let generic = collect(&provider);
    // Then
    assert_eq!(generic, vec![vec![1], vec![]]);
}

#[test]
fn iter_should_be_sendable_from_generic_code_bounding_it() {
    // Given
    fn sum_in_thread<'prov, P>(provider: &'prov P) -> u8
    where
        P: Iterable<'prov, u8, Iter: Send>,
    {
        let values = provider.iter();
        std::thread::scope(|s| s.spawn(move || values.sum()).join().unwrap())
    }
    #[injectable]
    #[module]
    #[export(u8, 1)]
    #[export(u8, 2)]
    struct SendModule;
    #[injectable]
    #[provider]
    struct Provider(#[import] SendModule);
    let provider: Provider = init!();
    // When
    let sum = sum_in_thread(&provider);
    // Then
    assert_eq!(sum, 3);
}

#[test]
fn iterable_implemented_by_hand_should_work_with_generic_code() {
    // Given
    struct Fake(Vec<u8>);
    impl<'prov> Iterable<'prov, u8> for Fake {
        type Iter = core::iter::Copied<core::slice::Iter<'prov, u8>>;
        fn iter(&'prov self) -> Self::Iter {
            self.0.iter().copied()
        }
    }
    fn sum<'prov>(provider: &'prov impl Iterable<'prov, u8>) -> u8 {
        provider.iter().sum()
    }
    // When
    let sum = sum(&Fake(vec![1, 2]));
    // Then
    assert_eq!(sum, 3);
}

#[test]
fn iterable_and_provider_implemented_by_hand_for_a_type_of_another_crate_should_work() {
    // Given
    struct Byte(u8);
    // `String` rather than `Vec<u8>`: other tests call `iter` on vectors.
    impl<'prov> Iterable<'prov, Byte> for String {
        type Iter = core::iter::Map<core::str::Bytes<'prov>, fn(u8) -> Byte>;
        fn iter(&'prov self) -> Self::Iter {
            self.bytes().map(Byte as fn(u8) -> Byte)
        }
    }
    impl<'prov> nject::Provider<'prov, Byte> for String {
        fn provide(&'prov self) -> Byte {
            Byte(self.len() as u8)
        }
    }
    let text = "ab".to_owned();
    // When
    let bytes = Iterable::<Byte>::iter(&text)
        .map(|b| b.0)
        .collect::<Vec<_>>();
    let len = nject::Provider::<Byte>::provide(&text);
    // Then
    assert_eq!((bytes, len.0), (vec![b'a', b'b'], 2));
}
