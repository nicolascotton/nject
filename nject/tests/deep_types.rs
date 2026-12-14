//! The compiler needs room for the type itself. nject's inspection must not impose a
//! separate, smaller depth limit.
#![recursion_limit = "1024"]

use nject::{init, injectable, provider};

type Eight<T> = ((((((((T, u8), u8), u8), u8), u8), u8), u8), u8);
type SixtyFour<T> = Eight<Eight<Eight<Eight<Eight<Eight<Eight<Eight<T>>>>>>>>;
type Deep = SixtyFour<SixtyFour<(u8, u8)>>;

#[test]
fn inspect_a_field_nested_more_than_128_branches_deep() {
    #[injectable]
    #[provider]
    struct App(
        #[provide(Deep, |_x| Default::default())]
        #[inject(1)]
        u8,
        Deep,
    );
    let app: App = init!();
    assert_eq!(app.1.1, 0);
}
